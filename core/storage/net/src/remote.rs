use crate::server::spot_answer;
use crate::wire::{hex, names_of, now, request_id, Answer, Key, Op, Request, Status, MOST_FRAME};
use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Ranker;
use commonty_storage::keys::KeySigner;
use commonty_storage::{piece, spot};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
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

#[derive(Default)]
pub struct Latency {
    by_place: Mutex<HashMap<u64, u64>>,
}

impl Latency {
    pub fn note(&self, place: u64, micros: u64) {
        let mut m = self.by_place.lock().unwrap_or_else(|e| e.into_inner());
        // a moving average, an eighth of each new round trip
        let e = m.entry(place).or_insert(micros);
        *e = (*e * 7 + micros) / 8;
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
pub struct RemoteStore {
    pub key: Key,
    signer: Arc<dyn KeySigner>,
    routes: Vec<Route>,
    preferred: AtomicUsize,
    agent: ureq::Agent,
    latency: Option<(u64, Arc<Latency>)>,
    // a Noise connection per direct route, kept while it works
    direct: Mutex<HashMap<usize, crate::noise::Client>>,
    // which of the box's disks this asks (0: the box's own place)
    disk: u64,
    // the transport, for Net routes
    link: Option<Arc<crate::link::Link>>,
}

// The Cloudflare relay is the storage Worker's Durable Object: every frame
// through it is a request on the fleet's daily Cloudflare budget. A box
// sends at most `per_hour` frames through it in an hour, whatever repair or
// a pull of the book wants (2026-12-20: a box that could not read its
// peers' addresses after an update sent 144k an hour through it and took
// the fleet's Workers down until the daily reset); past that, and while
// the relay itself fails (429, the Worker's or Cloudflare's 5xx, no answer:
// backing off from 30 s to 30 min), the route fails here without a request,
// as a box that is away. A box the relay says is away (`x-commonty-away`,
// or 502 and 504) is left alone on its own, never the relay for the others.
// Devices are not limited (`per_hour` 0) unless set.
pub struct RelayBudget {
    per_hour: std::sync::atomic::AtomicU64,
    window: Mutex<(u64, u64)>,
    backoff: crate::backoff::Backoff,
    refused: std::sync::atomic::AtomicU64,
    // each away box, by the URL frames for it go to: failures, until when
    away: Mutex<Option<HashMap<String, (u32, u64)>>>,
}

// the most away boxes kept at once
const MOST_AWAY: usize = 4096;
// an away box is left alone 10 s after the first answer that says so,
// doubling to 5 minutes: one frame now and then is cheap, and a box back
// from a restart is reached again soon
const AWAY_BASE: u64 = 10;
const AWAY_CAP: u64 = 5 * 60;

// what a box sends through the Cloudflare relay in an hour at most: about
// what the whole fleet sent before the incident
pub const BOX_RELAY_PER_HOUR: u64 = 300;

pub static RELAY: RelayBudget = RelayBudget {
    per_hour: std::sync::atomic::AtomicU64::new(0),
    window: Mutex::new((0, 0)),
    backoff: crate::backoff::Backoff::new_const(),
    refused: std::sync::atomic::AtomicU64::new(0),
    away: Mutex::new(None),
};

impl RelayBudget {
    pub fn set_per_hour(&self, n: u64) {
        self.per_hour.store(n, Ordering::Relaxed);
    }

    // one frame may go to `to` at `t`: within the hour's budget, the relay
    // not backing off, and `to` not left alone
    pub fn take(&self, to: &str, t: u64) -> Result<(), String> {
        let most = self.per_hour.load(Ordering::Relaxed);
        if most == 0 {
            return Ok(());
        }
        let away_until = self.away.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(to)).map_or(0, |a| a.1);
        if t < away_until {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(format!("that box is away for {} s more", away_until - t));
        }
        if let Some(wait) = self.backoff.waiting(t) {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(format!("the Cloudflare relay is left alone for {wait} s more"));
        }
        let mut w = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if t.saturating_sub(w.0) >= 3600 {
            *w = (t, 0);
        }
        if w.1 >= most {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(format!("this box's {most} frames an hour through the Cloudflare relay are spent"));
        }
        w.1 += 1;
        Ok(())
    }

    // what the relay answered for a frame to `to`: `away` when it said the
    // box is away, which backs off that box alone
    pub fn answered(&self, to: &str, status: u16, away: bool, retry_after: Option<u64>, t: u64) {
        if self.per_hour.load(Ordering::Relaxed) == 0 {
            return;
        }
        let mut m = self.away.lock().unwrap_or_else(|e| e.into_inner());
        let m = m.get_or_insert_with(HashMap::new);
        if away || status == 502 || status == 504 {
            m.retain(|_, (_, until)| *until > t);
            if m.len() >= MOST_AWAY && !m.contains_key(to) {
                return;
            }
            let e = m.entry(to.to_string()).or_insert((0, 0));
            e.0 = e.0.saturating_add(1);
            let wait = AWAY_BASE.saturating_mul(1u64 << (e.0 - 1).min(20)).min(AWAY_CAP);
            e.1 = t.saturating_add(wait);
            return;
        }
        m.remove(to);
        if crate::backoff::backs_off(status) {
            self.backoff.failed(t, retry_after);
        } else {
            self.backoff.ok();
        }
    }

    // tests: the hour and the backoff begun again
    pub fn reset(&self) {
        *self.window.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
        self.backoff.ok();
        *self.away.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    // frames sent this hour, and refused here since start
    pub fn used(&self) -> (u64, u64) {
        (self.window.lock().unwrap_or_else(|e| e.into_inner()).1, self.refused.load(Ordering::Relaxed))
    }
}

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
            direct: Mutex::new(HashMap::new()),
            disk: 0,
            link: None,
        }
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
        let kept = self
            .direct
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&at);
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
        self.direct
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(at, c);
        Ok(answer)
    }

    fn send_relay(&self, route: &Route, frame: &[u8]) -> io::Result<Vec<u8>> {
        let to = route.url(&self.key);
        RELAY.take(&to, now()).map_err(|e| io::Error::new(io::ErrorKind::WouldBlock, e))?;
        let sent = self
            .agent
            .post(&to)
            .header("content-type", "application/octet-stream")
            .send(frame);
        let mut resp = match sent {
            Ok(r) => r,
            Err(e) => {
                // the relay itself did not answer
                RELAY.answered(&to, 503, false, None, now());
                return Err(other(e));
            }
        };
        let status = resp.status().as_u16();
        let away = resp.headers().get("x-commonty-away").is_some();
        RELAY.answered(&to, status, away, crate::backoff::retry_after(&resp), now());
        let body = resp
            .body_mut()
            .with_config()
            .limit(MOST_FRAME as u64 + 4096)
            .read_to_vec()
            .map_err(other)?;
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
        let ans = self.call_at(op, name, a, b, body.clone(), None)?;
        // a box takes nothing signed in or before the second it started, and
        // says that second: a reader whose clock is behind the box's (within
        // SKEW: anything more is refused anyway) signs again just after it.
        // A box from before it said the second gets one try a second later.
        if ans.status != Status::Stale {
            return Ok(ans);
        }
        match started_from(&ans.body) {
            Some(started) if started < now().saturating_add(crate::server::SKEW) => {
                self.call_at(op, name, a, b, body, Some(now().max(started + 1)))
            }
            Some(_) => Ok(ans),
            // (this box's own refusals: a clock too far off, a nonce again)
            None if ans.body != b"repeated request" && !ans.body.starts_with(b"stale request:") => {
                std::thread::sleep(Duration::from_millis(1100));
                self.call_at(op, name, a, b, body, None)
            }
            None => Ok(ans),
        }
    }

    fn call_at(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>, time: Option<u64>) -> io::Result<Answer> {
        if body.len() > MOST_FRAME - 4096 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too large to send",
            ));
        }
        let small = body.len() < 64 * 1024;
        let first = self.preferred.load(Ordering::Relaxed);
        let mut last = io::Error::new(io::ErrorKind::NotConnected, "no route to the box");
        let mut req = Request::new(op, name, a, b, self.key, body);
        req.disk = self.disk;
        for i in 0..self.routes.len() {
            let at = (first + i) % self.routes.len();
            let frame = req.seal(self.signer.as_ref(), time.unwrap_or_else(now)).map_err(other)?;
            let id = request_id(&frame).map_err(other)?;
            let started = Instant::now();
            match self.send(at, &frame) {
                Ok(bytes) => match Answer::open(&bytes, &self.key, &id) {
                    Ok(a) => {
                        self.preferred.store(at, Ordering::Relaxed);
                        // only small exchanges say how far the box is
                        if let (true, true, Some((place, l))) =
                            (small, a.body.len() < 64 * 1024, &self.latency)
                        {
                            l.note(*place, started.elapsed().as_micros() as u64);
                        }
                        return Ok(a);
                    }
                    Err(e) => last = io::Error::new(io::ErrorKind::InvalidData, e.to_string()),
                },
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn ok(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Vec<u8>> {
        let ans = self.call(op, name, a, b, body)?;
        let why = || String::from_utf8_lossy(&ans.body).into_owned();
        match ans.status {
            Status::Ok => Ok(ans.body),
            Status::NotFound => Err(io::Error::new(io::ErrorKind::NotFound, name.to_string())),
            Status::Refused => Err(io::Error::new(io::ErrorKind::PermissionDenied, why())),
            Status::Bad => Err(io::Error::new(io::ErrorKind::InvalidInput, why())),
            Status::Stale => Err(io::Error::new(io::ErrorKind::TimedOut, why())),
            Status::Failed => Err(io::Error::other(why())),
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

impl PieceStore for RemoteStore {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.ok(Op::Put, name, 0, 0, bytes.to_vec()).map(|_| ())
    }

    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut cap = MOST_BLOB;
        let mut sized = !name.starts_with("pieces/");
        loop {
            let part = self.part(name, out.len() as u64, PART)?;
            let short = (part.len() as u64) < PART;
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
        Ok(names_of(&self.ok(Op::List, prefix, 0, 0, vec![])?))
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
}
