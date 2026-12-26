//! The program from the outside: what it draws of a file, and with
//! `--features probe` what it can't do though it tries.
#![cfg(target_os = "linux")]
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output, Stdio};

const STAND: &[u8] = include_bytes!("stand.step");

fn run(args: &[&str], file: &[u8]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_commonty-shapes"))
        .args(args).env_clear().env("FORGECAD_THREADS", "2").env("MALLOC_ARENA_MAX", "2")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let _ = c.stdin.take().unwrap().write_all(file);
    c.wait_with_output().unwrap()
}

#[test]
fn an_assembly_is_drawn() {
    let o = run(&[], STAND);
    assert!(o.status.success(), "{:?}", o.status);
    assert_eq!(&o.stdout[..12], b"CSHP\x01\0\0\0\x02\0\0\0");
    let text = String::from_utf8_lossy(&o.stdout);
    for name in ["Plate", "Post", "Stand", "Left post", "Right post"] { assert!(text.contains(name), "{name}"); }
    assert_eq!(&o.stdout[o.stdout.len() - 4..], [0; 4], "every part is drawn");
}

fn bundle(all: &[(&str, &str)]) -> Vec<u8> {
    let mut b = (all.len() as u32).to_le_bytes().to_vec();
    for (path, text) in all { for part in [path, text] { b.extend((part.len() as u32).to_le_bytes()); b.extend(part.as_bytes()); } }
    b
}
const PLATE: &str = "properties(material: \"1008 cold rolled\")\nshared t = 4\nsketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (60, 40))\n}\nplate = extrude(s, t)\n";
const TWO: &str = "assembly\nbase = part(\"parts/plate.fg\", ground: true)\nlid = part(\"parts/plate.fg\", with: {t: 2}, at: pose(at: (0, 0, 20)))\n";

#[test]
fn a_document_is_built_and_drawn() {
    let o = run(&["fg"], &bundle(&[("parts/plate.fg", PLATE)]));
    assert!(o.status.success(), "{:?}: {}", o.status, String::from_utf8_lossy(&o.stdout));
    assert_eq!(&o.stdout[..12], b"CSHP\x01\0\0\0\x01\0\0\0");
    // an assembly and the part it names, twice: each by its name
    let o = run(&["fg"], &bundle(&[("two.fg", TWO), ("parts/plate.fg", PLATE)]));
    let said = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{:?}: {said}", o.status);
    for name in ["base", "lid"] { assert!(said.contains(name), "{name}"); }
    // and that part of its material's colour, once
    assert!(o.stdout.windows(9).any(|w| w == b"plate\x01\x8c\x8f\x93"), "{:?}", &o.stdout[..60]);
    // a part made in the shape of another body that stays, of its project's own material
    let cup = "sketch foot(on: xy) {\n  r = circle((0, 0), 20)\n}\nmould = extrude(foot, -10)\npart = thermoform(mould, t: 1, material: \"PETG\", tool: \"female\")\n";
    let o = run(&["fg"], &bundle(&[("cup.fg", cup)]));
    assert!(o.status.success(), "{:?}: {}", o.status, String::from_utf8_lossy(&o.stdout));
    // a project's own material: its colour, of a part alone and of one that is placed
    let (own, made) = ("[[material]]\nname = \"our orange\"\nfamily = \"aluminium\"\ndensity = 2700\ncolour = \"#E8742A\"\nsource = \"ours\"\n", PLATE.replace("1008 cold rolled", "our orange"));
    let o = run(&["fg"], &bundle(&[("two.fg", TWO), ("parts/plate.fg", &made), ("parts/materials/own.toml", own)]));
    assert!(o.stdout.windows(9).any(|w| w == b"plate\x01\xe8\x74\x2a"), "{}", String::from_utf8_lossy(&o.stdout[..100]));
    let o = run(&["fg"], &bundle(&[("parts/plate.fg", &made), ("parts/materials/own.toml", own)]));
    assert!(o.stdout.windows(4).any(|w| w == b"\x01\xe8\x74\x2a"), "{}", String::from_utf8_lossy(&o.stdout[..100]));
    // without that part it is said, and nothing is looked for elsewhere
    assert_eq!(run(&["fg"], &bundle(&[("two.fg", TWO)])).status.code(), Some(8));
    // one that doesn't build says where
    let o = run(&["fg"], &bundle(&[("bad.fg", "a = 1\nb = nothing_of_this_name(3)\n")]));
    assert_eq!(o.status.code(), Some(8));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("Line 2: "), "{}", String::from_utf8_lossy(&o.stdout));
    // and one that needs a table that is left out
    let o = run(&["fg"], &bundle(&[("shop.fg", "sketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (60, 40))\n}\nb = sheet(s, t: 0.063in, vendor: \"sendcutsend\", material: \"5052-H32 aluminum\")\n")]));
    assert_eq!(o.status.code(), Some(8));
    assert!(String::from_utf8_lossy(&o.stdout).contains("sendcutsend"), "{}", String::from_utf8_lossy(&o.stdout));
    // files it was not handed are not there, wherever they are said to be
    for path in ["../other.fg", "/etc/passwd", ""] { assert_eq!(run(&["fg"], &bundle(&[(path, PLATE)])).status.code(), Some(8), "{path}"); }
}

