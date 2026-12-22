//! The drive's worker in the app, on Linux, Windows and Android
//! (files-drive.md): the tree and the plans taken from the client while a
//! sync or an unlock has it in hand; staged changes committed with the
//! client lent between the sync's steps; what is pinned fetched, the rest
//! evicted within the budget; the spaces read again; the mass-change
//! questions told. Each system shows the folder its own way (a `Surface`:
//! the FUSE mount on Linux, the Cloud Files sync root on Windows, the
//! DocumentsProvider on Android). No call from the system waits on any of
//! it.
use super::local::{lock, Host, Layer, Local, Notice, Snap};
use super::read::{self, Chunked, Env, Source};
use commonty_app_device::device::Device;
use commonty_app_org::prelude::*;
use commonty_drive::client::Own;
use commonty_drive::names::System;
use commonty_drive::retry::Retry;
use commonty_drive::space::SpaceStore;
use super::content::DeviceSpaces;
use commonty_drive::stage::{Batch, Op, Report};
use commonty_drive::store::{DriveStore, Root, Spot, StageId};
use commonty_drive::tree::{self, Id, Kind, Sources, Tree};
use commonty_drive::VersionId;
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

// how often the spaces' listings are read again while unlocked
const SPACES_EVERY: Duration = Duration::from_secs(120);

/// How a system shows the folder: what the worker needs of it. Each step
/// but `changed` runs on the worker
pub(crate) trait Surface: Layer {
    /// the folder is in the system's file manager now
    fn shown(&self) -> bool;
    /// shown or taken away, as the switch says (`storage`: where a change
    /// not committed is sealed first)
    fn show(&self, on: bool, storage: &Path);
    /// a new snapshot in, on any thread: what to tell the system, kept for
    /// `flush`
    fn changed(&self, _old: &Snap, _new: &Snap) {}
    /// first in each turn: what was kept told, the system's own news taken in
    fn flush(&self, _storage: &Path) {}
    /// each turn while locked
    fn idle(&self) {}
    /// each turn while unlocked, before the commit
    fn unlocked(&self) {}
    /// a snapshot the worker itself took in (a commit, the spaces read)
    fn taken(&self) {}
    /// what a commit made, before its scratches go
    fn committed(&self, _r: &Report) {}
    /// what a commit made, before the listing after it is taken in
    fn made(&self, _r: &Report) {}
    /// each unlocked turn, after the commit
    fn settled(&self) {}
    /// files out of the budget: their bytes taken off the disk
    fn evicted(&self, _ids: &[Id]) {}
    /// the pinned files to fetch into the sealed chunks, of those the cache
    /// names as not kept
    fn to_fetch(&self, _snap: &Snap, not_kept: Vec<Id>) -> Vec<Id> {
        not_kept
    }
    /// a pinned file fetched whole
    fn fetched(&self, _id: &Id) {}
    /// last in each unlocked turn
    fn done(&self) {}
    /// the folder as the Files screen shows it
    fn status(&self, on: bool) -> Value;
    /// the device locked: the plans and their keys go at once
    fn locked(&self) {
        self.local().lock_snap();
    }
    /// this device was removed from the account
    fn revoked(&self) {
        self.local().revoked();
    }
    /// the first unlocked snapshot after a lock
    fn unlocking(&self) {}
    /// deletions "Put them back" restored
    fn put_back(&self, _spots: &[Spot]) {}
    /// "Free up space": the files' kept bytes off the disk; the files freed now
    fn free_up(&self, ids: &[Id]) -> Vec<Id> {
        for id in ids {
            self.local().kept.drop_file(id);
        }
        ids.to_vec()
    }
    /// "Keep on this device" set from the app, the system's own pin too
    fn keep(&self, _id: &Id, _on: bool) -> Result<(), String> {
        Ok(())
    }
}

pub(crate) struct Worker {
    app: AppHandle,
    pub surface: Box<dyn Surface>,
    storage: PathBuf,
    kick: (Mutex<bool>, Condvar),
    // staging items from before this run, taken in at the first unlock
    leftovers: Mutex<Option<Vec<String>>>,
    // the chunks kept before a restart found again once
    found: AtomicBool,
    told: Mutex<Vec<commonty_drive::guard::Question>>,
    spaces: HeldSpaces,
    // the files told as waiting to upload
    waiting: Mutex<std::collections::HashSet<Spot>>,
    // when each root that said "not now" is asked again (retry.rs)
    retry: Mutex<Retry>,
    // whether a box answered at the last turn: back, the pauses end
    answering: AtomicBool,
}

static WORKER: OnceLock<Arc<Worker>> = OnceLock::new();

/// What the layers need of the app: the device's state, never held by a
/// call from the system longer than it takes to read it
pub(crate) struct AppBackend {
    app: AppHandle,
}

