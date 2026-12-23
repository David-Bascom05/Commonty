//! What a box's disk holds after a power cut, a full disk, a failed flush or a
//! killed process (docs/design/testing/storage-boxes.md). Promises held:
//!
//! - what `put` or `delete` answered Ok for is so after any of those;
//! - a name reads as its old value, its new one or nothing it never held;
//! - every value `put` answered Ok for stays retained, deleted or not;
//! - the store still opens, and takes the next write.
//!
//! Two promises do not hold today. Each has a test here that says so and fails
//! once it is fixed (`known_*`); the other tests allow exactly that much.
#![cfg(target_os = "linux")]

#[path = "support/powercut.rs"]
mod powercut;

use commonty_storage::boxes::{says_absent, DirStore, PieceStore};
use powercut::{parse, strace, Call, Disk, Event, Image, Replay, Trace};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tempfile::TempDir;

const A: &str = "pieces/aa/one.0";
const B: &str = "pieces/bb/two.1";
const OWNED: &str = "o/1111111111111111111111111111111111111111111111111111111111111111/pieces/cc/three.0";

/// What a box's disk holds, and what is then asked of it
struct Work {
    /// Files already there, laid out as release 0.46 leaves them: plain files
    /// beside the marker, nothing retained
    old: &'static [(&'static str, &'static str)],
    steps: &'static [(&'static str, Option<&'static str>)],
}

/// The writes a box takes: a new name, an overwrite, contents it already
/// holds, the same write twice, deletions and a value put back
const WRITES: Work = Work {
    old: &[],
    steps: &[
        (A, Some("alpha")),
        (OWNED, Some("owned")),
        (A, Some("beta")),
        (B, Some("alpha")),
        (A, Some("beta")),
        (A, None),
        (A, Some("alpha")),
        (B, None),
    ],
};

/// A box updated from a release that retained nothing: the first open takes
/// every file into retention, and only then are some replaced and deleted
const UPDATE: Work = Work {
    old: &[(A, "alpha"), (B, "bravo"), (OWNED, "owned")],
    steps: &[(A, Some("beta")), (B, None)],
};

fn work(name: &str) -> &'static Work {
    match name {
        "writes" => &WRITES,
        "update" => &UPDATE,
        other => panic!("no work {other}"),
    }
}

/// The child: the store as it ships, one step at a time, saying how far it got.
/// A step that fails is made once more, as the device that sent it would
#[test]
fn driver() {
    let Ok(store) = std::env::var("POWERCUT_STORE") else { return };
    let marks = PathBuf::from(std::env::var("POWERCUT_MARKS").unwrap());
    let from: usize = std::env::var("POWERCUT_FROM").unwrap().parse().unwrap();
    let work = work(&std::env::var("POWERCUT_WORK").unwrap());
    let mark = |m: String| std::fs::write(marks.join(m), "").unwrap();
    pad(&marks);
    let mut store = DirStore::open(Path::new(&store));
    for (k, (name, value)) in work.steps.iter().enumerate().skip(from) {
        for _ in 0..2 {
            if store.is_err() {
                store = DirStore::open(Path::new(&std::env::var("POWERCUT_STORE").unwrap()));
            }
            let Ok(store) = &store else { continue };
            mark(format!("{k}.start"));
            let done = match value {
                Some(v) => store.put(name, v.as_bytes()),
                None => store.delete(name),
            };
            match done {
                Ok(()) => {
                    mark(format!("{k}.ok"));
                    break;
                }
                Err(e) => eprintln!("step {k}: {e}"),
            }
        }
    }
}

/// `strace` counts the calls to break in each thread by itself. This thread
/// makes more of each kind first than the test runner's own thread ever does,
/// so a fault lands in the store and nowhere else
fn pad(marks: &Path) {
    use std::io::Write;
    let dir = marks.parent().unwrap().join("pad");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..PAD {
        let (a, b, d) = (dir.join("a"), dir.join("b"), dir.join("d"));
        let mut f = std::fs::File::create(&a).unwrap();
        f.write_all(b"pad").unwrap();
        f.sync_all().unwrap();
        f.set_len(i as u64 % 2).unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        std::fs::rename(&b, &d).unwrap();
        std::fs::remove_file(&d).unwrap();
        std::fs::create_dir(&d).unwrap();
        std::fs::remove_dir(&d).unwrap();
        std::fs::remove_file(&a).unwrap();
    }
}

const PAD: usize = 100;

