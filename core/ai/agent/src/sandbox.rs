//! A sandbox for the Run tool on Linux and other unix systems (docs/design/ai.md,
//! Agent, Sandboxes): the command runs as a child of its own with nothing from
//! the app's environment, in the session's folder, with limits on processor
//! time, memory, files and processes, in a process group that is killed when
//! the time is up, and with no network: a new user and network namespace has
//! no interface, so what leaves the machine leaves through the Net tool and
//! the rules. When the namespaces cannot be made the command does not run:
//! failing open would be a sandbox in name only. Files are confined the same
//! way (`files`: Landlock and a seccomp filter): the command reads the system
//! and the programs' folders, writes the session's folder and a private
//! temporary folder, and nothing else. (Seatbelt on macOS and a job object on
//! Windows are the same trait's other makers.)
use crate::files;
use crate::runtool::{Outcome, Sandbox, MAX_OUTPUT};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    /// no interface at all; the command is refused if that cannot be arranged
    Cut,
    /// the host's network: only for a host that cannot make namespaces, said aloud by whoever chooses it
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Files {
    /// the command reads the system and writes its folder and a private temporary one, and
    /// nothing else; it is refused if that cannot be arranged
    Confined,
    /// every file of the member's: only for a host that cannot confine, said aloud by whoever chooses it
    Open,
}

pub struct ProcessSandbox {
    pub folder: PathBuf,
    pub seconds: u64,
    pub memory: u64,
    pub network: Network,
    pub files: Files,
    /// where the command finds its programs; the app's own PATH is not the command's
    pub path: String,
}

/// A folder of the command's own for its temporary files: made new, private, and gone with the call
struct PrivateTemp(PathBuf);

impl PrivateTemp {
    fn new() -> Result<PrivateTemp, String> {
        use std::os::unix::fs::DirBuilderExt;
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("commonty-run-{}-{n}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&p).map_err(|e| format!("the sandbox could not be made, so the command did not run: {e}"))?;
        Ok(PrivateTemp(p))
    }
}

impl Drop for PrivateTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl ProcessSandbox {
    /// What a command reads besides its folder: the system's programs, libraries and settings, and the
    /// folders its PATH names
    fn readable(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/opt", "/nix", "/proc", "/run/current-system"].iter().map(PathBuf::from).collect();
        v.extend(self.path.split(':').filter(|p| p.starts_with('/')).map(PathBuf::from));
        v
    }
}

/// Whether this system lets an unprivileged process make a user and network namespace
pub fn can_cut_network() -> bool {
    // in a child, so the test does not change this process
    let mut c = Command::new("/bin/sh");
    c.arg("-c").arg(":");
    // SAFETY: only async-signal-safe calls between fork and exec
    unsafe {
        c.pre_exec(|| if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) });
    }
    c.status().map(|s| s.success()).unwrap_or(false)
}

fn limit(resource: libc::__rlimit_resource_t, value: u64) -> std::io::Result<()> {
    let l = libc::rlimit { rlim_cur: value as libc::rlim_t, rlim_max: value as libc::rlim_t };
    // SAFETY: setrlimit on this process with a valid struct
    if unsafe { libc::setrlimit(resource, &l) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// What a pipe says, up to the bound: the rest is read and dropped, so the command never blocks on a full pipe
fn drain(mut r: impl Read) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        if out.len() <= MAX_OUTPUT {
            out.extend_from_slice(&buf[..n]);
        }
    }
    out
}

