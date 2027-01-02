//! The door under input nobody chose (docs/design/testing/device-core.md,
//! rank 3): the real server on a real socket, spoken to with seeded random
//! requests and damaged frames, at every level, with locks and refusals in
//! the middle. Whatever comes: no handler dies, no bytes stay on disk, and
//! the app is asked to serve only what it may.
//!
//! `AGENT_FUZZ_SEED` and `AGENT_FUZZ_ROUNDS` for a longer run or another
//! one; a failure names the seed and the round

use super::*;
use crate::ipc::Listener;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

/// splitmix64: the same run from the same seed, everywhere
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// What the app saw of the connection under way, and what it must not have
#[derive(Default)]
struct Seen {
    random: u64,
    level: proto::Level,
    allowed: bool,
    risks_allowed: Vec<Risk>,
    served: u64,
    served_in_all: u64,
    risky: u64,
    locks: u64,
    broken: Vec<String>,
}

struct App {
    // 0: locked
    session: AtomicU64,
    seen: Mutex<Seen>,
}

impl Backend for App {
    fn session(&self) -> Option<u64> {
        Some(self.session.load(Ordering::SeqCst)).filter(|&e| e != 0)
    }
    fn show_unlock(&self) {}
    fn ask(&self, q: &Question) -> bool {
        let mut seen = guard(&self.seen);
        let mut random = Random(seen.random);
        let yes = !random.one_in(4);
        // the app locks while the person is being asked
        let lock = random.one_in(16);
        seen.random = random.next();
        if lock {
            self.session.store(0, Ordering::SeqCst);
            seen.locks += 1;
        }
        if yes && !lock {
            match q {
                Question::Use { .. } => seen.allowed = true,
                Question::Risk { risk, .. } => seen.risks_allowed.push(risk.clone()),
            }
        }
        yes
    }
    fn serve(&self, req: Request, input: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        let mut seen = guard(&self.seen);
        let what = format!("{req:?}");
        if self.session().is_none() {
            seen.broken.push(format!("served while locked: {what}"));
        }
        if !seen.allowed {
            seen.broken.push(format!("served without an Allow: {what}"));
        }
        if seen.level == proto::Level::Read && req.writes() {
            seen.broken.push(format!("a change at Read: {what}"));
        }
        if let Some(risk) = req.risk() {
            seen.risky += 1;
            if seen.level != proto::Level::All {
                match seen.risks_allowed.iter().position(|r| *r == risk) {
                    Some(i) => drop(seen.risks_allowed.remove(i)),
                    None => seen.broken.push(format!("a risky step unasked: {what}")),
                }
            }
        }
        if req.input() != input.map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX)) {
            seen.broken.push(format!("not the bytes said: {what}"));
        }
        seen.served += 1;
        seen.served_in_all += 1;
        Ok(match seen.served % 3 {
            0 => Reply::Then(json!({}), vec![Box::new(&b"some bytes"[..])]),
            _ => Reply::Json(json!({})),
        })
    }
    fn serve_photos(&self, req: Request, _: &Program, _: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.serve(req, input, confirm)
    }
    fn level(&self, _: &Program, _: Service) -> proto::Level {
        guard(&self.seen).level
    }
}

// a new program each connection, so no earlier answer or ask limit counts
fn a_new_program(_: u32) -> Option<Program> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    Some(Program { path: format!("program-{n}").into(), digest: format!("{n:064}"), process: None })
}

