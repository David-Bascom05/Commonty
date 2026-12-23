//! Pages over storage and this device's disk, as `pages::Objects` asks for
//! them: the account's own storage client (its objects, its device key, its
//! chain of devices) and a sealed folder on this device for what must
//! survive a failed save, a lock and a crash. The window's command
//! (commonty-app-pages) and the tests with two real clients share it
use crate::pages::{Chain, KeptError, Objects};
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
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, KeptError> {
        let Some(sealed) = read_retrying(&self.dir.join(name), READ_FOR)? else { return Ok(None) };
        // its bytes were read and do not open with this device's key: damaged, never "nothing kept"
        self.client.device_key().unseal(&sealed).map(Some).map_err(|_| KeptError::Damaged("it does not open with this device's key".to_string()))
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
    fn kept(&self, _name: &str) -> Result<Option<Vec<u8>>, KeptError> {
        Ok(None)
    }
    fn set_aside(&mut self, name: &str) -> Result<String, String> {
        aside(self.dir, name)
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
