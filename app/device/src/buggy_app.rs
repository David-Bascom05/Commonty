//! An app with every mistake an app of ours can make by accident, made in
//! every call of the gate (docs/design/layers.md): it panics or never comes
//! back where the device calls it, calls again from within, calls without
//! end, passes nothing, too much and nonsense, calls while locked, during a
//! sync and during a lock, and keeps what it was lent. After each the device
//! still does its own (`well`): it saves, syncs, locks and unlocks, another
//! app works, and nothing that was saved is lost.
//!
//! A new call of the gate goes into `CALLS`, or `HOOKS` if the device calls
//! it: `every_call_of_the_gate_is_here` fails until it does.
use crate::device::Device;
use crate::hooks::{self, Service};
use crate::sitting::{OfSitting, Sitting};
use crate::testing::{alone, PIN};
use commonty_app_core::lock::Why;
use commonty_accounts_worker::content::Namespace;
use commonty_storage::client::Client;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const APP: &str = "buggy";
type Inside = Arc<dyn Fn(&Device) + Send + Sync>;

/// What a call is made with: a name, bytes, and what the app does once the
/// device has called it back
#[derive(Clone)]
struct With {
    name: String,
    bytes: Arc<Vec<u8>>,
    inside: Inside,
}

impl With {
    fn file(name: &str) -> With {
        With { name: name.into(), bytes: Arc::new(b"typed".to_vec()), inside: Arc::new(|_| ()) }
    }
    fn inside(f: impl Fn(&Device) + Send + Sync + 'static) -> With {
        With { inside: Arc::new(f), ..With::file("buggy/file") }
    }
}

#[derive(Default)]
struct Mine(usize);
impl OfSitting for Mine {
    const APP: &'static str = APP;
}
#[derive(Default)]
struct Good(usize);
impl OfSitting for Good {
    const APP: &'static str = "good";
}

type Lent = Box<dyn Any + Send>;
type Call = fn(&Device, &With) -> Lent;

fn lent<T: Send + 'static>(v: T) -> Lent {
    Box::new(v)
}

// a file put into storage as the apps do
fn put(c: &mut Client, w: &With) -> Result<(), String> {
    c.put(&w.name, &w.bytes).map_err(|e| e.to_string())?;
    c.save().map_err(|e| e.to_string())
}

/// The calls that call the app back
const BACK: &[(&str, Call)] = &[
    ("with_client", |d, w| lent(d.with_client(|_| { (w.inside)(d); Ok(()) }))),
    ("with_client_home", |d, w| lent(d.with_client_home(|_| { (w.inside)(d); Ok(()) }))),
    ("with_client_mut", |d, w| lent(d.with_client_mut(|c| { (w.inside)(d); put(c, w) }))),
    ("with_client_mut_bg", |d, w| lent(d.with_client_mut_bg(|c| { (w.inside)(d); put(c, w) }))),
    ("with_client_lent", |d, w| lent(d.with_client_lent(|c| { (w.inside)(d); put(c, w) }))),
    ("with_client_away", |d, w| lent(d.with_client_away(|c| { (w.inside)(d); put(c, w) }))),
    ("change_settings", |d, w| lent(d.change_settings(|_| (w.inside)(d)))),
    ("memory", |d, w| lent(d.this_sitting().and_then(|s| s.memory(|m: &mut Mine| { m.0 += 1; (w.inside)(d) })))),
    ("behind", |d, w| {
        let (w, (tx, rx)) = (w.clone(), mpsc::channel::<()>());
        let begun = d.behind(APP, move |s| {
            let _tx = tx;
            (w.inside)(s.device());
        });
        // until it is over, as the others are when they return
        let _ = rx.recv();
        lent(begun)
    }),
];

