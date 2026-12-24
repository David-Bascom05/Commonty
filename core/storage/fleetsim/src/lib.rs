//! A fleet of boxes repairing, in simulated time (docs/design/storage-fleet-sim.md).
//! A box of this tree is the real `Repairer::round`; a box of 0.46 is v0.46's
//! own `run_box` (old.rs). What is simulated is what lies between boxes: their
//! disks, the network, the relay's caps, the clock.

pub mod old;

use commonty_sim::Rng;
use commonty_storage::boxes::{MemStore, PieceStore, Scoped};
use commonty_storage::stripe::{hex, piece_name, stripe_name, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::order::Hash;
use commonty_storage_net::config::BoxConfig;
use commonty_storage_net::relay_budget::{RelayBudget, Urgency, BOX};
use commonty_storage_net::service::Repairer;
use commonty_storage_net::wire::sim_clock;
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// The waiting time before a silent box's pieces are rebuilt (storage.md).
pub const WAITING: u64 = 600;
/// How often a box starts a round.
pub const ROUND: u64 = 300;
/// How many times larger a real piece (8 MiB) is than one of 4 KiB here.
pub const SCALE: u64 = 2048;
const START: u64 = 1_800_000_000 / 86_400 * 86_400 + 3_600;
// the Worker's caps on one box's mailbox (workers/storage/worker.js, RELAY_BOX
// and RELAY_FROM); the Worker of v0.46 has none
const MAILBOX: (u32, u32) = (30, 1000);
const SENDER: (u32, u32) = (20, 600);
// how long a box leaves a report behind before it is mailed (worker.js, BEHIND)
const BEHIND: u64 = 2 * 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// nothing comes back
    Silent,
    /// the box says it is busy
    Busy,
    /// an error that says nothing of the piece
    Refused,
    /// the answer is right, this many seconds late
    Late(u64),
    /// the answer to a read is the record as it was before its last change
    Stale,
}

/// Calls from `from` to `to` in `[at, until)` meet `how`. `from == to` is a
/// box's own store (behind the retention authority).
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub from: usize,
    pub to: usize,
    pub at: u64,
    pub until: u64,
    pub how: How,
    /// how many calls of the window meet it; u32::MAX for all of them
    pub calls: u32,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub boxes: usize,
    pub stripes: usize,
    /// every call between boxes goes through the Cloudflare relay
    pub relay: bool,
    /// the Worker holds mailboxes to caps (this tree's; v0.46's does not)
    pub capped_worker: bool,
    /// which boxes run 0.46, and when each of those is updated
    pub old: Vec<Option<u64>>,
    /// seconds between the starts of one box's rounds
    pub every: u64,
    /// seconds each call between boxes takes (slow disks)
    pub latency: u64,
    /// bytes of each piece here; a real one is SCALE times as large
    pub piece: usize,
    /// milliseconds it takes to move one real piece between two boxes
    pub transfer_ms: u64,
    /// the home each box is in
    pub home: Vec<usize>,
}

