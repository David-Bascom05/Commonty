//! Pages over core's saves and this device's disk, as `pages::Objects` asks
//! for them: objects go through the device's `saves.rs`, which keeps each
//! until storage has it; the device's key and the account's chain of devices
//! come from the storage client, which is only read; a sealed folder on this
//! device holds a copy of the documents to open from. The window's command
//! (commonty-app-pages) and the tests with two real clients share it
use crate::pages::{Chain, Objects, Pages, JOURNAL, STATE};
use commonty_app_device::saves::{Folder, NotSaved, Outcome, Stamp};
use commonty_storage::boxes::{sync_dir, Faults};
use commonty_storage::keys::{seal_to, DeviceKey, Key};
use commonty_storage::{kept, Client};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub(crate) const APP: &str = "pages";

/// A file of this device's own, sealed to its key, on disk (and synced) before this returns.
/// `faults`: where a test ends the app
pub fn keep_file(dir: &Path, seal: &Key, name: &str, bytes: &[u8], faults: Option<&Faults>) -> Result<(), String> {
    use std::io::Write;
    let step = || faults.map_or(Ok(()), |f| f.step()).map_err(|e| e.to_string());
    let sealed = seal_to(seal, bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    step()?;
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let (one, two) = sealed.split_at(sealed.len() / 2);
    f.write_all(one).map_err(|e| e.to_string())?;
    step()?;
    f.write_all(two).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    step()?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())?;
    step()?;
    // the name too: what is sent after this may outlive a power cut
    sync_dir(dir).map_err(|e| e.to_string())
}

const ASIDE: &str = ".unread";

/// Pages with what this device kept. What cannot be read is never written
/// over: it is set aside under another name (the journal first, the
/// documents if they do not read without it either), the person is told, and
/// this device's own objects are read from the boxes before anything is
/// written. An error: nothing could be read or set aside now
pub fn restored(b: &Boxes) -> Result<Pages, String> {
    restored_in(b.dir, b.client.device_key().as_ref())
}

/// `name` in `dir` goes on under another name, as it is
pub(crate) fn set_aside(dir: &Path, name: &str) -> Result<(), String> {
    let free = (0u32..).map(|i| dir.join(format!("{name}{ASIDE}-{i}"))).find(|p| !p.exists()).ok_or("no name left")?;
    std::fs::rename(dir.join(name), free).and_then(|_| sync_dir(dir)).map_err(|e| format!("what Pages kept on this device cannot be read, nor set aside: {e}"))
}

/// The same, of any folder this device sealed
pub fn restored_in(dir: &Path, key: &dyn DeviceKey) -> Result<Pages, String> {
    let not_now = |e: std::io::Error| format!("what Pages kept on this device cannot be read now: {e}");
    let open = |f: &Option<Vec<u8>>| f.as_ref().map(|f| key.unseal(f)).transpose().map_err(|_| "it does not open".to_string());
    let mut said = None;
    for next in [Some(JOURNAL), Some(STATE), None] {
        let mut pages = Pages::new(key.public());
        let state = kept::read(&dir.join(STATE)).map_err(not_now)?;
        let journal = kept::read(&dir.join(JOURNAL)).map_err(not_now)?;
        let why = match open(&state).and_then(|s| pages.restore_from(s, open(&journal)?)) {
            Ok(_) => {
                // one of the two set aside, or nothing here at all (also after the folder was lost)
                let missing = [&state, &journal].iter().filter(|f| f.is_none()).count();
                if missing == 2 || missing == 1 && aside(dir).map_err(not_now)? { pages.read_own_first(said); }
                return Ok(pages);
            }
            Err(why) => why,
        };
        eprintln!("pages: what was kept here could not be read: {why}");
        let Some(name) = next else { return Err(why) };
        if (if name == STATE { &state } else { &journal }).is_none() { continue; }
        set_aside(dir, name)?;
        said = Some("Pages could not read all it kept on this device. The files are set aside, not deleted. Your pages are read from your boxes again; what this device had not sent yet is not among them.".to_string());
    }
    unreachable!("the last turn returns")
}

// Whether a file of Pages was set aside here
fn aside(dir: &Path) -> std::io::Result<bool> {
    let files = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        files => files?,
    };
    for f in files { if f?.file_name().to_string_lossy().contains(ASIDE) { return Ok(true); } }
    Ok(false)
}

/// Every device the account has or had
pub fn own_devices(client: &Client) -> Vec<[u8; 32]> {
    let a = client.account();
    // a chain that starts at a checkpoint names there whom it had before
    a.links.iter().flat_map(|l| l.devices.iter().map(|d| d.sign)).chain(a.base().into_iter().flat_map(|c| c.devices.iter().copied())).collect()
}

/// Storage and this device's disk
pub struct Boxes<'a> {
    pub client: &'a Client,
    pub saves: Arc<Folder>,
    pub dir: &'a Path,
    pub seal: Key,
}

