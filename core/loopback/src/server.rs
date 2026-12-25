//! A loopback server (passwords.md, The in-app server): HTTPS on 127.0.0.1
//! and ::1 with the device's certificate, every address under a secret of
//! the service's own, the other end's user checked, `Host` and `Origin`
//! checked. What it serves under the secret is a `Handler`'s; this file is
//! only the walls

use crate::http::{self, Request, Response};
use crate::owner::{owner, Owner};
use crate::tls::{self, Made};
use std::collections::VecDeque;
use std::io::BufReader;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The secret's length in base32 characters: 130 bits
pub const SECRET_LEN: usize = 26;
const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
/// Wrong guesses in a minute before each further one waits
pub const GUESSES: usize = 10;
/// How long a guess waits past them
pub const SLOWED: Duration = Duration::from_secs(1);
/// The most connections open at once
pub const MOST_CONNECTIONS: usize = 64;
/// The most a request body may be (attachments, step 11, stream instead)
pub const MOST_BODY: usize = 8 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(60);

/// A new secret from the system's randomness
pub fn new_secret() -> String {
    let mut b = [0u8; SECRET_LEN];
    getrandom::getrandom(&mut b).expect("system randomness");
    b.iter().map(|x| BASE32[(x & 31) as usize] as char).collect()
}

fn secret_ok(s: &str) -> bool {
    s.len() == SECRET_LEN && s.bytes().all(|c| BASE32.contains(&c))
}

// equal, in time that does not depend on where they differ
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Where the account's Passwords stand (passwords.md, The in-app server)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Commonty locked: every API call 401
    Locked,
    /// Commonty unlocked, Passwords not opened since
    Closed,
    /// the PIN step done; open until then, or until Commonty locks
    Open(Instant),
}

impl State {
    /// `Open` past its time is `Closed`
    pub fn now(self, at: Instant) -> State {
        match self {
            State::Open(t) if at >= t => State::Closed,
            s => s,
        }
    }
}

/// What a handler knows of the request beyond the request itself
pub struct Ctx {
    pub state: State,
    /// the request's path under the secret, starting with `/`
    pub path: String,
    /// the server's own address, `https://127.0.0.1:<port>/<secret>`
    pub base: String,
}

/// A connection taken over after a 101 answer: read, write, and wait for
/// reads no longer than `set_timeout` says
pub trait Duplex: std::io::Read + std::io::Write + Send {
    fn set_timeout(&self, d: Option<Duration>);
}

type Tls = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

struct Upgraded(BufReader<Tls>);

impl std::io::Read for Upgraded {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::io::Write for Upgraded {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.get_mut().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.get_mut().flush()
    }
}

impl Duplex for Upgraded {
    fn set_timeout(&self, d: Option<Duration>) {
        let _ = self.0.get_ref().sock.set_read_timeout(d);
    }
}

/// What answers under the secret
pub trait Handler: Send + Sync + 'static {
    fn handle(&self, req: &Request, ctx: &Ctx) -> Response;
    /// The most a request's body may be; a service that takes files asks for more
    fn most_body(&self) -> usize {
        MOST_BODY
    }
    /// Asked once a request is admitted, before its body is read: where to keep a body too big to
    /// hold in memory, and the most it may be (`None`: in memory, at most `most_body`). The
    /// request is answered by `handle_spooled`. Only what this handler has checked (that the
    /// sender signed in) may be spooled: nothing is on the disk for a stranger
    fn spool(&self, _req: &Request, _ctx: &Ctx) -> Option<Spooling> {
        None
    }
    fn handle_spooled(&self, _req: &Request, _ctx: &Ctx, _body: http::Spool) -> Response {
        Response::bare(501)
    }
}

/// Where a body goes, and its limit
pub struct Spooling {
    pub dir: std::path::PathBuf,
    pub most: u64,
}

/// The server's own answers, before anything of Bitwarden's: `/alive`
pub struct Alive;

