//! The one way an app saves (docs/design/layers.md): on this device's disk
//! when the call returns, unlocked, locked or with a sync under way; sent to
//! the account's storage by the device; listed as waiting until the boxes
//! have it. Whatever holds the only copy of a person's data is here or in
//! storage, never in an app.
//!
//! One file a name, sealed to the account's inbox key as saves made while
//! locked are (storage's inbox.rs), so it needs no secret to write and a lock
//! never makes it unreadable. Each text knows the version it was typed on:
//! one typed beside another device's is kept beside it (`Client::put_saved`).
//!
//! No call waits for a sync, a box or another app: `save` waits for the
//! disk, `later` for nothing. What many devices change in one file (a list,
//! marks, settings) goes by `update`.
//!
//! An app asks `Device::saves` for its own and passes on the stamp it was
//! last given:
//!
//! ```
//! use commonty_app_device::saves::{NotSaved, Saves, Stamp};
//!
//! /// The stamp to type on from, or what to tell the person: the window
//! /// keeps the text and tries again
//! fn typed(mine: &Saves, id: &str, text: &str, on: Option<Stamp>) -> Result<Stamp, String> {
//!     match mine.save(&format!("mail/drafts/{id}"), text.as_bytes(), on) {
//!         Ok(stamp) => Ok(stamp),
//!         // another window saved this name since: read it, or save this
//!         // text under a name of its own. Never save again with its stamp
//!         Err(NotSaved::Changed) => Err("it was changed in another window".into()),
//!         Err(why) => Err(format!("not saved: {why}")),
//!     }
//! }
//! ```
use crate::device::Device;
use commonty_storage::boxes::{atomic_write, Faults};
use commonty_storage::client::{Client, Saved};
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::{seal_to, Ring};
use commonty_storage::kept;
use commonty_storage::{inbox, Error, VersionId};
use commonty_storage::merged::{self, Change, Join, Mergeable, Rules};
use std::any::Any;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub const FOLDER: &str = "saves";
/// What an app keeps on this device alone (`Saves::keep_here`): never sent
pub(crate) const HERE: &str = "here";
const MAGIC: &[u8; 8] = b"CTYSAVE1";
// in the listed name of a version beside the one that has the path
const COPY: &str = " (conflict from ";
/// One save at most: it is held in memory whole
pub const MOST_BYTES: usize = 32 << 20;
/// What one app may have waiting at once: refused past it, nothing dropped
pub const MOST_WAITING_BYTES: u64 = 256 << 20;
pub const MOST_WAITING_NAMES: usize = 100_000;
/// Sent when nothing newer came for this long, and at the latest this long
/// after the first text not sent yet: a draft leaves few versions
const PAUSE_MS: u64 = 3_000;
const MOST_MS: u64 = 60_000;
/// The same for what grows until it is sent (`Saves::grow`): each is a new
/// file, and the other devices wait for it
const GROWS_PAUSE_MS: u64 = 2_000;
const GROWS_MOST_MS: u64 = 10_000;
/// How long the client is held for one round of giving storage what is due
const ROUND: Duration = Duration::from_millis(100);
/// A name whose text the boxes have is remembered this long, for a window
/// that still has its stamp
const REMEMBERED_MS: u64 = 24 * 3600 * 1000;

/// Which text this is: what `save` and `remove` are told they build on. Goes
/// to the window and back as text:
///
/// ```
/// use commonty_app_device::saves::Stamp;
/// let stamp: Stamp = "18f.2.7".parse().unwrap();
/// assert_eq!(stamp.to_string(), "18f.2.7");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    // when it was saved here (ms), 0 for one read from storage
    at: u64,
    // the stored version it is, or was typed on
    base: Option<VersionId>,
}

impl Stamp {
    /// Of a version in storage, for an app that lists its files there itself
    pub fn stored(v: VersionId) -> Stamp {
        Stamp { at: 0, base: Some(v) }
    }

    /// Whether it is of a text that this device's storage does not have yet
    pub fn waits(&self) -> bool {
        self.at != 0
    }

    /// The version it is, for a text in storage; for one that waits here, the
    /// version it was typed on
    pub fn version(&self) -> Option<VersionId> {
        self.base
    }
}

impl std::fmt::Display for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.base {
            Some(b) => write!(f, "{:x}.{:x}.{:x}", self.at, b.device, b.seq),
            None => write!(f, "{:x}", self.at),
        }
    }
}

impl std::str::FromStr for Stamp {
    type Err = String;
    fn from_str(s: &str) -> Result<Stamp, String> {
        let parts: Option<Vec<u64>> = s.split('.').map(|p| u64::from_str_radix(p, 16).ok()).collect();
        match parts.as_deref() {
            Some([at]) => Ok(Stamp { at: *at, base: None }),
            Some([at, device, seq]) => Ok(Stamp { at: *at, base: Some(VersionId { device: *device, seq: *seq }) }),
            _ => Err("not a save's stamp".into()),
        }
    }
}

/// Why nothing was saved, to be shown to the person
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotSaved {
    DiskFull,
    /// more than `MOST_BYTES`
    TooLarge,
    /// the app has too much waiting for the boxes already
    TooMuchWaiting,
    /// no account's key is on this device yet
    NeverUnlocked,
    /// a newer text of this name was saved here since: read it first
    Changed,
    /// it was sent already, and grows no more: go on under a new name
    Sent,
    /// not a name of the app's, or the disk's own error
    Refused(String),
}

impl std::fmt::Display for NotSaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NotSaved::DiskFull => "this device's disk is full",
            NotSaved::TooLarge => "too large to save",
            NotSaved::TooMuchWaiting => "too much is waiting for your boxes",
            NotSaved::NeverUnlocked => "unlock this device once first",
            NotSaved::Changed => "it was changed in another window",
            NotSaved::Sent => "it was sent already",
            NotSaved::Refused(why) => why,
        })
    }
}

/// What the boxes do not have yet
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub app: String,
    /// None while locked
    pub name: Option<String>,
    /// when it was saved, in seconds
    pub at: u64,
    pub bytes: u64,
}

/// Another text of the same name, typed beside the one read: on another
/// device, neither having seen the other's. Both stay until one is removed
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    /// `remove` with it lets this one go; `save` on it types on
    pub stamp: Stamp,
    pub at: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub bytes: Vec<u8>,
    pub stamp: Stamp,
    pub others: Vec<Other>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    // a text storage does not have
    Text,
    // let go, storage not told
    Removed,
    // in this device's storage, on its way to the boxes; what is here goes
    // once they have it
    Sent,
    // on the boxes: which version the last save became
    Done,
}

// Which rules a text goes by
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    // the person's own: typed on, or changed by their hand in a record
    // (`Saves::change_on`), it outlives a removal on another device
    Typed,
    // never changed once sent (`Saves::grow`)
    Grows,
    // one every device changes (`Saves::update`): a change an app makes by
    // itself to one that was removed meanwhile brings nothing back
    Record,
}

// A name's file: the head in the clear, so a locked device can go on saving
// and says what waits, then the sealed name, base and text
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    kind: Kind,
    how: How,
    app: String,
    at: u64,
    // the first save storage has nothing of. 0 in one that is `Sent`: its
    // text is still here, for a device set up again before the boxes have it
    since: u64,
    size: u64,
    base: Option<VersionId>,
    // the last save given to storage, and the version it became
    given: Option<(u64, VersionId)>,
    // versions to delete. In one that is `Sent`, those its text took the
    // place of, for `wait_again` alone (`standing`)
    gone: Vec<VersionId>,
    gen: u64,
    sealed: Vec<u8>,
}

fn put_version(w: &mut Writer, v: Option<VersionId>) {
    w.bool(v.is_some());
    if let Some(v) = v {
        w.u64(v.device);
        w.u64(v.seq);
    }
}

fn get_version(r: &mut Reader) -> Result<Option<VersionId>, Error> {
    Ok(if r.bool()? { Some(VersionId { device: r.u64()?, seq: r.u64()? }) } else { None })
}

const GROWS: u8 = 0x10;
const RECORD: u8 = 0x20;

impl Kept {
    // nothing saved here yet
    fn none(app: &str) -> Kept {
        Kept { kind: Kind::Done, how: How::Typed, app: app.into(), at: 0, since: 0, size: 0, base: None, given: None, gone: vec![], gen: 0, sealed: vec![] }
    }

    // as it counts while its folder is in use: storage was told of all that
    // one it took in let go
    fn standing(mut self) -> Kept {
        if self.kind == Kind::Sent {
            self.gone.clear();
        }
        self
    }

    // without the text
    fn head(&self) -> Kept {
        Kept { sealed: vec![], app: self.app.clone(), gone: self.gone.clone(), ..*self }
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.u8(match self.kind {
            Kind::Text => 0,
            Kind::Removed => 1,
            Kind::Sent => 2,
            Kind::Done => 3,
        } | match self.how {
            How::Typed => 0,
            How::Grows => GROWS,
            How::Record => RECORD,
        });
        w.str(&self.app);
        w.u64(self.at);
        w.u64(self.since);
        w.u64(self.size);
        put_version(&mut w, self.base);
        w.u64(self.given.map_or(0, |g| g.0));
        put_version(&mut w, self.given.map(|g| g.1));
        w.u32(self.gone.len() as u32);
        for v in &self.gone {
            put_version(&mut w, Some(*v));
        }
        w.u64(self.gen);
        w.raw(&self.sealed);
        w.buf
    }

    // a format or a kind a newer version writes: not damage
    fn newer(b: &[u8]) -> bool {
        let known = |k: u8| k & !(GROWS | RECORD) <= 3 && k & (GROWS | RECORD) != GROWS | RECORD;
        b.len() > 8 && b.starts_with(&MAGIC[..7]) && (b[7] > MAGIC[7] || (b[7] == MAGIC[7] && !known(b[8])))
    }

    fn decode(b: &[u8]) -> Result<Kept, Error> {
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(Error::Corrupt("save"));
        }
        let kind = r.u8()?;
        let how = match kind & (GROWS | RECORD) {
            0 => How::Typed,
            GROWS => How::Grows,
            RECORD => How::Record,
            _ => return Err(Error::Corrupt("save")),
        };
        let kind = match kind & !(GROWS | RECORD) {
            0 => Kind::Text,
            1 => Kind::Removed,
            2 => Kind::Sent,
            3 => Kind::Done,
            _ => return Err(Error::Corrupt("save")),
        };
        let (app, at, since, size) = (r.string()?, r.u64()?, r.u64()?, r.u64()?);
        let base = get_version(&mut r)?;
        let given_at = r.u64()?;
        let given = get_version(&mut r)?.map(|v| (given_at, v));
        let mut gone = Vec::new();
        for _ in 0..r.u32()? {
            gone.extend(get_version(&mut r)?);
        }
        let gen = r.u64()?;
        Ok(Kept { kind, how, app, at, since, size, base, given, gone, gen, sealed: r.rest().to_vec() })
    }

    // whether it is a change to a record that storage has no more
    fn removed_since(&self, c: &Client, name: &str) -> bool {
        self.how == How::Record && self.base.is_some() && c.heads_of(name).is_empty()
    }

    // Let go while its file did not say that storage had it: cut off between
    // the two, storage has it and nobody here knows
    fn unsure(&self) -> bool {
        self.kind == Kind::Removed && self.since != 0 && self.given.is_none_or(|g| g.0 < self.at)
    }

    // whether a change may go into storage past this file: nothing of the name
    // waits, nor a removal that still looks for the version it let go and
    // would take a new one for it
    fn passes(&self) -> bool {
        self.kind != Kind::Text && self.gone.is_empty() && !self.unsure()
    }

    // the name and the text; what the head says of them must be so
    fn open(&self, ring: &Ring) -> Result<(String, Vec<u8>), Error> {
        let plain = ring.gen(self.gen)?.inbox_open(&self.sealed)?;
        let mut r = Reader::new(&plain);
        let (name, at) = (r.string()?, r.u64()?);
        let base = get_version(&mut r)?;
        let text = r.bytes()?.to_vec();
        if !r.done() || !under(&self.app, &name) || (self.kind == Kind::Text && (at, base) != (self.at, self.base)) {
            return Err(Error::Corrupt("save"));
        }
        Ok((name, text))
    }
}

// a name of the app's own: in its folder, `<app>/` or `.commonty/<app>/`, which no
// version shows in Files, or one file beside that, `.commonty/<app>-…`
fn under(app: &str, name: &str) -> bool {
    let (hidden, rest) = name.strip_prefix(commonty_app_core::apps::FOLDER).map_or((false, name), |r| (true, r));
    rest.strip_prefix(app).is_some_and(|r| r.starts_with('/') || (hidden && r.starts_with('-'))) && commonty_storage::client::safe_name(name.as_bytes())
}

fn file_of(name: &str) -> String {
    format!("{FOLDER}/{}", hex::encode(&blake3::hash(name.as_bytes()).as_bytes()[..16]))
}

// a save's own name (`file_of`), no leftover of a write
fn names_a_save(file: &std::ffi::OsStr) -> bool {
    file.len() == 32 && file.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit())
}

fn here_of(name: &str) -> String {
    file_of(name).replacen(FOLDER, HERE, 1)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a save ended, told once: `Ok` when it is on the disk
pub type Outcome = Receiver<Result<(), NotSaved>>;

// Who hears how a save ended
type Asked = Vec<Sender<Result<(), NotSaved>>>;

// A text on its way to the disk
struct Next {
    app: String,
    name: String,
    bytes: Vec<u8>,
    // the text on the disk it is typed on
    on: Option<Stamp>,
    at: u64,
    grows: bool,
    // who asked, also for the texts it took the place of
    tell: Asked,
}

// A name something is under way for
#[derive(Default)]
struct Turn {
    // its file is being changed
    busy: bool,
    // the text being written
    writing: Option<u64>,
    // the newest text asked for: it takes the place of one still waiting
    next: Option<Next>,
    // a text that was not written, and what it was typed on: one typed on it
    // goes on from there
    failed: Option<(u64, Option<Stamp>)>,
}

#[derive(Default)]
struct State {
    // by file
    turns: HashMap<String, Turn>,
    // each file the boxes do not have, without its text
    held: Held,
    // files found whole, by when they were written and their size: not read
    // again to look for damage (`set_aside_damaged`)
    whole: HashMap<String, (std::time::SystemTime, u64)>,
    // whether the thread that writes behind `later` runs
    writer: bool,
    // the newest stamp given out: a name let go may leave nothing on the disk
    // to say its own, and the clock can be set back
    last: u64,
}

impl State {
    // when a text is saved: now, and never what another text had
    fn stamp(&mut self, least: u64) -> u64 {
        self.last = now_ms().max(least).max(self.last + 1);
        self.last
    }
}

// What the boxes do not have, by app: an app's save, and whether something of
// it waits, look at no other's and count nothing anew
#[derive(Default)]
struct Held {
    apps: HashMap<String, Of>,
    // the files still to be read: None before the folder was listed
    unread: Option<BTreeSet<String>>,
    // those storage may have more of than they say: they waited when the app
    // started, which may have ended as storage took them in, or could not be
    // marked since
    cut: BTreeSet<String>,
    // those that are damaged, or a newer version's: what is in them is not known
    odd: BTreeSet<String>,
}

#[derive(Default)]
struct Of {
    // by file, without the text
    files: HashMap<Arc<str>, Arc<Kept>>,
    bytes: u64,
    // those storage does not have
    here: usize,
}

impl Of {
    fn count(&mut self, k: &Kept) {
        self.bytes += k.size;
        self.here += usize::from(k.kind != Kind::Sent);
    }

    fn uncount(&mut self, k: &Kept) {
        self.bytes -= k.size;
        self.here -= usize::from(k.kind != Kind::Sent);
    }
}

impl Held {
    fn insert(&mut self, file: &str, k: &Kept) {
        if k.kind == Kind::Sent {
            self.cut.remove(file);
        }
        self.odd.remove(file);
        let of = self.apps.entry(k.app.clone()).or_default();
        if let Some(was) = of.files.insert(file.into(), Arc::new(k.head().standing())) {
            of.uncount(&was);
        }
        of.count(k);
    }

    fn remove(&mut self, file: &str) {
        self.cut.remove(file);
        self.odd.remove(file);
        for of in self.apps.values_mut() {
            if let Some(was) = of.files.remove(file) {
                of.uncount(&was);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.apps.values().all(|of| of.files.is_empty())
    }
}

/// The saves of one storage folder: one for the process, whoever asks
pub struct Folder {
    dir: PathBuf,
    state: Mutex<State>,
    // a name is no longer busy, or a text waits
    moved: Condvar,
    // what one app may have waiting
    most: (u64, usize),
    // how long the client is kept for one round (`give_round`)
    round: Duration,
    /// where the tests end the app
    pub(crate) faults: OnceLock<Arc<Faults>>,
}

/// The saves under `dir`, a device's storage folder
pub fn folder(dir: &Path) -> Arc<Folder> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Folder>>>> = OnceLock::new();
    let mut all = guard(ALL.get_or_init(Default::default));
    all.entry(dir.to_path_buf()).or_insert_with(|| Arc::new(Folder::new(dir))).clone()
}

/// When a file kept here was written; none for one that is not one of ours or
/// is damaged
pub(crate) fn kept_at(path: &Path) -> std::io::Result<Option<u64>> {
    Ok(kept::read(path)?.and_then(|b| Kept::decode(&b).ok()).map(|k| k.at))
}

/// The saves in `old`, a storage folder this one replaced (again.rs), go into
/// storage, each on the version it was typed on; a file is let go once its
/// text reads there. One that cannot be read stays. The first error, after
/// trying all
pub(crate) fn give_left(old: &Path, live: &Folder, c: &mut Client) -> Result<(), String> {
    let text = |e: Error| e.to_string();
    // where a save is written before it has its name (`wait_again`)
    let _ = std::fs::remove_dir(old.join(FOLDER).join("tmp"));
    let rd = match std::fs::read_dir(old.join(FOLDER)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other.map_err(|e| e.to_string())?,
    };
    let mut done = Ok(());
    for e in rd {
        let mut one = || -> Result<(), String> {
            let path = e.as_ref().map_err(|e| e.to_string())?.path();
            let Some(b) = kept::read(&path).map_err(|e| e.to_string())? else { return Ok(()) };
            crate::again::writes(&path).map_err(|e| e.to_string())?;
            let k = Kept::decode(&b).map_err(text)?;
            // one the storage before this had taken in has its text too
            let text_here = k.kind == Kind::Text || k.kind == Kind::Sent && k.since == 0;
            if text_here || k.kind == Kind::Removed {
                let (name, bytes) = k.open(c.ring()).map_err(text)?;
                let _held = live.free(&name).ok_or("one typed since goes first")?;
                let put = |c: &mut Client| text_here.then(|| c.put_on(&name, &bytes, k.base)).transpose().map_err(text);
                // another device's with the same bytes is the text's too, and
                // stays, though it was let go
                let version = put(c)?;
                for v in k.gone.iter().filter(|v| Some(**v) != version) {
                    c.delete_version(&name, *v).map_err(text)?;
                }
                // the same one, unless what was let go was made from it
                let version = version.map(|_| put(c)).transpose()?.flatten();
                c.save().map_err(text)?;
                if let Some(v) = version {
                    let there = c.versions_of(&name).into_iter().find(|x| x.id == v).ok_or("not in storage")?;
                    if c.read_version(&there).map_err(text)? != bytes {
                        return Err("it reads otherwise in storage".into());
                    }
                }
            }
            crate::again::step();
            std::fs::remove_file(&path).map_err(|e| e.to_string())
        };
        done = done.and(one().map_err(|e| format!("a save from before this device was set up again waits: {e}")));
    }
    done
}

/// The saves in `old`, a storage folder being replaced, that its storage took
/// in and whose text is still there wait again: the storage that takes its
/// place may not have them. A record's change is the person's own text from
/// here on: storage without the version it was made from says it was removed
/// (`removed_since`), and this storage may never have had that one
pub(crate) fn wait_again(old: &Path) -> std::io::Result<()> {
    let rd = match std::fs::read_dir(old.join(FOLDER)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for e in rd {
        let path = e?.path();
        // one that cannot be read is carried as it is
        let Some(k) = kept::read(&path)?.and_then(|b| Kept::decode(&b).ok()) else { continue };
        let taken_in = k.kind == Kind::Sent && k.since == 0;
        if taken_in || k.kind == Kind::Text && k.how == How::Record {
            crate::again::writes(&path)?;
            let (since, given) = if taken_in { (k.at, None) } else { (k.since, k.given) };
            let how = if k.how == How::Record { How::Typed } else { k.how };
            kept::write(&path, &Kept { kind: Kind::Text, how, since, given, ..k }.encode())?;
        }
    }
    Ok(())
}

impl Folder {
    /// The versions storage made of saves whose text is still here
    pub(crate) fn carried(&self) -> std::collections::BTreeSet<VersionId> {
        let here = |k: &&Kept| k.kind == Kind::Text || k.kind == Kind::Sent && k.since == 0;
        self.heads(None).iter().map(|(_, k)| &**k).filter(here).filter_map(|k| k.given).map(|g| g.1).collect()
    }
}

// A name's file held for a change; free again when dropped, and whoever asked
// for the text told in that same step: `settle` is not back before they are
// told, and what they do next finds the file free
struct Busy<'a>(&'a Folder, String, Option<(Asked, Result<(), NotSaved>)>);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut s = guard(&self.0.state);
        if let Some(t) = s.turns.get_mut(&self.1) {
            (t.busy, t.writing) = (false, None);
            if t.next.is_none() && t.failed.is_none() {
                s.turns.remove(&self.1);
            }
        }
        if let Some((tell, out)) = self.2.take() {
            // whoever asked may not listen
            tell.iter().for_each(|t| drop(t.send(out.clone())));
        }
        self.0.moved.notify_all();
    }
}

