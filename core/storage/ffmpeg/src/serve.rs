//! One video over plain HTTP, for one session (movies.md, Casting and
//! Playing): a TV fetching what is cast, or ffmpeg reading what it
//! converts. It answers exactly one address, `/<token>/v`, with a random
//! 128-bit token, and only to the one peer the session names: the first
//! client's address (a TV), or connections held by one process tree (the
//! ffmpeg this device started; there the token is no secret, as a
//! process's command line is readable by other local users, so the
//! connection's owner is checked instead). Requests are bounded (line and
//! header sizes, header count, a deadline each, connections at once), and
//! the session stops by itself after IDLE with nothing asked. Ranges are
//! answered from the caller's reader, which decrypts, in parts.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const IDLE: Duration = Duration::from_secs(600);
/// The most read from storage at once; a long answer is sent in such parts.
pub const PART: u64 = 4 << 20;
/// The first part of each answer; each after it twice the one before, up to PART.
pub const FIRST_PART: u64 = 64 << 10;
/// A request line or header longer than this ends the connection.
pub const MAX_LINE: u64 = 8 << 10;
pub const MAX_HEADERS: usize = 64;
/// The time a request's line and headers may take to arrive.
pub const DEADLINE: Duration = Duration::from_secs(10);
/// Connections served at once.
pub const MAX_CONN: usize = 8;

/// Reads `len` bytes of the video from `at` (fewer at its end).
pub type Ranges = Arc<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + Send + Sync>;

/// Whom a session answers.
#[derive(Clone)]
pub enum Peer {
    /// the first client's address, and only it after (a TV on the LAN)
    FirstAddress,
    /// loopback sockets held by this process or one under it, its id set
    /// once it is spawned (Linux: elsewhere nothing is answered)
    Process(Arc<OnceLock<u32>>),
    /// loopback sockets held by this user id alone (a box's converter: each
    /// conversion's ffmpeg runs as a user id of its own; Linux)
    Uid(u32),
}

pub struct Session {
    pub url: String,
    stop: Arc<AtomicBool>,
}

impl Session {
    pub fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }
}
impl Drop for Session {
    fn drop(&mut self) { self.stop(); }
}

fn token() -> std::io::Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

struct Shared {
    path: String,
    total: u64,
    kind: &'static str,
    read: Ranges,
    peer: Peer,
    first: Mutex<Option<IpAddr>>,
    last: Mutex<Instant>,
    open: AtomicUsize,
}

