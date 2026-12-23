//! A sandbox for the Run tool on Linux and other unix systems (docs/design/ai.md,
//! Agent, Sandboxes): the command runs as a child of its own with nothing from
//! the app's environment, in the session's folder, with limits on processor
//! time, memory, files and processes, in a process group that is killed when
//! the time is up, and with no network: a new user and network namespace has
//! no interface, so what leaves the machine leaves through the Net tool and
//! the rules. When the namespaces cannot be made the command does not run:
//! failing open would be a sandbox in name only. (Landlock and a seccomp
//! filter for files outside the folder come with the OS parts; Seatbelt on
//! macOS and a job object on Windows are the same trait's other makers.)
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

pub struct ProcessSandbox {
    pub folder: PathBuf,
    pub seconds: u64,
    pub memory: u64,
    pub network: Network,
    /// where the command finds its programs; the app's own PATH is not the command's
    pub path: String,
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
        ProcessSandbox { folder, seconds: 5, memory: 1 << 30, network, path: std::env::var("PATH").unwrap_or_default() }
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
