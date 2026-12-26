//! Files being added to Files (docs/design/files.md, Uploads): a queue in the
//! device's memory of one sitting, taken in one after another behind the
//! window, each step by step (`take_file`), so nothing else waits for it. A
//! name already there is asked about in its row and holds up nothing else.
//! The paths come from the system's own dialog or a drop, never from the page.
use crate::device::Device;
use crate::files::{free, make, names_taken};
use crate::sitting::{OfSitting, Sitting};
use commonty_storage::client::{Parts, ALLOWANCE_FULL, CLEANED_UP};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What to do with a file whose name is taken
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// kept beside it, as "name (2)"
    Both,
    /// a new version of the one there
    Version,
    /// not added
    Skip,
}

/// Where a file's bytes come from
#[derive(Clone)]
pub enum Source {
    Path(PathBuf),
    /// a phone's picker gives the bytes
    Bytes(std::sync::Arc<Vec<u8>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Sending,
    Exists,
    Failed(String),
}

struct Item {
    id: u64,
    source: Source,
    /// the name the person will see it under
    name: String,
    size: u64,
    sent: u64,
    state: State,
    how: Option<How>,
    // what its tries have entered so far
    parts: Option<Parts>,
    // told that it is larger than the room left: gone on with, it is tried
    told: bool,
}

/// How far the uploads were that a lock ended; not `whole`: a folder was
/// still being looked through, and there were more
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    done: u64,
    count: u64,
    whole: bool,
}

/// Why one is not in
enum Not {
    Failed(String),
    /// no room for it, nor for those after it: said once for all of them
    Full(Value),
}

impl From<String> for Not {
    fn from(why: String) -> Not {
        Not::Failed(why)
    }
}

/// A file from this size on is held against the room left before it is begun
const LARGE: u64 = 64 << 20;

/// The queue of one sitting
#[derive(Default)]
struct Queue {
    items: VecDeque<Item>,
    /// folders and files picked and not looked into yet: (its number, path, its name)
    roots: Vec<(u64, PathBuf, String)>,
    next: u64,
    running: bool,
    paused: bool,
    // no room: paused for it, and what is said of it
    full: Option<Value>,
    cut: Option<std::sync::Arc<std::sync::Mutex<Option<Cut>>>>,
    // since the queue was last empty
    count: u64,
    done: u64,
    total: u64,
    sent: u64,
    pace: VecDeque<(Instant, u64)>,
    dropped: Vec<PathBuf>,
    // of files that will not come in after all: the storage lets go of them
    given_up: Vec<Parts>,
    /// a test holds the look through a folder between two of its files
    #[cfg(all(test, unix))]
    held: tests::Held,
}

impl OfSitting for Queue {
    const APP: &'static str = "files";
}

// The sitting ends with files not in yet: their names go, the numbers stay
// for the next one to say
impl Drop for Queue {
    fn drop(&mut self) {
        if let Some(cut) = self.cut.take().filter(|_| !self.items.is_empty() || !self.roots.is_empty()) {
            *cut.lock().unwrap_or_else(|e| e.into_inner()) = Some(Cut { done: self.done, count: self.count, whole: self.roots.is_empty() });
        }
    }
}

/// The rows told of at once: those under way and those that ask come first
const TOLD: usize = 300;

impl Queue {
    fn put(&mut self, source: Source, name: String, size: u64) {
        self.next += 1;
        self.count += 1;
        self.total += size;
        self.items.push_back(Item { id: self.next, source, name, size, sent: 0, state: State::Waiting, how: None, parts: None, told: false });
    }

    fn active(&self) -> bool {
        !self.roots.is_empty() || self.items.iter().any(|i| matches!(i.state, State::Waiting | State::Sending))
    }

    // a new round of counting, once nothing is under way
    fn fresh(&mut self) {
        if !self.active() {
            (self.done, self.sent) = (0, 0);
            self.count = self.items.len() as u64;
            self.total = self.items.iter().map(|i| i.size).sum();
            self.pace.clear();
            (self.paused, self.full) = (false, None);
        }
    }

    fn drop_item(&mut self, id: u64) {
        if let Some(at) = self.items.iter().position(|i| i.id == id) {
            if let Some(i) = self.items.remove(at) {
                self.count -= 1;
                self.total = self.total.saturating_sub(i.size);
                self.give_up(i);
            }
        }
    }

    // one under way hands its own over once it has ended (`run`)
    fn give_up(&mut self, i: Item) {
        self.given_up.extend(i.parts.filter(|_| i.state != State::Sending));
    }

