//! Crash reports on this device (docs/design/app.md, Crash reports). With
//! the setting on, the app's panics and native crashes are written here as
//! reports (core's crash.rs says what one may hold), shown at the next start
//! and sent only as the person says. Off, nothing is caught, written or sent
use crate::device::Device;
use commonty_app_core::crash::{self, Report, Waiting};
use commonty_app_core::settings::Settings;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);
static ALWAYS: AtomicBool = AtomicBool::new(false);
static DIR: OnceLock<PathBuf> = OnceLock::new();
static HOOKED: AtomicBool = AtomicBool::new(false);
// the app's own program in memory: frames are kept as offsets into it
static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
// the commit the app was built from: the window's crate's build script
// knows it (app/tauri/build.rs) and says it at start (`set_commit`), so the
// device's crates never rebuild for a new commit
static COMMIT: OnceLock<&'static str> = OnceLock::new();

/// The commit reports name, said once by the app at start
pub fn set_commit(commit: &'static str) {
    let _ = COMMIT.set(commit);
}

/// Where reports go: fleet.json's `crashUrl`, as the app was built
fn url() -> Option<String> {
    let fleet: Value = crate::signin::fleet();
    fleet["crashUrl"].as_str().filter(|u| u.starts_with("https://")).map(|u| u.trim_end_matches('/').to_string())
}

fn platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "x86" => "x86",
        _ => "arm",
    }
}

/// Everything a report says that is not the crash's: the same for each
pub fn template() -> Report {
    Report {
        v: crash::FORMAT,
        app: env!("COMMONTY_APP_VERSION").to_string(),
        commit: COMMIT.get().copied().unwrap_or("unknown").to_string(),
        platform: platform().to_string(),
        arch: arch().to_string(),
        os: Some(crash::os_name(&os()).trim().to_string()).filter(|o| !o.is_empty()).unwrap_or_else(|| platform().into()),
        kind: "panic".into(),
        message: String::new(),
        at: String::new(),
        frames: Vec::new(),
    }
}

// the system's name and version, nothing of the machine's
#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn os() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or_else(|| "Linux".into());
    let kernel = crash::kernel_version(&std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default());
    format!("{name} {kernel}")
}

#[cfg(target_os = "android")]
fn os() -> String {
    let mut buf = [0u8; 92];
    let n = unsafe { libc::__system_property_get(c"ro.build.version.release".as_ptr(), buf.as_mut_ptr().cast()) };
    let v = String::from_utf8_lossy(&buf[..n.clamp(0, 91) as usize]).to_string();
    format!("Android {v}")
}

#[cfg(target_vendor = "apple")]
fn os() -> String {
    let mut buf = [0u8; 64];
    let mut len: libc::size_t = buf.len();
    let ok = unsafe {
        libc::sysctlbyname(c"kern.osproductversion".as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)
    } == 0;
    let v = if ok { String::from_utf8_lossy(&buf[..len.saturating_sub(1).min(63)]).to_string() } else { String::new() };
    format!("{} {v}", if cfg!(target_os = "ios") { "iOS" } else { "macOS" })
}

#[cfg(windows)]
fn os() -> String {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(v: *mut Version) -> i32;
    }
    let mut v = Version { size: std::mem::size_of::<Version>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
    if unsafe { RtlGetVersion(&mut v) } != 0 {
        return "Windows".into();
    }
    format!("Windows {}.{}.{}", v.major, v.minor, v.build)
}

/// The app's version, its commit and the system, as a report names them
pub fn about() -> (String, String, String) {
    let t = template();
    (t.app, t.commit, format!("{} {}", t.os, t.arch))
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn waiting_here() -> Option<Waiting> {
    DIR.get().map(|d| Waiting::new(d))
}

/// At the app's start: the panic hook and the native handlers set (each
/// writes only while the setting is on), a native crash from last time
/// taken in, and the setting applied
pub fn start(app_dir: &Path, settings: &Settings) {
    let dir = app_dir.join("crash");
    if DIR.set(dir.clone()).is_err() {
        return;
    }
    if let Some((base, size)) = native::module() {
        BASE.store(base, Ordering::SeqCst);
        SIZE.store(size, Ordering::SeqCst);
    }
    native::install(&dir, head(&template()));
    hook();
    let w = Waiting::new(&dir);
    w.adopt_native(nanos());
    #[cfg(target_os = "android")]
    adopt_java(&w);
    set(settings);
}

/// The setting as it is now: off drops whatever waits
pub fn set(settings: &Settings) {
    let on = settings.crash_reports;
    ON.store(on, Ordering::SeqCst);
    ALWAYS.store(on && settings.crash_always, Ordering::SeqCst);
    #[cfg(target_os = "android")]
    java_switch(on);
    let Some(w) = waiting_here() else { return };
    if !on {
        w.drop_all();
        return;
    }
    let _ = std::fs::create_dir_all(w.dir());
    if settings.crash_always {
        send_behind();
    }
}

/// Reports for the window to ask about: none while off or sent without asking
pub fn waiting(settings: &Settings) -> usize {
    if !settings.crash_reports || settings.crash_always {
        return 0;
    }
    waiting_here().map(|w| w.count()).unwrap_or(0)
}

fn hook() {
    if HOOKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if ON.load(Ordering::SeqCst) {
            panicked(info);
        }
        before(info);
    }));
}

