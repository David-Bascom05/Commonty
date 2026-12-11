//! Importing into Photos (photos.md, Import): the old system's Ente library
//! and Google Takeout, from folders and files the person picks in the
//! system's dialog (the window never names a path). The Ente master key is
//! optional: the person types it in the import screen when they want albums,
//! captions and places too; it is used once, in memory, and never kept or
//! read from anywhere else. The import runs off the window's call and says
//! how far it is when asked.
use crate::device::Device;
use commonty_photos_import::{ente, plan::{self, Found}};
use commonty_photos_store::{library::{Upload, BIG}, Added, Given};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use zeroize::Zeroizing;

// what the person picked, and how the import under way is going
#[derive(Default)]
struct Draft {
    folders: Vec<PathBuf>,
    records: Option<PathBuf>,
    dump: Option<PathBuf>,
    takeout: Option<PathBuf>,
}
#[derive(Clone, Default)]
struct Progress { running: bool, total: usize, done: usize, failed: Vec<String>, stage: String, by_program: Option<std::time::Instant> }
// a program's import (photos.import, one file a request) counts as running
// this long after its last file
const PROGRAM_QUIET: std::time::Duration = std::time::Duration::from_secs(15);

fn draft() -> &'static Mutex<BTreeMap<PathBuf, Draft>> { static D: OnceLock<Mutex<BTreeMap<PathBuf, Draft>>> = OnceLock::new(); D.get_or_init(Default::default) }
fn progress() -> &'static Mutex<BTreeMap<PathBuf, Progress>> { static P: OnceLock<Mutex<BTreeMap<PathBuf, Progress>>> = OnceLock::new(); P.get_or_init(Default::default) }

fn names(paths: &[PathBuf]) -> Vec<String> { paths.iter().map(|p| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())).collect() }

impl Device {
    /// What is picked so far, by name only, and the import's progress.
    pub(crate) fn photos_import_state(&self) -> Value {
        let d = draft().lock().unwrap_or_else(|e| e.into_inner());
        let mut p = progress().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).cloned().unwrap_or_default();
        if p.by_program.is_some_and(|t| t.elapsed() > PROGRAM_QUIET) { p.running = false; p.stage = "Done".into(); }
        let d = d.get(&self.dir);
        json!({
            "folders": d.map(|d| names(&d.folders)).unwrap_or_default(),
            "records": d.and_then(|d| d.records.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "dump": d.and_then(|d| d.dump.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "takeout": d.and_then(|d| d.takeout.as_ref()).map(|r| names(std::slice::from_ref(r))[0].clone()),
            "running": p.running, "total": p.total, "done": p.done, "failed": p.failed.len(), "failures": p.failed.iter().take(20).collect::<Vec<_>>(), "stage": p.stage,
        })
    }

    /// Keep what the person picked in the dialog.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn photos_import_picked(&self, what: &str, paths: Vec<PathBuf>) -> Value {
        {
            let mut all = draft().lock().unwrap_or_else(|e| e.into_inner());
            let d = all.entry(self.dir.clone()).or_default();
            match what {
                "folders" => { for p in paths { if !d.folders.contains(&p) { d.folders.push(p); } } }
                "records" => d.records = paths.into_iter().next(),
                "dump" => d.dump = paths.into_iter().next(),
                "takeout" => d.takeout = paths.into_iter().next(),
                _ => {}
            }
        }
        self.photos_import_state()
    }