/// Serve `total` bytes of `kind` ("video/mp4") on `bind` (127.0.0.1 for
/// ffmpeg, the LAN address for a TV), port chosen by the system.
pub fn start(bind: IpAddr, total: u64, kind: &'static str, read: Ranges, peer: Peer) -> std::io::Result<Session> {
    let listener = TcpListener::bind(SocketAddr::new(bind, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let tok = token()?;
    let host = match bind { IpAddr::V6(a) => format!("[{a}]"), IpAddr::V4(a) => a.to_string() };
    let url = format!("http://{host}:{port}/{tok}/v");
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let shared = Arc::new(Shared { path: format!("/{tok}/v"), total, kind, read, peer, first: Mutex::new(None), last: Mutex::new(Instant::now()), open: AtomicUsize::new(0) });
    std::thread::spawn(move || {
        while !s2.load(Ordering::SeqCst) {
            if shared.last.lock().map(|l| l.elapsed() > IDLE).unwrap_or(true) { break; }
            match listener.accept() {
                Ok((conn, from)) => {
                    // a connection the app handed to its contained ffmpeg
                    // (sandbox.rs): its grant taken now, whatever follows
                    let granted = crate::sandbox::handed(from, port);
                    // over the limit: closed at once
                    if shared.open.fetch_add(1, Ordering::SeqCst) >= MAX_CONN {
                        shared.open.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let sh = shared.clone();
                    std::thread::spawn(move || {
                        let _ = answer(conn, from, port, granted, &sh);
                        sh.open.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
        s2.store(true, Ordering::SeqCst);
    });
    Ok(Session { url, stop })
}

/// What an answer may have read ahead of its reader, in the socket's own
/// buffer: ffmpeg's probe asks for the rest of the film from each place it
/// looks and soon looks elsewhere, and the system's buffer let an answer read
/// megabytes of it from storage first (from a box, a second or more)
pub const AHEAD: usize = 256 << 10;

#[cfg(unix)]
fn little_ahead(conn: &TcpStream) {
    use std::os::fd::AsRawFd;
    let n = AHEAD as libc::c_int;
    // SAFETY: an int option on a socket this function borrows
    unsafe { libc::setsockopt(conn.as_raw_fd(), libc::SOL_SOCKET, libc::SO_SNDBUF, (&n as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t) };
}
#[cfg(not(unix))]
fn little_ahead(_conn: &TcpStream) {}

/// A Range header's first range, clamped to the file: where it starts and
/// how long it is.
pub fn range(header: Option<&str>, total: u64) -> Option<(u64, u64)> {
    if total == 0 { return None; }
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return Some((0, total)) };
    let (a, b) = spec.split(',').next()?.trim().split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (total.saturating_sub(n), total - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        (s, if b.is_empty() { total - 1 } else { b.parse::<u64>().ok()?.min(total - 1) })
    };
    if start > end || start >= total { return None; }
    Some((start, end - start + 1))
}

/// One line of at most MAX_LINE bytes; None at the end, an error past it.
pub fn line(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.by_ref().take(MAX_LINE + 1).read_until(b'\n', &mut buf)?;
    if n == 0 { return Ok(None); }
    if buf.last() != Some(&b'\n') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a line too long or cut short"));
    }
    Ok(Some(String::from_utf8_lossy(&buf).trim_end().to_string()))
}

/// What a request asks: its method, target, Range and whether to close.
pub type Asked = (String, String, Option<String>, bool);

/// A request's line and headers, bounded in size, count and time.
pub fn request(r: &mut impl BufRead, deadline: Instant) -> std::io::Result<Option<Asked>> {
    let Some(first) = line(r)? else { return Ok(None) };
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
    let (mut asked, mut close) = (None, false);
    let mut n = 0;
    loop {
        n += 1;
        if n > MAX_HEADERS || Instant::now() > deadline {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "too many headers, or too slow"));
        }
        let Some(h) = line(r)? else { return Ok(None) };
        if h.is_empty() { break; }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("range") { asked = Some(v.trim().to_string()); }
            if k.eq_ignore_ascii_case("connection") && v.trim().eq_ignore_ascii_case("close") { close = true; }
        }
    }
    Ok(Some((method, target, asked, close)))
}

fn allowed(sh: &Shared, from: SocketAddr, port: u16, granted: bool) -> bool {
    match &sh.peer {
        Peer::FirstAddress => sh.first.lock().map(|mut f| *f.get_or_insert(from.ip()) == from.ip()).unwrap_or(false),
        Peer::Process(pid) => {
            // the process may connect a moment before its id is set
            let until = Instant::now() + Duration::from_secs(2);
            let pid = loop {
                if let Some(p) = pid.get() { break *p; }
                if Instant::now() > until { return false; }
                std::thread::sleep(Duration::from_millis(10));
            };
            if !from.ip().is_loopback() { return false; }
            // a connection the app made and handed to its contained ffmpeg
            // (sandbox.rs, granted at accept) is ffmpeg's
            let until = Instant::now() + Duration::from_secs(1);
            loop {
                if granted || owned_by(pid, from.port(), port) { return true; }
                if Instant::now() > until {
                    // said in the app's log: a refused ffmpeg reads nothing
                    eprintln!("movies: a session refused a connection from {from}: not its ffmpeg's");
                    return false;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Peer::Uid(uid) => from.ip().is_loopback() && socket_uid(from.port(), port) == Some(*uid),
    }
}

fn answer(conn: TcpStream, from: SocketAddr, port: u16, granted: bool, sh: &Shared) -> std::io::Result<()> {
    conn.set_nonblocking(false)?;
    little_ahead(&conn);
    conn.set_read_timeout(Some(DEADLINE))?;
    conn.set_write_timeout(Some(Duration::from_secs(30)))?;
    // the peer first, before a byte of the request is read
    if !allowed(sh, from, port, granted) { return Ok(()); }
    let mut r = BufReader::new(conn.try_clone()?);
    let mut w = conn;
    loop {
        let Some((method, target, asked, close)) = request(&mut r, Instant::now() + DEADLINE)? else { return Ok(()) };
        if target != sh.path || (method != "GET" && method != "HEAD") {
            w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        if let Ok(mut l) = sh.last.lock() { *l = Instant::now(); }
        let total = sh.total;
        // said back when asked to close: ffmpeg 8 otherwise sends its next
        // request down the connection closed here, and what it was reading
        // ends early (a film cut short, nothing after a seek near its end)
        let closing = if close { "Connection: close\r\n" } else { "" };
        let Some((start, len)) = range(asked.as_deref(), total) else {
            write!(w, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n\r\n")?;
            continue;
        };
        write!(w, "HTTP/1.1 206 Partial Content\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{total}\r\nContent-Length: {len}\r\nCache-Control: no-store\r\n{closing}\r\n", sh.kind, start + len - 1)?;
        if method == "GET" {
            // in parts, so a long answer never sits whole in memory; a
            // client that goes away ends it
            // small at first, then larger: ffmpeg's probe reads a little
            // here and there (the header, the index at the end, the
            // cluster it seeks to) and closes each answer early, and each
            // part is read whole from storage before it is sent
            let (mut at, mut step) = (start, FIRST_PART);
            while at < start + len {
                let part = (sh.read)(at, step.min(start + len - at)).map_err(std::io::Error::other)?;
                step = (step * 2).min(PART);
                if part.is_empty() { return Ok(()); }
                w.write_all(&part)?;
                at += part.len() as u64;
                if let Ok(mut l) = sh.last.lock() { *l = Instant::now(); }
            }
        }
        if close { return Ok(()); }
    }
}

/// Whether the loopback connection from `peer_port` to `our_port` is held
/// by `pid` or a process under it (Linux: /proc).
#[cfg(target_os = "linux")]
pub fn owned_by(pid: u32, peer_port: u16, our_port: u16) -> bool {
    let Some(inode) = peer_inode(peer_port, our_port) else { return false };
    let want = format!("socket:[{inode}]");
    tree(pid).into_iter().any(|p| {
        std::fs::read_dir(format!("/proc/{p}/fd")).map(|d| d.flatten().any(|e| std::fs::read_link(e.path()).is_ok_and(|l| l.to_string_lossy() == want))).unwrap_or(false)
    })
}

/// The inode of the peer's socket of the loopback connection from
/// `peer_port` to `our_port` (Linux: /proc/net/tcp).
#[cfg(target_os = "linux")]
pub fn peer_inode(peer_port: u16, our_port: u16) -> Option<u64> {
    let port = |a: &str| a.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok());
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().filter_map(|f| std::fs::read_to_string(f).ok()).find_map(|t| {
        t.lines().skip(1).find_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() > 9 && port(c[1]) == Some(peer_port) && port(c[2]) == Some(our_port)).then(|| c[9].parse().ok()).flatten()
        })
    })
}
#[cfg(not(target_os = "linux"))]
pub fn peer_inode(_peer_port: u16, _our_port: u16) -> Option<u64> { None }

/// The user id holding the loopback connection from `peer_port` to
/// `our_port` (Linux: /proc/net/tcp's uid column).
#[cfg(target_os = "linux")]
pub fn socket_uid(peer_port: u16, our_port: u16) -> Option<u32> {
    let port = |a: &str| a.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok());
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().filter_map(|f| std::fs::read_to_string(f).ok()).find_map(|t| {
        t.lines().skip(1).find_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() > 7 && port(c[1]) == Some(peer_port) && port(c[2]) == Some(our_port)).then(|| c[7].parse().ok()).flatten()
        })
    })
}

#[cfg(not(target_os = "linux"))]
pub fn socket_uid(_peer_port: u16, _our_port: u16) -> Option<u32> { None }

#[cfg(not(target_os = "linux"))]
pub fn owned_by(_pid: u32, _peer_port: u16, _our_port: u16) -> bool { false }

// a process and every process under it
#[cfg(target_os = "linux")]
fn tree(root: u32) -> Vec<u32> {
    let parents: Vec<(u32, u32)> = std::fs::read_dir("/proc").map(|d| d.flatten().filter_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // the parent is the second field after the name, which ends at the last ')'
        let ppid = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
        Some((pid, ppid))
    }).collect()).unwrap_or_default();
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(parents.iter().filter(|(_, pp)| *pp == p).map(|(c, _)| *c));
        i += 1;
    }
    out
}
