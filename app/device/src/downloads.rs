//! Files saved from Files to this computer (docs/design/files.md, Downloads):
//! one after another behind the window, each written beside its place and put
//! there whole. Where to comes from the system's own dialog, never the page.
use crate::device::{persons_file, Device};
use crate::sitting::{OfSitting, Sitting};
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

type Open = Box<dyn Fn() -> std::io::Result<std::fs::File> + Send + Sync>;

/// A place the phone's dialog gave: no path, and nothing can be written beside
/// it. So it holds a part of the file while that comes; a part that nobody
/// will finish goes with this
pub struct Given {
    open: Open,
    remove: Box<dyn Fn() + Send + Sync>,
    whole: AtomicBool,
}

impl Given {
    /// `open`: to write from its start, what was in it gone
    pub fn new(open: impl Fn() -> std::io::Result<std::fs::File> + Send + Sync + 'static, remove: impl Fn() + Send + Sync + 'static) -> Given {
        Given { open: Box::new(open), remove: Box::new(remove), whole: AtomicBool::new(false) }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        if !*self.whole.get_mut() { (self.remove)(); }
    }
}

#[derive(Clone)]
enum To {
    Path(PathBuf),
    Given(Arc<Given>),
}

#[derive(Clone)]
struct Job {
    name: String,
    to: To,
    size: u64,
    time: u64,
    // the person chose this very name in the dialog, which asked about one there
    over: bool,
}

#[derive(Default)]
struct Out {
    jobs: VecDeque<Job>,
    failed: Vec<(Job, String)>,
    running: bool,
    round: u64,
    count: u64,
    done: u64,
    total: u64,
    // of the files that are saved, and of the one under way
    sent: u64,
    now: u64,
}

impl OfSitting for Out {
    const APP: &'static str = "files";
}

fn out<R>(d: &Device, f: impl FnOnce(&mut Out) -> R) -> Result<R, String> {
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

// as a disk that cannot tell a capital sees it
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

// `to`, or the first "name (2)" the disk has nothing at
fn free(dir: &Path, name: &str, folder: bool, taken: &BTreeSet<String>) -> PathBuf {
    let is_free = |p: &PathBuf| !taken.contains(&key(p)) && std::fs::symlink_metadata(p).is_err();
    let first = dir.join(name);
    if is_free(&first) {
        return first;
    }
    let numbered = |n: usize| if folder { format!("{name} ({n})") } else { commonty_app_core::names::numbered(name, n) };
    (2..).map(|n| dir.join(numbered(n))).find(is_free).unwrap_or(first)
}

/// A name every disk takes: nothing in it is a path, none of what Windows
/// or a stick refuses, and no longer than a disk holds
fn safe(name: &str) -> String {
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

// a stored name's place under `dir`: each part made one any disk takes
fn under(dir: &Path, rest: &str) -> PathBuf {
    rest.split('/').filter(|p| !p.is_empty()).fold(dir.to_path_buf(), |at, p| at.join(safe(p)))
}

// a file under way, gone unless it was put in its place
struct Part {
    at: PathBuf,
    file: std::fs::File,
}
impl Part {
    fn new(dir: &Path) -> std::io::Result<Part> {
        let mark = commonty_storage::crypto::random_bytes::<8>().map_err(|e| std::io::Error::other(e.to_string()))?;
        let at = dir.join(format!(".commonty-{}.part", hex::encode(mark)));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&at)?;
        Ok(Part { at, file })
    }
}
impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.at);
    }
}

fn said(e: std::io::Error) -> String {
    e.to_string()
}

