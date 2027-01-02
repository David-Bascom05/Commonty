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
    // when the routes before a preferred relay were last tried again
    probed: AtomicU64,
    // when the last of the routes but the relay failed to answer
    unreached: AtomicU64,
    // how long this box is left alone through the relay after the relay
    // refused or failed for it alone (its mailbox spent, not connected)
    box_backoff: crate::backoff::Backoff,
    // how long a read other boxes can serve goes on without this one, after
    // it left such a read unanswered through the relay
    slow: crate::backoff::Backoff,
    // when its holds were last cleared on a guess (ask_again_hourly)
    guessed: AtomicU64,
}

// a relay preferred since the last answer: the routes before it are tried
// again this often, so a box found directly again leaves the relay
pub const PROBE_EVERY: u64 = 60;
// A box that did not answer on any route but the relay is asked there alone
// for this long, by another box's repair: each try of the others takes 23 s,
// also for a frame the relay's budget then holds back, and a round asks for
// every stripe. The next round tries them again
const UNREACHED_FOR: u64 = 300;
// A relay request's usual time on this device's line, in µs, whichever box it
// was for: a box that never answered has none of its own (0: none answered yet)
static USUAL: AtomicU64 = AtomicU64::new(0);

// How long a read that other boxes can serve waits for this one through the
// relay: several times what the line usually takes, and its bytes at 128 KiB/s
fn patience(usual: u64, bytes: u64) -> Duration {
    let wait = if usual == 0 { Duration::from_secs(5) } else { Duration::from_micros(usual.saturating_mul(4)) + Duration::from_secs(1) };
    wait.clamp(Duration::from_secs(2), Duration::from_secs(20)) + Duration::from_millis(bytes.min(4 << 20) / 128)
}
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
            probed: AtomicU64::new(0),
            unreached: AtomicU64::new(0),
            box_backoff: crate::backoff::Backoff::new(),
            slow: crate::backoff::Backoff::new(),
            guessed: AtomicU64::new(0),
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
            Route::Relay(_) => return self.send_relay(route, frame, None),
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
        if let Some(wait) = self.box_backoff.waiting(now()) {
            return Err(crate::relay_budget::refusal(wait));
        }
        while let Err(wait) = b.take(crate::relay_budget::effective(self.urgency), now()) {
            if !crate::relay_budget::wait_out(wait) {
                return Err(crate::relay_budget::refusal(wait));
            }
        }
        Ok(())
    }

    // `req` at its turn on route `at`: the id it went under, when, the answer
    fn sign_and_send(&self, at: usize, req: &mut Request, time: Option<u64>) -> io::Result<([u8; 32], Instant, Vec<u8>)> {
        self.turn(at)?;
        let frame = req.seal(self.signer.as_ref(), time.map_or_else(now, |t| t.max(now()))).map_err(other)?;
        let id = request_id(&frame).map_err(other)?;
        let sent = Instant::now();
        let hurried = req.op == Op::Range && matches!(self.routes.get(at), Some(Route::Relay(_))) && commonty_storage::boxes::hurried();
        if !hurried {
            return Ok((id, sent, self.send(at, &frame)?));
        }
        let wait = patience(USUAL.load(Ordering::Relaxed), req.b);
        match self.send_relay(&self.routes[at], &frame, Some(wait)) {
            Err(e) if e.kind() == io::ErrorKind::TimedOut && commonty_storage::boxes::goes_on_without() => {
                if let Some(rest) = self.slow.failed_together(now()) {
                    eprintln!("a box took {} ms and more: reads go on without it for {rest} s", wait.as_millis());
                }
                Err(commonty_storage::boxes::unasked("not waited for".into()))
            }
            r => Ok((id, sent, r?)),
        }
    }

    // Through the Cloudflare relay, a frame whose turn it is; a refusal or
    // failure from the Worker stops the relay a while. A refusal is
    // WouldBlock: the box was not asked. With `wait`, TimedOut when no answer
    // began by then
    fn send_relay(&self, route: &Route, frame: &[u8], wait: Option<Duration>) -> io::Result<Vec<u8>> {
        let began = Instant::now();
        let url = route.url(&self.key);
        let budget = self.budget_for(&url);
        let urgency = crate::relay_budget::effective(self.urgency);
        let mut resp = self
            .agent
            .post(&url)
            .header("content-type", "application/octet-stream")
            .header(crate::relay_budget::URGENT_HEADER, if urgency == Urgency::Urgent { "1" } else { "0" })
            .config()
            .timeout_recv_response(wait)
            .build()
            .send(frame)
            .map_err(|e| match e {
                ureq::Error::Timeout(_) if wait.is_some() => io::ErrorKind::TimedOut.into(),
                e => other(e),
            })?;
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
        if status == 200 {
            self.slow.ok();
            let (took, was) = (began.elapsed().as_micros() as u64, USUAL.load(Ordering::Relaxed));
            if body.len() < 128 * 1024 {
                USUAL.store(if was == 0 { took } else { (was * 3 + took) / 4 }, Ordering::Relaxed);
            }
        }
        if status != 200 {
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
        let relay_only = self.urgency == Urgency::Background
            && others < self.routes.len()
            && now().saturating_sub(self.unreached.load(Ordering::Relaxed)) < UNREACHED_FOR;
        let began = Instant::now();
        let (order, quick) = match device {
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
                    if commonty_storage::boxes::goes_on_without() {
                        last = commonty_storage::boxes::unasked("not waited for".into());
                        continue;
                    }
                    self.dials.wait(LONGEST_DIAL, || self.ready(at));
                }
                if !self.ready(at) {
                    last = self.dials.error(at);
                    continue;
                }
            }
            // asked last: not at all while the others may do
            if relayed(at) && req.op == Op::Range && commonty_storage::boxes::hurried() && self.slow.waiting(now()).is_some() && commonty_storage::boxes::goes_on_without() {
                held = Some(commonty_storage::boxes::unasked("slow, and not waited for".into()));
                continue;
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
        let b = self.ok(Op::Free, "", 0, 0, vec![])?;
        let b: [u8; 8] = b
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad free answer"))?;
        Ok(u64::from_le_bytes(b))
    }

    // a box that says it takes chains from a checkpoint, in the free answer's
    // third word (older boxes say nothing, and do not)
    fn takes_checkpoints(&self) -> io::Result<bool> {
        let b = self.ok(Op::Free, "", 0, 0, vec![])?;
        Ok(b.get(16..24)
            .and_then(|w| w.try_into().ok())
            .map(u64::from_le_bytes)
            .is_some_and(|f| f & commonty_storage::boxes::FEATURE_CHECKPOINTS != 0))
    }

    // a box that answers with its total after its free bytes (older ones do not)
    fn space(&self) -> io::Result<(u64, u64)> {
        let b = self.ok(Op::Free, "", 0, 0, vec![])?;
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
mod tests {
    use super::*;

    #[test]
    fn specs_round_trip() {
        let key = [7u8; 32];
        let routes = vec![
            Route::Net(commonty_transport::NodeAddr {
                key: commonty_transport::NodeKey(key),
                direct: vec!["10.0.0.2:7481".parse().unwrap()],
                relays: vec!["https://relay.example".into()],
            }),
            Route::Direct("http://10.0.0.2:7480".into()),
            Route::Direct("http://[fd00::2]:7480".into()),
            Route::Relay("https://relay.example".into()),
        ];
        let s = spec(&key, &routes);
        assert_eq!(parse_spec(&s), Some((key, routes)));
        assert_eq!(parse_spec("/srv/box"), None);
        assert_eq!(parse_spec(&format!("net:{}?nope=1", hex(&key))), None);
    }

    // A relay stand-in answering each request with the next canned answer
    // for the box its path names, counting requests per box
    fn canned(answers: Vec<(&'static str, String)>) -> (String, Arc<Mutex<HashMap<String, usize>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let seen: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let queue = Arc::new(Mutex::new(answers));
        let (counted, q) = (seen.clone(), queue.clone());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (counted, q) = (counted.clone(), q.clone());
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let to = line.split_whitespace().nth(1).unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
                        let mut len = 0;
                        loop {
                            let mut h = String::new();
                            r.read_line(&mut h).unwrap();
                            if h.trim().is_empty() {
                                break;
                            }
                            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                                len = v.trim().parse().unwrap();
                            }
                        }
                        let mut body = vec![0; len];
                        r.read_exact(&mut body).unwrap();
                        *counted.lock().unwrap().entry(to.clone()).or_default() += 1;
                        let mut queue = q.lock().unwrap();
                        let head = match queue.iter().position(|(k, _)| to.starts_with(k)) {
                            Some(at) => queue.remove(at).1,
                            None => "HTTP/1.1 200 OK\r\n".to_string(),
                        };
                        let mut w = &s;
                        write!(w, "{head}content-length: 0\r\n\r\n").unwrap();
                    }
                });
            }
        });
        (url, seen)
    }

    // A refusal about one box (its mailbox spent, or not connected) holds
    // back that box alone; one about this node (its caps at the Worker, the
    // fleet quiet) holds back every box; a Retry-After counts half an hour
    // at most
    #[test]
    fn a_refusal_about_one_box_holds_back_that_box_alone() {
        use crate::relay_budget::{Caps, RelayBudget};
        let (a, b) = ([0xaa; 32], [0xbb; 32]);
        let (ha, hb) = (hex(&a), hex(&b));
        let (url, seen) = canned(vec![
            ("aa", "HTTP/1.1 429 Too Many\r\nretry-after: 99999999\r\nx-commonty-spent: box\r\n".into()),
            ("bb", "HTTP/1.1 200 OK\r\n".into()),
            ("bb", "HTTP/1.1 502 Bad Gateway\r\n".into()),
            ("aa", "HTTP/1.1 429 Too Many\r\nretry-after: 600\r\n".into()),
        ]);
        let budget = Arc::new(RelayBudget::new(Caps { minute: 100, day: 1000 }));
        let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
        let store = |k: Key| RemoteStore::new(k, signer.clone(), vec![Route::Relay(url.clone())]).with_budget(budget.clone());
        let (sa, sb) = (store(a), store(b));
        let n = |k: &str| seen.lock().unwrap().get(k).copied().unwrap_or(0);
        // box a's mailbox spent: a waits, at most CAP, b goes on
        let e = sa.free().unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        let wait = sa.box_backoff.waiting(now()).unwrap();
        assert!(wait <= crate::backoff::CAP, "a Retry-After past the cap: {wait}");
        assert_eq!(sa.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(n(&ha), 1, "a box held back asks the Worker nothing");
        let _ = sb.free();
        assert_eq!(n(&hb), 1, "another box goes on");
        // box b not connected: b alone waits
        let _ = sb.free();
        assert_eq!(n(&hb), 2);
        assert_eq!(sb.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(n(&hb), 2);
        assert!(budget.take(crate::relay_budget::Urgency::Background, now()).is_ok(), "the node's own budget is not held");
        // the Worker refusing this node: a third box is held back too
        let sc = store([0xcc; 32]);
        sa.box_backoff.ok();
        assert_eq!(sa.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(n(&ha), 2);
        assert_eq!(sc.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(n(&hex(&[0xcc; 32])), 0, "every relay request waits when the node itself is refused");
    }

    // A box behind a relay stand-in that hands each frame to `server`, and
    // how many went that way
    fn relay_to(server: Arc<crate::server::PieceServer>) -> (String, Arc<AtomicUsize>) {
        let seen = Arc::new(AtomicUsize::new(0));
        (relay_while(server, Default::default(), seen.clone()), seen)
    }

    // the same, a request taken while `silent` never answered
    fn relay_while(server: Arc<crate::server::PieceServer>, silent: Arc<std::sync::atomic::AtomicBool>, count: Arc<AtomicUsize>) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut held = vec![];
            for s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() { break; }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; len];
                if r.read_exact(&mut body).is_err() { continue; }
                count.fetch_add(1, Ordering::SeqCst);
                if silent.load(Ordering::SeqCst) { held.push(s); continue; }
                let answer = server.handle(&body);
                let mut w = &s;
                let _ = write!(w, "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", answer.len());
                let _ = w.write_all(&answer);
            }
        });
        url
    }

    fn a_box(dir: &std::path::Path) -> (ed25519_dalek::SigningKey, Arc<dyn KeySigner>, Arc<crate::server::PieceServer>) {
        let key = ed25519_dalek::SigningKey::from_bytes(&[11; 32]);
        let owner = ed25519_dalek::SigningKey::from_bytes(&[5; 32]);
        let disk = Arc::new(commonty_storage::boxes::DirStore::create(dir).unwrap());
        let server = Arc::new(crate::server::PieceServer::new(disk, key.clone(), &[owner.verifying_key().to_bytes()], &[], &[], 1 << 30));
        // a box takes nothing signed in the second it started
        std::thread::sleep(Duration::from_millis(1100));
        (key, Arc::new(owner), server)
    }

    // Away from home the box's own address swallows every packet: the relay
    // answers at once, also when that address is due to be tried again. Once
    // it answers, the next request leaves the relay
    #[test]
    fn a_device_asks_the_relay_while_the_other_routes_are_dialled() {
        let tmp = tempfile::tempdir().unwrap();
        let (key, signer, server) = a_box(&tmp.path().join("box"));
        let (relay, relayed) = relay_to(server.clone());
        // takes the call, says nothing until it is served
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = silent.local_addr().unwrap();
        let s = RemoteStore::new(key.verifying_key().to_bytes(), signer, vec![Route::Direct(format!("http://{at}")), Route::Relay(relay)]).urgency(Urgency::Urgent);
        let began = Instant::now();
        s.free().unwrap();
        assert!(began.elapsed() < Duration::from_secs(2), "the first took {:?}", began.elapsed());
        for due in [false, true] {
            if due { s.probed.store(0, Ordering::Relaxed); }
            let began = Instant::now();
            s.free().unwrap();
            assert!(began.elapsed() < Duration::from_millis(300), "the next, tried again {due}: {:?}", began.elapsed());
        }
        assert_eq!(relayed.load(Ordering::SeqCst), 3);

        // home again
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        silent.set_nonblocking(true).unwrap();
        let listener = { let _in = rt.enter(); tokio::net::TcpListener::from_std(silent).unwrap() };
        rt.spawn(crate::service::direct(listener, server, key));
        let began = Instant::now();
        while !s.ready(0) {
            assert!(began.elapsed() < Duration::from_secs(5), "no connection opened behind");
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..3 { s.free().unwrap(); }
        assert_eq!(relayed.load(Ordering::SeqCst), 3, "the relay is left");
        assert_eq!(s.route_used(), Some(&s.routes[0]));
    }

    // A read other boxes can serve too does not wait for the connection the
    // relay could not replace; the same call by itself does
    #[test]
    fn a_hurried_read_leaves_the_dial_to_go_on_behind_it() {
        let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
        // takes the call and says nothing: the dial is under way until its end
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let direct = Route::Direct(format!("http://{}", silent.local_addr().unwrap()));
        let s = RemoteStore::new([7; 32], signer, vec![direct, Route::Relay("http://127.0.0.1:1".into())]).urgency(Urgency::Urgent);
        let tries = AtomicUsize::new(0);
        let got = commonty_storage::boxes::hurried_first(|| {
            if tries.fetch_add(1, Ordering::SeqCst) == 2 { return Ok(0); }
            let e = s.free().unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}");
            assert!(s.dials.going(0), "waited until the dial had ended");
            Err(e)
        });
        assert_eq!((got.unwrap(), tries.load(Ordering::SeqCst)), (0, 3), "twice hurried, then not");
    }

    #[test]
    fn a_read_is_as_patient_as_the_line_is_slow() {
        let ms = |usual: u64, bytes| patience(usual * 1000, bytes).as_millis();
        assert_eq!(ms(0, 0), 5000);
        assert_eq!((ms(20, 0), ms(100, 64 << 10)), (2000, 2512));
        // a connection made anew takes four times an answer's time
        assert!(ms(600, 0) > 4 * 600 && ms(2000, 0) > 4 * 2000);
        assert_eq!(ms(60_000, 0), 20_000);
    }

    // A box that takes a request through the relay and never answers costs
    // the reads other boxes can serve one wait together; once it answers
    // anything it is asked again
    #[test]
    fn a_silent_box_costs_hurried_reads_one_wait_together() {
        let tmp = tempfile::tempdir().unwrap();
        let (key, signer, server) = a_box(&tmp.path().join("box"));
        let (silent, seen) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
        let relay = relay_while(server, silent.clone(), seen.clone());
        let s = RemoteStore::new(key.verifying_key().to_bytes(), signer, vec![Route::Relay(relay)]).urgency(Urgency::Urgent);
        // how the box answers, when it does: it has no such piece
        let hurried = || {
            let tries = AtomicUsize::new(0);
            let got = commonty_storage::boxes::hurried_first(|| {
                if tries.fetch_add(1, Ordering::SeqCst) == 2 { return Err(io::ErrorKind::Other.into()); }
                s.get_range("pieces/x", 0, 100)
            });
            got.unwrap_err().kind()
        };
        std::thread::scope(|t| {
            let all: Vec<_> = (0..4).map(|_| t.spawn(hurried)).collect();
            for h in all { assert_eq!(h.join().unwrap(), io::ErrorKind::Other, "left to the others"); }
        });
        assert_eq!(seen.load(Ordering::SeqCst), 4, "each asked it once, all at the same time");
        for _ in 0..5 { assert_eq!(hurried(), io::ErrorKind::Other); }
        assert_eq!(seen.load(Ordering::SeqCst), 4, "asked again while it is silent");
        let first = s.slow.waiting(now()).unwrap();
        assert!(first <= crate::backoff::BASE * 3 / 2, "four reads counted as four failures: {first} s");
        silent.store(false, Ordering::SeqCst);
        s.free().unwrap();
        assert_ne!(hurried(), io::ErrorKind::Other, "used again once it answered");
    }

    // At home nothing goes through the relay; and a relay that is down costs
    // no request where the box answers a little late
    #[test]
    fn a_device_near_its_box_never_asks_the_relay_and_waits_for_the_box_without_one() {
        let tmp = tempfile::tempdir().unwrap();
        let (key, signer, server) = a_box(&tmp.path().join("box"));
        let (relay, relayed) = relay_to(server.clone());
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let near = Route::Direct(format!("http://{}", listener.local_addr().unwrap()));
        rt.spawn(crate::service::direct(listener, server.clone(), key.clone()));
        let k = key.verifying_key().to_bytes();
        let s = RemoteStore::new(k, signer.clone(), vec![near, Route::Relay(relay)]).urgency(Urgency::Urgent);
        for _ in 0..4 { s.free().unwrap(); }
        assert_eq!(relayed.load(Ordering::SeqCst), 0);

        let late = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let far = Route::Direct(format!("http://{}", late.local_addr().unwrap()));
        let s = RemoteStore::new(k, signer, vec![far, Route::Relay("http://127.0.0.1:1".into())]).urgency(Urgency::Urgent);
        let h = rt.handle().clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            late.set_nonblocking(true).unwrap();
            let listener = { let _in = h.enter(); tokio::net::TcpListener::from_std(late).unwrap() };
            h.spawn(crate::service::direct(listener, server, key));
        });
        s.free().unwrap();
    }

    // The relay's budget spent and the box out of reach otherwise: the other
    // routes are tried once, not for every question of a round. A device
    // tries them each time: a person waits
    #[test]
    fn repair_does_not_dial_again_for_every_frame_the_budget_holds_back() {
        use crate::relay_budget::{Caps, RelayBudget};
        for (urgency, dials) in [(Urgency::Background, 1), (Urgency::Urgent, 5)] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let direct = Route::Direct(format!("http://{}", l.local_addr().unwrap()));
            let dialed = Arc::new(AtomicUsize::new(0));
            let count = dialed.clone();
            std::thread::spawn(move || l.incoming().flatten().for_each(|_| { count.fetch_add(1, Ordering::SeqCst); }));
            let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
            let spent = Arc::new(RelayBudget::new(Caps { minute: 0, day: 0 }));
            let s = RemoteStore::new([0xaa; 32], signer, vec![direct, Route::Relay("http://127.0.0.1:1".into())])
                .with_budget(spent).urgency(urgency);
            for _ in 0..5 {
                assert!(commonty_storage::boxes::not_asked(&s.free().unwrap_err()));
            }
            assert_eq!(dialed.load(Ordering::SeqCst), dials, "{urgency:?}");
        }
    }

    // the other routes are not left out for their five minutes once something
    // says the box may be back
    #[test]
    fn a_box_to_be_asked_again_is_dialled_on_every_route() {
        use crate::relay_budget::{Caps, RelayBudget};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let direct = Route::Direct(format!("http://{}", l.local_addr().unwrap()));
        let dialed = Arc::new(AtomicUsize::new(0));
        let count = dialed.clone();
        std::thread::spawn(move || l.incoming().flatten().for_each(|_| { count.fetch_add(1, Ordering::SeqCst); }));
        let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
        let spent = Arc::new(RelayBudget::new(Caps { minute: 0, day: 0 }));
        let s = RemoteStore::new([0xaa; 32], signer, vec![direct, Route::Relay("http://127.0.0.1:1".into())])
            .with_budget(spent).urgency(Urgency::Background);
        assert!(s.free().is_err() && s.free().is_err());
        assert_eq!(dialed.load(Ordering::SeqCst), 1);
        s.ask_again_hourly();
        assert!(s.free().is_err());
        assert_eq!(dialed.load(Ordering::SeqCst), 2);
        // and on a guess not again within the hour
        for _ in 0..3 {
            s.ask_again_hourly();
            assert!(s.free().is_err());
        }
        assert_eq!(dialed.load(Ordering::SeqCst), 2);
        s.ask_again();
        assert!(s.free().is_err());
        assert_eq!(dialed.load(Ordering::SeqCst), 3);
    }
}
