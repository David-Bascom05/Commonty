//! The same power cuts and faults as `powercut.rs`, over recovery commits: the
//! pins that emergency recovery rests on. Promises held:
//!
//! - a commit answered Ok still gives a receipt, so it and every piece of data
//!   it names are on the disk;
//! - what it names cannot be deleted or written over, nor can the commit;
//! - a certificate answered Ok is there, and the older save it replaces is on
//!   its way to expiry;
//! - whatever was not answered can be sent again, and is taken.
//!
//! On a journalling disk (the boxes' ZFS) all of it holds. On a strict one two
//! things do not, each with a `known_*` test that fails once it is fixed.
#![cfg(target_os = "linux")]

#[path = "support/powercut.rs"]
mod powercut;

use commonty_storage::boxes::{DirStore, MemStore, PieceStore};
use commonty_storage::recovery_certificate::Receipt;
use commonty_storage::{recovery, Client};
use powercut::{broken_by, cut, drive, every_call, fault, faults, kill, scratch, Bench, Disk, Image, Promises};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
enum Step {
    Put(String, Vec<u8>),
    Commit(String, Vec<u8>, Vec<(String, [u8; 32])>),
    Certificate(String, Vec<u8>),
    /// Of a name a commit pins: answered Ok, and nothing goes
    Delete(String),
}

fn apply(store: &DirStore, step: &Step) -> std::io::Result<()> {
    match step {
        Step::Put(name, bytes) => store.put(name, bytes),
        Step::Commit(name, bytes, pins) => store.commit_recovery(name, bytes, pins),
        Step::Certificate(name, bytes) => store.admit_recovery_certificate(name, bytes),
        Step::Delete(name) => store.delete(name),
    }
}

#[test]
fn driver() {
    let Ok(file) = std::env::var("POWERCUT_STEPS") else { return };
    let steps: Vec<Step> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    drive(steps.len(), DirStore::open, |store, k| apply(store, &steps[k]));
}

/// Two saves of a device, as the box is asked to take them: what each commit
/// pins, then the commit; the first one again, and a delete of pinned data
struct Commits {
    steps: Vec<Step>,
    /// `PageDir::seal` flushes a ledger's page directory and its parent, but
    /// not the directory that parent is new in. Counted as flushed here
    assume_pages: bool,
    /// The box as it was before the first step, its authority key in it: a
    /// certificate names the receipts that very key signed
    before: Option<tempfile::TempDir>,
    /// The retirements on disk once every certificate was taken
    retiring: usize,
}