// A write into storage, and whether it was taken
type Put<'a> = dyn Fn(&mut Client) -> bool + 'a;

// A copy of storage, every text of a name in it and here, newest first, and
// the bytes of the one waiting here
type Looked<C> = (C, Vec<Other>, Option<Vec<u8>>);

// A copy of storage, the path of a whole file's listed name, which text that
// name reads, and its bytes if it is the one waiting here
type Whole<C> = (C, String, Option<Stamp>, Option<Vec<u8>>);

// What a look at one save found (`Folder::look_at`)
enum Found {
    Whole,
    Damaged,
    Newer,
}

// Texts in this device's storage, not yet marked so (`Folder::given`)
struct Given<'a>(Vec<(Busy<'a>, String, Kept)>);

impl Folder {
    fn new(dir: &Path) -> Folder {
        Folder { dir: dir.into(), state: Default::default(), moved: Condvar::new(), most: (MOST_WAITING_BYTES, MOST_WAITING_NAMES), round: ROUND, faults: OnceLock::new() }
    }

    fn kept(&self, file: &str) -> Result<Option<Kept>, Error> {
        kept::read(&self.dir.join(file))?.map(|b| Kept::decode(&b).map(Kept::standing)).transpose()
    }

    // What the boxes do not have: the folder looked through once, and what
    // could not be read then looked for again each time. A damaged file is
    // said and left; one long done with goes
    fn held<'a>(&self, s: &'a mut State) -> &'a mut Held {
        let (held, turns) = (&mut s.held, &s.turns);
        if held.unread.as_ref().is_some_and(BTreeSet::is_empty) {
            return held;
        }
        let first = held.unread.is_none();
        let files = match held.unread.take() {
            Some(files) => files,
            None => match self.files() {
                Ok(files) => files,
                Err(e) => {
                    eprintln!("the saves waiting cannot be listed: {e}");
                    return held;
                }
            },
        };
        let mut unread = BTreeSet::new();
        for file in files {
            let path = self.dir.join(&file);
            // an error that passes is waited out once, not for each of many
            let read = match first && unread.is_empty() {
                true => kept::read(&path),
                false => match std::fs::read(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    read => read.map(Some),
                },
            };
            match read.map(|b| b.map(|b| Kept::decode(&b)).transpose()) {
                Ok(Ok(Some(k))) if k.kind != Kind::Done => {
                    held.insert(&file, &k);
                    if k.kind != Kind::Sent {
                        held.cut.insert(file);
                    }
                }
                Ok(Ok(Some(k))) if k.at.saturating_add(REMEMBERED_MS) < now_ms() => {
                    // a name being saved is left alone
                    if turns.get(&file).is_none_or(|t| !t.busy) {
                        let _ = std::fs::remove_file(path);
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(why)) => {
                    eprintln!("a save that cannot be read, left where it is ({file}): {why}");
                    held.odd.insert(file);
                }
                Err(why) => {
                    if first {
                        eprintln!("a save that cannot be read now ({file}): {why}");
                    }
                    unread.insert(file);
                }
            }
        }
        held.unread = Some(unread);
        held
    }

    // every save's file; one set aside as damaged is kept, and no save any more,
    // nor is the folder that was written through
    fn files(&self) -> std::io::Result<BTreeSet<String>> {
        let names = match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(rd) => rd.map(|e| e.map(|e| e.file_name())).collect::<std::io::Result<Vec<_>>>()?,
            // none yet
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
            Err(e) => return Err(e),
        };
        Ok(names.iter().filter(|f| names_a_save(f)).filter_map(|f| f.to_str()).map(|f| format!("{FOLDER}/{f}")).collect())
    }

    /// The save of `name`, or with None every save here, that does not open
    /// (damaged, not merely unreadable now) is set aside beside itself, never
    /// deleted, so that its name can be saved again; one a newer version wrote
    /// stays. How many were, and why one could not be looked at. The text is
    /// opened of `app`'s alone, and with a ring: of the others, and while
    /// locked, the part in the clear is checked. What was found whole is not
    /// read again until it is written again
    pub fn set_aside_damaged(&self, ring: Option<&Ring>, app: &str, name: Option<&str>) -> (usize, Option<String>) {
        let (mut moved, mut why, mut newer) = (0, None, false);
        let not_now = |e: std::io::Error| format!("something saved on this device cannot be read now: {e}");
        let files: Vec<std::io::Result<String>> = match name {
            Some(name) => vec![Ok(file_of(name))],
            None => match std::fs::read_dir(self.dir.join(FOLDER)) {
                Ok(rd) => rd.map(|e| e.map(|e| format!("{FOLDER}/{}", e.file_name().to_string_lossy()))).collect(),
                Err(e) => return (0, (e.kind() != std::io::ErrorKind::NotFound).then(|| not_now(e))),
            },
        };
        // a save's own name (`file_of`), no leftover of a write
        let own = |f: &str| f.strip_prefix(FOLDER).and_then(|f| f.strip_prefix('/')).is_some_and(|f| f.len() == 32 && f.bytes().all(|b| b.is_ascii_hexdigit()));
        for file in files {
            match file.and_then(|f| if own(&f) { self.look_at(&f, ring, app, name.is_some()) } else { Ok(Found::Whole) }) {
                Ok(Found::Whole) => {}
                Ok(Found::Damaged) => moved += 1,
                Ok(Found::Newer) => newer = true,
                Err(e) => why = Some(not_now(e)),
            }
        }
        if newer {
            why = Some("Something on this device was saved by a newer version of Commonty. Update to open it.".into());
        }
        (moved, why)
    }

    // one save looked at, `app`'s for certain if it was `named`, and set aside
    // if it is damaged
    fn look_at(&self, file: &str, ring: Option<&Ring>, app: &str, named: bool) -> std::io::Result<Found> {
        // one being written is whole
        let Some(_busy) = self.busy_now(file) else { return Ok(Found::Whole) };
        let path = self.dir.join(file);
        let as_is = match std::fs::metadata(&path) {
            Ok(m) => m.modified().ok().map(|at| (at, m.len())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Whole),
            Err(e) => return Err(e),
        };
        if as_is.is_some() && guard(&self.state).whole.get(file).copied() == as_is {
            return Ok(Found::Whole);
        }
        let Some(bytes) = kept::read(&path)? else { return Ok(Found::Whole) };
        // left as it is, for the version that wrote it
        if Kept::newer(&bytes) {
            return Ok(Found::Newer);
        }
        let mut opened = true;
        let damaged = match Kept::decode(&bytes) {
            Err(_) => true,
            Ok(k) if k.kind == Kind::Done => false,
            // what the clear part says can not be so: the name is `app`'s, and
            // no key had that number
            Ok(k) if named && k.app != app => true,
            Ok(k) if ring.is_none_or(|r| r.gen(k.gen).is_err()) && inbox::newest_gen(&self.dir).is_ok_and(|g| k.gen > g) => true,
            Ok(k) => match ring.filter(|_| k.app == app) {
                Some(r) if r.gen(k.gen).is_ok() => k.open(r).is_err(),
                Some(_) => false,
                None => {
                    opened = false;
                    false
                }
            },
        };
        if damaged {
            kept::set_aside(&path, &bytes)?;
            std::fs::remove_file(&path)?;
            self.held(&mut guard(&self.state)).remove(file);
            return Ok(Found::Damaged);
        }
        if let Some(as_is) = as_is.filter(|_| opened) {
            guard(&self.state).whole.insert(file.into(), as_is);
        }
        Ok(Found::Whole)
    }

    /// The folder was filled from outside: looked through again
    pub fn look_again(&self) {
        guard(&self.state).held = Held::default();
    }

    // each file the boxes do not have, of one app or of all, oldest first
    fn heads(&self, app: Option<&str>) -> Vec<(Arc<str>, Arc<Kept>)> {
        let mut out: Vec<_> = match app {
            Some(app) => self.held(&mut guard(&self.state)).apps.get(app).into_iter().flat_map(|of| of.files.clone()).collect(),
            None => self.held(&mut guard(&self.state)).apps.values().flat_map(|of| of.files.clone()).collect(),
        };
        out.sort_by_key(|(_, k)| k.at);
        out
    }

    // the name a file is of; None when it cannot be read now, or was let go
    fn name_in(&self, ring: &Ring, file: &str) -> Option<String> {
        match self.kept(file).and_then(|k| k.map(|k| k.open(ring)).transpose()) {
            Ok(t) => t.map(|t| t.0),
            Err(why) => {
                eprintln!("a save waits, not readable now ({file}): {why}");
                None
            }
        }
    }

    // What storage can have of it that its file does not say, after a cut: this
    // device's own versions made of the same one since the first save storage
    // was not known to have. This text's own too. With no cut there is none,
    // and a version like it is another's
    fn unsaid(&self, c: &Client, name: &str, k: &Kept) -> Vec<VersionId> {
        if !k.unsure() && (k.kind, k.how) != (Kind::Text, How::Typed) || !self.held(&mut guard(&self.state)).cut.contains(&file_of(name)) {
            return vec![];
        }
        let on: Vec<_> = k.gone.iter().map(|v| Some(*v)).chain([k.base]).collect();
        c.saved_as(name, &on, Saved { at: k.since / 1000, after: k.given.map(|g| g.1) })
    }

    // They are let go too: with what was let go, or for the text typed over them
    fn let_go(&self, c: &Client, name: &str, k: &mut Kept) {
        k.gone.extend(self.unsaid(c, name, k));
        k.gone.sort();
        k.gone.dedup();
    }

    // the name's file held for a change in storage itself, if nothing that
    // waits of it can undo that later, and no one else has it
    fn free(&self, name: &str) -> Option<Busy<'_>> {
        let file = file_of(name);
        let busy = self.busy_now(&file)?;
        self.kept(&file).is_ok_and(|k| k.as_ref().is_none_or(Kept::passes)).then_some(busy)
    }

    // the name's file, once no one else changes it
    fn busy(&self, file: &str) -> Busy<'_> {
        let mut s = guard(&self.state);
        while s.turns.get(file).is_some_and(|t| t.busy) {
            s = self.moved.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        s.turns.entry(file.into()).or_default().busy = true;
        Busy(self, file.into(), None)
    }

    // the same, None while someone else changes it
    fn busy_now(&self, file: &str) -> Option<Busy<'_>> {
        let mut s = guard(&self.state);
        let t = s.turns.entry(file.into()).or_default();
        (!std::mem::replace(&mut t.busy, true)).then(|| Busy(self, file.into(), None))
    }

    fn write(&self, file: &str, k: &Kept) -> Result<(), NotSaved> {
        atomic_write(&self.dir, file, &k.encode(), self.faults.get().map(|f| &**f)).map_err(|e| match e.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => NotSaved::DiskFull,
            _ => NotSaved::Refused(e.to_string()),
        })?;
        let mut s = guard(&self.state);
        match k.kind {
            Kind::Done => self.held(&mut s).remove(file),
            _ => self.held(&mut s).insert(file, k),
        };
        Ok(())
    }

    fn unlink(&self, file: &str) -> Result<(), String> {
        self.faults.get().map_or(Ok(()), |f| f.step()).map_err(|e| e.to_string())?;
        std::fs::remove_file(self.dir.join(file)).map_err(|e| e.to_string())?;
        let mut s = guard(&self.state);
        s.whole.remove(file);
        self.held(&mut s).remove(file);
        Ok(())
    }

    fn seal(&self, name: &str, at: u64, base: Option<VersionId>, bytes: &[u8]) -> Result<(u64, Vec<u8>), NotSaved> {
        if !self.dir.join(inbox::INBOX_KEY).exists() {
            return Err(NotSaved::NeverUnlocked);
        }
        let why = |e: Error| NotSaved::Refused(e.to_string());
        let (gen, public) = inbox::locked_key(&self.dir).map_err(why)?;
        let mut w = Writer::default();
        w.str(name);
        w.u64(at);
        put_version(&mut w, base);
        w.bytes(bytes);
        Ok((gen, seal_to(&public, &w.buf).map_err(why)?))
    }

    /// `bytes` as the newest text of `name`, typed on `on` (None: a new one).
    /// On the disk when it returns, as soon as the disk has it.
    ///
    /// Needs no key, so it works while locked:
    ///
    /// ```
    /// use commonty_app_device::saves::{folder, NotSaved};
    /// use commonty_storage::client::Client;
    ///
    /// let tmp = tempfile::tempdir().unwrap();
    /// let (client, _) = Client::init(tmp.path(), "laptop").unwrap();
    /// drop(client); // locked: the keys are gone
    ///
    /// let saves = folder(tmp.path());
    /// let first = saves.save("mail", "mail/drafts/1", b"Dear", None).unwrap();
    /// saves.save("mail", "mail/drafts/1", b"Dear Ann", Some(first)).unwrap();
    ///
    /// // a window that still has the first text is told, and overwrites nothing
    /// assert_eq!(saves.save("mail", "mail/drafts/1", b"Dear Bob", Some(first)), Err(NotSaved::Changed));
    ///
    /// // what waits is known while locked, its name only once unlocked
    /// let waiting = saves.waiting(None);
    /// assert_eq!((waiting.len(), waiting[0].app.as_str(), waiting[0].name.as_deref()), (1, "mail", None));
    /// ```
    pub fn save(&self, app: &str, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        let (stamp, told) = self.ask(app, name, bytes.to_vec(), on, false)?;
        self.write_next(&file_of(name));
        told.recv().unwrap_or_else(|_| Err(NotSaved::Refused("not written".into())))?;
        Ok(stamp)
    }

    /// `save` that returns before the disk is asked, for typing: the text's
    /// stamp, to type on at once, and how it ended, told when it is on the
    /// disk. One text is written at a time: those typed meanwhile are written
    /// as one, the newest, and each is told when that is on the disk. "Saved"
    /// is shown only then.
    ///
    /// ```
    /// use commonty_app_device::saves::folder;
    /// use commonty_storage::client::Client;
    ///
    /// let tmp = tempfile::tempdir().unwrap();
    /// let (client, _) = Client::init(tmp.path(), "laptop").unwrap();
    /// let saves = folder(tmp.path());
    /// let (first, _) = saves.later("mail", "mail/drafts/1", b"D".to_vec(), None).unwrap();
    /// let (_, told) = saves.later("mail", "mail/drafts/1", b"De".to_vec(), Some(first)).unwrap();
    /// told.recv().unwrap().unwrap(); // on the disk now
    /// assert_eq!(saves.read(&client, "mail", "mail/drafts/1").unwrap().unwrap().bytes, b"De");
    /// ```
    pub fn later(self: &Arc<Self>, app: &str, name: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.behind(self.ask(app, name, bytes, on, false)?)
    }

    /// `later` for a name that never changes once it is sent, as another
    /// device reads it once: refused with `Sent` from then on, the text
    /// still the app's to save under its next name
    pub fn grow(self: &Arc<Self>, app: &str, name: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.behind(self.ask(app, name, bytes, on, true)?)
    }

    // the thread that writes what waits, started if none runs
    fn behind(self: &Arc<Self>, asked: (Stamp, Outcome)) -> Result<(Stamp, Outcome), NotSaved> {
        if !std::mem::replace(&mut guard(&self.state).writer, true) {
            let f = self.clone();
            if std::thread::Builder::new().name("saves".into()).spawn(move || f.write_behind()).is_err() {
                guard(&self.state).writer = false;
                // no thread to be had: here, then
                self.write_all_next();
            }
        }
        Ok(asked)
    }

    fn write_behind(&self) {
        loop {
            self.write_all_next();
            let mut s = guard(&self.state);
            if !s.turns.values().any(|t| t.next.is_some()) {
                s.writer = false;
                return;
            }
        }
    }

    fn write_all_next(&self) {
        let files: Vec<String> = guard(&self.state).turns.iter().filter(|(_, t)| t.next.is_some()).map(|(f, _)| f.clone()).collect();
        files.iter().for_each(|f| self.write_next(f));
    }

    // A text taken to be written next; its stamp, and who hears how it ended
    fn ask(&self, app: &str, name: &str, bytes: Vec<u8>, on: Option<Stamp>, grows: bool) -> Result<(Stamp, Outcome), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotSaved::TooLarge);
        }
        let file = file_of(name);
        let (tx, rx) = channel();
        let mut s = guard(&self.state);
        let t = s.turns.get(&file);
        // the newest text of this name, waiting or being written: typed on
        // that one, or on another window's
        let newest = t.and_then(|t| t.next.as_ref().map(|n| n.at).or(t.writing));
        if newest.is_some_and(|at| on.is_none_or(|s| s.at != at)) {
            return Err(NotSaved::Changed);
        }
        let at = s.stamp(on.map_or(0, |s| s.at) + 1);
        let t = s.turns.entry(file).or_default();
        let mut next = Next { app: app.into(), name: name.into(), bytes, on, at, grows, tell: vec![tx] };
        if let Some(was) = t.next.take() {
            next.on = was.on;
            next.tell.extend(was.tell);
        }
        t.next = Some(next);
        Ok((Stamp { at, base: on.and_then(|s| s.base) }, rx))
    }

    fn keep_here(&self, app: &str, name: &str, bytes: &[u8]) -> Result<(), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotSaved::TooLarge);
        }
        let at = now_ms();
        let (gen, sealed) = self.seal(name, at, None, bytes)?;
        let k = Kept { kind: Kind::Text, how: How::Typed, app: app.into(), at, since: at, size: bytes.len() as u64, base: None, given: None, gone: vec![], gen, sealed };
        commonty_storage::kept::write(&self.dir.join(here_of(name)), &k.encode()).map_err(|e| NotSaved::Refused(e.to_string()))
    }

    fn read_here(&self, ring: &Ring, app: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(b) = commonty_storage::kept::read(&self.dir.join(here_of(name))).map_err(|e| e.to_string())? else { return Ok(None) };
        let k = Kept::decode(&b).map_err(|e| e.to_string())?;
        match k.open(ring).map_err(|e| e.to_string())? {
            (n, text) if k.app == app && n == name => Ok(Some(text)),
            _ => Err("kept under another's name".into()),
        }
    }

    // the text waiting for this file, if one is, written by whoever comes first
    fn write_next(&self, file: &str) {
        if guard(&self.state).turns.get(file).is_none_or(|t| t.next.is_none()) {
            return;
        }
        let mut busy = self.busy(file);
        let next = {
            let mut s = guard(&self.state);
            let Some(t) = s.turns.get_mut(file) else { return };
            let Some(mut next) = t.next.take() else { return };
            t.writing = Some(next.at);
            // typed on a text that was not written: on what that was typed on
            if let Some((at, was)) = t.failed {
                if next.on.is_some_and(|s| s.at == at) {
                    next.on = was;
                }
            }
            next
        };
        let out = self.put(file, &next);
        if let Some(t) = guard(&self.state).turns.get_mut(file) {
            t.failed = out.is_err().then_some((next.at, next.on));
        }
        busy.2 = Some((next.tell, out));
    }

    /// Every text waiting for the disk is written now. Back once all are on
    /// it, or after `most`; whether they are
    pub fn settle(self: &Arc<Self>, most: Duration) -> bool {
        let (f, (tx, rx)) = (self.clone(), channel());
        std::thread::spawn(move || {
            f.write_all_next();
            let mut s = guard(&f.state);
            while s.turns.values().any(|t| t.next.is_some() || t.writing.is_some()) {
                s = f.moved.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(most).is_ok()
    }

    fn put(&self, file: &str, next: &Next) -> Result<(), NotSaved> {
        let old = self.kept(file).map_err(|e| NotSaved::Refused(e.to_string()))?;
        let on = next.on;
        if next.grows && old.as_ref().map_or(on.is_some(), |k| k.kind != Kind::Text) {
            return Err(NotSaved::Sent);
        }
        let mut base = on.and_then(|s| s.base);
        if let Some(k) = &old {
            let same = on.is_some_and(|s| s.at == k.at);
            // typed here on an older text than the last one saved
            if !same && (k.kind == Kind::Text || (k.kind != Kind::Removed && on.is_some_and(|s| s.at != 0))) {
                return Err(NotSaved::Changed);
            }
            if same {
                // on the version storage made of it by now, or on what it was typed on
                base = k.given.filter(|(at, _)| *at == k.at).map(|g| g.1).or(k.base);
            }
        }
        self.keep(file, &next.app, &next.name, &next.bytes, next.at, base, if next.grows { How::Grows } else { How::Typed }, old)
    }

    // whether `app` may have one more waiting, of `bytes`, beside what it has
    // in other files
    fn room(&self, app: &str, file: &str, bytes: u64) -> Result<(), NotSaved> {
        let mut s = guard(&self.state);
        let (others, names) = self.held(&mut s).apps.get(app).map_or((0, 0), |of| {
            let own = of.files.get(file);
            (of.bytes - own.map_or(0, |k| k.size), of.files.len() - usize::from(own.is_some()))
        });
        if others + bytes > self.most.0 || names + 1 > self.most.1 {
            return Err(NotSaved::TooMuchWaiting);
        }
        Ok(())
    }

    // a text on the disk, in the place of `old`
    #[allow(clippy::too_many_arguments)]
    fn keep(&self, file: &str, app: &str, name: &str, bytes: &[u8], at: u64, base: Option<VersionId>, how: How, old: Option<Kept>) -> Result<(), NotSaved> {
        let size = bytes.len() as u64;
        self.room(app, file, size)?;
        let (gen, sealed) = self.seal(name, at, base, bytes)?;
        let since = old.as_ref().filter(|k| k.kind == Kind::Text || k.unsure()).map_or(at, |k| k.since);
        let (given, gone) = old.map(|k| (k.given.filter(|g| g.0 < at), k.gone)).unwrap_or_default();
        self.write(file, &Kept { kind: Kind::Text, how, app: app.into(), at, since, size, base, given, gone, gen, sealed })
    }

    /// The text `upto` let go: deleted by the person, or sent. A newer one,
    /// from here or another device, stays. Kept until storage is told
    pub fn remove(&self, app: &str, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        let file = file_of(name);
        let _busy = self.busy(&file);
        // one still waiting for the disk is let go here, unless it is newer
        let waited = {
            let mut s = guard(&self.state);
            let next = s.turns.get_mut(&file).map(|t| &mut t.next);
            match next {
                Some(n) if upto.at != 0 && n.as_ref().is_some_and(|n| n.at > upto.at) => return Ok(()),
                Some(n) if upto.at != 0 => n.take(),
                _ => None,
            }
        };
        if let Some(n) = &waited {
            n.tell.iter().for_each(|t| drop(t.send(Ok(()))));
        }
        let old = self.kept(&file).map_err(|e| NotSaved::Refused(e.to_string()))?;
        if old.is_none() {
            // a removal waits for storage too
            self.room(app, &file, 0)?;
        }
        let stored = upto.at == 0;
        let (gen, sealed) = self.seal(name, 0, None, b"")?;
        let mut k = match old {
            Some(k) => k,
            // never on the disk, and typed on nothing storage has
            None if waited.as_ref().is_some_and(|n| n.on.is_none_or(|s| s.base.is_none())) => return Ok(()),
            None if stored || waited.is_some() => Kept { kind: Kind::Removed, how: How::Typed, app: app.into(), at: guard(&self.state).stamp(0), since: 0, size: 0, base: None, given: None, gone: vec![], gen, sealed: sealed.clone() },
            None => return Err(NotSaved::Changed),
        };
        if stored {
            k.gone.extend(upto.base);
        } else if upto.at < k.at {
            // only an older text of this name was meant
            return Ok(());
        } else {
            // the version it became, or the one it was typed on
            let became = k.given.filter(|(at, _)| *at >= k.at).map(|g| g.1);
            k.gone.extend(became.or(k.base).or(waited.and_then(|n| n.on?.base)));
        }
        k.gone.sort();
        k.gone.dedup();
        if k.gone.len() > self.most.1 {
            return Err(NotSaved::TooMuchWaiting);
        }
        if !stored || k.kind != Kind::Text {
            k = Kept { kind: Kind::Removed, size: 0, gen, sealed, ..k };
        }
        self.write(&file, &k)
    }

    /// Whatever text of `name` waits here let go, the newest of the name or
    /// not: for one whose versions storage forgets too (`Client::purge`)
    pub fn remove_waiting(&self, app: &str, name: &str) -> Result<(), NotSaved> {
        self.remove(app, name, Stamp { at: u64::MAX, base: None })
    }

    /// What the boxes do not have, oldest first; the names with a ring only
    pub fn waiting(&self, ring: Option<&Ring>) -> Vec<Waiting> {
        self.waiting_seen(ring).0
    }

    /// The same, and whether every save here could be looked at: not while one
    /// is damaged, a newer version's, or cannot be read now
    pub fn waiting_seen(&self, ring: Option<&Ring>) -> (Vec<Waiting>, bool) {
        let waiting = self
            .heads(None)
            .into_iter()
            .filter(|(_, k)| matches!(k.kind, Kind::Text | Kind::Sent))
            .map(|(file, k)| Waiting { name: ring.and_then(|r| self.name_in(r, &file)), at: k.at / 1000, bytes: k.size, app: k.app.clone() })
            .collect();
        let known: BTreeSet<Arc<str>> = {
            let mut s = guard(&self.state);
            let held = self.held(&mut s);
            if !held.odd.is_empty() || !held.unread.as_ref().is_some_and(BTreeSet::is_empty) {
                return (waiting, false);
            }
            held.apps.values().flat_map(|of| of.files.keys().cloned()).collect()
        };
        // nor one that came since the folder was read, not by this app's hand
        let whole = self.files().is_ok_and(|all| all.iter().filter(|f| !known.contains(f.as_str())).all(|f| self.kept(f).is_ok()));
        (waiting, whole)
    }

    /// The newest text of `name`, and what else there is of it; None when
    /// there is none, or all of it was removed.
    ///
    /// ```
    /// use commonty_app_device::saves::folder;
    /// use commonty_storage::client::Client;
    ///
    /// let tmp = tempfile::tempdir().unwrap();
    /// let (mut client, _) = Client::init(tmp.path(), "laptop").unwrap();
    /// // two devices typed on the same text, neither having seen the other's
    /// let on = client.put_on("mail/drafts/1", b"Dear", None).unwrap();
    /// client.put_on("mail/drafts/1", b"Dear Ann", Some(on)).unwrap();
    /// client.put_on("mail/drafts/1", b"Dear Bob", Some(on)).unwrap();
    ///
    /// let saves = folder(tmp.path());
    /// let text = saves.read(&client, "mail", "mail/drafts/1").unwrap().unwrap();
    /// assert_eq!(text.others.len(), 1);
    /// let other = saves.bytes(&client, "mail", "mail/drafts/1", text.others[0].stamp).unwrap();
    /// let mut both = [text.bytes, other];
    /// both.sort();
    /// assert_eq!(both, [b"Dear Ann".to_vec(), b"Dear Bob".to_vec()]);
    ///
    /// // the person lets the other go: that one alone
    /// saves.remove("mail", "mail/drafts/1", text.others[0].stamp).unwrap();
    /// let left = saves.read(&client, "mail", "mail/drafts/1").unwrap().unwrap();
    /// assert_eq!((left.stamp, left.others.len()), (text.stamp, 0));
    /// ```
    pub fn read(&self, c: &Client, app: &str, name: &str) -> Result<Option<Text>, String> {
        let (_, mut all, here) = self.look(|| Ok(c), app, name)?;
        if all.is_empty() {
            return Ok(None);
        }
        let first = all.remove(0);
        let bytes = here.map_or_else(|| self.bytes(c, app, name, first.stamp), Ok)?;
        Ok(Some(Text { bytes, stamp: first.stamp, others: all }))
    }

    // The newest copy of storage is taken with the name held: one from before
    // may lack the text whose file says it is in storage by now. The bytes
    // of one waiting here come with it
    fn look<C: Deref<Target = Client>>(&self, copy: impl FnOnce() -> Result<C, String>, app: &str, name: &str) -> Result<Looked<C>, String> {
        let file = file_of(name);
        self.write_next(&file);
        let _busy = self.busy(&file);
        let c = copy()?;
        let (all, k) = self.texts(&c, app, name)?;
        let first = all.first().map(|t| t.stamp);
        // one in storage already reads here too while its file has the text
        let has = |k: &Kept| match k.kind {
            Kind::Text => first.is_some_and(|s| s.at == k.at),
            Kind::Sent => k.since == 0 && k.given.is_some_and(|g| g.0 == k.at && first == Some(Stamp::stored(g.1))),
            _ => false,
        };
        let here = k.filter(has).map(|k| k.open(c.ring()).map(|t| t.1)).transpose().map_err(|e| e.to_string())?;
        Ok((c, all, here))
    }

    // the name's file as it counts: a change to a record that is gone says
    // nothing, and what storage has of it unsaid is let go too
    fn stands(&self, c: &Client, name: &str) -> Result<Option<Kept>, String> {
        let mut k = self.kept(&file_of(name)).map_err(|e| e.to_string())?.filter(|k| !k.removed_since(c, name));
        if let Some(k) = &mut k {
            self.let_go(c, name, k);
        }
        Ok(k)
    }

    // every text of a name, newest first, and the one waiting here
    fn texts(&self, c: &Client, app: &str, name: &str) -> Result<(Vec<Other>, Option<Kept>), String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let k = self.stands(c, name)?;
        let here = k.as_ref().filter(|k| k.kind == Kind::Text);
        let mut all: Vec<Other> = c
            .heads_of(name)
            .into_iter()
            .filter(|v| here.is_none_or(|k| k.base != Some(v.id)) && k.as_ref().is_none_or(|k| !k.gone.contains(&v.id)))
            .map(|v| Other { stamp: Stamp { at: 0, base: Some(v.id) }, at: v.time, bytes: v.size })
            .collect();
        if let Some(k) = here {
            let own = Other { stamp: Stamp { at: k.at, base: k.base }, at: k.at / 1000, bytes: k.size };
            let i = all.iter().position(|o| o.at <= own.at).unwrap_or(all.len());
            all.insert(i, own);
        }
        Ok((all, k))
    }

    /// The bytes of one text of `name` (`Text::others`)
    pub fn bytes(&self, c: &Client, app: &str, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        if stamp.at == 0 {
            let v = c.heads_of(name).into_iter().find(|v| Some(v.id) == stamp.base).ok_or("no longer there")?;
            return c.read_version(&v).map_err(|e| e.to_string());
        }
        let k = self.kept(&file_of(name)).map_err(|e| e.to_string())?.filter(|k| k.kind == Kind::Text && k.at == stamp.at).ok_or("no longer there")?;
        k.open(c.ring()).map(|t| t.1).map_err(|e| e.to_string())
    }

    // whether anything waits for storage, of one app or of any
    fn waits(&self, app: Option<&str>) -> bool {
        self.held(&mut guard(&self.state)).apps.iter().any(|(of, k)| k.here > 0 && app.is_none_or(|a| of == a))
    }

    // whether something may wait that `waits` does not know of: the folder was
    // not read, or a save in it could not be
    fn unsure(&self) -> bool {
        let mut s = guard(&self.state);
        let held = self.held(&mut s);
        held.unread.as_ref().is_none_or(|u| !u.is_empty()) || !held.odd.is_empty()
    }

    /// Gives storage what is due (all of it with `all`), and forgets what the
    /// boxes have; how many went. A text goes in first and is let go here
    /// after: cut short, it goes in again as the same version. One that fails
    /// waits; the rest go
    pub fn give(&self, c: &mut Client, all: bool) -> usize {
        let (mut given, mut carried) = (0, Vec::new());
        loop {
            let round = self.give_round(c, |k| all || k.kind != Kind::Text || due(k));
            given += round.0.len();
            let more = self.given(round, &mut carried);
            tell_carried(c, &mut carried);
            if !more {
                return given;
            }
        }
    }

    // Before a person's change in storage itself, a delete above all: what
    // was saved earlier and waits is there first, so it never lands on top.
    // `seen` is told once it is, before it is marked so
    pub(crate) fn give_first(&self, c: &mut Client, seen: impl Fn(&Client)) {
        let first = |k: &Kept| k.kind != Kind::Sent && k.how != How::Grows;
        while self.held(&mut guard(&self.state)).apps.values().any(|of| of.here > 0 && of.files.values().any(|k| first(k))) {
            let round = self.give_round(c, first);
            seen(c);
            let mut carried = Vec::new();
            let more = self.given(round, &mut carried);
            tell_carried(c, &mut carried);
            if !more {
                return;
            }
        }
    }

    // One round, no longer than `round`, but one text at least: however many
    // wait, they go. A name someone is changing is left
    // for the next
    fn give_round(&self, c: &mut Client, which: impl Fn(&Kept) -> bool) -> Given<'_> {
        let mut out = Vec::new();
        // the other apps were told when each was saved (`Saves::told`)
        let changed = c.changed_in.clone();
        // the apps with a text on its way, and whether the boxes have all
        let mut there: HashMap<String, bool> = HashMap::new();
        let heads: Vec<(Arc<str>, Arc<Kept>)> = self.held(&mut guard(&self.state)).apps.values().flat_map(|of| &of.files).filter(|(_, k)| which(k)).map(|(f, k)| (f.clone(), k.clone())).collect();
        // what is due first, then what is on its way to the boxes, the oldest
        // of each before the others. One round gives few of many: they are
        // put in order only as far as it gets
        let mut order: BinaryHeap<_> = heads.iter().enumerate().map(|(i, (_, k))| Reverse((k.kind == Kind::Sent, k.at, i))).collect();
        // the list of many takes a while itself
        let began = Instant::now();
        while let Some(Reverse((.., i))) = order.pop() {
            let (file, seen) = &heads[i];
            if began.elapsed() > self.round && (!out.is_empty() || seen.kind == Kind::Sent) {
                break;
            }
            // nobody has heard of it yet: not read for that
            if seen.kind == Kind::Sent && seen.given.is_some_and(|g| !c.heard_of(g.1)) {
                continue;
            }
            let Some(busy) = self.busy_now(file) else { continue };
            // as it is now, no save between
            let k = match self.kept(file) {
                Ok(Some(k)) => k,
                Ok(None) => continue,
                Err(e) => {
                    eprintln!("a save waits, not readable now: {e}");
                    continue;
                }
            };
            let done = match k.kind {
                Kind::Done => Ok(()),
                // another than the list had
                Kind::Sent if k.given.is_some_and(|g| !c.heard_of(g.1)) => Ok(()),
                Kind::Sent => {
                    let all = *there.entry(seen.app.clone()).or_insert_with_key(|app| c.on_boxes(&format!("{app}/")) && c.on_boxes(&format!("{}{app}/", commonty_app_core::apps::FOLDER)));
                    self.sent(c, file, k, all)
                }
                _ => self.give_one(c, file, k).map(|(name, k)| out.push((busy, name, k))),
            };
            if let Err(e) = done {
                eprintln!("a save waits: {e}");
            }
        }
        c.changed_in = changed;
        Given(out)
    }

    // One in this device's storage: done with once the boxes have it, and only
    // then its text goes from here
    fn sent(&self, c: &Client, file: &str, k: Kept, all: bool) -> Result<(), String> {
        let name = k.open(c.ring()).map_err(|e| e.to_string())?.0;
        if !all && !c.on_boxes(&name) {
            return Ok(());
        }
        if k.how == How::Grows {
            return self.unlink(file);
        }
        let (gen, sealed) = self.seal(&name, 0, None, b"").map_err(|e| e.to_string())?;
        self.write(file, &Kept { kind: Kind::Done, since: k.at, gen, sealed, ..k }).map_err(|e| e.to_string())
    }

    // Each `put` and `delete` is on the disk in storage when it returns
    fn give_one(&self, c: &mut Client, file: &str, mut k: Kept) -> Result<(String, Kept), String> {
        let text = |e: Error| e.to_string();
        let (name, bytes) = k.open(c.ring()).map_err(text)?;
        if file_of(&name) != file {
            return Err("a save under another's name".into());
        }
        if k.kind == Kind::Text && k.removed_since(c, &name) {
            (k.kind, k.gone) = (Kind::Removed, vec![]);
            return Ok((name, k));
        }
        let live: Vec<VersionId> = c.heads_of(&name).iter().map(|v| v.id).collect();
        let mut unsaid = self.unsaid(c, &name, &k);
        if k.kind == Kind::Removed {
            k.gone.append(&mut unsaid);
        }
        // by version, never by a listed name: a copy's name passes to another
        // once one is gone. One replaced since is no longer what was let go
        let on = made_from(c, &name, &k);
        let let_go = k.gone.clone();
        k.gone.retain(|v| live.contains(v));
        if k.kind == Kind::Text {
            // one commit: a record's history says what it was joined from, and
            // what it was typed over goes with it
            k.gone.append(&mut unsaid);
            let id = c.put_saved_for(&name, &bytes, on, Saved { at: k.at / 1000, after: k.given.map(|g| g.1) }, &k.gone).map_err(text)?;
            k.given = Some((k.at, id));
            // what it let go stays in its file, for this device set up again
            // before the boxes have it (`wait_again`)
            k.gone.extend(let_go);
            k.gone.retain(|v| *v != id);
            k.gone.sort();
            k.gone.dedup();
            return Ok((name, k));
        }
        for v in std::mem::take(&mut k.gone) {
            c.delete_version(&name, v).map_err(text)?;
        }
        Ok((name, k))
    }

    // They are storage's now; the text stays here too, until the boxes have it
    // (again.rs), and `carried` gets their versions, for storage to be told.
    // Whether there may be more to give
    fn given(&self, round: Given, carried: &mut Vec<(String, VersionId)>) -> bool {
        let any = !round.0.is_empty();
        let mut left = round.0.into_iter();
        while let Some((busy, name, mut k)) = left.next() {
            let done = match k.kind {
                Kind::Text => {
                    (k.kind, k.since) = (Kind::Sent, 0);
                    self.write(&busy.1, &k).inspect(|()| carried.extend(k.given.map(|g| (name.clone(), g.1))))
                }
                _ => self.unlink(&busy.1).map_err(NotSaved::Refused),
            };
            if let Err(e) = done {
                eprintln!("a save goes to storage again: {e}");
                // nor are those after it marked, and storage has them too:
                // each is looked for there before it goes in again
                self.held(&mut guard(&self.state)).cut.extend([&busy].into_iter().chain(left.as_slice().iter().map(|l| &l.0)).map(|b| b.1.clone()));
                return false;
            }
        }
        any
    }

    /// Every name of `app`'s under `prefix` that has a text, here or in storage
    pub fn names(&self, c: &Client, app: &str, prefix: &str) -> Result<BTreeSet<String>, String> {
        self.names_in(|| Ok(c), app, prefix)
    }

    /// The stamp of the newest text of `name`, which is not read
    pub fn stamp(&self, c: &Client, app: &str, name: &str) -> Result<Option<Stamp>, String> {
        let (_, all, _) = self.look(|| Ok(c), app, name)?;
        Ok(all.first().map(|t| t.stamp))
    }

    fn names_in<C: Deref<Target = Client>>(&self, copy: impl FnOnce() -> Result<C, String>, app: &str, prefix: &str) -> Result<BTreeSet<String>, String> {
        if !under(app, &format!("{prefix}x")) {
            return Err(format!("not a name of {app}'s"));
        }
        self.write_all_next();
        // what is here first: a text given to storage meanwhile is in the copy
        let here = self.heads(Some(app));
        let c = &*copy()?;
        let mut names: BTreeSet<String> = c.list().into_iter().map(|l| l.path).filter(|n| n.starts_with(prefix)).collect();
        for (file, k) in here.iter().filter(|(_, k)| k.kind != Kind::Sent) {
            let Some(name) = self.name_in(c.ring(), file).filter(|n| n.starts_with(prefix)) else { continue };
            let mut k = k.head();
            self.let_go(c, &name, &mut k);
            match (k.kind == Kind::Text && !k.removed_since(c, &name)) || c.heads_of(&name).iter().any(|v| !k.gone.contains(&v.id)) {
                true => names.insert(name),
                false => names.remove(&name),
            };
        }
        // a caller's copy can be from before storage took one: it names it all
        // the same, and cannot read it
        for (file, v) in here.iter().filter(|(_, k)| k.kind == Kind::Sent).filter_map(|(f, k)| Some((f, k.given?.1))) {
            let Some(name) = self.name_in(c.ring(), file).filter(|n| n.starts_with(prefix)) else { continue };
            if !c.versions_of(&name).iter().any(|x| x.id == v) {
                names.insert(name);
            }
        }
        Ok(names)
    }

    // What a whole file's listed name reads: the path, and its text or that of
    // one copy beside it, as they are once storage has what waits here. That
    // holds the path as soon as it is in storage, whatever came beside it, so
    // it does here. None: let go here, or taken the path's place
    fn whole<C: Deref<Target = Client>>(&self, copy: impl Fn() -> Result<C, String>, app: &str, listed: &str) -> Result<Whole<C>, String> {
        let name = path_of(&*copy()?, listed);
        if !under(app, &name) {
            return Err(format!("not a name of {app}'s"));
        }
        let file = file_of(&name);
        self.write_next(&file);
        let _busy = self.busy(&file);
        let c = copy()?;
        let k = self.stands(&c, &name)?;
        let (top, beside) = in_place(&c, &name, k.as_ref());
        let stamp = match listed == name {
            true => top,
            false => c.resolve(listed).ok().map(|v| Stamp::stored(v.id)).filter(|v| beside.contains(v)),
        };
        let here = k.filter(|k| stamp.is_some_and(|s| s.at == k.at)).map(|k| k.open(c.ring()).map(|t| t.1)).transpose().map_err(|e| e.to_string())?;
        Ok((c, name, stamp, here))
    }

    // the files of what `app` has waiting
    fn waiting_names(&self, app: &str) -> BTreeSet<Arc<str>> {
        self.heads(Some(app)).into_iter().filter(|(_, k)| matches!(k.kind, Kind::Text | Kind::Removed)).map(|(f, _)| f).collect()
    }

    // A whole file in the place of the one its name reads, as storage writes
    // it (`put`): every other version of the name stays, for whoever has not
    // read it yet
    fn write_whole<C: Deref<Target = Client>>(&self, copy: impl FnOnce() -> Result<C, String>, app: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let file = file_of(name);
        self.write_next(&file);
        let _busy = self.busy(&file);
        let c = &*copy()?;
        let old = self.kept(&file).map_err(|e| e.to_string())?;
        let at = guard(&self.state).stamp(old.as_ref().map_or(0, |k| k.at + 1));
        let old = old.filter(|k| !k.removed_since(c, name));
        let mut now = old.as_ref().map(Kept::head);
        if let Some(k) = &mut now {
            self.let_go(c, name, k);
        }
        let base = in_place(c, name, now.as_ref()).0.and_then(|s| s.base);
        self.keep(&file, app, name, bytes, at, base, How::Typed, old).map_err(|e| e.to_string())
    }

    // `mine`, made from the text `seen` tells of and the versions it was read
    // with, in the place of them all; a version nobody has seen here stays
    // beside it. That text may be in storage by now. None, and nothing done,
    // if another is the newest here
    fn goes_on<C: Deref<Target = Client>>(&self, copy: impl FnOnce() -> Result<C, String>, app: &str, name: &str, how: How, seen: &Mark, mine: &[u8]) -> Result<Option<Mark>, String> {
        let file = file_of(name);
        self.write_next(&file);
        let _busy = self.busy(&file);
        let c = &*copy()?;
        let Some(mut old) = self.kept(&file).map_err(|e| e.to_string())?.filter(|k| k.at == seen.at && k.kind != Kind::Removed && !k.removed_since(c, name)) else { return Ok(None) };
        let given = old.given.filter(|g| old.kind != Kind::Text && g.0 == old.at).map(|g| g.1);
        let mut on: Vec<VersionId> = c.heads_of(name).iter().map(|v| v.id).collect();
        on.retain(|v| seen.on.contains(v) || given == Some(*v));
        let live: Vec<VersionId> = on.iter().copied().filter(|v| old.kind != Kind::Text || !old.gone.contains(v)).collect();
        // storage has the text, and which version it is was not kept
        if old.kind != Kind::Text && given.is_none() {
            return Ok(None);
        }
        // one replaced since, by nobody here: from that one, so what was taken
        // off it stays off when the newer one is joined
        let all = c.versions_of(name);
        let ours = given.and_then(|g| all.iter().find(|v| v.id == g)?.parent);
        let replaced = seen.on.iter().copied().find(|v| !on.contains(v) && !old.gone.contains(v) && Some(*v) != ours && all.iter().any(|a| a.id == *v));
        let base = replaced.or(live.first().copied()).or(given).or(old.base);
        old.gone.extend(live.iter().copied());
        old.gone.retain(|v| Some(*v) != base);
        old.gone.sort();
        old.gone.dedup();
        let at = guard(&self.state).stamp(old.at + 1);
        let how = if (old.kind, old.how) == (Kind::Text, How::Typed) { How::Typed } else { how };
        self.keep(&file, app, name, mine, at, base, how, Some(old)).map_err(|e| e.to_string())?;
        Ok(Some(Mark { at, on }))
    }

    #[allow(clippy::too_many_arguments)]
    fn update<C: Deref<Target = Client>, T: Clone>(&self, copy: impl FnOnce() -> Result<C, String>, app: &str, name: &str, how: How, rules: &Rules<T>, read: &mut Read<T>, change: impl FnOnce(Option<&T>) -> Result<Option<T>, String>, home: impl FnOnce(&Put) -> bool) -> Result<Option<Arc<T>>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let file = file_of(name);
        self.write_next(&file);
        let _busy = self.busy(&file);
        let c = &*copy()?;
        let text = |e: Error| e.to_string();
        let old = self.kept(&file).map_err(text)?;
        let mut old = old.filter(|k| !k.removed_since(c, name));
        if let Some(k) = old.as_mut().filter(|k| k.unsure()) {
            self.let_go(c, name, k);
        }
        let waits = old.as_ref().filter(|k| k.kind == Kind::Text);
        // those let go here count as deleted, though storage is not told yet
        let gone = old.as_ref().map_or(&[][..], |k| &k.gone);
        let mut heads = c.heads_of(name);
        heads.retain(|v| !gone.contains(&v.id));
        let removed = heads.is_empty() && old.as_ref().is_some_and(|k| k.kind == Kind::Removed);
        // the one text that is the record: what waits here if nobody else
        // saved it since, or storage's only version. None for several to join
        let one = match (&old, &heads[..]) {
            (Some(k), heads) if k.kind == Kind::Text => heads.iter().all(|v| Some(v.id) == k.base).then_some(Stamp { at: k.at, base: k.base }),
            (_, [v]) => Some(Stamp::stored(v.id)),
            _ => None,
        };
        // read before, and still that text: not read again
        let known = read.take().filter(|(of, _)| Some(*of) == one).map(|(_, v)| v);
        let mine = match &known {
            Some(_) => None,
            None => waits.map(|k| (rules.decode)(&k.open(c.ring()).map_err(text)?.1).ok_or_else(|| "not a record this version reads".to_string())).transpose()?,
        };
        let (base, over, now) = match waits.zip(mine) {
            _ if known.is_some() => (one.and_then(|s| s.base), vec![], known),
            Some((k, mine)) if one.is_some() => (k.base, vec![], Some(Arc::new(mine))),
            None if removed => (None, vec![], None),
            here => {
                let r = merged::read_by(c, name, rules, gone).map_err(text)?;
                let (base, over) = (r.versions().0, r.versions().1.to_vec());
                let now = match (here, r.value) {
                    (Some((k, mine)), Some(theirs)) => {
                        let from = c.versions_of(name).into_iter().find(|v| Some(v.id) == k.base);
                        let from = from.and_then(|v| (rules.decode)(&c.read_version(&v).ok()?));
                        Some((rules.merge)(from.as_ref(), &mine, &theirs))
                    }
                    (here, stored) => here.map(|h| h.1).or(stored),
                };
                (base, over, now.map(Arc::new))
            }
        };
        let new = match change(now.as_deref())? {
            Some(new) => Arc::new(new),
            // what two devices left apart is written joined, once
            None if !over.is_empty() => match now {
                Some(now) => now,
                None => return Ok(None),
            },
            None => {
                *read = one.zip(now.clone());
                return Ok(now);
            }
        };
        let bytes = (rules.encode)(&new);
        let stored = std::cell::Cell::new(None);
        // the client is free: into storage at once, which writes only what
        // changed of a long record. Refused if the record moved on since the
        // copy was made: kept here then, and joined later
        if old.as_ref().is_none_or(Kept::passes) && home(&|c| c.put_over(name, &bytes, base, &over).map(|id| stored.set(Some(id))).is_ok()) {
            *read = stored.get().map(|id| (Stamp::stored(id), new.clone()));
            return Ok(Some(new));
        }
        let at = guard(&self.state).stamp(old.as_ref().map_or(0, |k| k.at + 1));
        // what the person changed stays theirs, whatever the app adds to it
        let how = if old.as_ref().is_some_and(|k| (k.kind, k.how) == (Kind::Text, How::Typed)) { How::Typed } else { how };
        let mut old = old.unwrap_or_else(|| Kept::none(app));
        old.gone.extend(over);
        old.gone.retain(|v| Some(*v) != base);
        old.gone.sort();
        old.gone.dedup();
        self.keep(&file, app, name, &bytes, at, base, how, Some(old)).map_err(|e| e.to_string())?;
        *read = Some((Stamp { at, base }, new.clone()));
        Ok(Some(new))
    }
}

