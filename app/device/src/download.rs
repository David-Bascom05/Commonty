//! "Download everything" (docs/design/accounts.md, Closing an account): the
//! account's files written into a folder the person picks, each as it was
//! put in. A service whose stored files are not what the person gave it
//! writes those itself (`Service::download`: Photos' and Movies'
//! originals, under their own names); every other file is written as it is
//! stored. A file that cannot be read or written stops none of the others:
//! what is missing is listed, on the screen and in the folder, and only a
//! download with nothing missing says it is everything.
use crate::device::{now, Device};
use commonty_app_core::commands::Step;
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// Lies in the folder until the download ends
pub const NOT_FINISHED: &str = "This download did not finish.txt";
/// What is missing, one a line
pub const MISSING: &str = "What is missing.txt";

// read from storage at a time
const PART: u64 = 4 << 20;
// how long a sync under way is waited for before the newest list is asked
#[cfg(not(test))]
const SYNC_WAIT: Duration = Duration::from_secs(120);
#[cfg(test)]
const SYNC_WAIT: Duration = Duration::from_secs(10);

/// What a download came to. `missing` empty: it is everything
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub folder: PathBuf,
    pub files: usize,
    /// what is not in the folder, and why
    pub missing: Vec<String>,
}

// the most the window is told: all of it is in the folder
const MOST_SHOWN: usize = 200;

impl Downloaded {
    /// What the window says: done, or what is missing and never done
    pub fn said(self) -> Step {
        let saved = format!("{} file{} saved in {}", self.files, if self.files == 1 { "" } else { "s" }, self.folder.display());
        let (n, mut missing) = (self.missing.len(), self.missing);
        if n > MOST_SHOWN {
            missing.truncate(MOST_SHOWN);
            missing.push(format!("and {} more, in \u{201c}{MISSING}\u{201d}", n - MOST_SHOWN));
        }
        let pending = match n {
            0 => saved,
            n => format!("Not everything was saved: {n} missing. {saved}"),
        };
        Step { done: missing.is_empty(), pending: Some(pending), missing, ..Step::default() }
    }
}

/// The folder being written, as the services write into it
pub struct Out<'a> {
    device: &'a Device,
    folder: PathBuf,
    // the sitting it began in: a lock ends it
    sitting: Option<u64>,
    // stored files a service has seen to, by name and by what they begin with
    done: HashSet<String>,
    left: Vec<String>,
    files: usize,
    missing: Vec<String>,
    // why nothing more can be written
    stop: Option<String>,
}