impl AppBackend {
    fn device(&self) -> tauri::State<'_, Device> {
        self.app.state::<Device>()
    }

    fn pinned(&self, id: &Id) -> bool {
        super::held_cache(&self.device().dir, |c| c.pinned(id), false).unwrap_or(false)
    }

    // "Keep on this device" on or off in the drive's pins; off is "Free up
    // space": the kept chunks go now (None: locked)
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Option<Result<(), commonty_drive::cache::NoRoom>> {
        let device = self.device();
        let room = super::room(&device);
        let r = super::held_cache(
            &device.dir,
            |c| {
                if on {
                    c.pin(tree, id, room).map(|_| ())
                } else {
                    c.unpin(tree, id);
                    Ok(())
                }
            },
            true,
        );
        if !on && r.is_some() {
            if let Some(w) = WORKER.get() {
                let ids: Vec<Id> = tree.files_in(id).iter().map(|n| n.id.clone()).collect();
                for f in w.surface.free_up(&ids) {
                    super::held_cache(&device.dir, |c| c.freed(&f), false);
                }
            }
        }
        r
    }

    fn fetched(&self, id: &Id, kept: u64) {
        super::held_cache(&self.device().dir, |c| c.fetched(id, kept), false);
    }
}

impl Host for AppBackend {
    fn offline(&self) -> bool {
        !self.device().net.answering_any()
    }
    fn tell(&self, n: Notice) {
        tell(&self.app, n);
    }
    fn kick(&self) {
        if let Some(w) = WORKER.get() {
            w.kick();
        }
    }
    fn now(&self) -> u64 {
        commonty_app_device::device::now()
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl super::fs::Backend for AppBackend {
    fn pinned(&self, id: &Id) -> bool {
        AppBackend::pinned(self, id)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> super::fs::Res<()> {
        use super::posix::Errno;
        match AppBackend::pin(self, tree, id, on) {
            Some(Ok(())) => Ok(()),
            Some(Err(_)) => Err(Errno::ENOSPC),
            None => Err(Errno::EACCES),
        }
    }
    fn opened(&self, id: &Id, kept: u64) {
        super::held_cache(&self.device().dir, |c| c.opened(id, kept), false);
    }
    fn fetched(&self, id: &Id, kept: u64) {
        AppBackend::fetched(self, id, kept);
    }
    fn closed(&self, id: &Id) {
        super::held_cache(&self.device().dir, |c| c.closed(id), false);
    }
}

#[cfg(windows)]
impl super::windows::WinHost for AppBackend {
    fn pinned(&self, id: &Id) -> bool {
        AppBackend::pinned(self, id)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Result<(), String> {
        match AppBackend::pin(self, tree, id, on) {
            Some(r) => r.map_err(|e| e.to_string()),
            None => Err("locked".into()),
        }
    }
    fn fetched(&self, id: &Id, bytes: u64) {
        AppBackend::fetched(self, id, bytes);
    }
}

// the window told through the drive's notes (drive_notes.rs), which the
// page reads on `commonty-drive`; a file opened while locked shows the
// unlock window
fn tell(app: &AppHandle, n: Notice) {
    use crate::drive_notes as notes;
    match n {
        Notice::Unlock => notes::open_locked(app, Some("")),
        Notice::Offline(name) => notes::offline_open(app, &name),
        Notice::Refused(at, why) => notes::sync_error(app, record_of(&at), &at.path, Some(&why)),
        Notice::Syncing(at, pct) => notes::syncing(app, record_of(&at), &at.path, pct),
        Notice::Waiting(at, on) => notes::waiting(app, record_of(&at), &at.path, on),
        Notice::ViewOnly(at, kept) => {
            let Some(record) = record_of(&at) else { return };
            let name = WORKER.get().and_then(|w| w.spaces.get().spaces.iter().find(|s| s.record == record).map(|s| s.name.clone())).unwrap_or_default();
            if kept {
                notes::view_only(app, record, &name, &at.path);
            } else {
                notes::view_only_refused(app, record, &name, &at.path);
            }
        }
        Notice::Question(q) => notes::mass(app, Some(notes::Mass { program: q.program, deleted: q.deletions as u64, changed: q.rewrites as u64, upto: q.upto })),
        Notice::StillOpen(names) => notes::open_at_lock(app, names),
        // no note of its own on the page yet (files-drive.md, Not yet)
        Notice::PlainLeft(names) => eprintln!("drive: {} files open when the drive was turned off were left on the disk", names.len()),
        Notice::Restoring(at) => notes::restoring(app, at),
    }
}

// the space a place is in, None for the person's own files
fn record_of(at: &Spot) -> Option<&str> {
    match &at.root {
        Root::Own => None,
        Root::Space(r) => Some(r),
    }
}

/// A refusal a space's edge gave, or the stage's own for a space now read
/// only: the change stays on this device, marked view only
pub(crate) fn refused_notice(at: Spot, why: String) -> Notice {
    let view_only = why == commonty_drive::stage::Refused::ReadOnly.to_string() || why.contains("may only read");
    if view_only && matches!(at.root, Root::Space(_)) {
        Notice::ViewOnly(at, true)
    } else {
        Notice::Refused(at, why)
    }
}

/// The spaces the person belongs to, as last read on the worker: each
/// one's Files listing and rung, a reader for each file, and the shared
/// namespace each file is in
#[derive(Default)]
pub(crate) struct Spaces {
    pub spaces: Vec<tree::Space>,
    pub readers: HashMap<Spot, Arc<dyn Chunked>>,
    pub things: HashMap<Spot, String>,
}

/// The tree as the drive shows it and each own file's plan, from the
/// client in hand: the catalog alone
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn snapshot(c: &Client, unlocked: bool) -> Snap {
    snapshot_with(c, unlocked, &Spaces::default())
}

/// The same with the spaces as last read
pub(crate) fn snapshot_with(c: &Client, unlocked: bool, spaces: &Spaces) -> Snap {
    let files = c.list().into_iter().map(commonty_drive::client::file).collect();
    let folders = c.folders().into_iter().map(String::into_bytes).collect();
    // the Photos folder's files come with their own step
    let tree = tree::build(&Sources { files, folders, spaces: spaces.spaces.clone(), ..Default::default() }, System::here());
    let (plans, shared) = if unlocked {
        let names: Vec<String> = tree.nodes().filter(|n| n.kind == Kind::File).filter_map(|n| match &n.home {
            tree::Home::Own(p) => String::from_utf8(p.clone()).ok(),
            _ => None,
        }).collect();
        (c.plans_of(names.iter().map(String::as_str)), spaces.readers.clone())
    } else {
        Default::default()
    };
    let lineage = Arc::new(c.cat.index.versions.iter().map(|v| (v.id, (v.parent, v.deleted))).collect());
    Snap { tree: Arc::new(tree), plans, unlocked, shared, lineage }
}

/// A file a shared namespace holds: its name, size, time, version and reader
pub(crate) type Found = (String, u64, u64, Option<VersionId>, Arc<dyn Chunked>);

/// One space's namespaces merged into its listing. A name more than one
/// namespace holds is shown by none: neither may read as, or be written
/// through as, the other (the Files screen asks which one, shared_view)
pub(crate) fn merge(record: &str, found: Vec<(String, Vec<Found>)>, out: &mut Spaces) -> Vec<tree::File> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, got) in &found {
        for (name, ..) in got {
            *seen.entry(name.clone()).or_default() += 1;
        }
    }
    let mut files = Vec::new();
    for (thing, got) in found {
        for (name, size, time, version, reader) in got {
            if seen[&name] > 1 {
                eprintln!("drive: a name in two of a space's shared folders is not shown");
                continue;
            }
            let spot = Spot::space(record, &name);
            files.push(tree::File { path: name.into_bytes(), version, size, time, conflict: false });
            out.readers.insert(spot.clone(), reader);
            out.things.insert(spot, thing.clone());
        }
    }
    files
}

/// The spaces as last read in this sitting, and when: gone at the lock
/// and when the device is revoked, and read again before any of their
/// readers comes back
#[derive(Default)]
pub(crate) struct HeldSpaces {
    // the spaces, and when they were read (None: to read now)
    held: Mutex<(Arc<Spaces>, Option<Instant>)>,
}

impl HeldSpaces {
    pub fn get(&self) -> Arc<Spaces> {
        lock(&self.held).0.clone()
    }

    /// Never read since the unlock, or not for `every`
    pub fn due(&self, every: Duration) -> bool {
        lock(&self.held).1.is_none_or(|t| t.elapsed() >= every)
    }

    /// Spaces just read, kept if `still` (the sitting they were read in is
    /// the device's still), checked with them held so a lock's `forget`
    /// comes after
    pub fn keep(&self, s: Spaces, still: impl FnOnce() -> bool) -> bool {
        let mut h = lock(&self.held);
        if !still() {
            return false;
        }
        *h = (Arc::new(s), Some(Instant::now()));
        true
    }

    /// Locked or revoked: every reader and its keys go
    pub fn forget(&self) {
        *lock(&self.held) = (Arc::new(Spaces::default()), None);
    }
}

/// The spaces read again: the organisations the person is in, each one's
/// Files listing and a reader for each file. On the worker: it asks the
/// users service and opens each shared namespace
pub(crate) fn read_spaces(device: &Device) -> Result<Spaces, String> {
    use commonty_accounts_core::access::{Rung, Service};
    let orgs = device.org(&commonty_app_core::org::Org::List)?;
    let mut out = Spaces::default();
    for o in orgs.as_array().into_iter().flatten().filter(|o| o["error"].is_null()) {
        let (Some(record), Some(name)) = (o["id"].as_str(), o["title"].as_str()) else { continue };
        let reaches = o["sections"].as_array().is_some_and(|s| s.iter().any(|x| x == "files"));
        if !reaches {
            continue;
        }
        let hidden = o["hidden"].as_array().is_some_and(|s| s.iter().any(|x| x == "files"));
        let rung = if o["filesWrite"] == true { Rung::Write } else { Rung::Read };
        let mut found = Vec::new();
        for ns in device.shared_namespaces(record, Service::Files)? {
            let thing = ns.thing.clone();
            let got = device.with_shared(ns, false, |content| {
                let mut got = Vec::new();
                for e in content.entries() {
                    let reader = content.range_file(&e.name)?;
                    let version = Some(commonty_drive::space::version_id(reader.version()));
                    got.push((e.name, e.size, e.time, version, Arc::new(reader) as Arc<dyn Chunked>));
                }
                Ok(got)
            })?;
            found.push((thing, got));
        }
        let files = merge(record, found, &mut out);
        out.spaces.push(tree::Space { record: record.into(), name: name.into(), rung, files_hidden: hidden, files, folders: vec![] });
    }
    Ok(out)
}

impl Worker {
    pub fn kick(&self) {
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

    fn local(&self) -> &Local {
        self.surface.local()
    }

    // a new snapshot in on the worker, and what changed told to the system
    fn take(&self, s: Snap) {
        let old = self.local().swap(s);
        let new = self.local().snap();
        self.surface.changed(&old, &new);
        self.surface.taken();
        self.kick();
    }

    // one pass of the worker
    fn turn(&self, device: &Device) {
        let on = device.settings().drive;
        if on != self.surface.shown() {
            self.surface.show(on, &self.storage);
        }
        if !self.surface.shown() {
            return;
        }
        self.surface.flush(&self.storage);
        keep_staged(self.local(), &self.storage, commonty_app_device::device::now());
        // a change undone (a file deleted before it went) leaves the staging
        // at once, locked or offline too: never back after a restart
        drop_staged(self.local(), &self.storage);
        tell_waiting(self.local(), &mut lock(&self.waiting));
        if device.session().is_none() {
            self.surface.idle();
            return;
        }
        if super::with_cache(device, |_| (), false).is_err() {
            return;
        }
        let up = device.net.answering_any();
        if up && !self.answering.swap(up, Ordering::SeqCst) {
            lock(&self.retry).changed();
        }
        self.answering.store(up, Ordering::SeqCst);
        self.surface.unlocked();
        self.settle();
        self.read_spaces(device);
        self.local().record_restored(commonty_app_device::device::now());
        self.commit(device);
        self.surface.settled();
        self.questions();
        self.cache(device);
        self.surface.done();
    }

    // scratches that read what they were from the boxes copied in first, so
    // the commit reads nothing but this device's disk
    fn settle(&self) -> bool {
        let fs = self.local();
        let ids: Vec<StageId> = lock(&fs.stage).staged_files().into_iter().map(|f| f.1).collect();
        let mut all = true;
        for id in ids {
            if let Some(s) = fs.scratch(id).filter(|s| s.writers() == 0 && s.waits_on_boxes()) {
                all &= s.settle().is_ok();
            }
        }
        all
    }

    fn commit(&self, device: &Device) {
        let fs = self.local();
        let now = commonty_app_device::device::now();
        let ms = now_ms();
        let leftovers = lock(&self.leftovers).as_ref().is_some_and(|l| !l.is_empty());
        let held = lock(&self.retry).held(ms);
        let due = due(fs, &held, now);
        if !due && !leftovers && self.found.load(Ordering::SeqCst) {
            return;
        }
        // nothing waits on the boxes once the client is held
        let waiting = lock(&fs.stage).staged_files().iter().any(|f| fs.scratch(f.1).is_some_and(|s| s.waits_on_boxes()));
        let spaces = self.spaces.get();
        let mut batch = (due && !waiting).then(|| {
            let mut b = take(fs, now);
            b.hold(held.iter().cloned());
            b
        });
        let done = device.with_client_lent(|client| {
            take_leftovers(&self.leftovers, fs, client);
            if let Some(b) = batch.as_mut() {
                run_own(fs, b, client);
            }
            Ok(())
        });
        let report = batch.map(|mut b| {
            if done.is_ok() {
                let staged = staged_reader(fs);
                let open = DeviceSpaces(device);
                run_spaces(&mut b, &mut SpaceStore { spaces: &open, listing: &spaces.spaces, things: &spaces.things, staged: &staged });
            }
            finish_pass(fs, &self.retry, b, &held, now, ms, chance())
        });
        let done = device.with_client_lent(|client| Ok((report, snapshot_with(client, true, &spaces))));
        let Ok((report, snap)) = done else { return };
        if !self.found.swap(true, Ordering::SeqCst) {
            // the chunks kept before a restart, found by the plans
            for n in snap.tree.nodes().filter(|n| n.kind == Kind::File) {
                if let tree::Home::Own(p) = &n.home {
                    if let Some(plan) = std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)) {
                        fs.kept.found(&n.id, &*plan);
                        let b = fs.kept.bytes_of(&n.id);
                        if b > 0 {
                            super::held_cache(&device.dir, |c| c.fetched(&n.id, b), false);
                        }
                    }
                }
            }
            fs.kept.clear_unknown();
        }
        if let Some(r) = &report {
            self.surface.made(r);
        }
        self.take(snap);
        if let Some(r) = report {
            for (s, why) in r.refused.iter().cloned() {
                fs.host().tell(refused_notice(s, why));
            }
            self.surface.committed(&r);
        }
        drop_staged(fs, &self.storage);
        tell_waiting(fs, &mut lock(&self.waiting));
    }

    // the spaces read again every few minutes while unlocked (a grant taken
    // back takes its folder and what was kept of it at the next one)
    fn read_spaces(&self, device: &Device) {
        if !commonty_app_org::org::ORGANISATIONS || !self.spaces.due(SPACES_EVERY) {
            return;
        }
        let Some(sitting) = device.session() else { return };
        match read_spaces(device) {
            // kept only if the sitting it began in is still the device's: a
            // lock meanwhile took the readers, and none come back after it
            Ok(s) => {
                if !self.spaces.keep(s, || device.session() == Some(sitting)) {
                    return;
                }
                let spaces = self.spaces.get();
                if let Ok(snap) = device.with_client_lent(|c| Ok(snapshot_with(c, true, &spaces))) {
                    self.take(snap);
                }
            }
            Err(e) => eprintln!("drive: spaces not read: {e}"),
        }
    }

    fn questions(&self) {
        let qs = lock(&self.local().stage).guard.questions(commonty_app_device::device::now());
        let mut told = lock(&self.told);
        for q in &qs {
            if !told.contains(q) {
                self.local().host().tell(Notice::Question(q.clone()));
            }
        }
        *told = qs;
    }

    // the budget shared with the other recent caches, what is pinned
    // fetched, what left the tree or the budget taken off
    fn cache(&self, device: &Device) {
        let fs = self.local();
        let snap = fs.snap();
        let others = commonty_app_device::recent::others(device, "drive");
        let room = super::room(device);
        let Some((fetch, evicted)) = super::held_cache(&device.dir, |c| cache_turn(&*self.surface, c, &snap, room, others), false) else { return };
        self.surface.evicted(&evicted);
        let fetch = self.surface.to_fetch(&snap, fetch);
        let offline = || !device.net.answering_any();
        for (id, b) in fetch_pinned(fs, &snap, &fetch, &offline) {
            super::held_cache(&device.dir, |c| c.fetched(&id, b), false);
            self.surface.fetched(&id);
        }
    }
}

/// The budget shared with the other recent caches, what left the tree or
/// the budget taken off the device (a grant taken back: its files' kept
/// chunks, pinned or not), and the pinned files still to fetch, with what
/// left the budget (Windows takes those off the disk too)
pub(crate) fn cache_turn(layer: &(impl Layer + ?Sized), c: &mut commonty_drive::cache::Cache, snap: &Snap, room: commonty_drive::cache::Room, others: u64) -> (Vec<Id>, Vec<Id>) {
    let fs = layer.local();
    c.set_others(others);
    // freed up while open or changing: gone now that it is not
    for id in layer.freed_later(&|id| c.pinned(id)) {
        c.freed(&id);
    }
    let gone = c.arrived(&snap.tree).drop;
    let out = c.evict(room);
    for id in out.iter().chain(&gone) {
        fs.kept.drop_file(id);
    }
    (c.pins().files.iter().filter(|id| !c.is_kept(id)).cloned().collect(), out)
}

/// Pinned files fetched whole into the sealed chunks, own or a space's:
/// each with what it keeps now
pub(crate) fn fetch_pinned(fs: &Local, snap: &Snap, ids: &[Id], offline: &dyn Fn() -> bool) -> Vec<(Id, u64)> {
    let mut out = Vec::new();
    for id in ids {
        let Some(n) = snap.tree.get(id) else { continue };
        let reader: Option<Arc<dyn Chunked>> = match &n.home {
            tree::Home::Own(p) => std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)).map(|p| p as Arc<dyn Chunked>),
            tree::Home::Space { record, path } => std::str::from_utf8(path).ok().and_then(|p| snap.shared.get(&Spot::space(record, p)).cloned()),
            _ => None,
        };
        let Some(reader) = reader else { continue };
        let at = match &n.home {
            tree::Home::Own(p) => std::str::from_utf8(p).ok().map(Spot::own),
            tree::Home::Space { record, path } => std::str::from_utf8(path).ok().map(|p| Spot::space(record, p)),
            _ => None,
        };
        let src = Source::new(reader, id.clone());
        let env = Env { kept: &fs.kept, offline, deadline: Instant::now() + fs.deadline };
        let total = plan_len(&src);
        let tell = |pct| {
            if let Some(at) = &at {
                fs.host().tell(Notice::Syncing(at.clone(), pct));
            }
        };
        let mut whole = true;
        for i in 0..total {
            if read::chunk(&env, &src, i).is_err() {
                whole = false;
                break;
            }
            tell(Some(((i + 1) * 100 / total.max(1)) as u8));
        }
        tell(None);
        if whole {
            out.push((id.clone(), fs.kept.bytes_of(id)));
        }
    }
    out
}

