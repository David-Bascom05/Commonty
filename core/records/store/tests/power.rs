//! A device's folder as it may be found after the power went, or the program
//! was killed, at EVERY operation on the disk of a history: what was written
//! and not synced is there, gone, half there or out of order. Whatever is
//! found, the store opens, every change that was confirmed is in it, and after
//! one sync a new device reads the same.
//!
//! The calls that change files are this program's own functions of the C
//! library's names, which the standard library then calls: each is made and
//! noted. From the notes the folder is built as it was at any moment.
//! `POWER_SEEDS` and `POWER_FROM` choose more histories.
#![cfg(target_os = "linux")]
use commonty_records_store::app::{Counter, Db, Indexes, Latest, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_int, c_long, c_void, CStr};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const BULK: Latest = Latest::new("bulk");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];
const DAY: u64 = 24 * 3600 * 1000;

#[derive(Clone, Debug)]
enum Did {
    Create(String, u64),
    Write(u64, Vec<u8>),
    Cut(u64, u64),
    Sync(u64),
    SyncDir(String),
    /// a sync failed: what was to reach the disk never will, though the system
    /// goes on giving it back, and calls the next sync done
    Lost(u64),
    LostDir(String),
    Rename(String, String),
    Remove(String),
    /// a box took this, or (none) dropped it
    Box(String, Option<Vec<u8>>),
    /// a change was confirmed: a text, or so much more on the counter
    Told(String, u64),
    /// a change was asked for
    Asked(u64),
}

#[derive(Default)]
struct Notes {
    /// the folder watched; nothing is noted without one
    root: String,
    did: Vec<Did>,
    names: BTreeMap<String, u64>,
    open: BTreeMap<c_int, u64>,
    dirs: BTreeMap<c_int, String>,
    made: u64,
    /// the sync that fails, counted down
    fails: Option<u64>,
}

/// One history at a time: the notes are the whole program's
static ONE: Mutex<()> = Mutex::new(());
/// Pages out of use stay, as they do on most days
static SPARES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NOTES: Mutex<Option<Notes>> = Mutex::new(None);

fn notes() -> MutexGuard<'static, Option<Notes>> {
    NOTES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes something, if a folder is watched
fn note(did: Did) {
    if let Some(n) = notes().as_mut() {
        n.did.push(did);
    }
}

extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
    fn __errno_location() -> *mut c_int;
}

#[cfg(target_arch = "x86_64")]
mod nr {
    pub const WRITE: i64 = 1;
    pub const CLOSE: i64 = 3;
    pub const FSYNC: i64 = 74;
    pub const FDATASYNC: i64 = 75;
    pub const FTRUNCATE: i64 = 77;
    pub const OPENAT: i64 = 257;
    pub const UNLINKAT: i64 = 263;
    pub const RENAMEAT2: i64 = 316;
}
#[cfg(target_arch = "aarch64")]
mod nr {
    pub const WRITE: i64 = 64;
    pub const CLOSE: i64 = 57;
    pub const FSYNC: i64 = 82;
    pub const FDATASYNC: i64 = 83;
    pub const FTRUNCATE: i64 = 46;
    pub const OPENAT: i64 = 56;
    pub const UNLINKAT: i64 = 35;
    pub const RENAMEAT2: i64 = 276;
}
const HERE: c_long = -100;

