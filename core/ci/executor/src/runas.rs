//! A Windows job's steps run as the image's `runner` account, a plain user:
//! never SYSTEM or an administrator, so no step reads the job's raw disks
//! (its keys), the registry's licence state or another job's files. The
//! guest side runs as SYSTEM; it hands the engine to this launcher
//! (`commonty-ci-executor run-as ...`), which gives `runner` exactly the job's
//! own files and starts the engine as `runner` with the launcher's own
//! standard handles, so the executor reads its output as before.
use std::path::Path;

/// The account steps run as, and where its password is: set anew at every
/// boot by boot.ps1, readable by SYSTEM and Administrators only
pub const USER: &str = "runner";
pub const PASSWORD: &str = r"C:\ProgramData\Commonty\ci\work\runner.password";

#[cfg(windows)]
pub fn run(engine: &Path, arguments: &[String], allowed: &[&Path], readable: &[&Path]) -> Result<i32, String> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, process::Command};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0},
        Security::{
            Authorization::{SetEntriesInAclW, SetSecurityInfo, EXPLICIT_ACCESS_W, GRANT_ACCESS, SE_WINDOW_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W},
            LogonUserW, LookupAccountNameW, ACL, DACL_SECURITY_INFORMATION, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, NO_INHERITANCE, PSID, SID_NAME_USE,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            StationsAndDesktops::{GetProcessWindowStation, GetThreadDesktop},
            Threading::{
                CreateProcessAsUserW, GetCurrentThreadId, GetExitCodeProcess, WaitForSingleObject, CREATE_NO_WINDOW,
                CREATE_UNICODE_ENVIRONMENT, INFINITE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
            },
        },
    };
    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }
    // what runner may touch: the job's workspace and artifacts (modify),
    // the derived workflow, the guest's settings and its programs (read and
    // run: a step's bash runs the exporter, collect-artifacts)
    for (paths, grant) in [(allowed, format!("{USER}:(OI)(CI)M")), (readable, format!("{USER}:(RX)"))] {
        for path in paths {
            let status = Command::new("icacls")
                .arg(path)
                .args(["/grant:r", &grant, "/T", "/Q"])
                // this launcher's stdout is the engine's: icacls says nothing there
                .stdout(std::process::Stdio::null())
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("could not give the runner account the job's files".into());
            }
        }
    }
    // traversal only, down to them
    for path in allowed.iter().chain(readable) {
        let mut parent = path.parent();
        while let Some(p) = parent {
            if p.parent().is_none() {
                break;
            }
            let _ = Command::new("icacls")
                .arg(p)
                .args(["/grant", &format!("{USER}:(RX)"), "/Q"])
                .stdout(std::process::Stdio::null())
                .status();
            parent = p.parent();
        }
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
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let (user, domain, secret) = (wide(OsStr::new(USER)), wide(OsStr::new(".")), zeroize::Zeroizing::new(wide(OsStr::new(password.trim()))));
    let (mut command, directory) = (wide(OsStr::new(&line)), wide(cwd.as_os_str()));
    unsafe {
        // SYSTEM cannot use CreateProcessWithLogonW: log runner on and
        // start the engine with its token
        let mut token: HANDLE = std::ptr::null_mut();
        if LogonUserW(user.as_ptr(), domain.as_ptr(), secret.as_ptr(), LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, &mut token) == 0 {
            return Err(format!("the runner account did not log on ({})", GetLastError()));
        }
        // the service's window station and desktop, opened to runner, or
        // its programs fail to start (user32 needs them)
        let mut sid = vec![0u8; 256];
        let mut sid_len = sid.len() as u32;
        let mut dom = vec![0u16; 256];
        let mut dom_len = dom.len() as u32;
        let mut kind: SID_NAME_USE = 0;
        if LookupAccountNameW(std::ptr::null(), user.as_ptr(), sid.as_mut_ptr() as PSID, &mut sid_len, dom.as_mut_ptr(), &mut dom_len, &mut kind) == 0 {
            CloseHandle(token);
            return Err(format!("the runner account has no SID ({})", GetLastError()));
        }
        for object in [GetProcessWindowStation() as HANDLE, GetThreadDesktop(GetCurrentThreadId()) as HANDLE] {
            let access = EXPLICIT_ACCESS_W {
                grfAccessPermissions: 0x10000000, // GENERIC_ALL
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
            if SetEntriesInAclW(1, &access, std::ptr::null(), &mut acl) == 0 {
                SetSecurityInfo(object, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), acl, std::ptr::null());
            }
        }
        let handles = [GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE)];
        for h in handles {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESTDHANDLES;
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
            CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            environment.as_ptr() as *const _,
            directory.as_ptr(),
            &startup,
            &mut process,
        );
        CloseHandle(token);
        if started == 0 {
            return Err(format!("the engine did not start as the runner account ({})", GetLastError()));
        }
        CloseHandle(process.hThread);
        if WaitForSingleObject(process.hProcess, INFINITE) != WAIT_OBJECT_0 {
            CloseHandle(process.hProcess);
            return Err("lost the engine".into());
        }
        let mut code = 1u32;
        GetExitCodeProcess(process.hProcess, &mut code);
        CloseHandle(process.hProcess);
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
pub fn run(_: &Path, _: &[String], _: &[&Path], _: &[&Path]) -> Result<i32, String> {
    Err("run-as is the Windows guest's".into())
}