/// What a listed file is read from while a text of it waits here: when that
/// was saved, and the versions storage has, so another device's change that
/// comes meanwhile is another mark
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    at: u64,
    on: Vec<VersionId>,
}
impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "saved here {} on", self.at)?;
        self.on.iter().try_for_each(|v| write!(f, " {}", merged::stamp(*v)))
    }
}
impl Mark {
    fn of(s: &str) -> Option<Mark> {
        let (at, on) = s.strip_prefix("saved here ")?.split_once(" on")?;
        Some(Mark { at: at.parse().ok()?, on: on.split_whitespace().map(merged::of_stamp).collect::<Option<_>>()? })
    }
}

// the text a whole file's path reads with `k` waiting, and the versions beside
fn in_place(c: &Client, name: &str, k: Option<&Kept>) -> (Option<Stamp>, Vec<Stamp>) {
    let here = k.filter(|k| k.kind == Kind::Text).map(|k| Stamp { at: k.at, base: k.base });
    let mut heads: Vec<Stamp> = c
        .heads_of(name)
        .iter()
        .filter(|v| k.is_none_or(|k| !k.gone.contains(&v.id)) && here.is_none_or(|h| h.base != Some(v.id)))
        .map(|v| Stamp::stored(v.id))
        .collect();
    let top = here.or_else(|| (!heads.is_empty()).then(|| heads.remove(0)));
    (top, heads)
}

