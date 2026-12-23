//! The one way an app saves (docs/design/layers.md): on this device's disk
//! when the call returns, unlocked, locked or with a sync under way; sent to
//! the account's storage by the device; listed as waiting until the boxes
//! have it. Whatever holds the only copy of a person's data is here or in
//! storage, never in an app.
//!
//! One file a name, sealed to the account's inbox key as saves made while
//! locked are (storage's inbox.rs), so it needs no secret to write and a lock
//! never makes it unreadable. Each text knows the version it was typed on:
//! one typed beside another device's is kept beside it (`Client::put_on`).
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
use commonty_storage::boxes::atomic_write;
use commonty_storage::client::Client;
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::{seal_to, Ring};
use commonty_storage::{inbox, Error, VersionId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub const FOLDER: &str = "saves";
const MAGIC: &[u8; 8] = b"CTYSAVE1";
/// One save at most
pub const MOST_BYTES: usize = 1 << 20;
/// What one app may have waiting at once: refused past it, nothing dropped
pub const MOST_WAITING_BYTES: u64 = 64 << 20;
pub const MOST_WAITING_NAMES: usize = 1000;
/// A name is written at most once in this long
pub const PACE: Duration = Duration::from_secs(1);
/// Sent when nothing newer came for this long, and at the latest this long
/// after the first text not sent yet: a draft leaves few versions
const PAUSE_MS: u64 = 3_000;
const MOST_MS: u64 = 60_000;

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
    // in this device's storage, on its way to the boxes
    Sent,
    // on the boxes: which version the last save became
    Done,
}

// A name's file: the head in the clear, so a locked device can go on saving
// and says what waits, then the sealed name, base and text
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    kind: Kind,
    app: String,
    at: u64,
    // the first save storage has nothing of
    since: u64,
    size: u64,
    base: Option<VersionId>,
    // the last save given to storage, and the version it became
    given: Option<(u64, VersionId)>,
    // versions to delete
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

