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

/// What contains ffmpeg on this computer, never nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Containment {
    /// bubblewrap: the system read-only, the home and run folders hidden,
    /// its own process, IPC and host-name namespaces
    Bubblewrap,
    /// no user namespaces to be had (Ubuntu 24.04 keeps them from bwrap
    /// unless an AppArmor profile allows it): Landlock (read only the
    /// system's folders, write nothing, execute only ffmpeg, connect only to
    /// its session's port) and a seccomp filter (no sockets but TCP, none of
    /// the calls that reach other processes or the kernel's insides)
    Landlock,
}

/// What `command` refuses with when nothing can contain ffmpeg here.
pub const UNSAFE: &str = "Can't convert safely on this device";

const BWRAP_ARGS: [&str; 14] = ["--die-with-parent", "--new-session", "--unshare-user-try", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--unshare-cgroup-try",
    "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"];

// bubblewrap where it is there and can make its namespaces, tried with the
// namespaces a conversion asks for. A bwrap that works is remembered; one
// that does not is tried again next time (a profile may be added meanwhile)
fn bwrap(again: bool) -> Option<&'static str> {
    static WORKS: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    // a failure is tried again at the next conversion (`again`), and when only
    // asked whether one could run, after a minute, not on every library opened
    static FAILED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if let Some(b) = WORKS.get() { return Some(b); }
    if !cfg!(target_os = "linux") { return None; }
    if !again && FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60)) { return None; }
    let b = ["/usr/bin/bwrap", "/run/current-system/sw/bin/bwrap", "/bin/bwrap"].into_iter().find(|p| std::path::Path::new(p).exists())?;
    let works = Command::new(b).args(BWRAP_ARGS).args(["--", "/bin/sh", "-c", ":"])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().is_ok_and(|s| s.success());
    if !works { *FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now()); }
    works.then(|| *WORKS.get_or_init(|| b))
}

/// How ffmpeg would be contained here now, if at all.
pub fn containment() -> Option<Containment> { contained(false) }

fn contained(again: bool) -> Option<Containment> {
    if bwrap(again).is_some() { return Some(Containment::Bubblewrap); }
    landlock::usable().then_some(Containment::Landlock)
}

/// The command that runs `ffmpeg` with `args`, contained, or `UNSAFE` when
/// nothing here can contain it: ffmpeg never reads a film bare.
pub fn command(ffmpeg: &str, args: &[String]) -> Result<Command, String> {
    command_with(ffmpeg, args, contained(true))
}

/// The same with the containment given (tests: as where bwrap cannot run).
pub fn command_with(ffmpeg: &str, args: &[String], how: Option<Containment>) -> Result<Command, String> {
    let mut c = match how {
        Some(Containment::Bubblewrap) => {
            let b = bwrap(false).ok_or(UNSAFE)?;
            let mut c = Command::new(b);
            c.args(BWRAP_ARGS);
            for hidden in ["/home", "/root", "/tmp", "/var/tmp", "/run/user", "/media", "/mnt"] {
                if std::path::Path::new(hidden).is_dir() { c.args(["--tmpfs", hidden]); }
            }
            c.arg("--").arg(ffmpeg).args(args);
            c
        }
        Some(Containment::Landlock) => landlock::command(ffmpeg, args)?,
        None => return Err(UNSAFE.into()),
    };
    limit(&mut c);
    Ok(c)
}

#[cfg(target_os = "linux")]
mod landlock {
    //! Landlock and seccomp by their system calls (linux/landlock.h,
    //! linux/seccomp.h): the ruleset and the filter are made here, before
    //! the fork; the child only takes them on, then execs ffmpeg.
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    const CREATE_RULESET: libc::c_long = 444;
    const ADD_RULE: libc::c_long = 445;
    const RESTRICT_SELF: libc::c_long = 446;
    const RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: libc::c_int = 1;
    const RULE_NET_PORT: libc::c_int = 2;

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const CONNECT_TCP: u64 = 1 << 1;
    const BIND_TCP: u64 = 1 << 0;

    #[repr(C)]
    struct RulesetAttr { fs: u64, net: u64 }
    #[repr(C, packed)]
    struct PathBeneath { allowed: u64, parent_fd: i32 }
    #[repr(C)]
    struct NetPort { allowed: u64, port: u64 }

    fn abi() -> i64 {
        // SAFETY: the version query reads and writes nothing
        unsafe { libc::syscall(CREATE_RULESET, std::ptr::null::<RulesetAttr>(), 0usize, RULESET_VERSION) }
    }

    /// Landlock that can hold the network to one port (ABI 4, Linux 6.7).
    pub fn usable() -> bool { abi() >= 4 }

    // every filesystem right this ABI knows: all of them are refused but
    // what the rules allow
    fn handled_fs(abi: i64) -> u64 {
        let mut all = (1u64 << 13) - 1;
        if abi >= 2 { all |= 1 << 13; }
        if abi >= 3 { all |= 1 << 14; }
        if abi >= 5 { all |= 1 << 15; }
        all
    }

