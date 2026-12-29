//! What the device's end-to-end tests and its services' share (feature
//! `testing`, on for tests only): the users service on this machine over
//! HTTP, the `commonty` command making the fleet's first invite, devices
//! whose key stores are files, one security key plugged into each in turn.
//!
//! The command is found at COMMONTY_CLI, else beside the test's binary
//! (`cargo build -p commonty` first).
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::transport::{Http, Transport};
use commonty_accounts_core::log::Key;
use commonty_app_authn::{Authenticator, Fake, Unlocked};
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use zeroize::Zeroizing;

pub const PIN: &str = "654321";

/// What a phone's picker gives, of these bytes
pub fn gave(name: &str, bytes: &[u8]) -> commonty_shared_take::picked::Picked {
    use std::io::{Seek, Write};
    let mut f = tempfile::tempfile().unwrap();
    f.write_all(bytes).unwrap();
    commonty_shared_take::picked::Picked::new(name.into(), Some(bytes.len() as u64), 0, move || {
        let mut f = f.try_clone()?;
        f.rewind()?;
        Ok(f)
    })
}

pub fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

// one key, plugged into one device after another
pub struct Plugged(pub Arc<Fake>);

impl Authenticator for Plugged {
    fn way(&self) -> &'static str {
        self.0.way()
    }
    fn available(&self) -> bool {
        self.0.available()
    }
    fn enroll(&self, user: &[u8], name: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.enroll(user, name, salt, pin)
    }
    fn unlock_at(&self, rp: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.unlock_at(rp, salt, pin)
    }
}

pub struct World {
    pub tmp: tempfile::TempDir,
    pub url: String,
    pub owner: Key,
    pub admins: Vec<String>,
    pub boxes: Vec<BoxRec>,
    pub key: Arc<Fake>,
}

impl World {
    pub fn device(&self, name: &str) -> Device {
        self.device_over(name, Arc::new(Http::new(&self.url)))
    }

    /// A device that reaches the users service through `transport`
    pub fn device_over(&self, name: &str, transport: Arc<dyn Transport>) -> Device {
        self.made(name, transport, None, None)
    }

    /// The same, asking `users_url` whether the users service answers
    pub fn device_asking(&self, name: &str, transport: Arc<dyn Transport>, users_url: Option<String>) -> Device {
        self.made(name, transport, None, users_url)
    }

    /// A device that pins the users service's names key, as a fleet's devices
    /// do: it takes the service's word on which record is current
    pub fn device_pinning(&self, name: &str, names_key: Key) -> Device {
        self.made(name, Arc::new(Http::new(&self.url)), Some(names_key), None)
    }

    fn made(&self, name: &str, transport: Arc<dyn Transport>, names_key: Option<Key>, users_url: Option<String>) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport,
                owner: Some(self.owner),
                admins: self.admins.clone(),
                boxes: self.boxes.clone(),
                mail_url: None,
                mail_keys: vec![],
                names_key,
                users_url,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            Some(Box::new(Plugged(self.key.clone()))),
            None,
        )
    }
}

/// A device set up on its own under `PIN`, reaching nothing: one from before
/// per-device keys, which the first unlock sets up
pub fn alone(dir: &Path) -> Device {
    use commonty_storage::client::Client;
    let storage = dir.join(crate::device::STORAGE);
    let keys = commonty_storage::keys::Keys::generate().unwrap();
    let mut c = Client::create(&storage, "phone", keys.clone()).unwrap();
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = std::fs::remove_file(storage.join(f));
    }
    std::fs::write(storage.join("key"), keys.master()).unwrap();
    again(dir)
}

