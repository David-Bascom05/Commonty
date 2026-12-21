//! The drive on Windows (files-drive.md): %USERPROFILE%\Commonty as a
//! Cloud Files sync root in Explorer's navigation pane, kept to the user
//! alone. Placeholders are made from the drive core's tree in batches and
//! carry each file's version; a file's bytes are fetched by range when a
//! program reads it, checked chunk by chunk. Explorer's "Always keep on this
//! device" is the pin and "Free up space" the unpin. At the lock every
//! downloaded copy leaves the disk, pinned ones too, and the pinned come
//! back from their sealed chunks at the unlock. Changes made in the folder
//! are seen by its watch and the delete and rename callbacks, copied into
//! sealed scratches once closed, and committed by the worker on the version
//! each began from; changes from elsewhere update the placeholders.
//! `WinDrive` is the layer itself, tested on its own; `start` and the rest
//! run it in the app.
use super::cf::{self, Busy, Callbacks, Fail, Raw, State};
use super::common::{self, HeldSpaces};
use super::local::{lock, Host, Local, Notice, Snap, UNKNOWN};
use super::win::{self, node_at, node_of, placeholder_ops, rel_path, target_at, FetchErr, Identity, PhOp};
use crate::device::Device;
use commonty_drive::stage::{self, Event, Op, Report, Target};
use commonty_drive::store::{Root, Spot, StageId};
use commonty_drive::tree::{Id, Kind, Node, Tree};
use commonty_drive::VersionId;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const FOLDER: &str = "Commonty";
const SPACES_EVERY: Duration = Duration::from_secs(120);
/// Files open at the lock are tried again this often (and when one closes)
const RETRY: Duration = Duration::from_secs(10);
const READ_ONLY: &str = "You can only view this. Your copy is kept on this device.";

/// What the Windows layer needs of the app, besides what every layer does
pub(crate) trait WinHost: Host {
    fn pinned(&self, id: &Id) -> bool;
    /// "Keep on this device" on or off in the drive's own pins
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Result<(), String>;
    /// a file's bytes put on the disk by a fetch
    fn fetched(&self, id: &Id, bytes: u64);
}

// a place as NTFS compares it
fn key(rel: &str) -> String {
    commonty_drive::names::System::Windows.key(rel)
}

fn tree_id(s: &Spot, folder: bool) -> Id {
    match &s.root {
        Root::Own if s.path.is_empty() => Id::files(),
        Root::Own => Id::own(s.path.as_bytes(), folder),
        Root::Space(r) => Id::space(r, s.path.as_bytes(), folder),
    }
}

/// The layer on one sync root
pub(crate) struct WinDrive {
    pub local: Local,
    host: Arc<dyn WinHost>,
    pub root: PathBuf,
    // the tree the placeholders were last made from
    told: Mutex<Arc<Tree>>,
    conn: Mutex<Option<cf::Connection>>,
    watcher: Mutex<Option<cf::Watcher>>,
    raw: Arc<Mutex<Vec<Raw>>>,
    // who a callback saw deleting or renaming a place (and whether it left
    // the folder), for the watch's event that follows
    callers: Mutex<HashMap<String, (String, bool)>>,
    // each staged copy: its place and the file's change time when copied
    copies: Mutex<HashMap<StageId, (String, i64)>>,
    // changed files still open for writing: copied once closed
    dirty: Mutex<BTreeSet<String>>,
    // files open at the lock, or due to leave the budget: off the disk once closed
    still_open: Mutex<BTreeSet<String>>,
    evict_later: Mutex<BTreeSet<String>>,
    // the version the drive last put at each place: a save from a file a
    // program replaced whole (no placeholder left to carry it) goes on it
    placed: Mutex<HashMap<String, Option<VersionId>>>,
    // where each file's last fetch ended: the next from there reads in order
    ends: Mutex<HashMap<String, u64>>,
    // places whose committed copy went beside a newer version: made that
    // version once their bytes are off the disk
    settling: Mutex<HashMap<String, (String, Node)>>,
    #[cfg(test)]
    pub fail_dehydrates: std::sync::atomic::AtomicU32,
    // a file the drive waits on was closed: tried again at once
    pub closed: AtomicBool,
    // pinned files to put on the disk (a new pin, a pinned file changed elsewhere)
    hydrate: Mutex<BTreeSet<Id>>,
}

// the filter's callbacks reach the layer without keeping it alive
struct Cb(Weak<WinDrive>);

impl WinDrive {
    pub fn new(root: &Path, dir: &Path, host: Arc<dyn WinHost>) -> Arc<WinDrive> {
        Arc::new(WinDrive {
            local: Local::new(dir, host.clone()),
            host,
            root: root.to_path_buf(),
            told: Mutex::new(Arc::new(Tree::default())),
            conn: Mutex::new(None),
            watcher: Mutex::new(None),
            raw: Arc::new(Mutex::new(Vec::new())),
            callers: Mutex::new(HashMap::new()),
            copies: Mutex::new(HashMap::new()),
            dirty: Mutex::new(BTreeSet::new()),
            still_open: Mutex::new(BTreeSet::new()),
            evict_later: Mutex::new(BTreeSet::new()),
            placed: Mutex::new(HashMap::new()),
            ends: Mutex::new(HashMap::new()),
            settling: Mutex::new(HashMap::new()),
            #[cfg(test)]
            fail_dehydrates: std::sync::atomic::AtomicU32::new(0),
            closed: AtomicBool::new(false),
            hydrate: Mutex::new(BTreeSet::new()),
        })
    }

    pub fn connected(&self) -> bool {
        lock(&self.conn).is_some()
    }

    fn path(&self, rel: &str) -> PathBuf {
        cf::full(&self.root, rel)
    }

