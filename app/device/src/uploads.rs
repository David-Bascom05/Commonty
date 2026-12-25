//! Files being added to Files (docs/design/files.md, Uploads): a queue in the
//! device's memory of one sitting, taken in one after another behind the
//! window, each step by step (`take_file`), so nothing else waits for it. A
//! name already there is asked about in its row and holds up nothing else.
//! The paths come from the system's own dialog or a drop, never from the page.
use crate::device::Device;
use crate::files::{free, make, names_taken};
use crate::sitting::{OfSitting, Sitting};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::PathBuf;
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
    /// a file of the person's own, by the name they see (into a shared space)
    Own(String),
    /// kept here for a shared space that refused it (shared.rs)
    Kept(String),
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
    /// the shared space it goes into; None: the person's own files
    space: Option<String>,
    size: u64,
    sent: u64,
    state: State,
    how: Option<How>,
}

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
    // since the queue was last empty
    count: u64,
    done: u64,
    total: u64,
    sent: u64,
    pace: VecDeque<(Instant, u64)>,
    dropped: Vec<PathBuf>,
}

/// A path picked, its name, and the space it goes into
#[derive(Clone)]
struct Root {
    n: u64,
    at: PathBuf,
    name: String,
    space: Option<String>,
}

impl OfSitting for Queue {
    const APP: &'static str = "files";
}

/// The most one pasted file may be: it comes through the page
const PASTED: usize = 100 << 20;

/// The rows told of at once: those under way and those that ask come first
const TOLD: usize = 300;

impl Queue {
    fn put(&mut self, source: Source, name: String, space: Option<String>, size: u64) {
        self.next += 1;
        self.count += 1;
        self.total += size;
        self.items.push_back(Item { id: self.next, source, name, space, size, sent: 0, state: State::Waiting, how: None });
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
            self.paused = false;
        }
    }

    // the file kept for a shared space that the row is of
    fn kept(&self, id: u64) -> Option<String> {
        self.items.iter().find(|i| i.id == id).and_then(|i| match &i.source { Source::Kept(k) => Some(k.clone()), _ => None })
    }

    fn drop_item(&mut self, id: u64) {
        if let Some(at) = self.items.iter().position(|i| i.id == id) {
            if let Some(i) = self.items.remove(at) {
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
                json!({ "id": i.id, "name": i.name, "space": i.space, "size": i.size, "sent": i.sent, "state": state, "why": why })
            })
            .collect();
        json!({ "giving": self.giving, "active": self.active(), "paused": self.paused, "count": self.count, "done": self.done, "total": self.total, "sent": sent, "left": left,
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
    sitting: &'a Sitting,
    id: u64,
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
        self.sitting.memory(|q: &mut Queue| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == self.id) {
                i.sent = (i.sent + n as u64).min(i.size);
            }
        });
        Ok(n)
    }
}

// everything in the folder `at`, under `name`: a link in it is left out, and
// a folder with nothing in it is a folder of its own. Once it is stopped
// nothing more of it is put in the queue
fn look_into(s: &Sitting, Root { n: root, at, name, space }: &Root) {
    let put = |at: &std::path::Path, name: &str, size: u64, state: State| {
        s.memory(|q: &mut Queue| {
            if q.roots.iter().any(|r| r.n == *root) {
                q.put(Source::Path(at.into()), name.into(), space.clone(), size);
                if let Some(i) = q.items.back_mut() { i.state = state; }
            }
        });
    };
    // the one picked may itself be a link
    let mut left = vec![(at.to_path_buf(), name.to_string(), true)];
    while let Some((at, name, picked)) = left.pop() {
        if s.memory(|q: &mut Queue| q.roots.iter().any(|r| r.n == *root)) != Some(true) {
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
            put(&at, &name, meta.len(), State::Waiting);
        } else if meta.is_dir() {
            let inside = match std::fs::read_dir(&at).and_then(|d| d.collect::<Result<Vec<_>, _>>()) {
                Ok(i) => i,
                Err(e) => {
                    fail(e);
                    continue;
                }
            };
            // a shared space keeps files alone
            if inside.is_empty() && space.is_none() {
                let made = s.device().by("files").with_client_mut_bg(|c| make(c, &format!("{name}/")));
                made.unwrap_or_else(|e| fail(std::io::Error::other(e)));
            }
            left.extend(inside.into_iter().map(|e| (e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), false)));
        }
    }
}