    pub(crate) fn photos_import_clear(&self) -> Value {
        draft().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.dir);
        self.photos_import_state()
    }

    /// A file a program imported (photos_agent.rs): counted where Photos
    /// shows an import's progress, unless the import screen's is running.
    pub(crate) fn photos_program_imported(&self, failed: Option<String>) {
        let mut all = progress().lock().unwrap_or_else(|e| e.into_inner());
        let p = all.entry(self.dir.clone()).or_default();
        if p.running && p.by_program.is_none() { return; }
        if !p.by_program.is_some_and(|t| t.elapsed() <= PROGRAM_QUIET) {
            *p = Progress { stage: "Importing".into(), ..Progress::default() };
        }
        p.running = true;
        p.by_program = Some(std::time::Instant::now());
        p.done += 1;
        if let Some(e) = failed { p.failed.push(e); }
    }

    /// An import that could not start, said where its progress is read.
    pub(crate) fn photos_import_failed(&self, why: &str) {
        let mut p = progress().lock().unwrap_or_else(|e| e.into_inner());
        *p.entry(self.dir.clone()).or_default() = Progress { running: false, stage: format!("Not started: {why}"), ..Progress::default() };
    }

    /// Plan the import from what was picked (reading every file once, and
    /// the dump with the key when one is given), then bring it in. Returns
    /// once planned; the rest runs on.
    pub(crate) fn photos_import_plan(&self, source: &str, key: Option<Zeroizing<String>>) -> Result<Vec<Found>, String> {
        self.photos_unlocked()?;
        if progress().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).is_some_and(|p| p.running) { return Err("an import is already running".into()); }
        let (folders, records, dump, takeout) = {
            let all = draft().lock().unwrap_or_else(|e| e.into_inner());
            let d = all.get(&self.dir).ok_or("pick what to import first")?;
            (d.folders.clone(), d.records.clone(), d.dump.clone(), d.takeout.clone())
        };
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
    pub(crate) fn photos_send_one(&self, f: Found) -> Result<(), String> {
        let given = Given { taken: f.taken, place: f.place, caption: f.caption.clone(), favourite: f.favourite };
        let up = Upload { name: f.name.clone(), bytes: Vec::new(), from: Some(f.from.clone()), modified: f.modified, given };
        let size = std::fs::metadata(&f.path).map_err(|e| format!("{}: {e}", f.name))?.len();
        let added = if size >= BIG {
            let path = f.path.clone();
            let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::BufReader::new(std::fs::File::open(&path)?))) };
            self.photos_add_big(&open, up)?
        } else {
            let bytes = std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.name))?;
            self.photos_add_uploads(vec![Upload { bytes, ..up }])?.pop().ok_or("nothing added")?
        };
        match added { Added::Entry { .. } => Ok(()), Added::Failed(e) => Err(e) }
    }

    /// Bring planned files in, a few at a time so the library is never held
    /// long; files too large to hold are streamed. Albums join by name at
    /// the end. Every failure is listed; the rest goes on.
    pub(crate) fn photos_import_run(&self, found: Vec<Found>) {
        let set = |f: &dyn Fn(&mut Progress)| { let mut p = progress().lock().unwrap_or_else(|e| e.into_inner()); f(p.entry(self.dir.clone()).or_default()); };
        set(&|p| *p = Progress { running: true, total: found.len(), stage: "Importing".into(), ..Progress::default() });
        let mut albums: BTreeMap<String, Vec<[u8; 32]>> = BTreeMap::new();
        let mut batch: Vec<(Upload, Vec<String>)> = Vec::new();
        let mut held = 0u64;
        let flush = |batch: &mut Vec<(Upload, Vec<String>)>, albums: &mut BTreeMap<String, Vec<[u8; 32]>>| {
            if batch.is_empty() { return; }
            let (ups, names): (Vec<Upload>, Vec<Vec<String>>) = std::mem::take(batch).into_iter().unzip();
            let n = ups.len();
            match self.photos_add_uploads(ups) {
                Ok(added) => for (a, an) in added.into_iter().zip(names) {
                    match a {
                        Added::Entry { id, .. } => for album in an { albums.entry(album).or_default().push(id); },
                        Added::Failed(e) => set(&|p| p.failed.push(e.clone())),
                    }
                },
                Err(e) => set(&|p| p.failed.push(format!("{n} files: {e}"))),
            }
            set(&|p| p.done += n);
        };
        for f in found {
            if self.photos_unlocked().is_err() { set(&|p| p.failed.push("the device locked: import again to go on".into())); break; }
            let given = Given { taken: f.taken, place: f.place, caption: f.caption.clone(), favourite: f.favourite };
            let size = std::fs::metadata(&f.path).map(|m| m.len()).unwrap_or(0);
            let up = Upload { name: f.name.clone(), bytes: Vec::new(), from: Some(f.from.clone()), modified: f.modified, given };
            if size >= BIG {
                flush(&mut batch, &mut albums);
                held = 0;
                let path = f.path.clone();
                let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::BufReader::new(std::fs::File::open(&path)?))) };
                match self.photos_add_big(&open, up) {
                    Ok(Added::Entry { id, .. }) => for album in &f.albums { albums.entry(album.clone()).or_default().push(id); },
                    Ok(Added::Failed(e)) | Err(e) => set(&|p| p.failed.push(e.clone())),
                }
                set(&|p| p.done += 1);
                continue;
            }
            match std::fs::read(&f.path) {
                Ok(bytes) => { held += bytes.len() as u64; batch.push((Upload { bytes, ..up }, f.albums.clone())); }
                Err(e) => { set(&|p| { p.failed.push(format!("{}: {e}", f.name)); p.done += 1; }); continue; }
            }
            if batch.len() >= 4 || held >= 256 << 20 { flush(&mut batch, &mut albums); held = 0; }
        }
        flush(&mut batch, &mut albums);
        set(&|p| p.stage = "Albums".into());
        for (name, ids) in albums {
            if let Err(e) = self.photos_album_named_add(&name, &ids) { set(&|p| p.failed.push(format!("album {name}: {e}"))); }
        }
        set(&|p| { p.running = false; p.stage = "Done".into(); });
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
