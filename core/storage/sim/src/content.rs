//! A file's content is an id and a length. In fast mode its "bytes" are the
//! sixteen bytes that say so; in real mode they are that many bytes made
//! from the id.
use commonty_sim::Rng;
use commonty_storage_core::order::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Content {
    pub id: u64,
    pub len: u64,
    /// the simulator's own number for the file this save is: two saves of
    /// the same bytes are told apart by it, and only by the judge
    pub file: u64,
}

impl Content {
    pub fn token(self) -> Vec<u8> {
        let mut t = self.id.to_le_bytes().to_vec();
        t.extend(self.len.to_le_bytes());
        t.extend(self.file.to_le_bytes());
        t
    }
    pub fn of_token(t: &[u8]) -> Option<Content> {
        let part = |a: usize| Some(u64::from_le_bytes(t.get(a..a + 8)?.try_into().ok()?));
        Some(Content { id: part(0)?, len: part(8)?, file: part(16)? })
    }
    /// What the own index keeps: the bytes and, for the judge, the file
    pub fn hash(self) -> Hash {
        let mut h = [0; 32];
        h[..24].copy_from_slice(&self.token());
        h
    }
    /// What a space names a file's content by: its bytes alone
    pub fn bytes_hash(self) -> Hash {
        let mut h = self.hash();
        h[16..].fill(0);
        h
    }
    pub fn of_hash(h: &Hash) -> Option<Content> {
        Content::of_token(h)
    }
    /// The real bytes: the token first (so they are told apart and read
    /// back), then noise. Never under 24: real mode has no empty file
    pub fn bytes(self) -> Vec<u8> {
        let mut r = Rng(self.id);
        let mut out = self.token();
        while (out.len() as u64) < self.len {
            out.extend(r.next_u64().to_le_bytes());
        }
        out.truncate(self.len.max(24) as usize);
        out
    }
}
