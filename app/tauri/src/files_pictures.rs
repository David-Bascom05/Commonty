//! Pictures of Files (docs/design/files.md, Opening): a person's picture at the
//! size it is shown, drawn here as Photos draws them (photos-render), kept in
//! this sitting's memory. "/<token>/ft/<state>/<name>" is the grid's, "fp" the
//! screen's. The grid's are kept on this disk too, sealed, so that a file is
//! read whole for its small picture once.
use commonty_app_device::{device::Device, sitting::OfSitting};
use commonty_storage::keys::{key_in, DeviceKey, Key};
use commonty_storage::{crypto, kept};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// A larger file is not read for its picture
const MOST: u64 = 100 << 20;
/// Nor one this large to be drawn as a model or a drawing (core/shapes)
const MOST_SHAPES: u64 = 64 << 20;
/// Pictures kept, in bytes: the oldest goes first
const KEPT: usize = 64 << 20;
/// Small ones kept on disk, in bytes: past it the oldest half goes
const ON_DISK: u64 = 256 << 20;
/// Drawn at once: each holds a whole picture in memory
const AT_ONCE: usize = 2;

#[derive(Default)]
struct Pictures {
    kept: VecDeque<(String, Arc<Vec<u8>>)>,
    size: usize,
    drawing: Arc<(Mutex<usize>, Condvar)>,
    disk: Option<Arc<Disk>>,
}

/// The small pictures on this device's disk: each sealed, under a name that
/// says nothing of the file's
struct Disk {
    dir: PathBuf,
    key: zeroize::Zeroizing<Key>,
    size: Mutex<u64>,
}

impl Disk {
    // nothing in it is the only one: a key that does not open begins it anew
    fn open(dir: PathBuf, device: &dyn DeviceKey) -> Result<Disk, String> {
        let make = || {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            key_in(&dir, device).map_err(|e| e.to_string())
        };
        let key = make().or_else(|_| { let _ = std::fs::remove_dir_all(&dir); make() })?;
        let size = Mutex::new(files(&dir).map_err(|e| e.to_string())?.iter().map(|f| f.1).sum());
        Ok(Disk { dir, key, size })
    }
    fn at(&self, what: &str) -> PathBuf {
        self.dir.join(format!("{}.p", hex::encode(crypto::chunk_id(&self.key, what.as_bytes()))))
    }
    fn get(&self, what: &str) -> Option<Vec<u8>> {
        // one that cannot be read is drawn again, and that is said
        let sealed = kept::read(&self.at(what)).unwrap_or_else(|e| { eprintln!("files: a small picture is not read: {e}"); None })?;
        crypto::open(&self.key, what.as_bytes(), &sealed).ok()
    }
    fn keep(&self, what: &str, b: &[u8], most: u64) -> Result<(), String> {
        let sealed = crypto::seal(&self.key, what.as_bytes(), b).map_err(|e| e.to_string())?;
        let mut size = self.size.lock().unwrap_or_else(|e| e.into_inner());
        kept::write(&self.at(what), &sealed).map_err(|e| e.to_string())?;
        *size += sealed.len() as u64;
        if *size > most {
            let mut all = files(&self.dir).map_err(|e| e.to_string())?;
            all.sort_by_key(|f| f.2);
            *size = all.iter().map(|f| f.1).sum();
            for (at, len, _) in all {
                if *size <= most / 2 { break; }
                if std::fs::remove_file(at).is_ok() { *size -= len; }
            }
        }
        Ok(())
    }
}

fn files(dir: &Path) -> std::io::Result<Vec<(PathBuf, u64, std::time::SystemTime)>> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let at = e?.path();
        if at.extension().is_none_or(|x| x != "p") { continue; }
        let m = at.metadata()?;
        all.push((at, m.len(), m.modified()?));
    }
    Ok(all)
}
impl OfSitting for Pictures {
    const APP: &'static str = "files";
}

impl Pictures {
    fn get(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        self.kept.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
    }
    fn keep(&mut self, path: String, b: Vec<u8>) {
        if self.get(&path).is_some() { return; }
        self.size += b.len();
        self.kept.push_back((path, Arc::new(b)));
        while self.size > KEPT {
            let Some((_, old)) = self.kept.pop_front() else { break };
            self.size -= old.len();
        }
    }
}

// one of the places to draw in, given back when dropped
struct Place(Arc<(Mutex<usize>, Condvar)>);
impl Place {
    fn take(of: Arc<(Mutex<usize>, Condvar)>) -> Place {
        let mut n = of.0.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= AT_ONCE { n = of.1.wait(n).unwrap_or_else(|e| e.into_inner()); }
        *n += 1;
        drop(n);
        Place(of)
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.1.notify_one();
    }
}

