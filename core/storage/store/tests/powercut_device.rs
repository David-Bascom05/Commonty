//! A power cut on a device, in the middle of what its recovery commits go by.
//! The note that says the last commit covers everything ("recovery-flush-seq")
//! is gone before the thing it no longer covers changes, whatever the disk:
//! else the next sync commits nothing and a purged file stays on the boxes.
#![cfg(all(target_os = "linux", feature = "home-loss-protection"))]

#[allow(dead_code)]
#[path = "support/powercut.rs"]
mod powercut;

use commonty_storage::boxes::MemStore;
use commonty_storage::Client;
use powercut::{cut, drive, scratch, Bench, Disk, Image, Promises};
use std::path::Path;
use std::sync::{Arc, Mutex};

const NOTE: &str = "recovery-flush-seq";

fn io(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

#[test]
fn driver() {
    drive(
        2,
        |root| Client::open(root).map(Mutex::new).map_err(io),
        |c, k| {
            let mut c = c.lock().unwrap();
            match k {
                0 => c.purge("gone", "gone").map(drop).map_err(io),
                _ => c.retain_recovery_auxiliary(&format!("shared-keys/{}", "7".repeat(64)), b"keys").map_err(io),
            }
        },
    );
}

struct Changed(usize);

impl Promises for Changed {
    /// whether the change was answered
    type Allowed = bool;

    fn prepare(&self, _: &Path, store: &Path) -> Vec<(&'static str, String)> {
        let (mut c, _) = Client::init(store, "laptop").unwrap();
        for i in 0..3 {
            c.attach(100 + i, "eu", &format!("home{i}"), &format!("box{i}"), Arc::new(MemStore::retaining(1 << 30)));
        }
        c.put("gone", b"gone").unwrap();
        c.sync().unwrap();
        assert!(std::fs::read_to_string(store.join(NOTE)).unwrap().ends_with(" ok"));
        vec![]
    }

    fn take(&self, answered: &mut bool, mark: &str) {
        *answered |= mark == format!("{}.ok", self.0);
    }

    fn broken(&self, image: &Image, answered: &bool) -> Vec<String> {
        let dir = scratch();
        let root = dir.path().join("box");
        image.materialize(&root);
        let noted = root.join(NOTE).exists();
        let changed = match self.0 {
            0 => Client::open(&root).unwrap().list().is_empty(),
            _ => root.join("recovery-auxiliary/shared-keys").read_dir().is_ok_and(|mut d| d.next().is_some()),
        };
        let mut out = Vec::new();
        if changed && noted {
            out.push("changed, and still noted as committed".into());
        }
        if *answered && noted {
            out.push("answered, and still noted as committed".into());
        }
        out
    }
}

#[test]
fn what_is_no_longer_committed_is_not_noted_so_after_a_power_cut() {
    for step in [0, 1] {
        let work = Changed(step);
        for disk in [Disk::Ordered, Disk::Strict] {
            let bench = Bench::new(&work);
            let traced = bench.history(&bench.run(step, &[]));
            let (broke, disks, answered) = cut(&work, &bench, disk, false, &traced.events, true);
            assert!(answered, "step {step} was not answered");
            assert!(broke.is_empty(), "step {step}, {disk:?}: {}", broke.join("\n"));
            assert!(disks > 10, "only {disks} disks: the trace is not being cut");
        }
    }
}
