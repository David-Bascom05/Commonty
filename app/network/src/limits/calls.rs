//! What the service may ask of the kernel besides files. Landlock says nothing
//! of a local socket reached by its path, and behind those are programs that
//! would act for the service without its limits: the person's systemd starts
//! any program, their message bus reaches the rest. So once its own door is
//! open it makes no socket but the network's own kinds (seccomp). Nor does it
//! use what goes round such a rule (io_uring), or the keys other programs gave
//! the kernel to hold
use std::io;

const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const AND: u16 = 0x54; // BPF_ALU | BPF_AND | BPF_K
const EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const AT_LEAST: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
const ANSWER: u16 = 0x06; // BPF_RET | BPF_K
const ALLOW: u32 = 0x7fff_0000;
const END: u32 = 0x8000_0000; // SECCOMP_RET_KILL_PROCESS
const REFUSE: u32 = 0x0005_0000 | libc::EPERM as u32;

// where the number of the call, its kind of processor and its first argument are
const NUMBER: u32 = 0;
const PROCESSOR: u32 = 4;
const FIRST: u32 = 16;

// as the kernel names this kind of processor; another runs no service
fn processor() -> Option<u32> {
    match std::env::consts::ARCH {
        "x86_64" => Some(0xc000_003e),
        "aarch64" => Some(0xc000_00b7),
        _ => None,
    }
}

// its second argument
const SECOND: u32 = 24;

// x86-64's second set of numbers for the same calls
const X32: u32 = 0x4000_0000;

fn step(code: u16, k: u32, yes: u8, no: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt: yes, jf: no, k }
}

fn filter(arch: u32) -> Vec<libc::sock_filter> {
    let mut f = vec![
        // by another processor's numbers a call would not be known for what it is
        step(LOAD, PROCESSOR, 0, 0),
        step(EQUAL, arch, 1, 0),
        step(ANSWER, END, 0, 0),
        step(LOAD, NUMBER, 0, 0),
        step(AT_LEAST, X32, 0, 1),
        step(ANSWER, END, 0, 0),
    ];
    let never = [
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
    ];
    for n in never {
        f.extend([step(EQUAL, n as u32, 0, 1), step(ANSWER, REFUSE, 0, 0)]);
    }
    // a pair of its own ends, which tokio wakes itself by: as streams they are
    // each other's for good, while datagrams could be sent to any address
    let kind = !(libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC) as u32;
    f.extend([
        step(EQUAL, libc::SYS_socketpair as u32, 0, 5),
        step(LOAD, SECOND, 0, 0),
        step(AND, kind, 0, 0),
        step(EQUAL, libc::SOCK_STREAM as u32, 0, 1),
        step(ANSWER, ALLOW, 0, 0),
        step(ANSWER, REFUSE, 0, 0),
    ]);
    // the internet's, and the kernel's own word on interfaces and routes
    let kinds = [libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK];
    f.extend([step(EQUAL, libc::SYS_socket as u32, 0, 2 * kinds.len() as u8 + 2), step(LOAD, FIRST, 0, 0)]);
    for k in kinds {
        f.extend([step(EQUAL, k as u32, 0, 1), step(ANSWER, ALLOW, 0, 0)]);
    }
    f.extend([step(ANSWER, REFUSE, 0, 0), step(ANSWER, ALLOW, 0, 0)]);
    f
}

/// Whether this kernel has them
pub(super) fn offered() -> bool {
    // SAFETY: asks for this thread's own state, no pointers
    processor().is_some() && unsafe { libc::prctl(libc::PR_GET_SECCOMP, 0, 0, 0, 0) } >= 0
}

/// This thread from now on, and every thread it starts: called once its own
/// socket is open, before there is another thread
pub fn no_way_to_others() -> io::Result<()> {
    let f = filter(processor().ok_or(io::ErrorKind::Unsupported)?);
    let program = libc::sock_fprog { len: f.len() as u16, filter: f.as_ptr().cast_mut() };
    // SAFETY: numbers alone; without it the kernel takes no filter from a user
    super::made(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }.into())?;
    // SAFETY: the filter outlives the call, and its length is its own
    super::made(unsafe { libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, 0u32, &program as *const libc::sock_fprog) })?;
    Ok(())
}
