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
//!
//! Google's export is read where it is, parts and all (core/photos/import,
//! export.rs). Its photos have an id made of their bytes, so that the same one
//! is one entry however often, and on however many devices, it is imported.
//! What came of it is kept, sealed on this device, until the next import:
//! "Try again" reads the same parts and takes only what is not in yet.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_shared_take::picked::Picked;
use commonty_photos_import::{ente, export::{self, Choose, Report}, packed::Parts, plan::{self, Found}};
use crate::photos::Bring;
use commonty_photos_core::facts::{As, Facts, Import as From, With};
use commonty_photos_store::{library::{Upload, BIG}, Added, Given};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use commonty_app_device::sitting::OfSitting;
use std::sync::Mutex;
use zeroize::Zeroizing;

// what the person picked, and how the import under way is going
#[derive(Clone, Default)]
struct Draft {
    folders: Vec<PathBuf>,
    records: Option<PathBuf>,
    dump: Option<PathBuf>,
    // zips Commonty exported, or a folder of one (photos_import_own.rs)
    own: Vec<PathBuf>,
    takeout: Vec<PathBuf>,
    choose: Choose,
}
#[derive(Clone, Default)]
pub(crate) struct Progress { pub(crate) running: bool, pub(crate) total: usize, pub(crate) done: usize, pub(crate) failed: Vec<String>, pub(crate) stage: String, by_program: Option<std::time::Instant>, pub(crate) waiting: usize }

// A file an import has not brought in yet, and how its source was when the
// import began: one that changed since is refused, never stored half
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    #[serde(flatten)]
    found: Found,
    // (always there: a list of something else is not read as files of no name)
    mtime: i64,
}

// What came of the last import: where it came from, for trying again, and
// what is said of it
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Outcome {
    picked: Vec<PathBuf>,
    trash: bool,
    partner: bool,
    came: usize,
    already: usize,
    albums: BTreeSet<String>,
    report: Report,
    failed: Vec<(String, String)>,
    // not looked at: the person stopped it
    left: usize,
    // locked in Google, and shown here: a person had them so
    locked_shown: usize,
}
const OUTCOME: &str = "import-outcome";
// the marks of what is in, 16 bytes each
const DONE: &str = "import-done";