const REQUESTS: &[&str] = &[
    r#"{"do":"git.repos"}"#,
    r#"{"do":"git.list","repo":"a"}"#,
    r#"{"do":"git.delete","repo":"a"}"#,
    r#"{"do":"git.public","repo":"a"}"#,
    r#"{"do":"git.releaseDelete","repo":"a","tag":"v1"}"#,
    r#"{"do":"git.at","owner":"family","request":{"do":"git.delete","repo":"a"}}"#,
    r#"{"do":"files.list"}"#,
    r#"{"do":"files.get","name":"a.txt"}"#,
    r#"{"do":"files.put","name":"a.txt","size":5}"#,
    r#"{"do":"files.delete","name":"a.txt"}"#,
    r#"{"do":"mail.list","unread":true}"#,
    r#"{"do":"mail.send","to":"bo","subject":"s","body":"b"}"#,
    r#"{"do":"photos.list"}"#,
    r#"{"do":"photos.looks"}"#,
    r#"{"do":"photos.looks","change":{"delete":{"look":"Sun"}}}"#,
    r#"{"do":"photos.edit","id":"0000000000000000000000000000000000000000000000000000000000000000","adjust":{"exposure":1}}"#,
    r##"{"do":"photos.cutout","id":"0000000000000000000000000000000000000000000000000000000000000000","selection":"00000000000000000000000000000000","outline":"#FFFFFF"}"##,
    r#"{"do":"photos.select","id":"0000000000000000000000000000000000000000000000000000000000000000","point":{"x":0.5,"y":0.5}}"#,
    r#"{"do":"photos.video","from":"2026-06-01","to":"2026-08-31","title":"Summer","size":0}"#,
    r#"{"do":"photos.memories","from":"2026-06-01","to":"2026-08-31"}"#,
    r#"{"do":"photos.collages","of":"00000000000000000000000000000000","as":"png","page":1}"#,
    r#"{"do":"photos.collage","ids":["0000000000000000000000000000000000000000000000000000000000000000"],"template":"birthday","size":"a4"}"#,
    r#"{"do":"photos.faces","id":"0000000000000000000000000000000000000000000000000000000000000000"}"#,
    r#"{"do":"find","app":"photos","words":"dog","chips":[{"kind":"year","value":"2024"}],"limit":5}"#,
    r#"{"do":"photos.edit","ids":["0000000000000000000000000000000000000000000000000000000000000000"],"date":{"at":"about 1974"},"place":"Paris"}"#,
    r#"{"do":"photos.trash","ids":["0000000000000000000000000000000000000000000000000000000000000000"]}"#,
    r#"{"do":"photos.restore","ids":["0000000000000000000000000000000000000000000000000000000000000000"]}"#,
    r#"{"do":"photos.favourite","ids":["0000000000000000000000000000000000000000000000000000000000000000"],"on":true}"#,
    r#"{"do":"photos.archive","ids":["0000000000000000000000000000000000000000000000000000000000000000"],"on":true}"#,
    r#"{"do":"photos.hide","ids":["0000000000000000000000000000000000000000000000000000000000000000"]}"#,
    r#"{"do":"photos.similar","kind":"series"}"#,
    r#"{"do":"photos.compare","ids":["0000000000000000000000000000000000000000000000000000000000000000","1111111111111111111111111111111111111111111111111111111111111111"]}"#,
    r#"{"do":"photos.propose","keep":["0000000000000000000000000000000000000000000000000000000000000000"],"go":["1111111111111111111111111111111111111111111111111111111111111111"]}"#,
    r#"{"do":"computers.list"}"#,
    r#"{"do":"computers.sign","data":"00"}"#,
];

