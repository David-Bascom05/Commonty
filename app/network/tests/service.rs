// The program that carries the networks while Commonty is locked, as a process
// of its own (docs/design/network-locked.md, Threats): alice's tablet, a box
// on a real transport, and the app's side of the service's door.
#![cfg(target_os = "linux")]
use commonty_app_network::door::{self, Ask};
use commonty_app_network::given::{self, ABox, Given};
use commonty_app_network::service::{self, KeyAt};
use commonty_app_network::limits;
use commonty_app_network::own::{beside, Own};
use commonty_network::addr::NetId;
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper};
use commonty_network::locked::service::{Ended, Mine};
use commonty_network::net_records::{self, Records};
use commonty_network::rules::Kind;
use commonty_network::userspace::Stack;
use commonty_network::{follow_records, NetTrust, Router};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::Transport;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

#[path = "../../../core/network/tests/world/mod.rs"]
mod world;
use world::*;

const NET: u8 = 121;
const TABLET: u8 = 25;
const AS: &str = "COMMONTY_TEST_SERVICE";

// this very program again, as what `what` says
fn started(what: &str, dir: &Path) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["the_other_process", "--exact", "--nocapture"]).env(AS, what).env("COMMONTY_TEST_DIR", dir).stdin(Stdio::piped()).stdout(Stdio::piped());
    limits::hands_nothing_on(&mut c);
    c
}

#[test]
fn the_other_process() {
    let Ok(what) = std::env::var(AS) else { return };
    let dir = PathBuf::from(std::env::var("COMMONTY_TEST_DIR").unwrap());
    let own = beside(&dir.join("app")).unwrap();
    if what == "limits" {
        return within(&dir, &own);
    }
    let key = if what == "sealed" { KeyAt::Sealed } else { KeyAt::Given };
    let start = if what == "android" { service::without_the_kernel } else { service::main };
    let ended = start(&own, &dir.join("run/service.sock"), key);
    // for whoever reads why a test failed
    eprintln!("the service ended: {ended:?}");
    println!("\nended {ended:?}");
}

// what a program so limited can still do beside a full account
fn within(dir: &Path, own: &Path) {
    let app = dir.join("app");
    assert!(std::fs::read(app.join("keys/device-key.tpm")).is_ok(), "before, it could");
    limits::only(&[own]).unwrap();
    let files = ["keys/device-key.tpm", "network-records.json", "account", "new"];
    for f in files {
        let f = app.join(f);
        assert!(std::fs::read(&f).is_err() && std::fs::write(&f, b"x").is_err() && std::fs::remove_file(&f).is_err(), "{f:?}");
        assert!(std::fs::rename(&f, own.join("taken")).is_err() && std::fs::hard_link(&f, own.join("linked")).is_err());
    }
    assert!(std::fs::read_dir(&app).is_err() && std::fs::read_dir(dir).is_err() && std::fs::read_dir("/root").is_err() && std::fs::read_dir("/home").is_err());
    // a link out of its own folder, or around by this process, is no way there
    std::os::unix::fs::symlink(app.join("account"), own.join("link")).unwrap();
    assert!(std::fs::read(own.join("link")).is_err());
    assert!(std::fs::read(format!("/proc/self/root{}", app.join("account").display())).is_err());
    assert!(Command::new("/bin/true").status().is_err() && Command::new("/bin/sh").args(["-c", "true"]).status().is_err());
    // another program's memory, though it is the same user's
    let parent = std::os::unix::process::parent_id();
    assert!(std::fs::File::open(format!("/proc/{parent}/mem")).is_err());
    // its own folder, and what the system says of hosts
    std::fs::write(own.join("mine"), b"x").unwrap();
    std::fs::rename(own.join("mine"), own.join("mine2")).unwrap();
    std::fs::remove_file(own.join("mine2")).unwrap();
    assert!(std::fs::read("/etc/hosts").is_ok());
    // a program that would act for it, as the person's systemd: files' limits
    // alone let it through
    let asks = |at: &Path| {
        let mut s = std::os::unix::net::UnixStream::connect(at)?;
        let mut said = String::new();
        s.read_to_string(&mut said).map(|_| said)
    };
    let beside = dir.join("other.sock");
    assert_eq!(asks(&beside).unwrap(), "secret");
    limits::no_way_to_others().unwrap();
    let refused = |r: std::io::Result<()>| r.is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    use std::os::unix::net::{UnixDatagram, UnixStream};
    assert!(refused(asks(&beside).map(drop)));
    assert!(UnixStream::pair().is_ok() && refused(UnixDatagram::pair().map(drop)) && refused(UnixDatagram::unbound().map(drop)));
    // SAFETY: refused before it looks at its arguments; were it not, they are none
    let asked = |n: libc::c_long| refused(if unsafe { libc::syscall(n, 0, 0, 0, 0, 0) } < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    for n in [libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register, libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key] {
        assert!(asked(n), "{n}");
    }
    let internet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    std::net::TcpStream::connect(internet.local_addr().unwrap()).unwrap();
    assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_ok());
    // a thread begun after is no freer
    let f = app.join("account");
    assert!(std::thread::spawn(move || std::fs::read(f).is_err() && UnixStream::connect(beside).is_err()).join().unwrap());
    println!("\nheld");
}