// A file as the import knew it: with more known of it since (its part with
// the details was missing), it is another and is looked at again
fn mark(f: &Found) -> [u8; 16] {
    let at = f.inside.as_ref().map_or_else(|| f.path.to_string_lossy().into_owned(), |i| i.at.clone());
    let of = json!([at, f.size, f.taken, f.place, f.caption, f.albums, f.people, f.favourite, f.hidden, f.archived, f.bare, f.still.is_some(), f.original.is_some()]);
    let mut out = [0; 16];
    out.copy_from_slice(&blake3::hash(of.to_string().as_bytes()).as_bytes()[..16]);
    out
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

// the id of a photo that is one however often it comes, by its bytes: known
// to this library alone
fn id_of(fp_key: &[u8; 32], hash: &[u8; 32]) -> [u8; 32] {
    *blake3::keyed_hash(&blake3::derive_key("commonty photos 2027 an imported photo's id", fp_key), hash).as_bytes()
}

// what was done with a photo that is here already: nothing of note, hidden as
// Google had it locked, or that and left as the person has it
enum Known { Same, Hid, Shown }

// the picture a moving half goes with, and the photo an edited copy was made from
type Links = (Option<With>, Option<[u8; 32]>);

// not there now, its disk unplugged: it waits; or why it cannot come in
enum No { Away(PathBuf), Never(String) }

impl Pending {
    fn of(f: &Found) -> Option<Pending> {
        let mut found = f.clone();
        let mtime = match &f.inside {
            Some(i) => i.archive_time,
            None => { let m = std::fs::metadata(&f.path).ok()?; found.size = m.len(); mtime(&m) }
        };
        Some(Pending { found, mtime })
    }
    // a file the person added by picking it
    pub fn added(path: &Path) -> Option<Pending> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        Pending::of(&Found { path: path.into(), name, from: "added".into(), ..Default::default() })
    }
    fn upload(&self, bytes: Vec<u8>, id: Option<[u8; 32]>, (with, copy_of): Links, now: i64) -> Upload {
        let f = &self.found;
        let facts = Facts { people: f.people.clone(), archived: f.archived, bare: f.once && f.bare, with, copy_of, import: f.once.then(|| From { export: f.export.clone(), at: 0 }), ..Facts::default() };
        Upload { name: f.name.clone(), bytes, from: Some(f.from.clone()), modified: f.modified,
            given: Given { taken: f.taken, place: f.place, caption: f.caption.clone(), favourite: f.favourite, id, offset: f.offset, hidden: f.hidden, trashed: f.trashed.then_some(now), facts } }
    }
    // the source as it was when listed, or why not
    fn unchanged(&self) -> Result<(), No> {
        let f = &self.found;
        let m = match std::fs::metadata(&f.path) {
            Ok(m) => m,
            Err(e) if f.inside.is_some() && e.kind() == std::io::ErrorKind::NotFound => return Err(No::Away(f.path.clone())),
            Err(e) => return Err(No::Never(e.to_string())),
        };
        let size = f.inside.as_ref().map_or(f.size, |i| i.archive_size);
        if m.len() != size || mtime(&m) != self.mtime { return Err(No::Never("changed since the import began; import it again".into())); }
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
    outcome: Option<Outcome>,
    stop: bool,
}
impl OfSitting for Import {
    const APP: &'static str = "photos";
}
// one import at a time: the last sitting's ends at its next step
pub(crate) static ONE: Mutex<()> = Mutex::new(());

// for the import of an export (photos_import_own.rs): it shows where this does
pub(crate) fn progress(s: &commonty_app_device::sitting::Sitting, f: impl FnOnce(&mut Progress)) { s.memory(|i: &mut Import| f(&mut i.progress)); }
pub(crate) fn own_picked(s: &commonty_app_device::sitting::Sitting) -> Vec<PathBuf> { s.memory(|i: &mut Import| i.draft.as_ref().map(|d| d.own.clone())).flatten().unwrap_or_default() }
// whether it is to end: its stop is taken with the asking
pub(crate) fn stopped(s: &commonty_app_device::sitting::Sitting) -> bool { s.memory(|i: &mut Import| std::mem::take(&mut i.stop)) == Some(true) }
/// An import of Commonty's own begins: none, where another is running.
pub(crate) fn own_begun(device: &Device, s: &commonty_app_device::sitting::Sitting) -> Result<(), String> {
    let first = s.memory(|i: &mut Import| !i.progress.running && { (i.stop, i.progress) = (false, Progress { running: true, stage: "Reading files".into(), ..Progress::default() }); true });
    if first != Some(true) { return Err("an import is already running".into()); }
    device.outcome_begun(Outcome::default(), false)
}
pub(crate) fn own_ended(device: &Device, came: usize, already: usize, albums: BTreeSet<String>, failed: Vec<(String, String)>, left: usize) {
    device.outcome_keep(&Outcome { came, already, albums, failed, left, ..Outcome::default() }, &HashSet::new());
}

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
    fn photos_import_choose(&self, trash: bool, partner: bool);
    fn photos_import_stop(&self) -> Result<Value, String>;
    fn photos_import_again(&self) -> Result<Vec<Found>, String>;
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
            "own": d.map(|d| names(&d.own)).unwrap_or_default(),
            "takeout": d.map(|d| names(&d.takeout)).unwrap_or_default(),
            "outcome": self.outcome().filter(|_| !p.running).map(|o| json!({ "files": o.report.files, "copies": o.report.copies, "elsewhere": o.report.elsewhere, "left": o.left, "lockedShown": o.locked_shown, "came": o.came, "already": o.already, "albums": o.albums.len(), "trash": o.report.trash, "partner": o.report.partner,
                "missing": o.report.missing, "broken": o.report.broken, "noFile": o.report.no_file, "noFileNames": o.report.no_file_names, "bare": o.report.bare,
                "failed": o.failed.len(), "failures": o.failed.iter().take(200).collect::<Vec<_>>(), "again": !o.picked.is_empty() })),
            "running": p.running, "total": p.total, "done": p.done, "failed": p.failed.len(), "failures": p.failed.iter().take(20).collect::<Vec<_>>(), "stage": p.stage,
            // what an import has still to bring in, by itself later
            "waiting": if p.running { p.waiting } else { self.photos_pending().max(p.waiting) },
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
                "own" if !paths.is_empty() => d.own = paths,
                "takeout" => { for p in paths { if !d.takeout.contains(&p) { d.takeout.push(p); } } }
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
        let Draft { folders, records, dump, takeout, choose, .. } = draft.ok_or("pick what to import first")?;
        match source {
            "takeout" if takeout.is_empty() => Err("pick the parts of the Takeout export, or the folder they are in".into()),
            "takeout" => self.read_export(&takeout, choose, false),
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
                let found = plan::ente(&folders, &records, opened.as_ref())?;
                self.outcome_begun(Outcome::default(), false)?;
                Ok(found)
            }
            _ => Err("import from Ente or Takeout".into()),
        }
    }

    fn photos_import_choose(&self, trash: bool, partner: bool) {
        if let Some(s) = self.this_sitting() { s.memory(|i: &mut Import| i.draft.get_or_insert_default().choose = Choose { trash, partner }); }
    }

    /// What is under way ends at its next file, and what waits is let go:
    /// what came in stays.
    fn photos_import_stop(&self) -> Result<Value, String> {
        self.photos_unlocked()?;
        let s = self.this_sitting().ok_or("locked")?;
        let running = s.memory(|i: &mut Import| { i.stop = i.progress.running; i.progress.running }).unwrap_or(false);
        if !running {
            crate::photos_import_own::forget(self)?;
            s.memory(|i: &mut Import| i.progress.waiting = 0);
            let left = self.pending_read()?.len();
            self.pending_write(&[]);
            if let Some(mut o) = self.outcome().filter(|_| left > 0) { o.left = left; self.outcome_begun(o, true)?; }
        }
        Ok(self.photos_import_state())
    }

    /// The same parts again, those picked by now among them: what is not in.
    fn photos_import_again(&self) -> Result<Vec<Found>, String> {
        self.photos_unlocked()?;
        let o = self.outcome().filter(|o| !o.picked.is_empty()).ok_or("there is no import to try again")?;
        self.read_export(&o.picked, Choose { trash: o.trash, partner: o.partner }, true)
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
        let mut gone: Vec<(String, String)> = Vec::new();
        let listed: HashSet<(PathBuf, Option<u64>)> = list.iter().map(|p| (p.found.path.clone(), p.found.inside.as_ref().map(|i| i.start))).collect();
        list.extend(found.iter().filter(|f| !listed.contains(&(f.path.clone(), f.inside.as_ref().map(|i| i.start)))).filter_map(|f| {
            let p = Pending::of(f);
            if p.is_none() { gone.push((f.name.clone(), "it is not where it was".to_string())); }
            p
        }));
        if let Some(mut o) = self.outcome().filter(|_| !gone.is_empty()) { o.failed.extend(gone); if let Err(e) = self.outcome_begun(o, true) { eprintln!("photos: {e}"); } }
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
        let Ok(p) = crate::photos::library_of(self) else { return };
        let set = |f: &dyn Fn(&mut Progress)| { s.memory(|i: &mut Import| f(&mut i.progress)); };
        set(&|p| *p = Progress { running: true, total: list.len(), stage: stage.into(), ..Progress::default() });
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut albums = Albums::new();
        let mut outcome = self.outcome().unwrap_or_default();
        let mut marks: HashSet<[u8; 16]> = p.read().local(DONE).ok().map(done_marks).unwrap_or_default();
        // a photo's moving half is in no album itself
        let is_part = |id: &[u8; 32]| p.read().library().get(id).is_some_and(|x| x.facts().with.is_some());
        let (parts, mut sizes) = (Parts::default(), Sizes::of(&p.read()));
        // brought in or refused; it stays listed while an album still lacks it
        let mut done = vec![false; list.len()];
        let mut refused = vec![false; list.len()];
        let mut away: BTreeSet<PathBuf> = BTreeSet::new();
        let no = |i: usize, f: &Pending, why: &str, done: &mut [bool], refused: &mut [bool], outcome: &mut Outcome| {
            (done[i], refused[i]) = (true, true);
            let why = why.strip_prefix(&f.found.name).and_then(|w| w.strip_prefix(": ")).unwrap_or(why).to_string();
            set(&|p| { p.failed.push(format!("{}: {why}", f.found.name)); p.done += 1; });
            outcome.failed.push((f.found.name.clone(), why));
        };
        let left = |list: &[Pending], done: &[bool], albums: &Albums| -> Vec<Pending> {
            let lacking: BTreeSet<usize> = albums.values().flatten().map(|(i, _)| *i).collect();
            list.iter().enumerate().filter(|(i, _)| !done[*i] || lacking.contains(i)).map(|(_, p)| p.clone()).collect()
        };
        let keep = |list: &[Pending], done: &[bool], refused: &[bool], albums: &Albums, marks: &mut HashSet<[u8; 16]>, outcome: &Outcome| {
            let lacking: BTreeSet<usize> = albums.values().flatten().map(|(i, _)| *i).collect();
            marks.extend(list.iter().enumerate().filter(|(i, p)| p.found.once && done[*i] && !refused[*i] && !lacking.contains(i)).map(|(_, p)| mark(&p.found)));
            self.outcome_keep(outcome, marks);
        };
        let (mut written, mut cost) = (std::time::Instant::now(), std::time::Duration::ZERO);
        let mut at = 0;
        let mut boxes_away = false;
        let mut full = false;
        let mut stopped = false;
        while at < list.len() {
            // locked: it goes on after the next unlock
            if !s.now() || self.photos_unlocked().is_err() { return; }
            if s.memory(|i: &mut Import| std::mem::take(&mut i.stop)) == Some(true) { stopped = true; break; }
            // the next few files, while their bytes stay small
            let mut batch: Vec<(usize, Bring)> = Vec::new();
            let mut held = 0u64;
            let mut hid = Vec::new();
            // (and no more than some that are here already, so that a lock or a stop is heard)
            let most = at + 200;
            while at < list.len() && at < most && batch.len() < BATCH && held < BIG && !boxes_away {
                let i = at;
                at += 1;
                let f = list[i].clone();
                if f.found.inside.is_some() && away.contains(&f.found.path) { continue; }
                match f.unchanged() {
                    Ok(()) => {}
                    Err(No::Away(part)) => { away.insert(part); continue; }
                    // brought in before the import stopped, and its source gone since
                    Err(No::Never(e)) => match self.already_in(&f).filter(|_| !f.found.once) {
                        Some(id) => { for album in &f.found.albums { albums.entry(album.clone()).or_default().push((i, id)); } set(&|p| p.done += 1); done[i] = true; continue; }
                        None => { no(i, &f, &e, &mut done, &mut refused, &mut outcome); continue; }
                    },
                }
                let now = commonty_app_device::device::now() as i64;
                let big = f.found.size >= BIG;
                // its bytes, or for a large one only their hash
                let bytes = if big || f.found.hash.is_some() { None } else { Some(whole(&f.found, &parts)) };
                let known = match (&bytes, f.found.hash) {
                    (Some(Err(e)), _) => Err(e.clone()),
                    (Some(Ok(b)), _) => Ok(Some(*blake3::hash(b).as_bytes())),
                    (None, Some(h)) => Ok(Some(h)),
                    (None, None) if f.found.once => export::hash(&f.found, &parts).map(Some),
                    (None, None) => Ok(None),
                };
                let hash = match known { Ok(h) => h, Err(e) => { no(i, &f, &e, &mut done, &mut refused, &mut outcome); continue; } };
                list[i].found.hash = hash;
                let there = match hash.filter(|_| f.found.once) {
                    Some(h) => match sizes.holding(self, f.found.size, &h) { Ok(x) => x, Err(_) => { boxes_away = true; continue; } },
                    None => self.already_in(&f),
                };
                let fp_key = p.read().fp_key();
                // the id it has, or will have; one that does not read comes in alone, and so does this
                let id_in = |o: &Option<Box<Found>>| -> Result<Option<[u8; 32]>, String> {
                    let Some(o) = o else { return Ok(None) };
                    let Ok(h) = o.hash.map_or_else(|| export::hash(o, &parts), Ok) else { return Ok(None) };
                    Ok(Some(sizes.holding(self, o.size, &h)?.unwrap_or_else(|| id_of(&fp_key, &h))))
                };
                let (Ok(still), Ok(original)) = (id_in(&f.found.still), id_in(&f.found.original)) else { boxes_away = true; continue };
                let links: Links = (still.map(|of| With { of, part: As::Motion }), original);
                if let Some(id) = there {
                    if f.found.once { match self.bring_known(&f.found, &id, links, &mut hid) {
                        Ok(Known::Shown) => outcome.locked_shown += usize::from(!is_part(&id)),
                        Ok(Known::Hid | Known::Same) => {}
                        Err(e) => { eprintln!("photos: {e}"); boxes_away = true; continue; }
                    } }
                    if !is_part(&id) { for album in &f.found.albums { albums.entry(album.clone()).or_default().push((i, id)); outcome.albums.insert(album.clone()); } }
                    outcome.already += 1;
                    set(&|p| p.done += 1);
                    done[i] = true;
                    continue;
                }
                let id = hash.filter(|_| f.found.once).map(|h| id_of(&fp_key, &h));
                if big {
                    let up = f.upload(Vec::new(), id, links, now);
                    batch.push((i, match &f.found.inside {
                        Some(at) => { let (parts, at) = (parts.clone(), at.clone()); Bring::Parts(Box::new(move || Ok(Box::new(parts.open(&at)?))), up) }
                        None => Bring::Big(Picked::at(f.found.path.clone()), up),
                    }));
                    held = BIG;
                    continue;
                }
                let bytes = bytes.unwrap_or_else(|| whole(&f.found, &parts).and_then(|b| {
                    if hash.is_some_and(|h| h != *blake3::hash(&b).as_bytes()) { return Err("changed since the import began; import it again".into()); }
                    Ok(b)
                }));
                match bytes {
                    Ok(b) => { held += b.len() as u64; batch.push((i, Bring::Whole(f.upload(b, id, links, now)))); }
                    Err(e) => no(i, &f, &e, &mut done, &mut refused, &mut outcome),
                }
            }
            crate::photos_after::after(self, crate::photos_after::Now::Hidden, &hid);
            if !batch.is_empty() {
                let (which, files): (Vec<usize>, Vec<Bring>) = batch.into_iter().unzip();
                let before = self.refused_for_room();
                match self.photos_bring(files) {
                    Ok((added, boxes)) => {
                        boxes_away |= boxes;
                        for (i, (a, hash, no_room)) in which.into_iter().zip(added) {
                            let f = list[i].clone();
                            match a {
                                Added::Entry { id, .. } => {
                                    sizes.add(f.found.size, id);
                                    if !is_part(&id) { for album in &f.found.albums { albums.entry(album.clone()).or_default().push((i, id)); outcome.albums.insert(album.clone()); } }
                                    done[i] = true;
                                    outcome.came += 1;
                                    set(&|p| p.done += 1);
                                }
                                // the boxes did not take it, or this device had no
                                // room: it waits, its hash kept
                                Added::Failed(_) if boxes || no_room => { list[i].found.hash = hash; full |= no_room; }
                                Added::Failed(e) => no(i, &f, &e, &mut done, &mut refused, &mut outcome),
                            }
                        }
                    }
                    // no room: these wait with the rest, said once below
                    Err(_) if self.refused_for_room() != before => full = true,
                    // locked between: after the unlock
                    Err(_) if self.photos_unlocked().is_err() => return,
                    Err(e) => for i in which { let f = list[i].clone(); no(i, &f, &e, &mut done, &mut refused, &mut outcome); },
                }
            }
            if full { set(&|p| p.failed.push("This device's disk is full: the import goes on once there is room.".into())); }
            if boxes_away || full { break; }
            if written.elapsed() > PENDING_EVERY.max(cost * 20) {
                let t = std::time::Instant::now();
                // an album that failed is tried again at the end, and said then
                self.join_albums(&mut albums);
                self.pending_write(&left(&list, &done, &albums));
                keep(&list, &done, &refused, &albums, &mut marks, &outcome);
                (written, cost) = (std::time::Instant::now(), t.elapsed());
            }
        }
        set(&|p| p.stage = "Albums".into());
        for e in self.join_albums(&mut albums) { set(&|p| p.failed.push(e.clone())); }
        // what came in leaves the list; what is left waits
        let rest = left(&list, &done, &albums);
        if stopped { outcome.left = done.iter().filter(|d| !**d).count(); }
        keep(&list, &done, &refused, &albums, &mut marks, &outcome);
        let list = if stopped { Vec::new() } else { rest };
        self.pending_write(&list);
        let waiting = list.len();
        let gone: Vec<String> = names(&away.into_iter().collect::<Vec<_>>());
        set(&|p| {
            p.running = false;
            p.waiting = waiting;
            p.stage = if stopped { "Stopped".into() } else if waiting == 0 { "Done".into() } else if boxes_away { "Waiting for your boxes".into() }
                else if let Some(part) = gone.first() { format!("Waiting for {part}: it is not where it was") } else { "Not finished".into() };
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
        let (p, f) = (crate::photos::library_of(self).ok()?, &f.found);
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
                let did = crate::photos_many::each(self, &p, crate::photos_many::What::Restore, &[id], commonty_app_device::device::now() as i64);
                if let Some(e) = did.error { eprintln!("photos: an imported photo is not out of Trash: {e}"); continue; }
            }
            return Some(id);
        }
        None
    }
}

