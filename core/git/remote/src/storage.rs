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
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    // several files' bytes, in their order: side by side where it can
    fn get_many(&self, names: &[String]) -> Vec<Result<Vec<u8>, String>> { names.iter().map(|n| self.get(n)).collect() }
    // a file's bytes from its start, a piece at a time as they come
    fn get_in_order(&self, name: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> { self.get(name).map(each) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    // the file saved anew as it is: a delete made where this was not seen
    // yet then takes away the older one and not this
    fn keep(&mut self, name: &str) -> Result<(), String> { let b = self.get(name)?; self.put(name, &b) }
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
    // who orders the repository records of this place; none in a shared
    // space, whose every change is ordered already as its signed content and
    // where nothing is written in the clear
    fn order(&self) -> Option<Arc<dyn crate::order::Order>> { crate::order::get(&self.owner()) }
    // whether every file under `prefix` is on the boxes, not only here
    fn on_boxes(&self, _prefix: &str) -> bool { false }
    // the people of a shared space, whose issues and pull requests are each
    // its writer's own; none in a person's own storage
    fn people(&self) -> Option<Arc<crate::shared::People>> { None }
    // written together with the next change made here, or not at all; false
    // where each change stands alone
    fn with_next(&mut self, _name: &str, _data: &[u8]) -> bool { false }
    // the account that writes here: in a shared space the member, never the
    // organisation
    fn me(&self) -> Key { self.people().map_or_else(|| self.owner(), |p| p.me) }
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
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Client::get(self, name).map_err(|e| e.to_string()) }
    fn get_many(&self, names: &[String]) -> Vec<Result<Vec<u8>, String>> { crate::area::side_by_side(names, 16, |n| Storage::get(self, n)) }
    fn get_in_order(&self, name: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> {
        Client::get_in_order(self, name, &mut |b| { each(b); Ok(()) }).map_err(|e| e.to_string())
    }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { Client::put(self, name, data).map(|_| ()).map_err(|e| e.to_string()) }
    fn keep(&mut self, name: &str) -> Result<(), String> {
        // its pieces are named again, not read
        let v = self.heads_of(name).first().map(|v| v.id).ok_or("no such file")?;
        self.restore(name, v).map(|_| ()).map_err(|e| e.to_string())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> { Client::delete(self, name).map_err(|e| e.to_string()) }
    fn sync(&mut self) -> Result<(), String> { Client::sync(self).map(|_| ()).map_err(|e| e.to_string()) }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { Client::put_reader(self, name, reader).map(|_| ()).map_err(|e| e.to_string()) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Client::reader(self, name).map(|r| Box::new(r) as Box<dyn Read>).map_err(|e| e.to_string()) }
    fn on_boxes(&self, prefix: &str) -> bool { Client::on_boxes(self, prefix) }
}
