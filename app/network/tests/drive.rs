// The change-over as the app does it (docs/design/network-locked.md, The
// change-over): alice's tablet, her box on a real transport, first of a release
// that does not know network keys, and the service as a process of its own.
#![cfg(target_os = "linux")]
use commonty_app_network::door::{self, Ask};
use commonty_app_network::drive::carrying::{self, Starts, Way};
use commonty_app_network::drive::{Drive, Turn};
use commonty_app_network::given::{ABox, Given};
use commonty_app_network::own::Own;
use commonty_app_network::Joins;
use commonty_network::addr::NetId;
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper, Rec};
use commonty_network::locked::service::Mine;
use commonty_network::net_records::{self, Records};
use commonty_network::netkey::NetKey;
use commonty_network::rules::Kind as NetKind;
use commonty_network::userspace::Stack;
use commonty_network::{follow_records, Either, NetTrust, Router};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "../../../core/network/tests/world/mod.rs"]
mod world;
use world::*;

const TABLET: u8 = 25;
const AS: &str = "COMMONTY_TEST_STARTED";

#[test]
fn the_other_process() {
    let Ok(args) = std::env::var(AS) else { return };
    let args: Vec<String> = args.split('\n').map(str::to_string).collect();
    eprintln!("the service ended: {:?}", carrying::started(&args));
}

/// This very program again, its processes ended with the test
#[derive(Clone, Default)]
struct Here(Arc<Mutex<Vec<Child>>>, Arc<AtomicBool>, Arc<AtomicBool>);

impl Starts for Here {
    fn able(&self) -> bool {
        true
    }
    // as on a phone, when the test says so
    fn one_vpn(&self) -> bool {
        self.2.load(SeqCst)
    }
    fn start(&self, folder: &Path, socket: &Path, key: Option<&[u8; 32]>) -> Result<(), String> {
        if self.1.load(SeqCst) {
            return Err("no session".into());
        }
        let args = [folder.to_str().unwrap(), socket.to_str().unwrap(), if key.is_some() { "given" } else { "sealed" }, "9.9.9"].join("\n");
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["the_other_process", "--exact", "--nocapture"]).env(AS, args).stdin(Stdio::piped()).stdout(Stdio::null());
        let mut c = commonty_app_network::limits::hands_nothing_on(&mut c).spawn().map_err(|e| e.to_string())?;
        if let Some(k) = key {
            c.stdin.take().unwrap().write_all(k).unwrap();
        }
        self.0.lock().unwrap().push(c);
        Ok(())
    }
}

impl Here {
    fn kill(&self) {
        for mut c in self.0.lock().unwrap().drain(..) {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Kills {
    fn drop(&mut self) {
        self.0.kill();
    }
}
struct Kills(Here);

struct ABoxOfHers {
    keeper: Arc<Keeper>,
    transport: Arc<IrohTransport>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    _db: Arc<Stack>,
}

impl ABoxOfHers {
    async fn gone(self) {
        for t in &self.tasks {
            t.abort();
        }
        self.transport.close().await;
    }
}

// attic, which runs her computer `db`: `newer`, it knows network keys
async fn attic(keeper: Arc<Keeper>, newer: bool, echo: std::net::SocketAddr) -> ABoxOfHers {
    let trust = NetTrust::new();
    let mut c = Config::new(key(BOX1).to_bytes(), trust.clone());
    c.alpns = vec![commonty_network::ALPN.to_vec()];
    if newer {
        c.alpns.push(net_records::ALPN.to_vec());
    }
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let t = IrohTransport::bind(c).await.unwrap();
    let router = Router::new(t.clone());
    trust.set(&router);
    let follows = tokio::spawn(follow_records(keeper.clone(), router.clone()));
    let (records, r, t2) = (Records::new(keeper.clone()), router.clone(), t.clone());
    let takes = tokio::spawn(async move {
        while let Some(c) = t2.accept().await {
            if c.alpn() == net_records::ALPN {
                tokio::spawn(records.clone().answer(c));
            } else {
                r.take(c);
            }
        }
    });
    until("the box's networks", || !router.networks().is_empty()).await;
    let net = router.networks().into_iter().find(|n| n.kind == NetKind::Member && n.label == "alice").unwrap().id;
    let db = router.attach(&net, "db.alice").unwrap();
    let _db = Stack::computer(router.clone(), db, 5432, echo).unwrap();
    ABoxOfHers { keeper, transport: t, tasks: vec![follows, takes], _db }
}

async fn says_back() -> std::net::SocketAddr {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut a, mut b) = s.split();
                let _ = tokio::io::copy(&mut a, &mut b).await;
            });
        }
    });
    at
}

