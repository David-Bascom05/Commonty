use std::collections::{BTreeMap,BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// What a box offers: named blobs it stores and returns, nothing more. It never
// sees a key; everything it holds is pieces, signed stripe records and sealed
// indexes. Names are relative paths such as "pieces/ab/<bundle>.0".
/// A store's own word that it holds no such name: a box's authenticated
/// answer, a local disk's, never the path's. Repair counts a holder as having
/// lost a piece only on this (or on bytes that fail their fingerprint);
/// anything else, a forged or unreadable answer or a transport error among
/// them, is silence
#[derive(Debug)]
pub struct Absent(pub String);
impl std::fmt::Display for Absent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: not held", self.0)
    }
}
impl std::error::Error for Absent {}

pub fn absent(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, Absent(name.to_string()))
}

/// Whether an error is a store's own word that the name is absent: `absent`,
/// or the local file system's (an OS error)
pub fn says_absent(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
        && (e.raw_os_error().is_some() || e.get_ref().is_some_and(|i| i.is::<Absent>()))
}

/// This device's or box's own word that it did not ask: its allowance for the
/// relay is spent (relay_budget.rs in core/storage/net). It says nothing of the
/// store it was for, which is neither silent nor gone nor full by it
#[derive(Debug)]
pub struct NotAsked(pub String);
impl std::fmt::Display for NotAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NotAsked {}

/// WouldBlock, as before the marker; other errors of that kind (a busy box, an
/// index being rebuilt) are answers and carry none
pub fn unasked(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, NotAsked(why))
}

pub fn not_asked(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<NotAsked>()) || gave_way(e)
}

/// Not asked because this device had a change to make first: it is asked at
/// the next sync
#[derive(Debug)]
struct GaveWay;
impl std::fmt::Display for GaveWay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a change on this device went first")
    }
}
impl std::error::Error for GaveWay {}

pub fn giving_way() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, GaveWay)
}

pub fn gave_way(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<GaveWay>())
}

/// How the calls to boxes made on a thread are to be treated, for the
/// threads it starts to ask several side by side: the app's calls give way to
/// a change, or are not waited for long (app/device, net.rs)
pub trait Carry: Send + Sync {
    fn within(&self, f: &mut dyn FnMut());
}

type Carried = Option<std::sync::Arc<dyn Carry>>;
static CARRY: std::sync::OnceLock<fn() -> Carried> = std::sync::OnceLock::new();

/// Said once by who treats them
pub fn carry_with(f: fn() -> Carried) {
    let _ = CARRY.set(f);
}

/// This thread's way, to give to `carry_on` on another
pub fn carried() -> Carried {
    CARRY.get().and_then(|f| f())
}

pub fn carry_on<T>(way: &Carried, f: impl FnOnce() -> T) -> T {
    let Some(way) = way else { return f() };
    let (mut f, mut out) = (Some(f), None);
    way.within(&mut || out = f.take().map(|f| f()));
    out.expect("run once")
}

/// The answers of a store that keeps no retention: every question about
/// commits, pins, grants and receipts is "no". For stores that really are
/// none (a directory of join mail, a test's memory); a store that wraps
/// another passes each question on instead, and the trait has no defaults so
/// that one which forgets does not compile.
#[macro_export]
macro_rules! no_retention {
    () => {
        fn retention_capability(&self) -> std::io::Result<bool> { Ok(false) }
        fn commit_recovery(&self, _: &str, _: &[u8], _: &[(String, [u8; 32])]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no recovery admission authority"))
        }
        fn commit_recovery_listed(&self, _: &str, _: &[u8], _: &$crate::recovery_list::ListRef) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no chunked recovery admission"))
        }
        fn retention_protected(&self, _: &str) -> std::io::Result<bool> { Ok(false) }
        fn latch_protection(&self, _: &str) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no protection policy authority"))
        }
        fn protection_receipt(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no signed protection latch"))
        }
        fn authority_key(&self) -> std::io::Result<[u8; 32]> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no retention authority"))
        }
        fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no shared retention authority"))
        }
        fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no shared retention authority"))
        }
        fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no verified expiry inventory"))
        }
        fn recovery_receipt(&self, _: &str, _: u64) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no durable receipt authority"))
        }
        fn admit_recovery_certificate(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no recovery certificate authority"))
        }
        fn reserve_capacity(&self, _: &str, _: u64) -> std::io::Result<u64> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no capacity authority"))
        }
        fn capacity_grant(&self, _: &str) -> std::io::Result<u64> { Ok(0) }
        fn charged_usage(&self, _: &str) -> std::io::Result<u64> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no authoritative usage"))
        }
    };
}

/// A page of `names` (PieceStore::list_page) for a store that lists whole
pub fn page_of(mut names: Vec<String>, after: &str, limit: usize) -> io::Result<Vec<String>> {
    if limit == 0 || limit > 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "inventory page limit must be 1..=1024"));
    }
    names.sort();
    names.dedup();
    Ok(names.into_iter().filter(|n| n.as_str() > after).take(limit).collect())
}

pub trait PieceStore: Send + Sync {
    // whole or not at all: a crash leaves the old blob or none, never part
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn get(&self, name: &str) -> io::Result<Vec<u8>>;
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>>;
    fn exists(&self, name: &str) -> io::Result<bool>;
    fn delete(&self, name: &str) -> io::Result<()>;
    // names under a directory prefix such as "stripes/"
    fn list(&self, prefix: &str) -> io::Result<Vec<String>>;
    /// Lexical page; callers use the last name as the next exclusive cursor.
    /// Mutating inventories require a new pass to observe earlier insertions.
    fn list_page(&self,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>>;

    fn free(&self) -> io::Result<u64>;
    // free and total bytes; a total of 0 is a box that does not say
    fn space(&self) -> io::Result<(u64, u64)>;
    // a box's other disks than this one: each number, free and total bytes,
    // and whether it is up; none for a store of one disk, and for a box too
    // old to say (commonty_storage_core::disks::disks_or_one)
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>>;
    // Something says the box may be back: whatever held its questions back
    // for not answering is forgotten, and the next one is asked
    fn ask_again(&self) {}
    // the same on a guess alone, so at most once an hour: a box that is in
    // fact gone costs the relay's day no more than 24 frames by it
    fn ask_again_hourly(&self) {}
    // whether the store takes account chains from a checkpoint (CTYACCT2,
    // storage.md, Checkpoints): a box says so (`FEATURE_CHECKPOINTS`), one
    // too old to read them answers without saying; an error is neither (ask
    // again). A store that checks no chain takes any
    fn takes_checkpoints(&self) -> io::Result<bool>;
    // whether the store keeps records (records.md, Boxes): each object written
    // once, and a dropped one kept for 90 days. A box says so
    // (`FEATURE_RECORDS`); one that does not is never written records
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    // whether it takes shared spaces of any kind, those it has no name for
    // too (accounts.md, The access record): a box says so (`FEATURE_KINDS`),
    // one that does not is from before
    fn takes_later_kinds(&self) -> io::Result<bool> {
        Ok(false)
    }
    fn retention_capability(&self) -> io::Result<bool>;
    fn commit_recovery(&self, _name: &str, _bytes: &[u8], _dependencies: &[(String, [u8; 32])]) -> io::Result<()>;
    /// The same commit with its pins as a chunk list (recovery_list::split of
    /// the sorted pins, names relative to the commit's namespace), each chunk
    /// already stored there under `recovery/metadata/`. A list of any length
    /// travels as its small index.
    fn commit_recovery_listed(&self, _name: &str, _bytes: &[u8], _list: &crate::recovery_list::ListRef) -> io::Result<()>;
    fn retention_protected(&self, _namespace: &str) -> io::Result<bool>;
    fn latch_protection(&self, _namespace: &str) -> io::Result<()>;
    fn protection_receipt(&self, _namespace:&str)->io::Result<Vec<u8>>;
    fn authority_key(&self) -> io::Result<[u8; 32]>;
    fn shared_challenge(&self, _namespace: &str) -> io::Result<[u8; 32]>;
    fn authorize_shared(&self, _namespace: &str, _commit: [u8; 32], _authorization: &[u8]) -> io::Result<()>;
    fn retirement_proof(&self, _name: &str) -> io::Result<Vec<u8>>;
    fn recovery_receipt(&self, _name: &str, _epoch: u64) -> io::Result<Vec<u8>>;
    fn admit_recovery_certificate(&self, _name: &str, _bytes: &[u8]) -> io::Result<()>;
    fn reserve_capacity(&self, _namespace: &str, _desired_total_bytes: u64) -> io::Result<u64>;
    fn capacity_grant(&self, _namespace: &str) -> io::Result<u64>;
    fn charged_usage(&self, _namespace: &str) -> io::Result<u64>;
}

impl DirStore {
    // protection off: the value itself and nothing beside it, flushed as
    // strictly as the retained one is
    fn put_plain(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if crate::retention::commit_namespace(name).is_some() || crate::retention::certificate_namespace(name).is_some() {
            return Err(crate::protection::refuse());
        }
        let dest = self.root.join(name);
        // the same bytes again: only flushed, as an earlier try may have
        // stopped before it was
        let same = at("unchanged", match read_blob(&dest, bytes.len() as u64) {
            Ok(held) => Ok(held == bytes),
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData) => Ok(false),
            Err(e) => Err(e),
        })?;
        if same {
            at("flush", sync_file(&dest))?;
        } else {
            at("write", atomic_write(&self.root, name, bytes, self.faults.as_deref()))?;
        }
        at("flush", crate::retention::sync_parents(&self.root, dest.parent().unwrap_or(&self.root)))
    }

    fn delete_plain(&self, name: &str) -> io::Result<()> {
        self.remove_flushed(name)
    }

    // a name gone, and gone after a power cut: also one found gone, as the
    // delete before may have failed after it was removed
    fn remove_flushed(&self, name: &str) -> io::Result<()> {
        let path = self.root.join(name);
        match crate::nofollow::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        match sync_dir(path.parent().unwrap_or(&self.root)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => at("flush", r),
        }
    }

    // the authority's own admission; the pin list is the ledger's from here
    fn commit_local(&self, name: &str, bytes: &[u8], dependencies: crate::retention::Dependencies<'_>) -> io::Result<()> {
        if !crate::protection::ON { return Err(crate::protection::refuse()); }
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        {
            let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
            let _disk_lock = mutation_lock(&self.root)?;
            self.checked_name(name)?;
            crate::retention::admit_commit(self, name, bytes, dependencies)?;
        }
        self.put(name, bytes)
    }
}

/// The namespace a commit's chunked pins (and their chunks) are relative to.
fn listed_prefix(name: &str) -> io::Result<&str> {
    name.split_once("recovery/commits/").map(|(prefix, _)| prefix)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a recovery commit"))
}

/// Bound allocation even for sparse/corrupt legacy files. The limit includes
/// historical 64 MiB pieces; callers with smaller wire frames use a tighter cap.
pub(crate) fn read_blob(path:&Path,limit:u64)->io::Result<Vec<u8>> {
    let file=crate::nofollow::open(path)?;let size=file.metadata()?.len();
    if size>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"stored blob exceeds supported read budget"));}
    let mut bytes=Vec::with_capacity(size as usize);file.take(limit+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"stored blob grew past read budget"));}Ok(bytes)
}

