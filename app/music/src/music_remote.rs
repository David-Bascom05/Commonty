//! A file on the web read by ranges, for the player (a podcast episode):
//! `RangeSource` over HTTP `Range` requests, in blocks, a few kept. Only
//! http and https addresses; never this computer or its network by address
//! (a feed is somebody else's text and must not make the app ask a service
//! of the person's own); every answer bounded. Nothing is written to disk.
use commonty_music_core::source::RangeSource;
use std::collections::VecDeque;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// What a file is read by: small, so the first sound waits for little.
pub const BLOCK: u64 = 64 * 1024;
/// How many blocks one request asks for when the file is read on from the one before.
const ONWARD: u64 = 4;
const KEPT: usize = 32;
/// How long an answer is waited for before it is asked for anew: a connection
/// from before the network went says nothing when it is back.
const SOON: Duration = Duration::from_secs(10);
/// How many blocks stay with the file whatever is read after: the first ones asked for
/// (its head, and where the sound begins), which every play and every jump reads first.
const STAY: usize = HEAD as usize + 1;
/// How many blocks the first request of a listed file asks for: past the picture in most tags,
/// and about ten seconds of the sound, which is read next in any case.
const HEAD: u64 = 4;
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

/// A block's number, and what it holds.
type Block = (u64, Vec<u8>);

/// What is on its way of a file: the answer that holds its first `HEAD` parts,
/// read on by whoever needs the next of them (its number), whether somebody is
/// at it now, and a part behind them asked for ahead. Who needs one of these
/// waits for it, and asks no second time. `left`: another song was pressed, and
/// what is asked ahead of this one stops; who plays it is not stopped.
#[derive(Default)]
struct Coming { head: Option<(u64, Head)>, reading: bool, ahead: Option<u64>, left: bool }
type Head = ureq::BodyReader<'static>;
/// Whether what is read is still wanted: looked at every `STEP` of an answer.
type Wanted<'a> = &'a (dyn Fn() -> bool + Sync);
const STEP: usize = 8 * 1024;

/// Up to `most` bytes of an answer, as long as they are wanted: one let go of ends its connection,
/// and the line is free for what was pressed since.
fn taken(from: &mut dyn io::Read, most: usize, wanted: Wanted) -> io::Result<Vec<u8>> {
    let mut b = vec![0u8; most];
    let mut n = 0;
    while n < most {
        if !wanted() { return Err(let_go()); }
        match from.read(&mut b[n..most.min(n + STEP)]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(io::Error::new(io::ErrorKind::NotConnected, e)),
        }
    }
    b.truncate(n);
    Ok(b)
}
/// Reads a player waits for, or will next: what is asked ahead of the songs that follow waits for them.
static FEEDING: AtomicUsize = AtomicUsize::new(0);
struct Feeding;
impl Feeding { fn new() -> Feeding { FEEDING.fetch_add(1, Ordering::SeqCst); Feeding } }
impl Drop for Feeding { fn drop(&mut self) { FEEDING.fetch_sub(1, Ordering::SeqCst); } }

fn let_go() -> io::Error { io::Error::other("let go of") }

pub struct Remote {
    url: String,
    agent: ureq::Agent,
    // where the server sent the first request on: asked for the parts that follow, a hop less
    direct: Arc<Mutex<String>>,
    // as listed; a person's own server may give another, said with its first answer (`own`)
    size: Arc<AtomicU64>,
    own: bool,
    allow_local: bool,
    listed: bool,
    // it took longer than `SOON` once: it is given its time from then on
    slow: AtomicBool,
    blocks: Mutex<VecDeque<Block>>,
    start: Arc<Mutex<Vec<Block>>>,
    coming: Arc<(Mutex<Coming>, Condvar)>,
    // the parts on their way, for the player or behind the one that plays (`read_on`): from, and up to
    onward: (Mutex<Vec<(u64, u64)>>, Condvar),
    // the part a player read last
    at: AtomicU64,
}

/// One playing of a file: once let go of (a jump, another song) it asks for nothing more.
pub(crate) struct Reading { file: Arc<Remote>, left: Arc<AtomicBool>, net: Net }

impl Reading { pub(crate) fn new(file: Arc<Remote>, net: Net) -> Reading { Reading { file, left: Default::default(), net } } }

/// What a playing has of the device: whether the network is there, and work behind the player.
#[derive(Clone)]
pub(crate) struct Net { pub(crate) up: Up, pub(crate) behind: Behind }

pub(crate) fn net_of(device: &commonty_app_device::device::Device) -> Net {
    let d = device.clone();
    Net { up: up_of(device), behind: Arc::new(move |work| d.behind("music", move |s| work(&|| s.now()))) }
}

/// Work on a thread of its own for the sitting there is (`Device::behind`): it is given whether that
/// sitting still stands. Not begun while locked, and let go of then; whether it began.
pub(crate) type Behind = Arc<dyn Fn(Work) -> bool + Send + Sync>;
pub(crate) type Work = Box<dyn FnOnce(&(dyn Fn() -> bool + Sync)) + Send>;

/// Whether the network is there.
pub(crate) type Up = Arc<dyn Fn() -> bool + Send + Sync>;

/// By the device's own service, nothing of the person's in the question; one
/// without a service cannot tell, and a read that fails there has failed.
pub(crate) fn up_of(device: &commonty_app_device::device::Device) -> Up {
    match device.cfg.users_url.clone() {
        Some(u) => Arc::new(move || commonty_app_device::online::answers(&u)),
        None => Arc::new(|| true),
    }
}

