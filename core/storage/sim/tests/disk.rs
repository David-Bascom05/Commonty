//! The real client's state on a disk that fails: random runs with crashes,
//! and what they and full disks have found, kept as tests. `Faults` is the
//! client's own hook on its write steps.
use commonty_sim::{gate_seeds, run_many, shrink, story};
use commonty_storage::boxes::Faults;
use commonty_storage::Client;
use commonty_storage_sim::durable::{Durable, Kind};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

fn runs(model: Durable, but: &[Kind]) -> BTreeMap<&'static str, u64> {
    let failed = Mutex::new(Vec::new());
    let counted = Mutex::new(BTreeMap::new());
    for seeds in gate_seeds(60) {
        run_many(&model, seeds, |seed, outcome| {
            for (name, n) in &outcome.coverage {
                *counted.lock().unwrap().entry(*name).or_insert(0) += n;
            }
            if outcome.kind().is_some_and(|k| !but.contains(&k)) {
                failed.lock().unwrap().push(seed);
            }
        });
    }
    let failed = failed.into_inner().unwrap();
    if let Some(&seed) = failed.first() {
        let (steps, outcome) = shrink(&model, seed).expect("failed once, fails again");
        panic!("{} of the runs failed; {}", failed.len(), story(seed, &steps, &outcome));
    }
    counted.into_inner().unwrap()
}

#[test]
fn stops_at_any_write_step_and_torn_log_tails_lose_nothing() {
    let counted = runs(Durable { full: false, ..Durable::default() }, &[]);
    for what in ["stops", "torn_tails", "restarts"] {
        assert!(counted.get(what).is_some_and(|n| *n > 0), "{what} never happened: {counted:?}");
    }
}

// The full-disk bugs below show as these five, so until they are fixed a
// full disk is only held to the client still opening
#[test]
fn random_full_disks_still_find_what_is_known_and_nothing_stops_the_client_opening() {
    let model = Durable::default();
    let found = Mutex::new(BTreeMap::new());
    run_many(&model, 0..300, |_, outcome| {
        if let Some(kind) = outcome.kind() {
            *found.lock().unwrap().entry(format!("{kind:?}")).or_insert(0) += 1;
        }
    });
    let found = found.into_inner().unwrap();
    assert!(!found.contains_key("Open"), "{found:?}");
    for kind in [Kind::Lost, Kind::Back, Kind::Unreadable] {
        assert!(found.contains_key(&format!("{kind:?}")), "no longer found: {kind:?} of {found:?}");
    }
}

// In main, not in v0.46 or app-v0.12: a save that fails before its log
// record is written drops the record's entries, the new bundle's among them,
// and only a new or full bundle is recorded again
#[test]
fn a_save_that_never_reaches_the_log_leaves_the_next_one_unreadable() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("c");
    let (mut c, _) = Client::init(&dir, "d").unwrap();
    for i in 0..3 {
        c.add_box(&t.path().join(format!("b{i}")), "r", &format!("h{i}"), &format!("b{i}")).unwrap();
    }
    let faults = Arc::new(Faults::default());
    c.faults = Some(faults.clone());
    faults.crash_after(0);
    assert!(c.put("a", b"while full").is_err());
    faults.disarm();
    c.put("b", b"after space came back").expect("saved, it says");
    assert!(c.get("b").is_ok(), "it reads until the restart");
    drop(c);
    let c = Client::open(&dir).unwrap();
    assert!(c.get("b").is_err(), "no longer as found: b should read back");
}

// What is listed after a restart, when the disk was full at write step
// `step` of one save and had room again for two more, both reported saved
fn after_a_full_disk(step: u64) -> Vec<String> {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("c");
    let (mut c, _) = Client::init(&dir, "d").unwrap();
    for i in 0..3 {
        c.add_box(&t.path().join(format!("b{i}")), "r", &format!("h{i}"), &format!("b{i}")).unwrap();
    }
    c.put("a", b"first").unwrap();
    let faults = Arc::new(Faults::default());
    c.faults = Some(faults.clone());
    faults.crash_after(step);
    let _ = c.put("b", b"while full");
    faults.disarm();
    c.put("c", b"after space came back").unwrap();
    c.put("d", b"and another").unwrap();
    drop(c);
    Client::open(&dir).unwrap().list().into_iter().map(|l| l.name).collect()
}

