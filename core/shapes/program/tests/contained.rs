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