/// `device` as it is once the new stored form is agreed on, or before
/// (files.rs, ARRANGES)
pub fn arranging(device: &Device, on: bool) {
    device.arranges.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `device` as it is once files may go into a shared space, or before
/// (shared.rs, SPACE_WRITES)
pub fn space_writing(device: &Device, on: bool) {
    device.space_writes.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A text another device typed under `name` meanwhile, as a sync brings it: an
/// app's `saves` shows it among `others`. Unlocked only
pub fn typed_elsewhere(device: &Device, name: &str, text: &[u8]) {
    // not `with_client_mut`: that is a person's change, which gives storage first
    // what waits here
    device.with_client_mut_bg(|c| c.put_on(name, text, None).map(drop).map_err(|e| e.to_string())).unwrap();
}

/// The device of `dir` as a new start of the app finds it
pub fn again(dir: &Path) -> Device {
    let mut cfg = Config::from_fleet();
    cfg.storage_url = None;
    cfg.storage_key = None;
    Device::with_parts(dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

/// `reads` in a folder that app-v0.14 and this version worked in, one after
/// the other (tests/data/between/made.md)
pub fn between(reads: impl FnOnce(&Device)) {
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/between/data"), tmp.path());
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    reads(&d);
}

/// The disk `d` is on, with room as `faults` says: for the storage client and
/// for the saves. The same `faults` each time; one disarmed has room
pub fn disk(d: &Device, faults: &Arc<commonty_storage::boxes::Faults>) {
    d.with_client_mut(|c| {
        c.faults = Some(faults.clone());
        Ok(())
    })
    .unwrap();
    assert!(Arc::ptr_eq(crate::saves::folder(&d.storage_dir()).faults.get_or_init(|| faults.clone()), faults));
}

/// A change an app makes: Ok when it is told that it is kept
pub type Change<'a> = &'a (dyn Fn(&Device) -> Result<(), String> + Sync);

/// `change` made by an app that ends at each step it takes, one after the
/// other: those to this device's disk, of the save and of the storage client,
/// and those of its box. Started again, `shows` says what it did after the
/// change, or, when the app was not told that it is kept, what it did before;
/// and the same after a sync, after one more start, and with nothing left of
/// the saves' own folder. `before` makes what the change is made to.
pub fn ended_at_every_step(before: &dyn Fn(&Device), change: Change, shows: &(dyn Fn(&Device) -> String + Sync)) {
    use commonty_storage::boxes::{DirStore, Faults};
    let open = |dir: &Path, faults: Option<&Arc<Faults>>| {
        let d = again(&dir.join("laptop"));
        d.unlock(Some(PIN)).unwrap();
        let store = DirStore::open(&dir.join("box")).unwrap();
        let store = Arc::new(match faults {
            Some(f) => store.with_faults(f.clone()),
            None => store,
        });
        d.with_client_mut(|c| {
            c.faults = faults.cloned();
            c.attach(PLACE, "r", "h", "box", store);
            Ok(())
        })
        .unwrap();
        if let Some(f) = faults {
            assert!(crate::saves::folder(&d.storage_dir()).faults.set(f.clone()).is_ok());
        }
        d
    };
    let sync = |d: &Device| {
        d.with_client_mut(|c| {
            let saves = crate::saves::folder(&d.storage_dir());
            saves.give(c, true);
            c.sync().map_err(|e| e.to_string())?;
            // what the box has now is let go here
            saves.give(c, true);
            Ok(())
        })
    };
    // ended: nothing more is written, and a new start finds the disk as it is
    let end = |d: Device, dir: &Path| {
        let tmp = tempfile::tempdir().unwrap();
        copy_dir(dir, tmp.path());
        // what it still does is done in the folder nobody opens again; its memory is let go, for there are thousands of these
        d.lock(commonty_app_core::lock::Why::Asked);
        drop(d);
        for f in ["lock", "lock.who"] {
            let _ = std::fs::remove_file(tmp.path().join("laptop").join(crate::device::STORAGE).join(f));
        }
        tmp
    };
    let start = tempfile::tempdir().unwrap();
    DirStore::create(&start.path().join("box")).unwrap();
    drop(alone(&start.path().join("laptop")));
    let d = open(start.path(), None);
    before(&d);
    sync(&d).unwrap();
    let old = shows(&d);
    let start = end(d, start.path());

    let one = |steps: u64| -> bool {
        let tmp = tempfile::tempdir().unwrap();
        copy_dir(start.path(), tmp.path());
        let faults = Arc::new(Faults::default());
        let d = open(tmp.path(), Some(&faults));
        faults.crash_after(steps);
        let told = change(&d);
        let now = (!faults.crashed()).then(|| shows(&d));
        let _ = sync(&d);
        let ended = faults.crashed();
        let after = end(d, tmp.path());
        let d = open(after.path(), None);
        let first = shows(&d);
        if let Some(now) = &now {
            assert_eq!(*now, first, "ended at step {steps}: it showed the first");
        }
        if told.is_ok() {
            assert_ne!(first, old, "ended at step {steps}: told that it is kept");
        }
        sync(&d).unwrap();
        assert_eq!(shows(&d), first, "ended at step {steps}, synced after");
        let twice: Vec<_> = d.with_client(|c| Ok(c.list().into_iter().filter(|l| l.conflict || c.heads_of(&l.path).len() != 1).map(|l| l.path).collect())).unwrap();
        assert_eq!(twice, Vec::<String>::new(), "ended at step {steps}: there twice");
        assert_eq!(d.saves_waiting(), [], "ended at step {steps}");
        let last = end(d, after.path());
        let _ = std::fs::remove_dir_all(last.path().join("laptop").join(crate::device::STORAGE).join(crate::saves::FOLDER));
        let d = open(last.path(), None);
        assert_eq!(shows(&d), first, "ended at step {steps}, in storage");
        assert!(ended || told.is_ok(), "nothing ended it: {told:?}");
        ended
    };
    // four at once; the first to run to its end is past the last step
    let (next, done) = (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicBool::new(false));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                use std::sync::atomic::Ordering::SeqCst;
                while !done.load(SeqCst) {
                    if !one(next.fetch_add(1, SeqCst)) {
                        done.store(true, SeqCst);
                    }
                }
            });
        }
    });
    let steps = next.into_inner();
    assert!(steps > 10, "{steps} steps only: it reached no box");
    eprintln!("ended at each of {steps} steps");
}

