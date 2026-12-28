//! Keeping memory and corrections in the member's own space. The app gives a
//! `Store` over its sealed files; this crate only chooses the names and the
//! bytes. Nothing here is logged, and nothing is sent anywhere.
//!
//! Three rules (the storage audit):
//! - a file that cannot be read is never "empty": loading says so, and
//!   saving refuses to write over what it could not read;
//! - two devices' copies, and the conflict copies sync leaves, are merged,
//!   never one dropped (`Memory::merge`, `Corrections::merge`);
//! - saving merges with what is there, then writes, so a stale device cannot
//!   erase a newer one; what is only on another device is joined later.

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

/// Two copies of a file as one, whichever way round; none if one of them is
/// not that file. What both came from is not needed: each says by itself what
/// was added, changed and taken away when
pub type Join = fn(Option<&[u8]>, &[u8], &[u8]) -> Option<Vec<u8>>;

/// How the file `name` is joined
pub fn join_of(name: &str) -> Option<Join> {
    match name {
        MEMORY_FILE => Some(|_, a, b| joined(a, b, Memory::merge)),
        CORRECTIONS_FILE => Some(|_, a, b| joined(a, b, Corrections::merge)),
        _ => None,
    }
}

fn joined<T: serde::de::DeserializeOwned + serde::Serialize>(a: &[u8], b: &[u8], merge: fn(&T, &T) -> T) -> Option<Vec<u8>> {
    let (a, b) = (serde_json::from_slice(a).ok()?, serde_json::from_slice(b).ok()?);
    serde_json::to_vec(&merge(&a, &b)).ok()
}

pub trait Store {
    /// Ok(None): there is no such file yet. Err: it could not be read.
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// `bytes` joined with what is stored, and written. What is only elsewhere
    /// may be joined later; what does not read is an error, and nothing is
    /// written. The file as it now is
    fn join_in(&self, name: &str, join: Join, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut all = bytes.to_vec();
        for b in self.get(name)?.into_iter().chain(self.conflict_copies(name)?) {
            all = join(None, &b, &all).ok_or_else(|| format!("{name} does not read"))?;
        }
        self.put(name, &all)?;
        Ok(all)
    }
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

/// Merges `m` with what is stored, then writes (`Store::join_in`). Refuses
/// (and writes nothing) if what is stored is not a memory. Returns what was
/// written, so the caller carries on with the merged memory.
pub fn save_memory(s: &dyn Store, m: &Memory) -> Result<Memory, String> {
    save(s, MEMORY_FILE, m)
}

pub fn load_corrections(s: &dyn Store) -> Result<Corrections, LoadError> {
    Ok(read_all::<Corrections>(s, CORRECTIONS_FILE)?.into_iter().reduce(|a, b| a.merge(&b)).unwrap_or_default())
}

pub fn save_corrections(s: &dyn Store, c: &Corrections) -> Result<Corrections, String> {
    save(s, CORRECTIONS_FILE, c)
}

fn save<T: serde::de::DeserializeOwned + serde::Serialize>(s: &dyn Store, name: &str, mine: &T) -> Result<T, String> {
    let join = join_of(name).ok_or("not one of Monty's files")?;
    let bytes = serde_json::to_vec(mine).map_err(|e| e.to_string())?;
    let now = s.join_in(name, join, &bytes).map_err(|e| format!("not saved: {e}"))?;
    serde_json::from_slice(&now).map_err(|e| e.to_string())
}