impl<'a> Out<'a> {
    fn new(device: &'a Device, folder: PathBuf) -> Out<'a> {
        Out { sitting: device.session(), device, folder, done: HashSet::new(), left: vec![], files: 0, missing: vec![], stop: None }
    }

    /// This stored file is seen to: written, or said to be missing
    pub fn done(&mut self, stored: &str) {
        self.done.insert(stored.to_string());
    }

    /// Stored files that begin so are made from others, which are written
    pub fn made(&mut self, prefix: &str) {
        self.left.push(prefix.to_string());
    }

    pub fn missing(&mut self, what: &str, why: &str) {
        // one line each, whatever a name holds
        let line: String = format!("{what}: {why}").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        self.missing.push(line);
    }

    /// One file written by `write` into `folders` under `name`, dated `at`
    /// (seconds; None: now): where it is, or None and it is listed as
    /// missing. Never over another file, and never there in part
    pub fn file(&mut self, folders: &[&str], name: &str, at: Option<i64>, write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>) -> Option<PathBuf> {
        match self.write(folders, name, at, write) {
            Ok(p) => {
                self.files += 1;
                Some(p)
            }
            Err(e) => {
                let what: Vec<&str> = folders.iter().copied().chain([name]).collect();
                self.missing(&what.join("/"), &e);
                None
            }
        }
    }

    /// A file already written, in another folder too (the same bytes on the
    /// disk where it can hold them once)
    pub fn also(&mut self, written: &Path, folders: &[&str], name: &str, at: Option<i64>) {
        let linked = self.going().and_then(|_| self.place(folders)).is_ok_and(|dir| {
            names(&safe(name)).find_map(|n| match std::fs::hard_link(written, dir.join(n)) {
                Ok(()) => Some(true),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(_) => Some(false),
            }) == Some(true)
        });
        if linked {
            return;
        }
        let from = written.to_path_buf();
        let before = self.files;
        self.file(folders, name, at, &mut |w| {
            let mut r = std::fs::File::open(&from).map_err(|e| e.to_string())?;
            std::io::copy(&mut r, w).map(|_| ()).map_err(|e| e.to_string())
        });
        // counted once
        self.files = before;
    }

    // whether the download goes on: the person asked for it with the
    // device's own check, so it is no idle time, but a lock ends it
    fn going(&mut self) -> Result<(), String> {
        if self.stop.is_none() {
            self.device.activity();
            if self.sitting.is_none() || self.device.session() != self.sitting {
                self.stop = Some("the app was locked before it was saved".into());
            }
        }
        self.stop.clone().map_or(Ok(()), Err)
    }

    fn write(&mut self, folders: &[&str], name: &str, at: Option<i64>, write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>) -> Result<PathBuf, String> {
        self.going()?;
        let said = |e: std::io::Error| e.to_string();
        let dir = self.place(folders)?;
        let part = self.folder.join(".part");
        let mut full = false;
        let made = (|| {
            let mut w = Watched { file: std::fs::File::create(&part).map_err(said)?, full: false, device: self.device };
            let r = write(&mut w).and_then(|_| {
                if let Some(t) = at.and_then(|s| u64::try_from(s).ok()).and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s))) {
                    // a disk that keeps no such date still keeps the file
                    let _ = w.file.set_modified(t);
                }
                // a full or failing disk may say so only now
                w.file.sync_all().map_err(|e| w.noted(e).to_string())
            });
            full = w.full;
            r?;
            drop(w);
            for n in names(&safe(name)) {
                let to = dir.join(n);
                // held for this file, then taken: never over another
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
                    Ok(_) => return std::fs::rename(&part, &to).map(|_| to.clone()).map_err(|e| {
                        let _ = std::fs::remove_file(&to);
                        e.to_string()
                    }),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Err("too many files of that name".into())
        })();
        if made.is_err() {
            let _ = std::fs::remove_file(&part);
            if full {
                self.stop = Some("the disk is full".into());
            }
            // what a lock cut short is said as that
            self.going()?;
        }
        made
    }

    // the folder of these names, made
    fn place(&self, folders: &[&str]) -> Result<PathBuf, String> {
        let mut dir = self.folder.clone();
        for f in folders {
            dir = names(&safe(f))
                .map(|n| dir.join(n))
                // a file of that name: a folder beside it
                .find(|d| d.is_dir() || std::fs::create_dir(d).is_ok() || !d.exists())
                .ok_or("too many files of that name")?;
            if !dir.is_dir() {
                std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
            }
        }
        Ok(dir)
    }

    // every stored file no service has seen to, as it is stored
    fn rest(&mut self) {
        let device = self.device;
        let list = match device.with_client(|c| Ok((c.list(), c.on_their_way()))) {
            Ok((list, coming)) => {
                if coming > 0 {
                    self.missing(&format!("{coming} files saved on another device"), "they are not on the boxes yet; open Commonty on that device");
                }
                list
            }
            Err(e) => return self.missing("The rest of the files", &e),
        };
        for l in list {
            if self.done.contains(&l.name) || self.left.iter().any(|p| l.name.starts_with(p)) {
                continue;
            }
            let mut parts: Vec<&str> = l.name.split('/').collect();
            let name = parts.pop().unwrap_or_default();
            self.file(&parts, name, i64::try_from(l.time).ok(), &mut |w| {
                let mut at = 0;
                while at < l.size {
                    let b = crate::plans::read(device, &l.name, at, PART.min(l.size - at))?;
                    if b.is_empty() {
                        return Err("it is cut short".into());
                    }
                    at += b.len() as u64;
                    w.write_all(&b).map_err(|e| e.to_string())?;
                }
                Ok(())
            });
        }
    }

    // what was saved on this device and is not in storage yet
    fn waiting(&mut self) {
        let device = self.device;
        let dir = device.storage_dir();
        let ring = match device.read_copy() {
            Ok(c) => c,
            Err(e) => return self.missing("What waits on this device", &e),
        };
        match commonty_storage::inbox::items(&dir) {
            Ok(items) => {
                for item in items {
                    let at = commonty_storage::inbox::saved_at(&item);
                    match commonty_storage::inbox::read_item(&dir, &item, ring.ring()) {
                        Ok(Some((path, bytes))) => {
                            let mut parts: Vec<&str> = path.split('/').collect();
                            let name = parts.pop().unwrap_or_default();
                            self.file(&parts, name, i64::try_from(at).ok(), &mut |w| w.write_all(&bytes).map_err(|e| e.to_string()));
                        }
                        // taken into storage meanwhile
                        Ok(None) => {}
                        Err(e) => self.missing("A file saved on this device", &e.to_string()),
                    }
                }
            }
            Err(e) => self.missing("What waits on this device", &e.to_string()),
        }
        for w in device.saves_waiting() {
            let Some(name) = w.name else {
                self.missing("Something typed on this device", "it does not open");
                continue;
            };
            match crate::saves::folder(&dir).read(&ring, &w.app, &name) {
                Ok(Some(text)) => {
                    let mut parts: Vec<&str> = name.split('/').collect();
                    let last = parts.pop().unwrap_or_default();
                    self.file(&parts, last, i64::try_from(w.at).ok(), &mut |f| f.write_all(&text.bytes).map_err(|e| e.to_string()));
                }
                Ok(None) => {}
                Err(e) => self.missing(&name, &e),
            }
        }
    }
}