/// Staged saves from before this sitting (a quit, a crash), once: one's own
/// taken in by the client, a space's back in the folder, staged as they
/// were, for the worker to commit to the space; the drive's own from now on
/// are committed by its worker, never here
pub(crate) fn take_leftovers(leftovers: &Mutex<Option<Vec<String>>>, fs: &Local, client: &mut Client) {
    let Some(names) = lock(leftovers).take() else { return };
    if let Err(e) = client.take_staged_named(&names) {
        eprintln!("drive: saves from before not taken in yet: {e}");
        *lock(leftovers) = Some(names);
        return;
    }
    let spaces = match client.staged_spaces() {
        Ok(s) => s,
        Err(e) => return eprintln!("drive: a space's saves from before not read yet: {e}"),
    };
    for st in spaces.into_iter().filter(|st| names.contains(&st.name)) {
        let at = Spot::space(&st.record, &st.path);
        let restored = client.read_staged(&st.name).map_err(|e| e.to_string()).and_then(|mut r| fs.restore(at, st.base, &mut r, st.name.clone()).map_err(|e| format!("{e:?}")));
        if let Err(e) = restored {
            eprintln!("drive: a space's save from before not read: {e}");
        }
    }
}

/// At an unlock, with the drive running: its leftovers taken in. False
/// when the drive is not running here (its staged saves are all taken)
pub(crate) fn take_leftovers_now(client: &mut Client) -> bool {
    let Some(w) = WORKER.get() else { return false };
    take_leftovers(&w.leftovers, w.local(), client);
    true
}

