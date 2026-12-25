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
        self.device_asking(name, transport, None)
    }

    /// The same, asking `users_url` whether the users service answers
    pub fn device_asking(&self, name: &str, transport: Arc<dyn Transport>, users_url: Option<String>) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
                transport,
                owner: Some(self.owner),
                admins: self.admins.clone(),
                boxes: self.boxes.clone(),
                mail_url: None,
                mail_keys: vec![],
                names_key: None,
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

/// A text another device typed under `name` meanwhile, as a sync brings it: an
/// app's `saves` shows it among `others`. Unlocked only
pub fn typed_elsewhere(device: &Device, name: &str, text: &[u8]) {
    device.with_client_mut(|c| c.put_on(name, text, None).map(drop).map_err(|e| e.to_string())).unwrap();
}

/// The device of `dir` as a new start of the app finds it
pub fn again(dir: &Path) -> Device {
    let mut cfg = Config::from_fleet();
    cfg.storage_url = None;
    cfg.storage_key = None;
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

/// A box of its own on the loopback network, taking `owner`'s account and
/// gating shared spaces by the users service at `gate`; its spec
#[cfg(unix)]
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
        Kind::Plain | Kind::V046 => DirStore::create(dir).unwrap(),
    };
    let server = Arc::new(commonty_storage_net::server::PieceServer::new(Arc::new(store), key.clone(), &[owner], &[], &[], 1 << 30).with_shared(Arc::new(gate)));
    let server: Arc<dyn commonty_storage_net::disks::Handle> = if old { Arc::new(OldBox(server)) } else { server };
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, server, key.clone()));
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

/// A box that answers that it has nothing until it goes silent, and then
/// answers no call until the test is over
struct Silent {
    held: commonty_storage::boxes::MemStore,
    // nothing is answered, not a read either
    deaf: bool,
    // (silent, a call is waiting, the test is over)
    state: std::sync::Mutex<(bool, bool, bool)>,
    changed: std::sync::Condvar,
}

impl Silent {
    fn new(deaf: bool) -> Arc<Silent> {
        Arc::new(Silent { held: commonty_storage::boxes::MemStore::new(1 << 30), deaf, state: Default::default(), changed: Default::default() })
    }

