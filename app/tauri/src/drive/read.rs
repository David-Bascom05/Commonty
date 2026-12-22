//! Reading a file of the drive (files-drive.md, Hydration): by the file's
//! plan, chunk by chunk, with no client held. Each chunk is fetched whole,
//! from this device's sealed copy or the boxes (nearest first, storage's
//! own order), and held to the name the signed manifest gives it before a
//! byte of it is handed out. What is fetched is kept sealed in the storage
//! folder, each chunk under its name, so the only plaintext is in the
//! kernel's page cache and the reading program. Each call has a deadline:
//! past it the read fails, never hangs.
use commonty_drive::tree::Id;
use commonty_storage::client::FilePlan;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReadErr {
    /// nothing is read while locked
    Locked,
    /// no box answers and the chunk is not on this device
    Offline,
    /// past the call's deadline
    Late,
    /// no box sent the right bytes, or the disk failed
    Failed(String),
}

impl ReadErr {
    pub fn io(e: std::io::Error) -> ReadErr {
        ReadErr::Failed(e.to_string())
    }
}

impl std::fmt::Display for ReadErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadErr::Locked => f.write_str("locked"),
            ReadErr::Offline => f.write_str("the boxes cannot be reached"),
            ReadErr::Late => f.write_str("the boxes did not answer in time"),
            ReadErr::Failed(e) => f.write_str(e),
        }
    }
}

type Name = [u8; 32];

#[derive(Default)]
struct Index {
    // each kept file's chunks, and who keeps each chunk (two files may share one)
    files: HashMap<Id, HashSet<Name>>,
    users: HashMap<Name, HashSet<Id>>,
    lens: HashMap<Name, u64>,
}

/// The drive's sealed chunks in the storage folder, by name
pub(crate) struct Kept {
    dir: PathBuf,
    index: Mutex<Index>,
    flights: Arc<Mutex<HashMap<Name, Arc<Flight>>>>,
    // read-ahead threads still writing chunks
    ahead: Arc<(Mutex<usize>, Condvar)>,
}

#[derive(Default)]
struct Flight {
    done: Mutex<Option<Result<Vec<u8>, ReadErr>>>,
    cv: Condvar,
}

impl Kept {
    pub fn new(dir: &Path) -> Kept {
        Kept { dir: dir.to_path_buf(), index: Mutex::new(Index::default()), flights: Arc::new(Mutex::new(HashMap::new())), ahead: Arc::default() }
    }