fn save(s: &Sitting, round: u64, job: &Job) -> Result<(), String> {
    let to = match &job.to {
        To::Path(to) => to,
        To::Given(place) => {
            let mut file = (place.open)().map_err(said)?;
            write(s, round, job, &mut file)?;
            // a cloud app on the phone gives a stream, which has no disk to ask
            if file.metadata().is_ok_and(|m| m.is_file()) { file.sync_all().map_err(said)?; }
            place.whole.store(true, Ordering::Relaxed);
            return Ok(());
        }
    };
    // written beside its place, then put there: never half a file under its name
    let dir = to.parent().ok_or("no such folder")?;
    std::fs::create_dir_all(dir).map_err(said)?;
    let mut part = Part::new(dir).map_err(said)?;
    write(s, round, job, &mut part.file)?;
    // a disk that keeps no such date still keeps the file
    if let Some(t) = UNIX_EPOCH.checked_add(Duration::from_secs(job.time)) {
        let _ = part.file.set_modified(t);
    }
    // a full or failing disk may say so only now
    part.file.sync_all().map_err(said)?;
    if !job.over {
        // held for this file, then taken: never over another
        std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(said)?;
    }
    std::fs::rename(&part.at, to).map_err(|e| {
        if !job.over {
            let _ = std::fs::remove_file(to);
        }
        said(e)
    })?;
    Ok(())
}

fn write(s: &Sitting, round: u64, job: &Job, to: &mut std::fs::File) -> Result<(), String> {
    let c = s.device().read_copy()?;
    let at = persons_file(&c, &job.name)?;
    let mut from = c.reader(&at).map_err(|e| e.to_string())?;
    let mut buf = vec![0; 1 << 20];
    loop {
        // stopped, or locked
        if s.memory(|o: &mut Out| o.round == round) != Some(true) {
            return Err("stopped".into());
        }
        let n = from.read(&mut buf).map_err(said)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n]).map_err(said)?;
        s.memory(|o: &mut Out| o.now += n as u64);
    }
}

fn run(s: &Sitting) {
    loop {
        let next = s.memory(|o: &mut Out| {
            o.now = 0;
            let j = o.jobs.front().cloned();
            o.running = j.is_some();
            j.map(|j| (o.round, j))
        });
        let Some(Some((round, job))) = next else { return };
        let did = save(s, round, &job);
        s.memory(|o: &mut Out| {
            if o.round != round {
                return;
            }
            o.jobs.pop_front();
            o.now = 0;
            match did {
                Ok(()) => (o.done, o.sent) = (o.done + 1, o.sent + job.size),
                Err(why) => o.failed.push((job, why)),
            }
        });
    }
}

/// The name a stored file is offered under in the system's dialog
pub fn file_name(name: &str) -> String {
    safe(name.rsplit('/').next().unwrap_or(name))
}