/// The app ended itself because these services did not finish locking
/// (hooks.rs): a report like a panic's, to wait for the next start
pub fn unfinished_lock(services: &[&'static str]) {
    if !ON.load(Ordering::SeqCst) {
        return;
    }
    if let Some(w) = waiting_here() {
        let _ = w.keep(&unfinished_report(services), nanos());
    }
}

fn unfinished_report(services: &[&'static str]) -> Report {
    let mut r = template();
    r.message = crash::scrub(&format!("the app ended itself: did not finish locking: {}", services.join(" ")), true);
    r
}

fn panicked(info: &std::panic::PanicHookInfo) {
    let Some(w) = waiting_here() else { return };
    let r = panic_report(info.payload(), info.location().map(|l| (l.file(), l.line(), l.column())), frames());
    if w.keep(&r, nanos()).is_ok() && ALWAYS.load(Ordering::SeqCst) {
        send_behind();
    }
}

/// A panic's report: its message scrubbed, where it was raised, the stack
pub fn panic_report(payload: &(dyn std::any::Any + Send), at: Option<(&str, u32, u32)>, frames: Vec<String>) -> Report {
    // text with no values in it reaches the hook as a `&'static str`
    let (message, fixed) = if let Some(s) = payload.downcast_ref::<&'static str>() {
        (s.to_string(), true)
    } else if let Some(s) = payload.downcast_ref::<String>() {
        (s.clone(), false)
    } else {
        (String::new(), false)
    };
    let mut r = template();
    r.kind = "panic".into();
    r.message = crash::scrub(&message, fixed);
    r.at = at
        .map(|(file, line, column)| (crash::source_path(file), line, column))
        .filter(|(file, _, _)| file != "…")
        .map(|(file, line, column)| format!("{file}:{}:{}", line.min(999_999), column.min(999_999)))
        .unwrap_or_default();
    r.frames = frames;
    r
}

// the stack, as offsets into the app's own program
fn frames() -> Vec<String> {
    let mut ips = [0usize; crash::MOST_FRAMES];
    let n = native::capture(&mut ips);
    ips[..n].iter().filter_map(|ip| offset(*ip)).map(|o| format!("+0x{o:x}")).collect()
}

fn offset(ip: usize) -> Option<usize> {
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    (base != 0 && ip > base && ip - base < size).then(|| ip - base)
}

/// The JSON a native crash's report starts with, ready before any crash: the
/// handler adds the signal's name and the frames, allocating nothing
fn head(t: &Report) -> Vec<u8> {
    let s = |v: &str| serde_json::to_string(v).unwrap_or_else(|_| "\"\"".into());
    format!(
        "{{\"v\":{},\"app\":{},\"commit\":{},\"platform\":{},\"arch\":{},\"os\":{},\"kind\":\"crash\",\"message\":\"",
        t.v,
        s(&t.app),
        s(&t.commit),
        s(&t.platform),
        s(&t.arch),
        s(&t.os)
    )
    .into_bytes()
}

// what a native crash's handler writes, in memory set aside before it
struct Out {
    buf: [u8; 8192],
    len: usize,
}

impl Out {
    fn push(&mut self, bytes: &[u8]) {
        let n = bytes.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
    }

    fn hex(&mut self, mut v: usize) {
        let mut digits = [0u8; 16];
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b"0123456789abcdef"[v & 15];
            v >>= 4;
            if v == 0 {
                break;
            }
        }
        self.push(&digits[i..]);
    }

    /// The report: the head, the crash's name, and the frames in the app
    fn report(&mut self, head: &[u8], name: &[u8], ips: &[usize]) {
        self.len = 0;
        self.push(head);
        self.push(name);
        self.push(b"\",\"at\":\"\",\"frames\":[");
        let mut first = true;
        for ip in ips {
            if let Some(o) = offset(*ip) {
                if !first {
                    self.push(b",");
                }
                first = false;
                self.push(b"\"+0x");
                self.hex(o);
                self.push(b"\"");
            }
        }
        self.push(b"]}");
    }
}