    /// The folder made (to this user alone) and connected to the filter,
    /// and its watch started. The sync root is registered before
    pub fn connect(self: &Arc<Self>) -> Result<(), String> {
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        cf::restrict_to_user(&self.root)?;
        let c = cf::connect(&self.root, Arc::new(Cb(Arc::downgrade(self))))?;
        let raw = self.raw.clone();
        let host = self.host.clone();
        let w = cf::watch(&self.root, move |r| {
            lock(&raw).extend(r);
            host.kick();
        })?;
        *lock(&self.conn) = Some(c);
        *lock(&self.watcher) = Some(w);
        Ok(())
    }

    pub fn disconnect(&self) {
        *lock(&self.watcher) = None;
        *lock(&self.conn) = None;
    }

    /// A new snapshot in at once (listing and fetches answer from it); the
    /// placeholders follow with `apply`
    pub fn swap(&self, s: Snap) {
        self.local.swap(s);
    }

    /// Both, as the tests and the worker do after a commit
    pub fn take(&self, s: Snap) {
        self.swap(s);
        self.apply();
    }

    /// The placeholders brought to the tree: only what changed since they
    /// were last made. A place with a change of this device's not committed
    /// yet is left as it is: its commit marks it
    pub fn apply(&self) {
        let new = self.local.snap().tree.clone();
        let old = std::mem::replace(&mut *lock(&self.told), new.clone());
        if !self.connected() {
            return;
        }
        for op in placeholder_ops(&old, &new) {
            match op {
                PhOp::Delete { path, folder } => {
                    let p = self.path(&path);
                    if cf::state(&p).is_some_and(|s| s.placeholder && (s.in_sync || folder)) {
                        match cf::remove(&p, folder) {
                            Ok(()) => {
                                lock(&self.placed).remove(&key(&path));
                            }
                            Err(e) => eprintln!("drive: placeholder not removed: {e}"),
                        }
                    }
                }
                PhOp::Update { path, node, content } => self.update(&path, &node, content),
                PhOp::Create { parent, nodes } => {
                    let (there, new): (Vec<Node>, Vec<Node>) = nodes.into_iter().partition(|n| cf::state(&self.path(&rel_path(&self.local.snap().tree, &n.id))).is_some());
                    for n in there {
                        self.update(&rel_path(&self.local.snap().tree, &n.id), &n, false);
                    }
                    for (n, r) in new.iter().zip(cf::create(&self.path(&parent), &new)) {
                        match r {
                            Some(e) => eprintln!("drive: placeholder for {} not made: {e}", n.name),
                            None => self.placed(&rel_path(&self.local.snap().tree, &n.id), n),
                        }
                    }
                }
            }
        }
    }

    fn placed(&self, rel: &str, n: &Node) {
        if n.kind == Kind::File {
            lock(&self.placed).insert(key(rel), n.version);
        }
    }

    // a placeholder's metadata and identity as the node's: its bytes taken
    // off the disk when they are another version's (a pinned file's fetched
    // again by the worker), left alone while a change here waits
    fn update(&self, rel: &str, n: &Node, content: bool) {
        let p = self.path(rel);
        let Some(s) = cf::state(&p) else {
            let parent = n.parent.as_ref().map_or_else(String::new, |p| rel_path(&self.local.snap().tree, p));
            if cf::create(&self.path(&parent), std::slice::from_ref(n))[0].is_none() {
                self.placed(rel, n);
            }
            return;
        };
        // a folder made here, now in the tree: one of the drive's own
        if s.folder && !s.placeholder {
            match cf::convert(&p, n, false) {
                Ok(()) => {}
                Err(e) => eprintln!("drive: folder not made a placeholder: {e}"),
            }
            return;
        }
        if !s.placeholder || !s.in_sync {
            return;
        }
        let other = n.kind == Kind::File && (content || s.identity.as_ref().is_some_and(|i| i.version != n.version));
        let hydrated = s.hydrated();
        if let Err(e) = cf::update(&p, n, other && hydrated, true) {
            eprintln!("drive: placeholder not updated: {e}");
            return;
        }
        self.placed(rel, n);
        if other && hydrated && self.host.pinned(&n.id) {
            lock(&self.hydrate).insert(n.id.clone());
        }
    }

    /// What the watch saw since the last turn, given to the stage: new and
    /// changed files copied into sealed scratches once closed and recorded
    /// on the version their placeholder carries, renames and deletions as
    /// one change each, with the program a callback saw. Pins set or
    /// cleared in Explorer become the drive's own
    pub fn events(&self) {
        let raws = std::mem::take(&mut *lock(&self.raw));
        for r in raws {
            match r {
                Raw::Overflow => self.rescan(),
                Raw::Added(rel) | Raw::Modified(rel) => self.seen(&rel),
                Raw::Removed(rel) => self.removed(&rel),
                Raw::Renamed(a, b) => self.renamed(&a, &b),
            }
        }
        let dirty: Vec<String> = lock(&self.dirty).iter().cloned().collect();
        for rel in dirty {
            self.changed(&rel);
        }
    }

    fn refused(&self, rel: &str, why: impl ToString) {
        self.host.tell(Notice::Refused(rel.to_string(), why.to_string()));
    }

    fn seen(&self, rel: &str) {
        let Some(s) = cf::state(&self.path(rel)) else { return };
        if s.link {
            let tree = self.local.snap().tree.clone();
            if let Ok(t) = target_at(&tree, rel) {
                let r = lock(&self.local.stage).record(&tree, Event::Link { at: t }, UNKNOWN, self.host.now());
                if let Err(e) = r {
                    self.refused(rel, e);
                }
            }
            return;
        }
        if s.placeholder && (s.in_sync || s.folder) {
            self.pins(rel, &s);
            return;
        }
        if s.folder {
            let tree = self.local.snap().tree.clone();
            let r = target_at(&tree, rel).and_then(|t| lock(&self.local.stage).record(&tree, Event::Made { at: t }, UNKNOWN, self.host.now()));
            match r {
                Ok(_) => self.host.kick(),
                Err(e) => self.refused(rel, e),
            }
            return;
        }
        self.changed(rel);
    }

