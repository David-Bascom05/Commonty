//! The app's own encrypted connections to the owner's boxes
//! (docs/design/app.md): core/storage/net's RemoteStore, straight to a box on a
//! shared network (Noise) or through the relay where it cannot, every
//! request signed by this device's key. Where the boxes are comes from the
//! storage Worker, signed with its key and checked by the client
//! (storage's locate.rs). None of it is the window's business
use commonty_app_core::sync::next_wait;
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Key;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::arbiter::{fleet_boxes, Worker};
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, spec, Nearest, RemoteStore, Route};
use commonty_storage_net::link::Link;
use commonty_transport::iroh::{Config as TransportConfig, IrohTransport};
use commonty_transport::{Kind, NodeKey, Peer, Roster};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A box on the network, left alone for a while after it did not answer
/// (core::sync::next_wait): while away every call fails at once, so a box
/// that is away costs one connect timeout, not one per call
pub struct Reach {
    inner: Arc<dyn PieceStore>,
    s: Arc<State>,
}

// what is known of the box, noted by a call left behind too
#[derive(Default)]
struct State {
    // (away until, the last wait in seconds)
    away: Mutex<(Option<Instant>, u64)>,
    // what asking it cost since last said (`Net::say_spent`)
    spent: Mutex<Spent>,
    // writes left on their way (`Giving`): none goes after one of them
    // before it ended, or an old record could land over a newer one
    late: Mutex<usize>,
    ended: std::sync::Condvar,
    // the calls under way that nobody bounds: a sync's, or bytes; and when
    // the box last said anything. A box at work is slow, and not gone
    working: std::sync::atomic::AtomicUsize,
    heard: Mutex<Option<Instant>>,
}

/// A box that does not answer: its words have the kind (away.rs)
fn gone(kind: io::ErrorKind, words: impl std::fmt::Display) -> io::Error {
    io::Error::new(kind, crate::away::no_answer(words))
}

/// Background work that has the device's client gives way: while someone
/// waits for the client, a call to a box is not begun, and one under way is
/// left to end by itself, both answered as "not asked", which storage takes
/// for no word on the box or on what it holds
#[derive(Default)]
pub struct Giving {
    // how many wait, and since when the first of them does
    waiting: Mutex<(usize, Option<Instant>)>,
    gave: std::sync::atomic::AtomicBool,
    // passes in a row that gave way
    row: std::sync::atomic::AtomicUsize,
}

// After this many passes in a row that gave way, a call may keep who waits
// for a second at most, so a sync ends however often someone changes something
const ROW: usize = 5;
const HURRIED: Duration = Duration::from_secs(1);

thread_local! {
    static GIVING: std::cell::RefCell<Option<Arc<Pass>>> = const { std::cell::RefCell::new(None) };
}

// how long a call under way may go on before it is seen that someone waits
const LOOK: Duration = Duration::from_millis(20);

impl Giving {
    pub fn wait_begins(&self) {
        let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        w.0 += 1;
        w.1.get_or_insert_with(Instant::now);
    }
    pub fn wait_ends(&self) {
        let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        w.0 = w.0.saturating_sub(1);
        if w.0 == 0 {
            w.1 = None;
        }
    }
    fn asked(&self) -> bool {
        let since = self.waiting.lock().unwrap_or_else(|e| e.into_inner()).1;
        let most = if self.row.load(std::sync::atomic::Ordering::SeqCst) >= ROW { HURRIED } else { Duration::ZERO };
        since.is_some_and(|t| t.elapsed() >= most)
    }
    /// Whether a call was left since `gave_way` was last asked
    pub fn left_calls(&self) -> bool {
        self.gave.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// Whether a call was left for someone since this was last asked: the
    /// pass is not whole, and is to go on. Asked once as each pass ends
    pub fn gave_way(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let gave = self.gave.swap(false, SeqCst);
        if gave {
            self.row.fetch_add(1, SeqCst);
        } else {
            self.row.store(0, SeqCst);
        }
        gave
    }
    /// As after ROW passes in a row that gave way
    #[cfg(test)]
    pub fn hurry(&self) {
        self.row.store(ROW, std::sync::atomic::Ordering::SeqCst);
    }
    /// `f`, its calls to the network giving way
    pub fn within<T>(self: &Arc<Self>, f: impl FnOnce() -> T) -> T {
        Pass::within(Arc::new(Pass { giving: Some(self.clone()), over: Default::default(), silent: Default::default() }), f)
    }
}

// what people wait for on the network now (`promptly`)
static PEOPLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Before a small piece of work nobody waits for: once no person waits for
/// the network, or a second on, as a long read is no reason never to begin
pub fn after_people() {
    let began = Instant::now();
    while PEOPLE.load(std::sync::atomic::Ordering::SeqCst) > 0 && began.elapsed() < HURRIED {
        std::thread::sleep(LOOK);
    }
}

/// `f` for a person who waits: a box that does not answer what it has within
/// `PROMPT` is away for the rest of it, as one that is off. Inside another
/// it is a part of that one
pub fn promptly<T>(f: impl FnOnce() -> T) -> T {
    if GIVING.with(|g| g.borrow().is_some()) {
        return f();
    }
    struct Asks;
    impl Drop for Asks {
        fn drop(&mut self) {
            PEOPLE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    PEOPLE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _asks = Asks;
    Pass::within(Arc::new(Pass { giving: None, over: Default::default(), silent: Default::default() }), f)
}

/// Every box answered a sync within this `promptly`: none is away
pub fn heard_all() {
    if let Some(p) = GIVING.with(|g| g.borrow().clone()) {
        p.silent.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

const PROMPT: Duration = Duration::from_secs(2);

// One hold of the client, or one thing a person asked. Once a call of a hold
// was left no other begins in it: no step goes on with some of the boxes
// asked and some not
struct Pass {
    // the hold gives way; none: `promptly`
    giving: Option<Arc<Giving>>,
    over: std::sync::atomic::AtomicBool,
    // the boxes that did not answer in time
    silent: Mutex<Vec<Silent>>,
}

struct Silent {
    state: usize,
    // gone, and not at work on what this device asked before
    gone: bool,
}

// a Pass, taken along to another thread
struct Along(Arc<Pass>);

impl commonty_storage::boxes::Carry for Along {
    fn within(&self, f: &mut dyn FnMut()) {
        Pass::within(self.0.clone(), f)
    }
}

impl Pass {
    fn within<T>(pass: Arc<Pass>, f: impl FnOnce() -> T) -> T {
        struct Was(Option<Arc<Pass>>);
        impl Drop for Was {
            fn drop(&mut self) {
                GIVING.with(|g| *g.borrow_mut() = self.0.take());
            }
        }
        commonty_storage::boxes::carry_with(|| GIVING.with(|g| g.borrow().clone()).map(|p| Arc::new(Along(p)) as Arc<dyn commonty_storage::boxes::Carry>));
        let _was = Was(GIVING.with(|g| g.borrow_mut().replace(pass)));
        f()
    }
    fn asked(&self) -> bool {
        self.over.load(std::sync::atomic::Ordering::SeqCst) || self.giving.as_ref().is_some_and(|g| g.asked())
    }
    fn left<T>(&self) -> io::Result<T> {
        use std::sync::atomic::Ordering::SeqCst;
        self.over.store(true, SeqCst);
        if let Some(g) = &self.giving {
            g.gave.store(true, SeqCst);
        }
        Err(commonty_storage::boxes::giving_way())
    }
    // `f` on a thread of its own, so it can be left; what it learns it notes
    // itself, either way. `writes`: the box it writes to, told while it is
    // on its way after it was left. `within`: the most it is waited for
    fn call<T: Send + 'static>(&self, writes: Option<Arc<State>>, within: Option<Duration>, f: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
        if self.asked() {
            return self.left();
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        // 0 under way, 1 ended, 2 left
        let at = Arc::new(Mutex::new(0u8));
        let (ends, to) = (at.clone(), writes.clone());
        let run = crate::hooks::as_here(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let mut at = ends.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = to.filter(|_| *at == 2) {
                *s.late.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
                s.ended.notify_all();
            }
            *at = 1;
            let _ = tx.send(r);
        });
        std::thread::Builder::new().name("network call".into()).spawn(run)?;
        let began = Instant::now();
        loop {
            match rx.recv_timeout(LOOK) {
                Ok(Ok(r)) => return Ok(r),
                Ok(Err(panic)) => std::panic::resume_unwind(panic),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(io::Error::other("the call stopped")),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if self.asked() => {
                    let mut at = at.lock().unwrap_or_else(|e| e.into_inner());
                    if *at == 0 {
                        *at = 2;
                        if let Some(s) = &writes {
                            *s.late.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                        }
                        return self.left();
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if within.is_some_and(|w| began.elapsed() >= w) => {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time"));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

// A call to a service under a client that gives way: left as a box's is
fn leaving<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    match GIVING.with(|g| g.borrow().clone()) {
        Some(pass) => pass.call(None, None, f),
        None => Ok(f()),
    }
}

#[derive(Default, Clone, Copy)]
struct Spent {
    calls: u32,
    failed: u32,
    took: Duration,
    longest: Duration,
    why: Option<io::ErrorKind>,
}

/// no answer at all, as opposed to an answer saying no
fn unanswered(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(
        e.kind(),
        ConnectionRefused
            | ConnectionReset
            | ConnectionAborted
            | NotConnected
            | TimedOut
            | HostUnreachable
            | NetworkUnreachable
            | AddrNotAvailable
    )
}

impl Reach {
    pub fn new(inner: Arc<dyn PieceStore>) -> Reach {
        Reach { inner, s: Default::default() }
    }

    pub fn is_away(&self) -> bool {
        self.s.is_away()
    }

    // a question of what the box has: not waited for long where a person waits
    fn call<T: Send + 'static>(&self, f: impl FnOnce(&dyn PieceStore) -> io::Result<T> + Send + 'static) -> io::Result<T> {
        self.ask(false, Some(PROMPT), f)
    }

    // bytes, however long they take
    fn read<T: Send + 'static>(&self, f: impl FnOnce(&dyn PieceStore) -> io::Result<T> + Send + 'static) -> io::Result<T> {
        self.ask(false, None, f)
    }

    fn write<T: Send + 'static>(&self, f: impl FnOnce(&dyn PieceStore) -> io::Result<T> + Send + 'static) -> io::Result<T> {
        self.ask(true, None, f)
    }

    fn ask<T: Send + 'static>(&self, writes: bool, within: Option<Duration>, f: impl FnOnce(&dyn PieceStore) -> io::Result<T> + Send + 'static) -> io::Result<T> {
        if self.is_away() {
            return Err(gone(io::ErrorKind::NotConnected, "the box is away"));
        }
        let Some(pass) = GIVING.with(|g| g.borrow().clone()) else {
            if writes {
                let late = self.s.late.lock().unwrap_or_else(|e| e.into_inner());
                drop(self.s.ended.wait_while(late, |n| *n > 0).unwrap_or_else(|e| e.into_inner()));
            }
            return self.s.at_work(|| f(self.inner.as_ref()));
        };
        let me = Arc::as_ptr(&self.s) as usize;
        if let Some(s) = pass.silent.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.state == me) {
            return Err(match s.gone {
                true => gone(io::ErrorKind::NotConnected, "the box did not answer in time"),
                false => io::Error::new(io::ErrorKind::NotConnected, "the box is still at work on what it was asked before"),
            });
        }
        let within = within.filter(|_| pass.giving.is_none());
        // a write left earlier is still on its way: this one goes after it
        if writes {
            let began = Instant::now();
            let mut late = self.s.late.lock().unwrap_or_else(|e| e.into_inner());
            while *late > 0 {
                if pass.asked() {
                    return pass.left();
                }
                if pass.giving.is_none() && began.elapsed() >= PROMPT {
                    pass.silent.lock().unwrap_or_else(|e| e.into_inner()).push(Silent { state: me, gone: false });
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "the box has not taken an earlier write yet"));
                }
                late = self.s.ended.wait_timeout(late, LOOK).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
        let (inner, s) = (self.inner.clone(), self.s.clone());
        let bounded = within.is_some();
        let call = move || if bounded { s.timed(|| f(inner.as_ref())) } else { s.at_work(|| f(inner.as_ref())) };
        let began = Instant::now();
        let r = pass.call(writes.then(|| self.s.clone()), within, call);
        match r {
            Err(e) if bounded && e.kind() == io::ErrorKind::TimedOut => {
                let quiet = !self.s.is_working(began);
                pass.silent.lock().unwrap_or_else(|e| e.into_inner()).push(Silent { state: me, gone: quiet });
                Err(if quiet { gone(e.kind(), e) } else { e })
            }
            r => r?,
        }
    }

    /// One try now, away or not: any failure counts as away, but a box's own
    /// refusal. That box answers, and takes a new account at the next send
    /// (it may not have read of it yet): held away, the account never gets
    /// there
    pub fn probe(&self) -> bool {
        let began = Instant::now();
        let r = self.inner.free();
        self.s.spend(began, &r);
        // the relay's allowance spent: the box was not asked, and is no more away
        let unasked = r.as_ref().is_err_and(commonty_storage::boxes::not_asked);
        let refused = r.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
        self.s.noted(r, refused || unasked).is_ok()
    }

    /// A new network: every box is worth a try again
    pub fn reset(&self) {
        *self.s.state() = (None, 0);
        self.inner.ask_again();
    }
}

impl State {
    fn state(&self) -> std::sync::MutexGuard<'_, (Option<Instant>, u64)> {
        self.away.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_away(&self) -> bool {
        self.state().0.is_some_and(|t| Instant::now() < t)
    }

    fn timed<T>(&self, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let began = Instant::now();
        let r = f();
        self.spend(began, &r);
        self.noted(r, true).map_err(|e| if unanswered(&e) { gone(e.kind(), e) } else { e })
    }

    // a call as long as it takes: the box is at work meanwhile
    fn at_work<T>(&self, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        use std::sync::atomic::Ordering::SeqCst;
        struct Ends<'a>(&'a std::sync::atomic::AtomicUsize);
        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, SeqCst);
            }
        }
        self.working.fetch_add(1, SeqCst);
        let _ends = Ends(&self.working);
        self.timed(f)
    }

    // at work on another call, or it said something since `began`
    fn is_working(&self, began: Instant) -> bool {
        self.working.load(std::sync::atomic::Ordering::SeqCst) > 0 || self.heard.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t >= began)
    }