/// As `again`, with a users service that says the time `ahead` seconds from
/// this device's clock; it does not answer while `ahead` is None
pub fn told_the_time(dir: &Path, ahead: std::sync::Arc<std::sync::Mutex<Option<i64>>>) -> Device {
    use commonty_accounts::transport::{Answer, Transport};
    struct Says(std::sync::Arc<std::sync::Mutex<Option<i64>>>);
    impl Transport for Says {
        fn call(&self, _: &str, path: &str, _: &[u8]) -> Result<Answer, String> {
            let ahead = self.0.lock().unwrap().filter(|_| path == "/v1/info").ok_or("no answer")?;
            let now = crate::device::now().checked_add_signed(ahead).unwrap();
            Ok(Answer { status: 200, body: serde_json::json!({ "owner": hex::encode([7; 32]), "now": now }).to_string().into_bytes() })
        }
    }
    let mut cfg = Config::from_fleet();
    cfg.storage_url = None;
    cfg.storage_key = None;
    cfg.owner = Some([7; 32]);
    cfg.transport = std::sync::Arc::new(Says(ahead));
    Device::with_parts(dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None)
}

pub fn cli() -> PathBuf {
    if let Some(p) = std::env::var_os("COMMONTY_CLI") {
        return PathBuf::from(p);
    }
    // target/debug/commonty, above this test wherever cargo put it
    // (target/debug/deps/, or target/debug/build/<crate>/<hash>/out/ in newer cargo)
    let me = std::env::current_exe().unwrap();
    me.ancestors()
        .skip(1)
        .map(|dir| dir.join("commonty"))
        .find(|p| p.is_file())
        .expect("the e2e tests run the commonty command: build it once before them, as .github/app-build.sh does (cargo build --profile test -p commonty --bins), or set COMMONTY_CLI")
}

pub fn commonty(repo: &Path, url: &str, key: &Path, args: &[&str]) -> String {
    let out = Command::new(cli())
        .args(args)
        .args(["--repo", repo.to_str().unwrap(), "--url", url, "--key", key.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "commonty {args:?}: {text}");
    text
}

// the groups of a shown recovery key a step asks back, typed
pub fn typed_groups(shown: &commonty_app_core::commands::Step) -> Zeroizing<String> {
    let key = shown.recovery.clone().unwrap();
    let groups: Vec<&str> = key.split('-').skip(1).collect();
    Zeroizing::new(shown.check.clone().unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" "))
}