// the clock the pauses go by, in milliseconds
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

// a pause's chance, 0 to 1
fn chance() -> f64 {
    commonty_storage::crypto::random_bytes::<8>().map_or(0.5, |b| (u64::from_le_bytes(b) % 10_000) as f64 / 10_000.0)
}

/// Whether a pass has anything to ask: a settled change in a root not in
/// its pause
pub(crate) fn due(fs: &Local, held: &[Root], now: u64) -> bool {
    lock(&fs.stage).plan(&fs.snap().tree, now).iter().any(|p| p.op.roots().iter().all(|r| !held.contains(r)))
}

/// A pass's calls settled: each root a call was put off in pauses (longer
/// for each refusal in a row), each that committed is asked again as soon
/// as it has something. Said once a refusal, with its pause
pub(crate) fn finish_pass(fs: &Local, retry: &Mutex<Retry>, batch: Batch, held: &[Root], now: u64, ms: u64, chance: f64) -> Report {
    let stopped: Vec<Root> = batch.stopped().iter().filter(|r| !held.contains(r)).cloned().collect();
    let report = lock(&fs.stage).finish(batch, now);
    let mut r = lock(retry);
    for root in &stopped {
        let pause = r.refused(root, ms, chance);
        eprintln!("drive: committing later, asked again in {} s: {}", pause / 1000, report.later.as_deref().unwrap_or("not now"));
    }
    for op in &report.committed {
        for root in op.roots() {
            if !stopped.contains(root) {
                r.done(root);
            }
        }
    }
    report
}

