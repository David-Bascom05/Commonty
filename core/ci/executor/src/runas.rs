//! A Windows job's steps run as the image's `runner` account, a plain user:
//! never SYSTEM or an administrator, so no step reads the job's raw disks
//! (its keys), the registry's licence state or another job's files. The
//! guest side runs as SYSTEM: before the checkout it gives `runner` the
//! job's two directories (`prepare`), then hands the engine to this launcher
//! (`commonty-ci-executor run-as ...`), which starts it as `runner` on a
//! window station and desktop of its own, inside a job object that ends
//! every process of the steps before SYSTEM reads anything they wrote.
use std::path::Path;

/// The account steps run as, and where its password is: set anew at every
/// boot by boot.ps1, readable by SYSTEM and Administrators only
pub const USER: &str = "runner";
pub const PASSWORD: &str = r"C:\ProgramData\Commonty\ci\work\runner.password";

/// Whether a path is a reparse point (a symlink, junction or mount point):
/// SYSTEM never walks into one runner could have made
#[cfg(windows)]
pub fn reparse_point(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & 0x400 != 0)
}

#[cfg(not(windows))]
pub fn reparse_point(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Before anything is in them: the job's workspace and artifacts, runner's
/// to modify through inheritable entries on the two directories alone (no
/// walk of a tree a checkout or a step filled), and traversal down to them
#[cfg(windows)]
pub fn prepare(directories: &[&Path]) -> Result<(), String> {
    for path in directories {
        if reparse_point(path) || std::fs::read_dir(path).map_err(|e| e.to_string())?.next().is_some() {
            return Err("the job's directories must be new and empty".into());
        }
        icacls(path, &format!("{USER}:(OI)(CI)M"), true)?;
    }
    traverse(directories);
    Ok(())
}

#[cfg(not(windows))]
pub fn prepare(_: &[&Path]) -> Result<(), String> {
    Ok(())
}

/// A regular file of the job's output, opened once and checked on that
/// handle: not a reparse point, not a directory, one link only (no hard
/// link runner made to a file it could not read). The caller reads this
/// handle, never the path again.
#[cfg(windows)]
pub fn open_regular(path: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
        return Err("an artifact could not be read".into());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 || info.nNumberOfLinks != 1 {
        return Err("artifact contains a link or non-regular file".into());
    }
    Ok(file)
}

#[cfg(not(windows))]
pub fn open_regular(path: &Path) -> Result<std::fs::File, String> {
    std::fs::File::open(path).map_err(|e| e.to_string())
}

/// After the steps, before SYSTEM reads a byte they wrote: runner disabled,
/// every process of runner's ended (whatever the job object missed), no
/// reparse point anywhere in `tree`, and the tree SYSTEM's again with
/// runner's entries gone
#[cfg(windows)]
pub fn seal_off(tree: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let quiet = |c: &mut Command| c.stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    if !quiet(Command::new("net").args(["user", USER, "/active:no"])) {
        return Err("the runner account could not be disabled".into());
    }
    let mut gone = false;
    for _ in 0..50 {
        if end_runner_processes()? == 0 {
            gone = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    if !gone {
        return Err("runner's processes did not end".into());
    }
    fn walk(dir: &Path) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if reparse_point(&path) {
                return Err("artifact contains a link or non-regular file".into());
            }
            if path.is_dir() {
                walk(&path)?;
            }
        }
        Ok(())
    }
    if reparse_point(tree) {
        return Err("the artifacts directory is a reparse point".into());
    }
    walk(tree)?;
    // nothing of runner's runs any more: the walk cannot be raced
    if !quiet(Command::new("icacls").arg(tree).args(["/setowner", "*S-1-5-18", "/T", "/C", "/L", "/Q"]))
        || !quiet(Command::new("icacls").arg(tree).args(["/remove:g", USER, "/T", "/C", "/L", "/Q"]))
    {
        return Err("the artifacts could not be taken back from runner".into());
    }
    Ok(())
}

/// Every process whose token is runner's, found from a snapshot of all
/// processes and each one's own token, and ended; how many were found.
/// Fails closed: a process that cannot be looked at is an error, not one
/// taken for someone else's
#[cfg(windows)]
fn end_runner_processes() -> Result<usize, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME, HANDLE, INVALID_HANDLE_VALUE},
        Security::{EqualSid, GetTokenInformation, LookupAccountNameW, TokenUser, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, OpenProcess, OpenProcessToken, TerminateProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            },
        },
    };
    // when a process started, as one number (0: could not be read)
    unsafe fn started(process: HANDLE) -> u64 {
        let (mut created, mut ended, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) =
            (std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed());
        if GetProcessTimes(process, &mut created, &mut ended, &mut kernel, &mut user) == 0 {
            return 0;
        }
        (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
    }
    unsafe {
        // this guest started before any step: a process older than it, in
        // session 0, is the system's, never runner's
        let guest_started = started(GetCurrentProcess());
        if guest_started == 0 {
            return Err("this process's start could not be read".into());
        }
        let system_before_job = |pid: u32, process: HANDLE| {
            let mut session = u32::MAX;
            let at = started(process);
            ProcessIdToSessionId(pid, &mut session) != 0 && session == 0 && at != 0 && at < guest_started
        };
        let user: Vec<u16> = OsStr::new(USER).encode_wide().chain(std::iter::once(0)).collect();
        let mut sid = vec![0u8; 256];
        let mut sid_len = sid.len() as u32;
        let mut dom = vec![0u16; 256];
        let mut dom_len = dom.len() as u32;
        let mut kind: SID_NAME_USE = 0;
        if LookupAccountNameW(std::ptr::null(), user.as_ptr(), sid.as_mut_ptr() as PSID, &mut sid_len, dom.as_mut_ptr(), &mut dom_len, &mut kind) == 0 {
            return Err(format!("the runner account has no SID ({})", GetLastError()));
        }
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(format!("no snapshot of the processes ({})", GetLastError()));
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = 0;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        let result = loop {
            if !more {
                let error = GetLastError();
                break if error == ERROR_NO_MORE_FILES { Ok(found) } else { Err(format!("the process list ended early ({error})")) };
            }
            let pid = entry.th32ProcessID;
            // the idle process and the kernel's have no token to read
            if pid > 4 && pid != GetCurrentProcessId() {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pid);
                let process = if process.is_null() { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) } else { process };
                if process.is_null() {
                    let error = GetLastError();
                    // gone between the snapshot and now
                    if error != ERROR_INVALID_PARAMETER {
                        break Err(format!("process {pid} could not be looked at ({error})"));
                    }
                } else {
                    let mut token: HANDLE = std::ptr::null_mut();
                    let mut info = vec![0u8; 512];
                    let mut len = 0u32;
                    let looked = OpenProcessToken(process, TOKEN_QUERY, &mut token) != 0
                        && GetTokenInformation(token, TokenUser, info.as_mut_ptr() as *mut _, info.len() as u32, &mut len) != 0;
                    if !token.is_null() {
                        CloseHandle(token);
                    }
                    if !looked {
                        let error = GetLastError();
                        // a protected process of the system's (csrss, lsass, ...)
                        // keeps its token from SYSTEM; one the steps could have
                        // started fails the job
                        let skip = system_before_job(pid, process);
                        CloseHandle(process);
                        if skip {
                            more = Process32NextW(snapshot, &mut entry) != 0;
                            continue;
                        }
                        break Err(format!("process {pid}'s owner could not be read ({error})"));
                    }
                    let owner = (*(info.as_ptr() as *const TOKEN_USER)).User.Sid;
                    if EqualSid(owner, sid.as_mut_ptr() as PSID) != 0 {
                        found += 1;
                        if TerminateProcess(process, 1) == 0 {
                            let error = GetLastError();
                            CloseHandle(process);
                            break Err(format!("runner's process {pid} could not be ended ({error})"));
                        }
                    }
                    CloseHandle(process);
                }
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        };
        CloseHandle(snapshot);
        result
    }
}