impl Kept {
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.u8(match self.kind {
            Kind::Text => 0,
            Kind::Removed => 1,
            Kind::Sent => 2,
            Kind::Done => 3,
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

    fn decode(b: &[u8]) -> Result<Kept, Error> {
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(Error::Corrupt("save"));
        }
        let kind = match r.u8()? {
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
        Ok(Kept { kind, app, at, since, size, base, given, gone, gen, sealed: r.rest().to_vec() })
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

// a name of the app's own folder
fn under(app: &str, name: &str) -> bool {
    name.strip_prefix(app).and_then(|r| r.strip_prefix('/')).is_some_and(|_| commonty_storage::client::safe_name(name.as_bytes()))
}

fn file_of(name: &str) -> String {
    format!("{FOLDER}/{}", hex::encode(&blake3::hash(name.as_bytes()).as_bytes()[..16]))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// A name being saved: the newest text asked for, and what was written
#[derive(Default)]
struct Slot {
    turn: Mutex<Turn>,
    wrote: Condvar,
}

#[derive(Default)]
struct Turn {
    // saves asked for so far, and the newest one's text
    asked: u64,
    next: Option<(Vec<u8>, Option<Stamp>)>,
    writing: bool,
    at: Option<Instant>,
    // up to which ask it is settled, and how
    settled: u64,
    outcome: Option<Result<Stamp, NotSaved>>,
}

/// The saves of one storage folder: one for the process, whoever asks
pub struct Folder {
    dir: PathBuf,
    // held for each change of a file: a save, a removal, a text given to storage
    files: Mutex<()>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    // the app ends: no save waits for its pace
    ending: AtomicBool,
}

/// The saves under `dir`, a device's storage folder
pub fn folder(dir: &Path) -> Arc<Folder> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Folder>>>> = OnceLock::new();
    let mut all = guard(ALL.get_or_init(Default::default));
    all.entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(Folder { dir: dir.to_path_buf(), files: Mutex::new(()), slots: Default::default(), ending: Default::default() }))
        .clone()
}

impl Folder {
    fn kept(&self, name: &str) -> Result<Option<Kept>, Error> {
        match std::fs::read(self.dir.join(file_of(name))) {
            Ok(b) => Kept::decode(&b).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    // each file and what it holds; one that cannot be read is said and left
    fn all(&self) -> Vec<(String, Kept)> {
        let rd = match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(rd) => rd,
            Err(e) => {
                // none yet, or what waits cannot be listed now
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("the saves waiting cannot be listed: {e}");
                }
                return vec![];
            }
        };
        let mut out: Vec<(String, Kept)> = rd
            .flatten()
            .filter_map(|e| {
                let file = format!("{FOLDER}/{}", e.file_name().to_str()?);
                match std::fs::read(e.path()).map_err(Error::from).and_then(|b| Kept::decode(&b)) {
                    Ok(k) => Some((file, k)),
                    Err(why) => {
                        eprintln!("a save that cannot be read, left where it is ({file}): {why}");
                        None
                    }
                }
            })
            .collect();
        out.sort_by_key(|(_, k)| k.at);
        out
    }

    fn write(&self, file: &str, k: &Kept) -> Result<(), NotSaved> {
        atomic_write(&self.dir, file, &k.encode(), None).map_err(|e| match e.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => NotSaved::DiskFull,
            _ => NotSaved::Refused(e.to_string()),
        })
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
    /// On the disk when it returns. A name saved less than `PACE` ago waits
    /// for that, and then writes the newest text asked for meanwhile; `now`
    /// does not wait (the screen left, the app hidden or locking).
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
    /// let first = saves.save("mail", "mail/drafts/1", b"Dear", None, true).unwrap();
    /// saves.save("mail", "mail/drafts/1", b"Dear Ann", Some(first), true).unwrap();
    ///
    /// // a window that still has the first text is told, and overwrites nothing
    /// assert_eq!(saves.save("mail", "mail/drafts/1", b"Dear Bob", Some(first), true), Err(NotSaved::Changed));
    ///
    /// // what waits is known while locked, its name only once unlocked
    /// let waiting = saves.waiting(None);
    /// assert_eq!((waiting.len(), waiting[0].app.as_str(), waiting[0].name.as_deref()), (1, "mail", None));
    /// ```
    pub fn save(&self, app: &str, name: &str, bytes: &[u8], on: Option<Stamp>, now: bool) -> Result<Stamp, NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotSaved::TooLarge);
        }
        let slot = guard(&self.slots).entry(name.to_string()).or_default().clone();
        let mut t = guard(&slot.turn);
        // a text waiting for its turn, typed on another one: neither is lost
        if t.next.as_ref().is_some_and(|(_, o)| *o != on) {
            return Err(NotSaved::Changed);
        }
        t.next = Some((bytes.to_vec(), on));
        t.asked += 1;
        let mine = t.asked;
        loop {
            if t.settled >= mine {
                return t.outcome.clone().unwrap_or(Err(NotSaved::Refused("not written".into())));
            }
            let left = t.at.map_or(Duration::ZERO, |at| PACE.saturating_sub(at.elapsed()));
            if t.writing {
                t = slot.wrote.wait(t).unwrap_or_else(|e| e.into_inner());
            } else if !left.is_zero() && !now && !self.ending.load(Ordering::SeqCst) {
                t = slot.wrote.wait_timeout(t, left).unwrap_or_else(|e| e.into_inner()).0;
            } else if let Some((text, on)) = t.next.take() {
                let upto = t.asked;
                t.writing = true;
                drop(t);
                let out = self.put(app, name, &text, on);
                t = guard(&slot.turn);
                t.writing = false;
                t.at = Some(Instant::now());
                t.settled = upto;
                t.outcome = Some(out);
                slot.wrote.notify_all();
            }
        }
    }

