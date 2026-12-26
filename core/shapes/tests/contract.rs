//! What commonty-shapes promises its dependents: an answer or plain words,
//! never a hang, and nothing left running.
#![cfg(target_os = "linux")]
use commonty_shapes::{by, Of, MOST};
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
    assert_eq!(by(&p, LONG, &Of::Step(file.clone()), || true).unwrap(), file);
    // a program that never reads its file
    let (_d, p) = stand_in("echo no");
    assert_eq!(by(&p, LONG, &Of::Step(file.clone()), || true).unwrap(), b"no\n");
}

#[test]
fn how_it_ended_is_said_plainly() {
    for (end, says) in [("kill -SYS $$", "may not"), ("kill -ABRT $$", "memory"), ("kill -XCPU $$", "too long"), ("exit 3", "contained"), ("exit 4", "too large"), ("exit 6", "too large"), ("exit 5", "can't be read"), ("exit 101", "can't be read")] {
        let (_d, p) = stand_in(end);
        let e = by(&p, LONG, &Of::Step(b"x".to_vec()), || true).unwrap_err();
        assert!(e.contains(says), "{end}: {e}");
    }
    assert!(by("/nonexistent/shapes".as_ref(), LONG, &Of::Step(b"x".to_vec()), || true).unwrap_err().contains("not on this computer"));
    assert!(by("/nonexistent/shapes".as_ref(), LONG, &Of::Step(vec![0; MOST + 1]), || true).unwrap_err().contains("too large"));
}

#[test]
fn a_drawing_is_asked_for_as_one_and_called_one() {
    let none = &mut |_: &str| Ok(None);
    let of = Of::file("site/Plan.DWG", b"AC1032".to_vec(), none, || true).unwrap();
    assert!(matches!(of, Of::Dwg(_)));
    let (_d, p) = stand_in("echo $1; cat");
    assert_eq!(by(&p, LONG, &of, || true).unwrap(), b"dwg\nAC1032");
    for (end, says) in [("exit 5", "This drawing can't be read."), ("exit 6", "This drawing is too large"), ("kill -ABRT $$", "This drawing needs more memory"), ("printf 'too old'; exit 8", "too old")] {
        let (_d, p) = stand_in(end);
        let e = by(&p, LONG, &of, || true).unwrap_err();
        assert!(e.contains(says), "{end}: {e}");
    }
}