// Some libraries open what they use for whoever comes after too: the TPM's does
#[test]
fn it_is_handed_nothing_the_app_has_open() {
    use std::os::fd::{AsRawFd, FromRawFd};
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret");
    std::fs::write(&secret, b"secret").unwrap();
    let f = std::fs::File::open(&secret).unwrap();
    // SAFETY: a descriptor of this test's own, its copy owned by the file made of it
    let left = unsafe { std::fs::File::from_raw_fd(libc::dup(f.as_raw_fd())) };
    let has = |c: &mut Command| {
        c.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut c = c.spawn().unwrap();
        let open = std::fs::read_dir(format!("/proc/{}/fd", c.id())).unwrap().flatten();
        let has = open.filter_map(|e| std::fs::read_link(e.path()).ok()).any(|p| p == secret);
        drop(c.stdin.take());
        c.wait().unwrap();
        has
    };
    assert!(has(&mut Command::new("cat")), "it is handed on, where nothing is done");
    assert!(!has(limits::hands_nothing_on(&mut Command::new("cat"))));
    drop(left);
}

#[test]
fn it_reaches_no_file_of_the_apps_and_starts_no_program() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir_all(app.join("keys")).unwrap();
    Own::make(&app).unwrap();
    for f in ["keys/device-key.tpm", "network-records.json", "account"] {
        std::fs::write(app.join(f), b"secret").unwrap();
    }
    let other = std::os::unix::net::UnixListener::bind(dir.path().join("other.sock")).unwrap();
    std::thread::spawn(move || {
        for s in other.incoming() {
            s.unwrap().write_all(b"secret").unwrap();
        }
    });
    let out = started("limits", dir.path()).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("\nheld"), "{out:?}");
    assert_eq!(std::fs::read(app.join("account")).unwrap(), b"secret");
}

// What the kernel saw of a folder and the folders in it: any open, read, look
// or change
struct Watched(std::fs::File);