struct Shared<T>(std::cell::UnsafeCell<T>);
// only the one crashing thread that wins WRITING touches it
unsafe impl<T> Sync for Shared<T> {}
static OUT: Shared<Out> = Shared(std::cell::UnsafeCell::new(Out { buf: [0; 8192], len: 0 }));
static IPS: Shared<[usize; crash::MOST_FRAMES]> = Shared(std::cell::UnsafeCell::new([0; crash::MOST_FRAMES]));
static WRITING: AtomicBool = AtomicBool::new(false);
static HEAD: OnceLock<Vec<u8>> = OnceLock::new();

#[cfg(unix)]
mod native {
    use super::{Out, HEAD, IPS, ON, OUT, WRITING};
    use std::ffi::{c_int, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::sync::OnceLock;

    const SIGNALS: [(c_int, &[u8]); 5] = [
        (libc::SIGSEGV, b"SIGSEGV"),
        (libc::SIGBUS, b"SIGBUS"),
        (libc::SIGILL, b"SIGILL"),
        (libc::SIGFPE, b"SIGFPE"),
        (libc::SIGABRT, b"SIGABRT"),
    ];
    static PATH: OnceLock<CString> = OnceLock::new();
    // the handler each signal had before ours, called after ours
    static OLD: super::Shared<[std::mem::MaybeUninit<libc::sigaction>; 5]> =
        super::Shared(std::cell::UnsafeCell::new([const { std::mem::MaybeUninit::uninit() }; 5]));

    pub fn install(dir: &Path, head: Vec<u8>) {
        let Ok(path) = CString::new(dir.join(commonty_app_core::crash::NATIVE).as_os_str().as_bytes()) else { return };
        let _ = PATH.set(path);
        let _ = HEAD.set(head);
        // the unwinder's first look at the program, while nothing is broken
        let mut warm = [0usize; 4];
        capture(&mut warm);
        for (i, (sig, _)) in SIGNALS.iter().enumerate() {
            unsafe {
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = handler as *const () as usize;
                // on the thread's spare stack, which Rust sets for its own
                // stack overflow message, so an overflow is reported too
                new.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
                libc::sigemptyset(&mut new.sa_mask);
                libc::sigaction(*sig, &new, (*OLD.0.get())[i].as_mut_ptr());
            }
        }
    }

    extern "C" fn handler(sig: c_int, _: *mut libc::siginfo_t, _: *mut c_void) {
        let at = SIGNALS.iter().position(|(s, _)| *s == sig);
        if let Some(i) = at {
            if ON.load(Ordering::SeqCst) && !WRITING.swap(true, Ordering::SeqCst) {
                unsafe {
                    // a stuck unwind ends the app all the same
                    libc::signal(libc::SIGALRM, libc::SIG_DFL);
                    libc::alarm(3);
                    write(SIGNALS[i].1);
                }
            }
            // the handler before ours (Rust's stack overflow message, the
            // system's own), or the default: the fault comes again to it
            unsafe {
                libc::sigaction(sig, (*OLD.0.get())[i].as_ptr(), std::ptr::null_mut());
            }
        }
    }

    unsafe fn write(name: &[u8]) {
        let (Some(path), Some(head)) = (PATH.get(), HEAD.get()) else { return };
        let ips = &mut *IPS.0.get();
        let n = capture(ips);
        let out: &mut Out = &mut *OUT.0.get();
        out.report(head, name, &ips[..n]);
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC, 0o600);
        if fd >= 0 {
            libc::write(fd, out.buf.as_ptr().cast(), out.len);
            libc::close(fd);
        }
    }

    #[cfg(not(target_arch = "arm"))]
    pub fn capture(out: &mut [usize]) -> usize {
        struct State {
            out: *mut usize,
            len: usize,
            n: usize,
        }
        extern "C" {
            fn _Unwind_Backtrace(trace: extern "C" fn(*mut c_void, *mut c_void) -> c_int, arg: *mut c_void) -> c_int;
            fn _Unwind_GetIP(ctx: *mut c_void) -> usize;
        }
        extern "C" fn each(ctx: *mut c_void, arg: *mut c_void) -> c_int {
            let s = unsafe { &mut *(arg as *mut State) };
            if s.n >= s.len {
                // _URC_NORMAL_STOP
                return 4;
            }
            let ip = unsafe { _Unwind_GetIP(ctx) };
            if ip != 0 {
                unsafe { *s.out.add(s.n) = ip };
                s.n += 1;
            }
            0
        }
        let mut s = State { out: out.as_mut_ptr(), len: out.len(), n: 0 };
        unsafe { _Unwind_Backtrace(each, &mut s as *mut State as *mut c_void) };
        s.n
    }

