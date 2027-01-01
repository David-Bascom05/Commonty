//! The services built on the device (Photos, Movies, Git, ...): the device
//! is built before them and names none, so each tells it here what it keeps
//! and what it must hear of. The app registers every one before the window
//! starts (commonty-app's services.rs); a service's own tests register it.
//!
//! A service never holds the device up (docs/design/layers.md): it is called
//! on a thread of its own, waited for only so long, and only while the caller
//! has neither the device's state nor its client; one that panics or never
//! returns is left behind, and what it was asked is asked of the others.
//!
//! Locked means locked. What is asked belongs to the sitting it was asked in
//! (`Device::sitting`) and is not begun after it. What hands a service keys
//! stands in one line with `forget`, which drops what still waits there and
//! runs after what runs: once it is done, nothing holding keys is left. A lock
//! waits for that, and a service that does not come to it ends the app
use crate::device::Device;
use crate::sitting::Sitting;
use crate::tvs::{Record, TvPart};
use commonty_storage_net::tv_give::Giving;
use commonty_accounts_worker::content::Namespace;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

/// One service's part in the device's own work. Each part does nothing
/// unless the service says otherwise
pub trait Service: Sync + Send {
    /// Unlocked (or signed in): what reads that never wait need from the
    /// client (a copy to read), kept by the service for this sitting
    fn keep_keys(&self, _sitting: &Sitting, _client: &Client) {}
    /// Locked, by any way: what the service has to end or keep on the disk at
    /// a lock is done when this returns, and everything it holds of the
    /// sitting `ended`, and of those before, outside the device's memory
    /// (`Sitting::memory`, which the device empties right after this) is gone:
    /// keys, content, names, lists, what is asked for and not answered yet. No
    /// default: each service says what it holds, or that it holds nothing. It may come after the next unlock, late: what is
    /// given only once a sitting stays (`Held` sees to it); keys are given again
    fn forget(&self, device: &Device, ended: u64);
    /// What the service has running for the person, which turning its app off
    /// may stop: each an id and a name
    fn running(&self, _device: &Device) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// Stops those of `ids` it has running
    fn stop(&self, _device: &Device, _ids: &[String]) -> Result<(), String> {
        Err("nothing of it is running".into())
    }
    /// What its copies take of the recently viewed budget (Settings,
    /// cacheMb), in bytes
    fn held(&self, _device: &Device) -> u64 {
        0
    }
    /// The stored names of the files that the thing `id` of this app is now,
    /// for one the person keeps on this device (here.rs); None: no such thing
    /// now. Asked again after every sync and change, and answered from what
    /// this device has
    fn kept_files(&self, _device: &Device, _id: &str) -> Result<Option<Vec<String>>, String> {
        Err("nothing of it is kept".into())
    }
    /// The texts of this app's things, for a question the person asks of their
    /// own things (docs/design/ai.md, Your data in chat): the person's own
    /// alone, never a group's, and only what is on this device: no box is
    /// asked. Of `wanted` those, else every one, given to `take` until it says
    /// no. None by default: an app says itself what may be asked of it
    fn texts(&self, _device: &Device, _wanted: Option<&std::collections::HashSet<String>>, _take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
        Ok(())
    }
    /// The boxes reached, or a sync finished: what the service reads of the
    /// client's new state, a copy
    fn client_synced(&self, _device: &Device, _client: &Client) {}
    /// The unlock's sync, with the account's content: what was kept aside
    /// before this sitting goes into storage
    fn take_staged(&self, _device: &Device) {}
    /// This device is no longer a member of the account, or was just set up
    /// (anew): nothing kept of an earlier membership is to stay
    fn revoked(&self, _device: &Device) {}
    /// The window closes or the app quits, still unlocked: what the service
    /// has not saved yet is saved now, before the last send
    fn closing(&self, _device: &Device) {}
    /// The unlock's sync, with the users service asked: what the service
    /// needs of it while unlocked (Git: its records' order)
    fn users_ready(&self, _device: &Device) {}
    /// After every sync, the catalogs in: what the service keeps in storage
    /// goes out and what others wrote comes in
    fn after_sync(&self, _device: &Device) {}
    /// After the unlock's sync, behind Home: the service's own passes
    fn after_unlock(&self, _device: &Device) {}
    /// The person turned this app on or off (Settings, Apps), here or on
    /// another device: `Device::app_on` says which. What the service does by
    /// itself begins or ends now. An unlock is not one: `after_unlock` looks
    fn switched(&self, _device: &Device) {}
    /// A shared space of the service's changed (a feed signal); None when
    /// the space is not the service's
    fn shared_changed(&self, _device: &Device, _ns: &Namespace) -> Option<Result<(), String>> {
        None
    }
    /// The folders of its files that a TV's part is made from; none: nothing
    /// of the service is for a TV (docs/design/tv.md)
    fn tv_folders(&self) -> &'static [&'static str] {
        &[]
    }
    /// What a TV that was given `given` of the service has on its shelf now
    /// (tvs.rs), each item put. An error gives the TV nothing new, of any app
    fn tv_part(&self, _device: &Device, _given: &serde_json::Value, _giving: &mut Giving) -> Result<TvPart, String> {
        Err("nothing of it is for a TV".into())
    }
    /// What a TV left for the service is taken in
    fn tv_left(&self, _device: &Device, _record: &Record) -> Result<(), String> {
        Ok(())
    }
    /// Files of these services (by name) came from another device, or were
    /// changed on this one by another app: what the service keeps of its own beside the storage is read again, before the
    /// window is told
    fn synced(&self, _device: &Device, _services: &std::collections::BTreeSet<&'static str>) {}
    /// A sync pass ended, or the member's own space changed (a feed signal):
    /// what the service holds open reads its records again (Passwords)
    fn records_changed(&self, _device: &Device) {}
    /// What this app answers of its things for a recovery contact
    /// (docs/design/recovery-contacts.md): for each whether it is kept back.
    /// None: it can't say, so none of it can go in and its switch can't be
    /// turned on. Cheap: the page asks it too. What it has is looked at
    /// when `things` is first asked, with no client held, and is the same for
    /// every question after it
    fn contact_app(&self, _device: &Device) -> Option<Box<dyn commonty_accounts_contacts::decide::App>> {
        None
    }
    /// A contact reads a thing whole: what the person's storage has of it,
    /// made the file the person knows. Another person wrote it
    fn contact_copy<'a>(&self, kept: Box<dyn std::io::Read + 'a>) -> Result<Box<dyn std::io::Read + 'a>, String> {
        Ok(kept)
    }
    /// What `app` keeps back, or has, changed: whoever keeps the contact's
    /// space looks again
    fn contact_things_changed(&self, _device: &Device, _app: &str) {}
    /// This person's friends, from the app that has them
    fn friends(&self, _device: &Device) -> Option<Result<Vec<[u8; 32]>, String>> {
        None
    }
    /// Words between the two apps of friends, sealed to the friend `to`
    fn write_friend(&self, _device: &Device, _to: &[u8; 32], _text: &str) -> Option<Result<(), String>> {
        None
    }
    /// Such words of a friend's, for the app that knows them: kept when this
    /// returns well, else they come again
    fn contact_letter(&self, _device: &Device, _from: &[u8; 32], _text: &[u8]) -> Option<Result<(), String>> {
        None
    }
    /// The account's boxes changed (one added, removed or settled)
    fn boxes_changed(&self) {}
    /// The account's boxes as this device has them, after a sync and after
    /// a removal: each one's key, when it was last added or removed, and
    /// whether it is removed
    fn boxes_known(&self, _device: &Device, _boxes: &[BoxSeen]) {}
    /// A newer version of the app ready to install, by its number
    fn update_ready(&self) -> Option<String> {
        None
    }
}

