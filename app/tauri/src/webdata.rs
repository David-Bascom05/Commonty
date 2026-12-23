//! The window's own website data on Linux (WebKitGTK), kept small: its disk
//! cache is cut back past CAP before the window starts (nothing the app
//! serves through `photo:` is cached there: those answers say no-store, as
//! the app's own capped caches hold them), and data of origins that are not
//! the app's (the old system's pages, from before) is let go. Checked at
//! every start, only by the one copy of the app that holds the lock.
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::path::{Path, PathBuf};

/// The most WebKit's disk cache keeps between starts.
pub const CAP: u64 = 100 << 20;

// WebKitGTK's folder for the app: Tauri gives the window the app's data
// folder ($XDG_DATA_HOME/<identifier>)
fn folder(identifier: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join(identifier))
}

fn size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() { return m.len(); }
    std::fs::read_dir(p).map_or(0, |d| d.filter_map(|e| e.ok()).map(|e| size(&e.path())).sum())
}

// a local storage file of an origin that is not the app's own page: the
// app's page is never on an http(s) origin but Windows' tauri.localhost
fn foreign(file: &str) -> bool {
    (file.starts_with("http_") || file.starts_with("https_")) && !file.contains("tauri.localhost")
}

/// Before the window starts: WebKit's disk cache past CAP goes, and the
/// CacheStorage and local storage of other origins. Quiet on any error.
pub fn tidy(identifier: &str) {
    let Some(dir) = folder(identifier) else { return };
    if !dir.is_dir() { return; }
    // another copy of the app running uses these folders now: left alone
    let Ok(lock) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("webdata.lock")) else { return };
    if lock.try_lock().is_err() { return; }
    // held while this copy runs
    std::mem::forget(lock);
    tidy_in(&dir);
}

fn tidy_in(dir: &Path) {
    let cache = dir.join("WebKitCache");
    if size(&cache) > CAP { let _ = std::fs::remove_dir_all(&cache); }
    // the app's page uses no CacheStorage: what is there is the old system's
    let _ = std::fs::remove_dir_all(dir.join("CacheStorage"));
    if let Ok(d) = std::fs::read_dir(dir.join("localstorage")) {
        for e in d.filter_map(|e| e.ok()) {
            if foreign(&e.file_name().to_string_lossy()) { let _ = std::fs::remove_file(e.path()); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_cache_and_other_origins_go_the_apps_own_stay() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("WebKitCache/Version 17/Blobs")).unwrap();
        std::fs::write(p.join("WebKitCache/Version 17/Blobs/a"), vec![0u8; 1 << 20]).unwrap();
        std::fs::create_dir_all(p.join("CacheStorage/56112EBD")).unwrap();
        std::fs::create_dir_all(p.join("localstorage")).unwrap();
        for f in ["tauri_localhost_0.localstorage", "commonty_localhost_0.localstorage", "http_127.0.0.1_8096.localstorage", "https_photos.commonty.org_0.localstorage-wal", "https_tauri.localhost_0.localstorage"] {
            std::fs::write(p.join("localstorage").join(f), b"x").unwrap();
        }
        tidy_in(p);
        assert!(p.join("WebKitCache").exists(), "a small cache stays");
        assert!(!p.join("CacheStorage").exists());
        let mut left: Vec<String> = std::fs::read_dir(p.join("localstorage")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["commonty_localhost_0.localstorage", "https_tauri.localhost_0.localstorage", "tauri_localhost_0.localstorage"]);
        std::fs::write(p.join("WebKitCache/Version 17/Blobs/b"), vec![0u8; (CAP + 1) as usize]).unwrap();
        tidy_in(p);
        assert!(!p.join("WebKitCache").exists(), "past the cap it goes");
    }
}