// the parts of an import nobody else calls
trait Steps {
    fn read_export(&self, picked: &[PathBuf], choose: Choose, again: bool) -> Result<Vec<Found>, String>;
    fn outcome_begun(&self, o: Outcome, again: bool) -> Result<(), String>;
    fn outcome(&self) -> Option<Outcome>;
    fn outcome_keep(&self, o: &Outcome, done: &HashSet<[u8; 16]>);
    fn bring_known(&self, f: &Found, id: &[u8; 32], links: Links, hid: &mut Vec<[u8; 32]>) -> Result<Known, String>;
}

impl Steps for Device {
    fn read_export(&self, picked: &[PathBuf], choose: Choose, again: bool) -> Result<Vec<Found>, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let begun = s.memory(|i: &mut Import| {
            if i.progress.running { return false; }
            (i.stop, i.progress) = (false, Progress { running: true, stage: "Reading files".into(), ..Progress::default() });
            true
        });
        if begun != Some(true) { return Err("an import is already running".into()); }
        let told = |n: usize| {
            if n % 50 != 0 { return true; }
            s.now() && s.memory(|i: &mut Import| { i.progress.done = n; !i.stop }) == Some(true)
        };
        let read = export::read(picked, choose, &Parts::default(), &commonty_app_device::second::minutes_from_utc, &told);
        s.memory(|i: &mut Import| i.progress.running = false);
        let export::Export { mut found, report } = read.map_err(|e| if e == "stopped" { "it was stopped".into() } else { e })?;
        let p = crate::photos::library_of(self)?;
        let (mut was, read_first) = (self.outcome().filter(|_| again).unwrap_or_default(), found.len());
        if again {
            let done = done_marks(p.read().local(DONE)?);
            found.retain(|f| !done.contains(&mark(f)));
            // those in by then, and not looked at again
            let in_by_then = read_first - found.len();
            was.came = was.came.min(in_by_then);
            was.already = in_by_then - was.came;
        }
        self.outcome_begun(Outcome { picked: picked.to_vec(), trash: choose.trash, partner: choose.partner, came: was.came, already: was.already, albums: was.albums, failed: report.failed.clone(), report, left: 0, locked_shown: was.locked_shown }, again)?;
        Ok(found)
    }

    fn outcome_begun(&self, o: Outcome, again: bool) -> Result<(), String> {
        let (p, s) = (crate::photos::library_of(self)?, self.this_sitting().ok_or("locked")?);
        if !again { p.read().put_local(DONE, &[])?; }
        p.read().put_local(OUTCOME, &serde_json::to_vec(&o).map_err(|e| e.to_string())?)?;
        s.memory(|i: &mut Import| i.outcome = Some(o));
        Ok(())
    }

    fn outcome(&self) -> Option<Outcome> {
        let s = self.this_sitting()?;
        if let Some(Some(o)) = s.memory(|i: &mut Import| i.outcome.clone()) { return Some(o); }
        let kept = crate::photos::library_of(self).ok()?.read().local(OUTCOME).ok()??;
        let o: Outcome = serde_json::from_slice(&kept).ok()?;
        s.memory(|i: &mut Import| i.outcome = Some(o.clone()));
        Some(o)
    }

    fn outcome_keep(&self, o: &Outcome, done: &HashSet<[u8; 16]>) {
        let Ok(p) = crate::photos::library_of(self) else { return };
        let all = done.iter().flatten().copied().collect::<Vec<u8>>();
        // not kept, a second try looks at more than it must
        let kept = serde_json::to_vec(o).map_err(|e| e.to_string()).and_then(|x| p.read().put_local(OUTCOME, &x)).and_then(|()| p.read().put_local(DONE, &all));
        if let Err(e) = kept { eprintln!("photos: what came of the import was not kept: {e}"); }
        if let Some(s) = self.this_sitting() { s.memory(|i: &mut Import| i.outcome = Some(o.clone())); }
    }

    // What an import says of a photo that is here already, where nothing was
    // said yet: of one from elsewhere, or one whose details had not come. What
    // the person changed since stays. One in Trash comes out of it: they
    // want the photo they import. One that Google had locked is hidden, before
    // anything else, if this export brought it in and nobody has changed it
    fn bring_known(&self, f: &Found, id: &[u8; 32], (with, copy_of): Links, hid: &mut Vec<[u8; 32]>) -> Result<Known, String> {
        let p = crate::photos::library_of(self)?;
        let (b, now) = (crate::photos::Store(self), commonty_app_device::device::now() as i64);
        let Some(mut was) = p.read().library().get(id).cloned() else { return Ok(Known::Same) };
        let mut known = Known::Same;
        if f.hidden && !was.hidden {
            let facts = was.facts();
            let ours = facts.import.as_ref().is_some_and(|i| if i.export.is_empty() || f.export.is_empty() { facts.bare } else { i.export == f.export });
            // as the person has it, in Trash too
            if !(ours && was.untouched()) { return Ok(Known::Shown); }
            let mut lib = p.write();
            let parts = lib.library().parts(id);
            // told of together by who calls this, also where the rest fails
            for i in parts.iter().chain([id]) { lib.change_own(&b, i, now, |l| l.hide(i, true))?; hid.push(*i); }
            drop(lib);
            known = Known::Hid;
            was = p.read().library().get(id).cloned().ok_or("no such photo")?;
        }
        if was.trashed.is_some() && !f.trashed { if let Some(e) = crate::photos_many::each(self, &p, crate::photos_many::What::Restore, &[*id], now).error { return Err(e); } }
        let mut facts = was.facts();
        // its picture or its original was in a part that had not come
        let linked = Facts { with: facts.with.or(with.filter(|_| was.may_move() && was.untouched())), copy_of: facts.copy_of.or(copy_of.filter(|of| of != id && (facts.import.is_none() || was.untouched()))), ..facts.clone() };
        if linked != facts {
            p.write().change_own(&b, id, now, |l| l.set_facts(id, &linked))?;
            was = p.read().library().get(id).cloned().ok_or("no such photo")?;
            facts = was.facts();
        }
        if f.bare || !(facts.bare || was.from.as_deref() != Some(f.from.as_str())) { return Ok(known); }
        let mut next = was.clone();
        next.trashed = None;
        if facts.bare { if let Some(t) = f.taken { next.taken = t; next.offset_minutes = f.offset.unwrap_or(next.offset_minutes); } }
        next.caption = next.caption.or_else(|| f.caption.clone());
        next.place = next.place.or_else(|| f.place.map(|(lat, lon)| commonty_photos_core::library::Place { lat, lon }));
        next.favourite |= f.favourite;
        let people = if facts.people.is_empty() { f.people.clone() } else { facts.people.clone() };
        next.set_facts(&Facts { people, bare: false, archived: facts.archived || f.archived, ..facts });
        if next == (commonty_photos_core::library::Item { trashed: None, ..was }) { return Ok(known); }
        p.write().change_own(&b, id, now, |l| l.set_details(id, &next))?;
        Ok(known)
    }
}