impl Watched {
    fn over(folders: &[&Path]) -> Watched {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        assert!(fd >= 0);
        for f in folders {
            let p = std::ffi::CString::new(f.as_os_str().as_bytes()).unwrap();
            assert!(unsafe { libc::inotify_add_watch(fd, p.as_ptr(), libc::IN_ALL_EVENTS) } >= 0);
        }
        Watched(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    fn touched(&mut self) -> bool {
        self.0.read(&mut [0; 4096]).is_ok_and(|n| n > 0)
    }
}

// Where the kernel does not hold it, its own code does: on Android the app's
// files are the same app's, and may be opened
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_own_code_opens_nothing_of_the_apps_where_the_kernel_would_let_it() {
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir_all(app.join("keys")).unwrap();
    for f in ["keys/device-key.tpm", "network-records.json", "network.json", "given.json"] {
        std::fs::write(app.join(f), b"secret").unwrap();
    }
    let hers = a_box(&w, &with_key(&w)).await;
    let own = give(&w, dir.path(), vec![ABox { name: "attic".into(), at: hers.at.clone() }]);
    let mut seen = Watched::over(&[&app, &app.join("keys")]);
    std::fs::read(app.join("network.json")).unwrap();
    assert!(seen.touched() && !seen.touched(), "it is seen");

    let sock = dir.path().join("run/service.sock");
    let s = Service::start(dir.path(), "android");
    until("on her network", || door::ask(&sock, &Ask::State).is_ok_and(|v| !v.unwrap()["status"]["networks"].as_array().unwrap().is_empty())).await;
    let f = door::forward(&sock, "db.alice.internal", 5432, None).unwrap().unwrap();
    door::ask(&sock, &Ask::Unforward { local: f.local }).unwrap().unwrap();
    w.alice.keep_only(&["laptop"]);
    hers.keeper.take(&[kept::chain_record(&w.alice.chain)], now());
    assert_eq!(tokio::task::block_in_place(|| s.ended()), "Ok(Removed)");
    assert!(!seen.touched(), "from its start to its end");

    // led there by a link, by another name for the app's file, or by its start
    let secret = app.join("keys/device-key.tpm");
    type Lead = fn(&Path, &Path) -> std::io::Result<()>;
    let ways: [(&str, Lead); 2] = [("a link", |a, b| std::os::unix::fs::symlink(a, b)), ("another name", |a, b| std::fs::hard_link(a, b))];
    for (what, lead) in ways {
        for name in ["given.json", "network-records.json", "network.json", "network-key.alone", "tmp/half"] {
            let at = own.path().join(name);
            let was = std::fs::read(&at).ok();
            let _ = std::fs::remove_file(&at);
            lead(&secret, &at).unwrap();
            while seen.touched() {}
            let said = tokio::task::block_in_place(|| Service::start(dir.path(), "android").ended());
            assert!(said.contains("leads out"), "{what} as {name}: {said}");
            assert!(!seen.touched(), "{what} as {name}");
            std::fs::remove_file(&at).unwrap();
            if let Some(b) = was {
                std::fs::write(&at, b).unwrap();
            }
        }
    }
    for other in [app.clone(), own.path().join("..").join("app"), dir.path().join("app.network/../app.network")] {
        assert!(Own::open(&other).is_err(), "{other:?}");
    }
    // files come and go while it looks
    let (f, stop) = (own.path().join("tmp/passing"), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let s2 = stop.clone();
    let passing = std::thread::spawn(move || {
        while !s2.load(std::sync::atomic::Ordering::SeqCst) {
            std::fs::write(&f, b"x").unwrap();
            std::fs::remove_file(&f).unwrap();
        }
    });
    let opened = (0..3000).map(|_| Own::open(own.path()).map(drop)).find(|r| r.is_err());
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    passing.join().unwrap();
    assert!(opened.is_none(), "{opened:?}");
    for name in ["../app/network.json", "a/b", "..", ".", "", "/etc/passwd"] {
        assert!(own.file(name).is_err(), "{name}");
    }
}

// and no part of the service opens a file but by its folder's door
#[test]
fn the_services_code_has_no_other_way_to_a_file() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in ["service.rs", "door.rs", "given.rs"] {
        let text = std::fs::read_to_string(src.join(f)).unwrap();
        for way in ["fs::", "File", "OpenOptions", "libc::open", "PathBuf::from", "read_dir", "Command", "env::"] {
            assert!(!text.contains(way), "{f} has {way}");
        }
    }
}

struct ABoxOfHers {
    keeper: Arc<Keeper>,
    router: Arc<Router>,
    at: commonty_transport::NodeAddr,
}

async fn a_box(w: &World, recs: &[Vec<u8>]) -> ABoxOfHers {
    let keeper = Arc::new(w.keeper());
    keeper.take(recs, now());
    let trust = NetTrust::new();
    let mut c = Config::new(key(BOX1).to_bytes(), trust.clone());
    c.alpns = vec![commonty_network::ALPN.to_vec(), net_records::ALPN.to_vec()];
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let t = IrohTransport::bind(c).await.unwrap();
    let router = Router::new(t.clone());
    trust.set(&router);
    tokio::spawn(follow_records(keeper.clone(), router.clone()));
    let (records, r, t2) = (Records::new(keeper.clone()), router.clone(), t.clone());
    tokio::spawn(async move {
        while let Some(c) = t2.accept().await {
            if c.alpn() == net_records::ALPN {
                tokio::spawn(records.clone().answer(c));
            } else {
                r.take(c);
            }
        }
    });
    ABoxOfHers { keeper, router, at: t.addr() }
}

struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Service {
    fn start(dir: &Path, how: &str) -> Service {
        let mut c = started(how, dir).spawn().unwrap();
        c.stdin.take().unwrap().write_all(&key(NET).to_bytes()).unwrap();
        Service(c)
    }

    // what it said at its end, waited for at most 15 seconds
    fn ended(mut self) -> String {
        for _ in 0..150 {
            if self.0.try_wait().unwrap().is_some() {
                let mut s = String::new();
                self.0.stdout.take().unwrap().read_to_string(&mut s).unwrap();
                return s.lines().find_map(|l| l.strip_prefix("ended ").map(str::to_string)).unwrap_or(s);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("it goes on");
    }
}

fn give(w: &World, dir: &Path, boxes: Vec<ABox>) -> Own {
    let own = Own::make(&dir.join("app")).unwrap();
    let app = w.keeper();
    app.take(&with_key(w), now());
    Keeper::new(w.signers.clone(), Some(given::records(&own).unwrap())).take(&app.for_networks(&public(&key(NET)), now()), now());
    let mine = Mine { account: w.alice.id(), device: public(&key(TABLET)) };
    Given { mine, signers: w.signers.clone(), boxes, relays: vec![], pinned: vec![], games: Default::default() }.write(&own).unwrap();
    own
}

fn with_key(w: &World) -> Vec<Vec<u8>> {
    let mut all = w.all();
    all.push(net_key(w.alice.id(), &key(TABLET), Some(&key(NET)), now()));
    all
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

fn says(mut to: impl Write, mut from: impl Read) -> std::io::Result<Vec<u8>> {
    to.write_all(b"hello")?;
    let mut b = [0u8; 5];
    from.read_exact(&mut b)?;
    Ok(b.to_vec())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_network_and_a_forward_stay_without_the_app_and_end_when_the_device_is_removed() {
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let hers = a_box(&w, &with_key(&w)).await;
    let own = give(&w, dir.path(), vec![ABox { name: "attic".into(), at: hers.at.clone() }]);
    // her database, on the box, says back what it hears
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let by = echo.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut a, mut b) = s.split();
                let _ = tokio::io::copy(&mut a, &mut b).await;
            });
        }
    });
    until("the box's networks", || !hers.router.networks().is_empty()).await;
    let net = hers.router.networks().into_iter().find(|n| n.kind == Kind::Member && n.label == "alice").unwrap().id;
    let db = hers.router.attach(&net, "db.alice").unwrap();
    let _db = Stack::computer(hers.router.clone(), db, 5432, by).unwrap();

