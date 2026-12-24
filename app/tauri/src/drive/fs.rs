//! The drive's answers to the system on Linux (files-drive.md, Who serves
//! it, Reading and writing without blocking): every call answered from
//! what is in memory, the tree swapped in whole after each sync and the
//! staged changes over it, never the client or the device's state. Reads
//! go by each file's plan; writes go to a sealed scratch and are recorded
//! with the drive core's stage, which the worker commits between the
//! sync's steps. `fuse.rs` puts this on `/dev/fuse`; the tests call it
//! directly.
use super::read::{self, Chunked, Env, Kept, ReadErr, Source};
use super::scratch::{Below, KeptKey, OpenKey, Scratch};

/// A scratch read back after a kill: where it goes, on what, and it
pub(crate) type Back = (Spot, Option<VersionId>, Arc<Scratch>);
use commonty_drive::guard::Question;
use commonty_drive::names;
use commonty_drive::stage::{self, Event, Refused, Stage, Staged, Target};
use commonty_drive::store::{Root, Spot, StageId};
use commonty_drive::tree::{Home, Id, Kind, Node, Tree};
use commonty_storage::client::Plans;
use commonty_drive::VersionId;
use fuser::{Errno, FileAttr, FileType, INodeNo};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) type Res<T> = Result<T, Errno>;

/// How long an open waits while the app's unlock window shows
pub(crate) const LOCKED_WAIT: Duration = Duration::from_secs(30);
/// The most one call waits on the boxes
pub(crate) const DEADLINE: Duration = Duration::from_secs(20);

const O_ACCMODE: i32 = 0o3;
const O_TRUNC: i32 = 0o1000;
const O_EXCL: i32 = 0o200;
pub(crate) const KEEP: &str = "user.commonty.keep";

/// What the drive shows: the tree, and while unlocked each own file's plan
#[derive(Default)]
pub(crate) struct Snap {
    pub tree: Arc<Tree>,
    pub plans: Plans,
    pub unlocked: bool,
    /// each space file's reader, while unlocked (its keys go at the lock)
    pub shared: HashMap<Spot, Arc<dyn Chunked>>,
}

/// What the app is told (the page shows it when it is ready to)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// a file opened while locked: the unlock window shows
    Unlock,
    /// a file not on this device opened while no box answers
    Offline(String),
    /// a change kept on this device, and why
    Refused(Spot, String),
    /// a file uploading or downloading, how far; None once done
    Syncing(Spot, Option<u8>),
    /// a change made here waiting to upload, or not any more
    Waiting(Spot, bool),
    /// a change in a space the person may only view: kept on this device
    /// (true: the edge refused it), or refused at once (false)
    ViewOnly(Spot, bool),
    /// "A program deleted 1,240 files in Commonty"
    Question(Question),
}

/// What the drive needs of the app
pub(crate) trait Backend: Send + Sync {
    /// no box answers now
    fn offline(&self) -> bool;
    fn tell(&self, n: Notice);
    /// the worker has something to do
    fn kick(&self);
    fn pinned(&self, id: &Id) -> bool;
    /// "Keep on this device" on or off
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Res<()>;
    fn opened(&self, id: &Id, kept: u64);
    /// more of an open file kept here
    fn fetched(&self, id: &Id, kept: u64);
    fn closed(&self, id: &Id);
    /// seconds, as the stage counts them
    fn now(&self) -> u64;
}

/// What an inode stands for: never what it is shown as
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Root,
    Photos,
    Store(Spot),
    Photo([u8; 32]),
    /// a node with a stored name that is not UTF-8: shown, read only
    Odd(Id),
}

impl Key {
    fn files() -> Key {
        Key::Store(Spot::own(""))
    }
    fn spot(&self) -> Option<&Spot> {
        match self {
            Key::Store(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Body {
    None,
    Stored(Spot),
    Scratch(StageId),
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub key: Key,
    pub kind: Kind,
    pub size: u64,
    pub time: i64,
    pub read_only: bool,
    pub fixed: bool,
    pub body: Body,
    /// its node in the tree, for pins and the cache
    pub id: Option<Id>,
    /// the version a save from it goes on top of
    pub version: Option<VersionId>,
}

#[derive(Default)]
struct Inodes {
    by_key: HashMap<Key, u64>,
    by_ino: HashMap<u64, Key>,
    next: u64,
}

impl Inodes {
    fn ino(&mut self, k: &Key) -> u64 {
        if *k == Key::Root {
            return 1;
        }
        if let Some(i) = self.by_key.get(k) {
            return *i;
        }
        self.next = self.next.max(1) + 1;
        self.by_key.insert(k.clone(), self.next);
        self.by_ino.insert(self.next, k.clone());
        self.next
    }
    fn key(&self, ino: u64) -> Option<Key> {
        if ino == 1 {
            return Some(Key::Root);
        }
        self.by_ino.get(&ino).cloned()
    }
    fn known(&self, k: &Key) -> Option<u64> {
        if *k == Key::Root {
            return Some(1);
        }
        self.by_key.get(k).copied()
    }
    // a rename keeps the inode: the kernel's names follow it, a folder's
    // with everything in it
    fn moved(&mut self, from: &Spot, to: &Spot) {
        let moving: Vec<(Key, u64)> = self
            .by_key
            .iter()
            .filter(|(k, _)| matches!(k, Key::Store(s) if s == from || s.inside(from)))
            .map(|(k, i)| (k.clone(), *i))
            .collect();
        for (k, _) in &moving {
            self.by_key.remove(k);
        }
        for (k, i) in moving {
            let Key::Store(s) = k else { continue };
            let n = Key::Store(if s == *from { to.clone() } else { s.moved(from, to) });
            // what the name held before is no longer that inode
            if let Some(old) = self.by_key.insert(n.clone(), i) {
                self.by_ino.remove(&old);
            }
            self.by_ino.insert(i, n);
        }
    }
}

enum HBody {
    Empty,
    // a stored file and the plan of the version it opened at (None while
    // locked: plans and their keys leave at the lock)
    Stored { spot: Spot, version: Option<VersionId>, src: Option<Arc<Source>> },
    Scratch(Arc<Scratch>),
}

struct Handle {
    key: Mutex<Key>,
    id: Option<Id>,
    write: bool,
    body: Mutex<HBody>,
    memo: read::Memo,
    last_end: AtomicU64,
    // its writes are recorded and hold the file from committing
    wrote: AtomicBool,
    program: String,
}

// a save staged before a restart, read back at the unlock: where it goes,
// the version it was based on, its bytes, and whether the person was told it
// cannot go there (a space now view only)
struct Restored {
    at: Spot,
    base: Option<VersionId>,
    scratch: Arc<Scratch>,
    told: bool,
}

// The flush after closes: every scratch closed meanwhile flushed together,
// at most a second after the first, or sooner after so many bytes
pub(crate) struct Flusher {
    todo: Mutex<(Vec<Arc<Scratch>>, u64, Option<Instant>)>,
    wake: Condvar,
    folders: Arc<super::folderlog::Log>,
}

const FLUSH_AFTER: Duration = Duration::from_secs(1);
const FLUSH_BYTES: u64 = 64 << 20;
// in every build, the release's too: a power cut takes at most a second of
// closed files (files-drive.md, Durable writes)
const _: () = assert!(FLUSH_AFTER.as_secs() <= 1 && FLUSH_BYTES <= 64 << 20);

impl Flusher {
    fn new(folders: Arc<super::folderlog::Log>) -> Arc<Flusher> {
        let f = Arc::new(Flusher { todo: Mutex::new((Vec::new(), 0, None)), wake: Condvar::new(), folders });
        let weak = Arc::downgrade(&f);
        std::thread::spawn(move || loop {
            let Some(f) = weak.upgrade() else { return };
            let batch = {
                let mut t = lock(&f.todo);
                match t.2 {
                    Some(first) if first.elapsed() >= FLUSH_AFTER || t.1 >= FLUSH_BYTES => {
                        t.1 = 0;
                        t.2 = None;
                        std::mem::take(&mut t.0)
                    }
                    Some(first) => {
                        let left = FLUSH_AFTER.saturating_sub(first.elapsed());
                        drop(f.wake.wait_timeout(t, left));
                        continue;
                    }
                    None => {
                        drop(f.wake.wait_timeout(t, FLUSH_AFTER));
                        continue;
                    }
                }
            };
            // the folder once for the new names, then each file
            if let Some(dir) = batch.iter().find(|s| s.needs_naming()).and_then(|s| s.folder()) {
                if let Err(e) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
                    eprintln!("drive: the scratch folder not flushed: {e}");
                }
            }
            for s in batch {
                if let Err(e) = s.flush_data() {
                    eprintln!("drive: a closed file not flushed: {e:?}");
                }
            }
            if let Err(e) = f.folders.flush() {
                eprintln!("drive: the folder log not flushed: {e}");
            }
        });
        f
    }

    #[cfg(test)]
    /// When the flush of what it holds is due: at most FLUSH_AFTER after
    /// the first close it holds
    pub fn due(&self) -> Option<Instant> {
        lock(&self.todo).2.map(|first| first + FLUSH_AFTER)
    }

    // a change to names: flushed with the next batch
    fn touch(&self) {
        let mut t = lock(&self.todo);
        t.2.get_or_insert_with(Instant::now);
        self.wake.notify_all();
    }

    fn add(&self, s: Arc<Scratch>) {
        let mut t = lock(&self.todo);
        t.1 += s.written_bytes();
        if !t.0.iter().any(|x| x.id == s.id) {
            t.0.push(s);
        }
        t.2.get_or_insert_with(Instant::now);
        self.wake.notify_all();
    }
}

// what a kept scratch's record says it is: where, on what, and the staged
// save that keeps it now, if any
fn about(at: &Spot, base: Option<VersionId>, item: Option<&str>) -> Vec<u8> {
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, b: &[u8]| {
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    };
    match &at.root {
        Root::Own => put(&mut out, b""),
        Root::Space(r) => put(&mut out, r.as_bytes()),
    }
    put(&mut out, at.path.as_bytes());
    match base {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.device.to_le_bytes());
            out.extend_from_slice(&v.seq.to_le_bytes());
        }
        None => out.push(0),
    }
    put(&mut out, item.unwrap_or_default().as_bytes());
    out
}

fn about_parse(b: &[u8]) -> Option<(Spot, Option<VersionId>, Option<String>)> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = b.get(at..at + n)?;
        at += n;
        Some(s)
    };
    let len = |t: &[u8]| u32::from_le_bytes(t.try_into().unwrap_or_default()) as usize;
    let n = len(take(4)?);
    let root = String::from_utf8(take(n)?.to_vec()).ok()?;
    let n = len(take(4)?);
    let path = String::from_utf8(take(n)?.to_vec()).ok()?;
    let base = match take(1)?[0] {
        1 => Some(VersionId { device: u64::from_le_bytes(take(8)?.try_into().ok()?), seq: u64::from_le_bytes(take(8)?.try_into().ok()?) }),
        _ => None,
    };
    let n = len(take(4)?);
    let item = String::from_utf8(take(n)?.to_vec()).ok()?;
    let spot = if root.is_empty() { Spot::own(&path) } else { Spot::space(&root, &path) };
    Some((spot, base, (!item.is_empty()).then_some(item)))
}