fn top(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

// one file: whether it is in, or asks
fn take(s: &Sitting, id: u64, source: &Source, (name, space): (&str, Option<&str>), how: Option<How>, taken: &mut Taken) -> Result<bool, String> {
    let d = s.device();
    let from = |source: &Source| -> Result<Box<dyn Read>, String> {
        Ok(match source {
            Source::Path(p) => Box::new(std::fs::File::open(p).map_err(|e| e.to_string())?),
            Source::Bytes(b) => Box::new(std::io::Cursor::new(ArcBytes(b.clone()))),
            Source::Own(_) | Source::Kept(_) => return Err("not for here".into()),
        })
    };
    if let Some(space) = space {
        let there = taken.of_space(d, space);
        let to = free(name, &there.names);
        if there.twice.contains(top(&to)) {
            return Err(format!("Two folders there are called {}", top(&to)));
        }
        match source {
            Source::Own(own) => {
                let c = d.read_copy()?;
                let own = crate::device::persons_file(&c, own)?;
                let from = c.reader(&own).map_err(|e| e.to_string())?;
                d.shared_queue(space, &to, &mut Counted { from, sitting: s, id })?;
            }
            _ => d.shared_queue(space, &to, &mut Counted { from: from(source)?, sitting: s, id })?,
        }
        taken.of_space(d, space).names.insert(to);
        return Ok(true);
    }
    let there = taken.has(d, name)?;
    let to = match how {
        // `there` has just read the names
        Some(How::Both) => free(name, &taken.names),
        Some(How::Version) => name.to_string(),
        _ if there => return Ok(false),
        _ => name.to_string(),
    };
    let from = from(source)?;
    // at the place it has, or the one it is given
    let at = d.with_client(|c| Ok(crate::device::persons_place(c, &to)))?;
    d.by("files").take_file(&at, &mut Counted { from, sitting: s, id })?;
    taken.names.insert(to);
    Ok(true)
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
    fn of_space(&mut self, d: &Device, space: &str) -> &mut Space {
        self.spaces.entry(space.into()).or_insert_with(|| {
            let (mut found, mut at) = (Space::default(), BTreeMap::new());
            for t in d.shared_things(space).unwrap_or_default() {
                let top = top(&t.name).to_string();
                if at.entry(top.clone()).or_insert_with(|| t.namespace.clone()) != &t.namespace {
                    found.twice.insert(top);
                }
                found.names.insert(t.name);
            }
            found
        })
    }

    fn has(&mut self, d: &Device, name: &str) -> Result<bool, String> {
        if self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.names = names_taken(&*d.read_copy()?);
            self.read = Some(Instant::now());
        }
        Ok(self.names.contains(name) || self.names.contains(&format!("{name}/")))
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
    let mut taken = Taken { names: BTreeSet::new(), read: None, spaces: BTreeMap::new() };
    loop {
        // the first of what is left; none: the next `go` begins again
        let root = s.memory(|q: &mut Queue| q.roots.first().cloned()).flatten();
        if let Some(root) = root {
            look_into(s, &root);
            s.memory(|q: &mut Queue| q.roots.retain(|r| r.n != root.n));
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
            _ => return,
        };
        let did = take(s, id, &source, (&name, space.as_deref()), how, &mut taken);
        if space.is_some() && did.is_ok() {
            give(s);
        }
        s.memory(|q: &mut Queue| {
            let Some(at) = q.items.iter().position(|i| i.id == id) else { return };
            match did {
                Ok(true) => {
                    q.done += 1;
                    q.sent += q.items[at].size;
                    q.items.remove(at);
                }
                Ok(false) => q.items[at].state = State::Exists,
                Err(why) => q.items[at].state = State::Failed(why),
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
        let mut v = queue(self, Queue::view)?;
        v["down"] = self.downloads()?;
        Ok(v)
    }

    /// Files and folders of this computer, picked or dropped by the person,
    /// into the folder `to` ("" the top)
    pub fn upload(&self, paths: Vec<PathBuf>, to: &str, space: Option<&str>) -> Result<Value, String> {
        let space = place(self, space)?;
        queue(self, |q| {
            q.fresh();
            for p in paths {
                if let Some(name) = p.file_name() {
                    let name = join(to, &name.to_string_lossy());
                    q.next += 1;
                    q.roots.push(Root { n: q.next, at: p, name, space: space.clone() });
                }
            }
        })?;
        self.uploads_go()
    }

    /// The same for files a phone's picker gave
    pub fn upload_bytes(&self, files: Vec<(String, Vec<u8>)>, to: &str, space: Option<&str>) -> Result<Value, String> {
        let space = place(self, space)?;
        queue(self, |q| {
            q.fresh();
            for (name, bytes) in files {
                let size = bytes.len() as u64;
                q.put(Source::Bytes(std::sync::Arc::new(bytes)), join(to, &name.replace('/', "-")), space.clone(), size);
            }
        })?;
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
        // a file goes beside another of its name, to a place of its own
        let there: BTreeSet<String> = self.shared_things(space)?.into_iter().map(|t| t.name).collect();
        let asked: BTreeSet<String> = self.going(names)?.iter().map(|(to, ..)| if to.contains('/') { top(to).to_string() } else { free(to, &there) }).collect();
        let asked: Vec<String> = asked.into_iter().collect();
        let to = self.shared_readers(space, &asked)?;
        Ok(json!({ "to": to.into_iter().map(|(name, readers)| json!({ "name": name, "readers": readers })).collect::<Vec<_>>() }))
    }

    /// Files and folders of the person's own, given to a shared space: a copy
    /// of each as it is now
    pub fn share(&self, names: &[String], space: &str) -> Result<Value, String> {
        let going = self.going(names)?;
        queue(self, |q| {
            q.fresh();
            for (to, own, size) in going {
                q.put(Source::Own(own), to, Some(space.into()), size);
            }
        })?;
        self.uploads_go()
    }

    /// One kept for a shared space that the space refused: its row is back,
    /// with why
    pub(crate) fn upload_refused(&self, kept: &str, space: &str, name: &str, size: u64, why: String) {
        let _ = queue(self, |q| {
            q.items.retain(|i| !matches!(&i.source, Source::Kept(k) if k == kept));
            q.put(Source::Kept(kept.into()), name.into(), Some(space.into()), size);
            if let Some(i) = q.items.back_mut() { i.state = State::Failed(why); }
            // it had been counted as done
            if q.done > 0 {
                q.done -= 1;
                q.count -= 1;
                q.sent = q.sent.saturating_sub(size);
                q.total = q.total.saturating_sub(size);
            }
        });
        self.tell_page("files");
    }

    /// One file pasted: beside one of its name, as nobody chose the name
    pub fn upload_pasted(&self, name: &str, data: &str, to: &str, space: Option<&str>) -> Result<Value, String> {
        use base64::Engine;
        let space = place(self, space)?;
        if data.len() > PASTED * 4 / 3 + 4 {
            return Err("Too large to paste".into());
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "not a file")?;
        let name = name.replace('/', "-");
        if name.trim_matches(['.', ' ']).is_empty() {
            return Err("not a file".into());
        }
        queue(self, |q| {
            q.fresh();
            let size = bytes.len() as u64;
            q.put(Source::Bytes(std::sync::Arc::new(bytes)), join(to, &name), space, size);
            if let Some(i) = q.items.back_mut() {
                i.how = Some(How::Both);
            }
        })?;
        self.uploads_go()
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
        if let Some(kept) = queue(self, |q| q.kept(id))? {
            queue(self, |q| q.drop_item(id))?;
            self.shared_again(&kept);
            if let Some(s) = self.this_sitting() { give(&s); }
            return self.uploads();
        }
        queue(self, |q| {
            if let Some(i) = q.items.iter_mut().find(|i| i.id == id && matches!(i.state, State::Failed(_))) {
                i.state = State::Waiting;
            }
        })?;
        self.uploads_go()
    }

    pub fn upload_pause(&self, on: bool) -> Result<Value, String> {
        queue(self, |q| q.paused = on)?;
        self.uploads()
    }

    /// One not added after all, or everything not in yet; what is in stays
    pub fn upload_stop(&self, id: Option<u64>) -> Result<Value, String> {
        let kept = queue(self, |q| q.items.iter().filter(|i| id.is_none_or(|id| i.id == id)).filter_map(|i| q.kept(i.id)).collect::<Vec<_>>())?;
        for k in kept { self.shared_drop(&k)?; }
        queue(self, |q| match id {
            Some(id) => q.drop_item(id),
            None => {
                q.items.clear();
                q.roots.clear();
                q.count = q.done;
                q.total = q.sent;
                q.paused = false;
            }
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
    Ok(open)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::Path;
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
        // paused and locked: nothing goes in, nothing is known after
        d.upload_pause(true).unwrap();
        std::fs::write(tmp.path().join("b.txt"), "b").unwrap();
        queue(&d, |q| { q.put(Source::Path(tmp.path().join("b.txt")), "b.txt".into(), None, 1); q.paused = true; }).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.lock(Why::Asked);
        assert!(d.uploads().is_err());
        d.unlock(PIN).unwrap();
        assert_eq!(d.uploads().unwrap()["items"], json!([]));
        assert!(text(&d, "b.txt").is_none());
    }

    // stopped while a folder is still being looked through: nothing more of it
    // comes, and the same folder given again comes whole
    #[test]
    fn a_folder_stopped_while_it_is_read_does_not_come_and_comes_whole_when_given_again() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let from = tmp.path().join("many");
        for i in 0..150 {
            std::fs::create_dir_all(from.join(format!("{i:03}"))).unwrap();
            for n in 0..60 { std::fs::write(from.join(format!("{i:03}/{n}")), "").unwrap(); }
        }
        let found = || queue(&d, |q| q.count).unwrap();
        d.upload(vec![from.clone()], "", None).unwrap();
        until("some of it is found", || found() > 0);
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        let u = d.uploads().unwrap();
        assert_eq!((&u["count"], &u["items"]), (&json!(0), &json!([])), "more of it came after Stop");
        // stopped and given again at once, before the first look has noticed
        d.upload(vec![from.clone()], "", None).unwrap();
        until("some of it is found", || found() > 0);
        d.upload_stop(None).unwrap();
        d.upload(vec![from], "", None).unwrap();
        d.upload_pause(true).unwrap();
        until("all of it is found", || queue(&d, |q| q.roots.is_empty()).unwrap());
        assert_eq!(found(), 150 * 60);
        d.upload_stop(None).unwrap();
    }

    // the page names the space it shows: with another open by then, nothing goes in
    #[test]
    fn files_go_into_the_space_the_page_names_or_nowhere() {
        use base64::Engine;
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode("p");
        let (one, two) = ("11".repeat(32), "22".repeat(32));
        d.upload_pasted("p1.txt", &data, "", None).unwrap();
        for (open, said) in [(Some(&one), None), (Some(&one), Some(&two)), (None, Some(&one))] {
            d.set_setting("space", &json!(open)).unwrap();
            let said = said.map(String::as_str);
            assert!(d.upload(vec![file.clone()], "", said).is_err());
            assert!(d.upload_pasted("p2.txt", &data, "", said).is_err());
            assert!(d.upload_bytes(vec![("b.txt".into(), b"b".to_vec())], "", said).is_err());
            d.upload_dropped(vec![file.clone()]);
            assert!(d.upload_take_dropped("", said).is_err());
            assert!(d.upload_take_dropped("", open.map(|s| s.as_str())).is_ok(), "what was dropped is not kept for later");
            assert!(quiet(&d)["items"].as_array().unwrap().is_empty());
        }
        d.set_setting("space", &json!(null)).unwrap();
        assert_eq!(text(&d, "p1.txt").as_deref(), Some("p"));
        assert!(["a.txt", "p2.txt", "b.txt"].iter().all(|n| text(&d, n).is_none()));
    }

    #[test]
    fn what_is_pasted_goes_beside_what_is_there() {
        use base64::Engine;
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        for b in ["one", "two"] { d.upload_pasted("a/b.txt", &b64(b.as_bytes()), "In", None).unwrap(); }
        assert_eq!(quiet(&d)["items"], json!([]));
        assert_eq!((text(&d, "In/a-b.txt").as_deref(), text(&d, "In/a-b (2).txt").as_deref()), (Some("one"), Some("two")));
        for (name, data) in [("x", "not base64!".to_string()), ("..", b64(b"x")), ("", b64(b"x")), ("x", "A".repeat(PASTED * 4 / 3 + 8))] {
            assert!(d.upload_pasted(name, &data, "", None).is_err(), "{name}");
        }
    }

    #[test]
    fn stopped_what_is_in_stays_and_the_rest_does_not_come() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        for n in ["one", "two"] { std::fs::write(tmp.path().join(n), n).unwrap(); }
        d.upload(vec![tmp.path().join("one")], "", None).unwrap();
        quiet(&d);
        queue(&d, |q| q.paused = true).unwrap();
        queue(&d, |q| q.put(Source::Path(tmp.path().join("two")), "two".into(), None, 3)).unwrap();
        d.uploads_go().unwrap();
        until("begun", || d.uploads().unwrap()["items"][0]["state"] == "sending");
        d.upload_stop(None).unwrap();
        until("ended", || queue(&d, |q| !q.running).unwrap());
        assert_eq!((text(&d, "one").as_deref(), text(&d, "two")), (Some("one"), None));
    }
}
