//! ffmpeg run on an untrusted file, contained (media decoders are a classic
//! way in): on Linux inside bubblewrap when the computer has it (the system
//! read-only, the person's home, /tmp and run directories hidden, its own
//! process, IPC and host-name namespaces, killed with its parent), and
//! everywhere with limits on memory, open files and core dumps, at a lower
//! priority. Its network is kept because it reads the session on
//! 127.0.0.1; it is held to http and tcp by its arguments (plan.rs) and the
//! session answers only its own sockets (serve.rs). On a box the converter
//! runs as its own system user under systemd's sandboxing instead
//! (movies.md, Playing).
use std::process::Command;

/// Memory ffmpeg may map, at most.
pub const MEMORY: u64 = 4 << 30;
pub const FILES: u64 = 256;

fn bwrap() -> Option<&'static str> {
    ["/usr/bin/bwrap", "/run/current-system/sw/bin/bwrap", "/bin/bwrap"].into_iter().find(|p| std::path::Path::new(p).exists())
}

/// The command that runs `ffmpeg` with `args`, contained.
pub fn command(ffmpeg: &str, args: &[String]) -> Command {
    let mut c = match bwrap().filter(|_| cfg!(target_os = "linux")) {
        Some(b) => {
            let mut c = Command::new(b);
            c.args(["--die-with-parent", "--new-session", "--unshare-user-try", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--unshare-cgroup-try",
                "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]);
            for hidden in ["/home", "/root", "/tmp", "/var/tmp", "/run/user", "/media", "/mnt"] {
                if std::path::Path::new(hidden).is_dir() { c.args(["--tmpfs", hidden]); }
            }
            c.arg("--").arg(ffmpeg).args(args);
            c
        }
        None => {
            let mut c = Command::new(ffmpeg);
            c.args(args);
            c
        }
    };
    limit(&mut c);
    c
}

/// The same with the limits alone, for a box's converter service, which
/// systemd already contains (os/services/movies).
pub fn limited(ffmpeg: &str, args: &[String]) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(args);
    limit(&mut c);
    c
}

/// The same as a user id and group of its own, for one conversion on a
/// box: no other conversion's process, memory or files are its own, its
/// groups are dropped, it gains no privilege again, and its files are its
/// alone. The converter service may change user ids (CAP_SETUID and
/// CAP_SETGID, os/services/movies); the child keeps no capability.
#[cfg(target_os = "linux")]
pub fn as_user(ffmpeg: &str, args: &[String], uid: u32, gid: u32) -> Command {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(ffmpeg);
    c.args(args).current_dir("/");
    limit(&mut c);
    // SAFETY: between fork and exec, only async-signal-safe calls on
    // values copied in
    unsafe {
        c.pre_exec(move || {
            let ok = |r: libc::c_int| if r == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
            ok(libc::setgroups(0, std::ptr::null()))?;
            ok(libc::setgid(gid))?;
            ok(libc::setuid(uid))?;
            // every capability goes: the service's ambient ones (CAP_SETUID,
            // CAP_SETGID, CAP_KILL) outlive a change between two ids that are
            // not root, and would let it become root again
            let z: libc::c_ulong = 0;
            ok(libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL as libc::c_ulong, z, z, z))?;
            let head = CapHeader { version: 0x2008_0522, pid: 0 };
            let none = [CapData::default(); 2];
            if libc::syscall(libc::SYS_capset, &head as *const CapHeader, none.as_ptr()) != 0 { return Err(std::io::Error::last_os_error()); }
            // no way back: setuid succeeded only if it cannot be undone
            if libc::setuid(0) == 0 { return Err(std::io::Error::other("still privileged")); }
            // prctl is variadic: its arguments are full words, or the
            // kernel reads stray high bits and refuses (EINVAL)
            let z: libc::c_ulong = 0;
            ok(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, z, z, z))?;
            ok(libc::prctl(libc::PR_SET_DUMPABLE, z, z, z, z))?;
            libc::umask(0o077);
            Ok(())
        });
    }
    c
}

// capset(2)'s header and data, version 3 (two words of each set)
#[cfg(target_os = "linux")]
#[repr(C)]
struct CapHeader {
    version: u32,
    pid: i32,
}
#[cfg(target_os = "linux")]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

/// Elsewhere a conversion is never given a user id of its own: a box is
/// Linux. The command refuses to start rather than run without it.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn as_user(ffmpeg: &str, args: &[String], _uid: u32, _gid: u32) -> Command {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(ffmpeg);
    c.args(args);
    // SAFETY: no call at all between fork and exec but returning an error
    unsafe { c.pre_exec(|| Err(std::io::Error::other("a conversion has a user id of its own only on Linux"))); }
    c
}

/// User ids a box's conversions run as, one each at a time.
pub struct Uids {
    first: u32,
    count: u32,
    used: std::sync::Mutex<std::collections::BTreeSet<u32>>,
}

impl Uids {
    pub fn new(first: u32, count: u32) -> Uids { Uids { first, count, used: Default::default() } }
    /// "61500-61563"
    pub fn parse(range: &str) -> Option<Uids> {
        let (a, b) = range.split_once('-')?;
        let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        (a >= 1000 && b >= a && b - a < 65536).then(|| Uids::new(a, b - a + 1))
    }
    /// One no running conversion has, held until the guard goes.
    pub fn take(self: &std::sync::Arc<Self>) -> Option<UidGuard> {
        let mut u = self.used.lock().unwrap_or_else(|e| e.into_inner());
        let id = (self.first..self.first + self.count).find(|i| !u.contains(i))?;
        u.insert(id);
        Some(UidGuard { pool: self.clone(), id })
    }
}

pub struct UidGuard {
    pool: std::sync::Arc<Uids>,
    pub id: u32,
}

impl Drop for UidGuard {
    fn drop(&mut self) {
        self.pool.used.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
    }
}

#[cfg(unix)]
fn limit(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: between fork and exec, only async-signal-safe calls
    // (setrlimit, nice) on values copied in
    unsafe {
        c.pre_exec(|| {
            let set = |what, n: u64| {
                let l = libc::rlimit { rlim_cur: n as libc::rlim_t, rlim_max: n as libc::rlim_t };
                if libc::setrlimit(what, &l) != 0 { return Err(std::io::Error::last_os_error()); }
                Ok(())
            };
            set(libc::RLIMIT_AS, MEMORY)?;
            set(libc::RLIMIT_NOFILE, FILES)?;
            set(libc::RLIMIT_CORE, 0)?;
            libc::nice(10);
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn limit(_c: &mut Command) {}