// what others measured or printed as a table is not handed on with the program
#[test]
fn the_numbers_for_cutting_are_left_out() {
    let all = std::fs::read(env!("CARGO_BIN_EXE_commonty-shapes")).unwrap();
    let has = |what: &[u8]| all.windows(what.len()).any(|w| w == what);
    assert!(has(b"\nname = \"1008 cold rolled\"\n"), "the materials are there");
    for not in ["iscar.com", "arxiv.org/abs/2209.04197", "\nmachining."] { assert!(!has(not.as_bytes()), "{not}"); }
}

// a file whose first shape is a curve on a surface, which has no units: its
// parts stand where they stood. One of a place that can't be read is left out
// and counted, and the others stand
#[test]
fn a_part_stands_in_its_place_or_nowhere() {
    let text = std::str::from_utf8(STAND).unwrap();
    // (first is the lowest number)
    let flat = "DATA;\n#1=(GEOMETRIC_REPRESENTATION_CONTEXT(2)PARAMETRIC_REPRESENTATION_CONTEXT()REPRESENTATION_CONTEXT('2D',''));\n#2=DEFINITIONAL_REPRESENTATION('',(#900017),#1);\n";
    let whole = run(&[], STAND);
    assert_eq!(run(&[], text.replace('#', "#9000").replacen("DATA;\n", flat, 1).as_bytes()).stdout, whole.stdout);
    let bad = |n: usize| ["#17,#25", "#21,#29", "#21,#33"].iter().take(n).fold(text.to_string(), |t, p| { assert!(t.contains(p)); t.replacen(p, "#1,#2", 1) });
    let left = |n: usize| { let o = run(&[], bad(n).as_bytes()).stdout; (u32::from_le_bytes(*o.last_chunk().unwrap()), String::from_utf8_lossy(&o).contains("Right post")) };
    assert_eq!((left(0), left(1), left(3)), ((0, true), (1, true), (2, false)));
}

// whatever is done to a file: an answer, or one of the ends its caller has
// words for, and never a call it may not make
#[test]
fn a_spoiled_document_ends_plainly() {
    let mut seed = 11u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    for i in 0..200 {
        let mut b = if i % 2 == 0 { PLATE } else { TWO }.as_bytes().to_vec();
        for _ in 0..=next(4) {
            let at = next(b.len());
            match next(3) {
                0 => b[at] = b' ' + next(95) as u8,
                1 => { let to = (at + next(20)).min(b.len()); b.drain(at..to); if b.is_empty() { b.push(b' '); } }
                _ => { let to = (at + next(60)).min(b.len()); let part = b[at..to].to_vec(); let there = next(b.len()); b.splice(there..there, part); }
            }
        }
        let text = String::from_utf8(b).unwrap();
        let end = run(&["fg"], &bundle(&[("two.fg", &text), ("parts/plate.fg", PLATE)])).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6 | 8)), "{i}: {end:?} {:?}\n{text}", end.signal());
    }
}

#[test]
fn a_spoiled_file_ends_plainly() {
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    for i in 0..400 {
        let mut b = STAND.to_vec();
        for _ in 0..=next(6) {
            let at = next(b.len());
            match next(5) {
                0 => b[at] = next(256) as u8,
                1 => b.truncate(at.max(1)),
                2 => { let to = (at + next(400)).min(b.len()); let part = b[at..to].to_vec(); let there = next(b.len()); b.splice(there..there, part); }
                3 => { let to = (at + next(80)).min(b.len()); b.drain(at..to); if b.is_empty() { b.push(b' '); } }
                // another number, very often another thing's
                _ => if let Some(d) = b[at..].iter().position(u8::is_ascii_digit) { b[at + d] = b'0' + next(10) as u8; },
            }
        }
        let end = run(&[], &b).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6)), "{i}: {end:?} {:?}", end.signal());
    }
}

#[cfg(feature = "probe")]
#[test]
fn it_can_do_nothing_else() {
    let tries = |what: &str| run(&[what], b"").status;
    for what in ["nothing", "threads"] { assert!(tries(what).success(), "{what}"); }
    for what in ["network", "socket", "home", "write", "program", "signal", "code", "fork", "memory"] {
        let end = tries(what);
        // refused, or ended by the system for asking
        assert!(end.code() == Some(1) || end.signal() == Some(libc::SIGSYS), "{what}: {end:?}");
    }
}

#[cfg(feature = "probe")]
#[test]
fn its_memory_and_its_time_end() {
    assert_eq!(run(&["too much memory"], b"").status.signal(), Some(libc::SIGABRT));
    assert!(matches!(run(&["time"], b"").status.signal(), Some(libc::SIGKILL | libc::SIGXCPU)));
}
