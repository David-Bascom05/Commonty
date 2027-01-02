//! The open library, read by the window and changed by everything else. A
//! read is the library as it stands, held by nobody: a picture coming from a
//! slow box keeps no change waiting. A change is made on a copy of it (what
//! it does not change is shared, the caches too), storage's answers and all, and put in
//! place once it is made: until then every read has the library before it,
//! so a refresh from a slow box keeps no picture waiting either. Nor does it
//! keep a change waiting: it reads the boxes with nothing held.
use crate::library::{Note, INDEX, LATER};
use crate::{Blobs, Photos};
use commonty_photos_core::pack::Size;
use commonty_storage::{boxes, merged};
use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub struct Shared {
    // held only to copy or replace the Arc
    now: RwLock<Arc<Photos>>,
    changing: Mutex<()>,
    refreshing: Mutex<()>,
}

/// One change under way: the only one, put in place as it is let go.
pub struct Change<'a> {
    of: &'a Shared,
    // there until it is let go
    next: Option<Photos>,
    _one: MutexGuard<'a, ()>,
}

impl Shared {
    pub fn new(p: Photos) -> Shared { Shared { now: RwLock::new(Arc::new(p)), changing: Mutex::default(), refreshing: Mutex::default() } }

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
    /// seen, for the next refresh. Much to read comes in portions, each put in
    /// place and kept on the disk before the next is asked for.
    pub fn refresh(&self, b: &dyn Blobs) -> Result<(), String> {
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let read = Read { b, had: Mutex::default(), closed: AtomicBool::new(false), later: AtomicBool::new(false) };
        let mut tried = 0;
        loop {
            let held = (tried == TRIES).then(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            read.closed.store(held.is_some(), Relaxed);
            let before = self.read();
            let more = held.is_none() && read.portion(&before)?;
            let look = before.look().read(&read)?;
            let change = held.unwrap_or_else(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            if !Arc::ptr_eq(&before, &self.read()) { tried += 1; continue; }
            let mut next = before.as_ref().clone();
            next.turn += 1;
            let note = next.take(look).unwrap_or(false).then(|| next.note());
            *self.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next);
            // written down with no change kept waiting: a later note wins
            drop(change);
            note.map_or(Ok(()), Note::keep)?;
            if !more { return Ok(()); }
            tried = 0;
        }
    }
}

// how often a refresh reads what changes meanwhile left to read
const TRIES: usize = 2;
// how many entries and packs a refresh reads before it shows them, and how
// many of them at once
const PORTION: usize = 64;
const AT_ONCE: usize = 8;

// Storage, a listed file's bytes read once for as long as its stamp stays;
// `closed`, the boxes are asked for nothing more; `later`, for no entry or
// pack beyond the portion read
struct Read<'a> { b: &'a dyn Blobs, had: Mutex<BTreeMap<String, Had>>, closed: AtomicBool, later: AtomicBool }
struct Had { stamp: String, parts: BTreeMap<(u64, u64), Result<Vec<u8>, String>> }

impl Read<'_> {
    fn open(&self) -> Result<(), String> { if self.closed.load(Relaxed) { Err(LATER.into()) } else { Ok(()) } }
    fn once(&self, name: &str, part: (u64, u64), get: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
        let had = || self.had.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(got) = had().get(name).and_then(|h| h.parts.get(&part)) { return got.clone(); }
        self.open()?;
        if self.later.load(Relaxed) && (name.starts_with("photos/e/") || name.starts_with("photos/p/")) { return Err(LATER.into()); }
        let got = get();
        if let Some(h) = had().get_mut(name) { h.parts.insert(part, got.clone()); }
        got
    }

    // The next portion of what `lib` lacks, read side by side; whether there
    // is more. An error when none of it came and more is to come
    fn portion(&self, lib: &Photos) -> Result<bool, String> {
        self.later.store(false, Relaxed);
        if let Some(h) = self.had.lock().unwrap_or_else(|e| e.into_inner()).get_mut(INDEX) { h.parts.retain(|_, got| got.is_ok()); }
        let mut want = lib.wanted(self)?;
        {
            let had = self.had.lock().unwrap_or_else(|e| e.into_inner());
            want.retain(|n| had.get(n).is_none_or(|h| h.parts.is_empty()));
        }
        let more = want.len() > PORTION;
        want.truncate(PORTION);
        // what reads in the background does so from these threads too
        let behind = boxes::behind();
        let (next, came, why) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(String::new()));
        std::thread::scope(|s| for _ in 0..AT_ONCE.min(want.len()) { s.spawn(|| boxes::as_behind(behind, || while let Some(name) = want.get(next.fetch_add(1, Relaxed)) {
            let got = if name.starts_with("photos/p/") { Photos::pack_ids(self, name).map(|_| ()) } else { self.get(name).map(|_| ()) };
            match got {
                Ok(()) => { came.fetch_add(1, Relaxed); }
                Err(e) => *why.lock().unwrap_or_else(|e| e.into_inner()) = e,
            }
        })); });
        if more && came.into_inner() == 0 { return Err(format!("not read yet: {}", why.into_inner().unwrap_or_else(|e| e.into_inner()))); }
        self.later.store(more, Relaxed);
        Ok(more)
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
