//! The folder there or not: mounted at ~/Commonty by the system's
//! `fusermount3`, no root needed, for this user only and read-only
use crate::fs::{Fs, Fuse};
use commonty_app_device::device::Device;
use fuser::{BackgroundSession, Config, INodeNo, MountOption, Notifier, SessionACL};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
struct Here {
    // where, once the app started it: never in its tests
    at: Option<PathBuf>,
    session: Option<BackgroundSession>,
    problem: Value,
    // every mount a program may still read from, one turned off in use too
    told: Vec<(Notifier, Arc<Fs>)>,
}

static HERE: Mutex<Option<Here>> = Mutex::new(None);
// one switch at a time
static TURN: Mutex<()> = Mutex::new(());

fn here() -> MutexGuard<'static, Option<Here>> {
    HERE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn start(device: &Device) {
    let at = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Commonty"));
    start_at(device, at);
}

pub(crate) fn start_at(device: &Device, at: Option<PathBuf>) {
    here().get_or_insert_with(Here::default).at = at;
    switched(device);
}

pub(crate) fn switched(device: &Device) {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if !device.settings().drive {
        return off();
    }
    if let Some(h) = here().as_mut().filter(|h| h.session.is_none()) {
        h.on(device);
    }
}

pub(crate) fn stop() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    off();
}

// nothing of it held meanwhile: a program may be in the folder still
fn off() {
    let taken = here().as_mut().and_then(|h| {
        h.problem = Value::Null;
        h.session.take()
    });
    let Some(s) = taken else { return };
    match s.umount_and_join() {
        Ok(()) => drop(here().as_mut().and_then(|h| h.told.pop())),
        // out of the folders already, it ends with the last program that has
        // a file of it open
        Err(e) => eprintln!("files: the folder is still in use: {e}"),
    }
}

pub(crate) fn at() -> Option<PathBuf> {
    here().as_ref().and_then(|h| h.at.clone())
}

pub(crate) fn status() -> Value {
    match here().as_ref() {
        Some(h) => json!({ "path": h.at, "mounted": h.session.is_some(), "problem": h.problem }),
        None => Value::Null,
    }
}

/// Locked: the kernel drops what it has of the files' bytes, open and mapped
/// files' too. The sitting is over, so nothing more is handed out, and a page
/// on its way now is dropped once it is there
pub(crate) fn forget() {
    let told: Vec<_> = here().iter().flat_map(|h| &h.told).cloned().collect();
    for (kernel, fs) in told {
        let read = std::mem::take(&mut *fs.read.lock().unwrap_or_else(|e| e.into_inner()));
        for ino in read {
            if let Err(e) = kernel.inval_inode(INodeNo(ino), 0, 0) {
                // ENODEV: that mount is gone, and its pages with it
                if e.raw_os_error() != Some(19) {
                    eprintln!("files: the system keeps part of a file: {e}");
                }
                break;
            }
        }
    }
}

pub(crate) fn mount(fs: &Arc<Fs>, at: &Path, auto: bool) -> std::io::Result<BackgroundSession> {
    let config = |auto: Option<MountOption>| {
        let mut c = Config::default();
        c.mount_options = vec![MountOption::RO, MountOption::FSName("commonty".into()), MountOption::Subtype("commonty".into()), MountOption::NoDev, MountOption::NoSuid];
        c.mount_options.extend(auto);
        c.acl = SessionACL::Owner;
        c.n_threads = Some(2);
        c
    };
    // gone with the app, however it ends; a fusermount3 before 3.15 cannot
    match fuser::spawn_mount(Fuse(fs.clone()), at, &config(auto.then_some(MountOption::AutoUnmount))) {
        Err(e) if auto && e.kind() == std::io::ErrorKind::InvalidInput => fuser::spawn_mount(Fuse(fs.clone()), at, &config(None)),
        r => r,
    }
}

fn has_fusermount() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain(["/usr/bin".into(), "/bin".into()]).any(|d| d.join("fusermount3").exists())
}

impl Here {
    fn on(&mut self, device: &Device) {
        let Some(at) = &self.at else { return };
        self.problem = Value::Null;
        if !has_fusermount() {
            self.problem = "no-fuse".into();
            return;
        }
        // left by an app that ended without taking it away: ENOTCONN
        if std::fs::read_dir(at).is_err_and(|e| e.raw_os_error() == Some(107)) {
            let _ = std::process::Command::new("fusermount3").args(["-u", "-z"]).arg(at).status();
        }
        let _ = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(at);
        match std::fs::read_dir(at).map(|mut d| d.next().is_some()) {
            Ok(false) => {}
            Ok(true) => {
                self.problem = "not-empty".into();
                return;
            }
            Err(e) => {
                self.problem = e.to_string().into();
                return;
            }
        }
        let fs = Arc::new(Fs::new(device));
        match mount(&fs, at, true) {
            Ok(s) => {
                self.told.push((s.notifier(), fs));
                self.session = Some(s);
            }
            Err(e) => self.problem = e.to_string().into(),
        }
    }
}
