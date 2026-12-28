//! The simulated disk and sealing.
use commonty_records::{Disk, Hash, LogId, PageStore, Seal};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// A disk whose unsynced tail a crash tears. With `fuse` set it dies after
/// that many more operations: what follows is lost, as when power goes in the
/// middle of a write or a clean-up.
#[derive(Default)]
pub struct MemDisk {
    pub pages: Arc<SimPages>,
    pub data: Vec<u8>,
    pub synced: usize,
    pub fuse: Option<u32>,
}

/// A copy of the folder has pages of its own
impl Clone for MemDisk {
    fn clone(&self) -> MemDisk {
        MemDisk { pages: Arc::new(self.pages.copy()), data: self.data.clone(), synced: self.synced, fuse: self.fuse }
    }
}

impl MemDisk {
    fn alive(&mut self) -> bool {
        match &mut self.fuse {
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
            None => true,
        }
    }
    pub fn died(&self) -> bool {
        self.fuse == Some(0)
    }
    /// What is left after a crash: all that was synced, and `torn` bytes more
    pub fn crash(&mut self, torn: u64) {
        let extra = (self.data.len() - self.synced) as u64;
        let keep = self.synced + (torn % (extra + 1)) as usize;
        self.pages.crash();
        self.data.truncate(keep);
        self.synced = keep;
        self.fuse = None;
    }
}

/// Pages as a disk holds them: what was not synced is lost by a crash
#[derive(Default)]
pub struct SimPages(Mutex<Written>);

/// The pages, and the names of those not yet synced
type Written = (BTreeMap<Hash, Vec<u8>>, BTreeSet<Hash>);

impl SimPages {
    fn held(&self) -> std::sync::MutexGuard<'_, Written> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn crash(&self) {
        let mut held = self.held();
        let unsynced = std::mem::take(&mut held.1);
        held.0.retain(|name, _| !unsynced.contains(name));
    }

    /// A copy of its own, for a copy of the disk
    pub fn copy(&self) -> SimPages {
        SimPages(Mutex::new(self.held().clone()))
    }
}

impl PageStore for SimPages {
    fn get(&self, name: &Hash) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.held().0.get(name).cloned())
    }
    fn put(&self, name: &Hash, bytes: &[u8]) -> std::io::Result<()> {
        let mut held = self.held();
        if held.0.get(name).is_none_or(|p| p != bytes) {
            held.0.insert(*name, bytes.to_vec());
            held.1.insert(*name);
        }
        Ok(())
    }
    fn sync(&self) -> std::io::Result<()> {
        self.held().1.clear();
        Ok(())
    }
    fn len(&self) -> u64 {
        self.held().0.values().map(|p| p.len() as u64).sum()
    }
    fn retain(&self, keep: &dyn Fn(&Hash) -> bool) -> std::io::Result<()> {
        self.held().0.retain(|name, _| keep(name));
        Ok(())
    }
}

impl Disk for MemDisk {
    fn pages(&self) -> Arc<dyn PageStore> {
        self.pages.clone()
    }
    // a dead process hears nothing back, so a dead disk says nothing either
    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.alive() {
            self.data.extend_from_slice(bytes);
        }
        Ok(())
    }
    fn sync(&mut self) -> std::io::Result<()> {
        if self.alive() {
            self.synced = self.data.len();
        }
        Ok(())
    }
    fn read(&self) -> std::io::Result<Vec<u8>> {
        Ok(self.data.clone())
    }
    fn replace(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.alive() {
            self.data = bytes.to_vec();
            self.synced = bytes.len();
        }
        Ok(())
    }
}

/// Stands for sealing and signing: a tag over the log, the number and the
/// bytes, which whoever alters them cannot redo
#[derive(Clone, Copy, Debug, Default)]
pub struct SimSeal;

fn tag(log: &LogId, n: u64, plain: &[u8]) -> [u8; 32] {
    let mut m = log.to_vec();
    m.extend_from_slice(&n.to_le_bytes());
    m.extend_from_slice(plain);
    commonty_records::hash(&m)
}

impl Seal for SimSeal {
    fn list_keys(&self) -> commonty_records::ListKeys {
        commonty_records::ListKeys { seal: [3; 32], cut: [4; 32] }
    }

    fn seal(&self, log: &LogId, n: u64, plain: &[u8]) -> Vec<u8> {
        let mut out = plain.to_vec();
        out.extend_from_slice(&tag(log, n, plain));
        out
    }
    fn open(&self, log: &LogId, n: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        let (plain, t) = sealed.split_at_checked(sealed.len().checked_sub(32)?)?;
        (t == tag(log, n, plain)).then(|| plain.to_vec())
    }
    fn seal_local(&self, plain: &[u8]) -> Vec<u8> {
        self.seal(&[0xff; 16], 0, plain)
    }
    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.open(&[0xff; 16], 0, sealed)
    }
}