// a version as `overlay`'s lists say it
fn mark(v: VersionId) -> String {
    format!("{}.{}", v.device, v.seq)
}

// where a copy's name leaves its path: before the ending
fn stem_of(name: &str) -> usize {
    let folder = name.rfind('/').map_or(0, |i| i + 1);
    name[folder..].rfind('.').map_or(name.len(), |i| folder + i)
}

// the path of a listed name: its own, or that of the file it is a copy of
fn path_of(c: &Client, listed: &str) -> String {
    let copy = listed.contains(COPY).then(|| c.resolve(listed).ok()).flatten();
    copy.map_or_else(|| listed.to_string(), |v| String::from_utf8_lossy(&v.path).into_owned())
}

// Storage counts them as here alone no more: their text is kept here too
fn tell_carried(c: &mut Client, carried: &mut Vec<(String, VersionId)>) {
    for (name, v) in carried.drain(..) {
        c.carried(&name, v);
    }
}

// What storage is told a text was made from. One saved after a removal is made
// from what was let go, so that it takes its place and is no copy beside it
fn made_from(c: &Client, name: &str, k: &Kept) -> Option<VersionId> {
    if k.gone.is_empty() {
        return k.base;
    }
    let parents: BTreeMap<VersionId, Option<VersionId>> = c.versions_of(name).into_iter().map(|v| (v.id, v.parent)).collect();
    // whether `v` was made from `old`, in however many steps
    let from = |v: VersionId, old: VersionId| {
        let mut at = Some(v);
        for _ in 0..parents.len() {
            at = at.and_then(|v| parents.get(&v).copied().flatten());
            if at.is_none_or(|v| v == old) {
                break;
            }
        }
        at == Some(old)
    };
    let last = k.gone.iter().filter(|g| parents.contains_key(g) && !k.gone.iter().any(|v| from(*v, **g))).max().copied();
    match k.base {
        Some(b) if !k.gone.iter().any(|g| *g == b || from(*g, b)) => Some(b),
        base => last.or(base),
    }
}

// time for storage to have it
fn due(k: &Kept) -> bool {
    let (pause, most) = if k.how == How::Grows { (GROWS_PAUSE_MS, GROWS_MOST_MS) } else { (PAUSE_MS, MOST_MS) };
    let now = now_ms();
    // (saved before the clock was set back: there is no telling how long ago)
    now >= k.at.saturating_add(pause) || now >= k.since.saturating_add(most) || k.at > now.saturating_add(most)
}

// a record as it was last read or made, and the text it is
type Read<T> = Option<(Stamp, Arc<T>)>;

// the typed records an app used in this sitting, by name
#[derive(Default)]
struct Records(BTreeMap<String, (Stamp, Arc<dyn Any + Send + Sync>)>);

impl Saves {
    pub(crate) fn device(&self) -> &Device {
        &self.device
    }
    pub(crate) fn app(&self) -> &'static str {
        self.app
    }
}

/// An app's own saves: names under its folder (`<app>/`, or `.commonty/<app>/`), no other
pub struct Saves {
    device: Device,
    app: &'static str,
}

impl Device {
    /// The saves of `app`: only names that begin with `<app>/`
    pub fn saves(&self, app: &'static str) -> Saves {
        Saves { device: self.clone(), app }
    }

    /// What waits of every app, for the window; also while locked, then
    /// without names
    pub fn saves_waiting(&self) -> Vec<Waiting> {
        let f = folder(&self.storage_dir());
        match self.read_copy() {
            Ok(c) => f.waiting(Some(c.ring())),
            Err(_) => f.waiting(None),
        }
    }

    // the app closes: every save goes into storage, due or not
    pub(crate) fn give_all_saves(&self) {
        let f = folder(&self.storage_dir());
        if f.heads(None).iter().any(|(_, k)| matches!(k.kind, Kind::Text | Kind::Removed)) {
            let _ = self.with_client_mut_bg(|c| Ok(f.give(c, true)));
        }
    }

    // the uploader's part (send.rs): what is due goes into storage, the
    // client free for others between the rounds. Whether any still waits
    pub(crate) fn give_saves(&self) -> bool {
        let f = folder(&self.storage_dir());
        let mut carried = Vec::new();
        while !f.held(&mut guard(&f.state)).is_empty() {
            let round = self.with_client_mut_bg(|c| {
                tell_carried(c, &mut carried);
                Ok(f.give_round(c, |k| k.kind != Kind::Text || due(k)))
            });
            // the copy screens read has them by now (`with_client_mut_bg`)
            if !round.is_ok_and(|round| f.given(round, &mut carried)) {
                break;
            }
        }
        if !carried.is_empty() {
            // not now: they are counted as here alone a while longer
            let _ = self.with_client_mut_bg(|c| {
                tell_carried(c, &mut carried);
                Ok(())
            });
        }
        f.waits(None)
    }
}

impl Saves {
    fn folder(&self) -> Arc<Folder> {
        folder(&self.device.storage_dir())
    }

    // a name no app has is a mistake: nobody would read it again
    fn known(&self) -> Result<(), NotSaved> {
        if crate::hooks::registered(self.app).is_some() {
            return Ok(());
        }
        Err(NotSaved::Refused(format!("no app is named {}", self.app)))
    }

    // the other apps told of it, behind it
    fn told<T, E: std::fmt::Display>(&self, name: &str, done: Result<T, E>) -> Result<T, E> {
        match &done {
            Ok(_) => self.device.changed_here(Some(self.app), [name].iter()),
            Err(e) if e.to_string() == NotSaved::DiskFull.to_string() => self.device.no_room(),
            Err(_) => {}
        }
        done
    }

    /// On this device's disk when it returns; waits for nothing but the disk
    pub fn save(&self, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        self.known()?;
        self.told(name, self.folder().save(self.app, name, bytes, on))
    }

    /// On this device alone, sealed as a save is and never sent: what is
    /// written every few seconds and only wanted after a crash
    pub fn keep_here(&self, name: &str, bytes: &[u8]) -> Result<(), NotSaved> {
        self.known()?;
        self.folder().keep_here(self.app, name, bytes)
    }

    pub fn read_here(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.folder().read_here(self.device.read_copy()?.ring(), self.app, name)
    }

    /// The save of `name`, or every save here, that does not open, set aside
    /// (`Folder::set_aside_damaged`); one whose head is damaged may be any
    /// app's: it no longer says whose it is
    pub fn set_aside_damaged(&self, name: Option<&str>) -> (usize, Option<String>) {
        match self.device.read_copy() {
            Ok(c) => self.folder().set_aside_damaged(Some(c.ring()), self.app, name),
            Err(_) => self.folder().set_aside_damaged(None, self.app, name),
        }
    }

    /// Returns at once, the outcome told when it is on the disk
    /// (`Folder::later`): what is typed, and any thread that must not wait
    pub fn later(&self, name: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.known()?;
        self.told(name, self.folder().later(self.app, name, bytes, on))
    }

    /// `later` for a name that never changes once sent (`Folder::grow`)
    pub fn grow(&self, name: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.known()?;
        self.told(name, self.folder().grow(self.app, name, bytes, on))
    }

    /// The newest text, and the others beside it; only while unlocked
    pub fn read(&self, name: &str) -> Result<Option<Text>, String> {
        let (c, mut all, here) = self.folder().look(|| self.device.read_copy(), self.app, name)?;
        if all.is_empty() {
            return Ok(None);
        }
        let first = all.remove(0);
        let bytes = here.map_or_else(|| self.fetch(c, name, first.stamp), Ok)?;
        Ok(Some(Text { bytes, stamp: first.stamp, others: all }))
    }

    /// The stamp of the newest text, which is not read; None when there is none
    pub fn stamp(&self, name: &str) -> Result<Option<Stamp>, String> {
        let (_, all, _) = self.folder().look(|| self.device.read_copy(), self.app, name)?;
        Ok(all.first().map(|t| t.stamp))
    }

    /// Every text of it, newest first, and none of them read: one may be on
    /// the boxes alone
    pub fn stamps(&self, name: &str) -> Result<Vec<Stamp>, String> {
        let (_, all, _) = self.folder().look(|| self.device.read_copy(), self.app, name)?;
        Ok(all.iter().map(|t| t.stamp).collect())
    }

    // One text's bytes: a box asked for them is waited for as long as for
    // any file (reads.rs)
    fn fetch(&self, c: Arc<Client>, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        let (f, app) = (self.folder(), self.app);
        if stamp.at != 0 || c.is_here(name) {
            return f.bytes(&c, app, name, stamp);
        }
        let name = name.to_string();
        crate::reads::within(crate::reads::READ_DEADLINE, move || f.bytes(&c, app, &name, stamp))
    }

    /// One of `Text::others`
    pub fn read_other(&self, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        self.fetch(self.device.read_copy()?, name, stamp)
    }

    /// Every name under `prefix` that has a text, here or on another device;
    /// only while unlocked
    pub fn names(&self, prefix: &str) -> Result<BTreeSet<String>, String> {
        self.folder().names_in(|| self.device.read_copy(), self.app, prefix)
    }

    /// Those of the names under `prefix` whose newest text, or removal, this
    /// device's storage lacks; only while unlocked. All others are read from
    /// storage at once, faster than each by `read`
    pub fn here(&self, prefix: &str) -> Result<BTreeSet<String>, String> {
        let f = self.folder();
        f.write_all_next();
        let c = self.device.read_copy()?;
        let of = f.heads(Some(self.app)).into_iter().filter(|(_, k)| k.kind != Kind::Sent);
        Ok(of.filter_map(|(file, _)| f.name_in(c.ring(), &file)).filter(|n| n.starts_with(prefix)).collect())
    }

