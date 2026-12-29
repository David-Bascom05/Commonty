//! What the service may touch, set by the kernel before it reads anything
//! (Landlock): its own folder and its socket's to change, the system's
//! libraries and settings to read, and no program to start. The app's data, the
//! person's files and other programs' memory are out of its reach, though it
//! runs as the same user. It cannot be undone, and a kernel without it runs no
//! service
mod calls;

pub use calls::no_way_to_others;
use commonty_storage::kept;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const EXECUTE: u64 = 1;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
// every right of the first version: files, folders, links, sockets, devices
const FIRST: u64 = (1 << 13) - 1;
const REFER: u64 = 1 << 13;
const TRUNCATE: u64 = 1 << 14;
// abstract sockets and signals, to nobody outside
const ABSTRACT_SOCKETS: u64 = 1;
const SIGNALS: u64 = 1 << 1;

const VERSION: libc::c_ulong = 1;
const PATH_BENEATH: libc::c_int = 1;

/// read alone, where they are: libraries, names of hosts, interfaces
const SYSTEM: &[&str] = &["/usr", "/lib", "/lib64", "/etc", "/nix/store", "/sys", "/proc", "/run/systemd/resolve", "/run/NetworkManager", "/run/resolvconf", USERS, "/dev/null", "/dev/urandom", "/dev/random"];
/// where systemd says of each user whether they are signed in
const USERS: &str = "/run/systemd/users";
/// opened to be used: the networks' interfaces, and the TPM
const DEVICES: &[&str] = &["/dev/net/tun", "/dev/tpmrm0"];

#[repr(C)]
struct Ruleset {
    files: u64,
    ports: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct Beneath {
    allowed: u64,
    parent: libc::c_int,
}

fn made(r: libc::c_long) -> io::Result<libc::c_long> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

/// Whether this kernel has them
pub fn offered() -> bool {
    // SAFETY: asks for the version alone, with no attributes
    calls::offered() && unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<Ruleset>(), 0usize, VERSION) > 0 }
}

/// A program so started gets its standard input and output and nothing else
/// this one has open: not the TPM, nor a file. At the start, since what the
/// program opens for itself then stays (an AppImage's mount hangs on it)
pub fn hands_nothing_on(c: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::unix::process::CommandExt;
    let closed = || {
        // SAFETY: no pointers; nothing is closed here, only not handed on
        made(unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC) }).map(|_| ())
    };
    // SAFETY: between the fork and the start it makes that one call to the kernel
    unsafe { c.pre_exec(closed) }
}

/// This thread from now on, and every thread and program it starts: called
/// before there is another. `own`: the folders it may change
pub fn only(own: &[&Path]) -> io::Result<()> {
    // SAFETY: asks for the version alone, with no attributes
    let version = made(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<Ruleset>(), 0usize, VERSION) })?;
    let files = FIRST | if version >= 2 { REFER } else { 0 } | if version >= 3 { TRUNCATE } else { 0 };
    let rules = Ruleset { files, ports: 0, scoped: if version >= 6 { ABSTRACT_SOCKETS | SIGNALS } else { 0 } };
    // an older kernel refuses the fields it does not know
    let size: usize = if version >= 6 { 24 } else if version >= 4 { 16 } else { 8 };
    // SAFETY: `rules` holds at least `size` bytes, and outlives the call
    let set = made(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &rules, size, 0) })?;
    // SAFETY: a descriptor the kernel just gave, nobody else's
    let set = unsafe { OwnedFd::from_raw_fd(set as i32) };
    for p in own {
        allow(&set, p, files & !EXECUTE)?;
    }
    for p in SYSTEM {
        there(allow(&set, Path::new(p), READ_FILE | READ_DIR))?;
    }
    for p in DEVICES {
        there(allow(&set, Path::new(p), READ_FILE | WRITE_FILE))?;
    }
    // SAFETY: no pointers; asked for by Landlock, so that nothing it starts
    // gains rights
    made(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }.into())?;
    // SAFETY: a ruleset's descriptor, and no flags
    made(unsafe { libc::syscall(libc::SYS_landlock_restrict_self, set.as_raw_fd(), 0) })?;
    Ok(())
}

/// The system's own folders in `/`. Any other there may be a disk of the
/// person's (`/data`), or show their home again (`/sysroot`), and stays shut
const ROOT: &[&str] = &["bin", "dev", "etc", "gnu", "lib", "lib32", "lib64", "libx32", "nix/store", "opt", "proc", "run", "sbin", "snap", "sys", "tmp", "usr", "var"];
/// where other disks are, and other people's computers and phones
const DISKS: &[&str] = &["/mnt", "/media", "/srv", "/run/media"];

// all under `at` (or only what is named) but `shut`, and what holds one of
// `homes`: that is out as a whole. By their real names, since a rule is of the folder a link leads to
fn beside(at: &Path, only: Option<&[&str]>, shut: &[PathBuf], homes: &[PathBuf], out: &mut Vec<PathBuf>) -> io::Result<()> {
    let all = match only {
        Some(o) => o.iter().map(|n| at.join(n)).collect(),
        None => std::fs::read_dir(at)?.map(|d| Ok(d?.path())).collect::<io::Result<Vec<_>>>()?,
    };
    for d in all {
        let Ok(real) = std::fs::canonicalize(d) else { continue };
        if shut.iter().any(|s| real.starts_with(s)) || homes.iter().any(|h| h.starts_with(&real)) {
            continue;
        }
        if real != at && shut.iter().any(|s| s.starts_with(&real)) {
            beside(&real, None, shut, homes, out)?;
        } else {
            out.push(real);
        }
    }
    Ok(())
}

