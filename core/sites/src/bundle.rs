//! A deployment's bytes as one file, so that a site of thousands of small
//! files is one object in storage. Each chunk is there once; its `key` in the
//! deployment is where it starts.

use commonty_buckets::public::{Chunk, Chunks};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Writes a bundle: give [`Writer::put`] to `Pack::add` as its store.
pub struct Writer<W: Write> {
    to: W,
    at: u64,
    there: HashMap<[u8; 32], u64>,
}

impl<W: Write> Writer<W> {
    pub fn new(to: W) -> Writer<W> {
        Writer::after(0, to)
    }

    /// For a file that already holds `at` bytes.
    pub fn after(at: u64, to: W) -> Writer<W> {
        Writer { to, at, there: HashMap::new() }
    }

    pub fn put(&mut self, bytes: &[u8]) -> Result<String, String> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        if let Some(at) = self.there.get(&hash) {
            return Ok(at.to_string());
        }
        self.to.write_all(bytes).map_err(|e| e.to_string())?;
        let at = self.at;
        self.there.insert(hash, at);
        self.at += bytes.len() as u64;
        Ok(at.to_string())
    }

    pub fn finish(mut self) -> Result<W, String> {
        self.to.flush().map_err(|e| e.to_string())?;
        Ok(self.to)
    }
}

/// Where a chunk starts in its deployment's bundle, by its `key`.
pub fn starts(chunk: &Chunk) -> Option<u64> {
    chunk.key.rsplit('/').next()?.parse().ok()
}

/// Chunks read from one bundle on disk. Whoever sends them checks them.
pub struct Bundle(Mutex<File>);

impl Bundle {
    pub fn open(path: &Path) -> std::io::Result<Bundle> {
        Ok(Bundle(Mutex::new(File::open(path)?)))
    }
}

impl Chunks for Bundle {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        let at = starts(chunk)?;
        let mut f = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut bytes = Vec::new();
        (&mut *f).take(chunk.len).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }
}