#[test]
fn one_that_goes_on_is_ended() {
    let (d, p) = stand_in(r#"echo $$ > "${0%/*}/pid"; exec /bin/sleep 600"#);
    let began = Instant::now();
    let gone = || {
        let pid = std::fs::read_to_string(d.path().join("pid")).unwrap();
        assert!(!std::path::Path::new("/proc").join(pid.trim()).exists());
    };
    assert!(by(&p, Duration::from_millis(300), &Of::Step(b"x".to_vec()), || true).unwrap_err().contains("too long"));
    gone();
    // locked while it runs
    let started = || !d.path().join("pid").exists();
    std::fs::rename(d.path().join("pid"), d.path().join("first")).unwrap();
    assert_eq!(by(&p, LONG, &Of::Step(b"x".to_vec()), started).unwrap_err(), "locked");
    gone();
    assert!(began.elapsed() < LONG);
}

#[test]
fn a_locked_app_starts_none() {
    let (d, p) = stand_in(r#"touch "${0%/*}/ran""#);
    let asked = AtomicBool::new(false);
    assert_eq!(by(&p, LONG, &Of::Step(b"x".to_vec()), || asked.swap(true, Ordering::SeqCst) && false).unwrap_err(), "locked");
    assert!(!d.path().join("ran").exists());
}

#[test]
fn a_document_goes_over_with_the_files_it_names() {
    let (_d, p) = stand_in(r#"[ "$1" = fg ] && [ "$FORGECAD_CACHE" = off ] && exec /bin/cat"#);
    let of = Of::Fg(vec![("a/b.fg".into(), b"one".to_vec()), ("c.fg".into(), vec![])]);
    assert_eq!(by(&p, LONG, &of, || true).unwrap(), b"\x02\0\0\0\x06\0\0\0a/b.fg\x03\0\0\0one\x04\0\0\0c.fg\0\0\0\0");
    // why it doesn't build is the document's own: words, and not too many
    let (_d, p) = stand_in(r#"printf 'Line 3: no \033[31msuch\nname'; exit 8"#);
    assert_eq!(by(&p, LONG, &of, || true).unwrap_err(), "Line 3: no [31msuchname");
    let (_d, p) = stand_in("head -c 5000 /dev/zero | tr '\\0' x; exit 8");
    assert_eq!(by(&p, LONG, &of, || true).unwrap_err().len(), 400);
}

#[test]
fn a_document_brings_what_it_names_and_nothing_from_elsewhere() {
    let here = |p: &str| -> Option<&'static str> {
        Some(match p {
            "asm/two.fg" => "a = part(\"../parts/a.fg\") # \"parts/none.fg\"\nb = part(\"sub/b.fg\")\nc = import(\"/etc/passwd.fg\")\nd = part(\"../../out.fg\")",
            "parts/a.fg" => "use = part(\"../asm/two.fg\")\ns = import(\"a.step\")",
            "parts/a.step" => "\"asm/c.fg\"",
            "asm/sub/b.fg" => "n = 1.5",
            "asm/c.fg" | "out.fg" => "no",
            "parts/materials/" => "own.toml\nread.me\n../../out.toml",
            "parts/materials/own.toml" => "[steel]",
            _ => return None,
        })
    };
    let mut asked = vec![];
    let mut beside = |p: &str| { asked.push(p.to_string()); Ok(here(p).map(|t| t.as_bytes().to_vec())) };
    let Of::Fg(all) = Of::file("asm/two.fg", here("asm/two.fg").unwrap().into(), &mut beside, || true).unwrap() else { panic!("a document") };
    let names: Vec<_> = all.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(names, ["asm/two.fg", "asm/sub/b.fg", "parts/a.fg", "parts/a.step", "parts/materials/own.toml"]);
    assert!(asked.iter().all(|p| !p.contains("..") && !p.starts_with('/') && !p.contains("passwd")), "{asked:?}");
    // files that name each other without end, or are too much together
    let mut n = 0;
    let mut endless = |_: &str| { n += 1; Ok(Some(format!("part(\"{n}.fg\")").into_bytes())) };
    assert!(Of::file("a.fg", b"part(\"0.fg\")".to_vec(), &mut endless, || true).err().unwrap().contains("too large"));
    let mut heavy = |_: &str| Ok(Some(vec![0; MOST]));
    assert!(Of::file("a.fg", b"part(\"0.step\")".to_vec(), &mut heavy, || true).err().unwrap().contains("too large"));
    // locked meanwhile; and what can't be read is said
    assert_eq!(Of::file("a.fg", b"part(\"0.fg\")".to_vec(), &mut |_| panic!("read"), || false).err().unwrap(), "locked");
    assert_eq!(Of::file("a.fg", b"part(\"0.fg\")".to_vec(), &mut |_| Err("gone".into()), || true).err().unwrap(), "gone");
    // a STEP file is itself alone
    assert!(matches!(Of::file("A.STEP", b"\"b.fg\"".to_vec(), &mut |_| panic!("read"), || true).unwrap(), Of::Step(_)));
}

// the names are looked for before the program is there to keep the text in: a
// document made of nothing else ends as soon as there are too many
#[test]
fn a_document_of_a_million_names_ends_at_once() {
    let began = Instant::now();
    let refused = |path: &str, text: String| Of::file(path, text.into_bytes(), &mut |_| Ok(None), || true).err();
    let many = |n: usize, name: &dyn Fn(usize) -> String| (0..n).map(|i| format!("\"{}\"\n", name(i))).collect::<String>();
    // different ones; the same again and again, past what is read of a text; both
    for text in [many(1_000_000, &|i| format!("{i}.fg")), many(1_000_000, &|_| "a.fg".into()), many(400_000, &|i| format!("{}.fg", i % 5_000))] {
        assert!(refused("a.fg", text).unwrap().contains("too large"));
    }
    // the same one as often as a text may hold it is one name
    let mut asked = 0;
    let all = Of::file("a.fg", many(500_000, &|_| "b.fg".into()).into_bytes(), &mut |p| { asked += usize::from(p == "b.fg"); Ok(None) }, || true).unwrap();
    assert!(matches!(all, Of::Fg(a) if a.len() == 1) && asked == 1);
    // a path without end, of the document or in it
    assert!(refused(&format!("{}/a.fg", "d/".repeat(2_000)), "\"b.fg\"".into()).is_some());
    let mut none = |p: &str| if p.ends_with('/') { Ok(None) } else { panic!("looked for {p}") };
    assert!(Of::file("a.fg", format!("\"{}b.fg\"", "d/".repeat(2_000)).into_bytes(), &mut none, || true).is_ok());
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    // locked while it looks
    let looks = std::cell::Cell::new(0);
    let still = || { looks.set(looks.get() + 1); looks.get() < 3 };
    assert_eq!(Of::file("a.fg", many(400_000, &|_| "b.fg".into()).into_bytes(), &mut none, still).err().unwrap(), "locked");
}