/// The calls that only answer
const CALLS: &[(&str, Call)] = &[
    ("save", |d, w| lent(d.saves(APP).save(&w.name, &w.bytes, None))),
    ("save_now", |d, w| lent(d.saves(APP).save_now(&w.name, &w.bytes, None))),
    ("read", |d, w| lent(d.saves(APP).read(&w.name))),
    ("read_other", |d, w| lent(d.saves(APP).read_other(&w.name, "1.0.0".parse().unwrap()))),
    ("remove", |d, w| lent(d.saves(APP).remove(&w.name, "0.7.7".parse().unwrap()))),
    ("waiting", |d, _| lent(d.saves(APP).waiting())),
    ("saves", |d, _| lent(d.saves(APP))),
    ("saves_waiting", |d, _| lent(d.saves_waiting())),
    ("save_file", |d, w| lent(d.save_file(&w.name, &w.bytes))),
    ("save_locked", |d, w| lent(d.save_locked(&w.name, &w.bytes))),
    ("get_file", |d, w| lent(d.get_file(&w.name))),
    ("file_exists", |d, w| lent(d.file_exists(&w.name))),
    ("view", |d, w| lent(d.view(&w.name).map(|_| ()))),
    ("things", |d, _| lent(d.things().map(|t| t.len()))),
    ("personal_things", |d, _| lent(d.personal_things().map(|t| t.len()))),
    ("read_copy", |d, _| lent(d.read_copy())),
    ("this_sitting", |d, _| lent(d.this_sitting())),
    ("sitting", |d, _| lent(d.sitting())),
    ("now", |d, _| lent(d.this_sitting().map(|s| s.now()))),
    ("stands", |d, _| lent(d.this_sitting().map(|s| s.stands()))),
    ("device", |d, _| lent(d.this_sitting().map(|s| s.device().clone()))),
    ("session", |d, _| lent(d.session())),
    ("unlocked_here", |d, _| lent(d.unlocked_here())),
    ("unlocked_now", |d, _| lent(d.unlocked_now())),
    ("activity", |d, _| {
        d.activity();
        lent(())
    }),
    ("status", |d, _| lent(d.status().unlocked)),
    ("settings", |d, _| lent(d.settings())),
    ("set_up", |d, _| lent(d.set_up())),
    ("storage_dir", |d, _| lent(d.storage_dir())),
    ("app_on", |d, w| lent(d.app_on(&w.name))),
    ("account_key", |d, _| lent(d.account_key())),
    ("username", |d, _| lent(d.username())),
    ("bound", |d, _| lent(d.bound().is_some())),
    ("my_boxes", |d, _| lent(d.my_boxes().map(|b| b.len()))),
    ("storage_usage", |d, _| lent(d.storage_usage().map(|_| ()))),
    ("uploading", |d, _| lent(d.uploading())),
    ("send_now", |d, _| lent(d.send_now(Duration::from_millis(50)))),
    ("sync_now", |d, _| lent(d.sync_now())),
    ("privnet_keeper", |d, _| lent(d.privnet_keeper().is_some())),
];

/// What the device calls of an app, and how a test makes it do so
type Told = fn(&Device);
const HOOKS: &[(&str, Told)] = &[
    ("keep_keys", |d| hooks::keep_keys(d)),
    ("client_synced", |d| hooks::client_synced(d)),
    ("take_staged", |d| hooks::take_staged(d)),
    ("users_ready", |d| hooks::users_ready(d)),
    ("after_sync", |d| hooks::after_sync(d)),
    ("after_unlock", |d| hooks::after_unlock(d)),
    ("records_changed", |d| hooks::records_changed(d)),
    ("synced", |d| hooks::synced(d, &BTreeSet::from(["files"]))),
    ("boxes_known", |d| hooks::boxes_known(d, &[])),
    ("shared_changed", |d| {
        let _ = hooks::shared_changed(d, &a_namespace());
    }),
    ("held", |d| {
        hooks::held_except(d, &[]);
    }),
    ("forget", |d| hooks::forget(d, d.sitting().unwrap_or(0))()),
    ("revoked", |d| hooks::revoked(d)),
    ("boxes_changed", |_| hooks::boxes_changed()),
    ("update_ready", |_| {
        hooks::update_ready();
    }),
];