    fn index(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn path(&self, n: &Name) -> PathBuf {
        self.dir.join(hex::encode(n))
    }

    fn get(&self, n: &Name) -> Option<Vec<u8>> {
        std::fs::read(self.path(n)).ok()
    }

    // `fresh`: the copy here failed its check for this file and these bytes
    // passed it: written over it, never deleted first (other files may name it)
    fn put(&self, file: &Id, n: &Name, len: u64, sealed: &[u8], fresh: bool) {
        if fresh || !self.path(n).exists() {
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            if b.create(&self.dir).is_err() || commonty_storage::boxes::atomic_write(&self.dir, &hex::encode(n), sealed, None).is_err() {
                return;
            }
        }
        self.note(file, n, len);
    }

    fn note(&self, file: &Id, n: &Name, len: u64) {
        let mut ix = self.index();
        ix.files.entry(file.clone()).or_default().insert(*n);
        ix.users.entry(*n).or_default().insert(file.clone());
        ix.lens.insert(*n, len);
    }

    /// What a file keeps here, in plain bytes
    pub fn bytes_of(&self, file: &Id) -> u64 {
        let ix = self.index();
        ix.files.get(file).map_or(0, |c| c.iter().filter_map(|n| ix.lens.get(n)).sum())
    }

    /// Every chunk of a version is kept here, or in storage's own cache
    #[cfg_attr(windows, allow(dead_code))]
    pub fn whole(&self, src: &Source) -> bool {
        src.names.iter().enumerate().all(|(i, (n, _))| self.path(n).exists() || src.plan.chunk_here(i))
    }

    /// A file's chunks found on this device after a restart, by its plan
    pub fn found(&self, file: &Id, plan: &dyn Chunked) {
        for (id, len) in plan.chunks() {
            let n = kept_name(file, &id);
            if self.path(&n).exists() {
                self.note(file, &n, len);
            }
        }
    }

    /// A file's chunks leave this device, but those another kept file
    /// shares
    pub fn drop_file(&self, file: &Id) {
        let mut ix = self.index();
        let Some(chunks) = ix.files.remove(file) else { return };
        for n in chunks {
            let last = ix.users.get_mut(&n).is_some_and(|u| {
                u.remove(file);
                u.is_empty()
            });
            if last {
                ix.users.remove(&n);
                ix.lens.remove(&n);
                let _ = std::fs::remove_file(self.path(&n));
            }
        }
    }

    /// Chunks on the disk no kept file names (left from before a restart,
    /// once every kept file was found): they go
    pub fn clear_unknown(&self) {
        let known: HashSet<String> = self.index().users.keys().map(hex::encode).collect();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.len() == 64 && !known.contains(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Once no read-ahead is still fetching and writing chunks
    #[cfg(all(test, target_os = "linux"))]
    pub fn quiet(&self) {
        let (n, cv) = &*self.ahead;
        let mut g = n.lock().unwrap_or_else(|e| e.into_inner());
        while *g > 0 {
            g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Every kept chunk gone (a revoked device, the drive turned off)
    pub fn clear(&self) {
        *self.index() = Index::default();
        self.clear_unknown();
    }
}

/// A stored file opened for reading: the plan of the version it opened at
pub(crate) struct Source {
    pub plan: Arc<dyn Chunked>,
    pub file: Id,
    starts: Vec<u64>,
    names: Vec<(Name, u64)>,
}

/// The name a chunk is kept under: its own name within whose it is (the
/// person's own files, or one space), so a chunk of the same name in two
/// spaces, or in a space and one's own files, is never one kept copy
pub(crate) fn kept_name(file: &Id, chunk: &[u8; 32]) -> Name {
    let whose = match file.0.strip_prefix("s:") {
        Some(rest) => format!("space {}", rest.split([':', '~']).next().unwrap_or(rest)),
        None => "own".to_string(),
    };
    let mut h = blake3::Hasher::new();
    h.update(b"commonty drive kept chunk v1\0");
    h.update(whose.as_bytes());
    h.update(b"\0");
    h.update(chunk);
    *h.finalize().as_bytes()
}

impl Source {
    pub fn new(plan: Arc<dyn Chunked>, file: Id) -> Source {
        let names: Vec<(Name, u64)> = plan.chunks().into_iter().map(|(id, len)| (kept_name(&file, &id), len)).collect();
        let mut starts = Vec::with_capacity(names.len());
        let mut at = 0;
        for (_, len) in &names {
            starts.push(at);
            at += len;
        }
        Source { plan, file, starts, names }
    }

    pub fn len(&self) -> u64 {
        self.names.iter().map(|(_, l)| l).sum()
    }

    /// Where chunk `i` starts in the file
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn chunk_start(&self, i: usize) -> u64 {
        self.starts[i]
    }

    /// Where chunk `i` ends in the file
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn chunk_end(&self, i: usize) -> u64 {
        self.starts[i] + self.names[i].1
    }

    /// The chunks covering [offset, offset+len)
    pub fn covering(&self, offset: u64, len: u64) -> std::ops::Range<usize> {
        let end = offset.saturating_add(len).min(self.len());
        if offset >= end {
            return 0..0;
        }
        let first = self.starts.partition_point(|s| *s <= offset).saturating_sub(1);
        let last = self.starts.partition_point(|s| *s < end);
        first..last
    }
}

/// A file read chunk by chunk: the person's own by its plan, a space's by
/// its shared file. Each chunk is fetched sealed, kept sealed, and held to
/// its name (and its key's commitment) before a byte of it is handed out
pub(crate) trait Chunked: Send + Sync {
    fn chunks(&self) -> Vec<([u8; 32], u64)>;
    fn sealed_chunk(&self, i: usize) -> Result<Vec<u8>, ReadErr>;
    fn open_chunk(&self, i: usize, sealed: &[u8]) -> Result<Vec<u8>, ReadErr>;
    /// already on this device (storage's own cache): no box asked
    fn chunk_here(&self, _i: usize) -> bool {
        false
    }
}

impl Chunked for FilePlan {
    fn chunks(&self) -> Vec<([u8; 32], u64)> {
        FilePlan::chunks(self)
    }
    fn sealed_chunk(&self, i: usize) -> Result<Vec<u8>, ReadErr> {
        FilePlan::sealed_chunk(self, i).map_err(|e| match e {
            commonty_storage::Error::NotEnoughPieces { .. } => ReadErr::Offline,
            e => ReadErr::Failed(e.to_string()),
        })
    }
    fn open_chunk(&self, i: usize, sealed: &[u8]) -> Result<Vec<u8>, ReadErr> {
        FilePlan::open_chunk(self, i, sealed).map_err(|e| ReadErr::Failed(e.to_string()))
    }
    fn chunk_here(&self, i: usize) -> bool {
        FilePlan::chunk_here(self, i)
    }
}

impl Chunked for commonty_accounts_keys::content::SharedFile {
    fn chunks(&self) -> Vec<([u8; 32], u64)> {
        commonty_accounts_keys::content::SharedFile::chunks(self)
    }
    fn sealed_chunk(&self, i: usize) -> Result<Vec<u8>, ReadErr> {
        commonty_accounts_keys::content::SharedFile::sealed_chunk(self, i).map_err(ReadErr::Failed)
    }
    fn open_chunk(&self, i: usize, sealed: &[u8]) -> Result<Vec<u8>, ReadErr> {
        commonty_accounts_keys::content::SharedFile::open_chunk(self, i, sealed).map_err(ReadErr::Failed)
    }
}

/// What a read needs of the device
pub(crate) struct Env<'a> {
    pub kept: &'a Kept,
    /// no box answers now: fail at once rather than wait
    pub offline: &'a dyn Fn() -> bool,
    pub deadline: Instant,
}

/// Chunk `i` of `src`, opened and checked: from this device's sealed copy,
/// else fetched (one fetch for all who ask at once)
pub(crate) fn chunk(env: &Env<'_>, src: &Source, i: usize) -> Result<Vec<u8>, ReadErr> {
    let (n, len) = src.names[i];
    let mut stale = false;
    if let Some(sealed) = env.kept.get(&n) {
        match src.plan.open_chunk(i, &sealed) {
            Ok(b) => {
                env.kept.note(&src.file, &n, len);
                return Ok(b);
            }
            // changed on this device's disk: never served; fetched again and
            // written over once the fresh bytes pass
            Err(_) => stale = true,
        }
    }
    if !src.plan.chunk_here(i) && (env.offline)() {
        return Err(ReadErr::Offline);
    }
    let sealed = fetch(env, src, i)?;
    let plain = src.plan.open_chunk(i, &sealed)?;
    env.kept.put(&src.file, &n, len, &sealed, stale);
    Ok(plain)
}

// the sealed chunk from the plan (the storage cache or the boxes) on a
// thread of its own, waited for until the deadline; a fetch past it still
// finishes and is kept, for the next read
fn fetch(env: &Env<'_>, src: &Source, i: usize) -> Result<Vec<u8>, ReadErr> {
    let n = src.names[i].0;
    let (flight, mine) = {
        let mut f = env.kept.flights.lock().unwrap_or_else(|e| e.into_inner());
        match f.get(&n) {
            Some(x) => (x.clone(), false),
            None => {
                let x = Arc::new(Flight::default());
                f.insert(n, x.clone());
                (x, true)
            }
        }
    };
    if mine {
        let plan = src.plan.clone();
        let fl = flight.clone();
        let flights = env.kept.flights.clone();
        std::thread::spawn(move || {
            let got = plan.sealed_chunk(i);
            *fl.done.lock().unwrap_or_else(|e| e.into_inner()) = Some(got);
            fl.cv.notify_all();
            flights.lock().unwrap_or_else(|e| e.into_inner()).remove(&n);
        });
    }
    let mut done = flight.done.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(r) = done.as_ref() {
            return r.clone();
        }
        let left = env.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ReadErr::Late);
        }
        done = flight.cv.wait_timeout(done, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// [offset, offset+len) of `src`, chunk by chunk
pub(crate) fn range(env: &Env<'_>, src: &Source, offset: u64, len: u64, memo: &Memo) -> Result<Vec<u8>, ReadErr> {
    let end = offset.saturating_add(len).min(src.len());
    let mut out = Vec::with_capacity(end.saturating_sub(offset) as usize);
    for i in src.covering(offset, len) {
        let held = memo.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(j, _)| *j == i).map(|(_, b)| b.clone());
        let bytes = match held {
            Some(b) => b,
            None => {
                let b = Arc::new(chunk(env, src, i)?);
                *memo.lock().unwrap_or_else(|e| e.into_inner()) = Some((i, b.clone()));
                b
            }
        };
        let at = src.starts[i];
        let from = (offset.max(at) - at) as usize;
        let to = (end.min(at + src.names[i].1) - at) as usize;
        out.extend_from_slice(bytes.get(from..to).ok_or_else(|| ReadErr::Failed("a chunk shorter than named".into()))?);
    }
    Ok(out)
}

/// The last chunk a handle opened, kept for the reads that follow in it
pub(crate) type Memo = Mutex<Option<(usize, Arc<Vec<u8>>)>>;

/// The next chunks after a read in order, fetched and kept in the
/// background while a program reads on
pub(crate) fn ahead(kept: Arc<Kept>, src: Arc<Source>, after: u64, offline: Arc<dyn Fn() -> bool + Send + Sync>, deadline: Duration) {
    let next = src.covering(after, 1).start;
    let todo: Vec<usize> = (next..(next + AHEAD).min(src.names.len())).filter(|i| kept.get(&src.names[*i].0).is_none() && !src.plan.chunk_here(*i)).collect();
    if todo.is_empty() || offline() {
        return;
    }
    *kept.ahead.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    std::thread::spawn(move || {
        for i in todo {
            let env = Env { kept: &kept, offline: &*offline, deadline: Instant::now() + deadline };
            if chunk(&env, &src, i).is_err() {
                break;
            }
        }
        let (n, cv) = &*kept.ahead;
        *n.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        cv.notify_all();
    });
}

/// Chunks read ahead of a program reading in order
pub(crate) const AHEAD: usize = 2;