struct Bench {
    work: &'static str,
    dir: TempDir,
    store: PathBuf,
    marks: PathBuf,
    before: Image,
}

impl Bench {
    fn new(work_name: &'static str) -> Bench {
        let dir = scratch();
        let store = dir.path().join("box");
        let marks = dir.path().join("marks");
        std::fs::create_dir(&marks).unwrap();
        let old = work(work_name).old;
        if old.is_empty() {
            DirStore::create(&store).unwrap();
            DirStore::open(&store).unwrap();
        } else {
            std::fs::create_dir(&store).unwrap();
            std::fs::write(store.join("commonty-box"), "commonty storage box\n").unwrap();
            for (name, value) in old {
                std::fs::create_dir_all(store.join(name).parent().unwrap()).unwrap();
                std::fs::write(store.join(name), value).unwrap();
            }
        }
        let before = Image::of(&store);
        Bench { work: work_name, dir, store, marks, before }
    }

    fn run(&self, from: usize, faults: &[String]) -> String {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "driver", "--test-threads=1", "--nocapture"]);
        child.env("POWERCUT_STORE", &self.store).env("POWERCUT_MARKS", &self.marks).env("POWERCUT_FROM", from.to_string()).env("POWERCUT_WORK", self.work);
        strace(&child, faults, &self.dir.path().join("strace"))
    }

    /// The history of those logs, checked to have left the disk the store has:
    /// a call the model does not know would show here
    fn history(&self, logs: &str) -> Trace {
        let traced = parse(logs, &self.store, &self.marks, &self.before);
        let mut replay = Replay::new(Disk::Ordered, &self.before);
        traced.events.iter().for_each(|e| replay.apply(e));
        assert_eq!(replay.whole().contents(), Image::of(&self.store).contents(), "the model's disk is not the disk");
        traced
    }
}

/// A file system in memory where there is one: flushes cost nothing
fn scratch() -> TempDir {
    let shm = Path::new("/dev/shm");
    if shm.is_dir() { TempDir::new_in(shm) } else { TempDir::new() }.unwrap()
}

/// What is not held, and so allowed until it is fixed
#[derive(Clone, Copy, Hash)]
struct Known {
    /// `delete` flushes no directory: its Ok can be undone by a power cut
    unflushed_delete: bool,
    /// A `put` sent again after one that failed past its rename is answered
    /// Ok as unchanged, with nothing flushed
    unflushed_retry: bool,
}

const NONE: Known = Known { unflushed_delete: false, unflushed_retry: false };

/// What each disk is held to today
fn known(disk: Disk) -> Known {
    Known { unflushed_delete: true, unflushed_retry: disk == Disk::Strict }
}

/// What the promises allow of a disk, by how far the writes had got
#[derive(Clone, Hash)]
struct Allowed {
    steps: &'static [(&'static str, Option<&'static str>)],
    old: &'static [(&'static str, &'static str)],
    known: Known,
    live: BTreeMap<&'static str, BTreeSet<Option<&'static str>>>,
    retained: BTreeSet<(&'static str, &'static str)>,
    /// Steps started, those started more than once, and those answered Ok
    started: BTreeSet<usize>,
    again: BTreeSet<usize>,
    done: BTreeSet<usize>,
}

impl Allowed {
    fn new(known: Known, work: &'static Work) -> Allowed {
        let mut live: BTreeMap<_, _> = work.steps.iter().map(|(name, _)| (*name, BTreeSet::from([None]))).collect();
        for (name, value) in work.old {
            live.insert(*name, BTreeSet::from([Some(*value)]));
        }
        Allowed { steps: work.steps, old: work.old, known, live, retained: BTreeSet::new(), started: BTreeSet::new(), again: BTreeSet::new(), done: BTreeSet::new() }
    }

    fn take(&mut self, mark: &str) {
        let (k, what) = mark.split_once('.').unwrap();
        let k: usize = k.parse().unwrap();
        let (name, value) = self.steps[k];
        let values = self.live.get_mut(name).unwrap();
        if what == "start" {
            if !self.started.insert(k) {
                self.again.insert(k);
            }
            values.insert(value);
        } else {
            self.done.insert(k);
            let undone = (value.is_none() && self.known.unflushed_delete)
                || (self.again.contains(&k) && self.known.unflushed_retry);
            if !undone {
                values.clear();
            }
            values.insert(value);
            if let Some(value) = value {
                self.retained.insert((name, value));
            }
            // what was there before the update stays once replaced or deleted
            self.retained.extend(self.old.iter().filter(|(n, _)| *n == name).copied());
        }
    }
}