    fn noted<T>(&self, r: io::Result<T>, answered_only: bool) -> io::Result<T> {
        if r.as_ref().map_or_else(|e| !unanswered(e) && !commonty_storage::boxes::not_asked(e), |_| true) {
            *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        let mut s = self.state();
        match &r {
            Ok(_) => *s = (None, 0),
            Err(e) if !answered_only || unanswered(e) => {
                let wait = next_wait(s.1);
                eprintln!("a box is left alone for {wait} s: {e}");
                *s = (Some(Instant::now() + Duration::from_secs(wait)), wait);
            }
            Err(_) => *s = (None, 0),
        }
        r
    }

    fn spend<T>(&self, began: Instant, r: &io::Result<T>) {
        let mut s = self.spent.lock().unwrap_or_else(|e| e.into_inner());
        let took = began.elapsed();
        s.calls += 1;
        s.took += took;
        s.longest = s.longest.max(took);
        if let Err(e) = r {
            s.failed += 1;
            s.why = Some(e.kind());
        }
    }
}

impl PieceStore for Reach {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        // a copy only for a call that may be left
        if GIVING.with(|g| g.borrow().is_none()) {
            if self.is_away() {
                return Err(gone(io::ErrorKind::NotConnected, "the box is away"));
            }
            let late = self.s.late.lock().unwrap_or_else(|e| e.into_inner());
            drop(self.s.ended.wait_while(late, |n| *n > 0).unwrap_or_else(|e| e.into_inner()));
            return self.s.at_work(|| self.inner.put(name, bytes));
        }
        let (name, bytes) = (name.to_string(), bytes.to_vec());
        self.write(move |s| s.put(&name, &bytes))
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let name = name.to_string();
        self.read(move |s| s.get(&name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let name = name.to_string();
        self.read(move |s| s.get_range(&name, offset, len))
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        let name = name.to_string();
        self.call(move |s| s.exists(&name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        let name = name.to_string();
        self.write(move |s| s.delete(&name))
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        let prefix = prefix.to_string();
        self.call(move |s| s.list(&prefix))
    }
    fn free(&self) -> io::Result<u64> {
        self.call(move |s| s.free())
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.call(move |s| s.space())
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        let prefix = prefix.to_string();
        let after = after.to_string();
        self.call(move |s| s.list_page(&prefix, &after, limit))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.call(move |s| s.disks())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.call(move |s| s.takes_checkpoints())
    }
    fn takes_later_kinds(&self) -> io::Result<bool> {
        self.call(move |s| s.takes_later_kinds())
    }
    fn retention_capability(&self) -> io::Result<bool> {
        self.call(move |s| s.retention_capability())
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], deps: &[(String, [u8; 32])]) -> io::Result<()> {
        let name = name.to_string();
        let bytes = bytes.to_vec();
        let deps = deps.to_vec();
        self.write(move |s| s.commit_recovery(&name, &bytes, &deps))
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        let name = name.to_string();
        let bytes = bytes.to_vec();
        let list = list.clone();
        self.write(move |s| s.commit_recovery_listed(&name, &bytes, &list))
    }
    fn retention_protected(&self, ns: &str) -> io::Result<bool> {
        let ns = ns.to_string();
        self.call(move |s| s.retention_protected(&ns))
    }
    fn latch_protection(&self, ns: &str) -> io::Result<()> {
        let ns = ns.to_string();
        self.write(move |s| s.latch_protection(&ns))
    }
    fn protection_receipt(&self, ns: &str) -> io::Result<Vec<u8>> {
        let ns = ns.to_string();
        self.call(move |s| s.protection_receipt(&ns))
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        self.call(move |s| s.authority_key())
    }
    fn shared_challenge(&self, ns: &str) -> io::Result<[u8; 32]> {
        let ns = ns.to_string();
        self.call(move |s| s.shared_challenge(&ns))
    }
    fn authorize_shared(&self, ns: &str, commit: [u8; 32], auth: &[u8]) -> io::Result<()> {
        let ns = ns.to_string();
        let auth = auth.to_vec();
        self.write(move |s| s.authorize_shared(&ns, commit, &auth))
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        let name = name.to_string();
        self.call(move |s| s.retirement_proof(&name))
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        let name = name.to_string();
        self.call(move |s| s.recovery_receipt(&name, epoch))
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let name = name.to_string();
        let bytes = bytes.to_vec();
        self.write(move |s| s.admit_recovery_certificate(&name, &bytes))
    }
    fn reserve_capacity(&self, ns: &str, desired: u64) -> io::Result<u64> {
        let ns = ns.to_string();
        self.write(move |s| s.reserve_capacity(&ns, desired))
    }
    fn capacity_grant(&self, ns: &str) -> io::Result<u64> {
        let ns = ns.to_string();
        self.call(move |s| s.capacity_grant(&ns))
    }
    fn charged_usage(&self, ns: &str) -> io::Result<u64> {
        let ns = ns.to_string();
        self.call(move |s| s.charged_usage(&ns))
    }
}

// a Worker being told of the account: done only once it took it
struct Telling {
    took: bool,
    wait: Duration,
    next: Instant,
}

// a Worker that refused or did not answer is asked again after this long,
// twice as long each time, up to TELL_MOST (someone who just signed up is
// known to it within seconds)
const TELL_FIRST: Duration = Duration::from_secs(2);
const TELL_MOST: Duration = Duration::from_secs(300);

type Reached = (Option<Key>, BTreeMap<u64, Arc<Reach>>);

#[derive(Default)]
pub struct Net {
    nearest: Arc<Nearest>,
    // each relay's Worker the account is given to this run, and whether it
    // took it yet
    told: Mutex<BTreeMap<String, Telling>>,
    /// the first wait before a Worker is told again, in ms (0: TELL_FIRST);
    /// tests shorten it
    pub tell_first_ms: std::sync::atomic::AtomicU64,
    // the boxes connected, by place, and the key they were reached with
    reached: Mutex<Reached>,
    // when the fleet's boxes were last taken from the storage Worker
    learned: Mutex<Option<Instant>>,
    // times in a row that no box gave its reach book
    unheard: std::sync::atomic::AtomicU32,
    // the transport, while the app is unlocked: its node key is the device
    // key, so it goes when the app locks
    transport: Mutex<TransportState>,
    // our boxes' relays that passed their check from outside, as their
    // boxes signed them in the list (members only: never public DNS)
    pinned: Mutex<Vec<commonty_transport::RelaySpec>>,
    // each box's place and transport address, for the live change feed
    feed_boxes: Mutex<BTreeMap<u64, commonty_transport::NodeAddr>>,
    // boxes an unlock only held (`hold`), to attach at the next connect
    held: Mutex<BTreeSet<u64>>,
}

#[derive(Default)]
struct TransportState {
    // the newest lock epoch heard of: an unlock from before it starts nothing
    epoch: u64,
    now: Option<Transport>,
}

/// `f` on a thread of no runtime: the transport's own runtime is waited
/// on from plain threads only (a window command may run inside another)
pub fn off_runtime<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| s.spawn(f).join().expect("the transport's thread"))
    } else {
        f()
    }
}

