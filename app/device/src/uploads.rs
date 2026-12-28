//! Files being added to Files (docs/design/files.md, Uploads): a queue in the
//! device's memory of one sitting, and in a sealed list on its disk for the
//! next one (uploads_list.rs), taken in one after another behind the
//! window, each step by step (`take_file`), so nothing else waits for it. A
//! name already there is asked about in its row and holds up nothing else.
//! The paths come from the system's own dialog or a drop, never from the page.
use crate::device::Device;
use crate::files::{free, make, names_taken};
use crate::sitting::{OfSitting, Sitting};
use crate::uploads_list::{self as list, Note, Out};
use commonty_storage::client::ALLOWANCE_FULL;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What to do with a file whose name is taken
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// a phone's picker gave them before the app ended: they are gone
    Lost,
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
    // told that it is larger than the room left: gone on with, it is tried
    told: bool,
    // from the list on the disk: it may be in already, under this name if
    // it was to go beside another
    again: Option<Option<String>>,
}

/// Said of one that is no longer where it was picked
const GONE: &str = "It is no longer on this computer";
const PICK_AGAIN: &str = "Not saved before Commonty closed: pick it again";

fn said(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound { GONE.into() } else { e.to_string() }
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
    // whether the list on the disk was read in
    read: bool,
    // it cannot be read now: nothing is written over it in this sitting, and
    // the uploads go in all the same
    unlisted: bool,
    // what it is not told of yet
    notes: Vec<Note>,
    // roots from the list on the disk, looked through again: the names each
    // gave before
    seen: BTreeMap<u64, BTreeSet<String>>,
    // what stayed out, until the person has seen it
    out: BTreeMap<String, Out>,
    // since the queue was last empty
    count: u64,
    done: u64,
    total: u64,
    sent: u64,
    pace: VecDeque<(Instant, u64)>,
    dropped: Vec<PathBuf>,
    /// a test holds the look through a folder between two of its files
    #[cfg(all(test, unix))]
    held: tests::Held,
    /// a test: none begins; or it pauses once so many are in
    #[cfg(test)]
    stay: bool,
    #[cfg(test)]
    halt: Option<u64>,
}

impl OfSitting for Queue {
    const APP: &'static str = "files";
}

/// The rows told of at once: those under way and those that ask come first
const TOLD: usize = 300;
/// And the names of what stayed out
const NAMED: usize = 100;

impl Queue {
    fn put(&mut self, source: Source, name: String, size: u64, root: Option<u64>) {
        self.next += 1;
        self.count += 1;
        self.total += size;
        let at = if let Source::Path(p) = &source { Some(p.clone().into_os_string()) } else { None };
        self.notes.push(Note::File { id: self.next, root, at, name: name.clone(), size });
        self.items.push_back(Item { id: self.next, source, name, size, sent: 0, state: State::Waiting, how: None, told: false, again: None });
    }

    /// As the list on the disk has it
    fn from_list(notes: Vec<Note>) -> Queue {
        let mut q = Queue::default();
        // by number: a list of very many is gone through once
        let mut items: BTreeMap<u64, Item> = BTreeMap::new();
        for n in notes {
            match n {
                Note::Root { n, at, name } => {
                    q.next = q.next.max(n);
                    q.seen.insert(n, BTreeSet::new());
                    q.roots.push((n, at.into(), name));
                }
                Note::Looked { n } => {
                    q.roots.retain(|r| r.0 != n);
                    q.seen.remove(&n);
                }
                Note::File { id, root, at, name, size } => {
                    q.next = q.next.max(id);
                    if let Some(r) = root.filter(|r| q.roots.iter().any(|x| x.0 == *r)) {
                        q.seen.entry(r).or_default().insert(name.clone());
                    }
                    let source = at.map_or(Source::Lost, |p| Source::Path(p.into()));
                    items.insert(id, Item { id, source, name, size, sent: 0, state: State::Waiting, how: None, told: false, again: Some(None) });
                }
                Note::Answered { id, how } => {
                    if let Some(i) = items.get_mut(&id) { i.how = Some(how); }
                }
                Note::As { id, name } => {
                    if let Some(i) = items.get_mut(&id) { i.again = Some(Some(name)); }
                }
                Note::In { id } => {
                    if let Some(i) = items.remove(&id) { (q.done, q.sent) = (q.done + 1, q.sent + i.size); }
                }
                Note::Off { id } => drop(items.remove(&id)),
                Note::Paused(on) => q.paused = on,
                Note::Out { name, what } => drop(q.out.insert(name, what)),
                Note::Seen => q.out.clear(),
                Note::Counts { done, sent } => (q.done, q.sent) = (done, sent),
                Note::Stopped => {
                    items.clear();
                    q.roots.clear();
                    q.seen.clear();
                    q.paused = false;
                }
            }
        }
        q.items = items.into_values().collect();
        q.count = q.done + q.items.len() as u64;
        q.total = q.sent + q.items.iter().map(|i| i.size).sum::<u64>();
        q.paused &= q.active();
        q
    }

