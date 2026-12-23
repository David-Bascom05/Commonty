//! One copy of the app at a time (desktop). The first holds the app's folder
//! and listens on this machine alone; a later start finds the folder held, asks
//! the first to bring its window up, and ends.

use commonty_storage::folder::{hold, Folder};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

// where the first listens: its port and the word it answers to, in the app's
// own folder
const RUNNING: &str = "running";
// the most either end waits for the other
const ANSWER: Duration = Duration::from_secs(2);

static HELD: Mutex<Option<Folder>> = Mutex::new(None);

/// True when this is the only copy: it holds `dir` until it ends, and `show`
/// runs whenever a later start asks. False when another copy has it, which was
/// asked to show itself unless this start is a `quiet` one (at login).
pub fn first(dir: &Path, quiet: bool, show: impl Fn() + Send + 'static) -> bool {
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("the app's folder: {e}");
        return true;
    }
    match hold(dir) {
        Ok(folder) => {
            *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(folder);
            if let Err(e) = listen(dir, show) {
                eprintln!("a second start will not bring this window up: {e}");
            }
            true
        }
        Err(commonty_storage::Error::Refused(who)) => {
            eprintln!("{who}");
            if !quiet {
                if let Err(e) = ask(dir) {
                    eprintln!("it did not answer: {e}");
                }
            }
            false
        }
        // a disk that takes no locks: the app still starts
        Err(e) => {
            eprintln!("the app's folder: {e}");
            true
        }
    }
}

/// Lets the folder go, for a copy about to start its own successor.
pub fn release() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn listen(dir: &Path, show: impl Fn() + Send + 'static) -> std::io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let word = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| std::io::Error::other(e.to_string()))?);
    let at = dir.join(RUNNING);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    writeln!(options.open(at)?, "{} {word}", listener.local_addr()?.port())?;
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let mut said = String::new();
            if c.set_read_timeout(Some(ANSWER)).is_ok() && BufReader::new(&c).read_line(&mut said).is_ok() && said.trim() == word {
                show();
                let _ = writeln!(c, "shown");
            }
        }
    });
    Ok(())
}

fn ask(dir: &Path) -> std::io::Result<()> {
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let at = std::fs::read_to_string(dir.join(RUNNING))?;
    let (port, word) = at.trim().split_once(' ').ok_or_else(bad)?;
    let mut c = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port.parse().map_err(|_| bad())?).into(), ANSWER)?;
    c.set_read_timeout(Some(ANSWER))?;
    writeln!(c, "{word}")?;
    let mut answer = String::new();
    BufReader::new(c).read_line(&mut answer)?;
    if answer.trim() == "shown" { Ok(()) } else { Err(bad()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const SECOND: &str = "COMMONTY_TEST_SECOND";

    // run by the test below in a process of its own: a second start
    #[test]
    fn a_second_start() {
        let Some(dir) = std::env::var_os(SECOND) else { return };
        let quiet = std::env::var_os("COMMONTY_TEST_QUIET").is_some();
        assert!(!first(dir.as_ref(), quiet, || {}), "two copies at once");
    }

    fn second(dir: &Path, quiet: bool) {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["instance::tests::a_second_start", "--exact"]).env(SECOND, dir);
        if quiet {
            c.env("COMMONTY_TEST_QUIET", "1");
        }
        let out = c.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    }

    #[test]
    fn a_second_start_shows_the_first_and_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        assert!(first(tmp.path(), false, move || tell.send(()).unwrap()));
        second(tmp.path(), false);
        // the second ended only once it was answered
        assert!(told.try_recv().is_ok(), "the first was not asked to show itself");
        second(tmp.path(), true);
        assert!(told.try_recv().is_err(), "a start at login brought the window up");
        release();
    }
}