/// Public for the window, the device's own work and the command line; no
/// app's. An app that needs one has it moved to `CALLS` first
const NOT_THE_GATE: &[(&str, &[&str])] = &[
    ("the state itself, held as long as its guard lives", &["inner", "client_inner"]),
    ("starts, ends and locks", &[
        "open", "with_parts", "with_store", "unlock", "unlock_now", "after_unlock", "lock", "tick", "is_unlocked", "try_now", "check_online",
        "send_before_close",
    ]),
    ("the device's own loops", &["upload_loop", "sync_if_due", "sync_on_signal", "sync_apps", "learn_boxes", "take_tokens"]),
    ("signing in, the account and its PIN", &[
        "account_view", "admin", "ask_again", "change_pin", "check_standing", "confirm_standing", "contest_after_sync", "export_to", "fresh_state",
        "keep_device_public", "manage", "may_export_all", "pending_view", "publish_mail_key", "read_boxes_log", "recovery_check_due",
        "recovery_checked", "recovery_unfinished", "require_account_purpose", "require_closed", "root_anchor_seen", "send_root_step",
        "send_users_pending", "sign_in", "signin_dir", "users", "users_answered", "ways",
    ]),
    ("the settings' and Home's screens", &["apps", "keep_apps", "keep_order", "set_developer", "set_services", "set_setting"]),
    ("boxes, their owners and jobs", &[
        "add_box", "admin_boxes", "admin_boxes_kept", "admin_remove_box", "ask_runner_owners", "ban_account", "change_box", "ci_tick", "claim_box",
        "claim_pinned", "collect_private_jobs", "complete_claims", "joined_boxes", "make_claim_ticket", "ownership_open", "ownership_save",
        "publish_admin_key", "remove_box", "rename_box", "run_private_job", "seal_to_old_boxes",
    ]),
    ("organisations: they need a users service (the end-to-end tests)", &[
        "queue_shared_file", "shared_choices", "shared_git", "shared_git_agent", "shared_git_route", "shared_maintenance", "shared_namespaces",
        "shared_save_file", "shared_things", "shared_view", "with_shared", "with_shared_client", "with_shared_device",
    ]),
];

fn a_namespace() -> Namespace {
    Namespace { record: "a".repeat(64), service: "files".into(), thing: "b".repeat(64) }
}

#[test]
fn every_call_of_the_gate_is_here() {
    let api = include_str!("../api.txt");
    let of = |line: &str| line.split("fn ").nth(1).map(|f| f.split(['(', '<']).next().unwrap_or("").to_string());
    let of_trait: BTreeSet<String> = api.lines().filter(|l| l.contains("pub trait Service: Sync + Send :: ")).filter_map(of).collect();
    let public: BTreeSet<String> = api
        .lines()
        .filter(|l| ["impl Device :: ", "impl Sitting :: ", "impl Saves :: "].iter().any(|i| l.contains(i)))
        .filter_map(of)
        .filter(|f| !f.starts_with("test_"))
        .collect();
    assert!(of_trait.len() > 10 && public.len() > 80, "api.txt is not read right");
    assert_eq!(of_trait, HOOKS.iter().map(|h| h.0.to_string()).collect(), "what the device calls of an app is not what HOOKS has");
    let gate: BTreeSet<String> = BACK.iter().chain(CALLS).map(|c| c.0.to_string()).collect();
    let not: BTreeSet<String> = NOT_THE_GATE.iter().flat_map(|n| n.1).map(|n| n.to_string()).collect();
    assert_eq!(gate.intersection(&not).collect::<Vec<_>>(), [""; 0]);
    assert_eq!(public, gate.union(&not).cloned().collect(), "a call is new, or gone: into CALLS or BACK if an app may use it, else NOT_THE_GATE");
}

