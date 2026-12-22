//! What every system's layer of the drive holds the same way
//! (files-drive.md, Reading and writing without blocking): the tree and
//! plans swapped in whole, the stage of changes made in the folder, the
//! sealed scratches their bytes wait in, the sealed chunks kept on this
//! device, and the wait for an unlock. Answers come from here, never from
//! the client or the device's state; the worker (worker.rs) swaps and
//! commits.
use super::read::{Chunked, Kept, ReadErr};
use super::scratch::{Below, Scratch};
use commonty_drive::guard::Question;
use commonty_drive::stage::Stage;
use commonty_drive::store::{Root, Spot, StageId};
use commonty_drive::tree::{Id, Tree};
use commonty_drive::VersionId;
use commonty_storage::client::Plans;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long an open waits for the unlock window to be answered (Locked)
#[cfg(not(windows))]
pub(crate) const LOCKED_WAIT: Duration = Duration::from_secs(30);
/// Windows: the callback's own time (Locked)
#[cfg(windows)]
pub(crate) const LOCKED_WAIT: Duration = Duration::from_secs(60);
/// A read's deadline: past it the read fails, never hangs
pub(crate) const DEADLINE: Duration = Duration::from_secs(20);

/// What the drive shows: the tree, and while unlocked each own file's plan
#[derive(Default)]
pub(crate) struct Snap {
    pub tree: Arc<Tree>,
    pub plans: Plans,
    pub unlocked: bool,
    /// each space file's reader, while unlocked (its keys go at the lock)
    pub shared: HashMap<Spot, Arc<dyn Chunked>>,
    /// each own version's parent and whether it is a deletion: which file
    /// a version is (Android's document ids, provider.rs `same_file`)
    #[cfg_attr(windows, allow(dead_code))]
    pub lineage: Arc<std::collections::BTreeMap<VersionId, (Option<VersionId>, bool)>>,
}

/// What the app is told (the page shows it when it is ready to)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// a file opened while locked: the unlock window shows
    Unlock,
    /// a file not on this device opened while no box answers
    Offline(String),
    /// a change kept on this device, and why
    Refused(Spot, String),
    /// a file uploading or downloading, how far; None once done
    Syncing(Spot, Option<u8>),
    /// a change made here waiting to upload, or not any more
    Waiting(Spot, bool),
    /// a change in a space the person may only view: kept on this device
    /// (true: the edge refused it), or refused at once (false)
    ViewOnly(Spot, bool),
    /// "A program deleted 1,240 files in Commonty"
    Question(Question),
    /// files open at the lock, taken off the disk once closed (Windows)
    #[cfg_attr(not(windows), allow(dead_code))]
    StillOpen(Vec<String>),
    /// files left on the disk in plain when the drive was turned off,
    /// because programs had them open (Windows)
    #[cfg_attr(not(windows), allow(dead_code))]
    PlainLeft(Vec<String>),
    /// at the unlock, kept files put back on the disk: how many of how
    /// many, None once done (Windows)
    #[cfg_attr(not(windows), allow(dead_code))]
    Restoring(Option<(u64, u64)>),
}

/// What every layer needs of the app
pub(crate) trait Host: Send + Sync {
    /// no box answers now
    fn offline(&self) -> bool;
    fn tell(&self, n: Notice);
    /// the worker has something to do
    fn kick(&self);
    /// seconds, as the stage counts them
    fn now(&self) -> u64;
}

/// Callers the drive cannot see, counted together
pub(crate) const UNKNOWN: &str = "an unknown program";

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// a save staged before a restart, read back at the unlock: where it goes,
// the version it was based on, its bytes, and whether the person was told it
// cannot go there (a space now view only)
struct Restored {
    at: Spot,
    base: Option<VersionId>,
    scratch: Arc<Scratch>,
    told: bool,
}

pub(crate) struct Local {
    snap: Mutex<Arc<Snap>>,
    unlocked: Condvar,
    pub(crate) stage: Mutex<Stage>,
    // each staged file's bytes, sealed under a key in memory, by stage
    pub(crate) scratches: Mutex<HashMap<StageId, Arc<Scratch>>>,
    pub(crate) kept: Arc<Kept>,
    host: Arc<dyn Host>,
    // stage ids and handles, never one twice in a run
    pub(crate) next: AtomicU64,
    scratch_dir: PathBuf,
    // FUSE's free space is read from it
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    dir: PathBuf,
    pub(crate) locked_wait: Duration,
    pub(crate) deadline: Duration,
    // a space's saves staged before a restart, read back at the unlock:
    // recorded once the space is in the tree again
    restored: Mutex<Vec<Restored>>,
    // a tree read unlocked since the app started: until then (locked after a
    // restart) a folder's names are not known, and none is listed as empty
    pub(crate) known: AtomicBool,
}

