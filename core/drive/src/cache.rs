//! What a device keeps of the drive (files-drive.md, The cache, eviction
//! and pinning): files opened lately within the budget ("Keep recently
//! opened files"), least recently opened going first, and what the person
//! pinned ("Keep on this device"), outside the budget. Never evicted: a
//! pinned file, one with a change not yet Stored, one open now. The lock
//! is not the budget: on Windows and macOS it takes every kept file off the
//! disk, pinned ones too, and the pinned come back from their sealed copies
//! at the unlock (Locked). Pins are this device's alone, kept sealed by the
//! app (`Pins`).
use crate::names::System;
use crate::tree::{Id, Kind, Tree};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MB: u64 = 1 << 20;
/// The budget's default: 5 GB or a tenth of the disk, whichever is smaller
pub const DEFAULT_MOST: u64 = 5000 * MB;

pub fn default_budget(disk_total: u64) -> u64 {
    DEFAULT_MOST.min(disk_total / 10)
}

/// The disk the cache is on: free and total bytes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub free: u64,
    pub total: u64,
}

impl Room {
    // under a tenth free, eviction starts; a pin may not take the disk under it
    fn floor(&self) -> u64 {
        self.total / 10
    }
    fn low(&self) -> bool {
        self.free < self.floor()
    }
}

/// The pins, as kept sealed: each pinned file, and each pinned folder,
/// which pins what arrives in it later too
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pins {
    pub files: BTreeSet<Id>,
    pub folders: BTreeSet<Id>,
}

/// A pin that does not fit: how much is pinned and how much room is left
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoRoom {
    pub pinned: u64,
    pub free: u64,
    pub needed: u64,
}

impl std::fmt::Display for NoRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Not enough room: {} kept, {} free", words(self.pinned), words(self.free))
    }
}

/// Bytes as the app shows sizes
pub fn words(b: u64) -> String {
    if b >= 1000 * MB {
        format!("{:.1} GB", b as f64 / (1000 * MB) as f64)
    } else {
        format!("{} MB", b.div_ceil(MB))
    }
}

#[derive(Clone, Debug)]
struct Kept {
    size: u64,
    last: u64,
    open: u32,
    // a change here not yet committed and Stored on the boxes
    unsaved: bool,
}

/// What the lock does to the kept files (Windows and macOS; Linux and
/// Android keep only sealed chunks, so nothing)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockPlan {
    /// changed files sealed into the staging first
    pub seal_first: Vec<Id>,
    /// every kept file taken off the disk, pinned ones too
    pub dehydrate: Vec<Id>,
    /// open now: taken off once closed (tried again every 10 seconds)
    pub still_open: Vec<Id>,
    /// put back at the unlock from their sealed copies, with no download
    pub restore: Vec<Id>,
}

/// After a new tree: pinned files to fetch (new in a pinned folder), and
/// kept files no longer in it (deleted, or a grant taken back) to take off
/// at once, pinned or not
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrived {
    pub fetch: Vec<Id>,
    pub drop: Vec<Id>,
}

#[derive(Clone, Debug, Default)]
pub struct Cache {
    budget: u64,
    pins: Pins,
    kept: BTreeMap<Id, Kept>,
    tick: u64,
    locked: bool,
    // what other caches sharing the budget hold now (Photos, Movies, the map)
    others: u64,
}