/// The staged changes that have settled committed through the client in
/// hand: the calls taken from the stage and settled after, the stage held
/// only for those two moments, never while storage works
#[cfg(any(test, target_os = "android"))]
pub(crate) fn commit_with(fs: &Local, client: &mut Client, spaces: &mut dyn DriveStore, now: u64) -> Report {
    let mut batch = take(fs, now);
    run_own(fs, &mut batch, client);
    run_spaces(&mut batch, spaces);
    lock(&fs.stage).finish(batch, now)
}

/// The settled changes' calls, the stage held only to take them
pub(crate) fn take(fs: &Local, now: u64) -> Batch {
    let tree = fs.snap().tree.clone();
    lock(&fs.stage).take(&tree, now)
}

// a call touching nothing but the person's own files
fn own_only(op: &Op) -> bool {
    op.roots().iter().all(|r| **r == Root::Own)
}

/// The own files' calls, with the client lent
pub(crate) fn run_own(fs: &Local, batch: &mut Batch, client: &mut Client) {
    let staged = staged_reader(fs);
    batch.run_where(&mut Own { client, staged: &staged }, &own_only);
}

/// Every call touching a space, through its own content: a space that
/// cannot be reached or refuses stops only its own calls
pub(crate) fn run_spaces(batch: &mut Batch, spaces: &mut dyn DriveStore) {
    batch.run_where(spaces, &|op| !own_only(op));
}