// what a box's free-space answer says it can do, in a third word after free
// and total bytes: it takes account chains from a checkpoint
pub const FEATURE_CHECKPOINTS: u64 = 1;
// it takes shared spaces of a kind it has no name for
pub const FEATURE_KINDS: u64 = 2;
// it keeps records by their rules
pub const FEATURE_RECORDS: u64 = 4;
// each its own bit: a box that says one must not seem to say another
const _: () = assert!(FEATURE_CHECKPOINTS + FEATURE_KINDS + FEATURE_RECORDS == 7);

fn check_name(name: &str) -> io::Result<()> {
    let ok = !name.is_empty()
        && name.len()<=4096
        && !name.starts_with('/')
        && !name.contains(['\\', '\0'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && part.len()<=255 && part != "." && part != "..");
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "bad blob name"))
    }
}

// Injected crashes, for the crash tests: every write step counts down, and
// when the count reaches zero that step fails and so does everything after,
// as if the machine stopped there.
#[derive(Default)]
pub struct Faults {
    countdown: AtomicU64,
    armed: AtomicBool,
    crashed: AtomicBool,
    // the failure is a full disk's, not a machine that stopped
    full: AtomicBool,
    // the next failure is the only one
    once: AtomicBool,
    pub steps: AtomicU64,
    /// the file system gives a file no second name (Android)
    pub no_links: AtomicBool,
    /// no room for a bundle's copy under another name
    pub no_room: AtomicBool,
}

impl Faults {
    pub fn crash_after(&self, steps: u64) {
        self.full.store(false, Ordering::SeqCst);
        self.once.store(false, Ordering::SeqCst);
        self.countdown.store(steps, Ordering::SeqCst);
        self.armed.store(true, Ordering::SeqCst);
        self.crashed.store(false, Ordering::SeqCst);
    }
    /// The same, as a disk with no room left: each step from then on fails
    /// as one does, and what a failed write leaves is taken away
    pub fn full_after(&self, steps: u64) {
        self.crash_after(steps);
        self.full.store(true, Ordering::SeqCst);
    }
    /// One step fails so and those after it do not: a full disk with room again
    pub fn fail_after(&self, steps: u64) {
        self.full_after(steps);
        self.once.store(true, Ordering::SeqCst);
    }
    /// Whether what was set is still to come
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::SeqCst) && !self.crashed.load(Ordering::SeqCst)
    }
    fn failure(&self) -> io::Error {
        if self.full.load(Ordering::SeqCst) { io::ErrorKind::StorageFull.into() } else { io::Error::other("crashed") }
    }
    pub fn disarm(&self) {
        self.armed.store(false, Ordering::SeqCst);
        self.crashed.store(false, Ordering::SeqCst);
    }
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::SeqCst) && !self.full.load(Ordering::SeqCst)
    }
    pub fn step(&self) -> io::Result<()> {
        self.steps.fetch_add(1, Ordering::SeqCst);
        if self.crashed.load(Ordering::SeqCst) {
            return Err(self.failure());
        }
        // one atomic step: writers run in parallel, and a separate check and
        // decrement let two of them slip past zero together
        if self.armed.load(Ordering::SeqCst) {
            let mut c = self.countdown.load(Ordering::SeqCst);
            loop {
                if c == 0 && self.once.load(Ordering::SeqCst) {
                    self.armed.store(false, Ordering::SeqCst);
                    return Err(self.failure());
                }
                if c == 0 {
                    self.crashed.store(true, Ordering::SeqCst);
                    return Err(self.failure());
                }
                match self
                    .countdown
                    .compare_exchange(c, c - 1, Ordering::SeqCst, Ordering::SeqCst)
                {
                    Ok(_) => break,
                    Err(now) => c = now,
                }
            }
        }
        Ok(())
    }
}

// The write path shared by boxes and the device's own files: a temp file
// written, flushed to disk, renamed over the name, and the directory flushed.
// which step of a store write failed, said with its error (a box's answer
// carries it to the device)
fn at<T>(what: &str, r: io::Result<T>) -> io::Result<T> {
    r.map_err(|e| io::Error::new(e.kind(), format!("{what}: {e}")))
}

/// A file's bytes flushed to the disk. Windows flushes only through a
/// handle open for writing (a read-only one is refused: Access is denied).
pub fn sync_file(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return OpenOptions::new().write(true).open(path)?.sync_all();
    #[cfg(not(windows))]
    return crate::nofollow::open(path)?.sync_all();
}

/// A directory's entries flushed to the disk. Windows opens no directory as a
/// file (Access is denied) and NTFS journals renames itself: nothing to do
/// there. macOS's sync_all is F_FULLFSYNC, which a directory refuses with
/// EINVAL: plain fsync there, which is what a directory supports.
pub fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(all(unix, not(target_vendor = "apple")))]
    return File::open(path)?.sync_all();
    #[cfg(target_vendor = "apple")]
    return match rustix::fs::fsync(&File::open(path)?) {
        Ok(()) | Err(rustix::io::Errno::INVAL) | Err(rustix::io::Errno::NOTSUP) => Ok(()),
        Err(e) => Err(e.into()),
    };
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn atomic_write(
    root: &Path,
    name: &str,
    bytes: &[u8],
    faults: Option<&Faults>,
) -> io::Result<()> {
    write_whole(root, name, bytes, faults, true)
}

// Whole or not at all, as `atomic_write`, but left to the system to put on
// the disk: after a crash the name holds these bytes, the ones before, or
// (on a file system that reorders a rename before data) none it can read
pub(crate) fn write_unflushed(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    write_whole(root, name, bytes, None, false)
}

pub(crate) fn write_whole(
    root: &Path,
    name: &str,
    bytes: &[u8],
    faults: Option<&Faults>,
    flushed: bool,
) -> io::Result<()> {
    let step = |f: Option<&Faults>| f.map_or(Ok(()), |f| f.step());
    let dest = root.join(name);
    let dir = dest.parent().unwrap_or(root).to_path_buf();
    fs::create_dir_all(&dir)?;
    let tmp_dir = root.join("tmp");
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(&tmp_dir)?;
    let nonce: u64 = crate::crypto::random_bytes::<8>()
        .map(u64::from_le_bytes)
        .map_err(|_| io::Error::other("no randomness"))?;
    let tmp = tmp_dir.join(format!("{nonce:016x}"));
    let done = write_and_rename(&tmp, &dest, bytes, faults, flushed);
    // (a crash, played by `faults`, takes nothing away)
    if done.is_err() && !faults.is_some_and(|f| f.crashed()) {
        let _ = fs::remove_file(&tmp);
    }
    done?;
    step(faults)?;
    if flushed {
        sync_dir(&dir)?;
    }
    Ok(())
}

fn write_and_rename(tmp: &Path, dest: &Path, bytes: &[u8], faults: Option<&Faults>, flushed: bool) -> io::Result<()> {
    let step = |f: Option<&Faults>| f.map_or(Ok(()), |f| f.step());
    step(faults)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // readable by this user alone from the first moment: keys go through here
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(tmp)?;
    let half = bytes.len() / 2;
    step(faults)?;
    f.write_all(&bytes[..half])?;
    step(faults)?;
    f.write_all(&bytes[half..])?;
    step(faults)?;
    if flushed {
        f.sync_all()?;
    }
    drop(f);
    step(faults)?;
    fs::rename(tmp, dest)?;
    crate::note_change(dest);
    crate::note_change(tmp);
    Ok(())
}

// Capture-on-write flushes every admitted value, including health records
// and catalog marks. There is no volatile bypass around retained storage.
pub fn flushes(_name: &str) -> bool {
    true
}

const MARKER: &str = "commonty-box";

// All cooperating writers, including separate repair/server processes, lock
// the stable marker for each mutation. Never hold this across a store's
// lifetime: several handles to a disk are normal.
fn mutation_lock(root: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).open(root.join(MARKER))?;
    exclusive_file_lock(file)
}

// how long a lock is waited for where the system does not wait itself
#[cfg(any(windows, test))]
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(any(windows, test))]
fn wait_for_lock(file: &File, most: std::time::Duration) -> io::Result<()> {
    let began = std::time::Instant::now();
    while !crate::folder::try_lock(file)? {
        if began.elapsed() >= most {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "another program has the lock"));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

/// Lock a stable authority-owned inode until the returned file is dropped.
pub fn exclusive_file_lock(file: File) -> io::Result<File> {
    #[cfg(unix)]
    rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive).map_err(io::Error::from)?;
    #[cfg(windows)]
    wait_for_lock(&file, LOCK_WAIT)?;
    Ok(file)
}

/// The same without a wait: None while another has it
pub fn try_exclusive_file_lock(file: File) -> io::Result<Option<File>> {
    Ok(crate::folder::try_lock(&file)?.then_some(file))
}

// A box as a directory on disk (one disk of one box).
pub struct DirStore {
    root: PathBuf,
    mutations: Mutex<()>,
    writable: bool,
    remote: Option<crate::retention_rpc::Client>,
    pub(crate) retention_policy: crate::time_evidence::Policy,
    pub(crate) receipt_custodian: Option<PathBuf>,
    pub(crate) shared_trust: Option<crate::shared_recovery::SharedTrust>,
    pub faults: Option<Arc<Faults>>,
    // a box can be switched off in tests and the simulation
    pub offline: AtomicBool,
}

impl DirStore {
    // a new box: the directory and the marker that says it is one
    pub fn create(root: &Path) -> io::Result<DirStore> {
        if let Some(remote) = crate::retention_rpc::mapped(root)? { return Ok(remote); }
        Self::create_local(root)
    }

    /// Retention-authority initialization; filesystem ownership must permit it.
    pub fn create_local(root: &Path) -> io::Result<DirStore> {
        fs::create_dir_all(root)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(root.join(MARKER)) {
            Ok(mut marker) => {
                marker.write_all(b"commonty storage box\n")?;
                marker.sync_all()?;
                crate::retention::sync_parents(root, root)?;
            },
            // The marker is also the lock inode: never replace it during a
            // concurrent create while another writer may hold its lock.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
            Err(e) => return Err(e),
        }
        DirStore::open_local(root)
    }

    // Opening a box after a crash throws away half-written temp files. A
    // directory without the marker (an unmounted disk, say) is not a box.
    pub fn open(root: &Path) -> io::Result<DirStore> {
        if let Some(remote) = crate::retention_rpc::mapped(root)? { return Ok(remote); }
        Self::open_local(root)
    }

