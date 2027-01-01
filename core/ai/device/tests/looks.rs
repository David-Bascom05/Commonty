//! Pictures and words through the engine's own process, for real, with a
//! model made up by hand (commonty_looks::made_up): and what a picture could
//! do there, which is nothing.
use commonty_ai_device::worker::{serve_to, LooksFile, NotLooked, Worker};
use commonty_looks::made_up;
use commonty_looks::vectors::{Many, Small};
use std::path::Path;
use std::sync::Arc;
#[path = "../../faces/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
use common::engine::{alone, as_engine, engine_out};

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(serve_to(&mut out));
    }
}

fn plain(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 48, image::Rgb(rgb)).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

fn like(a: &Small, b: &Small) -> f32 {
    let mut m = Many::new(a.of.len());
    m.push(a);
    m.near(b, 1)[0]
}

fn files(dir: &Path) -> (LooksFile, LooksFile) {
    let (p, w) = made_up::model(dir);
    (LooksFile { path: p, words: false, behind: true }, LooksFile { path: w, words: true, behind: false })
}

#[test]
fn a_picture_and_its_word_are_near_each_other_out_of_two_processes() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let (p, w) = files(dir.path());
    let (pictures, words) = (Worker::new(Arc::new(as_engine)), Worker::new(Arc::new(as_engine)));
    // no process is started for a picture alone
    assert!(matches!(pictures.turn().picture(&plain([255, 0, 0])), Err(NotLooked::Gone(_))) && !pictures.running());
    pictures.turn().looks(&p).unwrap();
    words.turn().looks(&w).unwrap();
    let red = pictures.turn().picture(&plain([250, 10, 10])).unwrap();
    assert!(like(&red, &words.turn().words("red").unwrap()) > 0.3 && like(&red, &words.turn().words("blue").unwrap()) < 0.0);
    // the words' process looks at no picture
    assert!(matches!(words.turn().picture(&plain([1, 2, 3])), Err(NotLooked::This(_))));
    pictures.end();
    assert!(!pictures.running() && matches!(pictures.turn().picture(&plain([255, 0, 0])), Err(NotLooked::Gone(_))));
}

// Threat: a photo that breaks the reader. It is said of that one, and the next is looked at
#[test]
fn a_picture_that_is_none_is_said_and_the_next_is_looked_at() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let (p, _) = files(dir.path());
    let w = Worker::new(Arc::new(as_engine));
    w.turn().looks(&p).unwrap();
    let whole = plain([10, 250, 10]);
    for bad in [&b""[..], b"no picture", &whole[..whole.len() / 3], &vec![0u8; commonty_ai_device::worker::MOST_PICTURE + 1]] {
        // (a picture cut short may still be one, of what is there of it)
        assert!(!matches!(w.turn().picture(bad), Err(NotLooked::Gone(_))), "{} bytes", bad.len());
    }
    assert!(w.turn().picture(&whole).is_ok());
    // a file that is no model ends its process, and the right one works after it
    let none = dir.path().join("none.gguf");
    std::fs::write(&none, b"rm -rf /").unwrap();
    assert!(w.turn().looks(&LooksFile { path: none, ..p.clone() }).is_err() && !w.running());
    w.turn().looks(&p).unwrap();
}

/// What the process may still do once a model is in it, and how much of the computer it takes: asked of the system itself
#[cfg(target_os = "linux")]
#[test]
fn what_looks_reaches_nothing_and_goes_last() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let (p, _) = files(dir.path());
    let to = dir.path().join("pid");
    let to2 = to.clone();
    let w = Worker::new(Arc::new(move || {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", "echo $$ > \"$0\"; exec \"$@\" 3>&1 1>&2"]).arg(&to2).arg(std::env::current_exe().unwrap());
        c.args(["--exact", "the_engine", "--nocapture"]).env("COMMONTY_TEST_ENGINE", "1");
        c
    }));
    w.turn().looks(&p).unwrap();
    w.turn().picture(&plain([250, 10, 10])).unwrap();
    let pid = std::fs::read_to_string(&to).unwrap().trim().to_string();
    let mut last = 0;
    for t in std::fs::read_dir(format!("/proc/{pid}/task")).unwrap() {
        let at = t.unwrap().path();
        let s = std::fs::read_to_string(at.join("status")).unwrap();
        let of = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).unwrap().trim().to_string();
        assert_eq!((of("Seccomp:").as_str(), of("NoNewPrivs:").as_str()), ("2", "1"));
        // after the name in brackets, the 17th is how nice it is
        let stat = std::fs::read_to_string(at.join("stat")).unwrap();
        last += usize::from(stat.rsplit_once(')').unwrap().1.split_whitespace().nth(16) == Some("19"));
    }
    assert!(last >= 1, "what computes goes after all else");
}
