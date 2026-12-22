// The transport's promises, on iroh between real UDP sockets on this machine
// and on the in-process hub: a key in the signed records connects, directly
// or through a box's relay; a key in none is refused before anything is
// carried, in either direction.

use bytes::Bytes;
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::mem::Hub;
use commonty_transport::{Conn, Error, Kind, NodeAddr, NodeKey, Path, Peer, Roster, Transport};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALPN: &[u8] = b"commonty/test/1";
const WAIT: Duration = Duration::from_secs(30);

fn secret(n: u8) -> [u8; 32] {
    [n; 32]
}

fn public(n: u8) -> NodeKey {
    NodeKey(*iroh::SecretKey::from_bytes(&secret(n)).public().as_bytes())
}

fn a_box(name: &str) -> Peer {
    Peer {
        kind: Kind::Box,
        name: name.into(),
        owner: "david".into(),
    }
}

fn local() -> Vec<std::net::SocketAddr> {
    vec!["127.0.0.1:0".parse().unwrap()]
}

async fn node(n: u8, roster: Arc<Roster>) -> Arc<IrohTransport> {
    let mut c = Config::new(secret(n), roster);
    c.alpns = vec![ALPN.to_vec()];
    c.bind = local();
    IrohTransport::bind(c).await.unwrap()
}

