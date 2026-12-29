//! Folders of this computer whose new files go into Files by themselves
//! (docs/design/files.md, Watched folders): looked through after each unlock
//! and every few minutes while unlocked. How they are looked through is the
//! apps' shared part (commonty-shared-take, watched.rs). It goes one way:
//! nothing in a folder is changed or deleted, a file deleted there stays in
//! Files, and one deleted in Files comes back only once it is changed there.
use crate::device::{now, persons_file, Device};
use crate::files::free;
use crate::sitting::{OfSitting, Sitting};
use crate::uploads::{is_in, Taken};
use crate::uploads_folder::{self as folder, Folder, Known};
use commonty_app_core::names;
use commonty_shared_take::watched::{New, Progress, Take, Watched};
use commonty_storage::boxes::atomic_write;
use commonty_storage::client::{Client, Since, ALLOWANCE_FULL};
use commonty_storage::keys::seal_to;
use commonty_storage::{kept, VersionId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Its name in the device's folder
const KEPT: &str = "from-folders";

mod same;

/// Where a file went that came from here: its place in storage and the version
/// made of it, which is followed through renames; and when the file on the
/// disk was made, which another saved in its place does not have
#[derive(Clone, Serialize, Deserialize)]
struct Got {
    at: String,
    device: u64,
    seq: u64,
    born: Option<Duration>,
}

#[derive(Default)]
struct Pass {
    now: Progress,
    going: bool,
    // what is kept is read, changed and written by one at a time
    turn: Arc<Mutex<()>>,
}
impl OfSitting for Pass {
    const APP: &'static str = "files";
}

/// What is kept of them, sealed on this device
#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    watched: Watched,
    #[serde(default)]
    got: BTreeMap<PathBuf, Got>,
    /// what each folder is called in Files, and what it is known by there
    #[serde(default)]
    dirs: BTreeMap<PathBuf, (String, Known)>,
}

impl Kept {
    // what a pass got to know, for the folders there are now
    fn learn(&mut self, known: &Watched, got: &BTreeMap<PathBuf, Got>, dirs: &BTreeMap<PathBuf, (String, Known)>) {
        self.watched.learn(known);
        (self.got, self.dirs) = (got.clone(), dirs.clone());
        self.only_watched();
    }

    fn only_watched(&mut self) {
        let of = |p: &PathBuf| self.watched.folders().iter().any(|f| p.starts_with(f));
        self.got.retain(|p, _| of(p));
        self.dirs.retain(|p, _| of(p));
    }
}

fn read(device: &Device) -> Result<Kept, String> {
    let key = device.read_copy()?.device_key();
    let path = device.dir.join(KEPT);
    let Some(sealed) = kept::read(&path).map_err(|e| e.to_string())? else { return Ok(Kept::default()) };
    let plain = Zeroizing::new(key.unseal(&sealed).map_err(|e| format!("the watched folders do not open: {e}"))?);
    serde_json::from_slice(&plain).map_err(|e| format!("the watched folders do not read: {e}"))
}

fn change<R>(sitting: &Sitting, how: impl FnOnce(&mut Kept) -> Result<R, String>) -> Result<R, String> {
    let device = sitting.device();
    let turn = sitting.memory(|p: &mut Pass| p.turn.clone()).ok_or("locked")?;
    let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = read(device)?;
    let r = how(&mut k)?;
    let plain = Zeroizing::new(serde_json::to_vec(&k).map_err(|e| e.to_string())?);
    let sealed = seal_to(&device.read_copy()?.device_key().seal_public(), &plain).map_err(|e| e.to_string())?;
    atomic_write(&device.dir, KEPT, &sealed, None).map_err(|e| e.to_string())?;
    Ok(r)
}

