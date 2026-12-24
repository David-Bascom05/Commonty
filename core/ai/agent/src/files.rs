//! Which files a command of the Run tool can touch (docs/design/ai.md, Local sessions): Landlock for
//! the paths, a seccomp filter for the system calls that would undo it. Raw system calls through
//! `libc`, no library. The rules are built before the command's process exists (nothing is allocated
//! between fork and exec) and applied in it just before exec; they stay with it and everything it
//! starts, and a command cannot lift them. A system that cannot confine files does not run the
//! command (failing open would be a sandbox in name only): see `available`.
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// <linux/landlock.h>: the access rights of a path, by the ABI that added each
const EXECUTE: u64 = 1 << 0;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const REMOVE_DIR: u64 = 1 << 4;
const REMOVE_FILE: u64 = 1 << 5;
const MAKE_CHAR: u64 = 1 << 6;
const MAKE_DIR: u64 = 1 << 7;
const MAKE_REG: u64 = 1 << 8;
const MAKE_SOCK: u64 = 1 << 9;
const MAKE_FIFO: u64 = 1 << 10;
const MAKE_BLOCK: u64 = 1 << 11;
const MAKE_SYM: u64 = 1 << 12;
const REFER: u64 = 1 << 13; // ABI 2
const TRUNCATE: u64 = 1 << 14; // ABI 3
const IOCTL_DEV: u64 = 1 << 15; // ABI 5

const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: u32 = 1;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

fn abi() -> i64 {
    // SAFETY: asking for the version only, with no attribute
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) }
}

/// Whether this system confines files: Landlock is in its kernel and on
pub fn available() -> bool {
    abi() >= 1
}

/// What a command's files are: where it may read, where it may also write what is already there
/// (the devices: /dev/null and the terminal), and where it may do anything
pub struct Paths<'a> {
    pub read: &'a [PathBuf],
    pub devices: &'a [PathBuf],
    pub write: &'a [PathBuf],
}

/// The rules, made and ready to apply in a child
pub struct Confinement {
    ruleset: i32,
    program: Vec<libc::sock_filter>,
}

impl Drop for Confinement {
    fn drop(&mut self) {
        // SAFETY: the descriptor this value made, closed once
        unsafe { libc::close(self.ruleset) };
    }
}

// the system calls a command has no use for and that would undo the rest: new namespaces and
// mounts, tracing, kernel modules and programs, keys, rebooting, io_uring (its own door to files)
const DENIED: &[libc::c_long] = &[
    libc::SYS_ptrace,
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_unshare,
    libc::SYS_setns,
    libc::SYS_kexec_load,
    libc::SYS_init_module,
    libc::SYS_finit_module,
    libc::SYS_delete_module,
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_reboot,
    libc::SYS_swapon,
    libc::SYS_swapoff,
    libc::SYS_io_uring_setup,
    libc::SYS_io_uring_enter,
    libc::SYS_io_uring_register,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
];

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xC000_00B7;

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JEQ_K: u16 = 0x15;
const BPF_RET_K: u16 = 0x06;
const RET_ALLOW: u32 = 0x7fff_0000;
const RET_KILL: u32 = 0x8000_0000;
const RET_ERRNO: u32 = 0x0005_0000;

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter { code, jt: 0, jf: 0, k }
}

/// The filter: another architecture's calls end the process, a denied call answers "not permitted",
/// the rest go through
fn filter() -> Vec<libc::sock_filter> {
    // seccomp_data: nr at 0, arch at 4
    let mut p = vec![stmt(BPF_LD_W_ABS, 4), libc::sock_filter { code: BPF_JEQ_K, jt: 1, jf: 0, k: AUDIT_ARCH }, stmt(BPF_RET_K, RET_KILL), stmt(BPF_LD_W_ABS, 0)];
    let n = DENIED.len();
    for (i, nr) in DENIED.iter().enumerate() {
        // on a match, jump to the "not permitted" answer past the others and the allow
        p.push(libc::sock_filter { code: BPF_JEQ_K, jt: (n - i) as u8, jf: 0, k: *nr as u32 });
    }
    p.push(stmt(BPF_RET_K, RET_ALLOW));
    p.push(stmt(BPF_RET_K, RET_ERRNO | libc::EPERM as u32));
    p
}

fn open_path(p: &Path) -> Option<i32> {
    let c = CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: a valid C string; O_PATH takes no access to the file itself
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    (fd >= 0).then_some(fd)
}

fn rule(ruleset: i32, path: &Path, access: u64) -> Result<(), String> {
    // a path that is not there (a system without /lib64) is no rule: it grants nothing
    let Some(fd) = open_path(path) else { return Ok(()) };
    let attr = PathBeneath { allowed_access: access, parent_fd: fd };
    // SAFETY: the attribute is as the kernel reads it, the descriptors are open
    let got = unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, RULE_PATH_BENEATH, &attr as *const PathBeneath, 0u32) };
    // SAFETY: the descriptor opened above
    unsafe { libc::close(fd) };
    if got == 0 {
        Ok(())
    } else {
        Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()))
    }
}

/// Makes the rules: every right this system knows is denied everywhere, then given back where `paths` says
pub fn confine(paths: &Paths) -> Result<Confinement, String> {
    let version = abi();
    if version < 1 {
        return Err("this system does not confine files (no Landlock)".into());
    }
    let mut all = EXECUTE | WRITE_FILE | READ_FILE | READ_DIR | REMOVE_DIR | REMOVE_FILE | MAKE_CHAR | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_BLOCK | MAKE_SYM;
    if version >= 2 {
        all |= REFER;
    }
    if version >= 3 {
        all |= TRUNCATE;
    }
    if version >= 5 {
        all |= IOCTL_DEV;
    }
    let attr = RulesetAttr { handled_access_fs: all };
    // SAFETY: the attribute is as the kernel reads it
    let ruleset = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr as *const RulesetAttr, std::mem::size_of::<RulesetAttr>(), 0u32) };
    if ruleset < 0 {
        return Err(format!("the file rules could not be made: {}", std::io::Error::last_os_error()));
    }
    let made = Confinement { ruleset: ruleset as i32, program: filter() };
    let read = EXECUTE | READ_FILE | READ_DIR;
    for p in paths.read {
        rule(made.ruleset, p, read & all)?;
    }
    for p in paths.devices {
        rule(made.ruleset, p, (read | WRITE_FILE | TRUNCATE | IOCTL_DEV) & all)?;
    }
    for p in paths.write {
        rule(made.ruleset, p, all)?;
    }
    Ok(made)
}

impl Confinement {
    /// In the child, just before exec: no new privileges, then the rules and the filter. Only
    /// system calls, and no allocation, as between fork and exec
    pub fn apply(&self) -> std::io::Result<()> {
        // SAFETY: plain system calls; the filter lives in `self` through the call
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::syscall(libc::SYS_landlock_restrict_self, self.ruleset, 0u32) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let prog = libc::sock_fprog { len: self.program.len() as u16, filter: self.program.as_ptr() as *mut libc::sock_filter };
            if libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const libc::sock_fprog) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
}
