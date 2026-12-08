//! This device's own copy: every file sealed with a key only this device
//! holds (the app seals that key to the device), written whole and renamed,
//! so a crash never leaves half a file. Plus the memory cache of what is
//! near the screen.
use commonty_storage::crypto;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
}