/// A read that found nobody (`NotConnected`), asked once more when the network
/// is there: it may just have come back. Away it stays `NotConnected`, which
/// the player waits out: a song is not passed over for it.
pub(crate) fn unless_away<T>(up: &dyn Fn() -> bool, ask: impl Fn() -> io::Result<T>) -> io::Result<T> {
    ask().or_else(|e| if e.kind() != io::ErrorKind::NotConnected { Err(e) } else if up() { ask().map_err(|e| io::Error::other(e.to_string())) } else { Err(e) })
}
/// A read of the person's own storage that failed: it says no more than that.
pub(crate) fn unread(e: String) -> io::Error { io::Error::new(io::ErrorKind::NotConnected, e) }

impl RangeSource for Reading {
    fn size(&self) -> u64 { self.file.size() }
    fn far(&self) -> bool { true }
    // a public file of the web, and no key: what waits for its answer is not waited for
    fn stop(&self) -> bool { self.left.store(true, Ordering::Release); true }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        read(self.file.size(), at, buf, &|i, two| {
            unless_away(&*self.net.up, || {
                let wanted = || !self.left.load(Ordering::Acquire);
                if !wanted() { return Err(let_go()); }
                let began = std::time::Instant::now();
                let _feeding = (!self.file.here(i)).then(Feeding::new);
                self.file.block(i, two, &wanted).inspect(|_| { self.file.at.store(i, Ordering::SeqCst); self.file.read_on(i, &self.left, &self.net.behind) }).inspect_err(|_| if began.elapsed() >= SOON { self.file.slow.store(true, Ordering::Relaxed) })
            })
        })
    }
}

// `two`: the place is near its block's end, so what follows is asked for with it
fn read(size: u64, at: u64, buf: &mut [u8], block: &dyn Fn(u64, bool) -> io::Result<Vec<u8>>) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() && at + (done as u64) < size {
        let pos = at + done as u64;
        let b = block(pos / BLOCK, pos % BLOCK > BLOCK / 2)?;
        let off = (pos % BLOCK) as usize;
        let n = (buf.len() - done).min(b.len() - off);
        buf[done..done + n].copy_from_slice(&b[off..off + n]);
        done += n;
    }
    Ok(done)
}

// one agent for each file, or for the files of one record: its connections are kept while they
// are read (a part after the first costs no new handshake), and go with them
// `https`: over https alone, wherever it is sent on to
pub(crate) fn new_agent(https: bool) -> ureq::Agent {
    ureq::Agent::config_builder().https_only(https).timeout_global(Some(Duration::from_secs(30))).timeout_connect(Some(Duration::from_secs(8))).max_idle_age(Duration::from_secs(60)).http_status_as_error(false).max_redirects(5)
        .user_agent(commonty_music_core::lookup::USER_AGENT).build().into()
}

/// The answer to one ranged request: its status, the file's size when it says,
/// the bytes, and the address that answered (after any redirects).
type Part = (u16, Option<u64>, Vec<u8>, String);

/// A request that found nobody, or an answer that broke off: no word against the file.
fn nobody(e: ureq::Error) -> io::Error {
    use ureq::Error::*;
    match e {
        Io(_) | Timeout(_) | HostNotFound | ConnectionFailed | Protocol(_) => io::Error::new(io::ErrorKind::NotConnected, e),
        e => io::Error::other(e),
    }
}

/// The file's whole size as an answer says it: "bytes a-b/total".
fn total(resp: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit_once('/')).and_then(|(_, t)| t.trim().parse().ok())
}

fn request(agent: &ureq::Agent, url: &str, from: u64, to: u64, soon: bool) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let most = soon.then_some(SOON);
    agent.get(url).header("range", &format!("bytes={from}-{to}")).config().timeout_recv_response(most).timeout_recv_body(most).build().call()
}

fn range(agent: &ureq::Agent, url: &str, from: u64, to: u64, soon: bool, wanted: Wanted) -> io::Result<Part> {
    use ureq::ResponseExt as _;
    let resp = request(agent, url, from, to, soon).map_err(nobody)?;
    let at = resp.get_uri().to_string();
    let status = resp.status().as_u16();
    let total = total(&resp);
    // more than was asked for is not read: the length says it is wrong
    let body = taken(&mut resp.into_body().into_reader(), (ONWARD * BLOCK + 1024) as usize, wanted)?;
    Ok((status, total, body, at))
}

impl Remote {
    /// The file at `url`: its size from a first ranged request. Refused
    /// where the server does not do ranges (it would send the whole file for
    /// every read), says no size, or the file is too big.
    pub fn open(url: &str) -> io::Result<Remote> { Remote::open_with(url, false) }

    pub(crate) fn open_with(url: &str, allow_local: bool) -> io::Result<Remote> { Remote::open_by(&new_agent(false), url, allow_local) }

    /// The same over connections that are there already.
    pub(crate) fn open_by(agent: &ureq::Agent, url: &str, allow_local: bool) -> io::Result<Remote> {
        if !(url.starts_with("https://") || url.starts_with("http://")) { return Err(io::Error::other("not a web address")); }
        if !allow_local && local_host(url) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        // the first part is asked for whole: it says the size and is the start the player reads
        let agent = agent.clone();
        let (status, total, body, at) = range(&agent, url, 0, BLOCK - 1, false, &|| true)?;
        let size = match (status, total) {
            (206, Some(t)) if !body.is_empty() => t,
            _ => return Err(io::Error::other("that server does not send parts of a file")),
        };
        if size == 0 || size > MOST_SIZE { return Err(io::Error::other("that file is not a size we play")); }
        if body.len() as u64 != size.min(BLOCK) { return Err(io::Error::other("a part came back wrong")); }
        if !allow_local && local_host(&at) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        let start = Arc::new(Mutex::new(vec![(0, body)]));
        Ok(Remote { url: url.to_string(), agent, direct: Arc::new(Mutex::new(at)), size: Arc::new(AtomicU64::new(size)), own: false, allow_local, listed: false, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start, coming: Default::default() })
    }

