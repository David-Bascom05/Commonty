//! Backup from this computer (photos.md, Backup): folders the person picks
//! (a camera's import folder, a phone plugged in) are looked through after
//! each unlock and every few minutes while unlocked, and new photos and
//! videos go up. It goes one way: a file deleted here stays in Photos. How the
//! folders are looked through is the apps' shared part (commonty-shared-take,
//! watched.rs); what was sent is remembered sealed on this device, and
//! storage's own byte-for-byte check keeps a file sent twice from costing
//! twice.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_import::plan::Found;
pub use commonty_shared_take::watched::EVERY;
use commonty_shared_take::watched::{Disk, New, Progress, Take, Watched};
use serde_json::Value;
use std::path::Path;
#[cfg(not(target_os = "android"))]
use std::path::PathBuf;
use std::sync::Mutex;

pub(crate) const KINDS: &[&str] = &["jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "avif", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2", "mp4", "mov", "m4v", "3gp", "avi", "mkv", "webm"];

#[derive(Clone, Default)]
pub(crate) struct Running(pub(crate) Progress);
impl OfSitting for Running {
    const APP: &'static str = "photos";
}
// one pass at a time: the last sitting's ends at its next file
static ONE: Mutex<()> = Mutex::new(());
// what is kept is read, changed and written by one at a time
static KEEPING: Mutex<()> = Mutex::new(());

fn is_media(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// What photos_backup.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosBackupExt {
    fn backup_state(&self) -> Result<Watched, String>;
    fn backup_save(&self, s: &Watched) -> Result<(), String>;
    fn photos_backup_view(&self) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn photos_backup_add(&self, folders: Vec<PathBuf>) -> Result<Value, String>;
    fn photos_backup_remove(&self, at: usize) -> Result<Value, String>;
    fn photos_backup_pass(&self, now: i64);
}

impl PhotosBackupExt for Device {
    fn backup_state(&self) -> Result<Watched, String> {
        let p = crate::photos::library_of(self)?;
        let lib = p.read();
        let Some(b) = lib.local("backup")? else { return Ok(Watched::default()) };
        serde_json::from_slice(&b).map_err(|e| format!("this device's backup folders do not read: {e}"))
    }
    fn backup_save(&self, s: &Watched) -> Result<(), String> {
        let p = crate::photos::library_of(self)?;
        let lib = p.read();
        lib.put_local("backup", &serde_json::to_vec(s).map_err(|e| e.to_string())?)
    }

    /// The watched folders, by name, and how backup is going.
    fn photos_backup_view(&self) -> Result<Value, String> {
        self.photos_unlocked()?;
        let r = self.this_sitting().and_then(|s| s.memory(|r: &mut Running| r.clone())).ok_or("locked")?;
        Ok(self.backup_state()?.view(&r.0))
    }

    #[cfg(not(target_os = "android"))]
    fn photos_backup_add(&self, folders: Vec<PathBuf>) -> Result<Value, String> {
        self.photos_unlocked()?;
        kept(self, |s| s.add(folders))?;
        self.photos_backup_view()
    }

    fn photos_backup_remove(&self, at: usize) -> Result<Value, String> {
        self.photos_unlocked()?;
        kept(self, |s| s.remove(at))?;
        self.photos_backup_view()
    }

    /// Look through the watched folders and send what is new. Quiet when
    /// there are none or a pass is already going.
    fn photos_backup_pass(&self, now: i64) {
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        let mut s = match self.backup_state() {
            Ok(s) => s,
            Err(e) => return eprintln!("photos: no backup now: {e}"),
        };
        if s.folders().is_empty() { return; }
        let Some(sitting) = self.this_sitting() else { return };
        let _one = match ONE.try_lock() {
            Ok(one) => one,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        s.pass(now, &Disk, &Backup { device: self, sitting: &sitting });
    }
}

fn kept(device: &Device, change: impl FnOnce(&mut Watched)) -> Result<(), String> {
    let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = device.backup_state()?;
    change(&mut s);
    device.backup_save(&s)
}

struct Backup<'a> { device: &'a Device, sitting: &'a Sitting }
impl Take for Backup<'_> {
    fn wants(&self, path: &Path) -> bool { is_media(path) }
    fn going(&self) -> bool { self.sitting.now() && self.device.photos_unlocked().is_ok() }
    fn take(&self, n: New) -> Result<(), String> {
        self.device.photos_send_one(Found { path: n.path, name: n.file.name, modified: n.file.modified, from: "Backed up from this computer".into(), ..Found::default() })
    }
    fn keep(&self, known: &Watched) {
        if let Err(e) = kept(self.device, |s| s.learn(known)) { eprintln!("photos: what was backed up is not noted yet: {e}"); }
    }
    fn progress(&self, now: &Progress) { self.sitting.memory(|r: &mut Running| r.0 = now.clone()); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_photos_and_videos_are_backed_up() {
        for yes in ["a.JPG", "b.heic", "c.mov", "d.Nef", "e.mp4"] { assert!(is_media(Path::new(yes)), "{yes}"); }
        for no in ["notes.txt", "Thumbs.db", "x.json", "noext"] { assert!(!is_media(Path::new(no)), "{no}"); }
    }
}
