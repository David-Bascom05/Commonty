//! A file's content is an id and a length. In fast mode its "bytes" are the
//! sixteen bytes that say so; in real mode they are that many bytes made
//! from the id.
use commonty_sim::Rng;
use commonty_storage_core::order::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Content {
    pub id: u64,
    pub len: u64,
}

impl Content {
    pub fn token(self) -> Vec<u8> {
        let mut t = self.id.to_le_bytes().to_vec();
        t.extend(self.len.to_le_bytes());
        t
    }
    pub fn of_token(t: &[u8]) -> Option<Content> {
        Some(Content { id: u64::from_le_bytes(t.get(..8)?.try_into().ok()?), len: u64::from_le_bytes(t.get(8..16)?.try_into().ok()?) })
    }
    pub fn hash(self) -> Hash {
        let mut h = [0; 32];
        h[..16].copy_from_slice(&self.token());
        h
    }
    pub fn of_hash(h: &Hash) -> Option<Content> {
        Content::of_token(h)
    }
    /// The real bytes: the token first (so they are told apart and read
    /// back), then noise. Never under 16: real mode has no empty file
    pub fn bytes(self) -> Vec<u8> {
        let mut r = Rng(self.id);
        let mut out = self.token();
        while (out.len() as u64) < self.len {
            out.extend(r.next_u64().to_le_bytes());
        }
        out.truncate(self.len.max(16) as usize);
        out
    }
}
