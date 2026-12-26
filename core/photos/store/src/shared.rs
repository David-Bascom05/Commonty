//! The open library, read by the window and changed by everything else. A
//! read is the library as it stands, held by nobody: a picture coming from a
//! slow box keeps no change waiting. A change is made on a copy of it (what
//! it does not change is shared, the caches too), storage's answers and all, and put in
//! place once it is made: until then every read has the library before it,
//! so a refresh from a slow box keeps no picture waiting either. Nor does it
//! keep a change waiting: it reads the boxes with nothing held.
use crate::library::{Freed, Note, RawPicture, Ready, Why};
use crate::{Added, Blobs, Photos};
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
    emptying: Mutex<()>,
}

/// One change under way: the only one, put in place as it is let go.
pub struct Change<'a> {
    of: &'a Shared,
    // there until it is let go
    next: Option<Photos>,
    _one: MutexGuard<'a, ()>,
}

impl Shared {
    pub fn new(p: Photos) -> Shared { Shared { now: RwLock::new(Arc::new(p)), changing: Mutex::default(), refreshing: Mutex::default(), emptying: Mutex::default() } }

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
    /// seen, for the next refresh.
    pub fn refresh(&self, b: &dyn Blobs) -> Result<(), String> {
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let read = Read { b, had: Mutex::default(), closed: AtomicBool::new(false) };
        for tried in 0.. {
            let held = (tried == TRIES).then(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            read.closed.store(held.is_some(), Relaxed);
            let before = self.read();
            let look = before.look().read(&read)?;
            let change = held.unwrap_or_else(|| self.changing.lock().unwrap_or_else(|e| e.into_inner()));
            if !Arc::ptr_eq(&before, &self.read()) { continue; }
            let mut next = before.as_ref().clone();
            next.turn += 1;
            let note = next.take(look).unwrap_or(false).then(|| next.note());
            *self.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next);
            // written down with no change kept waiting: a later note wins
            drop(change);
            return note.map_or(Ok(()), Note::keep);
        }
        unreachable!("the last try is overtaken by nothing")
    }

    // `make`, a change that is made from more than the library: the files it
    // `reads` are read with nothing held, and it is made of those. What
    // changed meanwhile is read again first; what still changed after the last
    // of `tries` is not read any more, and `make` is told so by `Read`
    fn made_of<T>(&self, b: &dyn Blobs, tries: usize, reads: impl Fn(&Photos, &dyn Blobs) -> Result<Vec<String>, String>, make: impl FnOnce(&mut Photos, &Read) -> Result<T, String>) -> Result<T, String> {
        let read = Read { b, had: Mutex::default(), closed: AtomicBool::new(false) };
        for tried in 1.. {
            for name in read.listed(reads(&self.read(), b)?)? { let _ = read.get(&name); }
            let mut change = self.write();
            if tried < tries && !read.listed(reads(&change, b)?)?.iter().all(|n| read.asked(n)) { continue; }
            read.closed.store(true, Relaxed);
            return make(&mut change, &read);
        }
        unreachable!("the last try is made of what was read")
    }

    /// `Photos::finish`: sent, and the packs its tiles go into read, before
    /// the library is held.
    pub fn finish(&self, b: &dyn Blobs, ready: Vec<Ready>, now: i64) -> Result<Vec<Added>, String> {
        if ready.is_empty() { return Ok(Vec::new()); }
        if let Err(e) = b.sources_done() { return Ok(Photos::not_sent(&ready, &e)); }
        let months = Photos::commit_months(&ready);
        self.made_of(b, MADE_TRIES, |p, _| Ok(p.months_read(&months)), |p, b| p.commit(b, ready, now))
    }

