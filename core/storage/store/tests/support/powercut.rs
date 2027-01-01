//! A power cut, a full disk and a failing flush, under the real store.
//!
//! The crash tests in `crash.rs` stop the writer at a step it declares; what it
//! wrote stays in the page cache, so a missing flush costs nothing there. Here
//! the store runs unchanged in a child process under `strace`, its system calls
//! are replayed into a model of a disk, and every disk a power cut could leave
//! is built and opened. `strace` also fails chosen calls (`ENOSPC`, `EIO`) or
//! kills the process at one, for real, with no hook in the product.
//!
//! Two disks. `Strict` is what POSIX promises: a file's bytes are durable after
//! its `fsync`, a name after its directory's, and anything else may or may not
//! be there, each on its own. `Ordered` is a journalling file system (ZFS,
//! ext4): names change in order, so the ones that survive are a prefix, and any
//! `fsync` commits all of them; unsynced bytes may still be lost.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use tempfile::TempDir;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Disk {
    Strict,
    Ordered,
}

#[derive(Clone, Debug)]
pub enum Event {
    Mkdir(PathBuf),
    /// A new name for an inode: a create or a link
    Add(PathBuf, usize),
    Move(PathBuf, PathBuf, usize),
    Remove(PathBuf),
    Write(usize, usize, Vec<u8>),
    Truncate(usize, usize),
    SyncFile(usize),
    SyncDir(PathBuf),
    /// A file the child made outside the store: it says how far it got
    Mark(String),
}

/// One traced call that touched the store: which call of its kind it was in its
/// thread, which is how `strace` names the call to fail
#[derive(Clone, Debug)]
pub struct Call {
    pub name: String,
    pub nth: usize,
    /// How many changes the disk and the marks had before the call, and
    /// after it: two calls that agree leave a killed box the same disk
    pub changes: (usize, usize),
}

pub struct Trace {
    pub events: Vec<Event>,
    pub calls: Vec<Call>,
    /// Whether a fault asked for was really put into a call on the store
    pub injected: bool,
}

const TRACED: &str = "openat,write,pwrite64,writev,pwritev,copy_file_range,lseek,ftruncate,fsync,fdatasync,\
rename,renameat,renameat2,link,linkat,unlink,unlinkat,mkdir,mkdirat,rmdir";

/// What was on the disk before the child began, all of it durable
#[derive(Clone, Default)]
pub struct Image {
    /// None for a directory
    pub tree: BTreeMap<PathBuf, Option<usize>>,
    pub files: Vec<Vec<u8>>,
}

impl Image {
    /// The tree at `root`, one inode for names hard linked together
    pub fn of(root: &Path) -> Image {
        let mut image = Image::default();
        let mut seen = HashMap::new();
        image.tree.insert(PathBuf::new(), None);
        let mut todo = vec![root.to_path_buf()];
        while let Some(dir) = todo.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                if meta.is_dir() {
                    image.tree.insert(name, None);
                    todo.push(path);
                } else {
                    let ino = *seen.entry(meta.ino()).or_insert_with(|| {
                        image.files.push(fs::read(&path).unwrap());
                        image.files.len() - 1
                    });
                    image.tree.insert(name, Some(ino));
                }
            }
        }
        image
    }

    /// Names and bytes, for comparing two disks
    pub fn contents(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        self.tree.iter().map(|(p, i)| (p.clone(), i.map(|i| self.files[i].clone()))).collect()
    }

    /// A fresh directory holding this disk
    pub fn materialize(&self, root: &Path) {
        let mut made: HashMap<usize, PathBuf> = HashMap::new();
        for (name, node) in &self.tree {
            let path = root.join(name);
            match node {
                None => fs::create_dir_all(&path).unwrap(),
                Some(ino) => match made.get(ino) {
                    Some(first) => fs::hard_link(first, &path).unwrap(),
                    None => {
                        fs::write(&path, &self.files[*ino]).unwrap();
                        made.insert(*ino, path);
                    }
                },
            }
        }
    }
}

