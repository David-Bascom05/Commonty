//! The people and programs of a Windows computer, by tokens made here: this
//! account with an administrator's rights and without, at a low integrity
//! level, and another account
use commonty_adapter::pipe::{os, wide, Rights};
use std::future::Future;
use std::os::windows::io::AsRawHandle;
use std::process::Command;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;

pub const LOW: &str = "S-1-16-4096";
const MEDIUM: &str = "S-1-16-8192";
const ADMINISTRATORS: &str = "S-1-5-32-544";
const GROUP_INTEGRITY: u32 = 0x20;

pub fn block_on<T>(f: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

struct Sid(PSID);

impl Sid {
    fn of(s: &str) -> Sid {
        let mut p = PSID::default();
        // SAFETY: a string that ends in 0, and room for the pointer
        unsafe { ConvertStringSidToSidW(PCWSTR(wide(s).as_ptr()), &mut p) }.unwrap();
        Sid(p)
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: made by the system for this one owner
        unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
    }
}

pub struct Token(HANDLE);

// SAFETY: a handle of the process's, good on any thread
unsafe impl Sync for Token {}

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: one owner
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Token {
    /// this program's, as it was started
    pub fn own() -> Token {
        let mut t = HANDLE::default();
        // SAFETY: this process's own token
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut t) }.unwrap();
        Token(t)
    }

    /// The same person's as their programs run: no administrator, no
    /// privileges, medium integrity. What it makes is the person's
    pub fn ordinary(&self) -> Token {
        let admins = Sid::of(ADMINISTRATORS);
        let mut t = HANDLE::default();
        let off = [SID_AND_ATTRIBUTES { Sid: admins.0, Attributes: 0 }];
        // SAFETY: the list outlives the call
        unsafe { CreateRestrictedToken(self.0, DISABLE_MAX_PRIVILEGE, Some(&off), None, None, &mut t) }.unwrap();
        let me = Sid::of(&commonty_adapter::pipe::me().unwrap());
        let owner = TOKEN_OWNER { Owner: me.0 };
        // SAFETY: the structure and the SID in it outlive the call
        unsafe { SetTokenInformation(t, TokenOwner, &owner as *const _ as *const _, size_of::<TOKEN_OWNER>() as u32) }.unwrap();
        // and may be used by them: an administrator's is the administrators'
        let me = commonty_adapter::pipe::me().unwrap();
        let rights = Rights::of(&format!("D:(A;;GA;;;SY)(A;;GA;;;{me})")).unwrap();
        let (mut there, mut acl, mut default) = (Default::default(), std::ptr::null_mut(), Default::default());
        // SAFETY: the list lies in the descriptor, which outlives the call
        unsafe {
            GetSecurityDescriptorDacl(rights.0, &mut there, &mut acl, &mut default).unwrap();
            let dacl = TOKEN_DEFAULT_DACL { DefaultDacl: acl };
            SetTokenInformation(t, TokenDefaultDacl, &dacl as *const _ as *const _, size_of::<TOKEN_DEFAULT_DACL>() as u32).unwrap();
        }
        // the token itself too, which a program looks into to know who it is
        let first = Token(t);
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rights.0 .0, bInheritHandle: false.into() };
        let mut t = HANDLE::default();
        // SAFETY: the attributes and the descriptor in them outlive the call
        unsafe { DuplicateTokenEx(first.0, TOKEN_ALL_ACCESS, Some(&sa), SecurityImpersonation, TokenPrimary, &mut t) }.unwrap();
        Token(t).at(MEDIUM)
    }

    /// The same, administrator or not, but with no privilege in force
    #[allow(dead_code)] // tests/windows.rs alone
    pub fn powerless(&self) -> Token {
        let mut t = HANDLE::default();
        // SAFETY: this token, and room for the other
        unsafe { CreateRestrictedToken(self.0, DISABLE_MAX_PRIVILEGE, None, None, None, &mut t) }.unwrap();
        Token(t)
    }

    pub fn at(self, level: &str) -> Token {
        let l = Sid::of(level);
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: l.0, Attributes: GROUP_INTEGRITY } };
        // SAFETY: as above; the system reads the SID where it lies
        unsafe { SetTokenInformation(self.0, TokenIntegrityLevel, &label as *const _ as *const _, size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(l.0)) }.unwrap();
        self
    }

    /// `f` on a thread that is this token's for as long
    pub fn acts<T: Send>(&self, f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            s.spawn(|| {
                // SAFETY: this thread's own; it ends with the scope
                unsafe { ImpersonateLoggedOnUser(self.0) }.unwrap();
                let r = f();
                unsafe { RevertToSelf() }.unwrap();
                r
            })
            .join()
            .unwrap()
        })
    }

    /// This very program's test `name`, as a program of this token's; what it
    /// ended with
    pub fn runs(&self, name: &str) -> u32 {
        let exe = std::env::current_exe().unwrap();
        let mut line = wide(format!("\"{}\" {name} --exact --nocapture", exe.display()));
        let (out, err) = (HANDLE(std::io::stdout().as_raw_handle()), HANDLE(std::io::stderr().as_raw_handle()));
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESTDHANDLES, hStdOutput: out, hStdError: err, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: strings that end in 0 and outlive the call; each handle closed once
        unsafe {
            for h in [out, err] {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            }
            CreateProcessAsUserW(Some(self.0), PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, true, Default::default(), None, PCWSTR::null(), &si, &mut pi).unwrap();
            let ended = WaitForSingleObject(pi.hProcess, 5 * 60 * 1000);
            let mut code = 1;
            GetExitCodeProcess(pi.hProcess, &mut code).unwrap();
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = (CloseHandle(pi.hThread), CloseHandle(pi.hProcess));
            assert_eq!(ended.0, 0, "{name} goes on");
            code
        }
    }
}

/// Whether an administrator's rights are in it, in force; None: this program's.
/// Asked of a copy from outside: a program may not look into a token it only
/// acts with, unless it is its own
pub fn administrator(t: Option<&Token>) -> bool {
    let (admins, mut is) = (Sid::of(ADMINISTRATORS), windows::core::BOOL::default());
    let copy = t.map(|t| {
        let mut c = HANDLE::default();
        // SAFETY: a token, and room for the other
        unsafe { DuplicateToken(t.0, SecurityIdentification, &mut c) }.unwrap();
        Token(c)
    });
    // SAFETY: a token or none, which is this program's, and room for the answer
    unsafe { CheckTokenMembership(copy.as_ref().map(|c| c.0), admins.0, &mut is) }.unwrap();
    is.as_bool()
}

/// Another account of this computer, an ordinary one, gone when it goes
pub struct Somebody {
    name: String,
    word: String,
}

impl Somebody {
    pub fn new() -> Somebody {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        // `net user` asks a question about a password past 14 characters
        let s = Somebody { name: format!("commonty-{n:08x}"), word: format!("Aa1!{:08x}", !n) };
        assert!(Command::new("net").args(["user", &s.name, &s.word, "/add"]).status().unwrap().success());
        s
    }

    pub fn token(&self) -> Token {
        let (name, word, here, mut t) = (wide(&self.name), wide(&self.word), wide("."), HANDLE::default());
        // SAFETY: strings that end in 0, and room for the handle
        let r = unsafe { LogonUserW(PCWSTR(name.as_ptr()), PCWSTR(here.as_ptr()), PCWSTR(word.as_ptr()), LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, &mut t) };
        r.map_err(os).unwrap();
        Token(t)
    }
}

impl Drop for Somebody {
    fn drop(&mut self) {
        let _ = Command::new("net").args(["user", &self.name, "/delete"]).status();
    }
}