fn close(t: Transport) {
    t.link.clear();
    t.router.shutdown();
    let endpoint = t.endpoint.clone();
    off_runtime(|| {
        let _ = t.rt.block_on(async move {
            tokio::time::timeout(Duration::from_secs(2), commonty_transport::Transport::close(endpoint.as_ref())).await
        });
    });
    drop(t.endpoint);
    t.rt.shutdown_background();
}

struct Transport {
    link: Arc<Link>,
    // the boxes this device takes connections with: the catalog's, whose
    // keys came signed by the storage Worker
    boxes: Arc<Roster>,
    endpoint: Arc<IrohTransport>,
    rt: tokio::runtime::Runtime,
    // the chain our relays were last shown
    shown: Mutex<Option<String>>,
    // our boxes' relays (fleet.json transportRelays)
    via: Vec<String>,
    // the private networks' router on this transport (privnet.rs)
    router: Arc<commonty_network::Router>,
}

/// The transport first, through our relays besides the addresses a box
/// named: every box is reachable on it when any relay is
pub(crate) fn with_relays(routes: &mut Vec<Route>, key: &Key, via: &[String]) {
    if via.is_empty() {
        return;
    }
    match routes.iter_mut().find_map(|r| match r {
        Route::Net(a) => Some(a),
        _ => None,
    }) {
        Some(a) => a.relays = via.to_vec(),
        None => {
            let mut a = commonty_transport::NodeAddr::new(NodeKey(*key));
            a.relays = via.to_vec();
            routes.insert(0, Route::Net(a));
        }
    }
}

/// A box's transport address for the live change feed, with our relays as
/// the storage routes take them; None for a box not on the transport
fn feed_addr(routes: &[Route], key: &Key, via: &[String]) -> Option<commonty_transport::NodeAddr> {
    let mut routes = routes.to_vec();
    with_relays(&mut routes, key, via);
    routes.into_iter().find_map(|r| match r {
        Route::Net(a) => Some(a),
        _ => None,
    })
}

/// how often a device that knows boxes asks for the fleet's again
const LEARN_EVERY: Duration = Duration::from_secs(60 * 60);
// no box gave its reach book yet, so no home is known: a box refuses a device
// until the device's first sync has put the account on it, so it is asked
// again with the next syncs, then less often
const UNHEARD_AT_ONCE: u32 = 3;
const UNHEARD_EVERY: Duration = Duration::from_secs(5 * 60);

/// The fleet's boxes as the storage Worker at `url` signed them with `key`
/// (docs/design/storage.md, Placement), as catalog records reached through it
pub fn fleet_records(url: &str, key: &Key, signer: Option<Arc<dyn commonty_storage::keys::KeySigner>>) -> Result<Vec<BoxRec>, String> {
    Ok(fleet_and_relays(url, key, signer)?.0)
}

/// The same, with the relays that passed their check from outside
pub fn fleet_and_relays(
    url: &str,
    key: &Key,
    signer: Option<Arc<dyn commonty_storage::keys::KeySigner>>,
) -> Result<(Vec<BoxRec>, Vec<commonty_transport::RelaySpec>), String> {
    let unknown = commonty_storage::locate::UNKNOWN.to_string();
    // the list names keys only; where each box answers and its relay come
    // from the boxes themselves (docs/design/addresses.md, Reach records)
    let mut boxes = match signer.clone() {
        Some(s) => Worker::new(url, s).boxes_signed(key).or_else(|_| fleet_boxes(url, key))?,
        None => fleet_boxes(url, key)?,
    };
    if let Some(s) = signer {
        with_book(&mut boxes, url, key, s);
    }
    let relays = boxes.iter().filter_map(|b| b.relay.as_ref().filter(|r| r.ok).map(|r| r.spec.clone())).collect();
    Ok((boxes
        .into_iter()
        .map(|b| BoxRec {
            place: place_id(&b.key),
            // the box's own addresses first (on the same network, no
            // Cloudflare request per piece), the relay after
            path: spec(&b.key, &commonty_storage_net::remote::fleet_routes(&b.key, &b.addrs, url, &[])),
            region: unknown.clone(),
            home: unknown.clone(),
            name: b.name,
        })
        .collect(), relays))
}

// The reach book this run: every box's newest record, as the boxes signed
// them. The catalog keeps each box's ways besides, so the boxes are found
// while Cloudflare is down.
// One book a storage Worker's fleet, by its address.
static BOOK: std::sync::Mutex<std::collections::BTreeMap<String, commonty_storage_net::reach::Book>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The boxes with where each answers, from the book: asked of one box, those
/// the book already says how to reach first, else through the Cloudflare
/// relay, the answer sealed to this device's one-time key
fn with_book(
    boxes: &mut [commonty_storage_net::arbiter::FleetBox],
    url: &str,
    worker: &Key,
    signer: Arc<dyn commonty_storage::keys::KeySigner>,
) {
    let book = BOOK.lock().unwrap_or_else(|e| e.into_inner()).get(url).cloned().unwrap_or_default();
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    // those it can reach directly first, the rest in a random order
    let mut r = [0u8; 8];
    let _ = getrandom::getrandom(&mut r);
    let seed = u64::from_le_bytes(r);
    order.sort_by_key(|&i| (book.records.get(&boxes[i].key).is_none_or(|x| x.reachable().is_empty()), (i as u64).wrapping_mul(seed | 1).rotate_left(17)));
    let mut heard = None;
    for i in order.into_iter().take(3) {
        let b = &boxes[i];
        let addrs = book.records.get(&b.key).map(|x| x.reachable()).unwrap_or_default();
        let store = commonty_storage_net::remote::RemoteStore::new(
            b.key,
            signer.clone(),
            commonty_storage_net::remote::fleet_routes(&b.key, &addrs, url, &[]),
        );
        match commonty_storage_net::reach::ask(&store, worker) {
            Ok(got) => {
                heard = Some(got);
                break;
            }
            Err(e) => eprintln!("the reach book, not from {}: {e}", b.name),
        }
    }
    // only the boxes the signed list names: a box cannot fill the book with
    // keys of its own making, and one gone from the list goes from it
    let keys: Vec<Key> = boxes.iter().map(|b| b.key).collect();
    let mut held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    let book = held.entry(url.to_string()).or_default();
    if let Some(mut got) = heard {
        got.keep_only(&keys);
        book.merge(got);
    }
    book.keep_only(&keys);
    book.apply(boxes);
}

