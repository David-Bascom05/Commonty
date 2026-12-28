//! Every healthy box is a front door (docs/design/addresses.md, Copies across
//! homes): its tunnel carries every public site to this listener, which
//! serves a site itself when this box holds a copy of the service behind it,
//! and otherwise forwards the connection over the transport to a box that
//! does. Which box Cloudflare picks says nothing about where copies are.
//!
//! The bytes are passed through as they are (HTTP/1.1 from the tunnel's
//! connector, keep-alive included); only the request's Host is read, to
//! choose the site.
//!
//! A member's site (docs/design/sites.md) is held by the boxes its placement
//! names. The box's program for sites checks those and writes them to a file
//! read here ([`Door`]); a box answers only for a copy it agreed to hold. Each
//! request goes its own way, for the tunnel's connector may send requests for
//! many sites down one connection; a box that does not answer is passed over.
//! Each answer says which box gave it and which door passed it on
//! ([`answerer`]), for the member's devices to find one that changes a site.
//! The sites' tunnel comes in by a listener of its own ([`listen_sites`]).
use crate::copies::{Copies, FleetService, MemberSites};
use crate::replica::{addr_of, path_ok};
use commonty_transport::{Conn, Kind, Transport};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const ALPN: &[u8] = b"commonty/front/1";
// a request's head, up to its blank line
const MOST_HEAD: usize = 16 * 1024;
const DIAL: Duration = Duration::from_secs(6);
// a member's site has another box to ask: how long one may take to be
// reached and to begin its answer, and how long one that did not is asked last
const REACH: Duration = Duration::from_secs(2);
const BEGIN: Duration = Duration::from_secs(8);
const PASSED_OVER: Duration = Duration::from_secs(60);
// visitors served at a time by one listener, how long one may take to ask,
// and how long nothing may pass before the connection ends
const VISITORS: usize = 512;
const ASK: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(120);

// Which boxes hold a member's site
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Door {
    // the member's copy a box must hold to answer (copies.rs, copy_id), and
    // the boxes its placement names: keys in hex
    pub copy: String,
    pub boxes: Vec<String>,
    pub mine_only: bool,
    // whether this box's program has it whole
    pub here: bool,
    // the domains of its member's own that show it, by the controller's word
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

impl Door {
    // whether `me` holds it now: a box a newer placement leaves out does not
    // answer with what it still has
    fn names(&self, me: &[u8; 32]) -> bool {
        self.here && self.boxes.iter().any(|b| key(b).as_ref() == Some(me))
    }
}

#[derive(Default)]
struct Sites {
    doors: BTreeMap<String, Door>,
    // each domain of a member's own, and the site it shows
    names: HashMap<String, String>,
}

impl Sites {
    fn site<'a>(&'a self, host: &'a str, domain: &str) -> Option<&'a str> {
        site_of(host, domain).or_else(|| self.names.get(host).map(String::as_str))
    }
}

type All = Arc<Sites>;

#[derive(Default)]
pub struct Doors {
    read: Mutex<Option<(SystemTime, All)>>,
    bad: Mutex<HashMap<[u8; 32], Instant>>,
}

impl Doors {
    // the file as it is now; a missing or half-made one leaves the last
    fn all(&self, at: &std::path::Path) -> All {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = std::fs::metadata(at).and_then(|m| m.modified()).ok();
        if let Some(t) = changed.filter(|t| read.as_ref().is_none_or(|(was, _)| was != t)) {
            if let Some(all) = commonty_storage::kept::read(at).ok().flatten().and_then(|b| serde_json::from_slice::<BTreeMap<String, Door>>(&b).ok()) {
                let names = all.iter().flat_map(|(label, d)| d.names.iter().map(move |n| (n.clone(), label.clone()))).collect();
                *read = Some((t, Arc::new(Sites { doors: all, names })));
            }
        }
        read.as_ref().map(|(_, all)| all.clone()).unwrap_or_default()
    }

    fn failed(&self, k: [u8; 32]) {
        self.bad.lock().unwrap_or_else(PoisonError::into_inner).insert(k, Instant::now());
    }

    // those that lately did not answer last
    fn order(&self, mut keys: Vec<[u8; 32]>) -> Vec<[u8; 32]> {
        let mut bad = self.bad.lock().unwrap_or_else(PoisonError::into_inner);
        bad.retain(|_, at| at.elapsed() < PASSED_OVER);
        keys.sort_by_key(|k| bad.contains_key(k));
        keys
    }
}

// `name--member` of a host under the sites domain, its previews' too
pub fn site_of<'a>(host: &'a str, domain: &str) -> Option<&'a str> {
    let label = host.strip_suffix(domain)?.strip_suffix('.')?;
    let preview = label.strip_prefix("pr-").and_then(|r| r.split_once("--"));
    Some(match preview {
        Some((n, site)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && site.contains("--") => site,
        _ => label,
    })
}