/// Runs `command` under `strace` and returns its log. `faults` are its
/// `-e inject=` expressions
pub fn strace(command: &Command, faults: &[String], log: &Path) -> String {
    let mut strace = Command::new("strace");
    strace.args(["-f", "-y", "-xx", "-s", "2000000", "-o"]).arg(log);
    strace.arg("-e").arg(format!("trace={TRACED}"));
    // the kernel stops only at the traced calls, a quarter off the run time;
    // under it strace 6.8 does not land its kills
    if !faults.iter().any(|f| f.contains("signal=")) {
        strace.arg("--seccomp-bpf");
    }
    for fault in faults {
        strace.arg("-e").arg(format!("inject={fault}"));
    }
    strace.arg(command.get_program()).args(command.get_args());
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            strace.env(key, value);
        }
    }
    let out = strace.output().expect("strace is needed for the power cut tests (apt install strace)");
    assert!(
        out.status.success() || faults.iter().any(|f| f.contains("signal=")),
        "the child failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    fs::read_to_string(log).unwrap()
}

fn unhex(s: &str) -> Vec<u8> {
    s.as_bytes()
        .chunks(4)
        .map(|c| {
            assert!(c.len() == 4 && c.starts_with(b"\\x"), "not a hex string: {s}");
            u8::from_str_radix(std::str::from_utf8(&c[2..]).unwrap(), 16).unwrap()
        })
        .collect()
}

fn path_of(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(String::from_utf8(bytes).expect("a path"))
}

/// `"\x.."` as bytes
fn string(arg: &str) -> Vec<u8> {
    assert!(!arg.ends_with("..."), "strace cut a string short");
    unhex(arg.trim_matches('"'))
}

/// `3<\x..>` as the descriptor's path
fn of_fd(arg: &str) -> Option<PathBuf> {
    let (_, rest) = arg.split_once('<')?;
    let inner = rest.split('>').next()?;
    inner.starts_with("\\x").then(|| path_of(unhex(inner)))
}

/// A path argument, against its directory descriptor if it is relative
fn at(dir: Option<&str>, arg: &str) -> PathBuf {
    let path = path_of(string(arg));
    match dir.and_then(of_fd) {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path,
    }
}