/// The app on her tablet, unlocked: its transport by the device's own key
struct App {
    transport: Arc<IrohTransport>,
    router: Arc<Router>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl App {
    async fn unlocked(keeper: &Arc<Keeper>, joins: &Joins) -> App {
        let boxes = Roster::new();
        boxes.set(nk(&key(BOX1)), Peer { kind: Kind::Box, name: "attic".into(), owner: String::new() });
        let trust = NetTrust::new();
        let mut c = Config::new(key(TABLET).to_bytes(), Arc::new(Either { first: boxes, net: trust.clone() }));
        c.alpns = vec![commonty_network::ALPN.to_vec()];
        c.bind = vec!["127.0.0.1:0".parse().unwrap()];
        let t = IrohTransport::bind(c).await.unwrap();
        let router = Router::new(t.clone());
        trust.set(&router);
        let tasks = vec![tokio::spawn(router.clone().serve()), tokio::spawn(follow_records(keeper.clone(), router.clone())), tokio::spawn(joins.keep(router.clone()))];
        App { transport: t, router, tasks }
    }

    async fn locks(self, joins: &Joins, drive: &Drive) {
        drive.lock();
        for t in &self.tasks {
            t.abort();
        }
        joins.leave();
        self.transport.close().await;
    }
}

struct Hers {
    signers: commonty_network::kept::Signers,
    account: [u8; 32],
    keeper: Arc<Keeper>,
    joins: Joins,
    drive: Drive,
    known: AtomicBool,
}

impl Hers {
    // a turn, its records offered to `to`
    fn turn(&self, app: &App, at: &NodeAddr, to: Option<&Arc<Keeper>>, unlocked: bool) {
        app.router.set_hints([(at.key, at.clone())].into_iter().collect());
        let mine = Mine { account: self.account, device: public(&key(TABLET)) };
        let offer = || {
            if let (Some(to), Some(r)) = (to, self.drive.record(&self.keeper, &mine)) {
                to.take(&[r], now());
            }
        };
        let by = |m: &[u8]| ed25519_dalek::Signer::sign(&key(TABLET), m).to_bytes();
        let named = |k: &NodeKey| ABox { name: "a box".into(), at: NodeAddr::new(*k) };
        let way = Way {
            signers: self.signers.clone(),
            boxes: vec![ABox { name: "attic".into(), at: at.clone() }],
            at: &named,
            relays: vec![],
            pinned: vec![],
            transport: app.transport.clone(),
            rt: tokio::runtime::Handle::current(),
        };
        let others = vec![(public(&key(21)), "Laptop".to_string())];
        std::thread::scope(|s| {
            s.spawn(|| self.drive.turn(&Turn { mine, by: &by, keeper: &self.keeper, joins: &self.joins, others, lets_known: &|| self.known.load(SeqCst), unlocked, offer: &offer, still: &|| true, way }));
        });
    }

