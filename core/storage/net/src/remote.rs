use crate::server::spot_answer;
use crate::wire::{hex, names_of, now, request_id, Answer, Key, Op, Request, Status, MOST_FRAME};
use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Ranker;
use commonty_storage::keys::KeySigner;
use commonty_storage::{piece, spot};
use std::collections::HashMap;
use std::io;
use crate::relay_budget::{RelayBudget, Urgency};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// the largest blob a box can hold for anyone: a piece of the largest bundle
// with k = 1, with room to spare, or a sealed index
pub const MOST_BLOB: u64 = 256 << 20;

fn hostile(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

// the whole size of a piece from its header's fixed part
fn blob_size(fixed: &[u8]) -> io::Result<u64> {
    let len = piece::announced_len(fixed).map_err(|_| hostile("not a piece header"))?;
    if len > MOST_BLOB {
        return Err(hostile("a piece larger than any bundle"));
    }
    Ok(piece::header_size_for(len) as u64 + len)
}

// reads are asked for in parts no larger than this: a part is one message
// through the relay
pub const PART: u64 = 8 << 20;
// a piece's first part: a piece of 8 MiB, half of a full bundle, comes with
// its header in one message. A box of 0.46 answers up to 15 MiB at once
pub const PIECE_PART: u64 = 10 << 20;

// How to reach a box: on the transport (direct, or through a box's relay),
// straight on a network both share (Noise), or through the Cloudflare relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Net(commonty_transport::NodeAddr),
    Direct(String),
    Relay(String),
}

impl Route {
    fn url(&self, key: &Key) -> String {
        match self {
            Route::Direct(base) => format!("{}/v1", base.trim_end_matches('/')),
            Route::Relay(base) => format!("{}/relay/send/{}", base.trim_end_matches('/'), hex(key)),
            Route::Net(a) => format!("net:{}", a.key),
        }
    }
}

// How far each box is, as round trips measured on small requests: what the
// client's Ranker reads, so reads go to the nearest pieces first. A box not
// yet measured counts as near on a shared network, far through the relay.
pub const NEAR_US: u64 = 1_000;
pub const RELAY_US: u64 = 50_000;
/// What a box that did not answer counts as: behind any box that answers
pub const FAILED_US: u64 = 60_000_000;

#[derive(Default)]
pub struct Latency {
    by_place: Mutex<HashMap<u64, u64>>,
}

impl Latency {
    pub fn note(&self, place: u64, micros: u64) {
        let mut m = self.by_place.lock().unwrap_or_else(|e| e.into_inner());
        // a moving average, an eighth of each new round trip; a box back
        // after failing starts again from this answer
        let e = m.entry(place).or_insert(micros);
        if *e >= FAILED_US {
            *e = micros;
        }
        *e = (*e * 7 + micros) / 8;
    }

    /// A box that did not answer: counted as far as a box can be for its
    /// next reads, and back to its measured distance once it answers (an
    /// answer replaces the penalty rather than averaging with it)
    pub fn note_failed(&self, place: u64) {
        self.by_place.lock().unwrap_or_else(|e| e.into_inner()).insert(place, FAILED_US);
    }

    pub fn get(&self, place: u64) -> Option<u64> {
        self.by_place
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&place)
            .copied()
    }
}

// the client's nearest-first order, from what the remote stores measured
#[derive(Default)]
pub struct Nearest {
    pub latency: Arc<Latency>,
    // what a place counts as before it is measured
    guess: Mutex<HashMap<u64, u64>>,
}

impl Nearest {
    // a box to rank: its round trips are measured from now on
    pub fn track(&self, place: u64, store: RemoteStore) -> RemoteStore {
        self.guess
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(place, store.guess());
        store.measured(place, self.latency.clone())
    }
}

impl Ranker for Nearest {
    fn distance(&self, place: u64) -> u64 {
        self.latency.get(place).unwrap_or_else(|| {
            self.guess
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&place)
                .copied()
                .unwrap_or(0)
        })
    }
}

// A box somewhere else, as a PieceStore: every call one signed request, and
// every answer checked to be that box's, to that request.
/// How long a caller keeps asking a busy box before giving up on this route.
const BUSY_RETRY: Duration = Duration::from_secs(60);

// What a refusal's two times say of this computer's clock: off by so much
// when no request signed about then was accepted
#[derive(Default)]
struct Clock {
    accepted: u64,
    off: Option<i64>,
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock { accepted: 0, off: None });

/// Seconds the right time is ahead of this computer's, while boxes and the
/// relay refuse what it signs for that
pub fn clock_off() -> Option<i64> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner()).off()
}

impl Clock {
    // `why`: "stale request: signed S, the box's (or relay's) clock T"
    fn refused(&mut self, why: &str) {
        let Some(rest) = why.strip_prefix("stale request: signed ") else { return };
        let number = |s: &str| s.trim().parse::<u64>().ok();
        let Some((signed, theirs)) = rest.split_once(", ") else { return };
        let (Some(signed), Some(theirs)) = (number(signed), theirs.rsplit(' ').next().and_then(number)) else { return };
        if signed.abs_diff(theirs) > crate::server::SKEW && signed.abs_diff(self.accepted) > crate::server::SKEW {
            self.off = Some(theirs as i64 - signed as i64);
        }
    }

