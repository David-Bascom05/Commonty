//! The open library, read by the window and changed by everything else. A
//! read is the library as it stands, held by nobody: a picture coming from a
//! slow box keeps no change waiting. A change is made on a copy of it (what
//! it does not change is shared, the caches too), storage's answers and all, and put in
//! place once it is made: until then every read has the library before it,
//! so a refresh from a slow box keeps no picture waiting either. Nor does it
//! keep a change waiting: it reads the boxes with nothing held.
use crate::{Blobs, Photos};
use commonty_photos_core::pack::Size;
use commonty_storage::merged;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub struct Shared {
    // held only to copy or replace the Arc
    now: RwLock<Arc<Photos>>,
    changing: Mutex<()>,
    refreshing: Mutex<()>,
    // while a refresh has much to read: how many entries are read, of how many
    reading: Mutex<Option<(usize, usize)>>,
    // a refresh came to its end with everything read
    whole: AtomicBool,
}

/// One change under way: the only one, put in place as it is let go.
pub struct Change<'a> {
    of: &'a Shared,
    // there until it is let go
    next: Option<Photos>,
    _one: MutexGuard<'a, ()>,
}

impl Shared {
    pub fn new(p: Photos) -> Shared { Shared { now: RwLock::new(Arc::new(p)), changing: Mutex::default(), refreshing: Mutex::default(), reading: Mutex::default(), whole: AtomicBool::new(false) } }

    /// Whether this device has the library: something of it was read from
    /// storage, or all was asked for and there is nothing.
    pub fn known(&self) -> bool { self.whole.load(Relaxed) || self.read().was_read() }

    /// How far a refresh is that reads the library for the first time here, or
    /// more than `ROUND` entries of it: entries read, and all it reads.
    pub fn reading(&self) -> Option<(usize, usize)> { *self.reading.lock().unwrap_or_else(|e| e.into_inner()) }

    pub fn read(&self) -> Arc<Photos> { self.now.read().unwrap_or_else(|e| e.into_inner()).clone() }

    /// `Photos::image` of the library as it stands. A change under way can
    /// have put a tile in another pack already and not be in place yet: a tile
    /// not found where it was waits for that change, and is looked for once
    /// more. One that never was in a pack is answered at once.
    pub fn image(&self, b: &dyn Blobs, size: Size, id: &[u8; 32], open: bool) -> Result<Vec<u8>, String> {
        let before = self.read();
        let got = before.image(b, size, id, open);
        if got.is_ok() || before.get(id, open).is_none() || !before.packed(size, id) { return got; }
        drop(self.changing.lock());
        let now = self.read();
        if Arc::ptr_eq(&before, &now) { got } else { now.image(b, size, id, open) }
    }

    /// Waits for the change under way, never for a read.
    pub fn write(&self) -> Change<'_> {
        let one = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.read().as_ref().clone();
        next.turn += 1;
        Change { of: self, next: Some(next), _one: one }
    }

    /// `Photos::refresh` on a copy, no change kept waiting while the boxes
    /// answer. One made meanwhile stays: the copy is made again from it, and
    /// what was read of the boxes is not read twice. Overtaken `TRIES` times
    /// (an import changes the library every second), it is made of what was
    /// read by then, the change waiting for no box; the rest stays as last
    /// seen, for the next refresh. Much to read comes in rounds, each in place
    /// as it is read, so a library new to this device is shown as it comes.
    pub fn refresh(&self, b: &dyn Blobs) -> Result<(), String> {
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let read = Read { b, had: Mutex::default(), closed: AtomicBool::new(false) };
        let said = Said(&self.reading);
        // read by now, and at the last time the record was written down
        let (mut done, mut kept) = (0, 0);
        let (mut tried, mut failed, mut written) = (0, BTreeSet::new(), Ok(()));
        loop {
            let held = (tried == TRIES).then(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            read.closed.store(held.is_some(), Relaxed);
            let before = self.read();
            let look = before.look().at_most(ROUND, failed.clone()).read(&read)?;
            let change = held.unwrap_or_else(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            if !Arc::ptr_eq(&before, &self.read()) { tried += 1; continue; }
            tried = 0;
            let left = look.left();
            failed = look.failed();
            let mut next = before.as_ref().clone();
            next.turn += 1;
            let new = next.take(look).unwrap_or(false);
            done += if left > 0 { ROUND } else { 0 };
            // a round between is written down each time as much again is read:
            // a stop loses no more than that, and the record is not written
            // for every round
            let keep = new && (left == 0 || done >= 2 * kept);
            if keep { kept = done; }
            let note = (keep || (left == 0 && kept < done)).then(|| next.note());
            *self.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next);
            // written down with no change kept waiting: a later note wins
            drop(change);
            // a disk that takes it not keeps nothing from being shown
            if let Some(n) = note { written = n.keep(); }
            if left == 0 { if failed.is_empty() { self.whole.store(true, Relaxed); } return written; }
            said.say(done, done + left);
        }
    }
}

// how often a refresh reads what changes meanwhile left to read
const TRIES: usize = 2;
// the entries read before they are shown
const ROUND: usize = 256;

// how far a refresh is, said until it ends, however it ends
struct Said<'a>(&'a Mutex<Option<(usize, usize)>>);
impl Said<'_> {
    fn say(&self, done: usize, of: usize) { *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((done, of)); }
}
impl Drop for Said<'_> {
    fn drop(&mut self) { *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None; }
}

// Storage, a listed file's bytes read once for as long as its stamp stays;
// `closed`, the boxes are asked for nothing more
struct Read<'a> { b: &'a dyn Blobs, had: Mutex<BTreeMap<String, Had>>, closed: AtomicBool }
struct Had { stamp: String, parts: BTreeMap<(u64, u64), Result<Vec<u8>, String>> }

impl Read<'_> {
    fn open(&self) -> Result<(), String> { if self.closed.load(Relaxed) { Err("left for the next refresh".into()) } else { Ok(()) } }
    fn once(&self, name: &str, part: (u64, u64), get: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
        let had = || self.had.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(got) = had().get(name).and_then(|h| h.parts.get(&part)) { return got.clone(); }
        self.open()?;
        let got = get();
        if let Some(h) = had().get_mut(name) { h.parts.insert(part, got.clone()); }
        got
    }
}

impl Blobs for Read<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.once(name, (0, u64::MAX), || self.b.get(name)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.once(name, (offset, len), || self.b.get_range(name, offset, len)) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let listed = self.b.list(prefix)?;
        let mut had = self.had.lock().unwrap_or_else(|e| e.into_inner());
        for (name, stamp) in &listed {
            if had.get(name).is_none_or(|h| h.stamp != *stamp) { had.insert(name.clone(), Had { stamp: stamp.clone(), parts: BTreeMap::new() }); }
        }
        Ok(listed)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.b.put(name, bytes) }
    fn delete(&self, name: &str) -> Result<(), String> { self.b.delete(name) }
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.open()?; self.b.update(name, join, change) }
    fn age(&self) -> Option<i64> { self.b.age() }
}

impl Deref for Change<'_> {
    type Target = Photos;
    fn deref(&self) -> &Photos { self.next.as_ref().expect("a change is held until it is let go") }
}
impl DerefMut for Change<'_> {
    fn deref_mut(&mut self) -> &mut Photos { self.next.as_mut().expect("a change is held until it is let go") }
}
impl Drop for Change<'_> {
    fn drop(&mut self) {
        // one that failed halfway in a panic is nobody's library
        if std::thread::panicking() { return; }
        if let Some(next) = self.next.take() { *self.of.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next); }
    }
}
