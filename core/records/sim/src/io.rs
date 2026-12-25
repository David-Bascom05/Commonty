//! The simulated disk and sealing.
use commonty_records::{Disk, LogId, Seal};

/// A disk whose unsynced tail a crash tears. With `fuse` set it dies after
/// that many more operations: what follows is lost, as when power goes in the
/// middle of a write or a clean-up.
#[derive(Clone, Debug, Default)]
pub struct MemDisk {
    pub data: Vec<u8>,
    pub synced: usize,
    pub fuse: Option<u32>,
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
        self.data.truncate(keep);
        self.synced = keep;
        self.fuse = None;
    }
}

impl Disk for MemDisk {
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