fn service_of(request: &str) -> &str {
    // a search names its service as its app
    let (name, end) = if request.contains(r#""do":"find""#) { (r#""app":""#, '"') } else { (r#""do":""#, '.') };
    let start = request.find(name).unwrap() + name.len();
    request[start..].split(end).next().unwrap()
}

fn frame(kind: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
    out
}

/// A connection's bytes: mostly right, sometimes damaged anywhere
fn conversation(random: &mut Random, locked: bool) -> Vec<u8> {
    let first = REQUESTS[random.below(REQUESTS.len())];
    let service = service_of(first);
    // a person at a terminal waits ten minutes for a PIN: only when unlocked
    let interactive = !locked && random.one_in(2);
    let version = if random.one_in(20) { 2 } else { proto::VERSION };
    let mut out = frame(b'J', format!(r#"{{"version":{version},"service":"{service}","interactive":{interactive}}}"#).as_bytes());
    for n in 0..1 + random.below(4) {
        let request = match n {
            0 => first,
            // mostly the same service's, sometimes another's
            _ if random.one_in(8) => REQUESTS[random.below(REQUESTS.len())],
            _ => {
                let same: Vec<&str> = REQUESTS.iter().copied().filter(|r| service_of(r) == service).collect();
                same[random.below(same.len())]
            }
        };
        out.extend(frame(b'J', request.as_bytes()));
        if request.contains("files.put") {
            let size = if random.one_in(5) { random.below(9) } else { 5 };
            out.extend(frame(b'D', &b"hellohello"[..size]));
            out.extend(frame(b'E', b""));
        }
    }
    // damage
    while random.one_in(4) && !out.is_empty() {
        let at = random.below(out.len());
        match random.below(6) {
            0 => out[at] ^= 1 << random.below(8),
            1 => out.truncate(at),
            2 => out.insert(at, random.next() as u8),
            3 => drop(out.remove(at)),
            4 => {
                let again = out[at..].to_vec();
                out.extend(again);
            }
            _ => {
                let odd = b"JDEX"[random.below(4)];
                let length = [0, 1, 4096, 4097, 1 << 18, 1 << 20, u32::MAX][random.below(7)];
                let mut head = vec![odd];
                head.extend(length.to_be_bytes());
                out.splice(at..at, head);
            }
        }
    }
    out
}

fn number(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

#[test]
fn the_requests_the_fuzz_starts_from_are_requests() {
    for request in REQUESTS {
        let parsed = proto::parse(request.as_bytes()).unwrap_or_else(|e| panic!("{request}: {e}"));
        assert_eq!(parsed.service().name().to_lowercase(), service_of(request));
    }
}

static WHERE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static HELD: Mutex<Vec<std::os::fd::OwnedFd>> = Mutex::new(Vec::new());
// the connected sockets the helper looked at, for the message when none was the app's
static LOOKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

// the app's end of the connection held a second time, as a process holds it
// that starts between a Mac's accept and its close-on-exec (two steps there)
fn a_program_beside_one_that_holds_its_connection(pid: u32) -> Option<Program> {
    use std::os::fd::BorrowedFd;
    // a Mac's temporary folder is a link (/var -> /private/var): both sides as the disk has them
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let path = WHERE.get().map(|p| real(p));
    let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) }.clamp(256, 4096) as i32;
    for fd in 3..limit {
        let mut listens: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // the one that listens is left; a system that does not answer this for a unix
        // socket (macOS) is told apart below, as the listener has no other end
        if unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_ACCEPTCONN, (&mut listens as *mut libc::c_int).cast(), &mut size) } == 0 && listens != 0 {
            continue;
        }
        let Ok(copy) = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned() else { continue };
        let socket = UnixStream::from(copy);
        let (Ok(local), Ok(peer)) = (socket.local_addr(), socket.peer_addr()) else { continue };
        guard(&LOOKED).push(format!("{fd}: {:?} to {:?}", local.as_pathname(), peer.as_pathname()));
        if local.as_pathname().map(real) == path {
            guard(&HELD).push(socket.into());
        }
    }
    a_new_program(pid)
}

