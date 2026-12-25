//! Which program is asking (docs/design/agent.md, Who is asking): read from
//! the kernel, never from what the command says. The caller and its parents
//! in turn; git's plumbing and shells are passed over, so a terminal or an
//! editor is asked once, not each git it starts
use serde::Serialize;
use std::path::{Path, PathBuf};

/// One process, as the system tells it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    /// when it started, in the system's own units: a reused pid is another
    pub start: u64,
    pub exe: PathBuf,
    /// runs as this user
    pub mine: bool,
}

/// Text from a file name made safe to show
pub fn shown(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || crate::proto::hidden(c) { '?' } else { c }).collect()
}

/// A program as approvals know it: its file and that file's bytes (SHA-256),
/// so the same program run again is the same program, and another file, or
/// other bytes at the same path, is another. An interpreter, or a file whose
/// bytes cannot be read from the kernel's own handle on it, is its process
/// instead (see [`remembered`])
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Program {
    pub path: PathBuf,
    /// the executable's SHA-256, hex, read from the file the process runs;
    /// empty for a program known by its process
    pub digest: String,
    /// Some: this process alone, not every run of the file
    pub process: Option<Process>,
}

/// One process: a reused pid is another
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Process {
    pub pid: u32,
    pub start: u64,
}

impl Program {
    /// Its path as a question shows it: characters that would make it show
    /// otherwise than it is, and control characters, as `?`
    pub fn shown_path(&self) -> String {
        shown(&self.path.to_string_lossy())
    }

    /// What the question calls it: the file's name, without `.exe`
    pub fn name(&self) -> String {
        shown(&self.raw_name())
    }

    fn raw_name(&self) -> String {
        let n = last_part(&self.path);
        let n = n.strip_suffix(" (deleted)").unwrap_or(&n).to_string();
        match n.to_ascii_lowercase().strip_suffix(".exe") {
            Some(_) => n[..n.len() - 4].to_string(),
            None => n,
        }
    }

    /// Installed where programs are installed: system folders, Nix's
    /// store, Program Files. A file anywhere else may have named itself
    /// after another program, so its question says where it is
    pub fn installed(&self) -> bool {
        installed(&self.path)
    }

    /// The program as a question names it: its name, and where it is when
    /// that is not where programs are installed
    pub fn label(&self) -> String {
        if self.installed() {
            self.name()
        } else {
            let p = self.shown_path();
            let dir = p.rsplit_once(['/', '\\']).map(|(d, _)| d.to_string()).unwrap_or(p.clone());
            format!("{} (from {dir})", self.name())
        }
    }

    /// Whether it is a browser started with extensions, a profile or a
    /// debugger's door of its own (`browser`), as programs start one
    pub fn brings_its_own(&self) -> bool {
        self.digest.split_once(STARTED).is_some_and(|(_, h)| h.starts_with(CARRIES))
    }

    /// Whether `other` is this very browser, started otherwise
    pub fn started_otherwise(&self, other: &Program) -> bool {
        fn bytes(p: &Program) -> &str {
            p.digest.split(STARTED).next().unwrap_or_default()
        }
        self.path == other.path && !bytes(self).is_empty() && bytes(self) == bytes(other) && self.digest != other.digest
    }

    /// Whether `other` is this program after an update, or before one: at
    /// the same place, started alike, with other bytes
    pub fn updated(&self, other: &Program) -> bool {
        fn how(p: &Program) -> Option<&str> {
            p.digest.split_once(STARTED).map(|(_, h)| h)
        }
        self.process.is_none() && other.process.is_none() && self.path == other.path && self.digest != other.digest && how(self) == how(other)
    }

    /// Developer settings' name for it: its path and bytes (or process), hashed
    pub fn key(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(self.path.to_string_lossy().as_bytes());
        h.update([0]);
        h.update(self.digest.as_bytes());
        if let Some(p) = self.process {
            h.update(format!("\0{}-{}", p.pid, p.start).as_bytes());
        }
        h.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Installed where programs are installed: system folders, Nix's store,
/// Program Files, and not writable by this user
pub fn installed(path: &Path) -> bool {
    let Some(c) = canon(path) else { return false };
    let roots: Vec<PathBuf> = if cfg!(windows) {
        let mut r = Vec::new();
        for v in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Some(d) = std::env::var_os(v) {
                r.push(PathBuf::from(d));
            }
        }
        if let Some(w) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            r.push(w.join("System32"));
            r.push(w.join("SysWOW64"));
        }
        r
    } else {
        ["/usr", "/bin", "/sbin", "/opt", "/nix/store", "/snap", "/Applications", "/System", "/Library", "/run/current-system"]
            .iter()
            .map(PathBuf::from)
            .collect()
    };
    roots.iter().filter_map(|r| canon(r)).any(|r| c.starts_with(&r)) && !writable(&c)
}

