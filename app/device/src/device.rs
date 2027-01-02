//! This device: its key store, its storage client while unlocked, the lock
//! and the settings. The device key is only ever read here, into memory that
//! is wiped, and never crosses to the window
use commonty_app_core::commands::{self, Status, Thing, View};
use commonty_app_core::lock::{Lock, Why};
use commonty_app_core::names;
use commonty_app_core::settings::Settings;
use commonty_app_keystore::{self as keystore, KeyStore};
use commonty_storage::client::Client;
use commonty_storage::inbox;
use commonty_storage::keys::{DeviceKey, Keys};
use commonty_storage::merged;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::devkey::HeldKey;
use crate::account::Pending;
use crate::net::Net;
use crate::signin::{Config, Users};
use commonty_accounts_worker::service::State;
use commonty_app_authn::Authenticator;

/// How long a locking computer leaves the window to hand over what was typed.
/// Windows sleeps about 2 s after it says so: the keys are gone before that
const HAND_OVER: std::time::Duration = std::time::Duration::from_millis(if cfg!(windows) { 1_500 } else { 2_000 });

// By two clocks: one counts the time a computer sleeps, the other goes on
// whatever the time is set to
#[derive(Clone, Copy)]
struct Asked {
    wall: SystemTime,
    awake: std::time::Instant,
}

impl Asked {
    fn now() -> Asked {
        Asked { wall: SystemTime::now(), awake: std::time::Instant::now() }
    }

    // `HAND_OVER` has passed, or the clock went back: no telling how long it was
    fn over(&self) -> bool {
        self.awake.elapsed() >= HAND_OVER || self.wall.elapsed().map_or(true, |t| t >= HAND_OVER)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}


// when this device last took in what the others wrote (`view_age`)
pub(crate) const TAKEN_IN: &str = "taken-in-at";
const VIEW_UNKNOWN: u64 = 24 * 60 * 60;

// A device from before that was kept: when a box last answered, as its
// catalog says. Another device may have said so, by its own clock, so no later
// than this one last wrote its catalog
fn last_seen(view: &Client) -> Option<u64> {
    let seen = view.cat.seen.values().max().copied()?;
    let wrote = view.catalog_written()?;
    Some(seen.min(wrote))
}

/// The most a sync spends uploading before it lets the client go
pub const FLUSH_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);

// what the uploader last saw, for the status (which never waits)

const SET_UP_AGAIN: &str = "This device is being set up again. Try once more in a moment";

/// Where setting this device up again is (account.rs, sign_in_again)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Again {
    #[default]
    No,
    Tried,
    /// unlocked as before since: it does not go on
    GivenUp,
    /// its storage is open, or takes the old one's place
    TakesOver,
}

pub struct Inner {
    pub lock: Lock,
    pub client: Option<Client>,
    pub(crate) again: Again,
    settings: Settings,
    // when the client last synced, and the network it was on then; 0 for a
    // sync that is due
    pub synced: u64,
    // the last sync that took in what the others wrote (`view_age`): when it
    // began, by this device's clock; 0 when not read from the disk yet
    pub(crate) heard: u64,
    // when the newest sync began in which every box answered and every other
    // device's catalog was read, and in which sitting (`heard_whole`)
    pub(crate) heard_whole: Option<(u64, std::time::Instant)>,
    // when a sync last ended, whatever it brought; 0 for none since the start
    ended: u64,
    // whether that one ended well
    network: Option<String>,
    // the sitting as last read (0: locked), shared with Device::session
    seen: Arc<std::sync::atomic::AtomicU64>,
    // the client is out for work on the network (`with_client_away`): calls
    // that need it wait for it rather than finding the app locked
    pub(crate) away: bool,
    // out for one call (`with_client_lent`), not a sync: a sync waits for it
    lent: bool,
    // changes waiting for the client to come back from a sync: its next
    // step waits until they have had it, so they wait one step at most
    writers: usize,
    // syncs waiting for the client to begin: a large file's next step lets
    // them go first
    syncs: usize,
    // those whose turn it is to have the client, in the order they asked: it
    // goes to the first, and who asks later goes behind them. Background work
    // and a sync come in once they waited BEHIND
    line: std::collections::VecDeque<u64>,
    tickets: u64,
    // who has the client while it is out, and since when: said by the log
    holder: Option<Held>,
}

// how long the device's own background work waits for a sync before the sync
// gives way to it as well, and how long a sync lets every other go first
const BEHIND: std::time::Duration = std::time::Duration::from_secs(2);

/// Said in the log: a hold on the client this long, or a wait for it
const LONG_HOLD: std::time::Duration = std::time::Duration::from_millis(500);

/// Who took the client, by the place in the code: never what they did with it
#[derive(Clone, Copy)]
pub(crate) struct Held {
    by: &'static std::panic::Location<'static>,
    since: std::time::Instant,
}

impl Held {
    #[track_caller]
    pub(crate) fn now() -> Held {
        Held { by: std::panic::Location::caller(), since: std::time::Instant::now() }
    }
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.by.file(), self.by.line())
    }
}

// a hold that ended, said when it was long
impl Held {
    pub(crate) fn ended(&self) {
        let ms = self.since.elapsed();
        if ms >= LONG_HOLD {
            eprintln!("the client was held for {} ms by {self}", ms.as_millis());
        }
    }
}

/// The parts of a sync and how long each took, in one line of the log when
/// the whole was long: no names of files or people
struct Steps {
    began: std::time::Instant,
    last: std::time::Instant,
    took: Vec<(&'static str, u128)>,
}

impl Steps {
    fn begin() -> Steps {
        let now = std::time::Instant::now();
        Steps { began: now, last: now, took: Vec::new() }
    }
    fn done(&mut self, what: &'static str) {
        let now = std::time::Instant::now();
        self.took.push((what, (now - self.last).as_millis()));
        self.last = now;
    }
    fn say(&self, of: &str) {
        if self.began.elapsed() >= LONG_HOLD {
            let parts: Vec<String> = self.took.iter().map(|(w, ms)| format!("{w} {ms}")).collect();
            eprintln!("{of}: {} ms: {}", self.began.elapsed().as_millis(), parts.join(", "));
        }
    }
}

/// a recovery key being replaced: the current one, the new one, when it was
/// shown, and the groups of it to type back
pub type Replacing = (Keys, Keys, u64, Vec<u8>);

// what status() says of the saves kept here, as last read; None: could
// not be read. A count and a time, no secret: said while locked too
#[derive(Clone, Default)]
struct StatusFiles {
    unread: Option<Option<(usize, u64)>>,
}

/// The window's way to have the screens of these apps read again
pub type Page = Box<dyn Fn(&[&'static str]) + Send + Sync>;

// Told behind what was done here, by one thread at a time (`Device::tell`)
#[derive(Default)]
struct Telling {
    // the apps whose files changed, and which app changed them
    apps: crate::hooks::ChangedBy,
    // the apps whose screens read again
    page: std::collections::BTreeSet<&'static str>,
    // whether a thread is at it
    at_it: bool,
}

/// An address being served: dropping the second part stops it
pub type Served = (std::net::SocketAddr, Box<dyn Send>);

/// The device: a handle, so what runs beside it (a service's own thread,
/// hooks.rs) keeps it while it needs it
#[derive(Clone)]
pub struct Device(Arc<Parts>);

impl std::ops::Deref for Device {
    type Target = Parts;
    fn deref(&self) -> &Parts {
        &self.0
    }
}

/// run inside each step of `take_file`, given the client it holds
#[cfg(test)]
pub(crate) type InStep = Box<dyn FnMut(&mut Client) + Send>;

pub struct Parts {
    pub dir: PathBuf,
    pub store: Box<dyn KeyStore>,
    pub net: Net,
    inner: Mutex<Inner>,
    pub cfg: Config,
    pub users: Mutex<Option<Arc<Users>>>,
    // the S3 address on this computer (buckets.rs): gone with the lock
    pub(crate) s3: Mutex<Option<crate::buckets::Address>>,
    // one change to what is published at a time (buckets.rs)
    pub(crate) publishing: Mutex<()>,
    pub(crate) git_address: Mutex<Option<Served>>,
    pub(crate) keys: Mutex<Option<std::sync::Arc<commonty_accounts_limited::store::Store>>>,
    pub pending: Mutex<Pending>,
    // a recovery key being replaced: the current one and the new one, in
    // memory only, between showing the new key and the person saying it is saved
    // the old and new recovery keys of a replacement under way, and when it
    // began: forgotten after REPLACING_SECS
    pub replacing: Mutex<Option<Replacing>>,
    /// a code for adding a device, shown or read here
    pub offering: Mutex<Option<crate::account::Offering>>,
    // a new recovery key for a lost one, shown and not yet typed back
    pub asking: Mutex<Option<(Keys, u64, Vec<u8>)>>,
    // the users log as last checked
    pub seen: Mutex<Option<State>>,
    pub security: Option<Box<dyn Authenticator>>,
    pub passkey: Option<Box<dyn Authenticator>>,
    /// What the status says from memory, never from files or the system on
    /// each read (it is read every few seconds and must never wait): whether
    /// passkeys work here (Windows asks a system service), the account this
    /// device is bound to, and that it is set up, once known
    pub passkey_ok: std::sync::OnceLock<bool>,
    // outer None: account.json not read yet
    pub bound_kept: Mutex<Option<Option<crate::signin::Bound>>>,
    pub set_up_seen: std::sync::atomic::AtomicBool,
    pub online: crate::online::Online,
    // A pending lock denies new client work and closes IPC immediately.
    // Backend work already in flight may finish before releasing the state.
    pub locking: std::sync::atomic::AtomicUsize,
    // shared changes made whose copy this device did not keep (`shared_unkept`)
    pub(crate) unkept: std::sync::atomic::AtomicU64,
    // one at a time reads or writes the list of uploads on the disk (uploads.rs)
    pub(crate) uploads_list: Mutex<()>,
    // whether Files may write what earlier versions never stored (files.rs, ARRANGES)
    pub(crate) arranges: std::sync::atomic::AtomicBool,
    // whether files may go into a shared space (shared.rs, SPACE_WRITES)
    pub(crate) space_writes: std::sync::atomic::AtomicBool,
    // run inside each step of `take_file`, with the client held
    #[cfg(test)]
    pub(crate) in_step: Mutex<Option<InStep>>,
    // locks that are not through: what they forget may still be there
    ending: std::sync::atomic::AtomicUsize,
    // the last lock that lets the window hand over first: which sitting it
    // ends, and when it was asked for
    lock_asked: Mutex<Option<(u64, Asked)>>,
    // writes this device had no room for (`refused_for_room`)
    no_room: std::sync::atomic::AtomicU64,
    /// the window in front (desktop: focused); behind others, nothing reads
    /// storage on a timer
    pub in_front: std::sync::atomic::AtomicBool,
    /// the notifications shown and what a press opens (notes.rs): set once, by the shell
    pub notes: std::sync::OnceLock<commonty_shared_notify::Board>,
    /// the computer's lock locks the app too (the shell watches it), so its
    /// lock screen never has a note's words
    pub locks_with_computer: std::sync::atomic::AtomicBool,
    // the app the window shows; empty on Home, Settings and the like
    pub(crate) on_screen: Mutex<String>,
    // the person's clock, seconds ahead of UTC, as the window says; i32::MIN before it did
    pub(crate) clock_ahead: std::sync::atomic::AtomicI32,
    // the sitting as last read, for when the state is held (0: locked)
    seen_session: Arc<std::sync::atomic::AtomicU64>,
    // the sitting now, its epoch and one; 0 from the first moment of a lock
    sitting: std::sync::atomic::AtomicU64,
    // what the apps hold of it (sitting.rs)
    pub(crate) memory: crate::sitting::Memory,
    // the settings as last written, read without waiting on the state
    settings_copy: Mutex<Settings>,
    // the client is back from the network (`with_client_away`)
    back: std::sync::Condvar,
    // held by the unlock under way
    unlocking: Mutex<()>,
    // the waits begun for a sync under way, for the test of it
    #[cfg(test)]
    queued: std::sync::atomic::AtomicUsize,
    // how often `left` let go of what is kept
    #[cfg(test)]
    pub(crate) lefts: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    aged: std::sync::atomic::AtomicUsize,
    /// the live change feed: signals from the box followed (feed.rs)
    pub feed: crate::feed::Feed,
    /// sends what was saved here (send.rs)
    pub sender: crate::send::Sender,
    // Status::homes_short as the last sync found it; 0 for nothing to say
    homes_short: std::sync::atomic::AtomicUsize,
    // keep records are being signed beside the client
    // the sitting whose keep records are being signed, and one more: they
    // are counted from 0; 0: none
    keeping: std::sync::atomic::AtomicU64,
    // the account's box keys as this sitting knows them, and whether the
    // admin's is being looked after (box_keys.rs, control.rs)
    pub(crate) box_keys: Mutex<crate::box_keys::Known>,
    pub(crate) admin_looking: std::sync::atomic::AtomicBool,
    // Status's files not on the boxes and saves not read, refreshed where
    // they change (note_lost, note_unread): status() answers from memory,
    // never from the disk. None for a file that could not be read: unknown,
    // never "none"
    status_files: Mutex<StatusFiles>,
    // the names of files not on the boxes: the person's, so held for the
    // sitting only. None: not noted in it; Some(None): could not be read
    lost: crate::sitting::Held<Option<Option<Vec<String>>>>,
    /// the client's read copies, what reads run on (reads.rs)
    pub views: crate::reads::Views,
    /// services whose files a sync changed, for the window (lib.rs tells it)
    pub changed: Mutex<std::collections::BTreeSet<&'static str>>,
    /// how the window is told that an app's screens read again (`tell_page`):
    /// set once, by the shell
    pub page: std::sync::OnceLock<Page>,
    // what is still to be told of changes made on this device
    telling: Mutex<Telling>,
    /// the account may save new content, as last checked (an unlock, a
    /// sync): what the inbox is taken in by when the client comes back
    content_ok: std::sync::atomic::AtomicBool,
    /// the private networks: their records, router and interfaces (privnet.rs)
    pub privnet: crate::privnet::Privnet,
    /// signing in another way to set this device up again (a forgotten PIN,
    /// a cleared TPM): the new key and storage are made beside the old ones
    /// (account.rs, sign_in_again)
    pub again: std::sync::atomic::AtomicBool,
    // the account's mail key is still to be published (accountkey.rs)
    pub(crate) mail_key_due: std::sync::atomic::AtomicBool,
    /// held by each call of such a sign-in: one at a time
    pub(crate) setting_up: Mutex<()>,
    /// how long signing in waits for an answer, in milliseconds
    pub(crate) sign_in_wait: std::sync::atomic::AtomicU64,
    /// the last unlock found the device's key gone
    pub key_gone: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(crate) before_client_lock: Mutex<Option<Arc<std::sync::Barrier>>>,
    #[cfg(test)]
    sitting_ended: Mutex<Option<Arc<std::sync::Barrier>>>,
    #[cfg(test)]
    pub(crate) before_told: Mutex<Option<Arc<std::sync::Barrier>>>,
    // run by a send between its uploads and its last step, with no client held
    #[cfg(test)]
    pub(crate) before_tell: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // a test whose service never forgets does not wait LOCK_WAIT for it
    #[cfg(test)]
    pub(crate) lock_wait: std::sync::OnceLock<std::time::Duration>,
    /// calls that found the client out on the network and waited for it
    /// (`client_inner`): what the end-to-end tests hold Photos and Movies to
    #[cfg(any(test, feature = "testing"))]
    pub client_waits: std::sync::atomic::AtomicUsize,
    // the background work that has the client gives way at its next call to
    // a box, or in the middle of one, to whoever waits for it (net.rs)
    giving: Arc<crate::net::Giving>,
}

// The client out of the device's state: back on every way out, a panic
// included, unless its sitting ended meanwhile (then it is dropped, with its
// keys, and what it did not save is the next sync's: an unlock since opened
// the folder again, and only that client writes there: storage's folder.rs)
pub(crate) struct Lent<'a> {
    // the app it is lent to, if it said so
    by: Option<&'static str>,
    device: &'a Device,
    // the sitting it was taken in
    epoch: u64,
    // there until `drop`
    client: Option<Client>,
    held: Held,
    _out: crate::hooks::ClientOut,
}

/// The changing calls of one app (`Device::by`), each as the `Device`'s own
pub struct By<'a> {
    device: &'a Device,
    app: &'static str,
}

// a record that changes under every one of so many reads is left for later
const UPDATES: usize = 5;

impl By<'_> {
    pub fn with_client_mut<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.device.client_change(true, Some(self.app), f)
    }

    pub fn with_client_mut_bg<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.device.client_change(false, Some(self.app), f)
    }

    pub fn with_client_lent<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.device.lent_to(Some(self.app), f)
    }

    pub fn save_file(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.device.save_file_by(Some(self.app), name, bytes)
    }

    pub fn take_file(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.device.take_file_by(Some(self.app), name, false, reader)
    }

    // one of the app's own records, about to be written here
    fn writes(&self, name: &str) -> Result<(), String> {
        commonty_app_core::apps::declared(self.app, name)?;
        crate::plans::changed(&self.device.dir, name);
        Ok(())
    }

    /// `merged::update` of one of the app's records: read and changed with no
    /// client held, then written if nothing arrived meanwhile; else read again
    pub fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_core::apps::declared(self.app, name)?;
        for _ in 0..UPDATES {
            let made = self.device.with_client(|c| merged::prepare(c, name, join, change))?;
            if !made.writes() {
                return Ok(made.now);
            }
            crate::plans::changed(&self.device.dir, name);
            if self.with_client_mut(|c| made.write(c, name))?.is_some() {
                return Ok(made.now);
            }
        }
        Err(format!("{name} changed all the while"))
    }

    /// `merged::update_here`: with no box asked
    pub fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        self.writes(name)?;
        self.with_client_mut(|c| merged::update_here(c, name, join, change))
    }

    /// `merged::change_on`: what a person changed, made from `before`, which
    /// had the stamp `seen` (`merged::stamp`) when it was read. No box is
    /// asked. The record's stamp now, and the record
    pub fn change(&self, name: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(String, Vec<u8>), String> {
        self.writes(name)?;
        let seen = seen.and_then(merged::of_stamp);
        self.with_client_mut(|c| merged::change_on(c, name, join, seen, before, mine)).map(|(id, now)| (merged::stamp(id), now))
    }

    /// A new file, and its stamp
    pub fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<String, String> {
        self.writes(name)?;
        self.with_client_mut(|c| c.put(name, bytes).map_err(|e| self.device.write_failed(e))).map(merged::stamp)
    }

    /// A new file, never a new version of one: what has the name by the time
    /// it is in, brought by a sync it waited for, stays beside it
    pub fn take_new_file(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.device.take_file_by(Some(self.app), name, true, reader)
    }
}

impl Lent<'_> {
    pub(crate) fn to<T>(device: &Device, (epoch, client, held): (u64, Client, Held), by: Option<&'static str>, f: impl FnOnce(&mut Client) -> T) -> T {
        let mut lent = Lent { device, epoch, client: Some(client), held, by, _out: crate::hooks::ClientOut::begin(Arc::as_ptr(&device.0) as usize, epoch) };
        match lent.client.as_mut() {
            Some(c) => f(c),
            None => unreachable!("lent just now"),
        }
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        let changed = self.client.as_mut().map(|c| std::mem::take(&mut c.changed_in)).unwrap_or_default();
        let mut inner = self.device.inner();
        // `away` and `lent` are of the sitting now, reset at each lock
        if inner.lock.epoch() == self.epoch {
            inner.away = false;
            inner.lent = false;
            inner.holder = None;
            if let Some(mut c) = self.client.take().filter(|_| inner.lock.is_unlocked()) {
                self.device.came_back(&mut c, self.epoch);
                inner.client = Some(c);
            }
        }
        drop(inner);
        self.device.back.notify_all();
        self.held.ended();
        self.device.changed_here(self.by, changed.iter());
    }
}

impl Inner {
    // one that gave way to a change is due again at once
    pub(crate) fn sync_ended(&mut self, whole: bool) {
        self.ended = now();
        self.synced = if whole { self.ended } else { 0 };
    }

    // a place at the end of the line
    fn joins(&mut self) -> u64 {
        self.tickets += 1;
        self.line.push_back(self.tickets);
        self.tickets
    }

    // whether others go first: `mine`, the caller's own place, if it has one
    fn others_first(&self, mine: Option<u64>) -> bool {
        self.line.front().is_some_and(|f| Some(*f) != mine)
    }

    fn leaves(&mut self, mine: Option<u64>) {
        self.line.retain(|t| Some(*t) != mine);
    }

    fn locked(&mut self, why: Option<Why>) {
        if why.is_some() {
            // the files' keys go with the client, and what was attached;
            // and no program is served from the sitting before
            self.seen.store(0, std::sync::atomic::Ordering::SeqCst);
            self.client = None;
            // one still out on the network is this sitting's: it does not come
            // back, and the next sitting does not wait for it
            self.away = false;
            self.lent = false;
            self.holder = None;
        }
    }
}

#[cfg(desktop)]
fn update_ready() -> Option<String> {
    crate::hooks::update_ready()
}

// phones: the system's installer asks the person itself, no banner
#[cfg(not(desktop))]
fn update_ready() -> Option<String> {
    None
}

const SETTINGS: &str = "settings.json";

// the settings on the disk, those before kept beside. Over ones that cannot
// be read now nothing is written; damaged past help, they are set aside
fn keep_settings(dir: &Path, next: &Settings) -> Result<(), String> {
    use commonty_storage::kept;
    let path = dir.join(SETTINGS);
    match kept::read_or_last(&path, Settings::read) {
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            if let Some(b) = kept::read(&path).map_err(|e| e.to_string())? {
                kept::set_aside(&path, &b).map_err(|e| e.to_string())?;
            }
        }
        Err(e) => return Err(format!("this device's settings cannot be read now, so nothing was changed: {e}")),
        Ok(_) => {}
    }
    let bytes = serde_json::to_vec_pretty(next).map_err(|e| e.to_string())?;
    kept::write_keeping_last(&path, &bytes).map_err(|e| e.to_string())
}

/// The person's own files, each under the name it is shown as, none of the
/// apps' (docs/design/files.md, Names)
pub fn persons_files(c: &Client) -> Vec<commonty_storage::client::Listed> {
    let listed = c.list();
    let shown: Vec<_> = names::persons(listed.iter().map(|l| (l.name.as_str(), l.path.as_str()))).collect();
    listed.into_iter().zip(shown).filter_map(|(l, name)| name.map(|name| commonty_storage::client::Listed { name, ..l })).collect()
}

/// The stored name of the person's file shown as `name`: never an app's
pub fn persons_file(c: &Client, name: &str) -> Result<String, String> {
    let path = |n: &str| c.resolve(n).ok().map(|v| String::from_utf8_lossy(&v.path).into_owned());
    match names::find(name, path) {
        Some(at) => Ok(at),
        // one another device is still sending says so
        None => match c.resolve(&names::place(name)) {
            Err(e @ commonty_storage::Error::OnItsWay(_)) => Err(e.to_string()),
            _ => Err(format!("{name}: no such file")),
        },
    }
}

/// Where a save under the shown `name` goes: the file shown so, wherever it
/// lies, else a new one in the person's own place
fn persons_place(c: &Client, name: &str) -> String {
    persons_file(c, name).unwrap_or_else(|_| names::place(name))
}

impl Device {
    /// `persons_place`; refused where it would be a reserved name and this
    /// device writes none (files.rs, ARRANGES)
    pub fn place(&self, c: &Client, name: &str) -> Result<String, String> {
        self.writable(name, persons_place(c, name))
    }

    /// The stored name of the person's file `name`, to change or delete it
    pub fn to_change(&self, c: &Client, name: &str) -> Result<String, String> {
        self.writable(name, persons_file(c, name)?)
    }

    fn writable(&self, name: &str, at: String) -> Result<String, String> {
        if at != name && !self.arranges() {
            return Err(format!("{name}: Commonty keeps files of its own under that name"));
        }
        Ok(at)
    }