/// For a window that shows a stranger's page: it runs the system's programs
/// and shows itself, and reads nothing of the person's, on no disk. `needs`: what of
/// theirs it cannot do without
pub fn not_the_persons(needs: &[&Path]) -> io::Result<()> {
    // SAFETY: asks for the version alone, with no attributes
    let version = made(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<Ruleset>(), 0usize, VERSION) })?;
    let files = FIRST | if version >= 2 { REFER } else { 0 } | if version >= 3 { TRUNCATE } else { 0 };
    let rules = Ruleset { files, ports: 0, scoped: 0 };
    // SAFETY: `rules` holds these bytes, and outlives the call
    let set = made(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &rules, 8usize, 0) })?;
    // SAFETY: a descriptor the kernel just gave, nobody else's
    let set = unsafe { OwnedFd::from_raw_fd(set as i32) };
    let home = std::env::var_os("HOME").and_then(|h| std::fs::canonicalize(h).ok());
    let homes: Vec<_> = ["/home", "/root", "/var/home"].map(PathBuf::from).into_iter().chain(home).collect();
    // and what the desktop shows as folders of theirs: a phone, a share, a file handed to another app
    let shown = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).and_then(|d| std::fs::canonicalize(d).ok()).into_iter().flat_map(|d| [d.join("gvfs"), d.join("doc")]);
    let shut: Vec<_> = DISKS.iter().map(PathBuf::from).chain(shown).collect();
    let mut open = vec![];
    beside(Path::new("/"), Some(ROOT), &shut, &homes, &mut open)?;
    for d in open {
        there(allow(&set, &d, files))?;
    }
    for p in needs {
        there(allow(&set, p, READ_FILE | READ_DIR | EXECUTE))?;
    }
    // SAFETY: no pointers; asked for by Landlock
    made(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }.into())?;
    // SAFETY: a ruleset's descriptor, and no flags
    made(unsafe { libc::syscall(libc::SYS_landlock_restrict_self, set.as_raw_fd(), 0) })?;
    Ok(())
}

/// Whether the person signed out of the computer. Their systemd ends the
/// service then, but not where it is told to linger after a sign-out. Not
/// known is no: nothing of this is there without systemd
pub fn signed_out() -> bool {
    // SAFETY: asks for this process's user, no pointers
    let me = unsafe { libc::geteuid() };
    let says = kept::read(&Path::new(USERS).join(me.to_string()));
    matches!(says, Ok(Some(b)) if gone(&String::from_utf8_lossy(&b)))
}

fn gone(says: &str) -> bool {
    says.lines().any(|l| matches!(l, "STATE=lingering" | "STATE=closing"))
}

// one the system does not have needs no rule
fn there(r: io::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied) => Ok(()),
        r => r,
    }
}

fn allow(set: &OwnedFd, path: &Path, rights: u64) -> io::Result<()> {
    let p = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a path that ends in zero; the descriptor is checked below
    let fd = unsafe { libc::open(p.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    let fd = made(fd.into())? as i32;
    // SAFETY: just opened, nobody else's
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let folder = std::fs::metadata(path)?.is_dir();
    // a file has no rights of a folder's
    let rights = if folder { rights } else { rights & (READ_FILE | WRITE_FILE | TRUNCATE) };
    let rule = Beneath { allowed: rights, parent: fd.as_raw_fd() };
    // SAFETY: `rule` is what this kind of rule is, and outlives the call
    made(unsafe { libc::syscall(libc::SYS_landlock_add_rule, set.as_raw_fd(), PATH_BENEATH, &rule, 0) })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strangers_page_has_no_disk_and_no_home() {
        let t = std::env::temp_dir().join(format!("beside-{}", std::process::id()));
        for d in ["usr", "mnt/disk", "run/media/ann/stick", "run/user/1000/gvfs/share", "run/user/1000/wayland", "run/dbus", "home/ann", "data/ann", "disk/films", "nix/store/a", "nix/var/nix"] {
            std::fs::create_dir_all(t.join(d)).unwrap();
        }
        std::os::unix::fs::symlink(t.join("mnt"), t.join("disks")).unwrap();
        let t = std::fs::canonicalize(t).unwrap();
        let of = |all: &[&str]| all.iter().map(|d| t.join(d)).collect::<Vec<_>>();
        let open = |t: &Path, shut: &[PathBuf], homes: &[PathBuf]| {
            let mut open = vec![];
            beside(t, Some(ROOT), shut, homes, &mut open).map(|_| open)
        };
        let mut open = open(&t, &of(&["mnt", "media", "run/media", "run/user/1000/gvfs"]), &of(&["home", "data/ann"])).unwrap();
        open.sort();
        std::fs::remove_dir_all(&t).unwrap();
        assert_eq!(open, of(&["nix/store", "run/dbus", "run/user/1000/wayland", "usr"]));
    }

    #[test]
    fn only_a_user_with_no_session_left_is_signed_out() {
        for (says, out) in [("NAME=ann\nSTATE=lingering\nSTOPPING=no\n", true), ("STATE=closing\n", true), ("STATE=active\n", false), ("STATE=online\n", false), ("STATE=opening\n", false), ("", false)] {
            assert_eq!(gone(says), out, "{says}");
        }
    }
}