impl Handler for Alive {
    fn handle(&self, req: &Request, ctx: &Ctx) -> Response {
        match (req.method.as_str(), ctx.path.as_str()) {
            ("GET", "/alive") => Response::text(200, "text/plain; charset=utf-8", "Commonty Passwords"),
            _ => Response::bare(404),
        }
    }
}

/// What the walls decide about one request
#[derive(Debug, PartialEq, Eq)]
pub enum Admit {
    /// under the secret: the path below it, and the CORS headers to add
    Yes { path: String, cors: Vec<(String, String)> },
    /// a CORS preflight, answered here
    Preflight(Vec<(String, String)>),
    /// refused with a bare 404; `guess` when the secret was wrong
    No { guess: bool },
}

/// Browser extensions' and local apps' origins (the Bitwarden extensions and
/// desktop app's, as Vaultwarden allows them); a web page's never
pub const EXTENSION_ORIGINS: &[&str] = &["chrome-extension://", "moz-extension://", "safari-web-extension://", "file://"];

fn origin_ok(origin: &str, port: u16, origins: &[&str]) -> bool {
    origins.iter().any(|p| origin.starts_with(p) && origin.len() > p.len() || (*p == "file://" && origin == "file://"))
        || origin == format!("https://127.0.0.1:{port}")
        || origin == format!("https://[::1]:{port}")
}

/// The walls, as a function of the request alone: the server's own origin
/// and those starting with one of `origins` get CORS, any other is refused
pub fn admit(req: &Request, secret: &str, port: u16, origins: &[&str]) -> Admit {
    let host = req.header("host").unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("[::1]:{port}") {
        return Admit::No { guess: false };
    }
    let rest = req.path.strip_prefix('/').unwrap_or("");
    let (first, below) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if !same(first.as_bytes(), secret.as_bytes()) {
        return Admit::No { guess: true };
    }
    let mut cors = Vec::new();
    if let Some(origin) = req.header("origin") {
        if !origin_ok(origin, port, origins) {
            return Admit::No { guess: false };
        }
        cors.push(("access-control-allow-origin".to_string(), origin.to_string()));
        cors.push(("vary".to_string(), "Origin".to_string()));
    }
    if req.method == "OPTIONS" && req.header("access-control-request-method").is_some() {
        if cors.is_empty() {
            return Admit::No { guess: false };
        }
        cors.push(("access-control-allow-methods".into(), "GET, POST, PUT, DELETE, OPTIONS".into()));
        let asked = req.header("access-control-request-headers").unwrap_or("");
        if asked.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_, ".contains(&c)) && !asked.is_empty() {
            cors.push(("access-control-allow-headers".into(), asked.to_string()));
        }
        if req.header("access-control-request-private-network") == Some("true") {
            cors.push(("access-control-allow-private-network".into(), "true".into()));
        }
        cors.push(("access-control-max-age".into(), "3600".into()));
        return Admit::Preflight(cors);
    }
    Admit::Yes { path: below.to_string(), cors }
}

/// Wrong guesses at the secret, for slowing them
#[derive(Default)]
pub struct Guesses(Mutex<VecDeque<Instant>>);

impl Guesses {
    /// Counts a wrong guess; how long to wait before answering it
    pub fn wrong(&self, at: Instant) -> Duration {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        while q.front().is_some_and(|t| at.duration_since(*t) > Duration::from_secs(60)) {
            q.pop_front();
        }
        q.push_back(at);
        while q.len() > 4 * GUESSES {
            q.pop_front();
        }
        if q.len() > GUESSES {
            SLOWED
        } else {
            Duration::ZERO
        }
    }
}

/// One service's address: its port and its secret
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub port: u16,
    pub secret: String,
}

impl Service {
    /// A free port and a new secret
    pub fn new() -> Result<Service, String> {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        Ok(Service { port, secret: new_secret() })
    }

