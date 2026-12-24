//! The drive in the app on Linux (files-drive.md): ~/Commonty mounted while
//! the switch is on (Settings, This device; on by default), in the GTK and
//! KDE places, and the drive's worker. The tree and the plans are taken
//! from the client while a sync or an unlock has it in hand; the worker
//! commits staged changes with the client lent between the sync's steps,
//! fetches what is pinned, evicts within the budget, and tells the kernel
//! what changed. No call from the system waits on any of it.
use super::bookmarks::{self, Places};
use super::fs::{Backend, Fs, Notice, Res, Snap};
use super::read::{self, Chunked, Env, Source};
use commonty_app_device::device::Device;
use commonty_app_org::prelude::*;
use commonty_drive::client::Own;
use commonty_drive::diff::{diff, Change};
use commonty_drive::names::System;
use commonty_drive::retry::Retry;
use commonty_drive::stage::{Batch, Op, Report};
use super::content::DeviceSpaces;
use commonty_drive::space::SpaceStore;
use commonty_drive::store::{DriveStore, Root, Spot, StageId};
use commonty_drive::VersionId;
use std::collections::HashMap;
use commonty_drive::tree::{self, Id, Kind, Sources, Tree};
use commonty_storage::client::Client;
use fuser::{Errno, INodeNo};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const FOLDER: &str = "Commonty";
// how often the spaces' listings are read again while unlocked
const SPACES_EVERY: Duration = Duration::from_secs(120);

/// Why the folder is not there, for the Files screen to show
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Problem {
    #[default]
    None,
    /// the system has no fusermount3 (an AppImage on a system without fuse3)
    NoFuse,
    /// ~/Commonty holds files of its own
    NotEmpty,
    Failed(String),
}

pub(crate) struct Linux {
    pub fs: Arc<Fs>,
    app: AppHandle,
    session: Mutex<Option<fuser::BackgroundSession>>,
    notifier: Mutex<Option<fuser::Notifier>>,
    problem: Mutex<Problem>,
    kick: (Mutex<bool>, Condvar),
    // the kernel told to forget these: (parent, name) or (inode, None)
    inval: Mutex<Vec<(u64, Option<String>)>>,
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

static LINUX: OnceLock<Arc<Linux>> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn mount_point() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(FOLDER))
}

struct AppBackend {
    app: AppHandle,
}

impl AppBackend {
    fn device(&self) -> tauri::State<'_, Device> {
        self.app.state::<Device>()
    }
}