#[test]
fn a_connection_ends_for_the_command_also_while_another_process_holds_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = WHERE.get_or_init(|| tmp.path().join("agent").join("agent.sock")).clone();
    let app = Arc::new(App { session: AtomicU64::new(1), seen: Mutex::new(Seen::default()) });
    let server = Server::start_as(app, Listener::bind(&path).unwrap(), &tmp.path().join("in"), a_program_beside_one_that_holds_its_connection);
    // also once the command has said all it will
    for said_all in [false, true] {
        let mut socket = UnixStream::connect(&path).unwrap();
        // only a connection never ended meets this
        socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        socket.write_all(&frame(b'J', br#"{"version":0,"service":"git","interactive":false}"#)).unwrap();
        if said_all {
            socket.shutdown(Shutdown::Write).unwrap();
        }
        let mut answer = Vec::new();
        let ended = socket.read_to_end(&mut answer);
        let looked = guard(&LOOKED).clone();
        assert!(!guard(&HELD).is_empty(), "nobody else held the connection: {} sockets looked at for {path:?}: {looked:?}", looked.len());
        assert!(String::from_utf8_lossy(&answer).contains("another version of Commonty"), "{answer:?}");
        ended.unwrap_or_else(|e| panic!("the connection was not ended, the command's side shut: {said_all}: {e}"));
        guard(&HELD).clear();
        guard(&LOOKED).clear();
    }
    server.stop();
}

#[test]
fn whatever_comes_down_the_socket_only_what_may_be_is_served() {
    let seed = number("AGENT_FUZZ_SEED", 1);
    let rounds = number("AGENT_FUZZ_ROUNDS", 3000);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("agent").join("agent.sock");
    let incoming = tmp.path().join("in");
    let app = Arc::new(App { session: AtomicU64::new(1), seen: Mutex::new(Seen::default()) });
    let server = Server::start_as(app.clone(), Listener::bind(&path).unwrap(), &incoming, a_new_program);
    let mut random = Random(seed);
    for round in 0..rounds {
        let locked = random.one_in(8);
        app.session.store(if locked { 0 } else { round + 2 }, Ordering::SeqCst);
        {
            let mut seen = guard(&app.seen);
            seen.random = random.next();
            seen.level = [proto::Level::Ask, proto::Level::Read, proto::Level::Default, proto::Level::All][random.below(4)];
            seen.allowed = false;
            seen.risks_allowed.clear();
        }
        let bytes = conversation(&mut random, locked);
        let mut socket = UnixStream::connect(&path).unwrap();
        // before anything is sent, as macOS takes no limit on a socket the other
        // end closed (EINVAL); a server with too many open closes unread, and
        // the read below then ends at once
        if let Err(e) = socket.set_read_timeout(Some(Duration::from_secs(20))) {
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "seed {seed}, round {round}: {e}");
        }
        // the server may close before it has read everything
        let _ = socket.write_all(&bytes);
        let _ = socket.shutdown(Shutdown::Write);
        let mut answers = Vec::new();
        if let Err(e) = socket.read_to_end(&mut answers) {
            let open = server.open.load(Ordering::SeqCst);
            assert!(e.kind() == std::io::ErrorKind::ConnectionReset, "seed {seed}, round {round}: the connection was not ended, {open} handlers at work: {e}");
        }
        let seen = guard(&app.seen);
        assert!(seen.broken.is_empty(), "seed {seed}, round {round}: {:?}\nsent: {:?}", seen.broken, String::from_utf8_lossy(&bytes));
    }
    // a handler that panicked never counts itself out
    let started = Instant::now();
    while server.open.load(Ordering::SeqCst) != 0 {
        assert!(started.elapsed() < Duration::from_secs(20), "seed {seed}: {} handlers never ended", server.open.load(Ordering::SeqCst));
        std::thread::yield_now();
    }
    assert_eq!(std::fs::read_dir(&incoming).unwrap().count(), 0, "seed {seed}: bytes that came in were left on disk");
    server.stop();
    let seen = guard(&app.seen);
    println!("seed {seed}: {rounds} connections, {} requests served, {} of them risky, {} locks while asked", seen.served_in_all, seen.risky, seen.locks);
    // the run reached what it checks
    assert!(seen.served_in_all > rounds / 4 && seen.risky > rounds / 50 && seen.locks > 0, "seed {seed}: too little was reached");
}