pub fn ssh_key(dir: &Path) -> (PathBuf, String) {
    let key = dir.join("admin");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "admin", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success());
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    (key, public.trim().to_string())
}

// `commonty account first-invite`: the admin key signs an invite for the fleet's key
pub fn first_invite(u: &commonty_accounts::Users, admin: &Path, invitee: Key) {
    let st = u.state().unwrap();
    let act = commonty_accounts_worker::wire::Act::Names(commonty_accounts_core::log::Entry { signer: u.owner(), seq: commonty_accounts::Users::next_names_seq(&st, &u.owner()), action: commonty_accounts_core::log::Action::Invite(invitee), at: 0 });
    let mut sign = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-q", "-n", commonty_accounts_worker::wire::SSH_NAMESPACE, "-f"])
        .arg(admin)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut sign.stdin.take().unwrap(), &u.admin_bytes(&act)).unwrap();
    let out = sign.wait_with_output().unwrap();
    assert!(out.status.success());
    u.submit(vec![u.admin_signed(&act, String::from_utf8(out.stdout).unwrap())], serde_json::json!({})).unwrap();
}

// a box as the end-to-end tests of shared saves and mail run one
#[derive(Clone, Copy)]
pub enum Kind {
    /// a box of 0.46: a call it does not know is answered "bad request"
    V046,
    /// with the retention service, as os/services/storage runs a box
    Retaining,
    /// without one
    Plain,
}

/// `boss` takes `who` into the record by `op`, the way it goes with a users
/// service that wants everybody's own yes: invited, accepted, made
pub fn comes_in(boss: &Device, who: &Device, record: &Key, op: &serde_json::Value) {
    let of = |d: &Device| (d.account_key().unwrap(), d.with_client(|c| Ok(c.device_key())).unwrap());
    let ((b, kb), (w, kw)) = (of(boss), of(who));
    let (kb, kw) = (crate::signin::Speak(kb.as_ref()), crate::signin::Speak(kw.as_ref()));
    boss.users().unwrap().comes_in(record, (&b, &kb), (&w, &kw), op).unwrap();
}

/// A box of its own on the loopback network, taking `owner`'s account and
/// gating shared spaces by the users service at `gate`; its spec
#[cfg(unix)]
/// The room on the disk of the box served in `dir`, for `serve_box`
pub fn box_disk(dir: &Path) -> std::sync::Arc<commonty_storage::boxes::Faults> {
    static DISKS: std::sync::Mutex<std::collections::BTreeMap<PathBuf, std::sync::Arc<commonty_storage::boxes::Faults>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
    DISKS.lock().unwrap().entry(dir.to_path_buf()).or_default().clone()
}

pub fn serve_box(rt: &tokio::runtime::Runtime, dir: &Path, kind: Kind, owner: Key, gate: commonty_storage_net::shared::SharedGate, key: ed25519_dalek::SigningKey) -> String {
    use commonty_storage::boxes::DirStore;
    use commonty_storage_net::remote::{spec, Route};
    use std::sync::Arc;
    let old = matches!(kind, Kind::V046);
    let store = match kind {
        Kind::Retaining => {
            let authority = Arc::new(DirStore::create_local(dir).unwrap());
            let socket = dir.with_extension("sock");
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            std::thread::spawn(move || {
                commonty_storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))]).unwrap()
            });
            DirStore::remote(dir, &socket, 0)
        }
        Kind::Plain | Kind::V046 => DirStore::create(dir).unwrap().with_faults(box_disk(dir)),
    };
    let server = Arc::new(commonty_storage_net::server::PieceServer::new(Arc::new(store), key.clone(), &[owner], &[], &[], 1 << 30).with_shared(Arc::new(gate)));
    let server: Arc<dyn commonty_storage_net::disks::Handle> = if old { Arc::new(OldBox(server)) } else { server };
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    // its own connections, as each box has, not the process's
    rt.spawn(commonty_storage_net::service::direct_with(listener, server, key.clone(), commonty_storage_net::resource::per_server()));
    spec(&key.verifying_key().to_bytes(), &[Route::Direct(format!("http://{addr}"))])
}

