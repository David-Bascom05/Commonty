//! What commonty-shapes promises its dependents: an answer or plain words,
//! never a hang, and nothing left running.
#![cfg(target_os = "linux")]
use commonty_shapes::{by, MOST};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// a stand-in for the program: a shell script
fn stand_in(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("shapes");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, p)
}
const LONG: Duration = Duration::from_secs(20);

#[test]
fn what_the_program_writes_is_given_back() {
    let (_d, p) = stand_in("exec /bin/cat");
    let file: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
    assert_eq!(by(&p, LONG, &file, || true).unwrap(), file);
    // a program that never reads its file
    let (_d, p) = stand_in("echo no");
    assert_eq!(by(&p, LONG, &file, || true).unwrap(), b"no\n");
}

#[test]
fn how_it_ended_is_said_plainly() {
    for (end, says) in [("kill -SYS $$", "may not"), ("kill -ABRT $$", "memory"), ("kill -XCPU $$", "too long"), ("exit 3", "contained"), ("exit 4", "too large"), ("exit 6", "too large"), ("exit 5", "can't be read"), ("exit 101", "can't be read")] {
        let (_d, p) = stand_in(end);
        let e = by(&p, LONG, b"x", || true).unwrap_err();
        assert!(e.contains(says), "{end}: {e}");
    }
    assert!(by("/nonexistent/shapes".as_ref(), LONG, b"x", || true).unwrap_err().contains("not on this computer"));
    assert!(by("/nonexistent/shapes".as_ref(), LONG, &vec![0; MOST + 1], || true).unwrap_err().contains("too large"));
}

#[test]
fn one_that_goes_on_is_ended() {
    let (d, p) = stand_in(r#"echo $$ > "${0%/*}/pid"; exec /bin/sleep 600"#);
    let began = Instant::now();
    let gone = || {
        let pid = std::fs::read_to_string(d.path().join("pid")).unwrap();
        assert!(!std::path::Path::new("/proc").join(pid.trim()).exists());
    };
    assert!(by(&p, Duration::from_millis(300), b"x", || true).unwrap_err().contains("too long"));
    gone();
    // locked while it runs
    let started = || !d.path().join("pid").exists();
    std::fs::rename(d.path().join("pid"), d.path().join("first")).unwrap();
    assert_eq!(by(&p, LONG, b"x", started).unwrap_err(), "locked");
    gone();
    assert!(began.elapsed() < LONG);
}

#[test]
fn a_locked_app_starts_none() {
    let (d, p) = stand_in(r#"touch "${0%/*}/ran""#);
    let asked = AtomicBool::new(false);
    assert_eq!(by(&p, LONG, b"x", || asked.swap(true, Ordering::SeqCst) && false).unwrap_err(), "locked");
    assert!(!d.path().join("ran").exists());
}
