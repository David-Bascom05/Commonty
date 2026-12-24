//! What the transport promises the crates built on it: a node is its key, and
//! a key the signed records do not name is refused both ways; addresses and
//! relay specs read back exactly as written and nothing else reads; a
//! connection carries streams and bounded datagrams until either side closes.

use bytes::Bytes;
use commonty_transport::mem::Hub;
use commonty_transport::{Error, Kind, NodeAddr, NodeKey, Peer, RelaySpec, Roster, Transport};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALPN: &[u8] = b"commonty/contract/1";
const WAIT: Duration = Duration::from_secs(5);

fn key(n: u8) -> NodeKey {
    NodeKey([n; 32])
}

fn a_box(name: &str) -> Peer {
    Peer { kind: Kind::Box, name: name.into(), owner: "fleet".into() }
}

fn a_device(name: &str) -> Peer {
    Peer { kind: Kind::Device, name: name.into(), owner: "alice".into() }
}

type Node = Arc<dyn Transport>;

// a and b, each naming the other
fn pair(hub: &Arc<Hub>) -> (Node, Node, Arc<Roster>, Arc<Roster>) {
    let (ra, rb) = (Roster::new(), Roster::new());
    ra.set(key(2), a_box("b"));
    rb.set(key(1), a_box("a"));
    let a = hub.node(key(1), ra.clone(), vec![ALPN.to_vec()]);
    let b = hub.node(key(2), rb.clone(), vec![ALPN.to_vec()]);
    (a, b, ra, rb)
}

#[test]
fn a_node_key_reads_back_from_its_hex_and_nothing_else_reads() {
    let k = NodeKey([0xab; 32]);
    assert_eq!(k.hex().len(), 64);
    assert_eq!(k.to_string(), k.hex());
    assert_eq!(NodeKey::from_hex(&k.hex()), Some(k));
    for bad in ["", "ab", &"ab".repeat(31), &"ab".repeat(33), &"zz".repeat(32), &"é".repeat(32)] {
        assert_eq!(NodeKey::from_hex(bad), None, "{bad}");
    }
}

#[test]
fn hostile_address_specs_are_refused_without_a_panic() {
    let k = key(1);
    let one = NodeAddr {
        key: k,
        direct: vec!["10.0.0.1:1".parse().unwrap()],
        relays: vec!["https://relay.example".into(), "https://203.0.113.5:443".into()],
    };
    assert_eq!(NodeAddr::parse(k, &one.spec()), Some(one));
    for bad in ["=", "&=&", "direct", "direct=1.2.3.4", "relay=", "relay=https", "direct=[::1]", "relay=javascript:x", "\u{0}=\u{0}", "direct=1.2.3.4:99999"] {
        let got = NodeAddr::parse(k, bad);
        assert!(got.is_none() || got == Some(NodeAddr::new(k)), "{bad} read as {got:?}");
    }
}

#[test]
fn a_relay_spec_round_trips_and_is_read_by_its_ip() {
    let plain = RelaySpec::new("203.0.113.5:443".parse().unwrap(), 7842, [7; 32]);
    let mapped = RelaySpec::mapped("[2001:db8::5]:40443".parse().unwrap(), 47842, [8; 32]);
    for s in [&plain, &mapped] {
        assert_eq!(RelaySpec::parse(&s.to_string()).as_ref(), Some(s));
    }
    assert!(mapped.to_string().ends_with(" mapped"));
    assert_eq!(plain.host().as_deref(), Some("203.0.113.5"));
    assert_eq!(mapped.host().as_deref(), Some("2001:db8::5"));
    // anything but the canonical form, or too long, reads as nothing
    assert!(RelaySpec::parse(&format!("{plain} ")).is_none());
    assert!(RelaySpec::parse(&format!("{} {}", plain, "x".repeat(300))).is_none());
}

#[test]
fn a_roster_replaced_whole_forgets_the_keys_it_drops() {
    let r = Roster::new();
    r.set(key(1), a_box("one"));
    r.set(key(2), a_device("phone"));
    assert_eq!(r.boxes(), vec![key(1)]);
    let mut next = HashMap::new();
    next.insert(key(3), a_box("three"));
    r.replace(next);
    assert_eq!(r.get(&key(1)), None);
    assert_eq!(r.get(&key(2)), None);
    assert_eq!(r.get(&key(3)), Some(a_box("three")));
    r.remove(&key(3));
    assert!(r.boxes().is_empty());
}

