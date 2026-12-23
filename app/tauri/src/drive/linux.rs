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
use commonty_drive::commit::{self, Kept};
use commonty_drive::stage::Batch;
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
    // those for files in a space, saved through its own content
    space_leftovers: Mutex<Vec<String>>,
    // the chunks kept before a restart found again once
    found: AtomicBool,
    told: Mutex<Vec<commonty_drive::guard::Question>>,
    spaces: HeldSpaces,
    // the files told as waiting to upload
    waiting: Mutex<std::collections::HashSet<Spot>>,
    // the files said not to be saved, the retries' random part, and whether
    // a box answered at the last turn
    stuck: Mutex<std::collections::HashSet<Spot>>,
    salt: u64,
    online: AtomicBool,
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
    snapshot_with(c, unlocked, &Spaces::default(), &[])
}

/// The same with the spaces as last read, and what became of the versions
/// the stage holds (`seen`: `Stage::versions`)
pub(crate) fn snapshot_with(c: &Client, unlocked: bool, spaces: &Spaces, seen: &[VersionId]) -> Snap {
    let became = seen.iter().filter_map(|v| Some((*v, c.became(*v).filter(|w| w != v)?))).collect();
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
    Snap { tree: Arc::new(tree), plans, unlocked, shared, became }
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
                    let version = Some(commonty_drive::space::version_id(reader.version(), reader.time()));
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

    // a new snapshot in, and what changed told to the kernel by the worker
    fn take(&self, s: Snap) {
        let old = self.fs.swap(s);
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
        tell_waiting(&self.fs, &mut lock(&self.waiting));
        if device.session().is_none() {
            return;
        }
        if super::with_cache(device, |_| (), false).is_err() {
            return;
        }
        self.settle();
        self.read_spaces(device);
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
    }

    fn commit(&self, device: &Device) {
        let fs = &self.fs;
        let now = commonty_app_device::device::now();
        {
            let online = device.net.answering_any();
            let mut stage = lock(&fs.stage);
            stage.set_salt(self.salt);
            if online && !self.online.swap(online, Ordering::SeqCst) {
                stage.network_changed();
            }
            self.online.store(online, Ordering::SeqCst);
        }
        tell_stuck(fs, &mut lock(&self.stuck), now);
        let leftovers = lock(&self.leftovers).as_ref().is_some_and(|l| !l.is_empty());
        let due = !lock(&fs.stage).plan(&fs.snap().tree, now).is_empty();
        if !due && !leftovers && self.found.load(Ordering::SeqCst) {
            return;
        }
        // nothing waits on the boxes once the client is held
        let waiting = lock(&fs.stage).staged_files().iter().any(|f| fs.scratch(f.1).is_some_and(|s| s.waits_on_boxes()));
        let spaces = self.spaces.get();
        let mut batch = (due && !waiting).then(|| take(fs, now));
        let done = device.with_client_lent(|client| {
            take_leftovers(&self.leftovers, client);
            if let Some(b) = batch.as_mut() {
                run_own(fs, b, client);
            }
            Ok(())
        });
        let report = batch.map(|mut b| {
            let mut go = done.is_ok();
            while go && b.more() {
                let staged = staged_reader(fs);
                let open = DeviceSpaces(device);
                commit::run_spaces(&mut b, &mut SpaceStore { spaces: &open, listing: &spaces.spaces, things: &spaces.things, staged: &staged });
                go = !b.more() || device.with_client_lent(|client| Ok(run_own(fs, &mut b, client))).is_ok();
            }
            lock(&fs.stage).finish(b, now)
        });
        let seen = lock(&fs.stage).versions();
        let done = device.with_client_lent(|client| Ok((report, snapshot_with(client, true, &spaces, &seen))));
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
        self.take(snap);
        if let Some(r) = report {
            for (s, why) in r.refused {
                fs.backend().tell(refused_notice(s, why));
            }
            if let Some(e) = r.later {
                eprintln!("drive: committing later: {e}");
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
        let Some(sitting) = device.session() else { return };
        match read_spaces(device) {
            // kept only if the sitting it began in is still the device's: a
            // lock meanwhile took the readers, and none come back after it
            Ok(s) => {
                if !self.spaces.keep(s, || device.session() == Some(sitting)) {
                    return;
                }
                let spaces = self.spaces.get();
                let open = DeviceSpaces(device);
                let refused = take_space_leftovers(&self.space_leftovers, &device.storage_dir(), |n| device.with_client_lent(|c| c.staged_for_space(n).map_err(|e| e.to_string())), &open, &spaces);
                for (s, why) in refused {
                    self.fs.backend().tell(refused_notice(s, why));
                }
                let seen = lock(&self.fs.stage).versions();
                if let Ok(snap) = device.with_client_lent(|c| Ok(snapshot_with(c, true, &spaces, &seen))) {
                    self.take(snap);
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

/// Staged saves from before this sitting (a quit, a crash) taken in, once;
/// the drive's own from now on are committed by its worker, never here
pub(crate) fn take_leftovers(leftovers: &Mutex<Option<Vec<String>>>, client: &mut Client) {
    let Some(names) = lock(leftovers).take() else { return };
    if let Err(e) = client.take_staged_named(&names) {
        eprintln!("drive: saves from before not taken in yet: {e}");
        *lock(leftovers) = Some(names);
    }
}

type SpaceSave = (String, String, Option<commonty_drive::VersionId>, commonty_storage::staging::StagedReader<std::fs::File>);

/// Staged saves from before this sitting for files in spaces, each saved
/// through its space on the version it was made on (another there by now is
/// kept, this one beside it). One the space refuses or that cannot reach it
/// yet stays sealed on the disk, tried again at the next reading of the
/// spaces: only a save that landed goes. The ones refused
pub(crate) fn take_space_leftovers(
    leftovers: &Mutex<Vec<String>>,
    storage: &Path,
    open: impl Fn(&str) -> Result<Option<SpaceSave>, String>,
    spaces: &dyn commonty_drive::space::Spaces,
    held: &Spaces,
) -> Vec<(Spot, String)> {
    let names = std::mem::take(&mut *lock(leftovers));
    let (mut left, mut refused) = (Vec::new(), Vec::new());
    for name in names {
        let item = storage.join(commonty_storage::staging::STAGING).join(&name);
        if !item.exists() {
            continue;
        }
        let (record, path, base, reader) = match open(&name) {
            Ok(Some(s)) => s,
            // one of the person's own, taken in by the client
            Ok(None) => continue,
            Err(e) => {
                eprintln!("drive: a save from before not opened yet: {e}");
                left.push(name);
                continue;
            }
        };
        let at = Spot::space(&record, &path);
        let reader = Mutex::new(Some(reader));
        let staged = |_: StageId| -> std::io::Result<Box<dyn std::io::Read>> {
            let r = lock(&reader).take().ok_or_else(|| std::io::Error::other("read twice"))?;
            Ok(Box::new(r))
        };
        let mut store = SpaceStore { spaces, listing: &held.spaces, things: &held.things, staged: &staged };
        let save = Kept { at, stage: StageId(0), base };
        match commit::land(&save, &mut store) {
            Ok(true) => {
                let _ = std::fs::remove_file(&item);
                continue;
            }
            Ok(false) => {}
            Err(e) => refused.push((save.at, e.to_string())),
        }
        left.push(name);
    }
    lock(leftovers).extend(left);
    refused
}

/// At an unlock, with the drive running: its leftovers taken in. False
/// when the drive is not running here (its staged saves are all taken)
pub(crate) fn take_leftovers_now(client: &mut Client) -> bool {
    let Some(l) = LINUX.get() else { return false };
    take_leftovers(&l.leftovers, client);
    true
}

/// The staged changes that have settled committed through the client in
/// hand: the calls taken from the stage and settled after, the stage held
/// only for those two moments, never while storage works
#[cfg(test)]
pub(crate) fn commit_with(fs: &Fs, client: &mut Client, spaces: &mut dyn DriveStore, now: u64) -> commonty_drive::stage::Report {
    let mut batch = take(fs, now);
    while batch.more() {
        run_own(fs, &mut batch, client);
        commit::run_spaces(&mut batch, spaces);
    }
    lock(&fs.stage).finish(batch, now)
}

/// The settled changes' calls, the stage held only to take them
pub(crate) fn take(fs: &Fs, now: u64) -> Batch {
    let tree = fs.snap().tree.clone();
    lock(&fs.stage).take(&tree, now)
}

/// The own files' calls, with the client lent
pub(crate) fn run_own(fs: &Fs, batch: &mut Batch, client: &mut Client) {
    let staged = staged_reader(fs);
    commit::run_own(batch, &mut Own { client, staged: &staged });
}

/// The bytes a scratch holds, for a store to read: how far it has read
/// told as the file's syncing percent, done when the store lets it go
pub(crate) fn staged_reader(fs: &Fs) -> impl Fn(StageId) -> std::io::Result<Box<dyn std::io::Read>> + '_ {
    move |id| {
        let s = fs.scratch(id).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no staged bytes"))?;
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

// a save kept before under a name that never leaves this device now: gone
// from the disk with it
fn drop_moved(fs: &Fs, kept: &[Kept], item: &dyn Fn(&str) -> PathBuf) {
    let litter: Vec<StageId> = lock(&fs.stage).staged_files().into_iter().filter(|f| commonty_drive::stage::litter(f.0.name(), false)).map(|f| f.1).collect();
    for s in litter.into_iter().filter(|id| !kept.iter().any(|k| k.stage == *id)).filter_map(|id| fs.scratch(id)) {
        if let Some((name, _)) = s.durable() {
            let _ = std::fs::remove_file(item(&name));
            s.set_durable(None);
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

/// A save that has failed for this long is said where the person sees it,
/// once: their file manager told them it was saved
const SAY_AFTER: u64 = 5 * 60;

pub(crate) fn tell_stuck(fs: &Fs, said: &mut std::collections::HashSet<Spot>, now: u64) {
    let waiting = lock(&fs.stage).waiting();
    said.retain(|s| waiting.iter().any(|w| w.0 == *s));
    for (at, w) in waiting {
        if now >= w.since + SAY_AFTER && said.insert(at.clone()) {
            fs.backend().tell(Notice::Refused(at, format!("not uploaded yet, still trying: {}", w.why)));
        }
    }
}

/// Each file closed and not committed yet sealed to the account as a
/// staged save (storage's staging.rs), so a quit or a crash loses nothing:
/// taken in at the next unlock. While locked too: it needs no secret
pub(crate) fn keep_staged(fs: &Fs, storage: &Path, now: u64) {
    let item = |name: &str| storage.join(commonty_storage::staging::STAGING).join(name);
    let kept = commit::kept(&lock(&fs.stage));
    drop_moved(fs, &kept, &item);
    for Kept { at: spot, stage: id, base } in kept {
        let Some(s) = fs.scratch(id) else { continue };
        let staged = s.durable();
        let named = match &spot.root {
            Root::Own => spot.path.clone(),
            Root::Space(record) => commonty_storage::staging::space_name(record, &spot.path),
        };
        if staged.as_ref().is_some_and(|(_, p)| *p == named) || s.writers() > 0 || s.waits_on_boxes() {
            continue;
        }
        let kept = commonty_storage::staging::stage(storage, &named, base, now).and_then(|mut w| {
            std::io::copy(&mut s.reader(), &mut w)?;
            w.finish()
        });
        match kept {
            Ok(name) => {
                s.set_durable(Some((name, named)));
                // renamed since it was staged (an editor's temporary file put
                // in place): the one under the old name goes, once this is there
                if let Some((old, _)) = staged {
                    let _ = std::fs::remove_file(item(&old));
                }
            }
            Err(e) => eprintln!("drive: not staged yet: {e}"),
        }
    }
}

/// Scratches committed: they and their staged saves go
pub(crate) fn drop_staged(fs: &Fs, storage: &Path) {
    let staged = lock(&fs.stage).stage_ids();
    let going: Vec<_> = lock(&fs.scratches).values().filter(|s| !staged.contains(&s.id) && s.writers() == 0).cloned().collect();
    for s in going {
        if let Some((name, _)) = s.durable() {
            let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(name));
        }
    }
    fs.drop_unused_scratches();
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
    // a scratch from before has lost its key with the process: nothing in it opens
    if let Ok(rd) = std::fs::read_dir(dir.join("scratch")) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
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
        space_leftovers: Mutex::new(leftovers.clone()),
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
        spaces: HeldSpaces::default(),
        waiting: Mutex::new(Default::default()),
        stuck: Mutex::new(Default::default()),
        // without it, devices that failed together try again together
        salt: commonty_storage::crypto::random_bytes::<8>().map(u64::from_le_bytes).unwrap_or(0),
        online: AtomicBool::new(true),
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
    let spaces = l.spaces.get();
    let seen = lock(&l.fs.stage).versions();
    l.take(snapshot_with(c, device.session().is_some(), &spaces, &seen));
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
