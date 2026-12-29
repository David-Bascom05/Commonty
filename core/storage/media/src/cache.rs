//! This device's own files: every one sealed with a key only this device
//! holds (the app seals that key to the device), written whole and renamed,
//! so a crash never leaves half a file. The library's small records are
//! kept (`Disk`); pictures viewed lately are kept only within a cap the
//! person sets (`Recent`, Settings, Keep recently viewed), the least
//! recently used going first; and the memory cache of what is near the
//! screen.
use commonty_storage::{crypto, kept};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Disk {
    dir: PathBuf,
    key: [u8; 32],
}

fn file_name(name: &str) -> String {
    // names are ours ("photos/p/g/202510-0"); kept flat and safe on disk
    name.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'-' { b as char } else { '_' }).collect()
}

impl Disk {
    pub fn new(dir: &Path, key: [u8; 32]) -> Result<Disk, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        Ok(Disk { dir: dir.to_path_buf(), key })
    }
    fn path(&self, name: &str) -> PathBuf { self.dir.join(file_name(name)) }
    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let sealed = std::fs::read(self.path(name)).ok()?;
        crypto::open(&self.key, name.as_bytes(), &sealed).ok()
    }
    /// What nothing can give again (`keep`): none only when nothing was ever
    /// kept. Damaged past help it is set aside, said once by this error, and
    /// begins anew
    pub fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let open = |sealed: &[u8]| crypto::open(&self.key, name.as_bytes(), sealed).ok();
        let at = self.path(name);
        kept::read_twice(&at, open).map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => match kept::give_up_damaged(&at, open) {
                Ok(()) => format!("{name} was damaged on this device and begins anew"),
                Err(e) => format!("{name} is damaged on this device: {e}"),
            },
            _ => format!("{name} cannot be read now: {e}"),
        })
    }
    pub fn keep(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let sealed = crypto::seal(&self.key, name.as_bytes(), bytes).map_err(|e| e.to_string())?;
        kept::write_twice(&self.path(name), &sealed).map_err(|e| e.to_string())
    }
    pub fn has(&self, name: &str) -> bool { self.path(name).exists() }
    pub fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let sealed = crypto::seal(&self.key, name.as_bytes(), bytes).map_err(|e| e.to_string())?;
        let path = self.path(name);
        // its own name while written: two readers filling the same file at
        // once never write into one another's
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = path.with_extension(format!("part-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::write(&tmp, sealed).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }
    pub fn remove(&self, name: &str) { let _ = std::fs::remove_file(self.path(name)); }
}

// The name a recent file was kept under, from its name on disk: the
// owned prefixes are known, and what follows them has no '/' but a pack's
// "<size>/<month>-<n>"
fn name_of(file: &str) -> Option<String> {
    for p in PHOTOS.iter().chain(MOVIES) {
        let flat = file_name(p);
        if let Some(rest) = file.strip_prefix(flat.as_str()) {
            let rest = if *p == "photos/p/" { rest.replacen('_', "/", 1) } else { rest.to_string() };
            return Some(format!("{p}{rest}"));
        }
    }
    None
}

/// The names Movies' recent cache owns in its folder.
pub const MOVIES: &[&str] = &["movies/art/", "movies/h/", "movies/b/"];

// what the recent cache holds: each file's size on disk and when it was
// last used (a count), the files by that count, and their bytes in all
#[derive(Default)]
struct Used {
    files: HashMap<String, (u64, u64)>,
    order: BTreeMap<u64, String>,
    bytes: u64,
    tick: u64,
}

/// Whether this device's copy of a file may go: its other copy is Stored
/// on the boxes (the app asks storage's plans).
pub type Safe = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Pictures viewed lately, sealed on this device's disk within `cap`
/// bytes, least recently used out first; a cap of 0 keeps nothing. Which
/// were used last outlives a restart in each file's modified time.
///
/// Nothing goes before `settle`: what an older version kept here stays
/// until this one has opened, so going back to it finds what it left. And
/// a file goes only if `safe` says its other copy is on the boxes; the rest
/// stays past the cap until it is.
pub struct Recent {
    held: Arc<Held>,
    // what reads keep (`keep`), written behind their answers by one writer
    writes: Arc<Writes>,
}

/// The recent cache's files and their count, shared with its writer.
pub struct Held {
    disk: Disk,
    cap: AtomicU64,
    used: Mutex<Used>,
    settled: std::sync::atomic::AtomicBool,
    safe: Mutex<Safe>,
}

// One ordered path for every file of the cache: each name's generation,
// moved by every write and removal; the newest bytes a read kept for each
// name, with the generation they were kept at; and one lock every write to
// the disk holds. The writer writes a kept file only while its generation
// is still the name's latest, checked under that lock, so a later put or
// removal (made at once, `put`, `forget`) always stands
#[derive(Default)]
struct Writes {
    state: Mutex<WriteState>,
    changed: std::sync::Condvar,
    disk: Mutex<()>,
}

#[derive(Default)]
struct WriteState {
    generation: HashMap<String, u64>,
    next: u64,
    queued: BTreeMap<String, (u64, Vec<u8>)>,
    writing: bool,
    writer: bool,
    closed: bool,
}

impl WriteState {
    fn bump(&mut self, name: &str) -> u64 {
        self.next += 1;
        self.generation.insert(name.to_string(), self.next);
        self.next
    }
}

impl std::ops::Deref for Recent {
    type Target = Held;
    fn deref(&self) -> &Held { &self.held }
}

impl Recent {
    /// The cache in `dir`, what is there counted, and cut to `cap` at once.
    /// It owns the files whose names start with one of `owns`; the rest of
    /// the folder (a library's own records, `Disk`) is never its to drop.
    pub fn new(dir: &Path, key: [u8; 32], cap: u64, owns: &[&str]) -> Result<Recent, String> {
        Ok(Recent { held: Arc::new(Held::new(dir, key, cap, owns)?), writes: Default::default() })
    }

    /// What a read brought, kept for next time behind its answer: written
    /// by the cache's own writer, so the read never waits on the disk (a
    /// busy disk held each write 10 to 50 ms, more than Photos' whole
    /// screen of tiles may take). Read again before it is written, it is
    /// fetched again, as a file not kept. Only the newest bytes for a name
    /// wait; a `put` or `forget` after it wins.
    pub fn keep(&self, name: &str, bytes: Vec<u8>) {
        let cap = self.cap();
        if cap == 0 || bytes.len() as u64 > cap { return; }
        let mut st = self.writes.state.lock().unwrap_or_else(|e| e.into_inner());
        let g = st.bump(name);
        st.queued.insert(name.to_string(), (g, bytes));
        if !st.writer {
            let (held, writes) = (self.held.clone(), self.writes.clone());
            if std::thread::Builder::new().name("recent-writer".into()).spawn(move || write_behind(&held, &writes)).is_ok() {
                st.writer = true;
            } else {
                // no writer: written now, as a put
                let (g, b) = st.queued.remove(name).unwrap_or_default();
                drop(st);
                let _disk = self.writes.disk.lock().unwrap_or_else(|e| e.into_inner());
                if self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).generation.get(name) == Some(&g) {
                    self.held.put(name, &b);
                }
                self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).done(name, g);
                return;
            }
        }
        self.writes.changed.notify_all();
    }

    /// Kept now, on the disk before it returns: what this device made (an
    /// import's packs, a shared album's picture). Any write still waiting
    /// for the name is dropped
    pub fn put(&self, name: &str, bytes: &[u8]) {
        let g = self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).bump_dropping(name);
        let _disk = self.writes.disk.lock().unwrap_or_else(|e| e.into_inner());
        self.held.put(name, bytes);
        self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).done(name, g);
    }

    /// Gone from the cache, and from what is still to be written.
    pub fn forget(&self, name: &str) {
        let g = self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).bump_dropping(name);
        let _disk = self.writes.disk.lock().unwrap_or_else(|e| e.into_inner());
        self.held.forget(name);
        self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).done(name, g);
    }

    /// Every write kept behind a read on the disk now.
    pub fn flush(&self) {
        let mut st = self.writes.state.lock().unwrap_or_else(|e| e.into_inner());
        while !st.queued.is_empty() || st.writing {
            st = self.writes.changed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for Recent {
    // the writer finishes what waits, then ends
    fn drop(&mut self) {
        self.writes.state.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.writes.changed.notify_all();
    }
}

impl WriteState {
    // a put or removal now: newer than anything waiting for the name
    fn bump_dropping(&mut self, name: &str) -> u64 {
        self.queued.remove(name);
        self.bump(name)
    }

    // this generation's write or removal done: nothing newer, nothing
    // waiting, so the name needs no count until it changes again
    fn done(&mut self, name: &str, g: u64) {
        if self.generation.get(name) == Some(&g) && !self.queued.contains_key(name) {
            self.generation.remove(name);
        }
    }
}

// The cache's writer: the waiting files one at a time, each only while its
// generation is still the name's latest, checked under the disk lock
fn write_behind(held: &Held, writes: &Writes) {
    loop {
        let (name, g, bytes) = {
            let mut st = writes.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(name) = st.queued.keys().next().cloned() {
                    let (g, b) = st.queued.remove(&name).unwrap_or_default();
                    st.writing = true;
                    break (name, g, b);
                }
                if st.closed {
                    st.writer = false;
                    return;
                }
                st = writes.changed.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        {
            let _disk = writes.disk.lock().unwrap_or_else(|e| e.into_inner());
            let latest = writes.state.lock().unwrap_or_else(|e| e.into_inner()).generation.get(&name) == Some(&g);
            if latest {
                held.put(&name, &bytes);
            }
        }
        let mut st = writes.state.lock().unwrap_or_else(|e| e.into_inner());
        st.done(&name, g);
        st.writing = false;
        drop(st);
        writes.changed.notify_all();
    }
}

/// The names Photos' recent cache owns in its folder: packs, screen
/// pictures and halves, videos' opening seconds, shared albums' pictures.
pub const PHOTOS: &[&str] = &["photos/p/", "photos/s/", "photos/h/", "photos/vh/", "photos/sa/"];

impl Held {
    fn new(dir: &Path, key: [u8; 32], cap: u64, owns: &[&str]) -> Result<Held, String> {
        let owns: Vec<String> = owns.iter().map(|o| file_name(o)).collect();
        let recent_file = |file: &str| owns.iter().any(|p| file.starts_with(p.as_str())) && !file.contains(".part-");
        let disk = Disk::new(dir, key)?;
        let mut found: Vec<(std::time::SystemTime, String, u64)> = std::fs::read_dir(dir).map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let m = e.metadata().ok()?;
                (m.is_file() && recent_file(&name)).then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), name, m.len()))
            })
            .collect();
        found.sort();
        let mut used = Used::default();
        for (_, name, len) in found {
            used.tick += 1;
            used.bytes += len;
            used.order.insert(used.tick, name.clone());
            used.files.insert(name, (len, used.tick));
        }
        Ok(Held { disk, cap: AtomicU64::new(cap), used: Mutex::new(used), settled: Default::default(), safe: Mutex::new(Arc::new(|_: &str| true)) })
    }

    /// Who says a file's other copy is on the boxes (`Safe`).
    pub fn set_safe(&self, safe: Safe) {
        *self.safe.lock().unwrap_or_else(|e| e.into_inner()) = safe;
    }

    /// This version opened: from now on the cache keeps to its cap.
    pub fn settle(&self) {
        self.settled.store(true, Ordering::SeqCst);
        self.trim();
    }

    pub fn settled(&self) -> bool { self.settled.load(Ordering::SeqCst) }

    pub fn cap(&self) -> u64 { self.cap.load(Ordering::Relaxed) }

    /// A new cap: what is past it goes now.
    pub fn set_cap(&self, cap: u64) {
        self.cap.store(cap, Ordering::Relaxed);
        self.trim();
    }

    /// Bytes held on disk now.
    pub fn bytes(&self) -> u64 { self.used.lock().unwrap_or_else(|e| e.into_inner()).bytes }

    fn trim(&self) {
        if !self.settled() { return; }
        let cap = self.cap();
        let safe = self.safe.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut u = self.used.lock().unwrap_or_else(|e| e.into_inner());
        if u.bytes <= cap { return; }
        let mut gone = Vec::new();
        let mut bytes = u.bytes;
        for (tick, file) in &u.order {
            if bytes <= cap { break; }
            // only a file whose other copy is on the boxes
            if !name_of(file).is_some_and(|n| safe(&n)) { continue; }
            if let Some((len, _)) = u.files.get(file) { bytes -= len; }
            gone.push((*tick, file.clone()));
        }
        for (tick, file) in gone {
            u.order.remove(&tick);
            if let Some((len, _)) = u.files.remove(&file) { u.bytes -= len; }
            let _ = std::fs::remove_file(self.disk.dir.join(&file));
        }
    }

    // this file was used now: last out
    fn touch(&self, file: &str) {
        let mut u = self.used.lock().unwrap_or_else(|e| e.into_inner());
        let Some((len, at)) = u.files.get(file).copied() else { return };
        u.tick += 1;
        let tick = u.tick;
        u.order.remove(&at);
        u.order.insert(tick, file.to_string());
        u.files.insert(file.to_string(), (len, tick));
        drop(u);
        if let Ok(f) = std::fs::File::options().write(true).open(self.disk.dir.join(file)) { let _ = f.set_modified(std::time::SystemTime::now()); }
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let file = file_name(name);
        if !self.used.lock().unwrap_or_else(|e| e.into_inner()).files.contains_key(&file) { return None; }
        let got = self.disk.get(name);
        if got.is_some() { self.touch(&file); } else { self.forget(name); }
        got
    }

    pub fn has(&self, name: &str) -> bool { self.used.lock().unwrap_or_else(|e| e.into_inner()).files.contains_key(&file_name(name)) }

    /// Kept, unless the cap is 0 or the picture alone is past it.
    pub fn put(&self, name: &str, bytes: &[u8]) {
        let cap = self.cap();
        if cap == 0 || bytes.len() as u64 > cap { return; }
        if self.disk.put(name, bytes).is_err() { return; }
        let file = file_name(name);
        let len = std::fs::metadata(self.disk.dir.join(&file)).map_or(bytes.len() as u64, |m| m.len());
        {
            let mut u = self.used.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((old, at)) = u.files.remove(&file) { u.bytes -= old; u.order.remove(&at); }
            u.tick += 1;
            let tick = u.tick;
            u.bytes += len;
            u.order.insert(tick, file.clone());
            u.files.insert(file, (len, tick));
        }
        self.trim();
    }

    pub fn forget(&self, name: &str) {
        let file = file_name(name);
        let mut u = self.used.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((len, at)) = u.files.remove(&file) { u.bytes -= len; u.order.remove(&at); }
        drop(u);
        let _ = std::fs::remove_file(self.disk.dir.join(file));
    }
}