pub use commonty_storage_net::config::place_id;

pub fn box_gate(me: Key, owner: Key, names_key: Key, users_url: &str) -> commonty_storage_net::shared::SharedGate {
    commonty_storage_net::shared::SharedGate::new(me, owner, names_key, std::sync::Arc::new(commonty_accounts::transport::Http::new(users_url))).remembering_for(0)
}

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

// A stand-in for a box of 0.46: it answers a call added since (wire.rs, Op
// 12 and up) as that release answers one it does not know
struct OldBox(std::sync::Arc<commonty_storage_net::server::PieceServer>);

impl commonty_storage_net::disks::Handle for OldBox {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        match commonty_storage_net::wire::Request::open(frame) {
            Ok((request, _)) if request.op as u8 > 11 => self.0.handle(&[]),
            _ => self.0.handle(frame),
        }
    }
}

// `region` run while a sync holds the client, the sync given back only
// once `region` is done: nothing in it may wait for the client (counted
// where every wait for it begins, `Device::client_inner`, so a wait that
// gives up counts too), and one that waits on never finishes while it is
// out (the sync gives it back after SYNC_HELD at most): both fail by
// themselves, on any machine. And what `region` did, timed by
// this thread's time on a CPU, which a busy machine does not stretch: the
// wall clock also counted every moment the thread waited for a CPU, and an
// Intel Mac runner, four tests at once beside git pushes, timed 4 ms of
// work at 168 ms (2026-12-21, photos_an_older_library_upgrades_...)
const SYNC_HELD: std::time::Duration = std::time::Duration::from_secs(30);
pub fn with_a_sync_out<T>(laptop: &Device, region: impl FnOnce() -> T) -> (T, std::time::Duration, std::time::Duration) {
    std::thread::scope(|s| {
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let away = s.spawn(move || laptop.with_client_away(|_| {
            out_tx.send(()).unwrap();
            done_rx.recv_timeout(SYNC_HELD).is_ok()
        }));
        out_rx.recv().unwrap();
        let waits = laptop.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        let (cpu, wall) = (crate::thread_cpu::now(), std::time::Instant::now());
        let out = region();
        let (cpu, wall) = (crate::thread_cpu::now() - cpu, wall.elapsed());
        let waited = laptop.client_waits.load(std::sync::atomic::Ordering::SeqCst) - waits;
        let _ = done_tx.send(());
        assert_eq!(away.join().unwrap(), Some(true), "it waited for the sync: done only after the sync gave the client back ({wall:?})");
        assert_eq!(waited, 0, "it waited for the client {waited} times behind a sync ({wall:?})");
        (out, cpu, wall)
    })
}

/// How an app writes a file whole, and reads one by its listed name
pub type Put<'a> = &'a dyn Fn(&Device, &str, &[u8]) -> Result<(), String>;
pub type Get<'a> = &'a dyn Fn(&Device, &str) -> Result<Vec<u8>, String>;