#[cfg(not(windows))]
pub fn seal_off(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn icacls(path: &Path, grant: &str, replace: bool) -> Result<(), String> {
    let status = std::process::Command::new("icacls")
        .arg(path)
        .args([if replace { "/grant:r" } else { "/grant" }, grant, "/Q"])
        // the launcher's stdout is the engine's: icacls says nothing there
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err("could not give the runner account the job's files".into()) }
}

#[cfg(windows)]
fn traverse(paths: &[&Path]) {
    for path in paths {
        let mut parent = path.parent();
        while let Some(p) = parent {
            if p.parent().is_none() {
                break;
            }
            let _ = icacls(p, &format!("{USER}:(RX)"), false);
            parent = p.parent();
        }
    }
}

#[cfg(windows)]
pub fn run(engine: &Path, arguments: &[String], readable: &[&Path]) -> Result<i32, String> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0},
        Security::{
            Authorization::{SetEntriesInAclW, SetSecurityInfo, EXPLICIT_ACCESS_W, GRANT_ACCESS, SE_WINDOW_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W},
            LogonUserW, LookupAccountNameW, ACL, DACL_SECURITY_INFORMATION, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, NO_INHERITANCE, PSID, SID_NAME_USE,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
                QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
            StationsAndDesktops::{CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, GetProcessWindowStation, SetProcessWindowStation},
            Threading::{
                CreateProcessAsUserW, GetExitCodeProcess, ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW,
                CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, INFINITE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
            },
        },
    };
    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }
    // what runner may read and run besides: the derived workflow, the
    // guest's settings and its programs (a step's bash runs the exporter);
    // installed files and directories of the image, never the job's
    for path in readable {
        if reparse_point(path) {
            return Err("a path runner is to read is a reparse point".into());
        }
        let grant = if path.is_dir() { format!("{USER}:(OI)(CI)RX") } else { format!("{USER}:(RX)") };
        icacls(path, &grant, true)?;
    }
    traverse(readable);
    // the job's home, made in the workspace: never one a checkout or step
    // pointed elsewhere
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    if reparse_point(&cwd) || reparse_point(&cwd.join(".ci-home")) {
        return Err("the job's workspace or home is a reparse point".into());
    }
    let password = zeroize::Zeroizing::new(
        std::fs::read_to_string(PASSWORD).map_err(|_| "the runner account's password is missing")?,
    );
    let mut line = format!("\"{}\"", engine.display());
    for a in arguments {
        line.push(' ');
        line.push_str(&quote(a));
    }
    // the environment the executor gave this launcher, for the engine
    let mut environment: Vec<u16> = Vec::new();
    for (k, v) in std::env::vars_os() {
        let mut pair = k.clone();
        pair.push("=");
        pair.push(v);
        environment.extend(pair.encode_wide());
        environment.push(0);
    }
    // the workspace was made by SYSTEM: git would refuse it as another
    // owner's (GitHub's images trust every directory the same way)
    let mut extra = vec!["GIT_CONFIG_COUNT=1".to_string(), "GIT_CONFIG_KEY_0=safe.directory".into(), "GIT_CONFIG_VALUE_0=*".into()];
    // Windows' programs find home and their caches by these, not HOME: the
    // job's own home (the executor's HOME), no profile loaded
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy().into_owned();
        extra.push(format!("USERPROFILE={home}"));
        extra.push(format!("APPDATA={home}\\AppData\\Roaming"));
        extra.push(format!("LOCALAPPDATA={home}\\AppData\\Local"));
        for dir in ["AppData\\Roaming", "AppData\\Local"] {
            let _ = std::fs::create_dir_all(Path::new(&home).join(dir));
        }
    }
    for pair in &extra {
        environment.extend(OsStr::new(pair).encode_wide());
        environment.push(0);
    }
    environment.push(0);
    let (user, domain, secret) = (wide(OsStr::new(USER)), wide(OsStr::new(".")), zeroize::Zeroizing::new(wide(OsStr::new(password.trim()))));
    let (mut command, directory) = (wide(OsStr::new(&line)), wide(cwd.as_os_str()));
    unsafe {
        // SYSTEM cannot use CreateProcessWithLogonW: log runner on and
        // start the engine with its token
        let mut token: HANDLE = std::ptr::null_mut();
        if LogonUserW(user.as_ptr(), domain.as_ptr(), secret.as_ptr(), LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, &mut token) == 0 {
            return Err(format!("the runner account did not log on ({})", GetLastError()));
        }
        let mut sid = vec![0u8; 256];
        let mut sid_len = sid.len() as u32;
        let mut dom = vec![0u16; 256];
        let mut dom_len = dom.len() as u32;
        let mut kind: SID_NAME_USE = 0;
        if LookupAccountNameW(std::ptr::null(), user.as_ptr(), sid.as_mut_ptr() as PSID, &mut sid_len, dom.as_mut_ptr(), &mut dom_len, &mut kind) == 0 {
            CloseHandle(token);
            return Err(format!("the runner account has no SID ({})", GetLastError()));
        }
        // runner's own window station and desktop for the job (user32 needs
        // one to start programs); SYSTEM's own are never opened to it
        let open_to_runner = |object: HANDLE, rights: u32, sid: &mut Vec<u8>| {
            let access = EXPLICIT_ACCESS_W {
                grfAccessPermissions: rights,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: 0,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_USER,
                    ptstrName: sid.as_mut_ptr() as *mut u16,
                },
            };
            let mut acl: *mut ACL = std::ptr::null_mut();
            SetEntriesInAclW(1, &access, std::ptr::null(), &mut acl) == 0
                && SetSecurityInfo(object, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), acl, std::ptr::null()) == 0
        };
        // all of the job's own station and desktop (user32 does not start a
        // program on less: it exits before main, saying nothing); they are
        // made for this job and hold nothing of SYSTEM's
        const READ_CONTROL: u32 = 0x0002_0000;
        const STATION: u32 = 0x037F | READ_CONTROL;
        const DESKTOP: u32 = 0x01FF | READ_CONTROL;
        let station_name = wide(OsStr::new("commonty-job"));
        let previous = GetProcessWindowStation();
        let station = CreateWindowStationW(station_name.as_ptr(), 0, 0x10000000, std::ptr::null());
        if station.is_null() {
            CloseHandle(token);
            return Err(format!("no window station for the job ({})", GetLastError()));
        }
        // a desktop is made on the calling process's window station
        SetProcessWindowStation(station);
        let desktop = CreateDesktopW(wide(OsStr::new("job")).as_ptr(), std::ptr::null(), std::ptr::null(), 0, 0x10000000, std::ptr::null());
        SetProcessWindowStation(previous);
        if desktop.is_null() || !open_to_runner(station as HANDLE, STATION, &mut sid) || !open_to_runner(desktop as HANDLE, DESKTOP, &mut sid) {
            if !desktop.is_null() {
                CloseDesktop(desktop);
            }
            CloseWindowStation(station);
            CloseHandle(token);
            return Err(format!("the job's desktop was not made for runner ({})", GetLastError()));
        }
        let mut place = wide(OsStr::new("commonty-job\\job"));
        // every process of the steps in one job object, ended with it
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if job.is_null()
            || SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, std::mem::size_of_val(&limits) as u32) == 0
        {
            CloseDesktop(desktop);
            CloseWindowStation(station);
            CloseHandle(token);
            return Err(format!("no job object for the steps ({})", GetLastError()));
        }
        let handles = [GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE)];
        for h in handles {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESTDHANDLES;
        startup.lpDesktop = place.as_mut_ptr();
        startup.hStdInput = handles[0];
        startup.hStdOutput = handles[1];
        startup.hStdError = handles[2];
        let mut process: PROCESS_INFORMATION = std::mem::zeroed();
        let started = CreateProcessAsUserW(
            token,
            std::ptr::null(),
            command.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW | CREATE_SUSPENDED,
            environment.as_ptr() as *const _,
            directory.as_ptr(),
            &startup,
            &mut process,
        );
        CloseHandle(token);
        let close = || {
            CloseHandle(job);
            CloseDesktop(desktop);
            CloseWindowStation(station);
        };
        if started == 0 {
            let error = GetLastError();
            close();
            return Err(format!("the engine did not start as the runner account ({error})"));
        }
        // in the job before it runs a single instruction
        if AssignProcessToJobObject(job, process.hProcess) == 0 {
            let error = GetLastError();
            TerminateProcess(process.hProcess, 1);
            CloseHandle(process.hThread);
            CloseHandle(process.hProcess);
            close();
            return Err(format!("the engine could not be put in its job ({error})"));
        }
        ResumeThread(process.hThread);
        CloseHandle(process.hThread);
        let waited = WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(process.hProcess, &mut code);
        CloseHandle(process.hProcess);
        // whatever the steps left running ends here, before SYSTEM reads
        // what they wrote
        TerminateJobObject(job, 1);
        let mut gone = false;
        for _ in 0..300 {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            if QueryInformationJobObject(job, JobObjectBasicAccountingInformation, &mut info as *mut _ as *mut _, std::mem::size_of_val(&info) as u32, std::ptr::null_mut()) != 0
                && info.ActiveProcesses == 0
            {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        close();
        if waited != WAIT_OBJECT_0 {
            return Err("lost the engine".into());
        }
        if !gone {
            return Err("the steps' processes did not end".into());
        }
        Ok(code as i32)
    }
}

/// Windows' rules for one argument on a command line
#[cfg(windows)]
fn quote(a: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(slashes * 2 + 1));
                quoted.push('"');
                slashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(slashes));
                slashes = 0;
                quoted.push(c);
            }
        }
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}

#[cfg(not(windows))]
pub fn run(_: &Path, _: &[String], _: &[&Path]) -> Result<i32, String> {
    Err("run-as is the Windows guest's".into())
}
