//! A file on the web read by ranges, for the player (a podcast episode):
//! `RangeSource` over HTTP `Range` requests, in blocks, a few kept. Only
//! http and https addresses; never this computer or its network by address
//! (a feed is somebody else's text and must not make the app ask a service
//! of the person's own); every answer bounded. Nothing is written to disk.
use commonty_music_core::source::RangeSource;
use std::collections::VecDeque;
use std::io;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Duration;

/// One request's worth.
pub const BLOCK: u64 = 256 * 1024;
const KEPT: usize = 8;
/// The most a remote file may be.
pub const MOST_SIZE: u64 = 4 << 30;

/// Whether an address names this computer or a private network by its host
/// part alone: localhost, a literal loopback, private, link-local or
/// unspecified address. (A name that resolves to one is not caught here.)
pub fn local_host(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') { Some(h) => h.split(']').next().unwrap_or(""), None => host.rsplit_once(':').map_or(host, |(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { host }) };
    let host = host.trim_end_matches('.').to_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") { return true; }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.octets()[0] == 100 && (a.octets()[1] & 0xC0) == 64,
        Ok(IpAddr::V6(a)) => a.is_loopback() || a.is_unspecified() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80
            || a.to_ipv4_mapped().is_some_and(|v| v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified()),
        Err(_) => false,
    }
}

pub struct Remote {
    url: String,
    agent: ureq::Agent,
    // where the server sent the first request on: asked for the parts that follow, a hop less
    direct: Mutex<String>,
    size: u64,
    allow_local: bool,
    listed: bool,
    blocks: Mutex<VecDeque<(u64, Vec<u8>)>>,
}

// one agent for each file: its connections are kept while the file is read (a part after
// the first costs no new handshake), and go with the file
// `https`: over https alone, wherever it is sent on to
fn new_agent(https: bool) -> ureq::Agent {
    ureq::Agent::config_builder().https_only(https).timeout_global(Some(Duration::from_secs(30))).http_status_as_error(false).max_redirects(5)
        .user_agent(commonty_music_core::lookup::USER_AGENT).build().into()
}

/// The answer to one ranged request: its status, the file's size when it says,
/// the bytes, and the address that answered (after any redirects).
type Part = (u16, Option<u64>, Vec<u8>, String);

fn range(agent: &ureq::Agent, url: &str, from: u64, to: u64) -> io::Result<Part> {
    use ureq::ResponseExt as _;
    let mut resp = agent.get(url).header("range", &format!("bytes={from}-{to}")).call().map_err(io::Error::other)?;
    let at = resp.get_uri().to_string();
    let status = resp.status().as_u16();
    // "bytes a-b/total"
    let total = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit_once('/')).and_then(|(_, t)| t.trim().parse::<u64>().ok());
    let body = resp.body_mut().with_config().limit(BLOCK + 1024).read_to_vec().map_err(io::Error::other)?;
    Ok((status, total, body, at))
}

impl Remote {
    /// The file at `url`: its size from a first ranged request. Refused
    /// where the server does not do ranges (it would send the whole file for
    /// every read), says no size, or the file is too big.
    pub fn open(url: &str) -> io::Result<Remote> { Remote::open_with(url, false) }

    pub(crate) fn open_with(url: &str, allow_local: bool) -> io::Result<Remote> {
        if !(url.starts_with("https://") || url.starts_with("http://")) { return Err(io::Error::other("not a web address")); }
        if !allow_local && local_host(url) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        // the first part is asked for whole: it says the size and is the start the player reads
        let agent = new_agent(false);
        let (status, total, body, at) = range(&agent, url, 0, BLOCK - 1)?;
        let size = match (status, total) {
            (206, Some(t)) if !body.is_empty() => t,
            _ => return Err(io::Error::other("that server does not send parts of a file")),
        };
        if size == 0 || size > MOST_SIZE { return Err(io::Error::other("that file is not a size we play")); }
        if body.len() as u64 != size.min(BLOCK) { return Err(io::Error::other("a part came back wrong")); }
        if !allow_local && local_host(&at) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        let blocks = Mutex::new(VecDeque::from([(0, body)]));
        Ok(Remote { url: url.to_string(), agent, direct: Mutex::new(at), size, allow_local, listed: false, blocks })
    }