/// An app that writes `name` whole, as its last reader left it, with a version
/// of another device beside it that it has not read: that one stays, listed and
/// readable, with the storage free and while a sync has it, and beside what
/// the app wrote after. `other` is another file of the app's
pub fn a_copy_stays_beside_a_write(app: &'static str, name: &str, other: &str, put: Put, get: Get) {
    for in_a_sync in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        d.with_client_mut(|c| {
            let e = |e: commonty_storage::Error| e.to_string();
            let first = c.put(name, b"first").map_err(e)?;
            // within one second the later one has the name
            c.put_on(name, b"theirs", Some(first)).map_err(e)?;
            c.put_on(name, b"mine", Some(first)).map_err(e)?;
            c.save().map_err(e)
        })
        .unwrap();
        let copy = || {
            let mut list = d.with_client(|c| Ok(c.list().into_iter().map(|l| (l.name, String::new())).collect::<Vec<_>>())).unwrap();
            d.saves(app).overlay(&name[..=name.rfind('/').unwrap()], &mut list).unwrap();
            list.into_iter().map(|l| l.0).find(|n| n.contains(" (conflict from "))
        };
        let reads = |when: &str| {
            let copy = copy().unwrap_or_else(|| panic!("the other device's version is gone {when} (in a sync: {in_a_sync})"));
            assert_eq!(get(&d, &copy).as_deref(), Ok(&b"theirs"[..]), "{when} (in a sync: {in_a_sync})");
        };
        reads("at first");
        let sync = in_a_sync.then(|| hold_client(&d));
        put(&d, other, b"another").unwrap();
        reads("while another file waits");
        put(&d, name, b"changed").unwrap();
        reads("while this one waits");
        drop(sync);
        d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        reads("after");
        assert_eq!(d.with_client(|c| c.get(name).map_err(|e| e.to_string())).unwrap(), b"changed");
    }
}

/// A sync that holds the storage until this is dropped
pub struct Held(Option<std::sync::mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);

pub fn hold_client(d: &Device) -> Held {
    let (taken, is_taken) = std::sync::mpsc::channel();
    let (let_go, gone) = std::sync::mpsc::channel::<()>();
    let d = d.clone();
    let t = std::thread::spawn(move || {
        let held = d.with_client_away(|_| {
            taken.send(()).unwrap();
            let _ = gone.recv();
        });
        held.unwrap();
    });
    is_taken.recv().unwrap();
    Held(Some(let_go), Some(t))
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.take();
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}
/// done as something of the name's kind is read next
type Then = (String, Box<dyn FnOnce() + Send>);

/// A box in memory whose every call waits while it is held
#[derive(Default)]
pub struct Slow {
    held: std::sync::Mutex<(bool, usize)>,
    let_go: std::sync::Condvar,
    each: std::sync::atomic::AtomicU64,
    asked: std::sync::atomic::AtomicUsize,
    files: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
    refuses: std::sync::Mutex<Option<String>>,
    off: std::sync::atomic::AtomicBool,
    // sends stop half way: whether they do, and how many have
    halved: std::sync::Mutex<(bool, usize)>,
    whole: std::sync::Condvar,
    // done as something of the first name's kind is read next
    then: std::sync::Mutex<Option<Then>>,
    // how the device of `with_slow_box` reaches it
    reach: std::sync::OnceLock<std::sync::Weak<crate::net::Reach>>,
}

// Whether this call to a box can be left for someone who waits (net.rs, its
// thread's name). The sender asks on a copy of its own, on its own thread
fn with_the_client() -> bool {
    std::thread::current().name() == Some("network call")
}

/// A folder in memory where there is one: how long something waits there says
/// nothing of the disk
pub fn in_memory() -> tempfile::TempDir {
    tempfile::tempdir_in("/dev/shm").or_else(|_| tempfile::tempdir()).unwrap()
}

/// `alone`, its account made on one box in memory, reached as a box on the
/// network is, and synced
pub fn with_slow_box(dir: &Path) -> (Device, std::sync::Arc<Slow>) {
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    let slow = std::sync::Arc::new(Slow::default());
    let reach = std::sync::Arc::new(crate::net::Reach::new(slow.clone()));
    let _ = slow.reach.set(std::sync::Arc::downgrade(&reach));
    d.with_client_mut(|c| {
        c.attach(PLACE, "r", "h", "box", reach);
        Ok(())
    })
    .unwrap();
    until_whole(&d);
    (d, slow)
}

/// What the storage under `at` keeps of what the boxes have, gone, as on a
/// device that has the list alone; how many files it was
pub fn let_go(at: &Path) -> usize {
    let of = |at: &Path| std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    of(at)
        .into_iter()
        .map(|path| match path.file_name().and_then(|n| n.to_str()) {
            Some("cache" | "keep") => {
                let kept: Vec<_> = of(&path).into_iter().filter(|f| f.file_name().is_some_and(|n| n.len() == 64)).collect();
                kept.iter().for_each(|f| std::fs::remove_file(f).unwrap());
                kept.len()
            }
            _ if path.is_dir() => let_go(&path),
            _ => 0,
        })
        .sum()
}