impl Cache {
    pub fn new(budget: u64, pins: Pins) -> Cache {
        Cache { budget, pins, ..Default::default() }
    }
    pub fn budget(&self) -> u64 {
        self.budget
    }
    pub fn set_budget(&mut self, b: u64) {
        self.budget = b;
    }
    /// The budget shared with other caches: what they hold now comes off
    /// the drive's share; pinned files count against neither
    pub fn set_others(&mut self, bytes: u64) {
        self.others = bytes;
    }
    /// What the drive's recent files may take now
    pub fn share(&self) -> u64 {
        self.budget.saturating_sub(self.others)
    }
    pub fn pins(&self) -> &Pins {
        &self.pins
    }
    pub fn pinned(&self, id: &Id) -> bool {
        self.pins.files.contains(id) || self.pins.folders.contains(id)
    }
    pub fn is_kept(&self, id: &Id) -> bool {
        self.kept.contains_key(id)
    }
    pub fn is_open(&self, id: &Id) -> bool {
        self.kept.get(id).is_some_and(|k| k.open > 0)
    }
    pub fn is_unsaved(&self, id: &Id) -> bool {
        self.kept.get(id).is_some_and(|k| k.unsaved)
    }
    /// What is kept: each file, its size and whether it is pinned
    pub fn kept(&self) -> Vec<(Id, u64, bool)> {
        let mut v: Vec<_> = self.kept.iter().map(|(id, k)| (id.clone(), k.size, self.pins.files.contains(id))).collect();
        v.sort();
        v
    }
    pub fn kept_bytes(&self) -> u64 {
        self.kept.values().map(|k| k.size).sum()
    }
    /// What the budget counts: kept files not pinned
    pub fn recent_bytes(&self) -> u64 {
        self.kept.iter().filter(|(id, _)| !self.pins.files.contains(*id)).map(|(_, k)| k.size).sum()
    }
    /// The size of everything pinned, kept yet or not
    pub fn pinned_bytes(&self, tree: &Tree) -> u64 {
        self.pins.files.iter().filter_map(|id| tree.get(id)).map(|n| n.size).sum()
    }

    fn touch(&mut self, id: &Id, size: u64) -> &mut Kept {
        self.tick += 1;
        let tick = self.tick;
        let k = self.kept.entry(id.clone()).or_insert(Kept { size, last: tick, open: 0, unsaved: false });
        k.size = size;
        k.last = tick;
        k
    }

    /// A program opened a file: its bytes are here now
    pub fn opened(&mut self, id: &Id, size: u64) {
        self.touch(id, size).open += 1;
    }

    /// Closed again. When the device locked meanwhile the file is taken off
    /// now: Some, with whether its change is sealed into the staging first
    pub fn closed(&mut self, id: &Id) -> Option<bool> {
        let k = self.kept.get_mut(id)?;
        k.open = k.open.saturating_sub(1);
        if self.locked && k.open == 0 {
            return self.kept.remove(id).map(|k| k.unsaved);
        }
        None
    }

    /// Fetched without being opened (a pin's download, a sealed copy put back)
    pub fn fetched(&mut self, id: &Id, size: u64) {
        self.touch(id, size);
    }

    /// A change staged here: kept until committed and Stored
    pub fn staged(&mut self, id: &Id, size: u64) {
        self.touch(id, size).unsaved = true;
    }

    /// The change is committed and Stored on the boxes
    pub fn stored(&mut self, id: &Id) {
        if let Some(k) = self.kept.get_mut(id) {
            k.unsaved = false;
        }
    }

    /// The upload failed: the change stays here until it is Stored
    pub fn upload_failed(&mut self, id: &Id) {
        if let Some(k) = self.kept.get_mut(id) {
            k.unsaved = true;
        }
    }

    /// A file renamed or moved: its pin and what is kept of it follow
    pub fn renamed(&mut self, from: &Id, to: &Id) {
        if let Some(k) = self.kept.remove(from) {
            self.kept.insert(to.clone(), k);
        }
        if self.pins.files.remove(from) {
            self.pins.files.insert(to.clone());
        }
        if self.pins.folders.remove(from) {
            self.pins.folders.insert(to.clone());
        }
    }

    /// "Keep on this device" on a file or folder: what to fetch, or how
    /// much is pinned and free when it does not fit. Nothing already kept
    /// is evicted for it.
    pub fn pin(&mut self, tree: &Tree, id: &Id, room: Room) -> Result<Vec<Id>, NoRoom> {
        let Some(node) = tree.get(id) else { return Ok(vec![]) };
        let files = tree.files_in(id);
        let needed: u64 = files.iter().filter(|f| !self.kept.contains_key(&f.id)).map(|f| f.size).sum();
        let free = room.free.saturating_sub(room.floor());
        if needed > free {
            return Err(NoRoom { pinned: self.pinned_bytes(tree), free, needed });
        }
        if node.kind == Kind::Folder {
            self.pins.folders.insert(id.clone());
        }
        let mut fetch = Vec::new();
        for f in files {
            self.pins.files.insert(f.id.clone());
            if !self.kept.contains_key(&f.id) {
                fetch.push(f.id.clone());
            }
        }
        fetch.sort();
        Ok(fetch)
    }