// the file's name, by either system's separator: a path read on one system
// is never another's, but the rules are tested on every one
fn last_part(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    s.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

fn base(p: &Proc) -> String {
    let n = last_part(&p.exe).to_ascii_lowercase();
    let n = n.strip_suffix(" (deleted)").unwrap_or(&n).to_string();
    n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
}

// the names git's plumbing, Commonty's commands, shells and launchers go by
fn plumbing_name(n: &str) -> bool {
    launcher(n) || matches!(n, "commonty" | "commonty-cli" | "conhost" | "openconsole")
}

// git, shells and launchers: each runs whatever it is told (a script, an
// alias, a command line), so allowing the file would allow all of it. By
// name as installed too: `bash5.2`, `ksh93`, `busybox.static`, `mksh-static`
fn launcher(name: &str) -> bool {
    let n = name.strip_suffix(".static").or_else(|| name.strip_suffix("-static")).unwrap_or(name);
    let n = n.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    n == "git"
        || name.starts_with("git-")
        || ["busybox", "toybox", "ksh", "mksh", "bash", "zsh", "dash", "fish", "tcsh", "pwsh", "powershell"].iter().any(|p| n.starts_with(p))
        || matches!(
            n,
            "busybox"
                | "toybox"
                | "sh"
                | "bash"
                | "dash"
                | "zsh"
                | "fish"
                | "ksh"
                | "mksh"
                | "tcsh"
                | "csh"
                | "nu"
                | "xonsh"
                | "env"
                | "xargs"
                | "nohup"
                | "setsid"
                | "cmd"
                | "powershell"
                | "pwsh"
        )
}

/// Where the real plumbing is installed. A name alone proves nothing: a
/// program anywhere can call itself `git` or `bash`; only a file at one of
/// these places, by its canonical path, is passed over
#[derive(Debug, Default, Clone)]
pub struct Known {
    files: std::collections::BTreeSet<PathBuf>,
    dirs: std::collections::BTreeSet<PathBuf>,
    // trusted though this user can write them (tests' own builds)
    trusted: std::collections::BTreeSet<PathBuf>,
    // the app's own commands, byte for byte: the copies it put on PATH are
    // in the user's own folder, and count only while they are these bytes
    ours: Vec<Vec<u8>>,
}

/// Whether this user can change the file or any folder above it: then it
/// can be anything, whatever it is named. Windows: its install folders are
/// held by their paths (`installed`), which only administrators can write
#[cfg(unix)]
pub fn writable(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    // fail closed: root can write anything, and so can whoever can write
    // any folder on the way, sticky or not (a hard link to another's file
    // in /tmp is still the user's to place)
    if unsafe { libc::geteuid() } == 0 {
        return true;
    }
    let mut cur = Some(p);
    while let Some(c) = cur {
        let Ok(z) = std::ffi::CString::new(c.as_os_str().as_bytes()) else { return true };
        if unsafe { libc::access(z.as_ptr(), libc::W_OK) } == 0 {
            return true;
        }
        cur = c.parent();
    }
    false
}

#[cfg(not(unix))]
pub fn writable(_p: &Path) -> bool {
    false
}

fn canon(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok()
}

impl Known {
    pub fn new(files: impl IntoIterator<Item = PathBuf>, dirs: impl IntoIterator<Item = PathBuf>) -> Known {
        Known {
            files: files.into_iter().filter_map(|f| canon(&f)).collect(),
            dirs: dirs.into_iter().filter_map(|d| canon(&d)).collect(),
            trusted: Default::default(),
            ours: Vec::new(),
        }
    }

    /// This system's: each plumbing name found on PATH and in the usual
    /// install folders, the shells /etc/shells lists, git's own exec-path,
    /// and Commonty's commands where the app put them
    pub fn system() -> Known {
        let names = [
            "git", "git-lfs", "git-remote-commonty", "git-lfs-commonty", "commonty", "commonty-cli", "sh", "bash",
            "dash", "zsh", "fish", "ksh", "mksh", "tcsh", "csh", "nu", "xonsh", "env", "xargs", "nohup", "setsid",
            "cmd", "powershell", "pwsh", "conhost", "OpenConsole",
        ];
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        if cfg!(windows) {
            for v in ["ProgramFiles", "ProgramW6432", "SystemRoot", "LOCALAPPDATA"] {
                if let Some(b) = std::env::var_os(v).map(PathBuf::from) {
                    for sub in [
                        "Git\\cmd", "Git\\bin", "Git\\usr\\bin", "Git\\mingw64\\bin", "Programs\\Git\\cmd",
                        "Programs\\Git\\bin", "Programs\\Git\\usr\\bin", "PowerShell\\7", "System32",
                        "System32\\WindowsPowerShell\\v1.0",
                    ] {
                        dirs.push(b.join(sub));
                    }
                }
            }
        } else {
            for d in [
                "/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/run/current-system/sw/bin",
                "/nix/var/nix/profiles/default/bin", "/snap/bin",
            ] {
                dirs.push(PathBuf::from(d));
            }
            if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
                dirs.push(h.join(".nix-profile/bin"));
            }
        }
        if let Ok(b) = crate::install::bin_dir() {
            dirs.push(b);
        }
        if let Some(b) = crate::install::source_dir() {
            dirs.push(b);
        }
        let ext = if cfg!(windows) { ".exe" } else { "" };
        let mut files: Vec<PathBuf> = Vec::new();
        for d in &dirs {
            for n in names {
                files.push(d.join(format!("{n}{ext}")));
            }
        }
        if let Ok(t) = std::fs::read_to_string("/etc/shells") {
            files.extend(t.lines().filter(|l| l.starts_with('/')).map(PathBuf::from));
        }
        // git's helpers: everything in its own exec-path
        let mut exec = Vec::new();
        let git = files.iter().find(|f| f.file_stem().is_some_and(|s| s == "git") && f.is_file()).cloned();
        if let Some(g) = git {
            if let Ok(o) = std::process::Command::new(&g).arg("--exec-path").output() {
                if o.status.success() {
                    exec.push(PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
                }
            }
        }
        let mut k = Known::new(files, exec);
        if let Some(src) = crate::install::source_dir() {
            for (f, _) in crate::install::COMMANDS {
                if let Ok(b) = std::fs::read(src.join(format!("{f}{ext}"))) {
                    k.ours.push(b);
                }
            }
        }
        k
    }

    /// Plumbing: its name says so and it is the file installed there
    pub fn plumbing(&self, p: &Proc) -> bool {
        if !plumbing_name(&base(p)) {
            return false;
        }
        let Some(c) = canon(&p.exe) else { return false };
        let listed = self.files.contains(&c) || c.parent().is_some_and(|d| self.dirs.contains(d));
        listed && (self.trusted.contains(&c) || !writable(&c) || self.is_ours(&c))
    }

    fn is_ours(&self, c: &Path) -> bool {
        let Ok(m) = std::fs::metadata(c) else { return false };
        let candidates: Vec<&Vec<u8>> = self.ours.iter().filter(|b| b.len() as u64 == m.len()).collect();
        if candidates.is_empty() {
            return false;
        }
        std::fs::read(c).is_ok_and(|b| candidates.iter().any(|o| **o == b))
    }
}

static KNOWN: std::sync::OnceLock<Known> = std::sync::OnceLock::new();

/// This system's plumbing, read once
pub fn known() -> &'static Known {
    KNOWN.get_or_init(Known::system)
}

/// Tests only: the system's plumbing and the commands of a test build's
/// own folders, set before the first connection. False once read
pub fn init_known(k: Known) -> bool {
    KNOWN.set(k).is_ok()
}

impl Known {
    /// These files too, each where it is
    /// These files too, each where it is, trusted though writable
    pub fn with(mut self, files: impl IntoIterator<Item = PathBuf>) -> Known {
        let c: Vec<PathBuf> = files.into_iter().filter_map(|f| canon(&f)).collect();
        self.files.extend(c.iter().cloned());
        self.trusted.extend(c);
        self
    }
}

/// The system or the session itself: never the program, since allowing it
/// would allow everything the session starts
fn root(p: &Proc) -> bool {
    p.pid <= 1
        || !p.mine
        || p.exe.as_os_str().is_empty()
        || matches!(
            base(p).as_str(),
            "systemd" | "init" | "launchd" | "explorer" | "services" | "wininit" | "winlogon" | "svchost" | "userinit"
        )
}

