//! A public copy's purge cut off by a power cut or a kill
//! (docs/design/testing/storage-boxes.md). Promises held:
//!
//! - a purge answered Ok leaves no file on the disk holding what was purged;
//! - one cut off is finished by the box's next clean-up, or has removed
//!   nothing: never part of a public copy;
//! - the repository's record and other repositories are untouched;
//! - the purge sent again is taken, and finishes it.
#![cfg(target_os = "linux")]

#[path = "support/powercut.rs"]
#[allow(dead_code)]
mod powercut;

use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::purge::{Purge, NAME};
use commonty_storage::Client;
use powercut::{cut, drive, every_call, kill, scratch, Bench, Disk, Image, Promises};
use std::path::{Path, PathBuf};

const SECRET: &[u8] = b"PUBLIC-PLAINTEXT-4417";
const OLDER: &[u8] = b"OLDER-PUBLIC-PLAINTEXT-5519";
const RECORD: &[u8] = b"record: private";
const OTHER: &[u8] = b"another repository";

#[test]
fn driver() {
    let Ok(file) = std::env::var("POWERCUT_PURGE") else { return };
    let (name, purge): (String, Vec<u8>) = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    drive(1, DirStore::open, |store, _| store.put(&name, &purge));
}

/// A box holding a public repository written, rewritten and partly deleted,
/// its record, and another repository; and the signed purge of the first
struct Purging {
    before: tempfile::TempDir,
    space: String,
    purge: Vec<u8>,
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

// the files under `dir` holding `needle`, retained versions included
fn holding(dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap().map(Result::unwrap) {
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else if std::fs::read(entry.path()).unwrap().windows(needle.len()).any(|w| w == needle) {
                found.push(entry.path().strip_prefix(dir).unwrap().to_path_buf());
            }
        }
    }
    found.sort();
    found
}

impl Purging {
    fn new() -> Purging {
        let (before, device) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = before.path().join("box");
        let (mut client, _) = Client::init(device.path(), "power-cut").unwrap();
        client.add_box(&root, "region", "home", "box").unwrap();
        client.sync().unwrap();
        let space = format!("o/{}/", hex::encode(client.owner()));
        let store = DirStore::open(&root).unwrap();
        let put = |name: &str, bytes: &[u8]| store.put(&format!("{space}{name}"), bytes).unwrap();
        put("git/pub/demo/packs/a", OLDER);
        put("git/pub/demo/packs/a", SECRET);
        put("git/pub/demo/tips/t", OLDER);
        store.delete(&format!("{space}git/pub/demo/tips/t")).unwrap();
        put("git/pub/demo/talk/x", SECRET);
        put("git/pub/demo/meta/m", RECORD);
        put("git/pub/other/packs/b", OTHER);
        assert!(!holding(&root, SECRET).is_empty() && !holding(&root, OLDER).is_empty());
        let purge = Purge::sign(client.owner(), "git/pub/demo/", 3, client.device_key().as_ref()).encode();
        Purging { before, space, purge }
    }

    // what is left of the public copy
    fn left(&self, root: &Path) -> Vec<PathBuf> {
        let mut left = holding(root, SECRET);
        left.extend(holding(root, OLDER));
        left
    }
}

impl Promises for Purging {
    /// Whether the purge was answered Ok
    type Allowed = bool;

    fn prepare(&self, dir: &Path, store: &Path) -> Vec<(&'static str, String)> {
        copy(&self.before.path().join("box"), store);
        let file = dir.join("purge");
        std::fs::write(&file, serde_json::to_vec(&(format!("{}{NAME}", self.space), &self.purge)).unwrap()).unwrap();
        vec![("POWERCUT_PURGE", file.to_str().unwrap().into())]
    }

    fn take(&self, answered: &mut bool, mark: &str) {
        *answered |= mark == "0.ok";
    }

    fn broken(&self, image: &Image, answered: &bool) -> Vec<String> {
        let dir = scratch();
        let root = dir.path().join("box");
        image.materialize(&root);
        let store = match DirStore::open(&root) {
            Ok(store) => store,
            Err(e) => return vec![format!("the box does not open: {e}")],
        };
        let mut out = Vec::new();
        if *answered && !self.left(&root).is_empty() {
            out.push(format!("answered, and {:?} still hold it", self.left(&root)));
        }
        let whole = self.left(&self.before.path().join("box"));
        // the box's next clean-up
        if let Err(e) = commonty_storage::retention_lifecycle::poll_with(&store, |_, _| Err(std::io::Error::other("no time"))) {
            out.push(format!("the clean-up fails: {e}"));
        }
        let left = self.left(&root);
        if !left.is_empty() && left != whole {
            out.push(format!("part of the public copy is left: {left:?}"));
        }
        for (name, bytes) in [("git/pub/demo/meta/m", RECORD), ("git/pub/other/packs/b", OTHER)] {
            if store.get(&format!("{}{name}", self.space)).map_or(true, |b| b != bytes) {
                out.push(format!("{name} is not as it was"));
            }
        }
        match store.put(&format!("{}{NAME}", self.space), &self.purge) {
            Err(e) => out.push(format!("the purge is not taken again: {e}")),
            Ok(()) if !self.left(&root).is_empty() => out.push(format!("sent again, and {:?} still hold it", self.left(&root))),
            Ok(()) => {}
        }
        out
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_power_cut_at_any_moment_of_a_purge_leaves_none_or_all_of_it() {
    let work = Purging::new();
    for disk in [Disk::Ordered, Disk::Strict] {
        let bench = Bench::new(&work);
        let traced = bench.history(&bench.run(0, &[]));
        let (broke, disks, answered) = cut(&work, &bench, disk, false, &traced.events, true);
        assert!(answered, "the purge was not answered");
        println!("purge, {disk:?}: {disks} disks after a power cut");
        assert!(broke.is_empty(), "{disk:?}: {} broken promises:\n{}", broke.len(), broke.join("\n"));
        assert!(disks > 20, "only {disks} disks: the trace is not being cut");
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_box_killed_at_any_call_of_a_purge_leaves_none_or_all_of_it() {
    every_call(&Purging::new(), kill, false, &[(Disk::Ordered, false)]);
}