    /// A file whose size its source has listed: nothing is asked before it plays.
    pub(crate) fn listed(url: &str, size: u64) -> io::Result<Remote> {
        if !url.starts_with("https://") || local_host(url) || size == 0 || size > MOST_SIZE { return Err(io::Error::other("not a file we play")); }
        Ok(Remote { url: url.to_string(), agent: new_agent(true), direct: Mutex::new(url.to_string()), size, allow_local: false, listed: true, blocks: Mutex::new(VecDeque::new()) })
    }

    /// For one playing of it. A listed file's parts go with the playing: an
    /// album's songs do not pile up in memory behind the one heard.
    pub(crate) fn for_playing(self: &std::sync::Arc<Remote>) -> std::sync::Arc<Remote> {
        if !self.listed { return self.clone(); }
        let direct = self.direct.lock().unwrap_or_else(|e| e.into_inner()).clone();
        std::sync::Arc::new(Remote { url: self.url.clone(), agent: self.agent.clone(), direct: Mutex::new(direct), size: self.size, allow_local: false, listed: true, blocks: Mutex::new(VecDeque::new()) })
    }

    /// The parts that cover the first `bytes` of the file, fetched now: what
    /// the player reads first is here before it asks.
    pub fn prefetch(&self, bytes: u64) {
        for i in 0..bytes.min(self.size).div_ceil(BLOCK) { let _ = self.block(i); }
    }

    fn block(&self, i: u64) -> io::Result<Vec<u8>> {
        if let Some((_, b)) = self.blocks.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(n, _)| *n == i) { return Ok(b.clone()); }
        let (from, to) = (i * BLOCK, ((i + 1) * BLOCK).min(self.size) - 1);
        if !self.allow_local && local_host(&self.url) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        let direct = self.direct.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut got = range(&self.agent, &direct, from, to);
        // the place the first answer came from no longer answers: ask the address given
        if got.as_ref().map_or(true, |g| g.0 != 206) && direct != self.url { got = range(&self.agent, &self.url, from, to); }
        let (status, _, body, at) = got?;
        if !self.allow_local && local_host(&at) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        if status == 206 { *self.direct.lock().unwrap_or_else(|e| e.into_inner()) = at; }
        if status != 206 || body.len() as u64 != to - from + 1 { return Err(io::Error::other("a part came back wrong")); }
        let mut kept = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
        kept.push_back((i, body.clone()));
        while kept.len() > KEPT { kept.pop_front(); }
        Ok(body)
    }
}