/// The program in a chain of processes, the caller first and each next one
/// the parent of the one before: the first that is not plumbing, or, where
/// the walk reaches the system first, the highest plumbing it passed
pub fn choose(chain: &[Proc], plumbing: &dyn Fn(&Proc) -> bool) -> Option<usize> {
    let mut last = None;
    for (i, p) in chain.iter().enumerate() {
        if root(p) {
            return last;
        }
        if !plumbing(p) {
            return Some(i);
        }
        last = Some(i);
    }
    last
}

/// The caller's chain, read from the system: at most 64 deep, each parent
/// older than its child (a parent that ended and whose pid was reused is
/// not a parent)
pub fn chain(pid: u32) -> Vec<Proc> {
    let mut out: Vec<Proc> = Vec::new();
    let mut next = Some(pid);
    while let Some(p) = next {
        if out.len() >= 64 || out.iter().any(|q| q.pid == p) {
            break;
        }
        let Some(proc_) = read(p) else { break };
        if let Some(child) = out.last() {
            if proc_.start > child.start {
                break;
            }
        }
        next = (proc_.ppid != 0 && proc_.ppid != proc_.pid).then_some(proc_.ppid);
        out.push(proc_);
    }
    out
}

// the browsers the extension is made for, by the file each runs as
const BROWSERS: &[&str] = &[
    "chrome", "google chrome", "chromium", "chromium-browser", "msedge", "microsoft edge", "microsoft-edge", "brave", "brave browser", "brave-browser",
];

/// Where a chain is our own command started by a browser itself: the
/// browser. Stricter than `choose`, which looks past shells and launchers: a
/// script that a browser starts, another extension's host, is not the browser
fn browser_in(chain: &[Proc], ours: &dyn Fn(&Proc) -> bool) -> Option<usize> {
    let (host, parent) = (chain.first()?, chain.get(1)?);
    (matches!(base(host).as_str(), "commonty" | "commonty-cli") && ours(host) && !root(parent) && BROWSERS.contains(&base(parent).as_str())).then_some(1)
}

/// The browser that started this caller as its extension's host
/// (docs/design/extension.md, Safety), or None
pub fn browser(pid: u32) -> Option<Program> {
    let c = chain(pid);
    let k = known();
    let b = &c[browser_in(&c, &|p| k.plumbing(p))?];
    let mut program = identity(b)?;
    if program.process.is_some() {
        return Some(program);
    }
    match started(b.pid) {
        Some(how) => {
            // the same process still: not a pid reused meanwhile
            read(b.pid).filter(|q| q.start == b.start && q.exe == b.exe)?;
            if !how.is_empty() {
                program.digest = format!("{}{STARTED}{}{}", program.digest, if carries(&how) { CARRIES } else { "" }, short(&how));
            }
            Some(program)
        }
        // the system will not say how: this run alone
        None => Some(Program { digest: String::new(), process: Some(Process { pid: b.pid, start: b.start }), ..program }),
    }
}

// between a browser's bytes and how it was started, in its digest
const STARTED: char = ':';
// and before the latter, for one that brings its own (`carries`)
const CARRIES: &str = "own-";

fn short(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

// switches that say where a browser's window goes or what it opens, and
// nothing of whose extensions and which profile run in it
const ORDINARY: &[&str] = &[
    "incognito", "profile-directory", "no-startup-window", "restart", "origin-trial-disabled-features", "new-window", "new-tab", "restore-last-session", "app", "app-id", "class", "window-size", "window-position", "start-maximized",
    "ozone-platform", "ozone-platform-hint", "force-device-scale-factor", "lang", "password-store", "flag-switches-begin", "flag-switches-end",
];
// what in a program's surroundings puts other code or another profile in it
const SURROUNDINGS: &[&str] = &["HOME", "XDG_CONFIG_HOME", "CHROME_CONFIG_HOME", "CHROME_USER_DATA_DIR", "LD_PRELOAD", "LD_AUDIT", "LD_LIBRARY_PATH"];
// what nobody's packaging of a browser adds: extensions, a profile or a
// debugger's door of its own, or code put into it
const OWN: &[&str] = &["load-extension", "disable-extensions-except", "user-data-dir", "remote-debugging-port", "remote-debugging-pipe", "remote-debugging-address"];

/// Whether what `unusual` says holds something no packaging adds
fn carries(how: &str) -> bool {
    how.split('\0').any(|a| {
        let name = a.trim_start_matches('-').split('=').next().unwrap_or_default();
        if a.starts_with('-') { OWN.contains(&name) } else { matches!(name, "HOME" | "LD_PRELOAD" | "LD_AUDIT") }
    })
}

/// How a browser was started, less what is ordinary: its other switches and
/// its surroundings (its home only when not `home`). Some packagings always
/// add a few, the same at every start
fn unusual(args: &[String], env: &[(String, String)], home: Option<&str>) -> String {
    let mut out: Vec<String> = args
        .iter()
        .skip(1)
        .filter(|a| a.starts_with('-'))
        .filter(|a| !ORDINARY.contains(&a.trim_start_matches('-').split('=').next().unwrap_or_default()))
        .cloned()
        .collect();
    out.extend(env.iter().filter(|(k, v)| SURROUNDINGS.contains(&k.as_str()) && !v.is_empty() && !(k == "HOME" && home == Some(v))).map(|(k, v)| format!("{k}={v}")));
    out.sort();
    out.dedup();
    out.join("\0")
}

/// How the process was started, as `unusual` says it; None when the system
/// will not tell
#[cfg(any(target_os = "linux", target_os = "android"))]
fn started(pid: u32) -> Option<String> {
    let parts = |f: &str| -> Option<Vec<String>> {
        let b = std::fs::read(format!("/proc/{pid}/{f}")).ok()?;
        Some(b.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect())
    };
    let args = parts("cmdline").filter(|a| !a.is_empty())?;
    let env: Vec<(String, String)> = parts("environ")?.iter().filter_map(|e| e.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Some(unusual(&args, &env, std::env::var("HOME").ok().as_deref()))
}

// not read elsewhere yet: a browser there is its file alone
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn started(_pid: u32) -> Option<String> {
    Some(String::new())
}

/// The program behind a caller, or None when the system will not say
pub fn program(pid: u32) -> Option<Program> {
    let c = chain(pid);
    let k = known();
    identity(&c[choose(&c, &|p| k.plumbing(p))?])
}

// a process as the program it is known as: its file's bytes, or itself
fn identity(p: &Proc) -> Option<Program> {
    if !remembered(&p.exe, KERNEL_HANDLE) || !plain(p.pid) {
        return Some(Program { path: p.exe.clone(), digest: String::new(), process: Some(Process { pid: p.pid, start: p.start }) });
    }
    let digest = digest(p)?;
    // the same process running the same file after the bytes were read: not
    // a pid reused, nor a program that became another meanwhile
    read(p.pid).filter(|q| q.start == p.start && q.exe == p.exe)?;
    Some(Program { path: p.exe.clone(), digest, process: None })
}

/// Whether the process still runs, for a program known by its process; a
/// program known by its file is always there
pub fn alive(p: &Program) -> bool {
    p.process.is_none_or(|q| read(q.pid).is_some_and(|r| r.start == q.start))
}

// Linux reads a process's bytes through the kernel's own handle on the file
// it runs; elsewhere only by its path, which a file put there since answers
const KERNEL_HANDLE: bool = cfg!(any(target_os = "linux", target_os = "android"));

// Windows: whether this user can write a file or a folder above it is in
// its DACLs, which are not read here, so every program there is its process
const FILE_IDENTITY: bool = !cfg!(windows);

/// Whether the process is as it was started: not being traced (a debugger
/// can change what it runs), and on Linux in this process's mount and user
/// namespaces (where its paths name the files they name here). Otherwise,
/// or when it cannot be read, it is known by its process
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn plain(pid: u32) -> bool {
    let traced = std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(|v| v.trim().to_string()));
    traced.as_deref() == Some("0") && same_namespaces(pid)
}

// its mount and user namespaces are this process's; unreadable: not the same
#[cfg(any(target_os = "linux", target_os = "android"))]
fn same_namespaces(pid: u32) -> bool {
    ["mnt", "user"].iter().all(|ns| {
        let mine = std::fs::read_link(format!("/proc/self/ns/{ns}"));
        let theirs = std::fs::read_link(format!("/proc/{pid}/ns/{ns}"));
        matches!((mine, theirs), (Ok(a), Ok(b)) if a == b)
    })
}

#[cfg(target_os = "macos")]
pub fn plain(pid: u32) -> bool {
    // proc_info.h: the bsdinfo flag for a traced process
    const PROC_FLAG_TRACED: u32 = 2;
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    n == size && info.pbi_flags & PROC_FLAG_TRACED == 0
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
pub fn plain(_pid: u32) -> bool {
    false
}

// interpreters and hosts: what they run is a script, not this file, so
// allowing the file would allow every script. argv names the script, but the
// process writes its own argv
fn interpreter(name: &str) -> bool {
    let n = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == 'w' || c == 'm');
    matches!(
        n,
        "python" | "pypy" | "node" | "nodejs" | "deno" | "bun" | "ruby" | "jruby" | "perl" | "php" | "lua" | "luajit"
            | "java" | "javaw" | "rscript" | "r" | "julia" | "osascript" | "wscript" | "cscript" | "mshta"
            | "rundll" | "regsvr" | "tclsh" | "wish" | "guile" | "racket" | "sbcl" | "clisp" | "runghc" | "ghci"
            | "elixir" | "erl" | "escript" | "dotnet" | "mono" | "awk" | "gawk" | "mawk" | "sed" | "expect"
            | "electron" | "qemu" | "valgrind" | "gdb" | "lldb" | "strace" | "ltrace" | "ld" | "ld.so"
    ) || name.starts_with("ld-linux") || name.starts_with("ld-musl") || name.starts_with("qemu-") || name.starts_with("python")
}

// a file /etc/shells lists, by canonical path: a shell, whatever its name
fn listed_shell(path: &Path) -> bool {
    static SHELLS: std::sync::OnceLock<std::collections::BTreeSet<PathBuf>> = std::sync::OnceLock::new();
    let shells = SHELLS.get_or_init(|| {
        std::fs::read_to_string("/etc/shells")
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with('/'))
            .filter_map(|l| canon(Path::new(l.trim())))
            .collect()
    });
    canon(path).is_some_and(|c| shells.contains(&c))
}

