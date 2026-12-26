//! What a STEP file's solids look like, for a viewer: the file is given to
//! `commonty-shapes` (program/), which shuts itself in before it reads a byte
//! of it, and what that writes is given back as it is. Its reader is the
//! page's (app/web/shared/preview/read/shapes.js), and believes none of it.
//! Nothing touches the disk; both ends are pipes.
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

pub const NOWHERE: &str = "3D for this kind of file is not on this computer yet.";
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

/// The shapes of `file`, or why there are none, in words for the person.
/// Ended at once when `still` says no (the app locked)
pub fn shapes(file: &[u8], still: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    by(&program().ok_or(NOWHERE)?, LONGEST, file, still)
}

/// The same with this program, for this long at most
pub fn by(program: &Path, longest: Duration, file: &[u8], still: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    if file.len() > MOST {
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
        .env_clear()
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
        s.spawn(move || _ = to.write_all(file));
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