    pub(crate) fn arranges(&self) -> bool {
        self.arranges.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn open(dir: &Path) -> Device {
        Device::with_store(dir, keystore::open(dir))
    }

    pub fn with_store(dir: &Path, store: Box<dyn KeyStore>) -> Device {
        Device::with_parts(
            dir,
            store,
            Config::from_fleet(),
            commonty_app_authn::security_key(),
            commonty_app_authn::native_passkey(),
        )
    }

    pub fn with_parts(
        dir: &Path,
        store: Box<dyn KeyStore>,
        cfg: Config,
        security: Option<Box<dyn Authenticator>>,
        passkey: Option<Box<dyn Authenticator>>,
    ) -> Device {
        move_storage(dir);
        // setting the device up again, cut short: the part that needs no key
        if let Err(e) = crate::again::place(dir).and_then(|()| crate::again::carry(dir)) {
            eprintln!("setting this device up again goes on at the next unlock: {e}");
        }
        // the ones before stand in for damaged ones; ones that cannot be
        // read now are not written over (`keep_settings`)
        let settings = commonty_storage::kept::read_or_last(&dir.join(SETTINGS), Settings::read);
        if let Err(e) = &settings {
            eprintln!("settings: the defaults for now: {e}");
        }
        let settings = settings.ok().flatten().map_or_else(Settings::default, |s| s.0);
        let seen: Arc<std::sync::atomic::AtomicU64> = Default::default();
        let settings_copy = settings.clone();
        let d = Device(Arc::new(Parts {
            dir: dir.to_path_buf(),
            store,
            net: Net::default(),
            inner: Mutex::new(Inner {
                lock: Lock::new(settings.idle_minutes),
                client: None,
                again: Again::No,
                settings,
                synced: 0,
                heard: 0,
                heard_whole: None,
                ended: 0,
                network: None,
                seen: seen.clone(),
                away: false,
                lent: false,
                writers: 0,
                syncs: 0,
                line: Default::default(),
                tickets: 0,
                holder: None,
            }),
            cfg,
            users: Mutex::new(None),
            s3: Mutex::new(None),
            publishing: Mutex::new(()),
            git_address: Mutex::new(None),
            keys: Mutex::new(None),
            pending: Mutex::new(Pending::None),
            replacing: Mutex::new(None),
            offering: Mutex::new(None),
            asking: Mutex::new(None),
            seen: Mutex::new(None),
            security,
            passkey,
            passkey_ok: std::sync::OnceLock::new(),
            bound_kept: Mutex::new(None),
            set_up_seen: std::sync::atomic::AtomicBool::new(false),
            online: Default::default(),
            locking: Default::default(),
            unkept: Default::default(),
            uploads_list: Default::default(),
            arranges: std::sync::atomic::AtomicBool::new(crate::files::ARRANGES),
            space_writes: std::sync::atomic::AtomicBool::new(crate::shared::SPACE_WRITES),
            #[cfg(test)]
            in_step: Mutex::new(None),
            ending: Default::default(),
            lock_asked: Default::default(),
            no_room: Default::default(),
            in_front: std::sync::atomic::AtomicBool::new(true),
            notes: Default::default(),
            locks_with_computer: Default::default(),
            on_screen: Default::default(),
            clock_ahead: std::sync::atomic::AtomicI32::new(i32::MIN),
            seen_session: seen.clone(),
            sitting: Default::default(),
            memory: Default::default(),
            settings_copy: Mutex::new(settings_copy),
            back: std::sync::Condvar::new(),
            unlocking: Mutex::new(()),
            #[cfg(test)]
            queued: Default::default(),
            #[cfg(test)]
            lefts: Default::default(),
            #[cfg(test)]
            aged: Default::default(),
            feed: Default::default(),
            sender: Default::default(),
            homes_short: Default::default(),
            keeping: Default::default(),
            box_keys: Default::default(),
            admin_looking: Default::default(),
            status_files: Mutex::new(StatusFiles { unread: Some(None) }),
            lost: Default::default(),
            views: Default::default(),
            content_ok: Default::default(),
            changed: Default::default(),
            page: Default::default(),
            telling: Default::default(),
            privnet: Default::default(),
            again: Default::default(),
            mail_key_due: Default::default(),
            setting_up: Default::default(),
            sign_in_wait: std::sync::atomic::AtomicU64::new(crate::account::SIGN_IN_WAIT.as_millis() as u64),
            key_gone: Default::default(),
            #[cfg(test)]
            before_client_lock: Mutex::new(None),
            #[cfg(test)]
            sitting_ended: Mutex::new(None),
            #[cfg(test)]
            before_told: Mutex::new(None),
            #[cfg(test)]
            before_tell: Mutex::new(None),
            #[cfg(test)]
            lock_wait: Default::default(),
            #[cfg(any(test, feature = "testing"))]
            client_waits: Default::default(),
            giving: Default::default(),
        }));
        // saves kept from before this start, for status() to say from memory
        d.note_unread();
        d
    }

    pub fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        // a panic elsewhere leaves the state as it was; keep going
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn storage_dir(&self) -> PathBuf {
        self.dir.join(STORAGE)
    }

    /// where a sign-in makes its storage: beside the old one while the
    /// device is set up again (account.rs, sign_in_again)
    pub fn signin_dir(&self) -> PathBuf {
        if self.again.load(std::sync::atomic::Ordering::SeqCst) {
            return self.dir.join(AGAIN).join(STORAGE);
        }
        self.storage_dir()
    }

    /// This device belongs to an account: signed up, approved, or set up
    /// before sign-in by the storage command (an account, or a master-key
    /// file from before per-device keys)
    pub fn set_up(&self) -> bool {
        use std::sync::atomic::Ordering;
        // set up stays set up: once seen, it is not asked of the disk again
        if self.set_up_seen.load(Ordering::SeqCst) {
            return true;
        }
        let d = self.storage_dir();
        let yes = d.join("account").exists() || d.join("key").exists();
        if yes {
            self.set_up_seen.store(true, Ordering::SeqCst);
        }
        yes
    }

    /// Never waits on a program's request under way
    pub fn settings(&self) -> Settings {
        self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(&self) -> Status {
        let (unlocked, settings) = {
            let mut inner = self.inner();
            let why = inner.lock.tick(now());
            self.locked_now(&mut inner, why);
            (inner.lock.is_unlocked(), inner.settings.clone())
        };
        let (holding, joining) = self.pending_view();
        let guest = self.bound().is_some_and(|b| b.guest);
        let crash_waiting = crate::crash::waiting(&settings);
        let files = self.status_files.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let lost = self.lost.with(|| self.sitting(), |l| l.clone()).flatten();
        let here_alone = if unlocked { Some([0; 2]) } else { commonty_storage::unsent::files_alone(&self.storage_dir()) };
        Status {
            set_up: self.set_up(),
            unlocked,
            needs_pin: self.store.needs_pin(),
            needs_lock: !unlocked && self.store.ready() == Err(commonty_app_keystore::Error::NoLock),
            key_gone: self.key_gone.load(std::sync::atomic::Ordering::SeqCst),
            ended_for: if unlocked { Vec::new() } else { crate::hooks::ended_for(&self.dir) },
            key_store: self.store.kind().to_string(),
            version: env!("COMMONTY_APP_VERSION").to_string(),
            sign_in: self.ways(),
            settings,
            account: if unlocked { self.account_view() } else { None },
            holding,
            joining,
            username: self.bound().filter(|b| !b.joining).map(|b| b.username),
            mail_domain: self.cfg.domain.clone(),
            update_ready: update_ready(),
            offline: unlocked && self.online.offline(),
            clock_wrong: unlocked && commonty_storage_net::remote::clock_off().is_some(),
            can_scan: cfg!(target_os = "android"),
            git_read_only: cfg!(target_os = "android"),
            organisations: crate::shared::ORGANISATIONS,
            developer: cfg!(desktop),
            apps: if guest { vec!["games".into()] } else { commonty_app_core::apps::BUILT.iter().filter(|a| commonty_app_core::apps::fits(a, phone_memory())).map(|a| a.to_string()).collect() },
            guest,
            uploads: if unlocked { self.sender.status() } else { Default::default() },
            lock_previews: cfg!(target_os = "android"),
            users_forked: self.users_forked(),
            shared_protection: if unlocked { self.shared_protection_status() } else { None },
            protects: commonty_storage::protection::ON,
            files_alone: here_alone.map(|n| n[0]),
            apps_alone: here_alone.map(|n| n[1]),
            not_on_boxes_unknown: lost == Some(None),
            not_on_boxes: lost.flatten().unwrap_or_default(),
            homes_short: Some(self.homes_short.load(std::sync::atomic::Ordering::SeqCst)).filter(|n| unlocked && *n > 0),
            unread_saves_unknown: files.unread.is_none(),
            unread_saves: files.unread.flatten().map(|(count, oldest)| commonty_app_core::commands::UnreadSaves { count, oldest }),
            crash_waiting,
            files_folder: serde_json::Value::Null,
        }
    }

    /// Why the users log is no longer trusted, from this device's own check
    /// or its boxes' copy (the feed brings their heads)
    fn users_forked(&self) -> Option<String> {
        let mine = self.users.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|u| u.forked());
        mine.or_else(|| self.privnet.held().and_then(|k| k.forked()))
    }

    /// The services this device talks to, by where they are
    fn services(&self) -> Vec<(&'static str, String)> {
        use crate::online::{MAIL, STORAGE, USERS};
        let storage = self
            .with_client(|c| Ok(crate::net::relay(c)))
            .ok()
            .flatten()
            .or_else(|| self.cfg.storage_url.clone());
        [(USERS, self.cfg.users_url.clone()), (STORAGE, storage), (MAIL, self.cfg.mail_url.clone())]
            .into_iter()
            .filter_map(|(name, url)| Some((name, url?)))
            .collect()
    }

    /// Whether the services answer, asked now while unlocked (locked,
    /// nothing is asked and nothing is down). Some(offline) when that changed
    pub fn check_online(&self) -> Option<bool> {
        if !self.inner().lock.is_unlocked() {
            return self.online.clear().then_some(false);
        }
        let changed = self.online.check(&self.services(), now(), crate::online::answers);
        changed.then(|| self.online.offline())
    }

    /// "Try now": asked again, and once back a sync at once. Whether still
    /// offline, and whether that changed
    pub fn try_now(&self) -> (bool, bool) {
        let changed = self.check_online().is_some();
        let offline = self.online.offline();
        if !offline {
            self.inner().synced = 0;
            self.sync_if_due(crate::net::network_now());
        }
        (offline, changed)
    }

    /// Unlock and do everything an unlock does, the network included, before
    /// answering: the tests, which look at what the sync brought
    #[cfg(any(test, feature = "testing"))]
    pub fn unlock(&self, pin: Option<&str>) -> Result<(), String> {
        self.unlock_now(pin, &|k| self.check_standing(k.as_ref()))?;
        self.after_unlock();
        Ok(())
    }

    /// Whether uploads are allowed, asked again once the users service answers
    pub(crate) fn content_allowed_again(&self) {
        let allowed = self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_ok();
        self.content_ok.store(allowed, std::sync::atomic::Ordering::SeqCst);
    }

    /// What an unlock waits for, and nothing on the boxes: the device key
    /// opened with the key store's own check (a TPM unseal, about 0.75 s on
    /// the admin's laptop), the files opened from this device, and
    /// `standing`: whether this device is still the account's, so a device
    /// removed never shows Home. Home draws from what the device holds; the
    /// boxes are reached behind it (`after_unlock`)
    pub fn unlock_now(&self, pin: Option<&str>, standing: &dyn Fn(Arc<dyn DeviceKey>) -> Result<(), String>) -> Result<(), String> {
        if !self.set_up() {
            return Err("this device is not set up".into());
        }
        let pin = pin.filter(|p| !p.is_empty());
        let began = std::time::Instant::now();
        self.tick();
        // a lock that comes during the slow work below wins over this unlock
        let ticket = {
            let inner = self.inner();
            if inner.again == Again::TakesOver {
                return Err(SET_UP_AGAIN.into());
            }
            inner.lock.begin_unlock()
        };
        // one at a time: the files opened twice, only the later one writes
        let _one = self.unlocking.lock().unwrap_or_else(|e| e.into_inner());
        let key = self.go_on_again(pin).and_then(|()| HeldKey::load(self.store.as_ref(), pin)).inspect_err(|e| {
            self.key_gone.store(e == crate::devkey::KEY_GONE, std::sync::atomic::Ordering::SeqCst);
        })?;
        self.key_gone.store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(pin) = pin.filter(|_| self.store.needs_pin()) {
            // tried again at the next unlock; not while a sign-in is using them
            if let Some(_up) = self.not_setting_up() {
                if let Err(e) = crate::devkey::one_pin(self.store.as_ref(), &self.dir, pin) {
                    eprintln!("the keys under another PIN are not all gone yet: {e}");
                }
            }
        }
        crate::hooks::ended_said(&self.dir);
        // open already (an unlock asked for twice): the client there stays
        {
            let mut inner = self.inner();
            if inner.lock.is_unlocked() {
                return inner.lock.finish_unlock(ticket, now()).then_some(()).ok_or_else(|| "locked again while unlocking".into());
            }
        }
        let transport_secret = key.transport_secret();
        let unsealed = began.elapsed().as_millis();
        let mut client = Client::open_with(&self.storage_dir(), Arc::new(key), commonty_storage::FleetConfig::app(None)).map_err(|e| e.to_string())?;
        client.set_carried(crate::saves::folder(&self.storage_dir()).carried());
        client.take_in_first = true;
        let opened = began.elapsed().as_millis();
        standing(client.device_key())?;
        // `standing` fetched and checked the log: the root to stand on before
        // the first sync (none if it could not: a device's hand-over waits)
        client.root_anchor = self.root_anchor_seen();
        self.sender.opened(client.damaged_at(), now());
        self.keep_device_public(&client.device_key().public());
        let checked = began.elapsed().as_millis();
        let mut inner = self.inner();
        if inner.again == Again::TakesOver {
            return Err(SET_UP_AGAIN.into());
        }
        if !inner.lock.finish_unlock(ticket, now()) {
            // the client and its keys are dropped here
            return Err("locked again while unlocking".into());
        }
        // unlocking as before gives up setting the device up again
        if inner.again == Again::Tried {
            inner.again = Again::GivenUp;
            // else the call that runs now ends it
            if self.setting_up.try_lock().is_ok() {
                self.again_ended(&mut inner);
            }
        }
        let mut client = client;
        // a sync never holds the client long for uploads: the uploader
        // takes them (upload_loop), this only if a sync comes first
        client.flush_budget = Some(FLUSH_BUDGET);
        client.keep_prefixes = crate::reads::KEPT.iter().map(|p| p.to_string()).collect();
        client.keep_always = crate::reads::ALWAYS.iter().map(|p| p.to_string()).collect();
        client.cached_apart = crate::plans::STORED_FIRST.iter().map(|p| p.to_string()).collect();
        inner.client = Some(client);
        inner.heard = 0;
        // a sync is due at once, behind Home
        inner.synced = 0;
        let epoch = inner.lock.epoch();
        if let Some(c) = &inner.client {
            self.views.changed(c, epoch);
            crate::plans::at_unlock(&self.dir, c, epoch);
        }
        self.begin_sitting(epoch);
        drop(inner);
        // the sitting known at once: reads that never wait go by it
        let _ = self.session();
        // Photos' and Movies' (hooks.rs)
        crate::hooks::keep_keys(self);
        self.uploads_go_on();
        // a lock from now on wins: its epoch is later than this one
        self.net.start_transport(&transport_secret, &self.cfg.transport_relays, epoch);
        drop(transport_secret);
        // the copy reads go by had no box until the first step behind Home
        // ended, a minute away from home: what was read until then failed
        {
            let mut inner = self.inner();
            if inner.lock.epoch() == epoch && inner.lock.is_unlocked() {
                if let Some(c) = inner.client.as_mut() {
                    self.net.hold(c);
                    self.views.changed(c, epoch);
                }
            }
        }
        eprintln!("unlock: key opened {unsealed} ms, files {opened} ms, standing {checked} ms");
        Ok(())
    }

    /// Behind Home, after an unlock: the boxes tried side by side, then with
    /// the client out of the state (the window's calls wait for it, its
    /// status never does) the boxes learnt and reached, what was saved while
    /// locked taken in, a sync, the mail key. A device the boxes say was
    /// dropped from the account locks, as at any sync
    pub fn after_unlock(&self) {
        let began = std::time::Instant::now();
        // whether or not a box answers
        self.here_soon();
        self.opened_look();
        self.net.probe();
        let probed = began.elapsed().as_millis();
        let network = crate::net::network_now();
        let content = self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_ok();
        self.content_ok.store(content, std::sync::atomic::Ordering::SeqCst);
        // in steps, the client back between them: a change the window asks
        // for waits for one step at most, never the whole of it (reads
        // never wait at all: reads.rs)
        let limit = self.declared().map(|d| d.storage);
        // waited for: a send under way does none of this
        let mut steps = Steps::begin();
        let reached = self.client_away(true, |client| {
            steps.done("waited");
            client.limit = limit;
            self.learn_boxes(client);
            steps.done("fleet's boxes");
            self.net.connect(client);
            steps.done("connected");
            self.net.locate(client);
            steps.done("where they are");
            // the boxes reached: Photos and Movies read with no client from here
            crate::plans::renew(self, client);
            if content {
                if let Err(e) = crate::again::give(&self.dir, client) {
                    eprintln!("{e}");
                }
                if let Err(e) = client.take_inbox() {
                    eprintln!("saved while locked, not taken in yet: {e}");
                }
            }
            self.note_lost(client);
            steps.done("inbox");
        });
        steps.say("before an unlock's sync");
        self.note_unread();
        if reached.is_none() {
            return;
        }
        crate::hooks::client_synced(self);
        if content {
            // big saves: the drive's own from this sitting it commits in
            // order with its other changes; those from before, now
            crate::hooks::take_staged(self);
        }
        let done = self.steps(true);
        if done.as_ref().is_some_and(|r| r.is_ok()) {
            // the users service asked with nobody kept from the client
            if let Ok(view) = self.read_copy() {
                self.publish_mail_key(&view);
            }
        }
        match done {
            None => return,
            Some(Err(e)) => {
                eprintln!("{e}");
                self.lock(Why::Asked);
                return;
            }
            Some(Ok(_)) => {}
        }
        {
            let mut inner = self.inner();
            // one that gave way to a change goes on at the loop's next look
            let whole = !self.giving.gave_way();
            inner.sync_ended(whole);
            inner.network = network;
        }
        eprintln!("unlock, behind Home: boxes tried {probed} ms, synced {} ms", began.elapsed().as_millis());
        // a replaced recovery key still to tell the users service
        let _ = self.send_root_step();
        self.send_users_pending();
        // the order of git repositories' records, at the users service (hooks.rs)
        crate::hooks::users_ready(self);
        // the fleet owner's app takes the pinned boxes nobody owns yet
        match self.claim_pinned() {
            Ok(claimed) if !claimed.is_empty() => eprintln!("claimed {} pinned boxes", claimed.len()),
            Ok(_) => {}
            Err(e) => eprintln!("pinned boxes not claimed yet: {e}"),
        }
        // boxes installed from this device's sticks, waiting for it
        match self.complete_claims() {
            Ok(added) if !added.is_empty() => eprintln!("added {} boxes from install sticks", added.len()),
            Ok(_) => {}
            Err(e) => eprintln!("boxes from install sticks not added yet: {e}"),
        }
        // boxes that joined before they got their own copy of whose they are
        match self.seal_to_old_boxes() {
            Ok(sealed) if !sealed.is_empty() => eprintln!("sealed their owner's copy to {} boxes", sealed.len()),
            Ok(_) => {}
            Err(e) => eprintln!("old boxes not sealed to yet: {e}"),
        }
        if crate::shared::ORGANISATIONS {
            if let Err(error) = self.shared_maintenance() { eprintln!("shared sync: {error}"); }
            self.space_sent();
        }
        // the services' own passes (hooks.rs): Photos' weekly freeing, its
        // watched folders, and the dates and pictures an earlier version left out
        crate::hooks::after_unlock(self);
    }

    /// Work on the network with the client, without holding the state while
    /// it goes on: the client is taken out, the window's calls that need it
    /// wait for it, and it goes back unless the app locked meanwhile (then
    /// it is dropped, with its keys). None when there was no client to take
    #[track_caller]
    pub fn with_client_away<T>(&self, f: impl FnOnce(&mut Client) -> T) -> Option<T> {
        self.client_away(false, f)
    }

    /// The same, never waited for: None too while a call or a sync has the
    /// client, or a change waits for it
    #[track_caller]
    pub fn with_client_if_home<T>(&self, f: impl FnOnce(&mut Client) -> T) -> Option<T> {
        let out = {
            let mut inner = self.inner();
            if inner.away || inner.writers > 0 || inner.others_first(None) || !inner.lock.is_unlocked() {
                return None;
            }
            self.take_out(&mut inner)?
        };
        Some(Lent::to(self, out, None, f))
    }

    // reads go on from this copy meanwhile (reads.rs)
    #[track_caller]
    fn take_out(&self, inner: &mut Inner) -> Option<(u64, Client, Held)> {
        let c = inner.client.take()?;
        let epoch = inner.lock.epoch();
        self.views.changed(&c, epoch);
        inner.away = true;
        let held = Held::now();
        inner.holder = Some(held);
        Some((epoch, c, held))
    }

    // out for a call that gives it back soon
    #[track_caller]
    pub(crate) fn lend(&self, inner: &mut Inner) -> Option<(u64, Client, Held)> {
        let out = self.take_out(inner)?;
        inner.lent = true;
        Some(out)
    }

    // `wait`: another sync that has the client is waited for too, for a
    // caller whose news that sync may have read the boxes too early to see
    #[track_caller]
    fn client_away<T>(&self, wait: bool, f: impl FnOnce(&mut Client) -> T) -> Option<T> {
        let out = {
            let mut inner = self.inner();
            // a call that borrowed it gives it back soon, and changes waiting
            // since the last step go first; a sync under way is this sync
            // already, unless it is to be waited for. After BEHIND it has a
            // place in the line
            inner.syncs += 1;
            let (began, mut mine) = (std::time::Instant::now(), None);
            while inner.lent || (wait && inner.away) || (!inner.away && (inner.others_first(mine) || (mine.is_none() && inner.writers > 0))) {
                #[cfg(test)]
                self.queued.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let left = BEHIND.saturating_sub(began.elapsed());
                if mine.is_none() && left.is_zero() {
                    mine = Some(inner.joins());
                    #[cfg(test)]
                    self.aged.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    continue;
                }
                inner = match mine {
                    Some(_) => self.back.wait(inner).unwrap_or_else(|e| e.into_inner()),
                    None => self.back.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0,
                };
            }
            if mine.is_some() {
                inner.leaves(mine);
            }
            inner.syncs -= 1;
            // a large file's next step may be waiting on the last of them
            self.back.notify_all();
            if inner.away || !inner.lock.is_unlocked() {
                return None;
            }
            self.take_out(&mut inner)?
        };
        let giving = self.giving.clone();
        Some(Lent::to(self, out, None, |c| giving.within(|| f(c))))
    }

    // The client back from the network, the state held: what was saved into
    // the inbox meanwhile taken in, and its copy for reads from now on
    fn came_back(&self, client: &mut Client, epoch: u64) {
        if self.views.any_written() && self.content_ok.load(std::sync::atomic::Ordering::SeqCst) {
            match client.take_inbox() {
                Ok(_) => self.views.taken_in(),
                Err(e) => eprintln!("saved while syncing, not taken in yet: {e}"),
            }
            self.note_unread();
            // told of when it was saved
            client.changed_in.clear();
        }
        self.views.changed(client, epoch);
    }

    /// Unlocked now, without waiting for the client while it is out on
    /// the network
    pub fn unlocked_now(&self) -> Result<(), String> {
        if self.is_locking() {
            return Err("locked".into());
        }
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
            return Err("locked".into());
        }
        Ok(())
    }