/// The disk opened as a box, and every promise it broke
fn broken(image: &Image, allowed: &Allowed) -> Vec<String> {
    let dir = scratch();
    let root = dir.path().join("box");
    image.materialize(&root);
    let store = match DirStore::open(&root) {
        Ok(store) => store,
        Err(e) => return vec![format!("the box does not open: {e}")],
    };
    let mut out = Vec::new();
    for (name, values) in &allowed.live {
        let held = match store.get(name) {
            Ok(bytes) => Some(bytes),
            Err(e) if says_absent(&e) => None,
            Err(e) => {
                out.push(format!("{name}: unreadable: {e}"));
                continue;
            }
        };
        if !values.iter().any(|v| v.map(str::as_bytes) == held.as_deref()) {
            let held = held.map(|b| String::from_utf8_lossy(&b).into_owned());
            out.push(format!("{name}: holds {held:?}, allowed {values:?}"));
        }
    }
    for (name, value) in &allowed.retained {
        let digest = blake3::hash(value.as_bytes()).to_hex();
        match store.read_retained(name, &digest) {
            Ok(bytes) if bytes == value.as_bytes() => {}
            other => out.push(format!("{name}: retained {value:?} is gone: {:?}", other.map(|b| b.len()))),
        }
    }
    for name in allowed.live.keys() {
        if let Err(e) = store.put(name, b"later") {
            out.push(format!("{name}: the next write is refused: {e}"));
        } else if store.get(name).map_or(true, |b| b != b"later") {
            out.push(format!("{name}: the next write does not read back"));
        }
    }
    out
}

/// The disks seen already, under the same promises
#[derive(Default)]
struct Seen(HashSet<u64>);

impl Seen {
    fn first(&mut self, image: &Image, allowed: &Allowed) -> bool {
        let mut h = DefaultHasher::new();
        image.tree.hash(&mut h);
        image.files.hash(&mut h);
        allowed.hash(&mut h);
        self.0.insert(h.finish())
    }
}

/// Cuts the power after every event of the trace (`every`) or after its last,
/// and says what broke, and after how many writes
fn cut(bench: &Bench, disk: Disk, known: Known, events: &[Event], every: bool) -> (Vec<String>, usize, Allowed) {
    let mut replay = Replay::new(disk, &bench.before);
    let mut allowed = Allowed::new(known, work(bench.work));
    let mut seen = Seen::default();
    let mut out = BTreeSet::new();
    let mut disks = 0;
    for (i, event) in events.iter().enumerate() {
        replay.apply(event);
        if let Event::Mark(m) = event {
            allowed.take(m);
        }
        if !every && i + 1 != events.len() {
            continue;
        }
        for image in replay.cuts() {
            if seen.first(&image, &allowed) {
                disks += 1;
                for said in broken(&image, &allowed) {
                    out.insert(format!("after {} writes answered, {} started: {said}", allowed.done.len(), allowed.started.len()));
                }
            }
        }
    }
    (out.into_iter().collect(), disks, allowed)
}

fn power_cut(on: &'static str, disk: Disk) {
    let bench = Bench::new(on);
    let traced = bench.history(&bench.run(0, &[]));
    let (broke, disks, allowed) = cut(&bench, disk, known(disk), &traced.events, true);
    assert_eq!(allowed.done.len(), work(on).steps.len(), "not every write was answered");
    println!("{on}, {disk:?}: {disks} disks after a power cut");
    assert!(broke.is_empty(), "{disk:?}: {} broken promises:\n{}", broke.len(), broke.join("\n"));
    assert!(disks > 40, "only {disks} disks: the trace is not being cut");
}

#[test]
fn a_power_cut_at_any_moment_loses_nothing_on_a_journalling_disk() {
    power_cut("writes", Disk::Ordered);
}

#[test]
fn a_power_cut_at_any_moment_loses_nothing_on_a_strict_disk() {
    power_cut("writes", Disk::Strict);
}

/// What `strace` puts into one call: a full disk, a disk that fails, or the
/// process gone at that moment
fn fault(call: &Call) -> Option<String> {
    let error = match call.name.as_str() {
        "openat" | "write" | "pwrite64" | "mkdir" | "mkdirat" | "link" | "linkat" | "rename" | "renameat2" => "error=ENOSPC",
        "fsync" | "fdatasync" | "unlink" | "unlinkat" | "ftruncate" => "error=EIO",
        _ => return None,
    };
    Some(format!("{}:{error}:when={}", call.name, call.nth))
}

