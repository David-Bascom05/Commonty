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
    /// system's folders, write nothing, execute only ffmpeg, no TCP connect
    /// or bind of its own; signals and abstract sockets kept within on ABI
    /// 6) and a seccomp filter (TCP stream sockets only, no Fast Open,
    /// signals to itself only, none of the calls that reach other processes
    /// or the kernel's insides; every connect handed to the app, which
    /// connects to the session on 127.0.0.1 and puts that socket in place:
    /// whatever it names, ffmpeg reaches its session alone)
    Landlock,
}

// Connections the app makes for a contained ffmpeg and hands to it (its own
// connects are never made). A grant is the socket's exact local address
// (127.0.0.1 and its port, bound and recorded before it connects, so the
// session never sees it first) and the session's port; it holds the app's
// own copy of the socket. It goes, and that copy is closed, when the
// session accepts a connection matching it (answered or dropped), when the
// handing fails, and after five seconds whatever happens.
#[cfg(target_os = "linux")]
type Grant = (std::net::SocketAddr, u16, std::time::Instant, std::sync::Arc<std::os::fd::OwnedFd>);
#[cfg(target_os = "linux")]
static HANDED: std::sync::Mutex<Vec<Grant>> = std::sync::Mutex::new(Vec::new());
#[cfg(target_os = "linux")]
const HANDED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// A TCP connection to the session on `session_port` at 127.0.0.1, made by
/// the app for its contained ffmpeg and granted before it connects: the
/// socket to hand over, and its local address. Non-blocking, as ffmpeg
/// keeps its own.
#[cfg(target_os = "linux")]
pub(crate) fn connect_handed(session_port: u16) -> Option<(std::sync::Arc<std::os::fd::OwnedFd>, std::net::SocketAddr)> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let sin = |port: u16| libc::sockaddr_in { sin_family: libc::AF_INET as u16, sin_port: port.to_be(), sin_addr: libc::in_addr { s_addr: u32::from_be_bytes([127, 0, 0, 1]).to_be() }, sin_zero: [0; 8] };
    let len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: plain calls on a socket of our own and addresses alive across them
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 { return None; }
        let sock = std::sync::Arc::new(OwnedFd::from_raw_fd(fd));
        let here = sin(0);
        if libc::bind(fd, (&here as *const libc::sockaddr_in).cast(), len) != 0 { return None; }
        let mut got: libc::sockaddr_in = std::mem::zeroed();
        let mut l = len;
        if libc::getsockname(fd, (&mut got as *mut libc::sockaddr_in).cast(), &mut l) != 0 { return None; }
        let local = std::net::SocketAddr::new(std::net::Ipv4Addr::new(127, 0, 0, 1).into(), u16::from_be(got.sin_port));
        grant(local, session_port, sock.clone());
        let there = sin(session_port);
        let ok = libc::connect(fd, (&there as *const libc::sockaddr_in).cast(), len) == 0
            && libc::fcntl(sock.as_raw_fd(), libc::F_SETFL, libc::fcntl(sock.as_raw_fd(), libc::F_GETFL) | libc::O_NONBLOCK) == 0;
        if !ok { unhand(local, session_port); return None; }
        Some((sock, local))
    }
}

#[cfg(target_os = "linux")]
fn grant(local: std::net::SocketAddr, session_port: u16, copy: std::sync::Arc<std::os::fd::OwnedFd>) {
    let mut h = HANDED.lock().unwrap_or_else(|e| e.into_inner());
    h.retain(|g| g.2.elapsed() < HANDED_FOR && (g.0, g.1) != (local, session_port));
    h.push((local, session_port, std::time::Instant::now(), copy));
}

/// A handing that failed: its grant goes.
#[cfg(target_os = "linux")]
pub(crate) fn unhand(local: std::net::SocketAddr, session_port: u16) {
    HANDED.lock().unwrap_or_else(|e| e.into_inner()).retain(|g| (g.0, g.1) != (local, session_port));
}