/// Whether an approval for the file at `path` holds for every run of it.
/// Not for an interpreter (each process is its own program), nor, where the
/// bytes are read by path, for a file this user could replace while it runs
pub fn remembered(path: &Path, kernel_handle: bool) -> bool {
    let n = last_part(path).to_ascii_lowercase();
    let n = n.strip_suffix(" (deleted)").unwrap_or(&n);
    let n = n.strip_suffix(".exe").unwrap_or(n);
    FILE_IDENTITY && !interpreter(n) && !launcher(n) && !listed_shell(path) && (kernel_handle || installed(path))
}

// the file a process runs: on Linux the kernel's own handle on it, so a
// file put at its path since is not what is read
fn exe_file(p: &Proc) -> PathBuf {
    if cfg!(any(target_os = "linux", target_os = "android")) {
        PathBuf::from(format!("/proc/{}/exe", p.pid))
    } else {
        p.exe.clone()
    }
}

// what a file's bytes are taken to be unchanged by: any write changes its
// ctime, which this user cannot set back
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Stamp(PathBuf, u64, Vec<i64>);

fn stamp(file: &Path, shown: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(file).ok()?;
    #[cfg(unix)]
    let t = {
        use std::os::unix::fs::MetadataExt;
        vec![m.dev() as i64, m.ino() as i64, m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()]
    };
    #[cfg(not(unix))]
    let t = {
        let d = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        vec![d.as_secs() as i64, d.subsec_nanos() as i64]
    };
    Some(Stamp(shown.to_path_buf(), m.len(), t))
}

const MOST_DIGESTS: usize = 256;
static DIGESTS: std::sync::Mutex<Option<std::collections::HashMap<Stamp, String>>> = std::sync::Mutex::new(None);

/// The SHA-256 of the file `p` runs, hex; read once while the file is
/// unchanged. None when it cannot be read whole, or changed while read.
/// Only for files [`remembered`]: off Linux those are files only an
/// administrator can write, so their times are not this user's to set
pub fn digest(p: &Proc) -> Option<String> {
    use sha2::{Digest, Sha256};
    let file = exe_file(p);
    let before = stamp(&file, &p.exe)?;
    let mut cache = DIGESTS.lock().unwrap_or_else(|e| e.into_inner());
    // only on Unix is the stamp the inode and ctime, which this user cannot set back
    if let Some(d) = cache.get_or_insert_with(Default::default).get(&before).filter(|_| cfg!(unix)) {
        return Some(d.clone());
    }
    drop(cache);
    let mut f = std::fs::File::open(&file).ok()?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h).ok()?;
    let d: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if stamp(&file, &p.exe)? != before {
        return None;
    }
    let mut cache = DIGESTS.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache.get_or_insert_with(Default::default);
    if c.len() >= MOST_DIGESTS {
        c.clear();
    }
    c.insert(before, d.clone());
    Some(d)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn read(pid: u32) -> Option<Proc> {
    use std::os::unix::fs::MetadataExt;
    let dir = PathBuf::from(format!("/proc/{pid}"));
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    // the name may hold spaces and parentheses: the fields follow the last ')'
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split(' ').collect();
    let ppid = f.get(1)?.parse().ok()?;
    let start = f.get(19)?.parse().ok()?;
    let uid = std::fs::metadata(&dir).ok()?.uid();
    let mine = uid == unsafe { libc::geteuid() };
    let exe = if mine { std::fs::read_link(dir.join("exe")).unwrap_or_default() } else { PathBuf::new() };
    Some(Proc { pid, ppid, start, exe, mine })
}