    // a pin set or cleared on a placeholder, by Explorer or another program
    fn pins(&self, rel: &str, s: &State) {
        let tree = self.local.snap().tree.clone();
        let Some(n) = s.identity.as_ref().and_then(|i| node_of(&tree, i, rel)).or_else(|| node_at(&tree, rel)) else { return };
        let ours = self.host.pinned(&n.id);
        if s.pinned() && !ours {
            match self.host.pin(&tree, &n.id, true) {
                Ok(()) => {
                    lock(&self.hydrate).extend(tree.files_in(&n.id).into_iter().map(|f| f.id.clone()));
                    self.host.kick();
                }
                // a pin that does not fit says so, and nothing kept goes for it
                Err(e) => {
                    let _ = cf::set_pin(&self.path(rel), false);
                    self.refused(rel, e);
                }
            }
        } else if s.unpinned() && ours {
            // "Free up space"
            let _ = self.host.pin(&tree, &n.id, false);
            for f in tree.files_in(&n.id) {
                let _ = cf::dehydrate(&self.path(&rel_path(&tree, &f.id)));
            }
        }
    }

    // a file's new bytes: copied once no program writes it, recorded on the
    // version its placeholder carries (a new file on none)
    fn changed(&self, rel: &str) {
        let name = rel.rsplit('\\').next().unwrap_or(rel);
        if stage::litter(name, false) {
            lock(&self.dirty).remove(rel);
            return;
        }
        let p = self.path(rel);
        let Some(s) = cf::state(&p) else {
            lock(&self.dirty).remove(rel);
            return;
        };
        // its bytes are committed already, beside a newer version it becomes
        if self.settling(rel) {
            lock(&self.dirty).remove(rel);
            return;
        }
        if s.folder || (s.placeholder && s.in_sync) {
            lock(&self.dirty).remove(rel);
            return;
        }
        // a link is never followed: its target may be outside the folder
        if s.link {
            lock(&self.dirty).remove(rel);
            return self.refused(rel, stage::Refused::Link);
        }
        let tree = self.local.snap().tree.clone();
        let spot = match target_at(&tree, rel) {
            Ok(Target::Store(s)) => s,
            // the Photos folder's own edits come with its step
            Ok(_) => {
                lock(&self.dirty).remove(rel);
                return self.refused(rel, "Not in Photos yet");
            }
            Err(e) => {
                lock(&self.dirty).remove(rel);
                return self.refused(rel, e);
            }
        };
        if !stage::writable(&tree, &spot.root) || node_at(&tree, rel).is_some_and(|n| n.read_only) {
            lock(&self.dirty).remove(rel);
            return self.refused(rel, READ_ONLY);
        }
        let (scratch, changed) = match self.copy(rel) {
            Ok(Some(x)) => x,
            // still being written: copied once closed
            Ok(None) => {
                lock(&self.dirty).insert(rel.to_string());
                return;
            }
            Err(e) => {
                lock(&self.dirty).remove(rel);
                return eprintln!("drive: {rel} not read: {e}");
            }
        };
        lock(&self.dirty).remove(rel);
        let now = self.host.now();
        // the version it began from: its placeholder's, else the one the drive last put here
        let base = match &s.identity {
            Some(i) if s.placeholder && i.id.as_ref().is_none_or(|id| *id == tree_id(&spot, false)) => Some(i.version),
            _ => lock(&self.placed).get(&key(rel)).copied(),
        };
        let r = {
            let mut st = lock(&self.local.stage);
            match base {
                Some(b) => st.wrote_on(&tree, spot, scratch.id, b, UNKNOWN, now),
                None => st.record(&tree, Event::Wrote { at: Target::Store(spot), stage: scratch.id }, UNKNOWN, now),
            }
        };
        match r {
            Ok(_) => {
                lock(&self.copies).insert(scratch.id, (rel.to_string(), changed));
                self.host.kick();
            }
            Err(e) => {
                lock(&self.local.scratches).remove(&scratch.id);
                self.refused(rel, e);
            }
        }
    }

    // a file's bytes copied into a sealed scratch once no program writes
    // it, with its change time then; None while one does
    fn copy(&self, rel: &str) -> Result<Option<(Arc<super::scratch::Scratch>, i64)>, String> {
        let scratch = self.local.new_scratch(None).map_err(|e| e.to_string())?;
        let mut at = 0u64;
        let got = cf::read_closed(&self.path(rel), &mut |b| {
            scratch.write(at, b).map_err(|e| e.to_string())?;
            at += b.len() as u64;
            Ok(())
        });
        match got {
            Ok(Some(c)) => Ok(Some((scratch, c))),
            other => {
                lock(&self.local.scratches).remove(&scratch.id);
                other.map(|_| None)
            }
        }
    }

    fn removed(&self, rel: &str) {
        lock(&self.dirty).remove(rel);
        let (program, out) = lock(&self.callers).remove(&key(rel)).unwrap_or_else(|| (UNKNOWN.to_string(), false));
        let tree = self.local.snap().tree.clone();
        let Ok(t) = target_at(&tree, rel) else { return };
        let ev = if out { Event::MovedOut { at: t } } else { Event::Deleted { at: t } };
        // a place the tree no longer has (one of the drive's own removals) is nothing to stage
        if lock(&self.local.stage).record(&tree, ev, &program, self.host.now()).is_ok() {
            self.host.kick();
        }
    }