/// The bytes a scratch holds, for a store to read: how far it has read
/// told as the file's syncing percent, done when the store lets it go
pub(crate) fn staged_reader(fs: &Local) -> impl Fn(StageId) -> std::io::Result<Box<dyn std::io::Read>> + '_ {
    move |id| {
        let s = fs.scratch(id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
        let at = lock(&fs.stage).staged_files().into_iter().find(|f| f.1 == id).map(|f| f.0);
        let r = Box::new(s.reader()) as Box<dyn std::io::Read>;
        Ok(match at {
            Some(at) => Box::new(Uploading { inner: r, at, read: 0, size: s.size(), told: None, backend: fs.host().clone() }),
            None => r,
        })
    }
}

// a staged file read by the store that uploads it, its percent told as it goes
struct Uploading {
    inner: Box<dyn std::io::Read>,
    at: Spot,
    read: u64,
    size: u64,
    told: Option<u8>,
    backend: Arc<dyn Host>,
}

impl std::io::Read for Uploading {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        let pct = (self.read.saturating_mul(100) / self.size.max(1)).min(100) as u8;
        if self.told != Some(pct) {
            self.told = Some(pct);
            self.backend.tell(Notice::Syncing(self.at.clone(), Some(pct)));
        }
        Ok(n)
    }
}

