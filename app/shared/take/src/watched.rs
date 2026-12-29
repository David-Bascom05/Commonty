//! Folders the person picked, looked through now and then for files not taken
//! yet. The app says which files it wants, takes each new one and keeps what
//! is known between two passes (`Watched`, sealed on the device: it names a
//! person's files). It goes one way: a file deleted from a folder changes
//! nothing in the app. A file is known by path, size, time and bytes, and one
//! still being written (changed in the last minute) waits.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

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

/// A file not taken yet
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// Seconds since 1970, 0 where the system does not say
    pub modified: i64,
    pub sha256: String,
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

    // the files wanted whose size or time is not one taken; none is read for
    // this: a folder of films is hundreds of gigabytes
    fn new_files(&self, now: i64, app: &dyn Take, closed: &mut Vec<String>) -> Vec<(PathBuf, u64, i64)> {
        let mut out = Vec::new();
        for folder in &self.folders {
            // an unplugged phone or camera: nothing to do there now
            let Ok(files) = files(folder, closed) else { continue };
            for path in files.into_iter().filter(|p| app.wants(p)) {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                if now.saturating_sub(modified) < SETTLED {
                    continue;
                }
                let before = self.sent.get(&path);
                if before.is_some_and(|b| (b.0, b.1) == (meta.len(), modified)) {
                    continue;
                }
                out.push((path, meta.len(), modified));
            }
        }
        out
    }

    /// Look through the folders at `now` and hand the app what is new
    pub fn pass(&mut self, now: i64, app: &dyn Take) {
        if self.folders.is_empty() {
            return;
        }
        let mut how = Progress { on: true, ..Progress::default() };
        app.progress(&how);
        let todo = self.new_files(now, app, &mut how.failed);
        how.total = todo.len();
        app.progress(&how);
        let mut taken = 0;
        for (path, size, modified) in todo {
            if !app.going() {
                break;
            }
            let read = sha256(&path).ok();
            // one touched with the same bytes is known anew, not taken again;
            // one that does not read now comes in a later pass
            let same = read.as_ref().is_some_and(|sha256| self.sent.get(&path).is_some_and(|b| b.2 == *sha256));
            let Some(sha256) = read.filter(|_| !same) else {
                if let (true, Some(b)) = (same, self.sent.get_mut(&path)) {
                    (b.0, b.1) = (size, modified);
                }
                how.total -= 1;
                app.progress(&how);
                continue;
            };
            let known = (size, modified, sha256.clone());
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match app.take(New { path: path.clone(), name, size, modified, sha256 }) {
                Ok(()) => {
                    self.sent.insert(path, known);
                    taken += 1;
                    if taken % KEEP_EVERY == 0 {
                        app.keep(self);
                    }
                }
                Err(e) => how.failed.push(e),
            }
            how.done += 1;
            app.progress(&how);
        }
        (self.last, self.last_sent) = (now, taken);
        app.keep(self);
        how.on = false;
        app.progress(&how);
    }
}

// every file under a folder, in a steady order, hidden ones left out and links
// not followed; an error when the folder itself does not read. One in it that
// does not is said in `closed`, and the rest are found all the same
fn files(folder: &Path, closed: &mut Vec<String>) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(p) = todo.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.is_file() {
            out.push(p);
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        let inside = match std::fs::read_dir(&p) {
            Err(e) if p == folder => return Err(e),
            Err(e) => {
                closed.push(format!("{}: {e}", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
                continue;
            }
            Ok(inside) => inside,
        };
        for e in inside {
            let p = e?.path();
            if !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')) {
                todo.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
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
            if n.name == self.refuses { return Err(format!("{}: no", n.name)); }
            self.left.set(self.left.get() - 1);
            self.took.borrow_mut().push(n.name);
            Ok(())
        }
        fn keep(&self, w: &Watched) { self.kept.borrow_mut().push(w.clone()); }
        fn progress(&self, p: &Progress) { self.said.borrow_mut().push(p.clone()); }
    }
    fn now() -> i64 { std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64 }
    fn took(w: &mut Watched, at: i64) -> Vec<String> {
        let app = songs();
        w.pass(at, &app);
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
        w.pass(now() + 100, &app);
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
    fn a_folder_added_or_removed_during_a_pass_stays_so() {
        let (a, b, c) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for d in [&a, &b, &c] { std::fs::write(d.path().join("1.flac"), "x").unwrap(); }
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

    #[cfg(unix)]
    #[test]
    fn a_folder_in_it_that_does_not_open_is_said_and_the_rest_come() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let closed = tmp.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        std::fs::write(tmp.path().join("a.flac"), "one").unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o0)).unwrap();
        let open_all_the_same = std::fs::read_dir(&closed).is_ok(); // root
        let (app, mut w) = (songs(), Watched::default());
        w.add(vec![tmp.path().to_path_buf()]);
        w.pass(i64::MAX, &app);
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(app.took.borrow().len(), 1);
        assert_eq!(app.said.borrow().last().unwrap().failed.iter().any(|f| f.starts_with("closed: ")), !open_all_the_same);
    }

    // the first file is in before the second is read: with films, reading all
    // of a folder first takes hours
    #[test]
    fn a_file_is_read_only_when_its_turn_comes() {
        let tmp = tempfile::tempdir().unwrap();
        for (name, what) in [("a.flac", "one"), ("b.flac", "two")] { std::fs::write(tmp.path().join(name), what).unwrap(); }
        struct First<'a>(&'a Path, RefCell<Vec<(String, String)>>);
        impl Take for First<'_> {
            fn wants(&self, _: &Path) -> bool { true }
            fn going(&self) -> bool { true }
            fn take(&self, n: New) -> Result<(), String> {
                if n.name == "a.flac" { std::fs::write(self.0.join("b.flac"), "two, whole now").unwrap(); }
                self.1.borrow_mut().push((n.name, n.sha256));
                Ok(())
            }
            fn keep(&self, _: &Watched) {}
            fn progress(&self, _: &Progress) {}
        }
        let app = First(tmp.path(), RefCell::default());
        let mut w = Watched::default();
        w.add(vec![tmp.path().to_path_buf()]);
        w.pass(i64::MAX, &app);
        let took = app.1.into_inner();
        assert_eq!(took.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["a.flac", "b.flac"]);
        assert_eq!(took[1].1, hex::encode(Sha256::digest("two, whole now")));
    }
}
