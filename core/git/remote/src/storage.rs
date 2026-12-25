//! Git's storage boundary. Personal storage and an independently owned shared
//! namespace supply the same file operations; neither needs a fabricated
//! personal account root to reuse Git's pack/ref verification.
use commonty_storage::{boxes::PieceStore, catalog::BoxRec, client::{Client, Listed}, keys::{DeviceKey, Key, Signers}};
use std::{io::Read, path::Path, sync::Arc};

pub trait Storage {
    fn owner(&self) -> Key;
    fn signers(&self) -> Signers;
    fn device_key(&self) -> Arc<dyn DeviceKey>;
    fn dir(&self) -> &Path;
    fn boxes(&self) -> &[BoxRec];
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>>;
    // whether this box was taken off the account: what it holds counts no more
    fn removed(&self, _place: u64) -> bool { false }
    fn list(&self) -> Vec<Listed>;
    /// `list`, of the folder `folder` (ending in `/`): asked for each
    /// repository, so where it can, it looks at that folder's files alone
    fn list_under(&self, folder: &str) -> Vec<Listed> { self.list().into_iter().filter(|l| l.path.starts_with(folder)).collect() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    fn delete_repository(&mut self, _repo: &str) -> Option<Result<(), String>> { None }
    fn sync(&mut self) -> Result<(), String>;
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String>;
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String>;
    // whether this is what every box held at a sync made for this very work:
    // not so for a copy read beside a sync, or for what the device has, which
    // stand for no whole view
    fn current(&self) -> bool { true }
    // whether this reads a copy of the client beside its sync, and the newest
    // copy taken: asked as a mirror begins
    fn renews(&self) -> bool { false }
    fn renew(&mut self) {}
    // whether every file under `prefix` is on the boxes, not only here
    fn on_boxes(&self, _prefix: &str) -> bool { false }
}
impl Storage for Client {
    fn owner(&self) -> Key { Client::owner(self) }
    fn signers(&self) -> Signers { Client::signers(self) }
    fn device_key(&self) -> Arc<dyn DeviceKey> { Client::device_key(self) }
    fn dir(&self) -> &Path { Client::dir(self) }
    fn boxes(&self) -> &[BoxRec] { &self.cat.boxes }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { Client::store(self, place) }
    fn removed(&self, place: u64) -> bool { self.drained.contains_key(&place) }
    fn list(&self) -> Vec<Listed> { Client::list(self) }
    fn list_under(&self, folder: &str) -> Vec<Listed> { Client::list_under(self, folder) }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Client::get(self, name).map_err(|e| e.to_string()) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { Client::put(self, name, data).map(|_| ()).map_err(|e| e.to_string()) }
    fn delete(&mut self, name: &str) -> Result<(), String> { Client::delete(self, name).map_err(|e| e.to_string()) }
    fn sync(&mut self) -> Result<(), String> { Client::sync(self).map(|_| ()).map_err(|e| e.to_string()) }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { Client::put_reader(self, name, reader).map(|_| ()).map_err(|e| e.to_string()) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Client::reader(self, name).map(|r| Box::new(r) as Box<dyn Read>).map_err(|e| e.to_string()) }
    fn on_boxes(&self, prefix: &str) -> bool { Client::on_boxes(self, prefix) }
}