fn called(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Written by a program for itself, or not whole yet
fn is_scrap(name: &str) -> bool {
    let low = name.to_lowercase();
    name.starts_with("~$") || ["desktop.ini", "thumbs.db"].contains(&low.as_str()) || [".part", ".crdownload", ".download", ".partial", ".tmp"].iter().any(|e| low.ends_with(e))
}

impl Device {
    /// The folders by name, and how it is going
    pub fn folders(&self) -> Result<Value, String> {
        let now = self.this_sitting().and_then(|s| s.memory(|p: &mut Pass| p.now.clone())).ok_or("locked")?;
        Ok(read(self)?.watched.view(&now))
    }

    /// Folders the person picked; what is in them begins to come in now.
    /// `never`: where Files itself is a folder, which would come into itself
    pub fn folders_add(&self, folders: Vec<PathBuf>, never: &[PathBuf]) -> Result<Value, String> {
        let real = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let own: Vec<PathBuf> = never.iter().chain([&self.dir]).map(real).collect();
        change(&self.this_sitting().ok_or("locked")?, |k| {
            for f in &folders {
                if f.to_str().is_none() {
                    return Err(format!("{}: a name this app cannot read", called(f)));
                }
                if f.file_name().is_none() {
                    return Err("Pick a folder, not a whole disk".into());
                }
                if own.iter().any(|o| real(f).starts_with(o)) {
                    return Err(format!("{} is Commonty's own folder", called(f)));
                }
                // a file in both would come in twice
                if let Some(other) = k.watched.folders().iter().find(|o| *o != f && (f.starts_with(o) || o.starts_with(f))) {
                    return Err(if f.starts_with(other) { format!("{} is in {}, which is looked through already", called(f), called(other)) }
                        else { format!("{} is in {} and is looked through already. Stop it first", called(other), called(f)) });
                }
                k.watched.add(vec![f.clone()]);
            }
            Ok(())
        })?;
        self.folders_look(never);
        self.folders()
    }

    /// No longer looked through; what came from it stays
    pub fn folders_stop(&self, at: usize) -> Result<Value, String> {
        change(&self.this_sitting().ok_or("locked")?, |k| {
            k.watched.remove(at);
            k.only_watched();
            Ok(())
        })?;
        self.folders()
    }

    /// Looked through, behind the window
    pub fn folders_look(&self, never: &[PathBuf]) {
        if !self.dir.join(KEPT).exists() {
            return;
        }
        let never = never.to_vec();
        self.behind("files", move |s| if let Err(e) = pass(s, &never, now() as i64) { eprintln!("files: the watched folders wait: {e}") });
    }
}

/// Nothing without a folder, or while it goes already
fn pass(sitting: &Sitting, never: &[PathBuf], now: i64) -> Result<(), String> {
    let device = sitting.device();
    let Kept { mut watched, got, dirs } = read(device)?;
    if watched.folders().is_empty() || sitting.memory(|p: &mut Pass| std::mem::replace(&mut p.going, true)) != Some(false) {
        return Ok(());
    }
    let real = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
    let taking = Taking {
        sitting,
        folders: watched.folders().to_vec(),
        // as they are named below the folders picked, and as they are
        never: never.iter().chain([&device.dir]).flat_map(|p| [p.clone(), real(p)]).collect(),
        got: RefCell::new(got),
        dirs: RefCell::new(dirs),
        taken: RefCell::default(),
        unread: RefCell::default(),
        full: Cell::new(false),
        new: Cell::new(false),
        noted: Cell::new((Instant::now(), Duration::ZERO)),
    };
    watched.pass(now, &taking);
    taking.note(&watched);
    sitting.memory(|p: &mut Pass| p.going = false);
    if taking.new.get() && sitting.now() {
        device.tell_page("files");
    }
    Ok(())
}

struct Taking<'a> {
    sitting: &'a Sitting,
    folders: Vec<PathBuf>,
    never: Vec<PathBuf>,
    got: RefCell<BTreeMap<PathBuf, Got>>,
    dirs: RefCell<BTreeMap<PathBuf, (String, Known)>>,
    taken: RefCell<Taken>,
    // files whose names are no text: they cannot be kept here, and are said
    unread: RefCell<BTreeSet<String>>,
    // no room: the rest would fail one by one
    full: Cell<bool>,
    new: Cell<bool>,
    // when it was noted last, and how long that took
    noted: Cell<(Instant, Duration)>,
}

