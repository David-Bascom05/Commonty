//! The loopback server's walls over real connections (passwords.md,
//! Threats: a web page in a browser, another person on the same computer,
//! a stolen device locked)

use commonty_loopback::server::{Alive, Server, Service, State, EXTENSION_ORIGINS, GUESSES, SLOWED};
use commonty_loopback::tls::Made;

#[derive(Clone)]
struct Setup {
    port: u16,
    secret: String,
    made: Made,
}

impl Setup {
    fn new() -> Setup {
        let s = Service::new().unwrap();
        Setup { port: s.port, secret: s.secret, made: commonty_loopback::tls::make().unwrap() }
    }
    fn service(&self) -> Service {
        Service { port: self.port, secret: self.secret.clone() }
    }
    #[allow(dead_code)]
    fn address(&self) -> String {
        self.service().address()
    }
}

fn start(s: &Setup) -> Result<Server, String> {
    Server::start(s.service(), &s.made, EXTENSION_ORIGINS, Box::new(Alive))
}

use rustls::pki_types::{CertificateDer, ServerName};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn client(setup: &Setup) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(setup.made.ca.clone())).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// One request on a new connection: the status, and whether the server
/// closed the connection after it
fn ask(setup: &Setup, raw: &str) -> (u16, String, bool) {
    let tcp = TcpStream::connect(("127.0.0.1", setup.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let conn = rustls::ClientConnection::new(client(setup), ServerName::try_from("127.0.0.1").unwrap()).unwrap();
    let mut s = rustls::StreamOwned::new(conn, tcp);
    s.write_all(raw.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    // read the answer: the head, then content-length bytes
    let (status, body) = loop {
        let n = s.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break parse(&buf).unwrap();
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(r) = parse(&buf) {
            break r;
        }
    };
    // closed: a further read ends
    s.sock.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let closed = matches!(s.read(&mut chunk), Ok(0) | Err(_)) && {
        let _ = s.write_all(b"GET / HTTP/1.1\r\n\r\n");
        matches!(s.read(&mut chunk), Ok(0) | Err(_))
    };
    (status, body, closed)
}

fn parse(buf: &[u8]) -> Option<(u16, String)> {
    let text = std::str::from_utf8(buf).ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let len: usize = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(|v| v.trim().parse().unwrap()))?;
    (body.len() >= len).then(|| (status, body[..len].to_string()))
}

fn get(setup: &Setup, path: &str, host: &str, extra: &str) -> (u16, String, bool) {
    ask(setup, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n"))
}

#[test]
fn web_page_cannot_reach() {
    let setup = Setup::new();
    let server = start(&setup).unwrap();
    server.set_state(State::Closed);
    let host = format!("127.0.0.1:{}", setup.port);
    let good = format!("/{}/alive", setup.secret);
    assert_eq!(get(&setup, &good, &host, "").0, 200);
    let (status, body, _) = get(&setup, &good, &host, "Origin: chrome-extension://abc\r\n");
    assert_eq!((status, body.as_str()), (200, "Commonty Passwords"));
    // a guessed path, a rebound name, a web page's origin: nothing, and closed
    let bad = [
        get(&setup, "/alive", &host, ""),
        get(&setup, &format!("/{}/alive", "a".repeat(26)), &host, ""),
        get(&setup, &good, &format!("evil.example:{}", setup.port), ""),
        get(&setup, &good, &host, "Origin: https://evil.example\r\n"),
    ];
    for (i, (status, body, closed)) in bad.iter().enumerate() {
        assert_eq!((*status, body.as_str(), *closed), (404, "", true), "case {i}");
    }
    // guessing is slowed past the allowance (a few guesses were spent above)
    for _ in 0..GUESSES {
        get(&setup, "/guess", &host, "");
    }
    let t = Instant::now();
    get(&setup, "/guess", &host, "");
    assert!(t.elapsed() >= SLOWED, "guess {} answered in {:?}", GUESSES + 2, t.elapsed());
    // the right secret is never slowed
    let t = Instant::now();
    assert_eq!(get(&setup, &good, &host, "").0, 200);
    assert!(t.elapsed() < SLOWED);
}

#[test]
fn keeps_alive_and_refuses_odd_requests() {
    let setup = Setup::new();
    let server = start(&setup).unwrap();
    server.set_state(State::Closed);
    let host = format!("127.0.0.1:{}", setup.port);
    let good = format!("/{}/alive", setup.secret);
    let (status, _, closed) = get(&setup, &good, &host, "");
    assert!(status == 200 && !closed, "kept open for the next request");
    let (status, _, closed) = get(&setup, &good, &host, "Connection: close\r\n");
    assert!(status == 200 && closed);
    let (status, _, closed) = ask(&setup, &format!("GET {good} HTTP/1.1\r\nHost: {host}\r\nHost: {host}\r\n\r\n"));
    assert!(status == 400 && closed);
    let big = format!("POST {good} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 999999999\r\n\r\n");
    let (status, _, closed) = ask(&setup, &big);
    assert!(status == 413 && closed);
}

// passwords.md, Threats: the device's certificate authority misused: a
// client that trusts the device's authority still refuses the server under
// any name but the loopback address
#[test]
fn certificate_for_loopback_only() {
    let setup = Setup::new();
    let _server = start(&setup).unwrap();
    for name in ["localhost", "commonty.org"] {
        let tcp = TcpStream::connect(("127.0.0.1", setup.port)).unwrap();
        let conn = rustls::ClientConnection::new(client(&setup), ServerName::try_from(name).unwrap()).unwrap();
        let mut s = rustls::StreamOwned::new(conn, tcp);
        let e = s.write_all(b"GET / HTTP/1.1\r\n\r\n").and_then(|_| s.flush()).and_then(|_| s.read(&mut [0u8; 16]).map(|_| ()));
        assert!(e.is_err(), "{name} must not verify");
    }
}

#[test]
fn port_taken_is_said() {
    let setup = Setup::new();
    let _first = start(&setup).unwrap();
    let e = start(&setup).err().unwrap();
    assert!(e.contains("taken"), "{e}");
}

// passwords.md, Threats: another person on the same computer
// (`other_user_refused`): a client running as another user, with the
// secret, is closed before TLS. Needs a second user to run as (`sudo -n -u
// nobody`), which CI's Linux runners give; COMMONTY_OTHER_USER=1 there makes
// its absence a failure rather than a skip
#[cfg(target_os = "linux")]
#[test]
fn other_user_refused() {
    let required = std::env::var("COMMONTY_OTHER_USER").is_ok();
    let can = std::process::Command::new("sudo").args(["-n", "-u", "nobody", "true"]).status().is_ok_and(|s| s.success());
    if !can {
        assert!(!required, "no second user to run as");
        eprintln!("other_user_refused: no `sudo -n -u nobody` here; CI runs it");
        return;
    }
    let setup = Setup::new();
    let server = start(&setup).unwrap();
    server.set_state(State::Closed);
    let url = format!("https://127.0.0.1:{}/{}/alive", setup.port, setup.secret);
    // the same request as this user is answered...
    let mine = std::process::Command::new("curl").args(["-sk", "-o", "/dev/null", "-w", "%{http_code}", &url]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&mine.stdout), "200");
    // ...and as another user it is closed before TLS
    let theirs = std::process::Command::new("sudo")
        .args(["-n", "-u", "nobody", "curl", "-sk", "-o", "/dev/null", "-w", "%{http_code}", &url])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&theirs.stdout), "000", "closed, no answer");
    assert!(!theirs.status.success());
}