    fn accepted(&mut self, signed: u64) {
        self.accepted = signed;
        self.off = None;
    }

    fn off(&self) -> Option<i64> {
        self.off
    }
}

pub struct RemoteStore {
    pub key: Key,
    signer: Arc<dyn KeySigner>,
    routes: Vec<Route>,
    preferred: AtomicUsize,
    agent: ureq::Agent,
    latency: Option<(u64, Arc<Latency>)>,
    // a Noise connection per direct route, kept while it works
    dials: Arc<crate::dials::Dials>,
    // which of the box's disks this asks (0: the box's own place)
    disk: u64,
    // the transport, for Net routes
    link: Option<Arc<crate::link::Link>>,
    // the Cloudflare relay's budget this store counts against (this
    // process's for a relay over https unless one is given: one over plain
    // http is a stand-in of ours, a test's or a local Worker, which bills
    // nobody), and how urgent its requests are (relay_budget.rs)
    budget: Option<Arc<RelayBudget>>,
    urgency: Urgency,
    clock: &'static Mutex<Clock>,
    // when the routes before a preferred relay were last tried again
    probed: AtomicU64,
    // when the last of the routes but the relay failed to answer
    unreached: AtomicU64,
    // how long this box is left alone through the relay after the relay
    // refused or failed for it alone (its mailbox spent, not connected)
    box_backoff: crate::backoff::Backoff,
    // when its holds were last cleared on a guess (ask_again_hourly)
    guessed: AtomicU64,
    // kept of a box's room: its last answer, and when (room, keeping_room)
    keeps_room: bool,
    room: Mutex<Option<(std::time::Instant, Vec<u8>)>>,
}

// a relay preferred since the last answer: the routes before it are tried
// again this often, so a box found directly again leaves the relay
pub const PROBE_EVERY: u64 = 60;
// A box that did not answer on any route but the relay is asked there alone
// for this long, by another box's repair: each try of the others takes 23 s,
// also for a frame the relay's budget then holds back, and a round asks for
// every stripe. The next round tries them again
const UNREACHED_FOR: u64 = 300;
// A sync asks each box for its room several times, each a request of the few
// the relay has: one answer stands so long there, while the box answers
const ROOM_FOR: Duration = Duration::from_secs(120);
// past every route's own limit for a connection (link::DIAL)
const LONGEST_DIAL: Duration = Duration::from_secs(12);

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

impl RemoteStore {
    /// A page of the users log as the box holds it (server::USERS_LOG),
    /// from record `from`: the users Worker's page, as JSON
    pub fn users_log(&self, from: u64) -> io::Result<Vec<u8>> {
        self.ok(Op::Get, crate::server::USERS_LOG, from, 0, vec![])
    }

