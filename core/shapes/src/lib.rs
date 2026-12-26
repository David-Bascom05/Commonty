//! What the solids of a STEP or .fg file look like, or a DWG drawing, for a
//! viewer: it is given to
//! `commonty-shapes` (program/), which shuts itself in before it reads a byte
//! of it, and what that writes is given back as it is. Its reader is the
//! page's (app/web/shared/preview/read/shapes.js, dwg.js), and believes none of it.
//! Nothing touches the disk; both ends are pipes.
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PROGRAM: &str = "commonty-shapes";
/// Of a file, and of what is made of it
pub const MOST: usize = 64 << 20;
/// How long one file may take
pub const LONGEST: Duration = Duration::from_secs(20);

pub const NOWHERE: &str = "This kind of file can't be drawn on this computer yet.";
const LOCKED: &str = "locked";
const TOO_LARGE: &str = "This model is too large to be shown here.";
const TOO_LONG: &str = "This model takes too long to be shown here.";
#[cfg(unix)]
const TOO_MUCH: &str = "This model needs more memory than a preview may use.";
const UNREAD: &str = "This file can't be read as a 3D model.";
#[cfg(unix)]
const FORBIDDEN: &str = "This file made its reader try something it may not, so it was stopped.";
const NOT_CONTAINED: &str = "This computer can't keep the reader of 3D files contained, so none is read.";

/// The program where the app keeps its own: beside it, or in `../lib/commonty`
/// (the Nix build). Never from the PATH
pub fn program() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let me = std::env::current_exe().ok()?;
    let dir = me.parent()?;
    [dir.join(PROGRAM), dir.join("../lib/commonty").join(PROGRAM)].into_iter().find(|p| p.is_file())
}

// one file at a time: each may take gigabytes
static TURN: Mutex<()> = Mutex::new(());

/// The shapes of the file at `path`, or why there are none, in words for the
/// person. `beside` reads another file of the same repository at the same
/// commit, None where there is none; of a folder ("parts/") the names of its
/// files, one on each line. Ended at once when `still` says no (the
/// app locked)
pub fn shapes(path: &str, file: Vec<u8>, beside: Beside, still: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    let program = program().ok_or(NOWHERE)?;
    by(&program, LONGEST, &Of::file(path, file, beside, &still)?, still)
}

pub type Beside<'a> = &'a mut dyn FnMut(&str) -> Result<Option<Vec<u8>>, String>;

fn ends(path: &str, with: &str) -> bool {
    path.len() > with.len() && path.as_bytes()[path.len() - with.len()..].eq_ignore_ascii_case(with.as_bytes())
}
fn is_fg(path: &str) -> bool {
    ends(path, ".fg")
}

/// The files a document may read, by its strings: each as a path from the
/// repository's root, none that leads out of it, and none that was `seen`. The
/// text is a stranger's and read here, not in the program: no more of it is
/// looked at, or kept, than its bounds
fn named(from: &str, text: &[u8], seen: &mut BTreeSet<String>, go_on: &impl Fn() -> Result<(), String>) -> Result<BTreeSet<String>, String> {
    if text.len() > SCANNED || from.len() > PATH {
        return Err(TOO_LARGE.into());
    }
    let text = String::from_utf8_lossy(text);
    let folder = from.rsplit_once('/').map_or("", |(f, _)| f);
    let mut out = BTreeSet::new();
    for (n, s) in text.lines().flat_map(|l| l.split('"').skip(1).step_by(2)).enumerate() {
        if n % 256 == 0 {
            go_on()?;
        }
        let end = s.rsplit_once('.').map_or("", |(_, e)| e);
        if folder.len() + s.len() > PATH || s.starts_with('/') || s.contains(['\\', '\0']) || !(1..=8).contains(&end.len()) || !end.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let Some(name) = joined(folder, s) else { continue };
        if seen.contains(&name) {
            continue;
        }
        if seen.len() >= NAMES {
            return Err(TOO_LARGE.into());
        }
        seen.insert(name.clone());
        out.insert(name);
    }
    Ok(out)
}

