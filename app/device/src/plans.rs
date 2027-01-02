//! Where Photos' and Movies' files are, for reads with no client held
//! (storage's plan.rs): taken from the client at an unlock and at each
//! sync, while the client is in hand. A sync can hold the client for
//! minutes (2026-12-10: a 21 GB import went up inside one); a picture read
//! by its plan never waits for it, from this device's storage cache when
//! its bundle is not on the boxes yet, else from the boxes.
//!
//! The plans also say which files are Stored on the boxes: only those may
//! leave this device's recent cache (photos' cache.rs, Recent).
use crate::device::Device;
use commonty_storage::client::{Client, FilePlan, Plans};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The files planned: the grid's packs, screen pictures, originals (videos
/// play from them), Movies' pictures and videos.
pub const PREFIXES: &[&str] = &["photos/p/", "photos/s/", "photos/h/", "photos/o/", "movies/art/", "movies/o/"];
// what an unlock plans at once, before the client goes out: the grid's packs
const AT_UNLOCK: &[&str] = &["photos/p/"];
// files a recent cache keeps whose other copy is a storage file of the
// same name: only these wait for their plan to say Stored
pub(crate) const STORED_FIRST: &[&str] = &["photos/p/", "photos/s/", "photos/h/", "movies/art/"];

// each device's plans, with the sitting (lock epoch) they were taken in
fn plans() -> &'static Mutex<HashMap<PathBuf, (u64, Plans)>> {
    static P: OnceLock<Mutex<HashMap<PathBuf, (u64, Plans)>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn used_here(dir: &Path) -> bool { dir.join("photos").join("key.sealed").exists() || dir.join("movies").join("key.sealed").exists() }

/// At an unlock, the client in hand, for the sitting `epoch`: the grid's
/// packs planned (quick, the catalog alone), so the first screen never
/// waits for the sync after.
pub fn at_unlock(dir: &Path, c: &Client, epoch: u64) {
    if !used_here(dir) { return; }
    let fresh = c.plans(AT_UNLOCK);
    plans().lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_path_buf(), (epoch, fresh));
}

/// With the client in hand, its boxes reached: every file planned anew,
/// kept only if the sitting it began in is still the device's (a lock
/// meanwhile took the plans and their keys; none come back after it).
pub fn renew(device: &Device, c: &Client) {
    if !used_here(&device.dir) { return; }
    let Some(epoch) = device.session() else { return };
    // a client whose sitting ended plans nothing for this one
    if c.replaced() { return; }
    let fresh = c.plans(PREFIXES);
    keep(device, epoch, fresh);
}

// plans taken in sitting `epoch`, kept if it is still the device's: checked
// with the map held, so a lock's `forget` comes after and takes them
pub fn keep(device: &Device, epoch: u64, fresh: Plans) {
    let mut all = plans().lock().unwrap_or_else(|e| e.into_inner());
    if device.session() != Some(epoch) { return; }
    all.insert(device.dir.clone(), (epoch, fresh));
}

/// The device locked: every plan goes, with the keys in it.
pub fn forget(dir: &Path) {
    plans().lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
}

// for the end-to-end tests (testing.rs, Photos')
#[cfg(all(any(test, feature = "testing"), unix))]
pub fn count(dir: &Path) -> usize {
    plans().lock().unwrap_or_else(|e| e.into_inner()).get(dir).map_or(0, |p| p.1.len())
}

fn get(dir: &Path, name: &str) -> Option<Arc<FilePlan>> {
    plans().lock().unwrap_or_else(|e| e.into_inner()).get(dir)?.1.get(name)
}

// a plan of this sitting only: none while locked, none from another sitting
fn get_now(device: &Device, name: &str) -> Option<Arc<FilePlan>> {
    let epoch = device.session()?;
    let all = plans().lock().unwrap_or_else(|e| e.into_inner());
    let (at, p) = all.get(&device.dir)?;
    (*at == epoch).then(|| p.get(name)).flatten()
}

/// `name` changed or went: its plan is old.
pub fn changed(dir: &Path, name: &str) {
    if let Some(p) = plans().lock().unwrap_or_else(|e| e.into_inner()).get_mut(dir) { p.1.remove(name); }
}

/// Whether this device's copy of `name` may go: a storage file whose plan
/// says it is Stored on the boxes, or a copy made from one (a video's
/// opening bytes, a shared album's picture) that storage still holds.
pub fn safe(dir: PathBuf) -> Arc<dyn Fn(&str) -> bool + Send + Sync> {
    Arc::new(move |name: &str| {
        if !STORED_FIRST.iter().any(|p| name.starts_with(p)) { return true; }
        get(&dir, name).is_some_and(|p| p.stored())
    })
}

/// [offset, offset+len) of `name`, read with no client held: by its plan,
/// made now if there is none (the client asked, waited for if it is out),
/// and where a plan cannot read it, the client's own way.
pub fn read(device: &Device, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
    device.session().ok_or("locked")?;
    // saved while a sync had the client, not taken in yet (reads.rs)
    if let Some(b) = device.views.written(name) {
        let from = (offset as usize).min(b.len());
        let to = from.saturating_add(len.min(usize::MAX as u64) as usize).min(b.len());
        return Ok(b[from..to].to_vec());
    }
    if let Some(p) = get_now(device, name) {
        match p.range(offset, len) {
            Ok(b) => return Ok(b),
            // the plan is good: no box was asked
            Err(e) if e.not_asked() => return Err(e.to_string()),
            Err(_) => changed(&device.dir, name),
        }
    }
    // by the read copy, so a sync that has the client is not waited for
    let plan = match device.read_copy().ok().and_then(|c| c.plan(name).ok()) {
        Some(p) => Some(p),
        None => device.with_client(|c| Ok(c.plan(name).ok()))?,
    };
    if let Some(p) = plan {
        if PREFIXES.iter().any(|x| name.starts_with(x)) {
            let epoch = device.session();
            let mut all = plans().lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, all)) = all.get_mut(&device.dir) { if epoch == Some(*at) { all.insert(name, p.clone()); } }
        }
        if let Ok(b) = p.range(offset, len) { return Ok(b); }
    }
    use std::io::{Read, Seek, SeekFrom};
    device.with_client(|c| {
        let mut r = c.reader(name).map_err(|e| e.to_string())?;
        r.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        r.take(len).read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    })
}