    let sock = dir.path().join("run/service.sock");
    let s = Service::start(dir.path(), "given");
    let ask = |a: &Ask| door::ask(&sock, a);
    let state = || ask(&Ask::State).ok().and_then(Result::ok);
    until("on her network", || state().is_some_and(|v| v["status"]["networks"].as_array().is_some_and(|n| !n.is_empty() && n.iter().all(|n| n["joined"] == "app")))).await;
    let v = state().unwrap();
    assert_eq!(v["key"].as_str(), Some(nk(&key(NET)).hex().as_str()));
    assert!(v["status"]["networks"].as_array().unwrap().iter().all(|n| n["kind"] != "org"), "{v}");
    // nothing it says holds the key
    assert!(!v.to_string().contains(&hex::encode(key(NET).to_bytes())));

    let name = v["status"]["networks"].as_array().unwrap().iter().flat_map(|n| n["nodes"].as_array().unwrap()).filter_map(|n| n["name"].as_str()).find(|n| n.starts_with("db.")).unwrap().to_string();
    tokio::task::block_in_place(|| {
        // the app's own connection, which ends with the app's side of it
        let ((from, into), _) = door::connect(&sock, &name, 5432).unwrap().unwrap();
        assert_eq!(says(into, from).unwrap(), b"hello");
        assert!(door::connect(&sock, "nobody.alice.internal", 5432).unwrap().is_err());
    });
    // a forward on the port it had in the app
    let had = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let f = door::forward(&sock, &name, 5432, Some(had)).unwrap().unwrap();
    assert_eq!(f.local, had);
    assert!(door::forward(&sock, "db.alice", 5432, None).unwrap().is_err());
    let through = || std::net::TcpStream::connect(("127.0.0.1", had)).and_then(|s| {
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        says(s.try_clone()?, s)
    });
    until("the forward", || through().is_ok_and(|b| b == b"hello")).await;
    // no request but those there are
    tokio::task::block_in_place(|| {
        let mut c = commonty_agent::ipc::connect(&sock).unwrap();
        commonty_agent::frame::write_json(&mut c, &serde_json::json!({ "do": "key" })).unwrap();
        let commonty_agent::frame::Frame::Json(b) = commonty_agent::frame::read(&mut c, 4096).unwrap() else { panic!() };
        assert!(String::from_utf8(b).unwrap().contains("no such request"));
    });