    /// The app ends itself: every text waiting for its turn is written now.
    /// Back once all are on the disk, or after `most`; whether they are
    pub fn settle(&self, most: Duration) -> bool {
        self.ending.store(true, Ordering::SeqCst);
        let slots: Vec<Arc<Slot>> = guard(&self.slots).values().cloned().collect();
        let mut patience = crate::hooks::Patience::new(most);
        let mut all = true;
        for s in &slots {
            all &= patience.until(|wait| {
                let t = guard(&s.turn);
                s.wrote.notify_all();
                let waits = |t: &Turn| t.next.is_some() || t.writing;
                !waits(&t) || !waits(&s.wrote.wait_timeout(t, wait).unwrap_or_else(|e| e.into_inner()).0)
            });
        }
        all
    }

    fn put(&self, app: &str, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        let _files = guard(&self.files);
        let old = self.kept(name).map_err(|e| NotSaved::Refused(e.to_string()))?;
        let mut base = on.and_then(|s| s.base);
        if let Some(k) = &old {
            // typed on a text of this device that storage has by now
            let given = k.given.filter(|(at, _)| on.is_some_and(|s| s.at != 0 && s.at <= *at));
            if let Some((_, v)) = given {
                base = Some(v);
            }
            if k.kind == Kind::Text && on.is_none_or(|s| s.at != k.at) {
                return Err(NotSaved::Changed);
            }
        }
        let (mut held, mut names) = (bytes.len() as u64, 1);
        for (file, k) in self.all() {
            if k.app == app && k.kind != Kind::Done && file != file_of(name) {
                held += k.size;
                names += 1;
            }
        }
        if held > MOST_WAITING_BYTES || names > MOST_WAITING_NAMES {
            return Err(NotSaved::TooMuchWaiting);
        }
        let at = now_ms().max(old.as_ref().map_or(1, |k| k.at + 1));
        let (gen, sealed) = self.seal(name, at, base, bytes)?;
        let since = old.as_ref().filter(|k| k.kind == Kind::Text).map_or(at, |k| k.since);
        let (given, gone) = old.map(|k| (k.given, k.gone)).unwrap_or_default();
        self.write(&file_of(name), &Kept { kind: Kind::Text, app: app.into(), at, since, size: bytes.len() as u64, base, given, gone, gen, sealed })?;
        Ok(Stamp { at, base })
    }

    /// The text `upto` let go: deleted by the person, or sent. A newer one,
    /// from here or another device, stays. Kept until storage is told
    pub fn remove(&self, app: &str, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        let _files = guard(&self.files);
        let old = self.kept(name).map_err(|e| NotSaved::Refused(e.to_string()))?;
        let stored = upto.at == 0;
        let (gen, sealed) = self.seal(name, 0, None, b"")?;
        let mut k = match old {
            Some(k) => k,
            None if stored => Kept { kind: Kind::Removed, app: app.into(), at: now_ms(), since: 0, size: 0, base: None, given: None, gone: vec![], gen, sealed: sealed.clone() },
            None => return Err(NotSaved::Changed),
        };
        if stored {
            k.gone.extend(upto.base);
        } else if upto.at < k.at {
            // only an older text of this name was meant
            return Ok(());
        } else {
            // the version it became, or the one it was typed on
            let became = k.given.filter(|(at, _)| *at >= upto.at).map(|g| g.1);
            k.gone.extend(became.or(k.base));
        }
        k.gone.sort();
        k.gone.dedup();
        if !stored || k.kind != Kind::Text {
            k = Kept { kind: Kind::Removed, size: 0, gen, sealed, ..k };
        }
        self.write(&file_of(name), &k)
    }

    /// What the boxes do not have, oldest first; the names with a ring only
    pub fn waiting(&self, ring: Option<&Ring>) -> Vec<Waiting> {
        self.all()
            .into_iter()
            .filter(|(_, k)| matches!(k.kind, Kind::Text | Kind::Sent))
            .map(|(_, k)| Waiting { name: ring.and_then(|r| k.open(r).ok()).map(|t| t.0), at: k.at / 1000, bytes: k.size, app: k.app })
            .collect()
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
        let mut all = self.texts(c, app, name)?;
        if all.is_empty() {
            return Ok(None);
        }
        let first = all.remove(0);
        Ok(Some(Text { bytes: self.bytes(c, app, name, first.stamp)?, stamp: first.stamp, others: all }))
    }

