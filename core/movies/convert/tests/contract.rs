//! What commonty-movies-convert promises its dependents: ffmpeg is only ever
//! asked to read a real video container from this device's session and write
//! fragmented MP4 to its stdout; a still is a bounded JPEG or nothing, never a hang.
use commonty_movies_convert::plan::{args, args_copying, demuxer, Copy, Encoder, Target, MOVFLAGS};
use commonty_movies_convert::segments::Segments;
use commonty_movies_convert::serve::Ranges;
use commonty_movies_convert::still::{still_with, STILL_MOST};
use std::sync::Arc;
use std::time::{Duration, Instant};

const URL: &str = "http://127.0.0.1:9/t/v";

#[test]
fn only_real_video_containers_are_handed_to_ffmpeg() {
    for c in ["mkv", "MP4", "webm", "avi", "ts", "mov"] {
        assert!(demuxer(c).is_some(), "{c}");
    }
    for c in ["", "concat", "hls", "m3u8", "m3u", "image2", "lavfi", "data", "file", "mkv "] {
        assert!(demuxer(c).is_none(), "{c} reached ffmpeg");
        assert!(args(URL, c, Encoder::Software, Target::COPY, 0.0, None, None).is_err());
    }
}

#[test]
fn ffmpeg_reads_only_this_devices_session() {
    let copy = Copy { video: true, audio: true, hevc: false };
    for bad in ["file:///etc/passwd", "/etc/passwd", "http://example.com/v", "http://127.0.0.1.evil.com/v", "concat:a|b", "https://127.0.0.1:9/v"] {
        assert!(args(bad, "mkv", Encoder::Software, Target::COPY, 0.0, None, None).is_err(), "{bad}");
        assert!(args_copying(bad, "mkv", Encoder::Software, Target::COPY, 0.0, None, None, copy).is_err(), "{bad} copied");
    }
    assert!(args("http://[::1]:9/t/v", "mkv", Encoder::Nvenc, Target::COPY, 0.0, None, None).is_ok());
}

#[test]
fn every_plan_pins_its_protocols_and_writes_fragmented_mp4_to_stdout() {
    let copy = Copy { video: true, audio: false, hevc: true };
    for enc in [Encoder::Software, Encoder::Vaapi, Encoder::Nvenc, Encoder::Qsv] {
        for a in [
            args(URL, "mkv", enc, Target::for_link(3000), 12.0, Some(1), Some(0)).unwrap(),
            args_copying(URL, "webm", enc, Target::COPY, 12.0, None, None, copy).unwrap(),
        ] {
            let s = a.join(" ");
            let input = a.iter().position(|x| x == "-i").unwrap();
            assert_eq!(a[input + 1], URL);
            let pinned = a.iter().position(|x| x == "-protocol_whitelist").unwrap();
            assert!(pinned < input && a[pinned + 1] == "http,tcp", "{s}");
            assert!(s.contains(MOVFLAGS) && a.last().unwrap() == "pipe:1", "{s}");
            assert!(a.contains(&"-nostdin".to_string()));
        }
    }
}

#[test]
fn a_link_never_asks_past_1080p_or_8_mbits() {
    let mut last = Target::for_link(0);
    for kbps in [0, 100, 1000, 2500, 5000, 10_000, 100_000, u32::MAX] {
        let t = Target::for_link(kbps);
        assert!(matches!(t.height, 480 | 720 | 1080) && (500..=8000).contains(&t.kbps), "{kbps}: {t:?}");
        assert!(t.height >= last.height && t.kbps >= last.kbps, "more link never asks less");
        last = t;
    }
    // and whatever an order asks
    assert_eq!(Target::asked(99_999, 1), Target { height: 1080, kbps: 300 });
}

#[test]
fn copy_bytes_mean_one_thing_each() {
    for b in 0..=u8::MAX {
        let c = Copy::from_byte(b);
        assert_eq!(Copy::from_byte(c.byte()), c);
        assert!(c.video || (!c.audio && !c.hevc), "nothing copied without the video");
    }
}

#[test]
fn segments_never_panic_on_any_stream() {
    let mut seed = 0x9e37_79b9u32;
    for n in 0..300 {
        let bytes: Vec<u8> = (0..n * 7).map(|_| { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed as u8 }).collect();
        let mut s = Segments::new(std::io::Cursor::new(bytes));
        for _ in 0..64 {
            if !matches!(s.next_piece(), Ok(Some(_))) { break; }
        }
    }
}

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
