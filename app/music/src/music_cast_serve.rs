//! The address a renderer fetches a cast song from (music.md, Casting): a
//! random port on this computer's address on the network, one session
//! (commonty_music_cast::session), ranges answered, only to the renderer's
//! own address. The song is read through the same `RangeSource` the player
//! uses, so a kept (sealed) file is opened only here, in memory, per range.
#![allow(dead_code)]
use commonty_music_cast::session::{read_range, Asked, Session};
use commonty_music_play::RangeSource;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MOST_HEAD: usize = 8 * 1024;
const PIECE: usize = 64 * 1024;

pub struct Serve {
    pub addr: SocketAddr,
    path: String,
    session: Arc<Mutex<Session>>,
}

impl Serve {
    /// Start serving `source` as `mime` to `renderer` only, on `bind` (this
    /// computer's address on the network), under a token of 16 random bytes.
    pub fn start(source: Arc<dyn RangeSource>, mime: &str, renderer: IpAddr, bind: IpAddr, token: [u8; 16]) -> std::io::Result<Serve> {
        let listener = TcpListener::bind(SocketAddr::new(bind, 0))?;
        let addr = listener.local_addr()?;
        let session = Arc::new(Mutex::new(Session::new(commonty_music_cast::session::token(token), renderer, Instant::now())));
        let path = session.lock().unwrap_or_else(|e| e.into_inner()).path();
        let (s, mime) = (session.clone(), mime.to_string());
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                if s.lock().unwrap_or_else(|e| e.into_inner()).is_over(Instant::now()) { break; }
                let (s, source, mime) = (s.clone(), source.clone(), mime.clone());
                std::thread::spawn(move || { let _ = answer(c, &s, &*source, &mime); });
            }
        });
        Ok(Serve { addr, path, session })
    }

    /// The address the renderer is told to fetch.
    pub fn url(&self) -> String { format!("http://{}{}", self.addr, self.path) }
    /// The cast stopped, or Commonty locked with nothing playing.
    pub fn end(&self) { self.session.lock().unwrap_or_else(|e| e.into_inner()).end(); let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200)); }
}

fn reply(c: &mut TcpStream, status: &str, extra: &str, len: u64) -> std::io::Result<()> {
    write!(c, "HTTP/1.1 {status}\r\n{extra}content-length: {len}\r\nconnection: close\r\ncache-control: no-store\r\n\r\n")
}

fn answer(c: TcpStream, session: &Mutex<Session>, source: &dyn RangeSource, mime: &str) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    c.set_write_timeout(Some(Duration::from_secs(30)))?;
    let peer = c.peer_addr()?.ip();
    let mut w = c.try_clone()?;
    let mut r = BufReader::new(c.take(MOST_HEAD as u64));
    let mut first = String::new();
    r.read_line(&mut first)?;
    let (mut range, mut seen) = (None, 0usize);
    loop {
        let mut l = String::new();
        if r.read_line(&mut l)? == 0 || l == "\r\n" { break; }
        seen += l.len();
        if seen > MOST_HEAD { return reply(&mut w, "431 Request Header Fields Too Large", "", 0); }
        if let Some((k, v)) = l.split_once(':') { if k.eq_ignore_ascii_case("range") { range = Some(v.trim().to_string()); } }
    }
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if method != "GET" && method != "HEAD" { return reply(&mut w, "405 Method Not Allowed", "allow: GET, HEAD\r\n", 0); }
    let admitted = session.lock().unwrap_or_else(|e| e.into_inner()).admit(peer, path, Instant::now());
    if admitted.is_err() { return reply(&mut w, "404 Not Found", "", 0); }
    let size = source.size();
    let ct = format!("content-type: {mime}\r\naccept-ranges: bytes\r\n");
    let (status, extra, from, to) = match read_range(range.as_deref(), size) {
        Asked::All => ("200 OK", ct, 0, size.saturating_sub(1)),
        Asked::Part(a, b) => ("206 Partial Content", format!("{ct}content-range: bytes {a}-{b}/{size}\r\n"), a, b),
        Asked::Unsatisfiable => return reply(&mut w, "416 Range Not Satisfiable", &format!("content-range: bytes */{size}\r\n"), 0),
    };
    let len = if size == 0 { 0 } else { to - from + 1 };
    reply(&mut w, status, &extra, len)?;
    if method == "HEAD" { return Ok(()); }
    let (mut at, mut left, mut buf) = (from, len, vec![0u8; PIECE]);
    while left > 0 {
        let want = (left as usize).min(PIECE);
        let n = source.read_at(at, &mut buf[..want])?;
        if n == 0 { break; }
        w.write_all(&buf[..n])?;
        at += n as u64;
        left -= n as u64;
        // a long listen is a session being asked: keep it alive
        session.lock().unwrap_or_else(|e| e.into_inner()).admit(peer, path, Instant::now()).ok();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn get(addr: SocketAddr, path: &str, range: Option<&str>, method: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).unwrap();
        let r = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\n{r}\r\n").unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let i = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&raw[..i]).into_owned(), raw[i + 4..].to_vec())
    }

    #[test]
    fn the_song_is_served_by_ranges_to_its_renderer_only_and_ends_when_told() {
        let file: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let me = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let src: Arc<dyn RangeSource> = Arc::new(file.clone());
        // the renderer is not this computer: a request from here is the wrong peer
        let wrong = Serve::start(src.clone(), "audio/flac", "192.168.1.40".parse().unwrap(), me, [1; 16]).unwrap();
        assert!(get(wrong.addr, &wrong.url().replace(&format!("http://{}", wrong.addr), ""), None, "GET").0.starts_with("HTTP/1.1 404"));
        // the renderer is the one that asks (here, loopback stands for it)
        let s = Serve::start(src, "audio/flac", me, me, [2; 16]).unwrap();
        let path = s.url().replace(&format!("http://{}", s.addr), "");
        let (h, b) = get(s.addr, &path, None, "GET");
        assert!(h.starts_with("HTTP/1.1 200") && h.contains("accept-ranges: bytes") && h.contains("content-type: audio/flac") && b == file);
        let (h, b) = get(s.addr, &path, Some("bytes=100000-100999"), "GET");
        assert!(h.starts_with("HTTP/1.1 206") && h.contains("content-range: bytes 100000-100999/200000") && b == file[100_000..101_000]);
        let (h, b) = get(s.addr, &path, Some("bytes=-10"), "GET");
        assert!(h.starts_with("HTTP/1.1 206") && b == file[199_990..]);
        assert!(get(s.addr, &path, Some("bytes=300000-"), "GET").0.starts_with("HTTP/1.1 416"));
        let (h, b) = get(s.addr, &path, None, "HEAD");
        assert!(h.contains("content-length: 200000") && b.is_empty());
        // a wrong token, a wrong method
        assert!(get(s.addr, "/cast/00000000000000000000000000000000/audio", None, "GET").0.starts_with("HTTP/1.1 404"));
        assert!(get(s.addr, &path, None, "POST").0.starts_with("HTTP/1.1 405"));
        // ended: nothing more is answered
        s.end();
        std::thread::sleep(Duration::from_millis(100));
        let late = TcpStream::connect_timeout(&s.addr, Duration::from_millis(300));
        if let Ok(mut c) = late {
            let _ = write!(c, "GET {path} HTTP/1.1\r\n\r\n");
            let mut raw = Vec::new();
            let _ = c.read_to_end(&mut raw);
            assert!(!String::from_utf8_lossy(&raw).starts_with("HTTP/1.1 200"));
        }
    }
}