    #[cfg(target_arch = "arm")]
    pub fn capture(_: &mut [usize]) -> usize {
        0
    }

    /// Where the app's own program is in memory, and how long
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn module() -> Option<(usize, usize)> {
        // from the headers the loader mapped it by, not from the memory map:
        // there a page of nothing may lie between the program's parts (by
        // the linker, and its size), and its file may be mapped again
        struct Find {
            inside: usize,
            found: Option<(usize, usize)>,
        }
        unsafe extern "C" fn each(info: *mut libc::dl_phdr_info, _: libc::size_t, find: *mut c_void) -> libc::c_int {
            // SAFETY: dl_iterate_phdr hands each loaded object's own headers,
            // and `find` back as it was given
            let (info, find) = unsafe { (&*info, &mut *find.cast::<Find>()) };
            let headers = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
            let loaded = headers.iter().filter(|h| h.p_type == libc::PT_LOAD).map(|h| (h.p_vaddr as usize, h.p_memsz as usize));
            find.found = super::loaded_range(info.dlpi_addr as usize, loaded, find.inside);
            find.found.is_some() as libc::c_int
        }
        let mut find = Find { inside: module as *const () as usize, found: None };
        unsafe { libc::dl_iterate_phdr(Some(each), (&mut find as *mut Find).cast()) };
        find.found
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub fn module() -> Option<(usize, usize)> {
        let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
        if unsafe { libc::dladdr(module as *const () as *const c_void, &mut info) } == 0 || info.dli_fbase.is_null() {
            return None;
        }
        let name = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) };
        let size = std::fs::metadata(std::ffi::OsStr::from_bytes(name.to_bytes())).ok()?.len() as usize;
        Some((info.dli_fbase as usize, size))
    }
}

/// From a loaded object's segments (address in the file, length in memory)
/// and where it was put: its whole range, first to last, if `inside` is in one
/// of them
#[cfg(any(target_os = "linux", target_os = "android"))]
fn loaded_range(at: usize, segments: impl Iterator<Item = (usize, usize)>, inside: usize) -> Option<(usize, usize)> {
    let (mut first, mut last, mut ours) = (usize::MAX, 0, false);
    for (address, len) in segments {
        first = first.min(address);
        last = last.max(address + len);
        ours |= inside >= at + address && inside - (at + address) < len;
    }
    ours.then(|| (at + first, last - first))
}