    /// What `Photos::empty` was asked for, after each sync until all of it is
    /// gone: a photo leaves only if all that takes is read, else at a later
    /// sync. One that was put back or changed since the order stays, and shows
    /// again. How many left. `heard`: when the last sync that took in what the
    /// other devices wrote began, None if not known; one that took in nothing
    /// is none.
    pub fn emptied(&self, b: &dyn Blobs, heard: Option<i64>, now: i64) -> Result<usize, String> {
        // one at a time: what is ordered meanwhile waits for the next sync
        let Ok(_one) = self.emptying.try_lock() else { return Ok(0) };
        if self.read().order_ahead(now) { self.write().order_again(now)?; }
        if self.read().ordered(heard, now).is_empty() { return Ok(0); }
        self.refresh(b)?;
        let (mut gone, mut failed) = (0, None);
        for ids in self.read().ordered(heard, now).into_values() {
            // few at a time: a person's change waits for one lot at most
            for lot in ids.chunks(LOT) {
                let lot = lot.iter().copied().collect();
                let why = Why::Ordered(&lot);
                match self.made_of(b, PASS_TRIES, |p, _| Ok(p.purge_reads(now, &why)), |p, read| p.purge_read(read, now, &why, &|n| read.got(n))) {
                    Ok((n, _)) => gone += n,
                    // it keeps no other
                    Err(e) => failed = Some(e),
                }
            }
        }
        if self.read().order_stale() { self.write().order_kept()?; }
        failed.map_or(Ok(gone), Err)
    }

    // `Photos::purge` of those whose time is up; how many left, and how many
    // stay for want of a read
    fn purged(&self, b: &dyn Blobs, now: i64) -> Result<(usize, usize), String> {
        self.refresh(b)?;
        self.made_of(b, PASS_TRIES, |p, _| Ok(p.purge_reads(now, &Why::Due)), |p, read| {
            p.purge_read(read, now, &Why::Due, &|n| read.got(n))
        })
    }

    /// `Photos::weekly` the same way: an original is freed only if every
    /// record that may refer to it was read in this pass. A photo that
    /// changes all the while, or does not leave Trash, keeps no other.
    pub fn weekly(&self, b: &dyn Blobs, now: i64) -> Result<Option<Freed>, String> {
        if !self.read().weekly_due(now) { return Ok(None); }
        let (left_trash, stay) = self.purged(b, now)?;
        if stay > 0 { eprintln!("photos: {stay} stay in Trash until they can be read"); }
        let originals = self.made_of(b, PASS_TRIES, |p, b| p.gc_reads(b), |p, read| { let n = p.gc_read(read, now, &|n| read.was(n))?; p.weekly_done(now)?; Ok(n) })?;
        Ok(Some(Freed { left_trash, originals }))
    }

    /// `Photos::add_frame` the same way.
    pub fn add_frame(&self, b: &dyn Blobs, id: &[u8; 32], jpeg: &[u8]) -> Result<(), String> {
        let r = commonty_photos_render::make(jpeg)?;
        Photos::send_screens(b, id, &r)?;
        self.tiled(b, id, &r)
    }

    /// `Photos::add_raw` the same way.
    pub fn add_raw(&self, b: &dyn Blobs, id: &[u8; 32], p: &RawPicture, r: &commonty_photos_render::Renditions, now: i64) -> Result<(), String> {
        Photos::send_screens(b, id, r)?;
        self.write().raw_seen(b, id, p, r, now)?;
        self.tiled(b, id, r)
    }

    fn tiled(&self, b: &dyn Blobs, id: &[u8; 32], r: &commonty_photos_render::Renditions) -> Result<(), String> {
        self.made_of(b, MADE_TRIES, |p, _| Ok(p.month_now(id).map(|m| p.months_read(&[m])).unwrap_or_default()), |p, b| p.framed(b, id, r))
    }
}

// how often a refresh reads what changes meanwhile left to read
const TRIES: usize = 2;
// how often what a change is made of may be another by the time it is read
const MADE_TRIES: usize = 20;
// and of a pass that can leave what changes for the next one
const PASS_TRIES: usize = 3;
// how many photos leave Trash with the library held once
const LOT: usize = 50;