// what memory holds, the order it was used in, and its bytes in all
type Kept = (BTreeMap<String, Arc<Vec<u8>>>, VecDeque<String>, usize);

/// Decrypted files near the screen, least recently used out first, bounded
/// in bytes.
pub struct Memory {
    most: usize,
    inner: Mutex<Kept>,
}

impl Memory {
    pub fn new(most: usize) -> Memory { Memory { most, inner: Mutex::new((BTreeMap::new(), VecDeque::new(), 0)) } }
    pub fn get(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let hit = g.0.get(name).cloned()?;
        if let Some(i) = g.1.iter().position(|n| n == name) { g.1.remove(i); }
        g.1.push_back(name.to_string());
        Some(hit)
    }
    pub fn put(&self, name: &str, bytes: Arc<Vec<u8>>) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (map, order, used) = &mut *g;
        if let Some(old) = map.insert(name.to_string(), bytes.clone()) { *used -= old.len(); order.retain(|n| n != name); }
        *used += bytes.len();
        order.push_back(name.to_string());
        while *used > self.most && order.len() > 1 {
            let Some(first) = order.pop_front() else { break };
            if let Some(gone) = map.remove(&first) { *used -= gone.len(); }
        }
    }
    /// Whether it is held, without counting as a use.
    pub fn has(&self, name: &str) -> bool { self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.contains_key(name) }
    pub fn forget(&self, name: &str) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(gone) = g.0.remove(name) { g.2 -= gone.len(); g.1.retain(|n| n != name); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disk_copy_is_sealed_and_whole() {
        let dir = tempfile::tempdir().unwrap();
        let d = Disk::new(dir.path(), [7; 32]).unwrap();
        d.put("photos/p/g/202510-0", b"tiles").unwrap();
        assert_eq!(d.get("photos/p/g/202510-0").unwrap(), b"tiles");
        let raw = std::fs::read(dir.path().join("photos_p_g_202510-0")).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"tiles"));
        // another key, or the file under another name, opens nothing
        assert!(Disk::new(dir.path(), [8; 32]).unwrap().get("photos/p/g/202510-0").is_none());
        std::fs::copy(dir.path().join("photos_p_g_202510-0"), dir.path().join("photos_p_g_202511-0")).unwrap();
        assert!(d.get("photos/p/g/202511-0").is_none());
    }

    #[test]
    fn writers_of_one_file_at_once_leave_it_whole() {
        let dir = tempfile::tempdir().unwrap();
        let d = std::sync::Arc::new(Disk::new(dir.path(), [7; 32]).unwrap());
        let body = vec![5u8; 1 << 20];
        let threads: Vec<_> = (0..8).map(|_| { let (d, body) = (d.clone(), body.clone()); std::thread::spawn(move || d.put("photos/s/x", &body)) }).collect();
        for t in threads { t.join().unwrap().unwrap(); }
        assert_eq!(d.get("photos/s/x").unwrap(), body);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no part left behind");
    }

    // The recent cache keeps the most recently used within its cap, across
    // a restart; a cap of 0 keeps nothing; the library's own records are
    // never its to drop
    #[test]
    fn recent_keeps_what_was_used_last_within_its_cap() {
        let dir = tempfile::tempdir().unwrap();
        let state = Disk::new(dir.path(), [7; 32]).unwrap();
        state.put("photos/state", &[1; 5000]).unwrap();
        let cap = (7 << 20) / 2;
        let r = Recent::new(dir.path(), [7; 32], cap, PHOTOS).unwrap();
        r.settle();
        let pic = vec![9u8; 1 << 20];
        r.put("photos/s/a", &pic);
        r.put("photos/s/b", &pic);
        assert!(r.get("photos/s/a").is_some());
        r.put("photos/p/g/202510-0", &pic);
        r.put("photos/h/c", &pic);
        assert!(r.get("photos/s/b").is_none(), "the least recently used went");
        assert!(r.has("photos/s/a") && r.has("photos/h/c"));
        assert!(r.bytes() <= cap);
        drop(r);
        let r = Recent::new(dir.path(), [7; 32], cap, PHOTOS).unwrap();
        r.settle();
        assert!(r.get("photos/s/a").is_some(), "kept across a restart");
        r.set_cap(0);
        assert_eq!(r.bytes(), 0);
        r.put("photos/s/d", &pic);
        assert!(!r.has("photos/s/d"), "a cap of 0 keeps nothing");
        assert_eq!(state.get("photos/state").unwrap().len(), 5000, "the library's records stay");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    // An older version's full copy stays until this one has opened (going
    // back to it finds what it left), and then only what is on the boxes
    // goes: a file storage holds only here stays past the cap
    #[test]
    fn recent_keeps_an_older_versions_copy_until_settled_and_never_what_is_not_on_the_boxes() {
        let dir = tempfile::tempdir().unwrap();
        let old = Disk::new(dir.path(), [7; 32]).unwrap();
        let pic = vec![9u8; 1 << 20];
        for n in ["photos/p/g2/202512-0", "photos/p/g2/202512-1", "photos/s/aa", "photos/h/aa", "photos/vh/aa"] { old.put(n, &pic).unwrap(); }
        let r = Recent::new(dir.path(), [7; 32], 1 << 20, PHOTOS).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 5, "nothing went at the open");
        r.put("photos/s/bb", &pic);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 6, "nor while unsettled");
        let on_boxes = ["photos/p/g2/202512-1", "photos/s/aa", "photos/vh/aa"];
        r.set_safe(Arc::new(move |n: &str| on_boxes.contains(&n)));
        r.settle();
        for n in ["photos/p/g2/202512-0", "photos/h/aa", "photos/s/bb"] { assert!(old.get(n).is_some(), "{n} stayed: only here"); }
        for n in on_boxes { assert!(old.get(n).is_none(), "{n} went: on the boxes"); }
        assert_eq!(name_of("photos_p_g2_202512-0").as_deref(), Some("photos/p/g2/202512-0"));
        assert_eq!(name_of("photos_sa_x").as_deref(), Some("photos/sa/x"));
        assert_eq!(name_of("photos_state"), None);
    }

    #[test]
    fn memory_keeps_the_most_recent_within_its_bound() {
        let m = Memory::new(10);
        m.put("a", Arc::new(vec![0; 4]));
        m.put("b", Arc::new(vec![0; 4]));
        assert!(m.get("a").is_some());
        m.put("c", Arc::new(vec![0; 4]));
        assert!(m.get("b").is_none(), "the least recently used went");
        assert!(m.get("a").is_some() && m.get("c").is_some());
    }

    // what a read keeps is written behind it: on the disk once flushed,
    // never if forgotten first, nothing at a cap of 0
    #[test]
    fn a_read_keeps_behind_its_answer() {
        let dir = tempfile::tempdir().unwrap();
        let r = Recent::new(dir.path(), [7; 32], 1 << 20, PHOTOS).unwrap();
        r.keep("photos/s/a", vec![1; 1000]);
        r.flush();
        assert_eq!(r.get("photos/s/a").unwrap(), vec![1; 1000]);
        for i in 0..50 { r.keep(&format!("photos/s/n{i}"), vec![2; 1000]); }
        r.forget("photos/s/n49");
        r.flush();
        assert!(r.get("photos/s/n49").is_none(), "forgotten before written");
        assert!(!dir.path().join(file_name("photos/s/n49")).exists());
        assert_eq!(r.get("photos/s/n0").unwrap(), vec![2; 1000]);
        let none = Recent::new(&dir.path().join("none"), [7; 32], 0, PHOTOS).unwrap();
        none.keep("photos/s/x", vec![3; 10]);
        none.flush();
        assert!(none.get("photos/s/x").is_none());
    }

    // one ordered path: a put or a removal after a read kept a file stands,
    // whichever of them reaches the disk first; only the newest bytes a
    // read kept are written
    #[test]
    fn the_newest_state_of_a_file_always_stands() {
        let dir = tempfile::tempdir().unwrap();
        let r = Recent::new(dir.path(), [7; 32], 64 << 20, PHOTOS).unwrap();
        for i in 0..200u32 {
            let (a, b) = (format!("photos/s/a{i}"), format!("photos/s/b{i}"));
            // kept by a read, then made here: what was made stands
            r.keep(&a, vec![1; 2000]);
            r.put(&a, &[2; 2000]);
            // kept by a read, then removed: gone, and stays gone
            r.keep(&b, vec![3; 2000]);
            r.forget(&b);
        }
        // two reads keep the same name: the newer bytes
        r.keep("photos/s/c", vec![4; 10]);
        r.keep("photos/s/c", vec![5; 10]);
        r.flush();
        for i in 0..200u32 {
            assert_eq!(r.get(&format!("photos/s/a{i}")).unwrap(), vec![2; 2000], "a{i}: the put stands");
            assert!(r.get(&format!("photos/s/b{i}")).is_none(), "b{i}: the removal stands");
            assert!(!dir.path().join(file_name(&format!("photos/s/b{i}"))).exists(), "b{i} written back");
        }
        assert_eq!(r.get("photos/s/c").unwrap(), vec![5; 10]);
        assert!(r.writes.state.lock().unwrap().generation.is_empty(), "no count kept past the writes");
    }
}