/// A thing of an app's and its text, as `Service::texts` gives it: `id` is
/// what the app's page opens it by
#[derive(Clone, Copy, Debug)]
pub struct Said<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub text: &'a str,
}

/// One of the account's boxes, as `Service::boxes_known` hears of it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxSeen {
    pub key: [u8; 32],
    pub at: u64,
    pub removed: bool,
}

struct Registered {
    name: &'static str,
    service: &'static dyn Service,
    // whose it is, to tell a second registration from another app's
    of: std::any::TypeId,
}
static SERVICES: RwLock<Vec<Registered>> = RwLock::new(Vec::new());

/// The service named `name`, once: registering it again changes nothing,
/// and another app under its name is a mistake, which fails every test and
/// is left out in a release. The device calls services in the order they
/// were registered
pub fn register<S: Service>(name: &'static str, service: &'static S) {
    let of = std::any::TypeId::of::<S>();
    let mut all = SERVICES.write().unwrap_or_else(|e| e.into_inner());
    match all.iter().find(|r| r.name == name) {
        None => all.push(Registered { name, service, of }),
        Some(r) if r.of == of => {}
        Some(_) => {
            drop(all);
            eprintln!("two apps are named {name}: the second is left out");
            #[cfg(debug_assertions)]
            panic!("two apps are named {name}");
        }
    }
}

