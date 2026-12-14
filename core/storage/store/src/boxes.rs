use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// What a box offers: named blobs it stores and returns, nothing more. It never
// sees a key; everything it holds is pieces, signed stripe records and sealed
// indexes. Names are relative paths such as "pieces/ab/<bundle>.0".
pub trait PieceStore: Send + Sync {
    // whole or not at all: a crash leaves the old blob or none, never part
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn get(&self, name: &str) -> io::Result<Vec<u8>>;
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>>;
    fn exists(&self, name: &str) -> io::Result<bool>;
    fn delete(&self, name: &str) -> io::Result<()>;
    // names under a directory prefix such as "stripes/"
    fn list(&self, prefix: &str) -> io::Result<Vec<String>>;
    fn free(&self) -> io::Result<u64>;
    // free and total bytes; a total of 0 is a box that does not say
    fn space(&self) -> io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    // a box's other disks than this one: each number, free and total bytes,
    // and whether it is up; none for a store of one disk, and for a box too
    // old to say (commonty_storage_core::disks::disks_or_one)
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    // whether the store takes account chains from a checkpoint (CTYACCT2,
    // storage.md, Checkpoints): a box says so (`FEATURE_CHECKPOINTS`), one
    // too old to read them answers without saying; an error is neither (ask
    // again). A store that checks no chain takes any
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
}

// what a box's free-space answer says it can do, in a third word after free
// and total bytes: it takes account chains from a checkpoint
pub const FEATURE_CHECKPOINTS: u64 = 1;