// the race tests' hook: run once a new scratch can be seen and before its
// caller goes on (the clean-up, put in that moment every time)
#[cfg(test)]
thread_local! {
    pub(crate) static BETWEEN: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

fn between_steps() {
    #[cfg(test)]
    BETWEEN.with(|b| {
        if let Some(f) = &*b.borrow() {
            f()
        }
    });
}

pub(crate) struct Fs {
    snap: Mutex<Arc<Snap>>,
    unlocked: Condvar,
    pub(crate) stage: Mutex<Stage>,
    inodes: Mutex<Inodes>,
    handles: Mutex<HashMap<u64, Arc<Handle>>>,
    pub(crate) scratches: Mutex<HashMap<StageId, Arc<Scratch>>>,
    pub(crate) kept: Arc<Kept>,
    backend: Arc<dyn Backend>,
    next: AtomicU64,
    scratch_dir: PathBuf,
    dir: PathBuf,
    pub(crate) locked_wait: Duration,
    pub(crate) deadline: Duration,
    uid: u32,
    gid: u32,
    // the version each inode last opened at: the kernel's page cache is
    // kept while it is unchanged
    seen: Mutex<HashMap<u64, Option<VersionId>>>,
    // "Free up space" on files open or with a change not committed: their
    // kept chunks go when that ends
    freeing: Mutex<std::collections::HashSet<Id>>,
    // a space's saves staged before a restart, read back at the unlock:
    // recorded once the space is in the tree again
    restored: Mutex<Vec<Restored>>,
    // the closed files written to the system and not flushed yet
    pub(crate) flusher: Arc<Flusher>,
    // names changed here and not sent yet, kept across a kill
    folders: Arc<super::folderlog::Log>,
    // a log from before not read back yet: it is never emptied till it is
    folders_waiting: AtomicBool,
    replay: Mutex<Vec<super::folderlog::Change>>,
    kept_key: Mutex<Option<Arc<KeptKey>>>,
    // during a move: the root each written file under it was in
    moved_from: Mutex<HashMap<StageId, Root>>,
    // read back after a kill and waiting for what was under them
    unwhole: Mutex<Vec<Back>>,
    // a tree read unlocked since the app started: until then (locked after a
    // restart) a folder's names are not known, and none is listed as empty
    known: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn tree_id(s: &Spot, folder: bool) -> Id {
    match &s.root {
        Root::Own if s.path.is_empty() => Id::files(),
        Root::Own => Id::own(s.path.as_bytes(), folder),
        Root::Space(r) => Id::space(r, s.path.as_bytes(), folder),
    }
}

fn stored<'t>(tree: &'t Tree, s: &Spot) -> Option<&'t Node> {
    tree.get(&tree_id(s, false)).or_else(|| tree.get(&tree_id(s, true)))
}

fn key_of(n: &Node) -> Key {
    let utf8 = |p: &[u8]| String::from_utf8(p.to_vec()).ok();
    let k = match &n.home {
        Home::Root => Some(Key::Root),
        Home::Files => Some(Key::files()),
        Home::Photos => Some(Key::Photos),
        Home::Own(p) => utf8(p).map(|p| Key::Store(Spot::own(&p))),
        Home::Space { record, path } => utf8(path).map(|p| Key::Store(Spot::space(record, &p))),
        Home::Photo(e) => Some(Key::Photo(*e)),
    };
    k.unwrap_or_else(|| Key::Odd(n.id.clone()))
}

pub(crate) fn errno(r: Refused) -> Errno {
    match r {
        Refused::ReadOnly | Refused::NotMedia(_) => Errno::EROFS,
        Refused::Fixed | Refused::Top | Refused::Link => Errno::EPERM,
        Refused::Name(_) => Errno::EINVAL,
        Refused::NotFound => Errno::ENOENT,
    }
}

fn read_errno(e: &ReadErr) -> Errno {
    match e {
        ReadErr::Locked => Errno::EACCES,
        ReadErr::Offline | ReadErr::Late | ReadErr::Failed(_) => Errno::EIO,
    }
}

/// The program behind a call, for the mass-change guard: its executable as
/// the kernel resolves it, that file's device and inode (a binary replaced
/// at the same path is another program) and the user it runs as. Never its
/// `comm`, which a process sets itself: renaming itself after an allowed
/// program, or a new name for each deletion, is still the same program
pub(crate) fn program(pid: u32) -> String {
    use std::os::unix::fs::MetadataExt;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe"));
    let file = std::fs::metadata(format!("/proc/{pid}/exe"));
    let uid = std::fs::metadata(format!("/proc/{pid}")).map(|m| m.uid());
    match (exe, file, uid) {
        (Ok(exe), Ok(f), Ok(uid)) => format!("{} [{}:{} uid {uid}]", exe.display(), f.dev(), f.ino()),
        // gone already, or not to be looked at: every such caller of one
        // user counted together (a new process per batch starts no count
        // afresh), and an answer settles only the deletions it was shown
        _ => {
            let uid = std::fs::read_to_string(format!("/proc/{pid}/status"))
                .ok()
                .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Uid:").and_then(|u| u.split_whitespace().next().map(str::to_string))));
            match uid {
                Some(uid) => format!("{UNKNOWN} [uid {uid}]"),
                None => UNKNOWN.to_string(),
            }
        }
    }
}

pub(crate) const UNKNOWN: &str = "an unknown program";

fn name_str(name: &OsStr) -> Res<&str> {
    name.to_str().ok_or(Errno::EINVAL)
}

// a stored file read by its plan, under what a scratch was not written
struct StoredBelow {
    src: Arc<Source>,
    kept: Arc<Kept>,
    offline: Arc<dyn Fn() -> bool + Send + Sync>,
    deadline: Duration,
}

impl Below for StoredBelow {
    fn len(&self) -> u64 {
        self.src.len()
    }
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, ReadErr> {
        let env = Env { kept: &self.kept, offline: &*self.offline, deadline: Instant::now() + self.deadline };
        read::range(&env, &self.src, offset, len, &Mutex::new(None))
    }
    fn remote(&self) -> bool {
        true
    }
}