/// A box as a site's answers name it: its owner's devices know it by its key,
/// visitors only that it is the same one, and not across sites.
pub fn answerer(label: &str, key: &[u8; 32]) -> String {
    let mut h = blake3::Hasher::new_derive_key("commonty 2026-12-25 site answerer");
    h.update(key).update(label.as_bytes());
    hex::encode(&h.finalize().as_bytes()[..8])
}

// said first of all headers: one the box sent itself comes after, and does
// not count
fn named(label: &str, by: &[u8; 32], door: &[u8; 32]) -> Vec<u8> {
    format!("commonty-box: {}\r\ncommonty-door: {}\r\n", answerer(label, by), answerer(label, door)).into_bytes()
}

fn is_header(line: &[u8], name: &[u8]) -> bool {
    line.len() >= name.len() && line[..name.len()].eq_ignore_ascii_case(name)
}

// the head with this request the connection's last, and no change of protocol
// asked for
fn last_request(head: &[u8]) -> Vec<u8> {
    let end = head.windows(4).position(|w| w == b"\r\n\r\n").map_or(head.len(), |i| i + 2);
    let mut out = Vec::with_capacity(head.len() + 20);
    for (i, line) in head[..end].split_inclusive(|b| *b == b'\n').enumerate() {
        if !is_header(line, b"connection:") && !is_header(line, b"upgrade:") {
            out.extend_from_slice(line);
        }
        if i == 0 {
            out.extend_from_slice(b"connection: close\r\n");
        }
    }
    out.extend_from_slice(&head[end..]);
    out
}

// A head with one Host and no line end but CRLF: an HTTP server may end a line
// at a bare LF and so read another Host than host_of does
fn one_reading(head: &[u8]) -> bool {
    let end = head.windows(4).position(|w| w == b"\r\n\r\n").map_or(head.len(), |i| i + 4);
    let head = &head[..end];
    let bare = head.iter().enumerate().any(|(i, b)| match b {
        b'\n' => i == 0 || head[i - 1] != b'\r',
        b'\r' => head.get(i + 1) != Some(&b'\n'),
        _ => false,
    });
    let hosts = head.split(|b| *b == b'\n').filter(|l| l.len() > 5 && l[..5].eq_ignore_ascii_case(b"host:")).count();
    !bare && hosts == 1
}

// Asks one box, and adds `named` to its answer. The visitor's connection comes
// back when nothing was answered
async fn ask(first: &[u8], named: &[u8], client: TcpStream, mut r: impl AsyncRead + Unpin, mut w: impl AsyncWrite + Unpin) -> Result<(), TcpStream> {
    let mut begun = Vec::with_capacity(16 * 1024);
    let begin = async {
        w.write_all(first).await?;
        w.flush().await?;
        loop {
            if r.read_buf(&mut begun).await? == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
            }
            if let Some(i) = begun.windows(2).position(|b| b == b"\r\n") {
                return Ok(i + 2);
            }
            if begun.len() > MOST_HEAD {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
        }
    };
    let line = match tokio::time::timeout(BEGIN, begin).await {
        // an answer before the answer (100 and its like) would take the names
        // in place of the one that counts
        Ok(Ok(n)) if begun.starts_with(b"HTTP/1.1 ") && begun.get(9) != Some(&b'1') => n,
        _ => return Err(client),
    };
    let (cr, mut cw) = client.into_split();
    let head = [&begun[..line], named, &begun[line..]].concat();
    if cw.write_all(&head).await.is_ok() {
        splice(cr, cw, r, w).await;
    }
    Ok(())
}

