//! Backup from this computer (photos.md, Backup): folders the person picks
//! (a camera's import folder, a phone plugged in) are looked through after
//! each unlock and every few minutes while unlocked, and new photos and
//! videos go up. It goes one way: a file deleted here stays in Photos. What
//! was sent is remembered by path, size and time, sealed on this device;
//! storage's own byte-for-byte check keeps a file sent twice from costing
//! twice. A file still being written (changed in the last minute) waits.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_photos_import::plan::{self, Found};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

// how often the folders are looked through while unlocked
pub const EVERY: std::time::Duration = std::time::Duration::from_secs(300);
// a file changed this recently may still be being written
const SETTLED: i64 = 60;

const KINDS: &[&str] = &["jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "avif", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2", "mp4", "mov", "m4v", "3gp", "avi", "mkv", "webm"];

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    folders: Vec<PathBuf>,
    // path -> (size, modified, sha256) of each file sent
    sent: BTreeMap<PathBuf, (u64, i64, String)>,
    last: i64,
    last_sent: usize,
}

#[derive(Clone, Default)]
struct Running { on: bool, done: usize, total: usize, failed: Vec<String> }

fn running() -> &'static Mutex<BTreeMap<PathBuf, Running>> { static R: std::sync::OnceLock<Mutex<BTreeMap<PathBuf, Running>>> = std::sync::OnceLock::new(); R.get_or_init(Default::default) }

/// Locked: the names in what failed go
pub(crate) fn forget(dir: &std::path::Path) {
    if let Some(r) = running().lock().unwrap_or_else(|e| e.into_inner()).get_mut(dir) {
        r.failed.clear();
    }
}

fn is_media(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// What photos_backup.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosBackupExt {
    fn backup_state(&self) -> Result<State, String>;
    fn backup_save(&self, s: &State) -> Result<(), String>;
    fn photos_backup_view(&self) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn photos_backup_add(&self, folders: Vec<PathBuf>) -> Result<Value, String>;
    fn photos_backup_remove(&self, at: usize) -> Result<Value, String>;
    fn photos_backup_pass(&self, now: i64);
}

impl PhotosBackupExt for Device {
    fn backup_state(&self) -> Result<State, String> {
        let p = crate::photos::library_of(self)?;
        let lib = p.read().unwrap_or_else(|e| e.into_inner());
        let Some(b) = lib.local("backup")? else { return Ok(State::default()) };
        serde_json::from_slice(&b).map_err(|e| format!("this device's backup folders do not read: {e}"))
    }
    fn backup_save(&self, s: &State) -> Result<(), String> {
        let p = crate::photos::library_of(self)?;
        let lib = p.read().unwrap_or_else(|e| e.into_inner());
        lib.put_local("backup", &serde_json::to_vec(s).map_err(|e| e.to_string())?)
    }

    /// The watched folders, by name, and how backup is going.
    fn photos_backup_view(&self) -> Result<Value, String> {
        self.photos_unlocked()?;
        let s = self.backup_state()?;
        let r = running().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).cloned().unwrap_or_default();
        Ok(json!({
            "folders": s.folders.iter().enumerate().map(|(i, f)| json!({ "at": i, "name": f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned()) })).collect::<Vec<_>>(),
            "last": s.last, "lastSent": s.last_sent, "running": r.on, "done": r.done, "total": r.total, "failed": r.failed.iter().take(20).collect::<Vec<_>>(),
        }))
    }

    #[cfg(not(target_os = "android"))]
    fn photos_backup_add(&self, folders: Vec<PathBuf>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let mut s = self.backup_state()?;
        for f in folders { if !s.folders.contains(&f) { s.folders.push(f); } }
        self.backup_save(&s)?;
        self.photos_backup_view()
    }

    fn photos_backup_remove(&self, at: usize) -> Result<Value, String> {
        self.photos_unlocked()?;
        let mut s = self.backup_state()?;
        if at < s.folders.len() {
            let gone = s.folders.remove(at);
            s.sent.retain(|p, _| !p.starts_with(&gone));
        }
        self.backup_save(&s)?;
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
        if s.folders.is_empty() { return; }
        {
            let mut r = running().lock().unwrap_or_else(|e| e.into_inner());
            let me = r.entry(self.dir.clone()).or_default();
            if me.on { return; }
            *me = Running { on: true, ..Running::default() };
        }
        let mut todo: Vec<(Found, (u64, i64, String))> = Vec::new();
        for folder in &s.folders {
            // an unplugged phone or camera: nothing to do there now
            let Ok(files) = plan::files(std::slice::from_ref(folder)) else { continue };
            for path in files.into_iter().filter(|p| is_media(p)) {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                if now.saturating_sub(modified) < SETTLED { continue; }
                let before = s.sent.get(&path).cloned();
                if before.as_ref().is_some_and(|b| (b.0, b.1) == (meta.len(), modified)) { continue; }
                // touched but the same bytes: remembered anew, not sent again
                let Ok(sha) = plan::sha256(&path) else { continue };
                if before.is_some_and(|b| b.2 == sha) { s.sent.insert(path, (meta.len(), modified, sha)); continue; }
                let stamp = (meta.len(), modified, sha);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                todo.push((Found { path, name, modified, from: "Backed up from this computer".into(), ..Found::default() }, stamp));
            }
        }
        let set = |f: &dyn Fn(&mut Running)| { let mut r = running().lock().unwrap_or_else(|e| e.into_inner()); f(r.entry(self.dir.clone()).or_default()); };
        set(&|r| r.total = todo.len());
        let mut sent = 0;
        for (found, stamp) in todo {
            if self.photos_unlocked().is_err() { break; }
            let path = found.path.clone();
            match self.photos_send_one(found) {
                Ok(()) => { s.sent.insert(path, stamp); sent += 1; }
                Err(e) => set(&|r| r.failed.push(e.clone())),
            }
            set(&|r| r.done += 1);
            // remembered as it goes: a pass cut short starts where it stopped
            if sent % 20 == 0 { let _ = self.backup_save(&s); }
        }
        s.last = now;
        s.last_sent = sent;
        let _ = self.backup_save(&s);
        set(&|r| r.on = false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_photos_and_videos_are_backed_up() {
        for yes in ["a.JPG", "b.heic", "c.mov", "d.Nef", "e.mp4"] { assert!(is_media(std::path::Path::new(yes)), "{yes}"); }
        for no in ["notes.txt", "Thumbs.db", "x.json", "noext"] { assert!(!is_media(std::path::Path::new(no)), "{no}"); }
    }
}