// a 101 answer hands the connection, TLS and all, to the handler's takeover
#[test]
fn upgrade_takes_the_connection() {
    struct Echo;
    impl commonty_loopback::server::Handler for Echo {
        fn handle(&self, _req: &commonty_loopback::http::Request, ctx: &commonty_loopback::server::Ctx) -> commonty_loopback::http::Response {
            if ctx.path != "/ws" {
                return commonty_loopback::http::Response::bare(404);
            }
            commonty_loopback::http::Response::new(101).with("upgrade", "test").upgrade(Box::new(|mut s| {
                let mut b = [0u8; 4];
                s.read_exact(&mut b).unwrap();
                s.write_all(&b).unwrap();
                s.flush().unwrap();
            }))
        }
    }
    let setup = Setup::new();
    let server = Server::start(setup.service(), &setup.made, EXTENSION_ORIGINS, Box::new(Echo)).unwrap();
    server.set_state(State::Closed);
    let tcp = TcpStream::connect(("127.0.0.1", setup.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let conn = rustls::ClientConnection::new(client(&setup), ServerName::try_from("127.0.0.1").unwrap()).unwrap();
    let mut s = rustls::StreamOwned::new(conn, tcp);
    s.write_all(format!("GET /{}/ws HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", setup.secret, setup.port).as_bytes()).unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut b = [0u8; 1];
        s.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    assert!(head.starts_with(b"HTTP/1.1 101 "), "{}", String::from_utf8_lossy(&head));
    s.write_all(b"ping").unwrap();
    let mut back = [0u8; 4];
    s.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"ping");
}