    fn set(&self, f: impl FnOnce(&mut (bool, bool, bool))) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed.notify_all();
    }

    fn until(&self, f: impl Fn(&(bool, bool, bool)) -> bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !f(&s) {
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    // returns at once until silent, then when the test is over
    fn wait(&self) {
        if self.state.lock().unwrap_or_else(|e| e.into_inner()).0 {
            self.set(|s| s.1 = true);
            self.until(|s| s.2);
        }
    }
}

macro_rules! silent {
    (reads { $($read:ident($($a:ident: $at:ty),*) -> $ro:ty;)* } writes { $($write:ident($($b:ident: $bt:ty),*) -> $wo:ty;)* }) => {
        impl commonty_storage::boxes::PieceStore for Silent {
            $(fn $read(&self, $($a: $at),*) -> std::io::Result<$ro> {
                if self.deaf {
                    self.wait();
                }
                self.held.$read($($a),*)
            })*
            $(fn $write(&self, $($b: $bt),*) -> std::io::Result<$wo> {
                self.wait();
                self.held.$write($($b),*)
            })*
        }
    };
}
silent! {
    reads {
        get(name: &str) -> Vec<u8>;
        get_range(name: &str, offset: u64, len: u64) -> Vec<u8>;
        exists(name: &str) -> bool;
        list(prefix: &str) -> Vec<String>;
        list_page(prefix: &str, after: &str, limit: usize) -> Vec<String>;
        free() -> u64;
        space() -> (u64, u64);
        disks() -> Vec<(u64, u64, u64, bool)>;
        takes_checkpoints() -> bool;
        retention_capability() -> bool;
        retention_protected(namespace: &str) -> bool;
        protection_receipt(namespace: &str) -> Vec<u8>;
        authority_key() -> [u8; 32];
        retirement_proof(name: &str) -> Vec<u8>;
        recovery_receipt(name: &str, epoch: u64) -> Vec<u8>;
        capacity_grant(namespace: &str) -> u64;
        charged_usage(namespace: &str) -> u64;
    }
    writes {
        put(name: &str, bytes: &[u8]) -> ();
        delete(name: &str) -> ();
        commit_recovery(name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> ();
        commit_recovery_listed(name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> ();
        latch_protection(namespace: &str) -> ();
        shared_challenge(namespace: &str) -> [u8; 32];
        authorize_shared(namespace: &str, commit: [u8; 32], authorization: &[u8]) -> ();
        admit_recovery_certificate(name: &str, bytes: &[u8]) -> ();
        reserve_capacity(namespace: &str, desired_total_bytes: u64) -> u64;
    }
}

/// `region` while a sync waits on a box that never answers anything
pub fn with_a_deaf_box(laptop: &Device, region: impl FnOnce()) {
    let silent = Silent::new(true);
    laptop.with_client_mut(|c| {
        c.attach(99, "r", "silent", "silent", silent.clone());
        Ok(())
    }).unwrap();
    silent.set(|s| s.0 = true);
    std::thread::scope(|scope| {
        scope.spawn(|| laptop.sync_steps());
        silent.until(|s| s.1);
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(region));
        silent.set(|s| s.2 = true);
        out.unwrap_or_else(|e| std::panic::resume_unwind(e));
    });
}

// How long an action may take to answer at all: one that waits for the box
// never does, so this only has to be past what a loaded machine takes
const ANSWERS: std::time::Duration = std::time::Duration::from_secs(3);
// and how much work of its own thread
const WORK: std::time::Duration = std::time::Duration::from_millis(100);

/// What the person does, one action at a time, each on a thread of its own
pub struct Actions<'scope, 'env> {
    scope: &'scope std::thread::Scope<'scope, 'env>,
    done: Vec<(&'static str, String, Result<(), String>)>,
}

impl<'scope> Actions<'scope, '_> {
    /// Does `action`, listed in app/actions.tsv under `command`
    pub fn act(&mut self, command: &'static str, action: &str, run: impl FnOnce() -> Result<(), String> + Send + 'scope) {
        self.within(WORK, command, action, run)
    }

    /// `action` is held to its row by another part of the test
    pub fn done_elsewhere(&mut self, command: &'static str, action: &str) {
        self.done.push((command, action.to_string(), Err("elsewhere".into())));
    }

    /// The same for an action that checks the person's PIN, whose work is
    /// meant to be slow: it must still not wait
    pub fn act_with_the_pin(&mut self, command: &'static str, action: &str, run: impl FnOnce() -> Result<(), String> + Send + 'scope) {
        self.within(ANSWERS, command, action, run)
    }

    fn within(&mut self, work: std::time::Duration, command: &'static str, action: &str, run: impl FnOnce() -> Result<(), String> + Send + 'scope) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.scope.spawn(move || {
            crate::device::PROBE.with(|p| p.set(Some(false)));
            let cpu = crate::thread_cpu::now();
            let out = run();
            let waited = crate::device::PROBE.with(|p| p.get()) == Some(true);
            let _ = tx.send((out, waited, crate::thread_cpu::now() - cpu));
        });
        let said = match rx.recv_timeout(ANSWERS) {
            Ok((_, true, _)) => Err("waits".into()),
            Ok((Err(e), ..)) if e.contains("busy") => Err("waits".into()),
            Ok((Err(e), ..)) => Err(format!("failed: {e}")),
            Ok((Ok(()), _, cpu)) if cpu > work => Err(format!("failed: {cpu:?} of work")),
            Ok((Ok(()), ..)) => Ok(()),
            Err(_) => Err("waits".into()),
        };
        self.done.push((command, action.to_string(), said));
    }
}

/// `region` while a sync holds the client and never returns, because a box
/// answers its reads and takes no write. Then what each action did is held to
/// app/actions.tsv: of `commands`, every row that is not `unproven` was done,
/// and did what its row says
pub fn with_a_silent_box<'env>(laptop: &'env Device, commands: &[&str], region: impl for<'s> FnOnce(&mut Actions<'s, 'env>)) {
    let silent = Silent::new(false);
    laptop.with_client_mut(|c| {
        c.attach(99, "r", "silent", "silent", silent.clone());
        Ok(())
    }).unwrap();
    silent.set(|s| s.0 = true);
    let done = std::thread::scope(|scope| {
        scope.spawn(|| laptop.sync_steps());
        silent.until(|s| s.1);
        let mut actions = Actions { scope, done: vec![] };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            region(&mut actions);
        }));
        // every thread still waiting goes on, and the scope can end
        silent.set(|s| s.2 = true);
        out.map(|()| actions.done)
    });
    let done = done.unwrap_or_else(|e| std::panic::resume_unwind(e));
    held_to_the_table(commands, &done);
}

fn held_to_the_table(commands: &[&str], done: &[(&'static str, String, Result<(), String>)]) {
    let table = include_str!("../../actions.tsv");
    let rows: std::collections::BTreeMap<(&str, &str), &str> = table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t');
            let (command, action, status) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            ((command, action), status)
        })
        .collect();
    let mut wrong = vec![];
    for (command, action, said) in done {
        let is = match said {
            Ok(()) => "ok",
            Err(e) if e == "waits" => "waits",
            Err(e) if e == "elsewhere" => continue,
            Err(e) => {
                wrong.push(format!("{command} {action}: {e}"));
                continue;
            }
        };
        match rows.get(&(*command, action.as_str())) {
            Some(was) if *was == is => {}
            was => wrong.push(format!("{command} {action}: it is `{is}`, app/actions.tsv says {was:?}")),
        }
    }
    for ((command, action), status) in &rows {
        if commands.contains(command) && *status != "unproven" && !done.iter().any(|(c, a, _)| c == command && a == action) {
            wrong.push(format!("{command} {action}: listed `{status}` and not done by this test"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