impl Net {
    fn reached(&self) -> std::sync::MutexGuard<'_, Reached> {
        self.reached.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The transport, on unlock: the device key is its node key, relays
    /// only our boxes' (`via`). `epoch` is the lock's at that unlock: a lock
    /// since (`stop_transport` with a later one) wins, and the endpoint made
    /// here is closed at once. A failure leaves the other routes
    pub fn start_transport(&self, secret: &[u8; 32], via: &[String], epoch: u64) {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("transport")
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => return eprintln!("transport: no runtime: {e}"),
        };
        let boxes = Roster::new();
        // the boxes, and the nodes of this device's private networks, which
        // reach it only on the networks' protocol
        let net_trust = commonty_network::NetTrust::new();
        let trust = Arc::new(commonty_network::Either { first: boxes.clone(), net: net_trust.clone() });
        let mut c = TransportConfig::new(*secret, trust);
        c.alpns = vec![commonty_network::ALPN.to_vec()];
        c.relays = via.to_vec();
        c.pinned = self.pinned.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let endpoint = match off_runtime(|| rt.block_on(IrohTransport::bind(c))) {
            Ok(e) => e,
            Err(e) => return eprintln!("transport: {e}"),
        };
        let link = Link::new(rt.handle().clone());
        link.set(endpoint.clone());
        let router = commonty_network::Router::new(endpoint.clone());
        net_trust.set(&router);
        rt.spawn(router.clone().serve());
        let new = Transport { link, boxes, endpoint, rt, shown: Mutex::new(None), via: via.to_vec(), router };
        // held across the whole replace: the old endpoint is always closed,
        // and a lock that came meanwhile closes the new one
        let mut state = self.transport.lock().unwrap_or_else(|e| e.into_inner());
        if state.epoch > epoch {
            drop(state);
            return close(new);
        }
        state.epoch = epoch;
        if let Some(old) = state.now.replace(new) {
            close(old);
        }
        drop(state);
        // the boxes are reached again, with the transport first
        *self.reached() = (None, BTreeMap::new());
    }

    /// On lock (`epoch` the lock's after it): the endpoint closed and every
    /// handle to the key let go, and no unlock from before it starts one
    pub fn stop_transport(&self, epoch: u64) {
        self.feed_boxes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut state = self.transport.lock().unwrap_or_else(|e| e.into_inner());
        state.epoch = state.epoch.max(epoch);
        if let Some(t) = state.now.take() {
            close(t);
        }
    }

    /// Our relays serve this device by its account's chain (storage's
    /// relay_gate): told again whenever the chain moves
    fn show_chain(&self, account: Option<&[u8]>) {
        let guard = self.transport.lock().unwrap_or_else(|e| e.into_inner());
        let Some(t) = guard.now.as_ref() else { return };
        let token = account.map(commonty_storage_net::relay_gate::token);
        let mut shown = t.shown.lock().unwrap_or_else(|e| e.into_inner());
        if *shown == token {
            return;
        }
        off_runtime(|| t.rt.block_on(t.endpoint.set_token(token.clone())));
        *shown = token;
    }

    // every relay the transport goes through: the configured ones and our
    // boxes' pinned ones
    fn via(&self) -> Option<Vec<String>> {
        let pinned: Vec<String> = self.pinned.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|r| r.url.clone()).collect();
        self.transport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .now
            .as_ref()
            .map(|t| t.via.iter().cloned().chain(pinned).collect())
    }

    // the same, the pinned ones whole (adding.rs)
    pub(crate) fn relays_now(&self) -> (Vec<String>, Vec<commonty_transport::RelaySpec>) {
        let pinned = self.pinned.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let via = self.transport.lock().unwrap_or_else(|e| e.into_inner()).now.as_ref().map(|t| t.via.clone());
        (via.unwrap_or_default(), pinned)
    }

    // the relays the list says passed, taken by the running transport too
    fn take_relays(&self, relays: Vec<commonty_transport::RelaySpec>) {
        let mut held = self.pinned.lock().unwrap_or_else(|e| e.into_inner());
        if *held == relays {
            return;
        }
        *held = relays.clone();
        drop(held);
        let guard = self.transport.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = guard.now.as_ref() {
            if let Err(e) = off_runtime(|| t.rt.block_on(t.endpoint.set_pinned(&relays))) {
                eprintln!("transport: relays: {e}");
            }
        }
    }

    /// The boxes on the transport, nearest first by measured round trips:
    /// where the live change feed follows (feed.rs)
    pub fn feed_boxes(&self) -> Vec<commonty_transport::NodeAddr> {
        use commonty_storage::client::Ranker;
        let mut all: Vec<(u64, commonty_transport::NodeAddr)> =
            self.feed_boxes.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(p, a)| (*p, a.clone())).collect();
        all.sort_by_key(|(p, _)| self.nearest.distance(*p));
        all.into_iter().map(|(_, a)| a).collect()
    }

    /// The running transport and its runtime, for the feed
    /// The private networks' router on the running transport, with its
    /// runtime and an id that changes with each transport
    pub fn router(&self) -> Option<(Arc<commonty_network::Router>, tokio::runtime::Handle, usize)> {
        self.transport.lock().unwrap_or_else(|e| e.into_inner()).now.as_ref().map(|t| {
            (t.router.clone(), t.rt.handle().clone(), Arc::as_ptr(&t.endpoint) as *const () as usize)
        })
    }

    pub fn feed_transport(&self) -> Option<(Arc<dyn commonty_transport::Transport>, tokio::runtime::Handle)> {
        self.transport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .now
            .as_ref()
            .map(|t| (t.endpoint.clone() as Arc<dyn commonty_transport::Transport>, t.rt.handle().clone()))
    }

    /// The catalog's box at `place` as the transport dials it (its address
    /// and key), with the running transport and its runtime
    pub fn box_dial(&self, c: &Client, place: u64) -> Option<(commonty_transport::NodeAddr, Key, Arc<dyn commonty_transport::Transport>, tokio::runtime::Handle)> {
        let b = c.cat.boxes.iter().find(|b| b.place == place)?;
        let (key, routes) = parse_spec(&b.path)?;
        if place_id(&key) != b.place {
            return None;
        }
        let addr = feed_addr(&routes, &key, &self.via().unwrap_or_default())?;
        let (t, rt) = self.feed_transport()?;
        Some((addr, key, t, rt))
    }

    /// A box by its key as the transport dials it: as the catalog names it,
    /// otherwise through our relays (a fleet box this account stores
    /// nothing on, where one of its computers runs)
    pub fn box_dial_key(&self, c: &Client, key: &Key) -> Option<(commonty_transport::NodeAddr, Arc<dyn commonty_transport::Transport>, tokio::runtime::Handle)> {
        let via = self.via().unwrap_or_default();
        let named = c.cat.boxes.iter().find_map(|b| parse_spec(&b.path).filter(|(k, _)| k == key).and_then(|(k, routes)| feed_addr(&routes, &k, &via)));
        let addr = named.unwrap_or_else(|| {
            let mut a = commonty_transport::NodeAddr::new(NodeKey(*key));
            a.relays = via;
            a
        });
        let (t, rt) = self.feed_transport()?;
        Some((addr, t, rt))
    }

    fn link(&self) -> Option<(Arc<Link>, Arc<Roster>)> {
        self.transport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .now
            .as_ref()
            .map(|t| (t.link.clone(), t.boxes.clone()))
    }

    /// The storage Workers of the catalog's boxes given the account, those
    /// that have not taken it yet and are due. True when one took it now
    pub fn tell(&self, c: &Client) -> bool {
        let access = c.access();
        let Some(account) = &access.account else { return false };
        let bases: BTreeSet<String> = c
            .cat
            .boxes
            .iter()
            .filter_map(|b| parse_spec(&b.path).filter(|(key, _)| place_id(key) == b.place))
            .flat_map(|(_, routes)| routes.into_iter().filter_map(|r| match r { Route::Relay(base) => Some(base), _ => None }))
            .collect();
        let first = match self.tell_first_ms.load(std::sync::atomic::Ordering::SeqCst) {
            0 => TELL_FIRST,
            ms => Duration::from_millis(ms),
        };
        let mut now_taken = false;
        for base in bases {
            {
                let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
                let t = told.entry(base.clone()).or_insert(Telling { took: false, wait: Duration::ZERO, next: Instant::now() });
                if t.took || Instant::now() < t.next {
                    continue;
                }
                // not asked twice while this request is out
                t.wait = (t.wait * 2).clamp(first, TELL_MOST);
                t.next = Instant::now() + t.wait;
            }
            let (at, signer, bytes) = (base.clone(), access.signer.clone(), account.clone());
            let told = leaving(move || Worker::new(&at, signer).account(&bytes)).unwrap_or_else(|e| Err(e.to_string()));
            match told {
                Ok(()) => {
                    if let Some(t) = self.told.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&base) {
                        t.took = true;
                        now_taken = true;
                    }
                }
                Err(e) => eprintln!("the Worker did not take the account: {e}"),
            }
        }
        now_taken
    }

    /// Every box in the catalog named by a network address, reached as this
    /// device reaches it now (its key, or the recovery key while the account
    /// does not list it yet). Called again after a sync: boxes another device
    /// added, and every box again once the device signs with its own key.
    /// How many boxes are on the network
    pub fn connect(&self, c: &mut Client) -> usize {
        self.tell(c);
        self.boxes_to(c, true)
    }

    /// The boxes of the catalog where `c`'s reads find them, nothing asked
    /// of the network: what an unlock does, the device's state held
    pub fn hold(&self, c: &mut Client) {
        self.boxes_to(c, false);
    }

    fn boxes_to(&self, c: &mut Client, ask: bool) -> usize {
        let access = c.access();
        self.show_chain(access.account.as_deref());
        let me = access.signer.public();
        let mut reached = self.reached();
        if reached.0 != Some(me) {
            *reached = (Some(me), BTreeMap::new());
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = 0;
        // the feed's boxes, made anew from the catalog each time: a box taken
        // off it is followed no more
        let mut feed = BTreeMap::new();
        let via = self.via();
        for b in c.cat.boxes.clone() {
            let Some((key, routes)) = parse_spec(&b.path) else {
                continue;
            };
            // the catalog's place is the key's: a record naming another is not taken
            if place_id(&key) != b.place {
                continue;
            }
            n += 1;
            if via.is_some() {
                if let Some(addr) = feed_addr(&routes, &key, via.as_deref().unwrap_or_default()) {
                    feed.insert(b.place, addr);
                }
            }
            if let Some(r) = reached.1.get(&b.place) {
                // one only held is attached now, and learns the account
                if c.store(b.place).is_none() || (ask && held.remove(&b.place)) {
                    c.attach(b.place, &b.region, &b.home, &b.name, r.clone());
                }
                continue;
            }
            let mut routes = routes;
            if let Some(via) = self.via() {
                with_relays(&mut routes, &key, &via);
            }
            let mut remote = RemoteStore::new(key, access.signer.clone(), routes).keeping_room();
            if let Some((link, boxes)) = self.link() {
                boxes.set(NodeKey(key), Peer { kind: Kind::Box, name: b.name.clone(), owner: String::new() });
                remote = remote.with_link(link);
            }
            let store: Arc<dyn PieceStore> = Arc::new(self.nearest.track(b.place, remote));
            let store: Arc<dyn PieceStore> = match access.owner {
                Some(owner) => Arc::new(Scoped::new(store, &owner)),
                None => store,
            };
            let reach = Arc::new(Reach::new(store));
            reached.1.insert(b.place, reach.clone());
            if ask {
                c.attach(b.place, &b.region, &b.home, &b.name, reach);
            } else {
                c.hold(b.place, reach);
                held.insert(b.place);
            }
        }
        c.ranker = self.nearest.clone();
        // the private networks reach a box carrying a node where the feed does
        if let Some(t) = self.transport.lock().unwrap_or_else(|e| e.into_inner()).now.as_ref() {
            t.router.set_hints(feed.values().map(|a| (a.key, a.clone())).collect());
        }
        *self.feed_boxes.lock().unwrap_or_else(|e| e.into_inner()) = feed;
        n
    }

    /// The fleet's boxes put in the catalog, as the storage Worker signed
    /// them: at once while this device knows no box on the network, then at
    /// most hourly. How many were new
    pub fn learn(&self, c: &mut Client, url: Option<&str>, key: Option<&Key>) -> usize {
        let (Some(url), Some(key)) = (url, key) else { return 0 };
        let knows = c.cat.boxes.iter().any(|b| parse_spec(&b.path).is_some());
        let mut last = self.learned.lock().unwrap_or_else(|e| e.into_inner());
        use std::sync::atomic::Ordering::SeqCst;
        let unheard = self.unheard.load(SeqCst);
        let wait = match unheard {
            0 => LEARN_EVERY,
            n if n < UNHEARD_AT_ONCE => Duration::ZERO,
            _ => UNHEARD_EVERY,
        };
        if knows && last.is_some_and(|t| t.elapsed() < wait) {
            return 0;
        }
        let (at, worker, signer) = (url.to_string(), *key, c.access().signer.clone());
        let heard = leaving(move || fleet_and_relays(&at, &worker, Some(signer))).unwrap_or_else(|e| Err(e.to_string()));
        match heard {
            Ok((records, relays)) => {
                *last = Some(Instant::now());
                let heard = BOOK.lock().unwrap_or_else(|e| e.into_inner()).get(url).is_some_and(|b| !b.homes.is_empty() || !b.records.is_empty());
                if heard || records.is_empty() {
                    self.unheard.store(0, SeqCst);
                } else {
                    self.unheard.fetch_add(1, SeqCst);
                }
                self.take_relays(relays);
                records
                    .into_iter()
                    .filter(|b| c.know_box(b.place, &b.path, &b.name).unwrap_or(false))
                    .count()
            }
            Err(e) => {
                eprintln!("the fleet's boxes, not heard: {e}");
                0
            }
        }
    }

    /// Every box tried at once, so the away ones are known before a sync
    /// and each costs at most one connect timeout, side by side. How many answered
    pub fn probe(&self) -> usize {
        let boxes: Vec<Arc<Reach>> = self.reached().1.values().cloned().collect();
        std::thread::scope(|s| {
            let tries: Vec<_> = boxes.iter().map(|b| s.spawn(|| b.probe())).collect();
            tries
                .into_iter()
                .map(|t| t.join().unwrap_or(false))
                .filter(|ok| *ok)
                .count()
        })
    }

    /// A member's always-on service placed from this device (docs/design/
    /// addresses.md, Copies across homes): from the boxes' reach book, the
    /// choice signed with the device key, handed to each box named over the
    /// transport or a shared network and never the Cloudflare relay; a box
    /// that is not the member's is paid with allowance tokens (`tokens`).
    /// Fewer than two homes for a service that wants two is said by the
    /// caller from `homes_used` ("reduced redundancy: every copy in one home").
    // no page places an always-on service yet (sites and databases are
    // not built): this is the device's side of it, with Device::take_tokens
    pub fn place_service(
        &self,
        c: &Client,
        ask: &commonty_storage_net::copies::Ask,
        gen: u64,
        held: &[Key],
        tokens: &mut dyn FnMut(u32, Option<[u8; 32]>) -> Vec<String>,
    ) -> Result<(commonty_storage_net::copies::Placement, usize), String> {
        use commonty_storage_net::copies::place_member;
        let base = relay(c).ok_or("no storage service known to this device")?;
        let book = {
            let held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
            held.get(&base).or_else(|| held.get(base.trim_end_matches('/'))).cloned().unwrap_or_default()
        };
        let (reached, link) = self.ways(c);
        let keys: Vec<Key> = reached.iter().map(|r| r.key).collect();
        let mine: std::collections::BTreeSet<Key> = keys.iter().copied().collect();
        let p = place_member(c.device_key(), c.owner(), ask, gen, &book, &reached, &keys, &mine, held, link, tokens)?;
        let homes = book.homes_of(&keys, &keys, commonty_storage_net::wire::now());
        let used = commonty_storage::homes::homes_used(&p.boxes, &homes);
        Ok((p, used))
    }

    // each box's key and routes, for what is asked of it in another way than
    // as the member's store, and the transport that knows them as boxes
    fn ways(&self, c: &Client) -> (Vec<commonty_storage_net::copies::Reached>, Option<Arc<Link>>) {
        use commonty_storage_net::copies::Reached;
        let reached: Vec<Reached> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)).map(|(key, routes)| Reached { key, routes }).collect();
        let link = self.link().map(|(link, boxes)| {
            for r in &reached {
                boxes.set(NodeKey(r.key), Peer { kind: Kind::Box, name: hex::encode(&r.key[..8]), owner: String::new() });
            }
            link
        });
        (reached, link)
    }

    /// The member's space on each box connected, by place: for what is kept
    /// there beside the catalog (an inbox, docs/design/people.md)
    pub fn stores(&self) -> Vec<(u64, Arc<Reach>)> {
        self.reached().1.iter().map(|(p, r)| (*p, r.clone())).collect()
    }

    /// Something left in another person's inbox, at the first box that takes
    /// it (commonty_storage_net::people). `by` is never this device's key;
    /// `had`: where a box may have it already, what it was, as hashes; `change`: it
    /// changes an ask
    pub fn leave(&self, c: &Client, by: &ed25519_dalek::SigningKey, owner: &Key, body: &[u8], had: &std::collections::BTreeSet<Key>, change: bool) -> commonty_storage_net::people::Left {
        let (reached, link) = self.ways(c);
        if had.is_empty() {
            return commonty_storage_net::people::leave(&reached, link.as_ref(), by, owner, body);
        }
        commonty_storage_net::people::leave_again(&reached, link.as_ref(), by, owner, body, had, change)
    }

    /// This month's key for stamps, as a box read it
    pub fn stamp_key(&self, c: &Client, by: &ed25519_dalek::SigningKey, owner: &Key) -> Option<Key> {
        let (reached, link) = self.ways(c);
        commonty_storage_net::people::stamp_key(&reached, link.as_ref(), by, owner)
    }

    /// What asking each box cost since this was last asked, in the log when
    /// `say`: the boxes by number, never by name
    pub fn say_spent(&self, say: bool) {
        for (i, r) in self.reached().1.values().enumerate() {
            let s = std::mem::take(&mut *r.s.spent.lock().unwrap_or_else(|e| e.into_inner()));
            if say && s.calls > 0 {
                let why = s.why.map_or(String::new(), |k| format!(", {} failed ({k:?})", s.failed));
                eprintln!("box {}: {} calls in {} ms, the longest {} ms{why}{}", i + 1, s.calls, s.took.as_millis(), s.longest.as_millis(), if r.is_away() { ", left alone for now" } else { "" });
            }
        }
    }

    /// Whether the box at `place` answered this device when last tried
    pub fn answering(&self, place: u64) -> bool {
        self.reached().1.get(&place).is_some_and(|r| !r.is_away())
    }

    pub fn reset(&self) {
        for r in self.reached().1.values() {
            r.reset();
        }
    }

    /// Where the boxes are, as the Worker last signed it; kept as it was when
    /// it does not answer. Only with the Worker's key known to the client
    pub fn locate(&self, c: &mut Client) {
        if c.worker_key.is_none() {
            return;
        }
        let Some(base) = relay(c) else { return };
        // regions from the Worker; homes and the owners' names from the
        // boxes' reach book (docs/design/addresses.md, Homes)
        let book = {
            let held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
            held.get(&base).or_else(|| held.get(base.trim_end_matches('/'))).cloned().unwrap_or_default()
        };
        // the owner's own boxes, which are also the observers it trusts: a
        // box outside them vouches for no one's home
        let keys: Vec<Key> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)).map(|(k, _)| k).collect();
        let seen = match Worker::new(&base, c.device_key()).where_now() {
            Ok((seen, _)) => seen,
            Err(e) => {
                eprintln!("where the boxes are, not heard: {e}");
                Vec::new()
            }
        };
        if let Err(e) = c.take_where(seen, book.named.clone()) {
            eprintln!("where the boxes are: {e}");
        }
        if !book.homes.is_empty() {
            if let Err(e) = c.set_observed_homes(book.homes_of(&keys, &keys, commonty_storage_net::wire::now())) {
                eprintln!("the boxes' homes: {e}");
            }
        }
    }
}

