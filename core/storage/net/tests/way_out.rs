// Internet through home from the owner's device to a site and back
// (docs/design/network-way-out.md): real records, the box's own answer and
// its way-out program over the in-process transport. The internet is one
// port of this machine, which the program is led to instead.
#![cfg(target_os = "linux")]

#[path = "support/members.rs"]
mod members;
use bytes::Bytes;
use commonty_network::kept::Keeper;
use commonty_network::out::{link, DEVICE, MOST_DEVICES, SAY};
use commonty_network::{netkey, packet, NetTrust};
use commonty_storage_net::way_out::{program, Trusts, WayOut};
use commonty_transport::mem::Hub;
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Peer, Transport, Trust};
use ed25519_dalek::Signer;
use futures_util::future::BoxFuture;
use members::{key, now, public, world, Person, World};
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::net::{UdpSocket, UnixListener};
use tokio::sync::mpsc;

const BOX: u8 = 50;
const HOME: &str = "81.2.69.142";

struct Fleet {
    w: World,
    dir: tempfile::TempDir,
    hub: Arc<Hub>,
    keeper: Arc<Keeper>,
    out: Arc<WayOut>,
    told: Arc<Mutex<Option<program::Home>>>,
}

fn owned_by(dir: &Path, p: &Person) {
    std::fs::write(dir.join("owner.json"), json!({ "space": hex::encode(p.chain.owner) }).to_string()).unwrap();
}

async fn fleet() -> Fleet {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    owned_by(dir.path(), &w.alice);
    let keeper = Arc::new(Keeper::new(w.signers.clone(), Some(dir.path().join("network-records.json"))));
    keeper.take(&w.records, now());

    // a site that says back what it hears
    let site = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let at = site.local_addr().unwrap();
    tokio::spawn(async move {
        let mut b = vec![0; 2000];
        while let Ok((n, from)) = site.recv_from(&mut b).await {
            site.send_to(&b[..n], from).await.unwrap();
        }
    });
    let told: Arc<Mutex<Option<program::Home>>> = Default::default();
    let t = told.clone();
    let sock = UnixListener::bind(dir.path().join("sock")).unwrap();
    tokio::spawn(program::serve(sock, move |home| {
        *t.lock().unwrap() = Some(home.clone());
        // where it may go is the program's own answer
        let may = program::reach(home, Vec::new);
        Arc::new(move |a| may(a).map(|_| at))
    }));

    let hub = Hub::new();
    // the box carries nothing of hers: only the way out lets her devices in
    let way = Arc::new(OnceLock::new());
    let t = hub.node(NodeKey([BOX; 32]), Arc::new(Trusts { others: NetTrust::new(), way: way.clone() }), vec![link::ALPN.to_vec(), SAY.to_vec()]);
    let home: IpAddr = HOME.parse().unwrap();
    let out = WayOut::new(dir.path().join("sock"), dir.path().join("owner.json"), dir.path().join("way-out.json"), keeper.clone(), Arc::new(move || vec![home]));
    let _ = way.set(out.clone());
    let o = out.clone();
    tokio::spawn(async move {
        while let Some(c) = t.accept().await {
            tokio::spawn(o.clone().answer(c));
        }
    });
    Fleet { w, dir, hub, keeper, out, told }
}

struct Device {
    conn: Conn,
    to: mpsc::Sender<Bytes>,
    from: mpsc::Receiver<Bytes>,
}

impl Fleet {
    fn ask(&self, k: u8, ask: Value) -> Result<Value, String> {
        self.out.one(ask.to_string().as_bytes(), &NodeKey(public(&key(k))))
    }

    // a key the box lets in for something else: another member's
    async fn stranger(&self, k: u8) -> Device {
        let all = || Arc::new(Everybody);
        let (b, t) = (self.hub.node(NodeKey([BOX + 1; 32]), all(), vec![link::ALPN.to_vec()]), self.hub.node(NodeKey(public(&key(k))), all(), vec![]));
        let o = self.out.clone();
        tokio::spawn(async move { o.answer(b.accept().await.unwrap()).await });
        Device::over(t.dial(&NodeAddr::new(NodeKey([BOX + 1; 32])), link::ALPN).await.unwrap())
    }

    async fn tries(&self, k: u8) -> Option<Device> {
        let t = self.hub.node(NodeKey(public(&key(k))), Arc::new(Everybody), vec![]);
        t.dial(&NodeAddr::new(NodeKey([BOX; 32])), link::ALPN).await.ok().map(Device::over)
    }

    async fn dial(&self, k: u8) -> Device {
        self.tries(k).await.expect("let in")
    }
}

struct Everybody;
impl Trust for Everybody {
    fn check<'a>(&'a self, _: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async { Some(Peer { kind: Kind::Device, name: "x".into(), owner: String::new() }) })
    }
}

impl Device {
    fn over(conn: Conn) -> Device {
        let ((to, rx), (tx, from)) = (mpsc::channel(64), mpsc::channel(64));
        tokio::spawn(link::carry(conn.clone(), rx, tx));
        Device { conn, to, from }
    }