impl Drop for Uploading {
    fn drop(&mut self) {
        if self.told.is_some() {
            self.backend.tell(Notice::Syncing(self.at.clone(), None));
        }
    }
}

/// Each closed file with a change not committed yet told as waiting to
/// upload, and each told before that has gone up since told no longer
pub(crate) fn tell_waiting(fs: &Local, was: &mut std::collections::HashSet<Spot>) {
    let now: std::collections::HashSet<Spot> = lock(&fs.stage)
        .staged_files()
        .into_iter()
        .filter(|(at, id, _)| !commonty_drive::stage::litter(at.name(), false) && fs.scratch(*id).is_some_and(|s| s.writers() == 0))
        .map(|f| f.0)
        .collect();
    for at in now.difference(was) {
        fs.host().tell(Notice::Waiting(at.clone(), true));
    }
    for at in was.difference(&now) {
        fs.host().tell(Notice::Waiting(at.clone(), false));
    }
    *was = now;
}

/// Each file closed and not committed yet sealed to the account as a
/// staged save (storage's staging.rs), so a quit or a crash loses nothing:
/// taken in at the next unlock. While locked too: it needs no secret
pub(crate) fn keep_staged(fs: &Local, storage: &Path, now: u64) {
    let item = |name: &str| storage.join(commonty_storage::staging::STAGING).join(name);
    let files = lock(&fs.stage).staged_files();
    for (spot, id, base) in files {
        let Some(s) = fs.scratch(id) else { continue };
        let staged = s.durable();
        let path = staged_path(&spot);
        if staged.as_ref().is_some_and(|(_, p)| *p == path) || s.writers() > 0 || s.waits_on_boxes() {
            continue;
        }
        // renamed since it was staged (an editor's temporary file put in
        // place): staged again under its name, the old one gone
        if let Some((name, _)) = staged {
            let _ = std::fs::remove_file(item(&name));
            s.set_durable(None);
        }
        if commonty_drive::stage::litter(spot.name(), false) {
            continue;
        }
        let kept = commonty_storage::staging::stage(storage, &path, base, now).and_then(|mut w| {
            std::io::copy(&mut s.reader(), &mut w)?;
            w.finish()
        });
        match kept {
            Ok(name) => s.set_durable(Some((name, path))),
            Err(e) => eprintln!("drive: not staged yet: {e}"),
        }
    }
}

/// The path a staged save carries: one's own file's, or a space's marked
/// with its space (staging::space_path), which the client passes over
pub(crate) fn staged_path(at: &Spot) -> String {
    match &at.root {
        Root::Own => at.path.clone(),
        Root::Space(r) => commonty_storage::staging::space_path(r, &at.path),
    }
}

