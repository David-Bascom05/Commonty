//! `commonty-shapes`: a STEP, IGES or Parasolid file on standard input, or
//! with `fg` a ForgeCAD document and the files it names (`fg`), its parts as
//! triangles on standard output (`wire`); with `dwg` a drawing, as lines and
//! areas (`dwg`). Shut in before it reads a
//! byte (`shut`); ended by whoever started it when it takes too long.
mod dwg;
mod fg;
mod paint;
mod shut;
mod wire;

use std::io::{Read, Write};
use std::process::ExitCode;

/// Bytes of a file, and of the answer.
const MOST: usize = 64 << 20;

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(5)));
    // before anything else of the file, and before there is a second thread
    if let Err(e) = shut::shut() {
        eprintln!("shapes: this computer can't contain it: {e}");
        return ExitCode::from(3);
    }
    let what = std::env::args().nth(1);
    #[cfg(feature = "probe")]
    if let Some(what) = what.as_deref().filter(|w| !["fg", "dwg"].contains(w)) { return probe(what); }
    let mut text = Vec::new();
    if std::io::stdin().lock().take(MOST as u64 + 1).read_to_end(&mut text).is_err() || text.len() > MOST { return ExitCode::from(4); }
    if what.as_deref() == Some("dwg") {
        return match dwg::written(&text) {
            Ok(out) if out.len() > MOST => ExitCode::from(6),
            Ok(out) if std::io::stdout().lock().write_all(&out).is_ok() => ExitCode::SUCCESS,
            Ok(_) => ExitCode::from(7),
            Err(dwg::No::Unread) => ExitCode::from(5),
            Err(dwg::No::TooMuch) => ExitCode::from(6),
            Err(dwg::No::Old) => { let _ = std::io::stdout().lock().write_all(b"A DWG file from before AutoCAD 2000 can't be read here."); ExitCode::from(8) }
        };
    }
    let mut said = fg::Said::default();
    if what.as_deref() == Some("fg") {
        (text, said) = match fg::step(text) {
            Ok(made) => made,
            Err(why) => {
                // the document's own fault, in ForgeCAD's words: the page shows them as text
                let said: String = why.chars().map(|c| if c.is_control() { ' ' } else { c }).take(400).collect();
                return if std::io::stdout().lock().write_all(said.as_bytes()).is_ok() { ExitCode::from(8) } else { ExitCode::from(7) };
            }
        };
        if text.len() > MOST { return ExitCode::from(6); }
    }
    let limits = forge_step::part21::Limits { max_bytes: MOST, max_values: 32 << 20, max_instances: 8 << 20, ..Default::default() };
    let Ok(read) = forge_step::read::import_drawn(&text, &limits) else { return ExitCode::from(5) };
    let colours = paint::colours(&text, &limits);
    // it says how its parts stand, and that can't be read, of all or of some
    let lost = read.stats.incomplete_placements || (read.occurrences.is_empty() && text.windows(30).any(|w| w == b"NEXT_ASSEMBLY_USAGE_OCCURRENCE"));
    drop(text);
    match wire::written(read, &colours, &said, lost) {
        Ok(out) if out.len() > MOST => ExitCode::from(6),
        Ok(out) if std::io::stdout().lock().write_all(&out).is_ok() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(7),
        Err(wire::TooMuch) => ExitCode::from(6),
    }
}

/// Tries what it must not be able to do; ends well only where it could.
#[cfg(feature = "probe")]
fn probe(what: &str) -> ExitCode {
    let done = match what {
        "nothing" => true,
        "network" => std::net::TcpStream::connect("127.0.0.1:9").is_ok() || std::net::UdpSocket::bind("127.0.0.1:0").is_ok(),
        "socket" => std::os::unix::net::UnixStream::pair().is_ok(),
        "home" => std::fs::File::open("/home").is_ok() || std::fs::File::open("/etc/passwd").is_ok(),
        "write" => std::fs::write("/tmp/commonty-shapes-probe", "x").is_ok(),
        "program" => std::process::Command::new("/bin/true").status().is_ok(),
        // SAFETY: plain calls with numbers
        "signal" => unsafe { libc::kill(libc::getppid(), 0) == 0 },
        "code" => unsafe { libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_EXEC, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) != libc::MAP_FAILED },
        "fork" => unsafe { libc::syscall(libc::SYS_clone, libc::SIGCHLD, 0, 0, 0, 0) >= 0 },
        "memory" => { let mut all = Vec::new(); while all.len() < 64 { let mut b: Vec<u8> = Vec::new(); if b.try_reserve_exact(128 << 20).is_err() { break; } b.resize(128 << 20, 1); all.push(b); } all.len() >= 64 }
        "too much memory" => std::hint::black_box(vec![1u8; 4 << 30]).len() > 1,
        "time" => { let mut n = 0u64; loop { n = std::hint::black_box(n.wrapping_add(1)); } }
        "threads" => std::thread::spawn(|| 7).join().is_ok_and(|n| n == 7),
        _ => return ExitCode::from(2),
    };
    if done { ExitCode::SUCCESS } else { ExitCode::from(1) }
}
