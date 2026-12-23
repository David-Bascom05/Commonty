//! Pages over core's saves and this device's disk, as `pages::Objects` asks
//! for them: objects go through `saves.rs` of the device (kept there until
//! storage has them), the device's key and the account's chain of devices
//! come from the storage client, which is only read, and a sealed folder on
//! this device holds the copy of the documents Pages opens from. The window's
//! command (lib.rs) and the tests with two real clients share it
use crate::pages::{Chain, KeptError, Objects};
use commonty_app_device::saves::{Folder, NotSaved, Outcome, Stamp};
use commonty_storage::keys::{seal_to, Key};
use commonty_storage::Client;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const APP: &str = "pages";

/// A file of this device's own, sealed to its key, on disk (and synced) before this returns
pub fn keep_file(dir: &Path, seal: &Key, name: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let sealed = seal_to(seal, bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&sealed).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

/// How long a read that fails is tried again before it is given up as not passing
const READ_FOR: std::time::Duration = std::time::Duration::from_secs(2);

/// A file read; None when it is not there. Any other error (too many open files, a scanner holding the
/// file on Windows, a disk that answers late) may pass: the read is tried again for `total`, then it is
/// `Passing`, and the file is not touched. Only a file whose bytes were read can be damaged
pub fn read_retrying(path: &Path, total: std::time::Duration) -> Result<Option<Vec<u8>>, KeptError> {
    let began = std::time::Instant::now();
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if began.elapsed() >= total => return Err(KeptError::Passing(e.to_string())),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

/// A kept file moved to a name of its own (`<name>.unreadable-<n>`, the first not taken), never
/// written over, and the name it has now
pub fn aside(dir: &Path, name: &str) -> Result<String, String> {
    let from = dir.join(name);
    for n in 1..1000 {
        let to = format!("{name}.unreadable-{n}");
        if dir.join(&to).exists() {
            continue;
        }
        std::fs::rename(&from, dir.join(&to)).map_err(|e| e.to_string())?;
        return Ok(to);
    }
    Err("too many unreadable files are already set aside".into())
}

// one that stays is read again at the next opening, and changes nothing
fn drop_file(dir: &Path, name: &str) {
    if let Err(e) = std::fs::remove_file(dir.join(name)) {
        if e.kind() != std::io::ErrorKind::NotFound { eprintln!("pages: {name} stays: {e}"); }
    }
}

/// Storage and this device's disk
pub struct Boxes<'a> {
    pub client: &'a Client,
    pub saves: Arc<Folder>,
    pub dir: &'a Path,
    /// objects read already, by path (`Pages::wanted`)
    pub got: HashMap<String, Result<Vec<u8>, String>>,
}

impl<'a> Boxes<'a> {
    pub fn new(client: &'a Client, saves: &Arc<Folder>, dir: &'a Path) -> Boxes<'a> {
        Boxes { client, saves: saves.clone(), dir, got: HashMap::new() }
    }
}

impl Objects for Boxes<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.saves.names(self.client, APP, prefix).map_or_else(|e| { eprintln!("pages: {e}"); vec![] }, |n| n.into_iter().collect())
    }
    fn age_secs(&self, path: &str) -> Option<u64> {
        let now = self.client.now();
        self.client.heads_of(path).first().map(|v| now.saturating_sub(v.time))
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        if let Some(read) = self.got.get(path) { return read.clone(); }
        self.saves.read(self.client, APP, path)?.map(|t| t.bytes).ok_or_else(|| "no longer there".into())
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.saves.save(APP, path, bytes, None).map(|_| ()).map_err(|e| e.to_string())
    }
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        self.saves.grow(APP, path, bytes, on)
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
    fn chain(&self) -> Chain {
        let a = self.client.account();
        Chain { start: a.start, links: a.links.iter().map(|l| l.devices.iter().map(|d| d.sign).collect()).collect() }
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        keep_file(self.dir, &self.client.device_key().seal_public(), name, bytes)
    }
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, KeptError> {
        let Some(sealed) = read_retrying(&self.dir.join(name), READ_FOR)? else { return Ok(None) };
        // its bytes were read and do not open with this device's key: damaged, never "nothing kept"
        self.client.device_key().unseal(&sealed).map(Some).map_err(|_| KeptError::Damaged("it does not open with this device's key".to_string()))
    }
    fn set_aside(&mut self, name: &str) -> Result<String, String> {
        aside(self.dir, name)
    }
    fn drop_kept(&mut self, name: &str) {
        drop_file(self.dir, name)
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
        keep_file(self.dir, &self.seal, name, bytes)
    }
    fn kept(&self, _name: &str) -> Result<Option<Vec<u8>>, KeptError> {
        Ok(None)
    }
    fn set_aside(&mut self, name: &str) -> Result<String, String> {
        aside(self.dir, name)
    }
    fn drop_kept(&mut self, name: &str) {
        drop_file(self.dir, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_read_is_none_when_absent_and_bytes_when_there() {
        let d = tempfile::TempDir::new().unwrap();
        assert_eq!(read_retrying(&d.path().join("none"), Duration::from_millis(500)), Ok(None));
        std::fs::write(d.path().join("f"), b"bytes").unwrap();
        assert_eq!(read_retrying(&d.path().join("f"), Duration::from_millis(500)), Ok(Some(b"bytes".to_vec())));
    }

    #[test]
    fn a_read_that_keeps_failing_is_tried_for_a_moment_then_passing_and_the_file_stays() {
        // a directory where the file should be: every read of it fails
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("state");
        std::fs::create_dir(&path).unwrap();
        let t = Instant::now();
        let r = read_retrying(&path, Duration::from_millis(300));
        assert!(matches!(r, Err(KeptError::Passing(_))), "{r:?}");
        assert!(t.elapsed() >= Duration::from_millis(300), "tried again for the time asked");
        assert!(path.is_dir(), "left exactly where it was");
    }
}
