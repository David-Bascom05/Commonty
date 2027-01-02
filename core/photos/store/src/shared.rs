//! The open library, read by the window and changed by everything else. A
//! read is the library as it stands, held by nobody: a picture coming from a
//! slow box keeps no change waiting. A change is made on a copy of the
//! records (the caches are shared), storage's answers and all, and put in
//! place once it is made: until then every read has the library before it,
//! so a refresh from a slow box keeps no picture waiting either. Nor does it
//! keep a change waiting: it reads the boxes with nothing held.
use crate::library::{pack_month, Freed, INDEX, LATER, NO_INDEX};
use crate::{Blobs, Photos};
use commonty_storage::boxes::quickly;
use commonty_storage::merged;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub struct Shared {
    // held only to copy or replace the Arc
    now: RwLock<Arc<Photos>>,
    changing: Mutex<()>,
    refreshing: Mutex<()>,
    // INDEX's stamp, and how many refreshes in a row it alone did not come for
    no_index: Mutex<(String, usize)>,
}

/// One change under way: the only one, put in place as it is let go.
pub struct Change<'a> {
    of: &'a Shared,
    // there until it is let go
    next: Option<Photos>,
    _one: MutexGuard<'a, ()>,
}

impl Shared {
    pub fn new(p: Photos) -> Shared { Shared { now: RwLock::new(Arc::new(p)), changing: Mutex::default(), refreshing: Mutex::default(), no_index: Mutex::default() } }

    pub fn read(&self) -> Arc<Photos> { self.now.read().unwrap_or_else(|e| e.into_inner()).clone() }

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
    /// place and kept on the disk before the next is asked for; what the quick
    /// tries do not bring comes last, one after another (`Read::portion`). An
    /// INDEX that does not come is an error, and asked for again by the next
    /// refresh; the library is read entry by entry only once INDEX alone, as
    /// it stands, did not come `INDEX_TRIES` times.
    pub fn refresh(&self, b: &dyn Blobs) -> Result<(), String> {
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = b.list(INDEX)?.pop().map_or_else(String::new, |(_, s)| s);
        let tries = || self.no_index.lock().unwrap_or_else(|e| e.into_inner());
        if tries().0 != stamp { *tries() = (stamp, 0); }
        let anyway = tries().1 >= INDEX_TRIES;
        let read = Read { b, anyway, had: Mutex::default(), behind: Mutex::default(), quick: AtomicBool::new(true), closed: AtomicBool::new(false), later: AtomicBool::new(false) };
        let mut tried = 0;
        loop {
            let held = (tried == TRIES).then(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            read.closed.store(held.is_some(), Relaxed);
            let before = self.read();
            let more = held.is_none() && match read.portion(&before) {
                // no box in reach, or the relay's requests used up, says nothing of INDEX
                Err(e) if e == NO_INDEX => { if read.answers(&before) { tries().1 += 1; } return Err(e); }
                more => more?,
            };
            if !anyway { tries().1 = 0; }
            let mut next = before.as_ref().clone();
            next.turn += 1;
            next.take_in(&read)?;
            let change = held.unwrap_or_else(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            if !Arc::ptr_eq(&before, &self.read()) { tried += 1; continue; }
            let next = Arc::new(next);
            *self.now.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
            // on the disk before the next change is, never over it
            next.save()?;
            drop(change);
            if !more { tries().1 = 0; return Ok(()); }
            tried = 0;
        }
    }

    /// `Photos::weekly`, the library read before it is held: what a device
    /// has yet to read (all of it, on a new one) keeps no change waiting. Only
    /// of a library read wholly: an original that only an unread entry refers
    /// to looks like nobody's. Otherwise nothing is done, and the pass stays due.
    pub fn weekly(&self, b: &dyn Blobs, now: i64) -> Result<Option<Freed>, String> {
        if !self.read().weekly_due(now) { return Ok(None); }
        let whole = |p: &Photos| if p.unread() > 0 { Err("some of the library could not be read, so nothing is freed".to_string()) } else { Ok(()) };
        self.refresh(b)?;
        whole(&self.read())?;
        let mut held = self.write();
        // what changed since, which is little
        held.refresh(b)?;
        whole(&held)?;
        held.weekly(b, now)
    }
}

// how many refreshes ask for INDEX before one asks for the entries, a request
// or two each
const INDEX_TRIES: usize = 6;
// how often a refresh reads what changes meanwhile left to read
const TRIES: usize = 2;
// how many entries a refresh reads before it shows them, how many into a
// library that has none yet, and how many of them at once
const PORTION: usize = 64;
const FIRST: usize = 8;
const AT_ONCE: usize = 8;

// Storage, a listed file's bytes read once for as long as its stamp stays;
// `closed`, the boxes are asked for nothing more; `later`, for no entry or
// pack beyond the portion read; `quick`, entries and packs by the quick tries
// alone, those that did not come so being `behind` the others; `anyway`, the
// entries without INDEX
pub(crate) struct Read<'a> { b: &'a dyn Blobs, anyway: bool, had: Mutex<BTreeMap<String, Had>>, behind: Mutex<BTreeSet<String>>, quick: AtomicBool, closed: AtomicBool, later: AtomicBool }
struct Had { stamp: String, parts: BTreeMap<(u64, u64), Result<Vec<u8>, String>> }

impl Read<'_> {
    fn open(&self) -> Result<(), String> { if self.closed.load(Relaxed) { Err(LATER.into()) } else { Ok(()) } }
    fn once(&self, name: &str, part: (u64, u64), get: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
        let had = || self.had.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(got) = had().get(name).and_then(|h| h.parts.get(&part)) { return got.clone(); }
        self.open()?;
        let many = name.starts_with("photos/e/") || name.starts_with("photos/p/");
        if many && (self.later.load(Relaxed) || self.behind().contains(name)) { return Err(LATER.into()); }
        let quick = many && self.quick.load(Relaxed);
        let got = quickly(quick, get);
        if quick && got.is_err() { self.behind().insert(name.to_string()); return got; }
        if let Some(h) = had().get_mut(name) { h.parts.insert(part, got.clone()); }
        got
    }