    fn view(&mut self) -> Value {
        let sent = self.sent + self.items.iter().filter(|i| i.state == State::Sending).map(|i| i.sent).sum::<u64>();
        let now = Instant::now();
        self.pace.push_back((now, sent));
        while self.pace.len() > 2 && self.pace.front().is_some_and(|(t, _)| now - *t > Duration::from_secs(10)) {
            self.pace.pop_front();
        }
        // seconds left, at the last ten seconds' pace
        let left = self.pace.front().filter(|(t, s)| now - *t >= Duration::from_secs(1) && sent > *s && !self.paused).map(|(t, s)| {
            let pace = (sent - s) as f64 / (now - *t).as_secs_f64();
            (self.total.saturating_sub(sent) as f64 / pace) as u64
        });
        let mut told: Vec<&Item> = self.items.iter().filter(|i| i.state != State::Waiting).take(TOLD).collect();
        told.extend(self.items.iter().filter(|i| i.state == State::Waiting).take(TOLD - told.len()));
        let items: Vec<Value> = told
            .iter()
            .map(|i| {
                let (state, why) = match &i.state {
                    State::Waiting => ("waiting", None),
                    State::Sending => ("sending", None),
                    State::Exists => ("exists", None),
                    State::Failed(why) => ("failed", Some(why)),
                };
                json!({ "id": i.id, "name": i.name, "size": i.size, "sent": i.sent, "state": state, "why": why })
            })
            .collect();
        json!({ "active": self.active(), "paused": self.paused, "full": self.full, "count": self.count, "done": self.done, "total": self.total, "sent": sent, "left": left,
            "asks": self.items.iter().filter(|i| i.state == State::Exists).count(), "items": items })
    }
}

fn queue<R>(d: &Device, f: impl FnOnce(&mut Queue) -> R) -> Result<R, String> {
    let f = |q: &mut Queue| {
        q.cut.get_or_insert_with(|| d.uploads_cut.clone());
        f(q)
    };
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

// the file's bytes as they are read: counted, held while paused, and at an
// end once it is stopped or the app is locked
struct Counted<'a> {
    from: Box<dyn Read>,
    // a file of this computer, and how it was when it was opened
    file: Option<(File, Stamp)>,
    sitting: &'a Sitting,
    id: u64,
}

type Stamp = (u64, Option<std::time::SystemTime>);

fn stamp(f: &File) -> std::io::Result<Stamp> {
    let m = f.metadata()?;
    Ok((m.len(), m.modified().ok()))
}

impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let paused = self.sitting.memory(|q: &mut Queue| q.items.iter().any(|i| i.id == self.id).then_some(q.paused)).flatten();
            match paused {
                None => return Err(std::io::Error::other("stopped")),
                Some(true) => std::thread::sleep(Duration::from_millis(100)),
                Some(false) => break,
            }
        }
        let most = buf.len().min(1 << 20);
        let n = self.from.read(&mut buf[..most])?;
        // at its end, before it is saved: some of it old and some new is no file
        if let Some((f, was)) = self.file.as_ref().filter(|_| n == 0) {
            if stamp(f)? != *was {
                return Err(std::io::Error::other("changed while it was read"));
            }
        }
        self.sitting.memory(|q: &mut Queue| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == self.id) {
                i.sent = (i.sent + n as u64).min(i.size);
            }
        });
        Ok(n)
    }
}

// everything in the folder `at`, under `name`: a link in it is left out, and
// a folder with nothing in it is a folder of its own. Once `root` is stopped
// nothing more of it is put in the queue
fn look_into(s: &Sitting, root: u64, at: &Path, name: &str) {
    let put = |at: &Path, name: &str, size: u64, state: State| {
        s.memory(|q: &mut Queue| {
            if q.roots.iter().any(|r| r.0 == root) {
                q.put(Source::Path(at.into()), name.into(), size);
                if let Some(i) = q.items.back_mut() { i.state = state; }
            }
        });
    };
    // the one picked may itself be a link
    let mut left = vec![(at.to_path_buf(), name.to_string(), true)];
    while let Some((at, name, picked)) = left.pop() {
        if s.memory(|q: &mut Queue| q.roots.iter().any(|r| r.0 == root)) != Some(true) {
            return;
        }
        let fail = |why: std::io::Error| put(&at, &name, 0, State::Failed(why.to_string()));
        let meta = match if picked { std::fs::metadata(&at) } else { std::fs::symlink_metadata(&at) } {
            Ok(m) => m,
            Err(e) => {
                fail(e);
                continue;
            }
        };
        if meta.is_file() {
            #[cfg(all(test, unix))]
            tests::hold(s);
            put(&at, &name, meta.len(), State::Waiting);
        } else if meta.is_dir() {
            let inside = match std::fs::read_dir(&at).and_then(|d| d.collect::<Result<Vec<_>, _>>()) {
                Ok(i) => i,
                Err(e) => {
                    fail(e);
                    continue;
                }
            };
            // a folder that holds nothing is an entry of its own (files.rs, ARRANGES)
            if inside.is_empty() && s.device().arranges() {
                let made = s.device().by("files").with_client_mut_bg(|c| make(c, &format!("{name}/")));
                made.unwrap_or_else(|e| fail(std::io::Error::other(e)));
            }
            left.extend(inside.into_iter().map(|e| (e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), false)));
        }
    }
}