fn joined(folder: &str, name: &str) -> Option<String> {
    let mut at: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(name.split('/')) {
        match part {
            "" | "." => {}
            ".." => drop(at.pop()?),
            p => at.push(p),
        }
    }
    Some(at.join("/"))
}

/// A file whose shapes are asked for
pub enum Of {
    /// a STEP file, IGES or Parasolid: the program tells them apart
    Step(Vec<u8>),
    /// a DWG drawing
    Dwg(Vec<u8>),
    /// a ForgeCAD document (.fg) and the files it names, each with its path
    /// from the repository's root; the document is the first
    Fg(Vec<(String, Vec<u8>)>),
}

// how many files a document may name, those these name among them, and how many
// names are looked for: each is a walk through the repository's folders
const FILES: usize = 300;
const NAMES: usize = 3_000;
// of one document's text, as the page's own reader (read/fg.js), and of a path
const SCANNED: usize = 4 << 20;
const PATH: usize = 1_000;
// a project's own materials and shops, which ForgeCAD reads by their folder
const LIBRARIES: [&str; 2] = ["materials", "vendors"];
const GATHERING: Duration = Duration::from_secs(5);

impl Of {
    /// What the program is given for the file at `path`
    pub fn file(path: &str, file: Vec<u8>, beside: Beside, still: impl Fn() -> bool) -> Result<Of, String> {
        if ends(path, ".dwg") {
            return Ok(Of::Dwg(file));
        }
        if !is_fg(path) {
            return Ok(Of::Step(file));
        }
        let began = Instant::now();
        let go_on = || match still() {
            false => Err(LOCKED.to_string()),
            true if began.elapsed() > GATHERING => Err(TOO_LONG.to_string()),
            true => Ok(()),
        };
        // what a document names, then what those name, each file once
        let (mut all, mut seen, mut at) = (vec![(path.to_string(), file)], BTreeSet::from([path.to_string()]), 0);
        let (mut size, mut looked) = (all[0].1.len(), BTreeSet::new());
        while let Some((from, text)) = all.get(at) {
            let mut names = if is_fg(from) { named(from, text, &mut seen, &go_on)? } else { BTreeSet::new() };
            // and those it finds without a name: the libraries in its folder
            let folder = from.rsplit_once('/').map_or("", |(f, _)| f);
            if is_fg(from) && looked.insert(folder.to_string()) {
                for library in LIBRARIES {
                    go_on()?;
                    let Some(at) = joined(folder, library) else { continue };
                    let files = beside(&format!("{at}/"))?.unwrap_or_default();
                    if files.len() > SCANNED {
                        return Err(TOO_LARGE.into());
                    }
                    for file in String::from_utf8_lossy(&files).lines().filter(|f| f.ends_with(".toml") && !f.contains(['/', '\\', '\0'])) {
                        let name = format!("{at}/{file}");
                        if name.len() > PATH || seen.len() >= NAMES {
                            return Err(TOO_LARGE.into());
                        }
                        if seen.insert(name.clone()) {
                            names.insert(name);
                        }
                    }
                }
            }
            for name in names {
                go_on()?;
                // one that isn't there: the document says so when it's built
                let Some(b) = beside(&name)? else { continue };
                size += b.len();
                all.push((name, b));
                if size > MOST || all.len() > FILES {
                    return Err(TOO_LARGE.into());
                }
            }
            at += 1;
        }
        Ok(Of::Fg(all))
    }

