//! The app's side of the door (docs/design/agent.md): each connection's
//! program read from the kernel, nothing served while locked, every request
//! checked at the edge (proto.rs), asked about when it must be, and handed
//! to the app. Locking and Stop end connections
use crate::frame::{self, Frame};
use crate::gate::{Decision, Gate, Row};
use crate::ipc::{Closer, Listener, Peer, Stream};
use crate::peer::{self, Program};
use crate::proto::{self, Answer, Grant, Hello, Request, Risk, Service, MOST_JSON};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const UNLOCK: &str = "Unlock Commonty to continue";
pub const LOCKED: &str = "Commonty is locked: unlock it to continue";
pub const WAITING: &str = "Waiting for you in the Commonty app";
const MOST_CONNECTIONS: usize = 32;
const UNLOCK_WAIT: Duration = Duration::from_secs(600);

/// What the person is asked
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Use { program: Program, service: Service },
    Risk { program: Program, risk: Risk },
}

impl Question {
    pub fn program(&self) -> &Program {
        match self {
            Question::Use { program, .. } | Question::Risk { program, .. } => program,
        }
    }

    /// The site its words name, in two (`Risk::site`)
    pub fn site(&self) -> Option<(String, String)> {
        match self {
            Question::Risk { risk, .. } => risk.site(),
            Question::Use { .. } => None,
        }
    }

    /// "<Program> wants to use Git", "<Program> wants to force-push main …"
    pub fn words(&self) -> String {
        match self {
            Question::Use { program, service } => format!("{} wants to use {}", program.label(), service.name()),
            Question::Risk { program, risk } => format!("{} wants to {}", program.label(), risk.words()),
        }
    }
}

/// The rest of a connection both ways, as `Reply::Pipe` hands it on
pub type Carry = Box<dyn FnOnce(Box<dyn Read + Send>, Box<dyn Write + Send>) + Send>;

/// What a request answers: JSON, or JSON and then streams of bytes, or JSON
/// and then the connection itself carried on until either end closes it
pub enum Reply {
    Json(Value),
    Then(Value, Vec<Box<dyn Read + Send>>),
    Pipe(Value, Carry),
}

/// The app, as the agent needs it
pub trait Backend: Send + Sync + 'static {
    /// The lock's epoch while unlocked; None while locked. A new epoch is a
    /// new sitting: what was allowed before it is not
    fn session(&self) -> Option<u64>;
    /// The app's unlock window, brought up
    fn show_unlock(&self);
    /// The person's answer, Allow (true) or Deny; false on no answer in
    /// time or a lock meanwhile
    fn ask(&self, q: &Question) -> bool;
    /// Whether the no just given to `q` was nobody's: its time ran out.
    /// Taken once
    fn unanswered(&self, _q: &Question) -> bool {
        false
    }
    /// One request, already checked. `input`: the bytes that came with it,
    /// in a file. `confirm` asks the person about a risk found on the way
    fn serve(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String>;
    /// What the person chose when allowing a program Photos (photos.md,
    /// Programs and services): read only of the whole library unless the
    /// app says more
    fn grant_for(&self, _q: &Question) -> Grant {
        Grant::read_only()
    }
    /// A Photos request, already checked, answered within `grant` alone
    fn serve_photos(&self, _req: Request, _program: &Program, _grant: &Grant, _input: Option<&Path>,
        _confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        Err("Photos is not served here".into())
    }
    /// An Allow kept past the lock (agent.md, Remembered): for a program
    /// known by its file, Some with what Photos was allowed (None elsewhere)
    fn remembered(&self, _p: &Program, _s: Service) -> Option<Option<Grant>> {
        None
    }
    /// An Allow to keep past the lock, for a program known by its file, and
    /// the level chosen with it (cli.md, Levels) in the same write: always,
    /// Default too, so the newest choice replaces an older one
    fn remember(&self, _p: &Program, _s: Service, _g: Option<&Grant>, _level: proto::Level) {}
    /// The level chosen with an Allow of `q` in the app's question, taken
    /// once; None when none was chosen
    fn level_for(&self, _q: &Question) -> Option<proto::Level> {
        None
    }
    /// Stop: what was kept for the program (by its key) goes; true when any
    /// was. An error when that could not be made sure (Stop fails closed)
    fn forget(&self, _key: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// The service's switch in Developer settings, and its app in Settings,
    /// Apps (cli.md): an error naming the setting when either is off. Asked
    /// inside a request's phases too, while the app's client is out serving
    /// it: it must not wait on that client
    fn service_on(&self, _s: Service) -> Result<(), String> {
        Ok(())
    }
    /// The program's level in the service, as the person set it
    fn level(&self, _p: &Program, _s: Service) -> proto::Level {
        proto::Level::Default
    }
    /// Developer settings' list changed
    fn changed(&self) {}
    /// The account's username, told to each program that is allowed in
    fn username(&self) -> Option<String> {
        None
    }
}

/// The error of a `confirm` whose question nobody answered in time: whoever
/// asked does as with a no
pub const UNANSWERED: &str = "not done: nobody answered in the Commonty app";
const SAID_NO: &str = "not done: you said no in the Commonty app";

fn refused(program: &Program, service: Service, nobody: bool) -> Answer {
    let why = if nobody { "nobody answered" } else { "you said no" };
    Answer::Error(format!("{} may not use {}: {why} in the Commonty app", program.name(), service.name()))
}

/// What became of a question. Nobody is as good as No, but for the words
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    Yes,
    No,
    Nobody,
}

#[derive(Clone, Copy)]
struct Permit {
    epoch: u64,
    revision: u64,
}

/// One run's level, and whether it was allowed at its start (at Ask)
#[derive(Clone, Copy)]
struct Run {
    level: proto::Level,
    this_run: bool,
}

// Synchronous backend phases inherit this scope. It is restored even on
// unwind; a backend spawning work must explicitly carry its authorization.
type Authorization = Arc<dyn Fn() -> bool + Send + Sync>;
thread_local! {
    static AUTHORIZATION: std::cell::RefCell<Option<Authorization>> = const { std::cell::RefCell::new(None) };
}

/// The device checks this after acquiring its client mutex. Normal app calls
/// have no agent scope. A scoped request must remain authorized at every phase.
pub fn request_authorized() -> bool {
    let check = AUTHORIZATION.with(|slot| slot.borrow().clone());
    check.is_none_or(|check| check())
}

pub fn require_authorized() -> Result<(), String> {
    if request_authorized() { Ok(()) } else { Err("the program's authorization ended".into()) }
}

