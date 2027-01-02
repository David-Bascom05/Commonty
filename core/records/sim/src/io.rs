//! The simulated disk and sealing.
use commonty_records::{Disk, Hash, LogId, PageStore, Seal};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// What is to go wrong with a disk, counted over every operation on the
/// journal and on the pages
#[derive(Clone, Copy, Default)]
struct Fate {
    /// dies after that many more: what follows is lost, as when power goes in
    /// the middle of a write or a clean-up
    fuse: Option<u32>,
    /// after that many more, one fails; or all do from there, as on a full disk
    fails: Option<(u32, bool)>,
}

enum Turn {
    Done,
    Dead,
    Fails,
}

impl Fate {
    fn turn(&mut self) -> Turn {
        match &mut self.fuse {
            Some(0) => return Turn::Dead,
            Some(n) => *n -= 1,
            None => {}
        }
        self.read()
    }

    /// Reading changes nothing, so nothing dies of it
    fn read(&mut self) -> Turn {
        match &mut self.fails {
            Some((0, on)) => {
                if !*on {
                    self.fails = None;
                }
                Turn::Fails
            }
            Some((n, _)) => {
                *n -= 1;
                Turn::Done
            }
            None => Turn::Done,
        }
    }
}

fn failed() -> std::io::Error {
    std::io::Error::other("the disk failed")
}

/// A disk whose unsynced tail a crash tears
#[derive(Default)]
pub struct MemDisk {
    pub pages: Arc<SimPages>,
    pub data: Vec<u8>,
    pub synced: usize,
}

/// A copy of the folder has pages of its own
impl Clone for MemDisk {
    fn clone(&self) -> MemDisk {
        MemDisk { pages: Arc::new(self.pages.copy()), data: self.data.clone(), synced: self.synced }
    }
}

impl MemDisk {
    /// Dies after `n` more operations
    pub fn dies_after(&self, n: u32) {
        self.pages.held().fate.fuse = Some(n);
    }
    /// After `n` more operations one fails, or all from there on
    pub fn fails_after(&self, n: u32, on: bool) {
        self.pages.held().fate.fails = Some((n, on));
    }
    /// Nothing goes wrong any more, and the store is to be opened again, which
    /// writes anew what a failed sync left in doubt
    pub fn mend(&self) {
        let mut held = self.pages.held();
        held.fate = Fate::default();
        let late = std::mem::take(&mut held.late);
        held.unsynced.extend(late);
    }
    /// Writes a small file beside the journal, as a store's notes are; false if
    /// the disk did not take it
    pub fn notes(&self) -> bool {
        !matches!(self.pages.held().fate.turn(), Turn::Fails)
    }
    pub fn died(&self) -> bool {
        self.pages.held().fate.fuse == Some(0)
    }
    /// What is left after a crash: all that was synced, and `torn` bytes more
    pub fn crash(&mut self, torn: u64) {
        let extra = (self.data.len() - self.synced) as u64;
        let keep = self.synced + (torn % (extra + 1)) as usize;
        self.pages.crash(torn);
        self.data.truncate(keep);
        self.synced = keep;
    }
}

/// Pages as a disk holds them: of what was not synced a crash leaves any part
#[derive(Default)]
pub struct SimPages(Mutex<Written>);

#[derive(Clone, Default)]
struct Written {
    pages: BTreeMap<Hash, Vec<u8>>,
    /// those not yet synced
    unsynced: BTreeSet<Hash>,
    /// put after the disk died, or lost by a sync that failed: the one that
    /// died reads them back, no one else
    late: BTreeSet<Hash>,
    fate: Fate,
}

impl SimPages {
    fn held(&self) -> std::sync::MutexGuard<'_, Written> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn crash(&self, torn: u64) {
        let mut held = self.held();
        held.fate = Fate::default();
        let (unsynced, late) = (std::mem::take(&mut held.unsynced), std::mem::take(&mut held.late));
        // a third of the time none is left, else some
        held.pages.retain(|name, _| !late.contains(name) && (!unsynced.contains(name) || (torn % 3 != 0 && u64::from(name[0]) & (torn >> 8) & 3 != 0)));
    }

    /// A copy of its own, for a copy of the disk
    pub fn copy(&self) -> SimPages {
        SimPages(Mutex::new(self.held().clone()))
    }
}

impl PageStore for SimPages {
    fn get(&self, name: &Hash) -> std::io::Result<Option<Vec<u8>>> {
        let mut held = self.held();
        match held.fate.read() {
            Turn::Fails => Err(failed()),
            _ => Ok(held.pages.get(name).cloned()),
        }
    }
    fn put(&self, name: &Hash, bytes: &[u8]) -> std::io::Result<()> {
        let mut held = self.held();
        if held.pages.get(name).is_some_and(|p| p == bytes) {
            return Ok(());
        }
        match held.fate.turn() {
            Turn::Done => {
                held.pages.insert(*name, bytes.to_vec());
                held.unsynced.insert(*name);
                Ok(())
            }
            Turn::Dead => {
                held.pages.insert(*name, bytes.to_vec());
                held.late.insert(*name);
                Ok(())
            }
            Turn::Fails => Err(failed()),
        }
    }
    fn sync(&self) -> std::io::Result<()> {
        let mut held = self.held();
        match held.fate.turn() {
            Turn::Done => held.unsynced.clear(),
            Turn::Dead => {}
            // what it was to keep never arrives, though it is read back and
            // the next sync is called done
            Turn::Fails => {
                let lost = std::mem::take(&mut held.unsynced);
                held.late.extend(lost);
                return Err(failed());
            }
        }
        Ok(())
    }
    fn len(&self) -> u64 {
        self.held().pages.values().map(|p| p.len() as u64).sum()
    }
    fn retain(&self, keep: &dyn Fn(&Hash) -> bool) -> std::io::Result<()> {
        let mut held = self.held();
        match held.fate.turn() {
            // written to the side, synced and put in place of the old
            Turn::Done => {
                held.pages.retain(|name, _| keep(name));
                held.unsynced.clear();
            }
            Turn::Dead => {}
            Turn::Fails => return Err(failed()),
        }
        Ok(())
    }
}

impl Disk for MemDisk {
    fn pages(&self) -> Arc<dyn PageStore> {
        self.pages.clone()
    }
    // a dead process hears nothing back, so a dead disk says nothing either
    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let turn = self.pages.held().fate.turn();
        match turn {
            Turn::Done => self.data.extend_from_slice(bytes),
            Turn::Dead => {}
            Turn::Fails => {
                self.data.extend_from_slice(&bytes[..bytes.len() / 2]);
                return Err(failed());
            }
        }
        Ok(())
    }
    fn sync(&mut self) -> std::io::Result<()> {
        let turn = self.pages.held().fate.turn();
        match turn {
            Turn::Done => self.synced = self.data.len(),
            Turn::Dead => {}
            Turn::Fails => return Err(failed()),
        }
        Ok(())
    }
    fn read(&self) -> std::io::Result<Vec<u8>> {
        Ok(self.data.clone())
    }
    fn replace(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let turn = self.pages.held().fate.turn();
        match turn {
            Turn::Done => {
                self.data = bytes.to_vec();
                self.synced = bytes.len();
            }
            Turn::Dead => {}
            Turn::Fails => return Err(failed()),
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