    pub fn new(key: Key, signer: Arc<dyn KeySigner>, routes: Vec<Route>) -> RemoteStore {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(180)))
            .timeout_connect(Some(Duration::from_secs(3)))
            .build()
            .into();
        RemoteStore {
            key,
            signer,
            routes,
            preferred: AtomicUsize::new(0),
            agent,
            latency: None,
            dials: Arc::default(),
            disk: 0,
            link: None,
            budget: None,
            urgency: crate::relay_budget::default_urgency(),
            clock: &CLOCK,
            probed: AtomicU64::new(0),
            unreached: AtomicU64::new(0),
            box_backoff: crate::backoff::Backoff::new(),
            guessed: AtomicU64::new(0),
            keeps_room: false,
            room: Mutex::new(None),
        }
    }

    // counted against `budget` instead of this process's
    pub fn with_budget(mut self, budget: Arc<RelayBudget>) -> RemoteStore {
        self.budget = Some(budget);
        self
    }

    // how urgent its relay requests are (relay_budget::Urgency)
    pub fn urgency(mut self, urgency: Urgency) -> RemoteStore {
        self.urgency = urgency;
        self
    }

    // for a person's device: one answer of the box's room stands for ROOM_FOR
    // through the relay. Never for a box, which tells from it whether another
    // one is away
    pub fn keeping_room(mut self) -> RemoteStore {
        self.keeps_room = true;
        self
    }

    // the same box, asking one of its other disks
    pub fn on_disk(mut self, disk: u64) -> RemoteStore {
        self.disk = disk;
        self
    }

    // Net routes go over this transport; without one they are skipped
    pub fn with_link(mut self, link: Arc<crate::link::Link>) -> RemoteStore {
        self.link = Some(link);
        self
    }

    // round trips are noted under `place`
    pub fn measured(mut self, place: u64, latency: Arc<Latency>) -> RemoteStore {
        self.latency = Some((place, latency));
        self
    }

    // before any measurement: near if the first route is direct
    pub fn guess(&self) -> u64 {
        match self.routes.first() {
            Some(Route::Direct(_)) => NEAR_US,
            Some(Route::Net(a)) if !a.direct.is_empty() => NEAR_US,
            _ => RELAY_US,
        }
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    // the route the last answer came by
    pub fn route_used(&self) -> Option<&Route> {
        self.routes.get(self.preferred.load(Ordering::Relaxed))
    }

    fn send(&self, at: usize, frame: &[u8]) -> io::Result<Vec<u8>> {
        let route = &self.routes[at];
        let url = match route {
            Route::Direct(url) => url,
            Route::Relay(_) => return self.send_relay(route, frame),
            Route::Net(to) => {
                return match &self.link {
                    Some(l) => l.exchange(to, frame),
                    None => Err(io::Error::new(io::ErrorKind::NotConnected, "no transport")),
                }
            }
        };
        let kept = self.dials.take(at);
        // a kept connection may have been closed: then one new try
        let (mut c, fresh) = match kept {
            Some(c) => (c, false),
            None => (crate::noise::Client::connect(url, &self.key)?, true),
        };
        let answer = match c.exchange(frame) {
            Err(_) if !fresh => {
                c = crate::noise::Client::connect(url, &self.key)?;
                c.exchange(frame)?
            }
            r => r?,
        };
        self.dials.keep(at, c);
        Ok(answer)
    }

    fn ready(&self, at: usize) -> bool {
        self.dials.ready(at, &self.routes[at], self.link.as_ref())
    }

    // The routes a device's request takes: those with a connection open now
    // (a moment is waited for the first, when nothing better is known), the
    // relay, and how many that is; then the rest, for when the relay fails
    fn quickly(&self, direct: &[usize], relays: &[usize]) -> (Vec<usize>, usize) {
        let first = self.preferred.load(Ordering::Relaxed);
        let by_relay = relays.contains(&first);
        let any = || direct.iter().any(|at| self.ready(*at));
        let t = now();
        let due = t.saturating_sub(self.probed.load(Ordering::Relaxed)) >= PROBE_EVERY;
        if !any() && (due || !by_relay) {
            self.probed.store(t, Ordering::Relaxed);
            for at in direct {
                self.dials.start(*at, &self.routes[*at], self.key, self.link.clone());
            }
            if !by_relay {
                self.dials.wait(crate::dials::GRACE, any);
            }
        }
        let (mut order, rest): (Vec<usize>, Vec<usize>) = direct.iter().partition(|at| self.ready(**at));
        order.extend(relays);
        let quick = order.len();
        order.extend(rest);
        (order, quick)
    }

    fn budget_for(&self, url: &str) -> Option<Arc<RelayBudget>> {
        match &self.budget {
            Some(b) => Some(b.clone()),
            None if crate::relay_budget::counted(url) => Some(crate::relay_budget::global()),
            None => None,
        }
    }

    // A frame's turn at the Cloudflare relay, within the budget; a refusal is
    // WouldBlock, nothing sent and the box not asked. It may wait minutes for
    // its turn (relay_budget::wait_out), so a frame is signed only after it:
    // a box refuses one signed two minutes ago
    fn turn(&self, at: usize) -> io::Result<()> {
        let Some(route @ Route::Relay(_)) = self.routes.get(at) else { return Ok(()) };
        let Some(b) = self.budget_for(&route.url(&self.key)) else { return Ok(()) };
        // this box's own pause is waited out as the budget's minute is
        while let Some(wait) = self.box_backoff.waiting(now())
            .or_else(|| b.take(crate::relay_budget::effective(self.urgency), now()).err())
        {
            if !crate::relay_budget::wait_out(wait) {
                return Err(crate::relay_budget::refusal(wait));
            }
        }
        Ok(())
    }

    // `req` at its turn on route `at`: the id it went under, when, the answer
    fn sign_and_send(&self, at: usize, req: &mut Request, time: Option<u64>) -> io::Result<([u8; 32], Instant, Vec<u8>)> {
        loop {
            self.turn(at)?;
            let frame = req.seal(self.signer.as_ref(), time.map_or_else(now, |t| t.max(now()))).map_err(other)?;
            let id = request_id(&frame).map_err(other)?;
            let sent = Instant::now();
            match self.send(at, &frame) {
                // refused by the Worker, not taken: its next turn, or none
                Err(e) if matches!(self.routes[at], Route::Relay(_)) && commonty_storage::boxes::not_asked(&e) => {}
                r => return Ok((id, sent, r?)),
            }
        }
    }

    // Through the Cloudflare relay, a frame whose turn it is; a refusal or
    // failure from the Worker stops the relay a while. A refusal is
    // WouldBlock: the box was not asked
    fn send_relay(&self, route: &Route, frame: &[u8]) -> io::Result<Vec<u8>> {
        let url = route.url(&self.key);
        let budget = self.budget_for(&url);
        let urgency = crate::relay_budget::effective(self.urgency);
        let mut resp = self
            .agent
            .post(&url)
            .header("content-type", "application/octet-stream")
            .header(crate::relay_budget::URGENT_HEADER, if urgency == Urgency::Urgent { "1" } else { "0" })
            .send(frame)
            .map_err(other)?;
        let status = resp.status().as_u16();
        // Who the refusal is about. This box alone (its mailbox spent for
        // everyone or for this node, or the box not connected or not
        // answering): only this store waits. This node (its own caps at the
        // Worker, or the fleet quiet) or the Worker failing: every relay
        // request of the process waits. Either wait is the Retry-After at
        // most backoff::CAP (half an hour), however long it says.
        if let Some(b) = &budget {
            b.heard(resp.headers().get(crate::relay_budget::HEADER).and_then(|v| v.to_str().ok()), now());
            let one_box = resp.headers().get(crate::relay_budget::SPENT_HEADER).is_some() || status == 502 || status == 504;
            if one_box {
                let wait = self.box_backoff.failed(now(), crate::backoff::retry_after(&resp));
                b.answered();
                if status == 429 {
                    return Err(crate::relay_budget::refusal(wait));
                }
            } else if crate::backoff::backs_off(status) {
                let wait = b.refused(now(), crate::backoff::retry_after(&resp));
                if status == 429 {
                    return Err(crate::relay_budget::refusal(wait));
                }
            } else {
                b.answered();
                self.box_backoff.ok();
            }
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(MOST_FRAME as u64 + 4096)
            .read_to_vec()
            .map_err(other)?;
        if status != 200 {
            self.clock.lock().unwrap_or_else(|e| e.into_inner()).refused(&String::from_utf8_lossy(&body));
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                format!(
                    "{route:?}: HTTP {status}: {}",
                    String::from_utf8_lossy(&body)
                ),
            ));
        }
        Ok(body)
    }

    // the preferred route first, then the others; an answer that is not the
    // box's own counts as no answer
    pub fn call(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Answer> {
        let ans = self.call_signed(op, name, a, b, body);
        self.forget_room(&ans);
        ans
    }

    // a box that did not answer may be gone, and one that refused may be full
    fn forget_room(&self, ans: &io::Result<Answer>) {
        if !matches!(ans, Ok(Answer { status: Status::Ok | Status::NotFound, .. })) {
            *self.room.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    // its free bytes, its total and what it can do, in words of eight bytes
    fn room(&self) -> io::Result<Vec<u8>> {
        let relayed = self.keeps_room && matches!(self.routes.get(self.preferred.load(Ordering::Relaxed)), Some(Route::Relay(_)));
        let kept = self.room.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((_, b)) = kept.filter(|(at, _)| relayed && at.elapsed() < ROOM_FOR) {
            return Ok(b);
        }
        let b = self.ok(Op::Free, "", 0, 0, vec![])?;
        *self.room.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), b.clone()));
        Ok(b)
    }

    fn call_signed(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Answer> {
        let mut req = Request::new(op, name, a, b, self.key, body);
        req.disk = self.disk;
        let ans = self.call_at(&mut req, None)?;
        // a box takes nothing signed in or before the second it started, and
        // says that second: a reader whose clock is behind the box's (within
        // SKEW: anything more is refused anyway) signs again just after it.
        // A box from before it said the second gets one try a second later.
        if ans.status != Status::Stale {
            return Ok(ans);
        }
        match started_from(&ans.body) {
            Some(started) if started < now().saturating_add(crate::server::SKEW) => {
                self.call_at(&mut req, Some(now().max(started + 1)))
            }
            Some(_) => Ok(ans),
            // (this box's own refusals: a clock too far off, a nonce again)
            None if ans.body != b"repeated request" && !ans.body.starts_with(b"stale request:") => {
                std::thread::sleep(Duration::from_millis(1100));
                self.call_at(&mut req, None)
            }
            None => Ok(ans),
        }
    }

    fn call_at(&self, req: &mut Request, time: Option<u64>) -> io::Result<Answer> {
        if req.body.len() > MOST_FRAME - 4096 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too large to send",
            ));
        }
        let small = req.body.len() < 64 * 1024;
        let (relays, direct): (Vec<usize>, Vec<usize>) = (0..self.routes.len()).partition(|at| matches!(self.routes[*at], Route::Relay(_)));
        let device = self.urgency == Urgency::Urgent && !relays.is_empty() && !direct.is_empty();
        let mut first = self.preferred.load(Ordering::Relaxed);
        // a preferred relay: the routes before it again now and then
        if !device && first > 0 && matches!(self.routes.get(first), Some(Route::Relay(_))) {
            let t = now();
            if t.saturating_sub(self.probed.load(Ordering::Relaxed)) >= PROBE_EVERY {
                self.probed.store(t, Ordering::Relaxed);
                first = 0;
            }
        }
        let mut last = io::Error::new(io::ErrorKind::NotConnected, "no route to the box");
        // the relay held back by its budget: the box was not asked, which
        // says nothing of it, whatever the other routes said
        let mut held = None;
        let relayed = |at: usize| matches!(self.routes[at], Route::Relay(_));
        let mut others = (0..self.routes.len()).filter(|at| !relayed(*at)).count();
        let relay_only = crate::relay_budget::effective(self.urgency) == Urgency::Background
            && others < self.routes.len()
            && now().saturating_sub(self.unreached.load(Ordering::Relaxed)) < UNREACHED_FOR;
        let began = Instant::now();
        let (order, quick) = match device && !relay_only {
            true => self.quickly(&direct, &relays),
            false => ((0..self.routes.len()).map(|i| (first + i) % self.routes.len()).collect(), self.routes.len()),
        };
        for (i, at) in order.into_iter().enumerate() {
            if relay_only && !relayed(at) {
                continue;
            }
            // the relay did not do it: what has no connection is waited for
            if i >= quick && !self.ready(at) {
                if !self.dials.in_vain(at, began, Duration::from_secs(PROBE_EVERY)) {
                    self.dials.start(at, &self.routes[at], self.key, self.link.clone());
                    self.dials.wait(LONGEST_DIAL, || self.ready(at));
                }
                if !self.ready(at) {
                    last = self.dials.error(at);
                    others -= 1;
                    if others == 0 {
                        self.unreached.store(now(), Ordering::Relaxed);
                    }
                    continue;
                }
            }
            let started = Instant::now();
            let mut sent = self.sign_and_send(at, req, time);
            // A busy box has not taken the request: wait and ask it again,
            // doubling the pause, for at most BUSY_RETRY. It is never an answer
            // and never a missing piece.
            let mut pause = Duration::from_millis(50);
            let busy = |s: &io::Result<([u8; 32], Instant, Vec<u8>)>| s.as_ref().is_ok_and(|(_, _, b)| b == crate::wire::BUSY);
            while busy(&sent) && started.elapsed() < BUSY_RETRY {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_secs(2));
                sent = self.sign_and_send(at, req, time);
            }
            if busy(&sent) {
                last = io::Error::new(io::ErrorKind::WouldBlock, "the box stayed busy");
                continue;
            }
            match sent {
                Ok((id, went, bytes)) => match Answer::open(&bytes, &self.key, &id) {
                    Ok(a) => {
                        self.preferred.store(at, Ordering::Relaxed);
                        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
                        match a.status {
                            Status::Stale => clock.refused(&String::from_utf8_lossy(&a.body)),
                            _ => clock.accepted(req.time),
                        }
                        drop(clock);
                        // only small exchanges say how far the box is
                        if let (true, true, Some((place, l))) =
                            (small, a.body.len() < 64 * 1024, &self.latency)
                        {
                            l.note(*place, went.elapsed().as_micros() as u64);
                        }
                        return Ok(a);
                    }
                    // a call the box does not know (one added since its
                    // release) it cannot read, so it answers "bad" to no
                    // request at all. Signed by the box; replayed, it denies
                    // no more than dropping the answer would
                    Err(e) => match Answer::open(&bytes, &self.key, &[0; 32]) {
                        Ok(a) if a.status == Status::Bad => {
                            return Err(io::Error::new(io::ErrorKind::Unsupported, String::from_utf8_lossy(&a.body).into_owned()))
                        }
                        _ => last = io::Error::new(io::ErrorKind::InvalidData, e.to_string()),
                    },
                },
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => held = Some(e),
                Err(e) => {
                    if !relayed(at) {
                        others -= 1;
                        if others == 0 {
                            self.unreached.store(now(), Ordering::Relaxed);
                        }
                    }
                    last = e;
                }
            }
        }
        // no route answered: the box goes behind the others for reads
        // until it answers again (docs/design/storage.md, Reading on the
        // device, rule 3); one the relay's budget held back was not asked,
        // and keeps its place
        if held.is_none() {
            if let Some((place, l)) = &self.latency {
                l.note_failed(*place);
            }
        }
        Err(held.unwrap_or(last))
    }

    fn ok(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Vec<u8>> {
        let ans = self.call(op, name, a, b, body)?;
        match ans.status {
            Status::Ok => Ok(ans.body),
            _ => Err(answered(name, ans)),
        }
    }

    // one part of a blob: never more than asked for
    fn part(&self, name: &str, offset: u64, want: u64) -> io::Result<Vec<u8>> {
        let part = self.ok(Op::Range, name, offset, want, vec![])?;
        if part.len() as u64 > want {
            return Err(hostile("the box sent more than was asked for"));
        }
        Ok(part)
    }

    // the box's name, when its TPM vouched, and its TPM key's signature
    pub fn binding(&self) -> io::Result<(String, u64, String)> {
        let body = self.ok(Op::Binding, "", 0, 0, vec![])?;
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "bad binding");
        let text = String::from_utf8(body).map_err(|_| bad())?;
        let mut parts = text.splitn(3, '\n');
        let name = parts.next().ok_or_else(bad)?;
        let at = parts.next().and_then(|a| a.parse().ok()).ok_or_else(bad)?;
        let sig = parts.next().ok_or_else(bad)?;
        Ok((name.to_string(), at, sig.to_string()))
    }

    // a spot check of one block of one piece, as the box answers it
    pub fn spot(&self, stripe: &str, piece: u32, leaf: u64) -> io::Result<spot::Answer> {
        let body = self.ok(Op::Spot, stripe, piece as u64, leaf, vec![])?;
        spot_answer(&body)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad spot answer"))
    }
}

