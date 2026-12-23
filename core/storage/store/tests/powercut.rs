//! What a box's disk holds after a power cut, a full disk, a failed flush or a
//! killed process (docs/design/testing/storage-boxes.md). Promises held:
//!
//! - what `put` or `delete` answered Ok for is so after any of those;
//! - a name reads as its old value, its new one or nothing it never held;
//! - every value `put` answered Ok for stays retained, deleted or not (with
//!   home-loss protection, src/protection.rs);
//! - the store still opens, and takes the next write.
//!
//! Two promises do not hold with home-loss protection today. Each has a test here that says so and fails
//! once it is fixed (`known_*`); the other tests allow exactly that much.
#![cfg(target_os = "linux")]

#[path = "support/powercut.rs"]
mod powercut;

use commonty_storage::boxes::{says_absent, DirStore, PieceStore};
use commonty_storage::protection;
use powercut::{broken_by, cut, drive, every_call, fault, faults, kill, scratch, Bench, Disk, Image, Promises};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const A: &str = "pieces/aa/one.0";
const B: &str = "pieces/bb/two.1";
const OWNED: &str = "o/1111111111111111111111111111111111111111111111111111111111111111/pieces/cc/three.0";

/// What a box's disk holds, and what is then asked of it
struct Work {
    name: &'static str,
    /// Files already there, laid out as release 0.46 leaves them: plain files
    /// beside the marker, nothing retained
    old: &'static [(&'static str, &'static str)],
    steps: &'static [(&'static str, Option<&'static str>)],
}

/// The writes a box takes: a new name, an overwrite, contents it already
/// holds, the same write twice, deletions and a value put back
const WRITES: Work = Work {
    name: "writes",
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
    name: "update",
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

/// The child: the store as it ships, one step at a time
#[test]
fn driver() {
    let Ok(name) = std::env::var("POWERCUT_WORK") else { return };
    let work = work(&name);
    drive(work.steps.len(), DirStore::open, |store, k| match work.steps[k] {
        (name, Some(value)) => store.put(name, value.as_bytes()),
        (name, None) => store.delete(name),
    });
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
    // without home-loss protection a delete and a repeated put are flushed
    if !protection::ON {
        return NONE;
    }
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

impl Promises for Work {
    type Allowed = Allowed;

    fn prepare(&self, _: &Path, store: &Path) -> Vec<(&'static str, String)> {
        if self.old.is_empty() {
            DirStore::create(store).unwrap();
            DirStore::open(store).unwrap();
        } else {
            std::fs::create_dir(store).unwrap();
            std::fs::write(store.join("commonty-box"), "commonty storage box\n").unwrap();
            for (name, value) in self.old {
                std::fs::create_dir_all(store.join(name).parent().unwrap()).unwrap();
                std::fs::write(store.join(name), value).unwrap();
            }
        }
        vec![("POWERCUT_WORK", self.name.into())]
    }

    fn take(&self, allowed: &mut Allowed, mark: &str) {
        allowed.take(mark);
    }

    fn broken(&self, image: &Image, allowed: &Allowed) -> Vec<String> {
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
        for (name, value) in allowed.retained.iter().filter(|_| protection::ON) {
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
}

fn power_cut(work: &'static Work, disk: Disk) {
    let bench = Bench::new(work);
    let traced = bench.history(&bench.run(0, &[]));
    let (broke, disks, allowed) = cut(work, &bench, disk, Allowed::new(known(disk), work), &traced.events, true);
    assert_eq!(allowed.done.len(), work.steps.len(), "not every write was answered");
    println!("{}, {disk:?}: {disks} disks after a power cut", work.name);
    assert!(broke.is_empty(), "{disk:?}: {} broken promises:\n{}", broke.len(), broke.join("\n"));
    assert!(disks > 40, "only {disks} disks: the trace is not being cut");
}

/// Each disk with what it is held to today
fn disks(work: &'static Work) -> [(Disk, Allowed); 2] {
    [Disk::Ordered, Disk::Strict].map(|d| (d, Allowed::new(known(d), work)))
}

#[test]
fn a_power_cut_at_any_moment_loses_nothing_on_a_journalling_disk() {
    power_cut(&WRITES, Disk::Ordered);
}

#[test]
fn a_power_cut_at_any_moment_loses_nothing_on_a_strict_disk() {
    power_cut(&WRITES, Disk::Strict);
}

#[test]
fn a_full_or_failing_disk_loses_nothing_answered() {
    every_call(&WRITES, fault, false, &disks(&WRITES));
}

#[test]
fn a_box_killed_at_any_call_loses_nothing_answered() {
    every_call(&WRITES, kill, true, &disks(&WRITES));
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_power_cut_while_an_updated_box_first_opens_loses_nothing() {
    power_cut(&UPDATE, Disk::Ordered);
    power_cut(&UPDATE, Disk::Strict);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_fault_while_an_updated_box_first_opens_loses_nothing() {
    every_call(&UPDATE, fault, false, &disks(&UPDATE));
    every_call(&UPDATE, kill, true, &disks(&UPDATE));
}

/// Found by this file. `DirStore::delete` removes the name and flushes no
/// directory. Fixed: take `unflushed_delete` and this test out
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn known_a_delete_answered_ok_can_come_back_after_a_power_cut() {
    let bench = Bench::new(&WRITES);
    let traced = bench.history(&bench.run(0, &[]));
    for disk in [Disk::Ordered, Disk::Strict] {
        let (broke, _, _) = cut(&WRITES, &bench, disk, Allowed::new(NONE, &WRITES), &traced.events, true);
        assert!(broke.iter().any(|b| b.contains("holds Some") && b.contains("allowed {None}")), "{disk:?}: fixed? {broke:?}");
    }
}

/// Found by this file. A `put` that fails after its rename (here the unlink of
/// its temporary name; a kill or a failed directory flush does the same) leaves
/// the name unflushed, and sent again it is answered Ok as unchanged. A
/// journalling disk commits the name within seconds; POSIX never has to.
/// Fixed: take `unflushed_retry` and this test out
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn known_a_put_sent_again_is_answered_without_a_flush() {
    let unlinks = faults(&WRITES, |c| c.name.starts_with("unlink").then(|| fault(c)).flatten());
    let held = Known { unflushed_retry: false, ..known(Disk::Strict) };
    let (broke, _) = broken_by(&WRITES, &unlinks, false, &[(Disk::Strict, Allowed::new(held, &WRITES))]);
    assert!(broke.iter().any(|b| b.contains("pieces/aa/one.0")), "fixed? {broke:?}");
}