#[tokio::test]
async fn a_key_in_no_record_is_refused_both_ways() {
    let hub = Hub::new();
    let (a, b, ra, rb) = pair(&hub);
    // the dialer's records do not name the peer: refused before it is asked
    ra.remove(&key(2));
    assert!(matches!(a.dial(&b.addr(), ALPN).await, Err(Error::Refused(_))));
    // the peer's records do not name the dialer: refused by the peer
    ra.set(key(2), a_box("b"));
    rb.remove(&key(1));
    assert!(matches!(a.dial(&b.addr(), ALPN).await, Err(Error::Refused(_))));
    // and named again, it is let in as what the records say
    rb.set(key(1), a_box("a"));
    let c = a.dial(&b.addr(), ALPN).await.unwrap();
    let got = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    assert_eq!(c.key(), key(2));
    assert_eq!(got.key(), key(1));
    assert_eq!(got.peer(), &a_box("a"));
    assert_eq!(got.alpn(), ALPN);
}

#[tokio::test]
async fn a_protocol_the_peer_does_not_speak_is_refused() {
    let hub = Hub::new();
    let (a, b, _, _) = pair(&hub);
    assert!(matches!(a.dial(&b.addr(), b"commonty/other/1").await, Err(Error::Refused(_))));
}

#[tokio::test]
async fn a_stream_carries_bytes_both_ways_and_ends_on_shutdown() {
    let hub = Hub::new();
    let (a, b, _, _) = pair(&hub);
    let c = a.dial(&b.addr(), ALPN).await.unwrap();
    let d = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    let mut s = c.open().await.unwrap();
    s.send.write_all(b"ping").await.unwrap();
    s.send.shutdown().await.unwrap();
    let mut t = tokio::time::timeout(WAIT, d.accept()).await.unwrap().unwrap();
    let mut got = vec![];
    tokio::time::timeout(WAIT, t.recv.read_to_end(&mut got)).await.unwrap().unwrap();
    assert_eq!(got, b"ping");
    t.send.write_all(b"pong").await.unwrap();
    t.send.shutdown().await.unwrap();
    let mut back = vec![];
    tokio::time::timeout(WAIT, s.recv.read_to_end(&mut back)).await.unwrap().unwrap();
    assert_eq!(back, b"pong");
}

#[tokio::test]
async fn a_datagram_over_the_limit_is_refused_and_one_under_it_arrives() {
    let hub = Hub::new();
    let (a, b, _, _) = pair(&hub);
    let c = a.dial(&b.addr(), ALPN).await.unwrap();
    let d = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    let most = c.max_datagram().unwrap();
    assert!(c.send_datagram(Bytes::from(vec![0; most + 1])).is_err());
    c.send_datagram(Bytes::from(vec![5; most])).unwrap();
    let got = tokio::time::timeout(WAIT, d.recv_datagram()).await.unwrap().unwrap();
    assert_eq!(got.len(), most);
}

#[tokio::test]
async fn closing_a_connection_ends_it_for_both_sides() {
    let hub = Hub::new();
    let (a, b, _, _) = pair(&hub);
    let c = a.dial(&b.addr(), ALPN).await.unwrap();
    let d = tokio::time::timeout(WAIT, b.accept()).await.unwrap().unwrap();
    d.close("done");
    tokio::time::timeout(WAIT, c.closed()).await.unwrap();
    assert!(matches!(c.open().await, Err(Error::Closed(_))));
    assert!(c.send_datagram(Bytes::from_static(b"x")).is_err());
    assert!(tokio::time::timeout(WAIT, d.accept()).await.unwrap().is_err());
}

#[test]
fn transport_errors_map_to_the_io_kinds_callers_match_on() {
    use std::io::ErrorKind;
    let kind = |e: Error| std::io::Error::from(e).kind();
    assert_eq!(kind(Error::Refused("x".into())), ErrorKind::PermissionDenied);
    assert_eq!(kind(Error::Unreachable("x".into())), ErrorKind::NotConnected);
    assert_eq!(kind(Error::Closed("x".into())), ErrorKind::ConnectionAborted);
    assert_eq!(commonty_transport::REFUSED, 403);
}

// A stream is its connection's: after either side closes, neither reads nor
// writes it, so nobody goes on sending into a link that is gone
#[tokio::test]
async fn closing_a_connection_breaks_its_open_streams() {
    let hub = Hub::new();
    let (a, b, _, _) = pair(&hub);
    let ours = a.dial(&b.addr(), ALPN).await.unwrap();
    let theirs = b.accept().await.unwrap();
    let mut out = ours.open().await.unwrap();
    let mut far = theirs.accept().await.unwrap();
    out.send.write_all(b"x").await.unwrap();
    let mut one = [0u8; 1];
    far.recv.read_exact(&mut one).await.unwrap();
    // a read already waiting ends too
    let waiting = tokio::spawn(async move {
        let mut one = [0u8; 1];
        out.recv.read(&mut one).await.map(|n| (n, out))
    });
    tokio::task::yield_now().await;
    theirs.close("gone");
    let got = tokio::time::timeout(WAIT, waiting).await.expect("the read ends").unwrap();
    assert!(got.is_err(), "read a stream of a closed connection");
    assert!(far.send.write_all(b"y").await.is_err(), "wrote a stream of a closed connection");
}