    fn held(&self) -> NetKey {
        self.keeper.net_key_of(&self.account, &public(&key(TABLET))).unwrap().0
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if tokio::task::block_in_place(&mut f) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("never: {what}");
}

/// A program's end of the agent's pipe: told its end, it goes
struct Pipe(std::os::unix::net::UnixStream);

impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

fn through(port: u16) -> bool {
    let said = std::net::TcpStream::connect(("127.0.0.1", port)).and_then(|mut s| {
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.write_all(b"hello")?;
        let mut b = [0u8; 5];
        s.read_exact(&mut b)?;
        Ok(b)
    });
    said.is_ok_and(|b| &b == b"hello")
}

fn hers(w: &World, dir: &Path, starts: &Here, taken: Duration) -> Hers {
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    let keeper = Arc::new(w.keeper());
    keeper.take(&w.all(), now());
    let (joins, drive) = (Joins::default(), Drive::starting(Box::new(starts.clone()), dir.join("run/service.sock"), taken));
    joins.open(&app);
    drive.open(&app);
    Hers { signers: w.signers.clone(), account: w.alice.id(), keeper, joins, drive, known: AtomicBool::new(true) }
}

fn laptop_updates(w: &World, k: &Keeper) {
    k.take(&[net_key(w.alice.id(), &key(21), None, now())], now());
}

fn socket(dir: &Path) -> PathBuf {
    dir.join("run/service.sock")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_networks_change_over_when_all_have_updated_stay_through_a_lock_and_come_back() {
    let w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let starts = Here::default();
    let _kills = Kills(starts.clone());
    let me = hers(&w, dir.path(), &starts, Duration::from_secs(20));
    let echo = says_back().await;
    let theirs = Arc::new(w.keeper());
    theirs.take(&w.all(), now());
    let b = attic(theirs, false, echo).await;
    let db = me.joins.forward("db.alice.internal", 5432).unwrap();
    let ci = me.joins.forward("ci.acme.internal", 22).unwrap();
    let app = App::unlocked(&me.keeper, &me.joins).await;

    // an older box and a laptop that has not updated: as it always was, and
    // this device says that it knows
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), true);
    let s = me.drive.shown();
    assert_eq!((s.on, s.started, s.waits), (true, false, vec!["Laptop".to_string(), "attic".into()]));
    assert_eq!(me.held().key, None);
    until("the forward, by the app", || through(db.local)).await;
    laptop_updates(&w, &me.keeper);
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    assert_eq!(me.drive.shown().waits, vec!["attic".to_string()]);

    // the box updates, and it changes over by itself
    let k = b.keeper.clone();
    b.gone().await;
    let b = attic(k, true, echo).await;
    // not before it is known whose game servers she said yes to
    me.known.store(false, SeqCst);
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    let s = me.drive.shown();
    assert!(!s.started && s.waits.is_empty() && s.why.is_none(), "{s:?}");
    me.known.store(true, SeqCst);
    // a friend's server, of those she joins
    let thing = commonty_accounts_guests::game_thing(&w.bob.id(), "arena");
    let p = Placement { owner: hex::encode(w.bob.id()), name: "arena".into(), kind: "game-server".into(), carrier: hex::encode(public(&key(BOX1))), thing: thing.clone(), until: now() + 3600, seq: 1, gone: false };
    let invites = kept::Invites { thing: thing.clone(), version: 1, managers: vec![], invited: vec![hex::encode(me.account)] };
    let his = [kept::Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode(), kept::sign_invites(w.bob.device(), &invites).encode()];
    me.keeper.take(&his, now());
    b.keeper.take(&his, now());
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    let games = || Given::read(&Own::make(&dir.path().join("app")).unwrap()).unwrap().games.into_iter().collect::<Vec<_>>();
    assert_eq!(games(), [NetId::of("game", thing.as_bytes())]);
    // after the next unlock it is not known at once, and he stays
    me.known.store(false, SeqCst);
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    assert_eq!(games(), [NetId::of("game", thing.as_bytes())]);
    me.known.store(true, SeqCst);
    let s = me.drive.shown();
    assert!(s.started && s.waits.is_empty() && s.why.is_none(), "{s:?}");
    let first = me.held();
    assert!(first.key.is_some());
    until("the forward, by the service, on the port it had", || through(db.local)).await;
    // one of an organisation stays with the app and the device's own key
    assert_eq!(me.joins.settings().forwards, vec![ci.clone()]);
    let v = tokio::task::block_in_place(|| me.drive.status(&me.joins, Some(&app.router)));
    let kinds = |stays: bool| -> Vec<String> { v["networks"].as_array().unwrap().iter().filter(|n| n["stays"].is_boolean() == stays).map(|n| n["kind"].as_str().unwrap().into()).collect() };
    assert_eq!((kinds(true), kinds(false)), (vec!["member".to_string(), "game".into()], vec!["org".to_string()]), "{v}");
    let f: Vec<(u64, bool)> = v["forwards"].as_array().unwrap().iter().map(|f| (f["local"].as_u64().unwrap(), f["stays"].is_boolean())).collect();
    assert_eq!(f, [(db.local as u64, true), (ci.local as u64, false)]);
    // a new forward goes to whoever has its network
    let tablet = public(&key(TABLET));
    let two = tokio::task::block_in_place(|| me.drive.forward(&me.joins, &me.keeper, &tablet, "db.alice.internal", 5433)).unwrap();
    assert!(!me.joins.settings().forwards.contains(&two));
    tokio::task::block_in_place(|| me.drive.unforward(&me.joins, two.local)).unwrap();