// what a box's answer other than "done" means to the caller (the box's own
// signed answer: Answer::open checked it)
fn answered(name: &str, ans: Answer) -> io::Error {
    let why = || String::from_utf8_lossy(&ans.body).into_owned();
    match ans.status {
        Status::NotFound => commonty_storage::boxes::absent(name),
        Status::Refused => io::Error::new(io::ErrorKind::PermissionDenied, why()),
        Status::Bad => io::Error::new(io::ErrorKind::InvalidInput, why()),
        Status::Stale => io::Error::new(io::ErrorKind::TimedOut, why()),
        Status::Ok | Status::Failed => io::Error::other(why()),
    }
}

impl RemoteStore {
    // one thing a box says it can do, in the third word of its free-space answer
    fn can(&self, feature: u64) -> io::Result<bool> {
        let b = self.room()?;
        Ok(b.get(16..24).and_then(|w| w.try_into().ok()).map(u64::from_le_bytes).is_some_and(|f| f & feature != 0))
    }
}

impl PieceStore for RemoteStore {
    fn ask_again(&self) {
        self.unreached.store(0, Ordering::Relaxed);
        self.probed.store(0, Ordering::Relaxed);
        self.dials.forget();
        self.box_backoff.ok();
    }

    fn ask_again_hourly(&self) {
        let (t, last) = (now(), self.guessed.load(Ordering::Relaxed));
        if t.saturating_sub(last) >= 3600 && self.guessed.compare_exchange(last, t, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            self.ask_again();
        }
    }