    /// The client lent out for `f`, waited for if it is out already, and the
    /// device's state not held while `f` runs (it may wait on the boxes); a
    /// lock meanwhile keeps it from coming back
    #[track_caller]
    pub fn with_client_lent<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.lent_to(None, f)
    }

    // what was saved earlier and waits goes in before a person's change (saves.rs)
    pub(crate) fn waiting_first(&self, c: &mut Client, epoch: u64) {
        crate::saves::folder(&self.storage_dir()).give_first(c, |c| self.views.changed(c, epoch));
    }

    /// A change, if the client is here and free this moment: None, and
    /// nothing done, while a sync or another call has it
    #[track_caller]
    pub(crate) fn change_at_once<T>(&self, by: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<Option<T>, String> {
        use std::sync::atomic::Ordering;
        let out = {
            let mut inner = self.inner();
            let why = inner.lock.tick(now());
            self.locked_now(&mut inner, why);
            if self.locking.load(Ordering::SeqCst) > 0 || !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
                return Err("locked".into());
            }
            if inner.away {
                return Ok(None);
            }
            self.lend(&mut inner).ok_or("locked")?
        };
        let epoch = out.0;
        Lent::to(self, out, by, |c| {
            self.waiting_first(c, epoch);
            f(c)
        })
        .map(Some)
    }

    #[track_caller]
    pub(crate) fn lent_to<T>(&self, by: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        let began = std::time::Instant::now();
        let out = {
            let mut inner = self.client_inner(true)?;
            if !inner.lock.is_unlocked() {
                return Err("locked".into());
            }
            self.lend(&mut inner).ok_or("locked")?
        };
        let epoch = out.0;
        let waited = began.elapsed().as_millis();
        if waited >= 50 {
            eprintln!("the client waited for {waited} ms");
        }
        let done = Lent::to(self, out, by, |c| {
            self.waiting_first(c, epoch);
            f(c)
        });
        // what the call could not do since is no fault of the boxes' or the disk's
        if done.is_err() && self.sitting() != Some(epoch) { Err("locked".into()) } else { done }
    }

    // what status() says of files not on the boxes, read where it changes
    // (a sync, the missing check, an unlock, a bundle set apart, a send while
    // there are any): a disk read here, none there
    pub(crate) fn note_lost(&self, c: &Client) {
        let of = self.sitting();
        // of a sitting that ended: another has a newer client
        if c.replaced() {
            return;
        }
        let names = c.files_not_on_boxes_read();
        // not known counts too. Locked in between: only more than were known;
        // another sitting has its own
        let n = names.as_ref().map_or(1, |n| n.len());
        match self.sitting() {
            now if now.is_some() && now == of => self.sender.missing(n),
            None => self.sender.missing(n.max(self.sender.status().missing)),
            _ => {}
        }
        let lost = match names {
            Ok(names) => Some(names.into_iter().filter(|n| !n.starts_with('.')).collect()),
            Err(e) => {
                eprintln!("which files are not on the boxes is not known: {e}");
                None
            }
        };
        self.put_lost(of, lost);
    }

    // kept only while sitting `of`, in which it was read, still stands: a
    // read that ends after a lock puts nothing back
    fn put_lost(&self, of: Option<u64>, lost: Option<Vec<String>>) {
        let _ = self.lost.with(|| self.sitting().filter(|n| Some(*n) == of), |l| *l = Some(lost));
    }

    // what status() says of saves kept here that could not be read, read
    // where it changes (start, a save into the inbox, the inbox taken in)
    pub(crate) fn note_unread(&self) {
        let unread = match commonty_storage::inbox::unread_read(&self.storage_dir()) {
            Ok(u) => Some(u),
            Err(e) => {
                eprintln!("the saves kept here are not known: {e}");
                None
            }
        };
        self.status_files.lock().unwrap_or_else(|e| e.into_inner()).unread = unread;
    }

    /// A sync, with the boxes tried side by side first: offline is not an
    /// error, being dropped from the account is
    /// in three steps, the client back between them (`with_client_away`):
    /// the catalogs taken in, then saved and told, then the rest; None when
    /// there was no client to take
    pub(crate) fn sync_steps(&self) -> Option<Result<(), String>> {
        self.steps(false).map(|r| r.map(|_| ()))
    }

    /// A sync now, one under way waited for first; whether it was whole and
    /// ended well
    pub fn sync_whole(&self) -> Result<bool, String> {
        match self.steps(true) {
            None => Err("locked".into()),
            Some(Ok(whole)) => {
                let gave = self.giving.gave_way();
                self.inner().sync_ended(!gave);
                Ok(whole && !gave)
            }
            Some(Err(e)) => {
                eprintln!("{e}");
                self.lock(Why::Asked);
                Err("locked".into())
            }
        }
    }

    fn steps(&self, wait: bool) -> Option<Result<bool, String>> {
        let before = self.read_copy().ok();
        let out = self.sync_steps_inner(wait);
        if let (Some(before), Ok(after)) = (before, self.read_copy()) {
            self.refreshed(&before, after);
        }
        self.publish_mail_key_due();
        out
    }

    /// The calls that change files, said to come from `app`: every app but
    /// that one is then told of the change (`Service::synced`). An app makes
    /// its changes through this; one made without is told to all
    pub fn by(&self, app: &'static str) -> By<'_> {
        By { device: self, app }
    }

    /// Files under these names changed on this device, by `by` if it is known:
    /// the other apps are told (`Service::synced`) behind it, by one thread at
    /// a time and at most every TELL_PACE, so the call that changed them waits
    /// for nobody
    pub(crate) fn changed_here(&self, by: Option<&'static str>, names: impl Iterator<Item = impl AsRef<str>>) {
        let apps: Vec<_> = names.flat_map(|n| crate::reads::apps_of(n.as_ref())).map(|a| (a, by)).collect();
        if !apps.is_empty() {
            self.tell(|t| t.apps.extend(apps));
        }
    }

    /// The screens of `app` read again (`changed(services)` on the page), as
    /// after a sync: work behind the window is done, or `synced` told it of
    /// another app's change. Never waits; often called, told a few times a
    /// second. Nothing while locked
    pub fn tell_page(&self, app: &'static str) {
        self.tell(|t| {
            t.page.insert(app);
        });
    }

    fn tell(&self, add: impl FnOnce(&mut Telling)) {
        const TELL_PACE: std::time::Duration = std::time::Duration::from_millis(250);
        if self.sitting().is_none() {
            return;
        }
        fn telling(d: &Device) -> std::sync::MutexGuard<'_, Telling> {
            d.telling.lock().unwrap_or_else(|e| e.into_inner())
        }
        let mut t = telling(self);
        add(&mut t);
        if std::mem::replace(&mut t.at_it, true) {
            return;
        }
        drop(t);
        let d = self.clone();
        let begun = std::thread::Builder::new().name("changed here".into()).spawn(move || loop {
            let (apps, page) = {
                let mut t = telling(&d);
                if t.apps.is_empty() && t.page.is_empty() {
                    t.at_it = false;
                    return;
                }
                (std::mem::take(&mut t.apps), std::mem::take(&mut t.page))
            };
            if let Some(shows) = d.page.get().filter(|_| !page.is_empty() && d.sitting().is_some()) {
                shows(&page.into_iter().collect::<Vec<_>>());
            }
            crate::hooks::changed_here(&d, &apps);
            if !apps.is_empty() {
                d.here_soon();
            }
            std::thread::sleep(TELL_PACE);
        });
        if begun.is_err() {
            // told with the next change
            telling(self).at_it = false;
        }
    }

    // After a sync, behind the window: the services whose files changed
    // noted for it (it reads them again), and the small files screens draw
    // from that are not on the device yet read now, on the read copy, so
    // they are kept (storage's `keep_prefixes`) and the next screen reads
    // them from here
    fn refreshed(&self, before: &Client, after: Arc<Client>) {
        self.note_lost(&after);
        self.note_unread();
        let mut old: std::collections::HashMap<String, _> =
            before.list().into_iter().map(|l| (l.name, l.version)).collect();
        let (mut services, mut apps) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        let mut changed = |name: &str| {
            services.extend(crate::reads::screens_of(name));
            apps.extend(crate::reads::apps_of(name));
        };
        for l in after.list() {
            if old.remove(&l.name) != Some(l.version) {
                changed(&l.name);
            }
        }
        // what is left was deleted
        if !old.is_empty() {
            old.keys().for_each(|name| changed(name));
            services.extend(["files", "home"]);
        }
        if !services.is_empty() {
            apps.extend(&services);
            crate::hooks::synced(self, &apps);
            self.changed.lock().unwrap_or_else(|e| e.into_inner()).extend(services);
        }
        std::thread::spawn(move || {
            keep_missing(&after);
        });
    }

    fn sync_steps_inner(&self, wait: bool) -> Option<Result<bool, String>> {
        let mut steps = Steps::begin();
        let out = self.sync_steps_timed(wait, &mut steps);
        steps.say("sync");
        self.net.say_spent(steps.began.elapsed() >= LONG_HOLD);
        out
    }

    fn sync_steps_timed(&self, wait: bool, steps: &mut Steps) -> Option<Result<bool, String>> {
        self.net.probe();
        steps.done("boxes tried");
        let reading_only = self.bound().is_some() && self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_err();
        self.content_ok.store(!reading_only, std::sync::atomic::Ordering::SeqCst);
        let (asked, began) = (now(), std::time::Instant::now());
        let (mut keys_before, mut told, mut took_in) = (None, false, false);
        let took = self.client_away(wait, |client| {
            if self.bound().is_some() {
                client.set_reading_only(reading_only);
            }
            client.keeps_elsewhere = true;
            keys_before = self.box_keys_before(client);
            client.sync_take()
        })?;
        steps.done("taken in");
        // what a box did not say or this device could not keep is no whole sync
        let mut whole = false;
        match took {
            Ok(t) => match self.client_away(wait, |client| client.sync_finish(t)) {
                Some(Ok(done)) => {
                    whole = done.whole;
                    took_in = done.took_in();
                    told = took_in && done.published > 0;
                    self.note_heard_whole(whole, began);
                    if done.took_in() && !self.giving.left_calls() {
                        self.took_in(asked);
                    } else {
                        eprintln!("sync: {} of {} boxes listed, {} catalogs not read", done.listed, done.boxes, done.unread);
                    }
                }
                Some(Err(e)) => eprintln!("sync: {e}"),
                None => {}
            },
            Err(e) => eprintln!("sync: {e}"),
        }
        steps.done("finished");
        // asked before the feed follows with it, nobody kept from the client
        #[cfg(target_os = "android")]
        self.push_handle();
        let after = self.client_away(wait, |client| {
            let out = self.after_sync(client);
            if out.is_ok() && !reading_only {
                self.box_keys_synced(client, keys_before, told, took_in);
            }
            out
        })?;
        steps.done("after it");
        // asks the users service: the client is back
        if let (Ok(_), Ok(view)) = (&after, self.read_copy()) {
            self.privnet_turn(view.device_key().as_ref());
        }
        steps.done("private networks");
        // the services', with the client back: what they keep in storage goes
        // out, and the boxes and files as they are now (hooks.rs)
        match &after {
            Ok(boxes) => {
                crate::hooks::after_sync(self);
                crate::hooks::client_synced(self);
                crate::hooks::boxes_known(self, boxes);
                self.behind("tvs", |s| s.device().give_tvs());
                self.here_soon();
                self.opened_look();
            }
            Err(_) => self.left(),
        }
        steps.done("services");
        if after.is_ok() {
            self.sign_keeps_behind();
            self.admin_key_behind();
        }
        Some(after.map(|_| whole))
    }

    // the keep records due since, on the read copy and threads of their own:
    // one pass at a time, and what it does not end the next sync's goes on with
    fn sign_keeps_behind(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        const AT_ONCE: usize = 8;
        let (Ok(view), Some(sitting)) = (self.read_copy(), self.session()) else { return };
        // one of a sitting that ended signs nothing more, whatever box it
        // still waits for: it holds up no other
        let sitting = sitting + 1;
        if self.keeping.swap(sitting, SeqCst) == sitting {
            return;
        }
        let d = self.clone();
        std::thread::spawn(move || {
            struct Ends(Device, u64);
            impl Drop for Ends {
                fn drop(&mut self) {
                    let _ = self.0.keeping.compare_exchange(self.1, 0, SeqCst, SeqCst);
                }
            }
            let _ends = Ends(d, sitting);
            use commonty_storage_net::relay_budget::background;
            let began = std::time::Instant::now();
            let due = background(|| view.keeps_due());
            drop(view);
            if due.due() == 0 {
                return;
            }
            std::thread::scope(|sc| {
                for _ in 0..AT_ONCE.min(due.due()) {
                    sc.spawn(|| background(|| loop {
                        crate::net::after_people();
                        if crate::hooks::stopping() || !due.step() {
                            break;
                        }
                    }));
                }
            });
            due.save();
            eprintln!("keep records: {} of {} due done, {} signed, {} ms", due.done(), due.due(), due.signed(), began.elapsed().as_millis());
            if due.waiting() > 0 {
                eprintln!("keep records: a box keeps another record of {} stripes, tried again within the hour", due.waiting());
            }
        });
    }

    /// A sync now, outside the timer: what a service that just saved asks so
    /// its change leaves this device within seconds. None when there was no
    /// client to take (locked, or a sync already under way, which covers it)
    pub fn sync_now(&self) -> Option<Result<(), String>> {
        if !self.is_unlocked_now() {
            return None;
        }
        let done = self.sync_steps();
        // one that gave way to a change goes on at the loop's next look
        if done.is_some() && self.giving.gave_way() {
            self.inner().synced = 0;
        }
        done
    }

    /// This device is no longer the account's, wherever that is found (the
    /// boxes at a sync, the users service at an unlock or later), or is set up
    /// anew: what it kept for itself as that member's goes. Never when nobody
    /// answered
    pub(crate) fn left(&self) {
        #[cfg(test)]
        self.lefts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // its notify key and every preview key go with it
        #[cfg(target_os = "android")]
        crate::notify::forget();
        crate::hooks::revoked(self);
        self.space_lists_forget();
        self.opened_forget();
        self.here_forget();
    }

    // what a sync does once the catalogs are in, with the client: the
    // account's boxes, or that this device is no longer of the account
    fn after_sync(&self, client: &mut Client) -> Result<Vec<crate::hooks::BoxSeen>, String> {
        let mut steps = Steps::begin();
        let out = self.after_sync_timed(client, &mut steps);
        steps.say("after a sync");
        out
    }

    fn after_sync_timed(&self, client: &mut Client, steps: &mut Steps) -> Result<Vec<crate::hooks::BoxSeen>, String> {
        // apps turned on or off on another device, and this one's to keep
        self.sync_apps(client);
        steps.done("apps");
        // the account the boxes hold dropped this device: it was revoked
        let me = client.device_key().public();
        let by_recovery = client.access().signer.public() == client.account().root();
        if client.account().member(&me).is_none() && !by_recovery {
            return Err("this device was removed from the account".into());
        }
        // boxes another device added, the fleet's new ones, and this
        // device's own key once listed
        self.learn_boxes(client);
        steps.done("fleet's boxes");
        self.net.connect(client);
        steps.done("connected");
        self.homes_short.store(client.homes_short().unwrap_or(0), std::sync::atomic::Ordering::SeqCst);
        steps.done("homes");
        crate::plans::renew(self, client);
        steps.done("plans");
        // following the boxes as connected now: signals from here on
        // the fallback socket goes only to the configured storage Worker,
        // never to an address the catalog names
        let storage = self.cfg.storage_url.clone();
        self.feed.follow(self.net.feed_transport(), self.net.feed_boxes(), storage, client);
        steps.done("feed");
        // boxes taken off the account: this owner's pieces move off them
        crate::boxes::settle(client);
        steps.done("boxes taken off");
        let boxes = crate::boxes::seen(client);
        steps.done("boxes looked at");
        if client.account().member(&me).is_some() {
            let left = leftover_keys(&self.storage_dir());
            if !left.is_empty() {
                eprintln!(
                    "no longer used, remove them (app/NOTES.md): {}",
                    left.join(", ")
                );
            }
        }
        Ok(boxes)
    }

    /// The keeper of the private networks' records, made once with the
    /// fleet's signers
    pub fn privnet_keeper(&self) -> Option<Arc<commonty_network::kept::Keeper>> {
        let fleet = crate::privnet::control_key();
        let signers = crate::privnet::signers(self.cfg.owner, &self.cfg.admins, self.cfg.names_key, fleet.as_deref());
        self.privnet.keeper(&self.dir, signers)
    }

    // the notify-only key for this device key, its previews' keys as followed
    // now, and the handle the storage Worker seals both in
    #[cfg(target_os = "android")]
    fn push_handle(&self) {
        let Ok(view) = self.read_copy() else { return };
        let device = view.device_key();
        let me = device.public();
        if view.account().member(&me).is_none() {
            return;
        }
        let settings = self.settings();
        let notify = crate::notify::refresh(&me, &settings, &self.feed.readers());
        if let Some(handle) = crate::feed::push_handle(&self.dir, self.cfg.storage_url.as_deref(), device, notify.as_deref()) {
            self.feed.set_push(handle);
        }
    }

    /// The private networks after each sync: the keeper made with the
    /// fleet's signers, the guests ledger read when due, what this device
    /// reads offered to its box, and the router on the transport following
    fn privnet_turn(&self, device: &dyn commonty_storage::keys::DeviceKey) {
        let Some(keeper) = self.privnet_keeper() else { return };
        self.feed.set_keeper(Some(keeper.clone()));
        if let Ok(users) = self.users() {
            // the boxes' copy of the users log, read beside the Worker and
            // alone while it cannot be reached
            users.set_copy(keeper.clone());
            // a guest's ledger comes with its steps and from its box: the
            // users Worker reads it to members' devices only
            if self.privnet.ledger_due() && !self.bound().is_some_and(|b| b.guest) {
                match self.account_key().and_then(|a| users.guests_ledger(&a, &crate::signin::Speak(device))) {
                    Ok(v) => self.privnet.set_ledger(&v, true),
                    Err(_) => self.privnet.ledger_tried(),
                }
            }
        }
        self.offer_records();
        if let Ok(me) = self.account_key() {
            self.privnet.mine(me);
        }
        if self.bound().is_some_and(|b| b.guest) {
            self.privnet.let_in(crate::privnet::LetIn { all: true, ..Default::default() });
        }
        self.privnet.run(self.net.router());
    }

    /// What this device holds for the private networks, offered to the box it
    /// follows, now and on every box after
    pub fn offer_records(&self) {
        let (Ok(users), Ok(view)) = (self.users(), self.read_copy()) else { return };
        let me = view.device_key().public();
        self.feed.offer(|| self.privnet.offered(&me, &users.records(), users.signed_head(), &users.access_held()));
    }

    /// An organisation's record as just read or changed here, handed to the box
    /// at once: the network goes by the box's. Kept here as well, so a box that
    /// is not reached now has it once one is, also after the app was closed
    pub fn hand_over(&self) {
        if let (Some(keeper), Ok(users)) = (self.privnet_keeper(), self.users()) {
            // the log first: a record counts only under the one it was made on
            let mut recs = commonty_network::kept::log_pages(&users.records());
            recs.extend(users.signed_head().map(|head| commonty_network::kept::Rec::Head { head }.encode()));
            recs.extend(users.access_held().iter().flat_map(|(id, changes)| commonty_network::kept::access_pages(id, changes)));
            // (what it has already is refused as stale)
            keeper.take(&recs, now());
        }
        self.offer_records();
    }

    /// While unlocked, a sync every few minutes and at once on a new
    /// network (core::sync); a device dropped from the account locks. True
    /// when it synced
    pub fn sync_if_due(&self, network: Option<String>) -> bool {
        let changed = {
            let inner = self.inner();
            if inner.client.is_none() || !inner.lock.is_unlocked() {
                return false;
            }
            let changed = inner.network != network;
            // a different wait after each sync, so devices do not sync together
            let jitter = inner.synced.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
            let in_front = self.in_front.load(std::sync::atomic::Ordering::SeqCst);
            let following = self.feed.following().is_some();
            let quiet = commonty_storage_net::relay_budget::quiet_now();
            if !commonty_app_core::sync::turn(inner.synced, now(), true, in_front, changed, jitter, following, quiet).sync {
                return false;
            }
            changed
        };
        if changed {
            self.net.reset();
        }
        // tried before the client is held: the window waits on no away box
        self.net.probe();
        // the client out while it syncs: the window's status never waits on it
        // background work: through the Cloudflare relay only within its
        // budget, and not at all while the fleet is quiet (relay_budget.rs)
        let Some(result) = commonty_storage_net::relay_budget::background(|| self.sync_steps()) else {
            return false;
        };
        {
            let mut inner = self.inner();
            let whole = !self.giving.gave_way();
            inner.sync_ended(whole);
            inner.network = network;
        }
        if let Err(e) = result {
            eprintln!("{e}");
            self.lock(Why::Asked);
        }
        // the services' open indexes read their records again (Passwords, passwords.md, Push)
        crate::hooks::records_changed(self);
        // a replaced recovery key still to tell the users service
        let _ = self.send_root_step();
        self.send_users_pending();
        // a removal of a vouched device asked without one: cancelled
        self.contest_after_sync();
        if crate::shared::ORGANISATIONS {
            if let Err(error) = self.shared_maintenance() { eprintln!("shared sync: {error}"); }
            self.space_sent();
        }
        true
    }

    /// A signal from the box followed (feed.rs): what changed synced at
    /// once, mail taken in, the window told. Only while unlocked; a sync
    /// already under way is waited for, and covers it. True when it synced.
    /// `taken`: called once what changed is taken in and readable, before it
    /// is saved and told to the boxes (`Client::sync_take`), so the window
    /// draws it without waiting for the disk
    pub fn sync_on_signal(&self, p: &crate::feed::Pending, taken: &dyn Fn()) -> bool {
        // unlocked, the client here or out on a sync
        if !p.any() || self.session().is_none() {
            return false;
        }
        // a signal of shared spaces only leaves this account's own alone
        let own = p.gap || p.topics.iter().any(|t| *t != commonty_feed::Topic::Shared as u8) || p.shared.is_empty();
        if own {
            let before = self.read_copy().ok();
            let Some(took) = commonty_storage_net::relay_budget::background(|| self.client_away(true, |client| client.sync_take())) else {
                return false;
            };
            match took {
                Ok(t) => {
                    taken();
                    // what changed read by plans from here on (plans.rs)
                    let finished = self.client_away(true, |client| {
                        let r = client.sync_finish(t);
                        crate::plans::renew(self, client);
                        r
                    });
                    crate::hooks::client_synced(self);
                    if let Some(Err(e)) = finished {
                        eprintln!("sync on a signal: {e}");
                    }
                }
                Err(e) => eprintln!("sync on a signal: {e}"),
            }
            if let (Some(before), Ok(after)) = (before, self.read_copy()) {
                self.refreshed(&before, after);
            }
        }
        // the services' open indexes read their records again after a signal of the member's own space
        if own {
            crate::hooks::records_changed(self);
        }
        // an album read again into Photos' cache; a shared library or
        // repository is read when its screen looks again
        for prefix in &p.shared {
            let Some(ns) = crate::feed::shared_namespace(prefix) else { continue };
            if let Err(e) = crate::hooks::shared_changed(self, &ns) {
                eprintln!("shared album on a signal: {e}");
            }
        }
        // the account moved: everything a full sync does; a device the
        // account dropped locks at once
        if p.has(commonty_feed::Topic::Account) {
            if let Some(Err(e)) = self.steps(true) {
                eprintln!("{e}");
                self.lock(Why::Asked);
            }
        }
        true
    }

    // its tests run on Unix alone
    #[cfg(all(test, unix))]
    pub(crate) fn waiting_for_client(&self) -> usize {
        let inner = self.inner();
        inner.writers + inner.syncs
    }

    // its tests run on Unix alone
    #[cfg(all(test, unix))]
    pub(crate) fn delete_for_test(&self, name: &str) {
        self.with_client_mut(|c| c.delete(name).map(|_| ()).map_err(|e| e.to_string())).unwrap();
    }

    /// A file saved from a reader, however large: the client is held only for
    /// short steps (storage's take.rs), so saves, a sync and a lock wait for
    /// one step at most. A lock ends it with no file; the same file given
    /// again is not stored or sent a second time
    pub fn take_file(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.take_file_by(None, name, false, reader)
    }

    fn take_file_by(&self, by: Option<&'static str>, name: &str, new: bool, reader: &mut dyn std::io::Read) -> Result<(), String> {
        use commonty_storage::client::{take_reader, take_reader_on, TakeStep};
        let sitting = self.sitting();
        let mut held = |step: &mut TakeStep<'_>| {
            // whoever waits for the client goes first
            let mut inner = self.inner();
            while !inner.away && inner.writers + inner.syncs > 0 {
                inner = self.back.wait(inner).unwrap_or_else(|e| e.into_inner());
            }
            drop(inner);
            self.client_change(false, by, |c| {
                // the client may have been waited for past a lock and an
                // unlock: this one is then another sitting's
                if sitting.is_none() || self.sitting() != sitting {
                    return Err("locked".into());
                }
                #[cfg(test)]
                if let Some(f) = self.in_step.lock().unwrap().as_mut() {
                    f(c);
                }
                step(c).map_err(|e| self.write_failed(e))
            })
            .map_err(commonty_storage::Error::Refused)
        };
        let done = if new { take_reader_on(name, reader, None, &mut held) } else { take_reader(name, reader, &mut held) };
        done.map(|_| ())
        // for lack of room outside a step (the copy it reads ahead)
        .map_err(|e| self.write_failed(e))
    }

    // Kept beside the catalog it is about, after that one was saved: never
    // newer than what is on the disk
    fn took_in(&self, asked: u64) {
        let Ok(view) = self.read_copy() else { return };
        self.inner().heard = asked;
        if let Err(e) = commonty_storage::boxes::atomic_write(view.dir(), TAKEN_IN, asked.to_string().as_bytes(), None) {
            eprintln!("sync: when it was is not kept: {e}");
        }
    }

    // A sync begun at `began` has ended: noted for `heard_whole` if it was
    // whole and left no call for someone. That is only looked at (`left_calls`):
    // whoever ends the pass still has to be told of it (`gave_way`)
    fn note_heard_whole(&self, whole: bool, began: std::time::Instant) {
        if whole && !self.giving.left_calls() {
            let sitting = self.session();
            self.inner().heard_whole = sitting.map(|s| (s, began));
        }
    }

    /// When the newest sync of this sitting began in which a box answered,
    /// and all of them did, and every other device's catalog was read: what
    /// goes for good goes by that, not by what this device alone knows. None
    /// before the first
    pub fn heard_whole(&self) -> Option<std::time::Instant> {
        let sitting = self.session()?;
        self.inner().heard_whole.filter(|(s, _)| *s == sitting).map(|(_, at)| at)
    }

    /// Seconds since this device last took in what the others wrote, in this
    /// sitting or before it, by its own clock and its own syncs; None when it
    /// never did. A sync that is due changes nothing of it. When that is not
    /// known (a clock set back, its file not to be read), as long as a change
    /// may still be made on
    pub fn view_age(&self) -> Option<u64> {
        let kept = self.inner().heard;
        let at = if kept > 0 { kept } else {
            let view = self.read_copy().ok()?;
            // a person's change asks: never waited for, read again at the next
            let kept = match fs::read(view.dir().join(TAKEN_IN)) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => {
                    eprintln!("when a sync last took something in is not known: {e}");
                    return Some(VIEW_UNKNOWN);
                }
            };
            let at = kept.and_then(|b| std::str::from_utf8(&b).ok()?.trim().parse().ok()).or_else(|| last_seen(&view))?;
            self.inner().heard = at;
            at
        };
        Some(now().checked_sub(at).unwrap_or(VIEW_UNKNOWN))
    }

    /// The age a person's own change goes by: that of the view, or how long
    /// ago a sync ended whatever it brought, the younger of the two. A sync
    /// that is due changes nothing of it
    pub fn change_age(&self) -> Option<u64> {
        let ended = self.inner().ended;
        let since = (ended > 0).then(|| now().saturating_sub(ended));
        self.view_age().into_iter().chain(since).min()
    }

    /// The next look of the sync loop syncs
    pub fn sync_soon(&self) {
        self.inner().synced = 0;
    }

    /// A sync asked for by a page, never waited for: the next look of the
    /// sync loop runs it, unless one runs now or ended within the minute. The
    /// window hears of what it changed as after any sync
    pub fn sync_behind(&self) {
        let mut inner = self.inner();
        if now().saturating_sub(inner.synced) >= 60 {
            inner.synced = 0;
        }
    }

    fn is_unlocked_now(&self) -> bool {
        let inner = self.inner();
        (inner.client.is_some() || inner.away) && inner.lock.is_unlocked()
    }

    /// Settings, This device: the device key kept under a new PIN, while
    /// unlocked; the key and everything it opens stay as they are
    pub fn change_pin(&self, now: &str, new: &str) -> Result<(), String> {
        let me = self.with_client(|c| Ok(c.device_key().public()))?;
        let _up = self.not_setting_up().ok_or(SET_UP_AGAIN)?;
        crate::devkey::change_pin(self.store.as_ref(), &self.dir, now, new, &me)
    }

    // None while a sign-in sets this device up again; none begins while it is held
    fn not_setting_up(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        match self.setting_up.try_lock() {
            Ok(up) => Some(up),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// An idle lock found by a tick: what `lock` does, under the state's
    /// lock already held, the transport (and its copy of the key) closed
    fn locked_now(&self, inner: &mut Inner, why: Option<Why>) {
        let locked = why.is_some();
        if locked {
            self.end_sitting();
        }
        inner.locked(why);
        if locked {
            // whoever waited for the client finds the app locked
            self.back.notify_all();
            let epoch = inner.lock.epoch();
            self.forget_sitting(epoch.saturating_sub(1));
            // waited for on a thread of its own: the state is held here
            let told = crate::hooks::forget(self, epoch.saturating_sub(1));
            std::thread::spawn(told);
            self.stop_sitting(epoch);
        }
    }

    // What the device itself holds of sitting `ended`, gone at any lock
    // (lock, and locked_now for idleness and the like): with the state held
    fn forget_sitting(&self, ended: u64) {
        self.notes_at_lock();
        self.views.forget();
        self.lost.forget(ended);
        // where Photos' and Movies' files are, with their keys
        crate::plans::forget(&self.dir);
    }

    // what runs for a sitting, stopped at any lock
    fn stop_sitting(&self, epoch: u64) {
        self.feed.stop();
        self.privnet.stop();
        // the S3 address answers no one while locked (buckets.rs)
        self.s3.lock().unwrap_or_else(|p| p.into_inner()).take();
        // and the git address (app/git keys.rs)
        self.git_address.lock().unwrap_or_else(|p| p.into_inner()).take();
        self.keys.lock().unwrap_or_else(|p| p.into_inner()).take();
        self.net.stop_transport(epoch);
    }

    /// Locked: programs are cut off at once (`session` says locked from
    /// now on), and the key goes as soon as a request under way lets go
    pub fn lock(&self, why: Why) {
        use std::sync::atomic::Ordering;
        self.ending.fetch_add(1, Ordering::SeqCst);
        self.end(None, why);
        self.ending.fetch_sub(1, Ordering::SeqCst);
    }

    // `only`: that sitting, and none begun after it
    fn end(&self, only: Option<u64>, why: Why) {
        use std::sync::atomic::Ordering;
        // one that is over refuses nothing of the next
        if only.is_some_and(|s| self.sitting.load(Ordering::SeqCst) != s + 1) {
            return;
        }
        // before the sitting is seen to end: no call is answered in between
        self.locking.fetch_add(1, Ordering::SeqCst);
        // whoever ends it first is the one that locks
        if only.is_some_and(|s| self.sitting.compare_exchange(s + 1, 0, Ordering::SeqCst, Ordering::SeqCst).is_err()) {
            self.locking.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        #[cfg(test)]
        {
            let pause = self.sitting_ended.lock().unwrap().clone();
            if let Some(pause) = pause {
                pause.wait();
                pause.wait();
            }
        }
        self.seen_session.store(0, Ordering::SeqCst);
        if only.is_none() {
            self.end_sitting();
        }
        let mut inner = self.inner();
        if only.is_some_and(|s| s != inner.lock.epoch()) {
            // idleness locked it meanwhile
            self.locking.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        // again: an unlock may have ended in between
        self.end_sitting();
        let why = inner.lock.lock(why);
        inner.locked(why);
        self.back.notify_all();
        let epoch = inner.lock.epoch();
        // (every lock takes the next number: the sitting it ended is before it)
        let ended = epoch.saturating_sub(1);
        self.forget_sitting(ended);
        self.seen_session.store(0, Ordering::SeqCst);
        drop(inner);
        self.stop_sitting(epoch);
        // told before an unlock can begin; back only when nothing holding
        // this sitting's keys is left to run (hooks.rs)
        let told = crate::hooks::forget(self, ended);
        self.locking.fetch_sub(1, Ordering::SeqCst);
        told();
    }

    /// The computer or the phone locks: so does the app, as soon as `handed`
    /// says the window gave what was typed last, and after `HAND_OVER` in any
    /// case. From then on nothing is answered: a computer that slept meanwhile
    /// wakes with the app locked. It ends `sitting`, the one there was when
    /// the computer said so, and none begun after it. The keys are gone when it
    /// returns, though another call locked: the computer may sleep then
    pub fn lock_after(&self, sitting: u64, why: Why, handed: impl Fn() -> bool) {
        use std::sync::atomic::Ordering;
        let pause = || std::thread::sleep(std::time::Duration::from_millis(2));
        {
            // of two at once the first says when the time is up
            let mut asked = self.lock_asked.lock().unwrap_or_else(|e| e.into_inner());
            if asked.is_none_or(|(s, _)| s < sitting) {
                *asked = Some((sitting, Asked::now()));
            }
        }
        while !handed() && !self.is_locking() && self.sitting.load(Ordering::SeqCst) == sitting + 1 {
            pause();
        }
        self.ending.fetch_add(1, Ordering::SeqCst);
        self.end(Some(sitting), why);
        self.ending.fetch_sub(1, Ordering::SeqCst);
        while self.inner().lock.epoch() == sitting || self.ending.load(Ordering::SeqCst) > 0 {
            pause();
        }
    }

    // A lock is under way, or the time one left the window is over
    fn is_locking(&self) -> bool {
        use std::sync::atomic::Ordering;
        if self.locking.load(Ordering::SeqCst) > 0 {
            return true;
        }
        let asked = *self.lock_asked.lock().unwrap_or_else(|e| e.into_inner());
        asked.is_some_and(|(s, at)| self.sitting.load(Ordering::SeqCst) == s + 1 && at.over())
    }

    /// The sitting now, None from the first moment of a lock. What holds a
    /// person's data installs what it read only if this is still the sitting
    /// it read it in, asked under the lock its own forgetting takes: then no
    /// lock is followed by content
    pub fn sitting(&self) -> Option<u64> {
        if self.is_locking() {
            return None;
        }
        self.sitting.load(std::sync::atomic::Ordering::SeqCst).checked_sub(1)
    }

    // both with the state held
    pub(crate) fn begin_sitting(&self, epoch: u64) {
        self.sitting.store(epoch + 1, std::sync::atomic::Ordering::SeqCst);
    }

    fn end_sitting(&self) {
        self.sitting.store(0, std::sync::atomic::Ordering::SeqCst);
    }

    /// Unlocked now, without locking for idleness first (the idle tick does)
    #[cfg(target_os = "android")]
    pub fn is_unlocked(&self) -> bool {
        self.inner().lock.is_unlocked()
    }

    pub fn activity(&self) {
        // a page's own timers keep calling while the phone shows something
        // else: only the person, in front, keeps the app unlocked
        #[cfg(target_os = "android")]
        if !crate::android::in_front() {
            return;
        }
        let mut inner = self.inner();
        let why = inner.lock.activity(now());
        self.locked_now(&mut inner, why);
    }

    /// Whether the app locks for idleness within `most`, untouched
    pub fn idle_within(&self, most: std::time::Duration) -> bool {
        self.inner().lock.idle_within(now(), most.as_secs())
    }

    /// Lock if idle too long; true when this locked it
    pub fn tick(&self) -> bool {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        why.is_some()
    }

    /// Both read and write requests recheck after waiting for the state. A
    /// lock request must take precedence over work queued behind another call;
    /// crossing the idle deadline while queued also drops the client first.
    /// The client out on a sync is waited for, never refused for. `first`:
    /// for something a person waits for, and the sync gives way at its next
    /// call to a box; the device's own background work waits its turn. Those
    /// who wait have it in the order they asked
    #[track_caller]
    pub fn client_inner(&self, first: bool) -> Result<std::sync::MutexGuard<'_, Inner>, String> {
        if self.is_locking() {
            return Err("locked".into());
        }
        #[cfg(test)]
        {
            let pause = self.before_client_lock.lock().unwrap().clone();
            if let Some(pause) = pause {
                pause.wait();
                pause.wait();
            }
        }
        let mut inner = self.inner();
        // this thread has it: it would wait for itself
        if inner.away && crate::hooks::has_client(Arc::as_ptr(&self.0) as usize, inner.lock.epoch()) {
            return Err("asked for the client while it has it".into());
        }
        // the client out on the network: wait for it, not for a lock
        let began = std::time::Instant::now();
        let counted = inner.away || inner.others_first(None);
        if counted {
            inner.writers += 1;
        }
        let mut mine = (counted && first).then(|| inner.joins());
        // what a person waits for goes first; background work waits its turn
        struct Asks<'a>(Option<&'a crate::net::Giving>);
        impl Drop for Asks<'_> {
            fn drop(&mut self) {
                if let Some(g) = self.0 {
                    g.wait_ends();
                }
            }
        }
        let mut asks = Asks((counted && first).then_some(self.giving.as_ref()));
        if let Some(g) = asks.0 {
            g.wait_begins();
        }
        let holder = inner.holder;
        #[cfg(any(test, feature = "testing"))]
        if counted {
            self.client_waits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        while (inner.away || inner.others_first(mine)) && !self.is_locking() {
            // background work that waited its turn this long goes first too
            let left = BEHIND.saturating_sub(began.elapsed());
            if asks.0.is_none() && counted && left.is_zero() {
                asks.0 = Some(self.giving.as_ref());
                self.giving.wait_begins();
                mine = Some(inner.joins());
                continue;
            }
            inner = match asks.0 {
                Some(_) => self.back.wait(inner).unwrap_or_else(|e| e.into_inner()),
                None => self.back.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0,
            };
        }
        if counted {
            inner.writers -= 1;
            inner.leaves(mine);
            if let Some(h) = holder.filter(|_| began.elapsed() >= LONG_HOLD) {
                eprintln!("{} waited {} ms for the client, held by {h} when it asked", Held::now(), began.elapsed().as_millis());
            }
            // the sync's next step may be waiting on the last of us
            self.back.notify_all();
        }
        drop(asks);
        if self.is_locking() {
            return Err("locked".into());
        }
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        Ok(inner)
    }

    /// Unlocked now, without waiting for the client (out on a sync, or a
    /// save writing to disk): what reads from this device's own copies ask
    /// first. The sitting as `session` reads it, never held up
    /// Where git over HTTP is served this sitting; a lock empties it
    pub fn git_address(&self) -> std::sync::MutexGuard<'_, Option<Served>> {
        self.git_address.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn unlocked_here(&self) -> Result<(), String> {
        if self.session().is_none() {
            return Err("locked".into());
        }
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        Ok(())
    }

    // Bundles Stored on the boxes leave this device's cache once every piece
    // is checked there (storage's direct.rs, `Cached`): the client held only
    // to list them and to let each go, never while a box is asked or a copy
    // is read. Never one that is not Stored. One that does not read here
    // stays (`kept`, for the sitting). A few at a time, so uploads go on
    pub(crate) fn reclaim_cache(&self, unsure: &mut std::collections::HashMap<[u8; 32], std::time::Instant>, kept: &mut std::collections::HashSet<[u8; 32]>) {
        const AGAIN: std::time::Duration = std::time::Duration::from_secs(3600);
        let Ok(cached) = self.with_client(|c| Ok(c.cached_stored())) else { return };
        // dropped by the client itself: a copy may be older than it
        unsure.retain(|_, at| at.elapsed() < AGAIN);
        let todo: Vec<_> = cached.into_iter().filter(|c| !unsure.contains_key(&c.bundle) && !kept.contains(&c.bundle)).take(32).collect();
        let mut gone = false;
        for c in todo {
            if crate::hooks::stopping() || self.session().is_none() { return; }
            if !c.stored_safely() {
                unsure.insert(c.bundle, std::time::Instant::now());
                continue;
            }
            match self.with_client(|cl| Ok(cl.reads_here(&c.bundle))) {
                Ok(true) => gone |= self.with_client_home(|cl| Ok(cl.drop_cached(&c))).unwrap_or(false),
                Ok(false) => drop(kept.insert(c.bundle)),
                Err(_) => return,
            }
        }
        // what this device wrote and draws from stays on it, now and not at
        // the next sync: the network may be gone by then
        if let (true, Ok(copy)) = (gone, self.read_copy()) {
            keep_missing(&copy);
        }
    }

    // the uploader's errors, kept beside the device's files (the app's own
    // output goes nowhere when it is started from the desktop): the newest
    // last, the file started again past 256 KB
    pub(crate) fn upload_log(&self, e: &str) {
        self.log_line("upload.log", e);
    }

    /// A line in the log `name` beside the device's files, kept as the uploader's is
    pub fn log_line(&self, name: &str, e: &str) {
        use std::io::Write;
        let path = self.dir.join(name);
        let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 << 10);
        let f = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path);
        if let Ok(mut f) = f {
            let _ = writeln!(f, "{} {e}", now());
        }
    }

    /// A read: `f` on the client's newest read copy (reads.rs), never
    /// waiting for the client, a sync, an upload or a save, and never
    /// holding the device's state. A copy writes nothing beside the catalog;
    /// what must change the client goes through `with_client_mut` or
    /// `with_client_home`
    pub fn with_client<T>(&self, f: impl FnOnce(&Client) -> Result<T, String>) -> Result<T, String> {
        let c = self.read_copy()?;
        f(&c)
    }

    /// The read copy of this sitting, at once; locked when there is none
    pub fn read_copy(&self) -> Result<Arc<Client>, String> {
        let epoch = self.session().ok_or("locked")?;
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        self.views.take(epoch).ok_or_else(|| "locked".into())
    }

    /// A file's bytes for a screen: one saved while the client was out from
    /// memory, else from the read copy (kept small files from the device,
    /// others from the nearest box), waited for at most READ_DEADLINE
    pub fn get_file(&self, name: &str) -> Result<Vec<u8>, String> {
        let c = self.read_copy()?;
        if let Some(b) = self.views.written(name) {
            return Ok(b.as_ref().clone());
        }
        // on this device: read here, no thread and no deadline to wait out
        if c.is_here(name) {
            return c.get(name).map_err(|e| e.to_string());
        }
        let name = name.to_string();
        crate::reads::within(crate::reads::READ_DEADLINE, move || c.get_opened(&name).map_err(|e| e.to_string()))
    }

    /// Whether `name` is a file now, as `get_file` would read it (None: not found)
    pub fn file_exists(&self, name: &str) -> Result<bool, String> {
        let c = self.read_copy()?;
        if self.views.written(name).is_some() {
            return Ok(true);
        }
        match c.resolve(name) {
            Ok(_) => Ok(true),
            Err(commonty_storage::Error::NotFound(_)) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }

    /// A write's failure, as it is told on. One for lack of room is counted,
    /// so that what waits for room is kept apart from what was refused
    pub fn write_failed(&self, e: commonty_storage::Error) -> String {
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        if matches!(&e, commonty_storage::Error::Io(io) if matches!(io.kind(), StorageFull | QuotaExceeded)) {
            self.no_room();
        }
        e.to_string()
    }

    pub(crate) fn no_room(&self) {
        self.no_room.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// How many writes found no room, so far: more after a step than before
    /// it says that the step lacked room
    pub fn refused_for_room(&self) -> u64 {
        self.no_room.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A small file saved for a screen, never waiting on a sync: with the
    /// client home, at once; with it out, into the inbox, sealed to the
    /// account (it survives the app quitting, and the next unlock takes it
    /// in), read back from memory and taken in when the client is back
    pub fn save_file(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.save_file_by(None, name, bytes)
    }

    fn save_file_by(&self, by: Option<&'static str>, name: &str, bytes: &[u8]) -> Result<(), String> {
        if self.is_locking() {
            return Err("locked".into());
        }
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
            return Err("locked".into());
        }
        let epoch = inner.lock.epoch();
        if let Some(c) = inner.client.as_mut() {
            // what was kept earlier and waits is there first (saves.rs)
            self.waiting_first(c, epoch);
            // on the disk with it, in the log: the whole catalog is not written
            c.put(name, bytes).map_err(|e| self.write_failed(e))?;
            c.changed_in.clear();
            self.views.changed(c, epoch);
            drop(inner);
            self.changed_here(by, [name].iter());
            return Ok(());
        }
        if !inner.away {
            return Err("locked".into());
        }
        // only plain screen state waits in the inbox: anything else (keys,
        // counters, grants, records of who may do what) goes straight into
        // the client, waited for one step at most
        if !crate::reads::deferrable(name) {
            drop(inner);
            return self.client_change(true, by, |c| c.put(name, bytes).map(|_| ()).map_err(|e| self.write_failed(e)));
        }
        let saved = inbox::save_locked(&self.storage_dir(), name, bytes, now()).map_err(|e| self.write_failed(e));
        self.note_unread();
        saved?;
        self.views.wrote(name, bytes.to_vec());
        drop(inner);
        self.changed_here(by, [name].iter());
        Ok(())
    }

    /// Whether a sync or another call has the client
    pub fn away(&self) -> bool {
        self.inner().away
    }

    /// `f` on the client if it is here and free this moment: false, and
    /// nothing done, while a sync or another call has it, or once locked
    pub(crate) fn if_home(&self, f: &dyn Fn(&mut Client) -> bool) -> bool {
        use std::sync::atomic::Ordering;
        let Ok(mut inner) = self.inner.try_lock() else { return false };
        if inner.away || self.locking.load(Ordering::SeqCst) > 0 || !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
            return false;
        }
        let epoch = inner.lock.epoch();
        let Some(c) = inner.client.as_mut() else { return false };
        let done = f(c);
        // told by whoever saved it (`Saves::told`)
        c.changed_in.clear();
        self.views.changed(c, epoch);
        done
    }

    /// The client itself, for what writes beside the catalog through `&Client`
    /// (boxes' records, the cache): a sync that has it gives way
    #[track_caller]
    pub fn with_client_home<T>(&self, f: impl FnOnce(&Client) -> Result<T, String>) -> Result<T, String> {
        let inner = self.client_inner(true)?;
        let held = Held::now();
        let done = match &inner.client {
            Some(c) if inner.lock.is_unlocked() => f(c),
            _ => Err("locked".into()),
        };
        drop(inner);
        held.ended();
        done
    }

    pub fn things(&self) -> Result<Vec<Thing>, String> {
        if let Some(record) = self.settings().space {
            return self.space_things(&record);
        }
        self.personal_things()
    }

    pub fn personal_things(&self) -> Result<Vec<Thing>, String> {
        Ok(persons_files(&*self.read_copy()?)
            .into_iter()
            .map(|l| Thing { namespace: None, name: l.name, size: l.size, time: l.time, unsent: false, label: None })
            .collect())
    }

    /// Everything in the account, downloaded into a new folder in `dir`
    /// (accounts.md, Closing an account): every file as it is now, its mail
    /// and photos included, each under its own path. Only while closed
    /// (require_closed): reading is all it does. Returns the folder and how many files.
    // Android has no folder picker for it yet (commands.rs)
    #[cfg(not(target_os = "android"))]
    pub fn export_to(&self, dir: &std::path::Path) -> Result<(std::path::PathBuf, usize), String> {
        self.require_closed()?;
        let username = self.bound().map(|b| b.username).unwrap_or_else(|| "account".into());
        let mut to = dir.join(format!("commonty-{username}"));
        let mut n = 1;
        while to.exists() {
            n += 1;
            to = dir.join(format!("commonty-{username}-{n}"));
        }
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        let count = self.with_client(|c| {
            let mut count = 0;
            for l in c.list() {
                // a name is a path of plain parts: nothing climbs out of the folder
                let parts: Vec<&str> = l.name.split('/').collect();
                if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\\') || p.contains(':')) {
                    continue;
                }
                let bytes = c.get(&l.name).map_err(|e| format!("{}: {e}", l.name))?;
                let file = parts.iter().fold(to.clone(), |p, part| p.join(part));
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
                count += 1;
            }
            Ok(count)
        })?;
        Ok((to, count))
    }

    pub fn view(&self, name: &str) -> Result<View, String> {
        if self.settings().space.is_some() {
            return self.space_view(name, None);
        }
        let c = self.read_copy()?;
        let at = persons_file(&c, name)?;
        let size = c.resolve(&at).map_err(|e| e.to_string())?.size;
        if size > commands::VIEW_LIMIT as u64 {
            return Ok(View { name: name.into(), size, text: None });
        }
        Ok(commands::view(name, &self.get_file(&at)?))
    }

    /// Saving while locked (docs/design/app.md, Using it): a new file is
    /// sealed to the account's public key for the current generation, which
    /// needs no secret, and nothing is read until unlocked (storage's
    /// inbox.rs); unlocked, it is saved at once. For synced folders and
    /// photo backup; never a window command
    #[allow(dead_code)]
    pub fn save_locked(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(record) = self.settings().space {
            // This API is used by local capture/sync while locked, not by an
            // untrusted window upload command. A sealed intent grants nothing;
            // current device/account/ACL/MLS policy is checked on replay.
            if self.session().is_none() { return self.queue_shared_file(&record, path, bytes); }
            return self.shared_save_file(&record, path, bytes);
        }
        // Local encrypted capture is always possible, even offline or banned.
        // Only fresh permitted content may leave the device; otherwise it stays
        // in the sealed inbox and unlock will recheck before replaying it.
        let unlocked = self.inner().lock.is_unlocked();
        let upload = unlocked && self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_ok();
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if upload && !self.is_locking() && inner.lock.is_unlocked() {
            let epoch = inner.lock.epoch();
            if let Some(c) = inner.client.as_mut() {
                c.put(path, bytes).map_err(|e| e.to_string())?;
                c.changed_in.clear();
                self.views.changed(c, epoch);
                drop(inner);
                self.changed_here(None, [path].iter());
                return Ok(());
            }
        }
        let saved = inbox::save_locked(&self.storage_dir(), path, bytes, now()).map(|_| ()).map_err(|e| e.to_string());
        self.note_unread();
        saved
    }

    /// The sitting while unlocked (the lock's epoch), None while locked: a
    /// program is served only within the sitting it was allowed in
    /// Never waits on a request under way: then it answers as last read,
    /// and locked once a lock is asked for
    pub fn session(&self) -> Option<u64> {
        use std::sync::atomic::Ordering;
        if self.is_locking() {
            return None;
        }
        let mut inner = match self.inner.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return self.seen_session.load(Ordering::SeqCst).checked_sub(1);
            }
        };
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        // the client out on the network (after an unlock, a sync) is still
        // this sitting's: a program's call waits for it, it is not locked out
        let s = (inner.lock.is_unlocked() && (inner.client.is_some() || inner.away)).then(|| inner.lock.epoch());
        if self.is_locking() {
            return None;
        }
        // stored while the state is held: a lock that comes after resets it
        self.seen_session.store(s.map_or(0, |e| e + 1), Ordering::SeqCst);
        drop(inner);
        s
    }

    /// Developer settings on or off, kept; only agent.rs, after the PIN
    pub fn set_developer(&self, on: bool) -> Result<(), String> {
        self.change_settings(|s| s.developer = on)
    }

    /// Developer settings' service switches (cli.md), kept; only agent.rs
    pub fn set_services(&self, on: Option<Vec<String>>) -> Result<(), String> {
        self.change_settings(|s| s.services = on)
    }

    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut inner = self.inner();
        let mut next = inner.settings.clone();
        change(&mut next);
        keep_settings(&self.dir, &next)?;
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    /// The account's apps, this device's copy (apps.rs); only apps.rs
    pub fn keep_apps(&self, apps: commonty_app_core::apps::Choices) -> Result<(), String> {
        let mut inner = self.inner();
        if inner.settings.apps == apps {
            return Ok(());
        }
        let mut next = inner.settings.clone();
        next.apps = apps;
        keep_settings(&self.dir, &next)?;
        let (was, is) = (std::mem::replace(&mut inner.settings, next.clone()).apps, next.apps.clone());
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        drop(inner);
        let on = commonty_app_core::apps::on;
        let turned: Vec<String> = is.keys().chain(was.keys()).filter(|a| on(&was, a) != on(&is, a)).cloned().collect();
        crate::hooks::switched(self, &turned);
        Ok(())
    }

    /// Home's order, this device's copy (apps.rs); only apps.rs
    pub fn keep_order(&self, order: commonty_app_core::apps::Order) -> Result<(), String> {
        let mut inner = self.inner();
        if inner.settings.home_order == order {
            return Ok(());
        }
        let mut next = inner.settings.clone();
        next.home_order = order;
        keep_settings(&self.dir, &next)?;
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    pub fn set_setting(&self, name: &str, value: &serde_json::Value) -> Result<Settings, String> {
        let mut inner = self.inner();
        let mut next = inner.settings.clone();
        next.set(name, value)?;
        keep_settings(&self.dir, &next)?;
        inner.lock.set_idle_minutes(next.idle_minutes);
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
        drop(inner);
        if matches!(name, "cacheMb" | "keepMobile") {
            self.here_soon();
        }
        // a service's previews turned on or off, or a space's news: its keys
        // in or out of the store, or quiet in it
        #[cfg(target_os = "android")]
        if matches!(name, "previews" | "notes") {
            crate::notify::again(&next, &self.feed.readers());
        }
        Ok(next)
    }
}

