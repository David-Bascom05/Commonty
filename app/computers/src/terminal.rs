//! A computer's terminal inside the app (docs/design/terminal.md): the same
//! `commonty computer ssh <name>` the person's own terminal runs, in a
//! pseudo-terminal of the app's. So its way there, what it asks in the
//! window and its key are Connect's, and the box sees nothing new.
//!
//! What it prints is held here at most `MOST_HELD` at a time: past it the
//! program waits until the page has taken some, as at any terminal. The open
//! ones are the device's memory of the sitting: a lock drops them, which ends
//! every program and lets go of what it printed.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub const MOST_OPEN: usize = 8;
pub const MOST_HELD: usize = 256 * 1024;
/// one piece typed or pasted, and how many may wait for a program that does
/// not read them
pub const MOST_TYPED: usize = 1024 * 1024;
const TYPED_WAITING: usize = 64;

/// What a page takes: what was printed since, and how the program ended,
/// once everything it printed was taken
#[derive(Debug, PartialEq)]
pub struct Taken {
    pub data: Vec<u8>,
    pub ended: Option<i32>,
    /// the last words of one that does not print them itself
    pub why: Option<String>,
}

#[derive(Default)]
struct Out {
    data: Vec<u8>,
    ended: Option<i32>,
    why: Option<String>,
    closed: bool,
}

/// A program at a terminal of its own
pub struct One {
    master: std::fs::File,
    child: Mutex<Child>,
    out: Mutex<Out>,
    taken: Condvar,
    typed: SyncSender<Vec<u8>>,
}

/// What is typed on its way to the program: `run` on a thread, as a program
/// that does not read holds it up
pub struct Typing(std::fs::File, Receiver<Vec<u8>>);

impl Typing {
    /// Until the terminal is let go of
    pub fn run(mut self) {
        while let Ok(t) = self.1.recv() {
            if self.0.write_all(&t).is_err() {
                return;
            }
        }
    }
}

/// The open ones, by the numbers the page knows them by; dropped, all end
#[derive(Default)]
pub struct Terminals {
    open: BTreeMap<u64, Arc<One>>,
}

impl commonty_app_device::sitting::OfSitting for Terminals {
    const APP: &'static str = "computers";
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.open.values().for_each(|one| one.end(libc::SIGKILL));
    }
}

impl Terminals {
    pub fn add(&mut self, one: &Arc<One>) -> Result<u64, String> {
        if self.open.len() >= MOST_OPEN {
            return Err(format!("{MOST_OPEN} terminals are open; close one first"));
        }
        let mut n = [0u8; 4];
        getrandom::getrandom(&mut n).map_err(|e| e.to_string())?;
        // a number a page of an earlier sitting cannot have
        let n = u64::from(u32::from_le_bytes(n));
        self.open.insert(n, one.clone());
        Ok(n)
    }

    pub fn of(&self, n: u64) -> Result<Arc<One>, String> {
        self.open.get(&n).cloned().ok_or_else(|| "that terminal is closed".into())
    }