async fn member_site(copies: &Copies, sites: &MemberSites, label: &str, transport: Option<Arc<dyn Transport>>, head: &[u8], mut client: TcpStream) {
    let head = last_request(head);
    let door = copies.doors.all(&sites.doors).doors.get(label).cloned();
    let copy = door.as_ref().and_then(|d| key(&d.copy));
    let held = door.as_ref().is_some_and(|d| d.names(&copies.me)) && copy.is_some_and(|c| copies.placement(&c).is_some());
    // one nobody holds: the program says so
    if held || door.is_none() {
        if let Ok(to) = TcpStream::connect(&sites.local).await {
            let (r, w) = to.into_split();
            match ask(&head, &named(label, &copies.me, &copies.me), client, r, w).await {
                Ok(()) => return,
                Err(c) => client = c,
            }
        }
    }
    // My hardware only: never by way of another member's box
    if let (Some(door), Some(transport)) = (door.filter(|d| !d.mine_only), transport) {
        let first = [door.copy.as_bytes(), b"\n", &head].concat();
        let book = copies.listed.book();
        let holders = door.boxes.iter().filter_map(|k| key(k)).filter(|k| *k != copies.me && sites.may_hold(k)).collect();
        for to in copies.doors.order(holders) {
            let reached = tokio::time::timeout(REACH, async {
                let conn = transport.dial(&addr_of(&book, &to), ALPN).await.ok()?;
                if !path_ok(&conn.path()) {
                    conn.close("not a path for copies");
                    return None;
                }
                let s = conn.open().await.ok()?;
                Some((conn, s))
            });
            if let Ok(Some((_conn, s))) = reached.await {
                match ask(&first, &named(label, &to, &copies.me), client, s.recv, s.send).await {
                    Ok(()) => return,
                    Err(c) => client = c,
                }
            }
            copies.doors.failed(to);
        }
    }
    unavailable(client).await;
}

fn key(hex: &str) -> Option<[u8; 32]> {
    commonty_storage::stripe::unhex(hex)
}

// The Host a request head names, lowercased, without its port
pub fn host_of(head: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(head).ok()?;
    let line = text.split("\r\n").skip(1).find(|l| l.len() > 5 && l[..5].eq_ignore_ascii_case("host:"))?;
    let host = line[5..].trim().to_ascii_lowercase();
    let host = if host.starts_with('[') {
        host.split_once(']').map_or(host.clone(), |(h, _)| format!("{h}]"))
    } else {
        match host.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h.to_string(),
            _ => host,
        }
    };
    // a name with the root's dot is the same name
    let host = host.strip_suffix('.').map_or(host.clone(), String::from);
    (!host.is_empty()).then_some(host)
}

// the fleet service a host is served by: a site naming it, else the site
// for any host ("*")
pub fn service_for<'a>(copies: &'a Copies, host: Option<&str>) -> Option<&'a FleetService> {
    let sites = &copies.cfg.sites;
    let site = host
        .and_then(|h| sites.iter().find(|s| s.hosts.iter().any(|x| x == h)))
        .or_else(|| sites.iter().find(|s| s.hosts.iter().any(|x| x == "*")))?;
    copies.cfg.fleet.iter().find(|f| f.name == site.service)
}

async fn read_head(s: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(1024);
    let mut byte = [0u8; 1024];
    loop {
        let n = s.read(&mut byte).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(&byte[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(head);
        }
        if head.len() > MOST_HEAD {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "head too long"));
        }
    }
}

// both ways until either side ends, or nothing has passed for IDLE
async fn splice<R1, W1, R2, W2>(r1: R1, w1: W1, r2: R2, w2: W2)
where
    R1: AsyncRead + Unpin,
    W1: AsyncWrite + Unpin,
    R2: AsyncRead + Unpin,
    W2: AsyncWrite + Unpin,
{
    async fn one(mut r: impl AsyncRead + Unpin, mut w: impl AsyncWrite + Unpin, passed: &Mutex<tokio::time::Instant>) {
        let mut some = vec![0; 16 * 1024];
        while let Ok(n @ 1..) = r.read(&mut some).await {
            if w.write_all(&some[..n]).await.is_err() || w.flush().await.is_err() {
                break;
            }
            *passed.lock().unwrap_or_else(PoisonError::into_inner) = tokio::time::Instant::now();
        }
        let _ = w.shutdown().await;
    }
    let passed = Mutex::new(tokio::time::Instant::now());
    let last = || *passed.lock().unwrap_or_else(PoisonError::into_inner);
    let still = async {
        while last().elapsed() < IDLE {
            tokio::time::sleep_until(last() + IDLE).await;
        }
    };
    tokio::select! {
        _ = async { tokio::join!(one(r1, w2, &passed), one(r2, w1, &passed)) } => {}
        () = still => {}
    }
}

async fn nothing(mut s: TcpStream) {
    let _ = s
        .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-type: text/plain\r\ncontent-length: 22\r\nconnection: close\r\n\r\nThere is no site here\n")
        .await;
}

async fn unavailable(mut s: TcpStream) {
    let _ = s
        .write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-type: text/plain\r\ncontent-length: 34\r\nconnection: close\r\n\r\nno copy of this site answers now\r\n")
        .await;
}

