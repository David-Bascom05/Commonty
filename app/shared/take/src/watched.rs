//! Folders the person picked, looked through now and then for files not taken
//! yet. The app says which files it wants, takes each new one and keeps what
//! is known between two passes (`Watched`, sealed on the device: it names a
//! person's files). It goes one way: a file deleted from a folder changes
//! nothing in the app. Where the files are is the app's to say (`From`): this
//! computer's disk, or what a phone lists. A file is known by path, size and
//! time, and by its bytes wherever it is moved to; one still being written
//! (changed in the last minute) waits.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use crate::picked::Picked;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often an app looks through its folders while it is unlocked
pub const EVERY: Duration = Duration::from_secs(300);
/// A file changed this recently, in seconds, may still be being written
pub const SETTLED: i64 = 60;
// what is known is kept after each so many files taken
const KEEP_EVERY: usize = 20;

/// The folders, and what was taken from them. Its stored form is
/// the one Photos' backup had before this was shared: a field is only ever
/// added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Watched {
    folders: Vec<PathBuf>,
    // path -> (size, modified, sha256) of each file taken
    sent: BTreeMap<PathBuf, (u64, i64, String)>,
    last: i64,
    last_sent: usize,
}

/// A file a source has: where, and the file itself. One whose size it does not
/// know is not whole yet
pub struct New {
    pub path: PathBuf,
    pub file: Picked,
}

/// Where the files of a watched folder are listed
pub trait From {
    /// In the order they are taken in; none when the folder is not there now
    fn files(&self, folder: &Path) -> Option<Vec<New>>;
    /// How long, in seconds, a file must have stayed as it is: none where the
    /// source lists no file before it is whole
    fn settled(&self) -> i64 {
        SETTLED
    }
}

/// This computer's own folders
pub struct Disk;
impl From for Disk {
    fn files(&self, folder: &Path) -> Option<Vec<New>> {
        Some(files(folder).ok()?.into_iter().map(|path| New { file: Picked::at(path.clone()), path }).collect())
    }
}

/// How the pass under way is going, or how the last one went
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub on: bool,
    pub done: usize,
    pub total: usize,
    pub failed: Vec<String>,
}

/// What an app does in a pass
pub trait Take {
    /// Whether it is a kind of file the app wants; it is not opened for this
    fn wants(&self, path: &Path) -> bool;
    /// Asked before each file: false ends the pass (the device locked)
    fn going(&self) -> bool;
    /// One new file into the app. An error is said in the progress, and the
    /// file comes again in the next pass
    fn take(&self, new: New) -> Result<(), String>;
    /// Keep this on the device (`Watched::learn`): a pass cut short goes on
    /// from it
    fn keep(&self, known: &Watched);
    fn progress(&self, now: &Progress);
}

impl Watched {
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn add(&mut self, folders: Vec<PathBuf>) {
        for f in folders {
            if !self.folders.contains(&f) {
                self.folders.push(f);
            }
        }
    }

    /// No longer watched, and what was taken from it no longer known
    pub fn remove(&mut self, at: usize) {
        if at < self.folders.len() {
            let gone = self.folders.remove(at);
            self.sent.retain(|p, _| !p.starts_with(&gone));
        }
    }

    /// What a pass that began earlier got to know, into these folders as they
    /// are now: one added or removed while it went stays so
    pub fn learn(&mut self, pass: &Watched) {
        self.sent = pass.sent.iter().filter(|(p, _)| self.folders.iter().any(|f| p.starts_with(f))).map(|(p, k)| (p.clone(), k.clone())).collect();
        (self.last, self.last_sent) = (pass.last, pass.last_sent);
    }