    fn open_local(root: &Path) -> io::Result<DirStore> {
        if !root.join(MARKER).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "not a box (no marker)",
            ));
        }
        let _disk_lock = mutation_lock(root)?;
        let tmp = root.join("tmp");
        if let Ok(entries) = crate::nofollow::read_dir(&tmp) {
            for e in entries.flatten() {
                let _ = crate::nofollow::remove_file(e.path());
            }
        }
        let store = DirStore {
            root: root.to_path_buf(),
            mutations: Mutex::new(()),
            writable: true,
            remote: None,
            retention_policy: crate::time_evidence::Policy::public_default(),
            shared_trust: None,
            receipt_custodian: None,
            faults: None,
            offline: AtomicBool::new(false),
        };
        if crate::protection::ON {
            store.bootstrap_retention()?;
        }
        Ok(store)
    }

    // a box another process serves, only to read: its temp files stay
    pub fn reading(root: &Path) -> io::Result<DirStore> {
        if let Some(mut remote) = crate::retention_rpc::mapped(root)? { remote.writable = false; return Ok(remote); }
        Self::reading_local(root)
    }

    /// Custodians and offline tools may inspect the actual filesystem without
    /// following ordinary-service RPC mappings. This never enables writes.
    pub fn reading_local(root:&Path)->io::Result<DirStore> {
        if !root.join(MARKER).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "not a box (no marker)",
            ));
        }
        Ok(DirStore {
            root: root.to_path_buf(),
            mutations: Mutex::new(()),
            writable: false,
            remote: None,
            retention_policy: crate::time_evidence::Policy::public_default(),
            shared_trust: None,
            receipt_custodian: None,
            faults: None,
            offline: AtomicBool::new(false),
        })
    }

    pub fn with_faults(mut self, faults: Arc<Faults>) -> DirStore {
        self.faults = Some(faults);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The names under a prefix, or the one name, each with how many bytes it
    /// has. An authority behind a socket says no lengths, so there each value
    /// is read for it.
    pub fn sizes(&self, prefix: &str) -> io::Result<Vec<(String, u64)>> {
        let names = if prefix.ends_with('/') { self.list(prefix)? } else { vec![prefix.to_string()] };
        let mut out = Vec::with_capacity(names.len());
        for n in names {
            let len = match &self.remote {
                Some(_) => self.get(&n).map(|b| b.len() as u64),
                None => self.checked_name(&n).and_then(|_| fs::symlink_metadata(self.root.join(&n))).map(|m| m.len()),
            };
            match len {
                Ok(len) => out.push((n, len)),
                Err(e) if says_absent(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Socket-backed authority. `state` contains only ordinary service state;
    /// the protected data directory is never opened by this process.
    pub fn remote(state: &Path, socket: &Path, disk: u64) -> DirStore {
        DirStore { root: state.to_path_buf(), mutations: Mutex::new(()), writable: true,
            remote: Some(crate::retention_rpc::Client::new(socket.to_path_buf(), disk)),
            retention_policy: crate::time_evidence::Policy::public_default(),
            shared_trust: None,
            receipt_custodian: None,
            faults: None, offline: AtomicBool::new(false) }
    }
    pub fn remote_readonly(state: &Path, socket: &Path, disk: u64) -> DirStore {
        let mut store = Self::remote(state, socket, disk); store.writable = false; store
    }
    pub fn with_receipt_custodian(mut self, socket: PathBuf) -> Self {
        self.receipt_custodian=Some(socket); self
    }

    /// Set only from the authority's root-owned configuration, never RPC.
    pub fn with_shared_trust(mut self, trust: crate::shared_recovery::SharedTrust) -> Self {
        self.shared_trust = Some(trust); self
    }

    pub fn with_retention_policy(mut self, policy: crate::time_evidence::Policy) -> io::Result<DirStore> {
        policy.validate()?;
        if self.remote.is_some() { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "remote clients cannot change retention policy")); }
        self.retention_policy = policy;
        Ok(self)
    }

    pub fn retained_usage(&self) -> io::Result<BTreeMap<String, crate::retention_rpc::Usage>> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Usage, ""); }
        crate::retention_rpc::usage(self)
    }
    pub fn retention_status(&self) -> io::Result<serde_json::Value> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::LifecycleStatus, ""); }
        if !crate::protection::ON { return Ok(serde_json::json!({"pending": 0, "reclaimed": 0, "warnings": []})); }
        match crate::nofollow::read(&crate::retention::checked(&self.root, ".retained-v1/lifecycle-status")?) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(serde_json::json!({"pending": 0, "reclaimed": 0, "warnings": ["retention cleanup has not yet been checked"]})),
            Err(e) => Err(e),
        }
    }
    pub fn reserve_authority(&self, namespace: &str, desired: u64, repair_reserve: u64) -> io::Result<u64> {
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        crate::retention::reserve(self, namespace, desired, repair_reserve)
    }
    /// Run a small authority transaction. The callback must not call put,
    /// delete or other locking mutations recursively. Network work belongs
    /// outside this boundary; callbacks recheck state before authorizing it.
    pub fn compact_reference_index(&self)->io::Result<()>{self.with_authority_lock(|store|crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(store.root()),true)?.compact())}
    pub fn finish_purges(&self)->io::Result<usize>{self.with_authority_lock(|store|crate::purge::resume(store.root()))}
    pub fn reconcile_reference_index(&self)->io::Result<bool>{self.with_authority_lock(|store|crate::retention::reconcile_pin_index(store.root()))}
    pub fn with_authority_lock<T>(&self, operation: impl FnOnce(&DirStore) -> io::Result<T>) -> io::Result<T> {
        if !self.writable || self.remote.is_some() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "local retention authority required"));
        }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        self.up()?;
        operation(self)
    }

    /// Retained raw encrypted blobs, including deleted and superseded values.
    /// No retirement-time evidence exists yet, so these are never reclaimed.
    pub fn retained_versions(&self) -> io::Result<Vec<crate::retention::Version>> {
        self.up()?;
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Versions, ""); }
        crate::retention::versions(&self.root)
    }

    pub fn visit_live_names(&self,visitor:&mut dyn FnMut(String)->io::Result<()>)->io::Result<()> {
        self.up()?;if self.remote.is_some(){return Err(io::Error::new(io::ErrorKind::Unsupported,"streaming live visitor requires local source"));}
        walk_visit(&self.root,&self.root,visitor)
    }

    /// Advance one bounded accounting slice. False is a readiness state, not
    /// a failed operation; startup workers/tests explicitly drain this work.
    pub fn reconcile_accounting(&self)->io::Result<bool>{
        match self.retained_usage(){Ok(_)=>Ok(true),Err(e) if e.kind()==io::ErrorKind::WouldBlock=>Ok(false),Err(e)=>Err(e)}
    }

    /// Streams local retained inventory without holding all versions in RAM.
    pub fn visit_retained_versions(&self,visitor:&mut dyn FnMut(crate::retention::Version)->io::Result<()>)->io::Result<()> {
        self.up()?;
        if self.remote.is_some(){return Err(io::Error::new(io::ErrorKind::Unsupported,"streaming retained visitor requires a local recovery source"));}
        crate::retention::visit_versions(&self.root,visitor)
    }
    pub fn retained_versions_for_name(&self,name:&str)->io::Result<Vec<crate::retention::Version>> {
        self.up()?;self.checked_name(name)?;
        if let Some(remote)=&self.remote{return remote.value(crate::retention_rpc::Op::VersionsName,name);}
        crate::retention::versions_for_name(&self.root,name)
    }

    /// Read without modifying the source; suitable for offline recovery tools.
    pub fn read_retained(&self, name: &str, digest: &str) -> io::Result<Vec<u8>> {
        if let Some(remote) = &self.remote {
            let mut request = remote.request(crate::retention_rpc::Op::Retained, name);
            request.digest = digest.into();
            return remote.call(request, &[]);
        }
        self.checked_name(name)?;
        self.up()?;
        crate::retention::read(&self.root, name, digest)
    }

    /// Export a raw encrypted blob to a new file outside the source store.
    /// Never overwrites a destination or changes the recovery source.
    pub fn export_retained(&self, name: &str, digest: &str, destination: &Path) -> io::Result<()> {
        let parent = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if parent.canonicalize()?.starts_with(self.root.canonicalize()?) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery output must be outside the source store"));
        }
        let bytes = self.read_retained(name, digest)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(destination)?;
        file.write_all(&bytes)?;
        file.sync_all()
    }

    fn bootstrap_retention(&self) -> io::Result<()> {
        crate::retention::bootstrap_pin_index(&self.root)?;
        let marker = format!("{}/bootstrapped", crate::retention::DIRECTORY);
        if self.root.join(&marker).is_file() { return Ok(()); }
        // Migration streams names in lexical order and durably records the last
        // captured name, so an interrupted capture resumes there; capturing a
        // name twice is harmless. Writes after the walk passes a name capture
        // it themselves before replacing it.
        let cursor_name = format!("{}/bootstrap-cursor", crate::retention::DIRECTORY);
        let resume = match fs::read(self.root.join(&cursor_name)) {
            Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bootstrap cursor is not a name"))?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut since_checkpoint = 0usize;
        crate::retention::paced_capture(||walk_sorted(&self.root,&self.root,resume.as_deref(),&mut |name|{
            if name!=MARKER && !name.starts_with("tmp/") {
                self.checked_name(&name)?;crate::retention::capture_existing(&self.root,&name,None)?;
            }
            since_checkpoint+=1;
            #[cfg(test)] BOOTSTRAP_VISITS.with(|v|v.set(v.get()+1));
            if since_checkpoint>=BOOTSTRAP_CHECKPOINT {atomic_write(&self.root,&cursor_name,name.as_bytes(),None)?;since_checkpoint=0;}
            #[cfg(test)] if BOOTSTRAP_STOP.with(|s|s.get()).is_some_and(|n|n==0){return Err(io::Error::other("test stop"));}
            #[cfg(test)] BOOTSTRAP_STOP.with(|s|s.set(s.get().map(|n|n-1)));
            Ok(())
        }))?;
        atomic_write(&self.root, &marker, b"capture-on-write v1\n", None)?;
        match crate::nofollow::remove_file(self.root.join(&cursor_name)) {Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}
        crate::retention::sync_parents(&self.root, &self.root.join(crate::retention::DIRECTORY))
    }

    fn checked_name(&self, name: &str) -> io::Result<()> {
        check_name(name)?;
        if name.split('/').next() == Some(crate::retention::DIRECTORY) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "retained storage is not an ordinary blob namespace"));
        }
        let mut path = self.root.clone();
        for component in name.split('/') {
            path.push(component);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "symlink in blob path")),
                Ok(_) => {},
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn up(&self) -> io::Result<()> {
        if self.offline.load(Ordering::SeqCst) || self.faults.as_ref().is_some_and(|f| f.crashed())
        {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "box offline"));
        }
        Ok(())
    }
}