// what the app does at which call of the device's, by the device's folder
static BUGS: Mutex<BTreeMap<PathBuf, (&'static str, Inside)>> = Mutex::new(BTreeMap::new());

struct Buggy;
impl Buggy {
    fn at(&self, d: &Device, call: &'static str) {
        let bug = BUGS.lock().unwrap().get(&d.dir).filter(|(c, _)| *c == call).map(|(_, f)| f.clone());
        if let Some(f) = bug {
            f(d);
        }
    }
    // a call that names no device: whichever has it
    fn anywhere(&self, call: &'static str) {
        let bug = BUGS.lock().unwrap().iter().find(|(_, (c, _))| *c == call).map(|(dir, (_, f))| (dir.clone(), f.clone()));
        if let Some((dir, f)) = bug {
            let d = DEVICES.lock().unwrap().get(&dir).cloned();
            f(&d.expect("its device"));
        }
    }
}
static DEVICES: Mutex<BTreeMap<PathBuf, Device>> = Mutex::new(BTreeMap::new());

impl Service for Buggy {
    fn keep_keys(&self, s: &Sitting, _: &Client) {
        self.at(s.device(), "keep_keys");
    }
    fn forget(&self, d: &Device, _: u64) {
        self.at(d, "forget");
    }
    // nonsense, whatever else it does
    fn held(&self, d: &Device) -> u64 {
        self.at(d, "held");
        u64::MAX
    }
    fn client_synced(&self, d: &Device, _: &Client) {
        self.at(d, "client_synced");
    }
    fn take_staged(&self, d: &Device) {
        self.at(d, "take_staged");
    }
    fn revoked(&self) {
        self.anywhere("revoked");
    }
    fn users_ready(&self, d: &Device) {
        self.at(d, "users_ready");
    }
    fn after_sync(&self, d: &Device) {
        self.at(d, "after_sync");
    }
    fn after_unlock(&self, d: &Device) {
        self.at(d, "after_unlock");
    }
    fn shared_changed(&self, d: &Device, _: &Namespace) -> Option<Result<(), String>> {
        self.at(d, "shared_changed");
        Some(Err("nonsense".repeat(1000)))
    }
    fn synced(&self, d: &Device, _: &BTreeSet<&'static str>) {
        self.at(d, "synced");
    }
    fn records_changed(&self, d: &Device) {
        self.at(d, "records_changed");
    }
    fn boxes_changed(&self) {
        self.anywhere("boxes_changed");
    }
    fn boxes_known(&self, d: &Device, _: &[hooks::BoxSeen]) {
        self.at(d, "boxes_known");
    }
    fn update_ready(&self) -> Option<String> {
        self.anywhere("update_ready");
        None
    }
}

/// `f` on a thread of its own; whether it ended, by a panic too
fn ends(within: Duration, f: impl FnOnce() + Send + 'static) -> bool {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _tx = tx;
        f();
    });
    rx.recv_timeout(within) == Err(mpsc::RecvTimeoutError::Disconnected)
}

struct Case {
    tmp: tempfile::TempDir,
    d: Device,
    saved: usize,
}