/// The log of one child, or of one after another on the same store, as one
/// history. `store` is the directory modelled, `marks` where the child says
/// how far it got
pub fn parse(log: &str, store: &Path, marks: &Path, before: &Image) -> Trace {
    let mut names = before.tree.clone();
    let mut files = before.files.len();
    let mut lengths: Vec<usize> = before.files.iter().map(Vec::len).collect();
    // each open descriptor: its inode, where it writes next, and whether it appends
    let mut offsets: HashMap<i64, (usize, usize, bool)> = HashMap::new();
    let mut open: HashMap<String, String> = HashMap::new();
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    let mut out = Trace { events: Vec::new(), calls: Vec::new(), injected: false };
    let inside = |p: &Path| p.strip_prefix(store).ok().map(Path::to_path_buf);

    for line in log.lines() {
        let Some((pid, rest)) = line.split_once(' ') else { continue };
        let rest = rest.trim_start();
        if let Some(head) = rest.strip_suffix(" <unfinished ...>") {
            open.insert(pid.into(), head.into());
            continue;
        }
        let joined;
        let rest = match rest.strip_prefix("<... ") {
            Some(tail) => {
                let Some(head) = open.remove(pid) else { continue };
                joined = head + tail.split_once(" resumed>").map_or("", |(_, t)| t);
                joined.as_str()
            }
            None => rest,
        };
        let Some((name, rest)) = rest.split_once('(') else { continue };
        let Some((args, result)) = rest.rsplit_once(" = ") else { continue };
        let args: Vec<&str> = args.trim_end().trim_end_matches(')').split(", ").collect();
        let nth = {
            let n = counts.entry((pid.into(), name.into())).or_default();
            *n += 1;
            *n
        };
        let failed = result.starts_with('-') || result.starts_with('?');
        let touched: Option<PathBuf> = match name {
            "openat" => Some(at(Some(args[0]), args[1])),
            "write" | "pwrite64" | "writev" | "pwritev" | "fsync" | "fdatasync" | "ftruncate" | "lseek" => of_fd(args[0]),
            "mkdir" | "rmdir" | "unlink" => Some(at(None, args[0])),
            "mkdirat" | "unlinkat" => Some(at(Some(args[0]), args[1])),
            "rename" | "link" => Some(at(None, args[1])),
            "renameat" | "renameat2" | "linkat" => Some(at(Some(args[2]), args[3])),
            "copy_file_range" => of_fd(args[2]),
            _ => None,
        };
        let Some(full) = touched else { continue };
        if let Ok(mark) = full.strip_prefix(marks) {
            if name == "openat" && !failed && line.contains("O_CREAT") {
                out.events.push(Event::Mark(mark.to_string_lossy().into_owned()));
            }
            continue;
        }
        let Some(path) = inside(&full) else { continue };
        if result.contains("(INJECTED)") || result.starts_with('?') {
            out.injected = true;
        }
        if name != "lseek" {
            let so_far = out.events.len();
            out.calls.push(Call { name: name.into(), nth, changes: (so_far, so_far) });
        }
        if failed {
            continue;
        }
        let ret: i64 = result.split(['<', ' ']).next().unwrap().parse().unwrap_or(0);
        let fd = |arg: &str| arg.split('<').next().unwrap().parse::<i64>().unwrap();
        match name {
            "openat" => {
                let flags = args[2];
                let ino = match names.get(&path) {
                    Some(Some(ino)) => {
                        let ino = *ino;
                        if flags.contains("O_TRUNC") {
                            lengths[ino] = 0;
                            out.events.push(Event::Truncate(ino, 0));
                        }
                        ino
                    }
                    Some(None) => {
                        offsets.remove(&ret);
                        continue;
                    }
                    None => {
                        assert!(flags.contains("O_CREAT"), "opened a file the model has not: {path:?}");
                        names.insert(path.clone(), Some(files));
                        out.events.push(Event::Add(path.clone(), files));
                        lengths.push(0);
                        files += 1;
                        files - 1
                    }
                };
                offsets.insert(ret, (ino, 0, flags.contains("O_APPEND")));
            }
            "write" | "pwrite64" => {
                let data = string(args[1])[..ret as usize].to_vec();
                let held = offsets.get_mut(&fd(args[0])).expect("a write to a file not seen opened");
                let from = match name {
                    "pwrite64" => args[3].parse().unwrap(),
                    _ if held.2 => lengths[held.0],
                    _ => held.1,
                };
                if name == "write" {
                    held.1 = from + data.len();
                }
                lengths[held.0] = lengths[held.0].max(from + data.len());
                out.events.push(Event::Write(held.0, from, data));
            }
            "writev" | "pwritev" | "copy_file_range" => panic!("the model has no {name}: add it"),
            "lseek" => {
                if let Some(held) = offsets.get_mut(&fd(args[0])) {
                    held.1 = ret as usize;
                }
            }
            "ftruncate" => {
                let ino = offsets[&fd(args[0])].0;
                let len = args[1].parse().unwrap();
                lengths[ino] = len;
                out.events.push(Event::Truncate(ino, len));
            }
            "fsync" | "fdatasync" => match names.get(&path) {
                Some(None) => out.events.push(Event::SyncDir(path)),
                _ => out.events.push(Event::SyncFile(offsets[&fd(args[0])].0)),
            },
            "mkdir" | "mkdirat" => {
                names.insert(path.clone(), None);
                out.events.push(Event::Mkdir(path));
            }
            "unlink" | "unlinkat" | "rmdir" => {
                names.remove(&path);
                out.events.push(Event::Remove(path));
            }
            "link" | "linkat" | "rename" | "renameat" | "renameat2" => {
                let from = if args.len() >= 4 { at(Some(args[0]), args[1]) } else { at(None, args[0]) };
                let from = inside(&from).expect("a name moved into the store from outside");
                let ino = names[&from].expect("a directory moved");
                if name.starts_with("link") {
                    names.insert(path.clone(), Some(ino));
                    out.events.push(Event::Add(path, ino));
                } else if names.get(&path) != Some(&Some(ino)) {
                    names.remove(&from);
                    names.insert(path.clone(), Some(ino));
                    out.events.push(Event::Move(from, path, ino));
                }
            }
            _ => {}
        }
        if name != "lseek" {
            out.calls.last_mut().expect("pushed above").changes.1 = out.events.len();
        }
    }
    out
}