/// The app's storage folder, inside its data folder. Not `storage`: on
/// Linux that is where WebKitGTK keeps the window's own storage
pub const STORAGE: &str = "commonty";
/// where a device set up again makes its storage, until it is signed in
pub const AGAIN: &str = "again";
/// this device's public key, hex, as it last opened (account.rs, sign_in_again)
pub const DEVICE_PUBLIC: &str = "device-public";

/// What storage keeps in its folder, by name (storage's client.rs, inbox.rs)
const STORAGE_FILES: &[&str] = &[
    "catalog", "log", "account", "inbox-key", "local-key", "inbox", "cache", "where",
    "worker-key", "resync", "bindings.json", "joining", "join-key", "key",
    "recovery-pending", "device-key", "ring",
];

/// An earlier build kept storage's files in `storage`, beside WebKitGTK's:
/// each of them is moved (renamed, never copied or deleted) into the app's
/// own folder, once, and only when that folder has no catalog yet
pub fn move_storage(dir: &Path) {
    let (old, new) = (dir.join("storage"), dir.join(STORAGE));
    if !old.join("catalog").exists() || new.join("catalog").exists() {
        return;
    }
    if let Err(e) = fs::create_dir_all(&new) {
        eprintln!("the storage folder could not be made: {e}");
        return;
    }
    for f in STORAGE_FILES {
        let (from, to) = (old.join(f), new.join(f));
        if from.exists() && !to.exists() {
            if let Err(e) = fs::rename(&from, &to) {
                eprintln!("{} not moved: {e}", from.display());
            }
        }
    }
}

/// Key files of earlier builds and of the time before per-device keys,
/// which nothing reads once the account lists this device's own key
pub fn leftover_keys(storage: &Path) -> Vec<String> {
    ["key", "recovery-pending", "device-key", "ring"]
        .into_iter()
        .filter(|f| storage.join(f).exists())
        .map(|f| storage.join(f).display().to_string())
        .collect()
}

/// The small files screens draw from that are not on the device yet, read
/// (so kept) on a read copy; stops at once when the device locks (the
/// copy's sitting is revoked). How many were read
fn keep_missing(after: &Client) -> usize {
    // on a thread of its own, which has nobody's word for that
    commonty_storage_net::relay_budget::background(|| keep_missing_here(after))
}

fn keep_missing_here(after: &Client) -> usize {
    let mut read = 0;
    for name in after.kept_missing() {
        if after.is_revoked() {
            break;
        }
        match after.get(&name) {
            Ok(_) => read += 1,
            Err(e) => eprintln!("{name} not kept on this device yet: {e}"),
        }
    }
    read
}