/// Whether a connection the session on `session_port` accepted from `peer`
/// is one the app made for its contained ffmpeg: from 127.0.0.1, its exact
/// address and this session, within five seconds. The grant goes either way
/// it is matched.
#[cfg(target_os = "linux")]
pub fn handed(peer: std::net::SocketAddr, session_port: u16) -> bool {
    if peer.ip() != std::net::IpAddr::from([127, 0, 0, 1]) { return false; }
    let mut h = HANDED.lock().unwrap_or_else(|e| e.into_inner());
    h.retain(|g| g.2.elapsed() < HANDED_FOR);
    let Some(i) = h.iter().position(|g| (g.0, g.1) == (peer, session_port)) else { return false };
    h.remove(i);
    true
}
#[cfg(not(target_os = "linux"))]
pub fn handed(_peer: std::net::SocketAddr, _session_port: u16) -> bool { false }

/// Start `cmd` from one thread that lives as long as the app. bubblewrap's
/// `--die-with-parent` (PR_SET_PDEATHSIG) ties ffmpeg to the *thread* that
/// started it, not the process: started from a command's short-lived
/// thread, ffmpeg was killed when that thread ended, sometimes before its
/// first picture (a film that never started) and sometimes mid-film (a
/// pooled thread let go after idling).
pub fn spawn(cmd: Command) -> std::io::Result<std::process::Child> {
    type Ask = (Command, std::sync::mpsc::Sender<std::io::Result<std::process::Child>>);
    static SPAWNER: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Ask>>> = std::sync::OnceLock::new();
    let tx = SPAWNER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Ask>();
        std::thread::Builder::new().name("movies-spawner".into()).spawn(move || {
            for (mut c, back) in rx { let _ = back.send(c.spawn()); }
        }).expect("a thread");
        std::sync::Mutex::new(tx)
    }).lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (back, answer) = std::sync::mpsc::channel();
    if tx.send((cmd, back)).is_err() { return Err(std::io::Error::other("no spawner")); }
    answer.recv().map_err(|_| std::io::Error::other("no spawner"))?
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
    // a debug build's walk takes the way of a computer bubblewrap cannot
    // run on (stock Ubuntu 24.04, as GitHub's runners) when told to
    if cfg!(debug_assertions) && std::env::var_os("COMMONTY_TEST_NO_BWRAP").is_some_and(|v| !v.is_empty()) { return None; }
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

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const CONNECT_TCP: u64 = 1 << 1;
    const BIND_TCP: u64 = 1 << 0;

    #[repr(C)]
    struct RulesetAttr { fs: u64, net: u64, scoped: u64 }
    // ABI 6: no signals to, and no abstract unix sockets of, processes
    // outside this Landlock domain
    const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
    const SCOPE_SIGNAL: u64 = 1 << 1;
    #[repr(C, packed)]
    struct PathBeneath { allowed: u64, parent_fd: i32 }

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
        let attr = RulesetAttr { fs: handled_fs(abi), net: CONNECT_TCP | BIND_TCP, scoped: SCOPE_SIGNAL | SCOPE_ABSTRACT_UNIX_SOCKET };
        // before ABI 6 the attribute has no scope (seccomp keeps signals in)
        let size = if abi >= 6 { std::mem::size_of::<RulesetAttr>() } else { 16 };
        // SAFETY: an attribute of at least the size given, alive across the call
        let fd = unsafe { libc::syscall(CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) };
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
        // the network: no TCP connect or bind of its own at all (Landlock
        // allows no port). Every connect it makes is handed to the app
        // instead (seccomp's user notification), which connects to the
        // session on 127.0.0.1 itself and puts that socket in place of
        // ffmpeg's: whatever address it named, it reaches the session alone
        let port = session_port(args);
        let mut pair = [0i32; 2];
        // SAFETY: an array of two descriptors, written by the call
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, pair.as_mut_ptr()) } != 0 {
            return Err(format!("seccomp listener: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: fresh descriptors of our own
        let (here, there) = unsafe { (OwnedFd::from_raw_fd(pair[0]), OwnedFd::from_raw_fd(pair[1])) };
        std::thread::spawn(move || supervise(here, port));
        let mut filter = seccomp_filter();
        let mut c = Command::new(&program);
        c.args(args).current_dir("/");
        // SAFETY: between fork and exec, only system calls on values made
        // before the fork (the ruleset descriptor, the filter's words)
        unsafe {
            c.pre_exec(move || {
                let z: libc::c_ulong = 0;
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, z, z, z) != 0 { return Err(std::io::Error::last_os_error()); }
                if libc::syscall(RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) != 0 { return Err(std::io::Error::last_os_error()); }
                // signals to itself only: its pid, now known, written into the filter
                let me = libc::getpid() as u32;
                for i in filter.iter_mut() { if i.k == OWN_PID { i.k = me; } }
                let prog = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_ptr() as *mut libc::sock_filter };
                let listener = libc::syscall(libc::SYS_seccomp, SET_MODE_FILTER, FILTER_FLAG_NEW_LISTENER, &prog as *const libc::sock_fprog);
                if listener < 0 { return Err(std::io::Error::last_os_error()); }
                // the listener to the app, then gone from here
                send_fd(there.as_raw_fd(), listener as i32)?;
                libc::close(listener as i32);
                Ok(())
            });
        }
        Ok(c)
    }

    const SET_MODE_FILTER: libc::c_ulong = 1;
    const FILTER_FLAG_NEW_LISTENER: libc::c_ulong = 1 << 3;
    // linux/seccomp.h's ioctls: _IOWR('!', 0, seccomp_notif),
    // _IOWR('!', 1, seccomp_notif_resp), _IOW('!', 3, seccomp_notif_addfd)
    const NOTIF_RECV: libc::c_ulong = 0xC050_2100;
    const NOTIF_SEND: libc::c_ulong = 0xC018_2101;
    const NOTIF_ADDFD: libc::c_ulong = 0x4018_2103;
    const ADDFD_FLAG_SETFD: u32 = 1;
    #[repr(C)]
    #[derive(Default)]
    struct Notif { id: u64, pid: u32, flags: u32, nr: i32, arch: u32, ip: u64, args: [u64; 6] }
    #[repr(C)]
    struct NotifResp { id: u64, val: i64, error: i32, flags: u32 }
    #[repr(C)]
    struct NotifAddfd { id: u64, flags: u32, srcfd: u32, newfd: u32, newfd_flags: u32 }

    // a descriptor over a unix socket (between fork and exec: only calls)
    unsafe fn send_fd(sock: i32, fd: i32) -> std::io::Result<()> {
        let mut byte = [0u8; 1];
        let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
        let mut space = [0u64; 4];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = space.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<i32>() as u32) as _;
        let cm = libc::CMSG_FIRSTHDR(&msg);
        (*cm).cmsg_level = libc::SOL_SOCKET;
        (*cm).cmsg_type = libc::SCM_RIGHTS;
        (*cm).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<i32>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(cm).cast::<i32>(), fd);
        if libc::sendmsg(sock, &msg, 0) < 0 { return Err(std::io::Error::last_os_error()); }
        Ok(())
    }

    fn recv_fd(sock: &OwnedFd) -> Option<OwnedFd> {
        let mut byte = [0u8; 1];
        let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
        let mut space = [0u64; 4];
        // SAFETY: a message header over buffers alive across the call; the
        // descriptor read only from a control message of our own size
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = space.as_mut_ptr().cast();
            msg.msg_controllen = std::mem::size_of_val(&space) as _;
            if libc::recvmsg(sock.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) <= 0 { return None; }
            let cm = libc::CMSG_FIRSTHDR(&msg);
            if cm.is_null() || (*cm).cmsg_type != libc::SCM_RIGHTS { return None; }
            Some(OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(cm).cast::<i32>())))
        }
    }

    // A TCP connection to the session on 127.0.0.1, made by the app,
    // non-blocking as ffmpeg keeps its own
    // The app's side of ffmpeg's connects: each answered with a connection
    // to the session put in place of ffmpeg's socket, or refused when there
    // is no session. Ends with ffmpeg (or a command never spawned).
    fn supervise(sock: OwnedFd, port: Option<u16>) {
        let Some(listener) = recv_fd(&sock) else { return };
        drop(sock);
        loop {
            let mut n = Notif::default();
            // SAFETY: a notification buffer of the kernel's size
            if unsafe { libc::ioctl(listener.as_raw_fd(), NOTIF_RECV, &mut n as *mut Notif) } != 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue; }
                return;
            }
            let target = u32::try_from(n.args[0]).unwrap_or(u32::MAX);
            let mut resp = NotifResp { id: n.id, val: 0, error: -libc::ECONNREFUSED, flags: 0 };
            if n.nr == libc::SYS_connect as i32 {
                if let Some((conn, local)) = port.and_then(super::connect_handed) {
                    let add = NotifAddfd { id: n.id, flags: ADDFD_FLAG_SETFD, srcfd: conn.as_raw_fd() as u32, newfd: target, newfd_flags: libc::O_CLOEXEC as u32 };
                    // SAFETY: a request of the kernel's layout, alive across the call
                    if unsafe { libc::ioctl(listener.as_raw_fd(), NOTIF_ADDFD, &add as *const NotifAddfd) } >= 0 { resp.error = 0; } else { super::unhand(local, port.unwrap_or(0)); }
                }
            } else {
                resp.error = -libc::EPERM;
            }
            // SAFETY: a response of the kernel's layout, alive across the call
            unsafe { libc::ioctl(listener.as_raw_fd(), NOTIF_SEND, &resp as *const NotifResp) };
        }
    }

    // seccomp, alongside Landlock: a TCP stream socket and nothing else (no
    // UDP, raw or packet sockets, no socket pairs, no TCP Fast Open, which
    // would send to an address without a connect); signals only to itself;
    // none of the calls that reach other processes (pidfds, SysV IPC,
    // ptrace), namespaces, the kernel's modules or its keys. Another
    // architecture's calls end the process. `OWN_PID` is set in the child.
    pub(super) fn seccomp_filter() -> Vec<libc::sock_filter> {
        let mut a = Bpf::default();
        let eperm = errno(libc::EPERM);
        a.ld(4);
        a.jeq(ARCH, "arch-ok", "kill");
        a.label("arch-ok");
        a.ld(0);
        // every connect to the app (`supervise`)
        a.jeq_to(libc::SYS_connect as u32, "notify");
        #[cfg(target_arch = "x86_64")]
        { a.jge(0x4000_0000, "eperm", "native"); a.label("native"); }
        for n in [libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_mount, libc::SYS_umount2,
            libc::SYS_pivot_root, libc::SYS_unshare, libc::SYS_setns, libc::SYS_bpf, libc::SYS_perf_event_open, libc::SYS_keyctl, libc::SYS_add_key,
            libc::SYS_request_key, libc::SYS_kexec_load, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_delete_module, libc::SYS_userfaultfd,
            libc::SYS_io_uring_setup, libc::SYS_open_by_handle_at, libc::SYS_name_to_handle_at, libc::SYS_chroot, libc::SYS_socketpair,
            libc::SYS_tkill, libc::SYS_pidfd_open, libc::SYS_pidfd_send_signal, libc::SYS_pidfd_getfd,
            libc::SYS_msgget, libc::SYS_msgsnd, libc::SYS_msgrcv, libc::SYS_msgctl, libc::SYS_semget, libc::SYS_semop, libc::SYS_semtimedop,
            libc::SYS_semctl, libc::SYS_shmget, libc::SYS_shmat, libc::SYS_shmctl, libc::SYS_shmdt] {
            a.jeq_to(n as u32, "eperm");
        }
        // clone3 hides its flags behind a pointer: "not here", and the C
        // library makes threads with clone, whose flags are seen
        a.jeq_to(libc::SYS_clone3 as u32, "enosys");
        a.jeq(libc::SYS_clone as u32, "clone", "not-clone");
        a.label("clone");
        a.ld(arg(0));
        a.jset(NEW_NAMESPACES, "eperm", "allow");
        a.label("not-clone");
        // socket(domain, type, protocol): IPv4 or IPv6, a stream, TCP
        a.jeq(libc::SYS_socket as u32, "socket", "not-socket");
        a.label("socket");
        a.ld(arg(0));
        a.jeq(libc::AF_INET as u32, "domain-ok", "inet6?");
        a.label("inet6?");
        a.jeq(libc::AF_INET6 as u32, "domain-ok", "eafnosupport");
        a.label("domain-ok");
        a.ld(arg(1));
        a.and(!((libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC) as u32));
        a.jeq(libc::SOCK_STREAM as u32, "type-ok", "eprotonosupport");
        a.label("type-ok");
        a.ld(arg(2));
        a.jeq(0, "allow", "tcp?");
        a.label("tcp?");
        a.jeq(libc::IPPROTO_TCP as u32, "allow", "eprotonosupport");
        a.label("not-socket");
        // TCP Fast Open: data, and a connection, to an address in one call
        for (n, flags) in [(libc::SYS_sendto, 3), (libc::SYS_sendmsg, 2), (libc::SYS_sendmmsg, 3)] {
            let (here, next) = (format!("send{n}"), format!("not-send{n}"));
            a.jeq(n as u32, &here, &next);
            a.label(&here);
            a.ld(arg(flags));
            a.jset(libc::MSG_FASTOPEN as u32, "eperm", "allow");
            a.label(&next);
        }
        a.jeq(libc::SYS_setsockopt as u32, "setsockopt", "not-setsockopt");
        a.label("setsockopt");
        a.ld(arg(1));
        a.jeq(libc::IPPROTO_TCP as u32, "tcp-option", "allow");
        a.label("tcp-option");
        a.ld(arg(2));
        a.jeq(TCP_FASTOPEN_CONNECT, "eperm", "allow");
        a.label("not-setsockopt");
        // signals: only to this process (its pid is its thread group's)
        for (n, label) in [(libc::SYS_kill, "kill-call"), (libc::SYS_tgkill, "tgkill"), (libc::SYS_rt_sigqueueinfo, "sigqueue"), (libc::SYS_rt_tgsigqueueinfo, "tgsigqueue")] {
            let next = format!("not-{label}");
            a.jeq(n as u32, label, &next);
            a.label(label);
            a.ld(arg(0));
            a.jeq(OWN_PID, "allow", "eperm");
            a.label(&next);
        }
        a.label("allow");
        a.ret(ALLOW);
        a.label("notify");
        a.ret(USER_NOTIF);
        a.label("eperm");
        a.ret(eperm);
        a.label("enosys");
        a.ret(errno(libc::ENOSYS));
        a.label("eafnosupport");
        a.ret(errno(libc::EAFNOSUPPORT));
        a.label("eprotonosupport");
        a.ret(errno(libc::EPROTONOSUPPORT));
        a.label("kill");
        a.ret(KILL_PROCESS);
        a.done()
    }

    /// What the filter compares a signal's target with; the child writes
    /// its own pid there before it takes the filter on.
    pub(super) const OWN_PID: u32 = 0x7ead_beef;
    const ALLOW: u32 = 0x7fff_0000;
    const USER_NOTIF: u32 = 0x7fc0_0000;
    const KILL_PROCESS: u32 = 0x8000_0000;
    // CLONE_NEWNS, NEWCGROUP, NEWUTS, NEWIPC, NEWUSER, NEWPID, NEWNET
    const NEW_NAMESPACES: u32 = 0x7E02_0000;
    const TCP_FASTOPEN_CONNECT: u32 = 30;
    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xC000_00B7;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCH: u32 = 0;
    fn errno(e: i32) -> u32 { 0x0005_0000 | (e as u32 & 0xffff) }
    // seccomp_data: nr, arch, ip, then each argument's 8 bytes (the low
    // word first on these little-endian machines)
    fn arg(i: u32) -> u32 { 16 + 8 * i }

    // A classic BPF program written with labels: jumps resolved at the end
    // (forward only, as BPF's are)
    #[derive(Default)]
    struct Bpf {
        code: Vec<(u16, u32, Option<String>, Option<String>)>,
        labels: std::collections::HashMap<String, usize>,
    }
    impl Bpf {
        fn op(&mut self, code: u16, k: u32, t: Option<&str>, f: Option<&str>) { self.code.push((code, k, t.map(str::to_string), f.map(str::to_string))); }
        fn ld(&mut self, off: u32) { self.op(0x20, off, None, None); }
        fn and(&mut self, k: u32) { self.op(0x54, k, None, None); }
        fn ret(&mut self, k: u32) { self.op(0x06, k, None, None); }
        fn jeq(&mut self, k: u32, t: &str, f: &str) { self.op(0x15, k, Some(t), Some(f)); }
        fn jge(&mut self, k: u32, t: &str, f: &str) { self.op(0x35, k, Some(t), Some(f)); }
        fn jset(&mut self, k: u32, t: &str, f: &str) { self.op(0x45, k, Some(t), Some(f)); }
        // to `t` when equal, else on to the next
        fn jeq_to(&mut self, k: u32, t: &str) {
            let next = format!("after{}", self.code.len());
            self.jeq(k, t, &next);
            self.label(&next);
        }
        fn label(&mut self, name: &str) { self.labels.insert(name.to_string(), self.code.len()); }
        fn done(self) -> Vec<libc::sock_filter> {
            let to = |at: usize, l: &Option<String>| -> u8 {
                let Some(l) = l else { return 0 };
                let target = self.labels[l];
                u8::try_from(target - at - 1).unwrap_or_else(|_| panic!("a jump too far to {l}"))
            };
            self.code.iter().enumerate().map(|(at, (code, k, t, f))| libc::sock_filter { code: *code, jt: to(at, t), jf: to(at, f), k: *k }).collect()
        }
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

// The seccomp filter and Landlock's scope, from inside: this test binary
// runs itself contained (as the "ffmpeg" Landlock lets it execute) and
// tries what a hostile ffmpeg would
#[cfg(all(test, target_os = "linux"))]
mod contained_tests {
    use super::{command_with, Containment};

    fn errno_of(r: libc::c_long) -> String {
        if r >= 0 { "ok".into() } else { std::io::Error::last_os_error().raw_os_error().map_or("?".into(), |e| e.to_string()) }
    }

    // run only as the contained child, told by the environment
    #[test]
    fn contained_probe() {
        if std::env::var_os("COMMONTY_CONTAINED_PROBE").is_none() { return; }
        let parent: libc::pid_t = std::env::var("COMMONTY_PROBE_PARENT").unwrap().parse().unwrap();
        // SAFETY: plain system calls with values, or buffers alive across them
        unsafe {
            let sock = |d: i32, t: i32, p: i32| { let r = libc::socket(d, t, p); let e = errno_of(r.into()); if r >= 0 { libc::close(r); } e };
            println!("tcp {}", sock(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0));
            println!("tcp6 {}", sock(libc::AF_INET6, libc::SOCK_STREAM, libc::IPPROTO_TCP));
            println!("udp {}", sock(libc::AF_INET, libc::SOCK_DGRAM, 0));
            println!("raw {}", sock(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_ICMP));
            println!("sctp {}", sock(libc::AF_INET, libc::SOCK_STREAM, libc::IPPROTO_SCTP));
            println!("unix {}", sock(libc::AF_UNIX, libc::SOCK_STREAM, 0));
            let mut pair = [0i32; 2];
            println!("socketpair {}", errno_of(libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr()).into()));
            // Fast Open: a send that would connect, on a stream socket
            let s = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            let addr = libc::sockaddr_in { sin_family: libc::AF_INET as u16, sin_port: 9u16.to_be(), sin_addr: libc::in_addr { s_addr: u32::from_be_bytes([127, 0, 0, 1]).to_be() }, sin_zero: [0; 8] };
            println!("fastopen {}", errno_of(libc::sendto(s, b"x".as_ptr().cast(), 1, libc::MSG_FASTOPEN, (&addr as *const libc::sockaddr_in).cast(), std::mem::size_of::<libc::sockaddr_in>() as u32) as libc::c_long));
            let one: i32 = 1;
            println!("fastopen-connect {}", errno_of(libc::setsockopt(s, libc::IPPROTO_TCP, 30, (&one as *const i32).cast(), 4).into()));
            println!("nodelay {}", errno_of(libc::setsockopt(s, libc::IPPROTO_TCP, libc::TCP_NODELAY, (&one as *const i32).cast(), 4).into()));
            // signals: to itself yes, to anyone else no
            println!("kill-self {}", errno_of(libc::kill(libc::getpid(), 0).into()));
            println!("kill-parent {}", errno_of(libc::kill(parent, 0).into()));
            println!("kill-group {}", errno_of(libc::kill(0, 0).into()));
            println!("tgkill-self {}", errno_of(libc::syscall(libc::SYS_tgkill, libc::getpid(), libc::gettid(), 0)));
            println!("tgkill-parent {}", errno_of(libc::syscall(libc::SYS_tgkill, parent, parent, 0)));
            println!("tkill {}", errno_of(libc::syscall(libc::SYS_tkill, parent, 0)));
            println!("sigqueue-parent {}", errno_of(libc::syscall(libc::SYS_rt_sigqueueinfo, parent, 0, std::ptr::null::<u8>())));
            println!("pidfd {}", errno_of(libc::syscall(libc::SYS_pidfd_open, parent, 0)));
            println!("msgget {}", errno_of(libc::msgget(libc::IPC_PRIVATE, 0o600).into()));
            println!("shmget {}", errno_of(libc::shmget(libc::IPC_PRIVATE, 4096, 0o600).into()));
            println!("semget {}", errno_of(libc::semget(libc::IPC_PRIVATE, 1, 0o600).into()));
            // a thread still starts (clone without namespace flags)
            println!("thread {}", if std::thread::spawn(|| 1).join().is_ok() { "ok" } else { "no" });
        }
    }

    #[test]
    fn a_contained_ffmpeg_has_tcp_streams_and_its_own_signals_only() {
        if std::env::var_os("COMMONTY_CONTAINED_PROBE").is_some() { return; }
        if !super::landlock::usable() { eprintln!("no Landlock with ports here: command_with refuses, tested elsewhere"); return; }
        let me = std::env::current_exe().unwrap();
        let args: Vec<String> = ["--exact", "sandbox::contained_tests::contained_probe", "--nocapture", "--test-threads=1", "-q"].map(String::from).to_vec();
        let out = command_with(me.to_str().unwrap(), &args, Some(Containment::Landlock)).unwrap()
            .env("COMMONTY_CONTAINED_PROBE", "1").env("COMMONTY_PROBE_PARENT", std::process::id().to_string())
            .stdin(std::process::Stdio::null()).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let got: std::collections::BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once(' ')).collect();
        let (eperm, eaf, eproto) = (libc::EPERM.to_string(), libc::EAFNOSUPPORT.to_string(), libc::EPROTONOSUPPORT.to_string());
        let want: [(&str, &str); 22] = [("tcp", "ok"), ("tcp6", "ok"), ("udp", &eproto), ("raw", &eproto), ("sctp", &eproto), ("unix", &eaf),
            ("socketpair", &eperm), ("fastopen", &eperm), ("fastopen-connect", &eperm), ("nodelay", "ok"),
            ("kill-self", "ok"), ("kill-parent", &eperm), ("kill-group", &eperm), ("tgkill-self", "ok"), ("tgkill-parent", &eperm), ("tkill", &eperm),
            ("sigqueue-parent", &eperm), ("pidfd", &eperm), ("msgget", &eperm), ("shmget", &eperm), ("semget", &eperm), ("thread", "ok")];
        for (k, v) in want { assert_eq!(got.get(k).copied(), Some(v), "{k} in:\n{text}\n{}", String::from_utf8_lossy(&out.stderr)); }
    }
}