fn kill(call: &Call) -> Option<String> {
    Some(format!("{}:signal=KILL:when={}", call.name, call.nth))
}

/// One run for each of `faults`, then the power cut once the writes are
/// answered, on each of `disks`. What broke, each with how many faults broke it
/// and the first; and how many faults reached the store
fn broken_by(on: &'static str, faults: &[String], restart: bool, disks: &[(Disk, Known)]) -> (Vec<String>, usize) {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let broke = Mutex::new(BTreeMap::<String, (usize, String)>::new());
    let landed = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for part in faults.chunks(faults.len().div_ceil(threads)) {
            let (broke, landed) = (&broke, &landed);
            scope.spawn(move || {
                for fault in part {
                    let bench = Bench::new(on);
                    let mut logs = bench.run(0, std::slice::from_ref(fault));
                    let mut traced = bench.history(&logs);
                    landed.fetch_add(traced.injected as usize, Ordering::Relaxed);
                    if restart {
                        // the box comes back, and the device sends again what
                        // was not answered
                        let answered = traced.events.iter().filter(|e| matches!(e, Event::Mark(m) if m.ends_with(".ok"))).count();
                        logs += &bench.run(answered, &[]);
                        traced = bench.history(&logs);
                    }
                    for &(disk, known) in disks {
                        for line in cut(&bench, disk, known, &traced.events, false).0 {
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

/// Every call a whole run of the store makes, broken as `how` says
fn faults(on: &'static str, how: fn(&Call) -> Option<String>) -> Vec<String> {
    let bench = Bench::new(on);
    bench.history(&bench.run(0, &[])).calls.iter().filter_map(how).collect()
}

fn every_call(on: &'static str, how: fn(&Call) -> Option<String>, restart: bool) {
    let faults = faults(on, how);
    assert!(faults.len() > 50, "only {} calls to break", faults.len());
    let disks = [Disk::Ordered, Disk::Strict].map(|d| (d, known(d)));
    let (said, landed) = broken_by(on, &faults, restart, &disks);
    println!("{on}: {} faults, {landed} seen in the store", faults.len());
    assert!(said.is_empty(), "{} broken promises:\n{}", said.len(), said.join("\n"));
    assert!(landed * 10 >= faults.len() * 9, "only {landed} of {} faults reached the store", faults.len());
}

#[test]
fn a_full_or_failing_disk_loses_nothing_answered() {
    every_call("writes", fault, false);
}

#[test]
fn a_box_killed_at_any_call_loses_nothing_answered() {
    every_call("writes", kill, true);
}

#[test]
fn a_power_cut_while_an_updated_box_first_opens_loses_nothing() {
    power_cut("update", Disk::Ordered);
    power_cut("update", Disk::Strict);
}

#[test]
fn a_fault_while_an_updated_box_first_opens_loses_nothing() {
    every_call("update", fault, false);
    every_call("update", kill, true);
}

/// Found by this file. `DirStore::delete` removes the name and flushes no
/// directory. Fixed: take `unflushed_delete` and this test out
#[test]
fn known_a_delete_answered_ok_can_come_back_after_a_power_cut() {
    let bench = Bench::new("writes");
    let traced = bench.history(&bench.run(0, &[]));
    for disk in [Disk::Ordered, Disk::Strict] {
        let (broke, _, _) = cut(&bench, disk, NONE, &traced.events, true);
        assert!(broke.iter().any(|b| b.contains("holds Some") && b.contains("allowed {None}")), "{disk:?}: fixed? {broke:?}");
    }
}

/// Found by this file. A `put` that fails after its rename (here the unlink of
/// its temporary name; a kill or a failed directory flush does the same) leaves
/// the name unflushed, and sent again it is answered Ok as unchanged. A
/// journalling disk commits the name within seconds; POSIX never has to.
/// Fixed: take `unflushed_retry` and this test out
#[test]
fn known_a_put_sent_again_is_answered_without_a_flush() {
    let unlinks = faults("writes", |c| c.name.starts_with("unlink").then(|| fault(c)).flatten());
    let held = Known { unflushed_retry: false, ..known(Disk::Strict) };
    let (broke, _) = broken_by("writes", &unlinks, false, &[(Disk::Strict, held)]);
    assert!(broke.iter().any(|b| b.contains("pieces/aa/one.0")), "fixed? {broke:?}");
}