#[cfg(windows)]
mod native {
    use super::{Out, HEAD, IPS, ON, OUT, WRITING};
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *mut Record,
        address: *mut c_void,
    }
    #[repr(C)]
    struct Pointers {
        record: *mut Record,
        context: *mut c_void,
    }
    type Filter = Option<unsafe extern "system" fn(*mut Pointers) -> i32>;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(f: Filter) -> Filter;
        fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut *mut c_void, hash: *mut u32) -> u16;
        fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void, disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn WriteFile(file: *mut c_void, buf: *const u8, len: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    static PATH: OnceLock<Vec<u16>> = OnceLock::new();
    static OLD: AtomicUsize = AtomicUsize::new(0);

    pub fn install(dir: &Path, head: Vec<u8>) {
        let path: Vec<u16> = dir.join(commonty_app_core::crash::NATIVE).as_os_str().encode_wide().chain([0]).collect();
        let _ = PATH.set(path);
        let _ = HEAD.set(head);
        let old = unsafe { SetUnhandledExceptionFilter(Some(filter)) };
        OLD.store(old.map(|f| f as usize).unwrap_or(0), Ordering::SeqCst);
    }

    // the exception's name, or EXCEPTION_ and its code, in `small`
    fn name(code: u32, small: &mut [u8; 18]) -> &[u8] {
        let known: &'static [u8] = match code {
            0xC000_0005 => b"EXCEPTION_ACCESS_VIOLATION",
            0xC000_00FD => b"EXCEPTION_STACK_OVERFLOW",
            0xC000_001D => b"EXCEPTION_ILLEGAL_INSTRUCTION",
            0xC000_0094 => b"EXCEPTION_INT_DIVIDE_BY_ZERO",
            0xC000_0006 => b"EXCEPTION_IN_PAGE_ERROR",
            0x8000_0003 => b"EXCEPTION_BREAKPOINT",
            _ => b"",
        };
        if !known.is_empty() {
            return known;
        }
        small[..10].copy_from_slice(b"EXCEPTION_");
        for (i, d) in small[10..].iter_mut().enumerate() {
            *d = b"0123456789abcdef"[((code >> (28 - 4 * i)) & 15) as usize];
        }
        &small[..]
    }

    unsafe extern "system" fn filter(p: *mut Pointers) -> i32 {
        if ON.load(Ordering::SeqCst) && !WRITING.swap(true, Ordering::SeqCst) {
            write(p);
        }
        let old = OLD.load(Ordering::SeqCst);
        if old != 0 {
            let f = std::mem::transmute::<usize, unsafe extern "system" fn(*mut Pointers) -> i32>(old);
            return f(p);
        }
        // EXCEPTION_CONTINUE_SEARCH: the system ends the app as it would have
        0
    }

    unsafe fn write(p: *mut Pointers) {
        let (Some(path), Some(head)) = (PATH.get(), HEAD.get()) else { return };
        let record = if p.is_null() { std::ptr::null_mut() } else { (*p).record };
        let ips = &mut *IPS.0.get();
        // where it failed first, then the stack the filter runs on
        let mut n = 0;
        if !record.is_null() {
            ips[0] = (*record).address as usize + 1;
            n = 1;
        }
        n += RtlCaptureStackBackTrace(0, (ips.len() - n) as u32, ips[n..].as_mut_ptr().cast(), std::ptr::null_mut()) as usize;
        let mut small = [0u8; 18];
        let name = name(if record.is_null() { 0 } else { (*record).code }, &mut small);
        let out: &mut Out = &mut *OUT.0.get();
        out.report(head, name, &ips[..n]);
        // GENERIC_WRITE, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL
        let h = CreateFileW(path.as_ptr(), 0x4000_0000, 0, std::ptr::null_mut(), 2, 0x80, std::ptr::null_mut());
        if h as isize != -1 && !h.is_null() {
            let mut written = 0u32;
            WriteFile(h, out.buf.as_ptr(), out.len as u32, &mut written, std::ptr::null_mut());
            CloseHandle(h);
        }
    }

    pub fn capture(out: &mut [usize]) -> usize {
        unsafe { RtlCaptureStackBackTrace(0, out.len() as u32, out.as_mut_ptr().cast(), std::ptr::null_mut()) as usize }
    }

    /// Where the app's own program is in memory, and how long (its PE
    /// header's SizeOfImage)
    pub fn module() -> Option<(usize, usize)> {
        let mut h: *mut c_void = std::ptr::null_mut();
        // FROM_ADDRESS | UNCHANGED_REFCOUNT
        let ok = unsafe { GetModuleHandleExW(0x4 | 0x2, module as *const () as *const u16, &mut h) };
        if ok == 0 || h.is_null() {
            return None;
        }
        let base = h as usize;
        unsafe {
            let pe = std::ptr::read_unaligned((base + 0x3c) as *const u32) as usize;
            let size = std::ptr::read_unaligned((base + pe + 24 + 56) as *const u32) as usize;
            Some((base, size))
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod native {
    pub fn install(_: &std::path::Path, _: Vec<u8>) {}
    pub fn capture(_: &mut [usize]) -> usize {
        0
    }
    pub fn module() -> Option<(usize, usize)> {
        None
    }
}

// Android's Java side writes its uncaught exceptions here (Crash.kt) while
// this file says the setting is on
#[cfg(target_os = "android")]
fn java_dir() -> Option<PathBuf> {
    crate::android::files_dir().map(|d| d.join("crash-java"))
}

#[cfg(target_os = "android")]
fn java_switch(on: bool) {
    let Some(dir) = java_dir() else { return };
    if on {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("on"), b"");
    } else {
        let _ = std::fs::remove_file(dir.join("on"));
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "json") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(target_os = "android")]
fn adopt_java(w: &Waiting) {
    let Some(dir) = java_dir() else { return };
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let read: Option<Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let _ = std::fs::remove_file(&path);
        let Some(v) = read else { continue };
        if let Some(r) = java_report(&v) {
            let _ = w.keep(&r, nanos());
        }
    }
}

