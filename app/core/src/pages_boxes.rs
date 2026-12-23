//! Pages over storage and this device's disk, as `pages::Objects` asks for
//! them: the account's own storage client (its objects, its device key, its
//! chain of devices) and a sealed folder on this device for what must
//! survive a failed save, a lock and a crash. The window's command
//! (commonty-app-pages) and the tests with two real clients share it
use crate::pages::{Chain, Objects};
use commonty_storage::keys::{seal_to, Key};
use commonty_storage::Client;
use std::path::Path;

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

/// Storage and this device's disk
pub struct Boxes<'a> {
    pub client: &'a mut Client,
    pub dir: &'a Path,
    pub seal: Key,
}

impl Objects for Boxes<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.client.list().into_iter().filter(|l| !l.conflict && l.path.starts_with(prefix)).map(|l| l.path).collect()
    }
    fn age_secs(&self, path: &str) -> Option<u64> {
        let now = self.client.now();
        self.client.list().into_iter().find(|l| l.path == path).map(|l| now.saturating_sub(l.time))
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.client.get(path).map_err(|e| e.to_string())
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.client.put(path, bytes).map(|_| ()).map_err(|e| e.to_string())
    }
    fn delete(&mut self, path: &str) -> Result<(), String> {
        self.client.delete(path).map_err(|e| e.to_string())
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
        keep_file(self.dir, &self.seal, name, bytes)
    }
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let sealed = match std::fs::read(self.dir.join(name)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // there, and not opened by this device's key: an error, never "nothing kept"
        self.client.device_key().unseal(&sealed).map(Some).map_err(|_| "it does not open with this device's key".to_string())
    }
    fn set_aside(&mut self, name: &str) -> Result<String, String> {
        aside(self.dir, name)
    }
}

/// This device's disk alone, when there is no client (a lock, a busy client)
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
    fn kept(&self, _name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn set_aside(&mut self, name: &str) -> Result<String, String> {
        aside(self.dir, name)
    }
}