/// The place `with_slow_box` puts its box at
pub const PLACE: u64 = 9;

/// What a device knows of how new its view of storage is
#[derive(Clone, Copy, Debug)]
pub enum Known {
    /// Its account has no box
    NoBox,
    /// New, and its one box gave no list yet
    NeverAnswered,
    /// It took in what the others wrote three days ago; its box gives no list
    Silent,
    /// The same, and a sync is due now
    Due,
    /// Started on the files of a version that kept no time
    Before,
}

pub const KNOWN: [Known; 5] = [Known::NoBox, Known::NeverAnswered, Known::Silent, Known::Due, Known::Before];

/// An unlocked device that knows so much, its last sync ended
pub fn that_knows(dir: &Path, how: Known) -> Device {
    let (d, slow) = match how {
        Known::NoBox => {
            let d = alone(dir);
            d.unlock(Some(PIN)).unwrap();
            // with no box to list, none is ever whole
            d.sync_whole().unwrap();
            return d;
        }
        Known::NeverAnswered => {
            let d = alone(dir);
            d.unlock(Some(PIN)).unwrap();
            let slow = std::sync::Arc::new(Slow::default());
            let reach = std::sync::Arc::new(crate::net::Reach::new(slow.clone()));
            d.with_client_mut(|c| {
                c.attach(PLACE, "r", "h", "box", reach);
                Ok(())
            })
            .unwrap();
            (d, slow)
        }
        _ => with_slow_box(dir),
    };
    let file = d.read_copy().unwrap().dir().join(crate::device::TAKEN_IN);
    if let Known::Before = how {
        drop(d);
        std::fs::remove_file(file).unwrap();
        let d = again(dir);
        d.unlock(Some(PIN)).unwrap();
        // the box answers, as at a start at home
        d.with_client_mut(|c| {
            c.attach(PLACE, "r", "h", "box", std::sync::Arc::new(crate::net::Reach::new(slow.clone())));
            Ok(())
        })
        .unwrap();
        return d;
    }
    slow.refuse(Some("index/"));
    if !matches!(how, Known::NeverAnswered) {
        std::fs::write(file, (crate::device::now() - 3 * 86_400).to_string()).unwrap();
        d.inner().heard = 0;
    }
    assert!(!d.sync_whole().unwrap());
    if let Known::Due = how {
        d.sync_soon();
    }
    d
}

/// Waits until a sync has the client and the box is asked. The box alone does
/// not tell: a sync that ended has its keep records looked at behind it, which
/// asks the box too, with nobody kept from the client
pub fn until_a_sync_waits(d: &Device, slow: &Slow) {
    while !(d.inner().away && slow.waiting() > 0) {
        std::thread::yield_now();
    }
}

/// Synced until a sync was whole: what gave way before goes on
pub fn until_whole(d: &Device) {
    for _ in 0..100 {
        if d.sync_whole().unwrap() {
            return;
        }
    }
    panic!("no sync was whole");
}

/// Another device of the same account, on the same box
pub fn second(d: &Device, dir: &Path, slow: &std::sync::Arc<Slow>) -> commonty_storage::client::Client {
    use commonty_storage::client::{finish_join, request_join};
    let place = commonty_storage::catalog::BoxRec { place: PLACE, path: "mem:9".into(), region: "r".into(), home: "h".into(), name: "box".into() };
    let code = request_join(dir, "laptop", slow.clone(), &place).unwrap();
    d.with_client_mut(|c| c.approve(&code).map(|_| ()).map_err(|e| e.to_string())).unwrap();
    let (mut c, _) = finish_join(dir, slow.clone()).unwrap();
    c.attach(PLACE, "r", "h", "box", slow.clone());
    c.sync().unwrap();
    until_whole(d);
    c
}

