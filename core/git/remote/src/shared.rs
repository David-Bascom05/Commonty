use commonty_accounts_keys::content::Content;
use commonty_storage::{boxes::PieceStore, keys::{Key, DeviceKey}};
use std::sync::Arc;

/// Git's existing verifier operates on a shared encrypted manifest. Its owner
/// is the organisation's stable names-log identity. Historical Git signatures
/// already inside the attested manifest remain usable after the writer leaves;
/// new mutations are authorized by the content receipt and protected-meta root.
pub struct SharedStorage<'a, 'b> {
    content: &'a mut Content<'b>,
    owner: Key,
    signers: commonty_storage::keys::Signers,
    device: Arc<dyn DeviceKey>,
    dir: std::path::PathBuf,
    dirty: bool,
}
impl crate::storage::Storage for SharedStorage<'_, '_> {
    fn owner(&self) -> Key { self.owner }
    fn signers(&self) -> commonty_storage::keys::Signers { self.signers.clone() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.device.clone() }
    fn dir(&self) -> &std::path::Path { &self.dir }
    fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] { &[] }
    fn store(&self, _: u64) -> Option<&Arc<dyn PieceStore>> { None }
    fn list(&self) -> Vec<commonty_storage::client::Listed> {
        self.content.entries().into_iter().map(|e| commonty_storage::client::Listed {
            name: e.name.clone(), path: e.name,
            version: commonty_storage_core::index::VersionId { device: 0, seq: 0 },
            size: e.size, time: e.time, conflict: false,
        }).collect()
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.content.get(name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.content.put(name, data, crate::repo::now())?;
        self.dirty = true;
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.content.remove(name)?;
        self.dirty = true;
        Ok(())
    }
    fn sync(&mut self) -> Result<(), String> {
        if self.dirty { self.content.commit()?; self.dirty = false; }
        Ok(())
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.content.put_reader(name, reader, crate::repo::now())?;
        self.dirty = true;
        Ok(())
    }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> {
        Ok(Box::new(self.content.reader(name)?))
    }
}

impl<'a, 'b> SharedStorage<'a, 'b> {
    pub fn new(content: &'a mut Content<'b>, device: Arc<dyn DeviceKey>, dir: std::path::PathBuf) -> Result<Self, String> {
        let owner = content.owner();
        let mut signers = commonty_storage::keys::Signers { owner, root: None, devices: vec![device.public()] };
        for entry in content.entries() {
            if entry.name.contains("/meta/") {
                if let Some(meta) = crate::record::Meta::decode(&content.get(&entry.name)?) { signers.devices.push(meta.signer); }
            } else if entry.name.contains("/tips/") {
                if let Some(tip) = crate::record::TipRecord::decode(&content.get(&entry.name)?) { signers.devices.push(tip.signer); }
            }
        }
        signers.devices.sort();
        signers.devices.dedup();
        Ok(Self { content, owner, signers, device, dir, dirty: false })
    }
}