    /// For the window (app/web/shared/take/watched.js): the folders by name,
    /// never by path, and how it is going
    pub fn view(&self, now: &Progress) -> Value {
        let name = |f: &PathBuf| f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned());
        json!({
            "folders": self.folders.iter().enumerate().map(|(i, f)| json!({ "at": i, "name": name(f) })).collect::<Vec<_>>(),
            "last": self.last, "lastSent": self.last_sent,
            "running": now.on, "done": now.done, "total": now.total, "failed": now.failed.iter().take(20).collect::<Vec<_>>(),
        })
    }

    // the bytes of every file taken so far
    fn taken(&self) -> HashSet<String> { self.sent.values().map(|k| k.2.clone()).collect() }

    /// Whether the file at this place was taken as it is now
    pub fn has(&self, path: &Path, size: u64, modified: i64) -> bool {
        self.sent.get(path).is_some_and(|b| (b.0, b.1) == (size, modified))
    }

    /// Every file taken: where it was, its size and its time
    pub fn files(&self) -> impl Iterator<Item = (&Path, u64, i64)> {
        self.sent.iter().map(|(p, f)| (p.as_path(), f.0, f.1))
    }

    /// The file at this place was taken in another way, as it is now
    pub fn note(&mut self, path: PathBuf, size: u64, modified: i64, sha256: String) {
        self.sent.insert(path, (size, modified, sha256));
    }

    // the files wanted that are not known as they are now, by size and time
    fn new_files(&self, now: i64, from: &dyn From, app: &dyn Take) -> Vec<(New, u64)> {
        let mut out = Vec::new();
        for folder in &self.folders {
            // an unplugged phone or camera: nothing to do there now
            let Some(files) = from.files(folder) else { continue };
            for new in files {
                let (Some(size), modified) = (new.file.size, new.file.modified) else { continue };
                if app.wants(&new.path) && now.saturating_sub(modified) >= from.settled() && !self.has(&new.path, size, modified) {
                    out.push((new, size));
                }
            }
        }
        out
    }

    /// Look through the folders at `now` and hand the app what is new
    pub fn pass(&mut self, now: i64, from: &dyn From, app: &dyn Take) {
        if self.folders.is_empty() {
            return;
        }
        let mut how = Progress { on: true, ..Progress::default() };
        app.progress(&how);
        let todo = self.new_files(now, from, app);
        how.total = todo.len();
        app.progress(&how);
        let mut taken = 0;
        let mut have = self.taken();
        for (new, size) in todo {
            if !app.going() {
                break;
            }
            how.done += 1;
            // one that does not read now comes again in the next pass
            if let Ok(sha) = sha256(&new.file) {
                let (path, known) = (new.path.clone(), (size, new.file.modified, sha));
                // touched, renamed, moved or a copy, with bytes taken already:
                // known anew, not taken again
                let same = have.contains(&known.2);
                match if same { Ok(()) } else { app.take(new) } {
                    Ok(()) => {
                        have.insert(known.2.clone());
                        self.sent.insert(path, known);
                        taken += usize::from(!same);
                        if !same && taken % KEEP_EVERY == 0 {
                            app.keep(self);
                        }
                    }
                    Err(e) => how.failed.push(e),
                }
            }
            app.progress(&how);
        }
        (self.last, self.last_sent) = (now, taken);
        app.keep(self);
        how.on = false;
        app.progress(&how);
    }
}