impl Slow {
    pub fn hold(&self) {
        self.held.lock().unwrap().0 = true;
    }
    pub fn release(&self) {
        self.held.lock().unwrap().0 = false;
        self.let_go.notify_all();
    }
    /// How many calls wait now
    pub fn waiting(&self) -> usize {
        self.held.lock().unwrap().1
    }
    /// Every send stops half way from now on, and goes on once this is off
    pub fn halve(&self, on: bool) {
        self.halved.lock().unwrap().0 = on;
        self.whole.notify_all();
    }
    /// How many sends stopped half way that a holder of the client made
    pub fn stopped(&self) -> usize {
        self.halved.lock().unwrap().1
    }
    /// Every call takes this long from now on
    pub fn each(&self, ms: u64) {
        self.each.store(ms, std::sync::atomic::Ordering::SeqCst);
    }
    /// How many calls a holder of the client made
    pub fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// The names of its files that begin so
    pub fn names(&self, prefix: &str) -> Vec<String> {
        self.files.lock().unwrap().keys().filter(|n| n.starts_with(prefix)).cloned().collect()
    }
    /// A file gone from it
    pub fn take(&self, name: &str) {
        self.files.lock().unwrap().remove(name);
    }
    /// No list of names that begin so from now on; none: every list again
    pub fn refuse(&self, prefix: Option<&str>) {
        *self.refuses.lock().unwrap() = prefix.map(str::to_string);
    }
    /// Unplugged, or back: every call fails while it is
    pub fn off(&self, off: bool) {
        self.off.store(off, std::sync::atomic::Ordering::SeqCst);
    }
    /// Back, and on a new network: the device leaves a box that did not answer
    /// alone for half a minute, then a whole one (core::sync, next_wait), and
    /// a new network ends that (Net::reset). Only a test of the wait waits it out
    pub fn back(&self) {
        self.off(false);
        self.reach.get().and_then(std::sync::Weak::upgrade).expect("the box of with_slow_box").reset();
    }
    fn plugged(&self) -> std::io::Result<()> {
        if self.off.load(std::sync::atomic::Ordering::SeqCst) { Err(std::io::ErrorKind::ConnectionRefused.into()) } else { Ok(()) }
    }
    /// `f` as the next file whose name begins so is read
    pub fn on_read(&self, prefix: &str, f: impl FnOnce() + Send + 'static) {
        *self.then.lock().unwrap() = Some((prefix.into(), Box::new(f)));
    }
    fn files(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, Vec<u8>>> {
        self.asked.fetch_add(with_the_client() as usize, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(self.each.load(std::sync::atomic::Ordering::SeqCst)));
        let mut h = self.held.lock().unwrap();
        h.1 += 1;
        let mut h = self.let_go.wait_while(h, |h| h.0).unwrap();
        h.1 -= 1;
        drop(h);
        self.files.lock().unwrap()
    }
}

impl commonty_storage::boxes::PieceStore for Slow {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.plugged()?;
        let mut h = self.halved.lock().unwrap();
        h.1 += (h.0 && with_the_client()) as usize;
        drop(self.whole.wait_while(h, |h| h.0).unwrap());
        self.files().insert(name.into(), bytes.to_vec());
        Ok(())
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.plugged()?;
        // run without the lock: it may wait while other files are read
        let then = self.then.lock().unwrap().take_if(|(p, _)| name.starts_with(p.as_str()));
        if let Some((_, f)) = then {
            f();
        }
        self.files().get(name).cloned().ok_or_else(|| commonty_storage::boxes::absent(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        let all = self.get(name)?;
        let from = (offset as usize).min(all.len());
        Ok(all[from..all.len().min(from.saturating_add(len as usize))].to_vec())
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.plugged()?;
        Ok(self.files().contains_key(name))
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.plugged()?;
        self.files().remove(name);
        Ok(())
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        self.plugged()?;
        if self.refuses.lock().unwrap().as_ref().is_some_and(|r| prefix.starts_with(r.as_str())) {
            return Err(std::io::Error::other("not now"));
        }
        Ok(self.files().keys().filter(|n| n.starts_with(prefix)).cloned().collect())
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn free(&self) -> std::io::Result<u64> {
        self.plugged()?;
        drop(self.files());
        Ok(1 << 40)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}