    /// A file's kept bytes taken off this device outside the budget
    /// ("Free up space"): no longer counted
    pub fn freed(&mut self, id: &Id) {
        self.kept.remove(id);
    }

    /// The pin taken off: what is kept stays, now within the budget
    pub fn unpin(&mut self, tree: &Tree, id: &Id) {
        for f in tree.files_in(id) {
            self.pins.files.remove(&f.id);
        }
        self.pins.files.remove(id);
        self.pins.folders.retain(|p| p != id && !tree.within(p, id));
    }

    /// A new tree: files that came into a pinned folder are pinned and
    /// fetched; what left the tree leaves the device
    pub fn arrived(&mut self, tree: &Tree) -> Arrived {
        let mut out = Arrived::default();
        self.pins.folders.retain(|f| tree.get(f).is_some());
        let folders: Vec<Id> = self.pins.folders.iter().cloned().collect();
        for f in folders {
            for file in tree.files_in(&f) {
                if self.pins.files.insert(file.id.clone()) && !self.kept.contains_key(&file.id) {
                    out.fetch.push(file.id.clone());
                }
            }
        }
        self.pins.files.retain(|id| tree.get(id).is_some());
        let gone: Vec<Id> = self.kept.keys().filter(|id| tree.get(id).is_none()).cloned().collect();
        for id in gone {
            self.kept.remove(&id);
            out.drop.push(id);
        }
        out.fetch.sort();
        out.drop.sort();
        out
    }

    /// What to take off now: least recently opened first, while the recent
    /// files are over the budget or the disk has under a tenth free; never
    /// a pinned, unsaved or open file
    pub fn evict(&mut self, room: Room) -> Vec<Id> {
        let mut free = room.free;
        let mut recent = self.recent_bytes();
        let mut can: Vec<(u64, Id, u64)> = self
            .kept
            .iter()
            .filter(|(id, k)| !self.pins.files.contains(*id) && k.open == 0 && !k.unsaved)
            .map(|(id, k)| (k.last, id.clone(), k.size))
            .collect();
        can.sort();
        let mut out = Vec::new();
        for (_, id, size) in can {
            if recent <= self.share() && !(Room { free, total: room.total }).low() {
                break;
            }
            self.kept.remove(&id);
            recent -= size;
            free = free.saturating_add(size);
            out.push(id);
        }
        out
    }

    /// The device locked: on Windows and macOS every kept file leaves the
    /// disk, pinned ones too (changed ones sealed into the staging first);
    /// the pinned are put back at the unlock from their sealed copies
    pub fn lock(&mut self, sys: System) -> LockPlan {
        self.locked = true;
        if matches!(sys, System::Linux | System::Android) {
            return LockPlan::default();
        }
        let mut plan = LockPlan::default();
        let ids: Vec<Id> = self.kept.keys().cloned().collect();
        for id in ids {
            let k = &self.kept[&id];
            if k.open > 0 {
                plan.still_open.push(id);
                continue;
            }
            if k.unsaved {
                plan.seal_first.push(id.clone());
            }
            plan.dehydrate.push(id.clone());
            self.kept.remove(&id);
        }
        plan.restore = self.pins.files.iter().cloned().collect();
        plan.seal_first.sort();
        plan.dehydrate.sort();
        plan.still_open.sort();
        plan
    }

    /// Unlocked: the pinned files to put back from their sealed copies,
    /// before anything else
    pub fn unlock(&mut self) -> Vec<Id> {
        self.locked = false;
        self.pins.files.iter().filter(|id| !self.kept.contains_key(*id)).cloned().collect()
    }
}