    fn protection_receipt(&self,namespace:&str)->io::Result<Vec<u8>>{self.ok(Op::ProtectionReceipt,&format!("{namespace}recovery/policy"),0,0,vec![])}
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8;32]> {
        self.ok(Op::SharedChallenge, &format!("{namespace}recovery/challenge"), 0, 0, vec![])?.try_into().map_err(|_|hostile("invalid shared retention challenge"))
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8;32], authorization: &[u8]) -> io::Result<()> {
        let mut body=commit.to_vec(); body.extend_from_slice(authorization);
        self.ok(Op::SharedAuthorization, &format!("{namespace}recovery/authorization"), 0, 0, body).map(|_|())
    }
    fn retirement_proof(&self,name:&str)->io::Result<Vec<u8>> {self.ok(Op::RetirementProof,name,0,0,vec![])}
    fn reserve_capacity(&self,namespace:&str,desired:u64)->io::Result<u64> {
        let bytes=self.ok(Op::ReserveCapacity,&format!("{namespace}recovery/policy"),desired,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|hostile("invalid capacity grant"))?))
    }
    fn capacity_grant(&self,namespace:&str)->io::Result<u64> {
        let bytes=self.ok(Op::CapacityGrant,&format!("{namespace}recovery/policy"),0,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|hostile("invalid capacity grant"))?))
    }
    fn charged_usage(&self,namespace:&str)->io::Result<u64> {
        let bytes=self.ok(Op::ChargedUsage,&format!("{namespace}recovery/policy"),0,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|hostile("invalid charged usage"))?))
    }
    fn authority_key(&self)->io::Result<[u8;32]> {
        self.ok(Op::RetentionAuthority,"",0,0,vec![])?.try_into().map_err(|_|hostile("invalid retention authority key"))
    }

    fn recovery_receipt(&self,name:&str,epoch:u64)->io::Result<Vec<u8>> {
        self.ok(Op::RecoveryReceipt,name,epoch,0,vec![])
    }

    fn admit_recovery_certificate(&self,name:&str,bytes:&[u8])->io::Result<()> {
        self.ok(Op::RecoveryCertificate,name,0,0,bytes.to_vec()).map(|_|())
    }

    fn retention_capability(&self) -> io::Result<bool> {
        self.ok(Op::RetentionCapability, "", 0, 0, vec![]).map(|b| b == [1])
    }

    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        self.ok(Op::ProtectionState, &format!("{namespace}recovery/policy"), 0, 0, vec![]).map(|b| b == [1])
    }

    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        self.ok(Op::ProtectionLatch, &format!("{namespace}recovery/policy"), 0, 0, vec![]).map(|_| ())
    }

    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8;32])]) -> io::Result<()> {
        let encoded = dependencies.iter().try_fold(bytes.len().saturating_add(16), |total, (name, _)| {
            total.checked_add(name.len()).and_then(|n| n.checked_add(40))
        });
        if encoded.is_none_or(|n| n > MOST_FRAME - 4096) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "recovery commit exceeds wire budget"));
        }
        let mut w = commonty_storage::codec::Writer::default();
        w.bytes(bytes);
        w.u64(dependencies.len() as u64);
        let prefix=crate::server::owner_parts(name).map(|(_,inner)|&name[..name.len()-inner.len()]).unwrap_or("");
        for (dependency,digest) in dependencies {
            let relative=dependency.strip_prefix(prefix).ok_or_else(||hostile("dependency outside authenticated namespace"))?;
            w.str(relative); w.raw(digest);
        }
        self.ok(Op::RecoveryCommit, name, 0, 0, w.buf).map(|_| ())
    }

    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        let index = serde_json::to_vec(list).map_err(other)?;
        if bytes.len().saturating_add(index.len()).saturating_add(16) > MOST_FRAME - 4096 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "recovery commit exceeds wire budget"));
        }
        let mut w = commonty_storage::codec::Writer::default();
        w.bytes(bytes);
        w.bytes(&index);
        self.ok(Op::RecoveryCommitListed, name, 0, 0, w.buf).map(|_| ())
    }

    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.ok(Op::Put, name, 0, 0, bytes.to_vec()).map(|_| ())
    }

    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut cap = MOST_BLOB;
        let mut sized = !name.starts_with("pieces/");
        let want = if sized { PART } else { PIECE_PART };
        loop {
            let part = self.part(name, out.len() as u64, want)?;
            let short = (part.len() as u64) < want;
            out.extend_from_slice(&part);
            // a piece says its own size in its header: no more is taken
            if !sized && out.len() >= piece::fixed_size() {
                cap = blob_size(&out[..piece::fixed_size()])?;
                sized = true;
            }
            if out.len() as u64 > cap {
                return Err(hostile("the box sent more than the blob can hold"));
            }
            if short {
                return Ok(out);
            }
        }
    }

    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if len > MOST_BLOB || offset.checked_add(len).is_none() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "range exceeds operation budget"));
        }
        let mut out = Vec::new();
        while (out.len() as u64) < len {
            let want = (len - out.len() as u64).min(PART);
            let part = self.part(name, offset + out.len() as u64, want)?;
            let short = (part.len() as u64) < want;
            out.extend_from_slice(&part);
            if short {
                break;
            }
        }
        Ok(out)
    }

    fn exists(&self, name: &str) -> io::Result<bool> {
        Ok(self.ok(Op::Exists, name, 0, 0, vec![])?.first() == Some(&1))
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        self.ok(Op::Delete, name, 0, 0, vec![]).map(|_| ())
    }

    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        let mut cursor = String::new();
        let mut bytes = 0usize;
        loop {
            let page = self.list_page(prefix, &cursor, 1024)?;
            let Some(last) = page.last() else { return Ok(names); };
            cursor = last.clone();
            bytes = bytes.saturating_add(page.iter().map(|n| n.len() + std::mem::size_of::<String>()).sum::<usize>());
            if bytes > 16 << 20 { return Err(io::Error::new(io::ErrorKind::OutOfMemory, "inventory exceeds materialization budget; use list_page")); }
            names.extend(page);
        }
    }

    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        if limit == 0 || limit > 1024 || after.len() > crate::wire::MOST_NAME {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid inventory page"));
        }
        let names = match self.ok(Op::ListPage, prefix, limit as u64, 0, after.as_bytes().to_vec()) {
            Ok(body) => names_of(&body),
            // a box from before pages (0.46) lists a folder whole
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                let mut all = names_of(&self.ok(Op::List, prefix, 0, 0, vec![])?);
                all.sort();
                all.dedup();
                commonty_storage::boxes::page_of(all, after, limit)?
            }
            Err(e) => return Err(e),
        };
        if names.len() > limit || names.iter().any(|n| !n.starts_with(prefix) || n.as_str() <= after || !crate::server::name_ok(n))
            || names.windows(2).any(|w| w[0] >= w[1]) {
            return Err(hostile("invalid signed inventory page"));
        }
        Ok(names)
    }

    fn free(&self) -> io::Result<u64> {
        let b = self.room()?;
        let b: [u8; 8] = b
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad free answer"))?;
        Ok(u64::from_le_bytes(b))
    }

    // a box that says it takes chains from a checkpoint, in the free answer's
    // third word (older boxes say nothing, and do not)
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.can(commonty_storage::boxes::FEATURE_CHECKPOINTS)
    }
    fn takes_later_kinds(&self) -> io::Result<bool> {
        self.can(commonty_storage::boxes::FEATURE_KINDS)
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.can(commonty_storage::boxes::FEATURE_RECORDS)
    }

    // a box that answers with its total after its free bytes (older ones do not)
    fn space(&self) -> io::Result<(u64, u64)> {
        let b = self.room()?;
        let word = |at: usize| {
            b.get(at..at + 8)
                .and_then(|b| b.try_into().ok())
                .map(u64::from_le_bytes)
        };
        let free =
            word(0).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad free answer"))?;
        Ok((free, word(8).unwrap_or(0)))
    }

    // the box's disks besides disk 0; a box that does not know the question
    // (older than disks) has one disk
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        if self.disk != 0 {
            return Ok(vec![]);
        }
        let ans = self.call(Op::Disks, "", 0, 0, vec![])?;
        match ans.status {
            Status::Ok => crate::disks::parse_disks(&ans.body)
                .map(|all| all.into_iter().filter(|d| d.0 != 0).collect())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad disks answer")),
            Status::Bad | Status::NotFound => Ok(vec![]),
            _ => Err(io::Error::other(String::from_utf8_lossy(&ans.body).into_owned())),
        }
    }
}

