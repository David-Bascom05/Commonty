//! Files being added to Files (docs/design/files.md, Uploads): a queue in the
//! device's memory of one sitting, and in a sealed list on its disk for the
//! next one (uploads_list.rs), taken in one after another behind the
//! window, each step by step (`take_file`), so nothing else waits for it. A
//! name already there is asked about in its row and holds up nothing else.
//! The paths come from the system's own dialog or a drop, never from the page.
use commonty_shared_take::picked::Picked;
use crate::device::Device;
use crate::files::{free, make, names_taken};
use crate::sitting::{OfSitting, Sitting};
use crate::uploads_folder::{self as folder, Folder, Known};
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
    /// a file of the person's own, by the name they see (into a shared space)
    Own(String),
    /// kept here for a shared space that refused it (shared.rs)
    Kept(String),
    /// what a phone's picker gave: opened when its turn comes
    Picked(std::sync::Arc<Picked>),
    /// a phone's picker gave it before the app ended: it opens no more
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
    /// the shared space it goes into; None: the person's own files
    space: Option<String>,
    size: u64,
    /// the root it was found under
    root: Option<u64>,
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
const BROKE_OFF: &str = "Only a part of it came";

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
    /// folders and files picked and not looked into yet
    roots: Vec<Root>,
    // files for a shared space are kept here and being sent
    giving: bool,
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
    // the folders of the person's own that things go into, by name with a
    // slash, and what each is known by
    folders: BTreeMap<String, Known>,
    // those that were renamed meanwhile, for what is still to be looked
    // through: from, to, and the last root it is of
    went: Vec<(String, String, u64)>,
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

/// A path picked: its number, its name, and the space it goes into
#[derive(Clone)]
struct Root {
    n: u64,
    at: PathBuf,
    name: String,
    space: Option<String>,
}

impl Root {
    fn note(&self) -> Note {
        Note::Root { n: self.n, at: self.at.clone().into(), name: self.name.clone(), space: self.space.clone() }
    }
}

impl Item {
    /// For the list on the disk; none for what a space refused, which has its
    /// own place there (shared.rs)
    fn note(&self) -> Option<Note> {
        let (at, own) = match &self.source {
            Source::Path(p) => (Some(p.clone().into_os_string()), None),
            Source::Own(n) => (None, Some(n.clone())),
            Source::Picked(_) | Source::Lost => (None, None),
            Source::Kept(_) => return None,
        };
        Some(Note::File { id: self.id, root: self.root, at, own, name: self.name.clone(), space: self.space.clone(), size: self.size })
    }
}

impl OfSitting for Queue {
    const APP: &'static str = "files";
}

/// The rows told of at once: those under way and those that ask come first
const TOLD: usize = 300;
/// And the names of what stayed out
const NAMED: usize = 100;

impl Queue {
    fn put(&mut self, source: Source, name: String, space: Option<String>, size: u64, root: Option<u64>) {
        self.next += 1;
        self.count += 1;
        self.total += size;
        self.items.push_back(Item { id: self.next, source, name, space, size, root, sent: 0, state: State::Waiting, how: None, told: false, again: None });
        self.notes.extend(self.items.back().and_then(Item::note));
    }

