//! Keeping memory and corrections in the member's own space. The app gives a
//! `Store` over its sealed files; this crate only chooses the names and the
//! bytes. Nothing here is logged, and nothing is sent anywhere.
//!
//! Three rules (the storage audit):
//! - a file that cannot be read is never "empty": loading says so, and
//!   saving refuses to write over what it could not read;
//! - two devices' copies, and the conflict copies sync leaves, are merged,
//!   never one dropped (`Memory::merge`, `Corrections::merge`);
//! - saving reads what is there, merges, then writes, so a stale device
//!   cannot erase a newer one.

use crate::corrections::Corrections;
use crate::memory::Memory;
use std::collections::HashMap;
use std::sync::Mutex;

pub const MEMORY_FILE: &str = "monty/memory.json";
pub const CORRECTIONS_FILE: &str = "monty/corrections.json";

#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// the store could not read it (a box is away, the device is locked)
    Unreadable(String),
    /// it was read but is not what this version writes
    Corrupt(String),
}

pub trait Store {
    /// Ok(None): there is no such file yet. Err: it could not be read.
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// The copies sync kept beside `name` when two devices wrote it at once.
    fn conflict_copies(&self, _name: &str) -> Result<Vec<Vec<u8>>, String> {
        Ok(vec![])
    }
}

#[derive(Default)]
pub struct MemStore {
    files: Mutex<HashMap<String, Vec<u8>>>,
    conflicts: Mutex<HashMap<String, Vec<Vec<u8>>>>,
}

impl MemStore {
    /// Sync's conflict copy of a file, for tests.
    pub fn add_conflict(&self, name: &str, bytes: &[u8]) {
        self.conflicts.lock().unwrap().entry(name.to_string()).or_default().push(bytes.to_vec());
    }
}

impl Store for MemStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.files.lock().unwrap().get(name).cloned())
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.lock().unwrap().insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn conflict_copies(&self, name: &str) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.conflicts.lock().unwrap().get(name).cloned().unwrap_or_default())
    }
}

/// All the copies of one file: the file and its conflict copies, each parsed.
/// Any one that cannot be read or parsed is an error, never skipped.
fn read_all<T: serde::de::DeserializeOwned>(s: &dyn Store, name: &str) -> Result<Vec<T>, LoadError> {
    let mut out = vec![];
    let main = s.get(name).map_err(LoadError::Unreadable)?;
    let copies = s.conflict_copies(name).map_err(LoadError::Unreadable)?;
    for b in main.into_iter().chain(copies) {
        out.push(serde_json::from_slice(&b).map_err(|e| LoadError::Corrupt(format!("{name}: {e}")))?);
    }
    Ok(out)
}

/// No file at all is the empty memory (on, no notes); a file that is there
/// and cannot be read is an error.
pub fn load_memory(s: &dyn Store) -> Result<Memory, LoadError> {
    Ok(read_all::<Memory>(s, MEMORY_FILE)?.into_iter().reduce(|a, b| a.merge(&b)).unwrap_or_default())
}

/// Merges `m` with what is stored, then writes. Refuses (and writes nothing)
/// if what is stored cannot be read. Returns what was written, so the
/// caller carries on with the merged memory.
pub fn save_memory(s: &dyn Store, m: &Memory) -> Result<Memory, String> {
    let stored = load_memory(s).map_err(|e| format!("not saved: {e:?}"))?;
    let merged = stored.merge(m);
    s.put(MEMORY_FILE, &serde_json::to_vec(&merged).map_err(|e| e.to_string())?)?;
    Ok(merged)
}

pub fn load_corrections(s: &dyn Store) -> Result<Corrections, LoadError> {
    Ok(read_all::<Corrections>(s, CORRECTIONS_FILE)?.into_iter().reduce(|a, b| a.merge(&b)).unwrap_or_default())
}

pub fn save_corrections(s: &dyn Store, c: &Corrections) -> Result<Corrections, String> {
    let stored = load_corrections(s).map_err(|e| format!("not saved: {e:?}"))?;
    let merged = stored.merge(c);
    s.put(CORRECTIONS_FILE, &serde_json::to_vec(&merged).map_err(|e| e.to_string())?)?;
    Ok(merged)
}
