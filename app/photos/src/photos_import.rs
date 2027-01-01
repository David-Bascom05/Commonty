//! Importing into Photos (photos.md, Import): the old system's Ente library
//! and Google Takeout, from folders and files the person picks in the
//! system's dialog (the window never names a path). The Ente master key is
//! optional: the person types it in the import screen when they want albums,
//! captions and places too; it is used once, in memory, and never kept or
//! read from anywhere else. The import runs off the window's call and says
//! how far it is when asked.
//!
//! Files go from their source straight to the boxes (photos.rs, Sending):
//! no copy of them is kept here. What is not in yet is listed, sealed beside
//! the library (`Pending`: path, size, modified time, hash): when the boxes
//! were away, or the app stopped, the import goes on later by itself,
//! reading each source again, and refuses one that changed. A file leaves the
//! list once it is in the library and in its albums, or was refused.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_shared_take::picked::Picked;
use commonty_photos_import::{ente, plan::{self, Found}};
use crate::photos::Bring;
use commonty_photos_store::{library::{Upload, BIG}, Added, Given};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use commonty_app_device::sitting::OfSitting;
use std::sync::Mutex;
use zeroize::Zeroizing;

// what the person picked, and how the import under way is going
#[derive(Clone, Default)]
struct Draft {
    folders: Vec<PathBuf>,
    records: Option<PathBuf>,
    dump: Option<PathBuf>,
    takeout: Option<PathBuf>,
    // zips Commonty exported, or a folder of one (photos_import_own.rs)
    own: Vec<PathBuf>,
}
#[derive(Clone, Default)]
pub(crate) struct Progress { pub(crate) running: bool, pub(crate) total: usize, pub(crate) done: usize, pub(crate) failed: Vec<String>, pub(crate) stage: String, by_program: Option<std::time::Instant>, pub(crate) waiting: usize }

// A file an import has not brought in yet, and how its source was when the
// import began: one that changed since is refused, never stored half
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    path: PathBuf,
    size: u64,
    mtime: i64,
    // the original's hash, once a read of it went that far
    #[serde(default)]
    hash: Option<String>,
    name: String,
    from: String,
    modified: i64,
    taken: Option<i64>,
    place: Option<(f64, f64)>,
    caption: Option<String>,
    favourite: bool,
    albums: Vec<String>,
}

const PENDING: &str = "import-pending";
// how often the list is written while an import runs: a crash redoes at
// most this much, and what is already in is known again (`already_in`)
const PENDING_EVERY: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 0 } else { 20 });
// files brought in together: their grid tiles and the library's record
// written once for all of them
const BATCH: usize = 8;

fn mtime(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

impl Pending {
    fn of(f: &Found) -> Option<Pending> {
        let m = std::fs::metadata(&f.path).ok()?;
        Some(Pending { path: f.path.clone(), size: m.len(), mtime: mtime(&m), hash: None, name: f.name.clone(), from: f.from.clone(), modified: f.modified,
            taken: f.taken, place: f.place, caption: f.caption.clone(), favourite: f.favourite, albums: f.albums.clone() })
    }
    // a file the person added by picking it
    pub fn added(path: &std::path::Path) -> Option<Pending> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        Pending::of(&Found { path: path.into(), name, from: "added".into(), ..Default::default() })
    }
    fn upload(&self, bytes: Vec<u8>) -> Upload {
        Upload { name: self.name.clone(), bytes, from: Some(self.from.clone()), modified: self.modified,
            given: Given { taken: self.taken, place: self.place, caption: self.caption.clone(), favourite: self.favourite, ..Given::default() } }
    }
    // the source as it was when listed, or why not
    fn unchanged(&self) -> Result<(), String> {
        let m = std::fs::metadata(&self.path).map_err(|e| format!("{}: {e}", self.name))?;
        if m.len() != self.size || mtime(&m) != self.mtime { return Err(format!("{}: changed since the import began; import it again", self.name)); }
        Ok(())
    }
}
// a program's import (photos.import, one file a request) counts as running
// this long after its last file
const PROGRAM_QUIET: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Default)]
struct Import {
    draft: Option<Draft>,
    progress: Progress,
    // the files still to come in, while this device's disk does not take
    // their list: what an import left is then not forgotten until a lock
    unkept: Option<Vec<Pending>>,
}
impl OfSitting for Import {
    const APP: &'static str = "photos";
}
// one import at a time: the last sitting's ends at its next step
pub(crate) static ONE: Mutex<()> = Mutex::new(());