async fn local(service: &FleetService, head: &[u8], client: TcpStream) -> Result<(), TcpStream> {
    let Some(at) = &service.local else { return Err(client) };
    let Ok(mut to) = TcpStream::connect(at).await else { return Err(client) };
    if to.write_all(head).await.is_err() {
        return Err(client);
    }
    let (cr, cw) = client.into_split();
    let (tr, tw) = to.into_split();
    splice(cr, cw, tr, tw).await;
    Ok(())
}

// One connection from the tunnel
pub async fn handle(copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>, mut client: TcpStream) {
    let Ok(Ok(head)) = tokio::time::timeout(ASK, read_head(&mut client)).await else { return };
    let host = host_of(&head);
    let member = copies.cfg.member_sites.as_ref().and_then(|m| {
        let host = host.as_deref()?;
        // the domain itself is nobody's site, and no other service's name.
        // Commonty's own domain has names of both: a site's has "--"
        let label = if host == m.domain { "" } else { site_of(host, &m.domain)? };
        (!m.owner_only || label.contains("--")).then_some((m, label))
    });
    if let Some((sites, label)) = member {
        return member_site(&copies, sites, label, transport, &head, client).await;
    }
    // the tunnel's connector sends the next request, for any name, down a
    // connection it has, and that may be a member's site. Nothing behind this
    // door changes protocol, so an Upgrade ends its connection too
    let head = if copies.cfg.member_sites.is_some() { last_request(&head) } else { head };
    let Some(service) = service_for(&copies, host.as_deref()).cloned() else {
        unavailable(client).await;
        return;
    };
    let client = if copies.runs(&service.name) {
        match local(&service, &head, client).await {
            Ok(()) => return,
            Err(c) => c,
        }
    } else {
        client
    };
    let Some(transport) = transport else {
        unavailable(client).await;
        return;
    };
    let book = copies.listed.book();
    for to in copies.holders(&service.name).into_iter().filter(|k| *k != copies.me) {
        let addr = addr_of(&book, &to);
        let Ok(Ok(conn)) = tokio::time::timeout(DIAL, transport.dial(&addr, ALPN)).await else { continue };
        if !path_ok(&conn.path()) {
            conn.close("not a path for copies");
            continue;
        }
        let Ok(mut s) = conn.open().await else { continue };
        let mut first = format!("{}\n", service.name).into_bytes();
        first.extend_from_slice(&head);
        if s.send.write_all(&first).await.is_err() {
            continue;
        }
        let (cr, cw) = client.into_split();
        splice(cr, cw, s.recv, s.send).await;
        return;
    }
    unavailable(client).await;
}

// One connection from the sites' tunnel: a site by its address or by a domain
// of its member's own, and nothing else. Any name may be made to lead here, and
// none of them may show what Commonty itself serves
async fn handle_site(copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>, mut client: TcpStream) {
    let Ok(Ok(head)) = tokio::time::timeout(ASK, read_head(&mut client)).await else { return };
    let found = copies.cfg.member_sites.as_ref().zip(host_of(&head)).and_then(|(sites, host)| {
        Some((sites, copies.doors.all(&sites.doors).site(&host, &sites.domain)?.to_string()))
    });
    match found {
        Some((sites, label)) => member_site(&copies, sites, &label, transport, &head, client).await,
        None => nothing(client).await,
    }
}

pub async fn listen_sites(listener: TcpListener, copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>) {
    visitors(listener, move |s| handle_site(copies.clone(), transport.clone(), s)).await;
}

pub async fn listen(listener: TcpListener, copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>) {
    visitors(listener, move |s| handle(copies.clone(), transport.clone(), s)).await;
}

// Each visitor's connection served, so many at a time. This is the storage
// service, which members save through: those past the most wait in the
// system's own queue, where they take no handle of it
async fn visitors<F: Future<Output = ()> + Send + 'static>(listener: TcpListener, serve: impl Fn(TcpStream) -> F) {
    let room = Arc::new(tokio::sync::Semaphore::new(VISITORS));
    loop {
        let Ok(place) = room.clone().acquire_owned().await else { return };
        let Ok((s, _)) = listener.accept().await else {
            // out of handles, or a visitor gone already: not asked in a spin
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        let served = serve(s);
        tokio::spawn(async move {
            served.await;
            drop(place);
        });
    }
}

