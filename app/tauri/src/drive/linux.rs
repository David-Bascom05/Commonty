//! The drive in the app on Linux (files-drive.md): ~/Commonty mounted while
//! the switch is on (Settings, This device; on by default), in the GTK and
//! KDE places, and the kernel told what changed. The worker behind it
//! (worker.rs) is shared with Android.
use super::bookmarks::{self, Places};
use super::fs::Fs;
use super::local::{Layer, Local, Snap};
use super::worker::{self, Surface};
use commonty_drive::tree::Id;
use commonty_app_device::device::Device;
use commonty_drive::diff::{diff, Change};
use commonty_drive::tree::Tree;
use fuser::INodeNo;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::AppHandle;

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

/// The folder as a FUSE mount
pub(crate) struct Mount {
    fs: Arc<Fs>,
    session: Mutex<Option<fuser::BackgroundSession>>,
    notifier: Mutex<Option<fuser::Notifier>>,
    problem: Mutex<Problem>,
    // the kernel told to forget these: (parent, name) or (inode, None)
    inval: Mutex<Vec<(u64, Option<String>)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn mount_point() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(FOLDER))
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

impl Mount {
    fn new(fs: Arc<Fs>) -> Mount {
        Mount { fs, session: Mutex::new(None), notifier: Mutex::new(None), problem: Mutex::new(Problem::None), inval: Mutex::new(Vec::new()) }
    }

    fn mounted(&self) -> bool {
        lock(&self.session).is_some()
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
}

impl Layer for Mount {
    fn local(&self) -> &Local {
        self.fs.local()
    }
    fn freed_later(&self, pinned: &dyn Fn(&Id) -> bool) -> Vec<Id> {
        self.fs.freed_later(pinned)
    }
}

impl Surface for Mount {
    fn shown(&self) -> bool {
        self.mounted()
    }

    fn show(&self, on: bool, _: &Path) {
        if on {
            self.turn_on()
        } else {
            self.turn_off()
        }
    }

    fn changed(&self, old: &Snap, new: &Snap) {
        let inv = invalidations(&self.fs, &old.tree, &new.tree);
        lock(&self.inval).extend(inv);
    }

    fn flush(&self, _: &Path) {
        self.tell_kernel();
    }

    // open handles read nothing more of what they opened until the unlock
    fn locked(&self) {
        self.fs.locked();
    }

    fn free_up(&self, ids: &[Id]) -> Vec<Id> {
        self.fs.free_up(ids)
    }

    /// The switch, the mount and the bookmarks as they are now
    fn status(&self, on: bool) -> Value {
        let problem = match &*lock(&self.problem) {
            Problem::None => Value::Null,
            Problem::NoFuse => json!("no-fuse"),
            Problem::NotEmpty => json!("not-empty"),
            Problem::Failed(e) => json!({ "failed": e }),
        };
        json!({ "on": on, "mounted": self.mounted(), "path": mount_point(), "problem": problem })
    }
}

fn has_fusermount() -> bool {
    if let Some(p) = std::env::var_os("FUSERMOUNT_PATH") {
        return Path::new(&p).exists();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain(["/usr/bin".into(), "/bin".into()]).any(|d| d.join("fusermount3").exists())
}

/// The drive started with the app: the folder mounted when the switch is
/// on, and the worker behind it
pub(crate) fn start(app: &AppHandle) {
    worker::start(app, |dir, backend| Some(Box::new(Mount::new(Arc::new(Fs::new(dir, backend)))) as Box<dyn Surface>));
}

/// The switch moved, or the page asks how the folder is
pub(crate) fn status(device: &Device) -> Value {
    worker::status(device, |on| json!({ "on": on, "mounted": false, "path": mount_point(), "problem": Value::Null }))
}