// a file being written: whether the disk filled up, and the person's
// download kept from being idle time
struct Watched<'a> {
    file: std::fs::File,
    full: bool,
    device: &'a Device,
}

impl Watched<'_> {
    fn noted(&mut self, e: std::io::Error) -> std::io::Error {
        self.full |= matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded);
        e
    }
}

impl Write for Watched<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.device.activity();
        self.file.write(b).map_err(|e| self.noted(e))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush().map_err(|e| self.noted(e))
    }
}

/// A name every disk takes: nothing in it is a path, none of what Windows
/// or a stick refuses, and no longer than a disk holds
pub fn safe(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_start().trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let (stem, ext) = split(clean);
    // room is left for a number
    let ext = cut(ext, 40);
    let stem = cut(stem, 200 - ext.len());
    let device = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |p: &str| device.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
    let kept = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    match format!("{}{stem}{ext}", if kept { "_" } else { "" }) {
        n if n.is_empty() => "_".into(),
        n => n,
    }
}

// a name's stem, and its ending with the dot
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

fn cut(s: &str, most: usize) -> &str {
    let mut n = most.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

// a name, then the same with a number, for one that is taken
fn names(name: &str) -> impl Iterator<Item = String> {
    let (stem, ext) = split(name);
    let (stem, ext) = (stem.to_string(), ext.to_string());
    (1..100_000u32).map(move |n| if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") })
}

impl Device {
    /// Every file of the account written into a new folder of `dir`, only
    /// while it is closed (require_closed): reading is all it does. An error
    /// only when nothing could be begun; else what is missing is in the answer
    pub fn download_everything(&self, dir: &Path) -> Result<Downloaded, String> {
        self.require_closed()?;
        self.download_to(dir)
    }

    /// The same of an account that is open, for the services' tests
    #[cfg(any(test, feature = "testing"))]
    pub fn test_download(&self, dir: &Path) -> Result<Downloaded, String> {
        self.download_to(dir)
    }

    fn download_to(&self, dir: &Path) -> Result<Downloaded, String> {
        let username = self.bound().map(|b| b.username).unwrap_or_else(|| "account".into());
        let folder = names(&safe(&format!("commonty-{username}")))
            .map(|n| dir.join(n))
            .find_map(|d| match std::fs::create_dir(&d) {
                Ok(()) => Some(Ok(d)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(format!("{}: {e}", d.display()))),
            })
            .ok_or("too many downloads in that folder")??;
        let unfinished = folder.join(NOT_FINISHED);
        std::fs::write(&unfinished, "Commonty is still saving here, or was stopped before it was done. If it was stopped, download everything again.\n").map_err(|e| e.to_string())?;
        let mut out = Out::new(self, folder.clone());
        self.newest(&mut out);
        // opened first: taken into storage meanwhile, it is there as well
        out.waiting();
        crate::hooks::download(self, &mut out);
        out.rest();
        let Out { files, missing, .. } = out;
        if missing.is_empty() {
            std::fs::remove_file(&unfinished).map_err(|e| e.to_string())?;
        } else {
            let text = format!("{} not saved here. Your account still has what can be read again: download everything again before it is erased.\n\n{}\n",
                if missing.len() == 1 { "1 thing was".into() } else { format!("{} things were", missing.len()) }, missing.join("\n"));
            // a disk too full for the list keeps the note that it did not finish
            if std::fs::write(folder.join(MISSING), text).is_ok() {
                let _ = std::fs::remove_file(&unfinished);
            } else {
                let _ = std::fs::remove_file(folder.join(MISSING));
            }
        }
        Ok(Downloaded { folder, files, missing })
    }

    // what the account's other devices saved, asked of the boxes first
    fn newest(&self, out: &mut Out) {
        let began = now();
        let until = std::time::Instant::now() + SYNC_WAIT;
        while self.sync_now().is_none() && std::time::Instant::now() < until && self.session().is_some() {
            std::thread::sleep(Duration::from_millis(200));
        }
        let asked = self.with_client(|c| Ok(c.cat.boxes.is_empty() || c.cat.seen.values().any(|at| *at >= began)));
        if asked != Ok(true) {
            out.missing("What other devices saved lately", "no box answered, so this device may not know of it");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_every_disk_takes() {
        for (name, is) in [
            ("12:30.jpg", "12_30.jpg"),
            ("a\\b/c?.txt", "a_b_c_.txt"),
            ("ends. ", "ends"),
            ("..", "_"),
            ("", "_"),
            ("con.txt", "_con.txt"),
            ("COM1", "_COM1"),
            ("common.txt", "common.txt"),
            (".profile", ".profile"),
            ("tab\there", "tab_here"),
            ("lac d'Annecy été.heic", "lac d'Annecy été.heic"),
        ] {
            assert_eq!(safe(name), is, "{name:?}");
        }
        let long = safe(&format!("{}.jpeg", "é".repeat(400)));
        assert!(long.len() <= 205 && long.ends_with(".jpeg"), "{long}");
        assert_eq!(names("a.tar.gz").take(2).collect::<Vec<_>>(), ["a.tar.gz", "a.tar (2).gz"]);
    }

    #[test]
    fn files_of_one_name_are_all_kept_and_one_that_fails_is_listed_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let to = tmp.path().join("out");
        std::fs::create_dir(&to).unwrap();
        let mut out = Out::new(&d, to.clone());
        let put = |out: &mut Out, folders: &[&str], name: &str, text: &str| out.file(folders, name, Some(1_000_000_000), &mut |w| w.write_all(text.as_bytes()).map_err(|e| e.to_string()));
        let a = put(&mut out, &["x"], "a:b.txt", "one").unwrap();
        let b = put(&mut out, &["x"], "a?b.txt", "two").unwrap();
        // a folder of a file's name stands beside it
        let c = put(&mut out, &["x", "a_b.txt"], "c", "three").unwrap();
        assert_eq!(out.file(&["x"], "bad", None, &mut |w| { let _ = w.write_all(b"half"); Err("cannot be read".into()) }), None);
        out.also(&a, &["y"], "a.txt", None);
        for (p, text) in [(&a, "one"), (&b, "two"), (&c, "three"), (&to.join("y/a.txt"), "one")] {
            assert_eq!(std::fs::read_to_string(p).unwrap(), text, "{}", p.display());
        }
        assert_eq!(std::fs::metadata(&a).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(1_000_000_000));
        assert_eq!((out.files, out.missing.clone()), (3, vec!["x/bad: cannot be read".to_string()]));
        assert!(!to.join("x/bad").exists() && !to.join(".part").exists());
        // locked: the rest is listed, nothing more is written
        d.lock(commonty_app_core::lock::Why::Asked);
        assert_eq!(put(&mut out, &[], "late", "x"), None);
        assert!(out.missing[1].contains("locked"), "{:?}", out.missing);
    }
}