// the name, if an app is registered under it
pub(crate) fn registered(name: &str) -> Option<&'static str> {
    SERVICES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.name == name).map(|r| r.name)
}

/// Every registered service, in order (none held while they are called)
pub fn services() -> Vec<(&'static str, &'static dyn Service)> {
    SERVICES.read().unwrap_or_else(|e| e.into_inner()).iter().map(|r| (r.name, r.service)).collect()
}

/// The most the device waits for its services while a person waits for the
/// device, and behind the window
pub const WAIT: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(2) };
pub const WAIT_BEHIND: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(10) };
// calls waiting for a service to be done with the ones before; the oldest is
// dropped for one more. FORGET is none of them: it always has its place
const MOST_WAITING: usize = 64;
const FORGET: &str = "forget";

/// The most a lock waits for its services to forget; past it the app ends
pub const LOCK_WAIT: Duration = Duration::from_secs(10);

/// Time given to somebody else to come to an end, counted in short waits: one
/// that took far longer than it should (a lid closed, the app frozen, a
/// machine too busy to come back to it) counts as little more than itself
pub(crate) struct Patience(Duration);

impl Patience {
    const TICK: Duration = Duration::from_millis(100);

    pub(crate) fn new(most: Duration) -> Patience {
        Patience(most)
    }

    fn spent(&mut self, took: Duration) {
        self.0 = self.0.saturating_sub(took.min(Patience::TICK * 2));
    }

    /// `step` waits for at most as long as it is told and says whether it is
    /// done: whether that was before the time ran out
    pub(crate) fn until(&mut self, mut step: impl FnMut(Duration) -> bool) -> bool {
        loop {
            let began = Instant::now();
            if step(Patience::TICK.min(self.0)) {
                return true;
            }
            if self.0.is_zero() {
                return false;
            }
            self.spent(began.elapsed());
        }
    }
}

// What a service is asked one after the other, on one thread at a time: the
// sitting (what holds keys, and forgetting them), the syncs, and each other
// thing by itself
const SITTING: &str = "sitting";
const SYNC: &str = "sync";

struct Job {
    what: String,
    run: Box<dyn FnOnce() + Send>,
}

#[derive(Default)]
struct Lane {
    waiting: VecDeque<Job>,
    // when the call under way began; None: no thread
    since: Option<Instant>,
}

// a service's line for one device (its folder; none for what names none)
type Lanes = BTreeMap<(&'static str, &'static str, PathBuf), Lane>;
static LANES: Mutex<Lanes> = Mutex::new(BTreeMap::new());

fn lanes() -> std::sync::MutexGuard<'static, Lanes> {
    LANES.lock().unwrap_or_else(|e| e.into_inner())
}

std::thread_local! {
    // the devices whose client this thread has, each with the sitting it is of
    static CLIENT_OUT: std::cell::RefCell<Vec<(usize, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// While it lives, this thread has the client: no service is waited for
pub(crate) struct ClientOut(());

impl ClientOut {
    pub(crate) fn begin(device: usize, sitting: u64) -> ClientOut {
        CLIENT_OUT.with(|c| c.borrow_mut().push((device, sitting)));
        ClientOut(())
    }
}

impl Drop for ClientOut {
    fn drop(&mut self) {
        CLIENT_OUT.with(|c| c.borrow_mut().pop());
    }
}

/// Whether this thread has the client of this sitting: one of a sitting that
/// ended comes back to nobody
pub(crate) fn has_client(device: usize, sitting: u64) -> bool {
    CLIENT_OUT.with(|c| c.borrow().contains(&(device, sitting)))
}

// `f` as this thread would run it, on another: the program it answers, and
// whether it is background work to the relay
pub(crate) fn as_here<T>(f: impl FnOnce() -> T) -> impl FnOnce() -> T {
    use commonty_storage_net::relay_budget::{background, effective, Urgency};
    let behind = effective(Urgency::Urgent) == Urgency::Background;
    let f = commonty_agent::server::carry(f);
    move || if behind { background(f) } else { f() }
}

/// Asks `service` for `what`, after what it was asked in `lane` before; never
/// waits. Those of `instead` still waiting there are dropped for it
fn ask<T: Send + 'static>(service: &'static str, lane: &'static str, dir: &Path, what: String, instead: &[&str], f: impl FnOnce() -> T + Send + 'static) -> Asked<T> {
    let (tx, answer) = std::sync::mpsc::sync_channel(1);
    let f = as_here(f);
    let name = what.clone();
    let run = Box::new(move || match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => {
            let _ = tx.send(v);
        }
        Err(_) => eprintln!("{service}: failed at {name}, left out"),
    });
    let mut all = lanes();
    let l = all.entry((service, lane, dir.to_path_buf())).or_default();
    l.waiting.retain(|j| !instead.contains(&j.what.as_str()));
    let calls = || l.waiting.iter().enumerate().filter(|(_, j)| j.what != FORGET).map(|(at, _)| at);
    if let Some(oldest) = calls().next().filter(|_| calls().count() >= MOST_WAITING) {
        l.waiting.remove(oldest);
    }
    l.waiting.push_back(Job { what: what.clone(), run });
    let busy = l.since.map(|t| t.elapsed());
    if busy.is_none() {
        l.since = Some(Instant::now());
        let begun = std::thread::Builder::new().name(format!("{service} {lane}")).spawn({
            let dir = dir.to_path_buf();
            move || work((service, lane, dir))
        });
        if let Err(e) = begun {
            l.since = None;
            eprintln!("{service}: no thread for {what}: {e}");
        }
    }
    Asked { service, what, answer, busy }
}

