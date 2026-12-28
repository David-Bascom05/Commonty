//! Filesystems of a running Linux stopped for a moment, and never for longer:
//! a frozen filesystem lets nobody write until it is thawed, and the kernel
//! does not do that by itself, not even when the program that froze it is gone.
//!
//! So a second process stands beside this one before the first is frozen, and
//! does nothing but wait. It thaws everything when this program ends, however
//! it ends, when it hangs, and in any case when the time is up. Then the freeze
//! does not count (`thaw` says so), as somebody may have written meanwhile.
//! And if that process is gone, nothing is frozen, or it is thawed at once.
//!
//! Left over: both killed at the same moment. So the second one leaves the
//! session and the control group of the first, takes no request to end, and is
//! the last that is killed when memory runs out.
use crate::{Error, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// The longest a freeze lasts
pub const LIMIT: Duration = Duration::from_secs(10);
/// The most filesystems at once
const MOST: usize = 128;

const FIFREEZE: libc::c_ulong = 0xc004_5877;
const FITHAW: libc::c_ulong = 0xc004_5878;

// what each filesystem is, as both processes see it
const FREE: u32 = 0;
// asked, and not known yet whether it is
const ASKED: u32 = 1;
const FROZEN: u32 = 2;
// thawed by the second process
const ENDED: u32 = 3;

type States = [AtomicU32; MOST];

/// Freezes the same filesystems as often as asked
pub struct Freezer {
    fs: Vec<File>,
    states: *mut States,
    guard: UnixStream,
    pid: libc::pid_t,
    // called at each step, for tests that end this program there
    step: Box<dyn Fn()>,
}

fn ask(fd: RawFd, what: libc::c_ulong) -> std::io::Result<()> {
    // SAFETY: an open descriptor, and a request that takes no argument
    if unsafe { libc::ioctl(fd, what as _, 0) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

impl Freezer {
    /// `mounts`: where each filesystem is mounted, one place of each
    pub fn new(mounts: &[&Path]) -> Result<Self> {
        Self::with(mounts, LIMIT, Box::new(|| {}))
    }

    /// With another limit, and something done at every step: tests only
    pub fn with(mounts: &[&Path], limit: Duration, step: Box<dyn Fn()>) -> Result<Self> {
        if mounts.len() > MOST {
            return Err(Error::Refused(format!("more than {MOST} filesystems are mounted from these disks")));
        }
        let fs = mounts.iter().map(File::open).collect::<std::io::Result<Vec<_>>>()?;
        let (guard, its) = UnixStream::pair()?;
        // longer than it ever takes to answer
        guard.set_read_timeout(Some(Duration::from_secs(5)))?;
        // SAFETY: new memory, zeroed, of the size of what it is used as, whose
        // every value is valid; unmapped when this is dropped
        let states = unsafe { libc::mmap(std::ptr::null_mut(), size_of::<States>(), libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0) };
        if states == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        let states = states.cast::<States>();
        let mut fds = [-1; MOST];
        for (to, f) in fds.iter_mut().zip(&fs) {
            *to = f.as_raw_fd();
        }
        // SAFETY: the child calls only what may be called after a fork of a
        // program with threads: no memory is taken, and it never returns
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            // SAFETY: as above; the memory stays mapped in the child
            unsafe { guard::stand(its.as_raw_fd(), &fds[..mounts.len()], &*states, limit) }
        }
        let failed = (pid < 0).then(std::io::Error::last_os_error);
        drop(its);
        let mut f = Freezer { fs, states, guard, pid, step };
        if let Some(e) = failed {
            return Err(e.into());
        }
        f.told(b'?')?;
        (f.step)();
        Ok(f)
    }

    /// The process that stands beside this one
    pub fn guard(&self) -> u32 {
        self.pid as u32
    }

    fn states(&self) -> &States {
        // SAFETY: mapped until this is dropped
        unsafe { &*self.states }
    }

    // tells the second process, and waits until it has heard
    fn told(&mut self, what: u8) -> Result<()> {
        let mut back = [0];
        self.guard.write_all(&[what]).and_then(|()| self.guard.read_exact(&mut back)).map_err(|_| Error::Refused("the process that ends the freeze is gone".into()))
    }

    /// All of them written out and stopped, or none. Counted from now, they go on
    /// by themselves when the time is up. Which of them go on all the while, as
    /// Linux cannot stop them (FAT, so most computers' boot partition): of those
    /// the caller has to know that nothing was written before the thaw
    pub fn freeze(&mut self) -> Result<Vec<usize>> {
        let mut going_on = Vec::new();
        // written out before, as it takes the longest and stops nobody
        for f in &self.fs {
            // SAFETY: an open descriptor
            if unsafe { libc::syncfs(f.as_raw_fd()) } != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        self.told(b'F')?;
        (self.step)();
        for i in 0..self.fs.len() {
            self.states()[i].store(ASKED, SeqCst);
            (self.step)();
            let got = ask(self.fs[i].as_raw_fd(), FIFREEZE);
            (self.step)();
            if let Err(e) = got {
                self.states()[i].store(FREE, SeqCst);
                if e.raw_os_error() == Some(libc::EOPNOTSUPP) {
                    going_on.push(i);
                    (self.step)();
                    continue;
                }
                let _ = self.thaw();
                return Err(Error::Refused(match e.raw_os_error() {
                    Some(libc::EBUSY) => "another program has a filesystem frozen now".into(),
                    _ => format!("a filesystem was not frozen: {e}"),
                }));
            }
            // thawed again already, if the time was up before it was frozen
            let _ = self.states()[i].compare_exchange(ASKED, FROZEN, SeqCst, SeqCst);
            (self.step)();
        }
        // it still stands there
        if let Err(e) = self.told(b'?') {
            let _ = self.thaw();
            return Err(e);
        }
        Ok(going_on)
    }

    /// They go on. Whether all were frozen until now: if not, this freeze does
    /// not count
    pub fn thaw(&mut self) -> Result<bool> {
        let mut early = false;
        let mut failed = None;
        for i in (0..self.fs.len()).rev() {
            (self.step)();
            if self.states()[i].load(SeqCst) == FREE {
                continue;
            }
            match ask(self.fs[i].as_raw_fd(), FITHAW) {
                Ok(()) => {}
                // not frozen
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => early = true,
                // still frozen, for all that is known: the second process and the
                // end of this go on trying
                Err(e) => {
                    failed = Some(e);
                    continue;
                }
            }
            (self.step)();
            early |= self.states()[i].swap(FREE, SeqCst) == ENDED;
        }
        if let Some(e) = failed {
            // and the time runs on
            return Err(Error::Refused(format!("a filesystem was not thawed: {e}")));
        }
        let heard = self.told(b'T');
        (self.step)();
        heard.map(|()| !early)
    }
}

impl Drop for Freezer {
    fn drop(&mut self) {
        for (f, s) in self.fs.iter().zip(self.states()) {
            if s.load(SeqCst) != FREE {
                let _ = ask(f.as_raw_fd(), FITHAW);
                s.store(FREE, SeqCst);
            }
        }
        // it hears that this end is closed, and ends
        let _ = self.guard.shutdown(std::net::Shutdown::Both);
        // SAFETY: a child of this process that nobody else waits for, and memory
        // mapped by `with`, not used after this
        unsafe {
            if self.pid > 0 {
                while libc::waitpid(self.pid, std::ptr::null_mut(), 0) < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {}
            }
            libc::munmap(self.states.cast(), size_of::<States>());
        }
    }
}

// The second process. After a fork, with other threads gone in the middle of
// anything: only system calls here, nothing that takes memory or a lock
mod guard {
    use super::*;

    /// # Safety
    /// Only in a child just forked, with `sock` and `fs` open
    pub(super) unsafe fn stand(sock: RawFd, fs: &[RawFd], states: &States, limit: Duration) -> ! {
        unsafe {
            // apart from the first: not ended with it
            libc::setsid();
            for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGPIPE, libc::SIGQUIT, libc::SIGUSR1, libc::SIGUSR2] {
                libc::signal(s, libc::SIG_IGN);
            }
            put(c"/sys/fs/cgroup/cgroup.procs", b"0");
            put(c"/proc/self/oom_score_adj", b"-1000");
            libc::prctl(libc::PR_SET_NAME, c"commonty-thaw".as_ptr());
            // the first one's files are not this one's to keep open, its end of
            // the socket least of all
            let mut from = 0;
            loop {
                let next = fs.iter().copied().chain([sock]).filter(|f| *f >= from).min();
                let to = next.map_or(libc::c_uint::MAX, |n| n as libc::c_uint);
                if to > from as libc::c_uint {
                    libc::syscall(libc::SYS_close_range, from as libc::c_uint, if next.is_some() { to - 1 } else { to }, 0);
                }
                match next {
                    Some(n) => from = n + 1,
                    None => break,
                }
            }
            let mut until: Option<Instant> = None;
            loop {
                let wait = match until {
                    None => -1,
                    // up: again and again, as one may be frozen only now
                    Some(u) => match u.saturating_duration_since(Instant::now()) {
                        Duration::ZERO => {
                            end(fs, states);
                            20
                        }
                        left => left.as_millis() as libc::c_int + 1,
                    },
                };
                let mut p = libc::pollfd { fd: sock, events: libc::POLLIN, revents: 0 };
                if libc::poll(&mut p, 1, wait) <= 0 {
                    continue;
                }
                let mut what = 0u8;
                match libc::read(sock, (&raw mut what).cast(), 1) {
                    1 => {}
                    n if n < 0 && *libc::__errno_location() == libc::EINTR => continue,
                    // the first one is gone
                    _ => {
                        end(fs, states);
                        libc::_exit(0)
                    }
                }
                match what {
                    b'F' => until = Some(Instant::now() + limit),
                    b'T' => until = None,
                    _ => {}
                }
                libc::write(sock, (&raw const what).cast(), 1);
            }
        }
    }

    // all that is frozen, or may be, goes on
    fn end(fs: &[RawFd], states: &States) {
        for (fd, s) in fs.iter().zip(states) {
            let was = s.load(SeqCst);
            if (was == ASKED || was == FROZEN) && ask(*fd, FITHAW).is_ok() {
                s.store(ENDED, SeqCst);
            }
        }
    }

    unsafe fn put(path: &std::ffi::CStr, what: &[u8]) {
        unsafe {
            let f = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if f >= 0 {
                libc::write(f, what.as_ptr().cast(), what.len());
                libc::close(f);
            }
        }
    }
}