    /// A file whose size its source has listed: nothing is asked before it plays. `near`: the server
    /// its source says it is on, asked first; `url` stands when that one does not answer.
    pub(crate) fn listed(url: &str, near: Option<&str>, size: u64, agent: &ureq::Agent) -> io::Result<Remote> {
        let near = near.filter(|n| n.starts_with("https://") && !local_host(n)).unwrap_or(url);
        if !url.starts_with("https://") || local_host(url) || size == 0 || size > MOST_SIZE { return Err(io::Error::other("not a file we play")); }
        Ok(Remote { url: url.to_string(), agent: agent.clone(), direct: Arc::new(Mutex::new(near.to_string())), size: Arc::new(AtomicU64::new(size)), own: false, allow_local: false, listed: true, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start: Default::default(), coming: Default::default() })
    }

    /// The same on a server the person named: it may be on their own network, and over http. What it sends
    /// may be another copy than the one it listed: its first answer says how long that is.
    pub(crate) fn of_server(url: &str, size: u64, agent: &ureq::Agent) -> io::Result<Remote> {
        if !(url.starts_with("https://") || url.starts_with("http://")) || size == 0 || size > MOST_SIZE { return Err(io::Error::other("not a file we play")); }
        Ok(Remote { url: url.to_string(), agent: agent.clone(), direct: Arc::new(Mutex::new(url.to_string())), size: Arc::new(AtomicU64::new(size)), own: true, allow_local: true, listed: true, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start: Default::default(), coming: Default::default() })
    }

    /// The same for a test's server on this computer.
    #[cfg(test)]
    pub(crate) fn listed_here(url: &str, size: u64, agent: &ureq::Agent) -> Remote {
        Remote { url: url.to_string(), agent: agent.clone(), direct: Arc::new(Mutex::new(url.to_string())), size: Arc::new(AtomicU64::new(size)), own: false, allow_local: true, listed: true, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start: Default::default(), coming: Default::default() }
    }

    /// On a server the person named: its address has what lets them in.
    pub(crate) fn is_own(&self) -> bool { self.own }

    /// For one playing of it. A listed file's parts go with the playing, all but
    /// its start: an album's songs do not pile up in memory behind the one heard.
    pub(crate) fn for_playing(self: &Arc<Remote>) -> Arc<Remote> {
        if !self.listed { return self.clone(); }
        Arc::new(Remote { url: self.url.clone(), agent: self.agent.clone(), direct: self.direct.clone(), size: self.size.clone(), own: self.own, allow_local: self.allow_local, listed: true, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start: self.start.clone(), coming: self.coming.clone() })
    }

    /// What a play reads before its first sound, fetched now: the head, and where
    /// the sound begins behind a tag.
    pub(crate) fn warm(&self) -> io::Result<()> {
        let wanted = || !self.coming.0.lock().unwrap_or_else(|e| e.into_inner()).left;
        if !wanted() { return Err(let_go()); }
        let part = commonty_music_play::source::tag_len(&self.block(0, false, &wanted)?) / BLOCK;
        if part < HEAD {
            for i in 1..HEAD.min(self.size().div_ceil(BLOCK)) { self.block(i, false, &wanted)?; }
            return Ok(());
        }
        if part * BLOCK >= self.size() { return Ok(()); }
        let (coming, told) = &*self.coming;
        let mut c = told.wait_while(coming.lock().unwrap_or_else(|e| e.into_inner()), |c| c.ahead.is_some()).unwrap_or_else(|e| e.into_inner());
        (c.head, c.ahead) = (None, Some(part)); // the picture is not asked for
        drop(c);
        let got = self.ask(part, false, &wanted);
        coming.lock().unwrap_or_else(|e| e.into_inner()).ahead = None;
        told.notify_all();
        got.map(|_| ())
    }

    /// The same for a song that follows: once the one that plays has what it needs for now.
    pub(crate) fn warm_behind(&self) -> io::Result<()> {
        let mut quiet = 0; // a player that has one part asks for the next a moment later
        while quiet < 3 {
            if self.coming.0.lock().unwrap_or_else(|e| e.into_inner()).left { return Err(let_go()); }
            quiet = if FEEDING.load(Ordering::SeqCst) == 0 { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(50));
        }
        self.warm()
    }

    /// The next of the first parts, from the one answer that holds them all, and
    /// what is left of it: the player begins with the first, and a tag with a
    /// picture in it is passed without a second question.
    fn head(&self, on: Option<(u64, Head)>, wanted: Wanted) -> io::Result<Option<(u64, Head)>> {
        let asked = (HEAD * BLOCK).min(self.size());
        let ask = |place: &str| -> io::Result<Head> {
            use ureq::ResponseExt as _;
            if !self.allow_local && local_host(place) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
            let resp = request(&self.agent, place, 0, asked - 1, !self.slow.load(Ordering::Relaxed)).map_err(nobody)?;
            let at = resp.get_uri().to_string();
            if !self.allow_local && local_host(&at) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
            if self.own && resp.status().as_u16() == 200 { return Err(io::Error::other("that server does not send parts of a file")); }
            if let Some(t) = total(&resp).filter(|t| self.own && (1..=MOST_SIZE).contains(t)) { self.size.store(t, Ordering::Release); }
            if resp.status().as_u16() != 206 || total(&resp).is_some_and(|t| t != self.size()) { return Err(io::Error::other("a part came back wrong")); }
            *self.direct.lock().unwrap_or_else(|e| e.into_inner()) = at;
            Ok(resp.into_body().into_reader())
        };
        let (i, mut body) = match on {
            Some(on) => on,
            None => {
                let direct = self.direct.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // the place it was listed at does not have it any more: ask the address given
                (0, ask(&direct).or_else(|e| if direct == self.url { Err(e) } else { ask(&self.url) })?)
            }
        };
        let end = asked.min(self.size());
        let most = end.saturating_sub(i * BLOCK).min(BLOCK) as usize;
        let mut b = taken(&mut body, STEP.min(most), wanted)?;
        // its first bytes name where the sound begins: behind a picture longer than this answer, that
        // place is asked for while the first part still comes, and the rest of the picture is let go
        let sound = if i == 0 { commonty_music_play::source::tag_len(&b) } else { 0 };
        let behind = sound / BLOCK >= HEAD && sound < self.size();
        std::thread::scope(|s| {
            // what does not come is asked for by who needs it
            if behind {
                // on its way from now on: who needs it waits for it
                let (coming, told) = &*self.coming;
                let on = |part| { coming.lock().unwrap_or_else(|e| e.into_inner()).ahead = part; told.notify_all(); };
                on(Some(sound / BLOCK));
                s.spawn(move || { let _ = self.ask(sound / BLOCK, sound % BLOCK > BLOCK / 2, wanted); on(None); });
            }
            b.append(&mut taken(&mut body, most - b.len(), wanted)?);
            if b.len() < most { return Err(io::Error::new(io::ErrorKind::NotConnected, "it broke off")); }
            // read to its end, the connection is used again: a jump has it at once
            if (i + 1) * BLOCK >= end { let _ = io::Read::read(&mut body, &mut [0u8; 1]); }
            self.start.lock().unwrap_or_else(|e| e.into_inner()).push((i, b));
            Ok(())
        })?;
        Ok((!behind && (i + 1) * BLOCK < end).then_some((i + 1, body)))
    }