// one file: whether it is in, or asks
fn take(s: &Sitting, id: u64, source: &Source, name: &str, how: Option<How>, parts: &Parts, taken: &mut Taken) -> Result<bool, Not> {
    let d = s.device();
    let there = taken.has(d, name)?;
    let to = match how {
        Some(How::Both) => free(name, &taken.names),
        Some(How::Version) => name.to_string(),
        _ if there => return Ok(false),
        _ => name.to_string(),
    };
    let mut file = None;
    let from: Box<dyn Read> = match source {
        Source::Path(p) => {
            let said = |e: std::io::Error| e.to_string();
            let f = File::open(p).map_err(said)?;
            let was = stamp(&f).map_err(said)?;
            let told = s.memory(|q: &mut Queue| q.items.iter_mut().find(|i| i.id == id).is_none_or(|i| std::mem::replace(&mut i.told, was.0 >= LARGE)));
            if was.0 >= LARGE && told == Some(false) {
                if let Some(full) = too_large(d, name, was.0)? {
                    return Err(Not::Full(full));
                }
            }
            file = Some((f.try_clone().map_err(said)?, was));
            Box::new(f)
        }
        Source::Bytes(b) => Box::new(std::io::Cursor::new(ArcBytes(b.clone()))),
    };
    // at the place it has, or the one it is given
    let at = d.place(&*d.read_copy()?, &to)?;
    let (by, from) = (d.by("files"), &mut Counted { from, file, sitting: s, id });
    let refused = d.refused_for_room();
    // the names were read before the sync this may wait for: one that comes
    // in with it is not the one a new version was asked for
    let done = by.take_noted(&at, how != Some(How::Version), parts, from);
    done.map_err(|why| match () {
        _ if why.ends_with(ALLOWANCE_FULL) => Not::Full(json!({ "of": "account" })),
        _ if d.refused_for_room() > refused => Not::Full(json!({ "of": "disk" })),
        _ => Not::Failed(why),
    })?;
    taken.names.insert(to);
    Ok(true)
}

// what is said of one that is larger than the room left: on this computer,
// which keeps it until it is sent, or in the account. Some of it may be here
// already, or go while it comes in: the person may go on with it all the same
fn too_large(d: &Device, name: &str, size: u64) -> Result<Option<Value>, String> {
    let c = d.read_copy()?;
    let account = c.limit.map(|l| ("account", l.saturating_sub(c.kept_bytes())));
    let disk = commonty_storage::boxes::disk_space(&d.storage_dir()).ok().map(|(free, _)| ("disk", free));
    let least = account.into_iter().chain(disk).min_by_key(|r| r.1).filter(|r| r.1 < size);
    Ok(least.map(|(of, free)| json!({ "of": of, "name": name, "need": size, "free": free })))
}

struct ArcBytes(std::sync::Arc<Vec<u8>>);
impl AsRef<[u8]> for ArcBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

// the names there, read again now and then: another device's come in too
struct Taken {
    names: BTreeSet<String>,
    read: Option<Instant>,
    // how long that took: with very many files it is done less often
    took: Duration,
}

impl Taken {
    fn has(&mut self, d: &Device, name: &str) -> Result<bool, String> {
        if self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(1).max(20 * self.took)) {
            let began = Instant::now();
            self.names = names_taken(&*d.read_copy()?);
            (self.read, self.took) = (Some(Instant::now()), began.elapsed());
        }
        Ok(self.names.contains(name) || self.names.contains(&format!("{name}/")))
    }
}

fn run(s: &Sitting) {
    let mut taken = Taken { names: BTreeSet::new(), read: None, took: Duration::ZERO };
    loop {
        for p in s.memory(|q: &mut Queue| std::mem::take(&mut q.given_up)).unwrap_or_default() {
            match s.device().by("files").with_client_mut_bg(|c| c.give_up(&p).map_err(|e| e.to_string())) {
                Ok(()) => s.device().let_go_soon(),
                Err(e) => eprintln!("uploads: the parts of one that was stopped stay for a day: {e}"),
            }
        }
        // the first of what is left; none: the next `go` begins again
        let root = s.memory(|q: &mut Queue| q.roots.first().cloned()).flatten();
        if let Some((n, at, name)) = root {
            look_into(s, n, &at, &name);
            s.memory(|q: &mut Queue| q.roots.retain(|r| r.0 != n));
            continue;
        }
        let next = s.memory(|q: &mut Queue| {
            let i = q.items.iter_mut().find(|i| i.state == State::Waiting);
            let next = i.map(|i| {
                i.state = State::Sending;
                i.sent = 0;
                if i.parts.is_none() { i.parts = Parts::new().ok(); }
                (i.id, i.source.clone(), i.name.clone(), i.how, i.parts.clone())
            });
            q.running = next.is_some() || !q.roots.is_empty() || !q.given_up.is_empty();
            (next, q.running)
        });
        let (id, source, name, how, parts) = match next {
            Some((Some(next), _)) => next,
            Some((None, true)) => continue,
            _ => return,
        };
        let did = loop {
            let Some(parts) = &parts else { break Err(Not::Failed("no random numbers from this computer".into())) };
            match take(s, id, &source, &name, how, parts, &mut taken) {
                // another device's cleanup took a part of it: read again, from
                // its start, by itself. What is still there is not stored twice
                Err(Not::Failed(why)) if why.ends_with(CLEANED_UP) => {
                    s.memory(|q: &mut Queue| if let Some(i) = q.items.iter_mut().find(|i| i.id == id) { i.sent = 0 });
                }
                did => break did,
            }
        };
        s.memory(|q: &mut Queue| {
            let Some(at) = q.items.iter().position(|i| i.id == id) else {
                // stopped meanwhile; or in all the same, and then none are noted
                q.given_up.extend(parts);
                return;
            };
            match did {
                Ok(true) => {
                    q.done += 1;
                    q.sent += q.items[at].size;
                    q.items.remove(at);
                }
                Ok(false) => q.items[at].state = State::Exists,
                Err(Not::Failed(why)) => q.items[at].state = State::Failed(why),
                // it waits with the rest until there is room
                Err(Not::Full(why)) => {
                    (q.items[at].state, q.items[at].sent) = (State::Waiting, 0);
                    (q.paused, q.full) = (true, Some(why));
                }
            }
        });
    }
}