impl PieceStore for DirStore {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source"));
        }
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Put, name), bytes).map(|_| ()); }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = at("lock", mutation_lock(&self.root))?;
        self.checked_name(name)?;
        self.up()?;
        if name == MARKER || name == ".retention-isolated-v1" || name.starts_with("tmp/") { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "storage marker is reserved")); }
        if name == crate::purge::NAME {
            return crate::purge::apply(&self.root, None, bytes);
        }
        if let Some(space) = name.strip_prefix("o/").and_then(|r| r.strip_suffix(crate::purge::NAME)).and_then(|s| s.strip_suffix('/')) {
            return crate::purge::apply(&self.root, Some(space), bytes);
        }
        if !crate::protection::ON {
            // the check of the account's chain stays: it refuses a forged or
            // older account, and keeps no file's bytes
            at("account check", crate::retention::check_account_put(&self.root, name, bytes))?;
            return self.put_plain(name, bytes);
        }
        at("commit check", crate::retention::check_commit_put(&self.root, name, bytes))?;
        at("account check", crate::retention::check_account_put(&self.root, name, bytes))?;
        let pins = at("pins", crate::retention::pins_for_name(&self.root, name))?;
        if pins.iter().any(|digest| digest != blake3::hash(bytes).as_bytes()) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "a recovery commitment pins this value"));
        }
        if at("unchanged", crate::retention::captured_unchanged(&self.root,name,bytes))? {
            // the put before may have failed after its rename, its name not
            // flushed: Ok is said only of what a power cut leaves
            at("flush", crate::retention::sync_parents(&self.root, self.root.join(name).parent().unwrap_or(&self.root)))?;
            at("observe", crate::retention_lifecycle::observe_publish(&self.root,name,blake3::hash(bytes).to_hex().as_str()))?;
            return Ok(());
        }
        // Reconcile values introduced by older writers after bootstrap.
        // New writes still capture before publication, independently of delete.
        at("capture existing", crate::retention::capture_existing(&self.root, name, self.faults.as_deref()))?;
        let old_digest = match crate::retention::digest_file(&self.root.join(name)) {
            Ok(digest) => Some(digest),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return at("digest", Err(e)),
        };
        let object = at("capture", crate::retention::capture(&self.root, name, bytes, self.faults.as_deref()))?;
        at("publish", crate::retention::publish(&self.root, name, &object, self.faults.as_deref()))?;
        let digest = blake3::hash(bytes).to_hex().to_string();
        at("observe", crate::retention_lifecycle::observe_publish(&self.root, name, &digest))?;
        if let Some(old) = old_digest.filter(|old| old != &digest) {
            at("replacement", crate::retention_lifecycle::observe_replacement(&self.root, name, &old, &self.retention_policy))?;
        }
        Ok(())
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Get, name), &[]); }
        self.checked_name(name)?;
        self.up()?;
        read_blob(&self.root.join(name),80*1024*1024)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if let Some(remote) = &self.remote {
            let mut req = remote.request(crate::retention_rpc::Op::Range, name); req.offset = offset; req.len = len;
            return remote.call(req, &[]);
        }
        self.checked_name(name)?;
        self.up()?;
        let mut f = crate::nofollow::open(self.root.join(name))?;
        f.seek(SeekFrom::Start(offset))?;
        let remaining=f.metadata()?.len().saturating_sub(offset).min(len);
        if remaining>30*1024*1024{return Err(io::Error::new(io::ErrorKind::InvalidInput,"range exceeds 30 MiB; split the read"));}
        let mut out = Vec::with_capacity(remaining as usize);
        f.take(remaining).read_to_end(&mut out)?;
        Ok(out)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Exists, name); }
        self.checked_name(name)?;
        self.up()?;
        Ok(self.root.join(name).is_file())
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source"));
        }
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Delete, name), &[]).map(|_| ()); }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        self.checked_name(name)?;
        self.up()?;
        if name == MARKER || name == ".retention-isolated-v1" || name.starts_with("tmp/") { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "storage marker is reserved")); }
        if !crate::protection::ON {
            return self.delete_plain(name);
        }
        if crate::retention::commit_namespace(name).is_some() || crate::retention::certificate_namespace(name).is_some() { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery commitments and certificates are immutable")); }
        crate::retention::capture_existing(&self.root, name, self.faults.as_deref())?;
        crate::retention_lifecycle::observe_delete(&self.root, name, &self.retention_policy)?;
        let pins=crate::retention::pins_for_name(&self.root,name)?;
        if !pins.is_empty() {
            // A damaged live alias must not make a retained commitment unreadable.
            // Verify every pinned archive before restoring; never erase the only
            // remaining evidence when a captured object is itself corrupt.
            // Read through a small buffer: a piece may be tens of MB, and none
            // is held here unless it has to be put back.
            for digest in &pins {crate::retention::check(&self.root,name,&hex::encode(digest))?;}
            let current=crate::retention::digest_file(&self.root.join(name))?;
            if !pins.iter().any(|digest|hex::encode(digest)==current) {
                let bytes=self.read_retained(name,&hex::encode(pins[0]))?;
                let object=crate::retention::capture(&self.root,name,&bytes,self.faults.as_deref())?;
                crate::retention::publish(&self.root,name,&object,self.faults.as_deref())?;
                crate::retention_lifecycle::observe_publish(&self.root,name,blake3::hash(&bytes).to_hex().as_str())?;
            }
            return Ok(());
        }
        // Only remove the live alias. Capture occurred on write (or during
        // bootstrap); no deletion callback is needed to preserve recovery.
        self.remove_flushed(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::List, prefix); }
        // a directory under the box, or the whole box: never outside it
        if !prefix.is_empty() {
            self.checked_name(prefix.strip_suffix('/').unwrap_or(""))?;
        }
        self.up()?;
        let mut out = Vec::new();
        let base = self.root.join(prefix);
        walk(&self.root, &base, &mut out)?;
        out.sort();
        Ok(out)
    }
    fn list_page(&self,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {
        if limit==0 || limit>1024{return Err(io::Error::new(io::ErrorKind::InvalidInput,"inventory page limit must be 1..=1024"));}
        if let Some(remote)=&self.remote {let mut req=remote.request(crate::retention_rpc::Op::ListPage,prefix);req.digest=after.into();req.len=limit as u64;return serde_json::from_slice(&remote.call(req,&[])?).map_err(io::Error::other);}
        if !prefix.is_empty(){self.checked_name(prefix.trim_end_matches('/'))?;}
        self.up()?;
        #[cfg(target_os="linux")] {crate::usage_index::list_page(self,prefix,after,limit)}
        #[cfg(not(target_os="linux"))] {
            let mut out=std::collections::BTreeSet::new();walk_page(&self.root,&self.root.join(prefix),after,limit,&mut out)?;Ok(out.into_iter().collect())
        }
    }
    fn free(&self) -> io::Result<u64> {
        if self.remote.is_some() { return self.space().map(|s| s.0); }
        self.up()?;
        Ok(disk_space(&self.root)?.0)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Space, ""); }
        self.up()?;
        disk_space(&self.root)
    }
    fn retention_capability(&self) -> io::Result<bool> {
        match &self.remote { Some(remote) => remote.value(crate::retention_rpc::Op::Capability, ""), None => Ok(false) }
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote {
            let mut req = remote.request(crate::retention_rpc::Op::Commit, name); req.dependencies = dependencies.to_vec();
            return remote.call(req, bytes).map(|_| ());
        }
        self.commit_local(name, bytes, crate::retention::Dependencies::Inline(dependencies.to_vec()))
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &crate::recovery_list::ListRef) -> io::Result<()> {
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote {
            let mut req = remote.request(crate::retention_rpc::Op::CommitListed, name); req.list = Some(list.clone());
            return remote.call(req, bytes).map(|_| ());
        }
        let prefix = listed_prefix(name)?;
        self.commit_local(name, bytes, crate::retention::Dependencies::Listed { prefix, list })
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Protected, namespace); }
        if !crate::protection::ON { return Ok(false); }
        crate::retention::protected(&self.root, namespace)
    }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        if !crate::protection::ON { return Err(crate::protection::refuse()); }
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Latch, namespace), &[]).map(|_| ()); }
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        if let Some(socket)=&self.receipt_custodian {crate::coverage::call(socket,&self.root,crate::coverage::Operation::Latch{namespace:namespace.into()})?;}
        if !crate::retention::local_protected_inventory(&self.root,namespace)? {return Err(io::Error::new(io::ErrorKind::PermissionDenied,"complete retained inventory lacks home-safe coverage"));}
        crate::retention::latch(&self.root, namespace)
    }
    fn protection_receipt(&self,namespace:&str)->io::Result<Vec<u8>> {
        if let Some(remote)=&self.remote {return remote.call(remote.request(crate::retention_rpc::Op::ProtectionReceipt,namespace),&[]);}
        if let Some(socket)=&self.receipt_custodian {return crate::coverage::call(socket,&self.root,crate::coverage::Operation::Protection{namespace:namespace.into()});}
        if !self.writable {return crate::nofollow::read(self.root.join(format!(".retained-v1/protection-proofs/{}",blake3::hash(namespace.trim_end_matches('/').as_bytes()).to_hex())));}
        self.with_authority_lock(|_| {
            if !crate::retention::protected(&self.root,namespace)? {return Err(io::Error::new(io::ErrorKind::PermissionDenied,"protection not established"));}
            let key=crate::retention::authority_key(&self.root,self.writable)?;
            let canonical=crate::retention::protection_namespace(&self.root,namespace)?;
            serde_json::to_vec(&crate::recovery_certificate::ProtectionLatchReceipt::issue(&canonical,&key).map_err(io::Error::other)?).map_err(io::Error::other)
        })
    }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> {
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::SharedChallenge, namespace); }
        self.with_authority_lock(|_| crate::shared_authority::challenge(self, namespace))
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> {
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote {
            let mut req = remote.request(crate::retention_rpc::Op::SharedAuthorization, namespace); req.digest=hex::encode(commit);
            return remote.call(req, authorization).map(|_|());
        }
        self.with_authority_lock(|_| crate::shared_authority::authorize(self, namespace, commit, authorization))
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::AuthorityKey, ""); }
        if let Some(socket)=&self.receipt_custodian {
            return crate::coverage::call(socket,&self.root,crate::coverage::Operation::Identity)?.try_into().map_err(|_|io::Error::other("invalid custodian identity"));
        }
        if !self.writable {
            match crate::nofollow::read(self.root.join(".retained-v1/authority-public")) {
                Ok(bytes)=>return bytes.try_into().map_err(|_|io::Error::other("invalid retained authority identity")),
                Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
            }
            return crate::retention::authority_key(&self.root, false).map(|key|key.verifying_key().to_bytes());
        }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        crate::retention::authority_key(&self.root, self.writable).map(|key| key.verifying_key().to_bytes())
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Expiry, name), &[]); }
        self.checked_name(name)?;
        if let Some(socket)=&self.receipt_custodian {return crate::coverage::call(socket,&self.root,crate::coverage::Operation::Expiry{name:name.into()});}
        if !self.writable {
            match crate::nofollow::read(self.root.join(format!(".retained-v1/expiry-proofs/{}",blake3::hash(name.as_bytes()).to_hex()))) {
                Ok(bytes)=>return Ok(bytes),Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
            }
            return serde_json::to_vec(&crate::retention_lifecycle::retirement_proof(&self.root,name)?).map_err(io::Error::other);
        }
        self.with_authority_lock(|_| serde_json::to_vec(&crate::retention_lifecycle::retirement_proof(&self.root, name)?).map_err(io::Error::other))
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        if let Some(remote) = &self.remote { let mut req = remote.request(crate::retention_rpc::Op::Receipt, name); req.offset = epoch; return remote.call(req, &[]); }
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source cannot issue new admissions")); }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        crate::retention::receipt(self, name, epoch)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if !crate::protection::ON { return Err(crate::protection::refuse()); }
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote { return remote.call(remote.request(crate::retention_rpc::Op::Certificate, name), bytes).map(|_| ()); }
        {
            let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
            let _disk_lock = mutation_lock(&self.root)?;
            self.checked_name(name)?;
            crate::retention::admit_certificate(self, name, bytes)?;
            crate::retention_lifecycle::note_certified(&self.root, name, bytes)?;
        }
        self.put(name, bytes)?;
        crate::retention::publish_assignment(self, name, bytes)?;
        if serde_json::from_slice::<serde_json::Value>(bytes).map_err(io::Error::other)?.get("upgrade").and_then(serde_json::Value::as_bool)==Some(true) {return Ok(());}
        self.with_authority_lock(|store| crate::retention_lifecycle::observe_certificate(&store.root, name, &store.retention_policy))
    }
    fn reserve_capacity(&self, namespace: &str, desired_total_bytes: u64) -> io::Result<u64> {
        if !self.writable { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only recovery source")); }
        if let Some(remote) = &self.remote { let mut req = remote.request(crate::retention_rpc::Op::Reserve, namespace); req.len = desired_total_bytes; return serde_json::from_slice(&remote.call(req, &[])?).map_err(io::Error::other); }
        let _guard = self.mutations.lock().unwrap_or_else(|e| e.into_inner());
        let _disk_lock = mutation_lock(&self.root)?;
        crate::retention::reserve(self, namespace, desired_total_bytes, 0)
    }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Grant, namespace); }
        crate::retention::grant(&self.root, namespace)
    }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> {
        if let Some(remote) = &self.remote { return remote.value(crate::retention_rpc::Op::Charged, namespace); }
        let namespace = namespace.trim_end_matches('/');
        crate::retention_rpc::charged_namespace(self,namespace)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
}