fn retiring(root: &Path) -> usize {
    std::fs::read_dir(root.join(".retained-v1/retirements")).map_or(0, |d| d.count())
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    std::fs::set_permissions(to, std::fs::metadata(from).unwrap().permissions()).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

impl Commits {
    fn new() -> Commits {
        let device = tempfile::tempdir().unwrap();
        let (mut client, _) = Client::init(device.path(), "power-cut").unwrap();
        let memory = Arc::new(MemStore::retaining(64 << 20));
        client.attach(1, "region", "home", "box", memory.clone());
        let mut steps = Vec::new();
        let mut held = BTreeMap::new();
        let mut commits = BTreeSet::new();
        for (file, data) in [("first", "the first save"), ("second", "the second save")] {
            client.put(file, data.as_bytes()).unwrap();
            client.flush().unwrap();
            let new: Vec<String> = memory.list(recovery::PREFIX).unwrap().into_iter().filter(|n| commits.insert(n.clone())).collect();
            assert!(!new.is_empty(), "a save committed nothing");
            for commit in new {
                let receipt: Receipt = serde_json::from_slice(&memory.recovery_receipt(&commit, 1).unwrap()).unwrap();
                let space = format!("o/{}/", hex::encode(receipt.owner));
                for (name, digest) in &receipt.dependencies {
                    let full = format!("{space}{name}");
                    if held.insert(full.clone(), *digest).is_none() {
                        steps.push(Step::Put(full, memory.get(name).unwrap()));
                    }
                }
                let pins = receipt.dependencies.iter().map(|(n, d)| (format!("{space}{n}"), *d)).collect();
                steps.push(Step::Commit(format!("{space}{commit}"), memory.get(&commit).unwrap(), pins));
            }
        }
        let (first, pinned) = steps
            .iter()
            .find_map(|s| match s {
                Step::Commit(n, b, p) => Some((Step::Commit(n.clone(), b.clone(), p.clone()), p[0].0.clone())),
                _ => None,
            })
            .unwrap();
        steps.push(first);
        steps.push(Step::Delete(pinned));
        Commits { steps, assume_pages: true, before: None, retiring: 0 }
    }

    /// The same two saves with the device's certificates: this box is one of
    /// three homes, so each save is protected, and the second retires the first
    fn certified() -> Commits {
        let (device, before, recorded) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        DirStore::create(&before.path().join("box")).unwrap();
        // the key is made at its first use: before the copies part
        DirStore::open(&before.path().join("box")).unwrap().authority_key().unwrap();
        copy(&before.path().join("box"), &recorded.path().join("box"));
        // the client asks its box through the retention authority, as on a box
        let root = recorded.path().join("box");
        let socket = recorded.path().join("authority");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let authority = Arc::new(DirStore::create_local(&root).unwrap());
        std::thread::spawn(move || {
            commonty_storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))])
        });
        let this = Arc::new(DirStore::remote(&root, &socket, 0));
        let (mut client, _) = Client::init(device.path(), "power-cut").unwrap();
        client.attach(1, "region", "home1", "box1", this.clone());
        for n in [2, 3] {
            client.attach(n, "region", &format!("home{n}"), &format!("box{n}"), Arc::new(MemStore::retaining(64 << 20)));
        }
        let mut steps = Vec::new();
        let mut seen = BTreeSet::new();
        for (file, data) in [("first", "the first save"), ("second", "the second save")] {
            client.put(file, data.as_bytes()).unwrap();
            client.flush().unwrap();
            let new = |prefix: &str, seen: &mut BTreeSet<String>| -> Vec<String> {
                this.list(prefix).unwrap().into_iter().filter(|n| seen.insert(n.clone())).collect()
            };
            for commit in new(recovery::PREFIX, &mut seen) {
                let receipt: Receipt = serde_json::from_slice(&this.recovery_receipt(&commit, 1).unwrap()).unwrap();
                for (name, digest) in &receipt.dependencies {
                    if seen.insert(format!("{name} {digest:?}")) {
                        steps.push(Step::Put(name.clone(), this.get(name).unwrap()));
                    }
                }
                steps.push(Step::Commit(commit.clone(), this.get(&commit).unwrap(), receipt.dependencies.clone()));
            }
            let certificates = new("recovery/certificates/", &mut seen);
            assert!(!certificates.is_empty(), "a save was not certified");
            for name in certificates {
                steps.push(Step::Certificate(name.clone(), this.get(&name).unwrap()));
            }
        }
        let replayed = recorded.path().join("replayed");
        copy(&before.path().join("box"), &replayed);
        let replay = DirStore::open(&replayed).unwrap();
        steps.iter().for_each(|step| apply(&replay, step).unwrap());
        let waiting = retiring(&replayed);
        assert!(waiting > 0, "the second save retires nothing");
        Commits { steps, assume_pages: true, before: Some(before), retiring: waiting }
    }
}

impl Promises for Commits {
    /// The steps answered Ok
    type Allowed = BTreeSet<usize>;

    fn prepare(&self, dir: &Path, store: &Path) -> Vec<(&'static str, String)> {
        match &self.before {
            Some(before) => copy(&before.path().join("box"), store),
            None => {
                DirStore::create(store).unwrap();
                DirStore::open(store).unwrap();
            }
        }
        let file = dir.join("steps");
        std::fs::write(&file, serde_json::to_vec(&self.steps).unwrap()).unwrap();
        vec![("POWERCUT_STEPS", file.to_str().unwrap().into())]
    }

    fn take(&self, answered: &mut BTreeSet<usize>, mark: &str) {
        if let Some(k) = mark.strip_suffix(".ok") {
            answered.insert(k.parse().unwrap());
        }
    }