impl Device {
    // the queue's work behind the window, unless it is under way
    fn uploads_go(&self) -> Result<Value, String> {
        let begin = queue(self, |q| !std::mem::replace(&mut q.running, true))?;
        if begin && !self.this_sitting().is_some_and(|s| crate::hooks::behind("files", s, run)) {
            queue(self, |q| q.running = false)?;
        }
        self.uploads()
    }

    /// What is on its way, for the screen
    pub fn uploads(&self) -> Result<Value, String> {
        let mut u = queue(self, Queue::view)?;
        // said once, in the sitting after
        if let Some(c) = self.uploads_cut.lock().unwrap_or_else(|e| e.into_inner()).take() {
            u["cut"] = json!({ "done": c.done, "count": c.count, "whole": c.whole });
        }
        Ok(u)
    }

    /// Files and folders of this computer, picked or dropped by the person,
    /// into the folder `to` ("" the top)
    pub fn upload(&self, paths: Vec<PathBuf>, to: &str) -> Result<Value, String> {
        own(self)?;
        queue(self, |q| {
            q.fresh();
            for p in paths {
                if let Some(name) = p.file_name() {
                    let name = join(to, &name.to_string_lossy());
                    q.next += 1;
                    q.roots.push((q.next, p, name));
                }
            }
        })?;
        self.uploads_go()
    }

    /// The same for files a phone's picker gave
    pub fn upload_bytes(&self, files: Vec<(String, Vec<u8>)>, to: &str) -> Result<Value, String> {
        own(self)?;
        queue(self, |q| {
            q.fresh();
            for (name, bytes) in files {
                let size = bytes.len() as u64;
                q.put(Source::Bytes(std::sync::Arc::new(bytes)), join(to, &name.replace('/', "-")), size);
            }
        })?;
        self.uploads_go()
    }

    /// Files dropped on the window: kept until the page says where to
    pub fn upload_dropped(&self, paths: Vec<PathBuf>) {
        let _ = queue(self, |q| q.dropped = paths);
    }

    pub fn upload_take_dropped(&self, to: &str) -> Result<Value, String> {
        let paths = queue(self, |q| std::mem::take(&mut q.dropped))?;
        self.upload(paths, to)
    }