impl Device {
    /// The person's files and folders `names` (a folder's with its slash)
    /// saved into the folder `into` of this computer, nothing there written over
    pub fn download_into(&self, names: &[String], into: &Path) -> Result<Value, String> {
        let l = self.files(&crate::files::Action::List {})?;
        let things: Vec<(&str, u64, u64)> = l["things"].as_array().into_iter().flatten()
            .filter_map(|t| Some((t["name"].as_str()?, t["size"].as_u64()?, t["time"].as_u64()?))).collect();
        let empty: Vec<&str> = l["folders"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mut taken: BTreeSet<String> = out(self, |o| o.jobs.iter().filter_map(|j| if let To::Path(to) = &j.to { Some(key(to)) } else { None }).collect())?;
        let mut jobs = Vec::new();
        for name in names {
            let bare = name.trim_end_matches('/');
            let last = safe(bare.rsplit('/').next().unwrap_or(bare));
            let folder = name.ends_with('/');
            let top = free(into, &last, folder, &taken);
            taken.insert(key(&top));
            if !folder {
                let (n, size, time) = things.iter().find(|t| t.0 == name).ok_or_else(|| format!("{name}: no such file"))?;
                jobs.push(Job { name: n.to_string(), to: To::Path(top), size: *size, time: *time, over: false });
                continue;
            }
            std::fs::create_dir_all(&top).map_err(|e| e.to_string())?;
            for f in empty.iter().filter_map(|f| f.strip_prefix(name.as_str())) {
                std::fs::create_dir_all(under(&top, f)).map_err(|e| e.to_string())?;
            }
            // a disk has one thing of a name: the folders have theirs first, and
            // a file called like one is kept beside it
            for (n, _, _) in things.iter().filter(|t| t.0.starts_with(name.as_str())) {
                let to = under(&top, &n[name.len()..]);
                taken.extend(to.ancestors().skip(1).take_while(|a| *a != top).map(key));
            }
            for (n, size, time) in things.iter().filter(|t| t.0.starts_with(name.as_str())) {
                // two whose names a disk cannot tell apart are both kept
                let to = under(&top, &n[name.len()..]);
                let (dir, file) = (to.parent().unwrap_or(&top), to.file_name().unwrap_or_default().to_string_lossy());
                let to = free(dir, &file, false, &taken);
                taken.insert(key(&to));
                jobs.push(Job { name: n.to_string(), to: To::Path(to), size: *size, time: *time, over: false });
            }
        }
        self.downloads_go(jobs)
    }

    /// One file saved as the very place the person chose
    pub fn download_as(&self, name: &str, to: PathBuf) -> Result<Value, String> {
        self.download_to(name, To::Path(to))
    }

    /// The same, where the phone's dialog gave a place without a path
    pub fn download_given(&self, name: &str, to: Given) -> Result<Value, String> {
        self.download_to(name, To::Given(Arc::new(to)))
    }

    fn download_to(&self, name: &str, to: To) -> Result<Value, String> {
        let l = self.files(&crate::files::Action::List {})?;
        let t = l["things"].as_array().into_iter().flatten().find(|t| t["name"] == name).ok_or_else(|| format!("{name}: no such file"))?;
        let job = Job { name: name.into(), to, size: t["size"].as_u64().unwrap_or(0), time: t["time"].as_u64().unwrap_or(0), over: true };
        self.downloads_go(vec![job])
    }

    fn downloads_go(&self, jobs: Vec<Job>) -> Result<Value, String> {
        let begin = out(self, |o| {
            if o.jobs.is_empty() {
                (o.count, o.done, o.total, o.sent) = (0, 0, 0, 0);
                o.failed.clear();
            }
            o.count += jobs.len() as u64;
            o.total += jobs.iter().map(|j| j.size).sum::<u64>();
            o.jobs.extend(jobs);
            !o.jobs.is_empty() && !std::mem::replace(&mut o.running, true)
        })?;
        if begin && !self.this_sitting().is_some_and(|s| crate::hooks::behind("files", s, run)) {
            out(self, |o| o.running = false)?;
        }
        self.uploads()
    }

    /// Those that were not saved, once more
    pub fn downloads_retry(&self) -> Result<Value, String> {
        let again = out(self, |o| std::mem::take(&mut o.failed))?;
        self.downloads_go(again.into_iter().map(|(j, _)| j).collect())
    }

    /// Nothing more is saved, and what was not is no longer told; what is
    /// saved stays
    pub fn downloads_stop(&self) -> Result<Value, String> {
        out(self, |o| {
            o.round += 1;
            o.jobs.clear();
            o.failed.clear();
        })?;
        self.uploads()
    }

    /// What is being saved, for the screen
    pub fn downloads(&self) -> Result<Value, String> {
        out(self, |o| {
            let failed: Vec<Value> = o.failed.iter().take(100).map(|(j, why)| json!({ "name": j.name, "why": why })).collect();
            json!({ "active": !o.jobs.is_empty(), "count": o.count, "done": o.done, "sent": o.sent + o.now, "total": o.total, "missing": o.failed.len(), "failed": failed })
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::device::tests::{device, old_device};
    use commonty_app_core::lock::Why;
    use std::time::Instant;

    fn opened(dir: &Path) -> Device {
        old_device(dir);
        let d = device(dir);
        d.unlock(Some("654321")).unwrap();
        d
    }

    fn put(d: &Device, files: &[(&str, &[u8])]) {
        d.with_client_mut(|c| files.iter().try_for_each(|(n, b)| c.put(n, b).map(|_| ()).map_err(|e| e.to_string()))).unwrap();
    }

    fn quiet(d: &Device) -> Value {
        let end = Instant::now() + Duration::from_secs(60);
        while out(d, |o| o.running).unwrap() {
            assert!(Instant::now() < end, "never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        d.downloads().unwrap()
    }

    fn there(at: &Path) -> Vec<String> {
        let mut all = Vec::new();
        let mut left = vec![at.to_path_buf()];
        while let Some(d) = left.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                let name = p.strip_prefix(at).unwrap().to_string_lossy().into_owned();
                if p.is_dir() { left.push(p); all.push(name + "/") } else { all.push(name) }
            }
        }
        all.sort();
        all
    }

    // as a phone gives it: a place to write to, no path. A part of a file goes
    // once nobody will finish it, and never a whole one
    #[test]
    fn into_a_place_without_a_path_a_file_is_saved_whole_or_not_at_all() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let film: Vec<u8> = (0..9_000_000u32).map(|i| (i % 251) as u8).collect();
        put(&d, &[("film.mkv", &film), ("a.txt", b"a")]);
        let at = tmp.path().join("given");
        let given = |full: Arc<AtomicBool>| {
            std::fs::write(&at, "").unwrap();
            let (to, gone) = (at.clone(), at.clone());
            let open = move || if full.load(Ordering::Relaxed) { std::fs::OpenOptions::new().write(true).open("/dev/full") } else { std::fs::File::create(&to) };
            Given::new(open, move || drop(std::fs::remove_file(&gone)))
        };
        let full = Arc::new(AtomicBool::new(false));
        d.download_given("film.mkv", given(full.clone())).unwrap();
        assert_eq!((quiet(&d)["done"].clone(), std::fs::read(&at).unwrap() == film), (json!(1), true));
        // no room: told, and tried again at the same place
        full.store(true, Ordering::Relaxed);
        d.download_given("a.txt", given(full.clone())).unwrap();
        assert_eq!((quiet(&d)["missing"].clone(), at.exists()), (json!(1), true));
        full.store(false, Ordering::Relaxed);
        d.downloads_retry().unwrap();
        assert_eq!((quiet(&d)["missing"].clone(), std::fs::read(&at).unwrap()), (json!(0), b"a".to_vec()));
        // not tried again, or locked: nothing is left there
        for locked in [false, true] {
            full.store(true, Ordering::Relaxed);
            d.download_given("a.txt", given(full.clone())).unwrap();
            quiet(&d);
            if locked { d.lock(Why::Asked) } else { d.downloads_stop().map(drop).unwrap() }
            assert!(!at.exists(), "locked {locked}");
        }
    }

    // whole, dated, its empty folders too, and beside what is there already
    #[test]
    fn files_and_folders_are_saved_whole_and_over_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        put(&d, &[("f/big", &big), ("f/sub/a.txt", b"a"), ("a.txt", b"top"), ("photos/state", b"app")]);
        d.files(&serde_json::from_value(json!({ "do": "newFolder", "name": "f/empty" })).unwrap()).unwrap();
        let into = tmp.path().join("out");
        std::fs::create_dir(&into).unwrap();
        std::fs::write(into.join("a.txt"), "mine").unwrap();
        d.download_into(&["f/".into(), "a.txt".into(), "f/sub/a.txt".into()], &into).unwrap();
        let v = quiet(&d);
        assert_eq!((&v["done"], &v["count"], &v["missing"], &v["sent"]), (&json!(4), &json!(4), &json!(0), &v["total"]), "{v}");
        assert_eq!(there(&into), ["a (2).txt", "a (3).txt", "a.txt", "f/", "f/big", "f/empty/", "f/sub/", "f/sub/a.txt"]);
        assert_eq!(std::fs::read(into.join("f/big")).unwrap(), big);
        let read = |n: &str| std::fs::read_to_string(into.join(n)).unwrap();
        assert_eq!((read("a.txt"), read("a (2).txt"), read("a (3).txt")), ("mine".into(), "top".into(), "a".into()));
        let time = d.with_client(|c| Ok(c.list().iter().find(|l| l.name == "a.txt").unwrap().time)).unwrap();
        assert_eq!(std::fs::metadata(into.join("a (2).txt")).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(time));
        // the place chosen in the dialog is taken as it is
        d.download_as("a.txt", into.join("a.txt")).unwrap();
        quiet(&d);
        assert_eq!(read("a.txt"), "top");
        // an app's file is not the person's to save here
        assert!(d.download_as("photos/state", into.join("s")).is_err());
        assert!(d.download_into(&["photos/state".into()], &into).is_err());
    }

    // two devices may have left a file n beside a folder n; a disk has no
    // room for both under one name
    #[test]
    fn a_file_called_like_a_folder_is_saved_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        d.with_client_mut(|c| { for (n, b) in [("f/n", "file"), ("f/n/a.txt", "a"), ("f/n/deep/b.txt", "b")] { c.put(n, b.as_bytes()).unwrap(); } Ok(()) }).unwrap();
        let into = tmp.path().join("out");
        std::fs::create_dir(&into).unwrap();
        d.download_into(&["f/".into()], &into).unwrap();
        let v = quiet(&d);
        assert_eq!((&v["done"], &v["missing"]), (&json!(3), &json!(0)), "{v}");
        assert_eq!(there(&into), ["f/", "f/n (2)", "f/n/", "f/n/a.txt", "f/n/deep/", "f/n/deep/b.txt"]);
        assert_eq!(std::fs::read(into.join("f/n (2)")).unwrap(), b"file");
    }

    #[test]
    fn one_that_cannot_be_saved_is_told_and_the_rest_are_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &[("a", b"a"), ("b", b"b")]);
        let into = tmp.path().join("out");
        std::fs::create_dir(&into).unwrap();
        std::fs::write(tmp.path().join("wall"), "").unwrap();
        // a folder that is a file: nothing can be saved in it
        let job = |name: &str, to: PathBuf| Job { name: name.into(), to: To::Path(to), size: 1, time: 1, over: false };
        d.downloads_go(vec![job("a", tmp.path().join("wall/a")), job("b", into.join("b"))]).unwrap();
        let v = quiet(&d);
        assert_eq!((&v["done"], &v["missing"], &v["failed"][0]["name"]), (&json!(1), &json!(1), &json!("a")), "{v}");
        std::fs::remove_file(tmp.path().join("wall")).unwrap();
        d.downloads_retry().unwrap();
        assert_eq!(quiet(&d)["missing"], 0);
        assert_eq!(std::fs::read(tmp.path().join("wall/a")).unwrap(), b"a");
    }

    // stopped or locked under way: no half file, under any name
    #[test]
    fn stopped_or_locked_no_half_file_is_left() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &[("big", &vec![7; 64 << 20])]);
        let into = tmp.path().join("out");
        std::fs::create_dir(&into).unwrap();
        for lock in [false, true] {
            d.download_into(&["big".into()], &into).unwrap();
            let end = Instant::now() + Duration::from_secs(30);
            while out(&d, |o| o.now == 0).unwrap() { assert!(Instant::now() < end, "never began"); }
            if lock { d.lock(Why::Asked); } else { d.downloads_stop().unwrap(); quiet(&d); }
            let end = Instant::now() + Duration::from_secs(30);
            while !there(&into).is_empty() { assert!(Instant::now() < end, "left: {:?}", there(&into)); std::thread::sleep(Duration::from_millis(5)); }
        }
        assert!(d.downloads().is_err());
    }

    #[test]
    fn a_name_is_one_every_disk_takes_and_a_dot_file_keeps_its_dot() {
        for (n, to) in [(".gitignore", ".gitignore"), ("a.txt", "a.txt")] { assert_eq!(safe(n), to); }
        for n in ["a:b?.txt", "CON", "x.", " "] { assert!(!safe(n).contains([':', '?']) && !safe(n).ends_with(['.', ' ']) && !safe(n).is_empty() && safe(n) != "CON", "{n}: {}", safe(n)); }
        let long = safe(&format!("{}.jpeg", "é".repeat(400)));
        assert!(long.len() <= 255 && long.ends_with(".jpeg"), "{long}");
    }

    #[test]
    fn names_stay_inside_the_folder_chosen() {
        let at = Path::new("/x");
        for n in ["../../etc/passwd", "a/../../b", "/etc/passwd", ".."] {
            let p = under(at, n);
            assert!(p.starts_with(at) && !p.components().any(|c| c.as_os_str() == ".."), "{n}: {p:?}");
        }
    }
}