    fn renamed(&self, a: &str, b: &str) {
        let (program, _) = lock(&self.callers).remove(&key(a)).unwrap_or_else(|| (UNKNOWN.to_string(), false));
        let tree = self.local.snap().tree.clone();
        // the copies and waiting files follow, a folder's with everything in it
        let moved = |r: &str| -> Option<String> {
            match win::inside(a, r)? {
                rest if rest.is_empty() => Some(b.to_string()),
                rest => Some(format!("{b}\\{rest}")),
            }
        };
        for (rel, _) in lock(&self.copies).values_mut() {
            if let Some(n) = moved(rel) {
                *rel = n;
            }
        }
        {
            let mut placed = lock(&self.placed);
            let moving: Vec<String> = placed.keys().filter(|k| moved(k).is_some()).cloned().collect();
            for k in moving {
                if let (Some(v), Some(n)) = (placed.remove(&k), moved(&k)) {
                    placed.insert(key(&n), v);
                }
            }
        }
        let dirty: Vec<String> = std::mem::take(&mut *lock(&self.dirty)).into_iter().map(|r| moved(&r).unwrap_or(r)).collect();
        lock(&self.dirty).extend(dirty);
        let r = match (target_at(&tree, a), target_at(&tree, b)) {
            (Ok(from), Ok(to)) => lock(&self.local.stage).record(&tree, Event::Renamed { from, to }, &program, self.host.now()),
            (Err(e), _) | (_, Err(e)) => Err(e),
        };
        match r {
            Ok(_) => self.host.kick(),
            // a file made here and moved before the watch was read (an
            // editor's temporary file put in place): its bytes, now at `b`,
            // recorded where it was made, then the rename, as it happened
            Err(stage::Refused::NotFound) => return self.made_and_moved(&tree, a, b, &program),
            Err(e) => return self.refused(b, e),
        }
        // a file renamed onto a new name may carry new bytes too (an editor's save)
        if cf::state(&self.path(b)).is_some_and(|s| !s.folder && !(s.placeholder && s.in_sync)) {
            self.changed(b);
        }
    }

    fn made_and_moved(&self, tree: &Tree, a: &str, b: &str, program: &str) {
        let (Ok(Target::Store(from)), Ok(to)) = (target_at(tree, a), target_at(tree, b)) else { return self.seen(b) };
        if cf::state(&self.path(b)).is_none_or(|s| s.link || s.folder) {
            return self.seen(b);
        }
        let Ok(Some((scratch, changed))) = self.copy(b) else { return self.seen(b) };
        let now = self.host.now();
        let r = {
            let mut st = lock(&self.local.stage);
            st.record(tree, Event::Wrote { at: Target::Store(from.clone()), stage: scratch.id }, UNKNOWN, now)
                .and_then(|_| st.record(tree, Event::Renamed { from: Target::Store(from), to }, program, now))
        };
        match r {
            Ok(_) => {
                lock(&self.copies).insert(scratch.id, (b.to_string(), changed));
                self.host.kick();
            }
            Err(e) => self.refused(b, e),
        }
    }

    // more changed than the watch held: what is on the disk against the tree
    fn rescan(&self) {
        let on_disk: Vec<(String, PathBuf)> = cf::walk(&self.root);
        let mut seen = BTreeSet::new();
        for (rel, _) in &on_disk {
            seen.insert(key(rel));
            self.seen(rel);
        }
        let tree = self.local.snap().tree.clone();
        for n in tree.nodes().filter(|n| n.kind == Kind::File) {
            let rel = rel_path(&tree, &n.id);
            if !seen.contains(&key(&rel)) {
                self.removed(&rel);
            }
        }
    }

    /// After a commit: each copy committed marks its file in sync with the
    /// version made, if the file is still as copied; a save that met a newer
    /// version became a conflict beside it, and the file here becomes that
    /// newer version (its bytes fetched when next read)
    pub fn after_commit(&self, r: &Report) {
        let snap = self.local.snap();
        for (op, made) in r.committed.iter().zip(&r.made) {
            let Op::Put { at, stage, .. } = op else { continue };
            let Some((rel, changed)) = lock(&self.copies).remove(stage) else { continue };
            let Some(n) = snap.tree.get(&tree_id(at, false)) else { continue };
            let p = self.path(&rel);
            let Some(s) = cf::state(&p) else { continue };
            if s.changed != changed {
                continue;
            }
            if made.is_some() && n.version == *made {
                let done = if s.placeholder { cf::update(&p, n, false, true) } else { cf::convert(&p, n, false) };
                match done {
                    Ok(()) => self.placed(&rel, n),
                    Err(e) => eprintln!("drive: {rel} not marked in sync: {e}"),
                }
            } else {
                // the save met a newer version and went beside it: this place
                // becomes that version, its bytes off the disk
                lock(&self.settling).insert(key(&rel), (rel.clone(), n.clone()));
            }
        }
        self.settle();
        lock(&self.copies).retain(|id, _| self.local.scratch(*id).is_some());
    }