impl Case {
    fn new() -> Case {
        hooks::register(APP, &Buggy);
        hooks::on_unclean(|d, _| hooks::UNCLEAN_SAID.lock().unwrap().push(d.dir.clone()));
        let tmp = tempfile::tempdir().unwrap();
        let d = start(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        d.save_file("kept.txt", b"kept").unwrap();
        d.saves("good").save_now("good/note", b"kept", None).unwrap();
        d.saves(APP).save_now("buggy/note", b"kept", None).unwrap();
        Case { tmp, d, saved: 0 }
    }

    /// The device does its own after what the app did. `out`: the app never
    /// gives the client back, so changes are refused, and the lock ends the
    /// app
    fn well(&mut self, after: &str, out: bool) {
        self.saved += 1;
        let (d, n) = (self.d.clone(), self.saved);
        let step = Arc::new(Mutex::new("began"));
        let at = step.clone();
        let failed = Arc::new(AtomicBool::new(true));
        let fine = failed.clone();
        let ended = ends(Duration::from_secs(60), move || {
            let at = |s| *at.lock().unwrap() = s;
            at("what is typed");
            let typed = format!("good/{n}");
            d.saves("good").save_now(&typed, b"kept", None).unwrap();
            at("status");
            assert!(d.status().unlocked);
            at("a read");
            assert_eq!(d.get_file("kept.txt").unwrap(), b"kept");
            at("another app's memory");
            assert!(d.this_sitting().unwrap().memory(|g: &mut Good| g.0 += 1).is_some());
            at("another app's work");
            let (tx, rx) = mpsc::channel();
            assert!(d.behind("good", move |_| tx.send(()).unwrap()));
            rx.recv().unwrap();
            at("a change");
            let change = d.with_client_mut(|c| {
                c.put(&format!("new-{n}"), b"kept").map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            });
            if out {
                assert_eq!(change, Err(crate::device::BUSY.into()));
            } else {
                change.unwrap();
                at("a sync");
                assert_eq!(d.sync_steps(), Some(Ok(())));
            }
            at("the lock");
            d.lock(Why::Asked);
            assert!(!d.status().unlocked);
            assert_eq!(d.with_client(|_| Ok(())), Err("locked".into()));
            fine.store(false, Ordering::SeqCst);
        });
        let step = *step.lock().unwrap();
        assert!(ended, "{after}: the device hangs at {step}");
        assert!(!failed.load(Ordering::SeqCst), "{after}: wrong at {step}");
        // the app ended itself: started again, as the person does
        let said = || hooks::UNCLEAN_SAID.lock().unwrap().contains(&self.d.dir);
        for _ in 0..200 {
            if !out || said() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let unclean = said();
        assert!(unclean || !out, "{after}: the client is out, and the lock says nothing");
        if unclean {
            BUGS.lock().unwrap().remove(&self.d.dir);
            hooks::UNCLEAN_SAID.lock().unwrap().retain(|dir| *dir != self.d.dir);
            self.d = start(self.tmp.path());
        }
        let (d, all) = (self.d.clone(), self.saved);
        let changed = !out;
        let why = after.to_string();
        let failed = Arc::new(AtomicBool::new(true));
        let fine = failed.clone();
        let ended = ends(Duration::from_secs(60), move || {
            d.unlock(Some(PIN)).unwrap();
            assert_eq!(d.get_file("kept.txt").unwrap(), b"kept");
            for note in ["good/note".to_string(), format!("good/{all}")] {
                assert_eq!(d.saves("good").read(&note).unwrap().unwrap().bytes, b"kept", "{why}: {note}");
            }
            assert_eq!(d.saves(APP).read("buggy/note").unwrap().unwrap().bytes, b"kept", "{why}");
            if changed {
                assert_eq!(d.get_file(&format!("new-{all}")).unwrap(), b"kept", "{why}");
            }
            fine.store(false, Ordering::SeqCst);
        });
        assert!(ended && !failed.load(Ordering::SeqCst), "{after}: not as it was after the lock (ended: {ended})");
    }

    fn bug(&self, call: &'static str, f: Inside) {
        DEVICES.lock().unwrap().insert(self.d.dir.clone(), self.d.clone());
        BUGS.lock().unwrap().insert(self.d.dir.clone(), (call, f));
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        BUGS.lock().unwrap().remove(self.tmp.path());
        DEVICES.lock().unwrap().remove(self.tmp.path());
    }
}

fn start(dir: &Path) -> Device {
    // a new one, or as it was left
    if !dir.join(crate::device::STORAGE).exists() {
        drop(alone(dir));
    }
    let mut cfg = crate::signin::Config::from_fleet();
    (cfg.storage_url, cfg.storage_key, cfg.mail_url, cfg.users_url) = (None, None, None, None);
    cfg.transport = Arc::new(commonty_accounts::transport::Http::new("http://127.0.0.1:1"));
    let store = commonty_app_keystore::FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
    let d = Device::with_parts(dir, Box::new(store), cfg, None, None);
    d.lock_wait.set(Duration::from_millis(500)).unwrap();
    d
}

/// Every one of `cases`, several at a time; all that are wrong are said
fn each<T: Copy + Sync>(cases: &[T], name: impl Fn(T) -> String + Sync, run: impl Fn(T) + Sync) {
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(&c) = cases.get(next.fetch_add(1, Ordering::SeqCst)) {
                    if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(c))) {
                        let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        wrong.lock().unwrap().push(format!("{}: {why}", name(c)));
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

fn forever() {
    loop {
        std::thread::park();
    }
}

#[test]
fn it_panics_where_it_is_called_back() {
    each(BACK, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        let ran = Arc::new(AtomicBool::new(false));
        let (r, d) = (ran.clone(), case.d.clone());
        let w = With::inside(move |_| {
            r.store(true, Ordering::SeqCst);
            panic!("a mistake, on purpose");
        });
        assert!(ends(Duration::from_secs(20), move || drop(call(&d, &w))), "it hangs");
        assert!(ran.load(Ordering::SeqCst), "never called back");
        case.well(name, false);
    });
    each(HOOKS, |h| h.0.into(), |(name, tell)| {
        let mut case = Case::new();
        let ran = Arc::new(AtomicBool::new(false));
        let r = ran.clone();
        case.bug(name, Arc::new(move |_| {
            r.store(true, Ordering::SeqCst);
            panic!("a mistake, on purpose");
        }));
        tell(&case.d);
        // on a busy machine later than the device waits for it
        for _ in 0..200 {
            if ran.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(ran.load(Ordering::SeqCst), "never called");
        case.well(name, false);
    });
}

#[test]
fn it_never_comes_back() {
    // those that lend the client itself, which there is one of
    const LEND: &[&str] = &["with_client_home", "with_client_mut", "with_client_mut_bg"];
    // for work with the boxes, which a lock does not wait for: not here yet
    let back: Vec<_> = BACK.iter().copied().filter(|c| !["with_client_lent", "with_client_away"].contains(&c.0)).collect();
    each(&back, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        let (tx, begun) = mpsc::channel();
        let (tx, d) = (Mutex::new(tx), case.d.clone());
        let w = With::inside(move |_| {
            tx.lock().unwrap().send(()).unwrap();
            forever();
        });
        std::thread::spawn(move || drop(call(&d, &w)));
        begun.recv_timeout(Duration::from_secs(20)).expect("never called back");
        case.well(name, LEND.contains(&name));
    });
    each(HOOKS, |h| h.0.into(), |(name, tell)| {
        let mut case = Case::new();
        case.bug(name, Arc::new(|_| forever()));
        let (d, tell) = (case.d.clone(), tell);
        assert!(ends(Duration::from_secs(20), move || tell(&d)), "it holds the device up");
        case.well(name, false);
    });
}

#[test]
fn it_calls_again_from_where_it_is_called_back() {
    // everything, from within: refused or done, never waiting for itself
    let again: Inside = Arc::new(|d| {
        for (_, call) in CALLS.iter().chain(BACK).filter(|(name, _)| *name != "memory") {
            drop(call(d, &With::file("buggy/again")));
        }
    });
    let over = |case: &Case, name: &str, f: Box<dyn FnOnce(&Device) + Send>| {
        let d = case.d.clone();
        assert!(ends(Duration::from_secs(60), move || f(&d)), "{name}: it waits for itself");
    };
    each(BACK, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        let w = With { inside: again.clone(), ..With::file("buggy/file") };
        over(&case, name, Box::new(move |d| drop(call(d, &w))));
        case.well(name, false);
    });
    each(HOOKS, |h| h.0.into(), |(name, tell)| {
        let mut case = Case::new();
        case.bug(name, again.clone());
        over(&case, name, Box::new(tell));
        case.well(name, false);
    });
}

#[test]
fn it_calls_without_end() {
    let all: Vec<_> = CALLS.iter().chain(BACK).copied().collect();
    each(&all, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        let stop = Arc::new(AtomicBool::new(false));
        let loops: Vec<_> = (0..2)
            .map(|_| {
                let (d, stop) = (case.d.clone(), stop.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        drop(call(&d, &With::file("buggy/loop")));
                    }
                })
            })
            .collect();
        case.well(name, false);
        stop.store(true, Ordering::SeqCst);
        for l in loops {
            l.join().unwrap();
        }
    });
}