    /// All that is left of it, for the list on the disk
    fn for_list(&self) -> Vec<Note> {
        let mut all: Vec<Note> = self.out.iter().map(|(name, what)| Note::Out { name: name.clone(), what: *what }).collect();
        if self.items.is_empty() && self.roots.is_empty() {
            return all;
        }
        all.push(Note::Counts { done: self.done, sent: self.sent });
        all.push(Note::Paused(self.paused && self.full.is_none()));
        all.extend(self.roots.iter().map(|(n, at, name)| Note::Root { n: *n, at: at.clone().into(), name: name.clone() }));
        let root = |name: &str| self.seen.iter().find(|(_, s)| s.contains(name)).map(|(n, _)| *n);
        for i in &self.items {
            let at = if let Source::Path(p) = &i.source { Some(p.clone().into_os_string()) } else { None };
            all.push(Note::File { id: i.id, root: root(&i.name), at, name: i.name.clone(), size: i.size });
            all.extend(i.how.map(|how| Note::Answered { id: i.id, how }));
            all.extend(i.again.clone().flatten().map(|name| Note::As { id: i.id, name }));
        }
        all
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
            self.notes.extend([Note::Counts { done: 0, sent: 0 }, Note::Paused(false)]);
        }
    }

    fn drop_item(&mut self, id: u64) {
        if let Some(at) = self.items.iter().position(|i| i.id == id) {
            if let Some(i) = self.items.remove(at) {
                self.notes.push(Note::Off { id });
                self.count -= 1;
                self.total = self.total.saturating_sub(i.size);
            }
        }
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
            "out": (!self.out.is_empty() && !self.active()).then(|| json!({ "count": self.out.len(), "names": self.out.iter().take(NAMED).map(|(name, what)| json!({ "name": name, "what": what })).collect::<Vec<_>>() })),
            "asks": self.items.iter().filter(|i| i.state == State::Exists).count(), "items": items })
    }
}

fn queue<R>(d: &Device, f: impl FnOnce(&mut Queue) -> R) -> Result<R, String> {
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

// everything in the folder `at`, under `name`: a link in it stays out and is
// named, and a folder with nothing to go in is a folder of its own. Once `root` is stopped
// nothing more of it is put in the queue
fn look_into(s: &Sitting, root: u64, at: &Path, name: &str) {
    let put = |at: &Path, name: &str, size: u64, state: State| {
        s.memory(|q: &mut Queue| {
            // one it gave before the app ended is in, or in the queue
            if q.roots.iter().any(|r| r.0 == root) && !q.seen.get(&root).is_some_and(|s| s.contains(name)) {
                q.put(Source::Path(at.into()), name.into(), size, Some(root));
                let before = q.seen.contains_key(&root);
                if let Some(i) = q.items.back_mut() { (i.state, i.again) = (state, before.then_some(None)); }
            }
        });
        if s.memory(|q: &mut Queue| q.notes.len() >= 500) == Some(true) { s.device().uploads_write(); }
    };
    let out = |name: &str, what: Out| {
        s.memory(|q: &mut Queue| {
            if q.roots.iter().any(|r| r.0 == root) {
                q.notes.push(Note::Out { name: name.into(), what });
                q.out.insert(name.into(), what);
            }
        });
    };
    // the one picked may itself be a link
    let mut left = vec![(at.to_path_buf(), name.to_string(), true)];
    while let Some((at, name, picked)) = left.pop() {
        if s.memory(|q: &mut Queue| q.roots.iter().any(|r| r.0 == root)) != Some(true) {
            return;
        }
        let fail = |why: std::io::Error| put(&at, &name, 0, State::Failed(said(why)));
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
            // a folder that holds nothing that goes in is an entry of its own (files.rs, ARRANGES)
            if !inside.iter().any(|e| e.file_type().is_ok_and(|t| t.is_file() || t.is_dir())) {
                if s.device().arranges() {
                    let made = s.device().by("files").with_client_mut_bg(|c| make(c, &format!("{name}/")));
                    made.unwrap_or_else(|e| fail(std::io::Error::other(e)));
                } else {
                    out(&name, Out::Empty);
                }
            }
            left.extend(inside.into_iter().map(|e| (e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), false)));
        } else {
            out(&name, if meta.is_symlink() { Out::Link } else { Out::Other });
        }
    }
}