    /// One record several devices change (a list, marks, settings), changed
    /// here now: `change` makes the new one from the record as it is, None
    /// to leave it. On this device's disk when it returns, never waiting for
    /// a sync: into storage if the client is free, else kept here as any
    /// save. What another device changed meanwhile is joined in as the type
    /// joins (`Mergeable`). The record as it now is; only while unlocked, and
    /// in memory until the lock: read again only once it is another
    pub fn update<T: Mergeable + Send + Sync + 'static>(&self, name: &str, change: impl FnOnce(Option<&T>) -> Result<Option<T>, String>) -> Result<Option<Arc<T>>, String> {
        self.known().map_err(|e| e.to_string())?;
        let s = self.device.this_sitting().ok_or("locked")?;
        let mut read = s.memory_of(self.app, |r: &mut Records| r.0.get(name).cloned()).flatten().and_then(|(of, v)| Some((of, v.downcast().ok()?)));
        let done = self.change(name, How::Record, &Rules::typed(), &mut read, change);
        s.memory_of(self.app, |r: &mut Records| match read {
            Some((of, v)) => drop(r.0.insert(name.into(), (of, v))),
            None => drop(r.0.remove(name)),
        });
        done
    }

    /// Two records changed as one, so that no failure keeps one without the
    /// other: into storage, if the client is free. False, and nothing done,
    /// when it is not, or one of them cannot be read: then `update` each
    pub fn update_two<A: Mergeable, B: Mergeable>(&self, names: [&str; 2], change: impl FnOnce(Option<&A>, Option<&B>) -> Result<(A, B), String>) -> Result<bool, String> {
        let done = self.device.change_at_once(Some(self.app), |c| {
            if self.waits() {
                return Ok(false);
            }
            let (Ok(a), Ok(b)) = (merged::read::<A>(c, names[0]), merged::read::<B>(c, names[1])) else { return Ok(false) };
            let (new_a, new_b) = change(a.value.as_ref(), b.value.as_ref())?;
            // copies still to fold in: only a write over one record does that
            let put = if a.conflicted() || b.conflicted() {
                merged::write(c, names[0], &a, &new_a).and_then(|_| merged::write(c, names[1], &b, &new_b)).map(drop)
            } else {
                c.put_all(&[(names[0], Some(&new_a.encode())), (names[1], Some(&new_b.encode()))]).map(drop)
            };
            put.map_err(|e| self.device.write_failed(e))?;
            Ok(true)
        })?;
        Ok(done == Some(true))
    }

    /// The record as it is, what waits here joined in; None when never saved
    pub fn record<T: Mergeable + Send + Sync + 'static>(&self, name: &str) -> Result<Option<Arc<T>>, String> {
        self.update(name, |_| Ok(None))
    }

    /// `update` for a record known by its bytes and their `join`
    pub fn update_joined(&self, name: &str, join: Join, change: &mut Change) -> Result<Option<Vec<u8>>, String> {
        self.known().map_err(|e| e.to_string())?;
        let new = self.change(name, How::Record, &Rules::joined(join), &mut None, |now| Ok(change(now.map(Vec::as_slice))?.filter(|new| Some(new) != now)))?;
        Ok(new.map(Arc::unwrap_or_clone))
    }

    /// `mine`, which a person made from `before`, the version `seen`
    /// (`merged::stamp`; none when not known), joined with what is there: kept
    /// as `update_joined` keeps it. No box is asked: where another device's
    /// version is not on this one, it is put beside it (`merged::change_on`).
    /// Made from `overlay`'s mark of what waits here, it goes over all that was
    /// read. Deleted on another device meanwhile, it is not dropped: it stands,
    /// and `outlived` has it. Not so with `person` false, where the app made the
    /// change by itself.
    /// The record's stamp in storage, or its mark while it waits here; none
    /// while it waits and was joined with what is there. And the record
    pub fn change_on(&self, name: &str, join: Join, seen: Option<&str>, before: &[u8], mine: &[u8], person: bool) -> Result<(Option<String>, Vec<u8>), String> {
        let on = seen.and_then(merged::of_stamp);
        let how = if person { How::Typed } else { How::Record };
        if !self.reads_here(name, on)? {
            // made from what waits here and was read joined with the others
            if let Some(mark) = seen.and_then(Mark::of) {
                self.known().map_err(|e| e.to_string())?;
                if let Some(mark) = self.told(name, self.folder().goes_on(|| self.device.read_copy(), self.app, name, how, &mark, mine))? {
                    return Ok((Some(mark.to_string()), mine.to_vec()));
                }
            }
            return self.device.by(self.app).change(name, join, seen, before, mine).map(|(stamp, now)| (Some(stamp), now));
        }
        let gone = "another device removed it";
        // what it was made from is known, and not read again
        let mut read = on.map(|v| (Stamp::stored(v), Arc::new(before.to_vec())));
        let now = self.change(name, how, &Rules::joined(join), &mut read, |now| {
            join(Some(before), now.ok_or(gone)?, mine).map(Some).ok_or_else(|| format!("{name} does not read, so it is left as it is"))
        })?;
        let stored = read.and_then(|(s, _)| s.version().filter(|_| !s.waits()));
        Ok((stored.map(merged::stamp), now.map(Arc::unwrap_or_clone).ok_or(gone)?))
    }

    /// `update_joined` of what a person changes, with no box asked
    /// (`merged::update_here`)
    pub fn update_here(&self, name: &str, join: Join, change: &mut Change) -> Result<Option<Vec<u8>>, String> {
        if !self.reads_here(name, None)? {
            return self.device.by(self.app).update_here(name, join, change);
        }
        self.update_joined(name, join, change)
    }

    /// The records under `prefix` that stand though another device deleted them
    /// (`merged::outlived`), but for those with something still waiting here
    pub fn outlived(&self, prefix: &str) -> Result<Vec<merged::Outlived>, String> {
        self.known().map_err(|e| e.to_string())?;
        if !under(self.app, &format!("{prefix}x")) {
            return Err(format!("not a name of {}'s", self.app));
        }
        let waiting = self.folder().waiting_names(self.app);
        let mut all = merged::outlived(&*self.device.read_copy()?, prefix);
        all.retain(|o| !waiting.contains(file_of(&o.name).as_str()));
        Ok(all)
    }

    /// Such a record is to stay (`merged::stands`). False, and nothing done,
    /// while the client is not free: `outlived` still has it
    pub fn stands(&self, name: &str) -> Result<bool, String> {
        self.owns(name)?;
        self.at_once(name, |c| merged::stands(c, name))
    }

    /// `write` of a new file, and its stamp once storage has it: none while it
    /// waits here
    pub fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.write(name, bytes)?;
        let c = self.device.read_copy()?;
        let heads = c.heads_of(name);
        Ok(heads.first().filter(|_| heads.len() == 1 && self.kept(name).is_ok_and(|k| k.is_none())).map(|v| merged::stamp(v.id)))
    }

    // whether a change of the record needs nothing from a box: all of it is on
    // this device, or what it was made from is all there is
    fn reads_here(&self, name: &str, seen: Option<VersionId>) -> Result<bool, String> {
        let c = self.device.read_copy()?;
        let heads = c.heads_of(name);
        Ok((heads.len() == 1 && Some(heads[0].id) == seen) || merged::here(&c, name))
    }

    fn change<T: Clone>(&self, name: &str, how: How, rules: &Rules<T>, read: &mut Read<T>, change: impl FnOnce(Option<&T>) -> Result<Option<T>, String>) -> Result<Option<Arc<T>>, String> {
        let mut new = false;
        let seen = |now: Option<&T>| change(now).inspect(|c| new = c.is_some());
        let done = self.folder().update(|| self.device.read_copy(), self.app, name, how, rules, read, seen, |put| self.device.if_home(put));
        if new { self.told(name, done) } else { done }
    }

    /// The text of this stamp let go on every device; a newer one stays.
    /// Works while locked
    pub fn remove(&self, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        self.told(name, self.folder().remove(self.app, name, upto))
    }

    // whether `write` and `delete` may touch it, storage free or not
    pub(crate) fn owns(&self, name: &str) -> Result<(), String> {
        self.known().map_err(|e| e.to_string())?;
        under(self.app, name).then_some(()).ok_or_else(|| format!("not a name of {}'s", self.app))
    }

    // a change of a file in storage itself: false, and nothing done, when the
    // client is not free, or something of the name waits all the same, that
    // would undo it later
    fn at_once(&self, name: &str, change: impl FnOnce(&mut Client) -> Result<(), Error>) -> Result<bool, String> {
        let done = self.device.change_at_once(Some(self.app), |c| {
            let f = self.folder();
            let Some(_busy) = f.free(&path_of(c, name)) else { return Ok(false) };
            change(c).map_err(|e| self.device.write_failed(e)).map(|()| true)
        })?;
        Ok(done == Some(true))
    }

    /// A whole file in the place of the one there: into storage if the client
    /// is free, else kept here, never waiting for a sync. Either way what
    /// another device left beside it stays, to be read and joined. Not for a
    /// key, a counter, a grant or a record of who may do what: those wait
    /// for storage itself (`save_file`)
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.owns(name)?;
        if crate::reads::deferrable(name) {
            return self.device.by(self.app).save_file(name, bytes);
        }
        if self.at_once(name, |c| c.put(name, bytes).map(drop))? {
            return Ok(());
        }
        self.told(name, self.folder().write_whole(|| self.device.read_copy(), self.app, name, bytes))
    }

    /// A file deleted, by its path or a copy's listed name: in storage at
    /// once, or, a sync holding the client, let go here (`remove`) and in
    /// storage after. That version alone: one beside it takes its place
    pub fn delete(&self, name: &str) -> Result<(), String> {
        self.owns(name)?;
        // a file on its way into storage (held.rs)
        if self.held_let_go(name)? && self.device.read_copy()?.resolve(name).is_err() {
            return Ok(());
        }
        if self.at_once(name, |c| c.delete(name).map(drop))? {
            return Ok(());
        }
        let (_, path, stamp, _) = self.folder().whole(|| self.device.read_copy(), self.app, name)?;
        stamp.map_or(Ok(()), |s| self.remove(&path, s).map_err(|e| e.to_string()))
    }

    /// What waits here of a file `write` and `delete` keep, by its path or a
    /// copy's listed name (`overlay`): None when storage has it as it is,
    /// then read it as any file; Some(None) when it was deleted here
    pub fn kept(&self, name: &str) -> Result<Option<Option<Vec<u8>>>, String> {
        if !self.waits() {
            return Ok(None);
        }
        let (c, path, stamp, here) = self.folder().whole(|| self.device.read_copy(), self.app, name)?;
        match (stamp, here) {
            (None, _) => Ok(Some(None)),
            (_, Some(bytes)) => Ok(Some(Some(bytes))),
            (Some(s), _) if c.resolve(name).is_ok_and(|v| Some(v.id) == s.base) => Ok(None),
            // the one before it was let go here, storage not told yet
            (Some(s), _) => self.fetch(c, &path, s).map(|b| Some(Some(b))),
        }
    }

    /// `len` bytes of a file from `offset`, fewer at its end: of what waits
    /// here, at once while a sync has the client, else as any file of
    /// storage's (plans.rs). For what `write` and `delete` keep
    pub fn range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        if let Some(held) = self.held_range(name, offset, len)? {
            return Ok(held);
        }
        let Some(kept) = self.kept(name)? else { return crate::plans::read(&self.device, name, offset, len) };
        let mut all = kept.ok_or_else(|| format!("{name} is not there"))?;
        let at = |n: u64| usize::try_from(n).unwrap_or(usize::MAX).min(all.len());
        let (from, to) = (at(offset), at(offset.saturating_add(len)));
        all.truncate(to);
        Ok(all.split_off(from))
    }

    /// `list`, storage's names under `prefix` each with a mark of its
    /// version ("device.seq"), as it is with what waits here. What another
    /// device left of a file that waits here is listed beside it once storage
    /// has both
    pub fn overlay(&self, prefix: &str, list: &mut Vec<(String, String)>) -> Result<(), String> {
        self.held_into(prefix, list)?;
        let f = self.folder();
        // storage took these, perhaps after the list was made
        let listed: BTreeSet<String> = list.iter().map(|l| l.1.clone()).collect();
        let taken = |here: &[(Arc<str>, Arc<Kept>)]| -> Vec<VersionId> {
            here.iter().filter(|(_, k)| k.kind == Kind::Sent).filter_map(|(_, k)| Some(k.given?.1)).filter(|v| !listed.contains(&mark(*v))).collect()
        };
        if !self.waits() && taken(&f.heads(Some(self.app))).is_empty() {
            return Ok(());
        }
        if !under(self.app, &format!("{prefix}x")) {
            return Err(format!("not a name of {}'s", self.app));
        }
        f.write_all_next();
        // what is here first: a text given to storage meanwhile is in the copy
        let here = f.heads(Some(self.app));
        let c = self.device.read_copy()?;
        let mut all: BTreeMap<String, String> = std::mem::take(list).into_iter().collect();
        for name in taken(&here).into_iter().filter_map(|v| Some(String::from_utf8_lossy(&c.version(v)?.path).into_owned())).filter(|n| n.starts_with(prefix)) {
            all.remove(&name);
            all.extend(c.list_under(&name[..stem_of(&name)]).into_iter().filter(|l| l.path == name).map(|l| (l.name, mark(l.version))));
        }
        for (file, _) in here.iter().filter(|(_, k)| k.kind != Kind::Sent) {
            let Some(name) = f.name_in(c.ring(), file) else { continue };
            let listed: Vec<_> = c.list_under(&name[..stem_of(&name)]).into_iter().filter(|l| l.path == name).collect();
            let k = f.stands(&c, &name)?;
            let (top, beside) = in_place(&c, &name, k.as_ref());
            all.remove(&name);
            for l in listed.iter().filter(|l| l.conflict && !beside.contains(&Stamp::stored(l.version))) {
                all.remove(&l.name);
            }
            if let Some(s) = top.filter(|_| name.starts_with(prefix)) {
                let there = || Mark { at: s.at, on: c.heads_of(&name).iter().map(|v| v.id).collect() }.to_string();
                let mark = s.base.filter(|_| s.at == 0).map_or_else(there, merged::stamp);
                all.insert(name, mark);
            }
        }
        list.extend(all);
        Ok(())
    }

    /// Whether this device's storage lacks something of this app's: until
    /// then its own list and files are all there is. Also when that cannot be
    /// told, as a save here does not read. Asks no disk once all were read
    pub fn waits(&self) -> bool {
        let f = self.folder();
        f.waits(Some(self.app)) || f.unsure()
    }

    /// What of this app's the boxes do not have yet, oldest first
    pub fn waiting(&self) -> Vec<Waiting> {
        self.waiting_seen().0
    }

    /// The same, and whether every save on this device could be looked at: one that cannot may be this app's
    pub fn waiting_seen(&self) -> (Vec<Waiting>, bool) {
        let copy = self.device.read_copy().ok();
        let (mut all, whole) = self.folder().waiting_seen(copy.as_ref().map(|c| c.ring()));
        all.retain(|w| w.app == self.app);
        (all, whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::client::{finish_join, request_join};

    const N: &str = "mail/drafts/1";

    fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
        for (i, b) in bs.iter().enumerate() {
            c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
        }
    }

    // a laptop and a phone of one account, over the same boxes
    fn two_devices(dir: &Path) -> (Client, Client) {
        let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
        attach(&mut a, &bs);
        a.sync().unwrap();
        let phone = dir.join("phone");
        let rec = BoxRec { place: 1, path: "mem:1".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
        let code = request_join(&phone, "phone", bs[0].clone(), &rec).unwrap();
        a.approve(&code.to_lowercase()).unwrap();
        let (mut b, _) = finish_join(&phone, bs[0].clone()).unwrap();
        attach(&mut b, &bs);
        b.sync().unwrap();
        a.sync().unwrap();
        (a, b)
    }

    fn at(c: &Client) -> Arc<Folder> {
        folder(c.dir())
    }

    fn save(c: &Client, text: &str, on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        at(c).save("mail", N, text.as_bytes(), on)
    }

    fn read(c: &Client) -> Option<(String, Text)> {
        at(c).read(c, "mail", N).unwrap().map(|t| (String::from_utf8(t.bytes.clone()).unwrap(), t))
    }

    fn sent(c: &mut Client) {
        at(c).give(c, true);
        c.sync().unwrap();
        at(c).give(c, true);
    }

    // kept on this device alone: read back, nothing of it waits or is given
    #[test]
    fn what_is_kept_here_never_goes_to_the_boxes() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _) = two_devices(tmp.path());
        let f = at(&a);
        assert_eq!(f.read_here(a.ring(), "music", "music/p/queue"), Ok(None));
        for text in [&b"one"[..], b"two"] {
            f.keep_here("music", "music/p/queue", text).unwrap();
            assert_eq!(f.read_here(a.ring(), "music", "music/p/queue").unwrap().as_deref(), Some(text));
        }
        assert!(f.waiting(Some(a.ring())).is_empty());
        assert_eq!(f.give(&mut a, true), 0);
        assert!(a.heads_of("music/p/queue").is_empty());
        assert!(f.keep_here("music", "mail/drafts/1", b"x").is_err() && f.read_here(a.ring(), "mail", "music/p/queue").is_err());
    }

    #[test]
    fn a_text_is_here_at_once_and_on_the_other_device_once_sent() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let s = save(&a, "Dear", None).unwrap();
        let s = save(&a, "Dear Ann", Some(s)).unwrap();
        assert_eq!(read(&a).unwrap().0, "Dear Ann");
        // what a locked device can say, and what an unlocked one can
        let w = at(&a).waiting(None);
        assert_eq!((w.len(), w[0].app.as_str(), w[0].name.clone(), w[0].bytes), (1, "mail", None, 8));
        assert_eq!(at(&a).waiting(Some(a.ring()))[0].name.as_deref(), Some(N));
        // nothing of it is on the disk in the clear
        for (file, _) in at(&a).heads(None) {
            let raw = std::fs::read(a.dir().join(&*file)).unwrap();
            assert!(!raw.windows(8).any(|w| w == b"Dear Ann" || w == b"/drafts/"));
        }
        sent(&mut a);
        assert_eq!(at(&a).waiting(None), []);
        b.sync().unwrap();
        assert_eq!(read(&b).unwrap().0, "Dear Ann");
        // typed on, with the stamp from before it was sent
        save(&a, "Dear Ann, hello", Some(s)).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        let (text, t) = read(&b).unwrap();
        assert_eq!((text.as_str(), t.others.len()), ("Dear Ann, hello", 0), "on top of its own, not beside it");
    }

    #[test]
    fn two_devices_texts_are_both_kept_until_one_is_let_go() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        save(&a, "one", None).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        let (on_a, on_b) = (read(&a).unwrap().1.stamp, read(&b).unwrap().1.stamp);
        save(&a, "one from a", Some(on_a)).unwrap();
        save(&b, "one from b", Some(on_b)).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        // b's own waits here while a's is stored: both are said
        let (first, t) = read(&b).unwrap();
        assert_eq!(t.others.len(), 1);
        let other = String::from_utf8(at(&b).bytes(&b, "mail", N, t.others[0].stamp).unwrap()).unwrap();
        let mut both = [first, other];
        both.sort();
        assert_eq!(both, ["one from a", "one from b"]);
        sent(&mut b);
        a.sync().unwrap();
        let (first, t) = read(&a).unwrap();
        assert_eq!(t.others.len(), 1, "beside each other on every device");
        // the person lets the other go: only that one
        at(&a).remove("mail", N, t.others[0].stamp).unwrap();
        assert_eq!(read(&a).map(|(x, t)| (x, t.others.len())), Some((first.clone(), 0)));
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!(read(&b).map(|(x, t)| (x, t.others.len())), Some((first, 0)));
    }

    // every text of the name there is, as the person opens each
    fn texts(c: &Client) -> std::collections::BTreeMap<String, Stamp> {
        let Some((first, t)) = read(c) else { return Default::default() };
        let open = |s| String::from_utf8(at(c).bytes(c, "mail", N, s).unwrap()).unwrap();
        t.others.iter().map(|o| (open(o.stamp), o.stamp)).chain([(first, t.stamp)]).collect()
    }

    fn written(c: &Client) -> Vec<String> {
        texts(c).into_keys().collect()
    }

    // One device leaves two copies of one text beside another's. Either is let
    // go, while the other device takes in what is new: only that one goes
    #[test]
    fn one_of_two_copies_of_one_device_is_let_go_and_the_other_stays() {
        for round in 0..20 {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, mut b) = two_devices(tmp.path());
            save(&a, "first", None).unwrap();
            sent(&mut a);
            b.sync().unwrap();
            let on = b.heads_of(N)[0].id;
            for text in ["b one", "b two"] {
                b.put_on(N, text.as_bytes(), Some(on)).unwrap();
            }
            b.save().unwrap();
            b.sync().unwrap();
            let s = read(&a).unwrap().1.stamp;
            save(&a, "from a", Some(s)).unwrap();
            sent(&mut a);
            a.sync().unwrap();
            assert_eq!(written(&a), ["b one", "b two", "from a"]);
            let (goes, stays) = if round % 2 == 0 { ("b one", "b two") } else { ("b two", "b one") };
            at(&a).remove("mail", N, texts(&a)[goes]).unwrap();
            std::thread::scope(|s| {
                s.spawn(|| b.sync().unwrap());
                sent(&mut a);
            });
            b.sync().unwrap();
            a.sync().unwrap();
            assert_eq!((written(&a), written(&b)), (vec![stays.to_string(), "from a".into()], vec![stays.to_string(), "from a".into()]), "round {round}");
        }
    }

    #[test]
    fn a_folder_that_cannot_all_be_looked_at_is_not_taken_for_all_there_is() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        assert_eq!(f.waiting_seen(Some(a.ring())), (vec![], true), "no folder yet");
        save(&a, "one", None).unwrap();
        let seen = || { let (w, whole) = f.waiting_seen(Some(a.ring())); (w.len(), whole) };
        assert_eq!(seen(), (1, true));
        let folder = a.dir().join(FOLDER);
        // nor is one set aside a save
        let damaged = folder.join("ab".repeat(16));
        kept::set_aside(&damaged, b"damaged").unwrap();
        assert!(folder.join("tmp").is_dir());
        assert_eq!(seen(), (1, true), "nor what setting it aside leaves there");
        std::fs::write(&damaged, b"damaged").unwrap();
        assert_eq!(seen(), (1, false));
        std::fs::remove_file(&damaged).unwrap();
        std::fs::create_dir(&damaged).unwrap();
        assert_eq!(seen(), (1, false), "it cannot be read");
        std::fs::remove_dir(&damaged).unwrap();
        std::fs::rename(&folder, tmp.path().join("away")).unwrap();
        std::fs::write(&folder, b"no folder").unwrap();
        f.look_again();
        assert_eq!(seen(), (0, false), "it cannot be listed");
    }

    // Both let go before storage hears of either: both go, and the third stays
    #[test]
    fn two_copies_let_go_at_once_take_no_third() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        save(&a, "first", None).unwrap();
        sent(&mut a);
        let on = a.heads_of(N)[0].id;
        for text in ["one", "two", "three"] {
            a.put_on(N, text.as_bytes(), Some(on)).unwrap();
        }
        a.save().unwrap();
        let all = texts(&a);
        assert_eq!(all.len(), 3);
        for goes in ["one", "two"] {
            at(&a).remove("mail", N, all[goes]).unwrap();
        }
        sent(&mut a);
        assert_eq!(written(&a), ["three"]);
    }

    #[test]
    fn a_removal_outlives_a_restart_and_never_takes_a_text_it_did_not_see() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        save(&a, "sent soon", None).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        let (sa, sb) = (read(&a).unwrap().1.stamp, read(&b).unwrap().1.stamp);
        at(&a).remove("mail", N, sa).unwrap();
        assert_eq!(read(&a), None);
        // the app quits before storage hears of it: the file says it
        let again = Folder::new(a.dir());
        assert_eq!(again.read(&a, "mail", N).unwrap(), None);
        // the phone, which had not heard, typed on
        save(&b, "sent soon, and more", Some(sb)).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        sent(&mut b);
        a.sync().unwrap();
        assert_eq!(read(&a).unwrap().0, "sent soon, and more", "seen again rather than lost");
        // let go by whoever sees it now, it is gone everywhere
        let s = read(&a).unwrap().1.stamp;
        at(&a).remove("mail", N, s).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!((read(&a), read(&b)), (None, None));
    }

    // A file let go and the same one saved again before storage hears of
    // either: the removal names the version it was asked for, and the save made
    // after it is another. For a first version and for a later one, saved on
    // nothing, on what was let go, and on an older text of this device
    #[test]
    fn the_same_file_saved_again_after_a_waiting_removal_stays() {
        for (later, crash) in [(false, false), (true, false), (false, true), (true, true)] {
            for on in ["nothing", "the removed", "an older"] {
                let tmp = tempfile::tempdir().unwrap();
                let (mut a, mut b) = two_devices(tmp.path());
                let mut typed = save(&a, "one", None).unwrap();
                sent(&mut a);
                let old = read(&a).unwrap().1.stamp;
                if later {
                    save(&a, "the same", Some(old)).unwrap();
                    sent(&mut a);
                } else {
                    typed = old;
                }
                b.sync().unwrap();
                let (text, t) = read(&a).unwrap();
                at(&a).remove("mail", N, t.stamp).unwrap();
                assert_eq!(read(&a), None);
                let on = match on {
                    "nothing" => None,
                    "the removed" => Some(t.stamp),
                    _ => Some(if later { old } else { typed }),
                };
                save(&a, &text, on).unwrap();
                assert_eq!(read(&a).unwrap().0, text);
                if crash {
                    // given to storage, and again: the app ended before it was
                    // noted here
                    let file = a.dir().join(file_of(N));
                    let note = std::fs::read(&file).unwrap();
                    at(&a).give(&mut a, true);
                    std::fs::write(&file, note).unwrap();
                    at(&a).look_again();
                }
                sent(&mut a);
                b.sync().unwrap();
                for (c, who) in [(&a, "here"), (&b, "on the other device")] {
                    let (got, t2) = read(c).unwrap_or_else(|| panic!("{who}: the file went (later {later}, on {on:?})"));
                    assert_eq!((got.as_str(), t2.others.len()), (text.as_str(), 0), "{who}: later {later}, on {on:?}");
                    assert_ne!(t2.stamp, t.stamp, "another version");
                }
            }
        }
    }

    // The very bytes of another version there is, typed on the same one: a
    // save of its own, seen beside what stands, whoever made the other and
    // whether it still holds the name or was replaced. Given twice, as after
    // a crash before it was noted here, it is still one version
    #[test]
    fn the_bytes_of_another_version_are_a_save_of_their_own() {
        for by_other in [false, true] {
            for replaced in [false, true] {
                for crash in [false, true] {
                    let case = format!("by the other device {by_other}, replaced {replaced}, crash {crash}");
                    let tmp = tempfile::tempdir().unwrap();
                    let (mut a, mut b) = two_devices(tmp.path());
                    save(&a, "one", None).unwrap();
                    sent(&mut a);
                    b.sync().unwrap();
                    let on = read(&a).unwrap().1.stamp;
                    let maker = if by_other { &mut b } else { &mut a };
                    let mut s = save(maker, "the same", Some(on)).unwrap();
                    sent(maker);
                    if replaced {
                        s = save(maker, "newer", Some(s)).unwrap();
                        sent(maker);
                    }
                    let _ = s;
                    a.sync().unwrap();
                    let before = a.versions_of(N);
                    // a window that still shows the first text
                    save(&a, "the same", Some(on)).unwrap();
                    if crash {
                        let file = a.dir().join(file_of(N));
                        let note = std::fs::read(&file).unwrap();
                        at(&a).give(&mut a, true);
                        std::fs::write(&file, note).unwrap();
                        at(&a).look_again();
                    }
                    sent(&mut a);
                    b.sync().unwrap();
                    let new: Vec<_> = a.versions_of(N).into_iter().filter(|v| before.iter().all(|w| w.id != v.id)).collect();
                    assert_eq!(new.len(), 1, "one version of its own: {case}");
                    for c in [&a, &b] {
                        let heads: Vec<VersionId> = c.heads_of(N).iter().map(|v| v.id).collect();
                        assert!(heads.len() == 2 && heads.contains(&new[0].id), "beside the other: {case}");
                        assert!(written(c).contains(&"the same".to_string()), "{case}");
                    }
                }
            }
        }
    }

    // The same for a record: let go, it is not there for the next change,
    // which may make the very same bytes again (an Undo)
    #[test]
    fn a_record_let_go_is_not_there_and_the_same_one_made_again_stays() {
        const R: &str = "photos/marks";
        for later in [false, true] {
            // another device's copy beside it, which was not let go, stays joined in
            for copy in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let (mut a, mut b) = two_devices(tmp.path());
                change(&a, "one", "");
                sent(&mut a);
                if later {
                    change(&a, "two", "");
                    sent(&mut a);
                }
                b.sync().unwrap();
                let f = at(&a);
                let t = f.read(&a, "photos", R).unwrap().unwrap();
                if copy {
                    b.put_on(R, b"phone", None).unwrap();
                    b.sync().unwrap();
                    a.sync().unwrap();
                }
                f.remove("photos", R, t.stamp).unwrap();
                assert_eq!(record(&a).as_deref(), copy.then_some("phone"), "let go (later {later})");
                let again = String::from_utf8(t.bytes).unwrap();
                let whole = if copy { format!("{again} phone") } else { again.clone() };
                let made = at(&a).update(|| Ok(&a), "photos", R, How::Record, &Rules::joined(join), &mut None, |_| Ok(Some(whole.clone().into_bytes())), |_| false).unwrap();
                assert_eq!(made.unwrap().to_vec(), whole.as_bytes());
                assert_eq!(record(&a).as_ref(), Some(&whole));
                assert!(f.waits(None), "nothing sent yet");
                sent(&mut a);
                b.sync().unwrap();
                assert_eq!((record(&a), record(&b)), (Some(whole.clone()), Some(whole)), "later {later}, copy {copy}");
                for c in [&a, &b] {
                    let v = c.heads_of(R);
                    assert_eq!(v.len(), 1);
                    assert_ne!(Some(v[0].id), t.stamp.base, "another version");
                }
            }
        }
    }

    #[test]
    fn removing_what_was_sent_leaves_a_newer_text() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let first = save(&a, "first", None).unwrap();
        let second = save(&a, "first and second", Some(first)).unwrap();
        at(&a).remove("mail", N, first).unwrap();
        assert_eq!(read(&a).unwrap().0, "first and second");
        at(&a).remove("mail", N, second).unwrap();
        assert_eq!(read(&a), None);
    }

    #[test]
    fn a_second_window_is_told_and_overwrites_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let s = save(&a, "one", None).unwrap();
        save(&a, "one two", Some(s)).unwrap();
        assert_eq!(save(&a, "one 2", Some(s)), Err(NotSaved::Changed));
        assert_eq!(save(&a, "new", None), Err(NotSaved::Changed));
        assert_eq!(read(&a).unwrap().0, "one two");
    }

    #[test]
    fn an_app_has_its_own_names_and_a_bound() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = Folder { most: (64 << 20, 1000), ..Folder::new(a.dir()) };
        for name in ["photos/1", "mail", "mail/", "mailbox/1", "mail/../photos/1", "", "/mail/1", ".commonty/apps", ".commonty/photos/1", ".commonty/mail", ".commonty/mailbox/1", ".commonty/mail/../apps", ".commonty/.commonty/mail/1"] {
            assert!(matches!(f.save("mail", name, b"x", None), Err(NotSaved::Refused(_))), "{name}");
            assert!(f.read(&a, "mail", name).is_err() && f.remove("mail", name, Stamp { at: 0, base: None }).is_err(), "{name}");
        }
        let hidden = ".commonty/mail/1";
        f.save("mail", hidden, b"x", None).unwrap();
        let kept = f.read(&a, "mail", hidden).unwrap().expect("its folder that Files does not show is its own too");
        assert_eq!(kept.bytes, b"x");
        assert!(f.read(&a, "pages", hidden).is_err(), "and no other app's");
        f.remove("mail", hidden, kept.stamp).unwrap();
        assert_eq!(f.save("mail", N, &vec![0; MOST_BYTES + 1], None), Err(NotSaved::TooLarge));
        let big = vec![7; 1 << 20];
        for i in 0..64 {
            f.save("mail", &format!("mail/drafts/{i}"), &big, None).unwrap();
        }
        assert_eq!(f.save("mail", "mail/drafts/more", b"x", None), Err(NotSaved::TooMuchWaiting));
        assert_eq!(f.waiting(None).len(), 64, "nothing dropped for it");
        assert!(f.save("pages", "pages/1", b"x", None).is_ok(), "another app's bound is its own");
        assert!(f.save("pages", ".commonty/pages/1", b"x", None).is_ok(), "the app's hidden folder is its own too");
    }

    // a round that has no time left when its list is made
    #[test]
    fn however_much_waits_it_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = Folder { round: Duration::ZERO, ..Folder::new(a.dir()) };
        for i in 0..3 {
            f.save("mail", &format!("mail/drafts/{i}"), b"typed", None).unwrap();
        }
        assert_eq!(f.give(&mut a, true), 3);
        assert_eq!(a.get("mail/drafts/2").unwrap(), b"typed");
        assert!(!f.waits(None));
    }

    #[test]
    fn a_round_without_time_gives_the_oldest_first() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = Folder { round: Duration::ZERO, ..Folder::new(a.dir()) };
        let names: Vec<String> = (0..5).map(|i| format!("mail/drafts/{}", 9 - i)).collect();
        for name in &names {
            let before = now_ms();
            f.save("mail", name, b"typed", None).unwrap();
            while now_ms() == before {
                std::thread::yield_now();
            }
        }
        for name in &names {
            let round = f.give_round(&mut a, |_| true);
            assert_eq!(round.0.iter().map(|(_, n, _)| n).collect::<Vec<_>>(), [name]);
            f.given(round, &mut vec![]);
        }
    }

    // the name's file held as a write under way holds it
    #[test]
    fn a_save_waits_for_no_other_name() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = two_devices(dir.path());
        let f = at(&c);
        // another app's text on its way to a slow disk
        let _held = f.busy(&file_of("photos/slow"));
        let (tx, saved) = std::sync::mpsc::channel();
        let g = f.clone();
        std::thread::spawn(move || tx.send(g.save("mail", N, b"typed", None)));
        // a backstop, not a measure
        saved.recv_timeout(Duration::from_secs(20)).expect("it waited for another app's file").unwrap();
    }

    #[test]
    fn removals_wait_within_the_bound_too() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = two_devices(dir.path());
        // the bound itself is 100,000: a file each
        const MOST: usize = 1000;
        let f = Folder { most: (MOST_WAITING_BYTES, MOST), ..Folder::new(c.dir()) };
        let of = |seq| Stamp { at: 0, base: Some(VersionId { device: 1, seq }) };
        for i in 0..MOST {
            f.remove("mail", &format!("mail/{i}"), of(1)).unwrap();
        }
        assert_eq!(f.remove("mail", "mail/more", of(1)), Err(NotSaved::TooMuchWaiting));
        // one name's list of what to let go ends too
        for seq in 2..=MOST as u64 {
            f.remove("mail", "mail/1", of(seq)).unwrap();
        }
        assert_eq!(f.remove("mail", "mail/1", of(1 << 20)), Err(NotSaved::TooMuchWaiting));
        f.remove("photos", "photos/1", of(1)).unwrap();
    }

    // the folder of a device set up again (account.rs) takes the first one's name
    #[test]
    fn another_folder_under_the_name_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = two_devices(dir.path());
        save(&a, "on the laptop", None).unwrap();
        std::fs::remove_dir_all(a.dir().join(FOLDER)).unwrap();
        assert_eq!(at(&a).waiting(None).len(), 1, "as it was known");
        at(&a).look_again();
        assert!(at(&a).waiting(None).is_empty());
        save(&a, "another", None).unwrap();
        assert_eq!(at(&a).waiting(None).len(), 1);
    }

    // what is typed on an older text is never taken for the newest
    #[test]
    fn no_two_texts_of_a_name_have_one_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let mut s = save(&a, "0", None).unwrap();
        for i in 1..=1000 {
            let next = save(&a, &i.to_string(), Some(s)).unwrap();
            assert!(next.at > s.at, "{i}");
            assert_eq!(save(&a, "typed on the one before", Some(s)), Err(NotSaved::Changed), "{i}");
            s = next;
        }
        assert_eq!(read(&a).unwrap().0, "1000");
        // the clock was an hour ahead, and is set right
        let f = at(&a);
        let k = f.kept(&file_of(N)).unwrap().unwrap();
        f.write(&file_of(N), &Kept { at: k.at + 3_600_000, ..k }).unwrap();
        let ahead = save(&a, "ahead", Some(Stamp { at: s.at + 3_600_000, ..s })).unwrap();
        // let go, and nothing of it left on the disk
        f.remove("mail", N, ahead).unwrap();
        sent(&mut a);
        assert!(f.kept(&file_of(N)).unwrap().is_none());
        assert!(save(&a, "new", None).unwrap().at > ahead.at);
        assert_eq!(save(&a, "typed on the one let go", Some(ahead)), Err(NotSaved::Changed));
    }

    #[test]
    fn typing_never_waits_and_what_is_typed_meanwhile_is_one_write() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let first = f.save("mail", N, b"0", None).unwrap();
        let disk = f.busy(&file_of(N));
        let (mut on, mut told) = (first, vec![]);
        for i in 1..=100 {
            let (stamp, t) = f.later("mail", N, format!("typed {i}").into_bytes(), Some(on)).unwrap();
            (on, _) = (stamp, told.push(t));
        }
        // a hundred texts are taken with the disk held: none waited for it,
        // and none says it is kept
        assert!(told.iter().all(|t| t.try_recv().is_err()));
        assert_eq!(f.kept(&file_of(N)).unwrap().unwrap().at, first.at);
        // a second window, typed on what the first had: told at once
        assert_eq!(f.later("mail", N, b"other".to_vec(), Some(first)).map(|t| t.0), Err(NotSaved::Changed));
        drop(disk);
        assert!(told.iter().all(|t| t.recv().unwrap().is_ok()));
        let k = f.kept(&file_of(N)).unwrap().unwrap();
        assert_eq!((k.at, read(&a).unwrap().0.as_str()), (on.at, "typed 100"));
        // typed on, at once: no pace to wait for
        f.save("mail", N, b"typed, last", Some(on)).unwrap();
        assert_eq!(read(&a).unwrap().0, "typed, last");
        assert!(guard(&f.state).turns.is_empty(), "nothing is remembered of a name at rest");
    }

    #[test]
    fn a_text_not_written_is_told_and_the_next_goes_on_from_the_last_that_was() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let s = save(&a, "kept", None).unwrap();
        // no temporary file can be made: the disk refuses
        std::fs::remove_dir_all(a.dir().join("tmp")).unwrap();
        std::fs::write(a.dir().join("tmp"), b"").unwrap();
        let (lost, told) = f.later("mail", N, b"kept, and".to_vec(), Some(s)).unwrap();
        assert!(matches!(told.recv().unwrap(), Err(NotSaved::Refused(_))));
        assert_eq!(read(&a).unwrap().0, "kept");
        std::fs::remove_file(a.dir().join("tmp")).unwrap();
        // the window typed on, knowing only its own last stamp
        save(&a, "kept, and more", Some(lost)).unwrap();
        assert_eq!(read(&a).unwrap().0, "kept, and more");
    }

    #[test]
    fn settling_writes_what_waits() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let disk = f.busy(&file_of(N));
        let (_, told) = f.later("mail", N, b"typed".to_vec(), None).unwrap();
        assert!(!f.settle(Duration::from_millis(50)), "the disk has not answered");
        drop(disk);
        assert!(f.settle(Duration::from_secs(10)));
        assert!(told.try_recv().unwrap().is_ok());
    }

    #[test]
    fn what_grows_is_sent_once_and_never_changed_after() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let f = at(&a);
        let name = |n: u32| format!(".commonty/pages/d/u/1/{n}");
        let grow = |n, text: &str, on| f.grow("pages", &name(n), text.as_bytes().to_vec(), on).and_then(|(s, t)| t.recv().unwrap().map(|_| s));
        let s = grow(1, "one", None).unwrap();
        let s = grow(1, "one two", Some(s)).unwrap();
        f.give(&mut a, true);
        assert_eq!(grow(1, "one two three", Some(s)), Err(NotSaved::Sent), "in storage");
        assert_eq!(grow(1, "again", None), Err(NotSaved::Sent), "its name is not used twice");
        a.sync().unwrap();
        f.give(&mut a, true);
        assert_eq!(f.waiting(None), []);
        assert_eq!(std::fs::read_dir(a.dir().join(FOLDER)).unwrap().count(), 0, "nothing stays behind of a name used once");
        assert_eq!(grow(1, "one two three", Some(s)), Err(NotSaved::Sent), "on the boxes");
        grow(2, "three", None).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!((b.get(&name(1)).unwrap(), b.get(&name(2)).unwrap()), (b"one two".to_vec(), b"three".to_vec()));
        assert_eq!(b.versions_of(&name(1)).len(), 1);
    }

    #[test]
    fn an_apps_names_are_those_with_a_text() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let f = at(&a);
        let names = |c: &Client| at(c).names(c, "mail", "mail/drafts/").unwrap().into_iter().map(|n| n["mail/drafts/".len()..].to_string()).collect::<Vec<_>>();
        for n in ["sent", "gone"] {
            f.save("mail", &format!("mail/drafts/{n}"), b"x", None).unwrap();
        }
        f.save("mail", "mail/other", b"x", None).unwrap();
        sent(&mut a);
        f.save("mail", "mail/drafts/waits", b"x", None).unwrap();
        let s = f.read(&a, "mail", "mail/drafts/gone").unwrap().unwrap().stamp;
        f.remove("mail", "mail/drafts/gone", s).unwrap();
        assert_eq!(names(&a), ["sent", "waits"]);
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!(names(&b), ["sent", "waits"]);
        assert!(f.names(&a, "mail", "photos/").is_err() && f.names(&a, "mail", "").is_err());
        // a file beside the hidden folder is the app's; one that only begins alike, or in plain sight, is not
        assert!(under("pages", ".commonty/pages-prefs") && !under("pages", ".commonty/pagesx") && !under("pages", "pages-prefs"));
    }

    // a record of words, joined as sets with what each side took off gone
    fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
        let words = |b: &[u8]| -> Option<BTreeSet<String>> { Some(std::str::from_utf8(b).ok()?.split_whitespace().map(String::from).collect()) };
        let (base, a, b) = (words(base.unwrap_or_default())?, words(a)?, words(b)?);
        let kept = a.union(&b).filter(|w| !base.contains(*w) || (a.contains(*w) && b.contains(*w)));
        Some(kept.cloned().collect::<Vec<_>>().join(" ").into_bytes())
    }

    fn change(c: &Client, on: &str, off: &str) -> String {
        let now = at(c)
            .update(|| Ok(c), "photos", "photos/marks", How::Record, &Rules::joined(join), &mut None, |was| {
                let now = String::from_utf8(was.cloned().unwrap_or_default()).unwrap();
                let mut all: BTreeSet<&str> = now.split_whitespace().filter(|w| *w != off).collect();
                all.extend(Some(on).filter(|w| !w.is_empty()));
                Ok(Some(all.into_iter().collect::<Vec<_>>().join(" ").into_bytes()).filter(|new| Some(new) != was))
            }, |_| false)
            .unwrap();
        String::from_utf8(now.unwrap().to_vec()).unwrap()
    }

    fn record(c: &Client) -> Option<String> {
        let now = at(c).update(|| Ok(c), "photos", "photos/marks", How::Record, &Rules::joined(join), &mut None, |_| Ok(None), |_| false).unwrap();
        now.map(|b| String::from_utf8(b.to_vec()).unwrap())
    }

    #[test]
    fn a_record_changed_here_is_joined_with_what_others_changed_meanwhile() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        change(&a, "one", "");
        assert_eq!(change(&a, "two", ""), "one two", "each change is on the last");
        sent(&mut a);
        b.sync().unwrap();
        // both change it, neither having heard of the other
        assert_eq!(change(&b, "phone", "one"), "phone two");
        sent(&mut b);
        assert_eq!(change(&a, "laptop", ""), "laptop one two");
        a.sync().unwrap();
        // the phone's is here, the laptop's still waits: seen joined, and changed so
        assert_eq!(change(&a, "", ""), "laptop phone two");
        assert_eq!(change(&a, "more", "two"), "laptop more phone");
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!((change(&a, "", ""), change(&b, "", "")), ("laptop more phone".into(), "laptop more phone".into()));
        assert_eq!(b.heads_of("photos/marks").len(), 1, "no copy is left beside it");
        // given to storage without having heard: a copy beside it, joined by whoever reads
        change(&a, "x", "");
        change(&b, "y", "");
        sent(&mut a);
        sent(&mut b);
        a.sync().unwrap();
        assert_eq!(change(&a, "", "phone"), "laptop more x y");
        sent(&mut a);
        b.sync().unwrap();
        assert_eq!(change(&b, "", ""), "laptop more x y");
    }

    // Changed again from what was read joined, the other's version on no disk
    // here: in the place of all it was read from, given to storage meanwhile or
    // not, and beside what nobody here has seen
    #[test]
    fn a_change_made_from_what_waits_and_anothers_goes_over_both() {
        for (given, unseen) in [(false, false), (true, false), (false, true), (true, true)] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, mut b) = two_devices(tmp.path());
            change(&a, "one", "");
            change(&a, "two", "");
            sent(&mut a);
            b.sync().unwrap();
            change(&a, "laptop", "");
            change(&b, "phone", "one");
            sent(&mut b);
            a.sync().unwrap();
            assert_eq!(record(&a).unwrap(), "laptop phone two");
            let waits = at(&a).heads(Some("photos"))[0].1.at;
            let seen = Mark { at: waits, on: a.heads_of("photos/marks").iter().map(|v| v.id).collect() };
            assert_eq!(Mark::of(&seen.to_string()), Some(seen.clone()));
            if given { at(&a).give(&mut a, true); }
            if unseen {
                change(&b, "new", "");
                sent(&mut b);
                a.sync().unwrap();
            }
            // the phone's word taken off, then one more
            let next = at(&a).goes_on(|| Ok(&a), "photos", "photos/marks", How::Record, &seen, b"laptop two").unwrap().expect("made from it");
            assert!(at(&a).goes_on(|| Ok(&a), "photos", "photos/marks", How::Record, &seen, b"old").unwrap().is_none(), "an older one than waits");
            at(&a).goes_on(|| Ok(&a), "photos", "photos/marks", How::Record, &next, b"last laptop two").unwrap().expect("made from the last");
            sent(&mut a);
            b.sync().unwrap();
            let want = if unseen { "laptop last new two" } else { "laptop last two" };
            let words = |c: &Client| { let mut w: Vec<String> = record(c).unwrap().split(' ').map(String::from).collect(); w.sort(); w.join(" ") };
            assert_eq!((words(&b), words(&a)), (want.into(), want.into()), "given {given}, unseen {unseen}");
        }
    }

    const M: &str = "photos/marks";

    // Given to a storage that never sent it, and this device is set up again:
    // the text waits once more, and still says what it took the place of.
    // Either of the two texts can have the name in storage, by the devices'
    // numbers, which are drawn: gone through until both were seen
    #[test]
    fn a_text_that_waits_again_keeps_out_what_was_taken_out() {
        let mut seen = BTreeSet::new();
        for _ in 0..64 {
            seen.insert(waits_again());
            if seen.len() == 2 {
                return;
            }
        }
        panic!("one of the two texts always had the name");
    }

    // whether the phone's text had the name
    fn waits_again() -> bool {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        change(&a, "house", "");
        sent(&mut a);
        b.sync().unwrap();
        let v = b.heads_of(M)[0].id;
        change(&a, "dog", "");
        at(&a).give(&mut a, true);
        let theirs = b.put_on(M, b"house tree", Some(v)).unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
        let named = a.heads_of(M)[0].id == theirs;
        assert_eq!(change(&a, "", "tree"), "dog house");
        at(&a).give(&mut a, true);
        wait_again(a.dir()).unwrap();
        // the phone stands for the storage that takes the other's place
        give_left(a.dir(), &at(&b), &mut b).unwrap();
        assert_eq!(record(&b).as_deref(), Some("dog house"), "the phone's had the name: {named}");
        assert_eq!(b.heads_of(M).len(), 1);
        named
    }

    // Two devices saved the same text, the person let the other's copy go, and
    // this device is set up again before the boxes have its own: the storage
    // it gets knows the other's alone. `more`: that one was typed on, and what
    // it became was let go. `given`: this device's storage had the text already
    fn the_same_text_twice(given: bool, more: bool) {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let first = save(&a, "first", None).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        let on = b.heads_of(N)[0].id;
        let mut theirs = b.put_on(N, b"same", Some(on)).unwrap();
        if more {
            theirs = b.put_on(N, b"same, and more", Some(theirs)).unwrap();
        }
        b.sync().unwrap();
        save(&a, "same", Some(first)).unwrap();
        a.sync().unwrap();
        at(&a).remove("mail", N, Stamp::stored(theirs)).unwrap();
        assert_eq!(written(&a), ["same"]);
        if given {
            at(&a).give(&mut a, true);
            assert_eq!(written(&a), ["same"]);
        }
        wait_again(a.dir()).unwrap();
        let left = at(&a).kept(&file_of(N)).unwrap().unwrap();
        assert_eq!((left.kind, left.gone), (Kind::Text, vec![theirs]));
        // the phone stands for the storage that takes the other's place
        give_left(a.dir(), &at(&b), &mut b).unwrap();
        assert_eq!(written(&b), ["same"]);
        assert_eq!(b.heads_of(N).len(), 1);
    }

    #[test]
    fn a_text_that_waits_is_not_let_go_with_a_copy_that_says_the_same() {
        the_same_text_twice(false, false);
    }

    #[test]
    fn a_text_given_is_not_let_go_with_a_copy_that_says_the_same() {
        the_same_text_twice(true, false);
    }

    #[test]
    fn a_text_is_not_let_go_with_what_a_copy_of_it_became() {
        the_same_text_twice(false, true);
        the_same_text_twice(true, true);
    }

    // What a sent text took the place of is no list that grows with each save
    #[test]
    fn what_a_sent_text_replaced_is_not_carried_into_the_next() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        change(&a, "house", "");
        sent(&mut a);
        b.sync().unwrap();
        let v = b.heads_of(M)[0].id;
        change(&a, "dog", "");
        at(&a).give(&mut a, true);
        b.put_on(M, b"house tree", Some(v)).unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
        change(&a, "", "tree");
        for w in ["x", "y", "z"] {
            change(&a, w, "");
            sent(&mut a);
            assert_eq!(at(&a).kept(&file_of(M)).unwrap().map(|k| k.gone), Some(vec![]));
        }
    }

    #[test]
    fn a_change_to_a_record_removed_elsewhere_brings_nothing_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let f = at(&a);
        change(&a, "one", "");
        sent(&mut a);
        b.sync().unwrap();
        change(&a, "two", "");
        b.delete("photos/marks").unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
        assert_eq!(f.read(&a, "photos", "photos/marks").unwrap(), None);
        assert!(f.names(&a, "photos", "photos/").unwrap().is_empty());
        sent(&mut a);
        assert!(a.heads_of("photos/marks").is_empty() && !f.waits(None));
        // changed again after, it goes on from the last there was (merged.rs)
        assert_eq!(change(&a, "three", ""), "one three");
        sent(&mut a);
        assert_eq!(a.heads_of("photos/marks").len(), 1);
    }

    // A person's change, still waiting here when the removal comes: it is not
    // dropped, also with one an app made by itself before or after it
    #[test]
    fn a_persons_change_to_a_record_removed_elsewhere_stands() {
        const R: &str = "photos/marks";
        for apps in [None, Some(false), Some(true)] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, mut b) = two_devices(tmp.path());
            let f = at(&a);
            change(&a, "one", "");
            sent(&mut a);
            b.sync().unwrap();
            if apps == Some(false) { change(&a, "app", ""); }
            f.update(|| Ok(&a), "photos", R, How::Typed, &Rules::joined(join), &mut None, |was| Ok(Some([was.unwrap(), &b" mine"[..]].concat())), |_| false).unwrap();
            if apps == Some(true) { change(&a, "app", ""); }
            b.delete(R).unwrap();
            b.sync().unwrap();
            a.sync().unwrap();
            let there = f.names(&a, "photos", "photos/").unwrap();
            assert_eq!(there.into_iter().collect::<Vec<_>>(), [R], "{apps:?}");
            sent(&mut a);
            b.sync().unwrap();
            for c in [&a, &b] {
                let text = String::from_utf8(c.get(R).unwrap()).unwrap();
                assert!(text.contains("mine") && text.contains("one"), "{apps:?}: {text}");
                assert_eq!(merged::outlived(c, "photos/").len(), 1, "{apps:?}");
            }
        }
    }

    #[test]
    fn a_thousand_names_are_given_in_rounds_and_all_arrive() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = at(&a);
        for i in 0..1000 {
            f.save("mail", &format!("mail/n/{i}"), b"x", None).unwrap();
        }
        let round = f.give_round(&mut a, |_| true);
        assert!(!round.0.is_empty());
        // a name in a round is not taken for stored before it is marked so
        assert!(f.heads(None).iter().all(|(_, k)| k.kind == Kind::Text));
        f.given(round, &mut vec![]);
        f.give(&mut a, true);
        assert_eq!(a.list().iter().filter(|l| l.path.starts_with("mail/n/")).count(), 1000);
        assert!(!f.waits(None));
    }

    // Several in a row that found no room: the next goes on from the last text
    // that was written, and is not taken for one from another window
    #[test]
    fn typing_goes_on_after_saves_that_failed_one_after_the_other() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let mut on = f.save("mail", N, b"one", None).unwrap();
        let full = f.faults.get_or_init(Default::default);
        full.full_after(0);
        for text in ["one two", "one two three"] {
            let (stamp, told) = f.later("mail", N, text.into(), Some(on)).unwrap();
            assert_eq!(told.recv().unwrap(), Err(NotSaved::DiskFull));
            on = stamp;
        }
        full.disarm();
        let (_, told) = f.later("mail", N, b"one two three four".to_vec(), Some(on)).unwrap();
        assert_eq!(told.recv().unwrap(), Ok(()));
        assert_eq!(f.read(&a, "mail", N).unwrap().unwrap().bytes, b"one two three four");
    }

    // Storage took three in and the disk has no room as they are marked so, at
    // each step of it: every one not marked may be in storage already, and goes
    // in once, also typed on since
    #[test]
    fn a_full_disk_as_they_are_marked_makes_none_of_them_two() {
        let names = ["mail/drafts/a", "mail/drafts/b", "mail/drafts/c"];
        for typed in [false, true] {
            let mut whole = false;
            for steps in 0.. {
                let tmp = tempfile::tempdir().unwrap();
                let (mut a, _b) = two_devices(tmp.path());
                // time for all three in one round, however slow the disk
                let f = Folder { round: Duration::from_secs(600), ..Folder::new(a.dir()) };
                for n in names {
                    f.save("mail", n, b"one", None).unwrap();
                }
                let round = f.give_round(&mut a, |_| true);
                assert_eq!(round.0.len(), 3);
                let full = f.faults.get_or_init(Default::default);
                full.full_after(steps);
                whole = f.given(round, &mut vec![]);
                full.disarm();
                for n in names {
                    assert!(f.read(&a, "mail", n).unwrap().unwrap().others.is_empty(), "{n} shows twice, full after {steps} steps");
                }
                let text: &[u8] = if typed { b"one two" } else { b"one" };
                for n in names.iter().filter(|_| typed) {
                    let on = f.stamp(&a, "mail", n).unwrap();
                    f.save("mail", n, text, on).unwrap();
                }
                f.give(&mut a, true);
                for n in names {
                    let stand: Vec<_> = a.heads_of(n).iter().map(|v| a.read_version(v).unwrap()).collect();
                    assert_eq!(stand, [text], "{n}, full after {steps} steps, typed on: {typed}");
                }
                if whole {
                    assert!(steps > 6, "each mark was cut");
                    break;
                }
            }
            assert!(whole);
        }
    }

    #[test]
    fn a_save_that_fails_holds_back_no_other() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = at(&a);
        f.save("mail", "mail/drafts/bad", b"bad", None).unwrap();
        f.save("mail", N, b"good", None).unwrap();
        let bad = a.dir().join(file_of("mail/drafts/bad"));
        let mut raw = std::fs::read(&bad).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        std::fs::write(&bad, &raw).unwrap();
        std::fs::write(a.dir().join(FOLDER).join("junk"), b"junk").unwrap();
        assert_eq!(f.give(&mut a, true), 1);
        assert_eq!(a.get(N).unwrap(), b"good");
        assert!(bad.exists(), "the one that cannot be read is left, never deleted");
    }

    // One app's look opens no other's text, and does not vouch for it: the
    // app whose text is damaged still finds it, and one written since whole
    #[test]
    fn a_look_for_one_app_does_not_vouch_for_another_s_text() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        save(&a, "typed", None).unwrap();
        let file = a.dir().join(file_of(N));
        let mut raw = std::fs::read(&file).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        std::fs::write(&file, &raw).unwrap();
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "photos", None), (0, None), "not Photos' to open");
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "mail", None), (1, None));
        assert!(!file.exists());
        save(&a, "typed again", None).unwrap();
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "mail", None), (0, None));
        assert_eq!(read(&a).unwrap().0, "typed again");
    }

    // Another app's name in the clear part, and a key number the account never
    // had, are damage as much as a text that does not open; a number between
    // is a key this device may still learn, and with no name asked for
    // another app's save is only another's
    #[test]
    fn a_damaged_head_is_found_by_the_app_and_the_key_it_names() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let file = a.dir().join(file_of(N));
        let newest = a.ring().current().0;
        let head = |change: &dyn Fn(&mut Kept)| {
            let _ = std::fs::remove_file(&file);
            f.look_again();
            save(&a, "typed", None).unwrap();
            let mut k = Kept::decode(&std::fs::read(&file).unwrap()).unwrap();
            change(&mut k);
            std::fs::write(&file, k.encode()).unwrap();
        };
        head(&|k| k.app = "mbil".into());
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "mail", None), (0, None), "another app's, for all this look knows");
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "mail", Some(N)), (1, None));
        assert!(!file.exists());
        for ring in [Some(a.ring()), None] {
            head(&|k| k.gen = newest + 1);
            assert_eq!(f.set_aside_damaged(ring, "mail", None), (1, None), "with a ring: {}", ring.is_some());
            assert!(!file.exists());
        }
        // the account moved on, and its new key is not here yet
        let account = a.dir().join(commonty_storage::account::ACCOUNT);
        let was = std::fs::read(&account).unwrap();
        std::fs::write(&account, b"not readable").unwrap();
        head_kept_when_unsure(&f, &a, &file, newest + 1);
        std::fs::write(&account, was).unwrap();
        save(&a, "typed again", None).unwrap();
        assert_eq!(read(&a).unwrap().0, "typed again");
    }

    // what number the account is at is not known: nothing is set aside for it
    fn head_kept_when_unsure(f: &Folder, a: &Client, file: &Path, gen: u64) {
        let k = Kept { kind: Kind::Text, gen, sealed: b"sealed".to_vec(), at: 1, size: 1, ..Kept::none("mail") };
        std::fs::write(file, k.encode()).unwrap();
        assert_eq!(f.set_aside_damaged(Some(a.ring()), "mail", None), (0, None));
        assert!(file.exists());
        std::fs::remove_file(file).unwrap();
    }

    // A save, or the folder of them, that cannot be read at the first look is
    // looked for again at the next: nothing waits for a restart
    #[test]
    fn what_cannot_be_read_at_first_is_found_at_the_next_look() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        save(&a, "typed", None).unwrap();
        at(&a).save("mail", "mail/drafts/2", b"another", None).unwrap();
        let away = tmp.path().join("away");
        for (what, seen) in [(a.dir().join(file_of(N)), 1), (a.dir().join(FOLDER), 0)] {
            // a folder where the file was, a file where the folder was:
            // there, and not readable
            std::fs::rename(&what, &away).unwrap();
            if what.ends_with(FOLDER) { std::fs::write(&what, b"").unwrap() } else { std::fs::create_dir(&what).unwrap() }
            let f = Folder::new(a.dir());
            for _ in 0..2 {
                assert_eq!(f.waiting(None).len(), seen);
            }
            if what.ends_with(FOLDER) { std::fs::remove_file(&what).unwrap() } else { std::fs::remove_dir(&what).unwrap() }
            std::fs::rename(&away, &what).unwrap();
            assert_eq!(f.waiting(None).len(), 2, "{what:?}");
            assert_eq!(f.waiting(None).iter().map(|w| w.bytes).sum::<u64>(), 12, "each counted once");
        }
    }

    // A text given to storage after the list of those on their way was made:
    // its file is looked at again, and the text stays until others heard of it
    #[test]
    fn a_text_nobody_heard_of_stays_whatever_the_list_said() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let first = save(&a, "one", None).unwrap();
        f.give(&mut a, true);
        let listed = f.kept(&file_of(N)).unwrap().unwrap();
        a.sync().unwrap();
        save(&a, "two", Some(first)).unwrap();
        assert!(f.given(f.give_round(&mut a, |_| true), &mut vec![]));
        a.flush().unwrap();
        let k = f.kept(&file_of(N)).unwrap().unwrap();
        assert!(a.on_boxes(N) && !a.heard_of(k.given.unwrap().1), "sent, and nobody was told");
        f.held(&mut guard(&f.state)).insert(&file_of(N), &listed);
        f.give(&mut a, true);
        let k = f.kept(&file_of(N)).unwrap().unwrap();
        assert!(k.kind == Kind::Sent && k.open(a.ring()).unwrap().1 == b"two");
    }

    // The app stops when storage has a text and its file does not say so yet:
    // the text let go then is gone, on every device, and nothing else is
    #[test]
    fn a_text_let_go_after_a_cut_does_not_come_back() {
        for later in [false, true] {
            for typed_on in [false, true] {
                let case = format!("later {later}, typed on by the phone {typed_on}");
                let tmp = tempfile::tempdir().unwrap();
                let (mut a, mut b) = two_devices(tmp.path());
                let mut on = None;
                if later {
                    save(&a, "one", None).unwrap();
                    sent(&mut a);
                    on = Some(read(&a).unwrap().1.stamp);
                }
                let s = save(&a, "let go", on).unwrap();
                // storage has it, and the app ends before its file says so
                drop(at(&a).give_round(&mut a, |_| true));
                assert_eq!(a.heads_of(N).len(), 1);
                a.sync().unwrap();
                b.sync().unwrap();
                if typed_on {
                    let on = read(&b).unwrap().1.stamp;
                    save(&b, "typed on", Some(on)).unwrap();
                    sent(&mut b);
                }
                let f = Folder::new(a.dir());
                f.remove("mail", N, s).unwrap();
                assert_eq!(f.read(&a, "mail", N).unwrap(), None, "{case}");
                assert!(f.names(&a, "mail", "mail/drafts/").unwrap().is_empty(), "{case}");
                a.sync().unwrap();
                f.give(&mut a, true);
                a.sync().unwrap();
                b.sync().unwrap();
                let left = typed_on.then(|| "typed on".to_string());
                assert_eq!(read(&a).map(|t| t.0), left, "{case}");
                assert_eq!(read(&b).map(|t| t.0), left, "{case}");
            }
        }
    }

    // The same cut, and the text is typed over before storage is told: then let
    // go, at once or once that is in storage too, or let go and written anew.
    // The first one comes back in none of them, nor stands beside
    #[test]
    fn a_first_text_typed_over_after_a_cut_does_not_come_back() {
        for later in [false, true] {
            for (stored, again) in [(false, false), (true, false), (false, true)] {
                let case = format!("later {later}, the second in storage {stored}, written anew {again}");
                let tmp = tempfile::tempdir().unwrap();
                let (mut a, mut b) = two_devices(tmp.path());
                let mut on = None;
                if later {
                    save(&a, "one", None).unwrap();
                    sent(&mut a);
                    on = Some(read(&a).unwrap().1.stamp);
                }
                let s = save(&a, "first", on).unwrap();
                drop(at(&a).give_round(&mut a, |_| true));
                at(&a).look_again(); // started again
                a.sync().unwrap();
                b.sync().unwrap();
                // typed in a later second than storage took the first in
                std::thread::sleep(Duration::from_millis(1100));
                let s = save(&a, "first and more", Some(s)).unwrap();
                let shown = read(&a).unwrap();
                assert_eq!((shown.0.as_str(), shown.1.others.len()), ("first and more", 0), "{case}");
                if stored {
                    sent(&mut a);
                    assert_eq!(a.heads_of(N).len(), 1, "one text, not two: {case}");
                }
                at(&a).remove("mail", N, s).unwrap();
                assert_eq!(read(&a), None, "{case}");
                if again {
                    save(&a, "anew", None).unwrap();
                }
                sent(&mut a);
                b.sync().unwrap();
                for c in [&a, &b] {
                    assert_eq!(read(c).map(|(x, t)| (x, t.others.len())), again.then(|| ("anew".to_string(), 0)), "{case}");
                }
            }
        }
    }

    // What the other device typed on the first text is no part of it: it stays
    // beside the text typed over here, and when that is let go
    #[test]
    fn what_another_typed_on_the_first_text_stays_after_a_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let s = save(&a, "first", None).unwrap();
        drop(at(&a).give_round(&mut a, |_| true));
        at(&a).look_again(); // started again
        a.sync().unwrap();
        b.sync().unwrap();
        let on = read(&b).unwrap().1.stamp;
        save(&b, "first, by the phone", Some(on)).unwrap();
        sent(&mut b);
        let s = save(&a, "first and more", Some(s)).unwrap();
        a.sync().unwrap();
        assert_eq!(texts(&a).into_keys().collect::<Vec<_>>(), ["first and more", "first, by the phone"]);
        sent(&mut a);
        assert_eq!(texts(&a).into_keys().collect::<Vec<_>>(), ["first and more", "first, by the phone"]);
        at(&a).remove("mail", N, s).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        for c in [&a, &b] {
            assert_eq!(texts(c).into_keys().collect::<Vec<_>>(), ["first, by the phone"]);
        }
    }

    // A whole file changed while what waits of the name can not go first (here:
    // someone has it in hand): what waited does not undo it
    #[cfg(unix)]
    fn changed_past_what_waits(deleted: bool) {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let (m, name) = (d.saves("mail"), "mail/one");
        let f = m.folder();
        let given = || d.with_client_mut(|c| { f.give(c, true); Ok(()) }).unwrap();
        let s = m.save(name, b"first", None).unwrap();
        if deleted {
            given();
            m.save(name, b"second", Some(s)).unwrap();
        } else {
            // let go after a start: storage is asked what it has of it
            f.look_again();
            m.remove(name, s).unwrap();
        }
        let busy = f.busy(&file_of(name));
        std::thread::scope(|t| {
            let done = t.spawn(|| if deleted { m.delete(name) } else { m.write(name, b"written") });
            let end = Instant::now() + Duration::from_millis(500);
            while !done.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            drop(busy);
            done.join().unwrap().unwrap();
        });
        for _ in 0..2 {
            let now = m.read(name).unwrap().map(|t| (String::from_utf8(t.bytes).unwrap(), t.others.len()));
            assert_eq!(now, (!deleted).then(|| ("written".to_string(), 0)));
            given();
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_waits_of_a_name_does_not_undo_a_later_write() {
        changed_past_what_waits(false);
    }

    #[cfg(unix)]
    #[test]
    fn what_waits_of_a_name_does_not_undo_a_later_delete() {
        changed_past_what_waits(true);
    }

    // With no cut, a version beside the text is not taken for an older one of
    // it, whoever made it: it stays, when that is sent and when it is let go
    #[test]
    fn a_copy_beside_the_text_is_not_taken_for_an_older_one() {
        for typed_over in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, _b) = two_devices(tmp.path());
            let mut s = save(&a, "typed", None).unwrap();
            a.put_on(N, b"the copy", None).unwrap();
            if typed_over {
                s = save(&a, "typed over", Some(s)).unwrap();
            }
            assert_eq!(read(&a).unwrap().1.others.len(), 1);
            sent(&mut a);
            assert_eq!(a.heads_of(N).len(), 2);
            at(&a).remove("mail", N, s).unwrap();
            sent(&mut a);
            assert_eq!(read(&a).unwrap().0, "the copy");
        }
    }

    // The same cut, and a record saved anew right after it was let go: the new
    // one is no version of what was let go
    #[test]
    fn a_record_made_again_after_a_cut_removal_stays() {
        for cut in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, _b) = two_devices(tmp.path());
            let made = |a: &mut Client, to: &str| {
                let (copy, to) = (a.read_copy(), to.as_bytes().to_vec());
                at(&copy).update(|| Ok(&copy), "photos", "photos/marks", How::Record, &Rules::joined(join), &mut None, |_| Ok(Some(to)), |put| put(a)).unwrap();
            };
            let f = at(&a);
            f.save("photos", "photos/marks", b"one", None).unwrap();
            if cut {
                drop(f.give_round(&mut a, |_| true));
                f.look_again(); // started again
            }
            let s = f.read(&a, "photos", "photos/marks").unwrap().unwrap().stamp;
            f.remove("photos", "photos/marks", s).unwrap();
            assert_eq!(record(&a), None, "cut {cut}");
            made(&mut a, "two");
            sent(&mut a);
            assert_eq!(record(&a).as_deref(), Some("two"), "cut {cut}");
        }
    }

    // A whole file waits here, and another device's change of it, or its
    // deletion, comes meanwhile: the one written here is read, both stay
    #[test]
    fn what_comes_while_a_whole_file_waits_stays_beside_it() {
        for deleted in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut a, mut b) = two_devices(tmp.path());
            let write = |a: &Client, text: &str| at(a).write_whole(|| Ok(a), "mail", N, text.as_bytes()).unwrap();
            let reads = |a: &Client| at(a).whole(|| Ok(a), "mail", N).unwrap().3.map(|b| String::from_utf8(b).unwrap());
            write(&a, "first");
            sent(&mut a);
            b.sync().unwrap();
            write(&a, "here");
            match deleted {
                true => b.delete(N).unwrap(),
                false => b.put(N, b"there").map(drop).unwrap(),
            }
            b.sync().unwrap();
            a.sync().unwrap();
            assert_eq!(reads(&a).as_deref(), Some("here"));
            write(&a, "here again");
            assert_eq!(reads(&a).as_deref(), Some("here again"));
            sent(&mut a);
            let mut left: Vec<_> = a.heads_of(N).iter().map(|v| String::from_utf8(a.read_version(v).unwrap()).unwrap()).collect();
            left.sort();
            assert_eq!(left, ["here again", "there"][..if deleted { 1 } else { 2 }]);
        }
    }

    // Another app's file is refused whether storage is free or not
    #[cfg(unix)]
    #[test]
    fn a_name_of_another_app_is_neither_written_nor_deleted() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let theirs = "photos/e/one";
        d.with_client_mut(|c| c.put(theirs, b"theirs").map(drop).map_err(|e| e.to_string())).unwrap();
        let m = d.saves("mail");
        for in_a_sync in [false, true] {
            let _sync = in_a_sync.then(|| crate::testing::hold_client(&d));
            let no = Err("not a name of mail's".to_string());
            for name in [theirs, "photos/e/new", "photos/settings", "mailbox/one"] {
                assert_eq!(m.write(name, b"mine"), no, "{name}, in a sync: {in_a_sync}");
                assert_eq!(m.delete(name), no, "{name}, in a sync: {in_a_sync}");
            }
        }
        assert_eq!(d.saves_waiting(), []);
        assert_eq!(d.with_client(|c| Ok(c.list().into_iter().map(|l| (c.get(&l.name).unwrap(), l.name)).collect::<Vec<_>>())).unwrap(), [(b"theirs".to_vec(), theirs.to_string())]);
    }

    // storage's list is made, then storage takes what waited, then the list
    // is asked to be as it is with what waits
    #[cfg(unix)]
    #[test]
    fn a_file_given_after_the_list_was_made_is_in_it() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let m = d.saves("mail");
        let list = |of: &str| d.with_client(|c| Ok(c.list_under(of).into_iter().map(|l| (l.name, mark(l.version))).collect::<Vec<_>>())).unwrap();
        let give = || d.with_client_mut(|c| Ok(folder(&d.storage_dir()).give(c, true))).unwrap();
        let sync = crate::testing::hold_client(&d);
        m.write("mail/t/new.json", b"new").unwrap();
        m.write("mail/other.json", b"other").unwrap();
        drop(sync);
        let mut all = list("mail/t/");
        assert_eq!(all, []);
        give();
        assert!(!m.waits());
        m.overlay("mail/t/", &mut all).unwrap();
        assert_eq!(all, list("mail/t/"));
        assert_eq!(all.len(), 1);
        // written again: once, by its newest mark
        let sync = crate::testing::hold_client(&d);
        m.write("mail/t/new.json", b"newer").unwrap();
        drop(sync);
        let mut all = list("mail/t/");
        give();
        m.overlay("mail/t/", &mut all).unwrap();
        assert_eq!(all, list("mail/t/"));
        assert_eq!(all.len(), 1);
    }

    // Files written and deleted whole, in every order, some with versions other
    // devices left beside them: what is listed and read while a sync has the
    // storage, and what storage has after, is what it is with the storage free
    #[cfg(unix)]
    #[test]
    fn a_whole_file_is_the_same_with_and_without_a_sync() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let m = d.saves("mail");
        // w: written, d: deleted, c: the first copy deleted by its listed name
        let mut orders = vec![String::new()];
        for _ in 0..3 {
            orders = orders.iter().flat_map(|o| ["", "w", "d", "c"].map(|n| format!("{o}{n}"))).collect::<BTreeSet<_>>().into_iter().collect();
        }
        let all: Vec<(usize, String)> = (0..4).flat_map(|beside| orders.iter().map(move |o| (beside, o.clone()))).collect();
        let name = |with: &str, i: usize| format!("mail/{with}{i:03}/f.txt");
        d.with_client_mut(|c| {
            for (i, (heads, _)) in all.iter().enumerate() {
                for with in ["free", "sync"] {
                    let n = name(with, i);
                    let first = c.put(&n, b"first").unwrap();
                    match heads {
                        0 => c.delete(&n).unwrap(),
                        1 => {}
                        _ => (1..=*heads).for_each(|h| { c.put_on(&n, format!("version {h}").as_bytes(), Some(first)).unwrap(); }),
                    }
                }
            }
            c.save().map_err(|e| e.to_string())
        })
        .unwrap();
        // the names under a file's folder as an app lists them, and what each reads
        let shown = |with: &str, i: usize| -> Vec<(String, String)> {
            let folder = name(with, i).replace("f.txt", "");
            let mut list = d.with_client(|c| Ok(c.list_under(&folder).into_iter().map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect::<Vec<_>>())).unwrap();
            m.overlay(&folder, &mut list).unwrap();
            let read = |n: &str| match m.kept(n).unwrap() {
                Some(kept) => kept,
                None => d.with_client(|c| Ok(c.get(n).ok())).unwrap(),
            };
            let bytes = |n: &str| read(n).map_or("not there".into(), |b| String::from_utf8(b).unwrap());
            // (a second copy's name has its version's number)
            let mut out: Vec<_> = list.iter().map(|(n, _)| (n.contains(" (conflict from ").to_string(), bytes(n))).collect();
            out.sort();
            out.push(("the name".into(), bytes(&name(with, i))));
            out
        };
        let work = |with: &str| -> Vec<Vec<Vec<(String, String)>>> {
            let one = |(i, (_, order)): (usize, &(usize, String))| {
                let done = |(step, what): (usize, char)| {
                    let n = name(with, i);
                    match what {
                        'w' => m.write(&n, format!("written {step}").as_bytes()).unwrap(),
                        // storage says so of one that is not there
                        'd' => drop(m.delete(&n)),
                        _ => {
                            let folder = n.replace("f.txt", "");
                            let mut list = d.with_client(|c| Ok(c.list_under(&folder).into_iter().map(|l| (l.name, String::new())).collect::<Vec<_>>())).unwrap();
                            m.overlay(&folder, &mut list).unwrap();
                            let copy = list.into_iter().map(|l| l.0).filter(|n| n.contains(" (conflict from ")).max_by_key(|n| n.len());
                            copy.into_iter().for_each(|c| m.delete(&c).unwrap());
                        }
                    }
                    shown(with, i)
                };
                order.chars().enumerate().map(done).collect()
            };
            all.iter().enumerate().map(one).collect()
        };
        let free = work("free");
        let sync = crate::testing::hold_client(&d);
        let held = work("sync");
        drop(sync);
        d.with_client_mut(|c| Ok(m.folder().give(c, true))).unwrap();
        let mut other = Vec::new();
        for (i, of) in all.iter().enumerate() {
            if free[i] != held[i] {
                other.push(format!("{of:?}: free {:?}, in a sync {:?}", free[i], held[i]));
            }
            if shown("free", i) != shown("sync", i) {
                other.push(format!("{of:?} after: free {:?}, after a sync {:?}", shown("free", i), shown("sync", i)));
            }
        }
        assert!(other.is_empty(), "{} of {}:\n{}", other.len(), all.len(), other[..other.len().min(12)].join("\n"));
    }

    #[cfg(unix)]
    #[derive(Clone, Debug, PartialEq)]
    struct Words(BTreeSet<String>);
    #[cfg(unix)]
    impl Mergeable for Words {
        fn decode(b: &[u8]) -> Option<Words> {
            Some(Words(std::str::from_utf8(b).ok()?.split_whitespace().map(String::from).collect()))
        }
        fn encode(&self) -> Vec<u8> {
            self.0.iter().cloned().collect::<Vec<_>>().join(" ").into_bytes()
        }
        fn merge(base: Option<&Words>, a: &Words, b: &Words) -> Words {
            let e = |w: Option<&Words>| w.map(Words::encode);
            Words::decode(&join(e(base).as_deref(), &a.encode(), &b.encode()).unwrap()).unwrap()
        }
    }

    #[cfg(unix)]
    fn add(m: &Saves, w: String) -> Arc<Words> {
        let more = |now: Option<&Words>| Ok(Some(Words(now.into_iter().flat_map(|n| n.0.clone()).chain([w]).collect())));
        m.update::<Words>("mail/words", more).unwrap().unwrap()
    }

    // changed here with the client free and not, from beside, from an older
    // version, taken in and deleted, in any order: what is kept in memory is
    // what a read of the files gives
    #[cfg(unix)]
    #[test]
    fn a_record_in_memory_is_always_the_one_on_the_disk() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let (m, name) = (d.saves("mail"), "mail/words");
        let (mut x, mut from_memory) = (7u64, 0);
        for i in 0..400 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            match (x >> 33) % 8 {
                0 | 1 => drop(add(&m, format!("w{i}"))),
                2 => {
                    // a sync has the client: kept beside it
                    let of = Words([format!("k{i}")].into());
                    let rules = Rules::typed();
                    let more = |now: Option<&Words>| Ok(Some(Words(now.unwrap_or(&of).0.union(&of.0).cloned().collect())));
                    m.folder().update(|| d.read_copy(), "mail", name, How::Record, &rules, &mut None, more, |_| false).unwrap();
                }
                3 => drop(d.give_saves()),
                4 => d.with_client_mut(|c| {
                    // another device's, made from any version there was
                    let of = c.versions_of(name);
                    let on = of.get(x as usize % of.len().max(1)).filter(|v| !v.deleted).map(|v| v.id);
                    c.put_on(name, format!("other{i}").as_bytes(), on).map(drop).map_err(|e| e.to_string())
                }).unwrap(),
                5 if x % 5 == 0 => drop(d.with_client_mut(|c| c.delete(name).map(drop).map_err(|e| e.to_string()))),
                _ => {}
            }
            let kept = m.record::<Words>(name).unwrap();
            let read = m.folder().update(|| d.read_copy(), "mail", name, How::Record, &Rules::typed(), &mut None, |_| Ok(None), |_| false).unwrap();
            assert_eq!(kept, read, "after step {i}");
            let again = m.record::<Words>(name).unwrap();
            from_memory += u32::from(kept.zip(again).is_some_and(|(a, b)| Arc::ptr_eq(&a, &b)));
        }
        assert!(from_memory > 300, "read again {} times of 400 with nothing changed", 400 - from_memory);
    }

    #[cfg(unix)]
    #[test]
    fn a_record_is_read_once_and_gone_from_memory_with_the_lock() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let m = d.saves("mail");
        let made = add(&m, "one".into());
        assert!(Arc::ptr_eq(&made, &m.record("mail/words").unwrap().unwrap()), "read back after a change of our own");
        let held = Arc::downgrade(&made);
        drop(made);
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(held.upgrade().is_none(), "still in memory after the lock");
        assert!(m.record::<Words>("mail/words").is_err());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        assert_eq!(m.record::<Words>("mail/words").unwrap().unwrap().0.len(), 1);
    }

    // Everything an app calls, with a sync that has the client and does not
    // come back until it is let: none of it waits
    #[cfg(unix)]
    #[test]
    fn no_call_waits_for_a_sync() {
        crate::example_app::register_mail();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let mine = d.saves("mail");
        std::thread::scope(|s| {
            // channels: a failed check below ends the sync too
            let (away, is_away) = channel();
            let (back, is_back) = channel::<()>();
            let d = &d;
            s.spawn(move || d.with_client_away(|_| {
                away.send(()).unwrap();
                let _ = is_back.recv();
            }).unwrap());
            is_away.recv().unwrap();
            let began = Instant::now();
            let on = mine.save(N, b"Dear", None).unwrap();
            let (on, told) = mine.later(N, b"Dear Ann".to_vec(), Some(on)).unwrap();
            told.recv().unwrap().unwrap();
            assert_eq!(mine.read(N).unwrap().unwrap().bytes, b"Dear Ann");
            mine.update_joined("mail/marks", join, &mut |_| Ok(Some(b"read".to_vec()))).unwrap();
            assert_eq!(mine.update_joined("mail/marks", join, &mut |_| Ok(None)).unwrap().unwrap(), b"read");
            assert_eq!(mine.names("mail/").unwrap().len(), 2);
            mine.remove(N, on).unwrap();
            assert_eq!(mine.read(N).unwrap(), None);
            let took = began.elapsed();
            drop(back);
            assert!(took < Duration::from_millis(2500), "{took:?}");
        });
        // the client is free again: a record goes straight into storage, unless
        // one of it still waits here, which it then joins
        assert_eq!(mine.waiting().len(), 1);
        mine.update_joined("mail/marks", join, &mut |_| Ok(Some(b"read spam".to_vec()))).unwrap();
        mine.update_joined("mail/labels", join, &mut |_| Ok(Some(b"shops".to_vec()))).unwrap();
        assert_eq!(mine.waiting().len(), 1);
        assert_eq!(d.with_client(|c| Ok((c.get("mail/labels").unwrap(), c.get("mail/marks").is_err()))).unwrap(), (b"shops".to_vec(), true));
        assert_eq!(mine.update_joined("mail/marks", join, &mut |_| Ok(None)).unwrap().unwrap(), b"read spam");
        // a delete in storage itself wins over what was saved before it and waits
        let on = mine.save(N, b"Dear", None).unwrap();
        d.with_client_mut(|c| c.delete(N).map_err(|e| e.to_string())).unwrap();
        d.with_client_mut(|c| Ok(mine.folder().give(c, true))).unwrap();
        assert_eq!(mine.read(N).unwrap(), None);
        // but not over one typed after it
        mine.save(N, b"Dear Ann", Some(on)).unwrap();
        assert_eq!(mine.read(N).unwrap().unwrap().bytes, b"Dear Ann");
        d.lock(commonty_app_core::lock::Why::Asked);
    }

    // The child of the test below: types until it is killed, saying after
    // each save what is kept
    #[test]
    fn typist() {
        let Ok(dir) = std::env::var("SAVES_TYPIST") else { return };
        let f = folder(Path::new(&dir));
        let mut on = None;
        let mut i = 0u64;
        loop {
            i += 1;
            on = Some(f.save("mail", N, i.to_string().as_bytes(), on).unwrap());
            println!("\nkept {i}");
        }
    }

    // Killed at any moment: what was said to be kept is there, or a text
    // typed after it, whole
    #[cfg(unix)]
    #[test]
    fn a_kill_at_any_moment_loses_nothing_that_was_kept() {
        use std::io::BufRead;
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        for round in 0..20u64 {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "saves::tests::typist", "--nocapture"])
                .env("SAVES_TYPIST", a.dir())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
            let mut said = 0u64;
            let mut hear = |line: Option<std::io::Result<String>>| {
                if let Some(n) = line.and_then(|l| l.ok()).and_then(|l| l.strip_prefix("kept ").and_then(|n| n.parse().ok())) {
                    said = n;
                }
                said
            };
            while hear(lines.next()) < 1 + round % 5 {}
            std::thread::sleep(Duration::from_micros(round * 137));
            child.kill().unwrap();
            child.wait().unwrap();
            for l in lines {
                hear(Some(l));
            }
            let (text, t) = read(&a).unwrap();
            assert!(text.parse::<u64>().unwrap() >= said, "kept {said}, found {text}");
            at(&a).remove("mail", N, t.stamp).unwrap();
        }
    }

    // Saved again and again while the folder is tidied: each save is in its file
    #[cfg(unix)]
    #[test]
    fn tidying_leaves_a_name_alone_while_it_is_being_saved() {
        let tmp = crate::testing::in_memory();
        let (a, _) = Client::init(tmp.path(), "laptop").unwrap();
        let (f, file) = (at(&a), file_of(N));
        let (gen, sealed) = f.seal(N, 0, None, b"").unwrap();
        let done = Kept { gen, sealed, at: 1, since: 1, ..Kept::none("mail") }.encode();
        // (its folder is there from the first save on)
        f.save("mail", N, b"new", None).unwrap();
        let (over, began) = (std::sync::atomic::AtomicBool::new(false), Instant::now());
        std::thread::scope(|s| {
            s.spawn(|| {
                while !over.load(std::sync::atomic::Ordering::SeqCst) && began.elapsed() < Duration::from_secs(60) {
                    f.look_again();
                    f.waits(None);
                    // the one that saves gets its turn
                    std::thread::sleep(Duration::from_micros(20));
                }
            });
            let there = (0..2000).filter(|_| {
                std::fs::write(a.dir().join(&file), &done).unwrap();
                f.save("mail", N, b"new", None).unwrap();
                a.dir().join(&file).exists()
            });
            let there = there.count();
            over.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(there, 2000);
        });
    }

    // Home's order and which apps are on: kept at once, and there after
    #[cfg(unix)]
    #[test]
    fn home_s_apps_wait_for_no_sync() {
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::device::tests::unlocked_device(tmp.path());
        let read = || d.apps(&json!({"do": "read"})).unwrap();
        crate::testing::with_a_sync_out(&d, || {
            d.apps(&json!({"do": "order", "keys": ["photos", "mail"]})).unwrap();
            d.apps(&json!({"do": "set", "app": "mail", "on": false})).unwrap();
            assert_eq!(read()["apps"]["mail"]["on"], false);
        });
        let now = read();
        assert_eq!(now["apps"]["mail"]["on"], false);
        assert!(!now["homeOrder"].is_null());
    }
}