// Storage, a listed file's bytes read once for as long as its stamp stays;
// `closed`, the boxes are asked for nothing more
struct Read<'a> { b: &'a dyn Blobs, had: Mutex<BTreeMap<String, Had>>, closed: AtomicBool }
struct Had { stamp: Option<String>, parts: BTreeMap<(u64, u64), Result<Vec<u8>, String>>, was: Option<Vec<u8>> }
const WHOLE: (u64, u64) = (0, u64::MAX);

impl Read<'_> {
    fn whole<T>(&self, name: &str, of: impl FnOnce(&Had) -> Option<T>) -> Option<T> { self.had.lock().unwrap_or_else(|e| e.into_inner()).get(name).and_then(of) }
    // of a file as it is now: asked for, whatever came; and there
    fn asked(&self, name: &str) -> bool { self.whole(name, |h| h.parts.get(&WHOLE).map(|_| ())).is_some() }
    fn got(&self, name: &str) -> bool { self.whole(name, |h| h.parts.get(&WHOLE)?.as_ref().ok().map(|_| ())).is_some() }
    // as last read here, though it may have changed since
    fn was(&self, name: &str) -> Option<Vec<u8>> { self.whole(name, |h| h.parts.get(&WHOLE).and_then(|p| p.as_ref().ok()).or(h.was.as_ref()).cloned()) }
    // those of them that are in storage, their stamps noted
    fn listed(&self, names: Vec<String>) -> Result<Vec<String>, String> {
        let want: BTreeSet<String> = names.into_iter().collect();
        if want.is_empty() { return Ok(Vec::new()); }
        let there: Vec<(String, String)> = self.b.list("photos/")?.into_iter().filter(|(n, _)| want.contains(n)).collect();
        self.note(&there);
        Ok(there.into_iter().map(|(n, _)| n).collect())
    }
    fn note(&self, listed: &[(String, String)]) {
        let mut had = self.had.lock().unwrap_or_else(|e| e.into_inner());
        for (name, stamp) in listed {
            if had.get(name).is_some_and(|h| h.stamp.as_ref().is_none_or(|s| s == stamp)) { continue; }
            let was = had.remove(name).and_then(|mut h| h.parts.remove(&WHOLE).and_then(Result::ok).or(h.was));
            had.insert(name.clone(), Had { stamp: Some(stamp.clone()), parts: BTreeMap::new(), was });
        }
    }
    // written through here: read back as that, whatever its stamp is now
    fn wrote(&self, name: &str, bytes: Option<&[u8]>) {
        let mut had = self.had.lock().unwrap_or_else(|e| e.into_inner());
        match bytes {
            Some(b) => { had.insert(name.into(), Had { stamp: None, parts: [(WHOLE, Ok(b.to_vec()))].into(), was: None }); }
            None => { had.remove(name); }
        }
    }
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
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.once(name, WHOLE, || self.b.get(name)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        // a part of one read whole
        let part = self.whole(name, |h| {
            let all = h.parts.get(&WHOLE)?.as_ref().ok()?;
            let at = |n: u64| usize::try_from(n).unwrap_or(usize::MAX).min(all.len());
            Some(all[at(offset)..at(offset.saturating_add(len))].to_vec())
        });
        if let Some(part) = part { return Ok(part); }
        self.once(name, (offset, len), || self.b.get_range(name, offset, len))
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let listed = self.b.list(prefix)?;
        self.note(&listed);
        Ok(listed)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.b.put(name, bytes)?; self.wrote(name, Some(bytes)); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.b.delete(name)?; self.wrote(name, None); Ok(()) }
    fn delete_if(&self, name: &str, stamp: &str) -> Result<bool, String> { let gone = self.b.delete_if(name, stamp)?; if gone { self.wrote(name, None); } Ok(gone) }
    fn coming(&self, prefix: &str) -> bool { self.b.coming(prefix) }
    fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> { let stamp = self.b.put_stamped(name, bytes)?; self.wrote(name, Some(bytes)); Ok(stamp) }
    fn change(&self, name: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> { self.b.change(name, join, seen, before, mine) }
    fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.b.update_here(name, join, change) }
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
