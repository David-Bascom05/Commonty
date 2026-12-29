//! One copy of the app at a time (desktop). The first holds the app's folder
//! and listens on this machine alone; a later start finds the folder held, asks
//! the first to bring its window up (and hands it the link it was started
//! with, if any), and ends. A first one that does not answer
//! is said to the person, who may end it.

use commonty_storage::folder::{hold, holder, Folder};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// where the first listens: its port and the word it answers to, in the app's
// own folder
const RUNNING: &str = "running";
// the whole of an exchange, for either end
const ANSWER: Duration = Duration::from_secs(2);
// the most either end reads of the other's line
const LINE: usize = 512;
// the callers heard at once: any program on the machine can call
const CALLERS: usize = 16;

static HELD: Mutex<Option<Folder>> = Mutex::new(None);

/// What a start of the app found.
pub enum Start {
    /// The only copy: it holds the folder until it ends.
    First,
    /// Another copy has the folder and needs nothing more of this one.
    Shown,
    /// Another copy has the folder and did not bring its window up. With it,
    /// that process, when it is certainly this app.
    Silent(Option<Running>),
}

/// The first one of `dir`. `show` runs whenever a later start asks, with the
/// `link` that one was given (the caller checks it), and says whether the
/// window came up. A `quiet` start (at login) asks nothing.
pub fn first(dir: &Path, quiet: bool, link: Option<&str>, show: impl Fn(Option<&str>) -> bool + Send + Sync + 'static) -> Start {
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("the app's folder: {e}");
        return Start::First;
    }
    match hold(dir) {
        Ok(folder) => {
            *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(folder);
            if let Err(e) = listen(dir, show) {
                eprintln!("a second start will not bring this window up: {e}");
            }
            Start::First
        }
        Err(commonty_storage::Error::Refused(who)) => {
            eprintln!("{who}");
            if quiet {
                return Start::Shown;
            }
            // one started before an update may know no links: shown, at least
            let asked = match link {
                Some(l) => ask(dir, Some(l)).or_else(|_| ask(dir, None)),
                None => ask(dir, None),
            };
            match asked {
                Ok(()) => Start::Shown,
                Err(e) => {
                    eprintln!("it did not answer: {e}");
                    Start::Silent(holder(dir).and_then(Running::ours))
                }
            }
        }
        // the folder's lock file cannot be made: the app still starts, and
        // says what is wrong with its folder when it opens it
        Err(e) => {
            eprintln!("the app's folder: {e}");
            Start::First
        }
    }
}

/// Lets the folder go, for a copy about to start its own successor.
pub fn release() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
}