pub fn picture(device: &Device, path: &str) -> Result<Vec<u8>, String> {
    let (kind, name) = device.files_address(path)?;
    let s = device.this_sitting().ok_or("locked")?;
    let kept = || s.memory(|p: &mut Pictures| (p.get(path), p.drawing.clone())).ok_or("locked");
    let (had, drawing) = kept()?;
    if let Some(b) = had { return Ok(b.to_vec()); }
    // by the file's name and state: the address without this sitting's token
    let what = path.trim_start_matches('/').split_once('/').map_or(path, |(_, w)| w);
    let disk = if kind == "ft" { small(device, &s) } else { None };
    if let Some(b) = disk.as_ref().and_then(|d| d.get(what)) { return Ok(b); }
    let _place = Place::take(drawing);
    // drawn while this one waited, or locked since
    if let Some(b) = kept()?.0 { return Ok(b.to_vec()); }
    let r = commonty_photos_render::make(&device.file_whole(&name, MOST)?)?;
    let b = match kind.as_str() { "ft" => r.grid2x, "fp" => r.screen, _ => return Err("no such picture".into()) };
    if let Some(d) = &disk { d.keep(what, &b, ON_DISK).unwrap_or_else(|e| eprintln!("files: a small picture is not kept: {e}")); }
    s.memory(|p: &mut Pictures| p.keep(path.into(), b.clone())).ok_or("locked")?;
    Ok(b)
}

/// What the program that draws STEP files, DWG drawings and the like makes of
/// a person's file, as Git has it made; ended by a lock
pub fn shapes(device: &Device, path: &str) -> Result<Vec<u8>, String> {
    let (_, name) = device.files_address(path)?;
    let file = device.file_whole(&name, MOST_SHAPES)?;
    commonty_app_git::local::shapes(device)(&name, file, &mut |p| device.file_beside(p, MOST_SHAPES))
}

// this sitting's hold on the disk's; none: they are drawn each time
fn small(device: &Device, s: &commonty_app_device::sitting::Sitting) -> Option<Arc<Disk>> {
    if let Some(d) = s.memory(|p: &mut Pictures| p.disk.clone())? { return Some(d); }
    let key = device.read_copy().ok()?.device_key();
    s.memory(|p: &mut Pictures| {
        if p.disk.is_none() {
            p.disk = Disk::open(device.dir.join("files").join("small"), &*key).map_err(|e| eprintln!("files: {e}")).ok().map(Arc::new);
        }
        p.disk.clone()
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::keys::FileDeviceKey;

    #[test]
    fn small_pictures_are_on_disk_sealed_and_within_a_bound() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files/small");
        let key = FileDeviceKey::from_secret([7; 32]);
        let d = Disk::open(dir.clone(), &key).unwrap();
        d.keep("ft/1-2/secret", b"the picture itself", 1 << 20).unwrap();
        // opened again, by the same device only
        let d = Disk::open(dir.clone(), &key).unwrap();
        assert_eq!(d.get("ft/1-2/secret").as_deref(), Some(&b"the picture itself"[..]));
        assert!(d.get("ft/1-3/secret").is_none(), "another state of the file");
        for (at, ..) in files(&dir).unwrap() {
            assert!(!at.to_string_lossy().contains("secret"));
            assert!(!std::fs::read(&at).unwrap().windows(7).any(|w| w == b"picture"));
        }
        // one put in another's place is not shown as it
        std::fs::copy(d.at("ft/1-2/secret"), d.at("ft/1-2/other")).unwrap();
        assert!(d.get("ft/1-2/other").is_none());
        let other = Disk::open(dir.clone(), &FileDeviceKey::from_secret([8; 32])).unwrap();
        assert!(other.get("ft/1-2/secret").is_none() && files(&dir).unwrap().is_empty());
        // the oldest go
        for i in 0..20 {
            other.keep(&i.to_string(), &[0; 1000], 10_000).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(other.get("0").is_none() && other.get("19").is_some());
        assert!(files(&dir).unwrap().iter().map(|f| f.1).sum::<u64>() <= 10_000);
    }

    #[test]
    fn the_oldest_pictures_go_first_and_the_bound_holds() {
        let mut p = Pictures::default();
        for i in 0..5 { p.keep(i.to_string(), vec![0; KEPT / 4]); }
        p.keep("4".into(), vec![0; KEPT / 4]);
        assert!(p.get("0").is_none() && p.get("1").is_some() && p.get("4").is_some());
        assert_eq!(p.size, KEPT);
    }

    #[test]
    fn no_more_are_drawn_at_once_than_there_are_places() {
        let of = Arc::new((Mutex::new(0), Condvar::new()));
        let most = Arc::new(Mutex::new(0));
        let all: Vec<_> = (0..8).map(|_| { let (of, most) = (of.clone(), most.clone()); std::thread::spawn(move || {
            let p = Place::take(of);
            let now = *p.0.0.lock().unwrap();
            let mut m = most.lock().unwrap();
            *m = now.max(*m);
            drop(m);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }) }).collect();
        for t in all { t.join().unwrap(); }
        assert!((1..=AT_ONCE).contains(&*most.lock().unwrap()));
        assert_eq!(*of.0.lock().unwrap(), 0);
    }
}