    fn size(&self) -> usize {
        match self {
            Of::Step(b) | Of::Dwg(b) => b.len(),
            Of::Fg(all) => 4 + all.iter().map(|(p, b)| 8 + p.len() + b.len()).sum::<usize>(),
        }
    }
    /// as the program reads it (program/src/fg.rs)
    fn write(&self, to: &mut impl Write) -> std::io::Result<()> {
        // no more than MOST in all, so each length fits
        let long = |n: usize| (n as u32).to_le_bytes();
        match self {
            Of::Step(b) | Of::Dwg(b) => to.write_all(b),
            Of::Fg(all) => {
                to.write_all(&long(all.len()))?;
                for (path, bytes) in all {
                    for part in [path.as_bytes(), bytes] {
                        to.write_all(&long(part.len()))?;
                        to.write_all(part)?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// The same with this program, for this long at most
pub fn by(program: &Path, longest: Duration, of: &Of, still: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    let made = read_by(program, longest, of, still);
    match of {
        // a drawing is no model
        Of::Dwg(_) => made.map_err(|why| if why == UNREAD { "This drawing can't be read.".into() } else { why.replace("This model", "This drawing").replace("of 3D files", "of drawings") }),
        _ => made,
    }
}

fn read_by(program: &Path, longest: Duration, of: &Of, still: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    if of.size() > MOST {
        return Err(TOO_LARGE.into());
    }
    let wait = || std::thread::sleep(Duration::from_millis(3));
    let _turn = loop {
        if !still() {
            return Err(LOCKED.into());
        }
        match TURN.try_lock() {
            Ok(t) => break t,
            Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => wait(),
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2)).min(4);
    let mut child = Command::new(program)
        .args(match of {
            Of::Step(_) => None,
            Of::Dwg(_) => Some("dwg"),
            Of::Fg(_) => Some("fg"),
        })
        .env_clear()
        // it can keep nothing, so it is told not to try
        .env("FORGECAD_CACHE", "off")
        .env("FORGECAD_THREADS", threads.to_string())
        // the C library's heaps, one a thread, would each take room of their own
        .env("MALLOC_ARENA_MAX", "2")
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            eprintln!("shapes: {}: {e}", program.display());
            NOWHERE
        })?;
    let (mut to, from) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
    let began = Instant::now();
    std::thread::scope(|s| {
        // one that ends before it has read everything says why itself
        s.spawn(move || _ = of.write(&mut to));
        let answer = s.spawn(move || {
            let mut out = Vec::new();
            from.take(MOST as u64 + 1).read_to_end(&mut out).map(|_| out)
        });
        let mut stopped = None;
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => stopped = Some(UNREAD),
            }
            if !still() {
                stopped = Some(LOCKED);
            } else if began.elapsed() > longest {
                stopped = Some(TOO_LONG);
            } else if answer.is_finished() && began.elapsed() > longest / 2 {
                // it closed its end, or said more than is read, and goes on
                stopped = Some(TOO_LARGE);
            }
            if stopped.is_some() {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            wait();
        };
        let out = answer.join().ok().and_then(|r| r.ok());
        if let Some(why) = stopped {
            return Err(why.to_string());
        }
        // a document that doesn't build: its own words for why
        if let (Some(8), Some(why)) = (ended.and_then(|s| s.code()), &out) {
            let why: String = String::from_utf8_lossy(why).chars().filter(|c| !c.is_control()).take(400).collect();
            return Err(if why.is_empty() { UNREAD.into() } else { why });
        }
        ended.map_or(Err(UNREAD), said)?;
        match out {
            Some(out) if out.len() > MOST => Err(TOO_LARGE.into()),
            Some(out) => Ok(out),
            None => Err(UNREAD.into()),
        }
    })
}

/// How it ended, in words (program/src/main.rs says them as numbers)
fn said(status: ExitStatus) -> Result<(), &'static str> {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        // SIGSYS, a call it may not make; SIGXCPU and SIGKILL, its time spent;
        // SIGABRT and SIGSEGV, no memory to be had
        return Err(match signal {
            31 => FORBIDDEN,
            9 | 24 => TOO_LONG,
            6 | 11 => TOO_MUCH,
            _ => UNREAD,
        });
    }
    match status.code() {
        Some(0) => Ok(()),
        Some(3) => Err(NOT_CONTAINED),
        Some(4 | 6) => Err(TOO_LARGE),
        _ => Err(UNREAD),
    }
}
