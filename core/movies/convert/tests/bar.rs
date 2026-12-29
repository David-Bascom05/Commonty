//! The pictures over the player's bar, of films ffmpeg makes here
#![cfg(target_os = "linux")]
use commonty_movies_convert::bar::{big, pictures, End, Film, EVERY, EVERY_BIG};
use commonty_movies_convert::{sandbox, serve};
use std::cell::Cell;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

// A film that is grey, a shade lighter each second, with a key picture each
// second `gop` says; None where nothing here can make or contain one
fn film(seconds: u32, gop: u32, ext: &str) -> Option<Arc<Vec<u8>>> {
    if !commonty_movies_convert::still::have_ffmpeg() || sandbox::containment().is_none() { eprintln!("nothing contains ffmpeg here: skipped"); return None; }
    let to = own(ext);
    let ok = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=black:s=320x136:r=5:d={seconds},format=gray,geq=lum='16+floor(T)*2'"),
        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", &(gop * 5).to_string(), "-keyint_min", &(gop * 5).to_string(), "-sc_threshold", "0"]).arg(&to).status();
    if !ok.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return None; }
    let b = std::fs::read(&to).unwrap();
    std::fs::remove_file(&to).unwrap();
    Some(Arc::new(b))
}

// a file name of this test's own
fn own(ext: &str) -> std::path::PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("movies-bar-{}-{}.{ext}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)))
}

fn of(f: &Arc<Vec<u8>>, demux: &'static str, seconds: u32, big: bool, from: u32) -> Film<'static> {
    let b = f.clone();
    let read: serve::Ranges = Arc::new(move |at, len| Ok(b[at as usize..(at + len).min(b.len() as u64) as usize].to_vec()));
    Film { demux, total: f.len() as u64, read, duration_ms: u64::from(seconds) * 1000, big, from }
}

// the second of the film a picture shows, by its shade, and its size
fn second(jpeg: &[u8]) -> (u32, u32, u32) {
    let p = own("jpg");
    std::fs::write(&p, jpeg).unwrap();
    let run = |a: &[&str]| Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&p).args(a).output().unwrap().stdout;
    let raw = run(&["-vf", "scale=in_range=full:out_range=limited,format=gray", "-f", "rawvideo", "pipe:1"]);
    std::fs::remove_file(&p).unwrap();
    let shade = raw.iter().map(|b| u64::from(*b)).sum::<u64>() / raw.len() as u64;
    ((shade.saturating_sub(16) / 2) as u32, 160, raw.len() as u32 / 160)
}

#[test]
fn each_picture_is_the_key_picture_at_its_time() {
    for (ext, demux) in [("mkv", "matroska"), ("mp4", "mov")] {
        let Some(f) = film(65, 4, ext) else { return };
        let mut got = Vec::new();
        assert_eq!(pictures(of(&f, demux, 65, false, 0), &|| true, &mut |j| got.push(j)), End::Whole);
        assert!((7..=8).contains(&got.len()), "one each ten seconds of 65: {}", got.len());
        for (n, j) in got.iter().take(7).enumerate() {
            let (at, wide, high) = second(j);
            let t = n as u32 * EVERY;
            assert!(at <= t && at + 5 >= t, "{ext}: picture {n} is of second {at}, not up to 4 s before {t}");
            assert_eq!((wide, high), (160, 68), "its shape is the film's");
        }
        // gone on from the fourth
        let mut rest = 0;
        assert_eq!(pictures(of(&f, demux, 65, false, 4), &|| true, &mut |j| { if rest == 1 { assert!((45..=50).contains(&second(&j).0)); } rest += 1; }), End::Whole);
        assert_eq!(rest, got.len() - 4);
    }
}

#[test]
fn a_big_film_is_read_by_jumps() {
    assert!(big(3840, 1600) && !big(1920, 1080) && !big(1080, 1920) && !big(0, 0));
    let Some(f) = film(95, 4, "mkv") else { return };
    let mut got = Vec::new();
    assert_eq!(pictures(of(&f, "matroska", 95, true, 0), &|| true, &mut |j| got.push(second(&j).0)), End::Whole);
    assert_eq!(got.len(), 4, "0, 30, 60 and 90 s");
    for (n, at) in got.iter().enumerate() {
        let t = n as u32 * EVERY_BIG;
        assert!(*at <= t && at + 5 >= t, "picture {n} is of second {at}: {got:?}");
    }
}

#[test]
fn it_ends_when_told_and_what_is_no_film_fails() {
    let Some(f) = film(65, 1, "mkv") else { return };
    let got = Cell::new(0);
    assert_eq!(pictures(of(&f, "matroska", 65, false, 0), &|| got.get() < 2, &mut |_| got.set(got.get() + 1)), End::Stopped);
    assert_eq!(got.get(), 2);
    let none = Arc::new(vec![7u8; 100_000]);
    for big in [false, true] { assert_eq!(pictures(of(&none, "matroska", 65, big, 0), &|| true, &mut |_| panic!("a picture")), End::Failed); }
}