/// A Java exception as Crash.kt wrote it: its class, never its message,
/// and our own classes' frames
#[cfg(any(target_os = "android", test))]
pub fn java_report(v: &Value) -> Option<Report> {
    let class = v["class"].as_str()?;
    let class_ok = !class.is_empty() && class.len() <= 200 && class.bytes().all(|b| b.is_ascii_alphanumeric() || b"_$.".contains(&b));
    let mut r = template();
    r.kind = "java".into();
    r.message = if class_ok { class.to_string() } else { "…".into() };
    r.frames = v["frames"]
        .as_array()?
        .iter()
        .filter_map(|f| crash::java_frame(f["class"].as_str()?, f["method"].as_str()?, f["line"].as_i64()?))
        .take(crash::MOST_FRAMES)
        .collect();
    Some(r)
}

fn send_behind() {
    let _ = std::thread::Builder::new().name("crash-reports".into()).spawn(|| {
        if let (Some(w), Some(url)) = (waiting_here(), url()) {
            send_all(&w, &url);
        }
    });
}

/// Every report waiting, sent in turn; one that does not go stays for the
/// next start. Sent only while the setting is on
pub fn send_all(w: &Waiting, url: &str) -> usize {
    let mut sent = 0;
    for (name, r) in w.list() {
        if !ON.load(Ordering::SeqCst) || send(url, &r).is_err() {
            break;
        }
        w.remove(&name);
        sent += 1;
    }
    sent
}

/// One report to the crash Worker: the report and nothing else, no
/// account, key or device name
pub fn send(url: &str, r: &Report) -> Result<(), String> {
    if !ON.load(Ordering::SeqCst) {
        return Err("crash reports are off".into());
    }
    crash::check(r)?;
    let body = serde_json::to_vec(r).map_err(|e| e.to_string())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent("commonty-app")
        .build()
        .into();
    let mut a = agent
        .post(&format!("{url}/report"))
        .header("content-type", "application/json")
        .send(&body[..])
        .map_err(|e| format!("the crash service: {e}"))?;
    if a.status().as_u16() != 200 {
        return Err(format!("the crash service refused it: {}", a.body_mut().read_to_string().unwrap_or_default()));
    }
    Ok(())
}