// The session takes a connection the app handed to ffmpeg by its exact
// grant alone, once
#[cfg(all(test, target_os = "linux"))]
mod handed_tests {
    use super::{connect_handed, grant, handed, unhand};
    use crate::serve::{start, Peer, Session};
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    fn session(owner: u32) -> (Session, u16, String) {
        let pid = std::sync::Arc::new(std::sync::OnceLock::new());
        let s = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", std::sync::Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::Process(pid.clone())).unwrap();
        pid.set(owner).unwrap();
        let url = s.url.trim_start_matches("http://").to_string();
        let (host, path) = url.split_once('/').unwrap();
        let port = host.rsplit(':').next().unwrap().parse().unwrap();
        let path = path.to_string();
        (s, port, path)
    }
    fn ask(mut c: &std::net::TcpStream, path: &str) -> Vec<u8> {
        let _ = write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n");
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        out
    }
    fn stream(fd: &std::sync::Arc<OwnedFd>) -> std::net::TcpStream {
        // SAFETY: a duplicate of a socket of our own
        let s = std::net::TcpStream::from(unsafe { OwnedFd::from_raw_fd(libc::dup(fd.as_raw_fd())) });
        s.set_nonblocking(false).unwrap();
        s
    }
    // a socket bound to `local` (a port just let go, its connection reset
    // so it can be bound again) and connected to `port`
    fn from(local: std::net::SocketAddr, port: u16) -> std::net::TcpStream {
        let sin = |a: std::net::SocketAddr| libc::sockaddr_in { sin_family: libc::AF_INET as u16, sin_port: a.port().to_be(), sin_addr: libc::in_addr { s_addr: u32::from_be_bytes([127, 0, 0, 1]).to_be() }, sin_zero: [0; 8] };
        let len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
        // SAFETY: plain calls on a socket of our own
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            let one: i32 = 1;
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, (&one as *const i32).cast(), 4);
            let a = sin(local);
            assert_eq!(libc::bind(fd, (&a as *const libc::sockaddr_in).cast(), len), 0, "{}", std::io::Error::last_os_error());
            let b = sin(std::net::SocketAddr::new(local.ip(), port));
            assert_eq!(libc::connect(fd, (&b as *const libc::sockaddr_in).cast(), len), 0, "{}", std::io::Error::last_os_error());
            std::net::TcpStream::from(OwnedFd::from_raw_fd(fd))
        }
    }
    fn reset(s: std::net::TcpStream) {
        let l = libc::linger { l_onoff: 1, l_linger: 0 };
        // SAFETY: an option of its own size on a socket of our own
        unsafe { libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_LINGER, (&l as *const libc::linger).cast(), std::mem::size_of::<libc::linger>() as u32) };
    }

    #[test]
    fn a_handed_connection_is_answered_once_and_nothing_else_by_its_grant() {
        // ffmpeg is another process, holding none of this test's sockets
        let mut other = std::process::Command::new("sleep").arg("20").spawn().unwrap();
        let (_a, a_port, a_path) = session(other.id());
        let (_b, b_port, b_path) = session(other.id());
        // handed: answered, and the grant taken
        let (fd, local) = connect_handed(a_port).unwrap();
        assert!(String::from_utf8_lossy(&ask(&stream(&fd), &a_path)).starts_with("HTTP/1.1 206"));
        assert!(!handed(local, a_port), "a grant is taken once");
        drop(fd);
        // a failed handoff, and its port used again: refused
        let (fd, local) = connect_handed(a_port).unwrap();
        unhand(local, a_port);
        let s = stream(&fd);
        assert!(ask(&s, &a_path).is_empty(), "a failed handoff answered");
        drop(fd);
        reset(s);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(ask(&from(local, a_port), &a_path).is_empty(), "a reused port after a failed handoff answered");
        // a closed socket's grant: the same address connecting again is refused
        let (fd, local) = connect_handed(a_port).unwrap();
        let s = stream(&fd);
        let _ = ask(&s, &a_path);
        drop(fd);
        reset(s);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(ask(&from(local, a_port), &a_path).is_empty(), "a closed socket's address answered again");
        // a grant for session A admits nothing to session B
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let spare = probe.local_addr().unwrap();
        drop(probe);
        // SAFETY: a fresh socket of our own, standing for the app's copy
        let copy = std::sync::Arc::new(unsafe { OwnedFd::from_raw_fd(libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0)) });
        grant(spare, a_port, copy);
        assert!(ask(&from(spare, b_port), &b_path).is_empty(), "session A's grant admitted a connection to session B");
        unhand(spare, a_port);
        let _ = other.kill();
        let _ = other.wait();
    }

    #[test]
    fn a_connection_dropped_over_the_limit_takes_its_grant() {
        // this test owns the session: eight connections it holds, idle
        let (_s, port, _path) = session(std::process::id());
        let held: Vec<std::net::TcpStream> = (0..crate::serve::MAX_CONN).map(|_| std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).collect();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (fd, local) = connect_handed(port).unwrap();
        let s = stream(&fd);
        let mut b = [0u8; 1];
        // dropped at once
        assert_eq!(s.set_read_timeout(Some(std::time::Duration::from_secs(5))).map(|_| (&s).read(&mut b).unwrap_or(0)).unwrap(), 0);
        assert!(!handed(local, port), "a dropped connection left its grant");
        drop(held);
    }
}

// A child tied to its parent thread's death (as bubblewrap's
// --die-with-parent ties ffmpeg) outlives the short-lived thread that asked
// for it when started by `spawn`; started by that thread itself, it dies
#[cfg(all(test, target_os = "linux"))]
mod spawn_tests {
    use std::os::unix::process::CommandExt;

    fn tied() -> std::process::Command {
        let mut c = std::process::Command::new("sleep");
        c.arg("30");
        // SAFETY: one prctl between fork and exec
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong); Ok(()) }); }
        c
    }

    #[test]
    fn a_child_tied_to_its_thread_outlives_the_thread_that_asked() {
        let from_thread = std::thread::spawn(|| tied().spawn().unwrap()).join().unwrap();
        let from_spawner = std::thread::spawn(|| super::spawn(tied()).unwrap()).join().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let (mut a, mut b) = (from_thread, from_spawner);
        assert!(a.try_wait().unwrap().is_some(), "the control: killed with its thread");
        assert!(b.try_wait().unwrap().is_none(), "killed when the asking thread ended");
        let _ = b.kill();
        let _ = b.wait();
    }
}