impl Config {
    pub fn new(boxes: usize, stripes: usize) -> Config {
        Config { boxes, stripes, relay: false, capped_worker: true, old: vec![None; boxes], every: ROUND, latency: 0, piece: 32, transfer_ms: 0, home: (0..boxes).collect() }
    }
    fn is_old(&self, b: usize, now: u64) -> bool {
        self.old[b].is_some_and(|until| now < until)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    /// a piece rebuilt while its holder was up and answering
    FalseRebuild {
        at: u64,
        by: usize,
        old: bool,
        holder: usize,
        stripe: usize,
        piece: u32,
        /// seconds since the holder last answered `by` anything, and since the
        /// first question it then left unanswered
        unheard: u64,
        in_vain: u64,
        asked_in_vain: u32,
    },
    /// the only copy on a box that is up was deleted
    LastCopy { at: u64, by: usize, on: usize, stripe: usize, piece: u32 },
}

#[derive(Default, Clone, Debug)]
pub struct Requests {
    /// calls a box made to other boxes
    pub peers: u64,
    /// of those, through the relay: each a Worker and a Durable Object request
    pub relayed: u64,
    /// claims, commits and reports to the storage Worker
    pub worker: u64,
}

struct State {
    millis: u64,
    asked: HashMap<(usize, usize), Asked>,
    now: u64,
    down: Vec<Option<(u64, u64)>>,
    faults: Vec<Fault>,
    requests: Vec<Requests>,
    // the Worker's count per mailbox: (day, frames), (minute, frames), and per sender
    mail: HashMap<(usize, usize, bool), (u64, u32)>,
    // (stripe, piece) -> the boxes holding it
    holders: HashMap<(usize, u32), Vec<usize>>,
    // pieces lost with a box, and when: (stripe, piece) -> lost at
    lost: BTreeMap<(usize, u32), u64>,
    safe_after: Vec<(usize, u64)>,
    violations: Vec<Violation>,
    old_records: HashMap<(usize, String), Vec<u8>>,
}

pub struct Net {
    clock: Arc<AtomicU64>,
    cfg: Config,
    disks: Vec<Arc<MemStore>>,
    bundles: Mutex<HashMap<Hash, usize>>,
    st: Mutex<State>,
}

impl State {
    fn gone(&self, b: usize, now: u64) -> bool {
        self.down[b].is_some_and(|(a, z)| a <= now && now < z)
    }
    // box `by` asked box `x` in vain, more than once, and the waiting time has
    // gone since `x` last answered it
    fn silent_long(&self, by: usize, x: usize, now: u64) -> bool {
        self.asked.get(&(by, x)).is_some_and(|a| a.fails >= 2 && now >= a.answered + WAITING)
    }
    fn heard(&mut self, by: usize, x: usize, now: u64, answered: bool) {
        let a = self.asked.entry((by, x)).or_insert(Asked { since: 0, answered: START, failed: 0, fails: 0 });
        if answered {
            (a.answered, a.fails) = (now, 0);
        } else if a.fails == 0 || a.failed != now {
            if a.fails == 0 {
                a.since = now;
            }
            (a.failed, a.fails) = (now, a.fails + 1);
        }
    }
}

struct Asked {
    since: u64,
    answered: u64,
    failed: u64,
    fails: u32,
}

/// Box `to`'s store as box `from` reaches it.
struct Link {
    net: Arc<Net>,
    from: usize,
    to: usize,
}

fn said(kind: io::ErrorKind, what: &str) -> io::Error {
    io::Error::new(kind, what.to_string())
}

impl Link {
    // whether the call gets through; `Ok(true)`: with an out-of-date answer
    fn call(&self) -> io::Result<bool> {
        let (net, from, to) = (&self.net, self.from, self.to);
        let now = net.clock.load(Relaxed);
        let mut st = net.st.lock().unwrap();
        let remote = from != to;
        if remote {
            st.requests[from].peers += 1;
            net.clock.fetch_add(net.cfg.latency, Relaxed);
        }
        let mut stale = false;
        let fault = st.faults.iter_mut().find(|f| (f.from, f.to) == (from, to) && f.at <= now && now < f.until && f.calls > 0).map(|f| {
            if f.calls != u32::MAX {
                f.calls -= 1;
            }
            f.how
        });
        if remote && (st.gone(to, now) || matches!(fault, Some(How::Silent | How::Busy | How::Refused))) {
            st.heard(from, to, now, false);
        }
        if remote && st.gone(to, now) {
            return Err(said(io::ErrorKind::NotConnected, "no answer"));
        }
        match fault {
            Some(How::Silent) => return Err(said(io::ErrorKind::TimedOut, "no answer")),
            Some(How::Busy) => return Err(said(io::ErrorKind::WouldBlock, "the box stayed busy")),
            Some(How::Refused) => return Err(said(io::ErrorKind::PermissionDenied, "refused")),
            Some(How::Late(s)) => {
                net.clock.fetch_add(s, Relaxed);
            }
            Some(How::Stale) => stale = true,
            None => {}
        }
        if remote && net.cfg.relay {
            st.requests[from].relayed += 1;
            if net.cfg.capped_worker {
                let (day, minute) = (now / 86_400, now / 60);
                // [mailbox day, mailbox minute, sender's day, sender's minute]
                let keys = [((to, to, true), day, MAILBOX.1), ((to, to, false), minute, MAILBOX.0), ((to, from, true), day, SENDER.1), ((to, from, false), minute, SENDER.0)];
                for (k, span, cap) in keys {
                    let e = st.mail.entry(k).or_insert((span, 0));
                    if e.0 == span && e.1 >= cap {
                        return Err(commonty_storage_net::relay_budget::refusal(60));
                    }
                }
                for (k, span, _) in keys {
                    let e = st.mail.entry(k).or_insert((span, 0));
                    if e.0 != span {
                        *e = (span, 0);
                    }
                    e.1 += 1;
                }
            }
        }
        // answered; one the relay's caps held back was not asked at all
        if remote {
            st.heard(from, to, now, true);
        }
        Ok(stale)
    }

    // a whole piece moving between two boxes takes its time
    fn transfer(&self, name: &str) {
        if self.from != self.to && self.net.cfg.transfer_ms > 0 && name.contains("/pieces/") {
            let mut st = self.net.st.lock().unwrap();
            st.millis += self.net.cfg.transfer_ms;
            self.net.clock.fetch_add(st.millis / 1000, Relaxed);
            st.millis %= 1000;
        }
    }