/// A disk part way through a trace: what is durable and what may be lost
#[derive(Clone)]
pub struct Replay {
    disk: Disk,
    start: BTreeMap<PathBuf, Option<usize>>,
    /// Bytes as they read now, and as last flushed
    live: Vec<Vec<u8>>,
    durable: Vec<Vec<u8>>,
    /// Changes of names, in order, each with whether a flush has committed it
    names: Vec<(Event, bool)>,
    /// Directories made under this path count as flushed: a known fault put
    /// aside so the rest is still checked
    assumed: Option<&'static str>,
}

impl Replay {
    pub fn new(disk: Disk, before: &Image) -> Replay {
        Replay {
            disk,
            start: before.tree.clone(),
            live: before.files.clone(),
            durable: before.files.clone(),
            names: Vec::new(),
            assumed: None,
        }
    }

    fn file(&mut self, ino: usize) {
        while self.live.len() <= ino {
            self.live.push(Vec::new());
            self.durable.push(Vec::new());
        }
    }

    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Mkdir(p) => {
                let durable = self.assumed.is_some_and(|under| p.starts_with(under));
                self.names.push((event.clone(), durable));
            }
            Event::Remove(_) | Event::Move(..) => self.names.push((event.clone(), false)),
            Event::Add(_, ino) => {
                self.file(*ino);
                self.names.push((event.clone(), false));
            }
            Event::Write(ino, at, data) => {
                let file = &mut self.live[*ino];
                if file.len() < at + data.len() {
                    file.resize(at + data.len(), 0);
                }
                file[*at..at + data.len()].copy_from_slice(data);
            }
            Event::Truncate(ino, len) => self.live[*ino].resize(*len, 0),
            Event::SyncFile(ino) => {
                self.durable[*ino] = self.live[*ino].clone();
                if self.disk == Disk::Ordered {
                    self.names.iter_mut().for_each(|n| n.1 = true);
                }
            }
            Event::SyncDir(dir) => {
                if self.disk == Disk::Ordered {
                    self.names.iter_mut().for_each(|n| n.1 = true);
                }
                let here = |p: &Path| p.parent() == Some(dir.as_path());
                for (event, durable) in &mut self.names {
                    *durable |= match event {
                        Event::Mkdir(p) | Event::Add(p, _) | Event::Remove(p) => here(p),
                        Event::Move(from, to, _) => here(from) || here(to),
                        _ => false,
                    };
                }
            }
            Event::Mark(_) => {}
        }
    }

    /// The disk with the durable names and those of `kept`, unsynced bytes
    /// lost (0), half written (1) or all there (2)
    fn image(&self, kept: &dyn Fn(usize) -> bool, data: u8) -> Image {
        let mut tree = self.start.clone();
        let mut pending = 0;
        for (event, durable) in &self.names {
            if !durable {
                pending += 1;
                if !kept(pending - 1) {
                    continue;
                }
            }
            let held = |tree: &BTreeMap<PathBuf, Option<usize>>, p: &Path| tree.get(p.parent().unwrap()) == Some(&None);
            match event {
                Event::Mkdir(p) => {
                    if held(&tree, p) {
                        tree.insert(p.clone(), None);
                    }
                }
                Event::Add(p, ino) => {
                    if held(&tree, p) {
                        tree.insert(p.clone(), Some(*ino));
                    }
                }
                Event::Remove(p) => {
                    tree.remove(p);
                }
                Event::Move(from, to, ino) => {
                    if tree.get(from) == Some(&Some(*ino)) {
                        tree.remove(from);
                    }
                    if held(&tree, to) {
                        tree.insert(to.clone(), Some(*ino));
                    }
                }
                _ => unreachable!(),
            }
        }
        let files = self
            .live
            .iter()
            .zip(&self.durable)
            .map(|(live, durable)| match data {
                0 => durable.clone(),
                2 => live.clone(),
                // the same, or cut shorter and written anew
                _ if live.len() <= durable.len() => live.clone(),
                _ => live[..durable.len() + live.len().saturating_sub(durable.len()) / 2].to_vec(),
            })
            .collect();
        // a directory that did not survive takes what was in it, whatever
        // became of those names (a parent sorts before its children)
        let mut reached = BTreeMap::new();
        for (path, node) in tree {
            if path.parent().is_none_or(|p| reached.get(p) == Some(&None)) {
                reached.insert(path, node);
            }
        }
        Image { tree: reached, files }
    }

    /// The disk if nothing is lost
    pub fn whole(&self) -> Image {
        self.image(&|_| true, 2)
    }

    /// The disks a power cut now could leave. `Strict`: none of the unflushed
    /// names, all, all but one, or one alone; `Ordered`: every prefix
    pub fn cuts(&self) -> Vec<Image> {
        let pending = self.names.iter().filter(|n| !n.1).count();
        let mut sets: BTreeSet<Vec<bool>> = BTreeSet::new();
        match self.disk {
            Disk::Strict => {
                sets.insert(vec![false; pending]);
                sets.insert(vec![true; pending]);
                for one in 0..pending {
                    sets.insert((0..pending).map(|i| i == one).collect());
                    sets.insert((0..pending).map(|i| i != one).collect());
                }
            }
            Disk::Ordered => sets.extend((0..=pending).map(|n| (0..pending).map(|i| i < n).collect())),
        }
        let torn = self.live != self.durable;
        let mut out = Vec::new();
        for set in &sets {
            for data in if torn { 0..3 } else { 2..3 } {
                out.push(self.image(&|i| set[i], data));
            }
        }
        out
    }
}