    /// Each place whose committed copy went beside a newer version made
    /// that version, dehydrated, and only then in sync: never in sync with
    /// bytes of another version. Whatever fails stays not in sync, never
    /// copied again, and is tried again at every turn
    pub fn settle(&self) {
        let todo: Vec<(String, (String, Node))> = lock(&self.settling).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, (rel, n)) in todo {
            let p = self.path(&rel);
            let Some(s) = cf::state(&p) else {
                lock(&self.settling).remove(&k);
                continue;
            };
            // in one call: in sync and dehydrated together
            let r = if s.placeholder { cf::update(&p, &n, true, true) } else { cf::convert(&p, &n, true) };
            let off = r.is_ok() && !self.fail_dehydrate() && cf::state(&p).is_some_and(|s| s.placeholder && !s.hydrated());
            if off {
                lock(&self.settling).remove(&k);
                self.placed(&rel, &n);
            } else {
                if let Err(e) = cf::not_in_sync(&p) {
                    eprintln!("drive: {rel} not marked out of sync: {e}");
                }
                eprintln!("drive: {rel} keeps bytes of the version beside it; tried again");
            }
        }
    }

    // the tests' seam: the next dehydrations taken as failed
    fn fail_dehydrate(&self) -> bool {
        #[cfg(test)]
        {
            let left = self.fail_dehydrates.load(Ordering::SeqCst);
            if left > 0 {
                self.fail_dehydrates.store(left - 1, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    /// Whether a place waits to become another version (a conflict's)
    pub fn settling(&self, rel: &str) -> bool {
        lock(&self.settling).contains_key(&key(rel))
    }

    /// The places put back after "Put them back": made again
    pub fn put_back(&self, spots: &[Spot]) {
        let tree = self.local.snap().tree.clone();
        for s in spots {
            let Some(n) = tree.get(&tree_id(s, false)).or_else(|| tree.get(&tree_id(s, true))) else { continue };
            let rel = rel_path(&tree, &n.id);
            if cf::state(&self.path(&rel)).is_none() {
                let parent = n.parent.as_ref().map_or_else(String::new, |p| rel_path(&tree, p));
                if cf::create(&self.path(&parent), std::slice::from_ref(n))[0].is_none() {
                    self.placed(&rel, n);
                }
            }
        }
    }

    /// The lock: no plan or key is held, and every downloaded copy leaves
    /// the disk, pinned ones too (their pin stays on). A change not
    /// committed is sealed into the staging first (`seal`), then its file
    /// dehydrated. Files open now are named back, and taken off once closed
    pub fn lock(&self, seal: &dyn Fn(&Local)) -> Vec<String> {
        self.local.lock_snap();
        self.off_the_disk(seal)
    }

    // every change sealed, every downloaded copy off the disk: what stays open
    fn off_the_disk(&self, seal: &dyn Fn(&Local)) -> Vec<String> {
        self.events();
        seal(&self.local);
        for (rel, _) in cf::walk(&self.root) {
            lock(&self.still_open).insert(rel);
        }
        self.retry_open()
    }

    /// The switch turned off: nothing downloaded stays behind, as at the
    /// lock (changes sealed first, everything dehydrated), then the folder
    /// is let go. Files open now stay in plain on the disk, and the person
    /// is told which (`plainLeft`). The sitting goes on as it was
    pub fn switch_off(&self, seal: &dyn Fn(&Local)) -> Vec<String> {
        let mut open = Vec::new();
        if self.connected() {
            open = self.off_the_disk(seal);
            lock(&self.still_open).clear();
            if !open.is_empty() {
                self.host.tell(Notice::PlainLeft(open.clone()));
            }
        }
        self.disconnect();
        open
    }

    /// The files open at the lock (or since) tried again: what is left on
    /// the disk (open, or failed), to be tried again
    pub fn retry_open(&self) -> Vec<String> {
        let todo: Vec<String> = std::mem::take(&mut *lock(&self.still_open)).into_iter().collect();
        let told = lock(&self.told).clone();
        let mut open = Vec::new();
        for rel in todo {
            let p = self.path(&rel);
            let Some(s) = cf::state(&p) else { continue };
            if s.folder || s.link {
                continue;
            }
            let r = if s.placeholder && s.in_sync {
                if !s.hydrated() {
                    continue;
                }
                if self.fail_dehydrate() {
                    Err(Busy::Other("failed".into()))
                } else {
                    cf::dehydrate(&p)
                }
            } else if self.sealed(&rel) {
                // its change is sealed in the staging: the placeholder goes
                // back to the version it carries, dehydrated
                let node = s.identity.as_ref().and_then(|i| node_of(&told, i, &rel)).cloned();
                match (s.placeholder, node) {
                    (true, Some(n)) => cf::update(&p, &n, true, true).map_err(cf::busy).and_then(|_| {
                        // never in sync with bytes still on the disk: out of sync and tried again
                        if cf::state(&p).is_some_and(|s| s.hydrated()) {
                            let _ = cf::not_in_sync(&p);
                            return Err(Busy::Open);
                        }
                        Ok(())
                    }),
                    _ => self.convert_new(&rel, &p),
                }
            } else {
                Err(Busy::Open)
            };
            match r {
                Ok(()) => {}
                Err(Busy::Open) => open.push(rel),
                // whatever failed: still on the disk, tried again at every turn
                Err(Busy::Other(e)) => {
                    eprintln!("drive: {rel} not taken off the disk yet: {e}");
                    open.push(rel);
                }
            }
        }
        lock(&self.still_open).extend(open.iter().cloned());
        open
    }

    // a new file whose bytes are sealed in the staging: a dehydrated
    // placeholder of no version, until its staged save is taken in
    fn convert_new(&self, rel: &str, p: &Path) -> Result<(), Busy> {
        let tree = lock(&self.told).clone();
        let Ok(Target::Store(s)) = target_at(&tree, rel) else { return Err(Busy::Other("not a file of the drive".into())) };
        let n = Node {
            id: tree_id(&s, false),
            parent: None,
            name: s.name().to_string(),
            kind: Kind::File,
            size: 0,
            created: 0,
            modified: 0,
            version: None,
            read_only: false,
            fixed: false,
            conflict: false,
            photo: None,
            home: commonty_drive::tree::Home::Own(s.path.clone().into_bytes()),
        };
        cf::convert(p, &n, true).map_err(cf::busy)
    }

    // whether a changed file's copy as it is now is sealed in the staging
    // (a space's file is kept in its sealed scratch, under a key in memory:
    // it has no staged save of its own)
    fn sealed(&self, rel: &str) -> bool {
        let changed = cf::state(&self.path(rel)).map_or(0, |s| s.changed);
        let space = matches!(target_at(&lock(&self.told), rel), Ok(Target::Store(s)) if s.root != Root::Own);
        let copies = lock(&self.copies);
        copies.iter().any(|(id, (r, c))| key(r) == key(rel) && *c == changed && self.local.scratch(*id).is_some_and(|s| space || s.durable().is_some()))
    }

    /// The unlock: every pinned file put back on the disk from its sealed
    /// chunks, before anything else, with no download
    pub fn restore_pins(&self) {
        let tree = self.local.snap().tree.clone();
        let ids: Vec<Id> = tree.nodes().filter(|n| n.kind == Kind::File && self.host.pinned(&n.id)).map(|n| n.id.clone()).collect();
        lock(&self.hydrate).extend(ids);
        self.hydrate_now();
    }

    /// The pinned files due on the disk fetched into it
    pub fn hydrate_now(&self) {
        let ids: Vec<Id> = std::mem::take(&mut *lock(&self.hydrate)).into_iter().collect();
        let tree = self.local.snap().tree.clone();
        for id in ids {
            if tree.get(&id).is_none_or(|n| n.kind != Kind::File) || !self.host.pinned(&id) {
                continue;
            }
            let p = self.path(&rel_path(&tree, &id));
            match cf::state(&p) {
                Some(s) if s.placeholder && !s.hydrated() => {
                    if let Err(e) = cf::hydrate(&p) {
                        eprintln!("drive: a pinned file not put back yet: {e}");
                        lock(&self.hydrate).insert(id);
                    }
                }
                _ => {}
            }
        }
    }

    /// Files out of the budget taken off the disk (a file open now later)
    pub fn evict(&self, ids: &[Id]) {
        let tree = lock(&self.told).clone();
        let mut later = lock(&self.evict_later);
        for id in ids {
            if tree.get(id).is_some() && !self.host.pinned(id) {
                later.insert(rel_path(&tree, id));
            }
        }
        let todo: Vec<String> = std::mem::take(&mut *later).into_iter().collect();
        for rel in todo {
            let p = self.path(&rel);
            if cf::state(&p).is_some_and(|s| s.placeholder && s.in_sync && s.hydrated()) && cf::dehydrate(&p) == Err(Busy::Open) {
                later.insert(rel);
            }
        }
    }

    /// "Keep on this device" set from the app: the placeholder's pin set
    /// the same, and read back
    pub fn keep(&self, id: &Id, on: bool) -> Result<(), String> {
        let tree = self.local.snap().tree.clone();
        if tree.get(id).is_none() {
            return Err("no such file".into());
        }
        let p = self.path(&rel_path(&tree, id));
        cf::set_pin(&p, on)?;
        let now = cf::state(&p).is_some_and(|s| s.pinned());
        if now != on {
            return Err("Windows kept the pin as it was".into());
        }
        if on {
            lock(&self.hydrate).extend(tree.files_in(id).into_iter().map(|f| f.id.clone()));
            self.host.kick();
        }
        Ok(())
    }

    /// This device was removed from the account: the kept chunks go and
    /// the placeholders with them; a change not committed stays
    pub fn revoked(&self) {
        self.local.revoked();
        let mut all = cf::walk(&self.root);
        all.sort_by_key(|(r, _)| std::cmp::Reverse(r.matches('\\').count()));
        for (_, p) in all {
            if let Some(s) = cf::state(&p) {
                if s.placeholder && (s.in_sync || s.folder) {
                    let _ = cf::remove(&p, s.folder);
                }
            }
        }
        *lock(&self.told) = Arc::new(Tree::default());
    }
}

impl Callbacks for Cb {
    fn fetch(&self, ident: Option<Identity>, rel: &str, offset: u64, len: u64, give: &mut win::Give<'_>) -> Result<(), Fail> {
        let d = self.0.upgrade().ok_or(Fail::Failed)?;
        let ident = ident.ok_or(Fail::Failed)?;
        let k = key(rel);
        let ahead = lock(&d.ends).get(&k) == Some(&offset);
        let r = win::fetch(&d.local, &ident, rel, offset, len, ahead, give);
        match r {
            Ok(end) => {
                lock(&d.ends).insert(k, end);
                if let Some(n) = node_of(&d.local.snap().tree, &ident, rel) {
                    d.host.fetched(&n.id, n.size);
                    // only a pinned file keeps its sealed chunks too: the system holds the rest
                    if !d.host.pinned(&n.id) {
                        d.local.kept.drop_file(&n.id);
                    }
                }
                Ok(())
            }
            Err(FetchErr::Locked) => Err(Fail::Locked),
            Err(FetchErr::Offline) => {
                d.host.tell(Notice::Offline(rel.to_string()));
                Err(Fail::Offline)
            }
            Err(FetchErr::Late) => Err(Fail::Late),
            Err(FetchErr::Failed(e)) => {
                eprintln!("drive: {rel} not fetched: {e}");
                Err(Fail::Failed)
            }
        }
    }

    fn delete(&self, rel: &str, _folder: bool, program: &str) -> bool {
        let Some(d) = self.0.upgrade() else { return false };
        if win::may_change(&d.local.snap().tree, rel).is_err() {
            return false;
        }
        lock(&d.callers).insert(key(rel), (program.to_string(), false));
        true
    }

    fn rename(&self, from: &str, to: Option<&str>, _folder: bool, program: &str) -> bool {
        let Some(d) = self.0.upgrade() else { return false };
        if win::may_rename(&d.local.snap().tree, from, to).is_err() {
            return false;
        }
        lock(&d.callers).insert(key(from), (program.to_string(), to.is_none()));
        true
    }

    fn closed(&self, rel: &str) {
        let Some(d) = self.0.upgrade() else { return };
        let k = key(rel);
        let waits = lock(&d.dirty).iter().any(|r| key(r) == k) || lock(&d.still_open).iter().any(|r| key(r) == k) || lock(&d.evict_later).iter().any(|r| key(r) == k);
        if waits {
            d.closed.store(true, Ordering::SeqCst);
            d.host.kick();
        }
    }
}

/// Why the folder is not there, for the Files screen to show
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Problem {
    #[default]
    None,
    Failed(String),
}

pub(crate) struct Windows {
    drive: Arc<WinDrive>,
    app: AppHandle,
    storage: PathBuf,
    id: Mutex<Option<String>>,
    problem: Mutex<Problem>,
    kick: (Mutex<bool>, Condvar),
    leftovers: Mutex<Option<Vec<String>>>,
    found: AtomicBool,
    told: Mutex<Vec<commonty_drive::guard::Question>>,
    spaces: HeldSpaces,
    // the lock's pass is due, and the unlock's
    locking: AtomicBool,
    restoring: AtomicBool,
    last_retry: Mutex<Instant>,
}

static WINDOWS: OnceLock<Arc<Windows>> = OnceLock::new();

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(FOLDER))
}

struct AppHost {
    app: AppHandle,
}

impl AppHost {
    fn device(&self) -> tauri::State<'_, Device> {
        self.app.state::<Device>()
    }
}