    /// As the list on the disk has it
    fn from_list(notes: Vec<Note>) -> Queue {
        let mut q = Queue::default();
        // by number: a list of very many is gone through once
        let mut items: BTreeMap<u64, Item> = BTreeMap::new();
        for n in notes {
            match n {
                Note::Root { n, at, name, space } => {
                    q.next = q.next.max(n);
                    q.seen.insert(n, BTreeSet::new());
                    q.roots.push(Root { n, at: at.into(), name, space });
                }
                Note::Looked { n } => {
                    q.roots.retain(|r| r.n != n);
                    q.seen.remove(&n);
                }
                Note::File { id, root, at, own, name, space, size } => {
                    q.next = q.next.max(id);
                    if let Some(r) = root.filter(|r| q.roots.iter().any(|x| x.n == *r)) {
                        q.seen.entry(r).or_default().insert(name.clone());
                    }
                    let source = own.map(Source::Own).or(at.map(|p| Source::Path(p.into()))).unwrap_or(Source::Lost);
                    items.insert(id, Item { id, source, name, space, size, root, sent: 0, state: State::Waiting, how: None, told: false, again: Some(None) });
                }
                Note::Folder { name, known } => drop(q.folders.insert(name, known)),
                Note::Went { from, to, upto } => {
                    for i in items.values_mut().filter(|i| i.space.is_none() && i.id <= upto) {
                        if let Some(n) = under(&i.name, &from, &to) { i.name = n; }
                    }
                    q.went_on(from, to, upto);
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
                    q.forget_folders();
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
        all.extend(self.went.iter().map(|(from, to, upto)| Note::Went { from: from.clone(), to: to.clone(), upto: *upto }));
        all.extend(self.roots.iter().map(Root::note));
        all.extend(self.folders.iter().map(|(name, known)| Note::Folder { name: name.clone(), known: known.clone() }));
        for i in &self.items {
            all.extend(i.note());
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
            if self.items.is_empty() { self.forget_folders(); }
            (self.paused, self.full) = (false, None);
            self.notes.extend([Note::Counts { done: 0, sent: 0 }, Note::Paused(false)]);
        }
    }

    fn forget_folders(&mut self) {
        self.folders.clear();
        self.went.clear();
    }

    /// A folder is called `to` now: so is all of it that is still to come
    fn went_on(&mut self, from: String, to: String, upto: u64) {
        let new = |n: &str| under(n, &from, &to);
        for i in self.items.iter_mut().filter(|i| i.space.is_none() && i.id <= upto) {
            if let Some(n) = new(&i.name) { i.name = n; }
            if let Some(Some(n)) = &mut i.again { if let Some(to) = new(n) { *n = to; } }
        }
        for r in self.roots.iter_mut().filter(|r| r.space.is_none() && r.n <= upto) {
            if let Some(n) = new(&format!("{}/", r.name)) { r.name = n.trim_end_matches('/').to_string(); }
            if let Some(seen) = self.seen.get_mut(&r.n) { *seen = std::mem::take(seen).into_iter().map(|n| new(&n).unwrap_or(n)).collect(); }
        }
        self.out = std::mem::take(&mut self.out).into_iter().map(|(n, w)| (new(&n).unwrap_or(n), w)).collect();
        self.folders = std::mem::take(&mut self.folders).into_iter().map(|(n, k)| (new(&n).unwrap_or(n), k)).collect();
        self.went.push((from, to, upto));
    }

    /// The name now of what is found in the root `n`, called `name` when the
    /// look through it began
    fn now(&self, n: u64, name: &str) -> String {
        self.went.iter().filter(|w| n <= w.2).fold(name.to_string(), |name, (from, to, _)| under(&name, from, to).unwrap_or(name))
    }

    fn pause(&mut self, on: bool) {
        (self.paused, self.full) = (on, None);
        self.pace.clear(); // the pause is no part of the pace
    }

    // the row of one a space refused, once
    fn refused(&mut self, kept: String, name: String, space: String, size: u64, why: String) {
        if self.items.iter().any(|i| matches!(&i.source, Source::Kept(k) if *k == kept)) { return; }
        self.put(Source::Kept(kept), name, Some(space), size, None);
        if let Some(i) = self.items.back_mut() { i.state = State::Failed(why); }
        // it had been counted as done
        if self.done > 0 {
            self.done -= 1;
            self.count -= 1;
            self.sent = self.sent.saturating_sub(size);
            self.total = self.total.saturating_sub(size);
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

    // the file kept for a shared space that the row is of
    fn kept(&self, id: u64) -> Option<String> {
        self.items.iter().find(|i| i.id == id).and_then(|i| match &i.source { Source::Kept(k) => Some(k.clone()), _ => None })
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
                json!({ "id": i.id, "name": i.name, "space": i.space, "size": i.size, "sent": i.sent, "state": state, "why": why })
            })
            .collect();
        json!({ "giving": self.giving, "active": self.active(), "paused": self.paused, "full": self.full, "count": self.count, "done": self.done, "total": self.total, "sent": sent, "left": left,
            "out": (!self.out.is_empty() && !self.active()).then(|| json!({ "count": self.out.len(), "names": self.out.iter().take(NAMED).map(|(name, what)| json!({ "name": name, "what": what })).collect::<Vec<_>>() })),
            "asks": self.items.iter().filter(|i| i.state == State::Exists).count(), "items": items })
    }
}

fn queue<R>(d: &Device, f: impl FnOnce(&mut Queue) -> R) -> Result<R, String> {
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

// the file's bytes as they are read: counted, held while paused, and at an
// end once it is stopped or the app is locked
struct Counted<'a, R> {
    from: R,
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

impl<R: Read> Read for Counted<'_, R> {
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

// `name`, if it is under the folder `from`, as it is under `to`
fn under(name: &str, from: &str, to: &str) -> Option<String> {
    name.strip_prefix(from).map(|rest| format!("{to}{rest}"))
}

// everything in the folder `at`, under `name`: a link in it stays out and is
// named, and a folder with nothing to go in is a folder of its own. Once `root` is stopped
// nothing more of it is put in the queue
fn look_into(s: &Sitting, Root { n: root, at, name, space }: &Root) {
    let put = |at: &Path, name: &str, size: u64, state: State| {
        s.memory(|q: &mut Queue| {
            let name = &if space.is_some() { name.to_string() } else { q.now(*root, name) };
            // one it gave before the app ended is in, or in the queue
            if q.roots.iter().any(|r| r.n == *root) && !q.seen.get(root).is_some_and(|s| s.contains(name)) {
                q.put(Source::Path(at.into()), name.clone(), space.clone(), size, Some(*root));
                let before = q.seen.contains_key(root);
                if let Some(i) = q.items.back_mut() { (i.state, i.again) = (state, before.then_some(None)); }
            }
        });
        if s.memory(|q: &mut Queue| q.notes.len() >= 500) == Some(true) { s.device().uploads_write(); }
    };
    let out = |name: &str, what: Out| {
        s.memory(|q: &mut Queue| {
            if q.roots.iter().any(|r| r.n == *root) {
                let name = if space.is_some() { name.to_string() } else { q.now(*root, name) };
                q.notes.push(Note::Out { name: name.clone(), what });
                q.out.insert(name, what);
            }
        });
    };
    // the one picked may itself be a link
    let mut left = vec![(at.to_path_buf(), name.to_string(), true)];
    while let Some((at, name, picked)) = left.pop() {
        if s.memory(|q: &mut Queue| q.roots.iter().any(|r| r.n == *root)) != Some(true) {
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
            // a folder that holds nothing that goes in is an entry of its own (files.rs, ARRANGES);
            // a shared space keeps files alone
            if !inside.iter().any(|e| e.file_type().is_ok_and(|t| t.is_file() || t.is_dir())) {
                if space.is_none() && s.device().arranges() {
                    let name = s.memory(|q: &mut Queue| q.now(*root, &name)).unwrap_or_else(|| name.clone());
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

// its folder with the slash, "" at the top
fn parent(name: &str) -> &str {
    &name[..name.rfind('/').map_or(0, |i| i + 1)]
}

fn top(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

// a file of this computer comes with how it is as it is opened
type Opened = (Box<dyn Read>, Option<(File, Stamp)>);

fn open(source: &Source) -> Result<Opened, String> {
    Ok(match source {
        Source::Path(p) => {
            let f = File::open(p).map_err(said)?;
            let file = (f.try_clone().map_err(said)?, stamp(&f).map_err(said)?);
            (Box::new(f), Some(file))
        }
        Source::Picked(p) => {
            let f = p.open().map_err(said)?;
            // a cloud app on the phone may give it as a stream, without a
            // size or a time of its own to compare
            if f.metadata().is_ok_and(|m| m.is_file()) {
                let file = (f.try_clone().map_err(said)?, stamp(&f).map_err(said)?);
                (Box::new(f), Some(file))
            } else {
                (Box::new(Stream { f, left: p.size }), None)
            }
        }
        Source::Lost => return Err(PICK_AGAIN.into()),
        Source::Own(_) | Source::Kept(_) => return Err("not for here".into()),
    })
}

// one file: whether it is in, or asks
fn take(s: &Sitting, id: u64, source: &Source, (name, space): (&str, Option<&str>), how: Option<How>, taken: &mut Taken) -> Result<bool, Not> {
    let d = s.device();
    if let Some(space) = space {
        // a folder of this name there is the apps' (given.rs, an_apps), with a place of its own
        if top(name) == ".commonty" {
            return Err(Not::Failed("The apps keep their own things in a folder called .commonty".into()));
        }
        // a space that is not this person's says so in words, not the service's
        let there = taken.of_space(d, space).map_err(|e| if crate::shared::not_theirs(&e) { crate::shared::MAY_NOT.to_string() } else { e })?;
        let to = free(name, &there.names);
        if there.twice.contains(top(&to)) {
            return Err(Not::Failed(format!("Two folders there are called {}", top(&to))));
        }
        match source {
            Source::Own(own) => {
                let c = d.read_copy()?;
                let own = crate::device::persons_file(&c, own)?;
                let from = c.reader(&own).map_err(|e| e.to_string())?;
                d.shared_queue(space, &to, &mut Counted { from, file: None, sitting: s, id })?;
            }
            _ => {
                let (from, file) = open(source)?;
                d.shared_queue(space, &to, &mut Counted { from, file, sitting: s, id })?;
            }
        }
        taken.of_space(d, space)?.names.insert(to);
        return Ok(true);
    }
    // where its folder is now
    if d.follow(s, folder::above(name).map(str::to_string).collect())? { taken.read = None; }
    let now = s.memory(|q: &mut Queue| q.items.iter().find(|i| i.id == id).map(|i| i.name.clone())).flatten();
    let name = now.as_deref().unwrap_or(name);
    let there = taken.has(d, name)?;
    d.know(s, name, &taken.names)?;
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
    let (from, file) = open(source)?;
    if let Some(size) = file.as_ref().map(|f| f.1 .0).or(match source { Source::Picked(p) => p.size, _ => None }).filter(|size| *size >= LARGE) {
        let told = s.memory(|q: &mut Queue| q.items.iter_mut().find(|i| i.id == id).is_none_or(|i| std::mem::replace(&mut i.told, true)));
        if told == Some(false) {
            if let Some(full) = too_large(d, name, size)? {
                return Err(Not::Full(full));
            }
        }
    }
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
    d.came(s, id, &to, &at)?;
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
pub(crate) fn is_in(d: &Device, name: &str, p: &Path) -> bool {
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

// `left`: what is still to come, where its size was said. One that ends
// before that broke off, and is no file
struct Stream {
    f: File,
    left: Option<u64>,
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.f.read(buf)?;
        if n == 0 && !buf.is_empty() && self.left.is_some_and(|l| l > 0) {
            return Err(std::io::Error::other(BROKE_OFF));
        }
        self.left = self.left.map(|l| l.saturating_sub(n as u64));
        Ok(n)
    }
}

// the names there, read again now and then: another device's come in too
#[derive(Default)]
pub(crate) struct Taken {
    pub(crate) names: BTreeSet<String>,
    read: Option<Instant>,
    // how long that took: with very many files it is done less often
    took: Duration,
    // a shared space's, asked for once: a name that comes later is kept beside
    // by the space itself (content.rs, apply_file_edit)
    spaces: BTreeMap<String, Space>,
}

#[derive(Default)]
struct Space {
    names: BTreeSet<String>,
    // top folders of one name with places of their own: which is meant
    // cannot be told, nor whom a file there would be shown to
    twice: BTreeSet<String>,
}

impl Taken {
    // a list that cannot be read is no empty one: the file then says why
    fn of_space(&mut self, d: &Device, space: &str) -> Result<&mut Space, String> {
        if !self.spaces.contains_key(space) {
            let (mut found, mut at) = (Space::default(), BTreeMap::new());
            for t in d.space_things(space)? {
                let top = top(&t.name).to_string();
                if at.entry(top.clone()).or_insert_with(|| t.namespace.clone()) != &t.namespace {
                    found.twice.insert(top);
                }
                found.names.insert(t.name);
            }
            self.spaces.insert(space.into(), found);
        }
        self.spaces.get_mut(space).ok_or_else(|| "locked".into())
    }

    pub(crate) fn has(&mut self, d: &Device, name: &str) -> Result<bool, String> {
        if self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(1).max(20 * self.took)) {
            let began = Instant::now();
            self.names = names_taken(&*d.read_copy()?);
            (self.read, self.took) = (Some(Instant::now()), began.elapsed());
        }
        Ok(self.names.contains(name) || self.names.contains(&format!("{name}/")))
    }
}

/// Who reads what, as the page is told it
pub(crate) fn readers_said(to: Vec<crate::shared::Readers>) -> Value {
    json!({ "to": to.into_iter().map(|(name, who)| json!({ "name": name, "readers": who.iter().map(|w| &w.0).collect::<Vec<_>>(), "change": who.iter().filter(|w| w.1).map(|w| &w.0).collect::<Vec<_>>() })).collect::<Vec<_>>() })
}

impl Device {
    /// What is kept for the shared spaces goes on being sent
    pub(crate) fn shared_send(&self) {
        if let Some(s) = self.this_sitting() { give(&s); }
    }
}

// what is kept for a shared space goes out, behind the rest; what cannot now
// goes with the shared spaces' own rounds
fn give(s: &Sitting) {
    if s.memory(|q: &mut Queue| std::mem::replace(&mut q.giving, true)) != Some(false) {
        return;
    }
    let going = crate::hooks::behind("files", s.clone(), |s| {
        while s.now() {
            let went = s.device().shared_give();
            if went == Ok(true) {
                continue;
            }
            if let Err(e) = &went {
                eprintln!("kept for a shared space, sent later: {e}");
            }
            s.memory(|q: &mut Queue| q.giving = false);
            // one may have been kept since it looked, and found this at work
            if went.is_err() || !s.device().shared_left().unwrap_or(false) || s.memory(|q: &mut Queue| std::mem::replace(&mut q.giving, true)) != Some(false) {
                break;
            }
        }
        s.device().tell_page("files");
    });
    if !going {
        s.memory(|q: &mut Queue| q.giving = false);
    }
}

fn run(s: &Sitting) {
    let mut taken = Taken::default();
    let mut told = Instant::now();
    loop {
        // the first of what is left; none: the next `go` begins again
        let root = s.memory(|q: &mut Queue| q.roots.first().cloned()).flatten();
        if let Some(root) = root {
            look_into(s, &root);
            let n = root.n;
            s.memory(|q: &mut Queue| {
                q.roots.retain(|r| r.n != n);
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
                (i.id, i.source.clone(), i.name.clone(), i.space.clone(), i.how)
            });
            q.running = next.is_some() || !q.roots.is_empty();
            (next, q.running)
        });
        let (id, source, name, space, how) = match next {
            Some((Some(next), _)) => next,
            Some((None, true)) => continue,
            _ => {
                s.device().uploads_write();
                return;
            }
        };
        let did = take(s, id, &source, (&name, space.as_deref()), how, &mut taken);
        let into_space = space.is_some();
        if into_space && did.is_ok() {
            give(s);
        }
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
        // (into a space at once: what is kept for it cannot be compared)
        if into_space || told.elapsed() > Duration::from_millis(250) {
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
                    *q = Queue { read: true, dropped, giving: q.giving, ..had };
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

    /// Those of `folders` that were renamed or moved, by whomever: what is
    /// still to come goes where they are now. Whether one was
    fn follow(&self, s: &Sitting, folders: Vec<String>) -> Result<bool, String> {
        let mut went = false;
        let mut left: Vec<String> = folders;
        left.reverse(); // the innermost is taken first
        while let Some(name) = left.pop() {
            let Some(Some(known)) = s.memory(|q: &mut Queue| q.folders.get(&name).cloned()) else { continue };
            let found = folder::find(&*self.read_copy()?, &name, &known);
            // one that another look has dealt with meanwhile is let be
            let still = |q: &Queue| q.folders.get(&name) == Some(&known);
            match found {
                Folder::Here(now) if now == known => {}
                Folder::Here(now) => drop(s.memory(|q: &mut Queue| if still(q) {
                    q.notes.push(Note::Folder { name: name.clone(), known: now.clone() });
                    q.folders.insert(name.clone(), now);
                })),
                Folder::Gone => drop(s.memory(|q: &mut Queue| if still(q) { q.folders.remove(&name); })),
                Folder::Now(to, now, behind) => {
                    let mine = s.memory(|q: &mut Queue| still(q) && {
                        let upto = q.next;
                        q.notes.push(Note::Went { from: name.clone(), to: to.clone(), upto });
                        q.notes.push(Note::Folder { name: to.clone(), known: now.clone() });
                        q.folders.remove(&name);
                        q.went_on(name.clone(), to.clone(), upto);
                        q.folders.insert(to.clone(), now);
                        true
                    });
                    if mine != Some(true) { continue; }
                    went = true;
                    if self.arranges() && !behind.is_empty() {
                        self.by("files").with_client_mut_bg(|c| folder::take_along(c, &name, &to, &behind))?;
                    }
                    // it may have gone on from there; and those above it are
                    // others than they were
                    for l in &mut left { if let Some(n) = under(l, &name, &to) { *l = n; } }
                    let mut above: Vec<String> = folder::above(&to).map(str::to_string).chain([to.clone()]).collect();
                    above.sort_by_key(String::len);
                    left.extend(above);
                }
            }
        }
        if went { self.uploads_write(); }
        Ok(went)
    }

    /// The same for all of them, once the person changed something in Files
    pub(crate) fn uploads_follow(&self) {
        let Some(s) = self.this_sitting() else { return };
        let mut all = s.memory(|q: &mut Queue| if q.active() { q.folders.keys().cloned().collect::<Vec<_>>() } else { Vec::new() }).unwrap_or_default();
        all.sort_by_key(|n| std::cmp::Reverse(n.len()));
        match self.follow(&s, all) {
            Ok(false) => {}
            Ok(true) => self.tell_page("files"),
            Err(e) => eprintln!("uploads: {e}"),
        }
    }

    // the folder the person gave them to, as it is now: it may be renamed
    // before the first of them is in
    fn uploads_into(&self, to: &str) -> Result<(), String> {
        let there = names_taken(&*self.read_copy()?);
        let Some(s) = self.this_sitting() else { return Err("locked".into()) };
        self.know(&s, &join(to, "x"), &there)?;
        self.uploads_write();
        Ok(())
    }

    // what the folders above `name` that are there are known by, before
    // anything of this comes into them
    fn know(&self, s: &Sitting, name: &str, there: &BTreeSet<String>) -> Result<(), String> {
        for f in folder::above(name).filter(|f| there.contains(*f)) {
            if s.memory(|q: &mut Queue| q.folders.contains_key(f)) != Some(false) { continue; }
            if let Some(known) = folder::know(&*self.read_copy()?, f) { self.is_known(s, f, known); }
        }
        Ok(())
    }

    fn is_known(&self, s: &Sitting, folder: &str, known: Known) {
        s.memory(|q: &mut Queue| {
            q.notes.push(Note::Folder { name: folder.into(), known: known.clone() });
            q.folders.insert(folder.into(), known);
        });
    }

    // `name` came in, stored at `at`: the new folders above it are known by
    // it, and it goes along if its folder was renamed while it came
    fn came(&self, s: &Sitting, id: u64, name: &str, at: &str) -> Result<(), String> {
        self.follow(s, folder::above(name).map(str::to_string).collect())?;
        let now = s.memory(|q: &mut Queue| q.items.iter().find(|i| i.id == id).map(|i| i.name.clone())).flatten();
        let (from, to) = (parent(name), now.as_deref().map_or("", parent));
        if now.is_some() && from != to {
            let to = to.to_string() + &name[from.len()..];
            return self.by("files").with_client_mut_bg(|c| crate::files::relocate(c, &[(name.to_string(), to.clone())], false).map(|_| ()));
        }
        let new: Vec<&str> = folder::above(name).filter(|f| s.memory(|q: &mut Queue| q.folders.contains_key(*f)) == Some(false)).collect();
        if !new.is_empty() {
            let Some(id) = self.read_copy()?.versions_of(at).into_iter().filter(|v| !v.deleted).max_by_key(|v| (v.time, v.id)).map(|v| v.id) else { return Ok(()) };
            for f in new { self.is_known(s, f, Known::new(at.to_string(), id, name[f.len()..].to_string())); }
        }
        Ok(())
    }

    /// Whether files are being taken in now: work behind the window waits
    pub fn taking_in(&self) -> bool {
        queue(self, |q| q.running).unwrap_or(false)
    }

    /// What is on its way, for the screen
    pub fn uploads(&self) -> Result<Value, String> {
        // what a space refused before the app was locked has its row still
        let refused = self.space_refused()?;
        if !refused.is_empty() {
            self.uploads_queue(|q| for (kept, space, name, size, why) in refused {
                q.refused(kept, name, space, size, why);
            })?;
        }
        let mut u = self.uploads_queue(Queue::view)?;
        u["waits"] = json!(self.space_waits()?);
        let full = self.space_full_said()?;
        if !full.is_empty() { u["fullSpaces"] = json!(full); }
        // said once
        let refused = self.names_refused();
        if !refused.is_empty() { u["unnamed"] = json!(refused); }
        let stays = self.across_said();
        if !stays.is_empty() { u["stays"] = json!(stays); }
        u["down"] = self.downloads()?;
        Ok(u)
    }

    /// Files and folders of this computer, picked or dropped by the person,
    /// into the folder `to` ("" the top)
    pub fn upload(&self, paths: Vec<PathBuf>, to: &str, space: Option<&str>) -> Result<Value, String> {
        let space = place(self, space)?;
        self.uploads_change(|q| {
            q.fresh();
            for p in paths {
                if let Some(name) = p.file_name() {
                    let name = join(to, &name.to_string_lossy());
                    q.next += 1;
                    let root = Root { n: q.next, at: p, name, space: space.clone() };
                    q.notes.push(root.note());
                    q.roots.push(root);
                }
            }
        })?;
        if space.is_none() && !to.is_empty() { self.uploads_into(to)?; }
        self.uploads_go()
    }

    /// The same for files a phone's picker gave
    pub fn upload_picked(&self, files: Vec<Picked>, to: &str, space: Option<&str>) -> Result<Value, String> {
        let space = place(self, space)?;
        self.uploads_change(|q| {
            q.fresh();
            for f in files {
                let (name, size) = (join(to, &f.name.replace('/', "-")), f.size.unwrap_or(0));
                q.put(Source::Picked(std::sync::Arc::new(f)), name, space.clone(), size, None);
            }
        })?;
        if space.is_none() && !to.is_empty() { self.uploads_into(to)?; }
        self.uploads_go()
    }

    /// What of the person's own goes where in a space, for `names`: (its name
    /// there, its own, its size)
    fn going(&self, names: &[String]) -> Result<Vec<(String, String, u64)>, String> {
        let mut own = crate::device::persons_files(&*self.read_copy()?);
        own.retain(|l| !l.name.ends_with('/'));
        own.sort_by(|a, b| a.name.cmp(&b.name));
        let mut going = Vec::new();
        for n in names {
            let had = going.len();
            let top = n.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
            let from = own.partition_point(|l| l.name.as_str() < n.as_str());
            let of = own[from..].iter().take_while(|l| if n.ends_with('/') { l.name.starts_with(n.as_str()) } else { l.name == *n });
            going.extend(of.map(|l| (l.name[top..].to_string(), l.name.clone(), l.size)));
            if going.len() == had {
                return Err(format!("no such file: {n}"));
            }
        }
        Ok(going)
    }

    /// Who could read each of `names` once it is given to the space, by its
    /// name there: asked before it is
    pub fn share_readers(&self, names: &[String], space: &str) -> Result<Value, String> {
        self.may_write_space()?;
        // a file goes beside another of its name, to a place of its own
        let there: BTreeSet<String> = self.space_things(space)?.into_iter().map(|t| t.name).collect();
        let asked: BTreeSet<String> = self.going(names)?.iter().map(|(to, ..)| if to.contains('/') { top(to).to_string() } else { free(to, &there) }).collect();
        let asked: Vec<String> = asked.into_iter().collect();
        Ok(readers_said(self.shared_readers(space, &asked)?))
    }

    /// Files and folders of the person's own, given to a shared space: a copy
    /// of each as it is now
    pub fn share(&self, names: &[String], space: &str) -> Result<Value, String> {
        self.may_write_space()?;
        let going = self.going(names)?;
        self.uploads_change(|q| {
            q.fresh();
            for (to, own, size) in going {
                q.put(Source::Own(own), to, Some(space.into()), size, None);
            }
        })?;
        self.uploads_go()
    }

    /// One kept for a shared space that the space refused: its row is back,
    /// with why
    pub(crate) fn upload_refused(&self, kept: &str, space: &str, name: &str, size: u64, why: String) {
        let _ = self.uploads_change(|q| q.refused(kept.into(), name.into(), space.into(), size, why));
        self.tell_page("files");
    }

    /// Files dropped on the window: kept until the page says where to
    pub fn upload_dropped(&self, paths: Vec<PathBuf>) {
        let _ = queue(self, |q| q.dropped = paths);
    }

    pub fn upload_take_dropped(&self, to: &str, space: Option<&str>) -> Result<Value, String> {
        let paths = queue(self, |q| std::mem::take(&mut q.dropped))?;
        self.upload(paths, to, space)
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
        if let Some(kept) = queue(self, |q| q.kept(id))? {
            self.shared_again(&kept);
            self.uploads_change(|q| q.drop_item(id))?;
            if let Some(s) = self.this_sitting() { give(&s); }
            return self.uploads();
        }
        self.uploads_queue(|q| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == id && matches!(i.state, State::Failed(_))) {
                i.state = State::Waiting;
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_pause(&self, on: bool) -> Result<Value, String> {
        self.uploads_change(|q| {
            q.pause(on);
            q.notes.push(Note::Paused(on));
        })?;
        self.uploads()
    }

    /// One not added after all, or everything not in yet; what is in stays
    pub fn upload_stop(&self, id: Option<u64>) -> Result<Value, String> {
        let kept = queue(self, |q| q.items.iter().filter(|i| id.is_none_or(|id| i.id == id)).filter_map(|i| q.kept(i.id)).collect::<Vec<_>>())?;
        for k in kept { self.shared_drop(&k)?; }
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

// the space the page says the files are for, None the person's own: it is the
// one that is open, or nothing is added
fn place(d: &Device, said: Option<&str>) -> Result<Option<String>, String> {
    let open = d.settings().space;
    if open.as_deref() != said {
        return Err("Another space was opened: nothing was added".into());
    }
    if open.is_some() {
        d.may_write_space()?;
    }
    Ok(open)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::uploads_list::LIST;
    use crate::device::tests::{device, old_device};
    use commonty_app_core::lock::Why;
    use crate::testing::gave;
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
        d.upload(vec![from], "In", None).unwrap();
        let u = quiet(&d);
        assert_eq!((u["done"].as_u64(), u["count"].as_u64(), u["items"].as_array().map(Vec::len)), (Some(2), Some(2), Some(0)), "{u}");
        assert_eq!((text(&d, "In/photos/state"), text(&d, "In/photos/deep/a.txt")), (Some("mine".into()), Some("a".into())));
        assert!(text(&d, "In/photos/link").is_none());
        let l = d.files(&serde_json::from_value(json!({ "do": "list" })).unwrap()).unwrap();
        assert_eq!(l["folders"], json!(["In/photos/deep/empty/"]));
        // a folder called like an app's, at the top: the person's, apart from the app's
        d.upload(vec![tmp.path().join("photos")], "", None).unwrap();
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
                d.upload(vec![from], "In", None).unwrap();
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
                d.upload(vec![tmp.path().join("n")], "", None).unwrap();
                assert_eq!(quiet(&d)["asks"], 1);
            }
            b.put(theirs, b"theirs").unwrap();
            b.sync().unwrap();
            in_a_sync(&d, || {
                if both { d.upload_answer(None, How::Both).unwrap(); } else { d.upload(vec![tmp.path().join("n")], "", None).unwrap(); }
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
        d.upload(vec![file("a.txt", "new a"), file("b.txt", "new b"), file("c.txt", "new c"), file("d.txt", "d")], "", None).unwrap();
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
        d.upload(vec![gone.clone(), tmp.path().join("ok.txt")], "", None).unwrap();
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
        d.upload(names.iter().map(|n| tmp.path().join(n)).collect(), "", None).unwrap();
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
        d.upload(vec![film], "", None).unwrap();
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
        queue(&d, |q| q.put(Source::Path(at.clone()), "log.bin".into(), None, 6 << 20, None)).unwrap();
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

    // the page names the space it shows: with another open by then, nothing goes in
    #[test]
    fn files_go_into_the_space_the_page_names_or_nowhere() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        crate::testing::space_writing(&d, true);
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let (one, two) = ("11".repeat(32), "22".repeat(32));
        d.upload_picked(vec![gave("p1.txt", b"p")], "", None).unwrap();
        for (open, said) in [(Some(&one), None), (Some(&one), Some(&two)), (None, Some(&one))] {
            d.set_setting("space", &json!(open)).unwrap();
            let said = said.map(String::as_str);
            assert!(d.upload(vec![file.clone()], "", said).is_err());
            assert!(d.upload_picked(vec![gave("b.txt", b"b")], "", said).is_err());
            d.upload_dropped(vec![file.clone()]);
            assert!(d.upload_take_dropped("", said).is_err());
            assert!(d.upload_take_dropped("", open.map(|s| s.as_str())).is_ok(), "what was dropped is not kept for later");
            assert!(quiet(&d)["items"].as_array().unwrap().is_empty());
        }
        d.set_setting("space", &json!(null)).unwrap();
        assert_eq!(text(&d, "p1.txt").as_deref(), Some("p"));
        assert!(["a.txt", "b.txt"].iter().all(|n| text(&d, n).is_none()));
    }

    // as the app starts, for now: no way puts anything into a space, and
    // nothing of it is kept to go later
    #[test]
    fn with_space_writes_off_nothing_goes_into_a_space() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        assert!(!d.space_writes());
        d.save_file("a.txt", b"a").unwrap();
        let (file, one) = (tmp.path().join("b.txt"), "11".repeat(32));
        std::fs::write(&file, "b").unwrap();
        d.set_setting("space", &json!(one)).unwrap();
        d.upload_dropped(vec![file.clone()]);
        let names = ["a.txt".to_string()];
        let ways = [
            d.upload(vec![file.clone()], "", Some(&one)).map(drop),
            d.upload_picked(vec![gave("b.txt", b"b")], "", Some(&one)).map(drop),
            d.upload_take_dropped("", Some(&one)).map(drop),
            d.share_readers(&names, &one).map(drop),
            d.share(&names, &one).map(drop),
            d.shared_save_file(&one, "b.txt", b"b"),
            d.queue_shared_file(&one, "b.txt", b"b"),
            d.save_locked("b.txt", b"b"),
            d.space_rename(&one, &[]).map(drop),
            d.space_bin(&one, &[]).map(drop),
            d.space_unbin(&one, &[]).map(drop),
        ];
        for (n, w) in ways.into_iter().enumerate() {
            assert_eq!(w, Err("Files cannot go into a shared space in this version".into()), "way {n}");
        }
        assert_eq!(quiet(&d)["items"], json!([]));
        for kept in ["shared/outbox", "shared/outbox-data"] {
            assert!(!tmp.path().join(kept).exists(), "{kept}");
        }
        // one's own files are as ever
        d.set_setting("space", &json!(null)).unwrap();
        d.upload(vec![file], "", None).unwrap();
        quiet(&d);
        assert_eq!(text(&d, "b.txt").as_deref(), Some("b"));
    }

    // the time left is reckoned from what went since it was let go on, never
    // from the pause; and an upload after another counts its own files
    #[test]
    fn a_pause_is_no_part_of_the_time_left_and_each_upload_counts_its_own() {
        let mut q = Queue::default();
        q.put(Source::Path("a".into()), "a".into(), None, 1_000_000, None);
        q.items[0].state = State::Sending;
        // paused for eight seconds after 1000 bytes
        q.pause(true);
        let was = Instant::now().checked_sub(Duration::from_secs(8)).unwrap();
        q.items[0].sent = 1000;
        q.pace.push_back((was, 1000));
        assert_eq!(q.view()["left"], Value::Null);
        q.pause(false);
        q.items[0].sent = 500_000;
        assert_eq!(q.view()["left"], Value::Null, "said from the pause");
        // a second and a bit later, at 100,000 bytes a second or so
        for (t, _) in &mut q.pace { *t = t.checked_sub(Duration::from_secs(2)).unwrap(); }
        q.items[0].sent = 700_000;
        let left = q.view()["left"].as_u64().unwrap();
        assert!((2..=3).contains(&left), "{left}");

        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        for n in ["one", "two", "three"] { std::fs::write(tmp.path().join(n), n).unwrap(); }
        d.upload(vec![tmp.path().join("one")], "", None).unwrap();
        quiet(&d);
        d.upload(vec![tmp.path().join("two"), tmp.path().join("three")], "", None).unwrap();
        let u = quiet(&d);
        assert_eq!((&u["done"], &u["count"]), (&json!(2), &json!(2)), "{u}");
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
        d.upload_take_dropped("", None).unwrap();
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
        d.upload(paths, to, None).unwrap();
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
            d.upload(vec![tmp.path().join("a.txt")], "", None).unwrap();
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
        d.upload(vec![from], "In", None).unwrap();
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

    fn action(d: &Device, a: Value) -> Value { d.files(&serde_json::from_value(a).unwrap()).unwrap() }

    fn top_name(name: &str) -> String { name.rsplit('/').next().unwrap().to_string() }

    // so many of the queue in, and no more
    fn so_many(d: &Device, n: u64) {
        queue(d, |q| q.halt = Some(n)).unwrap();
        d.upload_pause(false).unwrap();
        until("so many are in", || d.uploads().unwrap()["done"].as_u64() == Some(n));
    }

    // every file of `a_folder` under `at`, whole, and no other of it anywhere
    fn all_in(d: &Device, at: &str, files: usize, case: &str) {
        let mut want: Vec<String> = (0..files).map(|i| format!("{at}{}/{i:03}.txt", i % 3)).collect();
        want.sort();
        assert_eq!(all_of(d, "").into_iter().filter(|n| !n.ends_with('/') && n != "notes.txt").collect::<Vec<_>>(), want, "{case}");
        for n in &want {
            let k: usize = n[n.len() - 7..n.len() - 4].parse().unwrap();
            assert_eq!(text(d, n).unwrap(), format!("text {k}"), "{case}");
        }
    }

    // A folder renamed, moved, moved back or under one that is renamed, while
    // files are still to come into it: they go where it is now, the list says
    // so at once, and a crash in between changes nothing
    #[test]
    fn an_upload_goes_on_in_its_folder_wherever_that_is_called_to() {
        let rename = |n: &str, to: &str| json!({ "do": "rename", "name": n, "to": to });
        let moved = |n: &str, to: &str| json!({ "do": "move", "names": [n], "to": to });
        let cases: [(&str, Vec<Value>, &str); 5] = [
            ("renamed", vec![rename("In/trip/", "In/holiday")], "In/holiday/"),
            ("moved", vec![json!({ "do": "newFolder", "name": "Out" }), moved("In/trip/", "Out")], "Out/trip/"),
            ("above it", vec![rename("In/", "Old")], "Old/trip/"),
            ("twice", vec![rename("In/trip/", "In/b"), rename("In/b/", "In/c"), rename("In/", "D")], "D/c/"),
            ("and back", vec![rename("In/trip/", "In/b"), rename("In/b/", "In/trip")], "In/trip/"),
        ];
        for (case, does, at_last) in cases {
            for crash in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let at = tmp.path().join("app");
                let d = opened(&at);
                crate::testing::arranging(&d, true);
                paused(&d, vec![a_folder(tmp.path(), 12)], "In");
                so_many(&d, 4);
                for a in &does { action(&d, a.clone()); }
                let u = d.uploads().unwrap();
                assert!(u["items"].as_array().unwrap().iter().all(|i| i["name"].as_str().unwrap().starts_with(at_last)), "{case}: {u}");
                let d = if crash { let b = after_a_crash(&at, &mut 0); crate::testing::arranging(&b, true); b } else { d };
                d.upload_pause(false).unwrap();
                assert_eq!(quiet(&d)["items"], json!([]), "{case}, crash {crash}");
                all_in(&d, at_last, 12, &format!("{case}, crash {crash}"));
            }
        }
    }

    // The folder it was given to renamed before the first of it is in
    #[test]
    fn an_upload_into_a_folder_renamed_before_any_of_it_is_in_goes_there() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(&tmp.path().join("app"));
        crate::testing::arranging(&d, true);
        action(&d, json!({ "do": "newFolder", "name": "In" }));
        queue(&d, |q| q.held = Held::Asked).unwrap();
        d.upload(vec![a_folder(tmp.path(), 12)], "In", None).unwrap();
        until("held", || queue(&d, |q| q.held == Held::Here).unwrap());
        action(&d, json!({ "do": "rename", "name": "In/", "to": "Out" }));
        queue(&d, |q| q.held = Held::No).unwrap();
        quiet(&d);
        all_in(&d, "Out/trip/", 12, "before the first");
    }

    // A folder inside the one uploaded renamed, with only some of it in
    #[test]
    fn an_upload_goes_on_in_a_folder_of_it_that_was_renamed() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(&tmp.path().join("app"));
        crate::testing::arranging(&d, true);
        paused(&d, vec![a_folder(tmp.path(), 12)], "In");
        so_many(&d, 6);
        let n = |p: &str| all_of(&d, p).into_iter().filter(|n| !n.ends_with('/')).count();
        // one of the three has some of its four: which, the file system says
        let half = (0..3).find(|i| (1..4).contains(&n(&format!("In/trip/{i}/")))).expect("one half in");
        action(&d, json!({ "do": "rename", "name": format!("In/trip/{half}/"), "to": "In/trip/half" }));
        d.upload_pause(false).unwrap();
        assert_eq!(quiet(&d)["items"], json!([]));
        for i in 0..3 { assert_eq!(n(&format!("In/trip/{i}/")), if i == half { 0 } else { 4 }, "{i}, renamed {half}"); }
        assert_eq!(n("In/trip/half/"), 4);
    }

    // Renamed while one of its files is half in, by the drive or by a sync:
    // no action of Files' tells the queue
    #[test]
    fn a_file_half_in_when_its_folder_is_renamed_goes_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(&tmp.path().join("app"));
        crate::testing::arranging(&d, true);
        paused(&d, vec![a_folder(tmp.path(), 12)], "In");
        so_many(&d, 4);
        let mut done = false;
        *d.in_step.lock().unwrap() = Some(Box::new(move |c| {
            if !std::mem::replace(&mut done, true) { c.rename_folder("In/trip", "In/holiday").unwrap(); }
        }));
        d.upload_pause(false).unwrap();
        quiet(&d);
        *d.in_step.lock().unwrap() = None;
        all_in(&d, "In/holiday/", 12, "half in");
    }

    // Another device renames it, knowing only some of what is in: the rest
    // goes with it, on both
    #[test]
    fn a_folder_another_device_renames_takes_the_rest_of_the_upload_with_it() {
        for later in [0, 3] {
            let tmp = tempfile::tempdir().unwrap();
            let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
            crate::testing::arranging(&d, true);
            let from = tempfile::tempdir().unwrap();
            let sync = |b: &mut commonty_storage::client::Client| for _ in 0..2 {
                d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
                b.sync().unwrap();
            };
            paused(&d, vec![a_folder(from.path(), 12)], "In");
            so_many(&d, 4);
            sync(&mut b);
            b.rename_folder("In/trip", "In/holiday").unwrap();
            if later > 0 { so_many(&d, 4 + later); }
            b.sync().unwrap();
            sync(&mut b);
            d.upload_pause(false).unwrap();
            quiet(&d);
            sync(&mut b);
            all_in(&d, "In/holiday/", 12, &format!("{later} more were in"));
            let names = |c: &commonty_storage::client::Client| crate::device::persons_files(c).into_iter().map(|l| l.name).collect::<Vec<_>>();
            assert_eq!(names(&b), names(&d.read_copy().unwrap()));
        }
    }

    // One file taken out of the folder, or thrown away, is no folder renamed;
    // nor is one of that name from before
    #[test]
    fn an_upload_does_not_follow_a_file_out_of_its_folder() {
        for moved in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let d = opened(&tmp.path().join("app"));
            crate::testing::arranging(&d, true);
            // a folder of that name was renamed long ago
            d.save_file("In/trip/0/old.txt", b"old").unwrap();
            action(&d, json!({ "do": "rename", "name": "In/trip/", "to": "Before" }));
            paused(&d, vec![a_folder(tmp.path(), 12)], "In");
            so_many(&d, 1);
            // the one that is in: which comes first is the file system's to say
            let files = |p: &str| all_of(&d, p).into_iter().filter(|n| !n.ends_with('/')).collect::<Vec<_>>();
            let first = files("In/trip/");
            assert_eq!(first.len(), 1, "{first:?}");
            action(&d, if moved { json!({ "do": "move", "names": first, "to": "" }) } else { json!({ "do": "delete", "names": first }) });
            d.upload_pause(false).unwrap();
            assert_eq!(quiet(&d)["items"], json!([]));
            let mut rest: Vec<String> = (0..12).map(|i| format!("In/trip/{}/{i:03}.txt", i % 3)).filter(|n| *n != first[0]).collect();
            rest.sort();
            assert_eq!(files("In/trip/"), rest, "{first:?} taken out, moved {moved}");
            assert_eq!(files("").contains(&top_name(&first[0])), moved);
            assert_eq!(files("Before/"), ["Before/0/old.txt"]);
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
        d.upload(names.map(|n| dir.join(n)).to_vec(), "", None).unwrap();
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

    // What a phone's picker gave opens for this run of the app alone: it is
    // named, to be picked again. And no name of any is to be read in the list
    #[test]
    fn what_a_picker_gave_is_named_after_a_crash_and_the_list_is_sealed() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("app");
        let d = opened(&at);
        d.upload_pause(true).unwrap();
        queue(&d, |q| q.stay = true).unwrap();
        d.upload_picked(vec![gave("holiday.jpg", b"p")], "", None).unwrap();
        let list = std::fs::read(at.join(LIST)).unwrap();
        assert!(!list.windows(7).any(|w| w == b"holiday"));
        let b = after_a_crash(&at, &mut 0);
        b.upload_pause(false).unwrap();
        until("it is named", || b.uploads().unwrap()["items"][0]["state"] == "failed");
        let u = b.uploads().unwrap();
        assert_eq!((&u["items"][0]["name"], &u["items"][0]["why"]), (&json!("holiday.jpg"), &json!(PICK_AGAIN)));
    }

    // Picked on a phone: opened when its turn comes and read part by part,
    // from a file or a stream; one that ends early is no file
    #[test]
    fn what_a_picker_gave_is_opened_in_its_turn_and_a_stream_cut_short_does_not_go_in() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let open = Arc::new(AtomicUsize::new(0));
        let large = tmp.path().join("large");
        std::fs::write(&large, vec![7; 9 << 20]).unwrap();
        let (n, at) = (open.clone(), large.clone());
        let file = Picked::new("film.mkv".into(), Some(9 << 20), 0, move || { n.fetch_add(1, Ordering::Relaxed); File::open(&at) });
        let stream = |name: &str, size: Option<u64>| Picked::new(name.into(), size, 0, || {
            let (from, mut to) = std::io::pipe()?;
            std::thread::spawn(move || std::io::Write::write_all(&mut to, b"from the cloud"));
            Ok(File::from(std::os::fd::OwnedFd::from(from)))
        });
        d.upload_pause(true).unwrap();
        d.upload_picked(vec![file, stream("a.txt", Some(14)), stream("b.txt", None), stream("c.txt", Some(1000))], "", None).unwrap();
        assert_eq!(open.load(Ordering::Relaxed), 0, "opened before its turn");
        d.upload_pause(false).unwrap();
        let u = quiet(&d);
        assert_eq!(open.load(Ordering::Relaxed), 1);
        assert_eq!(d.read_copy().unwrap().get("film.mkv").unwrap(), std::fs::read(&large).unwrap());
        assert_eq!(["a.txt", "b.txt"].map(|n| text(&d, n)), [Some("from the cloud".to_string()), Some("from the cloud".to_string())]);
        assert_eq!((u["items"].as_array().unwrap().len(), &u["items"][0]["name"], text(&d, "c.txt")), (1, &json!("c.txt"), None), "{u}");
        assert!(u["items"][0]["why"].as_str().unwrap().contains(BROKE_OFF), "{u}");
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
            d.upload(vec![from], "In", None).unwrap();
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
            d.upload(vec![from.clone()], "", None).unwrap();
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
        d.upload(vec![from.clone()], "", None).unwrap();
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
        d.upload(vec![many(tmp.path())], "", None).unwrap();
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
        d.upload(vec![tmp.path().join("one")], "", None).unwrap();
        quiet(&d);
        queue(&d, |q| q.paused = true).unwrap();
        queue(&d, |q| q.put(Source::Path(tmp.path().join("two")), "two".into(), None, 3, None)).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        assert_eq!((text(&d, "one").as_deref(), text(&d, "two")), (Some("one"), None));
    }
}