/// A file system in memory where there is one: flushes cost nothing
pub fn scratch() -> TempDir {
    let shm = Path::new("/dev/shm");
    if shm.is_dir() { TempDir::new_in(shm) } else { TempDir::new() }.unwrap()
}

/// The child's side: each step from `POWERCUT_FROM` on, marked before and
/// after. A step that fails is made once more, as whoever sent it would
pub fn drive<S>(steps: usize, open: impl Fn(&Path) -> std::io::Result<S>, step: impl Fn(&S, usize) -> std::io::Result<()>) {
    let Ok(root) = std::env::var("POWERCUT_STORE") else { return };
    let marks = PathBuf::from(std::env::var("POWERCUT_MARKS").unwrap());
    let from: usize = std::env::var("POWERCUT_FROM").unwrap().parse().unwrap();
    let mark = |m: String| fs::write(marks.join(m), "").unwrap();
    pad(&marks);
    let mut store = open(Path::new(&root));
    for k in from..steps {
        for _ in 0..2 {
            if store.is_err() {
                store = open(Path::new(&root));
            }
            let Ok(store) = &store else { continue };
            mark(format!("{k}.start"));
            match step(store, k) {
                Ok(()) => {
                    mark(format!("{k}.ok"));
                    break;
                }
                Err(e) => eprintln!("step {k}: {e}"),
            }
        }
    }
}

/// `strace` counts the calls to break in each thread by itself. The store's
/// thread makes more of each kind first than the test runner's own thread ever
/// does (`elsewhere`), so a fault lands in the store and nowhere else
fn pad(marks: &Path) {
    use std::io::Write;
    let dir = marks.parent().unwrap().join("pad");
    fs::create_dir_all(&dir).unwrap();
    let more: u64 = std::env::var("POWERCUT_PAD").unwrap().parse().unwrap();
    for i in 0..more {
        let (a, b, d) = (dir.join("a"), dir.join("b"), dir.join("d"));
        let mut f = fs::File::create(&a).unwrap();
        f.write_all(b"pad").unwrap();
        f.sync_all().unwrap();
        f.sync_data().unwrap();
        f.set_len(i % 2).unwrap();
        fs::hard_link(&a, &b).unwrap();
        fs::rename(&b, &d).unwrap();
        fs::remove_file(&d).unwrap();
        fs::create_dir(&d).unwrap();
        fs::remove_dir(&d).unwrap();
        fs::remove_file(&a).unwrap();
    }
}

