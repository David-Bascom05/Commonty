//! Pages over storage and this device's disk, as `pages::Objects` asks for
//! them: the account's own storage client (its objects, its device key, its
//! chain of devices) and a sealed folder on this device for what must
//! survive a failed save, a lock and a crash. The window's command
//! (commonty-app-pages) and the tests with two real clients share it
use crate::pages::{Chain, KeptError, Objects};
use commonty_storage::keys::{seal_to, Key};
use commonty_storage::kept;
use commonty_storage::Client;
use std::path::Path;

/// A file of this device's own, sealed to its key, on disk (and synced) before this returns: whole or
/// not at all, by core's way of keeping a file (`commonty_storage::kept`)
pub fn keep_file(dir: &Path, seal: &Key, name: &str, bytes: &[u8]) -> Result<(), String> {
    let sealed = seal_to(seal, bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    kept::write(&dir.join(name), &sealed).map_err(|e| e.to_string())
}

/// What a kept file holds, opened by `unseal`. None only when there is no such file. A read that fails
/// (core's `kept::read` waits out the errors that pass by themselves) is `Passing`: the file is not
/// touched. Only a file whose bytes were read and do not open is `Damaged`
pub fn kept_file(dir: &Path, name: &str, unseal: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Result<Option<Vec<u8>>, KeptError> {
    let Some(sealed) = kept::read(&dir.join(name)).map_err(|e| KeptError::Passing(e.to_string()))? else { return Ok(None) };
    unseal(&sealed).map(Some).ok_or_else(|| KeptError::Damaged("it does not open with this device's key".to_string()))
}

/// A kept file that cannot be read, kept beside itself by core (`kept::set_aside`, as
/// `<name>.unreadable-<n>`) and then taken from its name, so nothing new is written over it and
/// the next start does not meet it again; the name it has now
pub fn aside(dir: &Path, name: &str) -> Result<String, String> {
    let path = dir.join(name);
    let bytes = kept::read(&path).map_err(|e| e.to_string())?.ok_or("nothing to set aside")?;
    let to = kept::set_aside(&path, &bytes).map_err(|e| e.to_string())?;
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    Ok(to.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string())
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
        // its bytes were read and do not open with this device's key: damaged, never "nothing kept"
        kept_file(self.dir, name, |sealed| self.client.device_key().unseal(sealed).ok())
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

    fn open(b: &[u8]) -> Option<Vec<u8>> {
        b.strip_prefix(b"ok:").map(<[u8]>::to_vec)
    }

    #[test]
    fn no_file_is_nothing_kept_and_a_file_that_opens_is_what_it_holds() {
        let d = tempfile::TempDir::new().unwrap();
        assert_eq!(kept_file(d.path(), "state", open), Ok(None));
        std::fs::write(d.path().join("state"), b"ok:bytes").unwrap();
        assert_eq!(kept_file(d.path(), "state", open), Ok(Some(b"bytes".to_vec())));
    }

    #[test]
    fn a_file_whose_bytes_were_read_and_do_not_open_is_damaged() {
        let d = tempfile::TempDir::new().unwrap();
        std::fs::write(d.path().join("state"), b"junk").unwrap();
        assert!(matches!(kept_file(d.path(), "state", open), Err(KeptError::Damaged(_))));
    }

    #[test]
    fn a_read_that_fails_is_not_damage_and_the_file_stays_where_it_is() {
        // a directory where the file should be: no bytes were read
        let d = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(d.path().join("state")).unwrap();
        assert!(matches!(kept_file(d.path(), "state", open), Err(KeptError::Passing(_))));
        assert!(d.path().join("state").is_dir());
    }

    #[test]
    fn a_damaged_file_is_kept_beside_itself_and_taken_from_its_name() {
        let d = tempfile::TempDir::new().unwrap();
        std::fs::write(d.path().join("journal"), b"junk").unwrap();
        let to = aside(d.path(), "journal").unwrap();
        assert_eq!(to, "journal.unreadable-1");
        assert_eq!(std::fs::read(d.path().join(&to)).unwrap(), b"junk");
        assert!(!d.path().join("journal").exists());
        // a second one never takes the first's name
        std::fs::write(d.path().join("journal"), b"other").unwrap();
        assert_eq!(aside(d.path(), "journal").unwrap(), "journal.unreadable-2");
        assert_eq!(std::fs::read(d.path().join("journal.unreadable-1")).unwrap(), b"junk");
    }
}
