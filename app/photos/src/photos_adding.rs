//! "Add photos" on a computer, gone on with after a lock or a stop
//! (photos.md, Import): the picked files not in yet are listed by path,
//! sealed beside the library, each leaving the list once it is in or cannot
//! be. What is left goes in after the next unlock, and the page then says
//! what is missing (`photos_added_later`), as it does of an adding that ran
//! through.
#[allow(unused_imports)]
use crate::prelude::*;
use crate::photos_import::Pending;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_shared_take::picked::Picked;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;

const LEFT: &str = "adding";

// the paths being added in this sitting, so what goes on by itself leaves
// them alone, and what became of those that did, until the page asks
#[derive(Default)]
struct Here {
    now: HashSet<PathBuf>,
    later: Vec<Value>,
}
impl OfSitting for Here {
    const APP: &'static str = "photos";
}
struct Adding(Sitting, Vec<PathBuf>);
impl Adding {
    // those of `paths` not being added already
    fn begin(d: &Device, paths: Vec<PathBuf>) -> Result<Adding, String> {
        let s = d.this_sitting().ok_or("locked")?;
        let paths = s.memory(|h: &mut Here| paths.into_iter().filter(|p| h.now.insert(p.clone())).collect()).ok_or("locked")?;
        Ok(Adding(s, paths))
    }
}
impl Drop for Adding {
    fn drop(&mut self) {
        self.0.memory(|h: &mut Here| for p in &self.1 { h.now.remove(p); });
    }
}

/// What became of files that went in by themselves, for the page to say once
#[cfg(any(target_os = "ios", all(test, unix)))]
pub(crate) fn say_later(d: &Device, became: Vec<Value>) {
    if let Some(s) = d.this_sitting() { s.memory(|h: &mut Here| h.later.extend(became)); }
}

/// What photos_adding.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosAddingExt {
    fn photos_add_paths(&self, paths: Vec<PathBuf>) -> Result<Value, String>;
    fn photos_add_resume(&self);
    fn photos_added_later(&self) -> Value;
}

// the list as it is kept, changed and kept again, with no other change between
fn left(p: &commonty_photos_store::Shared, change: impl FnOnce(&mut Vec<PathBuf>)) -> Result<(), String> {
    let lib = p.read();
    let _turn = lib.local_turn();
    let mut list = match lib.local(LEFT)? {
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("the list of files still to add does not read: {e}"))?,
        None => Vec::new(),
    };
    change(&mut list);
    lib.put_local(LEFT, &serde_json::to_vec(&list).map_err(|e| e.to_string())?)
}

// one after the other, until the device locks: what became of each
fn add(d: &Device, p: &commonty_photos_store::Shared, Adding(sitting, paths): &Adding, again: bool) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for path in paths {
        if !sitting.now() { return Err("locked".into()); }
        // in before the stop, and not off the list yet
        let there = again.then(|| Pending::added(path).and_then(|f| d.already_in(&f))).flatten();
        let r = match there {
            Some(id) => vec![json!({ "id": hex::encode(id), "shared": true })],
            None => d.photos_add_picked(vec![Picked::at(path.clone())])?.as_array().cloned().unwrap_or_default(),
        };
        // the lock stopped it: it stays on the list
        if !sitting.now() && r.iter().any(|r| r["id"].is_null()) { return Err("locked".into()); }
        if let Err(e) = left(p, |l| l.retain(|x| x != path)) { eprintln!("photos: {e}"); }
        out.extend(r);
    }
    Ok(out)
}

impl PhotosAddingExt for Device {
    /// Files the person picked, added one by one
    fn photos_add_paths(&self, paths: Vec<PathBuf>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let p = crate::photos::library_of(self)?;
        let on = Adding::begin(self, paths)?;
        // the list is for a stop: adding does not wait for it
        if let Err(e) = left(&p, |l| for path in &on.1 { if !l.contains(path) { l.push(path.clone()); } }) { eprintln!("photos: {e}"); }
        add(self, &p, &on, false).map(|r| json!(r))
    }

    /// What an earlier adding left, added. Quiet when there is nothing.
    fn photos_add_resume(&self) {
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        let Ok(p) = crate::photos::library_of(self) else { return };
        let mut paths = Vec::new();
        if let Err(e) = left(&p, |l| paths = l.clone()) { return eprintln!("photos: {e}"); }
        let Ok(on) = Adding::begin(self, paths) else { return };
        if on.1.is_empty() { return; }
        if let Ok(r) = add(self, &p, &on, true) { on.0.memory(|h: &mut Here| h.later.extend(r)); }
    }

    /// What became of the files that went on by themselves, told once
    fn photos_added_later(&self) -> Value {
        json!(self.this_sitting().and_then(|s| s.memory(|h: &mut Here| std::mem::take(&mut h.later))).unwrap_or_default())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_core::lock::Why;
    use commonty_app_device::testing::{alone, PIN};

    fn jpeg(n: u8) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(64, 48, image::Rgb([n, 120, 30])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
        out
    }

    // the second file is read only once the device locked: it and those after
    // it go in after the unlock, once each, and the one gone by then is named
    #[test]
    fn photos_picked_before_a_lock_go_in_after_it_and_what_is_missing_is_said() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let at = |n: u8| tmp.path().join(format!("{n}.jpg"));
        for n in [1, 3, 4] { std::fs::write(at(n), jpeg(n * 40)).unwrap(); }
        assert!(std::process::Command::new("mkfifo").arg(at(2)).status().unwrap().success());
        std::thread::scope(|s| {
            let adding = s.spawn(|| d.photos_add_paths((1..=4).map(at).collect()));
            let open = std::fs::OpenOptions::new().write(true).open(at(2)).unwrap();
            d.lock(Why::Asked);
            drop(open);
            assert!(adding.join().unwrap().is_err());
        });
        std::fs::remove_file(at(2)).unwrap();
        std::fs::write(at(2), jpeg(80)).unwrap();
        std::fs::remove_file(at(4)).unwrap();
        d.unlock(Some(PIN)).unwrap();
        d.photos_add_resume();
        let names = || {
            let p = crate::photos::library_of(&d).unwrap();
            let mut n: Vec<String> = p.read().library().items.values().map(|i| i.name.clone()).collect();
            n.sort();
            n
        };
        assert_eq!(names(), ["1.jpg", "2.jpg", "3.jpg"]);
        let said = d.photos_added_later();
        let missing: Vec<_> = said.as_array().unwrap().iter().filter(|r| r["id"].is_null()).map(|r| r["name"].clone()).collect();
        assert_eq!((said.as_array().unwrap().len(), missing), (3, vec![json!("4.jpg")]), "{said}");
        assert_eq!(d.photos_added_later(), json!([]), "said once");
        // stopped after a file was in and before it left the list
        left(&crate::photos::library_of(&d).unwrap(), |l| l.push(at(1))).unwrap();
        d.photos_add_resume();
        assert_eq!(names().len(), 3);
        assert!(d.photos_added_later()[0]["id"].is_string());
    }
}