impl Host for AppHost {
    fn offline(&self) -> bool {
        !self.device().net.answering_any()
    }
    fn tell(&self, n: Notice) {
        common::tell(&self.app, n);
    }
    fn kick(&self) {
        if let Some(w) = WINDOWS.get() {
            w.kick();
        }
    }
    fn now(&self) -> u64 {
        crate::device::now()
    }
}

impl WinHost for AppHost {
    fn pinned(&self, id: &Id) -> bool {
        super::held_cache(&self.device().dir, |c| c.pinned(id), false).unwrap_or(false)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Result<(), String> {
        let device = self.device();
        let room = super::room(&device);
        let r = super::held_cache(
            &device.dir,
            |c| {
                if on {
                    c.pin(tree, id, room).map(|_| ()).map_err(|e| e.to_string())
                } else {
                    c.unpin(tree, id);
                    Ok(())
                }
            },
            true,
        );
        r.unwrap_or_else(|| Err("locked".into()))
    }
    fn fetched(&self, id: &Id, bytes: u64) {
        super::held_cache(&self.device().dir, |c| c.fetched(id, bytes), false);
    }
}

impl Windows {
    fn kick(&self) {
        *lock(&self.kick.0) = true;
        self.kick.1.notify_all();
    }

    fn wait(&self, d: Duration) {
        let mut k = lock(&self.kick.0);
        if !*k {
            k = self.kick.1.wait_timeout(k, d).unwrap_or_else(|e| e.into_inner()).0;
        }
        *k = false;
    }