    // the app's own connection, as its SSH makes, and a lock: that ends, the
    // rest stays
    let mut mine = {
        let (ours, app_side) = std::os::unix::net::UnixStream::pair().unwrap();
        let rt = tokio::runtime::Handle::current();
        let (tx, up) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            let (me, app) = (&me, app);
            s.spawn(move || {
                let o = me.drive.connect(&me.joins, rt, "db.alice.internal", 5432).unwrap();
                tx.send(()).unwrap();
                o.carry(Box::new(app_side.try_clone().unwrap()), Box::new(Pipe(app_side)));
            });
            up.recv().unwrap();
            let mut o = &ours;
            o.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            o.write_all(b"hello").unwrap();
            let mut b = [0u8; 5];
            o.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"hello");
            tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(app.locks(&me.joins, &me.drive)));
        });
        ours
    };
    assert_eq!(mine.read(&mut [0u8; 1]).unwrap(), 0, "over at the lock");
    assert!(through(db.local) && !through(ci.local));

    // unlocked again: the same key, by a newer record, and nobody noticed
    let app = App::unlocked(&me.keeper, &me.joins).await;
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), true);
    let second = me.held();
    assert!(second.number > first.number);
    assert!(through(db.local));
    // killed: the next turn has it back, by the same key
    starts.kill();
    assert!(!through(db.local));
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    until("the forward again", || through(db.local)).await;

    // the box goes back to the release before: all as it was
    let k = b.keeper.clone();
    b.gone().await;
    let b = attic(k, false, echo).await;
    me.turn(&app, &b.transport.addr(), Some(&b.keeper), false);
    let s = me.drive.shown();
    assert!(!s.started && s.waits == ["attic"], "{s:?}");
    assert_eq!(me.held().key, None);
    assert!(door::ask(&socket(dir.path()), &Ask::State).is_err());
    let mut had = me.joins.settings().forwards;
    had.sort_by_key(|f| f.port);
    assert_eq!(had, vec![ci, db.clone()]);
    until("the forward, by the app again", || through(db.local)).await;
    app.locks(&me.joins, &me.drive).await;
    assert!(!through(db.local), "and at a lock it ends, as before");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_over_that_does_not_work_leaves_all_as_it_was_and_the_switch_ends_it_at_once() {
    let w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let starts = Here::default();
    let _kills = Kills(starts.clone());
    let echo = says_back().await;
    let theirs = Arc::new(w.keeper());
    theirs.take(&w.all(), now());
    let b = attic(theirs, true, echo).await;
    let at = b.transport.addr();
    // on a phone: the app leaves the one VPN to the service, for as long as
    // that has the networks
    starts.2.store(true, SeqCst);
    let left = |me: &Hers| me.joins.status(None)["appOnly"].as_bool().unwrap();
    // the box is not told; then the service cannot start
    for (told, no_start, why) in [(false, false, "clock"), (true, true, "no session")] {
        let dir = dir.path().join(why);
        std::fs::create_dir(&dir).unwrap();
        let me = hers(&w, &dir, &starts, Duration::from_secs(3));
        laptop_updates(&w, &me.keeper);
        let db = me.joins.forward("db.alice.internal", 5432).unwrap();
        let app = App::unlocked(&me.keeper, &me.joins).await;
        starts.1.store(no_start, SeqCst);
        me.turn(&app, &at, told.then_some(&b.keeper), true);
        let s = me.drive.shown();
        assert!(!s.started && s.why.as_ref().is_some_and(|w| w.contains(why)), "{s:?}");
        assert!(!left(&me), "the app has it, as before");
        assert_eq!((me.held().key, me.joins.settings().forwards.clone()), (None, vec![db.clone()]));
        b.keeper.take(&[me.drive.record(&me.keeper, &Mine { account: me.account, device: public(&key(TABLET)) }).unwrap()], now());
        until("the forward, by the app", || through(db.local)).await;
        app.locks(&me.joins, &me.drive).await;
    }

    // turned off while locked: over at once, the others told at the unlock
    starts.1.store(false, SeqCst);
    let me = hers(&w, dir.path(), &starts, Duration::from_secs(20));
    laptop_updates(&w, &me.keeper);
    let db = me.joins.forward("db.alice.internal", 5432).unwrap();
    let app = App::unlocked(&me.keeper, &me.joins).await;
    me.turn(&app, &at, Some(&b.keeper), true);
    until("the forward, by the service", || me.drive.up() && through(db.local)).await;
    assert!(left(&me));
    app.locks(&me.joins, &me.drive).await;
    assert!(through(db.local));
    tokio::task::block_in_place(|| me.drive.switch(false)).unwrap();
    assert!(!through(db.local) && !me.drive.up() && me.held().key.is_some());
    let app = App::unlocked(&me.keeper, &me.joins).await;
    me.turn(&app, &at, Some(&b.keeper), true);
    assert_eq!((me.held().key, me.drive.shown().on, me.drive.shown().started), (None, false, false));
    assert!(!left(&me), "an organisation's network may have it again");
    until("the forward, by the app", || through(db.local)).await;
    assert!(matches!(Rec::decode(&me.drive.record(&me.keeper, &Mine { account: me.account, device: public(&key(TABLET)) }).unwrap()), Some(Rec::NetKey { own: None, .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_while_it_changes_over_it_is_off() {
    let w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let echo = says_back().await;
    let theirs = Arc::new(w.keeper());
    theirs.take(&w.all(), now());
    let b = attic(theirs, true, echo).await;
    let at = b.transport.addr();
    // while the box is still being told, then as the service comes up, before
    // there is anything to ask to end
    for late in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let starts = Here::default();
        let _kills = Kills(starts.clone());
        let me = hers(&w, dir.path(), &starts, Duration::from_secs(20));
        laptop_updates(&w, &me.keeper);
        let db = me.joins.forward("db.alice.internal", 5432).unwrap();
        let app = App::unlocked(&me.keeper, &me.joins).await;
        let began = std::time::Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                while began.elapsed() < Duration::from_secs(15) && if late { starts.0.lock().unwrap().is_empty() } else { !me.drive.shown().started } {
                    std::thread::sleep(Duration::from_millis(1));
                }
                me.drive.switch(false).unwrap();
            });
            tokio::task::block_in_place(|| me.turn(&app, &at, late.then_some(&b.keeper), true));
        });
        assert!(began.elapsed() < Duration::from_secs(15), "not waited for");
        let s = me.drive.shown();
        assert!(!s.on && !s.started, "{s:?}");
        assert_eq!(starts.0.lock().unwrap().is_empty(), !late);
        assert!(door::ask(&socket(dir.path()), &Ask::State).is_err(), "no service left");
        assert_eq!(me.held().key, None);
        assert_eq!(me.joins.settings().forwards, vec![db]);
        app.locks(&me.joins, &me.drive).await;
    }
}