// every file under a folder, in a steady order, hidden ones left out and links
// not followed; an error when a part of it does not read
fn files(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(p) = todo.pop() {
        let meta = std::fs::symlink_metadata(&p)?;
        if meta.is_file() {
            out.push(p);
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        for e in std::fs::read_dir(&p)? {
            let p = e?.path();
            if !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')) {
                todo.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}

fn sha256(file: &Picked) -> std::io::Result<String> {
    let mut f = file.open()?;
    let mut h = Sha256::new();
    let mut part = vec![0; 1 << 20];
    loop {
        match f.read(&mut part)? {
            0 => return Ok(hex::encode(h.finalize())),
            n => h.update(&part[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::time::UNIX_EPOCH;

    // an app that wants songs; `left` files are taken before the device locks
    struct Songs {
        left: Cell<usize>,
        refuses: &'static str,
        took: RefCell<Vec<String>>,
        kept: RefCell<Vec<Watched>>,
        said: RefCell<Vec<Progress>>,
    }
    fn songs() -> Songs {
        Songs { left: Cell::new(usize::MAX), refuses: "", took: RefCell::default(), kept: RefCell::default(), said: RefCell::default() }
    }
    impl Take for Songs {
        fn wants(&self, p: &Path) -> bool { p.extension().is_some_and(|e| e == "flac") }
        fn going(&self) -> bool { self.left.get() > 0 }
        fn take(&self, n: New) -> Result<(), String> {
            if n.file.name == self.refuses { return Err(format!("{}: no", n.file.name)); }
            self.left.set(self.left.get() - 1);
            self.took.borrow_mut().push(n.file.name);
            Ok(())
        }
        fn keep(&self, w: &Watched) { self.kept.borrow_mut().push(w.clone()); }
        fn progress(&self, p: &Progress) { self.said.borrow_mut().push(p.clone()); }
    }
    fn now() -> i64 { std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64 }
    fn took(w: &mut Watched, at: i64) -> Vec<String> {
        let app = songs();
        w.pass(at, &Disk, &app);
        app.took.into_inner()
    }

    #[test]
    fn each_new_file_of_its_kinds_is_taken_once_when_it_is_whole() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("live/.trash")).unwrap();
        for f in ["b.flac", "live/a.flac", "cover.jpg", ".half.flac", "live/.trash/old.flac"] { std::fs::write(d.path().join(f), f).unwrap(); }
        let mut w = Watched::default();
        assert!(took(&mut w, now() + 100).is_empty(), "no folder is watched");
        w.add(vec![d.path().to_path_buf(), d.path().to_path_buf()]);
        assert_eq!(w.folders().len(), 1);
        // written this minute: it may not be whole
        assert!(took(&mut w, now() + 10).is_empty());
        assert_eq!(took(&mut w, now() + 100), ["b.flac", "a.flac"]);
        assert!(took(&mut w, now() + 200).is_empty());
        // touched, the same bytes: not again; other bytes: again
        let f = std::fs::File::options().write(true).open(d.path().join("b.flac")).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
        assert!(took(&mut w, now() + 200).is_empty());
        std::fs::write(d.path().join("b.flac"), "another take").unwrap();
        assert_eq!(took(&mut w, now() + 200), ["b.flac"]);
        // gone from the folder, and the folder itself: nothing is said of it
        std::fs::remove_dir_all(d.path().join("live")).unwrap();
        assert!(took(&mut w, now() + 200).is_empty());
        let before = w.clone();
        drop(d);
        assert!(took(&mut w, now() + 200).is_empty());
        assert_eq!(w.sent, before.sent);
        w.remove(3);
        w.remove(0);
        assert!(w.folders().is_empty() && w.sent.is_empty());
    }

    #[test]
    fn a_pass_cut_short_goes_on_where_it_was_and_a_refused_file_comes_again() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..45 { std::fs::write(d.path().join(format!("{i:02}.flac")), [i]).unwrap(); }
        let mut w = Watched::default();
        w.add(vec![d.path().to_path_buf()]);
        let app = Songs { left: Cell::new(30), refuses: "03.flac", ..songs() };
        w.pass(now() + 100, &Disk, &app);
        assert_eq!(app.took.borrow().len(), 30);
        assert_eq!(app.kept.borrow().iter().map(|w| w.sent.len()).collect::<Vec<_>>(), [20, 30], "kept as it goes");
        let said = app.said.borrow();
        assert_eq!((said[0].on, said[0].total, said[1].total), (true, 0, 45));
        assert_eq!(said.last(), Some(&Progress { on: false, done: 31, total: 45, failed: vec!["03.flac: no".into()] }));
        // the app stopped after its first 20: from what was kept then
        let mut again = app.kept.borrow()[0].clone();
        let rest = took(&mut again, now() + 100);
        assert_eq!((rest.len(), rest[0].as_str()), (25, "03.flac"));
    }

    #[test]
    fn a_file_or_folder_renamed_or_moved_is_not_taken_again() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("trip")).unwrap();
        for f in ["a.flac", "trip/b.flac", "trip/c.flac"] { std::fs::write(d.path().join(f), f).unwrap(); }
        let mut w = Watched::default();
        w.add(vec![d.path().into()]);
        assert_eq!(took(&mut w, now() + 100).len(), 3);
        std::fs::rename(d.path().join("a.flac"), d.path().join("song.flac")).unwrap();
        std::fs::rename(d.path().join("trip"), d.path().join("Norway")).unwrap();
        assert!(took(&mut w, now() + 200).is_empty(), "the same songs under other names");
        // another song under a name there was
        std::fs::write(d.path().join("a.flac"), "another").unwrap();
        std::fs::write(d.path().join("copy.flac"), "another").unwrap();
        assert_eq!(took(&mut w, now() + 300), ["a.flac"], "two of the same bytes are one song");
        assert!(took(&mut w, now() + 400).is_empty());
    }

    #[test]
    fn a_folder_added_or_removed_during_a_pass_stays_so() {
        let (a, b, c) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (d, song) in [(&a, "a"), (&b, "b"), (&c, "c")] { std::fs::write(d.path().join("1.flac"), song).unwrap(); }
        let mut pass = Watched::default();
        pass.add(vec![a.path().into(), b.path().into()]);
        let mut now_kept = pass.clone();
        assert_eq!(took(&mut pass, now() + 100).len(), 2);
        now_kept.remove(0);
        now_kept.add(vec![c.path().into()]);
        now_kept.learn(&pass);
        assert_eq!(now_kept.folders(), [b.path(), c.path()]);
        assert_eq!(now_kept.sent.keys().collect::<Vec<_>>(), [&b.path().join("1.flac")]);
        assert_eq!(took(&mut now_kept, now() + 100), ["1.flac"], "the added folder's, not looked through yet");
    }

    // a phone's files are known by where they are, not by what its list calls
    // them; one with no size yet is still being written
    #[test]
    fn a_source_that_is_no_disk_is_taken_from_in_its_order() {
        let d = tempfile::tempdir().unwrap();
        for f in ["old", "new", "coming"] { std::fs::write(d.path().join(f), f).unwrap(); }
        struct Phone(PathBuf);
        impl From for Phone {
            fn files(&self, folder: &Path) -> Option<Vec<New>> {
                (folder == Path::new("Music/Mine")).then(|| ["new", "coming", "old"].map(|f| {
                    let mut file = Picked::at(self.0.join(f));
                    if f == "coming" { file.size = None; }
                    New { path: folder.join(f).with_extension("flac"), file }
                }).into())
            }
        }
        let mut w = Watched::default();
        w.add(vec!["Music/Mine".into(), "Music/Away".into()]);
        let app = songs();
        w.pass(now() + 100, &Phone(d.path().into()), &app);
        assert_eq!(*app.took.borrow(), ["new", "old"]);
        assert!(w.has(Path::new("Music/Mine/new.flac"), 3, Picked::at(d.path().join("new")).modified));
        assert_eq!(w.sent.len(), 2);
    }

    // what Photos' backup kept on devices before this was shared
    #[test]
    fn what_an_earlier_version_kept_reads_and_is_written_the_same() {
        let kept = r#"{"folders":["/home/a/DCIM"],"sent":{"/home/a/DCIM/1.jpg":[3,1700000000,"ab"]},"last":1700000100,"last_sent":1}"#;
        let w: Watched = serde_json::from_str(kept).unwrap();
        assert_eq!(serde_json::to_string(&w).unwrap(), kept);
        let v = w.view(&Progress::default());
        assert_eq!((&v["folders"], &v["last"], &v["lastSent"]), (&json!([{ "at": 0, "name": "DCIM" }]), &json!(1_700_000_100), &json!(1)));
        assert!(!v.to_string().contains("/home/a"), "a path goes to the page");
    }
}