// "net:<box key>?direct=<url>,<url>&relay=<url>": how an owner's catalog
// names a box on the network
pub fn parse_spec(spec: &str) -> Option<(Key, Vec<Route>)> {
    let rest = spec.strip_prefix("net:")?;
    let (key, query) = rest.split_once('?').unwrap_or((rest, ""));
    let key = crate::wire::unhex32(key)?;
    let mut routes = Vec::new();
    let mut relays = Vec::new();
    let mut net = commonty_transport::NodeAddr::new(commonty_transport::NodeKey(key));
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=')?;
        let urls = v.split(',').filter(|u| !u.is_empty()).map(str::to_string);
        match k {
            "direct" => routes.extend(urls.map(Route::Direct)),
            "relay" => relays.extend(urls.map(Route::Relay)),
            // the transport: UDP addresses, and our boxes' relays
            "udp" => {
                for a in urls {
                    net.direct.push(a.parse().ok()?);
                }
            }
            "via" => net.relays.extend(urls.filter(|u| u.starts_with("https://"))),
            // the box's TPM key, checked when the box is added (spec_tpm)
            "tpm" => {}
            _ => return None,
        }
    }
    if !net.direct.is_empty() || !net.relays.is_empty() {
        routes.insert(0, Route::Net(net));
    }
    routes.extend(relays);
    (!routes.is_empty()).then_some((key, routes))
}

