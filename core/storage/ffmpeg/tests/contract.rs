//! What commonty-storage-ffmpeg promises its dependents: a still is a bounded
//! JPEG or nothing, never a hang.
use commonty_storage_ffmpeg::serve::Ranges;
use commonty_storage_ffmpeg::still::{still_with, STILL_MOST};
use std::sync::Arc;
use std::time::{Duration, Instant};

// a stand-in for ffmpeg: a shell script, run with the limits alone
#[cfg(unix)]
fn stand_in(name: &str, body: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("movies-still-contract-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("ffmpeg");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, p)
}

#[cfg(unix)]
fn still(name: &str, body: &str, wait: Duration) -> Option<Vec<u8>> {
    let (dir, p) = stand_in(name, body);
    let read: Ranges = Arc::new(|_, len| Ok(vec![0; len as usize]));
    let got = still_with(p.to_str().unwrap(), false, "mov", 1 << 20, read, 60_000, wait);
    std::fs::remove_dir_all(dir).ok();
    got
}

#[cfg(unix)]
#[test]
fn a_still_is_a_jpeg_ffmpeg_finished_or_nothing() {
    let w = Duration::from_secs(5);
    assert_eq!(still("ok", r"printf '\377\330\377\340JFIF'", w).unwrap(), b"\xff\xd8\xff\xe0JFIF");
    assert_eq!(still("png", r"printf '\211PNG\r\n'", w), None, "not a JPEG");
    assert_eq!(still("empty", "exit 0", w), None);
    assert_eq!(still("failed", r"printf '\377\330\377\340'; exit 1", w), None, "ffmpeg failed");
    let big = format!(r"printf '\377\330\377'; head -c {} /dev/zero", STILL_MOST);
    assert_eq!(still("big", &big, w), None, "past STILL_MOST");
}

#[cfg(unix)]
#[test]
fn a_still_that_never_comes_is_given_up_on_time() {
    let t = Instant::now();
    assert_eq!(still("hang", "exec sleep 30", Duration::from_millis(300)), None);
    assert!(t.elapsed() < Duration::from_secs(5), "waited {:?}", t.elapsed());
}