/// What the device's network is, as the routes it would use: the local
/// address towards the internet, IPv4 and IPv6. Sends nothing (a UDP
/// socket only picks its route); None where there is no network
pub fn network_now() -> Option<String> {
    let local = |bind: &str, to: &str| {
        let s = std::net::UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?;
        s.local_addr().ok().map(|a| a.ip().to_string())
    };
    let v4 = local("0.0.0.0:0", "192.0.2.1:9");
    let v6 = local("[::]:0", "[2001:db8::1]:9");
    (v4.is_some() || v6.is_some()).then(|| format!("{v4:?} {v6:?}"))
}

/// The Worker the boxes' relay is: it saw them connect
pub fn relay(c: &Client) -> Option<String> {
    c.cat
        .boxes
        .iter()
        .filter_map(|b| parse_spec(&b.path))
        .flat_map(|(_, routes)| routes)
        .find_map(|r| match r {
            Route::Relay(base) => Some(base),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devkey::HeldKey;
    use commonty_app_keystore::FileStore;
    use commonty_storage::boxes::DirStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::keys::{DeviceKey, Keys};
    use commonty_storage_net::remote::spec;
    use commonty_storage_net::server::PieceServer;
    use commonty_storage_net::service::direct;
    use ed25519_dalek::SigningKey;

    // one box on the loopback network, serving `owner`
    fn serve(rt: &tokio::runtime::Runtime, dir: &std::path::Path, owner: [u8; 32]) -> String {
        let key = SigningKey::from_bytes(&[11; 32]);
        let disk = Arc::new(DirStore::create(dir).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[owner], &[], &[], 1 << 30));
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        rt.spawn(direct(listener, server, key.clone()));
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        spec(
            &key.verifying_key().to_bytes(),
            &[Route::Direct(format!("http://{addr}"))],
        )
    }

    fn add(c: &mut Client, spec: &str) {
        let (key, _) = parse_spec(spec).unwrap();
        c.cat.boxes.push(BoxRec {
            place: place_id(&key),
            path: spec.to_string(),
            region: "r".into(),
            home: "h".into(),
            name: "box".into(),
        });
        c.save().unwrap();
    }

    // An unlock holds the device's state while it gives the boxes to the
    // reads, so it asks them nothing (away from home each question took
    // seconds, and the whole app waited); the next connect does, and the box
    // then knows the account
    #[test]
    fn held_boxes_are_asked_nothing_until_the_next_connect() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let (mut laptop, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        silent.set_nonblocking(true).unwrap();
        let key = SigningKey::from_bytes(&[12; 32]).verifying_key().to_bytes();
        add(&mut laptop, &spec(&key, &[Route::Direct(format!("http://{}", silent.local_addr().unwrap()))]));
        Net::default().hold(&mut laptop);
        assert!(laptop.store(place_id(&key)).is_some());
        assert!(silent.accept().is_err(), "the box was asked something");

        let (mut laptop, _) = Client::init(&tmp.path().join("other"), "laptop").unwrap();
        let direct = serve(&rt, &tmp.path().join("box"), laptop.owner());
        add(&mut laptop, &direct);
        let net = Net::default();
        net.hold(&mut laptop);
        let place = laptop.cat.boxes[0].place;
        assert!(laptop.store(place).unwrap().get("account").is_err(), "not taught yet");
        assert_eq!(net.connect(&mut laptop), 1);
        assert!(laptop.store(place).unwrap().get("account").is_ok());
        assert!(net.held.lock().unwrap().is_empty());
    }

    // A Worker that refuses, drops or is away when a new account is first
    // sent is asked again until it takes it, and not after; the first file
    // is on the box for a second device all along
    #[test]
    fn a_refused_new_account_is_sent_again_until_taken() {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // what meets each send in turn: a refusal, nothing at all, then
        // away (as long as the app's waits span about a minute), then taken
        let answers = [Some("403 Forbidden"), None, Some("503 Service Unavailable"), None, None, None, Some("200 OK")];
        let asked = Arc::new(AtomicUsize::new(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let worker = format!("http://{}", listener.local_addr().unwrap());
        let seen = asked.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { continue };
                // the whole request, headers and then its body, before any
                // answer: a socket closed with bytes unread is reset, and a
                // reset can take the answer with it on the client's side
                // (macOS drops what it had not read yet: os error 54)
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let length = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<u64>().ok()).flatten()
                });
                let _ = std::io::copy(&mut (&mut c).take(length.unwrap_or(0)), &mut std::io::sink());
                if !head.starts_with("POST /storage/account") {
                    continue;
                }
                let i = seen.fetch_add(1, Ordering::SeqCst);
                if let Some(status) = answers.get(i).copied().unwrap_or(Some("200 OK")) {
                    let _ = write!(c, "HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\nno");
                }
            }
        });
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let direct = serve(&rt, &tmp.path().join("box"), laptop.owner());
        let (key, mut routes) = parse_spec(&direct).unwrap();
        routes.push(Route::Relay(worker));
        add(&mut laptop, &spec(&key, &routes));
        let net = Net::default();
        net.tell_first_ms.store(5, Ordering::SeqCst);
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("first.txt", b"the first file").unwrap();
        laptop.sync().unwrap();
        let began = std::time::Instant::now();
        while !net.tell(&laptop) {
            assert!(began.elapsed() < Duration::from_secs(20), "given up after {asked:?} sends");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(asked.load(Ordering::SeqCst), answers.len());
        std::thread::sleep(Duration::from_millis(400));
        assert!(!net.tell(&laptop));
        assert_eq!(asked.load(Ordering::SeqCst), answers.len(), "sent again after it was taken");
        let mut phone = Client::create(&tmp.path().join("phone"), "phone", Keys::from_recovery(&recovery).unwrap()).unwrap();
        add(&mut phone, &direct);
        assert_eq!(Net::default().connect(&mut phone), 1);
        phone.sync().unwrap();
        assert_eq!(phone.get("first.txt").unwrap(), b"the first file");
    }

    #[test]
    fn the_app_lists_and_opens_another_devices_files_from_a_real_box() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // the owner's laptop, on the command line, saves a file to the box
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let spec = serve(&rt, &tmp.path().join("box"), laptop.owner());
        add(&mut laptop, &spec);
        let net = Net::default();
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("letters/one.txt", b"from the laptop").unwrap();
        laptop.sync().unwrap();
        drop(laptop);

        // the app on an older device of the same owner: master key in a file,
        // the box in its catalog, its own key in the key store
        let app_dir = tmp.path().join("app");
        let keys = Keys::from_recovery(&recovery).unwrap();
        let mut old = Client::create(&app_dir, "phone", keys).unwrap();
        add(&mut old, &spec);
        drop(old);
        let store = FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1);
        let device: Arc<dyn DeviceKey> = Arc::new(HeldKey::load(&store, Some("123456")).unwrap());
        let mut c = Client::open_with(&app_dir, device.clone(), commonty_storage::FleetConfig::app(None)).unwrap();
        let net = Net::default();
        assert_eq!(net.connect(&mut c), 1);
        c.sync().unwrap();
        assert!(c.account().member(&device.public()).is_some());
        // reconnected with the device's own key now that the account lists it
        net.connect(&mut c);
        let names: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
        assert_eq!(names, vec!["letters/one.txt".to_string()]);
        assert_eq!(c.get("letters/one.txt").unwrap(), b"from the laptop");
    }

    // App to box on the transport (docs/design/transport.md): the device key
    // is the node key; the box lets it in once the account lists it (until
    // then the house address carries the joining requests), then files come
    // over iroh directly, and the dead Cloudflare relay is never needed
    #[test]
    fn the_app_reaches_its_box_over_the_transport() {
        use commonty_storage_net::link::{serve as serve_net, BoxTrust, ALPN};
        use commonty_transport::iroh::{Config, IrohTransport};
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let key = SigningKey::from_bytes(&[12; 32]);
        let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[laptop.owner()], &[], &[], 1 << 30));
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let house = listener.local_addr().unwrap();
        rt.spawn(direct(listener, server.clone(), key.clone()));
        let mut c = Config::new(key.to_bytes(), Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] }));
        c.alpns = vec![ALPN.to_vec()];
        c.bind = vec!["127.0.0.1:0".parse().unwrap()];
        let on_box = rt.block_on(IrohTransport::bind(c)).unwrap();
        rt.spawn(serve_net(on_box.clone(), server));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let box_key = key.verifying_key().to_bytes();
        let spec = spec(
            &box_key,
            &[
                Route::Net(commonty_transport::Transport::addr(on_box.as_ref())),
                Route::Direct(format!("http://{house}")),
                Route::Relay("http://127.0.0.1:9".into()),
            ],
        );
        add(&mut laptop, &spec);
        let net = Net::default();
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("letters/two.txt", b"over iroh").unwrap();
        laptop.sync().unwrap();
        drop(laptop);

        let app_dir = tmp.path().join("app");
        let mut old = Client::create(&app_dir, "phone", Keys::from_recovery(&recovery).unwrap()).unwrap();
        add(&mut old, &spec);
        drop(old);
        let store = FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1);
        let held = HeldKey::load(&store, Some("123456")).unwrap();
        let secret = held.transport_secret();
        let device: Arc<dyn DeviceKey> = Arc::new(held);
        let mut c = Client::open_with(&app_dir, device.clone(), commonty_storage::FleetConfig::app(None)).unwrap();
        let net = Net::default();
        net.start_transport(&secret, &[], 0);
        net.connect(&mut c);
        c.sync().unwrap();
        assert!(c.account().member(&device.public()).is_some());
        // the device's own key from now on: the transport lets it in
        *net.reached() = (None, BTreeMap::new());
        net.connect(&mut c);
        assert_eq!(c.get("letters/two.txt").unwrap(), b"over iroh");
        assert_eq!(net.feed_boxes().iter().map(|a| a.key).collect::<Vec<_>>(), vec![NodeKey(box_key)], "the feed follows it");
        // a catalog without the box: the feed's list is made anew, empty
        let kept = std::mem::take(&mut c.cat.boxes);
        net.connect(&mut c);
        assert!(net.feed_boxes().is_empty(), "a box taken off is followed no more");
        c.cat.boxes = kept;
        net.connect(&mut c);
        let (link, _) = net.link().unwrap();
        assert!(
            matches!(link.path(&NodeKey(box_key)), Some(commonty_transport::Path::Direct(_))),
            "{:?}",
            link.path(&NodeKey(box_key))
        );
        // locked: the key and the endpoint go, and the feed's boxes
        net.stop_transport(1);
        assert!(net.feed_boxes().is_empty());
        assert!(net.link().is_none());
        assert!(link.transport().is_none());
    }

    // The live change feed end to end (docs/design/feed.md): a phone
    // follows its box over iroh; a file the laptop saves is on the phone
    // well under a second later, with no Cloudflare and no timer
    #[test]
    fn a_change_on_one_device_is_on_another_by_its_signal_alone() {
        use commonty_storage_net::link::{serve_with, BoxTrust, ALPN};
        use commonty_transport::iroh::{Config, IrohTransport};
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let key = SigningKey::from_bytes(&[13; 32]);
        let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[laptop.owner()], &[], &[], 1 << 30));
        let me = NodeKey(key.verifying_key().to_bytes());
        let hub = commonty_feed::Hub::new(me, Arc::new(commonty_storage_net::feed::BoxGate { servers: vec![server.clone()] }), None, None);
        server.set_feed(hub.clone());
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let house = listener.local_addr().unwrap();
        rt.spawn(direct(listener, server.clone(), key.clone()));
        let mut c = Config::new(key.to_bytes(), Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] }));
        c.alpns = vec![ALPN.to_vec(), commonty_feed::ALPN.to_vec()];
        c.bind = vec!["127.0.0.1:0".parse().unwrap()];
        let on_box = rt.block_on(IrohTransport::bind(c)).unwrap();
        rt.spawn(serve_with(on_box.clone(), server, None, Some(hub.clone())));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let spec = spec(&me.0, &[Route::Net(commonty_transport::Transport::addr(on_box.as_ref())), Route::Direct(format!("http://{house}"))]);
        add(&mut laptop, &spec);
        let lnet = Net::default();
        assert_eq!(lnet.connect(&mut laptop), 1);
        laptop.put("notes/first.txt", b"one").unwrap();
        laptop.sync().unwrap();

        // the phone: its own key, its transport, following the box
        let app_dir = tmp.path().join("phone");
        let mut old = Client::create(&app_dir, "phone", Keys::from_recovery(&recovery).unwrap()).unwrap();
        add(&mut old, &spec);
        drop(old);
        let held = HeldKey::load(&FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1), Some("123456")).unwrap();
        let secret = held.transport_secret();
        let device: Arc<dyn DeviceKey> = Arc::new(held);
        let mut phone = Client::open_with(&app_dir, device, commonty_storage::FleetConfig::app(None)).unwrap();
        let net = Net::default();
        net.start_transport(&secret, &[], 0);
        net.connect(&mut phone);
        phone.sync().unwrap();
        *net.reached() = (None, BTreeMap::new());
        net.connect(&mut phone);
        // the laptop takes in the account that now lists the phone, and the
        // phone everything the laptop has, before the timed part
        laptop.sync().unwrap();
        phone.sync().unwrap();
        assert_eq!(phone.get("notes/first.txt").unwrap(), b"one", "the phone reads the laptop's files");
        let feed = crate::feed::Feed::default();
        feed.follow(net.feed_transport(), net.feed_boxes(), None, &phone);
        for _ in 0..100 {
            if feed.following().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(feed.following(), Some(me), "following its box");
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = feed.wait(std::time::Duration::from_millis(10));

        // What is promised, by counts and order: the box signals the change,
        // the phone syncs on the signal and only then, and has the file. The
        // clock is a backstop: a busy machine stretches every step (docs/
        // design/feed.md's second is what an idle one measures, printed here)
        let backstop = std::time::Duration::from_secs(10);
        for i in 0..5 {
            let name = format!("notes/{i}.txt");
            // bytes of its own each time: the same bytes would be found in
            // the first bundle and only the first change would upload one
            let body = format!("from the laptop, change {i}");
            // signals of the change before, still on their way
            while feed.wait(std::time::Duration::from_millis(200)).any() {}
            laptop.put(&name, body.as_bytes()).unwrap();
            // on the boxes before the timer, as the app's uploader does it
            // apart from the sync that tells (upload_loop): pieces and
            // stripe records make no signal, the index told next does
            laptop.flush().unwrap();
            let t0 = std::time::Instant::now();
            laptop.sync().unwrap();
            // as the app does (Device::sync_on_signal): the window draws what
            // a sync took in at once, before it is saved and told. No sync
            // without a signal, so a lost one leaves the file out
            let mut syncs = 0;
            let shown = loop {
                let p = feed.wait(backstop.saturating_sub(t0.elapsed()));
                assert!(p.has(commonty_feed::Topic::Files), "no signal for {name} after {syncs} syncs: {p:?}");
                let t = phone.sync_take().unwrap();
                syncs += 1;
                let readable = phone.get(&name).is_ok();
                let at = t0.elapsed();
                let r = phone.sync_finish(t).unwrap();
                if readable {
                    break at;
                }
                // a sync of the laptop writes three index names, each a
                // signal: at most a sync for each
                assert!(syncs < 3, "not on the phone after a sync for each signal: {r:?}");
            };
            eprintln!("{name}: on the phone after {syncs} sync(s), {shown:?}");
            assert_eq!(phone.get(&name).unwrap(), body.as_bytes());
        }
        // the box asked nothing of any Worker, the phone nothing on a clock
        assert_eq!(hub.followers(), 1);
        net.stop_transport(1);
    }

    // A lock racing an unlock: whichever finishes first, no transport (and
    // so no copy of the device key) is left once the lock has come
    #[test]
    fn a_lock_during_an_unlock_leaves_no_transport() {
        let secret = [5u8; 32];
        let net = Arc::new(Net::default());
        // the unlock of epoch 0 finishes after the lock that made epoch 1
        net.stop_transport(1);
        net.start_transport(&secret, &[], 0);
        assert!(net.link().is_none());
        // side by side, many times, in both orders
        for round in 0..20u64 {
            let e = 2 + round * 2;
            net.start_transport(&secret, &[], e);
            assert!(net.link().is_some());
            let n = net.clone();
            let unlock = std::thread::spawn(move || n.start_transport(&secret, &[], e));
            net.stop_transport(e + 1);
            unlock.join().unwrap();
            assert!(net.link().is_none(), "round {round}: a transport outlived the lock");
        }
        // a later unlock starts one again, and replacing closes the old
        net.start_transport(&secret, &[], 100);
        let (first, _) = net.link().unwrap();
        net.start_transport(&secret, &[], 100);
        assert!(first.transport().is_none(), "the replaced endpoint was not let go");
        net.stop_transport(101);
    }

    #[test]
    fn our_relays_go_with_every_box() {
        let key = [3u8; 32];
        let via = vec!["https://relay-home1.example".to_string()];
        let mut routes = vec![Route::Relay("https://storage.example".into())];
        with_relays(&mut routes, &key, &via);
        assert!(matches!(&routes[0], Route::Net(a) if a.relays == via && a.key == NodeKey(key)));
        let mut routes = vec![Route::Net(commonty_transport::NodeAddr {
            key: NodeKey(key),
            direct: vec!["10.0.0.2:7481".parse().unwrap()],
            relays: vec!["https://elsewhere.example".into()],
        })];
        with_relays(&mut routes, &key, &via);
        assert!(matches!(&routes[0], Route::Net(a) if a.relays == via && a.direct.len() == 1));
        let mut none = vec![Route::Relay("https://storage.example".into())];
        with_relays(&mut none, &key, &[]);
        assert_eq!(none.len(), 1);
    }

    // a storage Worker that answers each request with `body`, `n` times
    fn worker_answering(body: String, n: usize) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for _ in 0..n {
                let (mut s, _) = l.accept().unwrap();
                // the whole request read before closing: Windows resets a
                // connection closed with bytes unread, and the client then
                // sees no answer
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    req.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&req).to_lowercase();
                    let whole = text.find("\r\n\r\n").is_some_and(|end| {
                        let len = text
                            .lines()
                            .find_map(|h| h.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        req.len() >= end + 4 + len
                    });
                    if n == 0 || whole {
                        break;
                    }
                }
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                s.write_all(head.as_bytes()).unwrap();
                s.write_all(body.as_bytes()).unwrap();
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    // A device that knows no box takes the fleet's from the storage Worker,
    // as its key signed them, reached through its relay; a list signed by
    // another key adds nothing (docs/design/storage.md, Placement)
    #[test]
    fn a_device_that_knows_no_box_takes_the_fleets_as_the_worker_signed_them() {
        use commonty_storage_net::arbiter::box_message;
        use ed25519_dalek::Signer;
        let worker = SigningKey::from_bytes(&[21; 32]);
        let liar = SigningKey::from_bytes(&[22; 32]);
        let list = |by: &SigningKey| {
            let key = SigningKey::from_bytes(&[11; 32]).verifying_key().to_bytes();
            let sig = by.sign(box_message("home1", &key, 7).as_bytes());
            serde_json::json!({ "boxes": [{ "name": "home1", "key": hex::encode(key), "at": 7, "sig": hex::encode(sig.to_bytes()) }] }).to_string()
        };
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let wk = worker.verifying_key().to_bytes();
        let lying = worker_answering(list(&liar), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&lying), Some(&wk)), 0);
        assert!(c.cat.boxes.is_empty());
        let url = worker_answering(list(&worker), 2);
        let net = Net::default();
        assert_eq!(net.learn(&mut c, Some(&url), Some(&wk)), 1);
        let b = &c.cat.boxes[0];
        assert_eq!(b.name, "home1");
        assert_eq!(parse_spec(&b.path).unwrap().1, vec![Route::Relay(url.clone())]);
        // known now: not asked again within the hour, and kept across a restart
        assert_eq!(net.learn(&mut c, Some(&url), Some(&wk)), 0);
        assert_eq!(Net::default().learn(&mut c, Some(&url), Some(&wk)), 0);
        // without the Worker's key, nothing is asked
        let (mut d, _) = Client::init(&tmp.path().join("e"), "e").unwrap();
        assert_eq!(Net::default().learn(&mut d, Some(&url), None), 0);
        assert!(d.cat.boxes.is_empty());
    }

    // A box first known through the relay that later names its own
    // addresses in its reach record: a device takes them, first, and keeps
    // the relay after. The Worker's list never carries them, whatever it says.
    #[test]
    fn a_known_box_takes_the_addresses_it_names_later() {
        use commonty_storage_net::arbiter::{addrs_message, box_message};
        use commonty_storage_net::reach::{Book, Record};
        use ed25519_dalek::Signer;
        let worker = SigningKey::from_bytes(&[21; 32]);
        let boxk = SigningKey::from_bytes(&[11; 32]);
        let key = boxk.verifying_key().to_bytes();
        let signed_at = std::cell::Cell::new(commonty_storage_net::wire::now());
        // the Worker's list (its addresses, if it carried any, ignored); the
        // box's own record as the book holds it for that Worker's fleet
        let list = |addrs: &[&str]| {
            let sig = worker.sign(box_message("home1", &key, 7).as_bytes());
            let addrs: Vec<String> = addrs.iter().map(|a| a.to_string()).collect();
            let at = signed_at.get() + 1;
            signed_at.set(at);
            let asig = boxk.sign(addrs_message(&key, at, &addrs).as_bytes());
            serde_json::json!({ "boxes": [{ "name": "home1", "key": hex::encode(key), "at": 7, "sig": hex::encode(sig.to_bytes()),
                "addrs": addrs.clone(), "addrs_at": at, "addrs_sig": hex::encode(asig.to_bytes()) }] }).to_string()
        };
        let worker_answering = |text: String, n: usize| {
            let url = worker_answering(text.clone(), n);
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            let e = &v["boxes"][0];
            let addrs: Vec<String> = serde_json::from_value(e["addrs"].clone()).unwrap();
            if !addrs.is_empty() {
                let sig: [u8; 64] = hex::decode(e["addrs_sig"].as_str().unwrap()).unwrap().try_into().unwrap();
                let mut book = Book::default();
                book.take(Record { key, addrs, addrs_at: e["addrs_at"].as_u64().unwrap(), addrs_sig: Some(sig), relay: None, room: None });
                BOOK.lock().unwrap().insert(url.clone(), book);
            }
            url
        };
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let wk = worker.verifying_key().to_bytes();
        let url = worker_answering(list(&[]), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&url), Some(&wk)), 1);
        assert_eq!(parse_spec(&c.cat.boxes[0].path).unwrap().1, vec![Route::Relay(url.clone())]);
        let again = worker_answering(list(&["http://192.168.1.21:7480"]), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&again), Some(&wk)), 0);
        assert_eq!(
            parse_spec(&c.cat.boxes[0].path).unwrap().1,
            vec![Route::Direct("http://192.168.1.21:7480".into()), Route::Relay(url.clone())]
        );
        // kept before boxes named their transport addresses (a device signed
        // up before 2026-12-09): it never followed a box on the transport, so
        // the feed brought no network records and `computer ssh` found no
        // network. The list's transport addresses are taken, and followed
        let with_udp = |udp: &str| worker_answering(list(&["http://192.168.1.21:7480", udp]), 1);
        assert!(feed_addr(&parse_spec(&c.cat.boxes[0].path).unwrap().1, &key, &[]).is_none());
        assert_eq!(Net::default().learn(&mut c, Some(&with_udp("udp://192.168.1.21:7481")), Some(&wk)), 0);
        let (_, routes) = parse_spec(&c.cat.boxes[0].path).unwrap();
        let followed = feed_addr(&routes, &key, &[]).expect("followed on the transport");
        assert_eq!(followed.direct, vec!["192.168.1.21:7481".parse().unwrap()]);
        assert_eq!(routes[1..], [Route::Direct("http://192.168.1.21:7480".into()), Route::Relay(url.clone())]);
        // and as the box names them now, not as first kept
        assert_eq!(Net::default().learn(&mut c, Some(&with_udp("udp://192.168.1.99:7481")), Some(&wk)), 0);
        let (_, routes) = parse_spec(&c.cat.boxes[0].path).unwrap();
        assert_eq!(feed_addr(&routes, &key, &[]).unwrap().direct, vec!["192.168.1.99:7481".parse().unwrap()]);
        assert_eq!(c.cat.boxes.len(), 1);
    }

    #[test]
    fn only_network_boxes_whose_place_is_their_key_are_connected() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let key = [5u8; 32];
        let good = spec(&key, &[Route::Direct("http://127.0.0.1:9".into())]);
        add(&mut c, &good);
        c.cat.boxes.push(BoxRec {
            place: 1,
            path: good.replace("05", "06"),
            region: "r".into(),
            home: "h".into(),
            name: "liar".into(),
        });
        c.cat.boxes.push(BoxRec {
            place: 2,
            path: tmp.path().join("plain").to_string_lossy().into_owned(),
            region: "r".into(),
            home: "h".into(),
            name: "dir".into(),
        });
        assert_eq!(Net::default().connect(&mut c), 1);
        assert!(c.store(place_id(&key)).is_some());
        assert!(c.store(1).is_none());
    }
}