#[test]
fn a_disk_full_partway_through_a_log_record_loses_every_later_save() {
    // half a record is left in the log, the next save is appended after it,
    // and reopening stops at the broken one
    assert_eq!(after_a_full_disk(1), ["a"], "no longer as found: c and d should be listed");
}

#[test]
fn a_disk_full_elsewhere_in_a_save_loses_nothing_later() {
    for step in [0, 2, 3, 4] {
        let listed = after_a_full_disk(step);
        assert!(["a", "c", "d"].iter().all(|n| listed.iter().any(|l| l == n)), "step {step}: {listed:?}");
    }
}

// A write that stops partway, as on a full disk: the process runs under a
// file size limit, with its signal ignored, so write gives an error after
// part of the bytes; prlimit then makes room again
#[cfg(target_os = "linux")]
#[test]
fn a_write_of_file_data_that_fails_partway_corrupts_the_next_file() {
    const INSIDE: &str = "SIM_UNDER_A_FILE_LIMIT";
    if std::env::var_os(INSIDE).is_none() {
        let again = std::process::Command::new("bash")
            .args(["-c", "trap '' XFSZ; ulimit -S -f 1024; exec \"$0\" --exact a_write_of_file_data_that_fails_partway_corrupts_the_next_file --nocapture"])
            .arg(std::env::current_exe().expect("this test"))
            .env(INSIDE, "1")
            .status()
            .expect("bash");
        assert!(again.success());
        return;
    }
    let noise = |seed: u64, n: usize| {
        let mut r = commonty_sim::Rng(seed);
        (0..n).map(|_| r.next_u64() as u8).collect::<Vec<u8>>()
    };
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("c");
    let (mut c, _) = Client::init(&dir, "d").unwrap();
    for i in 0..3 {
        c.add_box(&t.path().join(format!("b{i}")), "r", &format!("h{i}"), &format!("b{i}")).unwrap();
    }
    c.put("a", &noise(1, 10_000)).unwrap();
    assert!(c.put("big", &noise(2, 3_000_000)).is_err(), "the limit is not on");
    let room = std::process::Command::new("prlimit").args(["--pid", &std::process::id().to_string(), "--fsize=unlimited"]).status().expect("prlimit");
    assert!(room.success());
    let b = noise(3, 10_000);
    c.put("b", &b).expect("saved, it says");
    c.flush().expect("and uploaded");
    drop(c);
    let c = Client::open(&dir).unwrap();
    assert!(c.get("b").is_err(), "no longer as found: b should read back");
}

// The same fault, a bundle already there: the next save is reported done, the
// restart cuts its bytes off the cache file as never recorded, and once
// uploaded, reading it panics
#[test]
fn a_save_after_one_that_never_reached_the_log_is_destroyed_by_a_restart() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("c");
    let (mut c, _) = Client::init(&dir, "d").unwrap();
    for i in 0..3 {
        c.add_box(&t.path().join(format!("b{i}")), "r", &format!("h{i}"), &format!("b{i}")).unwrap();
    }
    c.put("a", &[1; 1812]).unwrap();
    let faults = Arc::new(Faults::default());
    c.faults = Some(faults.clone());
    faults.crash_after(0);
    assert!(c.put("b", &[2; 344]).is_err());
    faults.disarm();
    c.put("c", &[3; 1313]).expect("saved, it says");
    drop(c);
    let mut c = Client::open(&dir).unwrap();
    c.flush().expect("and uploaded");
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| c.get("c")));
    assert!(!matches!(&read, Ok(Ok(b)) if b == &[3; 1313]), "no longer as found: c should read back");
}