    /// The address to give the service's clients
    pub fn address(&self) -> String {
        format!("https://127.0.0.1:{}/{}", self.port, self.secret)
    }

    pub fn valid(&self) -> bool {
        self.port != 0 && secret_ok(&self.secret)
    }
}

struct Shared {
    service: Service,
    origins: &'static [&'static str],
    state: Mutex<State>,
    stop: AtomicBool,
    open: AtomicUsize,
    guesses: Guesses,
    handler: Box<dyn Handler>,
    tls: Arc<rustls::ServerConfig>,
}

/// A running server: stopped when dropped
pub struct Server {
    shared: Arc<Shared>,
    listeners: Vec<(SocketAddr, std::thread::JoinHandle<()>)>,
}

impl Server {
    /// Listens on 127.0.0.1 (and ::1 where the system has it) at the
    /// service's port, with the device's certificate
    pub fn start(service: Service, made: &Made, origins: &'static [&'static str], handler: Box<dyn Handler>) -> Result<Server, String> {
        if !service.valid() {
            return Err("the service's address is damaged: set it up again".into());
        }
        let setup = service;
        let tls = tls::server_config(made)?;
        let shared = Arc::new(Shared {
            service: setup.clone(),
            origins,
            state: Mutex::new(State::Locked),
            stop: AtomicBool::new(false),
            open: AtomicUsize::new(0),
            guesses: Guesses::default(),
            handler,
            tls,
        });
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, setup.port))
            .map_err(|e| format!("port {} on this computer is taken ({e}): set it up again for a new address", setup.port))?;
        let mut sockets = vec![v4];
        if let Ok(v6) = TcpListener::bind((Ipv6Addr::LOCALHOST, setup.port)) {
            sockets.push(v6);
        }
        let mut listeners = Vec::new();
        for l in sockets {
            let addr = l.local_addr().map_err(|e| e.to_string())?;
            let s = shared.clone();
            listeners.push((addr, std::thread::Builder::new().name("passwords".into()).spawn(move || accept(l, s)).map_err(|e| e.to_string())?));
        }
        Ok(Server { shared, listeners })
    }

    pub fn set_state(&self, state: State) {
        *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).now(Instant::now())
    }

    pub fn address(&self) -> String {
        self.shared.service.address()
    }

    pub fn port(&self) -> u16 {
        self.shared.service.port
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for (addr, t) in self.listeners.drain(..) {
            // wake the accept
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(200));
            let _ = t.join();
        }
    }
}