/// The most calls of one kind any thread of the child makes when it has nothing
/// to do: most are the search for its libraries, one for each directory of a
/// long `LD_LIBRARY_PATH`, before the store is even begun
fn elsewhere() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| {
        let dir = scratch();
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "driver", "--test-threads=1", "--nocapture"]);
        let log = strace(&child, &[], &dir.path().join("strace"));
        let mut counts: HashMap<(&str, &str), usize> = HashMap::new();
        for (pid, rest) in log.lines().filter_map(|l| l.split_once(' ')) {
            if let Some((name, _)) = rest.trim_start().split_once('(').filter(|(name, _)| !name.contains(' ')) {
                *counts.entry((pid, name)).or_default() += 1;
            }
        }
        counts.into_values().max().expect("the child opens its own libraries")
    })
}

/// What one test file holds a store to
pub trait Promises: Sync {
    /// What the promises allow of a disk, by how far the writes had got
    type Allowed: Clone + Hash + Send + Sync;
    /// The disk before the child begins, laid out at `store`, and what else
    /// the child is told. `dir` is beside the store, for the child to read
    fn prepare(&self, dir: &Path, store: &Path) -> Vec<(&'static str, String)>;
    fn take(&self, allowed: &mut Self::Allowed, mark: &str);
    /// The disk opened as a box, and every promise it broke
    fn broken(&self, image: &Image, allowed: &Self::Allowed) -> Vec<String>;
    /// `Replay`'s directories to count as flushed
    fn assumed(&self) -> Option<&'static str> {
        None
    }
}

pub struct Bench {
    env: Vec<(&'static str, String)>,
    dir: TempDir,
    store: PathBuf,
    marks: PathBuf,
    before: Image,
}

impl Bench {
    pub fn new(on: &impl Promises) -> Bench {
        let dir = scratch();
        let store = dir.path().join("box");
        let marks = dir.path().join("marks");
        fs::create_dir(&marks).unwrap();
        let env = on.prepare(dir.path(), &store);
        let before = Image::of(&store);
        Bench { env, dir, store, marks, before }
    }

    /// Runs this test binary's `driver` test under `strace`
    pub fn run(&self, from: usize, faults: &[String]) -> String {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "driver", "--test-threads=1", "--nocapture"]);
        child.env("POWERCUT_STORE", &self.store).env("POWERCUT_MARKS", &self.marks).env("POWERCUT_FROM", from.to_string());
        child.env("POWERCUT_PAD", (elsewhere() + 20).to_string());
        child.envs(self.env.iter().map(|(k, v)| (*k, v.as_str())));
        strace(&child, faults, &self.dir.path().join("strace"))
    }

    /// The history of those logs, checked to have left the disk the store has:
    /// a call the model does not know would show here
    pub fn history(&self, logs: &str) -> Trace {
        let traced = parse(logs, &self.store, &self.marks, &self.before);
        let mut replay = Replay::new(Disk::Ordered, &self.before);
        traced.events.iter().for_each(|e| replay.apply(e));
        assert_eq!(replay.whole().contents(), Image::of(&self.store).contents(), "the model's disk is not the disk");
        traced
    }
}

/// Cuts the power after every event of the trace (`every`) or after its last:
/// what broke, how many disks were opened and how far the writes got
pub fn cut<P: Promises>(on: &P, bench: &Bench, disk: Disk, mut allowed: P::Allowed, events: &[Event], every: bool) -> (Vec<String>, usize, P::Allowed) {
    let mut replay = Replay::new(disk, &bench.before);
    replay.assumed = on.assumed();
    let mut seen = HashSet::new();
    let mut out = BTreeSet::new();
    let (mut disks, mut answered, mut started) = (0, BTreeSet::new(), BTreeSet::new());
    for (i, event) in events.iter().enumerate() {
        replay.apply(event);
        if let Event::Mark(m) = event {
            on.take(&mut allowed, m);
            let (k, what) = m.split_once('.').unwrap();
            if what == "ok" { &mut answered } else { &mut started }.insert(k.to_string());
        }
        if !every && i + 1 != events.len() {
            continue;
        }
        for image in replay.cuts() {
            let mut h = DefaultHasher::new();
            (&image.tree, &image.files, &allowed).hash(&mut h);
            if seen.insert(h.finish()) {
                disks += 1;
                for said in on.broken(&image, &allowed) {
                    out.insert(format!("after {} writes answered, {} started: {said}", answered.len(), started.len()));
                }
            }
        }
    }
    (out.into_iter().collect(), disks, allowed)
}