impl Backend for AppBackend {
    fn offline(&self) -> bool {
        !self.device().net.answering_any()
    }
    fn tell(&self, n: Notice) {
        tell(&self.app, n);
    }
    fn kick(&self) {
        if let Some(l) = LINUX.get() {
            l.kick();
        }
    }
    fn pinned(&self, id: &Id) -> bool {
        super::held_cache(&self.device().dir, |c| c.pinned(id), false).unwrap_or(false)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Res<()> {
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
        // the attribute off is "Free up space": the kept chunks go now
        if !on && r.is_some() {
            if let Some(l) = LINUX.get() {
                let ids: Vec<Id> = tree.files_in(id).iter().map(|n| n.id.clone()).collect();
                for f in l.fs.free_up(&ids) {
                    super::held_cache(&device.dir, |c| c.freed(&f), false);
                }
            }
        }
        match r {
            Some(Ok(())) => Ok(()),
            Some(Err(_)) => Err(Errno::ENOSPC),
            None => Err(Errno::EACCES),
        }
    }
    fn opened(&self, id: &Id, kept: u64) {
        super::held_cache(&self.device().dir, |c| c.opened(id, kept), false);
    }
    fn fetched(&self, id: &Id, kept: u64) {
        super::held_cache(&self.device().dir, |c| c.fetched(id, kept), false);
    }
    fn closed(&self, id: &Id) {
        super::held_cache(&self.device().dir, |c| c.closed(id), false);
    }
    fn now(&self) -> u64 {
        commonty_app_device::device::now()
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
            let name = LINUX.get().and_then(|l| l.spaces.get().spaces.iter().find(|s| s.record == record).map(|s| s.name.clone())).unwrap_or_default();
            if kept {
                notes::view_only(app, record, &name, &at.path);
            } else {
                notes::view_only_refused(app, record, &name, &at.path);
            }
        }
        Notice::Question(q) => notes::mass(app, Some(notes::Mass { program: q.program, deleted: q.deletions as u64, changed: q.rewrites as u64, upto: q.upto })),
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
#[cfg(test)]
pub(crate) fn snapshot(c: &Client, unlocked: bool) -> Snap {
    snapshot_with(c, unlocked, &Spaces::default())
}

/// The same with the spaces as last read
pub(crate) fn snapshot_with(c: &Client, unlocked: bool, spaces: &Spaces) -> Snap {
    let files = c.list().into_iter().map(commonty_drive::client::file).collect();
    let folders = c.folders().into_iter().map(String::into_bytes).collect();
    // the Photos folder's files come with their own step
    let tree = tree::build(&Sources { files, folders, spaces: spaces.spaces.clone(), ..Default::default() }, System::Linux);
    let (plans, shared) = if unlocked {
        let names: Vec<String> = tree.nodes().filter(|n| n.kind == Kind::File).filter_map(|n| match &n.home {
            tree::Home::Own(p) => String::from_utf8(p.clone()).ok(),
            _ => None,
        }).collect();
        (c.plans_of(names.iter().map(String::as_str)), spaces.readers.clone())
    } else {
        Default::default()
    };
    Snap { tree: Arc::new(tree), plans, unlocked, shared }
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

/// What the kernel is told after a new tree: names gone or new, and the
/// files changed (their attributes and cached pages)
pub(crate) fn invalidations(fs: &Fs, old: &Tree, new: &Tree) -> Vec<(u64, Option<String>)> {
    let mut out = Vec::new();
    for c in diff(old, new) {
        match c {
            Change::Delete(id) => {
                if let Some((p, name)) = old.get(&id).and_then(|n| fs.known_entry(old, n)) {
                    out.push((p, Some(name)));
                }
            }
            Change::Create(n) => {
                if let Some((p, name)) = fs.known_entry(new, &n) {
                    out.push((p, Some(name)));
                }
            }
            Change::Update(n) => {
                if let Some(ino) = fs.known_node(&n) {
                    out.push((ino, None));
                }
                if let Some(o) = old.get(&n.id).filter(|o| o.name != n.name) {
                    if let Some((p, name)) = fs.known_entry(old, o) {
                        out.push((p, Some(name)));
                    }
                }
            }
        }
    }
    out
}

impl Linux {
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

    fn mounted(&self) -> bool {
        lock(&self.session).is_some()
    }

    // a new snapshot in, and what changed told to the kernel by the worker;
    // a snapshot made in `sitting` is not taken once that is over
    fn take(&self, device: &Device, sitting: u64, s: Snap) {
        let Some(old) = self.fs.swap_while(s, || device.sitting() == Some(sitting)) else { return };
        let new = self.fs.snap();
        let inv = invalidations(&self.fs, &old.tree, &new.tree);
        if !inv.is_empty() {
            lock(&self.inval).extend(inv);
            self.kick();
        }
    }

    fn turn_on(&self) {
        let Some(at) = mount_point() else { return };
        *lock(&self.problem) = Problem::None;
        if !has_fusermount() {
            *lock(&self.problem) = Problem::NoFuse;
            return;
        }
        // a mount the app left when it ended (a crash): undone first
        if std::fs::read_dir(&at).is_err() && std::fs::symlink_metadata(&at).is_ok() {
            let _ = std::process::Command::new("fusermount3").arg("-u").arg("-z").arg(&at).status();
        }
        let mut b = std::fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        let _ = b.create(&at);
        if std::fs::read_dir(&at).map(|mut d| d.next().is_some()).unwrap_or(true) {
            *lock(&self.problem) = Problem::NotEmpty;
            return;
        }
        match super::fuse::mount(self.fs.clone(), &at) {
            Ok(s) => {
                *lock(&self.notifier) = Some(s.notifier());
                *lock(&self.session) = Some(s);
                if let Some(p) = Places::here() {
                    if let Err(e) = bookmarks::add(&p, &at) {
                        eprintln!("drive: places not added: {e}");
                    }
                }
            }
            Err(e) => *lock(&self.problem) = Problem::Failed(e.to_string()),
        }
    }

    fn turn_off(&self) {
        *lock(&self.notifier) = None;
        if let Some(s) = lock(&self.session).take() {
            if let Err(e) = s.umount_and_join() {
                eprintln!("drive: unmount: {e}");
            }
        }
        if let (Some(p), Some(at)) = (Places::here(), mount_point()) {
            let _ = bookmarks::remove(&p, &at);
        }
    }

    /// The switch, the mount and the bookmarks as they are now
    pub fn status(&self, on: bool) -> Value {
        let problem = match &*lock(&self.problem) {
            Problem::None => Value::Null,
            Problem::NoFuse => json!("no-fuse"),
            Problem::NotEmpty => json!("not-empty"),
            Problem::Failed(e) => json!({ "failed": e }),
        };
        json!({ "on": on, "mounted": self.mounted(), "path": mount_point(), "problem": problem })
    }

    fn tell_kernel(&self) {
        let todo = std::mem::take(&mut *lock(&self.inval));
        let n = lock(&self.notifier).clone();
        let Some(n) = n else { return };
        for (ino, name) in todo {
            let r = match name {
                Some(name) => n.inval_entry(INodeNo(ino), std::ffi::OsStr::new(&name)),
                None => n.inval_inode(INodeNo(ino), 0, 0),
            };
            // ENOENT: the kernel had forgotten it already
            if let Err(e) = r {
                if e.raw_os_error() != Some(2) {
                    eprintln!("drive: kernel not told: {e}");
                }
            }
        }
    }

    // one pass of the worker
    fn turn(&self, device: &Device) {
        let on = device.settings().drive;
        if on != self.mounted() {
            if on {
                self.turn_on()
            } else {
                self.turn_off()
            }
        }
        if !self.mounted() {
            return;
        }
        self.tell_kernel();
        self.keep_staged(device);
        // a change undone (a file deleted before it went) leaves the staging
        // at once, locked or offline too: never back after a restart
        self.drop_staged(device);
        tell_waiting(&self.fs, &mut lock(&self.waiting));
        if device.session().is_none() {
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
        self.settle();
        self.read_spaces(device);
        self.fs.record_restored(commonty_app_device::device::now());
        self.commit(device);
        self.questions();
        self.cache(device);
    }

    // scratches that read what they were from the boxes copied in first, so
    // the commit reads nothing but this device's disk
    fn settle(&self) -> bool {
        let fs = &self.fs;
        let ids: Vec<StageId> = lock(&fs.stage).staged_files().into_iter().map(|f| f.1).collect();
        let mut all = true;
        for id in ids {
            if let Some(s) = fs.scratch(id).filter(|s| s.writers() == 0 && s.waits_on_boxes()) {
                all &= s.settle().is_ok();
            }
        }
        all
    }

    // each file closed and not committed yet sealed to the account as a
    // staged save (storage's staging.rs), so a quit or a crash loses
    // nothing: taken in at the next unlock. While locked too
    fn keep_staged(&self, device: &Device) {
        keep_staged(&self.fs, &device.storage_dir(), commonty_app_device::device::now());
    }

    fn drop_staged(&self, device: &Device) {
        drop_staged(&self.fs, &device.storage_dir());
        self.fs.folders_settled();
    }

    fn commit(&self, device: &Device) {
        let fs = &self.fs;
        let sitting = device.sitting();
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
        let Some(sitting) = sitting else { return };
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
        self.take(device, sitting, snap);
        if let Some(r) = report {
            for (s, why) in r.refused {
                fs.backend().tell(refused_notice(s, why));
            }
        }
        self.drop_staged(device);
        tell_waiting(fs, &mut lock(&self.waiting));
    }

    // the spaces read again every few minutes while unlocked (a grant taken
    // back takes its folder and what was kept of it at the next one)
    fn read_spaces(&self, device: &Device) {
        if !commonty_app_org::org::ORGANISATIONS || !self.spaces.due(SPACES_EVERY) {
            return;
        }
        let Some(sitting) = device.sitting() else { return };
        match read_spaces(device) {
            // kept only if the sitting it began in is still the device's: a
            // lock meanwhile took the readers, and none come back after it
            Ok(s) => {
                if !self.spaces.keep(s, || device.sitting() == Some(sitting)) {
                    return;
                }
                let spaces = self.spaces.get();
                if let Ok(snap) = device.with_client_lent(|c| Ok(snapshot_with(c, true, &spaces))) {
                    self.take(device, sitting, snap);
                }
            }
            Err(e) => eprintln!("drive: spaces not read: {e}"),
        }
    }

    fn questions(&self) {
        let qs = lock(&self.fs.stage).guard.questions(commonty_app_device::device::now());
        let mut told = lock(&self.told);
        for q in &qs {
            if !told.contains(q) {
                self.fs.backend().tell(Notice::Question(q.clone()));
            }
        }
        *told = qs;
    }

    // the budget shared with the other recent caches, what is pinned
    // fetched, what left the tree or the budget taken off
    fn cache(&self, device: &Device) {
        let fs = &self.fs;
        let snap = fs.snap();
        let others = commonty_app_device::recent::others(device, "drive");
        let room = super::room(device);
        let Some(fetch) = super::held_cache(&device.dir, |c| cache_turn(fs, c, &snap, room, others), false) else { return };
        let offline = || !device.net.answering_any();
        for (id, b) in fetch_pinned(fs, &snap, &fetch, &offline) {
            super::held_cache(&device.dir, |c| c.fetched(&id, b), false);
        }
    }
}

/// The budget shared with the other recent caches, what left the tree or
/// the budget taken off the device (a grant taken back: its files' kept
/// chunks, pinned or not), and the pinned files still to fetch
pub(crate) fn cache_turn(fs: &Fs, c: &mut commonty_drive::cache::Cache, snap: &Snap, room: commonty_drive::cache::Room, others: u64) -> Vec<Id> {
    c.set_others(others);
    // freed up while open or changing: gone now that it is not
    for id in fs.freed_later(&|id| c.pinned(id)) {
        c.freed(&id);
    }
    let gone = c.arrived(&snap.tree).drop;
    let out = c.evict(room);
    for id in out.iter().chain(&gone) {
        fs.kept.drop_file(id);
    }
    c.pins().files.iter().filter(|id| !c.is_kept(id)).cloned().collect()
}

/// Pinned files fetched whole into the sealed chunks, own or a space's:
/// each with what it keeps now
pub(crate) fn fetch_pinned(fs: &Fs, snap: &Snap, ids: &[Id], offline: &dyn Fn() -> bool) -> Vec<(Id, u64)> {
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
                fs.backend().tell(Notice::Syncing(at.clone(), pct));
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
pub(crate) fn take_leftovers(leftovers: &Mutex<Option<Vec<String>>>, fs: &Fs, client: &mut Client) {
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
    // the files written and flushed before a kill, not staged yet: back
    // as they were flushed; what of one's own stored version they did not
    // write read again from the boxes
    let open = |sealed: &[u8]| client.open_small(sealed).map_err(|e| e.to_string());
    fs.read_back_folders(&open);
    let back = fs.reopen_kept(&open);
    for (at, base, s) in back {
        fs.wait_whole(at, base, s);
    }
    make_whole(fs, client);
}

/// The files read back after a kill whose stored version was not read yet:
/// published once it is, never with holes. At each unlock and sync
pub(crate) fn make_whole(fs: &Fs, client: &Client) {
    for (at, base, s) in fs.take_unwhole() {
        if !s.whole() {
            let filled = match (&at.root, base) {
                (Root::Own, Some(v)) => client.get_version(v).map_err(|e| e.to_string()).and_then(|b| s.fill_below(&b).map_err(|e| format!("{e:?}"))),
                _ => Err("nothing to read it from".to_string()),
            };
            if let Err(e) = filled {
                eprintln!("drive: a file from before waits for what was under it: {e}");
                fs.wait_whole(at, base, s);
                continue;
            }
        }
        fs.put_back(at, base, s);
    }
}

/// At an unlock, with the drive running: its leftovers taken in. False
/// when the drive is not running here (its staged saves are all taken)
pub(crate) fn take_leftovers_now(client: &mut Client) -> bool {
    let Some(l) = LINUX.get() else { return false };
    take_leftovers(&l.leftovers, &l.fs, client);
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
pub(crate) fn due(fs: &Fs, held: &[Root], now: u64) -> bool {
    lock(&fs.stage).plan(&fs.snap().tree, now).iter().any(|p| p.op.roots().iter().all(|r| !held.contains(r)))
}

/// A pass's calls settled: each root a call was put off in pauses (longer
/// for each refusal in a row), each that committed is asked again as soon
/// as it has something. Said once a refusal, with its pause
pub(crate) fn finish_pass(fs: &Fs, retry: &Mutex<Retry>, batch: Batch, held: &[Root], now: u64, ms: u64, chance: f64) -> Report {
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
#[cfg(test)]
pub(crate) fn commit_with(fs: &Fs, client: &mut Client, spaces: &mut dyn DriveStore, now: u64) -> commonty_drive::stage::Report {
    let mut batch = take(fs, now);
    run_own(fs, &mut batch, client);
    run_spaces(&mut batch, spaces);
    lock(&fs.stage).finish(batch, now)
}

/// The settled changes' calls, the stage held only to take them
pub(crate) fn take(fs: &Fs, now: u64) -> Batch {
    let tree = fs.snap().tree.clone();
    lock(&fs.stage).take(&tree, now)
}

// a call touching nothing but the person's own files
fn own_only(op: &Op) -> bool {
    op.roots().iter().all(|r| **r == Root::Own)
}

/// The own files' calls, with the client lent
pub(crate) fn run_own(fs: &Fs, batch: &mut Batch, client: &mut Client) {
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
pub(crate) fn staged_reader(fs: &Fs) -> impl Fn(StageId) -> std::io::Result<Box<dyn std::io::Read>> + '_ {
    move |id| {
        let s = fs.scratch(id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
        let at = lock(&fs.stage).staged_files().into_iter().find(|f| f.1 == id).map(|f| f.0);
        let r = Box::new(s.reader()) as Box<dyn std::io::Read>;
        Ok(match at {
            Some(at) => Box::new(Uploading { inner: r, at, read: 0, size: s.size(), told: None, backend: fs.backend().clone() }),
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
    backend: Arc<dyn super::fs::Backend>,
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
pub(crate) fn tell_waiting(fs: &Fs, was: &mut std::collections::HashSet<Spot>) {
    let now: std::collections::HashSet<Spot> = lock(&fs.stage)
        .staged_files()
        .into_iter()
        .filter(|(at, id, _)| !commonty_drive::stage::litter(at.name(), false) && fs.scratch(*id).is_some_and(|s| s.writers() == 0))
        .map(|f| f.0)
        .collect();
    for at in now.difference(was) {
        fs.backend().tell(Notice::Waiting(at.clone(), true));
    }
    for at in was.difference(&now) {
        fs.backend().tell(Notice::Waiting(at.clone(), false));
    }
    *was = now;
}

/// Each file closed and not committed yet sealed to the account as a
/// staged save (storage's staging.rs), so a quit or a crash loses nothing:
/// taken in at the next unlock. While locked too: it needs no secret
pub(crate) fn keep_staged(fs: &Fs, storage: &Path, now: u64) {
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
        // place): staged again under its name, the old one gone once the
        // new one is there and the scratch names it
        let old = staged.map(|(name, _)| name);
        if commonty_drive::stage::litter(spot.name(), false) {
            continue;
        }
        let kept = commonty_storage::staging::stage(storage, &path, base, now).and_then(|mut w| {
            std::io::copy(&mut s.reader(), &mut w)?;
            w.finish()
        });
        match kept {
            Ok(name) => {
                s.set_durable(Some((name, path)));
                // a restart takes the staged save, not the scratch as well
                fs.mark_staged(&s, &spot, base);
                if let Some(old) = old {
                    let _ = std::fs::remove_file(item(&old));
                }
            }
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
pub(crate) fn drop_staged(fs: &Fs, storage: &Path) {
    for s in fs.take_unused() {
        // the scratch first, its staged save after: a kill between the two
        // never brings back a scratch whose save went up
        s.discard();
        if let Some((name, _)) = s.durable() {
            let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(name));
        }
    }
}

fn plan_len(src: &Source) -> usize {
    src.plan.chunks().len()
}

fn has_fusermount() -> bool {
    if let Some(p) = std::env::var_os("FUSERMOUNT_PATH") {
        return Path::new(&p).exists();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain(["/usr/bin".into(), "/bin".into()]).any(|d| d.join("fusermount3").exists())
}

/// The drive started with the app (not in its tests, the walk or the
/// frame test): the folder mounted when the switch is on, and its worker
pub(crate) fn start(app: &AppHandle) {
    if crate::walk::on() || crate::agenttest::on() || crate::frametest::on() {
        return;
    }
    let device = app.state::<Device>();
    let dir = device.storage_dir().join("drive");
    // a scratch from before kept in memory only has lost its key with the
    // process: nothing in it opens; those kept across a kill wait for the
    // unlock (take_leftovers)
    if let Ok(rd) = std::fs::read_dir(dir.join("scratch")) {
        for e in rd.flatten() {
            if !super::scratch::is_kept(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let leftovers = commonty_storage::staging::items(&device.storage_dir()).unwrap_or_default();
    let fs = Arc::new(Fs::new(&dir, Arc::new(AppBackend { app: app.clone() })));
    let l = Arc::new(Linux {
        fs,
        app: app.clone(),
        session: Mutex::new(None),
        notifier: Mutex::new(None),
        problem: Mutex::new(Problem::None),
        kick: (Mutex::new(false), Condvar::new()),
        inval: Mutex::new(Vec::new()),
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
        spaces: HeldSpaces::default(),
        waiting: Mutex::new(Default::default()),
        retry: Mutex::new(Retry::new()),
        answering: AtomicBool::new(true),
    });
    if LINUX.set(l.clone()).is_err() {
        return;
    }
    std::thread::spawn(move || loop {
        l.wait(Duration::from_secs(2));
        if crate::testexit::stopping() {
            l.turn_off();
            return;
        }
        let device = l.app.state::<Device>();
        l.turn(&device);
    });
}

/// At an unlock or a sync, the client in hand: the tree and plans anew
pub(crate) fn synced(device: &Device, c: &Client) {
    let Some(l) = LINUX.get() else { return };
    if !l.mounted() && !device.settings().drive {
        return;
    }
    lock(&l.retry).changed();
    // files read back after a kill whose stored version can be read now
    make_whole(&l.fs, c);
    let spaces = l.spaces.get();
    if let Some(sitting) = device.sitting() {
        l.take(device, sitting, snapshot_with(c, true, &spaces));
    }
}

/// Locked: the plans and their keys go; names stay listed
pub(crate) fn locked() {
    if let Some(l) = LINUX.get() {
        l.spaces.forget();
        l.fs.locked();
    }
}

/// This device was removed from the account: what the drive kept of
/// its files leaves it (files-drive.md, Threats: a revoked device)
pub(crate) fn revoked() {
    if let Some(l) = LINUX.get() {
        l.spaces.forget();
        l.fs.revoked();
    }
}

/// The switch moved, or the page asks how the folder is
pub(crate) fn status(device: &Device) -> Value {
    let on = device.settings().drive;
    match LINUX.get() {
        Some(l) => {
            l.kick();
            l.status(on)
        }
        None => json!({ "on": on, "mounted": false, "path": mount_point(), "problem": Value::Null }),
    }
}

/// "Free up space" from the Files screen or Settings: the files' kept
/// chunks leave the disk now, or when they are closed and committed. The
/// files freed now
pub(crate) fn free_up(ids: &[Id]) -> Vec<Id> {
    LINUX.get().map_or_else(Vec::new, |l| {
        let out = l.fs.free_up(ids);
        l.kick();
        out
    })
}

/// "Delete them" or "Put them back", for a program the drive stopped
pub(crate) fn answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    let l = LINUX.get().ok_or("the drive is not running")?;
    let back = l.fs.answer(program, delete, upto);
    Ok(json!({ "putBack": back.len() }))
}