// free and total bytes of the disk holding `dir`
#[cfg(unix)]
pub fn disk_space(dir: &Path) -> io::Result<(u64, u64)> {
    let s = rustix::fs::statvfs(dir).map_err(io::Error::from)?;
    Ok((
        s.f_bavail.saturating_mul(s.f_frsize),
        s.f_blocks.saturating_mul(s.f_frsize),
    ))
}

#[cfg(windows)]
pub fn disk_space(dir: &Path) -> io::Result<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: a NUL-ended path and two u64s that outlive the call
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((free, total))
}

// A stored file's name as the store answers it: its parts under the root
// joined with '/', on every system. A path's own text has '\\' on Windows,
// which check_name refuses, so a name a listing gave could not be read or
// deleted there (repair, missing pieces, a folder or USB backup)
fn blob_name(rel:&Path)->String {
    rel.components().map(|c|c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn walk_visit(root:&Path,dir:&Path,visitor:&mut dyn FnMut(String)->io::Result<()>)->io::Result<()> {
    let entries = match crate::nofollow::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for e in entries {
        let e = e?;
        let p = e.path();
        if p == root.join(crate::retention::DIRECTORY) { continue; }
        if e.file_type()?.is_dir() {
            walk_visit(root, &p, visitor)?;
        } else if let Ok(rel) = p.strip_prefix(root) {
            visitor(blob_name(rel))?;
        }
    }
    Ok(())
}

const BOOTSTRAP_CHECKPOINT: usize = 256;
#[cfg(test)]
thread_local! {
    static BOOTSTRAP_STOP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static BOOTSTRAP_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Preorder with each directory's entries sorted: names arrive in component-wise
// lexical order, so everything at or before `after` can be skipped on resume.
fn walk_sorted(root:&Path,dir:&Path,resume:Option<&str>,visitor:&mut dyn FnMut(String)->io::Result<()>)->io::Result<()> {
    let mut entries = match crate::nofollow::read_dir(dir) {
        Ok(e) => e.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    entries.sort();
    let after: Option<Vec<&str>> = resume.map(|a| a.split('/').collect());
    for name in entries {
        let p = dir.join(&name);
        if p == root.join(crate::retention::DIRECTORY) { continue; }
        let Ok(rel) = p.strip_prefix(root) else { continue };
        let rel = blob_name(rel);
        let parts: Vec<&str> = rel.split('/').collect();
        let file_type = fs::symlink_metadata(&p)?.file_type();
        if let Some(after) = &after {
            let ancestor = file_type.is_dir() && after.len() > parts.len() && after[..parts.len()] == parts[..];
            if !ancestor && parts <= *after { continue; }
        }
        if file_type.is_dir() {
            walk_sorted(root, &p, resume, visitor)?;
        } else {
            visitor(rel)?;
        }
    }
    Ok(())
}

fn walk(root:&Path,dir:&Path,out:&mut Vec<String>)->io::Result<()> {walk_visit(root,dir,&mut |name|{out.push(name);Ok(())})}

#[cfg(not(target_os="linux"))]
fn walk_page(root:&Path,dir:&Path,after:&str,limit:usize,out:&mut std::collections::BTreeSet<String>)->io::Result<()> {
    let entries=match crate::nofollow::read_dir(dir){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
    for entry in entries {
        let entry=entry?;let path=entry.path();
        if path==root.join(crate::retention::DIRECTORY){continue;}
        let relative=blob_name(path.strip_prefix(root).map_err(io::Error::other)?);
        if entry.file_type()?.is_dir(){
            let prefix=format!("{relative}/");
            if prefix.as_str()>after || after.starts_with(&prefix){walk_page(root,&path,after,limit,out)?;}
        } else if relative.as_str()>after {
            out.insert(relative);if out.len()>limit{out.pop_last();}
        }
    }Ok(())
}

// A box in memory, for the simulation and fast tests. It can go silent,
// lose everything, or have bytes changed under it.
#[derive(Default)]
pub struct MemStore {
    blobs: Mutex<BTreeMap<String, Vec<u8>>>,
    retention: Mutex<MemoryRetention>,
    pub offline: AtomicBool,
    pub capacity: AtomicU64,
    pub reads: AtomicU64,
    pub read_bytes: AtomicU64,
    pub piece_deletes: AtomicU64,
    // answers everything but refuses to store (a full or failing disk)
    pub fail_puts: AtomicBool,
    // the real retention authority behind this box (`retaining`)
    real: Mutex<Option<RealAuthority>>,
}

// A box's own authority over a folder of its own, asked through its socket as
// the storage service asks it. The folder goes with the store
struct RealAuthority {
    store: Arc<DirStore>,
    dir: PathBuf,
}
impl RealAuthority {
    #[cfg(target_os = "linux")]
    fn start(trust: Option<crate::shared_recovery::SharedTrust>, dir: Option<PathBuf>) -> io::Result<RealAuthority> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        crate::usage_index::many_roots_for_tests();
        let n = MADE.fetch_add(1, Ordering::SeqCst);
        let dir = dir.unwrap_or_else(|| std::env::temp_dir().join(format!("ctybox-{}-{n}", std::process::id())));
        let disk = dir.join("disk");
        fs::create_dir_all(&dir)?;
        let mut authority = DirStore::create_local(&disk)?;
        if let Some(trust) = trust {
            authority = authority.with_shared_trust(trust);
        }
        // the accounting's first pass, which a box's service makes at its start
        while !authority.reconcile_accounting()? {}
        let socket = dir.join(format!("{n}.sock"));
        let listener = std::os::unix::net::UnixListener::bind(&socket)?;
        let served = vec![Some(Arc::new(crate::retention_rpc::Disk::new(Arc::new(authority), 0)))];
        std::thread::spawn(move || crate::retention_rpc::serve_listener(listener, served));
        Ok(RealAuthority { store: Arc::new(DirStore::remote(&disk, &socket, 0)), dir })
    }
    #[cfg(not(target_os = "linux"))]
    fn start(_: Option<crate::shared_recovery::SharedTrust>, _: Option<PathBuf>) -> io::Result<RealAuthority> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
impl Drop for MemStore {
    fn drop(&mut self) {
        if let Some(real) = self.real.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = fs::remove_dir_all(real.dir);
        }
    }
}

// one owner's assignments by epoch, and what protection held together
type Assigned = (BTreeMap<u64, Vec<u8>>, crate::retention::Together);

#[derive(Default)]
struct MemoryRetention {
    enabled: bool,
    versions: BTreeMap<(String, String), Vec<u8>>,
    protected: std::collections::BTreeSet<String>,
    pins: BTreeMap<String, std::collections::BTreeSet<[u8; 32]>>,
    commits: BTreeMap<String, Vec<(String, [u8; 32])>>,
    key: Option<[u8; 32]>,
    grants: BTreeMap<String, u64>,
    // per owner: each epoch's assignment as first admitted, and what protected
    // certificates held together (retention.rs, admit_certificate)
    assignments: BTreeMap<[u8; 32], Assigned>,
    anchors: BTreeMap<[u8; 32], crate::recovery_certificate::Anchors>,
    // the newest account chain seen, never rolled back (retention.rs,
    // observe_account)
    accounts: BTreeMap<[u8; 32], crate::account::Account>,
    shared_trust:Option<crate::shared_recovery::SharedTrust>,
    shared_challenges:BTreeMap<String,BTreeSet<[u8;32]>>,
    shared_pending:BTreeMap<[u8;32],(String,[u8;32],Vec<u8>)>,
    shared_epochs:BTreeMap<String,crate::shared_recovery::Envelope>,
    shared_bindings:BTreeMap<String,(u64,crate::retention::Together)>,
}

impl MemoryRetention {
    fn observe_account(&mut self, account: &crate::account::Account, allow_ancestor: bool) -> io::Result<()> {
        let denied = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, why.to_string());
        if !account.valid() {
            return Err(denied("invalid account chain"));
        }
        if let Some(held) = self.accounts.get(&account.owner).filter(|held| *held != account) {
            if !account.replaces_valid(held) {
                return if allow_ancestor && held.extends(account) { Ok(()) } else { Err(denied("retention authority refuses an account rollback")) };
            }
        }
        self.accounts.insert(account.owner, account.clone());
        Ok(())
    }
    fn key(&mut self) -> io::Result<ed25519_dalek::SigningKey> {
        if !self.enabled { return Err(io::Error::new(io::ErrorKind::Unsupported, "retention disabled")); }
        if self.key.is_none() { self.key = Some(crate::crypto::random_bytes::<32>().map_err(io::Error::other)?); }
        Ok(ed25519_dalek::SigningKey::from_bytes(&self.key.unwrap()))
    }
}

impl MemStore {
    pub fn new(capacity: u64) -> MemStore {
        let s = MemStore::default();
        s.capacity.store(capacity, Ordering::SeqCst);
        s
    }
    /// A box with a retention authority. On Linux it is the real one, over a
    /// folder of its own, so a test meets every rule a box has; elsewhere
    /// (and with COMMONTY_MODEL_AUTHORITY set) the model below.
    pub fn retaining(capacity: u64) -> MemStore {
        if cfg!(not(target_os = "linux")) || std::env::var_os("COMMONTY_MODEL_AUTHORITY").is_some() {
            return Self::modelled(capacity);
        }
        let s = Self::modelled(capacity);
        *s.real.lock().unwrap_or_else(|e| e.into_inner()) = Some(RealAuthority::start(None, None).expect("a retention authority"));
        s
    }
    /// The authority as a model in memory: what no folder is needed for
    /// (memory and speed measurements). It refuses what the real one refuses
    /// (tests/authority.rs compares them).
    pub fn modelled(capacity: u64) -> MemStore {
        let s = Self::new(capacity);
        s.retention.lock().unwrap_or_else(|e| e.into_inner()).enabled = crate::protection::ON;
        s
    }
    /// The folder a real authority's box keeps its store in, for the tools
    /// that read a disk; none for the model.
    pub fn disk(&self) -> Option<PathBuf> {
        self.real().map(|r| r.root().to_path_buf())
    }
    fn real(&self) -> Option<Arc<DirStore>> {
        self.real.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.store.clone())
    }
    fn up(&self) -> io::Result<()> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "box offline"));
        }
        Ok(())
    }
    /// Explicit root trust for the in-memory authority model.
    pub fn trust_shared(&self,owner:[u8;32],names_key:[u8;32])->io::Result<()> {
        if let Some(r)=self.real() {
            let trust=crate::shared_recovery::SharedTrust{owner,names_key,box_key:r.authority_key()?};
            let mut real=self.real.lock().unwrap_or_else(|e|e.into_inner());
            let dir=real.as_ref().map(|r|r.dir.clone());
            *real=Some(RealAuthority::start(Some(trust),dir)?);
            return Ok(());
        }
        let mut retention=self.retention.lock().unwrap_or_else(|e|e.into_inner());
        let box_key=retention.key()?.verifying_key().to_bytes();
        retention.shared_trust=Some(crate::shared_recovery::SharedTrust{owner,names_key,box_key});Ok(())
    }
    pub fn wipe(&self) {
        {
            let mut real = self.real.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old) = real.take() {
                let _ = fs::remove_dir_all(old.dir);
                *real = Some(RealAuthority::start(None, None).expect("a retention authority"));
            }
        }
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        retention.versions.clear(); retention.protected.clear(); retention.pins.clear(); retention.commits.clear(); retention.grants.clear(); retention.key = None;
        retention.assignments.clear(); retention.anchors.clear(); retention.accounts.clear();
        retention.shared_trust=None;retention.shared_challenges.clear();retention.shared_pending.clear();retention.shared_epochs.clear();retention.shared_bindings.clear();
        self.blobs.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    pub fn tamper(&self, name: &str, at: usize) -> bool {
        if let Some(r) = self.real() {
            // a file of its own: the live name shares its bytes with the
            // retained copy, which stays whole
            let path = r.root().join(name);
            let Ok(mut b) = fs::read(&path) else { return false };
            if at >= b.len() {
                return false;
            }
            b[at] ^= 0x01;
            return fs::remove_file(&path).and_then(|_| fs::write(&path, b)).is_ok();
        }
        let mut blobs = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        match blobs.get_mut(name) {
            Some(b) if at < b.len() => {
                b[at] ^= 0x01;
                true
            }
            _ => false,
        }
    }
    pub fn used(&self) -> u64 {
        if let Some(r) = self.real() {
            return r.charged_usage("").unwrap_or(0);
        }
        let retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if retention.enabled {
            let mut counted = std::collections::BTreeSet::new();
            return retention.versions.iter().filter(|((_, digest), _)| counted.insert(digest))
                .map(|(_, bytes)| bytes.len() as u64).sum();
        }
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|b| b.len() as u64)
            .sum()
    }
}