/// What `strace` puts into one call: a full disk, a disk that fails, or the
/// process gone at that moment
pub fn fault(call: &Call) -> Option<String> {
    let error = match call.name.as_str() {
        "openat" | "write" | "pwrite64" | "mkdir" | "mkdirat" | "link" | "linkat" | "rename" | "renameat2" => "error=ENOSPC",
        "fsync" | "fdatasync" | "unlink" | "unlinkat" | "ftruncate" => "error=EIO",
        _ => return None,
    };
    Some(format!("{}:{error}:when={}", call.name, call.nth))
}

pub fn kill(call: &Call) -> Option<String> {
    Some(format!("{}:signal=KILL:when={}", call.name, call.nth))
}

/// Every call a whole run of the store makes, broken as `how` says
pub fn faults(on: &impl Promises, how: fn(&Call) -> Option<String>) -> Vec<String> {
    let bench = Bench::new(on);
    let mut calls = bench.history(&bench.run(0, &[])).calls;
    let all = calls.len();
    // a kill leaves only the disk: of the calls between the same changes, one
    // stands for all. A call that fails is another matter for each
    if calls.first().and_then(how).is_some_and(|f| f.contains("signal=")) {
        let mut seen = HashSet::new();
        calls.retain(|c| seen.insert(c.changes));
    }
    eprintln!("{} of {all} calls broken", calls.len());
    calls.iter().filter_map(how).collect()
}

/// One run for each of `faults`, then the power cut once the writes are
/// answered, on each of `disks`. What broke, each with how many faults broke it
/// and the first; and how many faults reached the store. With `until`, no
/// more faults are tried once one broke something that says it
pub fn broken_by<P: Promises>(on: &P, faults: &[String], restart: bool, disks: &[(Disk, P::Allowed)], until: Option<&str>) -> (Vec<String>, usize) {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let broke = Mutex::new(BTreeMap::<String, (usize, String)>::new());
    let landed = AtomicUsize::new(0);
    let found = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for part in faults.chunks(faults.len().div_ceil(threads)) {
            let (broke, landed, found) = (&broke, &landed, &found);
            scope.spawn(move || {
                for fault in part {
                    if found.load(Ordering::Relaxed) {
                        break;
                    }
                    let bench = Bench::new(on);
                    let mut logs = bench.run(0, std::slice::from_ref(fault));
                    let mut traced = bench.history(&logs);
                    landed.fetch_add(traced.injected as usize, Ordering::Relaxed);
                    if restart {
                        // the box comes back, and what was not answered is
                        // sent again
                        let answered = traced.events.iter().filter(|e| matches!(e, Event::Mark(m) if m.ends_with(".ok"))).count();
                        logs += &bench.run(answered, &[]);
                        traced = bench.history(&logs);
                    }
                    for (disk, allowed) in disks {
                        for line in cut(on, &bench, *disk, allowed.clone(), &traced.events, false).0 {
                            found.fetch_or(until.is_some_and(|said| line.contains(said)), Ordering::Relaxed);
                            broke.lock().unwrap().entry(format!("{disk:?}: {line}")).or_insert((0, fault.clone())).0 += 1;
                        }
                    }
                }
            });
        }
    });
    let said = broke.into_inner().unwrap().into_iter().map(|(what, (n, fault))| format!("{what}\n    ({n} faults; first {fault})")).collect();
    (said, landed.into_inner())
}

/// Every call broken in turn, and nothing may break
pub fn every_call<P: Promises>(on: &P, how: fn(&Call) -> Option<String>, restart: bool, disks: &[(Disk, P::Allowed)]) {
    let faults = faults(on, how);
    assert!(faults.len() > 50, "only {} calls to break", faults.len());
    let (said, landed) = broken_by(on, &faults, restart, disks, None);
    println!("{} faults, {landed} seen in the store", faults.len());
    assert!(said.is_empty(), "{} broken promises:\n{}", said.len(), said.join("\n"));
    assert!(landed * 10 >= faults.len() * 9, "only {landed} of {} faults reached the store", faults.len());
}