    fn turn_on(&self) {
        *lock(&self.problem) = Problem::None;
        let id = cf::root_id("main");
        let icon = std::env::current_exe().map(|p| format!("{},0", p.display())).unwrap_or_default();
        let r = std::fs::create_dir_all(&self.drive.root)
            .map_err(|e| e.to_string())
            .and_then(|_| cf::restrict_to_user(&self.drive.root))
            .and_then(|_| cf::register(&self.drive.root, &id, "Commonty", &icon))
            .and_then(|_| self.drive.connect());
        match r {
            Ok(()) => {
                *lock(&self.id) = Some(id);
                // every placeholder made again from the tree as it is
                *lock(&self.drive.told) = Arc::new(Tree::default());
                self.drive.apply();
            }
            Err(e) => {
                *lock(&self.problem) = Problem::Failed(e);
                cf::unregister(&id);
            }
        }
    }

    // the switch turned off: nothing downloaded stays behind it, as at the lock
    fn turn_off(&self) {
        let now = crate::device::now();
        let storage = self.storage.clone();
        self.drive.switch_off(&|l| common::keep_staged(l, &storage, now));
        if let Some(id) = lock(&self.id).take() {
            cf::unregister(&id);
        }
    }

    pub fn status(&self, on: bool) -> Value {
        let problem = match &*lock(&self.problem) {
            Problem::None => Value::Null,
            Problem::Failed(e) => json!({ "failed": e }),
        };
        json!({ "on": on, "mounted": self.drive.connected(), "path": self.drive.root, "problem": problem })
    }

    fn turn(&self, device: &Device) {
        let on = device.settings().drive;
        if on != self.drive.connected() {
            if on {
                self.turn_on()
            } else {
                self.turn_off()
            }
        }
        if !self.drive.connected() {
            return;
        }
        let now = crate::device::now();
        if self.locking.swap(false, Ordering::SeqCst) {
            let storage = self.storage.clone();
            let open = self.drive.lock(&|l| common::keep_staged(l, &storage, now));
            if !open.is_empty() {
                self.drive.host.tell(Notice::StillOpen(open));
            }
        }
        self.drive.events();
        common::keep_staged(&self.drive.local, &self.storage, now);
        if device.session().is_none() {
            let mut last = lock(&self.last_retry);
            let waiting = !lock(&self.drive.still_open).is_empty();
            if waiting && (last.elapsed() >= RETRY || self.drive.closed.swap(false, Ordering::SeqCst)) {
                *last = Instant::now();
                self.drive.retry_open();
            }
            return;
        }
        if super::with_cache(device, |_| (), false).is_err() {
            return;
        }
        if self.restoring.swap(false, Ordering::SeqCst) {
            // unlocked again: what was open at the lock may stay
            lock(&self.drive.still_open).clear();
            self.drive.restore_pins();
        }
        self.drive.apply();
        self.read_spaces(device);
        if let Some((snap, report)) = common::commit(&self.drive.local, device, &self.leftovers, &self.found, &self.spaces) {
            self.drive.take(snap);
            if let Some(r) = report {
                self.drive.after_commit(&r);
            }
            common::drop_staged(&self.drive.local, &self.storage);
        }
        self.drive.settle();
        self.questions();
        self.cache(device);
        self.drive.hydrate_now();
    }

