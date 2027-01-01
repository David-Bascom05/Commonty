//! Faces through the engine's own process, for real (docs/design/photos.md,
//! People): and what a person's own file could do there, which is nothing.
use commonty_ai_device::worker::{serve_to, FaceFiles, Worker};
use commonty_ai_faces::models;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[path = "../../faces/tests/common/mod.rs"]
mod common;
use common::engine::{alone, as_engine, engine_out};
use common::{beside, dark, finder, light, points, sface};

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(serve_to(&mut out));
    }
}

fn worker() -> Worker {
    Worker::new(Arc::new(as_engine))
}

fn files(id: &str, numbers: PathBuf) -> FaceFiles {
    let m = models::by_id("sface").unwrap();
    FaceFiles { id: id.into(), finder: finder(), points: points(), numbers, known: Some((m.wants, m.likeness)) }
}

fn own(name: &str, bytes: &[u8]) -> PathBuf {
    let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn faces_are_found_in_a_process_that_ends_when_it_is_told_to() {
    let _one = alone();
    let w = worker();
    let p = beside(&[light(), dark()]);
    // no process is started for a picture alone
    assert!(w.turn().look(p.w, p.h, &p.bytes).is_err() && !w.running());
    let sface = files("sface", sface());
    assert_eq!(w.turn().faces(&sface).unwrap(), Some(sface.known.unwrap().1));
    for _ in 0..2 {
        assert_eq!(w.turn().look(p.w, p.h, &p.bytes).unwrap().len(), 2);
    }
    // fewer bytes than the picture says: refused here, and the process is still in step
    assert!(w.turn().look(p.w, p.h, &p.bytes[1..]).is_err());
    assert_eq!(w.turn().look(p.w, p.h, &p.bytes).unwrap().len(), 2);
    // the same model is not read again, another one is
    w.turn().faces(&sface).unwrap();
    let mine = FaceFiles { id: "mine".into(), known: None, ..sface };
    assert_eq!(w.turn().faces(&mine).unwrap(), None);
    assert_eq!(w.turn().look(p.w, p.h, &p.bytes).unwrap().len(), 2);
    w.end();
    assert!(!w.running() && w.turn().look(p.w, p.h, &p.bytes).is_err());
}

// Threat: a model's file of the person's own that is broken or made to do harm ends no more than its own process
#[test]
fn a_broken_file_is_said_and_the_next_model_works() {
    let _one = alone();
    let w = worker();
    let whole = std::fs::read(sface()).unwrap();
    let mut changed = whole.clone();
    // its lengths and shapes, at the end of the file, with every byte another
    let n = changed.len();
    changed[n - 2000..].iter_mut().for_each(|b| *b ^= 0x55);
    for (name, bytes) in [("cut", &whole[..whole.len() / 2]), ("none", b"rm -rf /".as_slice()), ("empty", b""), ("changed", &changed)] {
        let p = own(name, bytes);
        let e = w.turn().faces(&FaceFiles { known: None, ..files(name, p.clone()) }).unwrap_err();
        assert!(!e.is_empty() && !w.running(), "{name}: {e}");
        std::fs::remove_file(&p).unwrap();
    }
    assert!(w.turn().faces(&FaceFiles { known: None, ..files("gone", "/nowhere/x.onnx".into()) }).is_err());
    w.turn().faces(&files("sface", sface())).unwrap();
}

/// What the process may still do once a model is in it: asked of the system itself
#[cfg(target_os = "linux")]
#[test]
fn with_a_model_in_it_the_process_reaches_no_file_no_net_and_no_other_program() {
    let _one = alone();
    let to = own("pid", b"");
    let to2 = to.clone();
    let w = Worker::new(Arc::new(move || {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", "echo $$ > \"$0\"; exec \"$@\" 3>&1 1>&2"]).arg(&to2).arg(std::env::current_exe().unwrap());
        c.args(["--exact", "the_engine", "--nocapture"]).env("COMMONTY_TEST_ENGINE", "1");
        c
    }));
    w.turn().faces(&files("sface", sface())).unwrap();
    let pid: u32 = std::fs::read_to_string(&to).unwrap().trim().parse().unwrap();
    std::fs::remove_file(&to).unwrap();
    // every thread of it, those the engine started before too
    let mut threads = 0;
    for t in std::fs::read_dir(format!("/proc/{pid}/task")).unwrap() {
        let s = std::fs::read_to_string(t.unwrap().path().join("status")).unwrap();
        let of = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).unwrap().trim().to_string();
        assert_eq!((of("Seccomp:").as_str(), of("NoNewPrivs:").as_str()), ("2", "1"));
        threads += 1;
    }
    assert!(threads >= 2);
    let limits = std::fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let data: Vec<&str> = limits.lines().find(|l| l.starts_with("Max data size")).unwrap().split_whitespace().skip(3).take(2).collect();
    assert_eq!(data, ["4294967296"; 2]);
}