impl Take for Taking<'_> {
    fn wants(&self, path: &Path) -> bool {
        if self.never.iter().any(|n| path.starts_with(n)) || is_scrap(&called(path)) {
            return false;
        }
        if path.to_str().is_none() {
            self.unread.borrow_mut().insert(format!("{}: a name this app cannot read", called(path)));
            return false;
        }
        true
    }
    // what the person uploads by hand goes first: the rest comes in the next pass
    fn going(&self) -> bool {
        self.sitting.now() && !self.full.get() && !self.sitting.device().taking_in()
    }
    fn take(&self, new: New) -> Result<(), String> {
        self.file(&new).map_err(|e| format!("{}: {e}", new.name))
    }
    // written whole each time: with very many files it is done less often. What
    // a crash leaves out is found again by its bytes (`file`)
    fn keep(&self, known: &Watched) {
        let (last, took) = self.noted.get();
        if last.elapsed() > Duration::from_secs(1).max(20 * took) { self.note(known); }
    }
    fn progress(&self, now: &Progress) {
        let mut now = now.clone();
        now.failed.extend(self.unread.borrow().iter().cloned());
        self.sitting.memory(|p: &mut Pass| p.now = now);
    }
}

impl Taking<'_> {
    fn note(&self, known: &Watched) {
        let (began, got, dirs) = (Instant::now(), self.got.borrow(), self.dirs.borrow());
        if let Err(e) = change(self.sitting, |k| { k.learn(known, &got, &dirs); Ok(()) }) {
            eprintln!("files: what came from the watched folders is not noted yet: {e}");
        }
        self.noted.set((Instant::now(), began.elapsed()));
    }

    fn file(&self, new: &New) -> Result<(), String> {
        let d = self.sitting.device();
        let born = born(&new.path);
        // changed here: the next version of what came from it, wherever that
        // is called to, and beside what was changed there since
        let got = self.got.borrow().get(&new.path).cloned();
        if let Some(got) = got {
            let (at, base) = {
                let c = d.read_copy()?;
                let (at, base) = c.followed(&got.at, VersionId { device: got.device, seq: got.seq });
                let there = base.map_or_else(|| !c.heads_of(&at).is_empty(), |b| c.since(&at, b) != Since::Gone);
                if there && same_one(&c, &got, new, born) { (Some(at), base) } else { (None, None) }
            };
            if let Some(at) = at {
                let id = self.store(new, &at, base)?;
                self.got.borrow_mut().insert(new.path.clone(), Got { at, device: id.device, seq: id.seq, born });
                return Ok(());
            }
        }
        let (Some(root), Some(dir)) = (self.folders.iter().find(|f| new.path.starts_with(f)), new.path.parent()) else { return Ok(()) };
        let mut above = Vec::new();
        let name = self.dir(root, dir, &mut above)? + &new.name;
        let mut taken = self.taken.borrow_mut();
        // there with the same bytes, as after a crash or when the folder was
        // looked through before: that is the one, by its name or beside it
        taken.has(d, &name)?;
        let beside = std::iter::once(name.clone()).chain((2..).map(|n| names::numbered(&name, n)));
        let there = beside.take_while(|n| taken.names.contains(n)).find(|n| is_in(d, n, &new.path));
        let (at, id) = if let Some(name) = there {
            let c = d.read_copy()?;
            let v = c.resolve(&persons_file(&c, &name)?).map_err(|e| e.to_string())?.clone();
            (String::from_utf8_lossy(&v.path).into_owned(), v.id)
        } else {
            let to = free(&name, &taken.names);
            let at = d.place(&*d.read_copy()?, &to)?;
            let id = self.store(new, &at, None)?;
            taken.names.insert(to);
            (at, id)
        };
        self.got.borrow_mut().insert(new.path.clone(), Got { at, device: id.device, seq: id.seq, born });
        let c = d.read_copy()?;
        for (dir, name) in above {
            if let Some(known) = folder::know(&c, &name) { self.dirs.borrow_mut().insert(dir, (name, known)); }
        }
        Ok(())
    }

    /// What `dir` is called in Files now, with a slash: where it was renamed or
    /// moved there, what is new in it goes along. `above` gets those that
    /// nothing is known of yet
    fn dir(&self, root: &Path, dir: &Path, above: &mut Vec<(PathBuf, String)>) -> Result<String, String> {
        let d = self.sitting.device();
        let known = self.dirs.borrow().get(dir).cloned();
        if let Some((mut name, mut known)) = known {
            // bounded: a hostile catalog could rename in a ring
            for _ in 0..100 {
                let found = folder::find(&*d.read_copy()?, &name, &known);
                match found {
                    Folder::Here(now) => {
                        self.dirs.borrow_mut().insert(dir.into(), (name.clone(), now));
                        return Ok(name);
                    }
                    Folder::Now(to, now, left) => {
                        if d.arranges() && !left.is_empty() {
                            d.by("files").with_client_mut_bg(|c| folder::take_along(c, &name, &to, &left))?;
                        }
                        (name, known) = (to, now);
                    }
                    Folder::Gone => break,
                }
            }
            self.dirs.borrow_mut().remove(dir);
        }
        let own = called(dir) + "/";
        let name = match dir.parent().filter(|_| dir != root) {
            Some(up) => self.dir(root, up, above)? + &own,
            None => own,
        };
        above.push((dir.into(), name.clone()));
        Ok(name)
    }

    fn store(&self, new: &New, at: &str, base: Option<VersionId>) -> Result<VersionId, String> {
        let d = self.sitting.device();
        let from = File::open(&new.path).map_err(|e| e.to_string())?;
        let refused = d.refused_for_room();
        let id = d.take_file_by(Some("files"), at, Some(base), &mut Whole { from, new, sitting: self.sitting, read: 0 }).inspect_err(|why| {
            if why.ends_with(ALLOWANCE_FULL) || d.refused_for_room() > refused { self.full.set(true); }
        })?;
        self.new.set(true);
        Ok(id)
    }
}