    fn read_spaces(&self, device: &Device) {
        if !crate::org::ORGANISATIONS || !self.spaces.due(SPACES_EVERY) {
            return;
        }
        let Some(sitting) = device.session() else { return };
        match common::read_spaces(device) {
            Ok(s) => {
                if !self.spaces.keep(s, || device.session() == Some(sitting)) {
                    return;
                }
                let spaces = self.spaces.get();
                if let Ok(snap) = device.with_client_lent(|c| Ok(common::snapshot_with(c, true, &spaces))) {
                    self.drive.take(snap);
                }
            }
            Err(e) => eprintln!("drive: spaces not read: {e}"),
        }
    }

    fn questions(&self) {
        let qs = lock(&self.drive.local.stage).guard.questions(crate::device::now());
        let mut told = lock(&self.told);
        for q in &qs {
            if !told.contains(q) {
                self.drive.host.tell(Notice::Question(q.clone()));
            }
        }
        *told = qs;
    }

    fn cache(&self, device: &Device) {
        let local = &self.drive.local;
        let snap = local.snap();
        let others = crate::photos::recent_held(device) + crate::movies::recent_held(device) + crate::map::held(device) + crate::git::held(device);
        let room = super::room(device);
        let Some((_, evicted)) = super::held_cache(&device.dir, |c| common::cache_turn(local, c, &snap, room, others), false) else { return };
        self.drive.evict(&evicted);
        // every pinned file kept whole as sealed chunks too, for the unlock
        let fetch: Vec<Id> = snap.tree.nodes().filter(|n| n.kind == Kind::File && self.drive.host.pinned(&n.id) && local.kept.bytes_of(&n.id) < n.size).map(|n| n.id.clone()).collect();
        let offline = || !device.net.answering_any();
        for (id, b) in common::fetch_pinned(local, &snap, &fetch, &offline) {
            super::held_cache(&device.dir, |c| c.fetched(&id, b), false);
            lock(&self.drive.hydrate).insert(id);
        }
    }
}

/// The drive started with the app (not in its tests, the walk or the frame
/// test): the folder registered and connected while the switch is on
pub(crate) fn start(app: &AppHandle) {
    if crate::walk::on() || crate::agenttest::on() || crate::frametest::on() {
        return;
    }
    let Some(root) = folder() else { return };
    let device = app.state::<Device>();
    let dir = device.storage_dir().join("drive");
    // a scratch from before has lost its key with the process: nothing in it opens
    if let Ok(rd) = std::fs::read_dir(dir.join("scratch")) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let leftovers = commonty_storage::staging::items(&device.storage_dir()).unwrap_or_default();
    let drive = WinDrive::new(&root, &dir, Arc::new(AppHost { app: app.clone() }));
    let w = Arc::new(Windows {
        drive,
        app: app.clone(),
        storage: device.storage_dir(),
        id: Mutex::new(None),
        problem: Mutex::new(Problem::None),
        kick: (Mutex::new(false), Condvar::new()),
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
        spaces: HeldSpaces::default(),
        locking: AtomicBool::new(false),
        restoring: AtomicBool::new(false),
        last_retry: Mutex::new(Instant::now()),
    });
    if WINDOWS.set(w.clone()).is_err() {
        return;
    }
    std::thread::spawn(move || loop {
        w.wait(Duration::from_secs(2));
        if crate::testexit::stopping() {
            w.turn_off();
            return;
        }
        let device = w.app.state::<Device>();
        w.turn(&device);
    });
}

/// At an unlock or a sync, the client in hand: the tree and plans anew
/// (the placeholders follow on the worker); the first unlocked one puts
/// the pinned files back
pub(crate) fn synced(device: &Device, c: &commonty_storage::client::Client) {
    let Some(w) = WINDOWS.get() else { return };
    let unlocked = device.session().is_some();
    let spaces = w.spaces.get();
    let was = w.drive.local.snap().unlocked;
    w.drive.swap(common::snapshot_with(c, unlocked, &spaces));
    if unlocked && !was {
        w.restoring.store(true, Ordering::SeqCst);
    }
    w.kick();
}

/// Locked: the plans and their keys go at once; the worker takes every
/// downloaded copy off the disk
pub(crate) fn locked() {
    if let Some(w) = WINDOWS.get() {
        w.spaces.forget();
        w.drive.local.lock_snap();
        w.locking.store(true, Ordering::SeqCst);
        w.kick();
    }
}

/// This device was removed from the account (Threats: a revoked device)
pub(crate) fn revoked() {
    if let Some(w) = WINDOWS.get() {
        w.spaces.forget();
        w.drive.revoked();
    }
}

pub(crate) fn status(device: &Device) -> Value {
    let on = device.settings().drive;
    match WINDOWS.get() {
        Some(w) => {
            w.kick();
            w.status(on)
        }
        None => json!({ "on": on, "mounted": false, "path": folder(), "problem": Value::Null }),
    }
}

/// "Delete them" or "Put them back", for a program the drive stopped
pub(crate) fn answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    let w = WINDOWS.get().ok_or("the drive is not running")?;
    let back = w.drive.local.answer(program, delete, upto);
    w.drive.put_back(&back);
    Ok(json!({ "putBack": back.len() }))
}

/// "Keep on this device" from the Files screen: the placeholder's pin too
pub(crate) fn keep(id: &Id, on: bool) -> Result<(), String> {
    match WINDOWS.get() {
        Some(w) if w.drive.connected() => w.drive.keep(id, on),
        _ => Ok(()),
    }
}

/// At an unlock, with the drive running: its leftovers taken in
pub(crate) fn take_leftovers_now(client: &mut commonty_storage::client::Client) -> bool {
    let Some(w) = WINDOWS.get() else { return false };
    common::take_leftovers(&w.leftovers, client);
    true
}