impl PieceStore for MemStore {
    fn protection_receipt(&self,namespace:&str)->io::Result<Vec<u8>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.protection_receipt(namespace);
        }
        self.up()?;let mut state=self.retention.lock().unwrap_or_else(|e|e.into_inner());
        let namespace=namespace.trim_end_matches('/');
        if !state.protected.contains(namespace){return Err(io::Error::other("namespace is not permanently protected"));}
        let scope=if namespace.is_empty(){
            let owners:std::collections::BTreeSet<_>=state.versions.iter().filter_map(|((name,_),bytes)|
                name.starts_with("recovery/commits/").then(||crate::recovery::Envelope::parse(bytes).ok().map(|(_,a)|a.owner)).flatten()).collect();
            if owners.len()!=1{return Err(io::Error::other("ambiguous unscoped protection namespace"));}
            format!("o/{}",hex::encode(owners.into_iter().next().unwrap()))
        }else{namespace.into()};
        let receipt=crate::recovery_certificate::ProtectionLatchReceipt::issue(&scope,&state.key()?).map_err(io::Error::other)?;
        serde_json::to_vec(&receipt).map_err(io::Error::other)
    }

    fn shared_challenge(&self,namespace:&str)->io::Result<[u8;32]> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.shared_challenge(namespace);
        }
        self.up()?;let mut state=self.retention.lock().unwrap_or_else(|e|e.into_inner());
        if state.shared_trust.is_none(){return Err(io::Error::other("shared trust not configured"));}
        let nonce=crate::crypto::random_bytes().map_err(io::Error::other)?;
        let outstanding=state.shared_challenges.entry(namespace.into()).or_default();
        while outstanding.len()>=crate::shared_authority::MOST_CHALLENGES {outstanding.pop_first();}
        outstanding.insert(nonce);Ok(nonce)
    }
    fn authorize_shared(&self,namespace:&str,commit:[u8;32],authorization:&[u8])->io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.authorize_shared(namespace, commit, authorization);
        }
        self.up()?;let mut state=self.retention.lock().unwrap_or_else(|e|e.into_inner());
        let parsed:crate::shared_recovery::Authorization=serde_json::from_slice(authorization).map_err(io::Error::other)?;
        let nonce=parsed.challenge().filter(|nonce|state.shared_challenges.get_mut(namespace).is_some_and(|set|set.remove(nonce)))
            .ok_or_else(||io::Error::new(io::ErrorKind::PermissionDenied,"unknown or consumed authority challenge"))?;
        state.shared_pending.insert(commit,(namespace.into(),nonce,authorization.to_vec()));Ok(())
    }

    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            check_name(name)?;
            if self.fail_puts.load(Ordering::SeqCst) { return Err(io::Error::other("write failed")); }
            return r.put(name, bytes);
        }
        check_name(name)?;
        self.up()?;
        if self.fail_puts.load(Ordering::SeqCst) {
            return Err(io::Error::other("write failed"));
        }
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if retention.enabled {
            if crate::retention::commit_namespace(name).is_some() || crate::retention::certificate_namespace(name).is_some() { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "use recovery admission for immutable commitments")); }
            if retention.pins.get(name).is_some_and(|pins| pins.iter().any(|d| d != blake3::hash(bytes).as_bytes())) { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery pins this value")); }
            if name == crate::account::ACCOUNT || name.strip_prefix("o/").is_some_and(|n| n.ends_with("/account")) {
                retention.observe_account(&crate::account::Account::decode(bytes).map_err(io::Error::other)?, false)?;
            }
            retention.versions.insert((name.into(), blake3::hash(bytes).to_hex().to_string()), bytes.to_vec());
        }
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        if let Some(r) = self.real() {
            self.up()?;
            self.reads.fetch_add(1, Ordering::Relaxed);
            let b = r.get(name)?;
            self.read_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
            return Ok(b);
        }
        self.up()?;
        self.reads.fetch_add(1, Ordering::Relaxed);
        let b = self
            .blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
            .ok_or_else(|| absent(name))?;
        self.read_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
        Ok(b)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if let Some(r) = self.real() {
            self.up()?;
            self.reads.fetch_add(1, Ordering::Relaxed);
            let b = r.get_range(name, offset, len)?;
            self.read_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
            return Ok(b);
        }
        self.up()?;
        self.reads.fetch_add(1, Ordering::Relaxed);
        let blobs = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        let b = blobs
            .get(name)
            .ok_or_else(|| absent(name))?;
        let start = (offset as usize).min(b.len());
        let end = (offset.saturating_add(len) as usize).min(b.len());
        self.read_bytes
            .fetch_add((end - start) as u64, Ordering::Relaxed);
        Ok(b[start..end].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.exists(name);
        }
        self.up()?;
        Ok(self
            .blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            if name.starts_with("pieces/") { self.piece_deletes.fetch_add(1, Ordering::SeqCst); }
            return r.delete(name);
        }
        self.up()?;
        let retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if retention.enabled && (crate::retention::commit_namespace(name).is_some() || crate::retention::certificate_namespace(name).is_some()) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery commits are immutable"));
        }
        if retention.enabled && retention.pins.contains_key(name) { return Ok(()); }
        if name.starts_with("pieces/") {
            self.piece_deletes.fetch_add(1, Ordering::SeqCst);
        }
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
        Ok(())
    }
    fn retention_capability(&self) -> io::Result<bool> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.retention_capability();
        }
        self.up()?;
        Ok(self.retention.lock().unwrap_or_else(|e| e.into_inner()).enabled)
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.retention_protected(namespace);
        }
        self.up()?;
        Ok(self.retention.lock().unwrap_or_else(|e| e.into_inner()).protected.contains(namespace.trim_end_matches('/')))
    }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.latch_protection(namespace);
        }
        self.up()?;
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if !retention.enabled { return Err(io::Error::new(io::ErrorKind::Unsupported, "retention disabled")); }
        let namespace=namespace.trim_end_matches('/');
        if namespace.starts_with("s/") && !retention.protected.contains(namespace){
            let blobs=self.blobs.lock().unwrap_or_else(|e|e.into_inner());
            let certificates:Vec<_>=blobs.iter().filter(|(name,_)|crate::retention::certificate_namespace(name)==Some(namespace))
                .filter_map(|(_,bytes)|serde_json::from_slice::<crate::shared_recovery::Certificate>(bytes).ok())
                .filter_map(|mut c|{let ns=c.namespace.clone();c.load(&|part:&crate::recovery::MetadataChunk|blobs.get(&format!("{ns}{}",part.name())).cloned().ok_or(crate::Error::NotFound("chunk".into()))).ok().map(|_|c)}).collect();
            for (name,_) in retention.commits.iter().filter(|(name,_)|crate::retention::commit_namespace(name)==Some(namespace)){
                let old=blobs.get(name).ok_or_else(||io::Error::other("retained recovery metadata is missing"))?;
                if !certificates.iter().any(|certificate|{
                    let candidate_name=format!("{}recovery/commits/{}",certificate.namespace,hex::encode(certificate.commit));
                    blobs.get(&candidate_name).is_some_and(|candidate|certificate.protected
                        && ((candidate_name==*name && certificate.verify_placement_for_envelope(candidate).is_ok())
                            || certificate.placement_covers_with(candidate,old,&|part:&crate::recovery::MetadataChunk|blobs.get(&format!("{}{}",certificate.namespace,part.name())).cloned().ok_or(crate::Error::NotFound("chunk".into())))))
                }){return Err(io::Error::other("protected transition has uncovered retained shared history"));}
            }
        }
        if !namespace.starts_with("s/") && !retention.protected.contains(namespace) {
            let blobs=self.blobs.lock().unwrap_or_else(|e|e.into_inner());
            let certificates:Vec<_>=blobs.iter().filter(|(name,_)|crate::retention::certificate_namespace(name)==Some(namespace))
                .filter_map(|(_,bytes)|serde_json::from_slice::<crate::recovery_certificate::Certificate>(bytes).ok()).collect();
            let prefix=if namespace.is_empty(){String::new()}else{format!("{namespace}/")};
            for (name,_) in retention.commits.iter().filter(|(name,_)|crate::retention::commit_namespace(name)==Some(namespace)) {
                let old=blobs.get(name).ok_or_else(||io::Error::other("retained recovery metadata is missing"))?;
                if !certificates.iter().any(|certificate| {
                    let candidate_name=format!("{prefix}recovery/commits/{}",hex::encode(certificate.commit));
                    let fetch=|part:&crate::recovery::MetadataChunk|blobs.get(&format!("{prefix}{}",part.name())).cloned().ok_or(crate::Error::NotFound("recovery list chunk".into()));
                    blobs.get(&candidate_name).is_some_and(|candidate|certificate.protected
                        && ((candidate_name==*name && certificate.verify_placement_for_envelope_with(candidate,&fetch).is_ok())
                            || certificate.placement_covers_with(candidate,old,&fetch)))
                }) {return Err(io::Error::other("protected transition has uncovered retained personal history"));}
            }
        }
        retention.protected.insert(namespace.into());
        Ok(())
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            if self.fail_puts.load(Ordering::SeqCst) { return Err(io::Error::other("write failed")); }
            return r.commit_recovery(name, bytes, dependencies);
        }
        self.up()?; check_name(name)?;
        if self.fail_puts.load(Ordering::SeqCst) { return Err(io::Error::other("write failed")); }
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if !retention.enabled { return Err(io::Error::new(io::ErrorKind::Unsupported, "retention disabled")); }
        let namespace = crate::retention::commit_namespace(name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a recovery commit"))?;
        if name.rsplit('/').next() != Some(blake3::hash(bytes).to_hex().as_str()) { return Err(io::Error::new(io::ErrorKind::InvalidInput, "commit hash mismatch")); }
        let envelope: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let protected = envelope.get("protected").and_then(|v| v.as_bool()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing protection mode"))?;
        if retention.protected.contains(namespace) && !protected { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protection cannot downgrade")); }
        let mut shared_admission=None;
        if namespace.starts_with("s/") {
            let envelope=crate::shared_recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
            if envelope.namespace.trim_end_matches('/')!=namespace{return Err(io::Error::other("another shared namespace"));}
            if !retention.commits.contains_key(name){
                let commit=*blake3::hash(bytes).as_bytes();
                let (scope,nonce,authorization)=retention.shared_pending.get(&commit).ok_or_else(||io::Error::other("no exact shared authorization"))?;
                if scope!=&envelope.namespace{return Err(io::Error::other("another shared authorization namespace"));}
                let auth:crate::shared_recovery::Authorization=serde_json::from_slice(authorization).map_err(io::Error::other)?;
                auth.verify(retention.shared_trust.as_ref().ok_or_else(||io::Error::other("shared trust absent"))?,nonce,&envelope).map_err(io::Error::other)?;
                if retention.shared_epochs.get(namespace).is_some_and(|old|!envelope.verify_successor(old) || old.bootstrap_anchors.iter().any(|anchor|!envelope.bootstrap_anchors.iter().any(|a|a.same_box(anchor)))){return Err(io::Error::other("shared epoch rollback or bootstrap anchor removal"));}
                shared_admission=Some((commit,envelope));
            }
        }
        let mut anchors = None;
        if !namespace.starts_with("s/") {
            let (envelope, account) = crate::recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
            if retention.anchors.get(&account.owner).is_some_and(|old| !envelope.anchors().follows(old)) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "bootstrap anchors cannot be dropped"));
            }
            retention.observe_account(&account, true)?;
            anchors = Some((account.owner, envelope.anchors()));
        }
        let mut blobs = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        for (name, digest) in dependencies {
            let good = blobs.get(name).is_some_and(|bytes| blake3::hash(bytes).as_bytes() == digest)
                || retention.versions.get(&(name.clone(), hex::encode(digest))).is_some_and(|bytes| blake3::hash(bytes).as_bytes() == digest);
            if !good { return Err(io::Error::new(io::ErrorKind::NotFound, "missing recovery dependency")); }
        }
        if let Some((owner, bindings)) = anchors { retention.anchors.insert(owner, bindings); }
        if let Some((commit,envelope))=shared_admission {retention.shared_epochs.insert(namespace.into(),envelope);retention.shared_pending.remove(&commit);}
        for (name, digest) in dependencies { retention.pins.entry(name.clone()).or_default().insert(*digest); }
        let ledger = retention.commits.entry(name.into()).or_default();
        ledger.extend_from_slice(dependencies); ledger.sort(); ledger.dedup();
        retention.versions.insert((name.into(), blake3::hash(bytes).to_hex().to_string()), bytes.to_vec());
        blobs.insert(name.into(), bytes.to_vec());
        Ok(())
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &crate::recovery_list::ListRef) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.commit_recovery_listed(name, bytes, list);
        }
        self.up()?;
        let dependencies = crate::recovery_list::read_pins(self, listed_prefix(name)?, list)?;
        self.commit_recovery(name, bytes, &dependencies)
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.authority_key();
        }
        self.up()?;
        self.retention.lock().unwrap_or_else(|e| e.into_inner()).key().map(|key| key.verifying_key().to_bytes())
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.recovery_receipt(name, epoch);
        }
        self.up()?;
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        let key = retention.key()?;
        let blobs = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = blobs.get(name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "commit absent"))?;
        let (owner, prefix) = crate::retention::owner_and_prefix(name, bytes)?;
        let dependencies = retention.commits.get(name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "commit pins absent"))?.iter().map(|(name, digest)| {
            name.strip_prefix(&prefix).map(|relative| (relative.into(), *digest)).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "dependency outside namespace"))
        }).collect::<io::Result<Vec<_>>>()?;
        serde_json::to_vec(&crate::recovery_certificate::Receipt::issue(owner, *blake3::hash(bytes).as_bytes(), epoch, dependencies, &key).map_err(io::Error::other)?).map_err(io::Error::other)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.admit_recovery_certificate(name, bytes);
        }
        self.up()?;
        let namespace = crate::retention::certificate_namespace(name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a certificate name"))?;
        if namespace.starts_with("s/") {
            let mut certificate:crate::shared_recovery::Certificate=serde_json::from_slice(bytes).map_err(io::Error::other)?;
            if certificate.name().map_err(io::Error::other)?!=name || certificate.namespace.trim_end_matches('/')!=namespace{return Err(io::Error::other("shared certificate namespace"));}
            {let ns=certificate.namespace.clone();certificate.load(&|part:&crate::recovery::MetadataChunk|self.get(&format!("{ns}{}",part.name())).map_err(crate::Error::from)).map_err(io::Error::other)?;}
            let commit_name=format!("{}recovery/commits/{}",certificate.namespace,hex::encode(certificate.commit));
            if certificate.upgrade{certificate.verify_placement_for_envelope(&self.get(&commit_name)?)}else{certificate.verify_for_envelope(&self.get(&commit_name)?)}.map_err(io::Error::other)?;
            let own:crate::recovery_certificate::Receipt=serde_json::from_slice(&self.recovery_receipt(&commit_name,certificate.assignment_epoch)?).map_err(io::Error::other)?;
            if !certificate.receipts.iter().any(|r|r.authority==own.authority && r.signature==own.signature){return Err(io::Error::other("own durable receipt missing"));}
            let mut state=self.retention.lock().unwrap_or_else(|e|e.into_inner());
            if state.protected.contains(namespace) && !certificate.protected{return Err(io::Error::other("shared policy cannot downgrade"));}
            let (epoch,bindings)=state.shared_bindings.entry(namespace.into()).or_default();
            if certificate.assignment_epoch<*epoch{return Err(io::Error::other("shared assignment rollback"));}
            crate::retention::hold_together(bindings,&certificate.bindings,certificate.protected && !certificate.upgrade)?;
            *epoch=certificate.assignment_epoch;
            state.versions.insert((name.into(),blake3::hash(bytes).to_hex().to_string()),bytes.to_vec());
            self.blobs.lock().unwrap_or_else(|e|e.into_inner()).insert(name.into(),bytes.to_vec());return Ok(());
        }
        let certificate: crate::recovery_certificate::Certificate = serde_json::from_slice(bytes).map_err(io::Error::other)?;
        let prefix = if namespace.is_empty() { String::new() } else { format!("{namespace}/") };
        if name != format!("{prefix}{}", certificate.name().map_err(io::Error::other)?) { return Err(io::Error::new(io::ErrorKind::InvalidInput, "certificate name mismatch")); }
        let commit_name = format!("{prefix}recovery/commits/{}", hex::encode(certificate.commit));
        let commit = self.get(&commit_name)?;
        let fetch=|part:&crate::recovery::MetadataChunk|self.get(&format!("{prefix}{}",part.name())).map_err(|e|crate::Error::NotFound(e.to_string()));
        (if certificate.upgrade {certificate.verify_placement_for_envelope_with(&commit,&fetch)} else {certificate.verify_for_envelope_with(&commit,&fetch)}).map_err(io::Error::other)?;
        let own: crate::recovery_certificate::Receipt = serde_json::from_slice(&self.recovery_receipt(&commit_name, certificate.assignment.epoch)?).map_err(io::Error::other)?;
        if !certificate.receipts.iter().any(|r| r.authority == own.authority && r.signature == own.signature) { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "certificate omits own durable receipt")); }
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if retention.protected.contains(namespace) && !certificate.protected {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "established protection refuses a best-effort certificate"));
        }
        retention.observe_account(&crate::account::Account::decode(&certificate.assignment.account).map_err(io::Error::other)?, false)?;
        let denied = |why: &str| Err(io::Error::new(io::ErrorKind::PermissionDenied, why.to_string()));
        let assignment = serde_json::to_vec(&certificate.assignment).map_err(io::Error::other)?;
        let (epochs, held) = retention.assignments.entry(certificate.owner).or_default();
        if epochs.last_key_value().is_some_and(|(newest, _)| certificate.assignment.epoch < *newest) {
            return denied("home assignment epoch cannot roll back");
        }
        crate::retention::near_enough(certificate.assignment.epoch, epochs.last_key_value().map_or(0, |(newest, _)| *newest))?;
        let mut together = held.clone();
        crate::retention::hold_together(&mut together, &certificate.assignment.bindings, certificate.protected && !certificate.upgrade)?;
        if epochs.get(&certificate.assignment.epoch).is_some_and(|old| *old != assignment) {
            return denied("home assignment epoch already has a different immutable value");
        }
        *held = together;
        epochs.insert(certificate.assignment.epoch, assignment);
        let newest = epochs.last_key_value().map(|(_, a)| a.clone()).unwrap_or_default();
        self.blobs.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{prefix}{}", crate::recovery_certificate::ASSIGNMENT_NAME), newest);
        retention.versions.insert((name.into(), blake3::hash(bytes).to_hex().to_string()), bytes.to_vec());
        self.blobs.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), bytes.to_vec());
        Ok(())
    }
    fn reserve_capacity(&self, namespace: &str, desired: u64) -> io::Result<u64> {
        if let Some(r) = self.real() {
            self.up()?;
            // the size the test gave the box, not this disk's
            if desired > self.capacity.load(Ordering::SeqCst) {
                return Err(io::Error::other("protected capacity exhausted"));
            }
            return r.reserve_capacity(namespace, desired);
        }
        self.up()?;
        let mut retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        if !retention.enabled { return Err(io::Error::new(io::ErrorKind::Unsupported, "retention disabled")); }
        let namespace = namespace.trim_end_matches('/');
        let old = *retention.grants.get(namespace).unwrap_or(&0);
        if desired <= old { return Ok(old); }
        let promised = retention.grants.values().try_fold(0u64, |sum, n| sum.checked_add(*n)).ok_or_else(|| io::Error::other("capacity overflow"))?;
        if promised.saturating_sub(old).saturating_add(desired) > self.capacity.load(Ordering::SeqCst) { return Err(io::Error::other("protected capacity exhausted")); }
        retention.grants.insert(namespace.into(), desired); Ok(desired)
    }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.capacity_grant(namespace);
        }
        self.up()?;
        Ok(*self.retention.lock().unwrap_or_else(|e| e.into_inner()).grants.get(namespace.trim_end_matches('/')).unwrap_or(&0))
    }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.charged_usage(namespace);
        }
        self.up()?;
        let retention = self.retention.lock().unwrap_or_else(|e| e.into_inner());
        let prefix = if namespace.is_empty() { String::new() } else { format!("{}/", namespace.trim_end_matches('/')) };
        let mut counted = std::collections::BTreeSet::new();
        Ok(retention.versions.iter().filter(|((name, digest), _)| name.starts_with(&prefix) && counted.insert(digest))
            .map(|((name, _), bytes)| bytes.len() as u64 + name.len() as u64).sum())
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.list(prefix);
        }
        self.up()?;
        Ok(self
            .blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
    fn free(&self) -> io::Result<u64> {
        self.up()?;
        Ok(self
            .capacity
            .load(Ordering::SeqCst)
            .saturating_sub(self.used()))
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        let free = self.free()?;
        Ok((free, self.capacity.load(Ordering::SeqCst)))
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.list_page(prefix, after, limit);
        }
        crate::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.disks();
        }
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.takes_checkpoints();
        }
        Ok(true)
    }
    fn retirement_proof(&self, name: &str) -> std::io::Result<Vec<u8>> {
        if let Some(r) = self.real() {
            self.up()?;
            return r.retirement_proof(name);
        }
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Whether `name` is in `owner`'s space, or was sent for it and waits for a
/// record
pub fn belongs(name: &str, owner: &[u8; 32]) -> bool {
    let space = owner_prefix(owner);
    name.starts_with(&space) || name.strip_prefix("incoming/").is_some_and(|n| n.starts_with(&space.replace('/', "_")))
}

// "o/<owner hex>/": where an owner's blobs live on a box that keeps many
// owners' (boxes keep each owner's records apart)
pub fn owner_prefix(owner: &[u8; 32]) -> String {
    let mut s = String::from("o/");
    for b in owner {
        s.push_str(&format!("{b:02x}"));
    }
    s.push('/');
    s
}

// One owner's space on a box: every name under its owner prefix, but join
// requests and answers, which a new device makes before it knows its owner.
pub struct Scoped {
    inner: Arc<dyn PieceStore>,
    prefix: String,
}

impl Scoped {
    pub fn new(inner: Arc<dyn PieceStore>, owner: &[u8; 32]) -> Scoped {
        Scoped {
            inner,
            prefix: owner_prefix(owner),
        }
    }

    fn name(&self, name: &str) -> String {
        if name.starts_with("join/") {
            name.to_string()
        } else {
            format!("{}{name}", self.prefix)
        }
    }
}

impl PieceStore for Scoped {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.put(&self.name(name), bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.inner.get(&self.name(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.inner.get_range(&self.name(name), offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.inner.exists(&self.name(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.inner.delete(&self.name(name))
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        let full = self.name(prefix);
        Ok(self
            .inner
            .list(&full)?
            .into_iter()
            .map(|n| match n.strip_prefix(&self.prefix) {
                Some(rest) if !prefix.starts_with("join/") => rest.to_string(),
                _ => n,
            })
            .collect())
    }
    fn list_page(&self,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {
        let full=self.name(prefix);let cursor=if after.is_empty(){String::new()}else{self.name(after)};
        Ok(self.inner.list_page(&full,&cursor,limit)?.into_iter().map(|n|match n.strip_prefix(&self.prefix){Some(rest) if !prefix.starts_with("join/")=>rest.to_string(),_=>n}).collect())
    }
    fn free(&self) -> io::Result<u64> {
        self.inner.free()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.inner.takes_records()
    }
    fn takes_later_kinds(&self) -> io::Result<bool> {
        self.inner.takes_later_kinds()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.inner.space()
    }
    fn ask_again(&self) { self.inner.ask_again() }
    fn ask_again_hourly(&self) { self.inner.ask_again_hourly() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.inner.disks()
    }
    fn retention_capability(&self) -> io::Result<bool> { self.inner.retention_capability() }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        let dependencies = dependencies.iter().map(|(name, digest)| (self.name(name), *digest)).collect::<Vec<_>>();
        self.inner.commit_recovery(&self.name(name), bytes, &dependencies)
    }
    // the list's names are already relative to the namespace, as its chunks are
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &crate::recovery_list::ListRef) -> io::Result<()> {
        self.inner.commit_recovery_listed(&self.name(name), bytes, list)
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> { self.inner.retention_protected(&self.name(namespace)) }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> { self.inner.latch_protection(&self.name(namespace)) }
    fn authority_key(&self) -> io::Result<[u8; 32]> { self.inner.authority_key() }
    fn protection_receipt(&self, namespace:&str)->io::Result<Vec<u8>> {self.inner.protection_receipt(&self.name(namespace))}
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> { self.inner.shared_challenge(&self.name(namespace)) }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> { self.inner.authorize_shared(&self.name(namespace), commit, authorization) }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> { self.inner.retirement_proof(&self.name(name)) }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> { self.inner.recovery_receipt(&self.name(name), epoch) }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.inner.admit_recovery_certificate(&self.name(name), bytes) }
    fn reserve_capacity(&self, namespace: &str, desired: u64) -> io::Result<u64> { self.inner.reserve_capacity(&self.name(namespace), desired) }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> { self.inner.capacity_grant(&self.name(namespace)) }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> { self.inner.charged_usage(&self.name(namespace)) }
}

#[cfg(test)]
mod bootstrap_tests {
    use super::*;
    // audit-retention-hardware P2: the one-time capture of an old store restarted from the beginning
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn interrupted_legacy_capture_resumes_after_its_last_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER), b"legacy").unwrap();
        for d in 0..6 { fs::create_dir_all(dir.path().join(format!("o/a/d{d}"))).unwrap(); for f in 0..100 { fs::write(dir.path().join(format!("o/a/d{d}/f{f:03}")), format!("{d}/{f}")).unwrap(); } }
        BOOTSTRAP_STOP.with(|s| s.set(Some(300)));
        assert!(DirStore::open(dir.path()).is_err());
        BOOTSTRAP_STOP.with(|s| s.set(None));
        let cursor = fs::read_to_string(dir.path().join(".retained-v1/bootstrap-cursor")).unwrap();
        assert_eq!(cursor, "o/a/d2/f054", "checkpoint after 256 names in lexical order, the box marker first");
        BOOTSTRAP_VISITS.with(|v| v.set(0));
        let store = DirStore::open(dir.path()).unwrap();
        let resumed = BOOTSTRAP_VISITS.with(|v| v.get());
        assert_eq!(resumed, 601 - 256, "only names after the checkpoint are walked again");
        assert!(!dir.path().join(".retained-v1/bootstrap-cursor").exists());
        let captured: std::collections::BTreeSet<_> = store.retained_versions().unwrap().into_iter().map(|v| v.name).collect();
        for d in 0..6 { for f in 0..100 { assert!(captured.contains(&format!("o/a/d{d}/f{f:03}")), "{d}/{f}"); } }
        BOOTSTRAP_VISITS.with(|v| v.set(0));
        DirStore::open(dir.path()).unwrap();
        assert_eq!(BOOTSTRAP_VISITS.with(|v| v.get()), 0, "a finished capture never walks again");
    }
}

#[cfg(test)]
mod listed_names_tests {
    use super::*;

    // a listing's names are '/'-joined on every system, and each can be
    // read and deleted by that name (on Windows the path's own '\\' did not)
    #[test]
    fn what_a_listing_names_can_be_read_and_deleted_by_that_name() {
        let tmp = tempfile::tempdir().unwrap();
        let store = DirStore::create_local(tmp.path()).unwrap();
        for n in ["pieces/ab/one", "pieces/cd/ef/two", "top"] {
            store.put(n, n.as_bytes()).unwrap();
        }
        let listed = store.list("pieces/").unwrap();
        assert_eq!(listed, ["pieces/ab/one", "pieces/cd/ef/two"]);
        assert_eq!(store.list_page("pieces/", "", 10).unwrap(), listed);
        for n in &listed {
            assert_eq!(store.get(n).unwrap(), n.as_bytes());
            store.delete(n).unwrap();
        }
        assert!(store.list("pieces/").unwrap().is_empty());
        assert_eq!(blob_name(&Path::new("a").join("b").join("c")), "a/b/c");
    }

    // a value sent again is only flushed: Windows flushes through a handle
    // open for writing alone
    #[test]
    fn a_value_put_again_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        for _ in 0..2 {
            store.put("index/0000000000000001.mark", b"1").unwrap();
        }
        assert_eq!(store.get("index/0000000000000001.mark").unwrap(), b"1");
    }

    #[test]
    fn a_lock_is_waited_for_and_not_without_end() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER), b"x").unwrap();
        let open = || OpenOptions::new().read(true).write(true).open(dir.path().join(MARKER)).unwrap();
        let has = exclusive_file_lock(open()).unwrap();
        assert_eq!(wait_for_lock(&open(), Duration::from_millis(50)).unwrap_err().kind(), io::ErrorKind::TimedOut);
        let other = open();
        let waits = std::thread::spawn(move || wait_for_lock(&other, LOCK_WAIT));
        std::thread::sleep(Duration::from_millis(50));
        drop(has);
        waits.join().unwrap().unwrap();
    }
}