fn work(line: (&'static str, &'static str, PathBuf)) {
    loop {
        let job = {
            let mut all = lanes();
            let Some(l) = all.get_mut(&line) else { return };
            match l.waiting.pop_front() {
                Some(j) => {
                    l.since = Some(Instant::now());
                    j
                }
                None => {
                    l.since = None;
                    return;
                }
            }
        };
        (job.run)();
    }
}

struct Asked<T> {
    service: &'static str,
    what: String,
    answer: Receiver<T>,
    // how long the service has been at an earlier call
    busy: Option<Duration>,
}

impl<T> Asked<T> {
    /// The answer, waited for until `end`; None from a service that failed,
    /// is late, or has not come back from a call `most` ago
    fn until(self, end: Instant, most: Duration) -> Option<T> {
        if self.busy.is_some_and(|b| b >= most) {
            return self.answer.try_recv().ok();
        }
        if CLIENT_OUT.with(|c| !c.borrow().is_empty()) {
            return None;
        }
        match self.answer.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(v) => Some(v),
            Err(RecvTimeoutError::Timeout) => {
                eprintln!("{}: {} takes longer than {} s, not waited for", self.service, self.what, most.as_secs());
                None
            }
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }
}

type One = &'static dyn Service;

// every service told, one after the other in the order registered, `most`
// for all of them
fn tell(lane: &'static str, dir: &Path, what: &str, instead: &[&str], most: Duration, f: impl Fn(One) + Clone + Send + 'static) {
    let end = Instant::now() + most;
    for (name, s) in services() {
        let f = f.clone();
        ask(name, lane, dir, what.to_string(), instead, move || f(s)).until(end, most);
    }
}

// The same for what belongs to a sitting: not begun once that is over, and
// a service whose sitting ended while it ran is asked to forget once more
// (what it installed late), then given the newer sitting's keys again
fn tell_sitting(device: &Device, lane: &'static str, what: &str, most: Duration, f: impl Fn(One, &Device) + Clone + Send + 'static) {
    let Some(sitting) = device.sitting() else { return };
    let end = Instant::now() + most;
    for (name, s) in services() {
        let (f, d) = (f.clone(), device.clone());
        ask(name, lane, &device.dir, what.to_string(), &[what], move || in_sitting(&d, sitting, name, s, || f(s, &d))).until(end, most);
    }
}

fn in_sitting<T>(device: &Device, sitting: u64, name: &'static str, s: One, f: impl FnOnce() -> T) -> Option<T> {
    if device.sitting() != Some(sitting) {
        return None;
    }
    // also when it panics
    struct After<'a>(&'a Device, u64, &'static str, One);
    impl Drop for After<'_> {
        fn drop(&mut self) {
            let After(device, sitting, name, s) = self;
            if device.sitting() == Some(*sitting) {
                return;
            }
            forget_of(device, name, *s, *sitting);
            give_keys(device, name, *s);
        }
    }
    let _after = After(device, sitting, name, s);
    Some(f())
}