    // killed and started again: the forward is there
    drop(s);
    let s = Service::start(dir.path(), "given");
    until("the forward again", || through().is_ok_and(|b| b == b"hello")).await;

    // the tablet removed on another device while nobody is at it
    w.alice.keep_only(&["laptop"]);
    hers.keeper.take(&[kept::chain_record(&w.alice.chain)], now());
    let said = tokio::task::block_in_place(|| s.ended());
    assert_eq!(said, format!("{:?}", Ok::<_, String>(Ended::Removed)));
    assert!(through().is_err() && state().is_none());
    // and not back at the next start
    let said = tokio::task::block_in_place(|| Service::start(dir.path(), "given").ended());
    assert_eq!(said, format!("{:?}", Ok::<_, String>(Ended::Removed)));
    // what is damaged starts nothing
    std::fs::write(given::records(&own).unwrap(), b"{").unwrap();
    let said = tokio::task::block_in_place(|| Service::start(dir.path(), "given").ended());
    assert!(said.starts_with("Err(") && said.contains("records"), "{said}");
}

#[test]
fn asked_to_end_it_ends_and_a_sealed_key_is_deleted_first() {
    if std::env::var("COMMONTY_TEST_TCTI").is_err() {
        eprintln!("no COMMONTY_TEST_TCTI: not run without a software TPM");
        return;
    }
    std::env::set_var("TCTI", std::env::var("COMMONTY_TEST_TCTI").unwrap());
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let own = give(&w, dir.path(), vec![]);
    let alone = commonty_app_keystore::alone(own.path()).unwrap();
    alone.put(given::KEY, &key(NET).to_bytes()).unwrap();
    let sock = dir.path().join("run/service.sock");
    let up = || (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        door::ask(&sock, &Ask::State).is_ok()
    });
    let s = Service::start(dir.path(), "sealed");
    assert!(up());
    door::ask(&sock, &Ask::End { forget: false }).unwrap().unwrap();
    assert_eq!(s.ended(), "Ok(Unknown)");
    let s = Service::start(dir.path(), "sealed");
    assert!(up(), "its key is still there");
    door::ask(&sock, &Ask::End { forget: true }).unwrap().unwrap();
    assert!(alone.get(given::KEY).unwrap().is_none());
    s.ended();
    assert_eq!(Service::start(dir.path(), "sealed").ended(), "Ok(Over)");
}