fn check_name(name: &str) -> io::Result<()> {
    let ok = !name.is_empty()
        && !name.starts_with('/')
        && !name.contains(['\\', '\0'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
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
    pub steps: AtomicU64,
}

impl Faults {
    pub fn crash_after(&self, steps: u64) {
        self.countdown.store(steps, Ordering::SeqCst);
        self.armed.store(true, Ordering::SeqCst);
        self.crashed.store(false, Ordering::SeqCst);
    }
    pub fn disarm(&self) {
        self.armed.store(false, Ordering::SeqCst);
        self.crashed.store(false, Ordering::SeqCst);
    }
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::SeqCst)
    }
    pub fn step(&self) -> io::Result<()> {
        self.steps.fetch_add(1, Ordering::SeqCst);
        if self.crashed.load(Ordering::SeqCst) {
            return Err(io::Error::other("crashed"));
        }
        // one atomic step: writers run in parallel, and a separate check and
        // decrement let two of them slip past zero together
        if self.armed.load(Ordering::SeqCst) {
            let mut c = self.countdown.load(Ordering::SeqCst);
            loop {
                if c == 0 {
                    self.crashed.store(true, Ordering::SeqCst);
                    return Err(io::Error::other("crashed"));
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
fn write_whole(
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
    step(faults)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // readable by this user alone from the first moment: keys go through here
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&tmp)?;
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
    fs::rename(&tmp, &dest)?;
    step(faults)?;
    // Windows opens no directory as a file; NTFS journals the rename itself
    #[cfg(unix)]
    if flushed {
        File::open(&dir)?.sync_all()?;
    }
    Ok(())
}

// What a box keeps whole but does not flush: the owner's health record
// (a status the next one replaces; a bad one reads as none) and a device's
// catalog mark (`index/<device>.<change key>`), which only says the catalog
// put and flushed before it was read already: lost, the catalog is read
// again. Everything else is on the disk before a put answers
pub fn flushes(name: &str) -> bool {
    !unflushed(name)
}

fn unflushed(name: &str) -> bool {
    let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
    let index = dir == "index" || dir.ends_with("/index");
    file == crate::health::HEALTH
        || (index
            && file
                .split_once('.')
                .is_some_and(|(d, _)| d.len() == 16 && d.bytes().all(|b| b.is_ascii_hexdigit())))
}

const MARKER: &str = "commonty-box";

// A box as a directory on disk (one disk of one box).
pub struct DirStore {
    root: PathBuf,
    pub faults: Option<Arc<Faults>>,
    // a box can be switched off in tests and the simulation
    pub offline: AtomicBool,
}

impl DirStore {
    // a new box: the directory and the marker that says it is one
    pub fn create(root: &Path) -> io::Result<DirStore> {
        fs::create_dir_all(root)?;
        if !root.join(MARKER).is_file() {
            atomic_write(root, MARKER, b"commonty storage box\n", None)?;
        }
        DirStore::open(root)
    }

    // Opening a box after a crash throws away half-written temp files. A
    // directory without the marker (an unmounted disk, say) is not a box.
    pub fn open(root: &Path) -> io::Result<DirStore> {
        if !root.join(MARKER).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "not a box (no marker)",
            ));
        }
        let tmp = root.join("tmp");
        if let Ok(entries) = fs::read_dir(&tmp) {
            for e in entries.flatten() {
                let _ = fs::remove_file(e.path());
            }
        }
        Ok(DirStore {
            root: root.to_path_buf(),
            faults: None,
            offline: AtomicBool::new(false),
        })
    }

    // a box another process serves, only to read: its temp files stay
    pub fn reading(root: &Path) -> io::Result<DirStore> {
        if !root.join(MARKER).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "not a box (no marker)",
            ));
        }
        Ok(DirStore {
            root: root.to_path_buf(),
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
        check_name(name)?;
        self.up()?;
        write_whole(&self.root, name, bytes, self.faults.as_deref(), !unflushed(name))
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        check_name(name)?;
        self.up()?;
        fs::read(self.root.join(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        check_name(name)?;
        self.up()?;
        let mut f = File::open(self.root.join(name))?;
        f.seek(SeekFrom::Start(offset))?;
        let mut out = Vec::with_capacity(len.min(1 << 30) as usize);
        f.take(len).read_to_end(&mut out)?;
        Ok(out)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        check_name(name)?;
        self.up()?;
        Ok(self.root.join(name).is_file())
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        check_name(name)?;
        self.up()?;
        match fs::remove_file(self.root.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        // a directory under the box, or the whole box: never outside it
        if !prefix.is_empty() {
            check_name(prefix.strip_suffix('/').unwrap_or(""))?;
        }
        self.up()?;
        let mut out = Vec::new();
        let base = self.root.join(prefix);
        walk(&self.root, &base, &mut out)?;
        out.sort();
        Ok(out)
    }
    fn free(&self) -> io::Result<u64> {
        self.up()?;
        Ok(disk_space(&self.root)?.0)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.up()?;
        disk_space(&self.root)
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

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for e in entries {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_dir() {
            walk(root, &p, out)?;
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

// A box in memory, for the simulation and fast tests. It can go silent,
// lose everything, or have bytes changed under it.
#[derive(Default)]
pub struct MemStore {
    blobs: Mutex<BTreeMap<String, Vec<u8>>>,
    pub offline: AtomicBool,
    pub capacity: AtomicU64,
    pub reads: AtomicU64,
    pub read_bytes: AtomicU64,
    pub piece_deletes: AtomicU64,
    // answers everything but refuses to store (a full or failing disk)
    pub fail_puts: AtomicBool,
}

impl MemStore {
    pub fn new(capacity: u64) -> MemStore {
        let s = MemStore::default();
        s.capacity.store(capacity, Ordering::SeqCst);
        s
    }
    fn up(&self) -> io::Result<()> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "box offline"));
        }
        Ok(())
    }
    pub fn wipe(&self) {
        self.blobs.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    pub fn tamper(&self, name: &str, at: usize) -> bool {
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
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|b| b.len() as u64)
            .sum()
    }
}

impl PieceStore for MemStore {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        check_name(name)?;
        self.up()?;
        if self.fail_puts.load(Ordering::SeqCst) {
            return Err(io::Error::other("write failed"));
        }
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.up()?;
        self.reads.fetch_add(1, Ordering::Relaxed);
        let b = self
            .blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_string()))?;
        self.read_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
        Ok(b)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.up()?;
        self.reads.fetch_add(1, Ordering::Relaxed);
        let blobs = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        let b = blobs
            .get(name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_string()))?;
        let start = (offset as usize).min(b.len());
        let end = (offset.saturating_add(len) as usize).min(b.len());
        self.read_bytes
            .fetch_add((end - start) as u64, Ordering::Relaxed);
        Ok(b[start..end].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.up()?;
        Ok(self
            .blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.up()?;
        if name.starts_with("pieces/") {
            self.piece_deletes.fetch_add(1, Ordering::SeqCst);
        }
        self.blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
        Ok(())
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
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
    fn free(&self) -> io::Result<u64> {
        self.inner.free()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.inner.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.inner.disks()
    }
}