// one file: whether it is in, or asks
fn take(s: &Sitting, id: u64, source: &Source, name: &str, how: Option<How>, taken: &mut Taken) -> Result<bool, Not> {
    let d = s.device();
    let there = taken.has(d, name)?;
    // taken up again after the app ended: it may have come in just before that
    if let (Some(as_name), Source::Path(p)) = (s.memory(|q: &mut Queue| q.items.iter().find(|i| i.id == id).and_then(|i| i.again.clone())).flatten(), source) {
        if is_in(d, as_name.as_deref().unwrap_or(name), p) {
            return Ok(true);
        }
    }
    let to = match how {
        Some(How::Both) => free(name, &taken.names),
        Some(How::Version) => name.to_string(),
        _ if there => return Ok(false),
        _ => name.to_string(),
    };
    let mut file = None;
    let from: Box<dyn Read> = match source {
        Source::Path(p) => {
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
        Source::Lost => return Err(Not::Failed(PICK_AGAIN.into())),
    };
    if how == Some(How::Both) {
        s.memory(|q: &mut Queue| q.notes.push(Note::As { id, name: to.clone() }));
        d.uploads_write();
    }
    // at the place it has, or the one it is given
    let at = d.place(&*d.read_copy()?, &to)?;
    let (by, from) = (d.by("files"), &mut Counted { from, file, sitting: s, id });
    let refused = d.refused_for_room();
    // the names were read before the sync this may wait for: one that comes
    // in with it is not the one a new version was asked for
    let done = if how == Some(How::Version) { by.take_file(&at, from) } else { by.take_new_file(&at, from) };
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

// whether the person has a file of this name with the very bytes of the one at `p`
fn is_in(d: &Device, name: &str, p: &Path) -> bool {
    let same = || -> Option<bool> {
        let c = d.read_copy().ok()?;
        let at = crate::device::persons_file(&c, name).ok()?;
        let mut f = File::open(p).ok()?;
        if c.resolve(&at).ok()?.size != f.metadata().ok()?.len() {
            return Some(false);
        }
        let mut there = c.reader(&at).ok()?;
        let (mut a, mut b) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        loop {
            let n = there.read(&mut a).ok()?;
            if n == 0 {
                return Some(f.read(&mut b).ok()? == 0);
            }
            f.read_exact(&mut b[..n]).ok()?;
            if a[..n] != b[..n] {
                return Some(false);
            }
        }
    };
    same() == Some(true)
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
    let mut told = Instant::now();
    loop {
        // the first of what is left; none: the next `go` begins again
        let root = s.memory(|q: &mut Queue| q.roots.first().cloned()).flatten();
        if let Some((n, at, name)) = root {
            look_into(s, n, &at, &name);
            s.memory(|q: &mut Queue| {
                q.roots.retain(|r| r.0 != n);
                q.seen.remove(&n);
                q.notes.push(Note::Looked { n });
            });
            s.device().uploads_write();
            continue;
        }
        #[cfg(test)]
        if s.memory(|q: &mut Queue| q.stay) == Some(true) {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let next = s.memory(|q: &mut Queue| {
            let i = q.items.iter_mut().find(|i| i.state == State::Waiting);
            let next = i.map(|i| {
                i.state = State::Sending;
                i.sent = 0;
                (i.id, i.source.clone(), i.name.clone(), i.how)
            });
            q.running = next.is_some() || !q.roots.is_empty();
            (next, q.running)
        });
        let (id, source, name, how) = match next {
            Some((Some(next), _)) => next,
            Some((None, true)) => continue,
            _ => {
                s.device().uploads_write();
                return;
            }
        };
        let did = take(s, id, &source, &name, how, &mut taken);
        s.memory(|q: &mut Queue| {
            let Some(at) = q.items.iter().position(|i| i.id == id) else { return };
            match did {
                Ok(true) => {
                    q.done += 1;
                    q.sent += q.items[at].size;
                    q.items.remove(at);
                    q.notes.push(Note::In { id });
                    #[cfg(test)]
                    if q.halt == Some(q.done) { q.paused = true; }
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
        // what is in and not in the list is looked for (`is_in`): a few times
        // a second is enough, and costs small files nothing
        if told.elapsed() > Duration::from_millis(250) {
            s.device().uploads_write();
            told = Instant::now();
        }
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

    /// The queue as it is, with what the list on the disk has of the last
    /// sitting: every way to it but the queue's own work begins here
    fn uploads_queue<R>(&self, f: impl FnOnce(&mut Queue) -> R) -> Result<R, String> {
        if !queue(self, |q| q.read)? {
            let _one = self.uploads_list.lock().unwrap_or_else(|e| e.into_inner());
            if !queue(self, |q| q.read)? {
                let key = self.read_copy()?.device_key();
                let had = match list::read(&self.dir, key.as_ref()) {
                    Ok(notes) => {
                        let had = Queue::from_list(notes);
                        // its end may have been cut off: nothing is added after that
                        let done = list::write(&self.dir, &key.seal_public(), &had.for_list());
                        if let Err(e) = &done { eprintln!("the uploads' list: {e}"); }
                        Ok(Queue { unlisted: done.is_err(), ..had })
                    }
                    Err(e) => Err(e),
                };
                let had = had.unwrap_or_else(|e| {
                    eprintln!("the uploads' list: {e}");
                    Queue { unlisted: true, ..Queue::default() }
                });
                queue(self, |q| {
                    let dropped = std::mem::take(&mut q.dropped);
                    *q = Queue { read: true, dropped, ..had };
                })?;
            }
        }
        queue(self, f)
    }

    /// The same, for what changes it: on the disk when this returns
    fn uploads_change<R>(&self, f: impl FnOnce(&mut Queue) -> R) -> Result<R, String> {
        let r = self.uploads_queue(f)?;
        self.uploads_write();
        Ok(r)
    }

    /// The list on the disk told of what is new. With no room there it is
    /// told later, and holds nothing up
    fn uploads_write(&self) {
        let _one = self.uploads_list.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(key) = self.read_copy().map(|c| c.device_key().seal_public()) else { return };
        let Ok(Some((mut notes, none))) = queue(self, |q| (q.read && !q.unlisted).then(|| (std::mem::take(&mut q.notes), q.items.is_empty() && q.roots.is_empty() && q.out.is_empty()))) else { return };
        if notes.is_empty() {
            return;
        }
        let done = if none { list::write(&self.dir, &key, &[]) } else { list::add(&self.dir, &key, &notes) };
        if let Err(e) = done {
            eprintln!("the uploads' list: {e}");
            let _ = queue(self, |q| {
                notes.append(&mut q.notes);
                q.notes = notes;
            });
        }
    }

    /// Unlocked: what was left goes on, by itself
    pub(crate) fn uploads_go_on(&self) {
        if !self.dir.join(list::LIST).exists() {
            return;
        }
        self.behind("files", |s| {
            let d = s.device();
            if d.uploads_queue(|q| q.active()) == Ok(true) {
                if let Err(e) = d.uploads_go() { eprintln!("uploads: {e}"); }
            }
        });
    }

    /// What is on its way, for the screen
    pub fn uploads(&self) -> Result<Value, String> {
        let mut u = self.uploads_queue(Queue::view)?;
        u["down"] = self.downloads()?;
        Ok(u)
    }

    /// Files and folders of this computer, picked or dropped by the person,
    /// into the folder `to` ("" the top)
    pub fn upload(&self, paths: Vec<PathBuf>, to: &str) -> Result<Value, String> {
        own(self)?;
        self.uploads_change(|q| {
            q.fresh();
            for p in paths {
                if let Some(name) = p.file_name() {
                    let name = join(to, &name.to_string_lossy());
                    q.next += 1;
                    q.notes.push(Note::Root { n: q.next, at: p.clone().into(), name: name.clone() });
                    q.roots.push((q.next, p, name));
                }
            }
        })?;
        self.uploads_go()
    }

    /// The same for files a phone's picker gave
    pub fn upload_bytes(&self, files: Vec<(String, Vec<u8>)>, to: &str) -> Result<Value, String> {
        own(self)?;
        self.uploads_change(|q| {
            q.fresh();
            for (name, bytes) in files {
                let size = bytes.len() as u64;
                q.put(Source::Bytes(std::sync::Arc::new(bytes)), join(to, &name.replace('/', "-")), size, None);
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
        self.uploads_change(|q| {
            let of: Vec<u64> = q.items.iter().filter(|i| i.state == State::Exists && id.is_none_or(|id| id == i.id)).map(|i| i.id).collect();
            for id in of {
                match (how, q.items.iter_mut().find(|i| i.id == id)) {
                    (How::Skip, _) => q.drop_item(id),
                    (how, Some(i)) => {
                        (i.how, i.state) = (Some(how), State::Waiting);
                        q.notes.push(Note::Answered { id, how });
                    }
                    _ => {}
                }
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_retry(&self, id: u64) -> Result<Value, String> {
        self.uploads_queue(|q| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == id && matches!(i.state, State::Failed(_))) {
                i.state = State::Waiting;
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_pause(&self, on: bool) -> Result<Value, String> {
        self.uploads_change(|q| {
            (q.paused, q.full) = (on, None);
            q.notes.push(Note::Paused(on));
        })?;
        self.uploads()
    }

    /// One not added after all, or everything not in yet; what is in stays
    pub fn upload_stop(&self, id: Option<u64>) -> Result<Value, String> {
        self.uploads_change(|q| match id {
            Some(id) => q.drop_item(id),
            None => {
                q.items.clear();
                q.roots.clear();
                q.seen.clear();
                q.notes.push(Note::Stopped);
                q.count = q.done;
                q.total = q.sent;
                (q.paused, q.full) = (false, None);
            }
        })?;
        self.uploads()
    }
}

impl Device {
    /// The person has seen what stayed out
    pub fn upload_seen(&self) -> Result<Value, String> {
        self.uploads_change(|q| {
            q.out.clear();
            q.notes.push(Note::Seen);
        })?;
        self.uploads()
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
    use crate::uploads_list::LIST;
    use crate::device::tests::{device, old_device};
    use commonty_app_core::lock::Why;
    use std::sync::Arc;

    const PIN: Option<&str> = Some("654321");

    fn opened(dir: &Path) -> Arc<Device> {
        old_device(dir);
        let d = Arc::new(device(dir));
        d.unlock(PIN).unwrap();
        // the list on the disk read in, before a test sets up the queue
        d.uploads().unwrap();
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

    // written to while it is read: not some of the old and some of the new
    #[test]
    fn a_file_that_changes_while_it_is_read_does_not_go_in() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let at = tmp.path().join("log.bin");
        std::fs::write(&at, vec![1u8; 6 << 20]).unwrap();
        // opened, and held before it is read
        queue(&d, |q| q.paused = true).unwrap();
        queue(&d, |q| q.put(Source::Path(at.clone()), "log.bin".into(), 6 << 20, None)).unwrap();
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
        // paused and locked: nothing goes in and nothing is told; after the
        // unlock it is still paused, and goes on when it is let go on
        std::fs::write(tmp.path().join("b.txt"), "b").unwrap();
        paused(&d, vec![tmp.path().join("b.txt")], "");
        d.lock(Why::Asked);
        assert!(d.uploads().is_err());
        d.unlock(PIN).unwrap();
        let u = d.uploads().unwrap();
        assert_eq!((&u["paused"], &u["items"][0]["name"]), (&json!(true), &json!("b.txt")), "{u}");
        assert!(text(&d, "b.txt").is_none());
        d.upload_pause(false).unwrap();
        quiet(&d);
        assert_eq!(text(&d, "b.txt").as_deref(), Some("b"));
    }

    // given, and paused before any of it is in
    fn paused(d: &Device, paths: Vec<PathBuf>, to: &str) {
        d.uploads().unwrap();
        queue(d, |q| q.items.is_empty() && { q.stay = true; true }).unwrap();
        d.upload(paths, to).unwrap();
        until("looked through", || queue(d, |q| q.roots.is_empty()).unwrap());
        d.upload_pause(true).unwrap();
        queue(d, |q| q.stay = false).unwrap();
        until("begun", || queue(d, |q| q.items.iter().all(|i| i.state != State::Waiting) || q.items.iter().any(|i| i.state == State::Sending)).unwrap());
    }

    // the app killed or the power gone now: what is on the disk, opened again
    fn after_a_crash(at: &Path, n: &mut u32) -> Arc<Device> {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() { copy(&e.path(), &to.join(e.file_name())); } else if e.file_type().unwrap().is_file() { std::fs::copy(e.path(), to.join(e.file_name())).unwrap(); }
            }
        }
        *n += 1;
        let to = at.with_file_name(format!("crash{n}"));
        copy(at, &to);
        let d = Arc::new(device(&to));
        d.unlock(PIN).unwrap();
        d
    }

    fn all_of(d: &Device, under: &str) -> Vec<String> {
        crate::device::persons_files(&d.read_copy().unwrap()).into_iter().map(|l| l.name).filter(|n| n.starts_with(under)).collect()
    }

    fn a_folder(at: &Path, files: usize) -> PathBuf {
        for i in 0..files {
            let f = at.join(format!("trip/{}/{i:03}.txt", i % 3));
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, format!("text {i}")).unwrap();
        }
        at.join("trip")
    }

    // The app killed after any number of the files: the next unlock goes on
    // by itself, all are in, each once, and none is asked about; what is no
    // longer on the computer is named, and comes when it is there again
    #[test]
    fn a_folder_goes_on_after_the_app_was_killed_in_the_middle() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        let from = a_folder(tmp.path(), 24);
        let whole: Vec<String> = { let mut n: Vec<_> = (0..24).map(|i| format!("In/trip/{}/{i:03}.txt", i % 3)).collect(); n.sort(); n };
        paused(&d, vec![from.clone()], "In");
        let mut crashes = 0;
        for stop in [0, 1, 7, 20] {
            // let on until so many are in
            if stop > 0 {
                queue(&d, |q| q.halt = Some(stop)).unwrap();
                d.upload_pause(false).unwrap();
                until("so many are in", || d.uploads().unwrap()["done"].as_u64() == Some(stop));
            }
            let there = all_of(&d, "In/").len();
            let gone = from.join("2/023.txt");
            let last = d.uploads().unwrap()["items"].as_array().unwrap().iter().any(|i| i["name"] == "In/trip/2/023.txt");
            for missing in [false, true] {
                if missing { if !last { continue; } std::fs::remove_file(&gone).unwrap(); }
                let b = after_a_crash(&at, &mut crashes);
                if stop == 0 { b.upload_pause(false).unwrap(); }
                until("it goes on by itself", || b.uploads().unwrap()["active"] == false && all_of(&b, "In/").len() >= 23);
                let u = b.uploads().unwrap();
                assert_eq!((u["count"].as_u64(), u["asks"].as_u64()), (Some(24), Some(0)), "{stop}, {there} in: {u}");
                if !missing {
                    assert_eq!((all_of(&b, "In/"), &u["items"]), (whole.clone(), &json!([])), "{stop}, {there} in");
                } else {
                    assert_eq!((&u["items"][0]["name"], &u["items"][0]["why"], u["items"].as_array().unwrap().len()), (&json!("In/trip/2/023.txt"), &json!(GONE), 1), "{u}");
                    // and still so after another crash
                    let c = after_a_crash(&b.dir, &mut crashes);
                    until("it is told again", || c.uploads().unwrap()["items"][0]["why"] == GONE);
                    std::fs::write(&gone, "text 23").unwrap();
                    c.upload_retry(c.uploads().unwrap()["items"][0]["id"].as_u64().unwrap()).unwrap();
                    assert_eq!((quiet(&c)["items"].clone(), all_of(&c, "In/")), (json!([]), whole.clone()));
                }
                for (i, n) in whole.iter().enumerate().filter(|(_, n)| !(missing && n.ends_with("023.txt"))) {
                    let _ = i;
                    let k: usize = n[n.len() - 7..n.len() - 4].parse().unwrap();
                    assert_eq!(text(&b, n).unwrap(), format!("text {k}"));
                }
            }
        }
    }

    // A list that cannot be read stays as it is, and one that is damaged is set
    // aside: uploads go in either way
    #[test]
    fn a_list_that_cannot_be_read_is_not_written_over() {
        for (damaged, len) in [(false, 3u32), (true, 3), (true, u32::MAX)] {
            let tmp = tempfile::tempdir().unwrap();
            let at = tmp.path().join("app");
            old_device(&at);
            let bad = [&len.to_le_bytes()[..], b"bad"].concat();
            // a folder at its name cannot be read as a file
            if damaged { std::fs::write(at.join(LIST), &bad).unwrap(); } else { std::fs::create_dir(at.join(LIST)).unwrap(); }
            let d = Arc::new(device(&at));
            d.unlock(PIN).unwrap();
            std::fs::write(tmp.path().join("a.txt"), "a").unwrap();
            d.upload(vec![tmp.path().join("a.txt")], "").unwrap();
            quiet(&d);
            assert_eq!(text(&d, "a.txt").as_deref(), Some("a"));
            if damaged { assert_eq!(std::fs::read(at.join(format!("{LIST}.unreadable-1"))).unwrap(), bad); } else { assert!(at.join(LIST).is_dir()); }
        }
    }

    // Killed while the folder was still being looked through
    #[test]
    fn a_folder_not_looked_through_yet_comes_whole_after_a_crash() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        let from = a_folder(tmp.path(), 40);
        d.uploads().unwrap();
        queue(&d, |q| q.held = Held::Asked).unwrap();
        d.upload(vec![from], "In").unwrap();
        until("held", || queue(&d, |q| q.held == Held::Here).unwrap());
        let mut n = 0;
        let b = after_a_crash(&at, &mut n);
        until("all of it", || b.uploads().unwrap()["active"] == false && all_of(&b, "In/").len() == 40);
        assert_eq!(b.uploads().unwrap()["items"], json!([]));
        queue(&d, |q| q.held = Held::No).unwrap();
        quiet(&d);
    }

    // The list on the disk cut off anywhere, as a power cut may leave it:
    // nothing is asked about, nothing is there twice, and what is still in
    // the list goes on
    #[test]
    fn a_list_cut_off_anywhere_puts_nothing_in_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        let from = a_folder(tmp.path(), 12);
        paused(&d, vec![from], "In");
        queue(&d, |q| q.halt = Some(9)).unwrap();
        d.upload_pause(false).unwrap();
        until("nine are in", || d.uploads().unwrap()["done"].as_u64() == Some(9));
        d.uploads_write();
        let list = std::fs::read(at.join(LIST)).unwrap();
        let first = 4 + u32::from_le_bytes(list[..4].try_into().unwrap()) as usize;
        let mut n = 0;
        for cut in (0..=list.len()).step_by((list.len() / 14).max(1)).chain([list.len() - 1]) {
            std::fs::write(at.join(LIST), &list[..cut]).unwrap();
            let b = after_a_crash(&at, &mut n);
            b.upload_pause(false).unwrap();
            quiet(&b);
            let (u, there) = (b.uploads().unwrap(), all_of(&b, "In/"));
            assert_eq!((u["asks"].as_u64(), &u["items"]), (Some(0), &json!([])), "{cut} of {}", list.len());
            assert!(there.iter().all(|t| !t.contains("(2)")) && (there.len() == 12 || cut < first && there.len() == 9), "{cut} of {}: {there:?}", list.len());
            assert!(there.iter().all(|t| b.with_client(|c| Ok(c.versions_of(t).len())).unwrap() == 1), "{cut}");
        }
    }

    // What the person answered stands after a crash, and what they stopped
    // does not come
    #[test]
    fn answers_and_a_stop_stand_after_a_crash() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        let dir = tmp.path().join("from");
        std::fs::create_dir(&dir).unwrap();
        let names = ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"];
        for n in names { d.save_file(n, b"old").unwrap(); std::fs::write(dir.join(n), format!("new {n}")).unwrap(); }
        d.upload(names.map(|n| dir.join(n)).to_vec(), "").unwrap();
        let mut n = 0;
        assert_eq!(quiet(&d)["asks"], 5);
        let b = after_a_crash(&at, &mut n);
        until("it asks again", || b.uploads().unwrap()["asks"] == 5);
        let id = |n: &str| d.uploads().unwrap()["items"].as_array().unwrap().iter().find(|i| i["name"] == n).unwrap()["id"].as_u64();
        d.upload_pause(true).unwrap();
        d.upload_answer(id("a.txt"), How::Both).unwrap();
        d.upload_answer(id("b.txt"), How::Version).unwrap();
        d.upload_answer(id("c.txt"), How::Skip).unwrap();
        d.upload_stop(id("e.txt")).unwrap();
        let b = after_a_crash(&at, &mut n);
        assert_eq!(b.uploads().unwrap()["paused"], true);
        b.upload_pause(false).unwrap();
        until("as answered", || { let u = b.uploads().unwrap(); u["active"] == false && u["items"].as_array().unwrap().len() == 1 });
        let got = |d: &Device| ["a.txt", "a (2).txt", "b.txt", "c.txt", "d.txt", "e.txt"].map(|n| text(d, n).unwrap());
        assert_eq!(got(&b), ["old", "new a.txt", "new b.txt", "old", "old", "old"]);
        // in, and the list not told of it: it is not put in again
        let c = after_a_crash(&b.dir, &mut n);
        until("d is asked about", || c.uploads().unwrap()["asks"] == 1);
        assert!(all_of(&c, "a").len() == 2 && c.with_client(|c| Ok(c.versions_of("b.txt").len())).unwrap() == 2);
        d.upload_stop(None).unwrap();
        assert!(!at.join(LIST).exists(), "a list of nothing");
        let b = after_a_crash(&at, &mut n);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((b.uploads().unwrap()["count"].as_u64(), all_of(&b, "a").len()), (Some(0), 1));
    }

    // What a phone's picker gave is in memory alone: it is named, to be
    // picked again. And no name of any is to be read in the list
    #[test]
    fn what_a_picker_gave_is_named_after_a_crash_and_the_list_is_sealed() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        d.upload_pause(true).unwrap();
        queue(&d, |q| q.stay = true).unwrap();
        d.upload_bytes(vec![("holiday.jpg".into(), b"p".to_vec())], "").unwrap();
        let list = std::fs::read(at.join(LIST)).unwrap();
        assert!(!list.windows(7).any(|w| w == b"holiday"));
        let b = after_a_crash(&at, &mut 0);
        b.upload_pause(false).unwrap();
        until("it is named", || b.uploads().unwrap()["items"][0]["state"] == "failed");
        let u = b.uploads().unwrap();
        assert_eq!((&u["items"][0]["name"], &u["items"][0]["why"]), (&json!("holiday.jpg"), &json!(PICK_AGAIN)));
    }

    // Links are never followed, and are named at the end; an empty folder
    // comes where Files makes folders, and is named where it does not
    #[test]
    fn links_are_named_at_the_end_and_empty_folders_kept_or_named() {
        for arranges in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let at = tmp.path().join("app");
            let d = opened(&at);
            crate::testing::arranging(&d, arranges);
            let from = tmp.path().join("trip");
            for f in ["empty", "only"] { std::fs::create_dir_all(from.join(f)).unwrap(); }
            std::fs::write(from.join("a.txt"), "a").unwrap();
            for l in ["link", "only/link"] { std::os::unix::fs::symlink("/etc/hostname", from.join(l)).unwrap(); }
            d.upload(vec![from], "In").unwrap();
            let u = quiet(&d);
            let mut want = vec![json!({ "name": "In/trip/link", "what": "link" }), json!({ "name": "In/trip/only/link", "what": "link" })];
            if !arranges { want.insert(0, json!({ "name": "In/trip/empty", "what": "empty" })); want.insert(2, json!({ "name": "In/trip/only", "what": "empty" })); }
            assert_eq!(u["out"], json!({ "count": want.len(), "names": want }), "{arranges}");
            let l = d.files(&serde_json::from_value(json!({ "do": "list" })).unwrap()).unwrap();
            assert_eq!(l["folders"], if arranges { json!(["In/trip/empty/", "In/trip/only/"]) } else { json!([]) });
            // told until it was seen, after a crash too
            let b = after_a_crash(&at, &mut 0);
            assert_eq!(b.uploads().unwrap()["out"]["count"], want.len());
            b.upload_seen().unwrap();
            assert_eq!(b.uploads().unwrap()["out"], json!(null));
            assert!(!b.dir.join(LIST).exists());
        }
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
        queue(&d, |q| q.put(Source::Path(tmp.path().join("two")), "two".into(), 3, None)).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        assert_eq!((text(&d, "one").as_deref(), text(&d, "two")), (Some("one"), None));
    }
}