    /// What was asked ahead of it is let go: it is asked for again when needed.
    pub(crate) fn forget(&self) { self.coming.0.lock().unwrap_or_else(|e| e.into_inner()).head = None; self.start.lock().unwrap_or_else(|e| e.into_inner()).clear(); }

    /// Asked ahead for (`true`), or no longer: another song was pressed. What was on its way for it stops.
    pub(crate) fn ahead(&self, on: bool) {
        let mut c = self.coming.0.lock().unwrap_or_else(|e| e.into_inner());
        c.left = !on;
        if !on { c.head = None; }
    }

    /// The parts that cover the first `bytes` of the file, fetched now: what
    /// the player reads first is here before it asks.
    pub fn prefetch(&self, bytes: u64) {
        for i in 0..bytes.min(self.size()).div_ceil(BLOCK) { let _ = self.block(i, false, &|| true); }
    }

    fn here(&self, i: u64) -> bool {
        self.start.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b.0 == i) || self.blocks.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b.0 == i)
    }

    fn have(&self, i: u64) -> Option<Vec<u8>> {
        let is = |b: &&Block| b.0 == i;
        if let Some(b) = self.start.lock().unwrap_or_else(|e| e.into_inner()).iter().find(is) { return Some(b.1.clone()); }
        self.blocks.lock().unwrap_or_else(|e| e.into_inner()).iter().find(is).map(|b| b.1.clone())
    }

    fn block(&self, i: u64, two: bool, wanted: Wanted) -> io::Result<Vec<u8>> {
        let (coming, told) = &*self.coming;
        let mut c = coming.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(b) = self.have(i) { return Ok(b); }
            if c.ahead == Some(i) || i < HEAD && c.reading { c = told.wait(c).unwrap_or_else(|e| e.into_inner()); continue; }
            // read past, or a part it did not bring: what is left of it is let go
            let on = c.head.take().filter(|h| h.0 <= i && i < HEAD);
            if on.is_none() && !(self.listed && i == 0) { break; }
            c.reading = true;
            drop(c);
            let got = self.head(on, wanted);
            c = coming.lock().unwrap_or_else(|e| e.into_inner());
            c.reading = false;
            told.notify_all();
            match got {
                Ok(left) => c.head = left,
                Err(e) if i == 0 => return Err(e),
                Err(_) => {} // it broke off: the part is asked for by itself
            }
        }
        drop(c);
        // on its way already: it is waited for, as long as it is wanted
        let mut on = self.onward.0.lock().unwrap_or_else(|e| e.into_inner());
        while on.iter().any(|(a, b)| *a <= i && i < *b) && !self.here(i) {
            if !wanted() { return Err(let_go()); }
            on = self.onward.1.wait_timeout(on, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
        // on its way now: `read_on` does not ask for it beside this
        on.push((i, i + 1));
        drop(on);
        let got = self.ask(i, two, wanted);
        self.landed((i, i + 1));
        got
    }

    /// `parts` are not on their way any more.
    fn landed(&self, parts: (u64, u64)) {
        let mut on = self.onward.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = on.iter().position(|p| *p == parts) { on.remove(k); }
        self.onward.1.notify_all();
    }

    fn ask(&self, i: u64, two: bool, wanted: Wanted) -> io::Result<Vec<u8>> {
        if let Some(b) = self.have(i) { return Ok(b); }
        if !wanted() { return Err(let_go()); }
        // read on from the block before: more at once, up to what is here already
        let mut n = 1;
        let most = if i > 0 && self.have(i - 1).is_some() { ONWARD } else if two { 2 } else { 1 };
        while n < most && (i + n) * BLOCK < self.size() && self.have(i + n).is_none() { n += 1; }
        let (from, to) = (i * BLOCK, ((i + n) * BLOCK).min(self.size()) - 1);
        if !self.allow_local && local_host(&self.url) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        let direct = self.direct.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let soon = !self.slow.load(Ordering::Relaxed);
        let got = self.landing(&direct, i, from, to, soon, wanted);
        // the place the first answer came from, or was listed, does not have it any more: ask the address given
        if got.is_err() && direct != self.url && wanted() { return self.landing(&self.url, i, from, to, soon, wanted); }
        got
    }

    /// The parts from `i` on in one answer, each here for whoever waits for it as it lands; the first is given back.
    fn landing(&self, place: &str, i: u64, from: u64, to: u64, soon: bool, wanted: Wanted) -> io::Result<Vec<u8>> {
        use ureq::ResponseExt as _;
        let resp = request(&self.agent, place, from, to, soon).map_err(nobody)?;
        let at = resp.get_uri().to_string();
        if !self.allow_local && local_host(&at) { return Err(io::Error::other("an address on this computer's own network is not asked")); }
        if resp.status().as_u16() != 206 || total(&resp).is_some_and(|t| t != self.size()) { return Err(io::Error::other("a part came back wrong")); }
        let mut body = resp.into_body().into_reader();
        let mut first = None;
        for k in i..=to / BLOCK {
            let most = (to + 1 - k * BLOCK).min(BLOCK) as usize;
            let b = match taken(&mut body, most, wanted) {
                Ok(b) if b.len() == most => b,
                // what landed before it stays; the rest is asked for when it is needed
                got => match first { Some(f) => return Ok(f), None => return Err(got.err().unwrap_or_else(|| io::Error::other("a part came back wrong"))) },
            };
            if k == i { *self.direct.lock().unwrap_or_else(|e| e.into_inner()) = at.clone(); first = Some(b.clone()); }
            let mut start = self.start.lock().unwrap_or_else(|e| e.into_inner());
            let mut kept = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
            if start.len() < STAY { start.push((k, b)); } else { kept.push_back((k, b)); }
            while kept.len() > KEPT { kept.pop_front(); }
            drop((start, kept));
            let _on = self.onward.0.lock().unwrap_or_else(|e| e.into_inner()); // no waiter between its look and its wait
            self.onward.1.notify_all();
        }
        // read to its end, the connection is used again
        let _ = io::Read::read(&mut body, &mut [0u8; 1]);
        first.ok_or_else(|| io::Error::other("a part came back wrong"))
    }

    /// The part `i` is being played: what follows it is fetched now, not when it has run out, by a thread
    /// of its own: the rest of the head's answer, or the next parts behind it. One such answer at a time,
    /// and a lock ends it.
    fn read_on(self: &Arc<Remote>, i: u64, left: &Arc<AtomicBool>, behind: &Behind) {
        let next = i + 1;
        // two parts in a row: a player that reads the tag and goes past the picture does not ask for the picture
        if i == 0 || next * BLOCK >= self.size() || self.here(next) || !self.here(i - 1) || next < HEAD && !self.listed { return; }
        let mut on = self.onward.0.lock().unwrap_or_else(|e| e.into_inner());
        if !on.is_empty() || self.here(next) { return; }
        // the head's parts are waited for where its answer is kept (`Coming`)
        let parts = if next < HEAD { (0, 0) } else { (next, next + ONWARD) };
        on.push(parts);
        drop(on);
        let (file, left, again, feeding, coming) = (self.clone(), left.clone(), behind.clone(), Feeding::new(), OnItsWay(self.clone(), parts));
        behind(Box::new(move |sitting| {
            let _feeding = feeding;
            let wanted = || !left.load(Ordering::Acquire) && sitting();
            // what does not come is asked for by who needs it
            if next < HEAD { for k in next..HEAD.min(file.size().div_ceil(BLOCK)) { if file.block(k, false, &wanted).is_err() { break; } } } else { let _ = file.ask(next, false, &wanted); }
            drop(coming);
            // the player came to the last part in hand meanwhile, and was told one is on its way
            if wanted() { file.read_on(file.at.load(Ordering::SeqCst), &left, &again); }
        }));
    }
}