fn authorized_scope<T>(check: Authorization, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Authorization>);
    impl Drop for Restore {
        fn drop(&mut self) {
            AUTHORIZATION.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = AUTHORIZATION.with(|slot| slot.borrow().clone());
    let combined: Authorization = match previous.clone() {
        Some(parent) => Arc::new(move || parent() && check()),
        None => check,
    };
    AUTHORIZATION.with(|slot| *slot.borrow_mut() = Some(combined));
    let _restore = Restore(previous);
    f()
}

/// `f` for another thread, answering the program this one answers
pub fn carry<T>(f: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let scope = AUTHORIZATION.with(|slot| slot.borrow().clone());
    move || match scope {
        Some(check) => authorized_scope(check, f),
        None => f(),
    }
}

struct Conn {
    id: u64,
    program: Program,
    service: Service,
    closer: Closer,
    epoch: u64,
}

pub struct Server {
    backend: Arc<dyn Backend>,
    gate: Mutex<Gate>,
    conns: Mutex<Vec<Conn>>,
    tmp: PathBuf,
    address: PathBuf,
    stopped: AtomicBool,
    next: AtomicU64,
    raised: Mutex<Option<Instant>>,
    // every connection being handled, asked about or not
    open: std::sync::atomic::AtomicUsize,
    // held across reading a kept Allow and taking it into the gate, across
    // an Allow and keeping it, and across Stop: a Stop never falls between
    remembering: Mutex<()>,
    // which program a caller's pid is: peer::program, but in the tests
    identify: fn(u32) -> Option<Program>,
    // the browser that started a caller itself: peer::browser, but in the tests
    browser: fn(u32) -> Option<Program>,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn say(s: &mut Stream, a: Answer) -> bool {
    frame::answer(s, &a).is_ok()
}

/// A folder only this user can open (0700 on Unix): bytes that came in are
/// plaintext until stored
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A new file only this user can read (0600 on Unix)
pub fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

// a file for bytes that came in, removed when dropped
struct Incoming(PathBuf);

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Server {
    /// Answering at `listener`'s address. `tmp`: a folder of the app's own
    /// for bytes that come in; emptied now
    pub fn start(backend: Arc<dyn Backend>, listener: Listener, tmp: &Path) -> Arc<Server> {
        Server::start_as(backend, listener, tmp, peer::program)
    }

    fn start_as(backend: Arc<dyn Backend>, listener: Listener, tmp: &Path, identify: fn(u32) -> Option<Program>) -> Arc<Server> {
        let _ = private_dir(tmp);
        if let Ok(d) = std::fs::read_dir(tmp) {
            for e in d.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let server = Arc::new(Server {
            backend,
            gate: Mutex::new(Gate::default()),
            conns: Mutex::new(Vec::new()),
            tmp: tmp.to_path_buf(),
            address: listener.path().to_path_buf(),
            stopped: AtomicBool::new(false),
            next: AtomicU64::new(1),
            raised: Mutex::new(None),
            open: std::sync::atomic::AtomicUsize::new(0),
            remembering: Mutex::new(()),
            identify,
            browser: peer::browser,
        });
        let s = server.clone();
        std::thread::spawn(move || s.accept_loop(listener));
        let s = Arc::downgrade(&server);
        std::thread::spawn(move || {
            let mut ticks = 0u64;
            while let Some(s) = s.upgrade() {
                if s.stopped.load(Ordering::SeqCst) {
                    return;
                }
                let is = {
                    let mut gate = guard(&s.gate);
                    let is = s.backend.session();
                    gate.session(is);
                    is
                };
                s.cut(|c| s.backend.session() != Some(c.epoch));
                if is.is_some() {
                    *guard(&s.raised) = None;
                }
                ticks += 1;
                if ticks % 50 == 0 {
                    guard(&s.gate).forget_ended(peer::alive);
                }
                drop(s);
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        server
    }

    fn accept_loop(self: Arc<Self>, listener: Listener) {
        loop {
            let r = listener.accept();
            if self.stopped.load(Ordering::SeqCst) {
                return;
            }
            match r {
                Ok((mut s, peer)) => {
                    // counted from the moment they connect, not once allowed
                    if self.open.fetch_add(1, Ordering::SeqCst) >= MOST_CONNECTIONS {
                        self.open.fetch_sub(1, Ordering::SeqCst);
                        say(&mut s, Answer::Error("too many programs are connected".into()));
                        #[cfg(unix)]
                        s.closer().close();
                        continue;
                    }
                    let me = self.clone();
                    std::thread::spawn(move || {
                        let m = me.clone();
                        // ended by a word, not by the last handle closed: a
                        // process started between a Mac's accept and its
                        // close-on-exec holds one too, for as long as it runs
                        #[cfg(unix)]
                        let whole = s.closer();
                        me.handle(s, peer);
                        #[cfg(unix)]
                        whole.close();
                        m.open.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Err(e) => {
                    eprintln!("agent: {e}");
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    /// No more connections; every one there is ends
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.cut(|_| true);
        // the accept under way wakes and sees it stopped
        let _ = crate::ipc::connect(&self.address);
    }

    /// A service switched off in Developer settings: its connections end
    pub fn service_off(&self, service: Service) {
        self.cut(|c| c.service == service);
        self.backend.changed();
    }

    /// A program's connections end, its approvals kept (a level lowered)
    pub fn cut_program(&self, key: &str) -> bool {
        let p = guard(&self.gate).program(key);
        if let Some(p) = &p {
            self.cut(|c| &c.program == p);
        }
        p.is_some()
    }

    /// A program's level changed in Developer settings: `write` keeps it
    /// under the lock connections read their level under, then the
    /// program's connections end, so none admitted on the old level goes on
    pub fn level_changed(&self, key: &str, write: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let remembering = guard(&self.remembering);
        write()?;
        self.cut_program(key);
        drop(remembering);
        self.backend.changed();
        Ok(())
    }

    /// A program by its key, seen this sitting
    pub fn program(&self, key: &str) -> Option<Program> {
        guard(&self.gate).program(key)
    }

    /// The app locked: every approval, denial and connection ends
    pub fn locked(&self) {
        guard(&self.gate).lock();
        self.cut(|_| true);
        self.backend.changed();
    }

    /// Stop beside a program: its approvals and its connections end
    /// Fails closed: an error when what was kept could not be made sure gone
    pub fn stop_program(&self, key: &str) -> Result<bool, String> {
        let remembering = guard(&self.remembering);
        let p = guard(&self.gate).stop(key);
        if let Some(p) = &p {
            self.cut(|c| &c.program == p);
        }
        let kept = self.backend.forget(key);
        drop(remembering);
        self.backend.changed();
        Ok(p.is_some() | kept?)
    }

    pub fn rows(&self) -> Vec<Row> {
        guard(&self.gate).rows()
    }

    fn cut(&self, which: impl Fn(&Conn) -> bool) {
        let mut conns = guard(&self.conns);
        for c in conns.iter().filter(|c| which(c)) {
            c.closer.close();
        }
        conns.retain(|c| !which(c));
    }

    // once while it stays locked: a program cannot keep pulling the window
    // to the front
    fn raise(&self) {
        let mut r = guard(&self.raised);
        if r.is_none() {
            *r = Some(Instant::now());
            self.backend.show_unlock();
        }
    }

    /// Unlocked, the sitting's epoch; locked, a person at a terminal waits
    /// for the PIN and a background command is told at once
    fn wait_unlocked(&self, s: &mut Stream, interactive: bool) -> Option<u64> {
        if let Some(e) = self.backend.session() {
            return Some(e);
        }
        if !interactive {
            say(s, Answer::Error(LOCKED.into()));
            return None;
        }
        if !say(s, Answer::Wait(UNLOCK.into())) {
            return None;
        }
        self.raise();
        let started = Instant::now();
        while started.elapsed() < UNLOCK_WAIT && !self.stopped.load(Ordering::SeqCst) {
            if let Some(e) = self.backend.session() {
                return Some(e);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        say(s, Answer::Error("Commonty stayed locked".into()));
        None
    }

    /// The person asked, within the limits. Taken only if
    /// the sitting is still the one it was asked in
    fn ask(&self, s: &mut Stream, q: Question, permit: Permit) -> Result<Said, String> {
        let p = q.program().clone();
        guard(&self.gate).begin_ask(&p, now()).map_err(|why| format!("not asked: {why}"))?;
        let _ = say(s, Answer::Wait(WAITING.into()));
        let yes = self.backend.ask(&q);
        let nobody = self.backend.unanswered(&q) && !yes;
        // what Photos was allowed with, asked of the app before the gate is held
        let chosen = match &q {
            Question::Use { service: Service::Photos, .. } if yes => Some(self.backend.grant_for(&q)),
            _ => None,
        };
        // the level chosen with it: kept below with the Allow, or not at all
        let level = match &q {
            Question::Use { .. } => self.backend.level_for(&q),
            Question::Risk { .. } => None,
        };
        let remembering = guard(&self.remembering);
        let mut g = guard(&self.gate);
        g.end_ask(&p, yes);
        let session = self.backend.session();
        g.session(session);
        if self.stopped.load(Ordering::SeqCst) || session != Some(permit.epoch)
            || !g.current(&p, permit.epoch, permit.revision) {
            return Err("the program's authorization ended".into());
        }
        if let Question::Use { service, .. } = &q {
            if nobody { g.nobody(&p, *service) } else { g.answer(&p, *service, yes) }
        }
        if let Some(c) = chosen.clone() {
            g.grant(&p, c);
        }
        // kept past the lock: the program asks once, not once a sitting
        let keep = match &q {
            Question::Use { service, .. } if yes && p.process.is_none() && g.allowed(&p, *service) => Some(*service),
            _ => None,
        };
        drop(g);
        if let Some(service) = keep {
            self.backend.remember(&p, service, chosen.as_ref(), level.unwrap_or_default());
        }
        drop(remembering);
        self.backend.changed();
        Ok(if yes { Said::Yes } else if nobody { Said::Nobody } else { Said::No })
    }

    /// Asked for this run alone (Level::Ask): nothing is kept of the answer
    fn ask_once(&self, s: &mut Stream, q: Question, permit: Permit) -> Result<Said, String> {
        let p = q.program().clone();
        guard(&self.gate).begin_ask(&p, now()).map_err(|why| format!("not asked: {why}"))?;
        let _ = say(s, Answer::Wait(WAITING.into()));
        let yes = self.backend.ask(&q);
        let nobody = self.backend.unanswered(&q) && !yes;
        // this run's alone: a program at Ask keeps nothing of it, its level
        // neither (the app offers none); taken so no later Allow takes it up
        let _ = self.backend.level_for(&q);
        let mut g = guard(&self.gate);
        g.end_ask(&p, yes);
        let session = self.backend.session();
        g.session(session);
        if self.stopped.load(Ordering::SeqCst) || session != Some(permit.epoch) || !g.current(&p, permit.epoch, permit.revision) {
            return Err("the program's authorization ended".into());
        }
        Ok(if yes { Said::Yes } else if nobody { Said::Nobody } else { Said::No })
    }

    fn handle(self: Arc<Self>, mut s: Stream, peer: Peer) {
        let Some(program) = (self.identify)(peer.pid) else {
            say(&mut s, Answer::Error("the system did not say which program is asking".into()));
            return;
        };
        let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
        let hello: Hello = match frame::read(&mut s, 4096) {
            Ok(Frame::Json(b)) => match serde_json::from_slice(&b) {
                Ok(h) => h,
                Err(_) => {
                    say(&mut s, Answer::Error(proto::IN_THE_APP.into()));
                    return;
                }
            },
            _ => return,
        };
        let _ = s.set_read_timeout(None);
        if hello.version != proto::VERSION {
            say(&mut s, Answer::Error("this command is from another version of Commonty: open a new terminal".into()));
            return;
        }
        let service = hello.service;
        // secrets go to a browser alone, that itself started our command
        let program = if service == Service::Passwords {
            let Some(b) = (self.browser)(peer.pid) else {
                say(&mut s, Answer::Error(proto::IN_THE_APP.into()));
                return;
            };
            b
        } else {
            program
        };
        // a service switched off, or its app: said at once, with the setting
        // to change, without waking the app or asking anything
        if let Err(e) = self.backend.service_on(service) {
            say(&mut s, Answer::Error(e));
            return;
        }
        let Some(epoch) = self.wait_unlocked(&mut s, hello.interactive) else { return };
        // an Allow kept from an earlier sitting, read and taken in with no
        // Stop between
        let remembering = guard(&self.remembering);
        let kept = if program.process.is_none() { self.backend.remembered(&program, service) } else { None };
        let (permit, decided, nobody) = {
            let mut gate = guard(&self.gate);
            let session = self.backend.session();
            gate.session(session);
            if session != Some(epoch) || self.stopped.load(Ordering::SeqCst) { return; }
            let Some(revision) = gate.revision(&program) else { return };
            let mut decided = gate.decide(&program, service);
            if decided == Decision::Ask {
                if let Some(grant) = kept.clone() {
                    gate.answer(&program, service, true);
                    if let Some(g) = grant {
                        gate.grant(&program, g);
                    }
                    decided = gate.decide(&program, service);
                }
            }
            (Permit { epoch, revision }, decided, gate.unanswered(&program, service))
        };
        // the level after the decision, under the lock a level change is
        // written under (`level_changed`); not under the gate, as it reads
        // through the app's client
        let level = self.backend.level(&program, service);
        drop(remembering);
        if decided == Decision::Allowed && kept.is_some() {
            self.backend.changed();
        }
        // a program said no to is refused, reads too, at every level; one
        // never allowed is asked once, with its level chosen there; at Ask,
        // each run is asked (Photos keeps its grant, asked as before). Only
        // a program allowed reads, or changes, unasked (cli.md, Levels)
        if decided == Decision::Denied {
            say(&mut s, refused(&program, service, nobody));
            return;
        }
        let per_run = level == proto::Level::Ask && service != Service::Photos;
        let mut this_run = false;
        if per_run || decided != Decision::Allowed {
            let q = Question::Use { program: program.clone(), service };
            let said = if per_run { self.ask_once(&mut s, q, permit) } else { self.ask(&mut s, q, permit) };
            match said {
                Ok(Said::Yes) => this_run = per_run,
                Ok(no) => {
                    say(&mut s, refused(&program, service, no == Said::Nobody));
                    return;
                }
                Err(e) => {
                    say(&mut s, Answer::Error(e));
                    return;
                }
            }
        }
        // the switch once more, unlocked now, before any connection is held
        if let Err(e) = self.backend.service_on(service) {
            say(&mut s, Answer::Error(e));
            return;
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        // the level in force now, as the answer may have set it, read and the
        // connection held under the lock a level change is written under: a
        // change after this cuts the connection
        let level = {
            let remembering = guard(&self.remembering);
            let level = self.backend.level(&program, service);
            let mut conns = guard(&self.conns);
            // a lock or Stop since the answer is honoured before anything is served
            if !self.still(&program, service, permit) {
                return;
            }
            // set to Ask every time since this run began unasked
            if level == proto::Level::Ask && service != Service::Photos && !this_run {
                drop(conns);
                drop(remembering);
                say(&mut s, Answer::Error(format!("{} is now asked about each time it uses {}: run it again", program.name(), service.name())));
                return;
            }
            conns.push(Conn { id, program: program.clone(), service, closer: s.closer(), epoch });
            level
        };
        let hello = json!({ "program": program.name(), "username": self.backend.username() });
        if say(&mut s, Answer::Ok(hello)) {
            self.requests(&mut s, &program, service, permit, Run { level, this_run });
        }
        guard(&self.conns).retain(|c| c.id != id);
    }

    fn still(&self, program: &Program, service: Service, permit: Permit) -> bool {
        let mut gate = guard(&self.gate);
        let session = self.backend.session();
        gate.session(session);
        let ok = !self.stopped.load(Ordering::SeqCst)
            && session == Some(permit.epoch)
            && gate.current(program, permit.epoch, permit.revision);
        drop(gate);
        ok && self.backend.service_on(service).is_ok()
    }

    /// `still`, and the program allowed: by this run's own Allow at Ask,
    /// otherwise by an Allow of this sitting (or kept); a change never at Read
    fn may(&self, program: &Program, service: Service, permit: Permit, run: Run, writes: bool) -> bool {
        self.still(program, service, permit)
            && match run.level {
                // Photos keeps its grant: asked once at Ask, as below it
                proto::Level::Ask if service != Service::Photos => run.this_run,
                level if !level.permits(writes) => false,
                _ => guard(&self.gate).allowed(program, service),
            }
    }

    fn confirmed(&self, program: &Program, service: Service, permit: Permit,
        ask: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
        if !self.still(program, service, permit) {
            return Err("the program's authorization ended".into());
        }
        let answer = ask();
        if !self.still(program, service, permit) {
            return Err("the program's authorization ended".into());
        }
        answer
    }

    fn requests(self: &Arc<Self>, s: &mut Stream, program: &Program, service: Service, permit: Permit, run: Run) {
        let mut n = 0u64;
        loop {
            let b = match frame::read(s, MOST_JSON) {
                Ok(Frame::Json(b)) => b,
                _ => return,
            };
            // what is not on the list, or not checked out, ends the connection
            let req = match proto::parse(&b) {
                Ok(r) => r,
                Err(e) => {
                    say(s, Answer::Error(e));
                    return;
                }
            };
            if req.service() != service {
                say(s, Answer::Error(format!("this connection is for {}", service.name())));
                return;
            }
            // allowed still (a Stop or a no since ends it), reads alike
            if !self.may(program, service, permit, run, false) {
                return;
            }
            n += 1;
            let input = match req.input() {
                Some(size) => {
                    let path = self.tmp.join(format!("in-{}-{}-{n}", std::process::id(), self.next.fetch_add(1, Ordering::SeqCst)));
                    let file = private_file(&path);
                    let incoming = Incoming(path);
                    let Ok(mut file) = file else {
                        say(s, Answer::Error("the app could not take the bytes in".into()));
                        return;
                    };
                    match frame::take_data(s, &mut file, size) {
                        Ok(got) if got == size && file.flush().is_ok() => Some(incoming),
                        _ => {
                            say(s, Answer::Error("the bytes that came were not the bytes said".into()));
                            return;
                        }
                    }
                }
                None => None,
            };
            // a change (cli.md, Levels): refused at Read
            let writes = req.writes();
            if !run.level.permits(writes) {
                if !say(s, Answer::Error(format!("{} may only read {}: change its level in the Commonty app, Settings, Developer settings", program.name(), service.name()))) {
                    return;
                }
                continue;
            }
            if let Some(risk) = req.risk().filter(|_| run.level.asks_step(true)) {
                match self.ask(s, Question::Risk { program: program.clone(), risk }, permit) {
                    Ok(Said::Yes) => {}
                    Ok(no) => {
                        if !say(s, Answer::Error(if no == Said::Nobody { UNANSWERED } else { SAID_NO }.into())) {
                            return;
                        }
                        continue;
                    }
                    Err(e) => {
                        if !say(s, Answer::Error(e)) {
                            return;
                        }
                        continue;
                    }
                }
            }
            if !self.may(program, service, permit, run, writes) {
                return;
            }
            // a program gone (killed, its terminal closed) ends its work
            // at the next step, as a withdrawal does
            let watch = s.watcher();
            let r = {
                // at All, a risky step goes on unasked, but those of `always`
                let mut confirm = |risk: Risk| self.confirmed(program, service, permit, || {
                    if !risk.always() && !run.level.asks_step(true) { return Ok(true); }
                    match self.ask(s, Question::Risk { program: program.clone(), risk }, permit)? {
                        Said::Nobody => Err(UNANSWERED.into()),
                        said => Ok(said == Said::Yes),
                    }
                });
                // Photos only within what the person chose; none means nothing
                let grant = if service == Service::Photos { guard(&self.gate).grant_of(program, service) } else { None };
                let asking = program.clone();
                let server = self.clone();
                let program = program.clone();
                let check: Authorization = Arc::new(move || {
                    server.may(&program, service, permit, run, writes) && !watch.gone()
                });
                let input = input.as_ref().map(|i| i.0.as_path());
                if service == Service::Photos {
                    match grant {
                        Some(grant) => authorized_scope(check, || self.backend.serve_photos(req, &asking, &grant, input, &mut confirm)),
                        None => Err("Photos was not allowed for this program".into()),
                    }
                } else {
                    authorized_scope(check, || self.backend.serve(req, input, &mut confirm))
                }
            };
            drop(input);
            // locked or stopped meanwhile: nothing more is sent
            if !self.may(program, service, permit, run, writes) {
                return;
            }
            guard(&self.gate).used(program, service, now());
            self.backend.changed();
            let ok = match r {
                Ok(Reply::Json(v)) => say(s, Answer::Ok(v)),
                Ok(Reply::Then(v, streams)) => {
                    let mut ok = say(s, Answer::Ok(v));
                    for mut r in streams {
                        ok = ok && frame::send_data(s, &mut r).is_ok();
                    }
                    ok
                }
                // the connection is the carrier from here: nothing more is
                // asked on it, and a lock or Stop closes it like any other
                Ok(Reply::Pipe(v, carry)) => {
                    let halves = s.halves();
                    if let Err(e) = &halves {
                        say(s, Answer::Error(e.to_string()));
                        return;
                    }
                    if say(s, Answer::Ok(v)) {
                        if let Ok((r, w)) = halves {
                            carry(r, w);
                        }
                    }
                    return;
                }
                Err(e) => say(s, Answer::Error(e)),
            };
            if !ok {
                return;
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "fuzz.rs"]
mod fuzz;

#[cfg(test)]
mod tests {
    use super::*;

    struct TestBackend(AtomicU64);
    impl Backend for TestBackend {
        fn session(&self) -> Option<u64> { Some(self.0.load(Ordering::SeqCst)) }
        fn show_unlock(&self) {}
        fn ask(&self, _: &Question) -> bool { true }
        fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
            unreachable!()
        }
    }

    fn server() -> (Arc<Server>, Arc<TestBackend>, Program, Permit) {
        let backend = Arc::new(TestBackend(AtomicU64::new(1)));
        let program = Program { path: "test-program".into(), digest: "ab".repeat(32), process: None };
        let mut gate = Gate::default();
        gate.session(Some(1));
        gate.answer(&program, Service::Git, true);
        let server = Arc::new(Server {
            backend: backend.clone(), gate: Mutex::new(gate), conns: Mutex::new(Vec::new()),
            tmp: PathBuf::new(), address: PathBuf::new(), stopped: AtomicBool::new(false),
            next: AtomicU64::new(1), raised: Mutex::new(None), open: std::sync::atomic::AtomicUsize::new(0),
            remembering: Mutex::new(()),
            identify: peer::program,
            browser: peer::browser,
        });
        (server, backend, program, Permit { epoch: 1, revision: 0 })
    }

    // this test as a program known by its file, as an installed one is on
    // every system: off Linux the test's own build is a file this user can
    // replace, so peer::program knows it by its process, never kept, and a
    // test of what is kept would wait for a read that never comes
    #[cfg(unix)]
    fn by_file(pid: u32) -> Option<Program> {
        let p = peer::program(pid)?;
        let digest = if p.digest.is_empty() { "cd".repeat(32) } else { p.digest };
        Some(Program { digest, process: None, ..p })
    }

    // David, 2026-12-15: `commonty computer list` asked in the app every
    // time. A program never allowed is asked once (security review: never
    // silent access), and its Allow is kept for its file, across locks,
    // until Stop; reads and changes then go on unasked at the default level
    #[cfg(unix)]
    #[test]
    fn asked_once_then_kept_across_calls_and_locks_until_stop() {
        #[derive(Default)]
        struct Keeping {
            epoch: AtomicU64,
            asked: AtomicU64,
            kept: Mutex<std::collections::BTreeMap<String, Vec<Service>>>,
        }
        impl Backend for Keeping {
            fn session(&self) -> Option<u64> { Some(self.epoch.load(Ordering::SeqCst)) }
            fn show_unlock(&self) {}
            fn ask(&self, q: &Question) -> bool {
                assert!(matches!(q, Question::Use { .. }), "only the program is asked about: {}", q.words());
                self.asked.fetch_add(1, Ordering::SeqCst);
                true
            }
            fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                assert!(matches!(req, Request::ComputersList | Request::ComputersSign { .. }));
                Ok(Reply::Json(json!([])))
            }
            fn remembered(&self, p: &Program, s: Service) -> Option<Option<Grant>> {
                guard(&self.kept).get(&p.key()).is_some_and(|k| k.contains(&s)).then_some(None)
            }
            fn remember(&self, p: &Program, s: Service, _: Option<&Grant>, _: proto::Level) {
                guard(&self.kept).entry(p.key()).or_default().push(s);
            }
            fn forget(&self, key: &str) -> Result<bool, String> {
                Ok(guard(&self.kept).remove(key).is_some())
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let backend = Arc::new(Keeping { epoch: AtomicU64::new(1), ..Default::default() });
        let server = Server::start_as(backend.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"), by_file);
        let call = |r: Request| {
            let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
            c.call(&r).unwrap();
        };
        let sign = || Request::ComputersSign { data: "00".into() };
        call(Request::ComputersList);
        assert_eq!(backend.asked.load(Ordering::SeqCst), 1, "a program never allowed: asked, even to read");
        call(Request::ComputersList);
        call(sign());
        assert_eq!(backend.asked.load(Ordering::SeqCst), 1, "allowed: reads and changes go on unasked");
        // locked and unlocked again (the window closed): a new sitting
        backend.epoch.store(2, Ordering::SeqCst);
        call(Request::ComputersList);
        assert_eq!(backend.asked.load(Ordering::SeqCst), 1, "kept across the lock");
        let key = server.rows().first().map(|r| r.key.clone()).unwrap();
        assert!(server.stop_program(&key).unwrap());
        call(Request::ComputersList);
        assert_eq!(backend.asked.load(Ordering::SeqCst), 2, "Stop forgets it: asked again");
        server.stop();
    }

    // security review: a program said no to is refused, reads too, and is
    // not asked again until the lock
    #[cfg(unix)]
    #[test]
    fn a_program_said_no_to_reads_nothing() {
        #[derive(Default)]
        struct No {
            asked: AtomicU64,
        }
        impl Backend for No {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, _: &Question) -> bool {
                self.asked.fetch_add(1, Ordering::SeqCst);
                false
            }
            fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                unreachable!("nothing is served to a program said no to")
            }
            fn level(&self, _: &Program, _: Service) -> proto::Level { proto::Level::All }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let b = Arc::new(No::default());
        let server = Server::start(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let read = || crate::client::Client::connect_at(&path, Service::Mail, false)
            .and_then(|(mut c, _)| c.call(&Request::MailList { unread: false, sent: false, spam: false, label: None, text: None, limit: None }));
        assert!(read().unwrap_err().contains("you said no"), "an unknown program reading mail is asked, and refused");
        assert_eq!(b.asked.load(Ordering::SeqCst), 1);
        assert!(read().unwrap_err().contains("you said no"), "refused again, even at Allow everything");
        assert_eq!(b.asked.load(Ordering::SeqCst), 1, "not asked again");
        server.stop();
    }

    // a question nobody answers is a no, and is not called one: for the
    // program, for a step of an allowed one, and for a risk found on the way
    #[cfg(unix)]
    #[test]
    fn a_question_nobody_answered_is_not_called_a_no() {
        #[derive(Default)]
        struct Away {
            asked: Mutex<Vec<String>>,
            there: AtomicBool,
        }
        impl Backend for Away {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, q: &Question) -> bool {
                guard(&self.asked).push(q.words());
                self.there.load(Ordering::SeqCst)
            }
            fn unanswered(&self, _: &Question) -> bool { true }
            fn level(&self, _: &Program, s: Service) -> proto::Level { if s == Service::Mail { proto::Level::Ask } else { proto::Level::Default } }
            fn serve(&self, _: Request, _: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                confirm(Risk::DeleteFile { name: "a".into() }).map(|yes| Reply::Json(json!(yes)))
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let b = Arc::new(Away::default());
        let server = Server::start(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let call = |s: Service, r: Request| crate::client::Client::connect_at(&path, s, false).and_then(|(mut c, _)| c.call(&r));
        for _ in 0..2 {
            let e = call(Service::Computers, Request::ComputersList).unwrap_err();
            assert!(e.contains("may not use") && e.contains("nobody answered") && !e.contains("you said no"), "{e}");
        }
        assert_eq!(guard(&b.asked).len(), 1, "refused as by a no: not asked again until the lock");
        // allowed, then away when a step asks
        b.there.store(true, Ordering::SeqCst);
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Files, false).unwrap();
        b.there.store(false, Ordering::SeqCst);
        assert_eq!(c.call(&Request::FilesDelete { name: "a".into() }).unwrap_err(), UNANSWERED, "a risky step");
        assert_eq!(c.call(&Request::FilesList { prefix: None }).unwrap_err(), UNANSWERED, "a risk found on the way");
        server.stop();
        // at Ask, a run of its own (another door: three unanswered a minute are the most)
        b.there.store(false, Ordering::SeqCst);
        let path = tmp.path().join("other").join("agent.sock");
        let server = Server::start(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let read = Request::MailList { unread: false, sent: false, spam: false, label: None, text: None, limit: None };
        let e = crate::client::Client::connect_at(&path, Service::Mail, false).and_then(|(mut c, _)| c.call(&read)).unwrap_err();
        assert!(e.contains("may not use") && e.contains("nobody answered"), "{e}");
        server.stop();
    }

    // Levels (cli.md), once allowed: Read refuses changes unasked; Ask asks
    // each run, reads too; All asks nothing, a risky step neither
    #[cfg(unix)]
    #[test]
    fn levels_decide_what_is_asked() {
        struct At {
            level: Mutex<proto::Level>,
            asked: Mutex<Vec<String>>,
            on: AtomicBool,
        }
        impl Backend for At {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, q: &Question) -> bool {
                guard(&self.asked).push(q.words());
                true
            }
            fn serve(&self, req: Request, _: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                if req.writes() && !confirm(Risk::DeleteFile { name: "a".into() })? {
                    return Err("said no".into());
                }
                Ok(Reply::Json(json!([])))
            }
            fn level(&self, _: &Program, _: Service) -> proto::Level { *guard(&self.level) }
            fn service_on(&self, s: Service) -> Result<(), String> {
                if self.on.load(Ordering::SeqCst) { Ok(()) } else { Err(format!("{} is off for programs on this computer", s.name())) }
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let b = Arc::new(At { level: Mutex::new(proto::Level::Read), asked: Mutex::new(Vec::new()), on: AtomicBool::new(true) });
        let server = Server::start(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let call = |r: Request| -> Result<Value, String> {
            let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false)?;
            c.call(&r)
        };
        let sign = || Request::ComputersSign { data: "00".into() };
        assert!(call(Request::ComputersList).is_ok());
        assert_eq!(guard(&b.asked).len(), 1, "never allowed: asked once");
        assert!(call(sign()).unwrap_err().contains("may only read"));
        assert_eq!(guard(&b.asked).len(), 1, "Read refuses a change unasked");
        guard(&b.asked).clear();
        *guard(&b.level) = proto::Level::Ask;
        call(Request::ComputersList).unwrap();
        call(Request::ComputersList).unwrap();
        call(sign()).unwrap();
        assert_eq!(guard(&b.asked).len(), 4, "Ask: each run, reads too, and a risky step: {:?}", guard(&b.asked));
        guard(&b.asked).clear();
        *guard(&b.level) = proto::Level::All;
        call(sign()).unwrap();
        assert!(guard(&b.asked).is_empty(), "All asks nothing, a risky step neither");
        // the switch off: refused, naming it, nothing asked
        b.on.store(false, Ordering::SeqCst);
        assert!(call(Request::ComputersList).unwrap_err().contains("off for programs"));
        assert!(guard(&b.asked).is_empty());
        server.stop();
    }

    // security review: a level lowered between connecting and the gate's
    // decision holds; the level read before the decision is never used
    #[cfg(unix)]
    #[test]
    fn a_level_lowered_before_the_decision_holds() {
        struct Lowered {
            level: Mutex<proto::Level>,
            served: AtomicU64,
        }
        impl Backend for Lowered {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, _: &Question) -> bool { unreachable!("kept: not asked") }
            fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                self.served.fetch_add(1, Ordering::SeqCst);
                Ok(Reply::Json(json!([])))
            }
            // the person sets Read in Developer settings just as the kept Allow is read
            fn remembered(&self, _: &Program, _: Service) -> Option<Option<Grant>> {
                *guard(&self.level) = proto::Level::Read;
                Some(None)
            }
            fn level(&self, _: &Program, _: Service) -> proto::Level { *guard(&self.level) }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let b = Arc::new(Lowered { level: Mutex::new(proto::Level::All), served: AtomicU64::new(0) });
        let server = Server::start_as(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"), by_file);
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
        assert!(c.call(&Request::ComputersSign { data: "00".into() }).unwrap_err().contains("may only read"));
        assert_eq!(b.served.load(Ordering::SeqCst), 0);
        server.stop();
    }

    // security review: the level chosen with an Allow is kept with it, only
    // while the program is still allowed (a lock or Stop after the answer
    // keeps none), and always, Default too, so the newest choice wins; a run
    // asked at Ask keeps nothing
    #[cfg(unix)]
    #[test]
    fn a_level_is_kept_with_its_allow_or_not_at_all() {
        #[derive(Default)]
        struct Choosing {
            epoch: AtomicU64,
            lock_while_asking: AtomicBool,
            stop_while_asking: AtomicBool,
            server: std::sync::OnceLock<std::sync::Weak<Server>>,
            level: Mutex<proto::Level>,
            chosen: Mutex<Option<proto::Level>>,
            kept: Mutex<Vec<(Service, proto::Level)>>,
        }
        impl Backend for Choosing {
            fn session(&self) -> Option<u64> { Some(self.epoch.load(Ordering::SeqCst)) }
            fn show_unlock(&self) {}
            fn ask(&self, q: &Question) -> bool {
                if self.lock_while_asking.swap(false, Ordering::SeqCst) {
                    self.epoch.fetch_add(1, Ordering::SeqCst);
                }
                if self.stop_while_asking.swap(false, Ordering::SeqCst) {
                    let server = self.server.get().and_then(|w| w.upgrade()).unwrap();
                    let _ = server.stop_program(&q.program().key());
                }
                true
            }
            fn level_for(&self, _: &Question) -> Option<proto::Level> { guard(&self.chosen).take() }
            fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                Ok(Reply::Json(json!([])))
            }
            fn remember(&self, _: &Program, s: Service, _: Option<&Grant>, level: proto::Level) {
                guard(&self.kept).push((s, level));
            }
            fn level(&self, _: &Program, _: Service) -> proto::Level { *guard(&self.level) }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let b = Arc::new(Choosing { epoch: AtomicU64::new(1), ..Default::default() });
        let server = Server::start_as(b.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"), by_file);
        b.server.set(Arc::downgrade(&server)).unwrap();
        let list = || crate::client::Client::connect_at(&path, Service::Computers, false).and_then(|(mut c, _)| c.call(&Request::ComputersList));
        b.lock_while_asking.store(true, Ordering::SeqCst);
        *guard(&b.chosen) = Some(proto::Level::All);
        assert!(list().is_err(), "locked while asked: the Allow ends");
        assert!(guard(&b.kept).is_empty(), "and no level is kept");
        // allowed in Files, then stopped while asked about Computers
        crate::client::Client::connect_at(&path, Service::Files, false).and_then(|(mut c, _)| c.call(&Request::FilesList { prefix: None })).unwrap();
        guard(&b.kept).clear();
        b.stop_while_asking.store(true, Ordering::SeqCst);
        *guard(&b.chosen) = Some(proto::Level::All);
        assert!(list().is_err(), "stopped while asked");
        assert!(guard(&b.kept).is_empty(), "no level kept after a Stop");
        // at Ask, this run's Allow alone: nothing kept, the choice dropped
        *guard(&b.level) = proto::Level::Ask;
        *guard(&b.chosen) = Some(proto::Level::All);
        list().unwrap();
        assert!(guard(&b.kept).is_empty(), "a run asked at Ask keeps nothing");
        assert_eq!(*guard(&b.chosen), None);
        *guard(&b.level) = proto::Level::Default;
        *guard(&b.chosen) = Some(proto::Level::Default);
        list().unwrap();
        assert_eq!(*guard(&b.kept), vec![(Service::Computers, proto::Level::Default)], "Default is kept too");
        server.stop();
    }

    // Photos keeps its grant: at Ask it is asked once and then served, not
    // refused at every request
    #[test]
    fn photos_at_ask_is_served_on_its_allow() {
        let (server, _, program, permit) = server();
        guard(&server.gate).answer(&program, Service::Photos, true);
        let run = Run { level: proto::Level::Ask, this_run: false };
        assert!(server.may(&program, Service::Photos, permit, run, false));
        assert!(!server.may(&program, Service::Git, Permit { epoch: 1, revision: 0 }, run, false), "elsewhere at Ask, only this run's Allow");
    }

    // A backend whose kept Allow is read slowly, and whose forgetting may fail
    #[cfg(unix)]
    #[derive(Default)]
    struct Slow {
        asked: AtomicU64,
        kept: Mutex<bool>,
        reading: Mutex<Option<std::sync::mpsc::Sender<()>>>,
        fail_forget: AtomicBool,
    }
    #[cfg(unix)]
    impl Backend for Slow {
        fn session(&self) -> Option<u64> { Some(1) }
        fn show_unlock(&self) {}
        fn ask(&self, _: &Question) -> bool {
            self.asked.fetch_add(1, Ordering::SeqCst);
            true
        }
        fn serve(&self, _: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
            Ok(Reply::Json(json!([])))
        }
        fn remembered(&self, _: &Program, _: Service) -> Option<Option<Grant>> {
            let kept = *guard(&self.kept);
            if let Some(tx) = guard(&self.reading).take() {
                let _ = tx.send(());
                std::thread::sleep(Duration::from_millis(300));
            }
            kept.then_some(None)
        }
        fn forget(&self, _: &str) -> Result<bool, String> {
            if self.fail_forget.load(Ordering::SeqCst) {
                return Err("not made sure".into());
            }
            Ok(std::mem::replace(&mut *guard(&self.kept), false))
        }
    }

    // security review 4: a Stop that comes while a kept Allow is being read
    // is not undone by it: the connection is cut and the program asked again
    #[cfg(unix)]
    #[test]
    fn a_stop_while_a_kept_allow_is_read_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let backend = Arc::new(Slow { kept: Mutex::new(true), ..Default::default() });
        let (tx, rx) = std::sync::mpsc::channel();
        *guard(&backend.reading) = Some(tx);
        let server = Server::start_as(backend.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"), by_file);
        let key = by_file(std::process::id()).unwrap().key();
        let p2 = path.clone();
        let (stopped, after) = std::sync::mpsc::channel::<()>();
        let first = std::thread::spawn(move || {
            let (mut c, _) = crate::client::Client::connect_at(&p2, Service::Computers, false)?;
            after.recv().map_err(|e| e.to_string())?;
            c.call(&Request::ComputersSign { data: "00".into() })
        });
        rx.recv_timeout(Duration::from_secs(30)).expect("the kept Allow is read");
        // Stop while the kept Allow is being read; the request comes after it
        assert!(server.stop_program(&key).unwrap());
        let _ = stopped.send(());
        assert!(first.join().unwrap().is_err(), "the Stop held: nothing served on that connection");
        assert!(!*guard(&backend.kept), "forgotten");
        assert_eq!(backend.asked.load(Ordering::SeqCst), 0);
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
        c.call(&Request::ComputersSign { data: "00".into() }).unwrap();
        assert_eq!(backend.asked.load(Ordering::SeqCst), 1, "a change asked again after Stop");
        server.stop();
    }

    // security review 2: Stop says so when what was kept could not be made
    // sure gone, and the approval of the sitting ends all the same
    #[cfg(unix)]
    #[test]
    fn stop_fails_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let backend = Arc::new(Slow::default());
        let server = Server::start(backend.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
        c.call(&Request::ComputersList).unwrap();
        backend.fail_forget.store(true, Ordering::SeqCst);
        let key = peer::program(std::process::id()).unwrap().key();
        assert!(server.stop_program(&key).is_err());
        assert!(c.call(&Request::ComputersList).is_err(), "cut off all the same");
        assert!(!server.rows().iter().any(|r| r.allowed));
        server.stop();
    }

    // computers.connect: the program's own connection carries the bytes,
    // both ways, and is gone when either side closes; nothing else listens
    #[cfg(unix)]
    #[test]
    fn a_piped_connection_carries_both_ways_and_ends_with_its_program() {
        struct Echo;
        impl Backend for Echo {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, _: &Question) -> bool { true }
            fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                assert!(matches!(req, Request::ComputersConnect { .. }));
                Ok(Reply::Pipe(json!({ "host": "dev-1.alice.internal" }), Box::new(|mut from, mut into| {
                    let mut b = [0u8; 64];
                    while let Ok(n) = from.read(&mut b) {
                        if n == 0 || into.write_all(&b[..n]).is_err() {
                            break;
                        }
                    }
                })))
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let server = Server::start(Arc::new(Echo), Listener::bind(&path).unwrap(), &tmp.path().join("in"));
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
        let v = c.call(&Request::ComputersConnect { name: "dev-1".into() }).unwrap();
        assert_eq!(v["host"], "dev-1.alice.internal");
        let (mut from, mut into) = c.into_halves().unwrap();
        // written on a thread of its own, as ssh's ProxyCommand does: more
        // than a socket's buffer (8 KB on macOS) both ways at once
        let sent: Vec<u8> = b"SSH-2.0-test\r\n".iter().copied().chain((0..40000u32).map(|i| i as u8)).collect();
        let words = sent.clone();
        let writer = std::thread::spawn(move || {
            into.write_all(&words[..14]).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            into.write_all(&words[14..]).unwrap();
            // this side done: the app's side ends, and so does the connection
        });
        let mut got = vec![0u8; 14];
        from.read_exact(&mut got).unwrap();
        assert_eq!(got, &sent[..14], "the first words come back before any more are written, not held");
        assert_eq!(guard(&server.conns).len(), 1);
        let mut rest = Vec::new();
        from.read_to_end(&mut rest).unwrap();
        writer.join().unwrap();
        assert_eq!(rest, &sent[14..], "the rest whole, then the end");
        let until = Instant::now() + Duration::from_secs(5);
        while !guard(&server.conns).is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(guard(&server.conns).is_empty(), "nothing kept after the session");
        server.stop();
    }

    #[test]
    fn new_epoch_cannot_reuse_consent_when_polling_never_ran() {
        let (server, backend, program, old) = server();
        assert!(server.still(&program, Service::Git, old));
        backend.0.store(2, Ordering::SeqCst); // lock/unlock, with no cleanup thread
        let run = Run { level: proto::Level::Default, this_run: false };
        assert!(!server.may(&program, Service::Git, Permit { epoch: 2, revision: 0 }, run, true));
        assert_eq!(guard(&server.gate).decide(&program, Service::Git), Decision::Ask);
        guard(&server.gate).answer(&program, Service::Git, true);
        assert!(server.may(&program, Service::Git, Permit { epoch: 2, revision: 0 }, run, true));
        assert!(!server.still(&program, Service::Git, old));
    }

    #[test]
    fn stop_and_reapprove_cannot_revive_pending_confirmation() {
        let (server, _, program, old) = server();
        let answer = server.confirmed(&program, Service::Git, old, || {
            assert!(server.stop_program(&program.key()).unwrap());
            guard(&server.gate).answer(&program, Service::Git, true);
            Ok(true)
        });
        assert!(answer.is_err(), "withdrawal is cancellation, not a declined risk");
        assert!(server.still(&program, Service::Git, Permit { epoch: 1, revision: 1 }));
        assert!(!server.still(&program, Service::Git, old));
    }

    #[test]
    fn turning_off_during_confirmation_aborts_it() {
        let (server, _, program, permit) = server();
        assert!(server.confirmed(&program, Service::Git, permit, || {
            server.stopped.store(true, Ordering::SeqCst);
            Ok(true)
        }).is_err());
    }

    // extension.md: at "Allow everything" a risky step goes on unasked, but
    // a browser in a rush and a login's PIN are asked about there too
    #[cfg(unix)]
    #[test]
    fn a_browsers_questions_are_asked_at_every_level() {
        #[derive(Default)]
        struct Asking(Mutex<Vec<String>>);
        impl Backend for Asking {
            fn session(&self) -> Option<u64> { Some(1) }
            fn show_unlock(&self) {}
            fn ask(&self, q: &Question) -> bool {
                guard(&self.0).push(q.words().split(" wants to ").last().unwrap_or_default().to_string());
                true
            }
            fn level(&self, _: &Program, _: Service) -> proto::Level { proto::Level::All }
            fn serve(&self, _: Request, _: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
                for r in [Risk::DeleteFile { name: "a".into() }, Risk::ManySites { most: 30 }, Risk::ManyLogins { most: 30 }, Risk::ManyFound { most: 100 },
                    Risk::PinLogin { login: "Bank".into(), site: "bank.example".into() }, Risk::GiveDetails { name: "Visa".into(), site: "shop.example".into(), card: true, pin: false, gives: vec!["number".into()], inside: None },
                    Risk::PinPasskey { login: "Bank".into(), site: "bank.example".into() },
                    Risk::PinNewPasskey { login: "Bank".into(), site: "bank.example".into() }] {
                    assert!(confirm(r)?);
                }
                Ok(Reply::Json(json!([])))
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("agent").join("agent.sock");
        let backend = Arc::new(Asking::default());
        let server = Server::start_as(backend.clone(), Listener::bind(&path).unwrap(), &tmp.path().join("in"), by_file);
        let (mut c, _) = crate::client::Client::connect_at(&path, Service::Computers, false).unwrap();
        c.call(&Request::ComputersList).unwrap();
        assert_eq!(*guard(&backend.0), ["use Computers", "see your logins for more than 30 sites in a minute",
            "fill more than 30 different logins in an hour", "search through more than 100 of your logins in an hour", "fill \u{201c}Bank\u{201d} on bank.example",
            "give shop.example your card \u{201c}Visa\u{201d}: number",
            "sign in to bank.example with the passkey of \u{201c}Bank\u{201d}", "save a passkey for bank.example in \u{201c}Bank\u{201d}"].map(String::from));
        server.stop();
    }

    #[test]
    fn request_scope_rechecks_withdrawal_and_restores_after_unwind() {
        let (server, _, program, permit) = server();
        let checked = server.clone();
        let p = program.clone();
        let check: Authorization = Arc::new(move || checked.still(&p, Service::Git, permit));
        assert!(request_authorized());
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            authorized_scope(check, || {
                assert!(request_authorized());
                let _ = server.stop_program(&program.key());
                guard(&server.gate).answer(&program, Service::Git, true);
                assert!(!request_authorized(), "a subsequent client phase cannot use the new grant");
                authorized_scope(Arc::new(|| true), || {
                    assert!(!request_authorized(), "a nested scope cannot replace the withdrawn parent");
                });
                panic!("backend unwound");
            });
        }));
        assert!(caught.is_err());
        assert!(request_authorized(), "normal app work inherits no finished request scope");
    }
}