    /// Closed by the person, as a terminal's window is
    pub fn close(&mut self, n: u64) {
        if let Some(one) = self.open.remove(&n) {
            one.end(libc::SIGHUP);
        }
    }
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn sized(of: &impl AsRawFd, cols: u16, rows: u16) -> std::io::Result<()> {
    let size = libc::winsize { ws_row: rows.max(1), ws_col: cols.max(2), ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: an open terminal, and a size that outlives the call
    if unsafe { libc::ioctl(of.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Both ends of a new terminal, neither passed on to other programs
fn pair() -> std::io::Result<(std::fs::File, std::fs::File)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: two places for the ends; no name, modes or size asked for
    if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: just opened, and owned by nothing else
    let ends = unsafe { (std::fs::File::from_raw_fd(master), std::fs::File::from_raw_fd(slave)) };
    for end in [master, slave] {
        // SAFETY: open above, held by `ends`
        if unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(ends)
}

impl One {
    /// Ends the program and all it started, which are one group. The child
    /// is asked first, held: its number is no other program's until then
    pub fn end(&self, signal: i32) {
        {
            let mut out = held(&self.out);
            out.closed = true;
            out.data = Vec::new();
        }
        self.taken.notify_all();
        let mut child = held(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            // SAFETY: a signal to the group the child leads
            unsafe { libc::kill(-(child.id() as i32), signal) };
        }
    }

    /// Reads what it prints until it ends, on a thread: `tell` is called when
    /// there is something to take where there was nothing
    pub fn read(&self, tell: impl Fn()) {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match (&self.master).read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // the last program at the other end is gone
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut out = held(&self.out);
            while out.data.len() >= MOST_HELD && !out.closed {
                out = self.taken.wait(out).unwrap_or_else(|e| e.into_inner());
            }
            if out.closed {
                break;
            }
            let first = out.data.is_empty();
            out.data.extend_from_slice(&buf[..n]);
            drop(out);
            if first {
                tell();
            }
        }
        let code = loop {
            match held(&self.child).try_wait() {
                Ok(Some(s)) => break s.code().unwrap_or(-1),
                Err(_) => break -1,
                Ok(None) => {}
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // at a terminal it said them there
        let why = {
            let mut child = held(&self.child);
            child.stderr.is_some().then(|| crate::keys::words(crate::keys::why(&mut child)))
        };
        let mut out = held(&self.out);
        out.why = why;
        out.ended = Some(code);
        let closed = out.closed;
        drop(out);
        if !closed {
            tell();
        }
    }
    /// What it printed since the last take; the program goes on
    pub fn take(&self) -> Taken {
        let mut out = held(&self.out);
        let data = std::mem::take(&mut out.data);
        let ended = if data.is_empty() { out.ended } else { None };
        let why = ended.and_then(|_| out.why.clone());
        drop(out);
        self.taken.notify_all();
        Taken { data, ended, why }
    }

    /// What the person typed or pasted
    pub fn typed(&self, data: Vec<u8>) -> Result<(), String> {
        if data.len() > MOST_TYPED {
            return Err("that is too much to paste at once".into());
        }
        match self.typed.try_send(data) {
            Err(TrySendError::Full(_)) => Err("the program there is not reading what is typed".into()),
            // ended: the page hears of it from `take`
            Ok(()) | Err(TrySendError::Disconnected(_)) => Ok(()),
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        sized(&self.master, cols, rows).map_err(|e| e.to_string())
    }
}

/// Runs `command` in a terminal of its own
pub fn run(mut command: Command, cols: u16, rows: u16) -> Result<(Arc<One>, Typing), String> {
    let why = |e: std::io::Error| format!("no terminal: {e}");
    let (master, slave) = pair().map_err(why)?;
    sized(&master, cols, rows).map_err(why)?;
    let end = || slave.try_clone().map(Stdio::from).map_err(why);
    command.stdin(end()?).stdout(end()?).stderr(end()?);
    // SAFETY: between fork and exec, only calls safe there: a session of its
    // own, with the terminal as the one it is at
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn().map_err(why)?;
    // `command` and `slave`, the program's end, are let go of here: with one
    // of them open, no end would ever be read
    held_by(master, child).map_err(why)
}

/// A program started already, which leads its own group: `ours` is the other
/// end of what it reads and prints
pub fn held_by(ours: std::fs::File, child: Child) -> std::io::Result<(Arc<One>, Typing)> {
    let (typed, waiting) = sync_channel(TYPED_WAITING);
    let to = ours.try_clone()?;
    Ok((Arc::new(One { master: ours, child: Mutex::new(child), out: Mutex::default(), taken: Condvar::new(), typed }), Typing(to, waiting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn sh(script: &str) -> Arc<One> {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        let (one, typing) = run(c, 90, 30).unwrap();
        std::thread::spawn(move || typing.run());
        let o = one.clone();
        std::thread::spawn(move || o.read(|| {}));
        one
    }

    fn soon(what: &str, mut done: impl FnMut() -> bool) {
        let from = Instant::now();
        while !done() {
            assert!(from.elapsed() < Duration::from_secs(20), "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn until(one: &One, what: &str) -> String {
        let mut all = String::new();
        soon(what, || {
            all.push_str(&String::from_utf8_lossy(&one.take().data));
            all.contains(what)
        });
        all
    }

    fn there(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether it is there
        let there = unsafe { libc::kill(pid, 0) } == 0;
        // ended, and nobody has asked how yet
        there && !std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
    }

    #[test]
    fn a_program_is_at_a_terminal_of_the_size_said() {
        let one = sh("test -t 0 && stty size; read a; stty size; echo \"got $a\"; exit 3");
        until(&one, "30 90");
        one.resize(70, 20).unwrap();
        one.typed(b"hello\n".to_vec()).unwrap();
        assert!(until(&one, "got hello").contains("20 70"));
        let mut code = None;
        soon("its end", || {
            code = one.take().ended;
            code.is_some()
        });
        assert_eq!(code, Some(3));
        one.typed(b"to nobody\n".to_vec()).unwrap();
    }

    #[test]
    fn a_flood_waits_for_the_page() {
        let one = sh("yes");
        soon("a full hold", || held(&one.out).data.len() >= MOST_HELD);
        std::thread::sleep(Duration::from_millis(100));
        assert!(held(&one.out).data.len() <= MOST_HELD + 64 * 1024);
        // some taken, it goes on; ^C ends it, however much it prints
        assert!(!one.take().data.is_empty());
        one.typed(vec![3]).unwrap();
        soon("its end", || one.take().ended.is_some());
    }

    #[test]
    fn a_lock_ends_every_program_and_what_it_started() {
        let one = sh("sleep 1000 & echo \"it is $!.\"; echo secret; wait");
        let started: i32 = until(&one, "secret").split("it is ").nth(1).unwrap().split('.').next().unwrap().parse().unwrap();
        one.typed(b"more\n".to_vec()).unwrap();
        let mut all = Terminals::default();
        let n = all.add(&one).unwrap();
        assert!(there(started) && all.of(n).is_ok());
        // what the device does with its memory at a lock
        drop(all);
        assert!(held(&one.out).data.is_empty());
        soon("the end of what it started", || !there(started));
    }

    #[test]
    fn only_so_many_and_only_so_much_typed() {
        let mut all = Terminals::default();
        for _ in 0..MOST_OPEN {
            all.add(&sh("cat")).unwrap();
        }
        // raw, or the system itself drops what is past a line's most
        let one = sh("stty raw; echo ready; sleep 1000");
        until(&one, "ready");
        assert!(all.add(&one).is_err());
        assert!(one.typed(vec![b'a'; MOST_TYPED + 1]).is_err());
        // a program that reads nothing: said, never waited for
        soon("a refusal", || one.typed(vec![b'a'; 64 * 1024]).is_err());
        one.end(libc::SIGKILL);
        let n = *all.open.keys().next().unwrap();
        all.close(n);
        assert!(all.of(n).is_err());
    }
}