fn accept(l: TcpListener, s: Arc<Shared>) {
    for conn in l.incoming() {
        if s.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(conn) = conn else { continue };
        let (Ok(peer), Ok(local)) = (conn.peer_addr(), conn.local_addr()) else { continue };
        // loopback only, whatever the socket was bound to
        if !matches!(peer.ip(), IpAddr::V4(a) if a.is_loopback()) && !matches!(peer.ip(), IpAddr::V6(a) if a.is_loopback()) {
            continue;
        }
        if owner(peer, local) == Owner::Other {
            continue;
        }
        if s.open.fetch_add(1, Ordering::SeqCst) >= MOST_CONNECTIONS {
            s.open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let s2 = s.clone();
        let spawned = std::thread::Builder::new().name("passwords-conn".into()).spawn(move || {
            serve(conn, &s2);
            s2.open.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            s.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn serve(conn: TcpStream, s: &Shared) {
    let _ = conn.set_read_timeout(Some(IDLE));
    let _ = conn.set_write_timeout(Some(IDLE));
    let _ = conn.set_nodelay(true);
    let Ok(tls) = rustls::ServerConnection::new(s.tls.clone()) else { return };
    let mut stream = BufReader::new(rustls::StreamOwned::new(tls, conn));
    let base = s.service.address();
    loop {
        if s.stop.load(Ordering::SeqCst) {
            return;
        }
        let (mut req, framing) = match http::read_head(&mut stream) {
            Ok(r) => r,
            Err(http::Error::Bad(_)) => {
                let _ = http::write(stream.get_mut(), &mut Response::bare(400), true);
                return;
            }
            Err(http::Error::TooLarge) => {
                let _ = http::write(stream.get_mut(), &mut Response::bare(413), true);
                return;
            }
            Err(_) => return,
        };
        // the body is read only for what is admitted, and a refusal never reads it: such a
        // connection is closed after the answer, as one with an unread body must be
        let admitted = admit(&req, &s.service.secret, s.service.port, s.origins);
        let (mut resp, close) = match admitted {
            Admit::No { guess } => {
                if guess {
                    std::thread::sleep(s.guesses.wrong(Instant::now()));
                }
                // every guess costs a new connection
                (Response::bare(404), true)
            }
            Admit::Preflight(cors) => {
                let mut r = Response::bare(204);
                r.headers.extend(cors);
                (r, req.close || framing.has_body())
            }
            Admit::Yes { path, cors } => {
                let state = s.state.lock().unwrap_or_else(|e| e.into_inner()).now(Instant::now());
                let ctx = Ctx { state, path, base: base.clone() };
                let spooling = if framing.has_body() { s.handler.spool(&req, &ctx) } else { None };
                let read = match spooling {
                    Some(Spooling { dir, most }) => http::spool_body(&mut stream, framing, most, &dir).map(Err),
                    None => http::read_body(&mut stream, framing, s.handler.most_body()).map(Ok),
                };
                match read {
                    Ok(Ok(body)) => {
                        req.body = body;
                        let mut r = s.handler.handle(&req, &ctx);
                        r.headers.extend(cors);
                        (r, req.close)
                    }
                    Ok(Err(spool)) => {
                        let mut r = s.handler.handle_spooled(&req, &ctx, spool);
                        r.headers.extend(cors);
                        (r, req.close)
                    }
                    Err(http::Error::Bad(_)) => {
                        let _ = http::write(stream.get_mut(), &mut Response::bare(400), true);
                        return;
                    }
                    Err(http::Error::TooLarge) => {
                        let _ = http::write(stream.get_mut(), &mut Response::bare(413), true);
                        return;
                    }
                    Err(_) => return,
                }
            }
        };
        let takeover = resp.upgrade.0.take();
        if http::write(stream.get_mut(), &mut resp, close).is_err() {
            return;
        }
        if let (101, Some(then)) = (resp.status, takeover) {
            then(Box::new(Upgraded(stream)));
            return;
        }
        if close {
            let tls = stream.get_mut();
            tls.conn.send_close_notify();
            let _ = std::io::Write::flush(tls);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            query: String::new(),
            headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
            body: vec![],
            close: false,
        }
    }

    const S: &str = "abcdefghijklmnopqrstuvwxyz";

    #[test]
    fn secrets() {
        let a = new_secret();
        assert!(secret_ok(&a) && a != new_secret());
        assert!(!secret_ok("short") && !secret_ok(&"A".repeat(SECRET_LEN)));
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }

    // passwords.md, Threats: a web page in a browser (`web_page_cannot_reach`,
    // the walls' part; the network part is tests/walls.rs)
    #[test]
    fn walls() {
        let host = [("host", "127.0.0.1:9")];
        assert_eq!(admit(&req("GET", &format!("/{S}/api/sync"), &host), S, 9, EXTENSION_ORIGINS), Admit::Yes { path: "/api/sync".into(), cors: vec![] });
        assert_eq!(admit(&req("GET", &format!("/{S}"), &host), S, 9, EXTENSION_ORIGINS), Admit::Yes { path: "/".into(), cors: vec![] });
        assert_eq!(admit(&req("GET", &format!("/{S}/x"), &[("host", "[::1]:9")]), S, 9, EXTENSION_ORIGINS), Admit::Yes { path: "/x".into(), cors: vec![] });
        // a guessed or partial secret
        for p in ["/", "/api/sync", &format!("/{}/api", &S[..25]), &format!("/{S}x/api"), &format!("/x{S}/api")] {
            assert_eq!(admit(&req("GET", p, &host), S, 9, EXTENSION_ORIGINS), Admit::No { guess: true }, "{p}");
        }
        // a rebound name, another port
        for h in ["evil.example:9", "localhost:9", "127.0.0.1:10", "127.0.0.1"] {
            assert_eq!(admit(&req("GET", &format!("/{S}/api"), &[("host", h)]), S, 9, EXTENSION_ORIGINS), Admit::No { guess: false }, "{h}");
        }
        // a web page's origin, even with the secret
        for o in ["https://evil.example", "http://127.0.0.1:9", "null", "chrome-extension://"] {
            let r = req("POST", &format!("/{S}/api/ciphers"), &[("host", "127.0.0.1:9"), ("origin", o)]);
            assert_eq!(admit(&r, S, 9, EXTENSION_ORIGINS), Admit::No { guess: false }, "{o}");
        }
        // the extension's and our own pages' origins are allowed, with CORS
        for o in ["chrome-extension://nngceckbapebfimnlniiiahkandclblb", "moz-extension://1234", "https://127.0.0.1:9", "file://"] {
            let r = req("GET", &format!("/{S}/api/sync"), &[("host", "127.0.0.1:9"), ("origin", o)]);
            match admit(&r, S, 9, EXTENSION_ORIGINS) {
                Admit::Yes { cors, .. } => assert!(cors.contains(&("access-control-allow-origin".into(), o.into())), "{o}"),
                x => panic!("{o}: {x:?}"),
            }
        }
        let pre = req("OPTIONS", &format!("/{S}/api/sync"), &[
            ("host", "127.0.0.1:9"),
            ("origin", "chrome-extension://abc"),
            ("access-control-request-method", "GET"),
            ("access-control-request-headers", "authorization, content-type"),
            ("access-control-request-private-network", "true"),
        ]);
        match admit(&pre, S, 9, EXTENSION_ORIGINS) {
            Admit::Preflight(h) => {
                assert!(h.contains(&("access-control-allow-headers".into(), "authorization, content-type".into())));
                assert!(h.contains(&("access-control-allow-private-network".into(), "true".into())));
            }
            x => panic!("{x:?}"),
        }
        let pre_web = req("OPTIONS", &format!("/{S}/api/sync"), &[("host", "127.0.0.1:9"), ("origin", "https://evil.example"), ("access-control-request-method", "GET")]);
        assert_eq!(admit(&pre_web, S, 9, EXTENSION_ORIGINS), Admit::No { guess: false });
    }

    #[test]
    fn guessing_is_slowed() {
        let g = Guesses::default();
        let t = Instant::now();
        for _ in 0..GUESSES {
            assert_eq!(g.wrong(t), Duration::ZERO);
        }
        assert_eq!(g.wrong(t), SLOWED);
        // guesses spread over the minute still count together
        let g = Guesses::default();
        for i in 0..GUESSES as u64 {
            assert_eq!(g.wrong(t + Duration::from_secs(5 * i)), Duration::ZERO);
        }
        assert_eq!(g.wrong(t + Duration::from_secs(55)), SLOWED);
        // a minute after the first ones, they are forgotten
        assert_eq!(g.wrong(t + Duration::from_secs(200)), Duration::ZERO);
    }

    #[test]
    fn open_ends() {
        let t = Instant::now();
        assert_eq!(State::Open(t + Duration::from_secs(5)).now(t), State::Open(t + Duration::from_secs(5)));
        assert_eq!(State::Open(t).now(t), State::Closed);
        assert_eq!(State::Locked.now(t), State::Locked);
    }
}