    /// The answer for one whose name is taken, or for all that ask
    pub fn upload_answer(&self, id: Option<u64>, how: How) -> Result<Value, String> {
        queue(self, |q| {
            let of: Vec<u64> = q.items.iter().filter(|i| i.state == State::Exists && id.is_none_or(|id| id == i.id)).map(|i| i.id).collect();
            for id in of {
                match (how, q.items.iter_mut().find(|i| i.id == id)) {
                    (How::Skip, _) => q.drop_item(id),
                    (how, Some(i)) => (i.how, i.state) = (Some(how), State::Waiting),
                    _ => {}
                }
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_retry(&self, id: u64) -> Result<Value, String> {
        queue(self, |q| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == id && matches!(i.state, State::Failed(_))) {
                i.state = State::Waiting;
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_pause(&self, on: bool) -> Result<Value, String> {
        queue(self, |q| (q.paused, q.full) = (on, None))?;
        self.uploads()
    }

    /// One not added after all, or everything not in yet; what is in stays
    pub fn upload_stop(&self, id: Option<u64>) -> Result<Value, String> {
        let more = queue(self, |q| match id {
            Some(id) => { q.drop_item(id); !q.given_up.is_empty() }
            None => {
                for i in std::mem::take(&mut q.items) { q.give_up(i); }
                q.roots.clear();
                q.count = q.done;
                q.total = q.sent;
                (q.paused, q.full) = (false, None);
                !q.given_up.is_empty()
            }
        })?;
        if more { self.uploads_go() } else { self.uploads() }
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{}/{name}", folder.trim_end_matches('/')) }
}

fn own(d: &Device) -> Result<(), String> {
    if d.settings().space.is_some() {
        return Err("Only in your own files".into());
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::device::tests::{device, old_device};
    use commonty_app_core::lock::Why;
    use std::sync::Arc;

    const PIN: Option<&str> = Some("654321");

    fn opened(dir: &Path) -> Arc<Device> {
        old_device(dir);
        let d = Arc::new(device(dir));
        d.unlock(PIN).unwrap();
        d
    }

    fn until(what: &str, mut f: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !f() {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn quiet(d: &Device) -> Value {
        until("the queue ends", || d.uploads().unwrap()["active"] == false);
        d.uploads().unwrap()
    }

    fn text(d: &Device, name: &str) -> Option<String> {
        d.view(name).ok().and_then(|v| v.text)
    }

    #[test]
    fn a_folder_goes_in_whole_with_its_empty_ones_and_without_links() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let from = tmp.path().join("photos");
        std::fs::create_dir_all(from.join("deep/empty")).unwrap();
        std::fs::write(from.join("deep/a.txt"), "a").unwrap();
        std::fs::write(from.join("state"), "mine").unwrap();
        std::fs::write(tmp.path().join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(tmp.path().join("secret"), from.join("link")).unwrap();
        std::os::unix::fs::symlink(&from, from.join("deep/round")).unwrap();
        d.upload(vec![from], "In").unwrap();
        let u = quiet(&d);
        assert_eq!((u["done"].as_u64(), u["count"].as_u64(), u["items"].as_array().map(Vec::len)), (Some(2), Some(2), Some(0)), "{u}");
        assert_eq!((text(&d, "In/photos/state"), text(&d, "In/photos/deep/a.txt")), (Some("mine".into()), Some("a".into())));
        assert!(text(&d, "In/photos/link").is_none());
        let l = d.files(&serde_json::from_value(json!({ "do": "list" })).unwrap()).unwrap();
        assert_eq!(l["folders"], json!(["In/photos/deep/empty/"]));
        // a folder called like an app's, at the top: the person's, apart from the app's
        d.upload(vec![tmp.path().join("photos")], "").unwrap();
        quiet(&d);
        assert_eq!(text(&d, "photos/state").as_deref(), Some("mine"));
        assert!(d.get_file("photos/state").is_err());
    }

    // folder n goes in where another device's file n has come meanwhile, and
    // a file where its folder has: both are there after, on both devices
    #[test]
    fn a_folder_goes_in_beside_a_file_of_its_name_from_another_device() {
        for known in [true, false] {
            for folder in [true, false] {
                let case = format!("folder {folder}, known {known}");
                let tmp = tempfile::tempdir().unwrap();
                let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
                let sync = |b: &mut commonty_storage::client::Client| for _ in 0..3 {
                    d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
                    b.sync().unwrap();
                };
                let body = |s: &str| s.repeat(100_000).into_bytes();
                let from = tmp.path().join("n");
                let (ours, theirs): (&[&str], &[&str]) = if folder { (&["In/n/a.txt", "In/n/deep/b.txt"], &["In/n"]) } else { (&["In/n"], &["In/n/a.txt", "In/n/deep/b.txt"]) };
                if folder {
                    std::fs::create_dir_all(from.join("deep")).unwrap();
                    std::fs::write(from.join("a.txt"), body("In/n/a.txt")).unwrap();
                    std::fs::write(from.join("deep/b.txt"), body("In/n/deep/b.txt")).unwrap();
                } else {
                    std::fs::write(&from, body("In/n")).unwrap();
                }
                for n in theirs { b.put(n, &body(&format!("their {n}"))).unwrap(); }
                if known { sync(&mut b); }
                d.upload(vec![from], "In").unwrap();
                let u = quiet(&d);
                // a name it knows to be taken is asked about; kept beside, then
                if u["asks"].as_u64() != Some(0) { d.upload_answer(None, How::Both).unwrap(); }
                assert_eq!(quiet(&d)["items"], json!([]), "{case}");
                sync(&mut b);
                let mut want: Vec<Vec<u8>> = ours.iter().map(|n| body(n)).chain(theirs.iter().map(|n| body(&format!("their {n}")))).collect();
                want.sort();
                let whole = |c: &commonty_storage::client::Client| {
                    let all = crate::device::persons_files(c).into_iter().filter(|l| l.name.starts_with("In/")).map(|l| l.name).collect::<Vec<_>>();
                    let mut got: Vec<Vec<u8>> = all.iter().map(|n| c.get(n).unwrap()).collect();
                    got.sort();
                    assert!(got == want, "{case}: {all:?}");
                    all
                };
                let names = whole(&d.read_copy().unwrap());
                assert_eq!(whole(&b), names, "{case}");
                println!("{case}: {names:?}");
            }
        }
    }

    // `during` while a sync has the storage, which then takes in what the
    // other device saved, before what waits goes in
    fn in_a_sync(d: &Device, during: impl FnOnce()) {
        let (out, is_out) = std::sync::mpsc::channel();
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        let syncing = { let d = d.clone(); std::thread::spawn(move || d.with_client_away(|c| { out.send(()).unwrap(); may_go.recv().unwrap(); c.sync().map(|_| ()) }).expect("the client").unwrap()) };
        is_out.recv().unwrap();
        during();
        until("it waits for the sync", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        std::thread::sleep(Duration::from_millis(300));
        go.send(()).unwrap();
        syncing.join().unwrap();
    }

    // the sync an upload waits for brings in another device's file of its
    // name: it goes beside that, asked or not, and is no new version of it
    #[test]
    fn a_name_that_comes_in_with_the_sync_it_waits_for_is_not_written_over() {
        for both in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
            std::fs::write(tmp.path().join("n"), "mine").unwrap();
            let theirs = if both { "n (2)" } else { "n" };
            if both {
                d.save_file("n", b"first").unwrap();
                d.upload(vec![tmp.path().join("n")], "").unwrap();
                assert_eq!(quiet(&d)["asks"], 1);
            }
            b.put(theirs, b"theirs").unwrap();
            b.sync().unwrap();
            in_a_sync(&d, || {
                if both { d.upload_answer(None, How::Both).unwrap(); } else { d.upload(vec![tmp.path().join("n")], "").unwrap(); }
            });
            assert_eq!(quiet(&d)["items"], json!([]));
            for _ in 0..2 {
                d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
                b.sync().unwrap();
            }
            let c = d.read_copy().unwrap();
            for c in [&*c, &b] {
                let mut got: Vec<String> = crate::device::persons_files(c).into_iter().filter(|l| l.name == "n" || l.name.starts_with("n (")).map(|l| String::from_utf8(c.get(&l.name).unwrap()).unwrap()).collect();
                got.sort();
                assert_eq!(got, if both { vec!["first", "mine", "theirs"] } else { vec!["mine", "theirs"] }, "keep both: {both}");
            }
        }
    }

    // it asks in its row, holds up none of the others, and does as answered
    #[test]
    fn a_name_that_is_taken_asks_and_holds_up_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let dir = tmp.path().join("from");
        std::fs::create_dir(&dir).unwrap();
        let file = |n: &str, b: &str| { std::fs::write(dir.join(n), b).unwrap(); dir.join(n) };
        for n in ["a.txt", "b.txt", "c.txt"] { d.with_client_mut(|c| c.put(n, b"old").map(|_| ()).map_err(|e| e.to_string())).unwrap(); }
        d.upload(vec![file("a.txt", "new a"), file("b.txt", "new b"), file("c.txt", "new c"), file("d.txt", "d")], "").unwrap();
        let u = quiet(&d);
        assert_eq!((u["asks"].as_u64(), u["done"].as_u64()), (Some(3), Some(1)), "{u}");
        assert_eq!((text(&d, "a.txt").as_deref(), text(&d, "d.txt").as_deref()), (Some("old"), Some("d")));
        let id = |u: &Value, n: &str| u["items"].as_array().unwrap().iter().find(|i| i["name"] == n).unwrap()["id"].as_u64();
        d.upload_answer(id(&u, "a.txt"), How::Both).unwrap();
        d.upload_answer(id(&u, "b.txt"), How::Version).unwrap();
        d.upload_answer(id(&u, "c.txt"), How::Skip).unwrap();
        let u = quiet(&d);
        assert_eq!(u["items"], json!([]));
        let got: Vec<_> = ["a.txt", "a (2).txt", "b.txt", "c.txt"].iter().map(|n| text(&d, n).unwrap()).collect();
        assert_eq!(got, ["old", "new a", "new b", "old"]);
        assert_eq!(d.with_client(|c| Ok(c.versions_of("b.txt").len())).unwrap(), 2, "the version before is kept");
    }

    // one that cannot be read says so, and the rest go in; tried again, it goes in
    #[test]
    fn one_that_fails_leaves_the_rest_and_can_be_tried_again() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let gone = tmp.path().join("gone.txt");
        std::fs::write(tmp.path().join("ok.txt"), "ok").unwrap();
        d.upload(vec![gone.clone(), tmp.path().join("ok.txt")], "").unwrap();
        let u = quiet(&d);
        assert_eq!(u["items"][0]["state"], "failed");
        assert_eq!(text(&d, "ok.txt").as_deref(), Some("ok"));
        std::fs::write(&gone, "here").unwrap();
        d.upload_retry(u["items"][0]["id"].as_u64().unwrap()).unwrap();
        quiet(&d);
        assert_eq!(text(&d, "gone.txt").as_deref(), Some("here"));
    }

    // no room: said once, the first and all after it wait, and with room
    // again all of them go in. One larger than the room left is not begun
    // unless the person goes on with it
    #[test]
    fn with_no_room_the_queue_waits_and_goes_on_when_there_is_some() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let limit = |l: Option<u64>| d.with_client_mut(|c| { c.limit = l; Ok(()) }).unwrap();
        let names = ["a.bin", "b.bin", "c.bin"];
        for (i, n) in names.iter().enumerate() { std::fs::write(tmp.path().join(n), vec![i as u8; 5000]).unwrap(); }
        limit(Some(1));
        d.upload(names.iter().map(|n| tmp.path().join(n)).collect(), "").unwrap();
        until("it says so", || d.uploads().unwrap()["full"] == json!({ "of": "account" }));
        let u = d.uploads().unwrap();
        assert_eq!((&u["paused"], u["items"].as_array().unwrap().len()), (&json!(true), 3), "{u}");
        assert!(u["items"].as_array().unwrap().iter().all(|i| i["state"] != "failed"), "{u}");
        limit(None);
        let u = d.upload_pause(false).unwrap();
        assert_eq!((&u["full"], &u["paused"]), (&Value::Null, &json!(false)));
        assert_eq!(quiet(&d)["items"], json!([]));
        assert_eq!(d.uploads().unwrap()["done"], 3);
        // far larger than this disk, though it takes no room itself
        let film = tmp.path().join("film.mkv");
        let size = 8u64 << 40;
        if File::create(&film).unwrap().set_len(size).is_err() { return; }
        d.upload(vec![film], "").unwrap();
        until("it says so", || !d.uploads().unwrap()["full"].is_null());
        let full = d.uploads().unwrap()["full"].clone();
        assert_eq!((&full["of"], &full["name"], full["need"].as_u64()), (&json!("disk"), &json!("film.mkv"), Some(size)));
        assert!(full["free"].as_u64().unwrap() < size);
        d.upload_pause(false).unwrap();
        until("gone on with", || d.uploads().unwrap()["items"][0]["sent"].as_u64() > Some(0));
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
    }

    // more than a read ahead (64 MB), none of it alike
    fn film(at: &Path) -> Vec<u8> {
        let mut bytes = vec![0u8; 80 << 20];
        blake3::Hasher::new().finalize_xof().fill(&mut bytes);
        std::fs::write(at, &bytes).unwrap();
        bytes
    }

    // stopped, or failed and then taken off the list: what came in of it is
    // let go of by itself, and what was there before stays
    #[test]
    fn what_a_stopped_upload_left_goes_by_itself() {
        for failed in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
            d.save_file("keep.txt", &vec![7; 100_000]).unwrap();
            let at = tmp.path().join("film.mkv");
            film(&at);
            let kept = || d.read_copy().unwrap().kept_bytes();
            let before = kept();
            // its last steps wait, so that it is stopped with parts in
            let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let (h, limit) = (hold.clone(), before + (30 << 20));
            *d.in_step.lock().unwrap() = Some(Box::new(move |c| {
                if failed { c.limit = Some(limit); return; }
                while c.kept_bytes() > limit && h.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); }
            }));
            d.upload(vec![at], "").unwrap();
            until("parts are in", || kept() > before + (16 << 20) && (!failed || !d.uploads().unwrap()["full"].is_null()));
            let began = Instant::now();
            d.upload_stop(None).unwrap();
            assert!(began.elapsed() < Duration::from_secs(1), "Stop waits for nothing");
            hold.store(false, std::sync::atomic::Ordering::SeqCst);
            until("ended", || queue(&d, |q| !q.running && q.given_up.is_empty()).unwrap());
            *d.in_step.lock().unwrap() = None;
            assert!(d.read_copy().unwrap().parts_due(), "failed {failed}");
            // as the syncs of both go on: all comes free but the bundle it
            // shares with keep.txt (16 MiB, and the chunk that goes past it)
            d.with_client_mut(|c| { c.limit = None; Ok(()) }).unwrap();
            let full = kept();
            for _ in 0..4 {
                d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
                d.let_go_soon();
                d.let_go_parts();
                b.sync().unwrap();
            }
            assert!(kept() < full && kept() < before + (20 << 20), "failed {failed}: {before}, {full}, now {}", kept());
            assert_eq!(d.get_file("keep.txt").unwrap(), vec![7; 100_000]);
            assert!(d.get_file("film.mkv").is_err());
        }
    }

    // another device's cleanup marks every part while it comes in, and then
    // takes them: it goes in all the same, and nobody presses anything
    #[test]
    fn a_part_cleaned_up_meanwhile_is_read_again_by_itself() {
        for taken in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = opened(tmp.path());
            let at = tmp.path().join("film.mkv");
            let bytes = film(&at);
            let mut left = 1;
            *d.in_step.lock().unwrap() = Some(Box::new(move |c| {
                if left == 0 || c.kept_bytes() < 60 << 20 { return; }
                left -= 1;
                let all: Vec<_> = c.cat.bundles.keys().copied().collect();
                for id in all {
                    if taken { c.cat.bundles.remove(&id); c.cat.chunks.retain(|_, l| l.bundle != id); } else { c.cat.condemned.entry(id).or_default(); }
                }
            }));
            d.upload(vec![at], "").unwrap();
            assert_eq!(quiet(&d)["items"], json!([]), "taken {taken}");
            *d.in_step.lock().unwrap() = None;
            assert!(d.get_file("film.mkv").unwrap() == bytes);
        }
    }

    // written to while it is read: not some of the old and some of the new
    #[test]
    fn a_file_that_changes_while_it_is_read_does_not_go_in() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let at = tmp.path().join("log.bin");
        std::fs::write(&at, vec![1u8; 6 << 20]).unwrap();
        // opened, and held before it is read
        queue(&d, |q| q.paused = true).unwrap();
        queue(&d, |q| q.put(Source::Path(at.clone()), "log.bin".into(), 6 << 20)).unwrap();
        d.uploads_go().unwrap();
        until("opened", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        std::thread::sleep(Duration::from_millis(300));
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&at).unwrap(), b"more").unwrap();
        d.upload_pause(false).unwrap();
        let u = quiet(&d);
        assert_eq!((&u["items"][0]["state"], &u["items"][0]["why"]), (&json!("failed"), &json!("changed while it was read")), "{u}");
        assert!(d.read_copy().unwrap().get("log.bin").is_err());
        d.upload_retry(u["items"][0]["id"].as_u64().unwrap()).unwrap();
        assert_eq!(quiet(&d)["items"], json!([]));
        assert_eq!(d.read_copy().unwrap().get("log.bin").unwrap().len(), (6 << 20) + 4);
    }

    // a sync holds the storage: what is dropped is taken at once, shown, and
    // goes in when it lets go; a lock ends the rest and forgets the names
    #[test]
    fn uploads_wait_for_a_sync_and_end_at_a_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        std::fs::write(tmp.path().join("a.txt"), "a").unwrap();
        let (out, is_out) = std::sync::mpsc::channel();
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        let syncing = { let d = d.clone(); std::thread::spawn(move || d.with_client_away(|_| { out.send(()).unwrap(); may_go.recv().unwrap(); })) };
        is_out.recv().unwrap();
        let t = Instant::now();
        d.upload_dropped(vec![tmp.path().join("a.txt")]);
        d.upload_take_dropped("").unwrap();
        assert!(t.elapsed() < Duration::from_secs(1), "waited for the sync");
        std::thread::sleep(Duration::from_millis(500));
        let u = d.uploads().unwrap();
        assert_eq!((&u["active"], &u["items"][0]["state"]), (&json!(true), &json!("sending")), "{u}");
        go.send(()).unwrap();
        syncing.join().unwrap();
        quiet(&d);
        assert_eq!(text(&d, "a.txt").as_deref(), Some("a"));
        // paused and locked: nothing goes in, nothing is known after
        d.upload_pause(true).unwrap();
        std::fs::write(tmp.path().join("b.txt"), "b").unwrap();
        queue(&d, |q| { q.put(Source::Path(tmp.path().join("b.txt")), "b.txt".into(), 1); q.paused = true; }).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.lock(Why::Asked);
        assert!(d.uploads().is_err());
        d.unlock(PIN).unwrap();
        // how far they were is said once, and no name
        let u = d.uploads().unwrap();
        assert_eq!((&u["items"], &u["cut"]), (&json!([]), &json!({ "done": 1, "count": 2, "whole": true })));
        assert!(d.uploads().unwrap().get("cut").is_none());
        assert!(text(&d, "b.txt").is_none());
    }