// Requests another box's front door forwards here: from boxes only, for a
// service this box runs, to where it answers on this box
pub async fn answer(copies: Arc<Copies>, conn: Conn) {
    if conn.peer().kind != Kind::Box || !path_ok(&conn.path()) {
        conn.close("front doors are boxes");
        return;
    }
    while let Ok(mut s) = conn.accept().await {
        let copies = copies.clone();
        tokio::spawn(async move {
            let mut name = Vec::new();
            let mut b = [0u8; 1];
            // a fleet service's name, or a member's copy in hex
            while name.len() <= 64 {
                if s.recv.read_exact(&mut b).await.is_err() {
                    return;
                }
                if b[0] == b'\n' {
                    break;
                }
                name.push(b[0]);
            }
            let name = String::from_utf8_lossy(&name).to_string();
            let member = copies.cfg.member_sites.as_ref().filter(|_| name.len() == 64);
            let mut first = Vec::new();
            let at = if let Some(sites) = member {
                let agreed = key(&name).and_then(|c| copies.placement(&c)).is_some_and(|p| sites.owner_only || !p.mine_only);
                if !agreed {
                    return;
                }
                // the site the request names must be the one asked for, and
                // the only one: the program here answers for all it holds
                let Ok(Ok(head)) = tokio::time::timeout(BEGIN, read_head(&mut s.recv)).await else { return };
                let doors = copies.doors.all(&sites.doors);
                let named = host_of(&head).filter(|_| one_reading(&head));
                let door = named.as_deref().and_then(|h| doors.doors.get(doors.site(h, &sites.domain)?));
                first = last_request(&head);
                door.is_some_and(|d| d.copy == name && (sites.owner_only || !d.mine_only) && d.names(&copies.me)).then_some(&sites.local)
            } else {
                copies.cfg.fleet.iter().find(|f| f.name == name).filter(|f| copies.runs(&f.name)).and_then(|f| f.local.as_ref())
            };
            let Some(at) = at else { return };
            let Ok(mut to) = TcpStream::connect(at).await else { return };
            if to.write_all(&first).await.is_err() {
                return;
            }
            let (tr, tw) = to.into_split();
            splice(s.recv, s.send, tr, tw).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_found_by_its_label_and_each_request_ends_its_connection() {
        let site = |h: &'static str| site_of(h, "sites.example");
        assert_eq!(site("blog--ann.sites.example"), Some("blog--ann"));
        assert_eq!(site("pr-7--blog--ann.sites.example"), Some("blog--ann"));
        assert_eq!(site("pr-7--ann.sites.example"), Some("pr-7--ann"));
        assert_eq!(site("sites.example"), None);
        assert_eq!(site("blog--ann.xsites.example"), None);
        let head = b"GET / HTTP/1.1\r\nHost: a\r\nConnection: keep-alive\r\n\r\nrest";
        assert_eq!(last_request(head), b"GET / HTTP/1.1\r\nconnection: close\r\nHost: a\r\n\r\nrest");
    }

    #[test]
    fn a_connection_ends_after_a_request_whatever_it_asks_to_change_to() {
        let git = b"GET / HTTP/1.1\r\nHost: git.example\r\n\r\nGET / HTTP/1.1\r\nHost: blog--ann.sites.example\r\n\r\n";
        assert!(last_request(git).starts_with(b"GET / HTTP/1.1\r\nconnection: close\r\nHost: git.example\r\n"));
        for to in ["websocket", "h2c", "x"] {
            let socket = format!("GET / HTTP/1.1\r\nHost: a\r\nConnection: Upgrade\r\nupgrade: {to}\r\n\r\n");
            assert_eq!(last_request(socket.as_bytes()), b"GET / HTTP/1.1\r\nconnection: close\r\nHost: a\r\n\r\n");
        }
    }

    #[test]
    fn a_head_that_can_be_read_two_ways_is_not_taken() {
        assert!(one_reading(b"GET / HTTP/1.1\r\nHost: a\r\n\r\nbody\nHost: b"));
        for head in ["GET / HTTP/1.1\nHost: b\r\nHost: a\r\n\r\n", "GET / HTTP/1.1\r\nX: 1\nHost: b\r\nHost: a\r\n\r\n", "GET / HTTP/1.1\r\nHost: a\r\nhost: b\r\n\r\n", "GET / HTTP/1.1\r\nHost: a\rHost: b\r\n\r\n", "GET / HTTP/1.1\r\n\r\n"] {
            assert!(!one_reading(head.as_bytes()), "{head:?}");
        }
    }

    #[test]
    fn the_host_is_read_from_the_head() {
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nHost: blog--ann.sites.example.\r\n\r\n").as_deref(), Some("blog--ann.sites.example"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nHost: Git.Commonty.org\r\n\r\n").as_deref(), Some("git.commonty.org"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nuser-agent: x\r\nhost: git-home1.commonty.org:443\r\n\r\n").as_deref(), Some("git-home1.commonty.org"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nhost: [::1]:80\r\n\r\n").as_deref(), Some("[::1]"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\n\r\n"), None);
    }
}
