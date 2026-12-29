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
use commonty_storage::kept;
use crate::device::Device;
use commonty_storage::boxes::atomic_write;
use commonty_storage::client::Client;
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::{seal_to, Ring};
use commonty_storage::merged::{self, Join};
use commonty_storage::{inbox, Error, VersionId};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub const FOLDER: &str = "saves";
/// What an app keeps on this device alone (`Saves::keep_here`): never sent
pub(crate) const HERE: &str = "here";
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

/// Which text this is: what `save` and `remove` are told they build on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    // when it was saved here (ms), 0 for one read from storage
    at: u64,
    // the stored version it is, or was typed on
    base: Option<VersionId>,
}

impl Stamp {
    /// The text this device typed last, still waiting for storage: while it
    /// waits, a save is made on it
    pub fn waits(&self) -> bool {
        self.at != 0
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
    TooLarge,
    /// the app has too much waiting for the boxes already
    TooMuchWaiting,
    NeverUnlocked,
    /// a newer text of this name was saved here since: read it first
    Changed,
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

/// Another text of the same name, typed beside the one read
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

/// `Saves::joined`: one text, and the texts that are in it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    pub bytes: Vec<u8>,
    /// the one to save on is first
    pub of: Vec<Stamp>,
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

// A name's file: the head in the clear, so a locked device can go on saving
// and says what waits, then the sealed name, base and text
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    kind: Kind,
    app: String,
    at: u64,
    // the first save storage has nothing of. 0 in one that is `Sent`: its
    // text is still here, for a device set up again before the boxes have it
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
        w.buf.reserve(self.sealed.len() + self.gone.len() * 17 + 256);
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

    // a format or a kind a newer version writes: not damage
    fn newer(b: &[u8]) -> bool {
        b.len() > 8 && b.starts_with(&MAGIC[..7]) && (b[7] > MAGIC[7] || (b[7] == MAGIC[7] && b[8] > 3))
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

    // the versions storage has not been told to let go yet
    fn waiting_to_go(&self) -> Vec<VersionId> {
        if matches!(self.kind, Kind::Text | Kind::Removed) { self.gone.clone() } else { vec![] }
    }

    // all but the text
    fn head(&self) -> Kept {
        Kept { app: self.app.clone(), gone: self.gone.clone(), sealed: vec![], ..*self }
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

// a name of the app's own folder: `<app>/`, or `.commonty/<app>/`, which Files does not show
fn under(app: &str, name: &str) -> bool {
    name.strip_prefix(commonty_app_core::apps::FOLDER).unwrap_or(name).strip_prefix(app).and_then(|r| r.strip_prefix('/')).is_some_and(|_| commonty_storage::client::safe_name(name.as_bytes()))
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

// A name being saved: the newest text asked for, and what was written
#[derive(Default)]
struct Slot {
    // held for each change of the name's file: a save, a removal, a text
    // given to storage. No other name waits for it, nor another app
    file: Mutex<()>,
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

#[derive(Clone)]
struct Before {
    kept: Kept,
    // the version its text became; none for one only let go
    became: Option<VersionId>,
}

/// The saves of one storage folder: one for the process, whoever asks
pub struct Folder {
    dir: PathBuf,
    // by file
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    // each file's head as it is on the disk, without its text: read once, so
    // that no save reads what others have waiting. Held for no disk but then
    heads: Mutex<Option<HashMap<String, Kept>>>,
    // what storage was last given of each file, as it waited here (sealed): a
    // copy of storage taken before that is still read from for a moment
    before: Mutex<HashMap<String, Before>>,
    // the app ends: no save waits for its pace
    ending: AtomicBool,
    // the newest stamp given out: a name let go leaves nothing on the disk to
    // say its own, and the clock can be set back
    last: Mutex<u64>,
}

/// The saves under `dir`, a device's storage folder
pub fn folder(dir: &Path) -> Arc<Folder> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Folder>>>> = OnceLock::new();
    let mut all = guard(ALL.get_or_init(Default::default));
    all.entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(Folder { dir: dir.to_path_buf(), slots: Default::default(), heads: Default::default(), before: Default::default(), ending: Default::default(), last: Default::default() }))
        .clone()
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
pub(crate) fn give_left(old: &Path, c: &mut Client) -> Result<(), String> {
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
            let k = Kept::decode(&b).map_err(text)?;
            // one the storage before this had taken in has its text too
            let text_here = k.kind == Kind::Text || k.kind == Kind::Sent && k.since == 0;
            if text_here || k.kind == Kind::Removed {
                let (name, bytes) = k.open(c.ring()).map_err(text)?;
                let version = text_here.then(|| c.put_on_for(&name, &bytes, k.base, &k.gone)).transpose().map_err(text)?;
                for v in &k.gone {
                    c.delete_version(&name, *v).map_err(text)?;
                }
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
/// place may not have them
pub(crate) fn wait_again(old: &Path) -> std::io::Result<()> {
    let rd = match std::fs::read_dir(old.join(FOLDER)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for e in rd {
        let path = e?.path();
        // one that cannot be read is carried as it is
        let Some(k) = kept::read(&path)?.and_then(|b| Kept::decode(&b).ok()) else { continue };
        if k.kind == Kind::Sent && k.since == 0 {
            crate::again::writes(&path)?;
            kept::write(&path, &Kept { kind: Kind::Text, since: k.at, given: None, ..k }.encode())?;
        }
    }
    Ok(())
}

impl Folder {
    /// The versions storage made of saves whose text is still here
    pub(crate) fn carried(&self) -> std::collections::BTreeSet<VersionId> {
        let here = |k: &&Kept| k.kind == Kind::Text || k.kind == Kind::Sent && k.since == 0;
        self.heads(|all| all.values().filter(here).filter_map(|k| k.given).map(|g| g.1).collect())
    }

    fn slot(&self, file: &str) -> Arc<Slot> {
        guard(&self.slots).entry(file.to_string()).or_default().clone()
    }

    fn heads<T>(&self, f: impl FnOnce(&HashMap<String, Kept>) -> T) -> T {
        let mut heads = guard(&self.heads);
        f(heads.get_or_insert_with(|| self.all().0.into_iter().map(|(file, k)| (file, Kept { sealed: vec![], ..k })).collect()))
    }

    // when a text is saved: now, and never what another text had
    fn stamp(&self, least: u64) -> u64 {
        let mut last = guard(&self.last);
        *last = now_ms().max(least).max(*last + 1);
        *last
    }

    /// Another folder is under this one's name now (account.rs)
    pub(crate) fn replaced(&self) {
        *guard(&self.heads) = None;
        guard(&self.before).clear();
    }

    // what is kept here of `name` for a reader of `c`, and the versions `c`
    // still has that storage has let go of since. `c` may be older than what
    // was given last: the text is then read from here, as before
    fn kept_beside(&self, c: &Client, name: &str) -> Result<(Option<Kept>, Vec<VersionId>), Error> {
        let k = self.kept(name)?;
        let Some(b) = guard(&self.before).get(&file_of(name)).cloned() else { return Ok((k, vec![])) };
        let known = match b.became {
            Some(v) => c.versions_of(name).iter().any(|o| o.id == v),
            None => !c.heads_of(name).iter().any(|o| b.kept.gone.contains(&o.id)),
        };
        if known {
            return Ok((k, vec![]));
        }
        let gone = b.kept.base.into_iter().chain(b.kept.gone.iter().copied()).collect();
        let given = k.as_ref().is_none_or(|k| matches!(k.kind, Kind::Sent | Kind::Done));
        Ok((if given { Some(b.kept) } else { k }, gone))
    }

    // whether `app` may have one more waiting, of `bytes`, beside what it has
    // in other files (a few at once may pass it together)
    fn room(&self, app: &str, file: &str, bytes: u64) -> Result<(), NotSaved> {
        let (held, names) = self.heads(|all| {
            all.iter()
                .filter(|(f, k)| k.app == app && k.kind != Kind::Done && *f != file)
                .fold((bytes, 1), |(b, n), (_, k)| (b + k.size, n + 1))
        });
        if held > MOST_WAITING_BYTES || names > MOST_WAITING_NAMES {
            return Err(NotSaved::TooMuchWaiting);
        }
        Ok(())
    }

    fn kept(&self, name: &str) -> Result<Option<Kept>, Error> {
        match std::fs::read(self.dir.join(file_of(name))) {
            Ok(b) => Kept::decode(&b).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    // each file and what it holds; one that cannot be read is said and left
    // and whether that is every one there is
    fn all(&self) -> (Vec<(String, Kept)>, bool) {
        let rd = match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(rd) => rd,
            Err(e) => {
                // none yet, or what waits cannot be listed now
                let none = e.kind() == std::io::ErrorKind::NotFound;
                if !none {
                    eprintln!("the saves waiting cannot be listed: {e}");
                }
                return (vec![], none);
            }
        };
        let mut whole = true;
        let mut out: Vec<(String, Kept)> = rd
            .filter_map(|e| e.inspect_err(|_| whole = false).ok())
            .collect::<Vec<_>>()
            .into_iter()
            // one set aside as damaged is kept, and no save any more; nor is the folder that was written through
            .filter(|e| names_a_save(&e.file_name()))
            .filter_map(|e| {
                let file = format!("{FOLDER}/{}", e.file_name().to_str()?);
                let read = std::fs::read(e.path());
                // let go of since it was listed
                if read.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                    return None;
                }
                match read.map_err(Error::from).and_then(|b| Kept::decode(&b)) {
                    Ok(k) => Some((file, k)),
                    Err(why) => {
                        whole = false;
                        eprintln!("a save that cannot be read, left where it is ({file}): {why}");
                        None
                    }
                }
            })
            .collect();
        out.sort_by_key(|(_, k)| k.at);
        (out, whole)
    }

    /// Every save here that does not open (damaged, not merely unreadable
    /// now) is set aside beside itself, never deleted, so that its name can
    /// be saved again (one a newer version wrote stays). How many were, and
    /// why one could not be looked at.
    /// Without a ring (locked) only the part in the clear is checked
    pub fn set_aside_damaged(&self, ring: Option<&Ring>) -> (usize, Option<String>) {
        let (mut moved, mut why, mut newer) = (0, None, false);
        let not_now = |e: std::io::Error| format!("something saved on this device cannot be read now: {e}");
        let rd = match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(rd) => rd,
            Err(e) => return (0, (e.kind() != std::io::ErrorKind::NotFound).then(|| not_now(e))),
        };
        for entry in rd {
            let one = entry.and_then(|e| {
                if !names_a_save(&e.file_name()) {
                    return Ok(false);
                }
                let file = format!("{FOLDER}/{}", e.file_name().to_string_lossy());
                let slot = self.slot(&file);
                let _file = guard(&slot.file);
                let Some(bytes) = kept::read(&e.path())? else { return Ok(false) };
                // left as it is, for the version that wrote it
                if Kept::newer(&bytes) {
                    newer = true;
                    // nor is it written over on the word of what was read before
                    if let Some(all) = guard(&self.heads).as_mut() {
                        all.remove(&file);
                    }
                    return Ok(false);
                }
                let damaged = match Kept::decode(&bytes) {
                    Err(_) => true,
                    Ok(k) => k.kind != Kind::Done && ring.is_some_and(|r| r.gen(k.gen).is_ok() && k.open(r).is_err()),
                };
                if damaged {
                    kept::set_aside(&e.path(), &bytes)?;
                    std::fs::remove_file(e.path())?;
                    if let Some(all) = guard(&self.heads).as_mut() {
                        all.remove(&file);
                    }
                }
                Ok(damaged)
            });
            match one {
                Ok(damaged) => moved += usize::from(damaged),
                Err(e) => why = Some(not_now(e)),
            }
        }
        if newer {
            why = Some("Something on this device was saved by a newer version of Commonty. Update to open it.".into());
        }
        (moved, why)
    }

    fn write(&self, file: &str, k: &Kept) -> Result<(), NotSaved> {
        let wrote = atomic_write(&self.dir, file, &k.encode(), None);
        let mut heads = guard(&self.heads);
        match (&wrote, heads.as_mut()) {
            (Ok(()), Some(all)) => {
                all.insert(file.to_string(), k.head());
            }
            // which of the two is there now is read again
            (Err(_), _) => *heads = None,
            _ => {}
        }
        wrote.map_err(|e| match e.kind() {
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
        w.buf.reserve(bytes.len() + name.len() + 64);
        w.str(name);
        w.u64(at);
        put_version(&mut w, base);
        w.bytes(bytes);
        Ok((gen, seal_to(&public, &w.buf).map_err(why)?))
    }

    /// `bytes` as the newest text of `name`, typed on `on` (None: a new one).
    /// On the disk when it returns. A name saved less than `PACE` ago waits
    /// for that, and then writes the newest text asked for meanwhile; `now`
    /// does not wait (the screen left, the app hidden or locking)
    pub fn save(&self, app: &str, name: &str, bytes: &[u8], on: Option<Stamp>, now: bool) -> Result<Stamp, NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotSaved::TooLarge);
        }
        let slot = self.slot(&file_of(name));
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

    fn keep_here(&self, app: &str, name: &str, bytes: &[u8]) -> Result<(), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        if bytes.len() > MOST_BYTES {
            return Err(NotSaved::TooLarge);
        }
        let at = now_ms();
        let (gen, sealed) = self.seal(name, at, None, bytes)?;
        let k = Kept { kind: Kind::Text, app: app.into(), at, since: at, size: bytes.len() as u64, base: None, given: None, gone: vec![], gen, sealed };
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
        let file = file_of(name);
        let slot = self.slot(&file);
        let _file = guard(&slot.file);
        let old = match self.heads(|all| all.get(&file).map(Kept::head)) {
            Some(k) => Some(k),
            // none, or one that cannot be read
            None => self.kept(name).map_err(|e| NotSaved::Refused(e.to_string()))?,
        };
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
        self.room(app, &file, bytes.len() as u64)?;
        let at = self.stamp(old.as_ref().map_or(1, |k| k.at + 1));
        let (gen, sealed) = self.seal(name, at, base, bytes)?;
        let since = old.as_ref().filter(|k| k.kind == Kind::Text).map_or(at, |k| k.since);
        let (given, gone) = old.map(|k| (k.given, k.waiting_to_go())).unwrap_or_default();
        self.write(&file, &Kept { kind: Kind::Text, app: app.into(), at, since, size: bytes.len() as u64, base, given, gone, gen, sealed })?;
        Ok(Stamp { at, base })
    }

    /// The text `upto` let go: deleted by the person, or sent. A newer one,
    /// from here or another device, stays. Kept until storage is told
    pub fn remove(&self, app: &str, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        if !under(app, name) {
            return Err(NotSaved::Refused(format!("not a name of {app}'s")));
        }
        let file = file_of(name);
        let slot = self.slot(&file);
        let _file = guard(&slot.file);
        let old = self.kept(name).map_err(|e| NotSaved::Refused(e.to_string()))?;
        if old.is_none() {
            // a removal waits for storage too
            self.room(app, &file, 0)?;
        }
        let stored = upto.at == 0;
        let (gen, sealed) = self.seal(name, 0, None, b"")?;
        let mut k = match old {
            Some(k) => Kept { gone: k.waiting_to_go(), ..k },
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
        if k.gone.len() > MOST_WAITING_NAMES {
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
        self.remove(app, name, Stamp { at: u64::MAX, base: None })?;
        guard(&self.before).remove(&file_of(name));
        Ok(())
    }

    /// What the boxes do not have, oldest first; the names with a ring only
    pub fn waiting(&self, ring: Option<&Ring>) -> Vec<Waiting> {
        self.waiting_seen(ring).0
    }

    /// The same, and whether every save here could be looked at
    pub fn waiting_seen(&self, ring: Option<&Ring>) -> (Vec<Waiting>, bool) {
        let (all, whole) = self.all();
        let waiting = all
            .into_iter()
            .filter(|(_, k)| matches!(k.kind, Kind::Text | Kind::Sent))
            .map(|(_, k)| Waiting { name: ring.and_then(|r| k.open(r).ok()).map(|t| t.0), at: k.at / 1000, bytes: k.size, app: k.app })
            .collect();
        (waiting, whole)
    }

    /// The newest text of `name`, and what else there is of it
    pub fn read(&self, c: &Client, app: &str, name: &str) -> Result<Option<Text>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let (k, past) = self.kept_beside(c, name).map_err(|e| e.to_string())?;
        let mut all = Folder::texts(c, name, k.as_ref(), &past);
        if all.is_empty() {
            return Ok(None);
        }
        let first = all.remove(0);
        Ok(Some(Text { bytes: Folder::bytes_of(c, name, first.stamp, k)?, stamp: first.stamp, others: all }))
    }

    // every text of a name, newest first; `k`: what is kept here of it, and
    // `past`: versions replaced since (`kept_beside`)
    fn texts(c: &Client, name: &str, k: Option<&Kept>, past: &[VersionId]) -> Vec<Other> {
        let here = k.filter(|k| k.kind == Kind::Text);
        let mut all: Vec<Other> = c
            .heads_of(name)
            .into_iter()
            .filter(|v| !past.contains(&v.id) && here.is_none_or(|k| k.base != Some(v.id)) && k.is_none_or(|k| !k.gone.contains(&v.id)))
            .map(|v| Other { stamp: Stamp { at: 0, base: Some(v.id) }, at: v.time, bytes: v.size })
            .collect();
        if let Some(k) = here {
            let own = Other { stamp: Stamp { at: k.at, base: k.base }, at: k.at / 1000, bytes: k.size };
            let i = all.iter().position(|o| o.at <= own.at).unwrap_or(all.len());
            all.insert(i, own);
        }
        all
    }

    fn joined(&self, c: &Client, app: &str, name: &str, join: Join) -> Result<Option<Joined>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let (k, past) = self.kept_beside(c, name).map_err(|e| e.to_string())?;
        let texts: Vec<Stamp> = Folder::texts(c, name, k.as_ref(), &past).into_iter().map(|o| o.stamp).collect();
        let Some(own) = k.filter(|k| k.kind == Kind::Text) else {
            let there: Vec<VersionId> = texts.iter().filter_map(|t| t.base).collect();
            if there.is_empty() {
                return Ok(None);
            }
            let (bytes, read) = match merged::joined(c, name, join, &there) {
                Ok(j) => j,
                Err(e) => return self.newest_here(c, app, name, join)?.map(Some).ok_or(e),
            };
            return Ok(Some(Joined { bytes, of: texts.into_iter().filter(|t| t.base.is_some_and(|b| read.contains(&b))).collect() }));
        };
        let stamp = Stamp { at: own.at, base: own.base };
        let text = own.open(c.ring()).map_err(|e| e.to_string())?.1;
        let theirs: Vec<Stamp> = texts.into_iter().filter(|t| *t != stamp).collect();
        if theirs.is_empty() {
            return Ok(Some(Joined { bytes: text, of: vec![stamp] }));
        }
        // the text here has in it what it was typed on and what was let go for
        // it; only what storage has beyond those is new to it. All of storage
        // against all of those: a version made from one of them knows nothing
        // of the others, and has undone nothing
        let there: Vec<VersionId> = c.heads_of(name).into_iter().map(|v| v.id).collect();
        let known: BTreeSet<VersionId> = c.versions_of(name).into_iter().map(|v| v.id).collect();
        let on: Vec<VersionId> = own.base.into_iter().chain(own.gone.iter().copied()).chain(past).filter(|v| known.contains(v)).collect();
        let whole = |of: &[VersionId]| {
            let (bytes, read) = merged::joined(c, name, join, of)?;
            if read.len() == of.len() { Ok(bytes) } else { Err("not all of it can be read now".to_string()) }
        };
        let both = whole(&there).and_then(|now| {
            let was = if on.is_empty() { None } else { Some(whole(&on)?) };
            join(was.as_deref(), &text, &now).ok_or_else(|| "it does not read as what it is".to_string())
        });
        Ok(Some(match both {
            Ok(bytes) => Joined { bytes, of: std::iter::once(stamp).chain(theirs).collect() },
            // the text here stands, theirs beside it
            Err(e) => {
                eprintln!("{name} not joined yet: {e}");
                Joined { bytes: text, of: vec![stamp] }
            }
        }))
    }

    // the newest text of `name` that no box is needed for, alone: the others
    // stay beside it, to be joined later, and so does one that does not read.
    // The text typed here goes before what storage has: a save is made on it
    fn newest_here(&self, c: &Client, app: &str, name: &str, join: Join) -> Result<Option<Joined>, String> {
        let (k, past) = self.kept_beside(c, name).map_err(|e| e.to_string())?;
        let here: BTreeSet<VersionId> = c.heads_of(name).iter().filter(|v| c.version_here(v)).map(|v| v.id).collect();
        let mut texts: Vec<Stamp> = Folder::texts(c, name, k.as_ref(), &past).into_iter().map(|o| o.stamp).collect();
        if let Some(own) = texts.iter().find(|t| t.waits()).copied() {
            texts = vec![own];
        }
        for stamp in texts.into_iter().filter(|t| t.waits() || t.base.is_some_and(|b| here.contains(&b))) {
            let bytes = self.bytes(c, app, name, stamp)?;
            if join(None, &bytes, &bytes).is_some() {
                return Ok(Some(Joined { bytes, of: vec![stamp] }));
            }
        }
        Ok(None)
    }

    /// The bytes of one text of `name` (`Text::others`)
    pub fn bytes(&self, c: &Client, app: &str, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        if !under(app, name) {
            return Err(format!("not a name of {app}'s"));
        }
        let k = if stamp.at == 0 { None } else { self.kept_beside(c, name).map_err(|e| e.to_string())?.0 };
        Folder::bytes_of(c, name, stamp, k)
    }

    fn bytes_of(c: &Client, name: &str, stamp: Stamp, k: Option<Kept>) -> Result<Vec<u8>, String> {
        if stamp.at == 0 {
            let v = c.heads_of(name).into_iter().find(|v| Some(v.id) == stamp.base).ok_or("no longer there")?;
            return c.read_version(&v).map_err(|e| e.to_string());
        }
        let k = k.filter(|k| k.kind == Kind::Text && k.at == stamp.at).ok_or("no longer there")?;
        k.open(c.ring()).map(|t| t.1).map_err(|e| e.to_string())
    }

    /// Gives storage what is due (all of it with `all`), and forgets what the
    /// boxes have. A text goes in first and is let go here after: cut short,
    /// it goes in again as the same version. One that fails waits; the rest go
    pub fn give(&self, c: &mut Client, all: bool) -> usize {
        let mut given = 0;
        // whoever gives has the client: what was given before is in the copy
        guard(&self.before).clear();
        let mut due: Vec<(u64, String)> = self.heads(|all| all.iter().filter(|(_, k)| k.kind != Kind::Done).map(|(f, k)| (k.at, f.clone())).collect());
        due.sort();
        for (_, file) in due {
            let slot = self.slot(&file);
            let _file = guard(&slot.file);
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
            let there = match k.given {
                Some((_, v)) => c.told_of(&name, v),
                None => c.on_boxes(&name),
            };
            if there {
                // the name alone stays
                let (gen, sealed) = self.seal(&name, 0, None, b"").map_err(|e| e.to_string())?;
                k = Kept { kind: Kind::Done, since: k.at, gone: vec![], gen, sealed, ..k };
                self.write(file, &k).map_err(|e| e.to_string())?;
            }
            return Ok(0);
        }
        let mut version = None;
        if k.kind == Kind::Text {
            // with what it took the place of, in one: joined later, storage
            // knows what it was made from
            version = Some(c.put_on_for(&name, &bytes, k.base, &k.gone).map_err(text)?);
        }
        // by version, never by a listed name: a copy's name passes to another
        // once one is gone. One replaced since is no longer what was let go
        for v in &k.gone {
            c.delete_version(&name, *v).map_err(text)?;
        }
        c.save().map_err(text)?;
        guard(&self.before).insert(file.to_string(), Before { kept: k.clone(), became: version });
        match version {
            Some(v) => {
                // what it took the place of stays with its text, should that
                // have to be given again (`wait_again`)
                k = Kept { kind: Kind::Sent, since: 0, given: Some((k.at, v)), ..k };
                self.write(file, &k).map_err(|e| e.to_string())?;
                c.carried(&name, v);
            }
            None => {
                std::fs::remove_file(self.dir.join(file)).map_err(|e| e.to_string())?;
                if let Some(all) = guard(&self.heads).as_mut() {
                    all.remove(file);
                }
            }
        }
        Ok(1)
    }
}

/// An app's own saves: names under its folder (`<app>/`, or `.commonty/<app>/`), no other
pub struct Saves {
    device: Device,
    app: &'static str,
}

impl Device {
    pub fn saves(&self, app: &'static str) -> Saves {
        Saves { device: self.clone(), app }
    }

    /// Every app's, for the window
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
        if f.heads(|all| all.values().any(|k| matches!(k.kind, Kind::Text | Kind::Removed))) {
            let _ = self.with_client_mut_bg(|c| Ok(f.give(c, true)));
        }
    }

    // the uploader's part (send.rs): what is due goes into storage
    pub(crate) fn give_saves(&self) {
        let f = folder(&self.storage_dir());
        if f.heads(|all| all.values().all(|k| k.kind == Kind::Done)) {
            return;
        }
        let _ = self.with_client_mut_bg(|c| {
            let given = f.give(c, false);
            // told of when they were saved
            c.changed_in.clear();
            Ok(given)
        });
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
    fn told<T>(&self, name: &str, done: Result<T, NotSaved>) -> Result<T, NotSaved> {
        if done.is_ok() {
            self.device.changed_here(Some(self.app), [name].iter());
        }
        done
    }

    /// On this device's disk when it returns. May wait up to `PACE`: never
    /// called on the window's own thread
    pub fn save(&self, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        self.known()?;
        self.told(name, self.folder().save(self.app, name, bytes, on, false))
    }

    /// The same at once: the screen is left, the app hides, locks or quits
    pub fn save_now(&self, name: &str, bytes: &[u8], on: Option<Stamp>) -> Result<Stamp, NotSaved> {
        self.known()?;
        self.told(name, self.folder().save(self.app, name, bytes, on, true))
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

    /// Saves here that do not open, set aside (`Folder::set_aside_damaged`);
    /// any app's: a damaged one no longer says whose it is
    pub fn set_aside_damaged(&self) -> (usize, Option<String>) {
        match self.device.read_copy() {
            Ok(c) => self.folder().set_aside_damaged(Some(c.ring())),
            Err(_) => self.folder().set_aside_damaged(None),
        }
    }

    pub fn read(&self, name: &str) -> Result<Option<Text>, String> {
        let (c, f, app) = (self.device.read_copy()?, self.folder(), self.app);
        let typed = f.heads(|all| all.get(&file_of(name)).is_some_and(|k| k.kind == Kind::Text));
        if typed || c.is_here(name) {
            return f.read(&c, app, name);
        }
        let name = name.to_string();
        crate::reads::within(crate::reads::READ_DEADLINE, move || f.read(&c, app, &name))
    }

    pub fn read_other(&self, name: &str, stamp: Stamp) -> Result<Vec<u8>, String> {
        let (c, f, app, name) = (self.device.read_copy()?, self.folder(), self.app, name.to_string());
        crate::reads::within(crate::reads::READ_DEADLINE, move || f.bytes(&c, app, &name, stamp))
    }

    /// Every text of `name` joined into one, for a record that several
    /// devices write: each device's changes since what they were all made
    /// from (`merged`). None: there is no text. One that cannot be read now is
    /// not in it, and stays beside for a later change. When the boxes do not
    /// answer within `most`, the newest text that is here, and that one alone
    pub fn joined(&self, name: &str, join: Join, most: Duration) -> Result<Option<Joined>, String> {
        let (c, f, app) = (self.device.read_copy()?, self.folder(), self.app);
        let typed = f.heads(|all| all.get(&file_of(name)).is_some_and(|k| k.kind == Kind::Text));
        if !typed && c.is_here(name) && c.heads_of(name).len() == 1 {
            return f.joined(&c, app, name, join);
        }
        let (c2, f2, of) = (c.clone(), f.clone(), name.to_string());
        crate::reads::within(most, move || f2.joined(&c2, app, &of, join)).or_else(|e| f.newest_here(&c, app, name, join)?.map(Some).ok_or(e))
    }

    pub fn remove(&self, name: &str, upto: Stamp) -> Result<(), NotSaved> {
        self.told(name, self.folder().remove(self.app, name, upto))
    }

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

    /// Everything waiting goes into storage now, not after its pause: for one
    /// about to write the same name there itself. Waits for a sync under way
    pub fn give_now(&self) -> Result<(), String> {
        self.device.with_client_mut_bg(|c| {
            self.folder().give(c, true);
            Ok(())
        })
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
        two_over(dir, &(0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect::<Vec<_>>())
    }

    fn two_over(dir: &Path, bs: &[Arc<MemStore>]) -> (Client, Client) {
        let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
        attach(&mut a, bs);
        a.sync().unwrap();
        let phone = dir.join("phone");
        let rec = BoxRec { place: 1, path: "mem:1".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
        let code = request_join(&phone, "phone", bs[0].clone(), &rec).unwrap();
        a.approve(&code.to_lowercase()).unwrap();
        let (mut b, _) = finish_join(&phone, bs[0].clone()).unwrap();
        attach(&mut b, bs);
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
        for (file, _) in at(&a).all().0 {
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
        let again = Folder { dir: a.dir().into(), slots: Default::default(), heads: Default::default(), before: Default::default(), ending: Default::default(), last: Default::default() };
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
        for name in ["photos/1", "mail", "mail/", "mailbox/1", "mail/../photos/1", "", "/mail/1", ".commonty/apps", ".commonty/photos/1", ".commonty/mail", ".commonty/mailbox/1", ".commonty/mail/../apps", ".commonty/.commonty/mail/1"] {
            assert!(matches!(f.save("mail", name, b"x", None, true), Err(NotSaved::Refused(_))), "{name}");
            assert!(f.read(&a, "mail", name).is_err() && f.remove("mail", name, Stamp { at: 0, base: None }).is_err(), "{name}");
        }
        let hidden = ".commonty/mail/1";
        f.save("mail", hidden, b"x", None, true).unwrap();
        let kept = f.read(&a, "mail", hidden).unwrap().expect("its folder that Files does not show is its own too");
        assert_eq!(kept.bytes, b"x");
        assert!(f.read(&a, "pages", hidden).is_err(), "and no other app's");
        f.remove("mail", hidden, kept.stamp).unwrap();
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
    fn a_save_waits_for_no_other_name() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = two_devices(dir.path());
        let f = at(&c);
        // another app's text on its way to a slow disk
        let slot = f.slot(&file_of("photos/slow"));
        let _held = guard(&slot.file);
        let (tx, saved) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(f.save("mail", N, b"typed", None, true)));
        // a backstop, not a measure
        saved.recv_timeout(Duration::from_secs(20)).expect("it waited for another app's file").unwrap();
    }

    #[test]
    fn removals_wait_within_the_bound_too() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = two_devices(dir.path());
        let f = at(&c);
        let of = |seq| Stamp { at: 0, base: Some(VersionId { device: 1, seq }) };
        for i in 0..MOST_WAITING_NAMES {
            f.remove("mail", &format!("mail/{i}"), of(1)).unwrap();
        }
        assert_eq!(f.remove("mail", "mail/more", of(1)), Err(NotSaved::TooMuchWaiting));
        // one name's list of what to let go ends too
        for seq in 2..=MOST_WAITING_NAMES as u64 {
            f.remove("mail", "mail/1", of(seq)).unwrap();
        }
        assert_eq!(f.remove("mail", "mail/1", of(1 << 20)), Err(NotSaved::TooMuchWaiting));
        f.remove("photos", "photos/1", of(1)).unwrap();
    }

    // the folder of a device set up again (account.rs) takes the first one's name
    // A screen reads from a copy of storage that is renewed only once the
    // client is back: until then what was just given is in neither, and what
    // was just let go is still in it
    #[test]
    fn a_text_given_a_moment_ago_is_read_from_an_older_copy_too() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let f = at(&a);
        save(&a, "one", None).unwrap();
        let older = a.read_copy();
        f.give(&mut a, true);
        let t = read(&older).expect("the first text").1;
        assert_eq!((t.bytes.as_slice(), t.others.len()), (&b"one"[..], 0));
        assert_eq!(f.bytes(&older, "mail", N, t.stamp).unwrap(), b"one");
        // typed on, read with the same copy: one text, no copy beside it
        let s = save(&a, "one two", Some(t.stamp)).unwrap();
        assert_eq!(read(&older).map(|(b, t)| (b, t.others.len())), Some(("one two".into(), 0)));
        assert_eq!(read(&a).map(|(b, t)| (b, t.others.len())), Some(("one two".into(), 0)));
        f.give(&mut a, true);
        assert_eq!(written(&a), ["one two"]);
        // on a text storage has: the one before is not shown again
        let older = a.read_copy();
        save(&a, "three", Some(s)).unwrap();
        f.give(&mut a, true);
        assert_eq!(read(&older).map(|(b, t)| (b, t.others.len())), Some(("three".into(), 0)));
        save(&a, "four", Some(read(&older).unwrap().1.stamp)).unwrap();
        assert_eq!(read(&older).map(|(b, t)| (b, t.others.len())), Some(("four".into(), 0)));
        assert_eq!(f.joined(&older, "mail", N, |_, _, _| panic!("one text, nothing to join")).unwrap().unwrap().bytes, b"four");
        f.give(&mut a, true);
        assert_eq!(written(&a), ["four"]);
        // let go: gone from the older copy too, and after the next save
        let older = a.read_copy();
        f.remove("mail", N, read(&a).unwrap().1.stamp).unwrap();
        assert!(read(&older).is_none() && read(&a).is_none());
        f.give(&mut a, true);
        assert!(read(&older).is_none() && read(&a).is_none());
        save(&a, "anew", None).unwrap();
        assert_eq!(read(&older).map(|(b, t)| (b, t.others.len())), Some(("anew".into(), 0)));
    }

    // a record of words: what either side added is in it, and what either took
    // out is not. One with a "?" does not read
    fn words(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
        let of = |t: &[u8]| -> Option<BTreeSet<String>> { let t = std::str::from_utf8(t).ok()?; (!t.contains('?')).then(|| t.split_whitespace().map(str::to_string).collect()) };
        let (was, a, b) = (base.map_or(Some(BTreeSet::new()), of)?, of(a)?, of(b)?);
        let all: Vec<String> = a.union(&b).filter(|w| (a.contains(*w) && b.contains(*w)) || !was.contains(*w)).cloned().collect();
        Some(all.join(" ").into_bytes())
    }

    fn joined(c: &Client) -> String {
        String::from_utf8(at(c).joined(c, "mail", N, words).unwrap().unwrap().bytes).unwrap()
    }

    // The laptop took "tree" out, which the phone had put in, and the app stops
    // at any step of giving that to storage. The phone goes on typing on its own
    // text, not knowing: "tree" stays out
    #[test]
    fn what_was_taken_out_stays_out_wherever_the_giving_stops() {
        for steps in 0.. {
            let tmp = tempfile::tempdir().unwrap();
            let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
            let (mut a, mut b) = two_over(tmp.path(), &bs);
            a.clock = Some(2_000_000_000);
            b.clock = a.clock;
            let s = save(&a, "house", None).unwrap();
            sent(&mut a);
            b.sync().unwrap();
            let v = b.heads_of(N)[0].id;
            save(&a, "house dog", Some(s)).unwrap();
            let theirs = b.put_on(N, b"house tree", Some(v)).unwrap();
            b.sync().unwrap();
            a.sync().unwrap();
            let j = at(&a).joined(&a, "mail", N, words).unwrap().unwrap();
            assert_eq!((j.bytes.as_slice(), j.of.len()), (&b"dog house tree"[..], 2));
            save(&a, "dog house", Some(j.of[0])).unwrap();
            at(&a).remove("mail", N, j.of[1]).unwrap();
            assert_eq!(joined(&a), "dog house");
            let faults = Arc::new(commonty_storage::boxes::Faults::default());
            a.faults = Some(faults.clone());
            faults.crash_after(steps);
            at(&a).give(&mut a, true);
            let stopped = faults.crashed();
            let dir = a.dir().to_path_buf();
            drop(a);
            // started again, a second later
            folder(&dir).replaced();
            let mut a = Client::open(&dir).unwrap();
            attach(&mut a, &bs);
            a.clock = Some(2_000_000_001);
            sent(&mut a);
            b.put_on(N, b"house tree cat", Some(theirs)).unwrap();
            b.sync().unwrap();
            a.sync().unwrap();
            assert_eq!(joined(&a), "cat dog house", "stopped after {steps} steps");
            b.sync().unwrap();
            assert_eq!(joined(&b), "cat dog house", "stopped after {steps} steps, on the phone");
            if !stopped {
                assert!(steps > 0, "the faults are not wired in");
                break;
            }
        }
    }

    // Given to a storage that never sent it, and this device is set up again:
    // the text waits once more, and still says what it took the place of
    #[test]
    fn a_text_that_waits_again_keeps_out_what_was_taken_out() {
        let tmp = tempfile::tempdir().unwrap();
        let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut a, mut b) = two_over(tmp.path(), &bs);
        let s = save(&a, "house", None).unwrap();
        sent(&mut a);
        b.sync().unwrap();
        let v = b.heads_of(N)[0].id;
        save(&a, "house dog", Some(s)).unwrap();
        b.put_on(N, b"house tree", Some(v)).unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
        let j = at(&a).joined(&a, "mail", N, words).unwrap().unwrap();
        save(&a, "dog house", Some(j.of[0])).unwrap();
        at(&a).remove("mail", N, j.of[1]).unwrap();
        at(&a).give(&mut a, true);
        wait_again(a.dir()).unwrap();
        // the phone stands for the storage that takes the other's place
        give_left(a.dir(), &mut b).unwrap();
        assert_eq!(joined(&b), "dog house");
        assert_eq!(b.heads_of(N).len(), 1);
        // and no list of what is long gone grows with the next saves
        at(&a).replaced();
        for i in 0..3 {
            let on = read(&a).unwrap().1.stamp;
            save(&a, &format!("dog {i}"), Some(on)).unwrap();
            sent(&mut a);
        }
        assert_eq!(at(&a).kept(N).unwrap().unwrap().gone, []);
    }

    // Two texts here, what both were made from not, and no box answers: the
    // newest is changed, the other stays beside it, and both are there later
    #[test]
    fn a_change_is_made_with_no_box_in_reach_and_the_common_text_away() {
        let tmp = tempfile::tempdir().unwrap();
        let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut a, mut b) = two_over(tmp.path(), &bs);
        let v = a.put_on(N, b"old", None).unwrap();
        a.sync().unwrap();
        b.sync().unwrap();
        for text in ["old one", "old two"] {
            b.clock = Some(b.now() + 5);
            b.put_on(N, text.as_bytes(), Some(v)).unwrap();
        }
        assert!(b.heads_of(N).len() == 2 && b.heads_of(N).iter().all(|h| b.version_here(h)));
        let common = b.versions_of(N).into_iter().find(|o| o.id == v).unwrap();
        assert!(!b.version_here(&common), "nothing tested: the common text is here");
        for s in &bs { s.offline.store(true, Ordering::SeqCst); }
        let j = at(&b).joined(&b, "mail", N, words).unwrap().unwrap();
        assert_eq!((j.bytes.as_slice(), j.of.len()), (&b"old two"[..], 1));
        save(&b, "old two three", Some(j.of[0])).unwrap();
        at(&b).give(&mut b, true);
        for s in &bs { s.offline.store(false, Ordering::SeqCst); }
        b.sync().unwrap();
        assert_eq!(joined(&b), "old one three two");
        // one that does not read stays beside, and alone it is no text to go on from
        b.clock = Some(b.now() + 5);
        b.put_on(N, b"?", Some(v)).unwrap();
        let j = at(&b).joined(&b, "mail", N, words).unwrap().unwrap();
        assert_eq!((j.bytes.as_slice(), j.of.len()), (&b"old one three two"[..], 2));
        b.put_on("mail/drafts/2", b"?", None).unwrap();
        assert!(at(&b).joined(&b, "mail", "mail/drafts/2", words).is_err());
    }

    #[test]
    fn another_folder_under_the_name_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(dir.path());
        let s = save(&a, "on the laptop", None).unwrap();
        std::fs::remove_dir_all(a.dir().join(FOLDER)).unwrap();
        assert_eq!(save(&a, "another", None), Err(NotSaved::Changed), "as it was known");
        at(&a).replaced();
        assert_ne!(save(&a, "another", None).unwrap(), s);
        assert_eq!(read(&a).unwrap().0, "another");
        drop(b);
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
        let k = f.kept(N).unwrap().unwrap();
        f.write(&file_of(N), &Kept { at: k.at + 3_600_000, ..k }).unwrap();
        let ahead = save(&a, "ahead", Some(Stamp { at: s.at + 3_600_000, ..s })).unwrap();
        // let go, and nothing of it left on the disk
        f.remove("mail", N, ahead).unwrap();
        sent(&mut a);
        assert!(f.kept(N).unwrap().is_none());
        assert!(save(&a, "new", None).unwrap().at > ahead.at);
        assert_eq!(save(&a, "typed on the one let go", Some(ahead)), Err(NotSaved::Changed));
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
