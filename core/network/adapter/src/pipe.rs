//! The pipe between the app and the service, and who may be at each end
use crate::{pipe_rights, HELLO};
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::time::Duration;
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub const NAME: &str = r"\\.\pipe\commonty-network-adapter";
/// The account the service runs as
pub const SYSTEM: &str = "S-1-5-18";
// to read and to write, but not to make another end (`pipe_rights`)
const RIGHTS: u32 = 0x12019b;
const BUFFER: u32 = 1 << 20;

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

pub fn os(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xffff)
}

/// A security descriptor made from its text, freed when it goes
pub struct Rights(pub PSECURITY_DESCRIPTOR);

impl Rights {
    pub fn of(sddl: &str) -> io::Result<Rights> {
        let (s, mut sd) = (wide(sddl), PSECURITY_DESCRIPTOR::default());
        // SAFETY: a string that ends in 0, and room for the pointer
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(s.as_ptr()), SDDL_REVISION_1, &mut sd, None) }.map_err(os)?;
        Ok(Rights(sd))
    }
}

impl Drop for Rights {
    fn drop(&mut self) {
        // SAFETY: made by the system for this one owner
        unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
    }
}

fn sid_text(sid: PSID) -> io::Result<String> {
    // SAFETY: a valid SID from the system; its text is copied, then freed
    unsafe {
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut s).map_err(os)?;
        let out = s.to_string();
        LocalFree(Some(HLOCAL(s.0 as *mut _)));
        out.map_err(|_| io::ErrorKind::InvalidData.into())
    }
}

/// The account this program runs as
pub fn me() -> io::Result<String> {
    // SAFETY: this process's own token; the buffer is as long as asked for,
    // and aligned as TOKEN_USER is
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(os)?;
        let mut len = 0;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut b = vec![0u64; (len as usize).div_ceil(8)];
        let r = GetTokenInformation(token, TokenUser, Some(b.as_mut_ptr() as *mut _), len, &mut len);
        let _ = CloseHandle(token);
        r.map_err(os)?;
        sid_text((*(b.as_ptr() as *const TOKEN_USER)).User.Sid)
    }
}

// whose a pipe is, by the system's word
fn owner(h: HANDLE) -> io::Result<String> {
    // SAFETY: an open handle; the descriptor the SID lies in is freed after
    unsafe {
        let (mut sid, mut sd) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
        GetSecurityInfo(h, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut sid), None, None, None, Some(&mut sd))
            .ok()
            .map_err(os)?;
        let out = sid_text(sid);
        LocalFree(Some(HLOCAL(sd.0)));
        out
    }
}

/// The service's side: one end after another, for the person it was set up for
pub struct Door {
    name: String,
    rights: Rights,
    next: NamedPipeServer,
}

impl Door {
    /// Fails when another program has the name already
    pub fn open(name: &str, who: &str) -> io::Result<Door> {
        let rights = Rights::of(&pipe_rights(who))?;
        let next = end(name, &rights, true)?;
        Ok(Door { name: name.into(), rights, next })
    }

    pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        // whoever opened it and was gone before it was listened at: it is made
        // ready for another, or nobody would get in any more
        const GONE: i32 = 232;
        while let Err(e) = self.next.connect().await {
            if e.raw_os_error() != Some(GONE) {
                return Err(e);
            }
            self.next.disconnect()?;
        }
        // the next end before this one is handed on, so the name is never free
        let next = end(&self.name, &self.rights, false)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

fn end(name: &str, rights: &Rights, first: bool) -> io::Result<NamedPipeServer> {
    let mut sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rights.0 .0, bInheritHandle: false.into() };
    // SAFETY: the attributes and the descriptor in them outlive the call
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .in_buffer_size(BUFFER)
            .out_buffer_size(BUFFER)
            .create_with_security_attributes_raw(name, &mut sa as *mut _ as *mut _)
    }
}

/// The app's side: the pipe, when it is `whose`. Another program that took the
/// name first is not spoken to, and could not act as this one
pub async fn connect(name: &str, whose: &str) -> io::Result<NamedPipeClient> {
    const BUSY: i32 = 231;
    for _ in 0..50 {
        match open(name, whose) {
            Err(e) if e.raw_os_error() == Some(BUSY) => tokio::time::sleep(Duration::from_millis(20)).await,
            r => return r,
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn open(name: &str, whose: &str) -> io::Result<NamedPipeClient> {
    let n = wide(name);
    // SAFETY: a string that ends in 0; the handle is closed here, or handed
    // on once as what it is, a pipe opened for overlapped use
    unsafe {
        let how = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        let h = CreateFileW(PCWSTR(n.as_ptr()), RIGHTS, FILE_SHARE_NONE, None, OPEN_EXISTING, how, None).map_err(os)?;
        if owner(h).ok().is_none_or(|t| t != whose) {
            let _ = CloseHandle(h);
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "another program answers in the service's place"));
        }
        NamedPipeClient::from_raw_handle(h.0 as _)
    }
}

/// The first thing said on a connection, within a few seconds
pub async fn hear<S: tokio::io::AsyncRead + Unpin>(s: &mut S) -> io::Result<[u8; HELLO]> {
    use tokio::io::AsyncReadExt;
    let mut h = [0; HELLO];
    tokio::time::timeout(Duration::from_secs(5), s.read_exact(&mut h)).await.map_err(|_| io::ErrorKind::TimedOut)??;
    Ok(h)
}