// one line of at most LINE bytes, all of it by `by`
fn line(mut c: &TcpStream, by: Instant) -> std::io::Result<String> {
    let mut buf = [0u8; LINE];
    let mut n = 0;
    while n < LINE && !buf[..n].contains(&b'\n') {
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        c.set_read_timeout(Some(left))?;
        match c.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(String::from_utf8_lossy(&buf[..n]).trim().to_string())
}

fn listen(dir: &Path, show: impl Fn(Option<&str>) -> bool + Send + Sync + 'static) -> std::io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let word = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| std::io::Error::other(e.to_string()))?);
    let at = dir.join(RUNNING);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    writeln!(options.open(at)?, "{} {word}", listener.local_addr()?.port())?;
    let (show, word, callers) = (Arc::new(show), Arc::new(word), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            if callers.fetch_add(1, Ordering::SeqCst) >= CALLERS {
                callers.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let (show, word, callers) = (show.clone(), word.clone(), callers.clone());
            std::thread::spawn(move || {
                let said = line(&c, Instant::now() + ANSWER).unwrap_or_default();
                let (first, link) = said.split_once(' ').map_or((said.as_str(), None), |(w, l)| (w, Some(l)));
                if first == word.as_str() && show(link) {
                    let _ = writeln!(c, "shown");
                }
                callers.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Ok(())
}

fn ask(dir: &Path, link: Option<&str>) -> std::io::Result<()> {
    let by = Instant::now() + ANSWER;
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let at = std::fs::read_to_string(dir.join(RUNNING))?;
    let (port, word) = at.trim().split_once(' ').ok_or_else(bad)?;
    let mut c = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port.parse().map_err(|_| bad())?).into(), ANSWER)?;
    match link {
        Some(l) => writeln!(c, "{word} {l}")?,
        None => writeln!(c, "{word}")?,
    }
    if line(&c, by)? == "shown" { Ok(()) } else { Err(bad()) }
}

/// Another process running this very program.
pub struct Running(process::Handle);

impl Running {
    fn ours(id: u32) -> Option<Running> {
        let process = process::Handle::open(id)?;
        let same = |a: &Path, b: &Path| a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
        let mine = std::env::current_exe().ok()?;
        (id != std::process::id() && process.program().is_some_and(|p| same(&p, &mine))).then_some(Running(process))
    }

    /// Ends it, without asking it: it did not answer. False when it could not.
    pub fn end(self) -> bool {
        self.0.end()
    }
}

#[cfg(unix)]
mod process {
    use std::path::PathBuf;

    pub struct Handle(libc::pid_t);

    impl Handle {
        pub fn open(id: u32) -> Option<Handle> {
            // 0 and negative numbers name groups of processes to `kill`
            libc::pid_t::try_from(id).ok().filter(|p| *p > 1).map(Handle)
        }

        #[cfg(not(target_os = "macos"))]
        pub fn program(&self) -> Option<PathBuf> {
            std::fs::read_link(format!("/proc/{}/exe", self.0)).ok()
        }

        #[cfg(target_os = "macos")]
        pub fn program(&self) -> Option<PathBuf> {
            use std::os::unix::ffi::OsStringExt;
            let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
            // SAFETY: the buffer is as long as the length given
            let n = unsafe { libc::proc_pidpath(self.0, path.as_mut_ptr().cast(), path.len() as u32) };
            path.truncate(usize::try_from(n).ok().filter(|n| *n > 0)?);
            Some(std::ffi::OsString::from_vec(path).into())
        }

        pub fn end(self) -> bool {
            // SAFETY: a signal to one process, named by a positive number
            unsafe { libc::kill(self.0, libc::SIGKILL) == 0 }
        }
    }
}

// the four calls declared here: no library of the app's brings them
#[cfg(windows)]
mod process {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, len: *mut u32) -> i32;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    // held open from the check to the end, so both are of the same process
    pub struct Handle(*mut c_void);

    // SAFETY: a process handle may be used and closed from any thread
    unsafe impl Send for Handle {}
    // SAFETY: the calls on it through a shared reference only read
    unsafe impl Sync for Handle {}

    impl Handle {
        pub fn open(id: u32) -> Option<Handle> {
            // SAFETY: no pointers are passed
            let h = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
            (!h.is_null()).then(|| Handle(h))
        }

        pub fn program(&self) -> Option<PathBuf> {
            let mut name = vec![0u16; 32768];
            let mut len = name.len() as u32;
            // SAFETY: the handle is open and `len` is the buffer's length
            if unsafe { QueryFullProcessImageNameW(self.0, 0, name.as_mut_ptr(), &mut len) } == 0 {
                return None;
            }
            Some(std::ffi::OsString::from_wide(&name[..len as usize]).into())
        }

        pub fn end(self) -> bool {
            // SAFETY: the handle is open, with the right to end it
            unsafe { TerminateProcess(self.0, 1) != 0 }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: opened here, closed once
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    const DIR: &str = "COMMONTY_TEST_DIR";
    const PART: &str = "COMMONTY_TEST_PART";

    // run by the tests below in a process of its own: a second start, or a
    // first one that never answers
    #[test]
    fn another_start() {
        let Some(dir) = std::env::var_os(DIR) else { return };
        let dir = Path::new(&dir);
        match std::env::var(PART).unwrap().as_str() {
            // a window that does not come up: it listens and never says shown
            "hung" => {
                assert!(matches!(first(dir, false, None, |_| false), Start::First));
                println!("\nholding");
                let _ = std::io::stdin().read_to_end(&mut Vec::new());
            }
            "link" => assert!(matches!(first(dir, false, Some("commonty://guest#abc"), |_| true), Start::Shown), "the first did not answer"),
            part => assert!(matches!(first(dir, part == "quiet", None, |_| true), Start::Shown), "the first did not answer"),
        }
    }

    fn start(dir: &Path, part: &str) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["instance::tests::another_start", "--exact", "--nocapture"]).env(DIR, dir).env(PART, part);
        c
    }

    fn second(dir: &Path, part: &str) {
        let out = start(dir, part).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    }

    fn call(dir: &Path) -> TcpStream {
        let at = std::fs::read_to_string(dir.join(RUNNING)).unwrap();
        TcpStream::connect((Ipv4Addr::LOCALHOST, at.split_once(' ').unwrap().0.parse().unwrap())).unwrap()
    }

    // the claim is the process's, so one test holds it
    #[test]
    fn a_second_start_shows_the_first_and_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let tell = Mutex::new(tell);
        assert!(matches!(first(tmp.path(), false, None, move |l| tell.lock().unwrap().send(l.map(String::from)).is_ok()), Start::First));
        second(tmp.path(), "second");
        // the second ended only once it was answered
        assert_eq!(told.try_recv(), Ok(None), "the first was not asked to show itself");
        // started with a link: the first is given it
        second(tmp.path(), "link");
        assert_eq!(told.try_recv(), Ok(Some("commonty://guest#abc".to_string())));
        second(tmp.path(), "quiet");
        assert!(told.try_recv().is_err(), "a start at login brought the window up");

        // callers that say nothing, or too much, keep nobody else out
        let silent: Vec<TcpStream> = (0..4).map(|_| call(tmp.path())).collect();
        let mut long = call(tmp.path());
        long.write_all(&[b'x'; LINE]).unwrap();
        // closed on as soon as LINE bytes are in, well before ANSWER
        long.set_read_timeout(Some(ANSWER / 2)).unwrap();
        assert!(!matches!(long.read(&mut [0; 1]), Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)), "read past LINE");
        second(tmp.path(), "second");
        assert!(told.try_recv().is_ok());
        drop(silent);
        release();
    }

    fn hung(dir: &Path) -> Child {
        let mut child = start(dir, "hung").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.as_mut().unwrap());
        assert!(out.lines().any(|l| l.unwrap().ends_with("holding")), "it never held the folder");
        child
    }

    #[test]
    fn a_first_that_does_not_answer_can_be_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let mut child = hung(tmp.path());
        let Start::Silent(Some(running)) = first(tmp.path(), false, None, |_| true) else { panic!("not told apart as silent and ours") };
        assert!(running.end());
        assert!(!child.wait().unwrap().success());
        assert!(hold(tmp.path()).is_ok(), "the folder is still held");
    }

    // the note names a process that is not this program: no offer to end it
    #[cfg(unix)]
    #[test]
    fn another_programs_process_is_never_offered() {
        let mut other = Command::new("sleep").arg("60").spawn().unwrap();
        assert!(Running::ours(other.id()).is_none());
        assert!(Running::ours(std::process::id()).is_none(), "itself");
        assert!(Running::ours(0).is_none() && Running::ours(u32::MAX).is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }
}
