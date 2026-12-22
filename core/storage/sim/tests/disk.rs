//! The real client's state on a disk that fails: found so far by `Faults`,
//! the client's own hook on its write steps. v0.46 and app-v0.12 behave the
//! same.
use commonty_storage::boxes::Faults;
use commonty_storage::Client;
use std::sync::Arc;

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