fn done_marks(kept: Option<Vec<u8>>) -> HashSet<[u8; 16]> { kept.unwrap_or_default().as_chunks::<16>().0.iter().copied().collect() }

fn whole(f: &Found, parts: &Parts) -> Result<Vec<u8>, String> {
    match &f.inside { Some(i) => parts.whole(i), None => std::fs::read(&f.path) }.map_err(|e| e.to_string())
}

// the library's photos by size, so that looking for one's bytes among them
// does not go through them all
struct Sizes(HashMap<u64, Vec<[u8; 32]>>);

impl Sizes {
    fn of(p: &commonty_photos_store::Photos) -> Sizes {
        let mut all: HashMap<u64, Vec<[u8; 32]>> = HashMap::new();
        for i in p.library().items.values() { all.entry(i.bytes).or_default().push(i.id); }
        Sizes(all)
    }
    fn add(&mut self, size: u64, id: [u8; 32]) { self.0.entry(size).or_default().push(id); }
    /// The photo of these bytes, from wherever it came. An error is a photo
    /// of that size that cannot be looked at now: it may be the one.
    fn holding(&self, d: &Device, size: u64, hash: &[u8; 32]) -> Result<Option<[u8; 32]>, String> {
        let p = crate::photos::library_of(d)?;
        let id = id_of(&p.read().fp_key(), hash);
        if p.read().library().get(&id).is_some() { return Ok(Some(id)); }
        for like in self.0.get(&size).into_iter().flatten() {
            let Some(shown) = p.read().library().get(like).map(|i| i.id) else { continue };
            let lib = p.read();
            if lib.made_from(&crate::photos::Store(d), &shown, hash)? { return Ok(Some(shown)); }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_list_reads_as_it_was_written_or_not_at_all() {
        let f = Found { path: "/a/one.jpg".into(), name: "one.jpg".into(), hash: Some([7; 32]), ..Found::default() };
        let p = Pending { found: f, mtime: 5 };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!((v["name"].as_str(), v["hash"].as_str().map(str::len)), (Some("one.jpg"), Some(64)));
        assert_eq!(serde_json::from_value::<Pending>(v).unwrap(), p);
        assert!(serde_json::from_value::<Pending>(json!({ "file": { "name": "one.jpg" } })).is_err());
    }

    #[test]
    fn picked_paths_show_by_name_only() {
        assert_eq!(names(&[PathBuf::from("/home/someone/private/rescued-photos")]), vec!["rescued-photos".to_string()]);
    }
}