impl Sandbox for ProcessSandbox {
    fn exec(&mut self, command: &str) -> Result<Outcome, String> {
        let (seconds, memory, cut) = (self.seconds, self.memory, self.network == Network::Cut);
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(command).current_dir(&self.folder).env_clear().env("PATH", &self.path).env("HOME", &self.folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // the rules are made here, before the child: it only applies them
        let temp = (self.files == Files::Confined).then(PrivateTemp::new).transpose()?;
        let confinement = match &temp {
            Some(t) => {
                c.env("TMPDIR", &t.0);
                Some(files::confine(&files::Paths { read: &self.readable(), devices: &[PathBuf::from("/dev")], write: &[self.folder.clone(), t.0.clone()] }).map_err(|e| format!("the sandbox could not be made, so the command did not run: {e}"))?)
            }
            None => None,
        };
        // SAFETY: only async-signal-safe calls (setsid, unshare, setrlimit) between fork and exec
        unsafe {
            c.pre_exec(move || {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if cut && libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                limit(libc::RLIMIT_CORE, 0)?;
                limit(libc::RLIMIT_CPU, seconds)?;
                limit(libc::RLIMIT_AS, memory)?;
                limit(libc::RLIMIT_NOFILE, 256)?;
                limit(libc::RLIMIT_FSIZE, 256 << 20)?;
                // last: nothing after the rules needs a file
                if let Some(rules) = &confinement {
                    rules.apply()?;
                }
                Ok(())
            });
        }
        let mut child = c.spawn().map_err(|e| format!("the sandbox could not be made, so the command did not run: {e}"))?;
        let pgid = child.id() as libc::pid_t;
        let (stdout, stderr) = (child.stdout.take().ok_or("no output")?, child.stderr.take().ok_or("no output")?);
        let started = Instant::now();
        let seconds = self.seconds;
        // the readers end with this call (a scope), the command with its group
        let (status, timed_out, out, err) = std::thread::scope(|sc| {
            let out = sc.spawn(|| drain(stdout));
            let err = sc.spawn(|| drain(stderr));
            let mut timed_out = false;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break Ok(s),
                    Ok(None) if started.elapsed() > Duration::from_secs(seconds) => {
                        timed_out = true;
                        // SAFETY: killing the group the child made for itself
                        unsafe { libc::killpg(pgid, libc::SIGKILL) };
                        break child.wait().map_err(|e| e.to_string());
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => break Err(e.to_string()),
                }
            };
            // anything it left running in its group goes too, which also ends the pipes
            // SAFETY: as above
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
            (status, timed_out, out.join().unwrap_or_default(), err.join().unwrap_or_default())
        });
        let status = status?;
        let mut output = String::from_utf8_lossy(&out).into_owned();
        let e = String::from_utf8_lossy(&err).into_owned();
        if !e.is_empty() {
            output.push_str(&e);
        }
        if timed_out {
            output.push_str("\n[stopped: out of time]");
        }
        Ok(Outcome { code: status.code().unwrap_or(-1), output })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("commonty-sbx-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn sbx(folder: PathBuf, network: Network) -> ProcessSandbox {
        // the programs of the machine running the test (a build sandbox has them elsewhere than /usr/bin)
        ProcessSandbox { folder, seconds: 5, memory: 1 << 30, network, files: Files::Open, path: std::env::var("PATH").unwrap_or_default() }
    }

    #[test]
    fn the_command_runs_in_the_folder_with_nothing_of_the_apps_environment() {
        std::env::set_var("COMMONTY_TEST_SECRET", "hunter2");
        let d = dir("env");
        let mut s = sbx(d.clone(), Network::Left);
        let o = s.exec("pwd; echo \"[$COMMONTY_TEST_SECRET]\"; echo ok > made.txt").unwrap();
        assert_eq!(o.code, 0);
        assert!(o.output.contains(d.canonicalize().unwrap().to_str().unwrap()) || o.output.contains(d.to_str().unwrap()), "{}", o.output);
        assert!(o.output.contains("[]"), "{}", o.output);
        assert!(d.join("made.txt").exists());
    }

    #[test]
    fn a_command_that_runs_too_long_is_killed_with_what_it_started() {
        let d = dir("time");
        let mut s = ProcessSandbox { seconds: 1, ..sbx(d.clone(), Network::Left) };
        let t = Instant::now();
        let o = s.exec("sleep 30 & sleep 30").unwrap();
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(o.output.contains("out of time"), "{}", o.output);
    }

    #[test]
    fn output_is_bounded_and_the_command_is_not_stuck_on_it() {
        let d = dir("out");
        let mut s = sbx(d, Network::Left);
        let o = s.exec("head -c 5000000 /dev/zero | tr '\\0' x").unwrap();
        assert_eq!(o.code, 0);
        assert!(o.output.len() <= MAX_OUTPUT + 8192 + 1, "{}", o.output.len());
    }

    // docs/design/ai.md, Local sessions: the command reads the system, writes its folder and a private
    // temporary one, and no other file of the member's is read or made; where the system cannot confine
    // files the command does not run
    #[test]
    fn a_confined_command_touches_only_its_folder_and_its_own_temporary_one() {
        let base = dir("files");
        let (work, outside) = (base.join("work"), base.join("outside"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), "the member's secret").unwrap();
        let mut s = ProcessSandbox { files: Files::Confined, ..sbx(work.clone(), Network::Left) };
        let cmd = format!("cat {o}/secret 2>&1; echo mine > {o}/made 2>&1; echo ok > made.txt; echo temp > \"$TMPDIR/t\" && cat \"$TMPDIR/t\"; ls /usr | head -1; echo gone > /dev/null; ls {b} 2>&1", o = outside.display(), b = base.display());
        match s.exec(&cmd) {
            Ok(o) => {
                assert!(!o.output.contains("the member's secret"), "{}", o.output);
                assert!(o.output.contains("Permission denied"), "{}", o.output);
                assert!(!outside.join("made").exists(), "a file was made outside the folder");
                assert!(work.join("made.txt").exists(), "{}", o.output);
                assert!(o.output.contains("temp"), "its own temporary folder is writable: {}", o.output);
                assert!(o.output.contains("bin"), "the system is readable: {}", o.output);
            }
            Err(e) => {
                assert!(!files::available(), "{e}");
                assert!(e.contains("did not run"), "{e}");
            }
        }
        // the private folder is gone with the call
        assert!(!std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&format!("commonty-run-{}-", std::process::id()))));
        // and the app itself is not confined by it
        assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "the member's secret");
    }

    #[test]
    fn an_open_command_reads_where_a_confined_one_cannot() {
        let base = dir("open");
        let (work, outside) = (base.join("work"), base.join("outside"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), "visible").unwrap();
        let mut s = sbx(work, Network::Left);
        assert!(s.exec(&format!("cat {}/secret", outside.display())).unwrap().output.contains("visible"));
    }

    // the filter refuses, with "not permitted", what would undo the file rules (a tracer, a mount, a new
    // namespace): proved from inside a child that has the rules, before it execs
    #[test]
    fn the_filter_refuses_the_calls_that_would_undo_the_rules_and_lets_the_rest_through() {
        if !files::available() {
            return;
        }
        let read: Vec<PathBuf> = ["/usr", "/bin", "/lib", "/lib64", "/etc"].iter().map(PathBuf::from).collect();
        let rules = files::confine(&files::Paths { read: &read, devices: &[], write: &[] }).unwrap();
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg("exit 0");
        // SAFETY: system calls only between fork and exec (an error is made only on the way to failing)
        unsafe {
            c.pre_exec(move || {
                rules.apply()?;
                for call in [libc::SYS_ptrace, libc::SYS_unshare, libc::SYS_mount] {
                    let got = libc::syscall(call, 0, 0, 0, 0);
                    if got != -1 || *libc::__errno_location() != libc::EPERM {
                        return Err(std::io::Error::from_raw_os_error(libc::EINVAL));
                    }
                }
                // an ordinary call still works
                if libc::getpid() <= 0 {
                    return Err(std::io::Error::from_raw_os_error(libc::EINVAL));
                }
                Ok(())
            });
        }
        let status = c.status().expect("the filter refused a call it should, or let one through that it should not");
        assert!(status.success());
    }

    #[test]
    fn with_the_network_cut_nothing_can_reach_out_or_the_command_does_not_run() {
        let d = dir("net");
        let mut s = sbx(d, Network::Cut);
        // /proc/net/dev lists the interfaces of the network namespace the reader is in
        match s.exec("tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' '") {
            // namespaces made: the loopback alone, no way out
            Ok(o) => assert_eq!(o.output.trim(), "lo", "{}", o.output),
            // not made: the command was refused, never run open
            Err(e) => assert!(e.contains("did not run"), "{e}"),
        }
        // and the two agree with what this system says it can do
        assert_eq!(can_cut_network(), s.exec("true").is_ok());
    }
}