#[test]
fn it_passes_nothing_too_much_and_nonsense() {
    let long = "n".repeat(1 << 20);
    let names = ["", "/", "buggy", "buggy/", "buggy//x", "../../x", "buggy/../../x", "buggy/\0", "buggy/\n\u{202e}", "C:\\x", ".", "buggy/ok", &long];
    let sizes = [0, 5, (1 << 20) + 1, 40 << 20];
    let all: Vec<_> = CALLS.iter().chain(BACK).copied().collect();
    each(&all, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        for n in names {
            // the largest once: it is the size that is tested, not the disk
            for size in sizes.iter().filter(|s| **s <= 5 || n == "buggy/ok") {
                let (d, w) = (case.d.clone(), With { bytes: Arc::new(vec![7; *size]), ..With::file(n) });
                assert!(ends(Duration::from_secs(30), move || drop(call(&d, &w))), "{:?}, {size} bytes: it hangs", &n[..n.len().min(20)]);
            }
        }
        case.well(name, false);
    });
}

#[test]
fn it_calls_while_locked_during_a_sync_and_during_a_lock() {
    let all: Vec<_> = CALLS.iter().chain(BACK).copied().collect();
    each(&all, |c| c.0.into(), |(name, call)| {
        let mut case = Case::new();
        let make = |d: &Device, when: &str| {
            let (d, call) = (d.clone(), call);
            assert!(ends(Duration::from_secs(20), move || drop(call(&d, &With::file("buggy/then")))), "{when}: it hangs");
        };
        case.d.lock(Why::Asked);
        make(&case.d, "locked");
        case.d.unlock(Some(PIN)).unwrap();
        case.well(name, false);

        // a sync has the client, and a box is slow
        let ((has, out), (go, back)) = (mpsc::channel(), mpsc::channel::<()>());
        let d = case.d.clone();
        let sync = std::thread::spawn(move || {
            d.with_client_away(|_| {
                has.send(()).unwrap();
                let _ = back.recv_timeout(Duration::from_secs(1));
            })
        });
        out.recv().unwrap();
        make(&case.d, "during a sync");
        drop(go);
        sync.join().unwrap();
        case.well(name, false);

        for _ in 0..3 {
            let (d, call) = (case.d.clone(), call);
            let begun = Arc::new(std::sync::Barrier::new(2));
            let b = begun.clone();
            let calls = std::thread::spawn(move || {
                b.wait();
                for _ in 0..4 {
                    drop(call(&d, &With::file("buggy/then")));
                }
            });
            begun.wait();
            case.d.lock(Why::Asked);
            assert!(case.d.with_client(|_| Ok(())).is_err());
            case.d.unlock(Some(PIN)).unwrap();
            calls.join().unwrap();
        }
        case.well(name, false);
    });
}

#[test]
fn it_keeps_what_it_was_lent() {
    let mut case = Case::new();
    let kept: Vec<Lent> = CALLS.iter().chain(BACK).map(|(_, call)| call(&case.d, &With::file("buggy/kept"))).collect();
    let (copy, sitting) = (case.d.read_copy().unwrap(), case.d.this_sitting().unwrap());
    case.well("everything kept", false);
    // worth nothing once the sitting is over
    assert!(copy.get("kept.txt").is_err());
    assert!(!sitting.now() && sitting.memory(|_: &mut Mine| ()).is_none());
    drop(kept);
}
