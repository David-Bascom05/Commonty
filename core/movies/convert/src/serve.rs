//! One video over plain HTTP, for one session (movies.md, Casting and
//! Playing): a TV fetching what is cast, or ffmpeg reading what it
//! converts. It answers exactly one address, `/<token>/v`, with a random
//! 128-bit token; after the first fetch only that client's address; only
//! while the session lasts, and it stops by itself after IDLE with nothing
//! asked. Ranges are answered from the caller's reader, which decrypts.
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const IDLE: Duration = Duration::from_secs(600);
/// The most read from storage at once; a long answer is sent in such parts.
pub const PART: u64 = 4 << 20;

/// Reads `len` bytes of the video from `at` (fewer at its end).
pub type Ranges = Arc<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + Send + Sync>;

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
    getrandom::fill(&mut b).map_err(std::io::Error::other)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Serve `total` bytes of `kind` ("video/mp4") on `bind` (127.0.0.1 for
/// ffmpeg, the LAN address for a TV), port chosen by the system.
pub fn start(bind: IpAddr, total: u64, kind: &'static str, read: Ranges) -> std::io::Result<Session> {
    let listener = TcpListener::bind(SocketAddr::new(bind, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let tok = token()?;
    let host = match bind { IpAddr::V6(a) => format!("[{a}]"), IpAddr::V4(a) => a.to_string() };
    let url = format!("http://{host}:{port}/{tok}/v");
    let stop = Arc::new(AtomicBool::new(false));
    let (s2, path) = (stop.clone(), format!("/{tok}/v"));
    let client: Arc<Mutex<Option<IpAddr>>> = Arc::default();
    let last = Arc::new(Mutex::new(Instant::now()));
    std::thread::spawn(move || {
        while !s2.load(Ordering::SeqCst) {
            if last.lock().map(|l| l.elapsed() > IDLE).unwrap_or(true) { break; }
            match listener.accept() {
                Ok((conn, from)) => {
                    let (path, read, client, last) = (path.clone(), read.clone(), client.clone(), last.clone());
                    std::thread::spawn(move || { let _ = answer(conn, from.ip(), &path, total, kind, &read, &client, &last); });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
        s2.store(true, Ordering::SeqCst);
    });
    Ok(Session { url, stop })
}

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

#[allow(clippy::too_many_arguments)]
fn answer(conn: TcpStream, from: IpAddr, path: &str, total: u64, kind: &str, read: &Ranges, client: &Mutex<Option<IpAddr>>, last: &Mutex<Instant>) -> std::io::Result<()> {
    conn.set_nonblocking(false)?;
    conn.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(conn.try_clone()?);
    let mut w = conn;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 { return Ok(()); }
        let mut parts = line.split_whitespace();
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let mut asked = None;
        let mut close = false;
        loop {
            let mut h = String::new();
            if r.read_line(&mut h)? == 0 { return Ok(()); }
            let h = h.trim_end();
            if h.is_empty() { break; }
            if let Some((k, v)) = h.split_once(':') {
                if k.eq_ignore_ascii_case("range") { asked = Some(v.trim().to_string()); }
                if k.eq_ignore_ascii_case("connection") && v.trim().eq_ignore_ascii_case("close") { close = true; }
            }
        }
        // the session's one address, and after its first fetch, one client
        let allowed = target == path && (method == "GET" || method == "HEAD") && {
            let mut c = client.lock().map_err(|_| std::io::Error::other("lock"))?;
            *c.get_or_insert(from) == from
        };
        if !allowed {
            w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        if let Ok(mut l) = last.lock() { *l = Instant::now(); }
        let Some((start, len)) = range(asked.as_deref(), total) else {
            write!(w, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n\r\n")?;
            continue;
        };
        write!(w, "HTTP/1.1 206 Partial Content\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{total}\r\nContent-Length: {len}\r\nCache-Control: no-store\r\n\r\n", start + len - 1)?;
        if method == "GET" {
            // in parts, so a long answer never sits whole in memory; a
            // client that goes away ends it
            let mut at = start;
            while at < start + len {
                let part = read(at, PART.min(start + len - at)).map_err(std::io::Error::other)?;
                if part.is_empty() { return Ok(()); }
                w.write_all(&part)?;
                at += part.len() as u64;
                if let Ok(mut l) = last.lock() { *l = Instant::now(); }
            }
        }
        if close { return Ok(()); }
    }
}