impl Fs {
    pub fn new(dir: &Path, backend: Arc<dyn Backend>) -> Fs {
        let folders = Arc::new(super::folderlog::Log::new(dir));
        use std::os::unix::fs::MetadataExt;
        let me = std::fs::metadata("/proc/self").ok();
        let start = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_micros() as u64);
        Fs {
            snap: Mutex::new(Arc::new(Snap::default())),
            unlocked: Condvar::new(),
            stage: Mutex::new(Stage::new()),
            inodes: Mutex::new(Inodes::default()),
            handles: Mutex::new(HashMap::new()),
            scratches: Mutex::new(HashMap::new()),
            kept: Arc::new(Kept::new(&dir.join("chunks"))),
            backend,
            next: AtomicU64::new(start),
            scratch_dir: dir.join("scratch"),
            dir: dir.to_path_buf(),
            locked_wait: LOCKED_WAIT,
            deadline: DEADLINE,
            uid: me.as_ref().map_or(0, |m| m.uid()),
            gid: me.as_ref().map_or(0, |m| m.gid()),
            seen: Mutex::new(HashMap::new()),
            freeing: Mutex::new(Default::default()),
            restored: Mutex::new(Vec::new()),
            known: AtomicBool::new(false),
            flusher: Flusher::new(folders.clone()),
            folders_waiting: AtomicBool::new(folders.any()),
            folders,
            replay: Mutex::new(Vec::new()),
            kept_key: Mutex::new(None),
            moved_from: Mutex::new(HashMap::new()),
            unwhole: Mutex::new(Vec::new()),
        }
    }

    /// Where the drive keeps its sealed chunks and scratches
    pub fn kept_dir(&self) -> &Path {
        &self.dir
    }

    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }

    pub fn snap(&self) -> Arc<Snap> {
        lock(&self.snap).clone()
    }

    /// A new snapshot in, the one it replaced back
    pub fn swap(&self, s: Snap) -> Arc<Snap> {
        if s.unlocked {
            self.known.store(true, Ordering::SeqCst);
        }
        let old = std::mem::replace(&mut *lock(&self.snap), Arc::new(s));
        self.unlocked.notify_all();
        old
    }

    /// The same, only while `still` holds, asked with the snapshot held: a
    /// lock that has begun by then finds nothing of this one after it
    pub fn swap_while(&self, s: Snap, still: impl Fn() -> bool) -> Option<Arc<Snap>> {
        let mut now = lock(&self.snap);
        if !still() {
            return None;
        }
        if s.unlocked {
            self.known.store(true, Ordering::SeqCst);
        }
        let old = std::mem::replace(&mut *now, Arc::new(s));
        drop(now);
        self.unlocked.notify_all();
        Some(old)
    }

    // a folder of files whose names are not known yet (locked since the app
    // started): the unlock window shows and the call waits for it, as an
    // open does, then EACCES; never an empty folder that is not
    fn names_known(&self, k: &Key) -> Res<()> {
        if !matches!(k, Key::Store(_) | Key::Root | Key::Photos) || self.known.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.wait_unlocked().map(|_| ())
    }

    /// The device locked: the plans and their keys go, the tree stays
    /// listed; no byte is read until the unlock
    pub fn locked(&self) {
        *lock(&self.kept_key) = None;
        let tree = self.snap().tree.clone();
        self.swap(Snap { tree, unlocked: false, ..Default::default() });
        for h in lock(&self.handles).values() {
            *lock(&h.memo) = None;
            if let HBody::Stored { src, .. } = &mut *lock(&h.body) {
                *src = None;
            }
        }
    }

    // a change refused in a space the person may only view: the window told
    fn view_only(&self, at: &Key) -> Errno {
        if let Key::Store(s) = at {
            if matches!(s.root, Root::Space(_)) {
                self.backend.tell(Notice::ViewOnly(s.clone(), false));
            }
        }
        Errno::EROFS
    }

    fn offline_fn(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let b = self.backend.clone();
        Arc::new(move || b.offline())
    }

    // unlocked now, or after the unlock window was shown and answered in time
    fn wait_unlocked(&self) -> Res<Arc<Snap>> {
        let mut s = lock(&self.snap);
        if s.unlocked {
            return Ok(s.clone());
        }
        self.backend.tell(Notice::Unlock);
        let until = Instant::now() + self.locked_wait;
        while !s.unlocked {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Errno::EACCES);
            }
            s = self.unlocked.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        Ok(s.clone())
    }

    pub fn ino(&self, k: &Key) -> u64 {
        lock(&self.inodes).ino(k)
    }

    pub fn known(&self, k: &Key) -> Option<u64> {
        lock(&self.inodes).known(k)
    }

    fn key(&self, ino: u64) -> Res<Key> {
        lock(&self.inodes).key(ino).ok_or(Errno::ENOENT)
    }

    fn entry_in(&self, snap: &Snap, stage: &Stage, key: &Key) -> Option<Entry> {
        let tree = &snap.tree;
        let node_entry = |n: &Node, key: Key, read_only: bool| Entry {
            key,
            kind: n.kind,
            size: n.size,
            time: n.modified,
            read_only: read_only || n.read_only,
            fixed: n.fixed,
            body: Body::None,
            id: Some(n.id.clone()),
            version: n.version,
        };
        match key {
            Key::Root => Some(Entry { key: Key::Root, kind: Kind::Folder, size: 0, time: 0, read_only: false, fixed: true, body: Body::None, id: Some(Id::root()), version: None }),
            // the Photos folder's own edits and files come with step 6
            Key::Photos => tree.get(&Id::photos()).map(|n| node_entry(n, key.clone(), true)),
            Key::Photo(e) => tree.get(&Id::photo(e)).map(|n| node_entry(n, key.clone(), true)),
            Key::Odd(id) => tree.get(id).map(|n| node_entry(n, key.clone(), true)),
            Key::Store(s) => {
                let ro = !stage::writable(tree, &s.root);
                let file = |size, time, body, version| Entry { key: key.clone(), kind: Kind::File, size, time, read_only: ro, fixed: false, body, id: Some(tree_id(s, false)), version };
                match stage.staged(s) {
                    Some(Staged::Gone) => None,
                    Some(Staged::Folder) => {
                        let time = stored(tree, s).map_or(0, |n| n.modified);
                        Some(Entry { key: key.clone(), kind: Kind::Folder, size: 0, time, read_only: ro, fixed: false, body: Body::None, id: Some(tree_id(s, true)), version: None })
                    }
                    Some(Staged::File { stage: Some(id), origin }) => {
                        let size = lock(&self.scratches).get(&id).map_or(0, |x| x.size());
                        Some(file(size, self.backend.now() as i64, Body::Scratch(id), origin.and_then(|o| o.1)))
                    }
                    Some(Staged::File { stage: None, origin: Some((o, v)) }) => {
                        let n = stored(tree, &o);
                        Some(file(n.map_or(0, |n| n.size), n.map_or(0, |n| n.modified), Body::Stored(o), v))
                    }
                    Some(Staged::File { stage: None, origin: None }) => Some(file(0, 0, Body::None, None)),
                    None => {
                        let n = stored(tree, s)?;
                        let mut e = node_entry(n, key.clone(), false);
                        if n.kind == Kind::File {
                            e.body = Body::Stored(s.clone());
                        }
                        Some(e)
                    }
                }
            }
        }
    }

    pub fn entry(&self, key: &Key) -> Option<Entry> {
        let snap = self.snap();
        let stage = lock(&self.stage);
        self.entry_in(&snap, &stage, key)
    }

    fn children_in(&self, snap: &Snap, stage: &Stage, key: &Key) -> Vec<(String, Key)> {
        let tree = &snap.tree;
        let mut out: Vec<(String, Key)> = Vec::new();
        let from_tree = |id: &Id, out: &mut Vec<(String, Key)>| {
            for n in tree.list(id) {
                let k = key_of(n);
                if k.spot().is_some_and(|s| stage.staged(s) == Some(Staged::Gone)) {
                    continue;
                }
                out.push((n.name.clone(), k));
            }
        };
        match key {
            Key::Root => from_tree(&Id::root(), &mut out),
            Key::Photos => from_tree(&Id::photos(), &mut out),
            Key::Store(s) => {
                if stage.staged(s) == Some(Staged::Gone) {
                    return out;
                }
                if let Some(n) = stored(tree, s).filter(|n| n.kind == Kind::Folder) {
                    from_tree(&n.id, &mut out);
                }
                for (c, st) in stage.staged_in(s) {
                    let k = Key::Store(c.clone());
                    if st == Staged::Gone || out.iter().any(|(_, x)| *x == k) {
                        continue;
                    }
                    out.push((c.name().to_string(), k));
                }
            }
            Key::Photo(_) | Key::Odd(_) => {}
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn child_in(&self, snap: &Snap, stage: &Stage, parent: &Key, name: &str) -> Option<Key> {
        match parent {
            Key::Store(s) => {
                if names::part_ok(name.as_bytes()) {
                    let c = s.child(name);
                    match stage.staged(&c) {
                        Some(Staged::Gone) | None => {}
                        Some(_) => return Some(Key::Store(c)),
                    }
                }
                if stage.staged(s) == Some(Staged::Gone) {
                    return None;
                }
                let n = stored(&snap.tree, s)?;
                let k = key_of(snap.tree.child(&n.id, name)?);
                if k.spot().is_some_and(|x| stage.staged(x) == Some(Staged::Gone)) {
                    return None;
                }
                Some(k)
            }
            Key::Root | Key::Photos => {
                let id = if *parent == Key::Root { Id::root() } else { Id::photos() };
                snap.tree.child(&id, name).map(key_of)
            }
            _ => None,
        }
    }

    pub fn attr(&self, ino: u64, e: &Entry) -> FileAttr {
        let t = UNIX_EPOCH + Duration::from_secs(e.time.max(0) as u64);
        let (kind, perm) = match (e.kind, e.read_only) {
            _ if ino == 1 => (FileType::Directory, 0o700),
            (Kind::Folder, false) => (FileType::Directory, 0o755),
            (Kind::Folder, true) => (FileType::Directory, 0o555),
            (Kind::File, false) => (FileType::RegularFile, 0o644),
            (Kind::File, true) => (FileType::RegularFile, 0o444),
        };
        FileAttr {
            ino: INodeNo(ino),
            size: e.size,
            blocks: e.size.div_ceil(512),
            atime: t,
            mtime: t,
            ctime: t,
            crtime: t,
            kind,
            perm,
            nlink: if kind == FileType::Directory { 2 } else { 1 },
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            blksize: 128 << 10,
            flags: 0,
        }
    }

    pub fn lookup(&self, parent: u64, name: &OsStr) -> Res<FileAttr> {
        let name = name_str(name).map_err(|_| Errno::ENOENT)?;
        let pk = self.key(parent)?;
        self.names_known(&pk)?;
        let snap = self.snap();
        let e = {
            let stage = lock(&self.stage);
            let k = self.child_in(&snap, &stage, &pk, name).ok_or(Errno::ENOENT)?;
            self.entry_in(&snap, &stage, &k).ok_or(Errno::ENOENT)?
        };
        let ino = self.ino(&e.key);
        Ok(self.attr(ino, &e))
    }

    pub fn getattr(&self, ino: u64) -> Res<FileAttr> {
        let k = self.key(ino)?;
        // a file being written: its size as written so far, from the scratch
        // its last writer recorded (never another handle's older one)
        let e = self.entry(&k).ok_or(Errno::ENOENT)?;
        Ok(self.attr(ino, &e))
    }

    /// A folder's entries, `.` and `..` first
    pub fn readdir(&self, ino: u64) -> Res<Vec<(u64, FileType, String)>> {
        let k = self.key(ino)?;
        self.names_known(&k)?;
        let snap = self.snap();
        let kids = {
            let stage = lock(&self.stage);
            let e = self.entry_in(&snap, &stage, &k).ok_or(Errno::ENOENT)?;
            if e.kind != Kind::Folder {
                return Err(Errno::ENOTDIR);
            }
            let kids = self.children_in(&snap, &stage, &k);
            kids.into_iter().filter_map(|(name, k)| Some((name, self.entry_in(&snap, &stage, &k)?))).collect::<Vec<_>>()
        };
        let mut out = vec![(ino, FileType::Directory, ".".to_string()), (ino, FileType::Directory, "..".to_string())];
        let mut inodes = lock(&self.inodes);
        for (name, e) in kids {
            let t = if e.kind == Kind::Folder { FileType::Directory } else { FileType::RegularFile };
            out.push((inodes.ino(&e.key), t, name));
        }
        Ok(out)
    }

    fn stored_source(&self, snap: &Snap, spot: &Spot, id: Option<&Id>) -> Result<Arc<Source>, ReadErr> {
        let id = id.cloned().unwrap_or_else(|| tree_id(spot, false));
        if spot.root != Root::Own {
            let r = snap.shared.get(spot).cloned().ok_or_else(|| ReadErr::Failed(format!("no reader for {}", spot.path)))?;
            return Ok(Arc::new(Source::new(r, id)));
        }
        let plan = snap.plans.get(&spot.path).ok_or_else(|| ReadErr::Failed(format!("no plan for {}", spot.path)))?;
        Ok(Arc::new(Source::new(plan, id)))
    }

    fn below(&self, body: &HBody) -> Result<Option<Arc<dyn Below>>, ReadErr> {
        Ok(match body {
            HBody::Empty => None,
            HBody::Scratch(s) => Some(s.clone() as Arc<dyn Below>),
            HBody::Stored { src: Some(src), .. } => Some(Arc::new(StoredBelow { src: src.clone(), kept: self.kept.clone(), offline: self.offline_fn(), deadline: self.deadline })),
            HBody::Stored { src: None, .. } => return Err(ReadErr::Locked),
        })
    }

    // a scratch, counted as being written from before anyone can see it: a
    // clean-up never takes it until its writer lets go (`writing(false)`),
    // by which time it is staged or read back, or not needed
    fn new_scratch(&self, below: Option<Arc<dyn Below>>) -> Res<Arc<Scratch>> {
        let id = StageId(self.next.fetch_add(1, Ordering::SeqCst));
        let kept = self.kept_key();
        let s = Scratch::new(&self.scratch_dir, id, below, kept.as_deref()).map_err(|_| Errno::EIO)?;
        s.writing(true);
        lock(&self.scratches).insert(id, s.clone());
        between_steps();
        Ok(s)
    }

    // the handle's writes start: a scratch over what it reads, recorded as
    // the file's new bytes, the file held from committing until it closes
    fn start_writing(&self, h: &Handle, truncate: bool) -> Res<Arc<Scratch>> {
        let mut body = lock(&h.body);
        if let HBody::Scratch(s) = &*body {
            if h.wrote.load(Ordering::SeqCst) {
                return Ok(s.clone());
            }
        }
        let key = lock(&h.key).clone();
        let Key::Store(spot) = key.clone() else { return Err(Errno::EROFS) };
        // the file as it is now: changed since this handle opened (another
        // handle's write, a truncate the kernel sent apart), the writes go
        // over that, never over what the handle saw at its open
        let now = match self.entry(&key).map(|e| e.body) {
            Some(Body::Scratch(id)) => self.scratch(id).map(HBody::Scratch),
            _ => None,
        };
        let below = match (truncate, &now) {
            (true, _) => None,
            (false, Some(n)) => self.below(n).map_err(|e| read_errno(&e))?,
            (false, None) => self.below(&body).map_err(|e| read_errno(&e))?,
        };
        // the version it was opened at, carried in the handle: a save on it
        let base = match &*body {
            HBody::Stored { version, .. } if now.is_none() => Some(*version),
            _ => None,
        };
        let s = self.new_scratch(below)?;
        // the file's scratch before this one (written again, truncated or
        // not) stays until this one is flushed
        match (&now, &*body) {
            (Some(HBody::Scratch(old)), _) | (None, HBody::Scratch(old)) => s.replace(old),
            _ => {}
        }
        let snap = self.snap();
        {
            let mut stage = lock(&self.stage);
            let now = self.backend.now();
            let recorded = match base {
                Some(base) => stage.wrote_on(&snap.tree, spot.clone(), s.id, base, &h.program, now),
                None => stage.record(&snap.tree, Event::Wrote { at: Target::Store(spot.clone()), stage: s.id }, &h.program, now),
            };
            if let Err(r) = recorded {
                // not a change: the scratch is let go, for the clean-up
                s.writing(false);
                return Err(errno(r));
            }
            stage.hold(&spot);
        }
        h.wrote.store(true, Ordering::SeqCst);
        *body = HBody::Scratch(s.clone());
        *lock(&h.memo) = None;
        Ok(s)
    }

    fn handle(&self, fh: u64) -> Res<Arc<Handle>> {
        lock(&self.handles).get(&fh).cloned().ok_or(Errno::EBADF)
    }

    fn add_handle(&self, h: Handle) -> u64 {
        let fh = self.next.fetch_add(1, Ordering::SeqCst);
        lock(&self.handles).insert(fh, Arc::new(h));
        fh
    }

    /// A file opened: its handle, and whether the kernel keeps its cached
    /// pages (the version is the one it last opened). Reading waits for
    /// the unlock; a new file's bytes may be written while locked.
    pub fn open(&self, ino: u64, flags: i32, pid: u32) -> Res<(u64, bool)> {
        let k = self.key(ino)?;
        let e = self.entry(&k).ok_or(Errno::ENOENT)?;
        if e.kind == Kind::Folder {
            return Err(Errno::EISDIR);
        }
        let write = flags & O_ACCMODE != 0;
        let truncate = flags & O_TRUNC != 0 && write;
        if (write || truncate) && e.read_only {
            return Err(self.view_only(&k));
        }
        let body = match &e.body {
            Body::None => HBody::Empty,
            Body::Scratch(id) => lock(&self.scratches).get(id).cloned().map_or(HBody::Empty, HBody::Scratch),
            Body::Stored(spot) if truncate => HBody::Stored { spot: spot.clone(), version: e.version, src: None },
            Body::Stored(spot) => {
                let snap = self.wait_unlocked()?;
                let src = self.stored_source(&snap, spot, e.id.as_ref()).map_err(|_| Errno::EIO)?;
                HBody::Stored { spot: spot.clone(), version: e.version, src: Some(src) }
            }
        };
        if let (Some(id), HBody::Stored { src: Some(src), .. }) = (&e.id, &body) {
            self.backend.opened(id, self.kept.bytes_of(&src.file));
        }
        let h = Handle {
            key: Mutex::new(k),
            id: e.id.clone(),
            write,
            body: Mutex::new(body),
            memo: Mutex::new(None),
            last_end: AtomicU64::new(u64::MAX),
            wrote: AtomicBool::new(false),
            program: program(pid),
        };
        if truncate {
            self.start_writing(&h, true)?;
        }
        let keep = {
            let mut seen = lock(&self.seen);
            let same = seen.get(&ino) == Some(&e.version) && e.version.is_some();
            seen.insert(ino, e.version);
            same && !truncate
        };
        Ok((self.add_handle(h), keep))
    }

    /// [offset, offset+size) of an open file. May wait on the boxes, up to
    /// the deadline: called off the session's thread
    pub fn read(&self, fh: u64, offset: u64, size: u32) -> Res<Vec<u8>> {
        let h = self.handle(fh)?;
        let snap = self.wait_unlocked()?;
        let src = {
            let mut body = lock(&h.body);
            match &mut *body {
                HBody::Empty => return Ok(vec![]),
                HBody::Scratch(s) => {
                    let s = s.clone();
                    drop(body);
                    return s.read(offset, size as u64).map_err(|e| read_errno(&e));
                }
                HBody::Stored { spot, version, src } => {
                    if src.is_none() {
                        // locked since it opened: the plan again, if still that version
                        let now = stored(&snap.tree, spot).and_then(|n| n.version);
                        if now != *version {
                            return Err(Errno::EIO);
                        }
                        *src = Some(self.stored_source(&snap, spot, h.id.as_ref()).map_err(|e| read_errno(&e))?);
                    }
                    src.clone().ok_or(Errno::EIO)?
                }
            }
        };
        let offline = self.offline_fn();
        let env = Env { kept: &self.kept, offline: &*offline, deadline: Instant::now() + self.deadline };
        let got = read::range(&env, &src, offset, size as u64, &h.memo);
        match &got {
            Err(ReadErr::Offline) => self.backend.tell(Notice::Offline(lock(&h.key).spot().map_or_else(String::new, |s| s.path.clone()))),
            Ok(b) => {
                let end = offset + b.len() as u64;
                // in order: the next chunks fetched while the program reads on
                if h.last_end.swap(end, Ordering::SeqCst) == offset && end < src.len() {
                    read::ahead(self.kept.clone(), src.clone(), end, offline, self.deadline);
                }
                if let Some(id) = &h.id {
                    self.backend.fetched(id, self.kept.bytes_of(&src.file));
                }
            }
            Err(_) => {}
        }
        got.map_err(|e| read_errno(&e))
    }

    pub fn write(&self, fh: u64, offset: u64, data: &[u8]) -> Res<u32> {
        let h = self.handle(fh)?;
        if !h.write {
            return Err(Errno::EBADF);
        }
        let s = self.start_writing(&h, false)?;
        s.write(offset, data).map_err(|e| read_errno(&e))?;
        Ok(data.len() as u32)
    }

    fn create_at(&self, parent: u64, name: &OsStr) -> Res<(Spot, Entry)> {
        let name = name_str(name)?;
        let pk = self.key(parent)?;
        let snap = self.snap();
        let stage = lock(&self.stage);
        let pe = self.entry_in(&snap, &stage, &pk).ok_or(Errno::ENOENT)?;
        if pe.kind != Kind::Folder {
            return Err(Errno::ENOTDIR);
        }
        if self.child_in(&snap, &stage, &pk, name).is_some() {
            return Err(Errno::EEXIST);
        }
        let Key::Store(dir) = pk else { return Err(if pk == Key::Root { Errno::EPERM } else { Errno::EROFS }) };
        if pe.read_only {
            return Err(self.view_only(&Key::Store(dir.child(name))));
        }
        let Target::Store(spot) = Target::Store(dir).child(name).map_err(errno)? else { return Err(Errno::EINVAL) };
        Ok((spot, pe))
    }

    /// A new file: written to a scratch, recorded at once (it lists), held
    /// from committing until it closes
    pub fn create(&self, parent: u64, name: &OsStr, pid: u32) -> Res<(FileAttr, u64)> {
        let (spot, _) = self.create_at(parent, name)?;
        let key = Key::Store(spot.clone());
        let h = Handle {
            key: Mutex::new(key.clone()),
            id: Some(tree_id(&spot, false)),
            write: true,
            body: Mutex::new(HBody::Empty),
            memo: Mutex::new(None),
            last_end: AtomicU64::new(u64::MAX),
            wrote: AtomicBool::new(false),
            program: program(pid),
        };
        self.start_writing(&h, true)?;
        let fh = self.add_handle(h);
        let e = self.entry(&key).ok_or(Errno::EIO)?;
        let ino = self.ino(&key);
        Ok((self.attr(ino, &e), fh))
    }

    /// open(2) with O_CREAT: a new file, or without O_EXCL the one already
    /// there, opened as asked (O_TRUNC truncates it)
    pub fn create_open(&self, parent: u64, name: &OsStr, flags: i32, pid: u32) -> Res<(FileAttr, u64)> {
        match self.create(parent, name, pid) {
            Err(e) if e == Errno::EEXIST && flags & O_EXCL == 0 => {
                let a = self.lookup(parent, name)?;
                let (fh, _) = self.open(a.ino.0, flags, pid)?;
                Ok((self.getattr(a.ino.0)?, fh))
            }
            r => r,
        }
    }

    pub fn mkdir(&self, parent: u64, name: &OsStr, pid: u32) -> Res<FileAttr> {
        let (spot, _) = self.create_at(parent, name)?;
        let snap = self.snap();
        lock(&self.stage).record(&snap.tree, Event::Made { at: Target::Store(spot.clone()) }, &program(pid), self.backend.now()).map_err(errno)?;
        self.logged(super::folderlog::Change::Made(spot.clone()))?;
        self.backend.kick();
        let key = Key::Store(spot);
        let e = self.entry(&key).ok_or(Errno::EIO)?;
        Ok(self.attr(self.ino(&key), &e))
    }

    fn named(&self, parent: u64, name: &OsStr) -> Res<Entry> {
        let name = name_str(name).map_err(|_| Errno::ENOENT)?;
        let pk = self.key(parent)?;
        let snap = self.snap();
        let stage = lock(&self.stage);
        let k = self.child_in(&snap, &stage, &pk, name).ok_or(Errno::ENOENT)?;
        self.entry_in(&snap, &stage, &k).ok_or(Errno::ENOENT)
    }

    fn remove(&self, parent: u64, name: &OsStr, folder: bool, pid: u32) -> Res<()> {
        let e = self.named(parent, name)?;
        match (e.kind, folder) {
            (Kind::Folder, false) => return Err(Errno::EISDIR),
            (Kind::File, true) => return Err(Errno::ENOTDIR),
            _ => {}
        }
        if e.fixed {
            return Err(Errno::EPERM);
        }
        if e.read_only {
            return Err(self.view_only(&e.key));
        }
        let Key::Store(spot) = e.key.clone() else { return Err(Errno::EROFS) };
        let snap = self.snap();
        {
            let mut stage = lock(&self.stage);
            if folder && !self.children_in(&snap, &stage, &e.key).is_empty() {
                return Err(Errno::ENOTEMPTY);
            }
            stage.record(&snap.tree, Event::Deleted { at: Target::Store(spot.clone()) }, &program(pid), self.backend.now()).map_err(errno)?;
        }
        self.logged(super::folderlog::Change::Deleted(spot))?;
        self.backend.kick();
        Ok(())
    }

    pub fn unlink(&self, parent: u64, name: &OsStr, pid: u32) -> Res<()> {
        let was = self.scratch_of(parent, name);
        self.remove(parent, name, false, pid)?;
        self.gone(was);
        Ok(())
    }

    // the written file at a name, if any
    fn scratch_of(&self, parent: u64, name: &OsStr) -> Option<Arc<Scratch>> {
        match self.named(parent, name).ok()?.body {
            Body::Scratch(id) => self.scratch(id),
            _ => None,
        }
    }

    // a written file deleted or replaced: its scratches and its staged save
    // gone from the disk now (a kill never brings them back; a program's
    // fsync of the folder makes it so after a power cut too)
    fn gone(&self, s: Option<Arc<Scratch>>) {
        let Some(s) = s else { return };
        s.discard_all();
        if let (Some((item, _)), Some(storage)) = (s.durable(), self.dir.parent()) {
            let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(item));
            s.set_durable(None);
        }
    }

    /// A program's fsync of a folder: what was deleted or made in the
    /// drive's own folders (scratches, staged saves) on the disk
    pub fn fsyncdir(&self) -> Res<()> {
        self.folders.flush().map_err(|e| read_errno(&ReadErr::io(e)))?;
        let mut dirs = vec![self.scratch_dir.clone()];
        if let Some(storage) = self.dir.parent() {
            dirs.push(storage.join(commonty_storage::staging::STAGING));
        }
        for d in dirs {
            match std::fs::File::open(&d).and_then(|f| f.sync_all()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(read_errno(&ReadErr::io(e))),
            }
        }
        Ok(())
    }

    pub fn rmdir(&self, parent: u64, name: &OsStr, pid: u32) -> Res<()> {
        self.remove(parent, name, true, pid)
    }

    /// Renamed or moved: one change, history following; onto an existing
    /// file, a new version of it (an editor's save). `noreplace` and
    /// `exchange` are rename(2)'s flags
    #[allow(clippy::too_many_arguments)]
    pub fn rename(&self, parent: u64, name: &OsStr, newparent: u64, newname: &OsStr, noreplace: bool, exchange: bool, pid: u32) -> Res<()> {
        let over = self.named(newparent, newname).is_ok();
        let replaced = if over { self.scratch_of(newparent, newname) } else { None };
        // the roots the written files under the old place were in
        if let Ok(from) = self.named(parent, name) {
            if let Key::Store(a) = &from.key {
                let under = |s: &Spot| s.root == a.root && (s.path == a.path || s.path.starts_with(&format!("{}/", a.path)));
                let mut m = lock(&self.moved_from);
                for (s, id, _) in lock(&self.stage).staged_files() {
                    if under(&s) {
                        m.insert(id, s.root.clone());
                    }
                }
            }
        }
        self.rename_in(parent, name, newparent, newname, noreplace, exchange, pid)?;
        if let Ok(e) = self.named(newparent, newname) {
            if let Key::Store(to) = &e.key {
                self.moved(to)?;
            }
        }
        lock(&self.moved_from).clear();
        // over another file, as an editor saves: flushed before it returns,
        // under its new name
        if over {
            if let Ok(e) = self.named(newparent, newname) {
                if let (Key::Store(spot), Body::Scratch(id)) = (&e.key, &e.body) {
                    if let Some(s) = self.scratch(*id) {
                        s.sync(&self.about_of(&s, spot)).map_err(|e| read_errno(&e))?;
                    }
                }
            }
        }
        // only now the file it replaced: a kill or a power cut before this
        // leaves the old one there, never neither
        self.gone(replaced);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn rename_in(&self, parent: u64, name: &OsStr, newparent: u64, newname: &OsStr, noreplace: bool, exchange: bool, pid: u32) -> Res<()> {
        let mut logged: Vec<super::folderlog::Change> = Vec::new();
        let r = self.rename_staged(parent, name, newparent, newname, noreplace, exchange, pid, &mut logged);
        for c in logged {
            self.logged(c)?;
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn rename_staged(&self, parent: u64, name: &OsStr, newparent: u64, newname: &OsStr, noreplace: bool, exchange: bool, pid: u32, logged: &mut Vec<super::folderlog::Change>) -> Res<()> {
        if exchange {
            return Err(Errno::EINVAL);
        }
        let from = self.named(parent, name)?;
        if from.fixed {
            return Err(Errno::EPERM);
        }
        let Key::Store(a) = from.key.clone() else { return Err(Errno::EROFS) };
        // nothing moves within a space the person may only view; out of it
        // the move is a copy, and the space keeps its file
        if from.read_only && self.entry(&self.key(newparent)?).is_none_or(|e| e.read_only) {
            return Err(self.view_only(&from.key));
        }
        let over = self.named(newparent, newname).ok();
        let b = match &over {
            Some(o) => {
                if noreplace {
                    return Err(Errno::EEXIST);
                }
                if o.key == from.key {
                    return Ok(());
                }
                match (from.kind, o.kind) {
                    (Kind::File, Kind::Folder) => return Err(Errno::EISDIR),
                    (Kind::Folder, Kind::File) => return Err(Errno::ENOTDIR),
                    _ => {}
                }
                if o.fixed {
                    return Err(Errno::EPERM);
                }
                if o.read_only {
                    return Err(self.view_only(&o.key));
                }
                if o.kind == Kind::Folder && !self.children_in(&self.snap(), &lock(&self.stage), &o.key).is_empty() {
                    return Err(Errno::ENOTEMPTY);
                }
                let Key::Store(b) = o.key.clone() else { return Err(Errno::EROFS) };
                b
            }
            None => self.create_at(newparent, newname)?.0,
        };
        if from.kind == Kind::Folder && (b == a || b.inside(&a)) {
            return Err(Errno::EINVAL);
        }
        let snap = self.snap();
        {
            let mut stage = lock(&self.stage);
            // an empty folder replaced goes first
            if over.as_ref().is_some_and(|o| o.kind == Kind::Folder) {
                stage.record(&snap.tree, Event::Deleted { at: Target::Store(b.clone()) }, &program(pid), self.backend.now()).map_err(errno)?;
                logged.push(super::folderlog::Change::Deleted(b.clone()));
            }
            stage.record(&snap.tree, Event::Renamed { from: Target::Store(a.clone()), to: Target::Store(b.clone()) }, &program(pid), self.backend.now()).map_err(errno)?;
            logged.push(super::folderlog::Change::Renamed(a.clone(), b.clone()));
        }
        lock(&self.inodes).moved(&a, &b);
        for h in lock(&self.handles).values() {
            let mut k = lock(&h.key);
            if let Key::Store(s) = &*k {
                if *s == a || s.inside(&a) {
                    *k = Key::Store(if *s == a { b.clone() } else { s.moved(&a, &b) });
                }
            }
        }
        self.backend.kick();
        Ok(())
    }

    /// A size set (truncate), with the handle it came by or none
    pub fn set_size(&self, ino: u64, size: u64, fh: Option<u64>, pid: u32) -> Res<FileAttr> {
        let k = self.key(ino)?;
        let e = self.entry(&k).ok_or(Errno::ENOENT)?;
        if e.kind == Kind::Folder {
            return Err(Errno::EISDIR);
        }
        if e.read_only {
            return Err(self.view_only(&k));
        }
        let (fh, own) = match fh.filter(|f| self.handle(*f).is_ok_and(|h| h.write)) {
            Some(f) => (f, false),
            None => (self.open(ino, 1 | if size == 0 { O_TRUNC } else { 0 }, pid)?.0, true),
        };
        let h = self.handle(fh)?;
        let r = self.start_writing(&h, size == 0).and_then(|s| s.truncate(size).map_err(|e| read_errno(&e)));
        if own {
            self.release(fh)?;
        }
        r?;
        self.getattr(ino)
    }

    /// Bytes on the disk; the commit is the worker's
    pub fn fsync(&self, fh: u64) -> Res<()> {
        let h = self.handle(fh)?;
        self.flushed(&h)
    }

    // a handle's file on the disk before the program is told so: its bytes
    // and the record that gives it back after a kill (Durable writes)
    fn flushed(&self, h: &Handle) -> Res<()> {
        let HBody::Scratch(s) = &*lock(&h.body) else { return Ok(()) };
        let Key::Store(spot) = lock(&h.key).clone() else { return s.sync(&[]).map_err(|e| read_errno(&e)) };
        // what it reads where it was not written must outlive it too: a
        // scratch below it (this device's) or a space's file is copied in;
        // one's own stored version is read again after a kill
        if s.over_local() || (spot.root != Root::Own && s.waits_on_boxes()) {
            s.settle().map_err(|e| read_errno(&e))?;
        }
        s.sync(&self.about_of(s, &spot)).map_err(|e| read_errno(&e))
    }

    fn about_of(&self, s: &Scratch, spot: &Spot) -> Vec<u8> {
        let base = lock(&self.stage).staged_files().into_iter().find(|(_, id, _)| *id == s.id).and_then(|(_, _, b)| b);
        about(spot, base, s.durable().map(|(item, _)| item).as_deref())
    }

    /// A scratch's record written again once it is staged, so a restart
    /// takes the staged save and not this one as well
    pub fn mark_staged(&self, s: &Scratch, spot: &Spot, base: Option<VersionId>) {
        if let Err(e) = s.sync(&about(spot, base, s.durable().map(|(item, _)| item).as_deref())) {
            eprintln!("drive: a scratch's record not written: {e:?}");
        }
    }

    /// The scratches kept from before a kill, read back once the device is
    /// unlocked (`open` unseals their keys): in the folder again once their
    /// place is known (`record_restored`); each with how much of its stored
    /// version still shows, for the caller to put back. Those staged since
    /// (the staged save is taken instead) and those that never flushed go
    pub fn reopen_kept(&self, open: OpenKey) -> Vec<Back> {
        let mut out = Vec::new();
        let rd = match std::fs::read_dir(&self.scratch_dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return out,
            Err(e) => {
                eprintln!("drive: the scratches from before not read: {e}");
                return out;
            }
        };
        // those this run holds already (made here, or read back at an
        // earlier unlock) are not read again
        let mine: std::collections::HashSet<PathBuf> = lock(&self.scratches).values().map(|s| s.file().to_path_buf()).collect();
        // newest first: a file written again since has a newer scratch,
        // whole on its own (what was under it is copied in before its
        // record), and the older ones of the same file give way to it
        let mut paths: Vec<(u64, PathBuf)> = rd.flatten().filter_map(|e| Some((super::scratch::number(&e.path())?, e.path()))).collect();
        paths.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        // every one read back, by file; then each file's newest, which no
        // other of it replaces (two of one file that do not are said)
        let mut by_file: HashMap<Spot, Vec<(u64, Option<u64>, Option<VersionId>, Arc<Scratch>)>> = HashMap::new();
        for (_, path) in paths {
            if mine.contains(&path) || !super::scratch::is_kept(&path) {
                continue;
            }
            let id = StageId(self.next.fetch_add(1, Ordering::SeqCst));
            let r = match Scratch::reopen(&path, id, open) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("drive: a kept scratch not read back: {e:?}");
                    continue;
                }
            };
            let Some((at, base, item)) = about_parse(&r.about) else { continue };
            // staged since: taken from its staged save now, or gone up
            // already (its staged save is deleted only after it): never
            // brought back to be saved over what came after
            if item.is_some() || self.restored_or_staged_spot(&at) {
                r.scratch.discard();
                continue;
            }
            by_file.entry(at).or_default().push((r.own, r.replaces, base, r.scratch));
        }
        for (at, mut all) in by_file {
            let replaced: std::collections::HashSet<u64> = all.iter().filter_map(|a| a.1).collect();
            all.sort_by_key(|a| std::cmp::Reverse(a.0));
            let newest: Vec<usize> = (0..all.len()).filter(|i| !replaced.contains(&all[*i].0)).collect();
            if newest.len() > 1 {
                eprintln!("drive: {} scratches of {} replace none of the others; the one made last is taken", newest.len(), at.path);
            }
            let Some(&win) = newest.first() else {
                eprintln!("drive: the scratches of {} replace each other; none taken", at.path);
                continue;
            };
            for (i, a) in all.into_iter().enumerate() {
                if i == win {
                    out.push((at.clone(), a.2, a.3));
                } else {
                    a.3.discard();
                }
            }
        }
        out
    }

    // the key scratches are kept under, sealed to the inbox key of the
    // storage folder the drive's folder is in, once until the app quits;
    // None (kept in memory only) where there is none
    fn kept_key(&self) -> Option<Arc<KeptKey>> {
        let dir = self.dir.parent()?;
        // the account's inbox key now: a key sealed to an older one (the
        // keys moved on, a device removed) is never used again
        let now = match commonty_storage::inbox::locked_key(dir) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("drive: scratches kept in memory only: {e}");
                return None;
            }
        };
        let mut k = lock(&self.kept_key);
        if k.as_ref().is_none_or(|k| k.sealed_to != now) {
            *k = None;
            let key = zeroize::Zeroizing::new(commonty_storage::crypto::random_bytes::<32>().ok()?);
            match commonty_storage::staging::seal_small(dir, key.as_slice()) {
                Ok(sealed) => *k = Some(Arc::new(KeptKey { key, sealed, sealed_to: now })),
                Err(e) => eprintln!("drive: scratches kept in memory only: {e}"),
            }
        }
        k.clone()
    }

    // after a move: each written file under the new place recorded there
    // before the move returns, so a kill never puts it back where it was;
    // flushed at once when it changes root (out of a shared space, into
    // one), and a staged save under the old place given up once it is
    fn moved(&self, to: &Spot) -> Res<()> {
        let under = |s: &Spot| s.root == to.root && (s.path == to.path || to.path.is_empty() || s.path.starts_with(&format!("{}/", to.path)));
        let files: Vec<(Spot, StageId)> = lock(&self.stage).staged_files().into_iter().filter(|(s, _, _)| under(s)).map(|(s, id, _)| (s, id)).collect();
        for (spot, id) in files {
            let Some(s) = self.scratch(id) else { continue };
            let stale = s.durable().filter(|(_, path)| *path != super::linux::staged_path(&spot));
            if let Some((item, _)) = &stale {
                // its record names no staged save from now on; the old one
                // goes only once that is on the disk
                s.set_durable(None);
                s.sync(&self.about_of(&s, &spot)).map_err(|e| read_errno(&e))?;
                if let Some(storage) = self.dir.parent() {
                    let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(item));
                }
                continue;
            }
            let was = lock(&self.moved_from).remove(&id);
            if was.is_some_and(|r| r != spot.root) {
                s.sync(&self.about_of(&s, &spot)).map_err(|e| read_errno(&e))?;
            } else if s.keep(&self.about_of(&s, &spot)).map_err(|e| read_errno(&e))? {
                self.flusher.add(s.clone());
            }
        }
        Ok(())
    }

    // a change to names kept on the disk before the call returns (a kill
    // after it loses nothing), flushed with the next batch
    fn logged(&self, c: super::folderlog::Change) -> Res<()> {
        let Some(k) = self.kept_key() else { return Ok(()) };
        self.folders.append(&k, &c).map_err(|e| read_errno(&ReadErr::io(e)))?;
        self.flusher.touch();
        Ok(())
    }

    /// The names changed before a kill, read at the unlock; made again
    /// before the files read back are put in their places
    pub fn read_back_folders(&self, open: OpenKey) {
        if !self.folders_waiting.load(Ordering::SeqCst) {
            return;
        }
        let back = self.folders.read_back(open);
        lock(&self.replay).extend(back);
        self.folders_waiting.store(false, Ordering::SeqCst);
    }

    /// Nothing waits to be sent and what was kept from before is read back
    /// and made again: the folder log goes
    pub fn folders_settled(&self) {
        if !self.folders_waiting.load(Ordering::SeqCst) && lock(&self.replay).is_empty() && lock(&self.stage).is_empty() && lock(&self.restored).is_empty() {
            self.folders.clear();
        }
    }

    fn restored_or_staged_spot(&self, at: &Spot) -> bool {
        lock(&self.restored).iter().any(|r| r.at == *at) || lock(&self.unwhole).iter().any(|(a, _, _)| a == at)
    }

    /// A scratch read back after a kill, whole: in the folder again once its
    /// place is known (`record_restored`)
    pub fn put_back(&self, at: Spot, base: Option<VersionId>, s: Arc<Scratch>) {
        s.writing(true);
        lock(&self.scratches).insert(s.id, s.clone());
        lock(&self.restored).push(Restored { at, base, scratch: s.clone(), told: false });
        s.writing(false);
    }

    /// One read back whose stored version could not be read (the boxes
    /// away): kept on the disk and listed as waiting, never published with
    /// holes; tried again at the next sync and unlock (`take_unwhole`)
    pub fn wait_whole(&self, at: Spot, base: Option<VersionId>, s: Arc<Scratch>) {
        self.backend.tell(Notice::Waiting(at.clone(), true));
        lock(&self.unwhole).push((at, base, s));
    }

    pub fn take_unwhole(&self) -> Vec<Back> {
        std::mem::take(&mut *lock(&self.unwhole))
    }

    /// The program's close (the kernel's flush, answered before close
    /// returns; the release comes later, on its own)
    pub fn flush(&self, fh: u64) -> Res<()> {
        let h = self.handle(fh)?;
        if !h.wrote.load(Ordering::SeqCst) {
            return Ok(());
        }
        let HBody::Scratch(s) = &*lock(&h.body) else { return Ok(()) };
        let Key::Store(spot) = lock(&h.key).clone() else { return Ok(()) };
        if s.over_local() || (spot.root != Root::Own && s.waits_on_boxes()) {
            s.settle().map_err(|e| read_errno(&e))?;
        }
        // written to the system before close returns: a kill from now on
        // loses nothing; flushed with the others a moment later
        if s.keep(&self.about_of(s, &spot)).map_err(|e| read_errno(&e))? {
            self.flusher.add(s.clone());
        }
        Ok(())
    }

    /// Closed: a file written commits once the folder is quiet
    pub fn release(&self, fh: u64) -> Res<()> {
        let Some(h) = lock(&self.handles).remove(&fh) else { return Ok(()) };
        if h.wrote.load(Ordering::SeqCst) {
            if let HBody::Scratch(s) = &*lock(&h.body) {
                s.writing(false);
            }
            if let Key::Store(spot) = &*lock(&h.key) {
                lock(&self.stage).unhold(spot, self.backend.now());
            }
            self.backend.kick();
        }
        if let Some(id) = &h.id {
            if matches!(&*lock(&h.body), HBody::Stored { .. }) {
                self.backend.closed(id);
            }
        }
        Ok(())
    }

    /// Links, device files and pipes are not synced
    pub fn refuse_link(&self) -> Errno {
        Errno::EPERM
    }

    /// Whether the person may do `mask` (R 4, W 2, X 1) here
    pub fn access(&self, ino: u64, mask: i32) -> Res<()> {
        let e = self.entry(&self.key(ino)?).ok_or(Errno::ENOENT)?;
        if mask & 2 != 0 && e.read_only {
            return Err(Errno::EROFS);
        }
        Ok(())
    }

    fn xattrs(&self, e: &Entry) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        if let (Key::Store(_), Some(id)) = (&e.key, &e.id) {
            out.push((KEEP.to_string(), if self.backend.pinned(id) { b"1".to_vec() } else { b"0".to_vec() }));
        }
        if let Some(n) = e.id.as_ref().and_then(|id| self.snap().tree.get(id).cloned()) {
            if let Some(p) = &n.photo {
                let taken = chrono_like(p.taken, p.offset_minutes);
                out.push(("user.commonty.taken".into(), taken.into_bytes()));
                if let Some((lat, lon)) = p.place {
                    out.push(("user.commonty.place".into(), format!("{lat},{lon}").into_bytes()));
                }
                if let Some(c) = &p.camera {
                    out.push(("user.commonty.camera".into(), c.clone().into_bytes()));
                }
                out.push(("user.commonty.width".into(), p.width.to_string().into_bytes()));
                out.push(("user.commonty.height".into(), p.height.to_string().into_bytes()));
                out.push(("user.commonty.kind".into(), p.kind.clone().into_bytes()));
                if let Some(c) = &p.caption {
                    out.push(("user.xdg.comment".into(), c.clone().into_bytes()));
                }
            }
        }
        out
    }

    pub fn getxattr(&self, ino: u64, name: &OsStr) -> Res<Vec<u8>> {
        let e = self.entry(&self.key(ino)?).ok_or(Errno::ENOENT)?;
        let name = name.to_str().ok_or(Errno::NO_XATTR)?;
        self.xattrs(&e).into_iter().find(|(n, _)| n == name).map(|(_, v)| v).ok_or(Errno::NO_XATTR)
    }

    /// The names, each ended by a NUL
    pub fn listxattr(&self, ino: u64) -> Res<Vec<u8>> {
        let e = self.entry(&self.key(ino)?).ok_or(Errno::ENOENT)?;
        Ok(self.xattrs(&e).into_iter().flat_map(|(n, _)| n.into_bytes().into_iter().chain([0])).collect())
    }

    /// Only "Keep on this device" may be set (`user.commonty.keep`, 1 or 0)
    pub fn setxattr(&self, ino: u64, name: &OsStr, value: &[u8]) -> Res<()> {
        if name != KEEP {
            return Err(Errno::EPERM);
        }
        let on = match value.trim_ascii() {
            b"1" | b"yes" | b"true" | b"on" => true,
            b"0" | b"no" | b"false" | b"off" | b"" => false,
            _ => return Err(Errno::EINVAL),
        };
        let e = self.entry(&self.key(ino)?).ok_or(Errno::ENOENT)?;
        let id = e.id.filter(|id| self.snap().tree.get(id).is_some()).ok_or(Errno::EINVAL)?;
        self.backend.pin(&self.snap().tree, &id, on)?;
        self.backend.kick();
        Ok(())
    }

    pub fn removexattr(&self, ino: u64, name: &OsStr) -> Res<()> {
        if name != KEEP {
            return Err(Errno::EPERM);
        }
        self.setxattr(ino, name, b"0")
    }

    /// A file a program has open, or with a change not committed yet
    pub fn busy(&self, id: &Id) -> bool {
        if lock(&self.handles).values().any(|h| h.id.as_ref() == Some(id)) {
            return true;
        }
        let tree = self.snap().tree.clone();
        let Some(Key::Store(at)) = tree.get(id).map(key_of) else { return false };
        matches!(lock(&self.stage).staged(&at), Some(Staged::File { .. }))
    }

    /// A save staged before a restart (staging item `item`), its bytes read
    /// back into a scratch: in the folder again once its root is in the
    /// tree, committed by the worker as it was before (`record_restored`)
    pub fn restore(&self, at: Spot, base: Option<VersionId>, from: &mut dyn std::io::Read, item: String) -> Res<()> {
        if self.restored_or_staged(&item) {
            return Ok(());
        }
        // counted as being written until it is in `restored`; on an error it
        // is let go with no staging item named, so its staging stays
        let s = self.new_scratch(None)?;
        let mut buf = vec![0u8; 1 << 20];
        let mut at_byte = 0u64;
        let read = loop {
            let n = match from.read(&mut buf) {
                Ok(n) => n,
                Err(_) => break Err(Errno::EIO),
            };
            if n == 0 {
                break Ok(());
            }
            if let Err(e) = s.write(at_byte, &buf[..n]) {
                break Err(read_errno(&e));
            }
            at_byte += n as u64;
        };
        if let Err(e) = read {
            s.writing(false);
            return Err(e);
        }
        s.set_durable(Some((item, super::linux::staged_path(&at))));
        lock(&self.restored).push(Restored { at, base, scratch: s.clone(), told: false });
        s.writing(false);
        Ok(())
    }

    // a staging item already back in the folder, or waiting to be
    fn restored_or_staged(&self, item: &str) -> bool {
        let named = |s: &Scratch| s.durable().is_some_and(|(n, _)| n == item);
        lock(&self.restored).iter().any(|r| named(&r.scratch)) || lock(&self.scratches).values().any(|s| named(s))
    }

    /// The saves read back since the restart recorded where their root is in
    /// the tree now (a space's after its listing is read); the rest wait
    pub fn record_restored(&self, now: u64) {
        let snap = self.snap();
        let mut waiting = lock(&self.restored);
        let before = waiting.len();
        let mut stage = lock(&self.stage);
        // the names changed before a kill first, in the order made, once
        // the places they are in are known
        let replay = std::mem::take(&mut *lock(&self.replay));
        if !replay.is_empty() {
            for c in &replay {
                let e = match c {
                    super::folderlog::Change::Made(s) => Event::Made { at: Target::Store(s.clone()) },
                    super::folderlog::Change::Deleted(s) => Event::Deleted { at: Target::Store(s.clone()) },
                    super::folderlog::Change::Renamed(a, b) => Event::Renamed { from: Target::Store(a.clone()), to: Target::Store(b.clone()) },
                };
                let _ = stage.record(&snap.tree, e, "restored", now);
            }
            // kept in the log until sent: the log is written again as it is
            if let Some(k) = self.kept_key() {
                self.folders.clear();
                for c in &replay {
                    if let Err(e) = self.folders.append(&k, c) {
                        eprintln!("drive: the folder log not written again: {e}");
                    }
                }
                let _ = self.folders.flush();
            }
        }
        let mut refused = Vec::new();
        waiting.retain_mut(|Restored { at, base, scratch: s, told }| {
            let tree_has = match &at.root {
                Root::Own => true,
                Root::Space(r) => snap.tree.get(&Id::space(r, b"", true)).is_some(),
            };
            if !tree_has {
                return true;
            }
            // folders made on this device and not sent are not kept across a
            // kill; a file read back inside them makes them again
            let parts: Vec<&str> = at.path.split('/').collect();
            for n in 1..parts.len() {
                let folder = Spot { root: at.root.clone(), path: parts[..n].join("/") };
                let _ = stage.record(&snap.tree, Event::Made { at: Target::Store(folder) }, "restored", now);
            }
            match stage.wrote_on(&snap.tree, at.clone(), s.id, *base, "restored", now) {
                Ok(_) => false,
                // the space is view only now: the bytes stay here, and the
                // person is told, once
                Err(_) => {
                    if !*told {
                        *told = true;
                        refused.push(at.clone());
                    }
                    true
                }
            }
        });
        let recorded = waiting.len() < before;
        drop(stage);
        drop(waiting);
        for at in refused {
            self.backend.tell(Notice::ViewOnly(at, true));
        }
        if recorded {
            self.backend.kick();
        }
    }

    /// "Free up space": each file's kept chunks leave the disk now, but a
    /// file open or with a change not committed keeps them until that ends
    /// (`freed_later`). The files freed now
    pub fn free_up(&self, ids: &[Id]) -> Vec<Id> {
        let mut now = Vec::new();
        for id in ids {
            if self.busy(id) {
                lock(&self.freeing).insert(id.clone());
            } else {
                lock(&self.freeing).remove(id);
                self.kept.drop_file(id);
                now.push(id.clone());
            }
        }
        now
    }

    /// The files freed up while busy whose kept chunks go now: no longer
    /// open or changing, and not kept again since (`pinned`)
    pub fn freed_later(&self, pinned: &dyn Fn(&Id) -> bool) -> Vec<Id> {
        let waiting: Vec<Id> = lock(&self.freeing).iter().cloned().collect();
        let mut out = Vec::new();
        for id in waiting {
            if pinned(&id) {
                lock(&self.freeing).remove(&id);
            } else if !self.busy(&id) {
                lock(&self.freeing).remove(&id);
                self.kept.drop_file(&id);
                out.push(id);
            }
        }
        out
    }

    /// Every staged file's bytes still waited on or written now; the rest go
    /// The scratches no change needs any more, out of the map and back: the
    /// ones in use taken and the rest removed under one hold of the locks
    /// (what was read back, the stage, the scratches), so nothing registered
    /// meanwhile is taken; one being written is counted from its first byte
    pub fn take_unused(&self) -> Vec<Arc<Scratch>> {
        let restored = lock(&self.restored);
        let stage = lock(&self.stage);
        let mut used = stage.stage_ids();
        used.extend(restored.iter().map(|r| r.scratch.id));
        let mut scratches = lock(&self.scratches);
        let going: Vec<StageId> = scratches.iter().filter(|(id, s)| !used.contains(id) && s.writers() == 0).map(|(id, _)| *id).collect();
        going.iter().filter_map(|id| scratches.remove(id)).collect()
    }

    /// The scratches a change still needs: staged ones, and those read back
    /// after a restart and not in the stage yet (`restore`). Locks as
    /// `record_restored` does: what was read back, then the stage
    #[cfg(test)]
    pub fn ids_in_use(&self) -> std::collections::HashSet<StageId> {
        let restored = lock(&self.restored);
        let mut used = lock(&self.stage).stage_ids();
        used.extend(restored.iter().map(|r| r.scratch.id));
        used
    }

    /// This device was removed from the account: everything kept of the
    /// files goes, and the folder lists nothing
    pub fn revoked(&self) {
        // the person told first of each change not sent, then nothing of
        // them is kept: the scratches kept across a kill go with the rest
        let mut unsent: Vec<Spot> = lock(&self.stage).staged_files().into_iter().map(|f| f.0).collect();
        unsent.extend(lock(&self.restored).iter().map(|r| r.at.clone()));
        unsent.extend(lock(&self.unwhole).iter().map(|u| u.0.clone()));
        for at in unsent {
            self.backend.tell(Notice::Refused(at, "not sent: this device was taken off the account".into()));
        }
        lock(&self.unwhole).clear();
        *lock(&self.kept_key) = None;
        match std::fs::read_dir(&self.scratch_dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let _ = std::fs::remove_file(e.path());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => eprintln!("drive: the scratches not cleared: {e}"),
        }
        self.kept.clear();
        lock(&self.restored).clear();
        *lock(&self.stage) = Stage::new();
        lock(&self.scratches).clear();
        self.swap(Snap::default());
        self.known.store(false, Ordering::SeqCst);
    }

    /// The scratch behind a staged file's bytes
    pub fn scratch(&self, id: StageId) -> Option<Arc<Scratch>> {
        lock(&self.scratches).get(&id).cloned()
    }

    /// The parent's inode and the name, for each key the kernel was told of
    pub fn known_entry(&self, tree: &Tree, n: &Node) -> Option<(u64, String)> {
        let parent = tree.get(n.parent.as_ref()?)?;
        Some((self.known(&key_of(parent))?, n.name.clone()))
    }

    /// The inode of a tree node, if the kernel knows it
    pub fn known_node(&self, n: &Node) -> Option<u64> {
        self.known(&key_of(n))
    }

    /// Questions answered: "Delete them" or "Put them back"
    pub fn answer(&self, program: &str, delete: bool, upto: u64) -> Vec<Spot> {
        let snap = self.snap();
        // only the deletions the question covered: any after stay held and are asked about anew
        let back = lock(&self.stage).answer_upto(&snap.tree, program, delete, upto, self.backend.now());
        self.backend.kick();
        back
    }
}

// "2026-12-20T10:15:00+01:00" from seconds and the offset taken at
pub(crate) fn chrono_like(taken: i64, offset_minutes: i16) -> String {
    let local = taken + offset_minutes as i64 * 60;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    // civil from days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let off = offset_minutes.unsigned_abs();
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60, off / 60, off % 60)
}