#[cfg(test)]
mod reach_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // a box that answers as told, counting the calls that reach it
    struct Fake {
        calls: AtomicUsize,
        fail: Mutex<Option<io::ErrorKind>>,
    }

    impl Fake {
        fn answer(&self) -> io::Result<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match *self.fail.lock().unwrap() {
                Some(k) => Err(io::Error::new(k, "no")),
                None => Ok(()),
            }
        }
    }

    impl PieceStore for Fake {
        fn put(&self, _: &str, _: &[u8]) -> io::Result<()> {
            self.answer()
        }
        fn get(&self, _: &str) -> io::Result<Vec<u8>> {
            self.answer().map(|_| vec![])
        }
        fn get_range(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> {
            self.answer().map(|_| vec![])
        }
        fn exists(&self, _: &str) -> io::Result<bool> {
            self.answer().map(|_| true)
        }
        fn delete(&self, _: &str) -> io::Result<()> {
            self.answer()
        }
        fn list(&self, _: &str) -> io::Result<Vec<String>> {
            self.answer().map(|_| vec![])
        }
        fn free(&self) -> io::Result<u64> {
            self.answer().map(|_| 1)
        }
        fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
            commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
        }
        fn space(&self) -> io::Result<(u64, u64)> {
            self.free().map(|f| (f, 0))
        }
        fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
            Ok(vec![])
        }
        fn takes_checkpoints(&self) -> io::Result<bool> {
            Ok(true)
        }
        commonty_storage::no_retention!();
    }

    fn fake(fail: Option<io::ErrorKind>) -> (Arc<Fake>, Reach) {
        let f = Arc::new(Fake {
            calls: AtomicUsize::new(0),
            fail: Mutex::new(fail),
        });
        (f.clone(), Reach::new(f))
    }

    /// Waits up to 10 s for what another thread is about to do
    #[cfg(unix)]
    fn until(what: &str, f: impl Fn() -> bool) {
        let began = Instant::now();
        while !f() {
            assert!(began.elapsed() < Duration::from_secs(10), "never: {what}");
            std::thread::yield_now();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_call_under_way_is_left_for_who_waits_and_a_write_after_it_waits_for_its_end() {
        let slow = Arc::new(crate::testing::Slow::default());
        let (r, g) = (Arc::new(Reach::new(slow.clone())), Arc::new(Giving::default()));
        slow.hold();
        let left = {
            let (r, g) = (r.clone(), g.clone());
            std::thread::spawn(move || g.within(|| (r.put("index/1", b"old"), r.get("index/1"), r.put("index/1", b"again"))))
        };
        until("the put is on its way", || slow.waiting() == 1);
        g.wait_begins();
        let (put, get, again) = left.join().unwrap();
        for e in [put.unwrap_err(), get.unwrap_err(), again.unwrap_err()] {
            assert!(commonty_storage::boxes::not_asked(&e), "{e}");
        }
        assert!(!r.is_away(), "nothing said of the box");
        g.wait_ends();
        // nobody waits now, but the old write is still on its way: every
        // other waits for its end, the sync's until somebody waits
        let again = {
            let (r, g) = (r.clone(), g.clone());
            std::thread::spawn(move || g.within(|| r.put("index/1", b"new")))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!again.is_finished());
        g.wait_begins();
        assert!(commonty_storage::boxes::not_asked(&again.join().unwrap().unwrap_err()));
        g.wait_ends();
        let newer = {
            let r = r.clone();
            std::thread::spawn(move || r.put("index/1", b"newest"))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!newer.is_finished() && slow.waiting() == 1, "a newer write overtook the one left");
        slow.release();
        newer.join().unwrap().unwrap();
        assert_eq!(r.get("index/1").unwrap(), b"newest");
        assert!(g.gave_way() && !g.gave_way());
    }

    #[cfg(unix)]
    #[test]
    fn after_five_passes_that_gave_way_a_short_call_is_let_end() {
        let slow = Arc::new(crate::testing::Slow::default());
        let (r, g) = (Reach::new(slow), Arc::new(Giving::default()));
        for _ in 0..ROW {
            g.wait_begins();
            assert!(g.within(|| r.free()).is_err());
            g.wait_ends();
            assert!(g.gave_way());
        }
        g.wait_begins();
        assert!(g.within(|| r.free()).is_ok(), "never gets anywhere");
        std::thread::sleep(HURRIED);
        assert!(g.within(|| r.free()).is_err(), "kept somebody longer");
    }

    #[test]
    fn a_box_that_does_not_answer_is_left_alone_until_reset() {
        let (f, r) = fake(Some(io::ErrorKind::TimedOut));
        assert!(r.get("a").is_err());
        assert!(r.is_away());
        for _ in 0..10 {
            assert!(r.put("a", b"x").is_err());
            assert!(r.list("index/").is_err());
        }
        assert_eq!(f.calls.load(Ordering::SeqCst), 1, "away: no more tries");
        // back on a new network
        *f.fail.lock().unwrap() = None;
        r.reset();
        assert!(r.get("a").is_ok());
        assert!(!r.is_away());
    }

    // the kind the page says "No connection" for (away.rs)
    #[test]
    fn only_a_box_that_does_not_answer_is_no_connection() {
        let none = |e: io::Error| crate::away::is(&e.to_string());
        for kind in [io::ErrorKind::TimedOut, io::ErrorKind::ConnectionRefused, io::ErrorKind::HostUnreachable] {
            let (_, r) = fake(Some(kind));
            assert!(none(r.get("a").unwrap_err()), "{kind:?}");
            assert!(none(r.get("a").unwrap_err()) && none(r.put("a", b"x").unwrap_err()), "away: {kind:?}");
        }
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::PermissionDenied, io::ErrorKind::WouldBlock] {
            assert!(!none(fake(Some(kind)).1.get("a").unwrap_err()), "{kind:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_box_at_work_on_a_sync_is_not_no_connection() {
        let none = |e: io::Error| crate::away::is(&e.to_string());
        let slow = Arc::new(crate::testing::Slow::default());
        let r = Arc::new(Reach::new(slow.clone()));
        slow.hold();
        // nothing else under way: a person's question it does not answer
        promptly(|| {
            assert!(none(r.free().unwrap_err()));
            assert!(none(r.free().unwrap_err()), "nor the next");
        });
        // a sync's write is under way
        let sync = {
            let r = r.clone();
            std::thread::spawn(move || r.put("index/1", b"x"))
        };
        until("the sync's write is on its way", || slow.waiting() == 2);
        promptly(|| {
            assert!(!none(r.free().unwrap_err()));
            assert!(!none(r.free().unwrap_err()), "nor the next");
        });
        slow.release();
        sync.join().unwrap().unwrap();
        assert!(promptly(|| r.free()).is_ok());
    }

    #[test]
    fn an_answer_saying_no_is_not_away() {
        let (f, r) = fake(Some(io::ErrorKind::NotFound));
        assert!(r.get("a").is_err());
        assert!(r.get("a").is_err());
        assert!(!r.is_away());
        assert_eq!(f.calls.load(Ordering::SeqCst), 2);
        // a probe that fails at all counts
        assert!(!r.probe());
        assert!(r.is_away());
    }
}
