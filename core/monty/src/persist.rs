//! Keeping memory and corrections in the member's own space. The app gives a
//! `Store` over its sealed files; this crate only chooses the names and the
//! bytes. Nothing here is logged, and nothing is sent anywhere.
//!
//! Deleting a note rewrites the one file without it: the store writes
//! without history for these names (the app's storage decides), and "delete
//! all" leaves an empty list.

use crate::corrections::Corrections;
use crate::memory::Memory;
use std::collections::HashMap;
use std::sync::Mutex;

pub const MEMORY_FILE: &str = "monty/memory.json";
pub const CORRECTIONS_FILE: &str = "monty/corrections.json";

pub trait Store {
    /// None when there is no such file yet
    fn get(&self, name: &str) -> Option<Vec<u8>>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemStore(Mutex<HashMap<String, Vec<u8>>>);

impl Store for MemStore {
    fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(name).cloned()
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
}

/// A file that does not read back is an empty one: Monty starts fresh rather
/// than failing the member's day.
pub fn load_memory(s: &dyn Store) -> Memory {
    s.get(MEMORY_FILE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_memory(s: &dyn Store, m: &Memory) -> Result<(), String> {
    s.put(MEMORY_FILE, &serde_json::to_vec(m).map_err(|e| e.to_string())?)
}

pub fn load_corrections(s: &dyn Store) -> Corrections {
    s.get(CORRECTIONS_FILE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_corrections(s: &dyn Store, c: &Corrections) -> Result<(), String> {
    s.put(CORRECTIONS_FILE, &serde_json::to_vec(c).map_err(|e| e.to_string())?)
}
