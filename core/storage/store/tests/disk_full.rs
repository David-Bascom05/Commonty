//! A disk that fills up while the client saves: what must still hold. Found
//! by the storage simulator's random runs (core/storage/sim). `Faults` is the
//! client's own hook on its write steps.
use commonty_storage::boxes::Faults;
use commonty_storage::Client;
use std::sync::Arc;

// Was in main, not in v0.46 or app-v0.12: a save that failed before its log
// record was written dropped the record's entries, the new bundle's among them
#[test]
fn a_save_after_one_that_never_reached_the_log_reads_back() {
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
    assert_eq!(c.get("b").expect("saved"), b"after space came back");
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

// Was in v0.46, app-v0.12 and main: half a record stayed in the log at step
// 1, later saves were appended after it, and reopening stopped at it
#[test]
fn a_disk_full_anywhere_in_a_save_loses_nothing_later() {
    for step in 0..5 {
        let listed = after_a_full_disk(step);
        assert!(["a", "c", "d"].iter().all(|n| listed.iter().any(|l| l == n)), "step {step}: {listed:?}");
    }
}

// Was in v0.46, app-v0.12 and main. A write that stops partway, as on a full disk: the process runs under a
// file size limit, with its signal ignored, so write gives an error after
// part of the bytes; prlimit then makes room again
#[cfg(target_os = "linux")]
#[test]
fn a_write_of_file_data_that_fails_partway_spoils_nothing_later() {
    const INSIDE: &str = "SIM_UNDER_A_FILE_LIMIT";
    if std::env::var_os(INSIDE).is_none() {
        let again = std::process::Command::new("bash")
            .args(["-c", "trap '' XFSZ; ulimit -S -f 1024; exec \"$0\" --exact a_write_of_file_data_that_fails_partway_spoils_nothing_later --nocapture"])
            .arg(std::env::current_exe().expect("this test"))
            .env(INSIDE, "1")
            .status()
            .expect("bash");
        assert!(again.success());
        return;
    }
    let noise = |seed: u64, n: usize| {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect::<Vec<u8>>()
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
    assert_eq!(c.get("b").expect("saved"), b);
}

// Was in main: the same fault, a bundle already there: the next save was
// reported done, the restart cut its bytes off as never recorded, and once
// uploaded, reading it panicked
#[test]
fn a_save_into_a_bundle_already_recorded_survives_a_restart() {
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
    assert_eq!(c.get("c").expect("saved"), [3; 1313]);
}