// Bob names alice in his server's invite list: while locked nobody can ask her
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anothers_game_server_is_joined_while_locked_only_by_the_persons_yes() {
    let w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let thing = |who: &[u8; 32]| commonty_accounts_guests::game_thing(who, "arena");
    let arena = |who: [u8; 32]| {
        let p = Placement { owner: hex::encode(who), name: "arena".into(), kind: "game-server".into(), carrier: hex::encode(public(&key(BOX1))), thing: thing(&who), until: now() + 3600, seq: 1, gone: false };
        kept::Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()
    };
    let (alice, bob) = (w.alice.id(), w.bob.id());
    let invites = kept::Invites { thing: thing(&bob), version: 1, managers: vec![], invited: vec![hex::encode(alice)] };
    let mut recs = with_key(&w);
    recs.extend([arena(alice), arena(bob), kept::sign_invites(w.bob.device(), &invites).encode()]);
    let hers = a_box(&w, &recs).await;
    give(&w, dir.path(), vec![ABox { name: "attic".into(), at: hers.at.clone() }]);
    let (own_game, his) = (NetId::of("game", thing(&alice).as_bytes()), NetId::of("game", thing(&bob).as_bytes()));
    let (me, device) = (nk(&key(NET)), public(&key(TABLET)));
    let nets = hers.keeper.networks(now());
    assert!(nets.iter().any(|n| n.id == his && n.carries(&me)), "his list alone gives her a place");
    // his box is not hers to wait for, or to ask, before she says yes
    let boxes = |joined: &[_]| commonty_network::locked::mine::boxes(hers.keeper.facts(now()), joined, &alice, &device);
    assert_eq!((boxes(&nets), boxes(&[])), (Some(vec![nk(&key(BOX1))]), None));

    let sock = dir.path().join("run/service.sock");
    let _s = Service::start(dir.path(), "given");
    let on = |id: &NetId| {
        let v = door::ask(&sock, &Ask::State).ok().and_then(Result::ok);
        v.is_some_and(|v| v["status"]["networks"].as_array().is_some_and(|n| n.iter().any(|n| n["id"] == hex::encode(id.0))))
    };
    until("her own server's network", || on(&own_game)).await;
    assert!(!on(&his));
    let own = Own::make(&dir.path().join("app")).unwrap();
    let says = |games: &[NetId]| {
        let mut g = Given::read(&own).unwrap();
        g.games = games.iter().copied().collect();
        g.write(&own).unwrap();
    };
    says(&[his]);
    until("his, after her yes", || on(&his)).await;
    says(&[]);
    until("not his, once it is taken back", || !on(&his)).await;
    assert!(on(&own_game));
}

#[test]
fn what_the_app_gives_is_read_whole_or_not_at_all() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let at = commonty_transport::NodeAddr::parse(nk(&key(BOX1)), "direct=192.0.2.4:7481&relay=https://relay.example").unwrap();
    let own = give(&w, dir.path(), vec![ABox { name: "attic".into(), at: at.clone() }]);
    let g = Given::read(&own).unwrap();
    assert_eq!((g.boxes[0].at.clone(), g.mine.account, g.signers.controller), (at, w.alice.id(), w.signers.controller));
    let f = own.path().join("given.json");
    let whole = std::fs::read_to_string(&f).unwrap();
    for bad in [whole.replace("192.0.2.4", "x"), whole[..whole.len() - 1].to_string(), String::new()] {
        std::fs::write(&f, bad).unwrap();
        assert!(Given::read(&own).is_err());
    }
}