    // every text of a name, newest first
    fn texts(&self, c: &Client, app: &str, name: &str) -> Result<Vec<Other>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let k = self.kept(name).map_err(|e| e.to_string())?;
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
        Ok(all)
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
        let k = self.kept(name).map_err(|e| e.to_string())?.filter(|k| k.kind == Kind::Text && k.at == stamp.at).ok_or("no longer there")?;
        k.open(c.ring()).map(|t| t.1).map_err(|e| e.to_string())
    }

    /// Gives storage what is due (all of it with `all`), and forgets what the
    /// boxes have. A text goes in first and is let go here after: cut short,
    /// it goes in again as the same version. One that fails waits; the rest go
    pub fn give(&self, c: &mut Client, all: bool) -> usize {
        let mut given = 0;
        for (file, seen) in self.all() {
            if seen.kind == Kind::Done {
                continue;
            }
            let _files = guard(&self.files);
            // as it is now, no save between
            let k = match std::fs::read(self.dir.join(&file)).map_err(Error::from).and_then(|b| Kept::decode(&b)) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("a save waits, not readable now: {e}");
                    continue;
                }
            };
            let now = now_ms();
            if k.kind == Kind::Text && !all && now < k.at.saturating_add(PAUSE_MS) && now < k.since.saturating_add(MOST_MS) {
                continue;
            }
            match self.give_one(c, &file, k) {
                Ok(n) => given += n,
                Err(e) => eprintln!("a save waits: {e}"),
            }
        }
        given
    }

    fn give_one(&self, c: &mut Client, file: &str, mut k: Kept) -> Result<usize, String> {
        let text = |e: Error| e.to_string();
        let (name, bytes) = k.open(c.ring()).map_err(text)?;
        if file_of(&name) != file {
            return Err("a save under another's name".into());
        }
        if k.kind == Kind::Sent {
            if c.on_boxes(&name) {
                k.kind = Kind::Done;
                self.write(file, &k).map_err(|e| e.to_string())?;
            }
            return Ok(0);
        }
        let mut version = None;
        if k.kind == Kind::Text {
            version = Some(c.put_on(&name, &bytes, k.base).map_err(text)?);
        }
        // by version, never by a listed name: a copy's name passes to another
        // once one is gone. One replaced since is no longer what was let go
        for v in &k.gone {
            c.delete_version(&name, *v).map_err(text)?;
        }
        c.save().map_err(text)?;
        match version {
            Some(v) => {
                k = Kept { kind: Kind::Sent, given: Some((k.at, v)), gone: vec![], ..k };
                // the text is storage's now: the name alone stays
                let (gen, sealed) = self.seal(&name, 0, None, b"").map_err(|e| e.to_string())?;
                (k.gen, k.sealed) = (gen, sealed);
                self.write(file, &k).map_err(|e| e.to_string())?;
            }
            None => {
                std::fs::remove_file(self.dir.join(file)).map_err(|e| e.to_string())?;
            }
        }
        Ok(1)
    }
}

/// An app's own saves: names under its folder, no other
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

    // the uploader's part (send.rs): what is due goes into storage
    pub(crate) fn give_saves(&self) {
        let f = folder(&self.storage_dir());
        if f.all().iter().all(|(_, k)| k.kind == Kind::Done) {
            return;
        }
        let _ = self.with_client_mut_bg(|c| Ok(f.give(c, false)));
    }
}

impl Saves {
    fn folder(&self) -> Arc<Folder> {
        folder(&self.device.storage_dir())
    }

    /// On this device's disk when it returns. May wait up to `PACE`: never
    /// called on the window's own thread
    pub fn save(&self, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        self.folder().save(self.app, name, bytes, on, false)
    }

    /// The same at once: the screen is left, the app hides, locks or quits
    pub fn save_now(&self, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        self.folder().save(self.app, name, bytes, on, true)
    }

    /// The newest text, and the others beside it; only while unlocked
    pub fn read(&self, name: &str) -> Result<Option<Text>, String> {
        let c = self.device.read_copy()?;
        self.folder().read(&c, self.app, name)
    }

