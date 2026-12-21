//! The drive in the app on Linux (files-drive.md): ~/Commonty mounted while
//! the switch is on (Settings, This device; on by default), in the GTK and
//! KDE places, and the drive's worker. The tree and the plans are taken
//! from the client while a sync or an unlock has it in hand; the worker
//! commits staged changes with the client lent between the sync's steps,
//! fetches what is pinned, evicts within the budget, and tells the kernel
//! what changed. No call from the system waits on any of it.
use super::bookmarks::{self, Places};
// what every layer does the same way; the tests reach it through here too
pub(crate) use super::common::*;
use super::fs::{Backend, Fs, Notice, Res, Snap};
use crate::device::Device;
use commonty_drive::diff::{diff, Change};
use commonty_drive::store::StageId;
use commonty_drive::tree::{Id, Tree};
use commonty_storage::client::Client;
use fuser::{Errno, INodeNo};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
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
}

static LINUX: OnceLock<Arc<Linux>> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn mount_point() -> Option<PathBuf> {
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

impl super::local::Host for AppBackend {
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
    fn now(&self) -> u64 {
        crate::device::now()
    }
}

impl Backend for AppBackend {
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
        keep_staged(&self.fs, &device.storage_dir(), crate::device::now());
    }

    fn drop_staged(&self, device: &Device) {
        drop_staged(&self.fs, &device.storage_dir());
    }

    fn commit(&self, device: &Device) {
        if let Some((snap, _)) = commit(&self.fs, device, &self.leftovers, &self.found, &self.spaces) {
            self.take(snap);
            self.drop_staged(device);
        }
    }

    // the spaces read again every few minutes while unlocked (a grant taken
    // back takes its folder and what was kept of it at the next one)
    fn read_spaces(&self, device: &Device) {
        if !crate::org::ORGANISATIONS || !self.spaces.due(SPACES_EVERY) {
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
        let qs = lock(&self.fs.stage).guard.questions(crate::device::now());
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
        let others = crate::photos::recent_held(device) + crate::movies::recent_held(device) + crate::map::held(device) + crate::git::held(device);
        let room = super::room(device);
        let Some((fetch, _)) = super::held_cache(&device.dir, |c| cache_turn(fs, c, &snap, room, others), false) else { return };
        let offline = || !device.net.answering_any();
        for (id, b) in fetch_pinned(fs, &snap, &fetch, &offline) {
            super::held_cache(&device.dir, |c| c.fetched(&id, b), false);
        }
    }
}

/// At an unlock, with the drive running: its leftovers taken in. False
/// when the drive is not running here (its staged saves are all taken)
pub(crate) fn take_leftovers_now(client: &mut Client) -> bool {
    let Some(l) = LINUX.get() else { return false };
    take_leftovers(&l.leftovers, client);
    true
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
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
        spaces: HeldSpaces::default(),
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
    l.take(snapshot_with(c, device.session().is_some(), &spaces));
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

/// "Delete them" or "Put them back", for a program the drive stopped
pub(crate) fn answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    let l = LINUX.get().ok_or("the drive is not running")?;
    let back = l.fs.answer(program, delete, upto);
    Ok(json!({ "putBack": back.len() }))
}