/// `Device::behind`: the service's work on a thread of its own, in `sitting`
pub(crate) fn behind(name: &'static str, sitting: Sitting, f: impl FnOnce(&Sitting) + Send + 'static) -> bool {
    let service = services().into_iter().find(|(n, _)| *n == name).map(|(_, s)| s);
    let begun = std::thread::Builder::new().name(format!("{name} behind")).spawn(move || match (service, sitting.device().sitting()) {
        (Some(s), Some(now)) if sitting.now() => {
            in_sitting(sitting.device(), now, name, s, || f(&sitting));
        }
        // the device's own work, or a test that registered no service
        (None, Some(_)) if sitting.now() => f(&sitting),
        _ => {}
    });
    begun.map_err(|e| eprintln!("{name}: no thread for its work: {e}")).is_ok()
}

// each service's answer; no answer from one that has none in time
fn answers<T: Send + 'static>(what: &'static str, dir: &Path, f: impl Fn(One) -> T + Clone + Send + 'static) -> Vec<(&'static str, Option<T>)> {
    let end = Instant::now() + WAIT;
    let asked: Vec<_> = services()
        .into_iter()
        .map(|(name, s)| {
            let f = f.clone();
            (name, ask(name, what, dir, what.to_string(), &[], move || f(s)))
        })
        .collect();
    asked.into_iter().map(|(name, a)| (name, a.until(end, WAIT))).collect()
}

/// What each app's service has running, by app
pub fn running(device: &Device) -> serde_json::Map<String, serde_json::Value> {
    services().into_iter().map(|(n, s)| (n.to_string(), s.running(device))).filter(|(_, r)| !r.is_empty()).map(|(n, r)| (n, r.into())).collect()
}

pub fn stop_running(device: &Device, name: &str, ids: &[String]) -> Result<(), String> {
    services().into_iter().find(|(n, _)| *n == name).map_or_else(|| Err(format!("nothing of {name} is running")), |(_, s)| s.stop(device, ids))
}

pub fn kept_files(device: &Device, name: &str, id: &str) -> Result<Option<Vec<String>>, String> {
    services().into_iter().find(|(n, _)| *n == name).map_or_else(|| Err(format!("no app {name}")), |(_, s)| s.kept_files(device, id))
}

/// What `app` answers of its things for a recovery contact; none: it can't
pub fn contact_app(device: &Device, app: &str) -> Option<Box<dyn commonty_accounts_contacts::decide::App>> {
    services().into_iter().find(|(n, _)| *n == app)?.1.contact_app(device)
}

/// What a contact reads of a thing of `app`, as the file the person knows
pub fn contact_copy<'a>(app: &str, kept: Box<dyn std::io::Read + 'a>) -> Result<Box<dyn std::io::Read + 'a>, String> {
    services().into_iter().find(|(n, _)| *n == app).ok_or("this device doesn't have that app")?.1.contact_copy(kept)
}

/// Said by an app once a thing of it is hidden or kept back, or no longer
pub fn contact_things_changed(device: &Device, app: &str) {
    services().into_iter().for_each(|(_, s)| s.contact_things_changed(device, app));
}

/// Who this person's friends are
pub fn friends(device: &Device) -> Result<Vec<[u8; 32]>, String> {
    services().into_iter().find_map(|(_, s)| s.friends(device)).unwrap_or_else(|| Err("no app here knows your friends".into()))
}

/// `text` sent to the friend `to`, sealed to them, behind the caller
pub fn write_friend(device: &Device, to: &[u8; 32], text: &str) -> Result<(), String> {
    services().into_iter().find_map(|(_, s)| s.write_friend(device, to, text)).unwrap_or_else(|| Err("no app here knows your friends".into()))
}

/// A friend's words given to whom they are for; nobody here: an error, so
/// they wait
pub fn contact_letter(device: &Device, from: &[u8; 32], text: &[u8]) -> Result<(), String> {
    services().into_iter().find_map(|(_, s)| s.contact_letter(device, from, text)).unwrap_or_else(|| Err("no app here takes it".into()))
}

/// The texts of `service`'s things, on the thread that asks, which is behind
/// the window: they go by as they are read, and `take` ends it
pub fn texts(device: &Device, service: &str, wanted: Option<&std::collections::HashSet<String>>, take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
    let Some((name, s)) = services().into_iter().find(|(n, _)| *n == service) else { return Ok(()) };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.texts(device, wanted, take))).unwrap_or_else(|_| Err(format!("{name}: failed at texts, left out")))
}