// all this phone's memory, asked once; no question on a computer
fn phone_memory() -> Option<u64> {
    #[cfg(target_os = "android")]
    {
        static MEMORY: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        *MEMORY.get_or_init(crate::android::memory)
    }
    #[cfg(not(target_os = "android"))]
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // What the person chose outlives a damaged file and is never written
    // over by the defaults
    #[test]
    fn settings_that_do_not_read_are_not_the_defaults_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS);
        let mut s = Settings { idle_minutes: 7, ..Settings::default() };
        keep_settings(dir.path(), &s).unwrap();
        s.previews.insert("mail".into(), false);
        keep_settings(dir.path(), &s).unwrap();
        let open = || commonty_storage::kept::read_or_last(&path, Settings::read);
        // cut short: the ones before stand in
        std::fs::write(&path, b"{\"idle").unwrap();
        assert_eq!(open().unwrap().unwrap().0.idle_minutes, 7);
        // not to be read now: nothing is written
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(open().is_err() && keep_settings(dir.path(), &Settings::default()).is_err() && path.is_dir());
        std::fs::remove_dir(&path).unwrap();
        // both damaged: set aside, and the next choice is kept
        for f in ["settings.json", "settings.json.last"] {
            std::fs::write(dir.path().join(f), b"x").unwrap();
        }
        assert!(open().is_err());
        keep_settings(dir.path(), &s).unwrap();
        assert_eq!(open().unwrap().unwrap().0, s);
        // each damaged one is still there, the one cut short first
        for (n, was) in [(1, &b"{\"idle"[..]), (2, b"x")] {
            assert_eq!(std::fs::read(dir.path().join(format!("settings.json.unreadable-{n}"))).unwrap(), was);
        }
    }

    use commonty_app_keystore::FileStore;
    use commonty_storage::keys::Keys;

    // an app folder as a device from before per-device keys left it
    pub(crate) fn old_device(dir: &Path) -> Keys {
        old_device_with(dir, None)
    }

    // the same, with a box: a folder here, as the storage command adds one
    fn old_device_with(dir: &Path, box_dir: Option<&Path>) -> Keys {
        let storage = dir.join("storage");
        let keys = Keys::generate().unwrap();
        let mut c = Client::create(&storage, "phone", keys.clone()).unwrap();
        if let Some(b) = box_dir {
            c.add_box(b, "r", "h", "box").unwrap();
        }
        c.put("notes.txt", b"kept").unwrap();
        c.save().unwrap();
        drop(c);
        for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
            let _ = fs::remove_file(storage.join(f));
        }
        fs::write(storage.join("key"), keys.master()).unwrap();
        keys
    }

    // the live storage Worker is never asked: its signed box list would add
    // the fleet's real boxes to the device under test. The PIN file's Argon2
    // is cheap here (the key store's own tests hold the real cost): at the
    // real 128 MiB, the unlocks of the tests side by side took 4 to 6 s on a
    // macos-15-intel runner, and the unlock timings measured that, not boxes
    pub(crate) fn device(dir: &Path) -> Device {
        let mut cfg = Config::from_fleet();
        cfg.storage_url = None;
        cfg.storage_key = None;
        let d = Device::with_parts(
            dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            cfg,
            commonty_app_authn::security_key(),
            commonty_app_authn::native_passkey(),
        );
        d.arranges.store(true, std::sync::atomic::Ordering::Relaxed);
        d
    }

    #[test]
    fn pending_lock_refuses_queued_reads_and_writes() {
        use std::sync::atomic::Ordering;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        // a read queues behind nothing: with a lock pending it is refused at once
        d.locking.fetch_add(1, Ordering::SeqCst);
        {
            let _held = d.inner();
            // on the thread that holds the state: were it to wait, it would never end
            assert_eq!(d.with_client(|_| Ok("ran")), Err("locked".into()));
        }
        d.locking.fetch_sub(1, Ordering::SeqCst);
        // what does queue on the state: a change, and a call that needs the
        // client itself
        for home in [false, true] {
            let pause = Arc::new(std::sync::Barrier::new(2));
            *d.before_client_lock.lock().unwrap() = Some(pause.clone());
            // Another request holds the state while this call passes its
            // initial check. Lock's pending flag is set before it can acquire
            // the mutex, exactly the window while lock() waits for that state.
            let held = d.inner();
            let queued = d.clone();
            let waiter = std::thread::spawn(move || {
                if home {
                    queued.with_client_home(|_| Ok("ran"))
                } else {
                    queued.with_client_mut(|_| Ok("ran"))
                }
            });
            pause.wait();
            d.locking.fetch_add(1, Ordering::SeqCst);
            pause.wait();
            drop(held);
            assert_eq!(waiter.join().unwrap(), Err("locked".into()));
            d.locking.fetch_sub(1, Ordering::SeqCst);
            *d.before_client_lock.lock().unwrap() = None;
        }
        assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
        assert_eq!(d.with_client_mut(|_| Ok("ran")), Ok("ran"));
    }

    fn refused(d: &Device) {
        assert_eq!((d.sitting(), d.session()), (None, None));
        assert_eq!(d.unlocked_here(), Err("locked".into()));
        assert_eq!(d.unlocked_now(), Err("locked".into()));
        assert_eq!(d.with_client(|_| Ok("ran")), Err("locked".into()));
        assert_eq!(d.with_client_mut(|_| Ok("ran")), Err("locked".into()));
        assert_eq!(d.save_file("late", b"x"), Err("locked".into()));
    }

    // From the moment a sitting ends nothing of it is answered, though its
    // keys are still to go
    #[test]
    fn nothing_is_answered_while_a_sitting_ends() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let s = d.sitting().unwrap();
        let pause = Arc::new(std::sync::Barrier::new(2));
        *d.sitting_ended.lock().unwrap() = Some(pause.clone());
        std::thread::scope(|t| {
            t.spawn(|| d.lock_after(s, Why::SystemLocked, || true));
            pause.wait();
            let keys = d.inner().lock.is_unlocked();
            let answers = [d.with_client(|_| Ok(())), d.with_client_mut(|_| Ok(())), d.unlocked_now(), d.unlocked_here()];
            let sitting = d.sitting();
            pause.wait();
            assert!(keys, "the keys were still there");
            assert_eq!(answers, std::array::from_fn(|_| Err("locked".into())));
            assert_eq!(sitting, None);
        });
        *d.sitting_ended.lock().unwrap() = None;
        refused(&d);
    }

    // The computer locks and leaves the window a moment for the last words:
    // they are taken. Asleep in that moment, or the clock set back, it wakes
    // with nothing answered and the keys gone, though the window never spoke
    #[test]
    fn a_computer_asleep_in_the_last_second_wakes_locked() {
        use std::time::Duration;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        let unlock = || {
            d.unlock(Some("654321")).unwrap();
            d.sitting().unwrap()
        };
        // when it was asked for, by the clock as it is after the sleep
        let slept: [fn(SystemTime) -> SystemTime; 3] = [|t| t - HAND_OVER, |t| t - Duration::from_secs(3600), |t| t + Duration::from_secs(5)];
        for then in slept {
            let s = unlock();
            // before the lock's own thread has run again
            *d.lock_asked.lock().unwrap() = Some((s, Asked { wall: then(SystemTime::now()), awake: std::time::Instant::now() }));
            assert!(d.inner().lock.is_unlocked());
            refused(&d);
            // and as soon as it runs, the keys go
            let began = std::time::Instant::now();
            d.lock_after(s, Why::SystemLocked, || false);
            assert!(began.elapsed() < Duration::from_millis(500), "waited {:?}", began.elapsed());
            assert!(!d.inner().lock.is_unlocked() && d.inner().client.is_none());
            refused(&d);
        }
        // awake: what comes within the time is kept, then it locks
        let s = unlock();
        d.lock_after(s, Why::SystemLocked, || d.save_file("last", b"words").is_ok());
        refused(&d);
        let s = unlock();
        assert_eq!(d.get_file("last").unwrap(), b"words");
        // a window that says nothing: that long, no longer
        let began = std::time::Instant::now();
        d.lock_after(s, Why::SystemLocked, || false);
        assert!((HAND_OVER * 9 / 10..HAND_OVER + Duration::from_secs(2)).contains(&began.elapsed()), "{:?}", began.elapsed());
        refused(&d);
    }

    // The screen locks and the computer sleeps at once, the window silent for
    // both: both return in time, the keys gone. What was asked of a sitting
    // that is over leaves the next one alone, and so does one still waiting
    #[test]
    fn two_locks_at_once_end_one_sitting() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let s = d.sitting().unwrap();
        let begin = |after: u64, handed: Arc<std::sync::atomic::AtomicBool>| {
            let (d, (tx, rx)) = (d.clone(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(after));
                d.lock_after(s, Why::SystemLocked, || handed.load(std::sync::atomic::Ordering::SeqCst));
                let _ = tx.send(d.inner().client.is_none());
            });
            rx
        };
        let never = || Arc::new(std::sync::atomic::AtomicBool::new(false));
        let began = Instant::now();
        for rx in [begin(0, never()), begin(300, never())] {
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true), "back in time, the keys gone");
        }
        assert!(began.elapsed() < HAND_OVER + Duration::from_secs(2), "{:?}", began.elapsed());
        refused(&d);
        // the next sitting: a call for the one before, handed over or not
        d.unlock(Some("654321")).unwrap();
        let next = d.sitting().unwrap();
        assert_ne!(next, s);
        for handed in [false, true] {
            let began = Instant::now();
            d.lock_after(s, Why::SystemLocked, || handed);
            assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
            assert_eq!((d.sitting(), d.session()), (Some(next), Some(next)));
        }
        std::thread::sleep(HAND_OVER + Duration::from_millis(100));
        assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"), "still unlocked after the time of the one before");
        // it has a time of its own
        let began = Instant::now();
        d.lock_after(next, Why::SystemLocked, || false);
        assert!((HAND_OVER * 9 / 10..HAND_OVER + Duration::from_secs(2)).contains(&began.elapsed()), "{:?}", began.elapsed());
        refused(&d);
    }

    // A bad service (docs/design/layers.md): what it does to the devices of
    // these folders in every call it gets; nothing to any other test's
    #[derive(Clone)]
    enum Bad {
        Panics,
        NeverReturns,
        // each call waits for one word on the gate
        Slow(Arc<Mutex<std::sync::mpsc::Receiver<()>>>),
        // looks whether the device holds anything while it is called
        Looks,
        // installs what it is given and never asks whether it still may; its
        // calls pause where they are told to
        Holds,
    }
    // what a `Holds` service has of each folder: the client it was given,
    // and what a sync's call installed after asking for the sitting
    type Held = std::collections::BTreeMap<PathBuf, (Option<usize>, Option<u64>)>;
    static HELD: Mutex<Held> = Mutex::new(Held::new());
    // the devices whose lock found a service that did not forget
    static UNCLEAN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    // a pause of 0 to 200 us, another each time
    fn pause() {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = N.fetch_add(0x9e37_79b9_7f4a_7c15, std::sync::atomic::Ordering::Relaxed);
        let us = (n ^ (n >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40;
        if !us.is_multiple_of(4) {
            std::thread::sleep(std::time::Duration::from_micros(us % 200));
        }
    }
    // each test's service has its own name, as it has its own threads
    static BAD: Mutex<std::collections::BTreeMap<PathBuf, (&'static str, Bad)>> = Mutex::new(std::collections::BTreeMap::new());
    // (the device's folder, the call)
    static CALLED: Mutex<Vec<(PathBuf, &'static str)>> = Mutex::new(Vec::new());

    struct BadService(&'static str);

    impl BadService {
        fn act(&self, dir: &Path, call: &'static str) {
            let Some((_, bad)) = BAD.lock().unwrap().get(dir).filter(|(name, _)| *name == self.0).cloned() else { return };
            match bad {
                Bad::Panics => {
                    CALLED.lock().unwrap().push((dir.into(), call));
                    panic!("a bad service, on purpose: {call}");
                }
                Bad::NeverReturns => {
                    CALLED.lock().unwrap().push((dir.into(), call));
                    loop {
                        std::thread::park();
                    }
                }
                Bad::Slow(gate) => {
                    let _ = gate.lock().unwrap().recv();
                }
                Bad::Looks | Bad::Holds => {}
            }
            CALLED.lock().unwrap().push((dir.into(), call));
        }
        fn holds(&self, dir: &Path) -> bool {
            matches!(BAD.lock().unwrap().get(dir), Some((name, Bad::Holds)) if *name == self.0)
        }
        // given a client: installed as it is
        fn install(&self, dir: &Path, c: &Client) {
            pause();
            let n = c.list().len();
            pause();
            HELD.lock().unwrap().entry(dir.into()).or_default().0 = Some(n);
            pause();
        }
        fn look(&self, d: &Device, call: &'static str) {
            if matches!(BAD.lock().unwrap().get(&d.dir), Some((name, Bad::Looks)) if *name == self.0) {
                let free = d.0.inner.try_lock().is_ok_and(|i| i.client.is_some() && !i.away && !i.lent);
                assert!(free, "{call} while the device holds its state or its client");
            }
            self.act(&d.dir, call);
        }
    }

    impl crate::hooks::Service for BadService {
        fn keep_keys(&self, sitting: &crate::sitting::Sitting, c: &Client) {
            let dir = &sitting.device().dir;
            if self.holds(dir) {
                return self.install(dir, c);
            }
            self.act(dir, "keep_keys");
        }
        fn forget(&self, d: &Device, _: u64) {
            if self.holds(&d.dir) {
                HELD.lock().unwrap().remove(&d.dir);
                return;
            }
            self.act(&d.dir, "forget");
        }
        fn held(&self, d: &Device) -> u64 {
            self.act(&d.dir, "held");
            7
        }
        fn client_synced(&self, d: &Device, c: &Client) {
            if self.holds(&d.dir) {
                return self.install(&d.dir, c);
            }
            self.look(d, "client_synced");
        }
        fn take_staged(&self, d: &Device) {
            self.look(d, "take_staged");
        }
        fn users_ready(&self, d: &Device) {
            self.look(d, "users_ready");
        }
        fn after_sync(&self, d: &Device) {
            // reads by itself, and installs as `Device::sitting` asks
            if self.holds(&d.dir) {
                let Some(sitting) = d.sitting() else { return };
                pause();
                let mut held = HELD.lock().unwrap();
                if d.sitting() == Some(sitting) {
                    held.entry(d.dir.clone()).or_default().1 = Some(sitting);
                }
                return;
            }
            self.look(d, "after_sync");
        }
        fn records_changed(&self, d: &Device) {
            self.look(d, "records_changed");
        }
        fn boxes_known(&self, d: &Device, _: &[crate::hooks::BoxSeen]) {
            self.look(d, "boxes_known");
        }
    }

    fn bad_device(name: &'static str, bad: Bad) -> (tempfile::TempDir, Device) {
        crate::hooks::on_unclean(|d, _| UNCLEAN.lock().unwrap().push(d.dir.clone()));
        crate::hooks::register(name, Box::leak(Box::new(BadService(name))));
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        BAD.lock().unwrap().insert(tmp.path().into(), (name, bad));
        let d = device(tmp.path());
        (tmp, d)
    }

    fn calls(d: &Device) -> Vec<&'static str> {
        CALLED.lock().unwrap().iter().filter(|(dir, _)| *dir == d.dir).map(|(_, c)| *c).collect()
    }

    // the device's own work from an unlock to a lock and another unlock, on
    // a thread, so one that hangs fails here instead of holding the test up
    fn a_whole_sitting(d: &Device) {
        let (tx, done) = std::sync::mpsc::channel();
        let d = d.clone();
        std::thread::spawn(move || {
            for _ in 0..2 {
                d.unlock(Some("654321")).unwrap();
                assert_eq!(d.sync_steps(), Some(Ok(())));
                crate::hooks::users_ready(&d);
                d.with_client_mut(|c| {
                    c.put("new.txt", b"saved").map_err(|e| e.to_string())?;
                    c.save().map_err(|e| e.to_string())
                }).unwrap();
                assert!(d.status().unlocked);
                assert_eq!(d.view("new.txt").unwrap().text.as_deref(), Some("saved"));
                d.lock(Why::Asked);
                assert_eq!(d.with_client(|_| Ok(())), Err("locked".into()));
                assert!(d.inner().client.is_none());
                assert_eq!(d.locking.load(std::sync::atomic::Ordering::SeqCst), 0);
            }
            tx.send(()).unwrap();
        });
        done.recv_timeout(std::time::Duration::from_secs(60)).expect("a service held the device up");
    }

    // What another device added, changed or deleted, in the app's folder or in
    // its hidden one: the app is told by its own name, and so is the window
    // of the first
    // the test device is unix's (testing.rs)
    #[cfg(unix)]
    // Settings, Apps: what a service runs is listed by its app, and stopped there
    #[test]
    fn what_an_app_runs_is_listed_and_stopped_there() {
        struct Runs(std::sync::Mutex<Vec<String>>);
        impl crate::hooks::Service for Runs {
            fn forget(&self, _: &Device, _: u64) {}
            fn running(&self, _: &Device) -> Vec<serde_json::Value> {
                self.0.lock().unwrap().iter().map(|id| serde_json::json!({ "id": id, "name": "craft" })).collect()
            }
            fn stop(&self, _: &Device, ids: &[String]) -> Result<(), String> {
                self.0.lock().unwrap().retain(|id| !ids.contains(id));
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let d = device(dir.path());
        crate::hooks::register("runs", Box::leak(Box::new(Runs(std::sync::Mutex::new(vec!["a1".into()])))));
        assert_eq!(crate::hooks::running(&d)["runs"], serde_json::json!([{ "id": "a1", "name": "craft" }]));
        crate::hooks::stop_running(&d, "runs", &["a1".into()]).unwrap();
        assert!(!crate::hooks::running(&d).contains_key("runs"));
        assert!(crate::hooks::stop_running(&d, "nothing", &[]).is_err());
    }

    // the test device is unix's (testing.rs)
    #[cfg(unix)]
    #[test]
    fn an_app_is_told_of_its_own_files_a_sync_changed_or_deleted() {
        use std::collections::BTreeSet;
        static TOLD: Mutex<Vec<BTreeSet<&'static str>>> = Mutex::new(Vec::new());
        struct Hears;
        impl crate::hooks::Service for Hears {
            fn forget(&self, _: &Device, _: u64) {}
            fn synced(&self, _: &Device, apps: &BTreeSet<&'static str>) {
                TOLD.lock().unwrap().push(apps.clone());
            }
        }
        crate::hooks::register("hears", &Hears);
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let text = |e: commonty_storage::Error| e.to_string();
        for (name, shown) in [("hears/a", true), (".commonty/hears/b", false)] {
            for change in ["added", "changed", "deleted"] {
                let before = d.read_copy().unwrap();
                // by the app itself, so only the sync's part below tells it
                d.by("hears").with_client_mut(|c| if change == "deleted" { c.delete(name).map_err(text) } else { c.put(name, change.as_bytes()).map(drop).map_err(text) }).unwrap();
                TOLD.lock().unwrap().clear();
                d.changed.lock().unwrap().clear();
                d.refreshed(&before, d.read_copy().unwrap());
                assert!(TOLD.lock().unwrap().iter().any(|t| t.contains("hears")), "{name} {change}: the app was not told");
                assert_eq!(d.changed.lock().unwrap().contains("hears"), shown, "{name} {change}: the window");
            }
        }
        d.lock(commonty_app_core::lock::Why::Asked);
    }

    #[test]
    fn a_service_that_panics_changes_nothing_for_the_device() {
        let (_tmp, d) = bad_device("panics", Bad::Panics);
        a_whole_sitting(&d);
        // it may still hold keys: each lock said so, which ends the app
        assert_eq!(UNCLEAN.lock().unwrap().iter().filter(|dir| **dir == d.dir).count(), 2);
        // it is called again each time, and each time left out
        for call in ["keep_keys", "client_synced", "after_sync", "boxes_known", "users_ready", "forget"] {
            assert!(calls(&d).iter().filter(|c| **c == call).count() >= 2, "{call}: {:?}", calls(&d));
        }
    }

    #[test]
    fn a_service_that_never_returns_holds_nothing_up() {
        let (_tmp, d) = bad_device("never", Bad::NeverReturns);
        d.lock_wait.set(std::time::Duration::from_millis(500)).unwrap();
        a_whole_sitting(&d);
        // one thread is left behind for each thing asked of it, not one a call
        let mut left = calls(&d);
        left.sort();
        let n = left.len();
        left.dedup();
        assert_eq!(left.len(), n, "{left:?}");
        assert!(left.contains(&"keep_keys") && !left.contains(&"forget"), "asked after what it never came back from: {left:?}");
        // it may still hold keys: each lock said so, which ends the app
        assert_eq!(UNCLEAN.lock().unwrap().iter().filter(|dir| **dir == d.dir).count(), 2);
    }

    #[test]
    fn a_slow_service_forgets_the_sitting_it_was_late_for() {
        let (go, gate) = std::sync::mpsc::channel();
        let (_tmp, d) = bad_device("slow", Bad::Slow(Arc::new(Mutex::new(gate))));
        d.lock_wait.set(std::time::Duration::from_millis(500)).unwrap();
        d.unlock(Some("654321")).unwrap();
        d.lock(Why::Asked);
        assert_eq!(calls(&d), [""; 0], "the device did both without it");
        // back from the unlock only now: the lock comes after it, never before
        drop(go);
        while !calls(&d).contains(&"forget") {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let sitting: Vec<_> = calls(&d).into_iter().filter(|c| ["keep_keys", "forget"].contains(c)).collect();
        // once more for each call that ended late, never the other way round
        assert_eq!(sitting[0], "keep_keys");
        assert!(sitting.len() > 1 && sitting[1..].iter().all(|c| *c == "forget"), "{sitting:?}");
    }

    // The service is at a call while the lock comes, and more work of the
    // sitting ends late than its line takes, each piece asking it to forget
    // again: the lock's own is still answered once the service is back
    #[test]
    fn a_full_line_never_loses_what_the_lock_asked() {
        let (go, gate) = std::sync::mpsc::channel();
        let (_tmp, d) = bad_device("full", Bad::Slow(Arc::new(Mutex::new(gate))));
        d.unlock(Some("654321")).unwrap();
        const LATE: usize = 100;
        let (begun, end) = (Arc::new(std::sync::Barrier::new(LATE + 1)), Arc::new(std::sync::Barrier::new(LATE + 1)));
        for _ in 0..LATE {
            let (begun, end) = (begun.clone(), end.clone());
            assert!(d.behind("full", move |_| {
                begun.wait();
                end.wait();
            }));
        }
        begun.wait();
        std::thread::scope(|s| {
            s.spawn(|| d.lock(Why::Asked));
            let asked = |n: usize| {
                while crate::hooks::FORGETS.lock().unwrap().iter().filter(|(s, dir)| *s == "full" && *dir == d.dir).count() < n {
                    std::thread::yield_now();
                }
            };
            asked(1);
            end.wait();
            asked(1 + LATE);
            drop(go);
        });
        assert!(!UNCLEAN.lock().unwrap().contains(&d.dir), "the lock's own forget was dropped");
    }

    // Locked at every point between a call asked for and its end, thousands of
    // times: once `lock` is back no service holds anything, and none does later
    #[test]
    fn once_locked_no_service_holds_what_it_was_given() {
        let (_tmp, d) = bad_device("holds", Bad::Holds);
        d.unlock(Some("654321")).unwrap();
        // the same client again for each sitting: opening the key 3000 times
        // is not what is tested
        let client = d.read_copy().unwrap();
        d.lock(Why::Asked);
        let relit = || {
            let mut inner = d.inner();
            let ticket = inner.lock.begin_unlock();
            assert!(inner.lock.finish_unlock(ticket, now()));
            // a copy that opens nothing, but lists
            inner.client = Some(client.read_copy());
            let epoch = inner.lock.epoch();
            d.views.changed(&client, epoch);
            d.begin_sitting(epoch);
        };
        for round in 0..3000 {
            relit();
            let (a, b) = (d.clone(), d.clone());
            let calls = [
                std::thread::spawn(move || {
                    crate::hooks::keep_keys(&a);
                    crate::hooks::client_synced(&a);
                }),
                std::thread::spawn(move || {
                    pause();
                    crate::hooks::after_sync(&b);
                    crate::hooks::client_synced(&b);
                }),
            ];
            // locked wherever the calls are by now; every fourth time once
            // something is held, however busy the machine is
            pause();
            pause();
            while round % 4 == 0 && !HELD.lock().unwrap().contains_key(&d.dir) {
                std::thread::yield_now();
            }
            d.lock(Why::Asked);
            assert_eq!(HELD.lock().unwrap().get(&d.dir), None, "round {round}: held after the lock");
            for c in calls {
                c.join().unwrap();
            }
            assert_eq!(HELD.lock().unwrap().get(&d.dir), None, "round {round}: installed after the lock");
        }
        // each lock was told by every service, in the time a lock gives them
        assert!(!UNCLEAN.lock().unwrap().contains(&d.dir));
    }

    // a box whose first piece never comes to an end
    struct Stuck;
    impl commonty_storage::boxes::PieceStore for Stuck {
        fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
            println!("\nin the upload");
            loop {
                std::thread::park();
            }
        }
        fn get(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn get_range(&self, _: &str, _: u64, _: u64) -> std::io::Result<Vec<u8>> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn exists(&self, _: &str) -> std::io::Result<bool> {
            Ok(false)
        }
        fn delete(&self, _: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn list(&self, _: &str) -> std::io::Result<Vec<String>> {
            Ok(vec![])
        }
        fn list_page(&self, _: &str, _: &str, _: usize) -> std::io::Result<Vec<String>> {
            Ok(vec![])
        }
        fn free(&self) -> std::io::Result<u64> {
            Ok(1 << 40)
        }
        fn space(&self) -> std::io::Result<(u64, u64)> {
            Ok((1 << 40, 0))
        }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
            Ok(vec![])
        }
        fn takes_checkpoints(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        commonty_storage::no_retention!();
    }

    fn big_file() -> Vec<u8> {
        (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect()
    }

    // The child of the test below: an upload under way and a text waiting for
    // its turn, then a lock a service never comes back from
    #[test]
    fn closer() {
        let Ok(dir) = std::env::var("DEVICE_CLOSER") else { return };
        let dir = Path::new(&dir);
        crate::crash::start(dir, &Settings { crash_reports: true, ..Settings::default() });
        crate::hooks::register("closes", &BadService("closes"));
        BAD.lock().unwrap().insert(dir.into(), ("closes", Bad::NeverReturns));
        let d = device(dir);
        d.lock_wait.set(std::time::Duration::from_secs(2)).unwrap();
        d.unlock(Some("654321")).unwrap();
        d.with_client_mut(|c| {
            c.put("big.bin", &big_file()).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        }).unwrap();
        let up = d.clone();
        std::thread::spawn(move || up.with_client_away(|c| {
            for i in 0..3 {
                c.attach(10 + i, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), Arc::new(Stuck));
            }
            println!("\nsync ended: {:?}", c.sync().map(|_| ()));
        }));
        // the pieces' way out taken, then two texts, the second on its way to the disk
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let saves = crate::saves::folder(&d.storage_dir());
        let first = saves.save("mail", "mail/drafts/1", b"one", None).unwrap();
        saves.later("mail", "mail/drafts/1", b"one two".to_vec(), Some(first)).unwrap();
        d.lock(Why::Asked);
        println!("\nstill here");
    }

    // The app closes itself in the middle of an upload and of a save
    // (hooks.rs, end_app): both are there at the next start, and it says why
    #[test]
    fn closed_for_a_lock_that_did_not_finish_nothing_is_lost_and_it_is_said() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "device::tests::closer", "--nocapture"])
            .env("DEVICE_CLOSER", tmp.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "it ends as an app that was closed: {:?} {}", out.status, String::from_utf8_lossy(&out.stderr));
        assert!(said.contains("in the upload") && !said.contains("sync ended") && !said.contains("still here"), "{said}");
        let d = device(tmp.path());
        assert_eq!(d.status().ended_for, ["closes"]);
        let reports = commonty_app_core::crash::Waiting::new(&tmp.path().join("crash")).list();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1.message, "the app ended itself: did not finish locking: closes");
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.status().ended_for, [""; 0]);
        assert!(d.with_client(|c| c.get("big.bin").map_err(|e| e.to_string())).unwrap() == big_file(), "the file on its way");
        let text = d.saves("mail").read("mail/drafts/1").unwrap().unwrap();
        assert_eq!(String::from_utf8(text.bytes).unwrap(), "one two", "the text that waited for its turn");
        d.lock(Why::Asked);
    }

    #[test]
    fn services_are_called_with_nothing_of_the_devices_held() {
        let (_tmp, d) = bad_device("looks", Bad::Looks);
        a_whole_sitting(&d);
        let seen = calls(&d);
        for call in ["client_synced", "after_sync", "boxes_known", "users_ready"] {
            assert!(seen.iter().filter(|c| **c == call).count() >= 2, "{call}: {seen:?}");
        }
    }

    #[test]
    fn the_client_comes_back_from_work_that_panics() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let other = d.clone();
        assert!(std::thread::spawn(move || other.with_client_away(|_| panic!("on purpose"))).join().is_err());
        assert_eq!(d.with_client_away(|_| "ran"), Some("ran"));
        assert_eq!(d.with_client_mut(|_| Ok("ran")), Ok("ran"));
    }

    // Git's reads that need only the device (its home page's list) answer
    // while another call has the client out waiting on the boxes; a lock
    // meanwhile keeps the client from coming back
    #[test]
    fn a_lent_client_holds_nothing_else_up() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, lender) = (out.clone(), back.clone(), d.clone());
        let slow = std::thread::spawn(move || lender.with_client_lent(|_| {
            o.wait();
            b.wait();
            Ok("synced")
        }));
        out.wait();
        // the client comes back only below
        let waits = d.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(d.unlocked_now(), Ok(()));
        assert!(d.inner().client.is_none(), "the client is out");
        assert_eq!(d.client_waits.load(std::sync::atomic::Ordering::SeqCst), waits, "it waited for the client");
        back.wait();
        assert_eq!(slow.join().unwrap(), Ok("synced"));
        assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
        // locked while lent: refused at once, and the client stays gone
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, lender) = (out.clone(), back.clone(), d.clone());
        let slow = std::thread::spawn(move || lender.with_client_lent(|_| {
            o.wait();
            b.wait();
            Ok(())
        }));
        out.wait();
        d.lock(Why::Asked);
        assert_eq!(d.unlocked_now(), Err("locked".into()));
        back.wait();
        slow.join().unwrap().unwrap();
        assert!(d.inner().client.is_none());
    }

    // status() reads nothing from the disk: what it says of files not on the
    // boxes and of saves kept here is noted where those change, so it never
    // waits on a busy disk (2026-12-23: 21.9 ms on an Intel Mac runner)
    #[test]
    fn the_status_is_read_from_memory() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        d.after_unlock();
        let before = d.status();
        assert!(before.unlocked && !before.not_on_boxes_unknown && !before.unread_saves_unknown);
        // the inbox and the missing check's notes gone from under it: status
        // says what it said, so it did not read them
        let storage = d.storage_dir();
        let away = tmp.path().join("away");
        std::fs::create_dir_all(&away).unwrap();
        for f in std::fs::read_dir(&storage).unwrap() {
            let f = f.unwrap();
            std::fs::rename(f.path(), away.join(f.file_name())).unwrap();
        }
        std::fs::write(storage.join(commonty_storage::inbox::INBOX), b"not a folder").unwrap();
        let after = d.status();
        assert_eq!(
            (after.not_on_boxes, after.not_on_boxes_unknown, after.unread_saves, after.unread_saves_unknown),
            (before.not_on_boxes, false, before.unread_saves, false)
        );
    }

    // the names of files not on the boxes are held for the sitting: a lock
    // forgets them, a read begun before it puts nothing back after it, and
    // the next sitting notes them again
    #[test]
    fn files_not_on_the_boxes_are_forgotten_at_a_lock() {
        let names = || Some(vec!["album/a.jpg".to_string()]);
        // what is held for sitting `n` itself, asked as that sitting
        let held = |d: &Device, n: Option<u64>| d.lost.with(|| n, |l| l.clone()).flatten();
        for idle in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            old_device(tmp.path());
            let d = device(tmp.path());
            d.unlock(Some("654321")).unwrap();
            let first = d.sitting();
            d.put_lost(first, names());
            assert_eq!(held(&d, first), Some(names()));
            assert_eq!(d.status().not_on_boxes, ["album/a.jpg"]);
            if idle {
                // locked_now: the idle deadline passed, the next call locks
                let mut inner = d.inner();
                inner.lock.set_idle_minutes(1);
                let ticket = inner.lock.begin_unlock();
                assert!(inner.lock.finish_unlock(ticket, now() - 61));
                drop(inner);
                assert_eq!(d.with_client(|_| Ok(())), Err("locked".into()));
            } else {
                d.lock(commonty_app_core::lock::Why::Asked);
            }
            assert_eq!(d.sitting(), None);
            assert_eq!(held(&d, first), None, "held after the lock (idle: {idle})");
            assert!(d.status().not_on_boxes.is_empty());
            d.put_lost(first, names());
            assert_eq!(held(&d, first), None, "a read that ended after the lock put them back");
            d.unlock(Some("654321")).unwrap();
            d.put_lost(first, names());
            assert!(d.status().not_on_boxes.is_empty(), "the last sitting's read put them into this one");
            d.put_lost(d.sitting(), names());
            assert_eq!(d.status().not_on_boxes, ["album/a.jpg"]);
        }
    }

    // a save the inbox could not take in is said at once, with no sync after
    #[test]
    fn a_save_held_back_shows_in_the_status_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        // unlocked once since set up, then locked: saves go into the inbox
        d.unlock(Some("654321")).unwrap();
        d.lock(commonty_app_core::lock::Why::Asked);
        assert_eq!(d.status().unread_saves, None);
        let inbox = d.storage_dir().join(commonty_storage::inbox::INBOX);
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join(format!("{:016x}-{:016x}{:016x}-held", 1_700_000_000u64, 0, 7)), b"unreadable").unwrap();
        assert_eq!(d.status().unread_saves, None, "not read from the disk by status");
        d.save_locked("notes/a.txt", b"one").unwrap();
        let kept = d.status().unread_saves.expect("said at the next save, no sync between");
        assert_eq!((kept.count, kept.oldest), (1, 1_700_000_000));
    }

    // an inbox that cannot be read at start is not "nothing kept": unknown
    #[test]
    fn saves_that_cannot_be_read_at_start_are_unknown() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let storage = tmp.path().join(STORAGE);
        std::fs::create_dir_all(&storage).unwrap();
        std::fs::write(storage.join(commonty_storage::inbox::INBOX), b"not a folder").unwrap();
        let d = device(tmp.path());
        let s = d.status();
        assert!(s.unread_saves_unknown);
        assert_eq!(s.unread_saves, None);
    }

    #[test]
    fn idle_expiry_refuses_queued_reads_and_writes() {
        // a read queues behind nothing (reads.rs): once the state holder has
        // crossed the idle deadline and let go, the read is refused and the
        // client is gone
        {
            let tmp = tempfile::tempdir().unwrap();
            old_device(tmp.path());
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
            let mut held = d.inner();
            held.lock.set_idle_minutes(1);
            let ticket = held.lock.begin_unlock();
            assert!(held.lock.finish_unlock(ticket, now() - 61));
            drop(held);
            assert_eq!(d.with_client(|_| Ok("ran")), Err("locked".into()));
            assert_eq!(d.get_file("notes.txt"), Err("locked".into()));
            assert!(d.inner().client.is_none());
        }
        for write in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            old_device(tmp.path());
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            let pause = Arc::new(std::sync::Barrier::new(2));
            *d.before_client_lock.lock().unwrap() = Some(pause.clone());
            let mut held = d.inner();
            let queued = d.clone();
            let waiter = std::thread::spawn(move || {
                if write {
                    queued.with_client_mut(|_| Ok("ran"))
                } else {
                    queued.with_client_home(|_| Ok("ran"))
                }
            });
            pause.wait();
            // The holder has crossed the idle deadline before the queued
            // operation acquires the mutex; no background tick runs first.
            held.lock.set_idle_minutes(1);
            let ticket = held.lock.begin_unlock();
            assert!(held.lock.finish_unlock(ticket, now() - 61));
            pause.wait();
            drop(held);
            assert_eq!(waiter.join().unwrap(), Err("locked".into()));
            assert!(d.inner().client.is_none());
        }
    }

    // Away from home the first step behind Home took a minute, and the copy
    // reads go by had no box until it ended: Photos read nothing meanwhile
    #[test]
    fn a_read_right_after_an_unlock_has_the_boxes() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let key = [7; 32];
        let place = commonty_storage_net::config::place_id(&key);
        // a box that takes the call and never answers, as one away seems to
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        silent.set_nonblocking(true).unwrap();
        let path = commonty_storage_net::remote::spec(&key, &[commonty_storage_net::remote::Route::Direct(format!("http://{}", silent.local_addr().unwrap()))]);
        d.with_client_mut(|c| {
            c.cat.boxes.push(commonty_storage::catalog::BoxRec { place, path, region: "r".into(), home: "h".into(), name: "box".into() });
            c.save().map_err(|e| e.to_string())
        }).unwrap();
        d.lock(Why::Asked);
        // what the window calls: nothing behind Home has run yet
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert!(d.read_copy().unwrap().store(place).is_some());
        assert!(silent.accept().is_err(), "the unlock asked the box something");
    }

    #[test]
    fn unlocks_with_the_key_store_and_saves_while_locked() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert!(d.set_up());
        assert!(d.things().is_err());
        assert!(d.unlock(None).is_err(), "the file store wants its PIN");
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        d.lock(Why::Asked);
        assert!(d.things().is_err());

        // locked: sealed to the account's key, opened at the next unlock
        d.save_locked("photos/a.txt", b"taken while locked").unwrap();
        assert!(d.view("photos/a.txt").is_err());
        assert!(d.unlock(Some("000000")).is_err(), "a wrong PIN opens nothing");
        d.unlock(Some("654321")).unwrap();
        assert_eq!(
            d.view("photos/a.txt").unwrap().text.as_deref(),
            Some("taken while locked")
        );
        // unlocked, it is saved at once
        d.save_locked("photos/b.txt", b"b").unwrap();
        assert_eq!(d.view("photos/b.txt").unwrap().text.as_deref(), Some("b"));

        let storage = tmp.path().join(STORAGE);
        for f in ["device-key", "ring", "recovery-pending"] {
            assert!(!storage.join(f).exists(), "{f} written");
        }
    }

    #[test]
    fn the_pin_changes_while_unlocked_and_the_files_open_with_the_new_one() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert_eq!(d.change_pin("654321", "135790").unwrap_err(), "locked");
        d.unlock(Some("654321")).unwrap();
        assert!(d.change_pin("000000", "135790").is_err(), "the current PIN is asked for");
        d.change_pin("654321", "135790").unwrap();
        d.lock(Why::Asked);
        assert!(d.unlock(Some("654321")).is_err(), "the old PIN no longer opens it");
        d.unlock(Some("135790")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
    }

    #[test]
    fn a_box_is_added_only_unlocked_and_through_the_storage_service() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert_eq!(d.add_box("box-7f3a").unwrap_err(), "locked");
        d.unlock(Some("654321")).unwrap();
        // no box reached through the relay: the service is not known yet
        assert!(d.add_box("box-7f3a").unwrap_err().contains("storage service is not known"));
    }

    #[test]
    fn a_revoked_device_no_longer_unlocks() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        // reaching the box adds this device's own key to the account
        d.unlock(Some("654321")).unwrap();
        assert!(!leftover_keys(&tmp.path().join(STORAGE)).is_empty());
        d.lock(Why::Asked);
        // the recovery key alone revokes it (an old key's holder may): this
        // device, vouched for, does not follow that chain, so it stays able
        // to replace the key, and says the key was used elsewhere
        let mut other = Client::create(&tmp.path().join("other"), "laptop", keys).unwrap();
        other.add_box(&box_dir, "r", "h", "box").unwrap();
        other.sync().unwrap();
        other.revoke("phone").unwrap();
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.with_client(|c| Ok(c.stripped)), Ok(true));
    }

    fn copy_folder(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().flatten() {
            let to = to.join(e.file_name());
            match e.file_type().unwrap().is_dir() {
                true => copy_folder(&e.path(), &to),
                false => drop(fs::copy(e.path(), to).unwrap()),
            }
        }
    }

    // storage.md, Devices: the folder put back as it was between a save and its
    // upload (a disk image, a snapshot), with another device in use
    #[test]
    fn an_unlock_takes_in_before_it_uploads() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let another = |name: &str| {
            let mut c = Client::create(&tmp.path().join(name), name, keys.clone()).unwrap();
            c.add_box(&box_dir, "r", "h", "box").unwrap();
            c.sync().unwrap();
            c
        };
        let mut laptop = another("laptop");
        let save = |name: &str, bytes: &[u8]| {
            d.with_client_mut(|c| {
                c.put(name, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })
            .unwrap();
        };

        save("one.txt", b"one");
        let (live, kept) = (d.storage_dir(), tmp.path().join("kept"));
        copy_folder(&live, &kept);
        save("two.txt", b"two");
        d.sync_steps().unwrap().unwrap();
        laptop.sync().unwrap();

        d.lock(Why::Asked);
        fs::remove_dir_all(&live).unwrap();
        copy_folder(&kept, &live);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        // saved before the first sync: into the bundle the folder had open
        save("three.txt", b"three");
        d.sync_steps().unwrap().unwrap();
        d.sync_steps().unwrap().unwrap();
        d.with_client_mut(|c| {
            c.save().map_err(|e| e.to_string())?;
            c.get("two.txt").map_err(|e| e.to_string())?;
            c.get("three.txt").map_err(|e| e.to_string())
        })
        .unwrap();

        // a device with nothing cached reads from the box
        let tablet = another("tablet");
        assert_eq!(tablet.get("two.txt").map_err(|e| e.to_string()), Ok(b"two".to_vec()));
        assert_eq!(tablet.get("one.txt").map_err(|e| e.to_string()), Ok(b"one".to_vec()));
        assert_eq!(tablet.get("three.txt").map_err(|e| e.to_string()), Ok(b"three".to_vec()));
    }

    #[test]
    fn storage_moves_out_of_webkits_folder_and_no_names_stay_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        old_device_with(tmp.path(), Some(&box_dir));
        // WebKitGTK's own, beside it
        fs::write(tmp.path().join("storage/salt"), b"webkit").unwrap();
        fs::create_dir_all(tmp.path().join("storage/origin-folder")).unwrap();
        let d = device(tmp.path());
        let new = tmp.path().join(STORAGE);
        assert!(new.join("catalog").exists() && new.join("key").exists());
        assert!(!tmp.path().join("storage/catalog").exists());
        assert!(tmp.path().join("storage/salt").exists());
        assert!(tmp.path().join("storage/origin-folder").exists());
        assert!(!new.join("salt").exists());

        d.unlock(Some("654321")).unwrap();
        d.save_locked("diary/secret-entry.txt", b"today").unwrap();
        d.lock(Why::Asked);
        d.save_locked("diary/locked-entry.txt", b"tonight").unwrap();
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("diary/locked-entry.txt").unwrap().text.as_deref(), Some("tonight"));
        d.lock(Why::Asked);
        let mut files = vec![];
        walk(&new, &mut files);
        for (f, b) in files {
            for n in [&b"notes.txt"[..], b"secret-entry", b"locked-entry", b"diary"] {
                assert!(!b.windows(n.len()).any(|w| w == n), "{f}");
            }
        }
        // a second start moves nothing back or over
        drop(d);
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
    }

    fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push((p.display().to_string(), fs::read(&p).unwrap()));
            }
        }
    }

    #[test]
    fn syncs_while_unlocked_when_due_and_boxes_away_do_not_stack() {
        use commonty_storage::catalog::BoxRec;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        // boxes that never answer
        {
            // as an earlier build left it, in the old folder
            let d = tmp.path().join("storage");
            let mut c = Client::open(&d).unwrap();
            for i in 1..=4u8 {
                let key = [i; 32];
                let spec = commonty_storage_net::remote::spec(
                    &key,
                    &[commonty_storage_net::remote::Route::Direct(format!(
                        "http://10.255.255.{i}:9"
                    ))],
                );
                c.cat.boxes.push(BoxRec {
                    place: commonty_storage_net::config::place_id(&key),
                    path: spec,
                    region: "r".into(),
                    home: "h".into(),
                    name: format!("away{i}"),
                });
            }
            c.save().unwrap();
        }
        let d = device(tmp.path());
        let started = std::time::Instant::now();
        d.unlock(Some("654321")).unwrap();
        // one connect timeout (3 s) side by side, not one per box and call
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
        assert!(!d.sync_if_due(crate::net::network_now()), "just synced");
        // a new network: at once, and still quick
        let started = std::time::Instant::now();
        assert!(d.sync_if_due(Some("another network".into())));
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        d.lock(Why::Asked);
        assert!(!d.sync_if_due(Some("a third".into())), "locked: nothing");
    }

    // David found unlocking slow (2026-12-07): an unlock waited on every box.
    // Now it waits on the key store and the device's own files; the boxes are
    // tried behind Home, the status answers at once meanwhile, and a read of
    // the files waits for the client rather than finding the app locked
    #[test]
    fn an_unlock_waits_on_no_box() {
        use commonty_storage::catalog::BoxRec;
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        {
            let d = tmp.path().join("storage");
            let mut c = Client::open(&d).unwrap();
            // boxes that never answer: each costs a connect timeout (3 s)
            for i in 1..=4u8 {
                let key = [i; 32];
                let spec = commonty_storage_net::remote::spec(
                    &key,
                    &[commonty_storage_net::remote::Route::Direct(format!("http://10.255.255.{i}:9"))],
                );
                c.cat.boxes.push(BoxRec {
                    place: commonty_storage_net::config::place_id(&key),
                    path: spec,
                    region: "r".into(),
                    home: "h".into(),
                    name: format!("away{i}"),
                });
            }
            c.save().unwrap();
        }
        let d = Arc::new(device(tmp.path()));
        // made once: the first unlock makes the device key
        d.unlock(Some("654321")).unwrap();
        d.lock(Why::Asked);
        let started = Instant::now();
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        let opened = started.elapsed();
        assert!(opened < Duration::from_millis(1500), "the unlock took {opened:?}");
        assert!(d.status().unlocked);
        // the boxes behind Home
        let behind = {
            let d = d.clone();
            std::thread::spawn(move || d.after_unlock())
        };
        std::thread::sleep(Duration::from_millis(300));
        // the status never waits for the client the sync holds: counted
        // where every wait for it begins; and its own work within 100 ms of
        // this thread's time on a CPU, which a busy machine does not
        // stretch (a Windows runner's wall clock took 155 ms for a status
        // that waited for nothing, #394's queue run, 2026-12-22)
        let waits = d.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        let (cpu, wall) = (crate::thread_cpu::now(), Instant::now());
        assert!(d.status().unlocked);
        let (cpu, wall) = (crate::thread_cpu::now() - cpu, wall.elapsed());
        assert_eq!(d.client_waits.load(std::sync::atomic::Ordering::SeqCst), waits, "the status waited for the client ({wall:?})");
        assert!(cpu < Duration::from_millis(100), "the status took {cpu:?} ({wall:?} by the wall clock)");
        // and the sitting is current: a program's call (Developer settings)
        // goes on, waiting for the client, never told the app is locked
        assert!(d.session().is_some(), "a sitting with its client away was taken as locked");
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        behind.join().unwrap();
        assert!(d.status().unlocked);
        assert!(!d.sync_if_due(crate::net::network_now()), "synced behind Home");
    }

    #[test]
    fn a_device_never_set_up_does_not_unlock() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        assert!(!d.set_up());
        assert!(d.unlock(Some("1")).is_err());
        assert!(d.save_locked("a", b"b").is_err());
    }

    // the client out on a sync until `back` is passed (the sync's thread)
    fn away_until(d: &Arc<Device>) -> (std::thread::JoinHandle<()>, Arc<std::sync::Barrier>) {
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, syncing) = (out.clone(), back.clone(), d.clone());
        let t = std::thread::spawn(move || {
            syncing.with_client_away(|_| {
                o.wait();
                b.wait();
            });
        });
        out.wait();
        (t, back)
    }

    // The client out until told, on a sync or lent to a call: `at_end` with it
    // then, and what that said
    fn old_work<T: Send + 'static>(d: &Arc<Device>, lent: bool, at_end: impl FnOnce(&mut Client) -> T + Send + 'static) -> impl FnOnce() -> T {
        let (taken, out) = std::sync::mpsc::channel();
        let (end, ends) = std::sync::mpsc::channel::<()>();
        let working = d.clone();
        let t = std::thread::spawn(move || {
            let work = |c: &mut Client| {
                taken.send(()).unwrap();
                ends.recv().unwrap();
                at_end(c)
            };
            if lent { working.with_client_lent(|c| Ok(work(c))).ok() } else { working.with_client_away(work) }
        });
        out.recv().unwrap();
        move || {
            end.send(()).unwrap();
            t.join().unwrap().unwrap()
        }
    }

    fn old_sync<T: Send + 'static>(d: &Arc<Device>, at_end: impl FnOnce(&mut Client) -> T + Send + 'static) -> impl FnOnce() -> T {
        old_work(d, false, at_end)
    }

    pub(crate) fn unlocked_device(dir: &Path) -> Arc<Device> {
        old_device(dir);
        let d = Arc::new(device(dir));
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        d
    }

    fn put(d: &Device, name: &str) -> Result<(), String> {
        d.with_client_mut(|c| save_in(c, name))
    }

    fn save_in(c: &mut Client, name: &str) -> Result<(), String> {
        c.put(name, name.as_bytes()).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    }

    // each is there now, after another unlock, and after a restart
    fn all_there(d: Arc<Device>, dir: &Path, names: &[&str]) {
        let look = |d: &Device, when: &str| {
            for n in names {
                assert_eq!(d.get_file(n).as_deref(), Ok(n.as_bytes()), "{n} {when}");
            }
        };
        look(&d, "in the sitting it was saved in");
        d.lock(Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        look(&d, "after another unlock");
        drop(d);
        let d = device(dir);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        look(&d, "after a restart");
    }

    #[test]
    fn a_save_after_an_older_sync_ended_stays() {
        for lent in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = unlocked_device(tmp.path());
            let end = old_work(&d, lent, |_| ());
            d.lock(Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            let now = d.inner().client.as_ref().unwrap().writes();
            end();
            assert!(Arc::ptr_eq(&now, &d.inner().client.as_ref().unwrap().writes()), "the sitting's own client is still there");
            put(&d, "saved").unwrap();
            all_there(d, tmp.path(), &["saved"]);
        }
    }

    #[test]
    fn a_save_before_an_older_sync_ends_stays_and_does_not_wait_for_it() {
        for lent in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = unlocked_device(tmp.path());
            let end = old_work(&d, lent, |_| ());
            d.lock(Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            put(&d, "saved").unwrap();
            end();
            put(&d, "after").unwrap();
            all_there(d, tmp.path(), &["saved", "after"]);
        }
    }

    #[test]
    fn an_older_sync_that_writes_last_writes_nothing() {
        for lent in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = unlocked_device(tmp.path());
            // whole, and as a record of the log
            let end = old_work(&d, lent, |c| (c.save().is_ok(), c.put("old", b"old").is_ok(), save_in(c, "old").is_ok()));
            d.lock(Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            put(&d, "saved").unwrap();
            assert_eq!(end(), (false, false, false));
            put(&d, "after").unwrap();
            all_there(d, tmp.path(), &["saved", "after"]);
        }
    }

    // the app gone right after the older sync's last write
    #[test]
    fn a_restart_after_an_older_sync_wrote_last_finds_the_save() {
        for lent in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = unlocked_device(tmp.path());
            let end = old_work(&d, lent, |c| c.save().is_ok());
            d.lock(Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            put(&d, "saved").unwrap();
            assert!(!end());
            drop(d);
            let d = device(tmp.path());
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            assert_eq!(d.get_file("saved").unwrap(), b"saved");
        }
    }

    // what it saves with the app still locked is in the folder the unlock opens
    #[test]
    fn an_older_sync_that_ends_while_locked_keeps_what_it_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let end = old_sync(&d, |c| save_in(c, "old"));
        d.lock(Why::Asked);
        end().unwrap();
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        put(&d, "saved").unwrap();
        all_there(d, tmp.path(), &["old", "saved"]);
    }

    #[test]
    fn an_older_sync_ends_two_sittings_later() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let first = old_sync(&d, |c| save_in(c, "old").is_ok());
        let mut second = None;
        for name in ["second", "third"] {
            d.lock(Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            put(&d, name).unwrap();
            second.get_or_insert_with(|| old_sync(&d, |c| save_in(c, "old").is_ok()));
        }
        assert!(!first());
        put(&d, "between").unwrap();
        assert!(!second.unwrap()());
        all_there(d, tmp.path(), &["second", "third", "between"]);
    }

    #[test]
    fn an_older_sync_that_ends_leaves_this_sittings_own_sync_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let old = old_sync(&d, |_| ());
        d.lock(Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        let own = old_sync(&d, |c| save_in(c, "synced"));
        old();
        assert!(d.inner().away, "the client is still out");
        assert!(d.session().is_some());
        // kept beside until the client is back
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        d.save_file(".commonty/home-order", b".commonty/home-order").unwrap();
        own().unwrap();
        assert!(!d.inner().away);
        all_there(d, tmp.path(), &["synced", ".commonty/home-order"]);
    }

    // a talk saved by the translator while a sync has the client: there at
    // once, and still there when the sync is over
    #[test]
    fn a_saved_talk_waits_for_no_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let name = "Translations/2026-12-25 14.05.txt";
        let sync = old_sync(&d, |c| save_in(c, "synced"));
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        // on this thread: were it to wait for the client, it would never end
        d.save_file(name, name.as_bytes()).unwrap();
        assert!(d.inner().away, "the client is still out");
        assert_eq!(d.get_file(name).unwrap(), name.as_bytes());
        sync().unwrap();
        all_there(d, tmp.path(), &["synced", name]);
        for other in ["Translations/", "Translations/a/b", "Translations", "notes.txt"] {
            assert!(!crate::reads::deferrable(other), "{other}");
        }
    }

    // the client's leave to write, kept by a call after the client went
    #[test]
    fn leave_to_write_ends_with_its_sitting() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let kept = d.with_client_lent(|c| Ok(c.turn())).unwrap();
        assert!(kept.take().is_ok());
        d.lock(commonty_app_core::lock::Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert!(kept.take().is_err());
        let now = d.with_client_lent(|c| Ok(c.turn())).unwrap();
        assert!(now.take().is_ok());
    }

    #[test]
    fn a_client_lent_in_an_older_sitting_does_not_come_back() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let (taken, out) = std::sync::mpsc::channel();
        let (end, ends) = std::sync::mpsc::channel::<()>();
        let lent = d.clone();
        let t = std::thread::spawn(move || {
            lent.with_client_lent(|c| {
                taken.send(()).unwrap();
                ends.recv().unwrap();
                save_in(c, "old")
            })
        });
        out.recv().unwrap();
        d.lock(Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        put(&d, "saved").unwrap();
        // the sitting's own work on the network does not wait for it either
        assert!(d.with_client_away(|_| ()).is_some());
        end.send(()).unwrap();
        assert_eq!(t.join().unwrap(), Err("locked".into()), "it says that it saved nothing");
        put(&d, "after").unwrap();
        all_there(d, tmp.path(), &["saved", "after"]);
    }

    // What else reads or writes in the device's folder beside its client:
    // reads, a save while a sync is out or the app is locked, a failed unlock
    #[test]
    fn what_works_beside_the_client_leaves_it_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        let end = old_sync(&d, |c| save_in(c, "synced"));
        assert_eq!(d.get_file("notes.txt").unwrap(), b"kept");
        d.with_client(|c| Ok(c.list().len())).unwrap();
        d.save_file(".commonty/home-order", b".commonty/home-order").unwrap();
        d.note_unread();
        crate::saves::folder(&d.storage_dir());
        assert!(d.unlock_now(Some("111111"), &|_| Ok(())).is_err());
        end().unwrap();
        assert!(!d.inner().client.as_ref().unwrap().replaced());
        d.lock(Why::Asked);
        d.save_locked("locked", b"locked").unwrap();
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        d.with_client_mut(|c| c.take_inbox().map_err(|e| e.to_string())).unwrap();
        put(&d, "saved").unwrap();
        all_there(d, tmp.path(), &["synced", ".commonty/home-order", "locked", "saved"]);
    }

    // The sync of a sitting that ended fails to write: nobody is told of a
    // save that failed or a box that is away, and the app stays unlocked
    #[test]
    fn an_older_sync_that_is_refused_says_nothing_to_this_sitting() {
        let (tmp, boxed) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        old_device_with(tmp.path(), Some(boxed.path()));
        let d = Arc::new(device(tmp.path()));
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        // a send follows the sitting's first sync
        assert_eq!(d.sync_steps(), Some(Ok(())));
        put(&d, "first").unwrap();
        // a send that has the client for its last step, at the lock
        let writes = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        while !d.send_round(&writes, &mut None).unwrap() {}
        d.with_client_mut(|c| c.delete("first").map(|_| ()).map_err(|e| e.to_string())).unwrap();
        *d.before_told.lock().unwrap() = Some(Arc::new(std::sync::Barrier::new(2)));
        let at = d.before_told.lock().unwrap().clone().unwrap();
        let sending = { let (d, w) = (d.clone(), writes.clone()); std::thread::spawn(move || d.send_round(&w, &mut None)) };
        at.wait();
        d.lock(Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        *d.before_told.lock().unwrap() = None;
        put(&d, "saved").unwrap();
        at.wait();
        assert_eq!(sending.join().unwrap(), Ok(false), "sent by a round of this sitting's own");
        assert!(d.session().is_some());
        let now = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        assert_eq!(d.sync_steps(), Some(Ok(())));
        while !d.send_round(&now, &mut None).unwrap() {}
        all_there(d, tmp.path(), &["saved"]);
    }

    #[test]
    fn an_unlock_asked_for_twice_keeps_the_client() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let end = old_sync(&d, |c| save_in(c, "synced"));
        d.unlock_now(Some("654321"), &|_| Err("asked again".into())).unwrap();
        assert!(d.unlock_now(Some("111111"), &|_| Ok(())).is_err(), "a wrong PIN is still refused");
        end().unwrap();
        put(&d, "saved").unwrap();
        all_there(d, tmp.path(), &["synced", "saved"]);
    }

    // A send begun in one sitting and ended in the next: its count is of the
    // client before
    #[test]
    fn a_send_from_an_older_sitting_calls_nothing_of_this_one_sent() {
        let (tmp, boxed) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        old_device_with(tmp.path(), Some(boxed.path()));
        let d = Arc::new(device(tmp.path()));
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        for n in ["one", "two", "three"] {
            put(&d, n).unwrap();
        }
        let before = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        d.lock(Why::Asked);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        // nothing goes up before what the boxes hold is taken in
        assert_eq!(d.sync_steps(), Some(Ok(())));
        put(&d, "saved").unwrap();
        assert_eq!(d.send_round(&before, &mut None), Ok(false));
        let now = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        assert_eq!(now.now().done, 0);
        while !d.send_round(&now, &mut None).unwrap() {}
        assert_eq!(now.now().done, now.now().count);
    }

    // A lock does not wait for a sync under way, so an unlock can come before
    // that sync is over: it does not wait either, and what was saved while
    // locked is taken in all the same
    #[test]
    fn what_was_saved_while_locked_is_taken_in_when_an_old_sync_still_runs() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        let (sync, back) = away_until(&d);
        d.lock(Why::Asked);
        d.save_locked("shared/note.txt", b"while locked").unwrap();
        let again = d.clone();
        let unlock = std::thread::spawn(move || again.unlock(Some("654321")));
        // until it waits for the client, or has ended without it
        while d.queued.load(std::sync::atomic::Ordering::SeqCst) == 0 && !unlock.is_finished() {
            std::thread::yield_now();
        }
        assert!(unlock.is_finished(), "the unlock waited for the old sync");
        back.wait();
        sync.join().unwrap();
        unlock.join().unwrap().unwrap();
        assert_eq!(d.get_file("shared/note.txt").unwrap(), b"while locked");
    }

    // A sync under way may have read the boxes before what the signal tells of
    #[test]
    fn a_signal_during_a_sync_is_taken_once_it_is_over() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        let (sync, back) = away_until(&d);
        let told = d.clone();
        let signal = std::thread::spawn(move || told.sync_on_signal(&crate::feed::Pending { gap: true, ..Default::default() }, &|| {}));
        // until it waits for the client, or has given up without
        while d.queued.load(std::sync::atomic::Ordering::SeqCst) == 0 && !signal.is_finished() {
            std::thread::yield_now();
        }
        back.wait();
        sync.join().unwrap();
        assert!(signal.join().unwrap(), "the signal was dropped");
    }

    // storage.md, Reading on the device: reads never wait on a sync. With
    // the client out on a sync that does not come back, every read answers
    // from the read copy within 50 ms (the model's `read_finishes`,
    // `no_wait_on_sync`)
    #[test]
    fn reads_stay_instant_during_a_sync() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.save_file(".commonty/agent/x", b"3").unwrap();
        // each file read once first: what a sync holds up, not the disk's
        // first open (2026-12-21: 208 ms on a Windows runner for four cold
        // reads, its file scanner on the first open)
        type Read<'a> = (&'a str, &'a dyn Fn(&Device));
        let reads: [Read; 4] = [
            ("things", &|d| assert!(d.things().unwrap().iter().any(|t| t.name == "notes.txt"))),
            ("notes.txt", &|d| assert_eq!(d.get_file("notes.txt").unwrap(), b"kept")),
            ("agent/x", &|d| assert_eq!(d.get_file(".commonty/agent/x").unwrap(), b"3")),
            ("view", &|d| assert_eq!(d.view("notes.txt").map(|_| ()), Ok(()))),
        ];
        for (_, read) in &reads {
            read(&d);
        }
        let (sync, back) = away_until(&d);
        assert!(d.inner().client.is_none(), "the client is out");
        // what it waited for and its own work, not the wall clock: a macOS
        // runner stopped one read for 72 ms (2027-01-01)
        let waits = d.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        for _ in 0..50 {
            for (what, read) in &reads {
                let began = crate::thread_cpu::now();
                read(&d);
                let took = crate::thread_cpu::now() - began;
                assert!(took < std::time::Duration::from_millis(50), "reading {what} took {took:?} of work during a sync");
            }
        }
        assert_eq!(d.client_waits.load(std::sync::atomic::Ordering::SeqCst), waits, "a read waited for the client");
        back.wait();
        sync.join().unwrap();
    }

    // The same while the uploader holds the client between its steps and an
    // import writes: reads go on the copy, never behind a change in progress
    #[test]
    fn reads_stay_instant_during_an_upload() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        // read once first, as above: the disk's first open is not the upload's
        assert_eq!(d.get_file("notes.txt").unwrap(), b"kept");
        let (held, release) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (h, r, up) = (held.clone(), release.clone(), d.clone());
        let writer = std::thread::spawn(move || {
            up.with_client_mut_bg(|c| {
                c.put("big.bin", &vec![7u8; 8 << 20]).map_err(|e| e.to_string())?;
                h.wait();
                r.wait();
                Ok(())
            })
        });
        held.wait();
        // the upload gives the client back only below
        let waits = d.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        for _ in 0..20 {
            assert_eq!(d.get_file("notes.txt").unwrap(), b"kept");
        }
        assert_eq!(d.client_waits.load(std::sync::atomic::Ordering::SeqCst), waits, "a read waited for the client");
        release.wait();
        writer.join().unwrap().unwrap();
        assert_eq!(d.get_file("big.bin").unwrap().len(), 8 << 20, "seen once finished");
    }

    // A save while the client is out goes into the inbox: saved at once,
    // read back at once, taken in when the client is back; never a rollback
    // (the model's `read_not_older`, `inboxWrite`, `back`)
    #[test]
    fn reads_and_saves_during_a_sync() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        let (sync, back) = away_until(&d);
        let began = std::time::Instant::now();
        d.save_file(".commonty/apps", b"photos").unwrap();
        assert!(began.elapsed() < std::time::Duration::from_millis(500), "saved without waiting");
        assert_eq!(d.get_file(".commonty/apps").unwrap(), b"photos", "read back at once");
        assert!(d.file_exists(".commonty/apps").unwrap());
        assert_eq!(inbox::items(&d.storage_dir()).unwrap().len(), 1, "sealed on the disk");
        back.wait();
        sync.join().unwrap();
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty(), "taken in");
        assert!(!d.views.any_written());
        assert_eq!(d.with_client_home(|c| c.get(".commonty/apps").map_err(|e| e.to_string())).unwrap(), b"photos");
        assert_eq!(d.get_file(".commonty/apps").unwrap(), b"photos", "never older after");
    }

    // A save into the inbox survives the app quitting before the client
    // comes back: the next unlock takes it in
    #[test]
    fn a_save_during_a_sync_survives_a_quit() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        {
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            let (sync, back) = away_until(&d);
            d.save_file(".commonty/home-order", b"mail,photos").unwrap();
            // the app ends: locked, the client dropped while still out
            d.lock(Why::Asked);
            back.wait();
            sync.join().unwrap();
            assert!(d.inner().client.is_none());
        }
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.get_file(".commonty/home-order").unwrap(), b"mail,photos");
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty());
    }

    // A change asked during a sync waits for the sync's step, not the whole
    // sync (the sync's next step waits for it), and is never refused for one
    #[test]
    fn a_change_waits_one_sync_step_at_most() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let (sync, back) = away_until(&d);
        let syncing = d.clone();
        let next_step = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            back.wait();
            // the step back, then the sync's next step at once: the change
            // waiting goes first
            sync.join().unwrap();
            assert!(syncing.with_client_away(|_| std::thread::sleep(std::time::Duration::from_secs(2))).is_some());
        });
        let began = std::time::Instant::now();
        d.with_client_mut(|c| c.put("between.txt", b"x").map(|_| ()).map_err(|e| e.to_string())).unwrap();
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "waited {:?}", began.elapsed());
        // now out for 2 s of work that asks no box: a change is done after
        // it, reads go on meanwhile
        let out = std::time::Instant::now();
        while d.inner().client.is_some() {
            assert!(out.elapsed() < std::time::Duration::from_secs(10), "the next step never took the client");
            std::thread::yield_now();
        }
        let changing = d.clone();
        let change = std::thread::spawn(move || changing.with_client_mut(|c| c.put("after.txt", b"y").map(|_| ()).map_err(|e| e.to_string())));
        assert_eq!(d.get_file("between.txt").unwrap(), b"x");
        change.join().unwrap().unwrap();
        assert_eq!(d.get_file("after.txt").unwrap(), b"y");
        next_step.join().unwrap();
    }

    // How old this device's view is: by its own syncs, from the moment one
    // began to ask, and only by one that took in what the boxes gave
    #[cfg(unix)]
    #[test]
    fn a_change_goes_by_the_last_sync_where_the_view_is_older() {
        use crate::testing::{that_knows, Known, KNOWN};
        for how in KNOWN {
            let tmp = tempfile::tempdir().unwrap();
            let d = that_knows(tmp.path(), how);
            assert!(d.change_age().is_some_and(|a| a < 60 * 60), "{how:?}: {:?}", d.change_age());
            match how {
                Known::NoBox | Known::NeverAnswered => assert_eq!(d.view_age(), None, "{how:?}"),
                Known::Silent | Known::Due => assert!(d.view_age().unwrap() > 2 * 86_400, "{how:?}"),
                Known::Before => {}
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_views_age_is_of_this_devices_own_syncs() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        assert_eq!(d.view_age(), None, "it never synced");
        drop(d);
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        assert!(d.view_age().unwrap() < 60);
        let file = d.read_copy().unwrap().dir().join(TAKEN_IN);
        let old = now() - 3 * 3600;
        let set = |at: u64| {
            fs::write(&file, at.to_string()).unwrap();
            d.inner().heard = 0;
        };
        set(old);
        // one that is due, and one a box gave no list in
        d.sync_soon();
        slow.refuse(Some("index/"));
        assert!(!d.sync_whole().unwrap());
        assert!(d.view_age().unwrap() >= 3 * 3600, "no box gave its list");
        slow.refuse(None);
        crate::testing::until_whole(&d);
        assert!(d.view_age().unwrap() < 60);
        assert!(fs::read_to_string(&file).unwrap().parse::<u64>().unwrap() > old);
        // a clock set back: not known, and no reason to keep a change waiting
        set(now() + 9999);
        assert_eq!(d.view_age(), Some(VIEW_UNKNOWN));
        // not to be read (a folder in its place): not known, said at once, and
        // read again at the next use
        set(now() - 60);
        let aside = file.with_extension("aside");
        fs::rename(&file, &aside).unwrap();
        fs::create_dir(&file).unwrap();
        d.inner().heard = 0;
        let began = std::time::Instant::now();
        assert_eq!(d.view_age(), Some(VIEW_UNKNOWN));
        assert!(began.elapsed() < std::time::Duration::from_secs(1), "waited {:?}", began.elapsed());
        fs::remove_dir(&file).unwrap();
        fs::rename(&aside, &file).unwrap();
        assert!(d.view_age().is_some_and(|a| (60..600).contains(&a)));
    }

    // An app start on the marks an earlier version left, and never a lock: the
    // first sync's pass signs what is due, and the next finds nothing
    #[cfg(unix)]
    #[test]
    fn the_first_sync_after_a_start_does_the_keep_records() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        d.with_client_mut(|c| c.put("a.txt", b"a").map(|_| ()).map_err(|e| e.to_string())).unwrap();
        crate::testing::until_whole(&d);
        let marks = d.read_copy().unwrap().dir().join("keeps-signed");
        drop(d);
        let d = crate::testing::again(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        assert_eq!(d.session(), Some(0), "the first sitting");
        let reach = std::sync::Arc::new(crate::net::Reach::new(slow.clone()));
        d.with_client_mut(|c| {
            c.attach(crate::testing::PLACE, "r", "h", "box", reach);
            Ok(())
        })
        .unwrap();
        // the start's own sync, before the box was there, may have a pass on
        let ended = |d: &Device| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while d.keeping.load(std::sync::atomic::Ordering::SeqCst) != 0 {
                assert!(std::time::Instant::now() < until, "the pass did not end");
                std::thread::yield_now();
            }
        };
        let due = |d: &Device| d.read_copy().unwrap().keeps_due().due();
        ended(&d);
        for n in slow.names("keep/") {
            slow.take(&n);
        }
        let of = |st: &commonty_storage::stripe::Stripe| format!("{} {}\n", commonty_storage::stripe::keep_name(&st.bundle, st.k, st.m), "ab".repeat(16));
        let old: String = d.with_client(|c| Ok(c.cat.bundles.values().filter_map(|b| b.stripe.as_ref()).map(of).collect())).unwrap();
        fs::write(&marks, format!("1000000\n1 2 3 @00\n{old}")).unwrap();
        assert!(due(&d) > 0);
        crate::testing::until_whole(&d);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while due(&d) > 0 {
            assert!(std::time::Instant::now() < until, "no pass ran");
            std::thread::yield_now();
        }
        ended(&d);
        assert!(!slow.names("keep/").is_empty(), "nothing was signed");
        let was = fs::read(&marks).unwrap();
        crate::testing::until_whole(&d);
        ended(&d);
        assert_eq!((due(&d), fs::read(&marks).unwrap() == was), (0, true));
    }

    // A pass over the keep records that a lock ends while a box holds up its
    // last call: the next sitting's own pass does not wait for it
    #[cfg(unix)]
    #[test]
    fn a_sittings_keep_records_wait_for_no_pass_before_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        d.with_client_mut(|c| c.put("a.txt", b"a").map(|_| ()).map_err(|e| e.to_string())).unwrap();
        let settled = |d: &Device| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while d.read_copy().unwrap().keeps_due().due() > 0 {
                assert!(std::time::Instant::now() < until, "no pass ended");
                // after the unlock no box is there, so no sync is whole
                d.sync_whole().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        crate::testing::until_whole(&d);
        assert!(d.with_client(|c| Ok(c.cat.bundles.values().any(|b| b.stripe.is_some()))).unwrap());
        settled(&d);
        fs::remove_file(d.read_copy().unwrap().dir().join("keeps-signed")).unwrap();
        let ((out, is_out), (go, wait)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        slow.on_read("keep/", move || {
            out.send(()).unwrap();
            let _ = wait.recv();
        });
        crate::testing::until_whole(&d);
        is_out.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
        d.lock(Why::Asked);
        d.unlock(Some(crate::testing::PIN)).unwrap();
        settled(&d);
        drop(go);
    }

    // The first start of a version that keeps the time, on a device that
    // synced with one that did not, before any sync of its own
    #[cfg(unix)]
    #[test]
    fn a_device_that_synced_before_the_time_was_kept_goes_by_its_catalog() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        let dir = d.read_copy().unwrap().dir().to_path_buf();
        // another device's clock, a day ahead, came in with its catalog
        d.with_client_mut(|c| {
            let ahead = c.now() + 86_400;
            c.cat.seen.insert(77, ahead);
            c.put("a.txt", b"a").map(|_| ()).map_err(|e| e.to_string())
        })
        .unwrap();
        slow.hold();
        drop(d);
        fs::remove_file(dir.join(TAKEN_IN)).unwrap();
        let d = crate::testing::again(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        assert!(d.view_age().unwrap() < 60);
        assert!(!dir.join(TAKEN_IN).exists(), "said by a sync that took something in");
        slow.release();
    }

    // A box that took the connection and says nothing: whatever call the
    // sync is in, a change is made at once, and the sync goes on later
    #[cfg(unix)]
    #[test]
    fn a_change_never_waits_for_a_box_a_sync_waits_for() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        slow.hold();
        let syncing = d.clone();
        let sync = std::thread::spawn(move || syncing.sync_now());
        crate::testing::until_a_sync_waits(&d, &slow);
        for name in ["album", "repository", "note"] {
            d.with_client_mut(|c| c.put(name, name.as_bytes()).map(|_| ()).map_err(|e| e.to_string())).unwrap();
            assert_eq!(d.get_file(name).unwrap(), name.as_bytes());
        }
        assert!(slow.waiting() > 0, "the box had not answered yet");
        slow.release();
        assert_eq!(sync.join().unwrap(), Some(Ok(())), "giving way is no reason to lock");
        assert!(d.unlocked_now().is_ok());
        assert_eq!(d.inner().synced, 0, "to go on at the loop's next look");
        while !d.sync_whole().unwrap() {
            std::thread::yield_now();
        }
        assert!(!commonty_storage::boxes::PieceStore::list(slow.as_ref(), "index/").unwrap().is_empty(), "the box was told");
    }

    // Turns: a call that asks again at once never goes before one that waits,
    // and those that wait go in the order they asked
    #[cfg(unix)]
    #[test]
    fn whoever_waits_for_the_client_goes_before_who_asks_later() {
        use std::sync::atomic::Ordering::SeqCst;
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        for round in 0..100 {
            let order = Mutex::new(Vec::new());
            let turn = |who: &'static str| d.with_client_lent(|_| { order.lock().unwrap().push(who); Ok(()) }).unwrap();
            let asked = d.client_waits.load(SeqCst);
            std::thread::scope(|s| {
                let (end, ends) = std::sync::mpsc::channel::<()>();
                let (has, had) = std::sync::mpsc::channel();
                let turn = &turn;
                let d = &d;
                s.spawn(move || {
                    d.with_client_lent(|_| { has.send(()).unwrap(); ends.recv().unwrap(); Ok(()) }).unwrap();
                    turn("again");
                });
                had.recv().unwrap();
                for (n, who) in ["first", "second", "third"].into_iter().enumerate() {
                    s.spawn(move || turn(who));
                    while d.client_waits.load(SeqCst) <= asked + n {
                        std::thread::yield_now();
                    }
                }
                end.send(()).unwrap();
            });
            assert_eq!(order.into_inner().unwrap(), ["first", "second", "third", "again"], "round {round}");
        }
    }

    // The app locks, at once or after its last second, while changes and a
    // sync wait in the line: each is told so though the client is still out,
    // and the next sitting's line is empty. On threads nobody waits for: one
    // left in the line for good fails the test, not hangs it
    #[cfg(unix)]
    #[test]
    fn a_lock_sends_away_all_who_wait_in_the_line() {
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        let soon = Duration::from_secs(5);
        for last_second in [false, true] {
            d.unlock(Some("654321")).unwrap();
            let sitting = d.sitting().unwrap();
            let asked = d.client_waits.load(SeqCst);
            let ((end, ends), (has, had), (tell, told), (locked, through)) = (channel::<()>(), channel(), channel(), channel());
            let one = d.clone();
            std::thread::spawn(move || one.with_client_lent(|_| { has.send(()).unwrap(); let _ = ends.recv(); Ok(()) }));
            had.recv_timeout(soon).unwrap();
            for n in 0..3 {
                let (one, tell) = (d.clone(), tell.clone());
                std::thread::spawn(move || tell.send(one.with_client_lent(|_| Ok(()))));
                while d.client_waits.load(SeqCst) <= asked + n {
                    std::thread::yield_now();
                }
            }
            // a sync that waited long enough to stand in the line too
            let (one, aged) = (d.clone(), d.aged.load(SeqCst));
            std::thread::spawn(move || tell.send(one.with_client_away(|_| ()).ok_or("locked".into())));
            while d.aged.load(SeqCst) == aged {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(d.inner().line.len(), 4);
            let one = d.clone();
            std::thread::spawn(move || {
                if last_second { one.lock_after(sitting, Why::SystemLocked, || false) } else { one.lock(Why::SystemLocked) }
                let _ = locked.send(());
            });
            for _ in 0..4 {
                assert_eq!(told.recv_timeout(soon), Ok(Err("locked".to_string())), "last second: {last_second}");
            }
            assert_eq!(d.inner().line.len(), 0);
            // the lock is through once the one that has the client ends
            end.send(()).unwrap();
            through.recv_timeout(soon).unwrap();
            assert!(!d.inner().lock.is_unlocked());
        }
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.with_client_lent(|_| Ok("ran")), Ok("ran"));
    }

    // One app saves, a sync asks a box that says nothing, the others change
    // something without pause and nothing locks: each save goes through, and
    // so does the sync's own turn
    #[cfg(unix)]
    #[test]
    fn a_save_and_a_sync_get_their_turn_among_others_that_never_pause() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let bound = std::time::Duration::from_secs(10);
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        slow.hold();
        let stop = AtomicBool::new(false);
        let (saves, synced) = std::thread::scope(|s| {
            let (d, stop) = (&d, &stop);
            for _ in 0..3 {
                s.spawn(move || while !stop.load(SeqCst) {
                    d.with_client_lent(|_| { std::thread::sleep(std::time::Duration::from_millis(3)); Ok(()) }).unwrap();
                });
            }
            s.spawn(move || while !stop.load(SeqCst) { d.sync_now(); });
            let saves: Vec<_> = (0..20).map(|n| {
                let began = std::time::Instant::now();
                d.with_client_mut(|c| c.put("mine", &[n]).map(|_| ()).map_err(|e| e.to_string())).unwrap();
                began.elapsed()
            }).collect();
            // the others are under way by now
            let turn = s.spawn(move || while !stop.load(SeqCst) && d.with_client_away(|_| ()).is_none() {});
            let began = std::time::Instant::now();
            while !turn.is_finished() && began.elapsed() < bound {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let got = turn.is_finished();
            stop.store(true, SeqCst);
            slow.release();
            turn.join().unwrap();
            (saves, got)
        });
        assert_eq!(d.get_file("mine").unwrap(), [19]);
        assert!(saves.iter().all(|t| *t < bound), "a save waited: {saves:?}");
        assert!(synced, "the sync never had its turn");
    }

    // The app locks as a sync that waited long enough is first in the line and
    // its box does not answer: what the window hands over then goes behind it,
    // and is saved before the window's time is over
    #[cfg(unix)]
    #[test]
    fn the_last_words_are_saved_behind_a_sync_that_goes_first() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};
        for hurried in [false, true] {
            let tmp = crate::testing::in_memory();
            let (d, slow) = crate::testing::with_slow_box(tmp.path());
            let sitting = d.sitting().unwrap();
            slow.hold();
            if hurried {
                d.giving.hurry();
            }
            let order = Mutex::new(Vec::new());
            let handed = AtomicBool::new(false);
            let took = std::thread::scope(|s| {
                let (d, order, handed) = (&d, &order, &handed);
                let ((end, ends), (has, had)) = (channel::<()>(), channel());
                s.spawn(move || d.with_client_lent(|_| { has.send(()).unwrap(); let _ = ends.recv(); Ok(()) }));
                had.recv().unwrap();
                s.spawn(move || d.with_client_away(|c| {
                    order.lock().unwrap().push("sync");
                    let _ = c.put("sent", b"new");
                    let _ = c.sync();
                }));
                while d.aged.load(SeqCst) == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let asked = d.client_waits.load(SeqCst);
                let began = Instant::now();
                let lock = s.spawn(move || d.lock_after(sitting, Why::SystemLocked, || handed.load(SeqCst)));
                let words = s.spawn(move || {
                    let saved = d.save_file("words", b"the last");
                    order.lock().unwrap().push("words");
                    handed.store(true, SeqCst);
                    (saved, began.elapsed())
                });
                // they stand behind the sync before anyone gets the client
                while d.client_waits.load(SeqCst) == asked && !words.is_finished() {
                    std::thread::yield_now();
                }
                end.send(()).unwrap();
                let took = words.join().unwrap();
                slow.release();
                lock.join().unwrap();
                took
            });
            println!("hurried {hurried}: {took:?}");
            assert_eq!(took.0, Ok(()), "hurried {hurried}");
            assert!(took.1 < HAND_OVER, "hurried {hurried}: {:?}", took.1);
            assert_eq!(order.into_inner().unwrap(), ["sync", "words"]);
            refused(&d);
            d.unlock(Some(crate::testing::PIN)).unwrap();
            assert_eq!(d.get_file("words").unwrap(), b"the last");
        }
    }

    // A sync has the client as a person does something, and its box does not
    // answer. `aged`: it waited long enough to go before a change that waits;
    // else the client was free when it came. Either way a change waits for no
    // call to that box, or for a second at most once the sync gave way often,
    // and what needs no client waits for nothing. Timed is how soon the sync
    // lets go; all of it only where the folder is in memory: on a disk each
    // save waits for the disk too (a Mac's flushes all it holds)
    #[cfg(unix)]
    fn a_sync_before_a_person(aged: bool, box_does: impl Fn(&crate::testing::Slow), calls: impl Fn(&crate::testing::Slow) -> usize + Sync) {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use std::time::{Duration, Instant};
        let put = |c: &mut Client, name: &str| c.put(name, b"new").map(|_| ()).map_err(|e| e.to_string());
        for hurried in [false, true] {
            let tmp = crate::testing::in_memory();
            let (d, slow) = crate::testing::with_slow_box(tmp.path());
            d.with_client_mut(|c| put(c, "here")).unwrap();
            box_does(&slow);
            let order = Mutex::new(Vec::new());
            let before = AtomicUsize::new(usize::MAX);
            let (took, (asked_any, let_go), change_asked, alone) = std::thread::scope(|s| {
                let (d, order, slow, calls, before) = (&d, &order, &slow, &calls, &before);
                let (end, ends) = std::sync::mpsc::channel::<()>();
                let (has, had) = std::sync::mpsc::channel();
                if aged {
                    s.spawn(move || d.with_client_lent(|_| { has.send(()).unwrap(); ends.recv().unwrap(); Ok(()) }).unwrap());
                    had.recv().unwrap();
                }
                if hurried {
                    d.giving.hurry();
                }
                let sync = s.spawn(move || d.with_client_away(|c| {
                    order.lock().unwrap().push("sync");
                    put(c, "sent").unwrap();
                    before.store(calls(slow), SeqCst);
                    let _ = c.sync();
                    (calls(slow) > before.load(SeqCst), Instant::now())
                }).unwrap());
                while if aged { d.aged.load(SeqCst) == 0 } else { calls(slow) <= before.load(SeqCst) } {
                    std::thread::sleep(Duration::from_millis(5));
                }
                // whoever waits for a box that never answers is let go in the
                // end, so the test ends and says so
                let (done, ended) = std::sync::mpsc::channel::<()>();
                let alone = s.spawn(move || {
                    let alone = ended.recv_timeout(Duration::from_secs(60)).is_ok();
                    if !alone {
                        slow.each(0);
                        slow.halve(false);
                        slow.release();
                    }
                    alone
                });
                let asked = d.client_waits.load(SeqCst);
                let change = s.spawn(move || {
                    let began = Instant::now();
                    d.with_client_lent(|c| { order.lock().unwrap().push("change"); put(c, "changed") }).unwrap();
                    (began, began.elapsed())
                });
                while d.client_waits.load(SeqCst) == asked && !change.is_finished() {
                    std::thread::yield_now();
                }
                if aged {
                    end.send(()).unwrap();
                }
                while order.lock().unwrap().is_empty() {
                    std::thread::yield_now();
                }
                let timed = |f: &dyn Fn()| { let began = Instant::now(); f(); began.elapsed() };
                let state = timed(&|| d.save_file("photos/settings", b"state").unwrap());
                let open = timed(&|| assert_eq!(d.get_file("here").unwrap(), b"new"));
                let list = timed(&|| assert!(d.with_client(|c| Ok(c.list().iter().any(|f| f.name == "here"))).unwrap()));
                let save = timed(&|| d.save_file("saved", b"saved").unwrap());
                let (began, change) = change.join().unwrap();
                done.send(()).unwrap_or(());
                ([("state", state), ("open", open), ("list", list), ("save", save), ("change", change)], sync.join().unwrap(), began, alone.join().unwrap())
            });
            let gave_way = let_go.saturating_duration_since(change_asked);
            println!("aged {aged}, hurried {hurried}: let go in {gave_way:?}, {took:?}");
            assert!(alone, "aged {aged}, hurried {hurried}: someone waited for the box");
            // no call of the sync's began while the change waited, but once hurried
            assert_eq!(asked_any, hurried || !aged);
            slow.each(0);
            slow.halve(false);
            slow.release();
            assert_eq!(order.into_inner().unwrap(), ["sync", "change"]);
            let most = |waits: bool| Duration::from_millis(if waits { 1500 } else { 500 });
            assert!(gave_way < most(hurried), "aged {aged}, hurried {hurried}: the sync let go after {gave_way:?}");
            let in_memory = tmp.path().starts_with("/dev/shm");
            for (what, t) in took.into_iter().filter(|(what, _)| in_memory || matches!(*what, "open" | "list")) {
                assert!(t < most(hurried && matches!(what, "save" | "change")), "aged {aged}, hurried {hurried}: {what} took {t:?}");
            }
            crate::testing::until_whole(&d);
            for (name, bytes) in [("changed", &b"new"[..]), ("saved", b"saved"), ("photos/settings", b"state")] {
                assert_eq!(d.get_file(name).unwrap(), bytes);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_person_beside_a_sync_whose_box_never_answers() {
        for aged in [false, true] {
            a_sync_before_a_person(aged, |b| b.hold(), |b| b.asked());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_person_beside_a_sync_whose_box_takes_5_s_for_each_call() {
        for aged in [false, true] {
            a_sync_before_a_person(aged, |b| b.each(5000), |b| b.asked());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_person_beside_a_sync_whose_box_stops_half_way_in_a_send() {
        for aged in [false, true] {
            a_sync_before_a_person(aged, |b| b.halve(true), |b| b.stopped());
        }
    }

    // What a box did not say, or this device could not keep, is no whole
    // sync, and none of it is a reason to lock
    #[cfg(unix)]
    #[test]
    fn a_sync_that_failed_part_way_is_not_whole() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(&tmp.path().join("phone"));
        let mut laptop = crate::testing::second(&d, &tmp.path().join("laptop"), &slow);
        assert_eq!(d.sync_whole(), Ok(true));
        slow.refuse(Some("index/"));
        assert_eq!(d.sync_whole(), Ok(false), "a box's list refused");
        slow.refuse(None);
        assert_eq!(d.sync_whole(), Ok(true));
        // taken in, and then not to be kept on the disk
        laptop.put("beans.txt", b"beans").unwrap();
        laptop.sync().unwrap();
        let dir = d.storage_dir();
        let may = |dir: &Path, mode| fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
        let shut = dir.clone();
        slow.on_read("index/", move || may(&shut, 0o500));
        let ended = d.sync_whole();
        may(&dir, 0o700);
        assert_eq!(ended, Ok(false), "not kept");
        assert!(d.unlocked_now().is_ok());
        assert_eq!(d.sync_whole(), Ok(true));
        assert_eq!(d.get_file("beans.txt").unwrap(), b"beans");
    }

    // A sync that left a call for someone is not whole, for what goes for good
    // by it and for everyone who asks after that
    #[cfg(unix)]
    #[test]
    fn a_sync_that_left_a_call_is_whole_to_nobody() {
        use commonty_storage::boxes::PieceStore as _;
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        let box_ = crate::net::Reach::new(slow);
        d.giving.wait_begins();
        assert!(d.giving.within(|| box_.free()).is_err(), "left");
        d.giving.wait_ends();
        let before = d.heard_whole();
        assert_eq!(d.sync_whole(), Ok(false), "taken for a whole one after the look");
        assert_eq!(d.heard_whole(), before, "noted as whole");
        assert_eq!(d.sync_whole(), Ok(true));
        assert!(d.heard_whole() > before);
    }

    // Someone changes something all the time: the sync still ends, and what
    // was changed goes out
    #[cfg(unix)]
    #[test]
    fn a_sync_ends_however_often_something_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(tmp.path());
        slow.each(5);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (busy, stops) = (d.clone(), stop.clone());
        let person = std::thread::spawn(move || {
            let mut n = 0u32;
            while !stops.load(std::sync::atomic::Ordering::SeqCst) {
                busy.with_client_mut(|c| c.put(&format!("n{}", n % 7), &n.to_le_bytes()).map(|_| ()).map_err(|e| e.to_string())).unwrap();
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            n
        });
        let mut passes = 0;
        while !d.sync_whole().unwrap() {
            passes += 1;
            assert!(passes < 60, "gave way {passes} times and never ended");
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(person.join().unwrap() > 0);
        assert!(!commonty_storage::boxes::PieceStore::list(slow.as_ref(), "index/").unwrap().is_empty());
    }

    // Locked: the read copy goes with the client, and with it every read
    #[test]
    fn lock_drops_the_read_copy() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        assert!(d.views.has_view());
        let (sync, back) = away_until(&d);
        d.save_file(".commonty/apps", b"x").unwrap();
        d.lock(Why::Asked);
        assert!(!d.views.has_view());
        assert!(!d.views.any_written());
        assert_eq!(d.get_file("notes.txt"), Err("locked".into()));
        assert_eq!(d.with_client(|_| Ok(())), Err("locked".into()));
        back.wait();
        sync.join().unwrap();
        assert!(!d.views.has_view(), "a client coming back after the lock leaves no copy");
    }

    // Reads only move forward: each change is in every read after it, while
    // home and across the client going out and coming back (the model's
    // `read_mono_reach`)
    #[test]
    fn no_rollback_across_syncs() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        for i in 0..5u8 {
            d.with_client_mut(|c| c.put("n", &[i]).map(|_| ()).map_err(|e| e.to_string())).unwrap();
            assert_eq!(d.get_file("n").unwrap(), [i]);
            let (sync, back) = away_until(&d);
            assert_eq!(d.get_file("n").unwrap(), [i], "the copy the client left");
            back.wait();
            sync.join().unwrap();
            assert_eq!(d.get_file("n").unwrap(), [i]);
        }
    }

    // Security review 2026-12-20: a security counter (the kept Allows'
    // generation, agent.rs `raise`), a key or a grant never waits in the
    // inbox during a sync, where a crash could roll it back: it goes into
    // the catalog on the disk before the save returns, and nothing after it
    // (the key's rotation) happens before
    #[test]
    fn a_security_counter_never_waits_in_the_inbox() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let counter = ".commonty/agent/0123456789abcdef0123456789abcdef";
        assert!(!crate::reads::deferrable(counter));
        let (sync, back) = away_until(&d);
        let (saving, asked) = (d.clone(), d.client_waits.load(std::sync::atomic::Ordering::SeqCst));
        let save = std::thread::spawn(move || saving.save_file(counter, b"2"));
        while d.client_waits.load(std::sync::atomic::Ordering::SeqCst) == asked {
            std::thread::yield_now();
        }
        assert!(!save.is_finished(), "saved while it is in no catalog");
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty(), "nothing in the inbox");
        assert!(d.views.written(counter).is_none());
        // once the sync's step is over it goes straight into the catalog, saved
        back.wait();
        save.join().unwrap().unwrap();
        sync.join().unwrap();
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty());
        let reopened = Client::open_with(&d.storage_dir(), d.with_client(|c| Ok(c.device_key())).unwrap(), commonty_storage::FleetConfig::app(None)).unwrap();
        assert_eq!(reopened.get(counter).unwrap(), b"2", "on the disk before the save returned");
    }

    // What is kept after a sync is read behind everybody, whoever asked for
    // the sync: through the relay it goes within the background's part
    #[cfg(unix)]
    #[test]
    fn what_is_kept_after_a_sync_is_read_as_background_work() {
        use crate::testing::{second, until_whole, with_slow_box};
        let (tmp, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (d, slow) = with_slow_box(tmp.path());
        let mut c = second(&d, &other.path().join("storage"), &slow);
        c.put("photos/marks/one", b"a mark").unwrap();
        c.sync().unwrap();
        slow.pieces_read();
        until_whole(&d);
        let began = std::time::Instant::now();
        while !d.with_client(|c| Ok(c.is_here("photos/marks/one"))).unwrap() {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "never kept");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let read = slow.pieces_read();
        assert!(!read.is_empty());
        assert!(read.iter().all(|u| *u == commonty_storage_net::relay_budget::Urgency::Background), "{read:?}");
    }

    // Security review 2026-12-21: a read copy still held when the device
    // locks (a read under way, the refresh after a sync) is revoked with the
    // sitting: it decrypts nothing more, even a file on this device, and the
    // refresh stops before its next file
    #[test]
    fn lock_stops_reads_and_the_refresh_under_way() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let held = d.read_copy().unwrap();
        assert_eq!(held.get("notes.txt").unwrap(), b"kept");
        d.lock(Why::Asked);
        assert!(held.is_revoked());
        assert!(held.get("notes.txt").is_err(), "a held copy opens nothing after the lock");
        assert_eq!(keep_missing(&held), 0);
        // and no accessor yields a key from it
        assert!(held.ring().gens.is_empty());
        assert!(held.device_key().unseal(b"sealed").is_err());
        assert_eq!(held.device_key().sign(b"m"), [0u8; 64]);
        assert!(held.stores().is_empty());
        // the next sitting has its own copies, not revoked
        d.unlock(Some("654321")).unwrap();
        let fresh = d.read_copy().unwrap();
        assert!(!fresh.is_revoked());
        assert_eq!(fresh.get("notes.txt").unwrap(), b"kept");
        assert!(held.is_revoked(), "the old sitting's copy stays revoked");
    }

    // Sending what was saved (send.rs): the writer saves as the app does and
    // calls no sync; the other device syncs as a signal makes it

    // a second device of the same owner, on the same box
    fn second(dir: &Path, keys: Keys, box_dir: &Path) -> Client {
        let mut c = Client::create(&dir.join("second"), "laptop", keys).unwrap();
        c.add_box(box_dir, "r", "h", "box").unwrap();
        c.sync().unwrap();
        c
    }

    // a device, and the account's other one, on one box (its tests run on Unix alone)
    #[cfg(unix)]
    pub(crate) fn with_a_second(dir: &Path) -> (Device, Client) {
        let box_dir = dir.join("box");
        let keys = old_device_with(dir, Some(&box_dir));
        let d = device(dir);
        d.unlock(Some("654321")).unwrap();
        let b = second(dir, keys, &box_dir);
        (d, b)
    }

    // unlocked, its uploader running as the app runs it
    fn sending(dir: &Path) -> Arc<Device> {
        let d = Arc::new(device(dir));
        d.sender.retry_ms.store(100, std::sync::atomic::Ordering::SeqCst);
        d.unlock(Some("654321")).unwrap();
        let up = d.clone();
        std::thread::spawn(move || up.upload_loop());
        d
    }

    fn arrives(b: &mut Client, name: &str, body: &[u8]) -> std::time::Duration {
        let began = std::time::Instant::now();
        loop {
            b.sync().unwrap();
            if b.get(name).is_ok_and(|got| got == body) {
                return began.elapsed();
            }
            assert!(began.elapsed() < std::time::Duration::from_secs(15), "{name} never arrived: {:?}", b.get(name));
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    // what was saved until now is sent, by the sender's own word: how long the
    // disk takes is no matter (the box and both devices are on one here, 34
    // flushes a save). Stops at a send that failed, and at one that never ends
    fn sent(d: &Device) {
        use std::sync::atomic::Ordering::SeqCst;
        let writes = d.with_client(|c| Ok(c.writes())).unwrap();
        let (count, failures) = (writes.now().count, d.sender.failures());
        let began = std::time::Instant::now();
        while writes.now().done < count {
            assert_eq!(d.sender.failures(), failures, "a send failed: {:?}", d.sender.status());
            assert!(began.elapsed() < std::time::Duration::from_secs(60), "never sent, in front {}: {:?}", d.in_front.load(SeqCst), writes.now());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_save_leaves_the_device_within_seconds() {
        use std::time::Duration;
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        // behind other windows: it goes all the same
        d.in_front.store(false, std::sync::atomic::Ordering::SeqCst);
        d.save_file("note.txt", b"one").unwrap();
        sent(&d);
        // it waited only for more of the burst, and after a slow send
        let paused = d.sender.paused();
        assert!(paused.burst <= Duration::from_secs(4), "{paused:?}");
        assert!(paused.slow <= paused.after * 3, "{paused:?}");
        // told, the other device has it at its next sync
        b.sync().unwrap();
        assert_eq!(b.get("note.txt").unwrap(), b"one");
        // a burst goes together
        for i in 0..40 {
            d.save_file(&format!("burst/{i}"), format!("file {i}").as_bytes()).unwrap();
        }
        sent(&d);
        let paused = d.sender.paused();
        assert!(paused.burst <= Duration::from_secs(4) && paused.slow <= paused.after * 3, "{paused:?}");
        b.sync().unwrap();
        for i in [0, 39] {
            assert_eq!(b.get(&format!("burst/{i}")).unwrap(), format!("file {i}").as_bytes());
        }
        // and nothing more waits
        let began = std::time::Instant::now();
        while d.with_client(|c| Ok(c.unsent())).unwrap() {
            assert!(began.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    // the end of an upload tells the others by itself, the app staying open
    #[test]
    fn a_large_file_is_on_another_device_once_its_upload_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        let film: Vec<u8> = (0..20u32 << 18).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
        d.with_client_mut(|c| c.put("film.mp4", &film).map(|_| ()).map_err(|e| e.to_string())).unwrap();
        arrives(&mut b, "film.mp4", &film);
    }

    // what app 0.13 recorded as stored with its pieces deleted: the uploader
    // finds it by itself and sends it again from this device's copy
    #[test]
    fn pieces_missing_on_the_box_go_up_again_by_themselves() {
        use commonty_storage::boxes::{DirStore, PieceStore};
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.save_file("note.txt", b"only copy").unwrap();
        d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        assert_eq!(d.with_client(|c| Ok(c.waiting_uploads())).unwrap(), 0, "not stored");
        let store = DirStore::open(&box_dir).unwrap();
        let pieces = store.list("pieces/").unwrap();
        assert!(!pieces.is_empty());
        for n in &pieces {
            store.delete(n).unwrap();
        }
        let up = d.clone();
        std::thread::spawn(move || up.upload_loop());
        let began = std::time::Instant::now();
        while store.list("pieces/").unwrap() != pieces {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "never sent again");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let mut b = second(tmp.path(), keys, &box_dir);
        arrives(&mut b, "note.txt", b"only copy");
        assert!(d.with_client(|c| Ok(c.files_not_on_boxes())).unwrap().is_empty());
        d.lock(Why::Asked);
    }

    // closing or quitting right after a save: it goes first, so another
    // device has it with this one already gone
    #[test]
    fn closing_right_after_a_save_sends_it_first() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        d.save_file("note.txt", b"last words").unwrap();
        assert!(d.send_before_close(crate::send::BEFORE_CLOSE));
        d.lock(Why::Asked);
        b.sync().unwrap();
        assert_eq!(b.get("note.txt").unwrap(), b"last words");
    }

    // `send_now` returns once it is stored, with other writes going on all
    // the while; with the box away it says so, and a call once it is back
    // does not wait out the pause
    #[test]
    fn send_now_returns_once_what_was_saved_is_stored() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        let most = std::time::Duration::from_secs(20);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (other, stopped) = (d.clone(), stop.clone());
        let busy = std::thread::spawn(move || {
            while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                other.save_file("busy.txt", b"again").unwrap();
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        d.save_file("backup/one", b"one").unwrap();
        d.send_now(most).unwrap();
        b.sync().unwrap();
        assert_eq!(b.get("backup/one").unwrap(), b"one");
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        busy.join().unwrap();
        d.send_now(most).unwrap();

        // the pause after a failure far longer than the test
        d.sender.retry_ms.store(600_000, std::sync::atomic::Ordering::SeqCst);
        let kept = tmp.path().join("box-away");
        fs::rename(&box_dir, &kept).unwrap();
        fs::write(&box_dir, b"away").unwrap();
        d.save_file("backup/two", b"two").unwrap();
        assert!(d.send_now(most).is_err(), "not stored with the box away");
        fs::remove_file(&box_dir).unwrap();
        fs::rename(&kept, &box_dir).unwrap();
        d.send_now(most).unwrap();
        b.sync().unwrap();
        assert_eq!(b.get("backup/two").unwrap(), b"two");
        d.lock(Why::Asked);
        assert!(d.send_now(most).is_err(), "locked");
    }

    #[test]
    fn a_save_with_the_box_away_is_sent_when_it_is_back() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        // the box's folder away, a file in its place: nothing can be put
        let kept = tmp.path().join("box-away");
        fs::rename(&box_dir, &kept).unwrap();
        fs::write(&box_dir, b"away").unwrap();
        d.save_file("note.txt", b"later").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(d.with_client(|c| Ok(c.unsent())).unwrap(), "kept while the box is away");
        fs::remove_file(&box_dir).unwrap();
        fs::rename(&kept, &box_dir).unwrap();
        arrives(&mut b, "note.txt", b"later");
    }

    #[test]
    fn a_save_just_before_quitting_is_sent_after_the_next_unlock() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        // no uploader: quit before anything could go
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        d.save_file("note.txt", b"just before").unwrap();
        d.lock(Why::Asked);
        drop(d);
        let mut b = second(tmp.path(), keys, &box_dir);
        b.sync().unwrap();
        assert!(b.get("note.txt").is_err(), "not sent before the quit");
        let _d = sending(tmp.path());
        arrives(&mut b, "note.txt", b"just before");
    }

    // a device that keeps every name as it is called, as earlier versions do,
    // beside this one: a person's folder called like an app's never meets the
    // app's files, and the two devices share one file, whichever wrote it
    #[test]
    fn a_folder_called_like_an_app_is_the_persons_on_every_device() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let mut b = second(tmp.path(), keys, &box_dir);
        let (entry, original) = (format!("photos/e/{}", "a".repeat(64)), format!("movies/o/{}", "b".repeat(32)));
        let apps = ["photos/state", &entry, &original, "mail/index.json", "git/notes/tips/x", ".commonty/apps"];
        let folders = ["photos", "movies", "git", "mail", ".commonty", "games"];
        let save = |name: &str, body: &[u8]| {
            d.with_client_mut(|c| {
                let at = persons_place(c, name);
                c.put(&at, body).map_err(|e| e.to_string())?;
                c.sync().map(|_| ()).map_err(|e| e.to_string())
            })
            .unwrap()
        };
        let shown = || -> Vec<String> { d.personal_things().unwrap().into_iter().map(|t| t.name).filter(|n| n != "notes.txt").collect() };
        let text = |name: &str| d.view(name).map(|v| v.text.unwrap());
        d.with_client_mut(|c| {
            for n in apps {
                c.put(n, b"the app's").map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(shown(), [""; 0], "an app's files are not the person's");

        // the very names the apps have, and one of the person's own
        for n in apps {
            assert!(d.view(n).is_err(), "{n}");
            save(n, b"mine");
        }
        for f in folders {
            save(&format!("{f}/cat.txt"), b"cat");
        }
        let mut want: Vec<String> = apps.iter().map(|n| n.to_string()).chain(folders.map(|f| format!("{f}/cat.txt"))).collect();
        want.sort();
        let mut all = shown();
        all.sort();
        assert_eq!(all, want);
        for n in apps {
            assert_eq!(text(n).unwrap(), "mine", "{n}");
            assert_eq!(d.get_file(n).unwrap(), b"the app's", "{n}");
        }

        // the other device has them under their own names, but for those an
        // app would take for its own
        arrives(&mut b, "games/cat.txt", b"cat");
        for f in folders {
            let (at, not) = if ["mail", "git", ".commonty"].contains(&f) { ("~", "") } else { ("", "~") };
            assert_eq!(b.get(&format!("{at}{f}/cat.txt")).unwrap(), b"cat", "{f}");
            assert!(b.get(&format!("{not}{f}/cat.txt")).is_err(), "{f}");
        }

        // it saves under the plain name: shown here, and one file for both
        b.put("photos/2026/dog.txt", b"dog").unwrap();
        b.put("photos/cat.txt", b"another cat").unwrap();
        b.sync().unwrap();
        d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        assert_eq!(text("photos/2026/dog.txt").unwrap(), "dog");
        assert_eq!(text("photos/cat.txt").unwrap(), "another cat");
        save("photos/2026/dog.txt", b"old dog");
        save("photos/cat.txt", b"older cat");
        arrives(&mut b, "photos/cat.txt", b"older cat");
        assert_eq!(b.get("photos/2026/dog.txt").unwrap(), b"old dog");
        assert_eq!(b.get("photos/state").unwrap(), b"the app's");
        assert_eq!(shown().len(), want.len() + 1);
    }

    // told before the contents are up (as a sync, and older releases, do):
    // the other device reads what it had, never an error, and its own save on
    // top stands beside the newer one, not over it; with the writer closed,
    // it goes on working, and gets the newer one once the writer is back
    #[test]
    fn a_version_still_on_its_way_reads_as_the_one_before() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let mut b = second(tmp.path(), keys, &box_dir);
        d.with_client_mut(|c| {
            c.put("mail/index.json", b"v1").map_err(|e| e.to_string())?;
            c.sync().map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();
        arrives(&mut b, "mail/index.json", b"v1");
        d.with_client_mut(|c| {
            c.upload_elsewhere = true;
            c.put("mail/index.json", b"v2").map_err(|e| e.to_string())?;
            c.put("new.txt", b"new").map_err(|e| e.to_string())?;
            c.sync().map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();
        d.lock(Why::Asked);
        drop(d);
        b.sync().unwrap();
        let read = b.read("mail/index.json").unwrap();
        assert_eq!((read.bytes.as_slice(), read.newer_coming), (&b"v1"[..], true));
        assert!(matches!(b.get("new.txt"), Err(commonty_storage::Error::OnItsWay(_))));
        assert!(b.list().iter().all(|l| l.name != "new.txt"));
        b.put("mail/index.json", b"mine").unwrap();
        assert_eq!(b.get("mail/index.json").unwrap(), b"mine");
        let _d = sending(tmp.path());
        arrives(&mut b, "new.txt", b"new");
        let mut both: Vec<Vec<u8>> = b.list().into_iter().filter(|l| l.path == "mail/index.json").map(|l| b.get(&l.name).unwrap()).collect();
        both.sort();
        assert_eq!(both, [b"mine".to_vec(), b"v2".to_vec()]);
    }

    // a save this device still has to send, the app closed on it, and unlocked
    // again with nothing done behind Home yet
    fn unsent(dir: &Path) -> (Arc<Device>, Client, PathBuf) {
        let box_dir = dir.join("box");
        let keys = old_device_with(dir, Some(&box_dir));
        let d = device(dir);
        d.unlock(Some("654321")).unwrap();
        let b = second(dir, keys, &box_dir);
        d.with_client_mut(|c| {
            c.upload_elsewhere = true;
            c.put("new.txt", b"new").and_then(|_| c.sync()).map(|_| ()).map_err(|e| e.to_string())
        })
        .unwrap();
        d.lock(Why::Asked);
        drop(d);
        let d = Arc::new(device(dir));
        d.sender.retry_ms.store(100, std::sync::atomic::Ordering::SeqCst);
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        (d, b, box_dir)
    }

    fn arrives_once_sending(d: &Arc<Device>, b: &mut Client) {
        let up = d.clone();
        std::thread::spawn(move || up.upload_loop());
        arrives(b, "new.txt", b"new");
        assert_eq!(d.send_now(std::time::Duration::from_secs(15)), Ok(()));
        assert_eq!(d.with_client_mut(|c| Ok((c.unsent(), c.take_in_first))), Ok((false, false)));
        assert_eq!(d.status().uploads.error, None);
    }

    // the uploader has the client when the unlock's sync comes
    #[test]
    fn an_unlocks_sync_waits_for_a_send_under_way() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b, _) = unsent(tmp.path());
        let (has, had) = std::sync::mpsc::channel();
        let (end, ends) = std::sync::mpsc::channel::<()>();
        let send = d.clone();
        let sending = std::thread::spawn(move || send.with_client_away(|c| {
            has.send(()).unwrap();
            ends.recv().unwrap();
            c.flush().unwrap();
            c.send_catalog(c.writes().now().count).unwrap()
        }));
        had.recv().unwrap();
        let waiting = d.queued.load(std::sync::atomic::Ordering::SeqCst);
        let behind = { let d = d.clone(); std::thread::spawn(move || d.after_unlock()) };
        while !behind.is_finished() && d.queued.load(std::sync::atomic::Ordering::SeqCst) == waiting {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        end.send(()).unwrap();
        assert_eq!(sending.join().unwrap(), Some(false), "nothing is told before the sync");
        behind.join().unwrap();
        assert_eq!(d.with_client_mut(|c| Ok(c.take_in_first)), Ok(false), "the sync was left out");
        arrives_once_sending(&d, &mut b);
    }

    // no box takes the catalog at the unlock's sync, and one does a moment
    // later: nothing is called sent until a sync has been made up for
    #[test]
    fn nothing_is_called_sent_before_an_unlocks_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b, box_dir) = unsent(tmp.path());
        let (is, away) = (box_dir.join("commonty-box"), box_dir.join("away"));
        fs::rename(&is, &away).unwrap();
        d.after_unlock();
        fs::rename(&away, &is).unwrap();
        let writes = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        let why = d.send_round(&writes, &mut None).unwrap_err();
        assert!(why.starts_with("saved here, waiting for the first sync (box: "), "no reason said: {why}");
        assert_eq!(d.with_client_mut(|c| Ok(c.unsent())), Ok(true));
        assert!(!d.send_before_close(std::time::Duration::from_secs(1)));
        arrives_once_sending(&d, &mut b);
    }

    // the unlock's first sync comes in the middle of a send that began before
    // it and so took nothing up: that send has sent nothing
    #[test]
    fn a_send_begun_before_an_unlocks_first_sync_is_not_sent() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _b, _) = unsent(tmp.path());
        let writes = d.with_client_mut(|c| Ok(c.writes())).unwrap();
        let syncing = d.clone();
        *d.before_tell.lock().unwrap() = Some(Box::new(move || {
            syncing.after_unlock();
        }));
        assert_eq!(d.send_round(&writes, &mut None), Err("saved here, waiting for the first sync".into()));
        assert_eq!(d.with_client_mut(|c| Ok(c.waiting_uploads() > 0)), Ok(true));
        d.before_tell.lock().unwrap().take();
        d.after_unlock();
        assert_eq!(d.send_round(&writes, &mut None), Ok(true));
        assert_eq!(d.with_client_mut(|c| Ok((c.waiting_uploads(), c.unsent()))), Ok((0, false)));
    }

    // the sender shows what holds it, until something is sent
    #[test]
    fn a_sender_held_before_the_first_sync_says_so_until_it_sends() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _b, box_dir) = unsent(tmp.path());
        let (is, away) = (box_dir.join("commonty-box"), box_dir.join("away"));
        fs::rename(&is, &away).unwrap();
        d.after_unlock();
        let up = d.clone();
        std::thread::spawn(move || up.upload_loop());
        let held = d.send_now(std::time::Duration::from_secs(15)).unwrap_err();
        assert!(held.starts_with("saved here, waiting for the first sync (box: "), "no reason said: {held}");
        assert_eq!(d.status().uploads.error, Some(held));
        fs::rename(&away, &is).unwrap();
        let began = std::time::Instant::now();
        while d.status().uploads.error.is_some() {
            assert!(began.elapsed() < std::time::Duration::from_secs(15), "still held");
            std::thread::yield_now();
        }
        assert_eq!(d.with_client_mut(|c| Ok(c.waiting_uploads())), Ok(0), "cleared before anything was sent");
    }

    // a large file and a folder, the app closed while they go up and opened
    // again: the other device never lists a file it cannot open
    #[test]
    fn a_large_upload_closed_halfway_finishes_and_never_shows_a_broken_file() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut noise = |n: usize| -> Vec<u8> {
            (0..n)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed as u8
                })
                .collect()
        };
        let film = noise(20 << 20);
        let folder: Vec<(String, Vec<u8>)> = (0..200).map(|i| (format!("folder/{i}"), noise(1 + (i * 977) % 60_000))).collect();
        let d = sending(tmp.path());
        let mut b = second(tmp.path(), keys, &box_dir);
        d.with_client_mut(|c| c.put("film.mp4", &film).map(|_| ()).map_err(|e| e.to_string())).unwrap();
        for (name, body) in &folder {
            d.save_file(name, body).unwrap();
        }
        // closed as soon as something is on its way up
        let began = std::time::Instant::now();
        while !box_dir.join("pieces").exists() && began.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        d.lock(Why::WindowClosed);
        let openable = |b: &mut Client| {
            b.sync().unwrap();
            for l in b.list() {
                assert!(b.get(&l.name).is_ok(), "{} listed and does not open: {:?}", l.name, b.get(&l.name).err());
            }
        };
        openable(&mut b);
        // the closed app's uploader has stopped before the next one starts
        while d.uploading() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        drop(d);
        let _d = sending(tmp.path());
        let began = std::time::Instant::now();
        loop {
            openable(&mut b);
            if b.get("film.mp4").is_ok_and(|g| g == film) && folder.iter().all(|(n, body)| b.get(n).is_ok_and(|g| &g == body)) {
                break;
            }
            assert!(began.elapsed() < std::time::Duration::from_secs(60), "never all there: {} files", b.list().len());
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}