    fn disk(&self) -> &MemStore {
        &self.net.disks[self.to]
    }

    fn piece_of(&self, name: &str) -> Option<(usize, u32)> {
        // o/<owner>/pieces/<aa>/<bundle>.<k>-<m>.<index>
        let file = name.split_once("/pieces/")?.1.split_once('/')?.1;
        let (bundle, rest) = file.split_once('.')?;
        let mut id = [0u8; 32];
        for (i, b) in id.iter_mut().enumerate() {
            *b = u8::from_str_radix(bundle.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        let mut bundles = self.net.bundles.lock().unwrap();
        let next = bundles.len();
        Some((*bundles.entry(id).or_insert(next), rest.split_once('.')?.1.parse().ok()?))
    }
}

/// A box's own relay budget comes before anything is sent (remote.rs).
struct Budgeted {
    link: Link,
    budget: Option<Arc<RelayBudget>>,
}

impl Budgeted {
    fn call(&self) -> io::Result<bool> {
        // as RemoteStore takes a frame's turn: a rebuild waits out the minute
        if let Some(b) = &self.budget {
            while let Err(wait) = b.take(Urgency::Background, self.link.net.clock.load(Relaxed)) {
                if !commonty_storage_net::relay_budget::wait_out(wait) {
                    return Err(commonty_storage_net::relay_budget::refusal(wait));
                }
            }
        }
        self.link.call()
    }

    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let stale = self.call()?;
        if stale {
            if let Some(b) = self.link.net.st.lock().unwrap().old_records.get(&(self.link.to, name.to_string())) {
                return Ok(b.clone());
            }
        }
        self.link.transfer(name);
        self.link.disk().get(name)
    }
}

impl PieceStore for Budgeted {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.call()?;
        let l = &self.link;
        let now = l.net.clock.load(Relaxed);
        if let Some(key) = l.piece_of(name) {
            let mut st = l.net.st.lock().unwrap();
            let held = st.holders.entry(key).or_default().clone();
            if !held.contains(&l.to) {
                for &x in &held {
                    if !st.silent_long(l.from, x, now) {
                        let (unheard, in_vain, asked_in_vain) = st.asked.get(&(l.from, x)).map_or((0, 0, 0), |a| (now - a.answered, if a.fails > 0 { now - a.since } else { 0 }, a.fails));
                        st.violations.push(Violation::FalseRebuild { at: now - START, by: l.from, old: l.net.cfg.is_old(l.from, now - START), holder: x, stripe: key.0, piece: key.1, unheard, in_vain, asked_in_vain });
                        break;
                    }
                }
                st.holders.get_mut(&key).unwrap().push(l.to);
            }
            if let Some(at) = st.lost.remove(&key) {
                st.safe_after.push((key.0, now - at));
            }
        } else if let Ok(was) = l.disk().get(name) {
            l.net.st.lock().unwrap().old_records.insert((l.to, name.to_string()), was);
        }
        l.transfer(name);
        l.disk().put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.read(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.call()?;
        self.link.disk().get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.call()?;
        self.link.disk().exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.call()?;
        let l = &self.link;
        let now = l.net.clock.load(Relaxed);
        if let Some(key) = l.piece_of(name) {
            if l.disk().exists(name)? {
                let mut st = l.net.st.lock().unwrap();
                let held = st.holders.entry(key).or_default().clone();
                if !held.iter().any(|&x| x != l.to && !st.gone(x, now)) {
                    st.violations.push(Violation::LastCopy { at: now - START, by: l.from, on: l.to, stripe: key.0, piece: key.1 });
                }
                st.holders.get_mut(&key).unwrap().retain(|&x| x != l.to);
            }
        }
        l.disk().delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.call()?;
        self.link.disk().list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.call()?;
        self.link.disk().free()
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

/// The Worker's leases, one table for the fleet, each claim and commit counted.
struct Leases {
    net: Arc<Net>,
    by: usize,
    table: Arc<commonty_storage::repair::LocalArbiter>,
}

impl commonty_storage::repair::Arbiter for Leases {
    fn claim(&self, lease: &commonty_storage::repair::Lease, by: u64, target: u64, seen_gen: u64, now: u64) -> bool {
        self.net.st.lock().unwrap().requests[self.by].worker += 1;
        self.table.claim(lease, by, target, seen_gen, now)
    }
    fn commit(&self, lease: &commonty_storage::repair::Lease, by: u64, now: u64) -> Option<commonty_storage::repair::Receipt> {
        self.net.st.lock().unwrap().requests[self.by].worker += 1;
        self.table.commit(lease, by, now)
    }
    fn trusts(&self, r: &commonty_storage::repair::Receipt) -> bool {
        self.table.trusts(r)
    }
}

// the same leases, for a box of 0.46: its types are its own
struct OldLeases {
    net: Arc<Net>,
    by: usize,
    table: Arc<commonty_storage::repair::LocalArbiter>,
    signer: SigningKey,
}

// 0.46 names a piece by its stripe alone. The Worker counts those leases apart
// from the ones by id (docs/design/addresses.md, Mixed releases), which the
// empty id does here
fn new_lease(l: &old::Lease) -> commonty_storage::repair::Lease {
    commonty_storage::repair::Lease { owner: l.owner, bundle: l.bundle, k: l.k, m: l.m, piece: l.piece, id: [0; 32], root: [0; 32], piece_len: 0 }
}

// the same receipt in the form 0.46 reads, naming the stripe
fn by_stripe(l: &old::Lease, place: u64, gen: u64, by: [u8; 32], sig: [u8; 64]) -> commonty_storage::repair::Receipt {
    let stripe = commonty_storage::repair::StripePiece { bundle: l.bundle, k: l.k, m: l.m, piece: l.piece };
    commonty_storage::repair::Receipt { owner: l.owner, id: [0; 32], place, gen, by, sig, stripe: Some(stripe) }
}

impl old::Arbiter for OldLeases {
    fn claim(&self, l: &old::Lease, by: u64, target: u64, seen_gen: u64, now: u64) -> bool {
        use commonty_storage::repair::Arbiter;
        self.net.st.lock().unwrap().requests[self.by].worker += 1;
        self.table.claim(&new_lease(l), by, target, seen_gen, now)
    }
    fn commit(&self, l: &old::Lease, by: u64, now: u64) -> Option<old::Receipt> {
        use commonty_storage::repair::Arbiter;
        use ed25519_dalek::Signer;
        self.net.st.lock().unwrap().requests[self.by].worker += 1;
        let r = self.table.commit(&new_lease(l), by, now)?;
        let p = by_stripe(l, r.place, r.gen, r.by, r.sig).stripe.expect("by stripe");
        let sig = self.signer.sign(&commonty_storage::repair::Receipt::stripe_message(&l.owner, &p, r.place, r.gen)).to_bytes();
        Some(old::Receipt { lease: *l, place: r.place, gen: r.gen, by: r.by, sig })
    }
    fn trusts(&self, r: &old::Receipt) -> bool {
        use commonty_storage::repair::Arbiter;
        by_stripe(&r.lease, r.place, r.gen, r.by, r.sig).signed_by(&self.signer.verifying_key().to_bytes()) && r.by == self.signer.verifying_key().to_bytes()
    }
}

/// What a round said, in either version's words.
#[derive(Clone, Copy, Debug, Default)]
pub struct Said {
    pub waiting: usize,
    pub stuck: usize,
    pub no_room: usize,
    pub bad_pieces: usize,
    pub rebuilt: usize,
    pub removed: usize,
    /// doubles the box says are known and kept (the fix's report)
    pub doubles: usize,
    pub unhoused: usize,
    pub held: usize,
}

#[allow(dead_code)] // for a tree without the fix
trait NoUrgent {
    fn urgent_batch(&self) -> Option<(commonty_storage::repair::Report, std::time::Duration)> {
        None
    }
}
impl NoUrgent for Repairer {}

// a count only some trees' reports have
fn counted(r: &commonty_storage::repair::Report, field: &str) -> usize {
    let text = format!("{r:?}");
    let after = text.split_once(&format!(" {field}: ")).map_or("", |x| x.1);
    after.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

struct OldBox {
    stores: Vec<Arc<dyn PieceStore>>,
    seen: HashMap<u64, u64>,
    throttle: old::Throttle,
    arbiter: OldLeases,
    started: Option<u64>,
    last_round: u64,
}

struct Node {
    new: Repairer,
    old: Option<OldBox>,
    next: u64,
    behind: Option<u64>,
    alerted: [bool; 3],
    last: Said,
}

pub struct Fleet {
    pub net: Arc<Net>,
    nodes: Vec<Node>,
    keys: Vec<SigningKey>,
    owner: [u8; 32],
    table: Arc<commonty_storage::repair::LocalArbiter>,
    device: Option<commonty_storage::Client>,
    /// (seconds in, box) of each alert mail the Worker would send
    pub mails: Vec<(u64, usize)>,
    pub rounds: u64,
    pub rebuilt_urgently: usize,
    most_waiting: usize,
    /// the most doubles any box said are known and kept
    pub said_doubles: usize,
    state: tempfile::TempDir,
}

fn key(seed: u64, i: u64) -> SigningKey {
    let mut h = blake3::Hasher::new();
    h.update(&seed.to_le_bytes());
    h.update(&i.to_le_bytes());
    SigningKey::from_bytes(h.finalize().as_bytes())
}

impl Fleet {
    /// `cfg.boxes` boxes holding `cfg.stripes` stripes of 2+1, each piece on a
    /// box of its own, everything whole.
    pub fn new(seed: u64, cfg: Config) -> Fleet {
        Fleet::build(seed, cfg, false)
    }

    /// The same, but the stripes are files the real client saved, one each, so
    /// that the owner's device can sync afterwards. Keys are random.
    pub fn saved_by_the_client(seed: u64, cfg: Config) -> Fleet {
        Fleet::build(seed, cfg, true)
    }

    fn build(seed: u64, cfg: Config, client: bool) -> Fleet {
        assert!(cfg.boxes >= 3 && cfg.old.len() == cfg.boxes);
        let mut rng = Rng(seed);
        let n = cfg.boxes;
        let keys: Vec<SigningKey> = (0..n).map(|i| key(seed, i as u64)).collect();
        let owner = key(seed, u64::MAX);
        let mut owner_pk = owner.verifying_key().to_bytes();
        let clock = Arc::new(AtomicU64::new(START));
        sim_clock::set(Some(clock.clone()));
        commonty_storage::repair::sim_chance::seed(Some(seed));
        let disks: Vec<Arc<MemStore>> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let home = cfg.home.clone();
        let place = |i: usize| commonty_storage_net::config::place_for(&keys[i].verifying_key().to_bytes(), "r", &format!("h{}", home[i]), &format!("b{i}"));

        let net = Arc::new(Net {
            clock,
            disks,
            bundles: Mutex::new(HashMap::new()),
            st: Mutex::new(State {
                millis: 0,
                asked: HashMap::new(),
                now: START,
                down: vec![None; n + 1],
                faults: Vec::new(),
                requests: vec![Requests::default(); n + 1],
                mail: HashMap::new(),
                holders: HashMap::new(),
                lost: BTreeMap::new(),
                safe_after: Vec::new(),
                violations: Vec::new(),
                old_records: HashMap::new(),
            }),
            cfg,
        });

        let shm = std::path::Path::new("/dev/shm");
        let state = if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.unwrap();
        let table = Arc::new(commonty_storage::repair::LocalArbiter::from_seed(*blake3::hash(&seed.to_le_bytes()).as_bytes()));
        let mut device = None;
        if client {
            let (mut c, _) = commonty_storage::Client::init(&state.path().join("device"), "sim").unwrap();
            c.clock = Some(START);
            // as with the Worker: its key is how a device trusts a receipt
            c.set_worker_key(table.key()).unwrap();
            for i in 0..n {
                let link: Arc<dyn PieceStore> = Arc::new(Scoped::new(Arc::new(Budgeted { link: Link { net: net.clone(), from: n, to: i }, budget: None }), &c.owner()));
                let p = place(i);
                c.attach(p.id, "r", &format!("h{i}"), &format!("b{i}"), link);
            }
            for s in 0..net.cfg.stripes {
                c.put(&format!("f{s}"), &[s as u8; 64]).unwrap();
                c.sync().unwrap();
            }
            owner_pk = c.owner();
            device = Some(c);
        } else {
            let mut bundles = net.bundles.lock().unwrap();
            let mut holders = HashMap::new();
        for s in 0..net.cfg.stripes {
            let bundle: Hash = *blake3::hash(&[seed.to_le_bytes(), (s as u64).to_le_bytes()].concat()).as_bytes();
            bundles.insert(bundle, s);
            let (piece_len, files) = commonty_storage::pipeline::pieces(&bundle, &vec![s as u8; 2 * net.cfg.piece], 2, 1).unwrap();
            let mut at: Vec<usize> = Vec::new();
            while at.len() < 3 {
                let b = rng.below(n as u64) as usize;
                if !at.contains(&b) {
                    at.push(b);
                }
            }
            let mut st = Stripe {
                bundle,
                k: 2,
                m: 1,
                piece_len,
                len: 2 * net.cfg.piece as u64,
                fingerprints: files.iter().map(|f| f.fingerprint).collect(),
                roots: files.iter().map(|f| f.root).collect(),
                signer: [0; 32],
                signature: [0; 64],
                rev: 1,
                holders: at.iter().enumerate().map(|(i, &b)| Holder { piece: i as u64, place: place(b).id, gen: 0 }).collect(),
            };
            st.sign(&owner);
            let record = st.encode();
            for (i, &b) in at.iter().enumerate() {
                let disk = Scoped::new(net.disks[b].clone(), &owner_pk);
                disk.put(&piece_name(&bundle, 2, 1, i as u32), &files[i].file).unwrap();
                disk.put(&stripe_name(&bundle, 2, 1), &record).unwrap();
                holders.insert((s, i as u32), vec![b]);
            }
        }

            net.st.lock().unwrap().holders = holders;
        }
        if client {
            // the client's own writes noted who holds what
            let mut st = net.st.lock().unwrap();
            st.violations.clear();
            st.asked.clear();
        }
        let mut fleet = Fleet { net, nodes: Vec::new(), keys, owner: owner_pk, table, device, mails: Vec::new(), rounds: 0, rebuilt_urgently: 0, most_waiting: 0, said_doubles: 0, state };
        for me in 0..n {
            let new = fleet.repairer(me);
            let net = fleet.net.clone();
            // a box of 0.46 has no budget of its own
            let old = net.cfg.old[me].map(|_| OldBox {
                stores: fleet.order(me).iter().map(|&j| fleet.link(me, j, None)).collect(),
                seen: HashMap::new(),
                throttle: old::Throttle::new(new.cfg.repair_rate),
                arbiter: OldLeases { net: net.clone(), by: me, table: fleet.table.clone(), signer: SigningKey::from_bytes(blake3::hash(&seed.to_le_bytes()).as_bytes()) },
                started: None,
                last_round: 0,
            });
            let next = START + rng.below(net.cfg.every);
            fleet.nodes.push(Node { new, old, next, behind: None, alerted: [false; 3], last: Said::default() });
        }
        fleet
    }

    // this box first, then the others: the order its stores are in
    fn order(&self, me: usize) -> Vec<usize> {
        std::iter::once(me).chain((0..self.net.cfg.boxes).filter(|&j| j != me)).collect()
    }

    fn link(&self, from: usize, to: usize, budget: Option<Arc<RelayBudget>>) -> Arc<dyn PieceStore> {
        Arc::new(Budgeted { link: Link { net: self.net.clone(), from, to }, budget })
    }

    // a box's daemon as it starts
    fn repairer(&self, me: usize) -> Repairer {
        let order = self.order(me);
        let peers: Vec<String> = order[1..]
            .iter()
            .map(|&j| format!(r#"{{"key":"{}","region":"r","home":"h{h}","name":"b{j}","addrs":["10.0.0.1:1"]}}"#, hex(&self.keys[j].verifying_key().to_bytes()), h = self.net.cfg.home[j]))
            .collect();
        let dir = self.state.path().join(me.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let config: BoxConfig = config(&format!(
            r#"{{"listen":"127.0.0.1:1","data":{d},"state_dir":{d},"key_file":{d},"name":"b{me}","region":"r","home":"h{h}","owners":["{o}"],"peers":[{p}]}}"#,
            d = format_args!("{:?}", dir.display().to_string()),
            o = hex(&self.owner),
            h = self.net.cfg.home[me],
            p = peers.join(",")
        ));
        let mut config = config;
        config.repair_rate = if self.net.cfg.piece > 32 { config.repair_rate / SCALE } else { config.repair_rate };
        let budget = self.net.cfg.relay.then(|| Arc::new(RelayBudget::new(BOX)));
        let stores: Vec<Arc<dyn PieceStore>> = order.iter().map(|&j| self.link(me, j, if j == me { None } else { budget.clone() })).collect();
        // the round asks this budget what it may begin, the links take from it
        let frames = budget.unwrap_or_else(|| Arc::new(RelayBudget::new(BOX)));
        let mut new = Repairer::new(&config, &self.keys[me], stores[0].clone()).unwrap().with_relay_budget(frames);
        new.stores = stores;
        new.arbiter = Arc::new(Leases { net: self.net.clone(), by: me, table: self.table.clone() });
        new
    }

    /// The owner's device syncs: it signs where each piece is kept, which is
    /// what lets a box give up a double. Only for a fleet the client filled.
    pub fn owner_syncs(&mut self) -> bool {
        sim_clock::set(Some(self.net.clock.clone()));
        let now = self.net.st.lock().unwrap().now;
        self.net.clock.store(now, Relaxed);
        let Some(c) = self.device.as_mut() else { return false };
        c.clock = Some(now);
        c.sync().is_ok()
    }

    pub fn now(&self) -> u64 {
        self.net.st.lock().unwrap().now - START
    }

    pub fn fault(&self, mut f: Fault) {
        f.at += START;
        f.until = f.until.saturating_add(START);
        self.net.st.lock().unwrap().faults.push(f);
    }

    /// Box `b` answers nothing from `at` to `until`, and runs no round.
    pub fn down(&self, b: usize, at: u64, until: u64) {
        self.net.st.lock().unwrap().down[b] = Some((START + at, until.saturating_add(START)));
    }

    /// Box `b` is lost now, its disk with it. Returns how many pieces went.
    pub fn lose(&mut self, b: usize) -> usize {
        let mut st = self.net.st.lock().unwrap();
        let now = st.now;
        st.down[b] = Some((now, u64::MAX));
        let mine: Vec<(usize, u32)> = st.holders.iter().filter(|(_, h)| h.contains(&b)).map(|(k, _)| *k).collect();
        for k in &mine {
            let h = st.holders.get_mut(k).unwrap();
            h.retain(|&x| x != b);
            if h.is_empty() {
                st.lost.insert(*k, now);
            } else {
                // a copy elsewhere already
                continue;
            }
        }
        st.lost.len()
    }

    /// Every box's rounds up to `until` seconds in.
    pub fn run(&mut self, until: u64) {
        sim_clock::set(Some(self.net.clock.clone()));
        let end = START + until;
        loop {
            let b = (0..self.nodes.len()).min_by_key(|&b| (self.nodes[b].next, b)).unwrap();
            let at = self.nodes[b].next;
            if at > end {
                break;
            }
            self.net.clock.store(at, Relaxed);
            let down = {
                let mut st = self.net.st.lock().unwrap();
                st.now = st.now.max(at);
                st.gone(b, at)
            };
            let every = self.net.cfg.every;
            if down {
                self.nodes[b].next = at + every;
                continue;
            }
            let old = self.net.cfg.is_old(b, at - START);
            if !old && self.nodes[b].old.is_some() {
                // updated: the new program starts
                self.nodes[b].old = None;
                self.nodes[b].new = self.repairer(b);
            }
            let said = if old { self.old_round(b, at) } else { self.new_round(b) };
            self.rounds += 1;
            let done = self.net.clock.load(Relaxed);
            let node = &mut self.nodes[b];
            node.next = (at + every).max(done + 1);
            let next = node.next;
            let done = if old { done } else { self.between_rounds(b, next) };
            let node = &mut self.nodes[b];
            self.most_waiting = self.most_waiting.max(said.waiting);
            self.said_doubles = self.said_doubles.max(said.doubles);
            node.last = said;
            node.behind = (said.waiting > 0).then(|| node.behind.unwrap_or(done));
            let mut st = self.net.st.lock().unwrap();
            st.requests[b].worker += 1;
            st.now = st.now.max(done);
            // as the Worker's report: each thing mailed once, when it starts
            let wrong = [said.stuck > 0, said.no_room > 0, node.behind.is_some_and(|t| done - t >= BEHIND)];
            for (k, now) in wrong.iter().enumerate() {
                if *now && !node.alerted[k] {
                    self.mails.push((done - START, b));
                }
                node.alerted[k] = *now;
            }
        }
        self.net.clock.store(end, Relaxed);
        self.net.st.lock().unwrap().now = end;
    }

    // the daemon's loop between two rounds (commonty-storage-box.rs): what
    // silent boxes leave, batch by batch, until the next round is due. A tree
    // without it has nothing to do (NoUrgent)
    fn between_rounds(&mut self, b: usize, next: u64) -> u64 {
        #[allow(unused_imports)]
        use NoUrgent;
        while self.net.clock.load(Relaxed) < next {
            let node = &mut self.nodes[b];
            node.new.peers.forget();
            let Some((r, pause)) = node.new.urgent_batch() else { break };
            self.rebuilt_urgently += r.rebuilt;
            self.net.clock.fetch_add(pause.as_secs().max(1), Relaxed);
        }
        self.net.clock.load(Relaxed)
    }

    fn new_round(&mut self, b: usize) -> Said {
        let node = &mut self.nodes[b];
        // the answers a daemon keeps for half a minute of real time; how long
        // each peer has been silent stays
        node.new.peers.forget();
        let r = node.new.round();
        Said { waiting: r.waiting, stuck: r.stuck, no_room: r.no_room, bad_pieces: r.bad_pieces, rebuilt: r.rebuilt, removed: r.removed, doubles: counted(&r, "doubles"), unhoused: counted(&r, "unhoused"), held: counted(&r, "held") }
    }

    // v0.46's round (service.rs): ask every box for its free space, call a box
    // silent for as long as since it last answered, and go through every stripe
    fn old_round(&mut self, b: usize, now: u64) -> Said {
        let owner = self.owner;
        let n = self.net.cfg.boxes;
        let node = &mut self.nodes[b];
        let places = node.new.places.clone();
        let old = node.old.as_mut().unwrap();
        let started = *old.started.get_or_insert(now);
        let mut places = places;
        for (i, p) in places.iter_mut().enumerate().take(n) {
            let free = old.stores[i].free().ok();
            p.up = free.is_some();
            p.free = free.unwrap_or(0);
            if p.up {
                old.seen.insert(p.id, now);
            }
        }
        let t = self.net.clock.load(Relaxed);
        let seen = old.seen.clone();
        let silence = |place: u64| t.saturating_sub(seen.get(&place).copied().unwrap_or(started));
        let full = old::FullCheck { since: old.last_round, every: old::WEEK };
        old.last_round = t;
        let space = old::Fleet {
            places,
            stores: old.stores.iter().map(|s| Some(Arc::new(Scoped::new(s.clone(), &owner)) as Arc<dyn PieceStore>)).collect(),
        };
        let signers = commonty_storage_net::service::signers_in(&Scoped::new(old.stores[0].clone(), &owner), &owner);
        let helpers = old::Helpers { arbiter: &old.arbiter, throttle: &old.throttle, now: t, full };
        let r = old::run_box(&space, 0, &signers, &silence, &helpers);
        Said { waiting: r.waiting, stuck: r.stuck, no_room: r.no_room, bad_pieces: r.bad_pieces, rebuilt: r.rebuilt, removed: r.removed, doubles: 0, unhoused: 0, held: 0 }
    }

    /// What box `b`'s last round said.
    pub fn said(&self, b: usize) -> Said {
        self.nodes[b].last
    }

    pub fn violations(&self) -> Vec<Violation> {
        self.net.st.lock().unwrap().violations.clone()
    }

    /// Seconds from the loss of each rebuilt piece's box to its new copy,
    /// shortest first, and how many are still not rebuilt.
    pub fn safety(&self) -> (Vec<u64>, usize) {
        let st = self.net.st.lock().unwrap();
        let mut t: Vec<u64> = st.safe_after.iter().map(|x| x.1).collect();
        t.sort_unstable();
        (t, st.lost.len())
    }

    /// Pieces held by more than one box.
    pub fn doubles(&self) -> usize {
        self.net.st.lock().unwrap().holders.values().filter(|h| h.len() > 1).count()
    }

    /// The doubles that may not stay. One kind may (storage.md): two copies
    /// where the owner's record keeps the one on the lower box.
    pub fn bad_doubles(&self) -> usize {
        let st = self.net.st.lock().unwrap();
        let bundles = self.net.bundles.lock().unwrap();
        let place = |b: usize| commonty_storage_net::config::place_for(&self.keys[b].verifying_key().to_bytes(), "r", &format!("h{b}"), &format!("b{b}")).id;
        let by_stripe: HashMap<usize, Hash> = bundles.iter().map(|(h, s)| (*s, *h)).collect();
        st.holders
            .iter()
            .filter(|(_, h)| h.len() > 1)
            .filter(|((stripe, piece), h)| {
                let name = commonty_storage::stripe::keep_name(&by_stripe[stripe], 2, 1);
                let newest = h
                    .iter()
                    .filter_map(|&b| Scoped::new(self.net.disks[b].clone(), &self.owner).get(&name).ok())
                    .filter_map(|bytes| commonty_storage::stripe::Keep::decode(&bytes).ok())
                    .max_by_key(|k| k.rev);
                let lower = h.iter().map(|&b| place(b)).min();
                let kept = newest.and_then(|k| k.kept.iter().filter(|x| x.piece == *piece as u64).map(|x| x.place).max());
                h.len() > 2 || kept != lower
            })
            .count()
    }

    /// Of the stripes not whole on boxes that are up now: how many have no
    /// spare though a box that is up could take the piece, how many have none
    /// and nowhere to go, and how many are past reading.
    pub fn exposed(&self) -> (usize, usize, usize) {
        let st = self.net.st.lock().unwrap();
        let up = |b: usize| !st.gone(b, st.now);
        let boxes_up = (0..self.net.cfg.boxes).filter(|&b| up(b)).count();
        let mut left: HashMap<usize, (std::collections::BTreeSet<u32>, std::collections::BTreeSet<usize>)> = HashMap::new();
        for s in 0..self.net.cfg.stripes {
            left.insert(s, Default::default());
        }
        for (&(s, piece), on) in &st.holders {
            for &b in on.iter().filter(|&&b| up(b)) {
                let e = left.entry(s).or_default();
                e.0.insert(piece);
                e.1.insert(b);
            }
        }
        let (mut bare, mut homeless, mut lost) = (0, 0, 0);
        for (pieces, on) in left.values() {
            match pieces.len() {
                0 | 1 => lost += 1,
                2 if boxes_up > on.len() => bare += 1,
                2 => homeless += 1,
                _ => {}
            }
        }
        (bare, homeless, lost)
    }

    pub fn requests(&self) -> Vec<Requests> {
        self.net.st.lock().unwrap().requests.clone()
    }

    /// The most any round said was left waiting.
    pub fn waiting(&self) -> usize {
        self.most_waiting
    }
}

fn config(json: &str) -> BoxConfig {
    serde_json::from_str(json).expect("box config")
}