// one stream each way and a datagram, checked byte for byte
async fn exchange(dialer: Conn, accepted: Conn) {
    let server = tokio::spawn(async move {
        let mut s = accepted.accept().await.unwrap();
        let mut got = vec![];
        s.recv.read_to_end(&mut got).await.unwrap();
        s.send.write_all(&got).await.unwrap();
        s.send.shutdown().await.unwrap();
        let d = accepted.recv_datagram().await.unwrap();
        accepted.send_datagram(d).unwrap();
        // held until the dialer has read everything
        accepted.closed().await;
    });
    let mut s = dialer.open().await.unwrap();
    let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    s.send.write_all(&body).await.unwrap();
    s.send.shutdown().await.unwrap();
    let mut back = vec![];
    s.recv.read_to_end(&mut back).await.unwrap();
    assert_eq!(back, body);
    // datagrams may be lost: sent until one comes back
    let mut echoed = None;
    for _ in 0..20 {
        dialer.send_datagram(Bytes::from_static(b"ping")).unwrap();
        if let Ok(Ok(d)) = tokio::time::timeout(Duration::from_millis(500), dialer.recv_datagram()).await {
            echoed = Some(d);
            break;
        }
    }
    assert_eq!(echoed.as_deref(), Some(&b"ping"[..]));
    dialer.close("done");
    tokio::time::timeout(WAIT, server).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_between_boxes_in_the_records() {
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(2), a_box("home2"));
    rb.set(public(1), a_box("home1"));
    let (a, b) = (node(1, ra).await, node(2, rb).await);
    assert_eq!(a.key(), public(1));

    let to = b.addr();
    assert!(!to.direct.is_empty(), "a bound node names its addresses");
    let dialed = tokio::time::timeout(WAIT, a.dial(&to, ALPN)).await.unwrap().unwrap();
    let accepted = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    assert_eq!(dialed.key(), public(2));
    assert_eq!(dialed.peer().name, "home2");
    assert_eq!(accepted.key(), public(1));
    assert_eq!(accepted.peer().name, "home1");
    assert_eq!(accepted.alpn(), ALPN);
    assert!(matches!(dialed.path(), Path::Direct(_)), "{:?}", dialed.path());
    exchange(dialed, accepted).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_is_refused_before_anything_is_carried() {
    // b's records do not name a; a's name b
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(4), a_box("home4"));
    let (a, b) = (node(3, ra).await, node(4, rb).await);
    let r = tokio::time::timeout(WAIT, async {
        let c = a.dial(&b.addr(), ALPN).await?;
        // a dial may finish before the peer's close arrives: then the first
        // stream fails
        let mut s = c.open().await?;
        s.send.write_all(b"hello").await?;
        s.send.shutdown().await?;
        let mut v = vec![];
        s.recv.read_to_end(&mut v).await?;
        Ok::<_, Error>(v)
    })
    .await
    .unwrap();
    assert!(r.is_err(), "the stranger got an answer: {r:?}");
    // and nothing reached b's accept
    assert!(tokio::time::timeout(Duration::from_secs(2), b.accept()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_dialed_to_a_key_in_no_record() {
    let (a, b) = (node(5, Roster::new()).await, node(6, Roster::new()).await);
    match a.dial(&b.addr(), ALPN).await {
        Err(Error::Refused(_)) => {}
        Err(e) => panic!("expected a refusal, got {e}"),
        Ok(_) => panic!("dialed a key in no record"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_the_records_drop_is_refused_from_then_on() {
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(8), a_box("home8"));
    rb.set(public(7), a_box("home7"));
    let (a, b) = (node(7, ra).await, node(8, rb.clone()).await);
    let c = a.dial(&b.addr(), ALPN).await.unwrap();
    b.accept().await.unwrap();
    c.close("again");
    rb.remove(&public(7));
    let r = async {
        let c = a.dial(&b.addr(), ALPN).await?;
        let mut s = c.open().await?;
        s.send.write_all(b"x").await?;
        s.send.shutdown().await?;
        let mut v = vec![];
        s.recv.read_to_end(&mut v).await?;
        Ok::<_, Error>(v)
    };
    assert!(tokio::time::timeout(WAIT, r).await.unwrap().is_err());
}

// A key the records drop while connections with it are open: every one is
// closed, the ones it dialled and the ones dialled to it, whatever they
// speak, while everyone else's stay; it cannot come back, and can once the
// records name it again
async fn dropped_while_connected(me: Arc<dyn Transport>, mine: Arc<Roster>, gone: Arc<dyn Transport>, kept: Arc<dyn Transport>) {
    let to = |t: &Arc<dyn Transport>| t.addr();
    let mut open: Vec<(Conn, Conn)> = Vec::new();
    for alpn in [ALPN, OTHER] {
        // theirs to me, and mine to them
        let c = gone.dial(&to(&me), alpn).await.unwrap();
        open.push((c, me.accept().await.unwrap()));
        let c = me.dial(&to(&gone), alpn).await.unwrap();
        open.push((c, gone.accept().await.unwrap()));
    }
    let k = kept.dial(&to(&me), ALPN).await.unwrap();
    let k_here = me.accept().await.unwrap();
    let k2 = me.dial(&to(&kept), OTHER).await.unwrap();
    let k2_there = kept.accept().await.unwrap();
    // the one let go is not kept alive by being known
    let before = open.len();
    mine.remove(&gone.key());
    assert_eq!(me.drop_key(&gone.key()), before);
    for (a, b) in &open {
        tokio::time::timeout(WAIT, a.closed()).await.expect("a connection stayed open");
        tokio::time::timeout(WAIT, b.closed()).await.expect("its other end stayed open");
        assert!(a.open().await.is_err() || b.accept().await.is_err());
    }
    assert_eq!(me.drop_key(&gone.key()), 0);
    let back = async {
        let c = gone.dial(&to(&me), ALPN).await?;
        let mut s = c.open().await?;
        s.send.write_all(b"x").await?;
        s.send.shutdown().await?;
        let mut v = vec![];
        s.recv.read_to_end(&mut v).await?;
        Ok::<_, Error>(())
    };
    assert!(tokio::time::timeout(WAIT, back).await.unwrap().is_err(), "let back in");
    assert!(me.dial(&to(&gone), ALPN).await.is_err(), "still dialled");
    exchange(k, k_here).await;
    exchange(k2, k2_there).await;
    mine.set(gone.key(), a_box("again"));
    let c = gone.dial(&to(&me), ALPN).await.unwrap();
    exchange(c, tokio::time::timeout(WAIT, me.accept()).await.unwrap().unwrap()).await;
}

const OTHER: &[u8] = b"commonty/test-other/1";

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_key_loses_every_open_connection_over_iroh() {
    let all = || {
        let r = Roster::new();
        for n in [21, 22, 23] {
            r.set(public(n), a_box("box"));
        }
        r
    };
    let make = |n: u8, roster: Arc<Roster>| {
        let mut c = Config::new(secret(n), roster);
        c.alpns = vec![ALPN.to_vec(), OTHER.to_vec()];
        c.bind = local();
        IrohTransport::bind(c)
    };
    let mine = all();
    let (me, gone, kept) = (make(21, mine.clone()).await.unwrap(), make(22, all()).await.unwrap(), make(23, all()).await.unwrap());
    dropped_while_connected(me, mine, gone, kept).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_key_loses_every_open_connection_in_process() {
    let (hub, mine, theirs) = (Hub::new(), Roster::new(), Roster::new());
    for n in [21, 22, 23] {
        mine.set(public(n), a_box("box"));
        theirs.set(public(n), a_box("box"));
    }
    let node = |n: u8, r: &Arc<Roster>| hub.node(public(n), r.clone(), vec![ALPN.to_vec(), OTHER.to_vec()]);
    dropped_while_connected(node(21, &mine), mine.clone(), node(22, &theirs), node(23, &theirs)).await;
}

// Trust that says a box the first `boxes` times it is asked, and from then on
// what a box taken off the list may still be: a key a private network carries
struct Falls {
    boxes: usize,
    asked: std::sync::atomic::AtomicUsize,
}

impl commonty_transport::Trust for Falls {
    fn check<'a>(&'a self, _: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<Peer>> {
        let n = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let peer = if n < self.boxes { a_box("home") } else { Peer { kind: Kind::Box, name: "network only".into(), owner: String::new() } };
        Box::pin(async move { Some(peer) })
    }
}

// A key that falls back while a connection with it is being made, at any
// point: what is handed over is never more than the records say at the end
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_falls_back_meanwhile_does_not_keep_what_it_was() {
    async fn made(dial: impl std::future::Future<Output = Result<Conn, Error>>, accept: impl std::future::Future<Output = Option<Conn>>, falls: &Falls) -> bool {
        let (c, got) = tokio::join!(dial, async { tokio::time::timeout(Duration::from_secs(2), accept).await.ok().flatten() });
        let still = falls.asked.load(std::sync::atomic::Ordering::SeqCst) <= falls.boxes;
        if let Some(got) = &got {
            assert!(got.peer().name != "home" || still, "a box in name after the records said otherwise");
        }
        drop(c);
        got.is_some_and(|g| g.peer().name == "home")
    }
    let mut kept = [0; 2];
    for boxes in 0..6 {
        let falls = |boxes| Arc::new(Falls { boxes, asked: Default::default() });
        let everyone = |n: u8| {
            let r = Roster::new();
            r.set(public(n), a_box("me"));
            r
        };
        // over iroh
        let t = falls(boxes);
        let mut c = Config::new(secret(31), t.clone());
        c.alpns = vec![ALPN.to_vec()];
        c.bind = local();
        let me = IrohTransport::bind(c).await.unwrap();
        let them = node(32, everyone(31)).await;
        let to = me.addr();
        kept[0] += made(them.dial(&to, ALPN), me.accept(), &t).await as usize;
        // in process, taken and dialled
        let hub = Hub::new();
        let t = falls(boxes);
        let me = hub.node(public(31), t.clone(), vec![ALPN.to_vec()]);
        let them = hub.node(public(32), everyone(31), vec![ALPN.to_vec()]);
        let to = NodeAddr::new(public(31));
        kept[1] += made(them.dial(&to, ALPN), me.accept(), &t).await as usize;
        let t = falls(boxes);
        let me = hub.node(public(33), t.clone(), vec![ALPN.to_vec()]);
        let r = me.dial(&NodeAddr::new(public(32)), ALPN).await;
        let still = t.asked.load(std::sync::atomic::Ordering::SeqCst) <= boxes;
        assert!(r.is_err() || still || r.unwrap().peer().name != "home");
    }
    assert!(kept.iter().all(|n| *n > 0), "nothing was ever let in as a box: {kept:?}");
}

// a relay as a box runs it: HTTPS with its own certificate, which the
// nodes are told to trust
async fn relay() -> (iroh_relay::server::Server, String, Vec<u8>) {
    use iroh_relay::server::{CertConfig, RelayConfig, RelayUrls, Server, ServerConfig, TlsConfig};
    let (certs, server_config) = iroh_relay::server::testing::self_signed_tls_certs_and_config();
    let https = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let tls = TlsConfig::from_https_listener(https, CertConfig::Manual { server_config }).unwrap();
    let url = format!("https://{}", tls.https_bind_addr);
    let mut relay = RelayConfig::new(([127, 0, 0, 1], 0));
    relay.tls = Some(tls);
    relay.relay_urls = Some(RelayUrls::new([url.parse().unwrap()]).unwrap());
    let mut config = ServerConfig::default();
    config.relay = Some(relay);
    let server = Server::spawn(config).await.unwrap();
    let url = format!("https://{}", server.https_addr().unwrap());
    (server, url, certs[0].to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn through_a_box_relay_when_there_is_no_direct_path() {
    let (_server, url, cert) = relay().await;
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(10), a_box("home10"));
    rb.set(public(9), a_box("home9"));
    let make = |n: u8, roster: Arc<Roster>| {
        let mut c = Config::new(secret(n), roster);
        c.alpns = vec![ALPN.to_vec()];
        c.relays = vec![url.clone()];
        c.relay_roots = vec![cert.clone()];
        c.relay_only = true;
        c
    };
    let a = IrohTransport::bind(make(9, ra)).await.unwrap();
    let b = IrohTransport::bind(make(10, rb)).await.unwrap();
    assert!(a.online(WAIT).await && b.online(WAIT).await);
    // only the relay is known: no direct address at all
    let to = NodeAddr {
        key: b.key(),
        direct: vec![],
        relays: vec![url.clone()],
    };
    let dialed = tokio::time::timeout(WAIT, a.dial(&to, ALPN)).await.unwrap().unwrap();
    let accepted = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    match dialed.path() {
        Path::Relayed(u) => assert_eq!(u.trim_end_matches('/'), url.trim_end_matches('/')),
        p => panic!("expected the relay, got {p:?}"),
    }
    exchange(dialed, accepted).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_keeps_the_same_rule() {
    let hub = Hub::new();
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(12), a_box("home12"));
    rb.set(public(11), a_box("home11"));
    let a = hub.node(public(11), ra, vec![ALPN.to_vec()]);
    let b = hub.node(public(12), rb.clone(), vec![ALPN.to_vec()]);
    let dialed = a.dial(&b.addr(), ALPN).await.unwrap();
    let accepted = b.accept().await.unwrap();
    assert_eq!(accepted.peer().name, "home11");
    exchange(dialed, accepted).await;
    rb.remove(&public(11));
    assert!(matches!(a.dial(&b.addr(), ALPN).await, Err(Error::Refused(_))));
    let c = hub.node(public(13), Roster::new(), vec![ALPN.to_vec()]);
    assert!(matches!(c.dial(&b.addr(), ALPN).await, Err(Error::Refused(_))));
}

// a peer's published relays are hints: only ours are ever dialed
#[test]
fn only_our_own_relays_are_dialed() {
    use commonty_transport::iroh::endpoint_addr;
    let ours: Vec<iroh::RelayUrl> = vec!["https://relay.home1.example".parse().unwrap()];
    let to = NodeAddr {
        key: public(1),
        direct: vec!["192.168.1.20:7481".parse().unwrap()],
        relays: vec![
            "https://relay.home1.example".into(),
            "https://169.254.169.254".into(),
            "https://attacker.example/x".into(),
            "http://relay.home1.example".into(),
        ],
    };
    let addr = endpoint_addr(&to, &ours).unwrap();
    let relays: Vec<String> = addr.relay_urls().map(|u| u.to_string()).collect();
    assert_eq!(relays.len(), 1);
    assert!(relays[0].starts_with("https://relay.home1.example"));
    assert_eq!(addr.ip_addrs().count(), 1);
    // with no relays of our own, none at all
    assert_eq!(endpoint_addr(&to, &[]).unwrap().relay_urls().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_outside_our_set_is_never_used() {
    // b is reachable only through a relay a was not given: a never goes there
    let (_server, url, cert) = relay().await;
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(15), a_box("home15"));
    rb.set(public(14), a_box("home14"));
    let a = node(14, ra).await;
    let mut c = Config::new(secret(15), rb);
    c.alpns = vec![ALPN.to_vec()];
    c.relays = vec![url.clone()];
    c.relay_roots = vec![cert];
    c.relay_only = true;
    let b = IrohTransport::bind(c).await.unwrap();
    assert!(b.online(WAIT).await);
    let to = NodeAddr { key: b.key(), direct: vec![], relays: vec![url] };
    let r = tokio::time::timeout(Duration::from_secs(15), a.dial(&to, ALPN)).await;
    assert!(!matches!(r, Ok(Ok(_))), "dialed through a relay not ours");
}

#[test]
fn addresses_round_trip() {
    let a = NodeAddr {
        key: public(1),
        direct: vec!["192.168.1.20:7481".parse().unwrap(), "[2001:db8::1]:7481".parse().unwrap()],
        relays: vec!["https://relay.home1.example".into()],
    };
    assert_eq!(NodeAddr::parse(a.key, &a.spec()), Some(a.clone()));
    assert_eq!(NodeAddr::parse(a.key, ""), Some(NodeAddr::new(a.key)));
    assert_eq!(NodeAddr::parse(a.key, "relay=ftp://x"), None);
    assert_eq!(NodeAddr::parse(a.key, "relay=http://relay.example"), None);
    assert_eq!(NodeAddr::parse(a.key, "nope=1"), None);
    assert_eq!(NodeAddr::parse(a.key, "direct=not-an-address"), None);
}

// A relay on one of our boxes as its box signs it: no CA, no name, only the
// certificate's pin, which comes in the members-only boxes list; a relay
// showing any other certificate at that address is never used
#[tokio::test(flavor = "multi_thread")]
async fn a_pinned_relay_is_taken_by_its_pin_alone() {
    use commonty_transport::iroh::pin_of;
    use commonty_transport::RelaySpec;
    let (_server, url, cert) = relay().await;
    let addr: std::net::SocketAddr = url.trim_start_matches("https://").trim_end_matches('/').parse().unwrap();
    let spec = RelaySpec::new(addr, 7842, pin_of(&cert));
    assert_eq!(RelaySpec::parse(&spec.to_string()), Some(spec.clone()));
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(public(17), a_box("home17"));
    rb.set(public(16), a_box("home16"));
    let make = |n: u8, roster: Arc<Roster>, pinned: Vec<RelaySpec>| {
        let mut c = Config::new(secret(n), roster);
        c.alpns = vec![ALPN.to_vec()];
        c.pinned = pinned;
        c.relay_only = true;
        c
    };
    // b learns the relay later, as from the list
    let a = IrohTransport::bind(make(16, ra, vec![spec.clone()])).await.unwrap();
    let b = IrohTransport::bind(make(17, rb, vec![])).await.unwrap();
    assert!(a.online(WAIT).await);
    b.set_pinned(std::slice::from_ref(&spec)).await.unwrap();
    assert!(b.online(WAIT).await);
    // no address of b's at all: every relay of a's own set is tried
    let dialed = tokio::time::timeout(WAIT, a.dial(&NodeAddr::new(b.key()), ALPN)).await.unwrap().unwrap();
    let accepted = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    assert!(matches!(dialed.path(), Path::Relayed(_)));
    exchange(dialed, accepted).await;

    // the same relay under another pin is refused at its TLS
    let mut wrong = spec.clone();
    wrong.pin[0] ^= 1;
    let c = IrohTransport::bind(make(18, Roster::new(), vec![wrong])).await.unwrap();
    assert!(!c.online(Duration::from_secs(5)).await);
    // nor do the web's roots or a pin for another address stand in for it
    let other = RelaySpec::new("127.0.0.2:1".parse().unwrap(), 7842, pin_of(&cert));
    let mut cfg = make(19, Roster::new(), vec![other]);
    cfg.relays = vec![url.clone()];
    let d = IrohTransport::bind(cfg).await.unwrap();
    assert!(!d.online(Duration::from_secs(5)).await);
}

// A readiness smoke test, not a pin of iroh's report race (report_again in
// src/iroh.rs): a node given a fresh pinned relay has it as home in seconds
#[tokio::test(flavor = "multi_thread")]
async fn readiness_smoke_a_fresh_pinned_relay_is_home_in_seconds() {
    use commonty_transport::iroh::pin_of;
    use commonty_transport::RelaySpec;
    let (_server, url, cert) = relay().await;
    let addr: std::net::SocketAddr = url.trim_start_matches("https://").trim_end_matches('/').parse().unwrap();
    let spec = RelaySpec::new(addr, 7842, pin_of(&cert));
    let mut c = Config::new(secret(100), Roster::new());
    c.alpns = vec![ALPN.to_vec()];
    c.relay_only = true;
    let t = IrohTransport::bind(c).await.unwrap();
    t.set_pinned(std::slice::from_ref(&spec)).await.unwrap();
    assert!(t.online(Duration::from_secs(10)).await, "no home relay in 10 s");
    t.close().await;
}

#[test]
fn a_relay_spec_reads_only_as_written() {
    use commonty_transport::RelaySpec;
    let pin = hex::encode([3u8; 32]);
    for good in [format!("https://8.8.8.8:443 7842 {pin}"), format!("https://[2600:1700::21]:40443 47842 {pin}"), format!("https://8.8.8.8:44176 36045 {pin} mapped")] {
        assert_eq!(RelaySpec::parse(&good).unwrap().to_string(), good);
    }
    for bad in [
        format!("https://8.8.8.8 7842 {pin}"),
        format!("https://relay.example:443 7842 {pin}"),
        format!("https://8.8.8.8:443 0 {pin}"),
        format!("https://8.8.8.8:443 7842 {pin} x"),
        format!("https://8.8.8.8:443 7842 {pin} mapped x"),
        format!("https://8.8.8.8:0443 7842 {pin}"),
        "https://8.8.8.8:443 7842 00".to_string(),
        format!("http://8.8.8.8:443 7842 {pin}"),
    ] {
        assert!(RelaySpec::parse(&bad).is_none(), "{bad}");
    }
}

// One pin an IP: two pinned relays naming one IP differently are both
// dropped, and a relay checked by roots at a pinned IP is not used
#[test]
fn colliding_pins_are_refused_and_never_stand_for_roots() {
    use commonty_transport::iroh::sound;
    use commonty_transport::RelaySpec;
    let a = RelaySpec::new("8.8.8.8:443".parse().unwrap(), 7842, [1; 32]);
    let same_ip_other_pin = RelaySpec::new("8.8.8.8:443".parse().unwrap(), 7842, [2; 32]);
    let same_ip_other_port = RelaySpec::new("8.8.8.8:8443".parse().unwrap(), 7842, [1; 32]);
    let b = RelaySpec::new("9.9.9.9:443".parse().unwrap(), 7842, [3; 32]);
    assert_eq!(sound(&[], &[a.clone(), b.clone(), a.clone()]).1, vec![a.clone(), b.clone()]);
    assert_eq!(sound(&[], &[a.clone(), same_ip_other_pin, b.clone()]).1, vec![b.clone()]);
    assert_eq!(sound(&[], &[a.clone(), same_ip_other_port]).1, vec![]);
    let urls = vec!["https://8.8.8.8:8443".to_string(), "https://relay.example".to_string(), "https://[2600::1]:443".to_string()];
    let (kept, _) = sound(&urls, &[a, b]);
    assert_eq!(kept, vec!["https://relay.example".to_string(), "https://[2600::1]:443".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn flow_control_config_is_bounded_before_handlers() {
    let roster = Arc::new(Roster::default());
    let transport = node(42, roster).await;
    // the endpoint's own server config, as connections are accepted with it
    // (pre-accept limits: tests/preaccept_memory.rs)
    let cfg = transport.endpoint().create_server_config_builder(vec![ALPN.to_vec()]).build();
    let effective = format!("{cfg:?}");
    for setting in ["stream_receive_window: 131072", "receive_window: 524288", "send_window: 524288"] {
        assert!(effective.split([',', '{', '}']).any(|field| field.trim() == setting), "missing {setting}: {effective}");
    }
    transport.close().await;
}
