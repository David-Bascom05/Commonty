//! Shuts the model process in before it takes a person's own model file apart
//! (docs/design/photos.md, People, threats): from then on it opens no file, no
//! connection and no other program, and no more memory than a model needs.
//! What it was handed it still reads, and its answers it still writes.
use std::io::Error;

/// The most memory it may have
pub const MEMORY: u64 = 4 << 30;

const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const AT_LEAST: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
const ANSWER: u16 = 0x06; // BPF_RET | BPF_K
const ALLOW: u32 = 0x7fff_0000;
const END: u32 = 0x8000_0000; // SECCOMP_RET_KILL_PROCESS
const REFUSE: u32 = 0x0005_0000 | libc::EACCES as u32;
/// x86's other way of counting the calls, which none here uses
const OTHER_WAY: u32 = 0x4000_0000;

#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xc000_00b7;

fn step(code: u16, k: u32, yes: u8, no: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt: yes, jf: no, k }
}

fn filter() -> Vec<libc::sock_filter> {
    let mut f = vec![
        step(LOAD, 4, 0, 0), step(EQUAL, ARCH, 1, 0), step(ANSWER, END, 0, 0),
        step(LOAD, 0, 0, 0), step(AT_LEAST, OTHER_WAY, 0, 1), step(ANSWER, END, 0, 0),
    ];
    let mut refused = vec![
        // no connection, and no way to be handed one; io_uring makes them without these calls
        libc::SYS_socket, libc::SYS_socketpair, libc::SYS_connect, libc::SYS_bind, libc::SYS_accept, libc::SYS_accept4, libc::SYS_recvmsg,
        libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register,
        // no file and no other program
        libc::SYS_openat, libc::SYS_openat2, libc::SYS_open_by_handle_at, libc::SYS_execve, libc::SYS_execveat, libc::SYS_memfd_create,
        libc::SYS_unlinkat, libc::SYS_renameat2, libc::SYS_linkat, libc::SYS_symlinkat, libc::SYS_mkdirat, libc::SYS_truncate,
        // nothing of another process
        libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_pidfd_getfd, libc::SYS_kill,
        libc::SYS_bpf, libc::SYS_mount, libc::SYS_unshare, libc::SYS_setns,
    ];
    #[cfg(target_arch = "x86_64")]
    refused.extend([libc::SYS_open, libc::SYS_creat, libc::SYS_unlink, libc::SYS_rename, libc::SYS_link, libc::SYS_symlink, libc::SYS_mkdir, libc::SYS_fork, libc::SYS_vfork]);
    for n in refused {
        f.extend([step(EQUAL, n as u32, 0, 1), step(ANSWER, REFUSE, 0, 0)]);
    }
    f.push(step(ANSWER, ALLOW, 0, 0));
    f
}

/// Every thread of this process, for good
pub fn shut() -> Result<(), Error> {
    let filter = filter();
    let program = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_ptr().cast_mut() };
    // SAFETY: plain calls on numbers, and on a filter that lives across them
    unsafe {
        let told = |ok: bool| if ok { Ok(()) } else { Err(Error::last_os_error()) };
        told(libc::setrlimit(libc::RLIMIT_DATA, &libc::rlimit { rlim_cur: MEMORY, rlim_max: MEMORY }) == 0)?;
        told(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0)?;
        // SECCOMP_SET_MODE_FILTER, for all threads at once (SECCOMP_FILTER_FLAG_TSYNC)
        told(libc::syscall(libc::SYS_seccomp, 1u32, 1u32, &program as *const libc::sock_fprog) == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHUT: &str = "COMMONTY_TEST_SHUT";

    /// In a process of its own, which it is for good: what was open stays so, nothing else opens
    #[test]
    fn what_was_open_is_read_and_nothing_else_opens() {
        if std::env::var_os(SHUT).is_none() {
            let me = std::env::current_exe().unwrap();
            let out = std::process::Command::new(me).args(["--exact", "shut::tests::what_was_open_is_read_and_nothing_else_opens", "--nocapture"]).env(SHUT, "1").output().unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        use std::io::{ErrorKind, Read};
        let refused = |e: std::io::Error| e.kind() == ErrorKind::PermissionDenied;
        let new = std::env::temp_dir().join(format!("shut-{}", std::process::id()));
        let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = here.local_addr().unwrap();
        let open = || {
            [
                std::fs::File::open("/etc/hostname").map(drop), std::fs::write(&new, "x"), std::fs::remove_file(&new), std::fs::create_dir(&new),
                std::net::TcpStream::connect(at).map(drop), std::net::UdpSocket::bind("127.0.0.1:0").map(drop), std::os::unix::net::UnixStream::pair().map(drop),
                here.set_nonblocking(true).and_then(|()| here.accept().map(drop)), std::process::Command::new("true").status().map(drop),
            ]
        };
        let mut was = std::fs::File::open("/proc/self/stat").unwrap();
        // a thread that is there before it
        let (go, wait) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            let before = s.spawn(move || {
                wait.recv().unwrap();
                std::fs::File::open("/etc/passwd").map(drop)
            });
            shut().unwrap();
            go.send(()).unwrap();
            assert!(refused(before.join().unwrap().unwrap_err()));
        });
        for (i, r) in open().into_iter().enumerate() {
            assert!(r.is_err_and(refused), "{i}");
        }
        let mut s = String::new();
        was.read_to_string(&mut s).unwrap();
        assert!(!s.is_empty());
        // more memory than it may have
        assert!(Vec::<u8>::new().try_reserve_exact(MEMORY as usize + 1).is_err());
        assert_eq!(std::thread::spawn(|| 7).join().unwrap(), 7, "its own threads it may start");
    }
}