/// What the recently viewed copies of every service but those named hold; a
/// service that does not answer still holds what it last said
pub fn held_except(device: &Device, except: &[&str]) -> u64 {
    static LAST: Mutex<BTreeMap<(PathBuf, &'static str), u64>> = Mutex::new(BTreeMap::new());
    let d = device.clone();
    let now = answers("held", &device.dir, move |s| s.held(&d));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    now.into_iter()
        .filter(|(n, _)| !except.contains(n))
        .map(|(n, held)| {
            let kept = last.entry((device.dir.clone(), n)).or_default();
            *kept = held.unwrap_or(*kept);
            *kept
        })
        .fold(0, u64::saturating_add)
}

// what holds keys, all in the sitting's line
const HOLDS_KEYS: &[&str] = &["keep_keys", "client_synced"];

fn keep_keys_of(device: &Device, name: &'static str, s: One) -> Option<Asked<Option<()>>> {
    let sitting = device.sitting()?;
    let client = device.read_copy().ok()?;
    let d = device.clone();
    Some(ask(name, SITTING, &device.dir, "keep_keys".into(), &["keep_keys"], move || in_sitting(&d, sitting, name, s, || s.keep_keys(&Sitting::of(&d, sitting), &client))))
}

fn client_synced_of(device: &Device, name: &'static str, s: One) -> Option<Asked<Option<()>>> {
    let sitting = device.sitting()?;
    let client = device.read_copy().ok()?;
    let d = device.clone();
    Some(ask(name, SITTING, &device.dir, "client_synced".into(), &["client_synced"], move || in_sitting(&d, sitting, name, s, || s.client_synced(&d, &client))))
}

// a sitting's keys and client, to one service; nothing while locked
fn give_keys(device: &Device, name: &'static str, s: One) {
    let _ = keep_keys_of(device, name, s);
    let _ = client_synced_of(device, name, s);
}

// Before every call that waits: those are dropped for it, unasked. The one that
// runs as the lock comes is let to its end, and the lock waits for both
fn forget_of(device: &Device, name: &'static str, s: One, ended: u64) -> Asked<()> {
    let d = device.clone();
    let asked = ask(name, SITTING, &device.dir, FORGET.into(), HOLDS_KEYS, move || {
        s.forget(&d, ended);
        d.memory.forget(name, ended);
    });
    #[cfg(test)]
    FORGETS.lock().unwrap().push((name, device.dir.clone()));
    asked
}

// each time a service was asked to forget
#[cfg(test)]
pub(crate) static FORGETS: Mutex<Vec<(&str, PathBuf)>> = Mutex::new(Vec::new());

/// The services told of a sitting begun, with nothing of the device's held
pub fn keep_keys(device: &Device) {
    let end = Instant::now() + WAIT;
    for (name, s) in services() {
        if let Some(a) = keep_keys_of(device, name, s) {
            a.until(end, WAIT);
        }
    }
}

/// The services told to forget the sitting `ended`, which is over (`Device::sitting`);
/// never waits. What is given back does, until each has: the app ends if one
/// does not (`on_unclean`)
pub fn forget(device: &Device, ended: u64) -> impl FnOnce() + Send + 'static {
    let mut asked: Vec<_> = services().into_iter().map(|(name, s)| (name, forget_of(device, name, s, ended))).collect();
    // an app the device tells nothing
    for name in device.memory.apps() {
        if !asked.iter().any(|(n, _)| *n == name) {
            let d = device.clone();
            asked.push((name, ask(name, SITTING, &device.dir, FORGET.into(), &[], move || d.memory.forget(name, ended))));
        }
    }
    let device = device.clone();
    move || {
        #[cfg(not(test))]
        let most = LOCK_WAIT;
        #[cfg(test)]
        let most = device.lock_wait.get().copied().unwrap_or(LOCK_WAIT);
        let mut patience = Patience::new(most);
        // no answer: it failed, or never came to it
        let not: Vec<&'static str> = asked
            .into_iter()
            .filter(|(_, a)| {
                let mut forgot = false;
                patience.until(|most| match a.answer.recv_timeout(most) {
                    Ok(()) => {
                        forgot = true;
                        true
                    }
                    Err(e) => e == RecvTimeoutError::Disconnected,
                });
                !forgot
            })
            .map(|(name, _)| name)
            .collect();
        given_back();
        if !not.is_empty() {
            let f = *UNCLEAN.read().unwrap_or_else(|e| e.into_inner());
            f(&device, &not);
        }
    }
}

// What was let go leaves the process too: the C library keeps freed memory
// for the next time (other systems' give it back by themselves)
fn given_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: takes no pointer; it may be called at any time, from any thread
    unsafe {
        libc::malloc_trim(0);
    }
}

