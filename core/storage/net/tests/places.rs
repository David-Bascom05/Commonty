// Many requests at once to one box over the transport, the box's own accept
// loop answering them: all are answered, the one somebody waits for among the
// first, and a box that cannot be reached holds nobody up in turn.
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage_net::disks::Handle;
use commonty_storage_net::link::{self, Link};
use commonty_storage_net::relay_budget::{self, background};
use commonty_storage_net::remote::{Latency, RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::Request;
use commonty_transport::{mem, Conn, Error, Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::SigningKey;
use futures_util::future::BoxFuture;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::time::{Duration, Instant};

// what is asked while the box is told to hold it, and when each was signed
#[derive(Default)]
struct Held {
    on: bool,
    signed: Vec<u64>,
}

// a box whose disk takes a while, counting what it works on at once
struct Slow {
    server: PieceServer,
    now: AtomicUsize,
    most: AtomicUsize,
    held: Mutex<Held>,
    changed: Condvar,
}

fn clock() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

impl Handle for Slow {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        let n = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(n, Ordering::SeqCst);
        let mut held = self.held.lock().unwrap();
        held.signed.push(Request::open(frame).unwrap().0.time);
        self.changed.notify_all();
        drop(self.changed.wait_while(held, |h| h.on).unwrap());
        std::thread::sleep(Duration::from_millis(40));
        let a = self.server.handle(frame);
        self.now.fetch_sub(1, Ordering::SeqCst);
        a
    }
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

struct World {
    _dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    slow: Arc<Slow>,
    link: Arc<Link>,
    owner: String,
}

fn world() -> World {
    relay_budget::init(relay_budget::DEVICE);
    let dir = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (me, boxed) = (key(5).verifying_key().to_bytes(), key(9).verifying_key().to_bytes());
    let owner = hex::encode(me);
    let disk = Arc::new(DirStore::create(&dir.path().join("disk")).unwrap());
    let server = PieceServer::new(disk, key(9), &[me], &[], &[], 1 << 30);
    let slow = Arc::new(Slow { server, now: AtomicUsize::new(0), most: AtomicUsize::new(0), held: Mutex::default(), changed: Condvar::new() });
    let roster = Roster::new();
    for (k, kind) in [(me, Kind::Device), (boxed, Kind::Box)] {
        roster.set(NodeKey(k), Peer { kind, name: String::new(), owner: String::new() });
    }
    let hub = mem::Hub::new();
    let at_box = hub.node(NodeKey(boxed), roster.clone(), vec![link::ALPN.to_vec()]);
    rt.spawn(link::serve(at_box, slow.clone()));
    let link = Link::new(rt.handle().clone());
    link.set(hub.node(NodeKey(me), roster, vec![]));
    World { _dir: dir, rt, slow, link, owner }
}

fn store(link: &Arc<Link>) -> RemoteStore {
    let boxed = key(9).verifying_key().to_bytes();
    RemoteStore::new(boxed, Arc::new(key(5)), vec![Route::Net(NodeAddr::new(NodeKey(boxed)))]).with_link(link.clone())
}

#[test]
fn many_reads_of_one_box_all_come_and_the_awaited_one_first() {
    let w = world();
    let s = store(&w.link);
    let name = |n: &str| format!("o/{}/index/{n}", w.owner);
    let large = vec![7u8; 1 << 20];
    s.put(&name("large"), &large).unwrap();
    s.put(&name("small"), b"small").unwrap();
    let came = Mutex::new(Vec::new());
    std::thread::scope(|t| {
        for i in 0..24 {
            let (s, came, name, large) = (&s, &came, name("large"), &large);
            t.spawn(move || {
                let read = || s.get_range(&name, 0, 1 << 20);
                let got = if i < 12 { background(read) } else { read() };
                assert_eq!(got.unwrap(), *large);
                came.lock().unwrap().push(if i < 12 { "background" } else { "large" });
            });
        }
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(s.get_range(&name("small"), 0, 5).unwrap(), b"small");
        came.lock().unwrap().push("small");
    });
    let came = came.into_inner().unwrap();
    assert_eq!(came.len(), 25);
    let before = came.iter().position(|c| *c == "small").unwrap();
    assert!(before <= 7, "{before} went before it: {came:?}");
    assert!(w.slow.most.load(Ordering::SeqCst) <= 2);
    drop(w.rt);
}

// both places taken until the box lets go: whoever waits signs when its turn
// has come, and the wait is no part of how far away the box seems. Compared
// with the moment of letting go, so a slow machine changes nothing
#[test]
fn a_request_is_signed_when_its_turn_has_come() {
    let w = world();
    let seen = Arc::new(Latency::default());
    let (s, waits) = (store(&w.link), store(&w.link).measured(3, seen.clone()));
    let name = format!("o/{}/index/small", w.owner);
    s.put(&name, b"small").unwrap();
    *w.slow.held.lock().unwrap() = Held { on: true, signed: vec![] };
    let asks = Barrier::new(2);
    let (let_go, at, answered) = std::thread::scope(|t| {
        for _ in 0..2 {
            t.spawn(|| s.get_range(&name, 0, 5).unwrap());
        }
        let held = w.slow.held.lock().unwrap();
        drop(w.slow.changed.wait_while(held, |h| h.signed.len() < 2).unwrap());
        let third = t.spawn(|| {
            asks.wait();
            waits.get_range(&name, 0, 5).unwrap();
            Instant::now()
        });
        asks.wait();
        // time for a request signed too early to show it: its clock counts seconds
        std::thread::sleep(Duration::from_secs(3));
        let mut held = w.slow.held.lock().unwrap();
        let (let_go, at, came) = (Instant::now(), clock(), held.signed.len());
        held.on = false;
        drop(held);
        w.slow.changed.notify_all();
        assert_eq!(came, 2, "a third came while both places were taken");
        (let_go, at, third.join().unwrap())
    });
    let signed = w.slow.held.lock().unwrap().signed.clone();
    assert!(signed.len() > 2 && signed[2..].iter().all(|s| *s >= at), "let go at {at}, signed at {signed:?}");
    let far = Duration::from_micros(seen.get(3).unwrap());
    assert!(far <= answered - let_go, "{far:?} away, answered {:?} after it was let go", answered - let_go);
}

// a way out on which nothing is ever answered
struct Nowhere(Arc<mem::MemTransport>);

impl Transport for Nowhere {
    fn key(&self) -> NodeKey {
        self.0.key()
    }
    fn addr(&self) -> NodeAddr {
        self.0.addr()
    }
    fn dial<'a>(&'a self, _: &'a NodeAddr, _: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>> {
        Box::pin(std::future::pending())
    }
    fn accept(&self) -> BoxFuture<'_, Option<Conn>> {
        self.0.accept()
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        self.0.close()
    }
}

// two dials of 10 s each, as one request alone: not once for every two
#[test]
fn a_box_that_cannot_be_reached_holds_nobody_up_in_turn() {
    relay_budget::init(relay_budget::DEVICE);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let link = Link::new(rt.handle().clone());
    link.set(Arc::new(Nowhere(mem::Hub::new().node(NodeKey([1; 32]), Roster::new(), vec![]))));
    let s = store(&link);
    let began = Instant::now();
    std::thread::scope(|t| {
        for _ in 0..12 {
            t.spawn(|| s.get_range("index/x", 0, 5).unwrap_err());
        }
    });
    assert!(began.elapsed() < Duration::from_secs(24), "{:?}", began.elapsed());
}
