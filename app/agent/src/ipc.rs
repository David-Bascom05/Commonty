//! The agent's one door on this computer (docs/design/agent.md, How it
//! talks): a Unix socket in a folder only this user can open, or on Windows
//! a named pipe whose ACL grants this user alone. Whoever connects is
//! checked by the kernel's word (uid, or the token's user) before a byte is
//! read; the command checks the other end is this user's too
use std::io::{self, Read, Write};

/// A connection as a reader and a writer, for a thread each
pub type Halves = (Box<dyn Read + Send>, Box<dyn Write + Send>);
use std::path::PathBuf;

/// Where a command finds the agent: `COMMONTY_AGENT` (the tests' own
/// agents), else the system's place for this user
pub fn address() -> io::Result<PathBuf> {
    if let Some(a) = std::env::var_os("COMMONTY_AGENT") {
        return Ok(PathBuf::from(a));
    }
    default_address()
}

/// The caller as the kernel names it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
}

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.to_string())
}

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use win::*;

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    /// Linux: `$XDG_RUNTIME_DIR/commonty/agent.sock`; Mac: the user's own
    /// temporary folder. Never a place another user can reach
    #[cfg(not(target_os = "macos"))]
    pub fn default_address() -> io::Result<PathBuf> {
        let run = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| refused("XDG_RUNTIME_DIR is not set: there is no private place for the agent"))?;
        Ok(run.join("commonty").join("agent.sock"))
    }

    #[cfg(target_os = "macos")]
    pub fn default_address() -> io::Result<PathBuf> {
        // _CS_DARWIN_USER_TEMP_DIR: /var/folders/…/T/, this user's alone
        const CS_DARWIN_USER_TEMP_DIR: libc::c_int = 65537;
        let mut buf = vec![0u8; 1024];
        let n = unsafe { libc::confstr(CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
        if n == 0 || n > buf.len() {
            return Err(refused("this user has no temporary folder of its own"));
        }
        buf.truncate(n - 1);
        let dir = PathBuf::from(String::from_utf8(buf).map_err(|_| refused("an odd temporary folder"))?);
        Ok(dir.join("commonty").join("agent.sock"))
    }

    fn me() -> u32 {
        unsafe { libc::geteuid() }
    }

    /// The folder: made 0700 if new; one already there must be ours and a
    /// folder (not a link), and is made 0700 again
    fn private_dir(dir: &Path) -> io::Result<()> {
        match std::fs::symlink_metadata(dir) {
            Ok(m) => {
                if !m.file_type().is_dir() || m.uid() != me() {
                    return Err(refused(&format!("{} is not this user's own folder", dir.display())));
                }
                if m.mode() & 0o077 != 0 {
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
                }
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::DirBuilder::new().mode(0o700).create(dir)?;
                // the umask cannot widen it; a race that made it someone
                // else's is caught here
                let m = std::fs::symlink_metadata(dir)?;
                if !m.file_type().is_dir() || m.uid() != me() || m.mode() & 0o077 != 0 {
                    return Err(refused(&format!("{} is not this user's own folder", dir.display())));
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn peer_of(s: &UnixStream) -> io::Result<(u32, u32)> {
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut _ as *mut libc::c_void,
                &mut len,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((cred.uid, cred.pid as u32))
    }

    // no program but this app runs on an iPhone: whoever asks is refused
    #[cfg(target_os = "ios")]
    fn peer_of(_: &UnixStream) -> io::Result<(u32, u32)> {
        Err(refused("an iPhone has no other programs"))
    }

    #[cfg(target_os = "macos")]
    fn peer_of(s: &UnixStream) -> io::Result<(u32, u32)> {
        const SOL_LOCAL: libc::c_int = 0;
        const LOCAL_PEERPID: libc::c_int = 2;
        let (mut uid, mut gid) = (0, 0);
        if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(s.as_raw_fd(), SOL_LOCAL, LOCAL_PEERPID, &mut pid as *mut _ as *mut libc::c_void, &mut len)
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((uid, pid as u32))
    }

    #[derive(Debug)]
    pub struct Stream(UnixStream);

    impl Read for Stream {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Stream {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    // both ways, each by itself: asked for both at once, a Mac shuts neither
    // when the other end has shut its own side already
    fn end(s: &UnixStream) {
        let _ = s.shutdown(std::net::Shutdown::Read);
        let _ = s.shutdown(std::net::Shutdown::Write);
    }

    /// Ends a connection from another thread
    pub struct Closer(Option<UnixStream>);

    impl Closer {
        pub fn close(&self) {
            if let Some(s) = &self.0 {
                end(s);
            }
        }
    }

    /// Whether the other end has gone, asked from another thread while
    /// its request is served: a program that stopped has its work stopped
    pub struct Watcher(Option<UnixStream>);

    impl Watcher {
        pub fn gone(&self) -> bool {
            let Some(s) = &self.0 else { return false };
            let mut b = [0u8; 1];
            // a look, taking nothing: 0 is the other end closed
            let n = unsafe { libc::recv(s.as_raw_fd(), b.as_mut_ptr().cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) };
            match n {
                0 => true,
                n if n > 0 => false,
                _ => !matches!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted),
            }
        }
    }

    impl Stream {
        pub fn watcher(&self) -> Watcher {
            Watcher(self.0.try_clone().ok())
        }
        pub fn closer(&self) -> Closer {
            Closer(self.0.try_clone().ok())
        }
        pub fn set_read_timeout(&self, t: Option<std::time::Duration>) -> io::Result<()> {
            self.0.set_read_timeout(t)
        }
        /// The connection as a reader and a writer, each for a thread of its
        /// own; the writer dropped says the end to the other side
        pub fn halves(&self) -> io::Result<super::Halves> {
            Ok((Box::new(self.0.try_clone()?), Box::new(WriteHalf(self.0.try_clone()?))))
        }
    }

    struct WriteHalf(UnixStream);

    impl Write for WriteHalf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    impl Drop for WriteHalf {
        fn drop(&mut self) {
            let _ = self.0.shutdown(std::net::Shutdown::Write);
        }
    }

    pub struct Listener {
        l: UnixListener,
        path: PathBuf,
    }

    impl Listener {
        /// Listening at `path`, in a folder of this user's alone. A socket
        /// left there by an agent that ended is replaced; one that answers
        /// is another agent running, and this one does not start
        pub fn bind(path: &Path) -> io::Result<Listener> {
            let dir = path.parent().ok_or_else(|| refused("no folder"))?;
            private_dir(dir)?;
            Self::bind_in(path)
        }

        fn bind_in(path: &Path) -> io::Result<Listener> {
            if let Ok(m) = std::fs::symlink_metadata(path) {
                if !m.file_type().is_socket() {
                    return Err(refused(&format!("{} is not a socket", path.display())));
                }
                if UnixStream::connect(path).is_ok() {
                    return Err(io::Error::new(io::ErrorKind::AddrInUse, "another Commonty is already answering here"));
                }
                std::fs::remove_file(path)?;
            }
            let l = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            Ok(Listener { l, path: path.to_path_buf() })
        }

        /// For the test of another user only: a socket anyone may reach,
        /// so that the uid check is what refuses them
        #[cfg(test)]
        pub(crate) fn bind_open(path: &Path) -> io::Result<Listener> {
            let l = Self::bind_in(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o777))?;
            Ok(l)
        }

        /// The next caller of this user. Another user's connection is
        /// closed before anything is read from it, and is an error here
        pub fn accept(&self) -> io::Result<(Stream, Peer)> {
            let (s, _) = self.l.accept()?;
            let (uid, pid) = peer_of(&s).inspect_err(|_| end(&s))?;
            if uid != me() {
                end(&s);
                return Err(refused(&format!("refused a connection from another user (uid {uid})")));
            }
            Ok((Stream(s), Peer { pid }))
        }

        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// The command's side: the agent at `path`, its folder and its process
    /// both this user's
    pub fn connect(path: &Path) -> io::Result<Stream> {
        let dir = path.parent().ok_or_else(|| refused("no folder"))?;
        let m = std::fs::symlink_metadata(dir)?;
        if !m.file_type().is_dir() || m.uid() != me() || m.mode() & 0o022 != 0 {
            return Err(refused(&format!("{} is not this user's own folder", dir.display())));
        }
        let s = UnixStream::connect(path)?;
        let (uid, _) = peer_of(&s)?;
        if uid != me() {
            return Err(refused("the agent answering is another user's"));
        }
        Ok(Stream(s))
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId, PeekNamedPipe, WaitNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    fn os(e: windows::core::Error) -> io::Error {
        io::Error::from_raw_os_error(e.code().0 & 0xffff)
    }

    /// A process's user, as its token says, in a buffer holding TOKEN_USER
    fn token_user(process: HANDLE) -> io::Result<Vec<u8>> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token).map_err(os)?;
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            let mut buf = vec![0u8; len as usize];
            let r = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), len, &mut len);
            let _ = CloseHandle(token);
            r.map_err(os)?;
            Ok(buf)
        }
    }

    fn me() -> io::Result<Vec<u8>> {
        token_user(unsafe { GetCurrentProcess() })
    }

    /// Whether process `pid` runs as this user
    pub(crate) fn same_user(pid: u32) -> bool {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let theirs = token_user(h);
            let _ = CloseHandle(h);
            let (Ok(a), Ok(b)) = (theirs, me()) else {
                return false;
            };
            let a = &*(a.as_ptr() as *const TOKEN_USER);
            let b = &*(b.as_ptr() as *const TOKEN_USER);
            EqualSid(a.User.Sid, b.User.Sid).is_ok()
        }
    }

    fn my_sid_string() -> io::Result<String> {
        let buf = me()?;
        unsafe {
            let u = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut s = PWSTR::null();
            ConvertSidToStringSidW(u.User.Sid, &mut s).map_err(os)?;
            let out = s.to_string().map_err(|_| refused("an odd SID"));
            let _ = LocalFree(Some(HLOCAL(s.0 as *mut _)));
            out
        }
    }

    /// `\\.\pipe\commonty-agent-<SID>`
    pub fn default_address() -> io::Result<PathBuf> {
        Ok(PathBuf::from(format!(r"\\.\pipe\commonty-agent-{}", my_sid_string()?)))
    }

    #[derive(Debug)]
    pub struct Stream(std::fs::File);

    impl Read for Stream {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            match self.0.read(b) {
                // the other end closed: the end of the stream
                Err(e) if e.raw_os_error() == Some(109) => Ok(0),
                r => r,
            }
        }
    }
    impl Write for Stream {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    /// Ends a connection from another thread: the pipe disconnected under it
    pub struct Closer(isize, bool);

    impl Closer {
        pub fn close(&self) {
            if !self.1 {
                return;
            }
            // Windows does one thing at a time on such a pipe: to disconnect it
            // waits for a read under way, which ends when the program says
            // something. So reads are cancelled for as long as that takes
            let (h, done) = (self.0, std::sync::atomic::AtomicBool::new(false));
            let cancel = || unsafe {
                let _ = windows::Win32::System::IO::CancelIoEx(HANDLE(h as *mut _), None);
            };
            std::thread::scope(|s| {
                let _ = std::thread::Builder::new().spawn_scoped(s, || {
                    while !done.load(std::sync::atomic::Ordering::SeqCst) {
                        cancel();
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                });
                cancel();
                let _ = unsafe { DisconnectNamedPipe(HANDLE(h as *mut _)) };
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
    }

    /// Whether the other end has gone, asked from another thread while
    /// its request is served: a program that stopped has its work stopped
    pub struct Watcher(isize);

    impl Watcher {
        pub fn gone(&self) -> bool {
            let mut avail = 0u32;
            // a look, taking nothing: a pipe whose other end closed fails it
            unsafe { PeekNamedPipe(HANDLE(self.0 as *mut _), None, 0, None, Some(&mut avail), None).is_err() }
        }
    }

    impl Stream {
        pub fn watcher(&self) -> Watcher {
            Watcher(self.0.as_raw_handle() as isize)
        }
        pub fn closer(&self) -> Closer {
            Closer(self.0.as_raw_handle() as isize, true)
        }
        pub fn set_read_timeout(&self, _t: Option<std::time::Duration>) -> io::Result<()> {
            Ok(())
        }
        /// Not here: a pipe opened for blocking calls cannot read on one
        /// thread while it writes on another
        pub fn halves(&self) -> io::Result<super::Halves> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "not on Windows yet"))
        }
    }

    pub struct Listener {
        name: Vec<u16>,
        sddl: Vec<u16>,
        path: PathBuf,
        // the next instance, made before the last is handed off, so the
        // name is never free for another process to take
        pending: std::sync::Mutex<Option<isize>>,
    }

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Listener> {
            let sddl = format!("D:P(A;;GA;;;{})", my_sid_string()?);
            let l = Listener {
                name: wide(path.as_os_str()),
                sddl: wide(std::ffi::OsStr::new(&sddl)),
                path: path.to_path_buf(),
                pending: std::sync::Mutex::new(None),
            };
            // the first instance now, and kept: another process holding the
            // name is found at once
            let h = l.instance(true)?;
            *l.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(h.0 as isize);
            Ok(l)
        }

        fn instance(&self, first: bool) -> io::Result<HANDLE> {
            unsafe {
                let mut sd = PSECURITY_DESCRIPTOR::default();
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PCWSTR(self.sddl.as_ptr()),
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )
                .map_err(os)?;
                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: sd.0,
                    bInheritHandle: false.into(),
                };
                let mut mode: FILE_FLAGS_AND_ATTRIBUTES = PIPE_ACCESS_DUPLEX;
                if first {
                    mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
                }
                let h = CreateNamedPipeW(
                    PCWSTR(self.name.as_ptr()),
                    mode,
                    PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    1 << 16,
                    1 << 16,
                    0,
                    Some(&sa),
                );
                let _ = LocalFree(Some(HLOCAL(sd.0)));
                if h.is_invalid() {
                    return Err(io::Error::last_os_error());
                }
                Ok(h)
            }
        }

        pub fn accept(&self) -> io::Result<(Stream, Peer)> {
            let taken = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
            let h = match taken {
                Some(h) => HANDLE(h as *mut _),
                None => self.instance(false)?,
            };
            unsafe {
                if let Err(e) = ConnectNamedPipe(h, None) {
                    if e.code() != ERROR_PIPE_CONNECTED.to_hresult() {
                        let _ = CloseHandle(h);
                        return Err(os(e));
                    }
                }
                if let Ok(next) = self.instance(false) {
                    *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(next.0 as isize);
                }
                let mut pid = 0u32;
                let r = GetNamedPipeClientProcessId(h, &mut pid);
                if r.is_err() || !same_user(pid) {
                    let _ = DisconnectNamedPipe(h);
                    let _ = CloseHandle(h);
                    return Err(refused("refused a connection from another user"));
                }
                Ok((Stream(std::fs::File::from_raw_handle(h.0 as _)), Peer { pid }))
            }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        /// The pipe's ACL, as SDDL: this user alone
        pub fn acl(&self) -> String {
            String::from_utf16_lossy(&self.sddl[..self.sddl.len() - 1])
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            if let Some(h) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
                unsafe {
                    let _ = CloseHandle(HANDLE(h as *mut _));
                }
            }
        }
    }

    /// The command's side: the pipe, whose server must be a process of
    /// this user, and which may only identify this command, never act as it
    pub fn connect(path: &Path) -> io::Result<Stream> {
        let name = wide(path.as_os_str());
        for _ in 0..50 {
            let r = unsafe {
                CreateFileW(
                    PCWSTR(name.as_ptr()),
                    (GENERIC_READ | GENERIC_WRITE).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    None,
                )
            };
            match r {
                Ok(h) => unsafe {
                    let mut pid = 0u32;
                    if GetNamedPipeServerProcessId(h, &mut pid).is_err() || !same_user(pid) {
                        let _ = CloseHandle(h);
                        return Err(refused("the agent answering is another user's"));
                    }
                    return Ok(Stream(std::fs::File::from_raw_handle(h.0 as _)));
                },
                Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => unsafe {
                    let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), 200);
                },
                Err(e) => return Err(os(e)),
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "the agent is busy"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The app locks while a program is connected and silent, as a browser is
    // between two questions: its connection ends at once, and nobody waits for
    // the program to say something first
    #[test]
    fn a_silent_connection_is_cut_at_once() {
        let _tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let path = _tmp.path().join("agent").join("agent.sock");
        #[cfg(windows)]
        let path = PathBuf::from(format!(r"\\.\pipe\commonty-agent-cut-{}", std::process::id()));
        let l = Listener::bind(&path).unwrap();
        let p2 = path.clone();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        // gone by itself after a while, so that a cut that waits for it ends too
        let program = std::thread::spawn(move || {
            let s = connect(&p2).unwrap();
            let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
            drop(s);
        });
        let (mut s, _) = l.accept().unwrap();
        let closer = s.closer();
        let reader = std::thread::spawn(move || {
            let read = s.read(&mut [0u8; 8]);
            (matches!(read, Ok(0) | Err(_)), s)
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        let t0 = std::time::Instant::now();
        closer.close();
        let (ended, s) = reader.join().unwrap();
        let took = t0.elapsed();
        drop(s);
        let _ = tx.send(());
        program.join().unwrap();
        assert!(ended);
        assert!(took < std::time::Duration::from_secs(2), "cut only after {took:?}");
    }

    // A program killed while its request is served: the app sees it gone
    // (its work is stopped, server.rs), and not before
    #[test]
    fn the_app_sees_a_program_go() {
        let _tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let path = _tmp.path().join("agent").join("agent.sock");
        #[cfg(windows)]
        let path = PathBuf::from(format!(r"\\.\pipe\commonty-agent-gone-{}", std::process::id()));
        let l = Listener::bind(&path).unwrap();
        let p2 = path.clone();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let mut s = connect(&p2).unwrap();
            s.write_all(b"req").unwrap();
            rx.recv().unwrap();
            drop(s);
        });
        let (mut s, _) = l.accept().unwrap();
        let mut b = [0u8; 3];
        s.read_exact(&mut b).unwrap();
        let w = s.watcher();
        assert!(!w.gone(), "still there while it waits for its answer");
        tx.send(()).unwrap();
        t.join().unwrap();
        let t0 = std::time::Instant::now();
        while !w.gone() {
            assert!(t0.elapsed() < std::time::Duration::from_secs(2), "the program's end was not seen");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn this_user_connects_and_both_ends_are_checked() {
        let _tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let path = _tmp.path().join("agent").join("agent.sock");
        #[cfg(windows)]
        let path = PathBuf::from(format!(r"\\.\pipe\commonty-agent-test-{}", std::process::id()));
        let l = Listener::bind(&path).unwrap();
        let p2 = path.clone();
        let t = std::thread::spawn(move || {
            let mut s = connect(&p2).unwrap();
            s.write_all(b"ping").unwrap();
            let mut b = [0u8; 4];
            s.read_exact(&mut b).unwrap();
            b
        });
        let (mut s, peer) = l.accept().unwrap();
        assert_eq!(peer.pid, std::process::id(), "the caller's pid, from the kernel");
        let mut b = [0u8; 4];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"ping");
        s.write_all(b"pong").unwrap();
        assert_eq!(&t.join().unwrap(), b"pong");
        // a second agent does not take the place of the first
        assert!(Listener::bind(&path).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        #[cfg(windows)]
        assert!(l.acl().starts_with("D:P(A;;GA;;;S-1-5-"), "{}", l.acl());
        drop(l);
        assert!(connect(&path).is_err(), "nothing answers once it is gone");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_another_can_write_is_not_trusted_by_the_command() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("open");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        let _l = Listener::bind_open(&dir.join("agent.sock")).unwrap();
        assert_eq!(connect(&dir.join("agent.sock")).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    /// Another user is refused by the kernel's word: run where `sudo -n -u
    /// nobody` works (GitHub's Linux and Mac runners); said and skipped
    /// elsewhere
    #[cfg(unix)]
    #[test]
    fn another_user_is_refused_before_anything_is_read() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let can = Command::new("sudo").args(["-n", "-u", "nobody", "true"]).output().is_ok_and(|o| o.status.success());
        let python = Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success());
        if !can || !python {
            // GitHub's runners have both: there it must run, never skip
            assert!(std::env::var_os("CI").is_none(), "another user: no `sudo -n -u nobody` or python3 on CI");
            eprintln!("another user: skipped, no `sudo -n -u nobody` or python3 here");
            return;
        }
        let base = PathBuf::from("/tmp").join(format!("commonty-agent-uid-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o777)).unwrap();
        let path = base.join("agent.sock");
        let l = Listener::bind_open(&path).unwrap();
        let script = format!(
            "import socket,sys\ns=socket.socket(socket.AF_UNIX)\ns.connect({:?})\n\
             try:\n  s.sendall(b'J\\x00\\x00\\x00\\x02{{}}')\n  d=s.recv(10)\nexcept OSError:\n  d=b''\n\
             sys.stdout.write('answered' if d else 'closed')\n",
            path.display().to_string()
        );
        let child = Command::new("sudo")
            .args(["-n", "-u", "nobody", "python3", "-c", &script])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let refused = l.accept();
        let out = child.wait_with_output().unwrap();
        let err = refused.expect_err("another user's connection is refused");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(err.to_string().contains("another user"), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "closed", "{}", String::from_utf8_lossy(&out.stderr));
        drop(l);
        let _ = std::fs::remove_dir(&base);
    }
}