fn born(p: &Path) -> Option<Duration> {
    std::fs::metadata(p).ok()?.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()
}

// whether `new` is still the document that was taken (same.rs). Where the
// bytes of that cannot be had, or not soon, it is not: a scan that waited for
// them would be lost, as the next one is saved over it
fn same_one(c: &Client, got: &Got, new: &New, born: Option<Duration>) -> bool {
    let stayed = born.is_some() && born == got.born;
    if same::worked_on(&new.name, stayed) {
        return true;
    }
    let Ok(was) = c.reader_of(&got.at, VersionId { device: got.device, seq: got.seq }) else { return false };
    let Ok(mut is) = File::open(&new.path) else { return false };
    same::same(stayed, &mut Soon { of: was, until: Instant::now() + SOON }, &mut is).unwrap_or(false)
}

const SOON: Duration = Duration::from_secs(30);

// no longer read once the time is over: a slow box may take hours for a film
struct Soon<R> {
    of: R,
    until: Instant,
}
impl<R: Read> Read for Soon<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if Instant::now() > self.until { return Err(std::io::ErrorKind::TimedOut.into()); }
        self.of.read(buf)
    }
}
impl<R: Seek> Seek for Soon<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.of.seek(to)
    }
}

// the file's bytes, an error where it is no longer the one that was looked at:
// some of it old and some new is no file
struct Whole<'a> {
    from: File,
    new: &'a New,
    sitting: &'a Sitting,
    read: u64,
}

impl Read for Whole<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.sitting.now() {
            return Err(std::io::Error::other("locked"));
        }
        let most = buf.len().min(1 << 20);
        let n = self.from.read(&mut buf[..most])?;
        self.read += n as u64;
        if n == 0 {
            let m = self.from.metadata()?;
            let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs() as i64);
            if (self.read, m.len(), modified) != (self.new.size, self.new.size, self.new.modified) {
                return Err(std::io::Error::other("changed while it was read"));
            }
        }
        Ok(n)
    }
}

#[cfg(all(test, unix))]
mod tests;
