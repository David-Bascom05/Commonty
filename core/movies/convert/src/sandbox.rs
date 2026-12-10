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