/// What the app does when a service has not forgotten a sitting that is over:
/// what it holds is in the app's memory, so the app ends, and says why at the
/// next start
pub type Unclean = fn(&Device, &[&'static str]);
static UNCLEAN: RwLock<Unclean> = RwLock::new(end_app);
pub const UNCLEAN_NOTE: &str = "lock-failed";

pub fn on_unclean(f: Unclean) {
    *UNCLEAN.write().unwrap_or_else(|e| e.into_inner()) = f;
}

fn end_app(device: &Device, services: &[&'static str]) {
    let who = services.join("\n");
    eprintln!("locked, but {} did not forget: the app ends", services.join(", "));
    let _ = commonty_storage::boxes::atomic_write(&device.dir, UNCLEAN_NOTE, who.as_bytes(), None);
    crate::crash::unfinished_lock(services);
    // what was typed and waits for its turn is on the disk first; the rest of
    // storage is whole at any moment (its crash tests)
    crate::saves::folder(&device.storage_dir()).settle(LOCK_WAIT);
    leave()
}

// The process ends at once, with none of its other threads run on: they may
// be the ones that hold what was to be forgotten
fn leave() -> ! {
    #[cfg(target_os = "android")]
    crate::android::leave();
    #[cfg(unix)]
    // SAFETY: _exit only ends the process
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

/// The services `end_app` ended the app for, for the lock screen
pub fn ended_for(dir: &Path) -> Vec<String> {
    match commonty_storage::kept::read(&dir.join(UNCLEAN_NOTE)) {
        Ok(note) => String::from_utf8_lossy(&note.unwrap_or_default()).lines().map(str::to_string).collect(),
        Err(e) => {
            eprintln!("why the app closed itself is not known: {e}");
            Vec::new()
        }
    }
}

/// Unlocked since: said
pub(crate) fn ended_said(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(UNCLEAN_NOTE));
}

pub fn users_ready(device: &Device) {
    tell_sitting(device, SYNC, "users_ready", WAIT_BEHIND, |s, d| s.users_ready(d));
}

pub fn after_sync(device: &Device) {
    tell_sitting(device, SYNC, "after_sync", WAIT_BEHIND, |s, d| s.after_sync(d));
}

pub fn after_unlock(device: &Device) {
    tell_sitting(device, "after_unlock", "after_unlock", WAIT_BEHIND, |s, d| s.after_unlock(d));
}

/// The apps of these names were turned on or off; never waits, for a sync
/// may be what brought it
pub fn switched(device: &Device, apps: &[String]) {
    let Some(sitting) = device.sitting() else { return };
    for (name, s) in services().into_iter().filter(|(n, _)| apps.iter().any(|a| a == n)) {
        let d = device.clone();
        ask(name, "switched", &device.dir, "switched".into(), &["switched"], move || in_sitting(&d, sitting, name, s, || s.switched(&d)));
    }
}

pub fn shared_changed(device: &Device, ns: &Namespace) -> Result<(), String> {
    let Some(sitting) = device.sitting() else { return Ok(()) };
    let end = Instant::now() + WAIT_BEHIND;
    let what = format!("shared_changed {ns:?}");
    let asked: Vec<_> = services()
        .into_iter()
        .map(|(name, s)| {
            let (d, ns) = (device.clone(), ns.clone());
            ask(name, SYNC, &device.dir, what.clone(), &[&what], move || in_sitting(&d, sitting, name, s, || s.shared_changed(&d, &ns)).flatten())
        })
        .collect();
    asked.into_iter().filter_map(|a| a.until(end, WAIT_BEHIND).flatten()).collect::<Result<Vec<()>, String>>().map(|_| ())
}

pub fn client_synced(device: &Device) {
    let end = Instant::now() + WAIT_BEHIND;
    for (name, s) in services() {
        if let Some(a) = client_synced_of(device, name, s) {
            a.until(end, WAIT_BEHIND);
        }
    }
}

pub fn closing(device: &Device) {
    tell_sitting(device, SITTING, "closing", WAIT, |s, d| s.closing(d));
}

pub fn take_staged(device: &Device) {
    tell_sitting(device, SYNC, "take_staged", WAIT_BEHIND, |s, d| s.take_staged(d));
}

pub fn revoked(device: &Device) {
    let instead = [HOLDS_KEYS, &["revoked"]].concat();
    let d = device.clone();
    tell(SITTING, &device.dir, "revoked", &instead, WAIT, move |s| s.revoked(&d));
}

pub fn synced(device: &Device, changed: &std::collections::BTreeSet<&'static str>) {
    tell_changed(device, |_| Some(changed.clone()));
}

/// The apps whose files changed, each with the app that changed them, if known
pub(crate) type ChangedBy = std::collections::BTreeSet<(&'static str, Option<&'static str>)>;

/// Files of these apps changed on this device: each app is told of what
/// another changed, or nobody known, by the call a sync makes; never of what it
/// changed itself
pub(crate) fn changed_here(device: &Device, changed: &ChangedBy) {
    tell_changed(device, |name| {
        let others: std::collections::BTreeSet<_> = changed.iter().filter(|(_, by)| *by != Some(name)).map(|(of, _)| *of).collect();
        (!others.is_empty()).then_some(others)
    });
}

// Each app told of what changed for it (None: nothing), all at once: one that is slow to take
// it in holds up no other's notice
fn tell_changed(device: &Device, of: impl Fn(&'static str) -> Option<std::collections::BTreeSet<&'static str>>) {
    let Some(sitting) = device.sitting() else { return };
    let end = Instant::now() + WAIT_BEHIND;
    let mut asked = Vec::new();
    for (name, s) in services() {
        let Some(changed) = of(name) else { continue };
        let (what, d) = (format!("synced {changed:?}"), device.clone());
        asked.push(ask(name, SYNC, &device.dir, what.clone(), &[&what], move || in_sitting(&d, sitting, name, s, || s.synced(&d, &changed))));
    }
    for a in asked {
        a.until(end, WAIT_BEHIND);
    }
}

pub fn records_changed(device: &Device) {
    tell_sitting(device, SYNC, "records_changed", WAIT_BEHIND, |s, d| s.records_changed(d));
}

fn for_tvs(app: &str) -> Result<One, String> {
    services().into_iter().find(|(n, s)| *n == app && !s.tv_folders().is_empty()).map(|(_, s)| s).ok_or(format!("{app} is not known here"))
}

/// The folders a TV's part of `app` is made from. An error for an app this
/// device knows nothing of, as from a newer version: a list without its part
/// would take it from the TV
pub fn tv_folders(app: &str) -> Result<&'static [&'static str], String> {
    for_tvs(app).map(|s| s.tv_folders())
}

pub fn tv_part(device: &Device, app: &str, given: &serde_json::Value, giving: &mut Giving) -> Result<TvPart, String> {
    for_tvs(app)?.tv_part(device, given, giving).map_err(|e| format!("{app}: {e}"))
}

pub fn tv_left(device: &Device, app: &str, record: &Record) -> Result<(), String> {
    for_tvs(app)?.tv_left(device, record).map_err(|e| format!("{app}: {e}"))
}

pub fn boxes_changed() {
    tell(SYNC, Path::new(""), "boxes_changed", &["boxes_changed"], WAIT, |s| s.boxes_changed());
}

pub fn boxes_known(device: &Device, boxes: &[BoxSeen]) {
    let boxes = boxes.to_vec();
    tell_sitting(device, SYNC, "boxes_known", WAIT_BEHIND, move |s, d| s.boxes_known(d, &boxes));
}

pub fn update_ready() -> Option<String> {
    answers("update_ready", Path::new(""), |s| s.update_ready()).into_iter().find_map(|(_, v)| v.flatten())
}

/// Whether the app is ending (a UI test's end, commonty-app's testexit.rs):
/// background loops stop taking new work
static STOPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn stopping() -> bool {
    STOPPING.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn stop() {
    STOPPING.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    // A lid closed while the app locks: the hours it was away count as one
    // short wait, not as the service's ten seconds
    #[test]
    fn time_away_is_no_time_to_forget_in() {
        let mut p = Patience::new(Duration::from_secs(10));
        p.spent(Duration::from_secs(8 * 3600));
        assert_eq!(p.0, Duration::from_millis(9800));
        // awake, it does run out, and not before
        let mut waits = 0;
        while !p.0.is_zero() {
            p.spent(Patience::TICK);
            waits += 1;
        }
        assert_eq!(waits, 98);
        let began = Instant::now();
        assert!(!Patience::new(Duration::from_millis(300)).until(|most| {
            std::thread::sleep(most);
            false
        }));
        assert!(began.elapsed() >= Duration::from_millis(300));
        assert!(Patience::new(Duration::ZERO).until(|_| true), "done is done, however late");
    }
}
