//! Shuts this process in, before it looks at a byte of a file: from then on
//! it can use the memory and the threads it is allowed, read what it was
//! handed, write its answer and end. No file, no network, no other program,
//! no other process. Not possible: no file is read at all.
use std::io::Error;

/// Memory it may map, and processor time.
pub const MEMORY: u64 = 3 << 30;
pub const SECONDS: u64 = if cfg!(feature = "probe") { 3 } else { 60 };

const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const ALL_OF: u16 = 0x45; // BPF_JMP | BPF_JSET | BPF_K
const AND: u16 = 0x54; // BPF_ALU | BPF_AND | BPF_K
const ANSWER: u16 = 0x06; // BPF_RET | BPF_K
const ALLOW: u32 = 0x7fff_0000;
const END: u32 = 0x8000_0000; // SECCOMP_RET_KILL_PROCESS
const fn refuse(e: i32) -> u32 { 0x0005_0000 | e as u32 }

#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xc000_00b7;

fn step(code: u16, k: u32, yes: u8, no: u8) -> libc::sock_filter { libc::sock_filter { code, jt: yes, jf: no, k } }

/// The calls it may make, as they are; every other ends the process, but for
/// those answered with an error that the standard library asks of itself.
fn filter() -> Vec<libc::sock_filter> {
    let free = [
        libc::SYS_read, libc::SYS_write, libc::SYS_futex, libc::SYS_munmap, libc::SYS_mremap, libc::SYS_madvise, libc::SYS_brk,
        libc::SYS_exit, libc::SYS_exit_group, libc::SYS_rt_sigreturn, libc::SYS_rt_sigprocmask, libc::SYS_rt_sigaction, libc::SYS_sigaltstack, libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity, libc::SYS_set_robust_list, libc::SYS_rseq, libc::SYS_gettid, libc::SYS_getpid, libc::SYS_clock_gettime,
        libc::SYS_clock_nanosleep, libc::SYS_nanosleep, libc::SYS_getrandom, libc::SYS_restart_syscall, libc::SYS_set_tid_address,
    ];
    let mut f = vec![step(LOAD, 4, 0, 0), step(EQUAL, ARCH, 1, 0), step(ANSWER, END, 0, 0), step(LOAD, 0, 0, 0)];
    for n in free { f.extend([step(EQUAL, n as u32, 0, 1), step(ANSWER, ALLOW, 0, 0)]); }
    // memory: never to be run
    for n in [libc::SYS_mmap, libc::SYS_mprotect] {
        f.extend([step(EQUAL, n as u32, 0, 4), step(LOAD, 32, 0, 0), step(ALL_OF, libc::PROT_EXEC as u32, 0, 1), step(ANSWER, END, 0, 0), step(ANSWER, ALLOW, 0, 0)]);
    }
    // a thread, and nothing else: with these flags alone and always
    let thread = (libc::CLONE_VM | libc::CLONE_FS | libc::CLONE_FILES | libc::CLONE_SIGHAND | libc::CLONE_THREAD) as u32;
    let new = (libc::CLONE_NEWNS | libc::CLONE_NEWUSER | libc::CLONE_NEWPID | libc::CLONE_NEWNET | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS | libc::CLONE_NEWCGROUP) as u32;
    f.extend([step(EQUAL, libc::SYS_clone as u32, 0, 7), step(LOAD, 16, 0, 0), step(ALL_OF, new, 0, 1), step(ANSWER, END, 0, 0), step(AND, thread, 0, 0), step(EQUAL, thread, 1, 0), step(ANSWER, END, 0, 0), step(ANSWER, ALLOW, 0, 0)]);
    // to itself alone, which is how it gives up when there is no memory left
    let me = std::process::id();
    f.extend([step(EQUAL, libc::SYS_tgkill as u32, 0, 4), step(LOAD, 16, 0, 0), step(EQUAL, me, 0, 1), step(ANSWER, ALLOW, 0, 0), step(ANSWER, END, 0, 0)]);
    // its thread's name, asked for by none here: refused, as all of prctl
    for (n, e) in [
        (libc::SYS_clone3, libc::ENOSYS), // its flags can't be seen from here: the library then asks for clone
        (libc::SYS_prctl, libc::EPERM), (libc::SYS_openat, libc::EACCES), (libc::SYS_statx, libc::EACCES), (libc::SYS_newfstatat, libc::EACCES),
        (libc::SYS_readlinkat, libc::EACCES), (libc::SYS_faccessat, libc::EACCES), (libc::SYS_getcwd, libc::EACCES), (libc::SYS_sched_setaffinity, libc::EPERM),
    ] { f.extend([step(EQUAL, n as u32, 0, 1), step(ANSWER, refuse(e), 0, 0)]); }
    f.push(step(ANSWER, END, 0, 0));
    f
}

fn told(ok: bool) -> Result<(), Error> { if ok { Ok(()) } else { Err(Error::last_os_error()) } }

pub fn shut() -> Result<(), Error> {
    let filter = filter();
    let program = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_ptr().cast_mut() };
    // SAFETY: plain calls on numbers and on a filter that lives across them;
    // no other thread runs yet
    unsafe {
        for (what, most) in [(libc::RLIMIT_AS, MEMORY), (libc::RLIMIT_DATA, MEMORY), (libc::RLIMIT_CPU, SECONDS), (libc::RLIMIT_CORE, 0), (libc::RLIMIT_FSIZE, 0), (libc::RLIMIT_NOFILE, 3)] {
            told(libc::setrlimit(what, &libc::rlimit { rlim_cur: most, rlim_max: most }) == 0)?;
        }
        // the app and everything else before it
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        // nothing it was started with by mistake stays open
        told(libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) == 0)?;
        told(libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) == 0)?;
        told(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) == 0)?;
        told(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0)?;
        told(libc::syscall(libc::SYS_seccomp, 1u32 /* SECCOMP_SET_MODE_FILTER */, 0u32, &program as *const libc::sock_fprog) == 0)?;
    }
    Ok(())
}
