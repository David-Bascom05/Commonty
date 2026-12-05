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

/// A program as approvals know it: its process and its path
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Program {
    pub pid: u32,
    pub start: u64,
    pub path: PathBuf,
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
        let p = self.path.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
        let unix = ["/usr/", "/bin/", "/sbin/", "/opt/", "/nix/store/", "/snap/", "/applications/", "/system/",
            "/library/", "/run/current-system/", "/var/lib/flatpak/"];
        let windows = ["c:/program files/", "c:/program files (x86)/", "c:/windows/"];
        unix.iter().chain(windows.iter()).any(|d| p.starts_with(d))
            || p.contains("/appdata/local/programs/")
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

    pub fn key(&self) -> String {
        format!("{}-{}", self.pid, self.start)
    }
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
    n == "git"
        || n.starts_with("git-")
        || matches!(
            n,
            "commonty"
                | "commonty-cli"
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
                | "conhost"
                | "openconsole"
        )
}

/// Where the real plumbing is installed. A name alone proves nothing: a
/// program anywhere can call itself `git` or `bash`; only a file at one of
/// these places, by its canonical path, is passed over
#[derive(Debug, Default, Clone)]
pub struct Known {
    files: std::collections::BTreeSet<PathBuf>,
    dirs: std::collections::BTreeSet<PathBuf>,
}

fn canon(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok()
}

impl Known {
    pub fn new(files: impl IntoIterator<Item = PathBuf>, dirs: impl IntoIterator<Item = PathBuf>) -> Known {
        Known {
            files: files.into_iter().filter_map(|f| canon(&f)).collect(),
            dirs: dirs.into_iter().filter_map(|d| canon(&d)).collect(),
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
        Known::new(files, exec)
    }

    /// Plumbing: its name says so and it is the file installed there
    pub fn plumbing(&self, p: &Proc) -> bool {
        if !plumbing_name(&base(p)) {
            return false;
        }
        let Some(c) = canon(&p.exe) else { return false };
        self.files.contains(&c) || c.parent().is_some_and(|d| self.dirs.contains(d))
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
    pub fn with(mut self, files: impl IntoIterator<Item = PathBuf>) -> Known {
        self.files.extend(files.into_iter().filter_map(|f| canon(&f)));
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

/// The program behind a caller, or None when the system will not say
pub fn program(pid: u32) -> Option<Program> {
    let c = chain(pid);
    let k = known();
    let i = choose(&c, &|p| k.plumbing(p))?;
    let p = &c[i];
    Some(Program { pid: p.pid, start: p.start, path: p.exe.clone() })
}

/// Whether the program's process is still the same one
pub fn alive(p: &Program) -> bool {
    read(p.pid).is_some_and(|q| q.start == p.start)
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

    #[test]
    fn names_shown_drop_exe_and_deleted() {
        let n = |s: &str| Program { pid: 1, start: 0, path: PathBuf::from(s) }.name();
        assert_eq!(n("/usr/bin/kitty"), "kitty");
        assert_eq!(n(r"C:\Program Files\Microsoft VS Code\Code.exe"), "Code");
        assert_eq!(n("/usr/bin/python3 (deleted)"), "python3");
        let l = |s: &str| Program { pid: 1, start: 0, path: PathBuf::from(s) }.label();
        assert_eq!(l("/usr/bin/kitty"), "kitty");
        assert_eq!(l("/home/d/.cache/x/kitty"), "kitty (from /home/d/.cache/x)");
        assert_eq!(l(r"C:\Program Files\Microsoft VS Code\Code.exe"), "Code");
        assert_eq!(l(r"C:\Users\d\Downloads\Code.exe"), r"Code (from C:\Users\d\Downloads)");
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
        assert!(alive(&prog));
        assert!(!alive(&Program { start: prog.start + 1, ..prog.clone() }), "another start is another program");
    }
}