// for the import of an export (photos_import_own.rs): it shows where this does
pub(crate) fn progress(s: &commonty_app_device::sitting::Sitting, f: impl FnOnce(&mut Progress)) { s.memory(|i: &mut Import| f(&mut i.progress)); }
pub(crate) fn own_picked(s: &commonty_app_device::sitting::Sitting) -> Vec<PathBuf> { s.memory(|i: &mut Import| i.draft.as_ref().map(|d| d.own.clone())).flatten().unwrap_or_default() }

fn names(paths: &[PathBuf]) -> Vec<String> { paths.iter().map(|p| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())).collect() }

/// The files brought in and not in their albums yet, by album: each its
/// place in the import's list, and its id in the library
pub type Albums = BTreeMap<String, Vec<(usize, [u8; 32])>>;

/// What photos_import.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosImportExt {
    fn photos_import_state(&self) -> Value;
    #[cfg(not(target_os = "android"))]
    fn photos_import_picked(&self, what: &str, paths: Vec<PathBuf>) -> Value;
    fn photos_import_clear(&self) -> Value;
    fn photos_program_imported(&self, failed: Option<String>);
    fn photos_import_failed(&self, why: &str);
    fn photos_import_plan(&self, source: &str, key: Option<Zeroizing<String>>) -> Result<Vec<Found>, String>;
    fn photos_send_one(&self, f: Found) -> Result<(), String>;
    fn pending_read(&self) -> Result<Vec<Pending>, String>;
    fn pending_write(&self, list: &[Pending]);
    fn photos_pending(&self) -> usize;
    fn photos_import_run(&self, found: Vec<Found>);
    fn photos_resume(&self);
    fn photos_import_pending(&self, list: Vec<Pending>, stage: &str);
    fn already_in(&self, f: &Pending) -> Option<[u8; 32]>;
    fn join_albums(&self, albums: &mut Albums) -> Vec<String>;
}