/// The window's `crash` command: the next report to show, then Send,
/// Don't send or Always send
pub fn command(device: &Device, action: &Value) -> Result<Value, String> {
    let settings = device.settings();
    if !settings.crash_reports {
        return Ok(Value::Null);
    }
    let w = waiting_here().ok_or("no crash reports here")?;
    let id = action["id"].as_str().unwrap_or_default();
    let one = || w.list().into_iter().find(|(n, _)| n == id).map(|(_, r)| r).ok_or("that report is gone");
    let url = || url().ok_or("this build names no crash service");
    match action["do"].as_str().unwrap_or_default() {
        "next" => {
            let Some((name, r)) = w.list().into_iter().next() else { return Ok(Value::Null) };
            // seen: Always send may be offered from now on
            if !settings.crash_seen {
                device.change_settings(|s| s.crash_seen = true)?;
            }
            Ok(json!({ "id": name, "report": crash::shown(&r), "left": w.count() }))
        }
        "send" => {
            send(&url()?, &one()?)?;
            w.remove(id);
            Ok(json!({ "left": w.count() }))
        }
        "discard" => {
            w.remove(id);
            Ok(json!({ "left": w.count() }))
        }
        "always" => {
            // offered only once a report has been shown (settings.rs)
            if !device.settings().crash_seen {
                return Err("Always send is offered once a report has been shown".into());
            }
            device.change_settings(|s| {
                s.crash_seen = true;
                s.crash_always = true;
            })?;
            set(&device.settings());
            Ok(json!({ "left": 0 }))
        }
        other => Err(format!("no crash action {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn a_native_report_is_a_report() {
        let t = template();
        let mut out = Out { buf: [0; 8192], len: 0 };
        BASE.store(0x1000, Ordering::SeqCst);
        SIZE.store(0x10_0000, Ordering::SeqCst);
        out.report(&head(&t), b"SIGSEGV", &[0x1234, 0x5, 0x2000_0000, 0x1001]);
        let r: Report = serde_json::from_slice(&out.buf[..out.len]).expect("the handler writes a report");
        assert_eq!(crash::check(&r), Ok(()));
        assert_eq!(r.kind, "crash");
        assert_eq!(r.message, "SIGSEGV");
        assert_eq!(r.frames, vec!["+0x234", "+0x1"], "only frames in the app's own program");
        assert_eq!(r.app, t.app);
    }

    // the segments of Android's built library (app-v0.12): between the first
    // and the code lie three pages of 4 KB that hold nothing
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn the_programs_range_reaches_over_gaps() {
        let library = [(0, 0xf4c818), (0xf50840, 0x1863db0), (0x27b85f0, 0xeda10), (0x28a9868, 0x62c0)];
        let at = 0x7000_0000;
        let whole = Some((at, 0x28a9868 + 0x62c0));
        // wherever in it the question comes from
        for (start, len) in library {
            assert_eq!(loaded_range(at, library.into_iter(), at + start), whole);
            assert_eq!(loaded_range(at, library.into_iter(), at + start + len - 1), whole);
        }
        // not this program's: in a gap, past the end, before it
        for elsewhere in [at + 0xf4e000, at + 0x28a9868 + 0x62c0, at - 1] {
            assert_eq!(loaded_range(at, library.into_iter(), elsewhere), None);
        }
    }

    // this test program itself: every part of it that runs is in the range,
    // and a second mapping of its file (as reading symbols makes) moves nothing
    #[cfg(target_os = "linux")]
    #[test]
    fn the_range_is_the_programs_own_mappings() {
        use std::os::fd::AsRawFd;
        let (base, size) = native::module().unwrap();
        let exe = std::env::current_exe().unwrap();
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let mut code = 0;
        for line in maps.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.get(5).map(std::path::Path::new) != Some(exe.as_path()) || !f[1].contains('x') {
                continue;
            }
            let (s, e) = f[0].split_once('-').unwrap();
            let (s, e) = (usize::from_str_radix(s, 16).unwrap(), usize::from_str_radix(e, 16).unwrap());
            assert!(s >= base && s < base + size && e <= base + size + 0x1_0000, "{line}: outside {base:x}+{size:x}");
            code += 1;
        }
        assert!(code > 0, "no code of this program in the map");
        let file = std::fs::File::open(&exe).unwrap();
        let len = file.metadata().unwrap().len() as usize;
        let again = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        assert_ne!(again, libc::MAP_FAILED);
        assert_eq!(native::module(), Some((base, size)));
        unsafe { libc::munmap(again, len) };
    }

    #[test]
    fn this_system_is_named() {
        let t = template();
        assert_eq!(crash::check(&t), Ok(()), "{t:?}");
        assert!(!t.os.is_empty());
    }

    #[test]
    fn panics_are_scrubbed() {
        let film: Box<dyn std::any::Any + Send> = Box::new(format!("could not play {} for {}", "The Grand Budapest Hotel", "ann@example.org"));
        let r = panic_report(&*film, Some(("/home/ann/src/Commonty/app/tauri/src/movies.rs", 12, 5)), vec![]);
        assert_eq!(r.message, "… not …");
        assert_eq!(r.at, "src/movies.rs:12:5");
        let fixed: Box<dyn std::any::Any + Send> = Box::new("the catalog is gone");
        let r = panic_report(&*fixed, Some(("app/tauri/src/device.rs", 1, 1)), vec![]);
        assert_eq!(r.message, "the catalog is gone");
        assert_eq!(crash::check(&r), Ok(()));
        let r = panic_report(&*fixed, Some(("/home/ann/My Films.rs", 1, 1)), vec![]);
        assert_eq!(r.at, "", "a place that is not ours says nothing");
    }

    #[test]
    fn java_reports_keep_no_message() {
        let v = json!({ "class": "java.lang.IllegalStateException", "frames": [
            { "class": "org.commonty.app.Phone", "method": "save", "line": 42 },
            { "class": "android.app.Activity", "method": "performCreate", "line": 1 },
        ], "message": "ann@example.org" });
        let r = java_report(&v).unwrap();
        assert_eq!(r.message, "java.lang.IllegalStateException");
        assert_eq!(r.frames, vec!["org.commonty.app.Phone.save:42"]);
        assert_eq!(crash::check(&r), Ok(()));
        let r = java_report(&json!({ "class": "/home/ann", "frames": [] })).unwrap();
        assert_eq!(r.message, "…");
    }

    // a stand-in crash service on this computer: what it was sent
    fn service() -> (String, std::sync::mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                // headers, then the body to its length
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(at) = text.find("\r\n\r\n") {
                        let len = text[..at]
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if got.len() >= at + 4 + len || n == 0 {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
                let _ = tx.send(String::from_utf8_lossy(&got).to_string());
            }
        });
        (url, rx)
    }

    fn dir() -> PathBuf {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).unwrap();
        let d = std::env::temp_dir().join(format!("crash-app-{}-{}", std::process::id(), hex::encode(b)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // ON is the whole app's: these tests take turns with it
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn nothing_is_sent_while_off() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir();
        let w = Waiting::new(&d);
        let mut r = template();
        r.message = "SIGSEGV".into();
        r.kind = "crash".into();
        w.keep(&r, 1).unwrap();
        let (url, rx) = service();
        ON.store(false, Ordering::SeqCst);
        assert_eq!(send_all(&w, &url), 0);
        assert!(send(&url, &r).is_err());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "nothing reached the service");
        ON.store(true, Ordering::SeqCst);
        assert_eq!(send_all(&w, &url), 1);
        ON.store(false, Ordering::SeqCst);
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("sent once on");
        let (head, body) = got.split_once("\r\n\r\n").unwrap();
        assert_eq!(serde_json::from_str::<Report>(body).unwrap(), r, "the report and nothing else");
        // no cookie, no key, no name: the headers say only what any request does
        for line in head.lines().skip(1) {
            let name = line.split(':').next().unwrap().to_ascii_lowercase();
            assert!(["host", "user-agent", "content-type", "content-length", "accept", "accept-encoding"].contains(&name.as_str()), "{line}");
        }
        assert!(head.to_ascii_lowercase().contains("user-agent: commonty-app"));
        assert_eq!(w.count(), 0, "sent is no longer waiting");
        let _ = std::fs::remove_dir_all(&d);
    }

    // the hook and the native handler, in a copy of this test program that
    // panics or crashes for real (`child`): reports only while on, and
    // nothing of the person's in them
    fn run_child(mode: &str, on: bool) -> (std::process::ExitStatus, PathBuf) {
        let d = dir();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["crash::tests::child", "--exact", "--nocapture", "--test-threads=1"])
            .env("COMMONTY_CRASH_CHILD", mode)
            .env("COMMONTY_CRASH_DIR", &d)
            .env("COMMONTY_CRASH_ON", if on { "1" } else { "0" })
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        (status, d)
    }

    #[test]
    fn child() {
        let Ok(mode) = std::env::var("COMMONTY_CRASH_CHILD") else { return };
        let d = PathBuf::from(std::env::var("COMMONTY_CRASH_DIR").unwrap());
        let s = Settings { crash_reports: std::env::var("COMMONTY_CRASH_ON").as_deref() == Ok("1"), ..Default::default() };
        start(&d, &s);
        let home = "/home/ann/Films/The Grand Budapest Hotel.mkv";
        match mode.as_str() {
            "panic" => panic!("could not open {home} for ann@example.org"),
            _ => unsafe {
                #[cfg(windows)]
                {
                    // no Windows Error Reporting dialog in the test
                    #[link(name = "kernel32")]
                    extern "system" {
                        fn SetErrorMode(mode: u32) -> u32;
                    }
                    SetErrorMode(0x0002);
                }
                std::ptr::null_mut::<u8>().add(std::hint::black_box(8)).write_volatile(1);
            },
        }
    }

    fn reports(d: &Path) -> Vec<Report> {
        let w = Waiting::new(&d.join("crash"));
        w.adopt_native(1);
        w.list().into_iter().map(|(_, r)| r).collect()
    }

    #[test]
    fn a_panic_is_written_scrubbed_only_while_on() {
        let (status, d) = run_child("panic", true);
        assert!(!status.success());
        let got = reports(&d);
        assert_eq!(got.len(), 1, "{got:?}");
        let r = &got[0];
        assert_eq!(r.kind, "panic");
        assert_eq!(r.message, "… not …");
        let text = serde_json::to_string(r).unwrap();
        for theirs in ["ann", "Budapest", "Films", "mkv", "example"] {
            assert!(!text.contains(theirs), "{theirs} in {text}");
        }
        assert!(r.at.starts_with("app/device/src/crash.rs:") || r.at.starts_with("src/crash.rs:"), "{}", r.at);
        assert!(!r.frames.is_empty(), "the stack, as offsets");
        let (status, d) = run_child("panic", false);
        assert!(!status.success());
        assert!(reports(&d).is_empty(), "off: nothing written");
        assert!(!d.join("crash").join(crash::NATIVE).exists());
    }

    #[test]
    fn a_native_crash_is_written_only_while_on() {
        let (status, d) = run_child("crash", true);
        assert!(!status.success());
        let got = reports(&d);
        assert_eq!(got.len(), 1, "{got:?}");
        let r = &got[0];
        assert_eq!(r.kind, "crash");
        assert!(["SIGSEGV", "SIGBUS", "EXCEPTION_ACCESS_VIOLATION"].contains(&r.message.as_str()), "{}", r.message);
        assert!(!r.frames.is_empty(), "the stack, as offsets");
        assert_eq!(crash::check(r), Ok(()));
        let (status, d) = run_child("crash", false);
        assert!(!status.success());
        assert!(reports(&d).is_empty(), "off: nothing written");
    }
}