    /// One of `Text::others`
    pub fn read_other(&self, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        let c = self.device.read_copy()?;
        self.folder().bytes(&c, self.app, name, stamp)
    }

    /// The text of this stamp let go on every device; a newer one stays.
    /// Works while locked
    pub fn remove(&self, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        self.folder().remove(self.app, name, upto)
    }

    /// What of this app's the boxes do not have yet, oldest first
    pub fn waiting(&self) -> Vec<Waiting> {
        self.device.saves_waiting().into_iter().filter(|w| w.app == self.app).collect()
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
        at(c).save("mail", N, text.as_bytes(), on, true)
    }

    fn read(c: &Client) -> Option<(String, Text)> {
        at(c).read(c, "mail", N).unwrap().map(|t| (String::from_utf8(t.bytes.clone()).unwrap(), t))
    }

    fn sent(c: &mut Client) {
        at(c).give(c, true);
        c.sync().unwrap();
        at(c).give(c, true);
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
        for (file, _) in at(&a).all() {
            let raw = std::fs::read(a.dir().join(file)).unwrap();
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
        let again = Folder { dir: a.dir().into(), files: Mutex::new(()), slots: Default::default(), ending: Default::default() };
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
        let f = at(&a);
        for name in ["photos/1", "mail", "mail/", "mailbox/1", "mail/../photos/1", "", "/mail/1"] {
            assert!(matches!(f.save("mail", name, b"x", None, true), Err(NotSaved::Refused(_))), "{name}");
            assert!(f.read(&a, "mail", name).is_err() && f.remove("mail", name, Stamp { at: 0, base: None }).is_err(), "{name}");
        }
        assert_eq!(f.save("mail", N, &vec![0; MOST_BYTES + 1], None, true), Err(NotSaved::TooLarge));
        let big = vec![7; MOST_BYTES];
        for i in 0..64 {
            f.save("mail", &format!("mail/drafts/{i}"), &big, None, true).unwrap();
        }
        assert_eq!(f.save("mail", "mail/drafts/more", b"x", None, true), Err(NotSaved::TooMuchWaiting));
        assert_eq!(f.waiting(None).len(), 64, "nothing dropped for it");
        assert!(f.save("pages", "pages/1", b"x", None, true).is_ok(), "another app's bound is its own");
    }

    #[test]
    fn typing_writes_once_a_second_and_the_last_text_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let f = at(&a);
        let first = f.save("mail", N, b"0", None, false).unwrap();
        let began = Instant::now();
        // ten calls at once: one write, after the pace, and each says it is kept
        let calls: Vec<_> = (0..10)
            .map(|_| {
                let f = f.clone();
                std::thread::spawn(move || f.save("mail", N, b"typed", Some(first), false).unwrap())
            })
            .collect();
        let stamps: Vec<Stamp> = calls.into_iter().map(|c| c.join().unwrap()).collect();
        assert!(began.elapsed() >= PACE - Duration::from_millis(100));
        assert!(stamps.iter().all(|s| *s == stamps[0]), "one write: {stamps:?}");
        // the screen is left: at once
        let began = Instant::now();
        f.save("mail", N, b"typed, last", Some(stamps[0]), true).unwrap();
        assert!(began.elapsed() < PACE);
        assert_eq!(read(&a).unwrap().0, "typed, last");
    }

    #[test]
    fn a_save_that_fails_holds_back_no_other() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = at(&a);
        f.save("mail", "mail/drafts/bad", b"bad", None, true).unwrap();
        f.save("mail", N, b"good", None, true).unwrap();
        let bad = a.dir().join(file_of("mail/drafts/bad"));
        let mut raw = std::fs::read(&bad).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        std::fs::write(&bad, &raw).unwrap();
        std::fs::write(a.dir().join(FOLDER).join("junk"), b"junk").unwrap();
        assert_eq!(f.give(&mut a, true), 1);
        assert_eq!(a.get(N).unwrap(), b"good");
        assert!(bad.exists(), "the one that cannot be read is left, never deleted");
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
            on = Some(f.save("mail", N, i.to_string().as_bytes(), on, true).unwrap());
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
}