/// While parts are on their way behind the player; dropped, they are not, also when that work never began.
struct OnItsWay(Arc<Remote>, (u64, u64));
impl Drop for OnItsWay {
    fn drop(&mut self) {
        self.0.landed(self.1);
    }
}

impl RangeSource for Remote {
    fn size(&self) -> u64 { self.size.load(Ordering::Acquire) }
    fn far(&self) -> bool { true }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> { read(self.size(), at, buf, &|i, two| self.block(i, two, &|| true)) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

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

    // the network there, and work behind on a plain thread
    pub(crate) fn there() -> Net { Net { up: Arc::new(|| true), behind: Arc::new(|work| { std::thread::spawn(move || work(&|| true)); true }) } }

    pub(crate) fn data(n: usize) -> Vec<u8> { (0..n).map(|i| (i % 251) as u8).collect() }

    #[test]
    fn a_file_is_read_by_ranges_in_blocks_each_asked_once_and_the_end_is_the_end() {
        let file = data(BLOCK as usize * 12 + 1234);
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
        assert_eq!(asked.load(Ordering::SeqCst), 2, "the second block, and with it those after: the file is read on");
        // the same place again asks nothing
        assert_eq!(r.read_at(at, &mut buf).unwrap(), 5000);
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // a part asked for ahead is here when the player gets to it
        r.prefetch(BLOCK * 6);
        assert_eq!(asked.load(Ordering::SeqCst), 3, "only what follows the fifth block was missing");
        assert_eq!(r.read_at(BLOCK * 5, &mut buf).unwrap(), 5000);
        assert_eq!(buf, file[BLOCK as usize * 5..BLOCK as usize * 5 + 5000]);
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        // a jump asks for its own block alone, and the start is still here after it
        assert_eq!(r.read_at(BLOCK * 11, &mut buf).unwrap(), 5000);
        assert_eq!(r.read_at(0, &mut head).unwrap(), 4096);
        assert_eq!(asked.load(Ordering::SeqCst), 4);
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
        let agent = new_agent(true);
        let listed = |url: &str, size| Remote::listed(url, None, size, &agent);
        for (url, size) in [("http://a.test/1", 5), ("https://127.0.0.1/1", 5), ("https://a.test/1", 0), ("https://a.test/1", MOST_SIZE + 1)] { assert!(listed(url, size).is_err(), "{url} {size}"); }
        let r = Arc::new(listed("https://a.test/1", 5).unwrap());
        assert_eq!(r.size(), 5);
        assert!(!Arc::ptr_eq(&r, &r.for_playing()));
        let (url, _) = serve(vec![1; 50], true);
        let opened = Arc::new(Remote::open_with(&url, true).unwrap());
        assert!(Arc::ptr_eq(&opened, &opened.for_playing()));
    }

    // a listed file whose tag holds a picture, asked for ahead: a play of it, and the next one, ask for
    // nothing before the first sound; and where the server named with it is gone, its own address stands
    #[test]
    fn what_is_asked_ahead_is_all_a_play_reads_first_and_a_server_that_is_gone_is_passed_over() {
        let mut file = data(BLOCK as usize * 9);
        let tag = BLOCK * 6 + 500; // the size in seven bits a byte
        file[..10].copy_from_slice(&[b'I', b'D', b'3', 4, 0, 0, (((tag - 10) >> 21) & 0x7f) as u8, (((tag - 10) >> 14) & 0x7f) as u8, (((tag - 10) >> 7) & 0x7f) as u8, ((tag - 10) & 0x7f) as u8]);
        let (url, asked) = serve(file.clone(), true);
        let r = Arc::new(Remote { url: url.clone(), agent: new_agent(false), direct: Arc::new(Mutex::new("http://127.0.0.1:1/gone".into())), size: Arc::new(AtomicU64::new(file.len() as u64)), own: false, allow_local: true, listed: true, slow: AtomicBool::new(false), blocks: Mutex::default(), onward: Default::default(), at: Default::default(), start: Default::default(), coming: Default::default() });
        r.warm().unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2, "the head, and where the sound begins");
        assert_eq!(*r.direct.lock().unwrap(), url, "found once, asked there from then on");
        for _ in 0..2 {
            let one = r.for_playing();
            let mut buf = vec![0u8; 4096];
            one.read_at(0, &mut buf).unwrap();
            one.read_at(tag, &mut buf).unwrap();
            assert_eq!(buf, file[tag as usize..tag as usize + 4096]);
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // gone altogether: said once, and asked for anew at the next press
        let gone = Remote::listed_here("http://127.0.0.1:1/gone", 500_000, &new_agent(false));
        for _ in 0..2 { assert!(gone.warm().is_err()); }
    }

    // the first sound waits for the first part, not for the whole answer; and what the tag passes over
    // comes in that same answer
    #[test]
    fn the_first_parts_come_in_one_answer_and_each_is_there_as_it_lands() {
        let file = data(BLOCK as usize * 9);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a.mp3", l.local_addr().unwrap().port());
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let sent = file.clone();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut line = String::new();
            let mut range = String::new();
            while r.read_line(&mut line).unwrap() > 2 { if line.to_lowercase().starts_with("range") { range = line.trim().to_lowercase(); } line.clear(); }
            let n = BLOCK as usize * 4;
            write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 0-{}/{}\r\ncontent-length: {n}\r\n\r\n", n - 1, sent.len()).unwrap();
            c.write_all(&sent[..BLOCK as usize]).unwrap();
            wait.recv().unwrap();
            c.write_all(&sent[BLOCK as usize..n]).unwrap();
            range
        });
        let r = Remote::listed_here(&url, file.len() as u64, &new_agent(false));
        let mut buf = vec![0u8; 4096];
        r.read_at(0, &mut buf).unwrap(); // the rest is held back until this has returned
        assert_eq!(buf, file[..4096]);
        go.send(()).unwrap();
        r.read_at(BLOCK * 3 + 7, &mut buf).unwrap();
        assert_eq!(buf, file[BLOCK as usize * 3 + 7..][..4096]);
        assert_eq!(server.join().unwrap(), format!("range: bytes=0-{}", BLOCK * 4 - 1));
    }

    // where the sound begins behind a long picture is asked for while the first part is still on its way
    #[test]
    fn the_sound_behind_a_picture_is_asked_for_before_the_first_part_is_whole() {
        let mut file = data(BLOCK as usize * 9);
        let tag = BLOCK * 6 + 500;
        file[..10].copy_from_slice(&[b'I', b'D', b'3', 4, 0, 0, (((tag - 10) >> 21) & 0x7f) as u8, (((tag - 10) >> 14) & 0x7f) as u8, (((tag - 10) >> 7) & 0x7f) as u8, ((tag - 10) & 0x7f) as u8]);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a.mp3", l.local_addr().unwrap().port());
        let sent = file.clone();
        let server = std::thread::spawn(move || {
            let ask = || {
                let (c, _) = l.accept().unwrap();
                c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                let (mut r, mut line, mut want) = (BufReader::new(c.try_clone().unwrap()), String::new(), (0, 0));
                while r.read_line(&mut line).unwrap() > 2 {
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { let (a, b) = v.trim().split_once('-').unwrap(); want = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()); }
                    line.clear();
                }
                (c, want)
            };
            let head = |c: &mut std::net::TcpStream, (a, b): (usize, usize)| write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {a}-{b}/{}\r\ncontent-length: {}\r\n\r\n", sent.len(), b - a + 1).unwrap();
            let (mut one, first) = ask();
            head(&mut one, first);
            one.write_all(&sent[..STEP]).unwrap();
            // the rest of the first answer is held back until the second question has come
            let (mut two, second) = ask();
            one.write_all(&sent[STEP..BLOCK as usize]).unwrap();
            head(&mut two, second);
            two.write_all(&sent[second.0..=second.1]).unwrap();
            (first.0, second.0)
        });
        let r = Remote::listed_here(&url, file.len() as u64, &new_agent(false));
        let mut buf = vec![0u8; 4096];
        for at in [0, tag] {
            r.read_at(at, &mut buf).unwrap();
            assert_eq!(buf, file[at as usize..at as usize + 4096]);
        }
        assert_eq!(server.join().unwrap(), (0, BLOCK as usize * 6));
    }

    // a server that sends an answer 8 KB at a time, and how much of all its answers went out
    fn drips(file: Vec<u8>) -> (String, Arc<AtomicUsize>) { let (url, sent, _, _) = drips_to(file, usize::MAX); (url, sent) }

    // the same, and the first answer to reach the byte `at` waits there until told, then sends on, slower, and
    // says whether the line was closed before the answer was whole: that, and no clock, is "nothing more comes".
    // It is through long before SOON: the client closes the line by itself then, which would look the same
    fn drips_to(file: Vec<u8>, at: usize) -> (String, Arc<AtomicUsize>, mpsc::Sender<()>, mpsc::Receiver<bool>) {
        let ((go, told), (say, closed)) = (mpsc::channel(), mpsc::channel());
        let held = Arc::new(Mutex::new(Some((told, say))));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a.mp3", l.local_addr().unwrap().port());
        let sent = Arc::new(AtomicUsize::new(0));
        let n = sent.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() {
            let (file, n, held) = (file.clone(), n.clone(), held.clone());
            std::thread::spawn(move || -> io::Result<()> {
                let mut r = BufReader::new(c.try_clone()?);
                let (mut c, mut line, mut want) = (c, String::new(), (0, 0));
                while r.read_line(&mut line)? > 2 {
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { let (a, b) = v.trim().split_once('-').unwrap(); want = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()); }
                    line.clear();
                }
                r.get_ref().set_read_timeout(Some(Duration::from_millis(200)))?; // now: macOS takes none once the client has closed
                write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {}-{}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", want.0, want.1, file.len(), want.1 - want.0 + 1)?;
                let (mut from, mut say) = (want.0, None);
                for part in file[want.0..=want.1].chunks(STEP) {
                    if let Some((told, closed)) = if from == at { held.lock().unwrap().take() } else { None } {
                        let _ = told.recv_timeout(Duration::from_secs(20));
                        say = Some(closed);
                    }
                    n.fetch_add(part.len(), Ordering::SeqCst); // before it is written: the reader may have it at once
                    let gone = c.write_all(part).is_err();
                    from += part.len();
                    let Some(say) = &say else { if gone { break; } std::thread::sleep(Duration::from_millis(40)); continue };
                    // closed once the answer is whole, it was read to its end
                    if gone || from <= want.1 && match r.read(&mut [0u8; 1]) { Ok(k) => k == 0, Err(e) => !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) } { let _ = say.send(true); return Ok(()); }
                }
                if let Some(say) = say { let _ = say.send(false); }
                Ok(())
            });
        });
        (url, sent, go, closed)
    }

    #[test]
    fn what_was_asked_ahead_stops_when_another_song_is_pressed_and_is_whole_when_it_is_played() {
        let file = data(BLOCK as usize * 6);
        let second = BLOCK as usize + STEP;
        let (url, sent, go, closed) = drips_to(file.clone(), second);
        let r = Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false)));
        let until = |n: usize| { let t = std::time::Instant::now(); while sent.load(Ordering::SeqCst) < n { assert!(t.elapsed().as_secs() < 20); std::thread::sleep(Duration::from_millis(2)); } };
        r.ahead(true);
        std::thread::scope(|s| {
            let warm = s.spawn(|| r.warm());
            until(second); // its second part is on its way
            r.ahead(false);
            go.send(()).unwrap();
            assert!(warm.join().unwrap().is_err());
        });
        assert!(closed.recv().unwrap(), "the rest of the answer was still read");
        let went = sent.load(Ordering::SeqCst);
        assert!(r.warm().is_err(), "nor is it asked for by one who comes late");
        assert_eq!(sent.load(Ordering::SeqCst), went);
        // pressed after all, it plays to its end; and a player that waited for the start asked ahead asks itself
        let mut buf = vec![0u8; 4096];
        for (first, r) in [(false, r.clone()), (true, Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false))))] {
            std::thread::scope(|s| {
                if first { s.spawn(|| r.warm()); let n = sent.load(Ordering::SeqCst); until(n + 1); s.spawn(|| { std::thread::sleep(Duration::from_millis(30)); r.ahead(false); }); }
                let play = Reading::new(r.for_playing(), there());
                for at in [0, BLOCK - 100, BLOCK * 5] { assert_eq!(play.read_at(at, &mut buf).unwrap(), 4096); assert_eq!(buf, file[at as usize..at as usize + 4096]); }
            });
        }
    }

    #[test]
    fn what_follows_is_asked_for_while_the_last_part_plays_and_each_part_is_there_as_it_lands() {
        let file = data(BLOCK as usize * 9 + 77);
        let (url, sent) = drips(file.clone());
        let play = Reading::new(Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false))), there());
        let sent = || sent.load(Ordering::SeqCst);
        let mut whole = Vec::new();
        for i in 0..10u64 {
            let mut buf = vec![0u8; BLOCK as usize];
            let n = play.read_at(i * BLOCK, &mut buf).unwrap();
            whole.extend_from_slice(&buf[..n]);
            let four = (HEAD * BLOCK) as usize;
            if i == 3 { let t = std::time::Instant::now(); while sent() <= four { assert!(t.elapsed().as_secs() < 20, "nobody asked for it, and it is on its way"); std::thread::sleep(Duration::from_millis(2)); } }
            if i == 4 { assert!(sent() < four + 3 * BLOCK as usize, "played before the whole answer is in: {}", sent()); }
        }
        assert!(whole == file, "every byte, once, in its place");
        let t = std::time::Instant::now();
        while sent() < file.len() { assert!(t.elapsed().as_secs() < 20); std::thread::sleep(Duration::from_millis(2)); } // it counts what it has sent
        assert_eq!(sent(), file.len(), "and none asked for twice");
    }

    // the device's stand-in is Unix's alone
    #[cfg(unix)]
    #[test]
    fn a_lock_ends_what_is_fetched_behind_the_player_and_none_begins_while_locked() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let file = data(BLOCK as usize * 40);
        let next = (HEAD * BLOCK) as usize + STEP; // into the first part behind the start
        let (url, sent, go, closed) = drips_to(file.clone(), next);
        let net = Net { up: Arc::new(|| true), ..net_of(&d) };
        let first = Reading::new(Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false))), net.clone());
        // the last part of the start plays: what follows it is on its way
        for i in 0..HEAD { first.read_at(i * BLOCK, &mut [0u8; 4096]).unwrap(); }
        let t = std::time::Instant::now();
        while sent.load(Ordering::SeqCst) < next { assert!(t.elapsed().as_secs() < 20, "it is fetched while unlocked"); std::thread::sleep(Duration::from_millis(2)); }
        d.lock(commonty_app_core::lock::Why::Asked);
        go.send(()).unwrap(); // what was on the line lands
        assert!(closed.recv().unwrap(), "still read after the lock");
        assert!(!first.file.here(HEAD), "nor is it kept");
        let t = std::time::Instant::now();
        while !first.file.onward.0.lock().unwrap().is_empty() { assert!(t.elapsed().as_secs() < 20, "and nobody waits for it"); std::thread::sleep(Duration::from_millis(2)); }
        // locked, none begins, and none is waited for
        assert!(!(net.behind)(Box::new(|_| unreachable!("locked"))));
    }

    #[test]
    fn the_start_of_the_next_song_waits_until_the_one_that_plays_has_its_own() {
        let file = data(BLOCK as usize * 6);
        let ((url, sent), (next, asked)) = (drips(file.clone()), drips(file.clone()));
        let play = Reading::new(Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false))), there());
        let mut buf = vec![0u8; 4096];
        play.read_at(0, &mut buf).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| Remote::listed_here(&next, file.len() as u64, &new_agent(false)).warm_behind().unwrap());
            play.read_at(BLOCK, &mut buf).unwrap(); // it plays on: the rest of its start comes without being read
            while asked.load(Ordering::SeqCst) == 0 { std::thread::sleep(Duration::from_millis(1)); }
            assert!(sent.load(Ordering::SeqCst) >= (HEAD * BLOCK) as usize, "{}", sent.load(Ordering::SeqCst));
        });
        // the next song's start is in the client before its server has counted the last piece it sent
        let t = std::time::Instant::now();
        while asked.load(Ordering::SeqCst) < (HEAD * BLOCK) as usize { assert!(t.elapsed().as_secs() < 20, "the next song's start never came whole: {}", asked.load(Ordering::SeqCst)); std::thread::sleep(Duration::from_millis(2)); } // it counts what it has sent
        assert!(asked.load(Ordering::SeqCst) >= (HEAD * BLOCK) as usize);
    }

    #[test]
    fn a_part_read_for_a_song_left_stops_on_its_way() {
        let file = data(BLOCK as usize * 12);
        let (url, sent, go, closed) = drips_to(file.clone(), BLOCK as usize * 6 + STEP);
        let play = Reading::new(Arc::new(Remote::listed_here(&url, file.len() as u64, &new_agent(false))), there());
        std::thread::scope(|s| {
            let read = s.spawn(|| play.read_at(BLOCK * 6 + BLOCK / 2 + 1, &mut [0u8; 64]));
            while sent.load(Ordering::SeqCst) < STEP { std::thread::sleep(Duration::from_millis(2)); }
            assert!(play.stop());
            go.send(()).unwrap();
            assert!(read.join().unwrap().is_err());
        });
        assert!(closed.recv().unwrap(), "it was read to its end");
    }

    // the server goes away in the middle and comes back at the same address: with the network away that is
    // said as such, and the same reader reads on; with the network there it is the server's own fault, and
    // a server that says no is never waited for
    #[test]
    fn a_read_that_finds_nobody_is_the_networks_fault_only_while_the_network_is_away() {
        let file = data(BLOCK as usize * 12);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        drop(l);
        let there = Arc::new(AtomicBool::new(false));
        let up: Up = { let t = there.clone(); Arc::new(move || t.load(Ordering::SeqCst)) };
        let remote = Arc::new(Remote::listed_here(&format!("http://{at}/a.mp3"), file.len() as u64, &new_agent(false)));
        let r = Reading::new(remote, Net { up, ..self::there() });
        let mut buf = vec![0u8; 4096];
        let kind = |r: io::Result<usize>| r.unwrap_err().kind();
        for place in [0, BLOCK * 9] {
            assert_eq!(kind(r.read_at(place, &mut buf)), io::ErrorKind::NotConnected);
            there.store(true, Ordering::SeqCst);
            assert_ne!(kind(r.read_at(place, &mut buf)), io::ErrorKind::NotConnected);
            there.store(false, Ordering::SeqCst);
        }
        // back, at the same address; the first answer breaks off in its second part
        let l = TcpListener::bind(at).unwrap();
        let sent = file.clone();
        std::thread::spawn(move || {
            for (n, c) in l.incoming().flatten().enumerate() {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut line, mut want) = (String::new(), (0, 0));
                while r.read_line(&mut line).unwrap_or(0) > 2 {
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { let (a, b) = v.trim().split_once('-').unwrap(); want = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()); }
                    line.clear();
                }
                let mut c = c;
                let _ = write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {}-{}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", want.0, want.1, sent.len(), want.1 - want.0 + 1);
                let to = if n == 0 { BLOCK as usize + 100 } else { want.1 + 1 };
                let _ = c.write_all(&sent[want.0..to]);
            }
        });
        let mut whole = Vec::new();
        while whole.len() < file.len() { let n = r.read_at(whole.len() as u64, &mut buf).unwrap(); whole.extend_from_slice(&buf[..n]); }
        assert!(whole == file, "every byte, once, in its place");
    }
}