/// A layer as the worker's shared steps see it: its state, and what
/// "Free up space" left for later (Linux and Android: files open or
/// changing keep their chunks until that ends)
pub(crate) trait Layer: Send + Sync {
    fn local(&self) -> &Local;
    /// the files freed up while busy that go now, unless kept again since
    /// (`pinned`)
    fn freed_later(&self, _pinned: &dyn Fn(&Id) -> bool) -> Vec<Id> {
        Vec::new()
    }
}

impl<T: Layer + ?Sized> Layer for Arc<T> {
    fn local(&self) -> &Local {
        (**self).local()
    }
    fn freed_later(&self, pinned: &dyn Fn(&Id) -> bool) -> Vec<Id> {
        (**self).freed_later(pinned)
    }
}

impl Layer for Local {
    fn local(&self) -> &Local {
        self
    }
}

impl Local {
    pub fn new(dir: &Path, host: Arc<dyn Host>) -> Local {
        let start = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_micros() as u64);
        Local {
            snap: Mutex::new(Arc::new(Snap::default())),
            unlocked: Condvar::new(),
            stage: Mutex::new(Stage::new()),
            scratches: Mutex::new(HashMap::new()),
            kept: Arc::new(Kept::new(&dir.join("chunks"))),
            host,
            next: AtomicU64::new(start),
            scratch_dir: dir.join("scratch"),
            dir: dir.to_path_buf(),
            locked_wait: LOCKED_WAIT,
            deadline: DEADLINE,
            restored: Mutex::new(Vec::new()),
            known: AtomicBool::new(false),
        }
    }

    /// Where the drive keeps its sealed chunks and scratches
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn kept_dir(&self) -> &Path {
        &self.dir
    }

    pub fn host(&self) -> &Arc<dyn Host> {
        &self.host
    }

    pub fn snap(&self) -> Arc<Snap> {
        lock(&self.snap).clone()
    }

    /// A new snapshot in, the one it replaced back
    pub fn swap(&self, s: Snap) -> Arc<Snap> {
        if s.unlocked {
            self.known.store(true, Ordering::SeqCst);
        }
        let old = std::mem::replace(&mut *lock(&self.snap), Arc::new(s));
        self.unlocked.notify_all();
        old
    }

    /// The device locked: the plans and their keys go, the tree stays
    /// listed; no byte is read until the unlock
    pub fn lock_snap(&self) {
        let tree = self.snap().tree.clone();
        self.swap(Snap { tree, unlocked: false, ..Default::default() });
    }

    pub fn offline_fn(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let b = self.host.clone();
        Arc::new(move || b.offline())
    }

    /// Unlocked now, or after the unlock window was shown and answered in
    /// time; else `Locked`
    pub fn wait_unlocked(&self) -> Result<Arc<Snap>, ReadErr> {
        let mut s = lock(&self.snap);
        if s.unlocked {
            return Ok(s.clone());
        }
        self.host.tell(Notice::Unlock);
        let until = Instant::now() + self.locked_wait;
        while !s.unlocked {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ReadErr::Locked);
            }
            s = self.unlocked.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        Ok(s.clone())
    }

    /// A new scratch over `below`, kept by its stage id, counted as being
    /// written from before anyone can see it: a clean-up never takes it
    /// until its writer lets go (`writing(false)`), by which time it is
    /// staged or read back, or not needed
    pub fn new_scratch(&self, below: Option<Arc<dyn Below>>) -> Result<Arc<Scratch>, ReadErr> {
        let id = StageId(self.next.fetch_add(1, Ordering::SeqCst));
        let s = Scratch::new(&self.scratch_dir, id, below)?;
        s.writing(true);
        lock(&self.scratches).insert(id, s.clone());
        Ok(s)
    }

    /// The scratches no change needs any more, out of the map and back: the
    /// ones in use taken and the rest removed under one hold of the locks
    /// (what was read back, the stage, the scratches), so nothing registered
    /// meanwhile is taken; one being written is counted from its first byte
    pub fn take_unused(&self) -> Vec<Arc<Scratch>> {
        let restored = lock(&self.restored);
        let stage = lock(&self.stage);
        let mut used = stage.stage_ids();
        used.extend(restored.iter().map(|r| r.scratch.id));
        let mut scratches = lock(&self.scratches);
        let going: Vec<StageId> = scratches.iter().filter(|(id, s)| !used.contains(id) && s.writers() == 0).map(|(id, _)| *id).collect();
        going.iter().filter_map(|id| scratches.remove(id)).collect()
    }

    /// The scratches a change still needs: staged ones, and those read back
    /// after a restart and not in the stage yet (`restore`). Locks as
    /// `record_restored` does: what was read back, then the stage
    #[cfg(all(test, target_os = "linux"))]
    pub fn ids_in_use(&self) -> std::collections::HashSet<StageId> {
        let restored = lock(&self.restored);
        let mut used = lock(&self.stage).stage_ids();
        used.extend(restored.iter().map(|r| r.scratch.id));
        used
    }

    /// This device was removed from the account: everything kept of the
    /// files goes, and the folder lists nothing
    pub fn revoked(&self) {
        self.kept.clear();
        lock(&self.restored).clear();
        *lock(&self.stage) = Stage::new();
        lock(&self.scratches).clear();
        self.swap(Snap::default());
        self.known.store(false, Ordering::SeqCst);
    }

    /// The scratch behind a staged file's bytes
    pub fn scratch(&self, id: StageId) -> Option<Arc<Scratch>> {
        lock(&self.scratches).get(&id).cloned()
    }

    /// A save staged before a restart (staging item `item`), its bytes read
    /// back into a scratch: in the folder again once its root is in the
    /// tree, committed by the worker as it was before (`record_restored`)
    pub fn restore(&self, at: Spot, base: Option<VersionId>, from: &mut dyn std::io::Read, item: String) -> Result<(), ReadErr> {
        if self.restored_or_staged(&item) {
            return Ok(());
        }
        // counted as being written until it is in `restored`; on an error it
        // is let go with no staging item named, so its staging stays
        let s = self.new_scratch(None)?;
        let mut buf = vec![0u8; 1 << 20];
        let mut at_byte = 0u64;
        let read = loop {
            let n = match from.read(&mut buf) {
                Ok(n) => n,
                Err(e) => break Err(ReadErr::io(e)),
            };
            if n == 0 {
                break Ok(());
            }
            if let Err(e) = s.write(at_byte, &buf[..n]) {
                break Err(e);
            }
            at_byte += n as u64;
        };
        if let Err(e) = read {
            s.writing(false);
            return Err(e);
        }
        s.set_durable(Some((item, super::worker::staged_path(&at))));
        lock(&self.restored).push(Restored { at, base, scratch: s.clone(), told: false });
        s.writing(false);
        Ok(())
    }

    // a staging item already back in the folder, or waiting to be
    fn restored_or_staged(&self, item: &str) -> bool {
        let named = |s: &Scratch| s.durable().is_some_and(|(n, _)| n == item);
        lock(&self.restored).iter().any(|r| named(&r.scratch)) || lock(&self.scratches).values().any(|s| named(s))
    }

    /// The saves read back since the restart recorded where their root is in
    /// the tree now (a space's after its listing is read); the rest wait
    pub fn record_restored(&self, now: u64) {
        let snap = self.snap();
        let mut waiting = lock(&self.restored);
        let before = waiting.len();
        let mut stage = lock(&self.stage);
        let mut refused = Vec::new();
        waiting.retain_mut(|Restored { at, base, scratch: s, told }| {
            let tree_has = match &at.root {
                Root::Own => true,
                Root::Space(r) => snap.tree.get(&Id::space(r, b"", true)).is_some(),
            };
            if !tree_has {
                return true;
            }
            match stage.wrote_on(&snap.tree, at.clone(), s.id, *base, "restored", now) {
                Ok(_) => false,
                // the space is view only now: the bytes stay here, and the
                // person is told, once
                Err(_) => {
                    if !*told {
                        *told = true;
                        refused.push(at.clone());
                    }
                    true
                }
            }
        });
        let recorded = waiting.len() < before;
        drop(stage);
        drop(waiting);
        for at in refused {
            self.host.tell(Notice::ViewOnly(at, true));
        }
        if recorded {
            self.host.kick();
        }
    }

    /// Questions answered: "Delete them" or "Put them back"
    pub fn answer(&self, program: &str, delete: bool, upto: u64) -> Vec<Spot> {
        let snap = self.snap();
        // only the deletions the question covered: any after stay held and are asked about anew
        let back = lock(&self.stage).answer_upto(&snap.tree, program, delete, upto, self.host.now());
        self.host.kick();
        back
    }
}