    fn assumed(&self) -> Option<&'static str> {
        self.assume_pages.then_some(".retained-v1/pin-pages")
    }

    fn broken(&self, image: &Image, answered: &BTreeSet<usize>) -> Vec<String> {
        let dir = scratch();
        let root = dir.path().join("box");
        image.materialize(&root);
        let store = match DirStore::open(&root) {
            Ok(store) => store,
            Err(e) => return vec![format!("the box does not open: {e}")],
        };
        let mut out = Vec::new();
        // asked before any certificate is sent again, which would start it
        let certificates = self.steps.iter().enumerate().filter(|(_, s)| matches!(s, Step::Certificate(..)));
        if certificates.map(|(k, _)| k).all(|k| answered.contains(&k)) && retiring(&root) < self.retiring {
            out.push(format!("the certificates were taken, and {} of {} retirements are kept", retiring(&root), self.retiring));
        }
        for &k in answered {
            match &self.steps[k] {
                Step::Put(name, bytes) => {
                    if store.get(name).map_or(true, |b| &b != bytes) {
                        out.push(format!("step {k}: the value put is not there"));
                    }
                }
                Step::Commit(name, bytes, pins) => {
                    if store.get(name).map_or(true, |b| &b != bytes) {
                        out.push(format!("step {k}: the commit is not there"));
                    }
                    if let Err(e) = store.recovery_receipt(name, 1) {
                        out.push(format!("step {k}: the commit gives no receipt: {e}"));
                    }
                    if store.delete(name).is_ok() {
                        out.push(format!("step {k}: the commit can be deleted"));
                    }
                    for (pinned, digest) in pins {
                        if store.put(pinned, b"other").is_ok() {
                            out.push(format!("step {k}: a pinned name takes other bytes"));
                        }
                        if store.delete(pinned).is_err() || store.get(pinned).map_or(true, |b| blake3::hash(&b).as_bytes() != digest) {
                            out.push(format!("step {k}: a delete loses pinned data"));
                        }
                    }
                }
                Step::Certificate(name, bytes) => {
                    if store.get(name).map_or(true, |b| &b != bytes) {
                        out.push(format!("step {k}: the certificate is not there"));
                    }
                    if let Err(e) = store.admit_recovery_certificate(name, bytes) {
                        out.push(format!("step {k}: the certificate is not taken again: {e}"));
                    }
                }
                Step::Delete(_) => {}
            }
        }
        for (k, step) in self.steps.iter().enumerate().filter(|(k, _)| !answered.contains(k)) {
            if let Err(e) = apply(&store, step) {
                out.push(format!("step {k}: not taken when sent again: {e}"));
            }
        }
        out
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_power_cut_at_any_moment_keeps_every_commit_answered() {
    let work = Commits::new();
    for disk in [Disk::Ordered, Disk::Strict] {
        let bench = Bench::new(&work);
        let traced = bench.history(&bench.run(0, &[]));
        let (broke, disks, answered) = cut(&work, &bench, disk, BTreeSet::new(), &traced.events, true);
        assert_eq!(answered.len(), work.steps.len(), "not every step was answered");
        println!("commits, {disk:?}: {disks} disks after a power cut");
        assert!(broke.is_empty(), "{disk:?}: {} broken promises:\n{}", broke.len(), broke.join("\n"));
        assert!(disks > 100, "only {disks} disks: the trace is not being cut");
    }
}

/// On the boxes' disk only: the strict one holds too, over three times the
/// disks and a minute and a half
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_power_cut_at_any_moment_keeps_every_certificate_answered() {
    let work = Commits::certified();
    let bench = Bench::new(&work);
    let traced = bench.history(&bench.run(0, &[]));
    let (broke, disks, answered) = cut(&work, &bench, Disk::Ordered, BTreeSet::new(), &traced.events, true);
    assert_eq!(answered.len(), work.steps.len(), "not every step was answered");
    println!("certificates: {} steps, {disks} disks after a power cut", work.steps.len());
    assert!(broke.is_empty(), "{} broken promises:\n{}", broke.len(), broke.join("\n"));
    assert!(disks > 100, "only {disks} disks: the trace is not being cut");
}

/// The faults are held to the boxes' own disk (see the second `known_*`)
const ON_BOXES: [(Disk, BTreeSet<usize>); 1] = [(Disk::Ordered, BTreeSet::new())];

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_full_or_failing_disk_keeps_every_commit_answered() {
    every_call(&Commits::new(), fault, false, &ON_BOXES);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_box_killed_at_any_call_keeps_every_commit_answered() {
    every_call(&Commits::new(), kill, true, &ON_BOXES);
}

/// Found by this file. A power cut on a strict disk can keep a commit's ledger
/// and lose the directory of its pages, and the box then does not open at all.
/// Fixed: take `assume_pages` and this test out
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn known_a_box_may_not_open_after_a_commit_and_a_power_cut() {
    let work = Commits { assume_pages: false, ..Commits::new() };
    let bench = Bench::new(&work);
    let traced = bench.history(&bench.run(0, &[]));
    let (broke, _, _) = cut(&work, &bench, Disk::Strict, BTreeSet::new(), &traced.events, true);
    assert!(broke.iter().any(|b| b.contains("does not open")), "fixed? {broke:?}");
}

/// Found by this file. A commit that fails after its ledger is renamed into
/// place (here the open of a directory to flush it) is, sent again, answered
/// Ok as already there, with nothing flushed. Fixed: hold the faults above to
/// `Disk::Strict` too
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn known_a_commit_sent_again_is_answered_without_a_flush() {
    let work = Commits::new();
    let opens = faults(&work, |c| (c.name == "openat").then(|| fault(c)).flatten());
    let (broke, _) = broken_by(&work, &opens, false, &[(Disk::Strict, BTreeSet::new())], Some("gives no receipt"));
    assert!(broke.iter().any(|b| b.contains("gives no receipt")), "fixed? {broke:?}");
}