/// `path` within the watched folder
fn within(n: &Notes, path: *const c_char) -> Option<String> {
    // SAFETY: the callers are the C library's own: a path is a C string
    let path = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
    let rest = path.strip_prefix(n.root.as_str())?;
    (rest.is_empty() || rest.starts_with('/')).then(|| rest.trim_start_matches('/').to_string())
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn open64(path: *const c_char, flags: c_int, mode: c_int) -> c_int {
    const WRITES: c_int = 3;
    const CREATE: c_int = 0o100;
    const EMPTY: c_int = 0o1000;
    let mut held = notes();
    let fd = syscall(nr::OPENAT, HERE, path, c_long::from(flags), c_long::from(mode)) as c_int;
    let Some(n) = held.as_mut().filter(|_| fd >= 0) else { return fd };
    let Some(name) = within(n, path) else { return fd };
    if flags & WRITES == 0 {
        n.dirs.insert(fd, name);
        return fd;
    }
    let file = match n.names.get(&name) {
        Some(file) => *file,
        None if flags & CREATE != 0 => {
            n.made += 1;
            n.names.insert(name.clone(), n.made);
            n.did.push(Did::Create(name, n.made));
            n.made
        }
        None => return fd,
    };
    if flags & EMPTY != 0 {
        n.did.push(Did::Cut(file, 0));
    }
    n.open.insert(fd, file);
    fd
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn close(fd: c_int) -> c_int {
    let mut held = notes();
    if let Some(n) = held.as_mut() {
        n.open.remove(&fd);
        n.dirs.remove(&fd);
    }
    syscall(nr::CLOSE, c_long::from(fd)) as c_int
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn write(fd: c_int, bytes: *const c_void, len: usize) -> isize {
    if fd <= 2 {
        return syscall(nr::WRITE, c_long::from(fd), bytes, len) as isize;
    }
    let mut held = notes();
    let wrote = syscall(nr::WRITE, c_long::from(fd), bytes, len) as isize;
    if let Some((n, file)) = held.as_mut().and_then(|n| n.open.get(&fd).copied().map(|f| (n, f))) {
        if wrote > 0 {
            n.did.push(Did::Write(file, std::slice::from_raw_parts(bytes.cast::<u8>(), wrote as usize).to_vec()));
        }
    }
    wrote
}

fn synced(fd: c_int, number: i64) -> c_int {
    let mut held = notes();
    if let Some(n) = held.as_mut() {
        let lost = n.open.get(&fd).map(|f| Did::Lost(*f)).or_else(|| n.dirs.get(&fd).map(|d| Did::LostDir(d.clone())));
        if let (Some(lost), Some(left)) = (lost, n.fails) {
            n.fails = left.checked_sub(1);
            if left == 0 {
                n.did.push(lost);
                // SAFETY: this thread's own error number: input or output failed
                unsafe { *__errno_location() = 5 };
                return -1;
            }
        }
    }
    // SAFETY: a file descriptor and nothing else
    let done = unsafe { syscall(number, c_long::from(fd)) } as c_int;
    if let Some(n) = held.as_mut().filter(|_| done == 0) {
        if let Some(file) = n.open.get(&fd) {
            n.did.push(Did::Sync(*file));
        } else if let Some(dir) = n.dirs.get(&fd) {
            n.did.push(Did::SyncDir(dir.clone()));
        }
    }
    done
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn fsync(fd: c_int) -> c_int {
    synced(fd, nr::FSYNC)
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn fdatasync(fd: c_int) -> c_int {
    synced(fd, nr::FDATASYNC)
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn ftruncate64(fd: c_int, len: i64) -> c_int {
    let mut held = notes();
    let done = syscall(nr::FTRUNCATE, c_long::from(fd), len) as c_int;
    if let Some((n, file)) = held.as_mut().and_then(|n| n.open.get(&fd).copied().map(|f| (n, f))) {
        n.did.push(Did::Cut(file, len as u64));
    }
    done
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    let mut held = notes();
    let done = syscall(nr::RENAMEAT2, HERE, from, HERE, to, 0 as c_long) as c_int;
    if let Some(n) = held.as_mut().filter(|_| done == 0) {
        if let (Some(from), Some(to)) = (within(n, from), within(n, to)) {
            if let Some(file) = n.names.remove(&from) {
                n.names.insert(to.clone(), file);
            }
            n.did.push(Did::Rename(from, to));
        }
    }
    done
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn unlink(path: *const c_char) -> c_int {
    let mut held = notes();
    let done = syscall(nr::UNLINKAT, HERE, path, 0 as c_long) as c_int;
    if let Some(n) = held.as_mut().filter(|_| done == 0) {
        if let Some(name) = within(n, path) {
            n.names.remove(&name);
            n.did.push(Did::Remove(name));
        }
    }
    done
}

/// A box in memory; what it takes and drops is noted
#[derive(Clone, Default)]
struct Place(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl Place {
    fn held(&self) -> MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl PieceStore for Place {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        let mut held = self.held();
        match held.get(n) {
            Some(h) if h == b => Ok(()),
            Some(_) => Err(io::ErrorKind::AlreadyExists.into()),
            None => {
                held.insert(n.into(), b.to_vec());
                note(Did::Box(n.into(), Some(b.to_vec())));
                Ok(())
            }
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.held().get(n).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> {
        Ok(self.get(n)?.into_iter().skip(o as usize).take(l as usize).collect())
    }
    fn exists(&self, n: &str) -> io::Result<bool> {
        Ok(self.held().contains_key(n))
    }
    fn delete(&self, n: &str) -> io::Result<()> {
        self.held().remove(n);
        note(Did::Box(n.into(), None));
        Ok(())
    }
    fn list(&self, p: &str) -> io::Result<Vec<String>> {
        Ok(self.held().keys().filter(|k| k.starts_with(p)).cloned().collect())
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((1 << 40, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n.max(1)
    }
}

/// What a file system may have kept of what it was told
#[derive(Clone, Copy, Debug, PartialEq)]
enum Left {
    /// the program was killed: the system has all of it
    All,
    /// the power went: only what was synced
    Synced,
    /// the power went: some of the rest, in any order, the last of it torn
    Some(u64),
}

#[derive(Clone, Default)]
struct Disk {
    /// each file as synced, and what was done to it since
    files: BTreeMap<u64, (Vec<u8>, Vec<Change>)>,
    /// the names as synced, and what was done to them since
    names: BTreeMap<String, u64>,
    since: Vec<Did>,
    /// the files and names as the running system gives them back
    seen: (BTreeMap<u64, Vec<u8>>, BTreeMap<String, u64>),
    boxed: BTreeMap<String, Vec<u8>>,
    told: BTreeSet<String>,
    counted: u64,
    asked: u64,
}

#[derive(Clone)]
enum Change {
    Write(Vec<u8>),
    /// written and lost: so many bytes that are not what they should be
    Gone(usize),
    Cut(u64),
}

fn rename_in(names: &mut BTreeMap<String, u64>, did: &Did) {
    match did {
        Did::Create(name, file) => drop(names.insert(name.clone(), *file)),
        Did::Rename(from, to) => {
            if let Some(file) = names.remove(from) {
                names.insert(to.clone(), file);
            }
        }
        Did::Remove(name) => drop(names.remove(name)),
        _ => {}
    }
}

fn change(file: &mut Vec<u8>, change: &Change) {
    match change {
        Change::Write(bytes) => file.extend_from_slice(bytes),
        Change::Gone(len) => file.resize(file.len() + len, 0),
        Change::Cut(len) => file.resize(*len as usize, 0),
    }
}

fn dir_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |x| x.0)
}

impl Disk {
    fn take(&mut self, did: &Did) {
        rename_in(&mut self.seen.1, did);
        match did {
            Did::Create(_, file) => drop(self.seen.0.insert(*file, Vec::new())),
            Did::Write(file, bytes) => change(self.seen.0.entry(*file).or_default(), &Change::Write(bytes.clone())),
            Did::Cut(file, len) => change(self.seen.0.entry(*file).or_default(), &Change::Cut(*len)),
            _ => {}
        }
        match did {
            Did::Lost(file) => {
                for c in &mut self.files.entry(*file).or_default().1 {
                    if let Change::Write(w) = c {
                        *c = Change::Gone(w.len());
                    }
                }
            }
            Did::LostDir(dir) => self.since.retain(|d| !matches!(d, Did::Create(n, _) | Did::Remove(n) | Did::Rename(_, n) if dir_of(n) == dir)),
            Did::Create(_, file) => {
                self.files.insert(*file, Default::default());
                self.since.push(did.clone());
            }
            Did::Rename(..) | Did::Remove(_) => self.since.push(did.clone()),
            Did::Write(file, bytes) => self.files.entry(*file).or_default().1.push(Change::Write(bytes.clone())),
            Did::Cut(file, len) => self.files.entry(*file).or_default().1.push(Change::Cut(*len)),
            Did::Sync(file) => {
                let (synced, since) = self.files.entry(*file).or_default();
                since.drain(..).for_each(|c| change(synced, &c));
            }
            Did::SyncDir(dir) => {
                let here = |d: &Did| match d {
                    Did::Create(n, _) | Did::Remove(n) | Did::Rename(_, n) => dir_of(n) == dir,
                    _ => false,
                };
                // a name in another folder is needed by a rename out of it
                let last = self.since.iter().rposition(here).map_or(0, |i| i + 1);
                for did in self.since.drain(..last) {
                    rename_in(&mut self.names, &did);
                }
            }
            Did::Box(name, Some(bytes)) => drop(self.boxed.insert(name.clone(), bytes.clone())),
            Did::Box(name, None) => drop(self.boxed.remove(name)),
            Did::Told(text, 0) => drop(self.told.insert(text.clone())),
            Did::Told(_, more) => self.counted += more,
            Did::Asked(more) => self.asked += more,
        }
    }

    /// The folder's files as they may be found
    fn found(&self, left: Left) -> BTreeMap<String, Vec<u8>> {
        let mut rng = Rng(if let Left::Some(seed) = left { seed } else { 0 });
        if left == Left::All {
            return self.seen.1.iter().map(|(name, file)| (name.clone(), self.seen.0.get(file).cloned().unwrap_or_default())).collect();
        }
        let mut names = self.names.clone();
        let kept = match left {
            Left::All => self.since.len(),
            Left::Synced => 0,
            Left::Some(_) => rng.below(self.since.len() as u64 + 1) as usize,
        };
        self.since[..kept].iter().for_each(|d| rename_in(&mut names, d));
        let mut out = BTreeMap::new();
        for (name, file) in names {
            let (mut bytes, since) = self.files.get(&file).cloned().unwrap_or_default();
            let n = since.len();
            for (i, c) in since.iter().enumerate() {
                match (left, c) {
                    (Left::Synced, _) => {}
                    (Left::Some(_), Change::Write(w)) => match rng.below(4) {
                        // written, not written with nothing after it, a hole
                        // where it should be, or the first part of it
                        0 | 1 => bytes.extend_from_slice(w),
                        2 => bytes.resize(bytes.len() + w.len(), 0),
                        _ if i + 1 == n => bytes.extend_from_slice(&w[..rng.below(w.len() as u64) as usize]),
                        _ => break,
                    },
                    (_, c) => change(&mut bytes, c),
                }
            }
            out.insert(name, bytes);
        }
        out
    }
}

fn keys(who: u8) -> Keys {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}

/// One history at a time, and whether pages out of use stay during it
fn one(spares: bool) -> MutexGuard<'static, ()> {
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    SPARES.store(spares, std::sync::atomic::Ordering::Relaxed);
    one
}

/// Changes go into pages every few, and pages out of use are cleared at once,
/// so that both happen in every history
fn small(db: &Db) -> Result<(), commonty_records_store::Error> {
    let mut store = db.store()?;
    store.replica.flush_at = 3;
    // clearing them syncs the folder, which would hide that the journal did not
    if !SPARES.load(std::sync::atomic::Ordering::Relaxed) {
        store.replica.spare_pages = 0;
    }
    Ok(())
}

fn open(dir: &Path, who: u8) -> Result<Db, commonty_records_store::Error> {
    let db = Db::open(dir, keys(who), Box::new(|_| Standing::Now), Indexes::default())?;
    small(&db)?;
    Ok(db)
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

/// What the store itself holds, whatever the read copy shows
fn held(db: &Db) -> (BTreeSet<String>, u64) {
    let store = db.store().unwrap();
    let (mut texts, mut total) = (BTreeSet::new(), 0);
    store.replica.cells().each(|k, v| {
        let last = &v[v.len() - 1].bytes;
        match &*k.field {
            "text" => drop(texts.insert(String::from_utf8_lossy(last).into_owned())),
            "plays" => total += u64::from_le_bytes(last.as_slice().try_into().unwrap()),
            _ => {}
        }
    });
    (texts, total)
}

/// The journal goes bad after its last entry
fn spoil(at: &Path) -> Result<(), String> {
    let log = std::fs::read(at.join("log")).unwrap();
    let journal = at.join(format!("journal-{}", log.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    let mut file = std::fs::OpenOptions::new().append(true).open(journal).map_err(|_| "its journal is not there though it opened")?;
    io::Write::write_all(&mut file, &[9; 40]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    let _ = std::fs::remove_file(at.join("view"));
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// a record of its own for each text
    Write,
    Count,
    Sync,
    Checkpoint,
    /// the other device
    OtherSync,
    OtherWrite,
    OtherCheckpoint,
    /// a sync has read what the other wrote and waits for the box: whatever
    /// comes next happens before it goes on
    Hear,
    Reopen,
    /// it is silent for half a year, and the other sets it aside
    Away,
    /// the journal goes bad and is recovered from
    Recover,
}

fn steps(seed: u64) -> Vec<Step> {
    let mut rng = Rng(seed);
    let any = |rng: &mut Rng| match rng.below(100) {
        0..=27 => Step::Write,
        28..=41 => Step::Count,
        42..=57 => Step::Sync,
        58..=63 => Step::Checkpoint,
        64..=71 => Step::OtherSync,
        72..=76 => Step::OtherWrite,
        77..=79 => Step::OtherCheckpoint,
        80..=84 => Step::Reopen,
        85..=90 => Step::Away,
        _ => Step::Recover,
    };
    (0..20).map(|_| any(&mut rng)).collect()
}

/// The same of ordinary days alone: nothing goes bad and no one is away long
fn plain_steps(seed: u64) -> Vec<Step> {
    steps(seed).into_iter().map(|s| if matches!(s, Step::Away | Step::Recover) { Step::OtherCheckpoint } else { s }).collect()
}

/// One history of a device, with another beside it on the same box; what was
/// done to its folder and to the box
fn history(steps: &[Step], dir: &Path) -> Vec<Did> {
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, beside) = (dir.join("a"), dir.join("b"));
    for d in [&at, &beside] {
        let _ = std::fs::remove_dir_all(d);
    }
    let mut b = open(&beside, 12).unwrap();
    std::fs::create_dir_all(at.join("tmp")).unwrap();
    *notes() = Some(Notes { root: at.to_str().unwrap().into(), ..Notes::default() });
    let mut a = Some(open(&at, 11).unwrap());
    // a checkpoint reads the device's own clock
    let mut now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    let sync = |db: &mut Db, now: u64| {
        let _ = db.syncer().unwrap().sync_at(&boxes, now);
        db.refresh().unwrap();
    };
    for (step, what) in steps.iter().enumerate() {
        let db = a.get_or_insert_with(|| open(&at, 11).unwrap());
        match what {
            Step::Write => {
                let text = format!("a{step}");
                note(Did::Asked(0));
                db.edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                    // so much that a few records fill pages of their own
                    e.put(id, BULK, "x".repeat(3000));
                })
                .unwrap();
                note(Did::Told(text, 0));
            }
            Step::Count => {
                note(Did::Asked(1));
                db.edit(&T, |e| e.count(SONG, PLAYS, 1)).unwrap();
                note(Did::Told(String::new(), 1));
            }
            Step::Sync => sync(db, now),
            Step::Checkpoint => drop(db.checkpoint(&boxes)),
            Step::Hear => {
                let theirs: Vec<_> = b.store().unwrap().replica.batches().map(|(l, n, s)| (l, n, s.to_vec())).collect();
                for (log, n, sealed) in theirs {
                    db.store().unwrap().replica.receive(log, n, &sealed);
                }
            }
            Step::OtherSync => sync(&mut b, now),
            Step::OtherCheckpoint => drop(b.checkpoint(&boxes)),
            Step::OtherWrite => {
                b.edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, format!("b{step}"));
                })
                .unwrap();
            }
            Step::Reopen => a = None,
            Step::Away => {
                sync(&mut b, now);
                now += 200 * DAY;
                sync(&mut b, now);
            }
            Step::Recover => {
                drop(a.take());
                spoil(&at).unwrap();
                a = Some(Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap().0);
            }
        }
    }
    drop(a);
    let noted = notes().take().unwrap();
    noted.did
}

/// Opens what was found and says what is wrong with it
fn judge(disk: &Disk, left: Left, again: bool, dir: &Path) -> Result<Option<String>, String> {
    let (at, new) = (dir.join("found"), dir.join("new"));
    for d in [&at, &new] {
        let _ = std::fs::remove_dir_all(d);
        std::fs::create_dir_all(d.join("tmp")).unwrap();
    }
    for (name, bytes) in disk.found(left) {
        std::fs::write(at.join(name), bytes).unwrap();
    }
    let recover = || Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default());
    let mut a = match open(&at, 11) {
        Ok(a) => a,
        // the history damages the journal itself, and a kill may come before
        // it has recovered
        Err(e) if e.to_string().contains("damaged") => recover().map_err(|e| format!("does not recover: {e}"))?.0,
        Err(e) => return Err(format!("does not open: {e}")),
    };
    let check = |what: &str, texts: &BTreeSet<String>, total: Option<u64>, waiting: &[String]| {
        let lost: Vec<&String> = disk.told.iter().filter(|t| !texts.contains(*t) && !waiting.contains(t)).collect();
        if !lost.is_empty() {
            return Err(format!("{what} lacks {lost:?}, confirmed"));
        }
        match total {
            Some(total) if total < disk.counted || total > disk.asked => Err(format!("{what} counts {total}; confirmed {}, asked {}", disk.counted, disk.asked)),
            _ => Ok(()),
        }
    };
    let (there, _) = held(&a);
    // said, and the rest judged all the same: a sync may bring it back
    let mut before = check("until it has synced, the store", &there, None, &[]).err();
    if before.is_some() && a.edit(&T, |e| e.put(SONG, TEXT, "until")).is_err() {
        before = before.map(|b| format!("{b}, and takes no change"));
    }
    let there = held(&a).0;
    if texts(&a) != there {
        return Err(format!("the read copy shows {:?}, the store holds {there:?}", texts(&a)));
    }
    // and once more, before any sync
    if again {
        drop(a);
        spoil(&at)?;
        a = recover().map_err(|e| format!("does not recover again: {e}"))?.0;
        drop(a);
        a = open(&at, 11).map_err(|e| format!("does not open once recovered: {e}"))?;
        if before.is_none() {
            check("recovered again, the store", &held(&a).0, None, &[])?;
        }
    }
    let later = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64 + 5000 * DAY;
    let place = Place(Arc::new(Mutex::new(disk.boxed.clone())));
    let boxes: [&dyn PieceStore; 1] = [&place];
    for _ in 0..2 {
        a.syncer().unwrap().sync_at(&boxes, later).map_err(|e| format!("does not sync: {e}"))?;
    }
    a.refresh().map_err(|e| e.to_string())?;
    let mut c = open(&new, 13).map_err(|e| e.to_string())?;
    c.syncer().unwrap().sync_at(&boxes, later).map_err(|e| format!("a new device does not sync: {e}"))?;
    c.refresh().map_err(|e| e.to_string())?;
    let waiting: Vec<String> = a.unsent().iter().filter_map(|u| String::from_utf8(u.value.clone()?).ok()).collect();
    // what was counted and could not be told is put to the person
    let doubtful = a.unsent().iter().any(|u| u.field == "plays");
    for (who, db) in [("the device after a sync", &a), ("a new device", &c)] {
        let (there, total) = held(db);
        check(who, &there, (!doubtful).then_some(total), &waiting)?;
        if texts(db) != there {
            return Err(format!("{who}: the read copy shows {:?}, the store holds {there:?}", texts(db)));
        }
    }
    // it is written to as before, and what is written stays
    a.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, TEXT, "after");
    })
    .map_err(|e| format!("takes no change: {e}"))?;
    drop(a);
    let a = open(&at, 11).map_err(|e| format!("does not open a second time: {e}"))?;
    match held(&a).0.contains("after") {
        true => Ok(before),
        false => Err("lost what was written after".into()),
    }
}

/// Every moment of one history; the first thing wrong of each kind, by kind.
/// `spoils`: whether the journal then goes bad too
fn every_moment(steps: &[Step], spoils: bool, only: Option<&str>, dir: &Path) -> BTreeMap<String, String> {
    let did = history(steps, dir);
    let mut disk = Disk::default();
    let mut wrong = BTreeMap::new();
    for (i, d) in did.iter().enumerate() {
        disk.take(d);
        // nothing on the disk changed
        if matches!(d, Did::Asked(..) | Did::Box(..)) || !disk.names.contains_key("log") {
            continue;
        }
        for left in [Left::All, Left::Synced, Left::Some((i as u64) << 20), Left::Some((i as u64) << 20 ^ 1)] {
            for again in [false, true] {
                if (again && !spoils) || (spoils && left != Left::All && again != (i % 2 == 0)) {
                    continue;
                }
                let Some(why) = judge(&disk, left, again, dir).unwrap_or_else(Some) else { continue };
                let kind: String = why.chars().filter(|c| !c.is_ascii_digit()).take(40).collect();
                if only.is_some_and(|k| k != kind) {
                    continue;
                }
                let around: Vec<String> = did[i.saturating_sub(5)..=i].iter().map(|d| format!("{d:?}").chars().take(90).collect()).collect();
                wrong.entry(kind).or_insert(format!("moment {i} of {}, left {left:?}, recovered again {again}: {why}\n    {}", did.len(), around.join("\n    ")));
                if only.is_some() {
                    return wrong;
                }
            }
        }
    }
    wrong
}

/// The fewest steps that still show what is wrong
fn shortest(steps: &[Step], spoils: bool, kind: &str, dir: &Path) -> Vec<Step> {
    let mut steps = steps.to_vec();
    let mut size = steps.len() / 2;
    while size > 0 {
        let mut at = 0;
        while at < steps.len() {
            let mut fewer = steps.clone();
            fewer.drain(at..(at + size).min(steps.len()));
            match every_moment(&fewer, spoils, Some(kind), dir).is_empty() {
                true => at += size,
                false => steps = fewer,
            }
        }
        size /= 2;
    }
    steps
}

/// So many histories from a seed on, every moment of each, cut down where one
/// is wrong
fn search(from: u64, n: u64, spoils: bool, steps: fn(u64) -> Vec<Step>) {
    let _one = one(false);
    let home = if Path::new("/dev/shm").is_dir() { PathBuf::from("/dev/shm") } else { std::env::temp_dir() };
    let dir = tempfile::TempDir::new_in(home).unwrap();
    let mut wrong = Vec::new();
    let mut known = BTreeSet::new();
    for seed in from..from + n {
        let steps = steps(seed);
        for (kind, why) in every_moment(&steps, spoils, None, dir.path()) {
            if known.insert(kind.clone()) {
                let short = shortest(&steps, spoils, &kind, dir.path());
                let why = every_moment(&short, spoils, Some(&kind), dir.path()).remove(&kind).unwrap_or(why);
                println!("seed {seed}: {short:?}\n  {why}\n");
                wrong.push(kind);
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

/// In ordinary use, whenever the power goes, nothing confirmed is lost
#[test]
fn the_power_goes_on_an_ordinary_day() {
    search(env("POWER_FROM", 0), env("POWER_SEEDS", 1), false, plain_steps);
}

/// Two checkpoints settle, pages of the first are cleared out, and a change
/// follows at once
#[test]
fn the_power_goes_as_pages_are_cleared() {
    use Step::*;
    short(false, &[Write, Write, Write, Write, Checkpoint, OtherSync, Sync, Write, Write, Checkpoint, OtherSync, Sync, Write, Sync, Write]);
}

/// The other's agreement settles a checkpoint, the journal is written anew,
/// and a change is made before the sync that read it goes on
#[test]
fn the_power_goes_on_a_change_while_a_checkpoint_settles() {
    use Step::*;
    for spares in [false, true] {
        short_with(spares, false, &[Sync, OtherWrite, OtherSync, Sync, OtherSync, Write, Write, Checkpoint, Sync, OtherSync, Hear, Write, Write, Sync]);
    }
}

#[test]
fn the_power_goes_at_every_moment() {
    search(env("POWER_FROM", 0), env("POWER_SEEDS", 2), true, steps);
}

/// One short history, every moment of it
fn short(spoils: bool, steps: &[Step]) {
    short_with(false, spoils, steps);
}

fn short_with(spares: bool, spoils: bool, steps: &[Step]) {
    let _one = one(spares);
    let home = if Path::new("/dev/shm").is_dir() { PathBuf::from("/dev/shm") } else { std::env::temp_dir() };
    let dir = tempfile::TempDir::new_in(home).unwrap();
    let wrong: Vec<String> = every_moment(steps, spoils, None, dir.path()).into_values().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Killed once the new log is named and before that is noted, the next change
/// of log takes the same name, and the journal in use is deleted
#[test]
fn a_recovery_stopped_and_then_another() {
    short(true, &[Step::Recover]);
}

/// The new log's journal is not synced before the log is named
#[test]
fn a_recovery_after_a_sync() {
    short(true, &[Step::Write, Step::Sync, Step::Recover]);
}

/// Set aside, and stopped before the new log is begun
#[test]
fn a_return_after_half_a_year() {
    short(true, &[Step::Checkpoint, Step::Away, Step::Write, Step::Sync]);
}

/// Sent, and stopped before that is noted
#[test]
fn a_count_sent_and_then_a_recovery() {
    short(true, &[Step::OtherCheckpoint, Step::Count, Step::OtherCheckpoint, Step::Checkpoint]);
}

/// What the other wrote had arrived and was shown, and was not yet on the disk
#[test]
fn what_arrived_as_the_power_went_is_not_shown_alone() {
    short(true, &[Step::Write, Step::Write, Step::OtherWrite, Step::Recover, Step::OtherSync, Step::Sync]);
}

/// A sync to the disk fails, each one of a short history in turn, and the next
/// one is called done though what the first was to keep never arrives. The
/// device is opened again after it was told, and goes on; then the power goes.
/// All that was confirmed is there, before the failure and after it
#[test]
fn a_sync_to_the_disk_fails_and_then_the_power_goes() {
    let _one = one(false);
    let home = if Path::new("/dev/shm").is_dir() { PathBuf::from("/dev/shm") } else { std::env::temp_dir() };
    let dir = tempfile::TempDir::new_in(home).unwrap();
    let mut wrong = BTreeMap::new();
    let (mut told, mut failed) = (0, 0);
    // each in turn is a long search: every so many here, and all by night
    for fails in (env("SYNC_FROM", 3)..).step_by(env("SYNC_EVERY", 12).max(1) as usize) {
        let at = dir.path().join("a");
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(at.join("tmp")).unwrap();
        let place = Place::default();
        let boxes: [&dyn PieceStore; 1] = [&place];
        *notes() = Some(Notes { root: at.to_str().unwrap().into(), fails: Some(fails), ..Notes::default() });
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
        let mut a = None;
        for step in 0..12 {
            // as an app does that is opened again
            let db = match a.take() {
                Some(db) => a.insert(db),
                None => match open(&at, 11).or_else(|_| open(&at, 11)) {
                    Ok(db) => a.insert(db),
                    Err(e) => panic!("sync {fails} failed: does not open again: {e}"),
                },
            };
            let text = format!("a{step}");
            note(Did::Asked(1));
            let wrote = db.edit(&T, |e| {
                let id = e.new_record();
                e.put(id, TEXT, &text);
                e.put(id, BULK, "x".repeat(3000));
                e.count(SONG, PLAYS, 1);
            });
            if wrote.is_ok() {
                told += 1;
                note(Did::Told(text, 0));
                note(Did::Told(String::new(), 1));
            }
            let synced = match step {
                5 => db.checkpoint(&boxes).is_ok(),
                3 | 7 | 9 => db.syncer().unwrap().sync_at(&boxes, now).is_ok(),
                _ => true,
            };
            if wrote.is_err() || !synced || step == 8 {
                a = None;
            }
        }
        drop(a);
        let noted = notes().take().unwrap();
        if noted.fails.is_some() {
            break;
        }
        failed += 1;
        let mut disk = Disk::default();
        for (i, d) in noted.did.iter().enumerate() {
            disk.take(d);
            if !matches!(d, Did::Told(..) | Did::Sync(_) | Did::SyncDir(_)) || !disk.names.contains_key("log") {
                continue;
            }
            for left in [Left::Synced, Left::All] {
                if let Some(why) = judge(&disk, left, false, dir.path()).unwrap_or_else(Some) {
                    let kind: String = why.chars().filter(|c| !c.is_ascii_digit()).take(40).collect();
                    wrong.entry(kind).or_insert(format!("sync {fails} failed, moment {i} of {}, left {left:?}: {why}", noted.did.len()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(failed > 5 && told >= 10 * failed, "{failed} failed, {told} confirmed");
}

/// Written after a sync, and the journal then goes bad twice before the next:
/// that sync brings all of it over
#[test]
fn a_journal_goes_bad_twice_before_a_sync() {
    use Step::*;
    short(true, &[Sync, Write, Write, Write, Write, Write, Write, Write, Write]);
}