/// Scratches committed: they and their staged saves go
pub(crate) fn drop_staged(fs: &Local, storage: &Path) {
    for s in fs.take_unused() {
        if let Some((name, _)) = s.durable() {
            let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(name));
        }
    }
}

fn plan_len(src: &Source) -> usize {
    src.plan.chunks().len()
}


/// The drive's worker started with the app (not in its tests, the walk or
/// the frame test), showing the folder through the surface `make` gives
/// for the drive's folder and the app's backend
pub(crate) fn start(app: &AppHandle, make: impl FnOnce(&Path, Arc<AppBackend>) -> Option<Box<dyn Surface>>) -> Option<Arc<Worker>> {
    if crate::walk::on() || crate::agenttest::on() || crate::frametest::on() {
        return None;
    }
    let device = app.state::<Device>();
    let dir = device.storage_dir().join("drive");
    // a scratch from before has lost its key with the process: nothing in it opens
    if let Ok(rd) = std::fs::read_dir(dir.join("scratch")) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let leftovers = commonty_storage::staging::items(&device.storage_dir()).unwrap_or_default();
    let surface = make(&dir, Arc::new(AppBackend { app: app.clone() }))?;
    let w = Arc::new(Worker {
        app: app.clone(),
        surface,
        storage: device.storage_dir(),
        kick: (Mutex::new(false), Condvar::new()),
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
        spaces: HeldSpaces::default(),
        waiting: Mutex::new(Default::default()),
        retry: Mutex::new(Retry::new()),
        answering: AtomicBool::new(true),
    });
    if WORKER.set(w.clone()).is_err() {
        return None;
    }
    let l = w.clone();
    std::thread::spawn(move || loop {
        l.wait(Duration::from_secs(2));
        if crate::testexit::stopping() {
            l.surface.show(false, &l.storage);
            return;
        }
        let device = l.app.state::<Device>();
        l.turn(&device);
    });
    Some(w)
}

/// The worker, once started
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn running() -> Option<&'static Arc<Worker>> {
    WORKER.get()
}

/// At an unlock or a sync, the client in hand: the tree and plans anew;
/// the first unlocked one after a lock told to the surface
pub(crate) fn synced(device: &Device, c: &Client) {
    let Some(w) = WORKER.get() else { return };
    if !w.surface.shown() && !device.settings().drive {
        return;
    }
    lock(&w.retry).changed();
    let spaces = w.spaces.get();
    let unlocked = device.session().is_some();
    let old = w.local().swap(snapshot_with(c, unlocked, &spaces));
    let new = w.local().snap();
    w.surface.changed(&old, &new);
    if unlocked && !old.unlocked {
        w.surface.unlocking();
    }
    w.kick();
}

/// Locked: the plans and their keys go; names stay listed
pub(crate) fn locked() {
    if let Some(w) = WORKER.get() {
        w.spaces.forget();
        let old = w.local().snap();
        w.surface.locked();
        w.surface.changed(&old, &w.local().snap());
        w.kick();
    }
}

/// This device was removed from the account: what the drive kept of
/// its files leaves it (files-drive.md, Threats: a revoked device)
pub(crate) fn revoked() {
    if let Some(w) = WORKER.get() {
        w.spaces.forget();
        let old = w.local().snap();
        w.surface.revoked();
        w.surface.changed(&old, &w.local().snap());
        w.kick();
    }
}

/// The switch moved, or the page asks how the folder is: `idle` when the
/// worker is not running
pub(crate) fn status(device: &Device, idle: impl FnOnce(bool) -> Value) -> Value {
    let on = device.settings().drive;
    match WORKER.get() {
        Some(w) => {
            w.kick();
            w.surface.status(on)
        }
        None => idle(on),
    }
}

/// "Free up space" from the Files screen or Settings: the files' kept
/// chunks leave the disk now, or when they are closed and committed. The
/// files freed now
pub(crate) fn free_up(ids: &[Id]) -> Vec<Id> {
    WORKER.get().map_or_else(Vec::new, |w| {
        let out = w.surface.free_up(ids);
        w.kick();
        out
    })
}

/// "Keep on this device" from the Files screen: the system's own pin too
pub(crate) fn keep(id: &Id, on: bool) -> Result<(), String> {
    match WORKER.get() {
        Some(w) if w.surface.shown() => w.surface.keep(id, on),
        _ => Ok(()),
    }
}

/// "Delete them" or "Put them back", for a program the drive stopped
pub(crate) fn answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    let w = WORKER.get().ok_or("the drive is not running")?;
    let back = w.local().answer(program, delete, upto);
    w.surface.put_back(&back);
    Ok(json!({ "putBack": back.len() }))
}
