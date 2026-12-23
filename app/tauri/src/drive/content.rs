//! A space's shared content as the drive's space store opens it
//! (commonty_drive::space): each namespace through the app's shared-content
//! session, the client taken by each call. The Linux layer's commits and the
//! Files screen's renames, deletions and new folders in a space both go
//! through it, on every system.
use commonty_app_device::device::Device;
use commonty_accounts_worker::content::Namespace;
use commonty_drive::space::{SharedFiles, Spaces as SpacesOpen, NO_FILE};
use commonty_drive::store::StoreError;
use commonty_drive::VersionId;

// a shared namespace opened, as the drive's space store asks it
struct ContentFiles<'a, 'b>(&'a mut commonty_accounts_keys::content::Content<'b>);

impl SharedFiles for ContentFiles<'_, '_> {
    fn head(&self, name: &str) -> Result<Option<([u8; 32], u64)>, String> {
        match self.0.range_file(name) {
            Ok(f) => Ok(Some((f.version(), f.time()))),
            Err(e) if e == NO_FILE => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.get(name)
    }
    fn put(&mut self, name: &str, from: &mut dyn std::io::Read, time: u64) -> Result<(), String> {
        self.0.put_reader(name, from, time)
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0.remove(name)
    }
    fn commit(&mut self) -> Result<(), String> {
        self.0.commit().map(|_| ())
    }
}

/// The device's spaces for the drive's space store: each namespace opened
/// through the app's shared-content session, the client taken by each call
pub(crate) struct DeviceSpaces<'a>(pub &'a Device);

impl SpacesOpen for DeviceSpaces<'_> {
    fn open(&self, record: &str, thing: &str, writing: bool, run: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        let ns = Namespace { record: record.into(), service: "files".into(), thing: thing.into() };
        self.0.with_shared(ns, writing, |c| run(&mut ContentFiles(c)))
    }
    fn new_thing(&self, record: &str, top: &str) -> Result<String, String> {
        // keyed, so the service cannot test a guessed folder name; the key
        // is this device's and stays, so a retry after a restart agrees
        let path = self.0.dir.join("drive-names.key");
        let key: [u8; 32] = match std::fs::read(&path) {
            Ok(k) => k.try_into().map_err(|_| "the drive's name key is damaged".to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let k = commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?;
                commonty_storage::boxes::atomic_write(&self.0.dir, "drive-names.key", &k, None).map_err(|e| e.to_string())?;
                k
            }
            Err(e) => return Err(e.to_string()),
        };
        let mut h = blake3::Hasher::new_keyed(&key);
        h.update(record.as_bytes());
        h.update(&[0]);
        h.update(top.as_bytes());
        Ok(h.finalize().to_hex().to_string())
    }
    fn own_get(&self, path: &str, base: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        let got = self.0.with_client(|c| Ok(c.get_if(path, base).map_err(commonty_drive::client::err)));
        got.map_err(StoreError::Later)??.ok_or_else(|| StoreError::Changed(path.into()))
    }
    fn own_put(&self, path: &str, bytes: &[u8], over: Option<VersionId>) -> Result<VersionId, String> {
        self.0.with_client_mut(|c| c.put_on(path, bytes, over).map_err(|e| e.to_string()))
    }
    fn own_delete(&self, path: &str, base: Option<VersionId>) -> Result<bool, String> {
        self.0.with_client_mut(|c| c.delete_if(path, base).map_err(|e| e.to_string()))
    }
    fn now(&self) -> u64 {
        commonty_app_device::device::now()
    }
}