    /// Where the look through a folder is held: with a file found and one
    /// more seen, which is not in the queue yet
    #[derive(Default, PartialEq)]
    pub(super) enum Held {
        #[default]
        No,
        Asked,
        Here,
    }

    pub(super) fn hold(s: &Sitting) {
        let here = |q: &mut Queue| {
            if q.held == Held::Asked && !q.items.is_empty() { q.held = Held::Here; }
            q.held == Held::Here
        };
        while s.memory(here) == Some(true) { std::thread::sleep(Duration::from_millis(1)); }
    }

    // a folder of 150 with 60 files in each
    fn many(at: &Path) -> PathBuf {
        let from = at.join("many");
        for i in 0..150 {
            std::fs::create_dir_all(from.join(format!("{i:03}"))).unwrap();
            for n in 0..60 { std::fs::write(from.join(format!("{i:03}/{n}")), "").unwrap(); }
        }
        from
    }

    fn of_many(d: &Device) -> u64 {
        crate::device::persons_files(&d.read_copy().unwrap()).iter().filter(|l| l.name.starts_with("many/")).count() as u64
    }

    // stopped while a folder is still being looked through: nothing more of it
    // comes, and the same folder given again comes whole. Each time Stop falls
    // between a file being seen and its being put in the queue
    #[test]
    fn a_folder_stopped_while_it_is_read_does_not_come_and_comes_whole_when_given_again() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let from = many(tmp.path());
        let held = |to: Held| queue(&d, |q| q.held = to).unwrap();
        let stopped_in_the_look = || {
            held(Held::Asked);
            d.upload(vec![from.clone()], "").unwrap();
            until("it is held in the look", || queue(&d, |q| q.held == Held::Here).unwrap());
            let u = d.upload_stop(None).unwrap();
            assert_eq!((&u["active"], &u["count"], &u["items"]), (&json!(false), &json!(0), &json!([])), "{u}");
        };
        stopped_in_the_look();
        held(Held::No);
        until("ended", || queue(&d, |q| !q.running).unwrap());
        let u = d.uploads().unwrap();
        assert_eq!((&u["count"], &u["done"], &u["items"]), (&json!(0), &json!(0), &json!([])), "more of it came after Stop: {u}");
        assert_eq!(of_many(&d), 0);
        // stopped and given again at once, before the first look has noticed
        stopped_in_the_look();
        d.upload(vec![from.clone()], "").unwrap();
        d.upload_pause(true).unwrap();
        held(Held::No);
        until("all of it is found", || queue(&d, |q| q.roots.is_empty()).unwrap());
        assert_eq!(queue(&d, |q| q.count).unwrap(), 150 * 60);
        d.upload_stop(None).unwrap();
    }

    // stopped once some of a folder is in: those stay and are what is counted,
    // and none comes after but the one that was being stored
    #[test]
    fn a_folder_stopped_once_some_of_it_is_in_counts_those() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        d.upload(vec![many(tmp.path())], "").unwrap();
        until("some are in", || queue(&d, |q| q.done >= 3).unwrap());
        let at_stop = d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        let u = d.uploads().unwrap();
        assert_eq!((&u["count"], &u["done"], &u["items"]), (&at_stop["done"], &at_stop["done"], &json!([])), "more of it came after Stop: {u}");
        let (there, said) = (of_many(&d), u["done"].as_u64().unwrap());
        assert!(said >= 3 && (said..=said + 1).contains(&there), "{there} are there: {u}");
    }

    #[test]
    fn stopped_what_is_in_stays_and_the_rest_does_not_come() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        for n in ["one", "two"] { std::fs::write(tmp.path().join(n), n).unwrap(); }
        d.upload(vec![tmp.path().join("one")], "").unwrap();
        quiet(&d);
        queue(&d, |q| q.paused = true).unwrap();
        queue(&d, |q| q.put(Source::Path(tmp.path().join("two")), "two".into(), 3)).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        assert_eq!((text(&d, "one").as_deref(), text(&d, "two")), (Some("one"), None));
    }
}
