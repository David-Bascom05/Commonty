//! The drive in the app on Linux (files-drive.md): ~/Commonty mounted while
//! the switch is on (Settings, This device; on by default), in the GTK and
//! KDE places, and the drive's worker. The tree and the plans are taken
//! from the client while a sync or an unlock has it in hand; the worker
//! commits staged changes with the client lent between the sync's steps,
//! fetches what is pinned, evicts within the budget, and tells the kernel
//! what changed. No call from the system waits on any of it.
use super::bookmarks::{self, Places};
use super::fs::{Backend, Fs, Notice, Res, Snap};
use super::read::{self, Env, Source};
use crate::device::Device;
use commonty_drive::client::Own;
use commonty_drive::diff::{diff, Change};
use commonty_drive::names::System;
use commonty_drive::store::{Root, StageId};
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
        crate::device::now()
    }
}

// the window told, as an event on it (no permission needed to listen); a
// file opened while locked shows the unlock window
fn tell(app: &AppHandle, n: Notice) {
    let detail = match &n {
        Notice::Unlock => json!({ "unlock": true }),
        Notice::Offline(name) => json!({ "offline": name }),
        Notice::Refused(name, why) => json!({ "refused": name, "why": why }),
        Notice::Question(q) => json!({ "question": { "program": q.program, "deletions": q.deletions, "rewrites": q.rewrites } }),
    };
    if let Some(w) = app.get_webview_window("main") {
        if n == Notice::Unlock {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-drive', {{ detail: {detail} }}));"));
    }
}

/// The tree as the drive shows it and each own file's plan, from the
/// client in hand: the catalog alone
pub(crate) fn snapshot(c: &Client, unlocked: bool) -> Snap {
    let files = c.list().into_iter().map(commonty_drive::client::file).collect();
    let folders = c.folders().into_iter().map(String::into_bytes).collect();
    // a space's files and the Photos folder's come with their own steps
    let tree = tree::build(&Sources { files, folders, ..Default::default() }, System::Linux);
    let plans = if unlocked {
        let names: Vec<String> = tree.nodes().filter(|n| n.kind == Kind::File).filter_map(|n| match &n.home {
            tree::Home::Own(p) => String::from_utf8(p.clone()).ok(),
            _ => None,
        }).collect();
        c.plans_of(names.iter().map(String::as_str))
    } else {
        Default::default()
    };
    Snap { tree: Arc::new(tree), plans, unlocked }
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
        let fs = &self.fs;
        let now = crate::device::now();
        let leftovers = lock(&self.leftovers).as_ref().is_some_and(|l| !l.is_empty());
        let due = !lock(&fs.stage).plan(&fs.snap().tree, now).is_empty();
        if !due && !leftovers && self.found.load(Ordering::SeqCst) {
            return;
        }
        // nothing waits on the boxes once the client is held
        let waiting = lock(&fs.stage).staged_files().iter().any(|f| fs.scratch(f.1).is_some_and(|s| s.waits_on_boxes()));
        let done = device.with_client_lent(|client| {
            if let Some(names) = lock(&self.leftovers).take() {
                if let Err(e) = client.take_staged_named(&names) {
                    eprintln!("drive: saves from before not taken in yet: {e}");
                    *lock(&self.leftovers) = Some(names);
                }
            }
            let report = (due && !waiting).then(|| commit_with(fs, client, now));
            Ok((report, snapshot(client, true)))
        });
        let Ok((report, snap)) = done else { return };
        if !self.found.swap(true, Ordering::SeqCst) {
            // the chunks kept before a restart, found by the plans
            for n in snap.tree.nodes().filter(|n| n.kind == Kind::File) {
                if let tree::Home::Own(p) = &n.home {
                    if let Some(plan) = std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)) {
                        fs.kept.found(&n.id, &plan);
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
                fs.backend().tell(Notice::Refused(s.path, why));
            }
            if let Some(e) = r.later {
                eprintln!("drive: committing later: {e}");
            }
        }
        self.drop_staged(device);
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
        let others = crate::photos::recent_held(device) + crate::movies::recent_held(device) + crate::map::held(device) + crate::git::held(device) + crate::games_covers::held(device);
        let room = super::room(device);
        let Some((out, gone, fetch)) = super::held_cache(
            &device.dir,
            |c| {
                c.set_others(others);
                let a = c.arrived(&snap.tree);
                let out = c.evict(room);
                let fetch: Vec<Id> = c.pins().files.iter().filter(|id| !c.is_kept(id)).cloned().collect();
                (out, a.drop, fetch)
            },
            false,
        ) else {
            return;
        };
        for id in out.iter().chain(&gone) {
            fs.kept.drop_file(id);
        }
        let offline = || !device.net.answering_any();
        for id in fetch {
            let Some(n) = snap.tree.get(&id) else { continue };
            let tree::Home::Own(p) = &n.home else { continue };
            let Some(plan) = std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)) else { continue };
            let src = Source::new(plan, id.clone());
            let env = Env { kept: &fs.kept, offline: &offline, deadline: Instant::now() + fs.deadline };
            if (0..plan_len(&src)).all(|i| read::chunk(&env, &src, i).is_ok()) {
                let b = fs.kept.bytes_of(&id);
                super::held_cache(&device.dir, |c| c.fetched(&id, b), false);
            }
        }
    }
}

/// The staged changes that have settled committed through the client in
/// hand: the calls taken from the stage and settled after, the stage held
/// only for those two moments, never while storage works
pub(crate) fn commit_with(fs: &Fs, client: &mut Client, now: u64) -> commonty_drive::stage::Report {
    let tree = fs.snap().tree.clone();
    let mut batch = lock(&fs.stage).take(&tree, now);
    let staged = |id: StageId| -> std::io::Result<Box<dyn std::io::Read>> {
        fs.scratch(id).map(|s| Box::new(s.reader()) as Box<dyn std::io::Read>).ok_or_else(|| std::io::Error::other("no staged bytes"))
    };
    batch.run(&mut Own { client, staged: &staged });
    lock(&fs.stage).finish(batch, now)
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
        if staged.as_ref().is_some_and(|(_, p)| *p == spot.path) || s.writers() > 0 || s.waits_on_boxes() {
            continue;
        }
        // renamed since it was staged (an editor's temporary file put in
        // place): staged again under its name, the old one gone
        if let Some((name, _)) = staged {
            let _ = std::fs::remove_file(item(&name));
            s.set_durable(None);
        }
        if spot.root != Root::Own || commonty_drive::stage::litter(spot.name(), false) {
            continue;
        }
        let kept = commonty_storage::staging::stage(storage, &spot.path, base, now).and_then(|mut w| {
            std::io::copy(&mut s.reader(), &mut w)?;
            w.finish()
        });
        match kept {
            Ok(name) => s.set_durable(Some((name, spot.path.clone()))),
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
        leftovers: Mutex::new(Some(leftovers)),
        found: AtomicBool::new(false),
        told: Mutex::new(Vec::new()),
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
    l.take(snapshot(c, device.session().is_some()));
}

/// Locked: the plans and their keys go; names stay listed
pub(crate) fn locked() {
    if let Some(l) = LINUX.get() {
        l.fs.locked();
    }
}

/// This device was removed from the account: what the drive kept of
/// its files leaves it (files-drive.md, Threats: a revoked device)
pub(crate) fn revoked() {
    if let Some(l) = LINUX.get() {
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