// a spec and the disk of the box it names: "<spec>#disk=<n>" is disk n,
// anything else disk 0
pub fn spec_disk(spec: &str) -> (&str, u64) {
    match spec.rsplit_once("#disk=") {
        Some((base, n)) => match n.parse() {
            Ok(d) => (base, d),
            Err(_) => (spec, 0),
        },
        None => (spec, 0),
    }
}

// the TPM key a spec names, base64url
pub fn spec_tpm(spec: &str) -> Option<String> {
    let (_, query) = spec.strip_prefix("net:")?.split_once('?')?;
    query
        .split('&')
        .find_map(|p| p.strip_prefix("tpm="))
        .map(str::to_string)
}

// A fleet box's routes: the transport first, at the UDP addresses it signed
// and through our boxes' relays (`via`), then each http address it signed
// (FleetBox addrs, already held to arbiter::addr_ok), then the Cloudflare
// relay
pub fn fleet_routes(key: &Key, addrs: &[String], relay: &str, via: &[String]) -> Vec<Route> {
    let mut net = commonty_transport::NodeAddr::new(commonty_transport::NodeKey(*key));
    net.direct = addrs
        .iter()
        .filter_map(|a| a.strip_prefix("udp://")?.parse().ok())
        .collect();
    net.relays = via.to_vec();
    let mut routes = Vec::new();
    if !net.direct.is_empty() || !net.relays.is_empty() {
        routes.push(Route::Net(net));
    }
    routes.extend(addrs.iter().filter(|a| a.starts_with("http://")).cloned().map(Route::Direct));
    routes.push(Route::Relay(relay.trim_end_matches('/').to_string()));
    routes
}

pub fn spec(key: &Key, routes: &[Route]) -> String {
    let join = |relay: bool| {
        routes
            .iter()
            .filter_map(|r| match (r, relay) {
                (Route::Direct(u), false) | (Route::Relay(u), true) => Some(u.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut q = Vec::new();
    for r in routes {
        if let Route::Net(a) = r {
            let udp: Vec<String> = a.direct.iter().map(|s| s.to_string()).collect();
            if !udp.is_empty() {
                q.push(format!("udp={}", udp.join(",")));
            }
            if !a.relays.is_empty() {
                q.push(format!("via={}", a.relays.join(",")));
            }
        }
    }
    let (d, r) = (join(false), join(true));
    if !d.is_empty() {
        q.push(format!("direct={d}"));
    }
    if !r.is_empty() {
        q.push(format!("relay={r}"));
    }
    format!("net:{}?{}", hex(key), q.join("&"))
}

// the second a box started, from its Stale answer to a request signed before it
fn started_from(body: &[u8]) -> Option<u64> {
    std::str::from_utf8(body).ok()?.strip_prefix(crate::server::STARTED)?.trim().parse().ok()
}

#[cfg(test)]
mod tests;