impl RangeSource for Remote {
    fn size(&self) -> u64 { self.size }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let mut done = 0;
        while done < buf.len() && at + (done as u64) < self.size {
            let pos = at + done as u64;
            let b = self.block(pos / BLOCK)?;
            let off = (pos % BLOCK) as usize;
            let n = (buf.len() - done).min(b.len() - off);
            buf[done..done + n].copy_from_slice(&b[off..off + n]);
            done += n;
        }
        Ok(done)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // a server of one file that does ranges (or does not), counting what it is asked
    pub(crate) fn serve(file: Vec<u8>, ranges: bool) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/ep.mp3", l.local_addr().unwrap().port());
        let asked = Arc::new(AtomicUsize::new(0));
        let n = asked.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (file, n) = (file.clone(), n.clone());
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut want = None;
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                        if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") {
                            let (a, b) = v.trim().split_once('-').unwrap();
                            want = Some((a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
                        }
                    }
                    n.fetch_add(1, Ordering::SeqCst);
                    let mut c = c;
                    match want.filter(|_| ranges) {
                        Some((a, b)) => {
                            let b = b.min(file.len() - 1);
                            let _ = write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {a}-{b}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", file.len(), b - a + 1);
                            let _ = c.write_all(&file[a..=b]);
                        }
                        None => {
                            let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", file.len());
                            let _ = c.write_all(&file);
                        }
                    }
                    let mut sink = Vec::new();
                    let _ = r.read_to_end(&mut sink);
                });
            }
        });
        (url, asked)
    }

    pub(crate) fn data(n: usize) -> Vec<u8> { (0..n).map(|i| (i % 251) as u8).collect() }

    #[test]
    fn a_file_is_read_by_ranges_in_blocks_each_asked_once_and_the_end_is_the_end() {
        let file = data(BLOCK as usize * 2 + 1234);
        let (url, asked) = serve(file.clone(), true);
        let r = Remote::open_with(&url, true).unwrap();
        assert_eq!(r.size(), file.len() as u64);
        assert_eq!(asked.load(Ordering::SeqCst), 1, "the size and the start of the file came in one request");
        // the start is here already: what a player reads first asks nothing
        let mut head = vec![0u8; 4096];
        assert_eq!(r.read_at(0, &mut head).unwrap(), 4096);
        assert_eq!(head, file[..4096]);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        // across a block's end
        let mut buf = vec![0u8; 5000];
        let at = BLOCK - 2500;
        assert_eq!(r.read_at(at, &mut buf).unwrap(), 5000);
        assert_eq!(buf, file[at as usize..at as usize + 5000]);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "the second block");
        // the same place again asks nothing
        assert_eq!(r.read_at(at, &mut buf).unwrap(), 5000);
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // a part asked for ahead is here when the player gets to it
        r.prefetch(BLOCK * 3);
        assert_eq!(asked.load(Ordering::SeqCst), 3, "only the third block was missing");
        assert_eq!(r.read_at(BLOCK * 2, &mut buf).unwrap(), 5000.min(file.len() - BLOCK as usize * 2));
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        // the end: short, then nothing
        let mut tail = vec![0u8; 4000];
        assert_eq!(r.read_at(file.len() as u64 - 1000, &mut tail).unwrap(), 1000);
        assert_eq!(r.read_at(file.len() as u64, &mut tail).unwrap(), 0);
    }

    #[test]
    fn a_server_without_ranges_is_refused_and_so_is_a_name_on_this_computers_network() {
        let (url, _) = serve(data(5000), false);
        assert!(Remote::open_with(&url, true).is_err(), "it would send the whole file for every read");
        // the same server is on loopback: refused unless allowed (as it is for this test alone)
        let (url, asked) = serve(data(5000), true);
        assert!(Remote::open(&url).is_err());
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nothing was asked of it");
        assert!(Remote::open("file:///etc/passwd").is_err() && Remote::open("ftp://x.test/a").is_err());
    }

    #[test]
    fn what_names_this_computer_or_its_network_is_known_by_its_host() {
        for u in ["http://localhost/a", "http://LOCALHOST:8080/a", "http://127.0.0.1/a", "http://[::1]:9/a", "http://10.0.0.5/a", "http://192.168.1.1/a",
            "http://172.16.0.1/a", "http://169.254.169.254/latest", "http://0.0.0.0/a", "http://user:pw@127.0.0.1/a", "http://printer.local/a", "http://[::ffff:127.0.0.1]/a",
            "http://100.64.0.1/a", "http://[fe80::1]/a", "http://[fd00::1]/a", "http:///a"] {
            assert!(local_host(u), "{u}");
        }
        for u in ["https://example.test/a.mp3", "http://93.184.216.34/a", "https://cdn.example.org:8443/x?y=127.0.0.1", "http://[2606:4700::1111]/a", "https://e.test/localhost"] {
            assert!(!local_host(u), "{u}");
        }
    }

    #[test]
    fn a_listed_file_is_only_one_on_the_web_and_each_playing_has_its_own_parts() {
        for (url, size) in [("http://a.test/1", 5), ("https://127.0.0.1/1", 5), ("https://a.test/1", 0), ("https://a.test/1", MOST_SIZE + 1)] { assert!(Remote::listed(url, size).is_err(), "{url} {size}"); }
        let r = Arc::new(Remote::listed("https://a.test/1", 5).unwrap());
        assert_eq!(r.size(), 5);
        assert!(!Arc::ptr_eq(&r, &r.for_playing()));
        let (url, _) = serve(vec![1; 50], true);
        let opened = Arc::new(Remote::open_with(&url, true).unwrap());
        assert!(Arc::ptr_eq(&opened, &opened.for_playing()));
    }
}