    async fn says(&mut self, at: &str, b: &[u8]) -> Option<Vec<u8>> {
        let at: SocketAddr = at.parse().unwrap();
        let p = packet::make_udp(DEVICE.v4.into(), 40000, at.ip(), at.port(), b).unwrap();
        self.to.send(p.into()).await.ok()?;
        let p = tokio::time::timeout(Duration::from_secs(2), self.from.recv()).await.ok()??;
        Some(packet::udp(&p).unwrap().2.to_vec())
    }

    async fn ended(&self, within: u64) -> bool {
        tokio::time::timeout(Duration::from_secs(within), self.conn.closed()).await.is_ok()
    }
}

const SITE: &str = "93.184.215.14:443";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_carried_until_the_owner_allows_it_and_nothing_after() {
    let f = fleet().await;
    assert_eq!(f.ask(21, json!({ "do": "state" })).unwrap(), json!({ "on": false, "devices": 0, "today": 0 }));
    assert!(f.tries(21).await.is_none());

    f.ask(25, json!({ "do": "allow", "on": true })).unwrap();
    let mut laptop = f.dial(21).await;
    assert_eq!(laptop.says(SITE, b"hello").await.unwrap(), b"hello");
    let s = f.ask(21, json!({ "do": "state" })).unwrap();
    assert!(s["devices"] == 1 && s["today"].as_u64().unwrap() >= 2 * 33, "{s}");
    // its home from outside, its home, and mail
    for a in [format!("{HOME}:443"), "192.168.1.1:80".into(), "93.184.215.14:25".into()] {
        assert_eq!(laptop.says(&a, b"hello").await, None, "{a}");
    }
    assert_eq!(*f.told.lock().unwrap().as_ref().unwrap().read().unwrap(), [HOME.parse::<IpAddr>().unwrap()]);
    // the same device again, as after a change of network: the old one ends
    let mut again = f.dial(21).await;
    assert_eq!(again.says(SITE, b"on").await.unwrap(), b"on");
    assert!(laptop.ended(5).await);
    assert_eq!(f.ask(21, json!({ "do": "state" })).unwrap()["devices"], 1);

    f.ask(21, json!({ "do": "allow", "on": false })).unwrap();
    assert!(again.ended(5).await);
    assert!(f.tries(21).await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owners_own_devices_use_it_and_a_locked_one_changes_nothing() {
    let mut f = fleet().await;
    for ask in [json!({ "do": "state" }), json!({ "do": "allow", "on": true })] {
        assert_eq!(f.ask(22, ask), Err("not your box".into()), "another member");
    }
    f.ask(21, json!({ "do": "allow", "on": true })).unwrap();
    // the phone is locked, and speaks by its network key
    let net = key(121);
    let phone = netkey::sign(f.w.alice.id(), public(&key(25)), |m| key(25).sign(m).to_bytes(), Some(&net), now()).encode();
    assert!(f.keeper.take(&[phone], now()).1.is_empty());
    let mut locked = f.dial(121).await;
    assert_eq!(locked.says(SITE, b"hello").await.unwrap(), b"hello");
    assert_eq!(f.ask(121, json!({ "do": "allow", "on": false })), Err("not your box".into()));
    // another member's device, dialing as if the box knew it
    assert!(f.tries(22).await.is_none());
    assert!(f.stranger(22).await.ended(5).await);

    // removed: it ends by itself, though nobody switched anything
    let mut laptop = f.dial(21).await;
    assert!(laptop.says(SITE, b"hello").await.is_some());
    let chain = f.w.alice.only(&[("laptop", 21)]);
    f.keeper.take(&[chain], now());
    assert!(locked.ended(5).await);
    // and what the phone or the laptop said of the box stands
    assert!(laptop.says(SITE, b"on").await.is_some());

    // the box changes hands: it carries nobody until its new owner says so
    owned_by(f.dir.path(), &f.w.bob);
    assert!(laptop.ended(5).await);
    assert_eq!(f.ask(22, json!({ "do": "state" })).unwrap()["on"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_device_too_many_is_refused_and_none_that_uses_it_is_cut() {
    let mut f = fleet().await;
    let ks: Vec<u8> = (30..=30 + MOST_DEVICES as u8).collect();
    let names: Vec<String> = ks.iter().map(|k| format!("d{k}")).collect();
    let chain = f.w.alice.only(&names.iter().map(String::as_str).zip(ks.iter().copied()).collect::<Vec<_>>());
    f.keeper.take(&[chain], now());
    f.ask(30, json!({ "do": "allow", "on": true })).unwrap();
    let mut all = vec![];
    for k in &ks[..MOST_DEVICES] {
        let mut d = f.dial(*k).await;
        assert!(d.says(SITE, b"in").await.is_some());
        all.push(d);
    }
    assert!(f.dial(ks[MOST_DEVICES]).await.ended(5).await);
    for d in &mut all {
        assert_eq!(d.says(SITE, b"on").await.unwrap(), b"on");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_that_does_not_read_is_no() {
    let f = fleet().await;
    f.ask(21, json!({ "do": "allow", "on": true })).unwrap();
    let file = f.dir.path().join("way-out.json");
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(f.ask(21, json!({ "do": "state" })).unwrap()["on"], false);
    f.ask(21, json!({ "do": "allow", "on": true })).unwrap();
    assert_eq!(f.ask(21, json!({ "do": "state" })).unwrap()["on"], true);
}