    fn path_fd(p: &std::path::Path) -> Option<OwnedFd> {
        let c = CString::new(p.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: a C string that lives across the call
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        // SAFETY: a fresh descriptor of our own
        (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn add_path(ruleset: &OwnedFd, p: &std::path::Path, allowed: u64) -> Result<(), String> {
        let Some(fd) = path_fd(p) else { return Ok(()) };
        let rule = PathBeneath { allowed, parent_fd: fd.as_raw_fd() };
        // SAFETY: a rule of the declared type, alive across the call
        let r = unsafe { libc::syscall(ADD_RULE, ruleset.as_raw_fd(), RULE_PATH_BENEATH, &rule as *const PathBeneath, 0u32) };
        if r != 0 { return Err(format!("landlock rule for {}: {}", p.display(), std::io::Error::last_os_error())); }
        Ok(())
    }

    // a program by name on PATH, as exec would find it, and the file it is
    fn resolve(program: &str) -> Option<std::path::PathBuf> {
        let p = std::path::Path::new(program);
        let found = if p.components().count() > 1 { p.to_path_buf() } else {
            std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program)).find(|c| c.is_file())?
        };
        std::fs::canonicalize(found).ok()
    }

    // a dynamic program's loader (its ELF PT_INTERP), which the kernel
    // executes with it
    fn interpreter(program: &std::path::Path) -> Option<std::path::PathBuf> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(program).ok()?;
        let mut h = [0u8; 64];
        f.read_exact(&mut h).ok()?;
        if &h[..4] != b"\x7fELF" || h[4] != 2 || h[5] != 1 { return None; }
        let u16_at = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let u64_at = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or_default());
        let (phoff, phentsize, phnum) = (u64_at(&h, 32), u16_at(&h, 54), u16_at(&h, 56));
        for i in 0..u64::from(phnum.min(64)) {
            let mut ph = [0u8; 56];
            f.seek(SeekFrom::Start(phoff + i * u64::from(phentsize))).ok()?;
            f.read_exact(&mut ph).ok()?;
            if u32::from_le_bytes([ph[0], ph[1], ph[2], ph[3]]) == 3 {
                let (off, size) = (u64_at(&ph, 8), u64_at(&ph, 32).min(4096));
                let mut name = vec![0u8; size as usize];
                f.seek(SeekFrom::Start(off)).ok()?;
                f.read_exact(&mut name).ok()?;
                let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
                return std::fs::canonicalize(String::from_utf8_lossy(&name[..end]).as_ref()).ok();
            }
        }
        None
    }

    // the port of the session ffmpeg reads ("http://127.0.0.1:<port>/...")
    fn session_port(args: &[String]) -> Option<u16> {
        args.iter().find_map(|a| a.strip_prefix("http://127.0.0.1:")?.split('/').next()?.parse().ok())
    }

    pub fn command(ffmpeg: &str, args: &[String]) -> Result<Command, String> {
        let abi = abi();
        if abi < 4 { return Err(super::UNSAFE.into()); }
        let program = resolve(ffmpeg).ok_or_else(|| format!("no {ffmpeg} here"))?;
        let attr = RulesetAttr { fs: handled_fs(abi), net: CONNECT_TCP | BIND_TCP };
        // SAFETY: an attribute of the declared size, alive across the call
        let fd = unsafe { libc::syscall(CREATE_RULESET, &attr as *const RulesetAttr, std::mem::size_of::<RulesetAttr>(), 0u32) };
        if fd < 0 { return Err(format!("landlock: {}", std::io::Error::last_os_error())); }
        // SAFETY: a fresh descriptor of our own
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        // SAFETY: the descriptor is ours; it must not reach ffmpeg itself
        if unsafe { libc::fcntl(ruleset.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 { return Err("landlock: cloexec".into()); }
        // the system's programs' libraries and data, read only
        for dir in ["/usr", "/lib", "/lib64", "/lib32", "/bin", "/sbin", "/etc", "/nix/store", "/run/current-system"] {
            add_path(&ruleset, std::path::Path::new(dir), READ_FILE | READ_DIR)?;
        }
        add_path(&ruleset, std::path::Path::new("/proc/cpuinfo"), READ_FILE)?;
        add_path(&ruleset, std::path::Path::new("/sys/devices/system/cpu"), READ_FILE | READ_DIR)?;
        add_path(&ruleset, std::path::Path::new("/dev/urandom"), READ_FILE)?;
        add_path(&ruleset, std::path::Path::new("/dev/null"), READ_FILE | WRITE_FILE)?;
        // executed: ffmpeg and its loader, nothing else
        add_path(&ruleset, &program, EXECUTE | READ_FILE)?;
        if let Some(ld) = interpreter(&program) { add_path(&ruleset, &ld, EXECUTE | READ_FILE)?; }
        // the network: its session's port on this computer, nothing else
        if let Some(port) = session_port(args) {
            let rule = NetPort { allowed: CONNECT_TCP, port: u64::from(port) };
            // SAFETY: a rule of the declared type, alive across the call
            if unsafe { libc::syscall(ADD_RULE, ruleset.as_raw_fd(), RULE_NET_PORT, &rule as *const NetPort, 0u32) } != 0 {
                return Err(format!("landlock port rule: {}", std::io::Error::last_os_error()));
            }
        }
        let filter = seccomp_filter();
        let mut c = Command::new(&program);
        c.args(args).current_dir("/");
        // SAFETY: between fork and exec, only system calls on values made
        // before the fork (the ruleset descriptor, the filter's words)
        unsafe {
            c.pre_exec(move || {
                let z: libc::c_ulong = 0;
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, z, z, z) != 0 { return Err(std::io::Error::last_os_error()); }
                if libc::syscall(RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) != 0 { return Err(std::io::Error::last_os_error()); }
                let prog = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_ptr() as *mut libc::sock_filter };
                if libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER as libc::c_ulong, &prog as *const libc::sock_fprog as libc::c_ulong, z, z) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(c)
    }

    // seccomp: sockets of TCP/IP's families only, and none of the calls
    // that reach into other processes, namespaces, the kernel's modules or
    // its keys; another architecture's calls are refused
    fn seccomp_filter() -> Vec<libc::sock_filter> {
        const LD_W_ABS: u16 = 0x20;
        const JEQ_K: u16 = 0x15;
        const JGE_K: u16 = 0x35;
        const RET_K: u16 = 0x06;
        const JSET_K: u16 = 0x45;
        // CLONE_NEWNS, NEWCGROUP, NEWUTS, NEWIPC, NEWUSER, NEWPID, NEWNET
        const NEW_NAMESPACES: u32 = 0x7E02_0000;
        const ALLOW: u32 = 0x7fff_0000;
        const KILL: u32 = 0x8000_0000;
        let errno = |e: i32| 0x0005_0000 | (e as u32 & 0xffff);
        #[cfg(target_arch = "x86_64")]
        const ARCH: u32 = 0xC000_003E;
        #[cfg(target_arch = "aarch64")]
        const ARCH: u32 = 0xC000_00B7;
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        const ARCH: u32 = 0;
        let st = |code: u16, k: u32| libc::sock_filter { code, jt: 0, jf: 0, k };
        let jeq = |k: u32, jt: u8, jf: u8| libc::sock_filter { code: JEQ_K, jt, jf, k };
        let denied: Vec<u32> = [libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_mount, libc::SYS_umount2,
            libc::SYS_pivot_root, libc::SYS_unshare, libc::SYS_setns, libc::SYS_bpf, libc::SYS_perf_event_open, libc::SYS_keyctl, libc::SYS_add_key,
            libc::SYS_request_key, libc::SYS_kexec_load, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_delete_module, libc::SYS_userfaultfd,
            libc::SYS_io_uring_setup, libc::SYS_open_by_handle_at, libc::SYS_name_to_handle_at, libc::SYS_chroot]
            .iter().map(|n| *n as u32).collect();
        let mut f = vec![
            st(LD_W_ABS, 4),
            jeq(ARCH, 1, 0),
            st(RET_K, KILL),
            st(LD_W_ABS, 0),
        ];
        // x32's calls on x86_64
        #[cfg(target_arch = "x86_64")]
        f.extend([libc::sock_filter { code: JGE_K, jt: 0, jf: 1, k: 0x4000_0000 }, st(RET_K, errno(libc::EPERM))]);
        for n in denied { f.extend([jeq(n, 0, 1), st(RET_K, errno(libc::EPERM))]); }
        // clone3 hides its flags behind a pointer: "not here", and the C
        // library makes threads with clone, whose flags are seen; no new
        // namespaces with it
        f.extend([jeq(libc::SYS_clone3 as u32, 0, 1), st(RET_K, errno(libc::ENOSYS))]);
        f.extend([
            jeq(libc::SYS_clone as u32, 0, 3),
            st(LD_W_ABS, 16),
            libc::sock_filter { code: JSET_K, jt: 0, jf: 1, k: NEW_NAMESPACES },
            st(RET_K, errno(libc::EPERM)),
            st(LD_W_ABS, 0),
        ]);
        // socket(domain, ...): IPv4 and IPv6 only
        f.extend([
            jeq(libc::SYS_socket as u32, 0, 4),
            st(LD_W_ABS, 16),
            jeq(libc::AF_INET as u32, 2, 0),
            jeq(libc::AF_INET6 as u32, 1, 0),
            st(RET_K, errno(libc::EAFNOSUPPORT)),
            st(RET_K, ALLOW),
        ]);
        f
    }
}

#[cfg(not(target_os = "linux"))]
mod landlock {
    pub fn usable() -> bool { false }
    pub fn command(_: &str, _: &[String]) -> Result<std::process::Command, String> { Err(super::UNSAFE.into()) }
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