#[cfg(target_os = "macos")]
pub fn read(pid: u32) -> Option<Proc> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    if n != size {
        return None;
    }
    let mine = info.pbi_uid == unsafe { libc::geteuid() };
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid as libc::c_int, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as u32) };
    let exe = if len > 0 && mine {
        buf.truncate(len as usize);
        PathBuf::from(String::from_utf8_lossy(&buf).into_owned())
    } else {
        PathBuf::new()
    };
    let start = info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec;
    Some(Proc { pid, ppid: info.pbi_ppid, start, exe, mine })
}

#[cfg(windows)]
pub fn read(pid: u32) -> Option<Proc> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ppid = None;
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if e.th32ProcessID == pid {
                ppid = Some(e.th32ParentProcessID);
                break;
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        let ppid = ppid?;
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut x, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let times = GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        times.ok()?;
        let start = ((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64;
        let mine = crate::ipc::same_user(pid);
        let exe = if named.is_ok() && mine {
            PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            PathBuf::new()
        };
        Some(Proc { pid, ppid, start, exe, mine })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, exe: &str) -> Proc {
        Proc { pid, ppid: pid - 1, start: 1000 - pid as u64, exe: PathBuf::from(exe), mine: true }
    }

    // extension.md, started_otherwise_asks_again
    #[test]
    fn a_browser_started_with_its_own_extensions_or_profile_is_another() {
        let how = |args: &[&str], env: &[(&str, &str)]| {
            let args: Vec<String> = std::iter::once("chrome").chain(args.iter().copied()).map(String::from).collect();
            let env: Vec<_> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            unusual(&args, &env, Some("/home/a"))
        };
        for usual in [&[][..], &["https://a.example"], &["--incognito", "--new-window"], &["--profile-directory=Profile 2", "--app-id=x"], &["--ozone-platform=wayland"]] {
            assert_eq!(how(usual, &[("HOME", "/home/a"), ("PATH", "/x"), ("LD_PRELOAD", "")]), "", "{usual:?}");
        }
        let one = how(&["--load-extension=/tmp/x"], &[]);
        for other in [
            &["--load-extension=/tmp/y"][..], &["-load-extension=/tmp/x"], &["--user-data-dir=/tmp/p"], &["--remote-debugging-port=9222"], &["--remote-debugging-pipe"],
            &["--disable-extensions-except=/tmp/x"], &["--flag-switches-begin", "--load-extension=/tmp/z", "--flag-switches-end"], &["--incognito", "--load-extension=/tmp/y"],
        ] {
            let h = how(other, &[]);
            assert!(carries(&h) && h != one, "{other:?}");
        }
        for (k, v) in [("HOME", "/tmp/h"), ("XDG_CONFIG_HOME", "/tmp/c"), ("CHROME_CONFIG_HOME", "/tmp/c"), ("LD_PRELOAD", "/tmp/x.so"), ("LD_LIBRARY_PATH", "/tmp")] {
            assert!(!how(&[], &[(k, v)]).is_empty(), "{k}");
        }
        // a packaging's own switches: another start, and nothing to warn of
        for packed in [how(&["--a-switch-made-tomorrow"], &[]), how(&[], &[("LD_LIBRARY_PATH", "/opt/lib")])] {
            assert!(!packed.is_empty() && !carries(&packed), "{packed}");
        }
        assert_eq!(how(&["--b", "--a"], &[]), how(&["--a", "--b", "https://a.example"], &[]), "in any order");
        let p = |d: &str| Program { path: "/opt/chrome".into(), digest: d.into(), process: None };
        let (usual, new, odd, odd_new) = (p("aa"), p("bb"), p("aa:own-1"), p("bb:own-1"));
        assert!(usual.updated(&new) && odd.updated(&odd_new) && !usual.updated(&odd) && !usual.updated(&odd_new) && !usual.updated(&usual));
        assert!(odd.started_otherwise(&usual) && !new.started_otherwise(&usual) && !odd.started_otherwise(&odd) && usual.key() != odd.key());
        assert!(odd.brings_its_own() && !usual.brings_its_own() && !p("aa:1").brings_its_own());
    }

    // extension.md, only_the_browser_itself: a browser counts for its
    // extension only as our own command's direct parent
    #[test]
    fn a_browser_is_one_that_started_our_command_itself() {
        let ours = |q: &Proc| !q.exe.starts_with("/tmp");
        let chain = |exes: &[&str]| exes.iter().enumerate().map(|(i, e)| p(90 - i as u32, e)).collect::<Vec<_>>();
        assert_eq!(browser_in(&chain(&["/home/a/.local/bin/commonty", "/opt/google/chrome/chrome", "/usr/bin/gnome-shell"]), &ours), Some(1));
        assert_eq!(browser_in(&chain(&["C:\\p\\commonty-cli.exe", "C:\\p\\msedge.exe"]), &ours), Some(1));
        for c in [
            &["/home/a/.local/bin/commonty", "/bin/sh", "/opt/google/chrome/chrome"][..],
            &["/home/a/.local/bin/commonty", "/usr/bin/python3", "/opt/google/chrome/chrome"],
            &["/home/a/.local/bin/commonty", "/bin/bash"],
            &["/home/a/.local/bin/commonty"],
            &["/tmp/commonty", "/opt/google/chrome/chrome"],
            &["/bin/sh", "/opt/google/chrome/chrome"],
            &["/opt/google/chrome/chrome", "/opt/google/chrome/chrome"],
        ] {
            assert_eq!(browser_in(&chain(c), &ours), None, "{c:?}");
        }
        let mut others = chain(&["/home/a/.local/bin/commonty", "/opt/google/chrome/chrome"]);
        others[1].mine = false;
        assert_eq!(browser_in(&others, &ours), None, "another user's browser");
    }

    // the pure rule, every name taken as installed where it should be
    fn by_name(p: &Proc) -> bool {
        plumbing_name(&base(p))
    }

    fn pick(chain: &[Proc]) -> Option<String> {
        choose(chain, &by_name).map(|i| chain[i].exe.display().to_string())
    }

    #[test]
    fn the_program_is_the_terminal_or_editor_not_each_git() {
        // a terminal's shell running git, which runs the helper
        let t = [
            p(90, "/home/d/.local/bin/git-remote-commonty"),
            p(80, "/usr/lib/git-core/git"),
            p(70, "/usr/bin/bash"),
            p(60, "/usr/libexec/gnome-terminal-server"),
            p(50, "/usr/lib/systemd/systemd"),
        ];
        assert_eq!(pick(&t).unwrap(), "/usr/libexec/gnome-terminal-server");
        // an editor's background fetch, and git-lfs's agent under git-lfs
        let e = [
            p(95, "/home/d/.local/bin/git-lfs-commonty"),
            p(94, "/usr/bin/git-lfs"),
            p(93, "/usr/bin/git"),
            p(92, "/usr/share/code/code"),
            p(91, "/usr/share/code/code"),
        ];
        assert_eq!(pick(&e).unwrap(), "/usr/share/code/code");
        assert_eq!(choose(&e, &by_name), Some(3), "the nearest editor process, which its fetches share");
        // a script's interpreter is a program of its own
        let s = [p(90, "/usr/bin/git"), p(80, "/usr/bin/python3.12"), p(70, "/usr/bin/zsh"), p(60, "/usr/bin/kitty")];
        assert_eq!(pick(&s).unwrap(), "/usr/bin/python3.12");
        // Windows: Windows Terminal, PowerShell, git
        let w = [
            p(90, r"C:\Users\d\AppData\Local\Commonty\bin\git-remote-commonty.exe"),
            p(80, r"C:\Program Files\Git\mingw64\bin\git.exe"),
            p(70, r"C:\Program Files\PowerShell\7\pwsh.exe"),
            p(60, r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe"),
            p(50, r"C:\Windows\explorer.exe"),
        ];
        assert!(pick(&w).unwrap().ends_with("WindowsTerminal.exe"));
    }

    #[test]
    fn the_session_itself_is_never_the_program() {
        // a user service's shell: that shell, not the service manager
        let svc = [p(90, "/usr/bin/git"), p(80, "/bin/sh"), p(70, "/usr/lib/systemd/systemd")];
        assert_eq!(pick(&svc).unwrap(), "/bin/sh");
        // a cron job: cron is root's, so the job's shell
        let mut cron = vec![p(90, "/home/d/.local/bin/commonty"), p(80, "/bin/sh"), p(70, "/usr/sbin/cron")];
        cron[2].mine = false;
        assert_eq!(pick(&cron).unwrap(), "/bin/sh");
        // the command started by the system directly: the command itself
        let bare = [p(90, "/home/d/.local/bin/commonty"), p(1, "/sbin/init")];
        assert_eq!(pick(&bare).unwrap(), "/home/d/.local/bin/commonty");
        // a parent that cannot be read stops the walk the same way
        let hidden = [p(90, "/usr/bin/git"), p(80, "/usr/bin/bash"), p(70, "")];
        assert_eq!(pick(&hidden).unwrap(), "/usr/bin/bash");
        // cmd from the Start menu under explorer
        let cmd = [p(90, r"C:\x\git.exe"), p(80, r"C:\Windows\System32\cmd.exe"), p(70, r"C:\Windows\explorer.exe")];
        assert!(pick(&cmd).unwrap().ends_with("cmd.exe"));
        assert_eq!(choose(&[], &by_name), None);
    }

    #[test]
    fn a_program_that_calls_itself_git_or_bash_is_a_program() {
        let tmp = tempfile::tempdir().unwrap();
        let me = std::env::current_exe().unwrap();
        let real: Vec<PathBuf> = ["git", "sh"]
            .iter()
            .filter_map(|n| std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(n)).find(|f| f.is_file()))
            .collect();
        // even listed where git is found, a copy in a folder this user can
        // write is not plumbing
        std::fs::create_dir(tmp.path().join("listed")).unwrap();
        let copy = tmp.path().join("listed").join("git");
        std::fs::copy(&me, &copy).unwrap();
        let listed = Known::new([copy.clone()], Vec::<PathBuf>::new());
        let cp = Proc { pid: 9, ppid: 8, start: 1, exe: copy.clone(), mine: true };
        if writable(&copy) {
            assert!(!listed.plumbing(&cp), "a writable git is not plumbing");
        }
        assert!(listed.clone().with([copy.clone()]).plumbing(&cp), "unless the tests trust it");
        let real: Vec<PathBuf> = real.into_iter().filter(|r| !writable(&std::fs::canonicalize(r).unwrap())).collect();
        let k = Known::new(real.clone(), Vec::<PathBuf>::new());
        for name in ["git", "bash", "git-remote-commonty", if cfg!(windows) { "cmd.exe" } else { "sh" }] {
            let fake = tmp.path().join(name);
            std::fs::copy(&me, &fake).unwrap();
            let p = Proc { pid: 9, ppid: 8, start: 1, exe: fake.clone(), mine: true };
            assert!(!k.plumbing(&p), "{} is not where {name} is installed", fake.display());
        }
        for r in real {
            let p = Proc { pid: 9, ppid: 8, start: 1, exe: std::fs::canonicalize(&r).unwrap(), mine: true };
            assert!(k.plumbing(&p), "{} is", r.display());
        }
        // a renamed git under an approved terminal is asked about on its own
        let chain = [
            Proc { pid: 9, ppid: 8, start: 3, exe: tmp.path().join("git"), mine: true },
            p(8, "/usr/libexec/gnome-terminal-server"),
        ];
        assert_eq!(choose(&chain, &|p| k.plumbing(p)), Some(0));
    }

    /// A hard link in /tmp to a file this user cannot write is still the
    /// user's to place there: not plumbing, not installed
    #[cfg(unix)]
    #[test]
    fn a_hard_link_in_tmp_is_writable() {
        let target = ["/bin/sh", "/usr/bin/env", "/bin/ls"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
            .and_then(|p| std::fs::canonicalize(p).ok());
        let link = PathBuf::from(format!("/tmp/commonty-hardlink-test-{}", std::process::id()));
        let made = target.as_ref().is_some_and(|t| std::fs::hard_link(t, &link).is_ok());
        if !made {
            // the system forbids linking another's file: link one of ours
            let own = PathBuf::from(format!("/tmp/commonty-hardlink-own-{}", std::process::id()));
            std::fs::write(&own, b"x").unwrap();
            std::fs::hard_link(&own, &link).unwrap();
            let _ = std::fs::remove_file(&own);
        }
        let k = Known::new([link.clone()], Vec::<PathBuf>::new());
        let p = Proc { pid: 9, ppid: 8, start: 1, exe: link.clone(), mine: true };
        let name_ok = plumbing_name(&base(&Proc { exe: link.with_file_name("git"), ..p.clone() }));
        assert!(writable(&link), "a link in /tmp is writable");
        assert!(!k.plumbing(&p));
        assert!(!Program { path: link.clone(), digest: String::new(), process: None }.installed());
        assert!(name_ok);
        let _ = std::fs::remove_file(&link);
    }

    #[test]
    fn names_shown_drop_exe_and_deleted() {
        let n = |s: &str| Program { path: PathBuf::from(s), digest: String::new(), process: None }.name();
        assert_eq!(n("/usr/bin/kitty"), "kitty");
        assert_eq!(n(r"C:\Program Files\Microsoft VS Code\Code.exe"), "Code");
        assert_eq!(n("/usr/bin/python3 (deleted)"), "python3");
        // a program in a folder this user can write is named with where it is
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("kitty");
        std::fs::write(&fake, b"x").unwrap();
        let l = Program { path: fake.clone(), digest: String::new(), process: None }.label();
        assert!(l.starts_with("kitty (from ") && l.ends_with(")"), "{l}");
        let real = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|d| d.join(if cfg!(windows) { "cmd.exe" } else { "sh" }))
            .find(|p| p.is_file() && !writable(p));
        if let Some(r) = real {
            let p = Program { path: std::fs::canonicalize(&r).unwrap(), digest: String::new(), process: None };
            if p.installed() {
                assert_eq!(p.label(), p.name());
            }
        }
    }

    #[test]
    fn this_process_and_its_parents_are_read_from_the_system() {
        let c = chain(std::process::id());
        assert!(!c.is_empty(), "this process can be read");
        assert_eq!(c[0].pid, std::process::id());
        assert!(c[0].mine);
        let me = std::env::current_exe().unwrap();
        assert_eq!(
            std::fs::canonicalize(&c[0].exe).unwrap_or(c[0].exe.clone()),
            std::fs::canonicalize(&me).unwrap(),
            "the path the kernel gives"
        );
        assert!(c.windows(2).all(|w| w[1].pid == w[0].ppid && w[1].start <= w[0].start));
        let prog = program(std::process::id()).unwrap();
        // remembered by its bytes where they are read from the kernel or the
        // file is an administrator's; this test's own build is neither off Linux
        if remembered(&prog.path, KERNEL_HANDLE) && plain(std::process::id()) {
            assert_eq!((prog.digest.len(), prog.process), (64, None));
        } else {
            assert!(prog.digest.is_empty() && prog.process.is_some());
        }
    }

    // a sleep to copy under other names, and the arguments that make it sleep
    // 30 s whatever it is called: /bin or /usr/bin, else PATH (the Nix build
    // has only coreutils there, one binary that picks its program by the
    // name it is run as unless --coreutils-prog says)
    #[cfg(unix)]
    fn sleeper() -> (PathBuf, Vec<&'static str>) {
        let found = ["/bin/sleep", "/usr/bin/sleep"].iter().map(PathBuf::from).find(|p| p.is_file())
            .or_else(|| std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join("sleep")).find(|p| p.is_file()))
            .expect("sleep");
        let real = std::fs::canonicalize(found).unwrap();
        let multicall = real.file_name().is_some_and(|n| n == "coreutils");
        (real, if multicall { vec!["--coreutils-prog=sleep", "30"] } else { vec!["30"] })
    }

    // the same file run again is the same program; another file, or other
    // bytes put at the same path, is another
    #[cfg(unix)]
    #[test]
    fn a_program_is_its_file_and_bytes_not_its_process() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Child, Command};
        let (real, sleep_30) = sleeper();
        let bytes = std::fs::read(&real).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let put = |name: &str, extra: &[u8]| {
            let f = tmp.path().join(name);
            let mut b = bytes.clone();
            b.extend_from_slice(extra);
            let new = tmp.path().join(format!(".{name}.new"));
            std::fs::write(&new, b).unwrap();
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&new, &f).unwrap();
            f
        };
        let run = |f: &Path| -> (Child, Program) {
            let c = (0..50)
                .find_map(|_| Command::new(f).args(&sleep_30).spawn().ok().or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    None
                }))
                .expect("spawned");
            // the walk ends at this process's file; `sleep` itself is asked about
            let p = (0..100)
                .find_map(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    read(c.id()).filter(|q| q.exe != std::env::current_exe().unwrap()).and_then(|q| digest(&q).map(|d| Program { path: q.exe, digest: d, process: None }))
                })
                .expect("the child read");
            (c, p)
        };
        let a = put("tool", b"");
        let (mut c1, first) = run(&a);
        let (mut c2, second) = run(&a);
        assert_eq!(first, second, "run again, the same program");
        assert_eq!(first.key(), second.key());
        // the form Developer settings' Stop takes (commonty_app_core::agent)
        assert!(first.key().len() == 32 && first.key().bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        let b = put("other", b"");
        let (mut c3, other) = run(&b);
        assert_ne!(first, other, "the same bytes elsewhere: another program");
        put("tool", b"\0");
        let (mut c4, changed) = run(&a);
        assert_eq!(changed.path, first.path);
        assert_ne!(changed, first, "other bytes at the same path: another program");
        assert_ne!(changed.key(), first.key());
        for c in [&mut c1, &mut c2, &mut c3, &mut c4] {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    // an interpreter's file runs any script: each process is its own
    // program, and so is a file read by path that this user could replace
    #[test]
    fn interpreters_and_replaceable_files_are_their_process() {
        for n in ["/usr/bin/python3", "/usr/bin/python3.12", "/usr/bin/node", "/usr/bin/perl5.38", "/usr/bin/ruby3.2",
            r"C:\Program Files\nodejs\node.exe", r"C:\Python312\pythonw.exe", "/lib64/ld-linux-x86-64.so.2",
            "/usr/bin/osascript", "/usr/bin/java"] {
            assert!(!remembered(Path::new(n), true), "{n}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let tool = tmp.path().join("tool");
        std::fs::write(&tool, b"x").unwrap();
        assert_eq!(remembered(&tool, true), FILE_IDENTITY, "read through the kernel's handle: remembered");
        assert!(!remembered(&tool, false), "read by a path this user can write: per process");
        let cli = tmp.path().join(if cfg!(windows) { "commonty.exe" } else { "commonty" });
        std::fs::write(&cli, b"x").unwrap();
        assert_eq!(remembered(&cli, true), FILE_IDENTITY, "the commonty command is remembered");
        let sys = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|d| d.join(if cfg!(windows) { "whoami.exe" } else { "sleep" }))
            .find(|p| p.is_file() && installed(p));
        if let Some(sys) = sys {
            assert_eq!(remembered(&sys, false), FILE_IDENTITY, "a file only an administrator can write");
        }
        // per process: two runs are two programs, and an ended one goes
        let a = Program { path: tool.clone(), digest: String::new(), process: Some(Process { pid: 1, start: 1 }) };
        let b = Program { process: Some(Process { pid: 2, start: 2 }), ..a.clone() };
        assert_ne!(a, b);
        assert_ne!(a.key(), b.key());
        assert!(!alive(&Program { process: Some(Process { pid: std::process::id(), start: u64::MAX }), ..a.clone() }));
        assert!(alive(&Program { process: None, ..a }));
    }

    #[cfg(unix)]
    #[test]
    fn a_script_host_run_again_is_asked_again() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let (real, sleep_30) = sleeper();
        let tmp = tempfile::tempdir().unwrap();
        let py = tmp.path().join("python3");
        std::fs::copy(&real, &py).unwrap();
        std::fs::set_permissions(&py, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut kids = Vec::new();
        let mut seen = Vec::new();
        for _ in 0..2 {
            // another test's fork may hold the new file open for writing a moment
            let c = (0..50)
                .find_map(|_| Command::new(&py).args(&sleep_30).spawn().ok().or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    None
                }))
                .expect("spawned");
            let p = (0..100).find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                program(c.id()).filter(|p| p.path.ends_with("python3"))
            });
            kids.push(c);
            seen.push(p.expect("the child read"));
        }
        assert!(seen[0].process.is_some() && seen[0].digest.is_empty());
        assert_ne!(seen[0], seen[1], "each run of an interpreter is asked about");
        for mut c in kids {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    // shells, launchers and git run whatever they are told: allowing one
    // would allow every script, so each run is its own program. A shell
    // linked to busybox is busybox, as the kernel names the file it runs
    #[test]
    fn shells_and_launchers_are_their_process() {
        for n in ["sh", "bash", "dash", "zsh", "fish", "ksh", "mksh", "tcsh", "csh", "nu", "xonsh", "cmd", "powershell",
            "pwsh", "env", "xargs", "nohup", "setsid", "git", "git-upload-pack", "busybox", "toybox"] {
            for path in [format!("/usr/bin/{n}"), format!(r"C:\Windows\System32\{n}.exe"), format!("/bin/{n} (deleted)")] {
                assert!(!remembered(Path::new(&path), true), "{path}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_linked_to_busybox_is_its_process() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let (real, sleep_30) = sleeper();
        let tmp = tempfile::tempdir().unwrap();
        let busybox = tmp.path().join("busybox");
        std::fs::copy(&real, &busybox).unwrap();
        std::fs::set_permissions(&busybox, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sh = tmp.path().join("sh");
        std::os::unix::fs::symlink(&busybox, &sh).unwrap();
        let mut c = (0..50)
            .find_map(|_| Command::new(&sh).args(&sleep_30).spawn().ok().or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                None
            }))
            .expect("spawned");
        let p = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            program(c.id()).filter(|p| p.path.ends_with("busybox"))
        });
        let p = p.expect("the kernel names the file the link leads to");
        assert!(p.process.is_some() && p.digest.is_empty(), "busybox, run as sh, is its process");
        let _ = c.kill();
        let _ = c.wait();
    }

    // a process in another namespace, or traced, or unreadable, is known by
    // its process: its paths may name other files, or its code be changed
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_traced_or_moved_process_is_its_process() {
        use std::process::Command;
        assert!(same_namespaces(std::process::id()));
        assert!(!plain(u32::MAX - 1), "unreadable");
        assert!(!same_namespaces(u32::MAX - 1), "unreadable");
        let (sleep, sleep_30) = sleeper();
        let mut c = Command::new(&sleep).args(&sleep_30).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let status = std::fs::read_to_string(format!("/proc/{}/status", c.id())).unwrap();
        assert_eq!(plain(c.id()), status.contains("TracerPid:\t0"));
        let _ = c.kill();
        let _ = c.wait();
        // unprivileged user namespaces may be refused here (AppArmor): then
        // the child never runs in one, and there is nothing to see
        if let Some(unshare) = ["/usr/bin/unshare", "/bin/unshare"].iter().map(PathBuf::from).find(|p| p.is_file()) {
            if let Ok(mut c) = Command::new(unshare).args(["-Urm"]).arg(&sleep).args(&sleep_30).stderr(std::process::Stdio::null()).spawn() {
                for _ in 0..100 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    if std::fs::read_link(format!("/proc/{}/exe", c.id())).is_ok_and(|e| e == sleep) {
                        assert!(!plain(c.id()), "in its own namespaces");
                        break;
                    }
                    if c.try_wait().ok().flatten().is_some() {
                        break;
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        // traced: a child stopped under ptrace by this test
        let mut t = Command::new(&sleep).args(&sleep_30).spawn().unwrap();
        let pid = t.id() as libc::pid_t;
        if unsafe { libc::ptrace(libc::PTRACE_ATTACH, pid, std::ptr::null_mut::<libc::c_void>(), std::ptr::null_mut::<libc::c_void>()) } == 0 {
            let mut st = 0;
            unsafe { libc::waitpid(pid, &mut st, 0) };
            assert!(!plain(t.id()), "traced");
            unsafe { libc::ptrace(libc::PTRACE_DETACH, pid, std::ptr::null_mut::<libc::c_void>(), std::ptr::null_mut::<libc::c_void>()) };
        }
        let _ = t.kill();
        let _ = t.wait();
    }

    // a launcher by its name as installed (versions, static builds), and any
    // file /etc/shells lists, whatever it is called
    #[test]
    fn launchers_are_known_by_their_installed_names_and_etc_shells() {
        for n in ["bash5.2", "bash-5.2", "ksh93", "ksh2020", "mksh-static", "mksh.static", "busybox.static", "busybox-x86_64",
            "toybox0.8", "zsh-5.9", "fish3", "pwsh-preview", "powershell7", "sh.static", "dash0"] {
            assert!(launcher(n), "{n}");
            assert!(!remembered(Path::new(&format!("/usr/bin/{n}")), true), "{n}");
        }
        for n in ["sleep", "kitty", "code", "commonty", "shellcheck", "gitk-ish"] {
            assert!(!launcher(n), "{n}");
        }
        // whatever /etc/shells lists here, under any name
        if let Ok(t) = std::fs::read_to_string("/etc/shells") {
            for l in t.lines().filter(|l| l.starts_with('/')).map(|l| Path::new(l.trim())).filter(|p| p.exists()) {
                assert!(listed_shell(l) && !remembered(l, true), "{}", l.display());
            }
        }
        #[cfg(unix)]
        if let Some(sh) = ["/bin/sh", "/usr/bin/sh"].iter().map(Path::new).find(|p| p.exists()) {
            let tmp = tempfile::tempdir().unwrap();
            let odd = tmp.path().join("not-a-shell-name");
            std::os::unix::fs::symlink(sh, &odd).unwrap();
            if listed_shell(sh) {
                assert!(!remembered(&odd, true), "a listed shell under another name");
            }
        }
    }
}