    // whether the boxes give anything: one entry that `lib` has not
    fn answers(&self, lib: &Photos) -> bool { lib.an_unread(self).is_some_and(|n| self.get(&n).is_ok()) }

    fn behind(&self) -> MutexGuard<'_, BTreeSet<String>> { self.behind.lock().unwrap_or_else(|e| e.into_inner()) }

    // the bytes of it that came already
    pub(crate) fn has(&self, name: &str) -> bool { self.had.lock().unwrap_or_else(|e| e.into_inner()).get(name).is_some_and(|h| h.parts.values().any(Result::is_ok)) }

    // The next portion of what `lib` lacks, read side by side, the newest
    // months first as far as the packs' tables tell (an entry's name says
    // nothing of its month); whether there is more. First each by the quick
    // tries, which hold nobody up; then those behind, one at a time, asked for
    // wherever they may be. An error when none of a portion came, nor two of
    // it the patient way, and more is to come
    fn portion(&self, lib: &Photos) -> Result<bool, String> {
        self.later.store(false, Relaxed);
        let mut want = lib.wanted(self, self.anyway)?;
        {
            let had = self.had.lock().unwrap_or_else(|e| e.into_inner());
            let behind = self.behind();
            want.retain(|n| behind.contains(n) || had.get(n).is_none_or(|h| h.parts.is_empty()));
        }
        self.quick.store(true, Relaxed);
        let (last, new): (Vec<String>, Vec<String>) = want.into_iter().partition(|n| self.behind().contains(n));
        if new.is_empty() && !last.is_empty() {
            let (_, left) = self.patiently(&last, FIRST);
            self.later.store(left, Relaxed);
            return Ok(left);
        }
        let want = new;
        let most = if lib.was_read() { PORTION } else { FIRST };
        let all = want.len();
        let (mut packs, mut entries): (Vec<String>, Vec<String>) = want.into_iter().partition(|n| n.starts_with("photos/p/"));
        let (came, why) = (AtomicUsize::new(0), Mutex::new(String::new()));
        let side_by_side = |names: &[String]| {
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| for _ in 0..AT_ONCE.min(names.len()) { s.spawn(|| while let Some(name) = names.get(next.fetch_add(1, Relaxed)) {
                let got = if name.starts_with("photos/p/") { Photos::pack_ids(self, name).map(|_| ()) } else { self.get(name).map(|_| ()) };
                match got {
                    Ok(()) => { came.fetch_add(1, Relaxed); }
                    Err(e) => *why.lock().unwrap_or_else(|e| e.into_inner()) = e,
                }
            }); });
        };
        if all > most {
            packs.sort_by_key(|n| Reverse(pack_month(n)));
            if !lib.was_read() {
                let newest = packs.first().and_then(|n| pack_month(n));
                packs.retain(|n| pack_month(n) == newest);
            }
            packs.truncate(if entries.is_empty() { most } else { AT_ONCE });
            side_by_side(&packs);
            let months = lib.months_told(self)?;
            entries.sort_by_key(|n| Reverse(n.get(9..73).and_then(|id| months.get(id))));
            entries.truncate(most);
            side_by_side(&entries);
        } else {
            packs.append(&mut entries);
            side_by_side(&packs);
        }
        let more = all > packs.len() + entries.len() || !self.behind().is_empty();
        if more && came.into_inner() == 0 {
            let tried: Vec<String> = packs.into_iter().chain(entries).collect();
            if self.patiently(&tried, 2).0 == 0 { return Err(format!("not read yet: {}", why.into_inner().unwrap_or_else(|e| e.into_inner()))); }
        }
        self.later.store(more, Relaxed);
        Ok(more)
    }
}

impl Read<'_> {
    // `most` of `names`, which were behind, read one after another; how many
    // came, and whether there are more
    fn patiently(&self, names: &[String], most: usize) -> (usize, bool) {
        self.quick.store(false, Relaxed);
        let came = names.iter().take(most).filter(|name| {
            self.behind().remove(*name);
            if name.starts_with("photos/p/") { Photos::pack_ids(self, name).is_ok() } else { self.get(name).is_ok() }
        }).count();
        self.quick.store(true, Relaxed);
        (came, !self.behind().is_empty())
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