impl Objects for Boxes<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.saves.names(self.client, APP, prefix).map_or_else(|e| { eprintln!("pages: {e}"); vec![] }, |n| n.into_iter().collect())
    }
    fn age_secs(&self, path: &str) -> Option<u64> {
        let now = self.client.now();
        self.client.heads_of(path).first().map(|v| now.saturating_sub(v.time))
    }
    fn stamps(&self, prefix: &str) -> std::collections::HashMap<String, (u64, u64)> {
        self.client.list().into_iter().filter(|l| !l.conflict && l.path.starts_with(prefix)).map(|l| (l.path, (l.version.device, l.version.seq))).collect()
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.saves.read(self.client, APP, path)?.map(|t| t.bytes).ok_or_else(|| "no longer there".into())
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        crate::pages::signed_now(bytes)?;
        self.saves.save(APP, path, bytes, None).map(|_| ()).map_err(|e| e.to_string())
    }
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.saves.grow(APP, path, bytes, on)
    }
    fn waiting(&mut self, paths: Vec<String>) -> HashSet<String> {
        paths.into_iter().filter(|p| self.saves.stamp(self.client, APP, p).map_or(true, |s| s.is_some_and(|s| s.waits()))).collect()
    }
    fn delete(&mut self, path: &str) -> Result<(), String> {
        let Some(stamp) = self.saves.stamp(self.client, APP, path)? else { return Ok(()) };
        self.saves.remove(APP, path, stamp).map_err(|e| e.to_string())
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.client.device_key().sign(message)
    }
    fn device(&self) -> [u8; 32] {
        self.client.device_key().public()
    }
    fn counts(&self, device: &[u8; 32], object: &[u8]) -> bool {
        self.client.left_counts(device, blake3::hash(object).as_bytes())
    }
    fn lines(&self) -> u64 {
        self.client.left_lines() as u64
    }
    fn chain(&self) -> Chain {
        let a = self.client.account();
        // an account that lists no device yet has this one alone
        if a.start == 0 && a.links.is_empty() { return Chain { start: 0, links: vec![vec![self.device()]] }; }
        Chain { start: a.start, links: a.links.iter().map(|l| l.devices.iter().map(|d| d.sign).collect()).collect() }
    }
    fn own(&self) -> Vec<[u8; 32]> {
        own_devices(self.client)
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        keep_file(self.dir, &self.seal, name, bytes, self.client.faults.as_deref())
    }
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let sealed = kept::read(&self.dir.join(name)).map_err(|e| e.to_string())?;
        sealed.map(|s| self.client.device_key().unseal(&s)).transpose().map_err(|e| e.to_string())
    }
}

/// Storage with what the next pull asks for read already (`unread`), so the
/// pull waits on no box: what is not among it is the next pull's
pub struct Fetched<'a> {
    pub boxes: Boxes<'a>,
    pub got: BTreeMap<String, Result<Vec<u8>, String>>,
}

impl Objects for Fetched<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.got.keys().filter(|p| p.starts_with(prefix)).cloned().collect()
    }
    fn age_secs(&self, path: &str) -> Option<u64> {
        self.boxes.age_secs(path)
    }
    fn stamps(&self, prefix: &str) -> std::collections::HashMap<String, (u64, u64)> {
        self.boxes.stamps(prefix)
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.got.get(path).cloned().unwrap_or_else(|| Err("not read yet".into()))
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.boxes.put(path, bytes)
    }
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.boxes.grow(path, bytes, on)
    }
    fn waiting(&mut self, paths: Vec<String>) -> HashSet<String> {
        self.boxes.waiting(paths)
    }
    fn delete(&mut self, path: &str) -> Result<(), String> {
        self.boxes.delete(path)
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.boxes.sign(message)
    }
    fn device(&self) -> [u8; 32] {
        self.boxes.device()
    }
    fn counts(&self, device: &[u8; 32], object: &[u8]) -> bool {
        self.boxes.counts(device, object)
    }
    fn lines(&self) -> u64 {
        self.boxes.lines()
    }
    fn chain(&self) -> Chain {
        self.boxes.chain()
    }
    fn own(&self) -> Vec<[u8; 32]> {
        self.boxes.own()
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.boxes.keep(name, bytes)
    }
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.boxes.kept(name)
    }
}

/// This device's disk alone, when there is no client (a lock)
pub struct Disk<'a> {
    pub dir: &'a Path,
    pub seal: Key,
    pub device: [u8; 32],
}

impl Objects for Disk<'_> {
    fn list(&self, _prefix: &str) -> Vec<String> {
        vec![]
    }
    fn get(&self, _path: &str) -> Result<Vec<u8>, String> {
        Err("not here".into())
    }
    fn put(&mut self, _path: &str, _bytes: &[u8]) -> Result<(), String> {
        Err("no connection to storage".into())
    }
    fn grow(&mut self, _path: &str, _bytes: Vec<u8>, _on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        Err(NotSaved::NeverUnlocked)
    }
    fn waiting(&mut self, paths: Vec<String>) -> HashSet<String> {
        paths.into_iter().collect()
    }
    fn sign(&self, _message: &[u8]) -> [u8; 64] {
        [0; 64]
    }
    fn device(&self) -> [u8; 32] {
        self.device
    }
    fn chain(&self) -> Chain {
        Chain::default()
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        keep_file(self.dir, &self.seal, name, bytes, None)
    }
    fn kept(&self, _name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
}