impl PhotosImportExt for Device {
    /// What is picked so far, by name only, and the import's progress.
    fn photos_import_state(&self) -> Value {
        let (d, mut p) = self.this_sitting().and_then(|s| s.memory(|i: &mut Import| (i.draft.clone(), i.progress.clone()))).unwrap_or_default();
        if p.by_program.is_some_and(|t| t.elapsed() > PROGRAM_QUIET) { p.running = false; p.stage = "Done".into(); }
        let d = d.as_ref();
        json!({
            "folders": d.map(|d| names(&d.folders)).unwrap_or_default(),
            "records": d.and_then(|d| d.records.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "dump": d.and_then(|d| d.dump.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "takeout": d.and_then(|d| d.takeout.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "own": d.map(|d| names(&d.own)).unwrap_or_default(),
            "running": p.running, "total": p.total, "done": p.done, "failed": p.failed.len(), "failures": p.failed.iter().take(20).collect::<Vec<_>>(), "stage": p.stage,
            // what an import has still to bring in, by itself later
            "waiting": if p.running { p.waiting } else { self.photos_pending() },
        })
    }

    /// Keep what the person picked in the dialog.
    #[cfg(not(target_os = "android"))]
    fn photos_import_picked(&self, what: &str, paths: Vec<PathBuf>) -> Value {
        if let Some(s) = self.this_sitting() {
            s.memory(|i: &mut Import| { let d = i.draft.get_or_insert_default(); match what {
                "folders" => { for p in paths { if !d.folders.contains(&p) { d.folders.push(p); } } }
                "records" => d.records = paths.into_iter().next(),
                "dump" => d.dump = paths.into_iter().next(),
                "takeout" => d.takeout = paths.into_iter().next(),
                "own" | "ownFolder" if !paths.is_empty() => d.own = paths,
                _ => {}
            } });
        }
        self.photos_import_state()
    }

    fn photos_import_clear(&self) -> Value {
        if let Some(s) = self.this_sitting() { s.memory(|i: &mut Import| i.draft = None); }
        self.photos_import_state()
    }

    /// A file a program imported (photos_agent.rs): counted where Photos
    /// shows an import's progress, unless the import screen's is running.
    fn photos_program_imported(&self, failed: Option<String>) {
        let Some(s) = self.this_sitting() else { return };
        s.memory(|i: &mut Import| {
            let p = &mut i.progress;
            if p.running && p.by_program.is_none() { return; }
            if p.by_program.is_none_or(|t| t.elapsed() > PROGRAM_QUIET) {
                *p = Progress { stage: "Importing".into(), ..Progress::default() };
            }
            p.running = true;
            p.by_program = Some(std::time::Instant::now());
            p.done += 1;
            if let Some(e) = failed { p.failed.push(e); }
        });
    }

    /// An import that could not start, said where its progress is read.
    fn photos_import_failed(&self, why: &str) {
        if let Some(s) = self.this_sitting() {
            s.memory(|i: &mut Import| i.progress = Progress { running: false, stage: format!("Not started: {why}"), ..Progress::default() });
        }
    }

    /// Plan the import from what was picked (reading every file once, and
    /// the dump with the key when one is given), then bring it in. Returns
    /// once planned; the rest runs on.
    fn photos_import_plan(&self, source: &str, key: Option<Zeroizing<String>>) -> Result<Vec<Found>, String> {
        self.photos_unlocked()?;
        let (running, draft) = self.this_sitting().and_then(|s| s.memory(|i: &mut Import| (i.progress.running, i.draft.clone()))).ok_or("locked")?;
        if running { return Err("an import is already running".into()); }
        let Draft { folders, records, dump, takeout } = draft.ok_or("pick what to import first")?;
        match source {
            "takeout" => plan::takeout(&takeout.ok_or("pick the Takeout folder")?),
            "ente" => {
                if folders.is_empty() { return Err("pick the folders with the Ente originals".into()); }
                let records = ente::manifest(&std::fs::read(records.ok_or("pick the Ente records (results.jsonl)")?).map_err(|e| e.to_string())?)?;
                let opened = match key.filter(|k| !k.trim().is_empty()) {
                    None => None,
                    Some(k) => {
                        use base64::Engine;
                        let raw = Zeroizing::new(base64::engine::general_purpose::STANDARD.decode(k.trim()).map_err(|_| "the key is not base64")?);
                        let dump = std::fs::read(dump.ok_or("pick Ente's database dump to read albums with the key")?).map_err(|e| e.to_string())?;
                        // the library's owner, as the records name it
                        let mut owners: BTreeMap<&str, usize> = BTreeMap::new();
                        for r in records.values() { *owners.entry(r.owner.as_str()).or_default() += 1; }
                        let owner = owners.into_iter().max_by_key(|(_, n)| *n).map(|(o, _)| o.to_string()).ok_or("the records name no owner")?;
                        Some(ente::open(&dump, &owner, &raw)?)
                    }
                };
                plan::ente(&folders, &records, opened.as_ref())
            }
            _ => Err("import from Ente or Takeout".into()),
        }
    }

    /// One file sent on its own (backup): streamed when too large to hold.
    fn photos_send_one(&self, f: Found) -> Result<(), String> {
        let given = Given { taken: f.taken, place: f.place, caption: f.caption.clone(), favourite: f.favourite, ..Given::default() };
        let up = Upload { name: f.name.clone(), bytes: Vec::new(), from: Some(f.from.clone()), modified: f.modified, given };
        let size = std::fs::metadata(&f.path).map_err(|e| format!("{}: {e}", f.name))?.len();
        let one = if size >= BIG {
            Bring::Big(Picked::at(f.path.clone()), up)
        } else {
            Bring::Whole(Upload { bytes: std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.name))?, ..up })
        };
        match self.photos_bring(vec![one])?.0.pop().ok_or("nothing added")?.0 { Added::Entry { .. } => Ok(()), Added::Failed(e) => Err(e) }
    }

    fn pending_read(&self) -> Result<Vec<Pending>, String> {
        if let Some(list) = self.this_sitting().and_then(|s| s.memory(|i: &mut Import| i.unkept.clone())).flatten() {
            return Ok(list);
        }
        let p = crate::photos::library_of(self)?;
        let kept = p.read().local(PENDING)?;
        kept.map_or(Ok(Vec::new()), |b| serde_json::from_slice(&b).map_err(|e| format!("the list of files still to import does not read: {e}")))
    }

    fn pending_write(&self, list: &[Pending]) {
        let Ok(p) = crate::photos::library_of(self) else { return };
        // never over a list that does not read now
        if let Err(e) = self.pending_read() { return eprintln!("photos: the import's list is left as it is: {e}"); }
        let Some(s) = self.this_sitting() else { return };
        let bytes = serde_json::to_vec(list).unwrap_or_default();
        let kept = p.read().put_local(PENDING, &bytes);
        s.memory(|i: &mut Import| i.unkept = kept.is_err().then(|| list.to_vec()));
        if let Err(e) = kept { eprintln!("photos: the import's list was not kept: {e}"); }
    }

    /// How many files an import still has to bring in.
    fn photos_pending(&self) -> usize { self.pending_read().map_or(0, |l| l.len()) }

    /// Bring planned files in, a few at a time so the library is never held
    /// long; files too large to hold are streamed. Albums join by name at
    /// the end. Every failure is listed; the rest goes on. What the boxes
    /// could not take waits, listed, and goes on later (`photos_resume`).
    fn photos_import_run(&self, found: Vec<Found>) {
        let mut list = self.pending_read().unwrap_or_else(|e| { eprintln!("photos: {e}"); Vec::new() });
        let fresh: Vec<Pending> = found.iter().filter_map(Pending::of).filter(|p| !list.iter().any(|q| q.path == p.path)).collect();
        list.extend(fresh);
        self.pending_write(&list);
        self.photos_import_pending(list, "Importing");
    }

    /// An import that did not finish, gone on with (the boxes were away, or
    /// the app stopped): each source read again and checked first. Quiet
    /// when there is nothing, or an import is running.
    fn photos_resume(&self) {
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        if self.this_sitting().and_then(|s| s.memory(|i: &mut Import| i.progress.running)) != Some(false) { return; }
        let list = match self.pending_read() { Ok(l) => l, Err(e) => return eprintln!("photos: {e}") };
        if list.is_empty() { return crate::photos_import_own::go_on(self); }
        self.photos_import_pending(list, "Going on with the import");
    }

    fn photos_import_pending(&self, mut list: Vec<Pending>, stage: &str) {
        let Some(s) = self.this_sitting() else { return };
        let set = |f: &dyn Fn(&mut Progress)| { s.memory(|i: &mut Import| f(&mut i.progress)); };
        set(&|p| *p = Progress { running: true, total: list.len(), stage: stage.into(), ..Progress::default() });
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut albums = Albums::new();
        // brought in or refused; it stays listed while an album still lacks it
        let mut done = vec![false; list.len()];
        let left = |list: &[Pending], done: &[bool], albums: &Albums| -> Vec<Pending> {
            let lacking: BTreeSet<usize> = albums.values().flatten().map(|(i, _)| *i).collect();
            list.iter().enumerate().filter(|(i, _)| !done[*i] || lacking.contains(i)).map(|(_, p)| p.clone()).collect()
        };
        let mut written = std::time::Instant::now();
        let mut at = 0;
        let mut boxes_away = false;
        let mut full = false;
        while at < list.len() {
            // locked: it goes on after the next unlock
            if !s.now() || self.photos_unlocked().is_err() { return; }
            // the next few files, while their bytes stay small
            let mut batch: Vec<(usize, Bring)> = Vec::new();
            let mut held = 0u64;
            while at < list.len() && batch.len() < BATCH && held < BIG {
                let i = at;
                at += 1;
                let f = &list[i];
                if let Some(id) = self.already_in(f) {
                    for album in &f.albums { albums.entry(album.clone()).or_default().push((i, id)); }
                    set(&|p| p.done += 1);
                    done[i] = true;
                    continue;
                }
                if let Err(e) = f.unchanged() { set(&|p| { p.failed.push(e.clone()); p.done += 1; }); done[i] = true; continue; }
                if f.size >= BIG { batch.push((i, Bring::Big(Picked::at(f.path.clone()), f.upload(Vec::new())))); held = BIG; continue; }
                match std::fs::read(&f.path) {
                    Ok(bytes) => {
                        let hash = blake3::hash(&bytes).to_hex().to_string();
                        if f.hash.as_ref().is_some_and(|h| *h != hash) {
                            set(&|p| { p.failed.push(format!("{}: changed since the import began; import it again", f.name)); p.done += 1; });
                            done[i] = true;
                            continue;
                        }
                        held += bytes.len() as u64;
                        batch.push((i, Bring::Whole(f.upload(bytes))));
                    }
                    Err(e) => { set(&|p| { p.failed.push(format!("{}: {e}", f.name)); p.done += 1; }); done[i] = true; }
                }
            }
            if batch.is_empty() { continue; }
            let (which, files): (Vec<usize>, Vec<Bring>) = batch.into_iter().unzip();
            let n = which.len();
            let before = self.refused_for_room();
            match self.photos_bring(files) {
                Ok((added, away)) => {
                    boxes_away |= away;
                    for (i, (a, hash, no_room)) in which.into_iter().zip(added) {
                        match a {
                            Added::Entry { id, .. } => {
                                for album in &list[i].albums { albums.entry(album.clone()).or_default().push((i, id)); }
                                done[i] = true;
                                set(&|p| p.done += 1);
                            }
                            // the boxes did not take it, or this device had no
                            // room: it waits, its hash kept
                            Added::Failed(_) if away || no_room => { list[i].hash = hash.map(hex::encode); full |= no_room; }
                            Added::Failed(e) => { done[i] = true; set(&|p| { p.failed.push(e.clone()); p.done += 1; }); }
                        }
                    }
                }
                // no room: these wait with the rest, said once below
                Err(_) if self.refused_for_room() != before => full = true,
                Err(e) => { set(&|p| p.failed.push(format!("{n} files: {e}"))); }
            }
            if full { set(&|p| p.failed.push("This device's disk is full: the import goes on once there is room.".into())); }
            if boxes_away || full { break; }
            if written.elapsed() > PENDING_EVERY {
                // an album that failed is tried again at the end, and said then
                self.join_albums(&mut albums);
                self.pending_write(&left(&list, &done, &albums));
                written = std::time::Instant::now();
            }
        }
        set(&|p| p.stage = "Albums".into());
        for e in self.join_albums(&mut albums) { set(&|p| p.failed.push(e.clone())); }
        // what came in leaves the list; what is left waits
        let list = left(&list, &done, &albums);
        self.pending_write(&list);
        let waiting = list.len();
        set(&|p| {
            p.running = false;
            p.waiting = waiting;
            p.stage = if waiting == 0 { "Done".into() } else if boxes_away { "Waiting for your boxes".into() } else { "Not finished".into() };
        });
    }

    // the files put in their albums; those of an album that failed stay, and why
    fn join_albums(&self, albums: &mut Albums) -> Vec<String> {
        let mut failed = Vec::new();
        albums.retain(|name, files| {
            let ids: Vec<[u8; 32]> = files.iter().map(|(_, id)| *id).collect();
            let put = self.photos_album_named_add(name, &ids);
            if let Err(e) = &put { failed.push(format!("album {name}: {e}")); }
            put.is_err()
        });
        failed
    }

    // a listed file that is in the library already: one of its name and size,
    // from the same source, holding the same bytes. One in Trash comes out of
    // it: the person wants the photo they import
    fn already_in(&self, f: &Pending) -> Option<[u8; 32]> {
        let p = crate::photos::library_of(self).ok()?;
        let like: Vec<([u8; 32], bool)> = {
            let lib = p.read();
            let mut like: Vec<_> = lib.library().items.values()
                .filter(|i| i.name == f.name && i.bytes == f.size && i.from.as_deref() == Some(f.from.as_str()) && i.taken == f.taken.unwrap_or(i.taken))
                .map(|i| (i.id, i.trashed.is_some())).collect();
            like.sort_unstable_by_key(|(id, trashed)| (*trashed, *id));
            like
        };
        if like.is_empty() { return None; }
        let mut h = blake3::Hasher::new();
        // its source is gone since: it was brought in before the import stopped
        if std::fs::File::open(&f.path).and_then(|file| h.update_reader(file).map(drop)).is_err() {
            return like.into_iter().find(|(_, trashed)| !trashed).map(|(id, _)| id);
        }
        let (b, hash) = (crate::photos::Store(self), *h.finalize().as_bytes());
        for (id, trashed) in like {
            if p.read().made_from(&b, &id, &hash) != Ok(true) { continue; }
            if trashed {
                let out = p.write().change(&b, &id, commonty_app_device::device::now() as i64, |l| l.restore(&id));
                if let Err(e) = out { eprintln!("photos: an imported photo is not out of Trash: {e}"); continue; }
            }
            return Some(id);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_paths_show_by_name_only() {
        assert_eq!(names(&[PathBuf::from("/home/someone/private/rescued-photos")]), vec!["rescued-photos".to_string()]);
    }
}
