//! The owner's keep records (`Keep`: where each piece of a stripe is kept),
//! worked out beside the client: a pass holds what it needs of a read copy,
//! asks the boxes and gives them the records itself. A stripe is done again
//! when its catalog record, the account or the boxes that answer for it
//! changed, or after an hour; what is done is noted as it goes.
use crate::boxes::{not_asked, PieceStore};
use crate::client::Client;
use crate::folder::Dir;
use crate::keys::{DeviceKey, Signers};
use crate::repair::{self, Arbiter};
use crate::stripe::{hex, keep_name, stripe_name, Keep, Stripe};
use commonty_storage_core::durable::Holder;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FILE: &str = "keeps-signed";
// every stripe at least this often (seconds)
const AGAIN: u64 = 3600;
// what is done is written down at most this often while a pass runs
const NOTE: Duration = Duration::from_secs(2);
// a box that did not answer for this many stripes is away for the pass
const UNHEARD: usize = 3;
// the boxes that answered no read at the last pass that asked them: a line a
// box, its place, how often in a row, and when it is tried again
const QUIET: &str = "keeps-quiet";
// the first pause (seconds), doubled each time up to AGAIN
const PAUSE: u64 = 60;
// from this many stripes on, each box is asked for its receipts' names once
const LISTED: usize = 8;

type Stores = HashMap<u64, Arc<dyn PieceStore>>;

// a box's answer (it has no such file, or will not say), not the want of one
fn answered(e: &std::io::Error) -> bool {
    !not_asked(e) && crate::round::answered(e)
}

// what one stripe asks; a call without an answer is noted, and nothing is
// signed on it
struct Asks<'a> {
    // the boxes there as the stripe was begun; another counts as away
    stores: Stores,
    // the receipts each box has, when it said
    receipts: Option<&'a HashMap<u64, HashSet<String>>>,
    unheard: Cell<Option<u64>>,
    // the records it was worked out from
    read: RefCell<HashSet<Vec<u8>>>,
}

// whether the box itself said this: one not asked (the relay's budget, a
// change that went first) told nothing
fn told(e: &std::io::Error) -> bool {
    answered(e) && !crate::boxes::not_asked(e)
}

impl Asks<'_> {
    fn get(&self, place: &u64, name: &str) -> Option<Vec<u8>> {
        if self.unheard.get().is_some() {
            return None;
        }
        match self.stores.get(place)?.get(name) {
            Ok(b) => Some(b),
            Err(e) => {
                if !told(&e) {
                    self.unheard.set(Some(*place));
                }
                None
            }
        }
    }
    fn receipt(&self, place: &u64, name: &str) -> Option<Vec<u8>> {
        if self.receipts.and_then(|r| r.get(place)).is_some_and(|names| !names.contains(name)) {
            return None;
        }
        self.get(place, name)
    }
    fn whole(&self, place: &u64, st: &Stripe, piece: u32) -> bool {
        let name = crate::stripe::piece_name(&st.bundle, st.k, st.m, piece);
        self.get(place, &name).is_some_and(|f| repair::good_bytes(&f, st, piece).is_some())
    }
}

// one stripe done: its record in the catalog then, when, the places it
// concerns, those of them that answered, and the account's head
#[derive(Clone, PartialEq, Eq)]
struct Mark {
    record: String,
    at: u64,
    places: BTreeSet<u64>,
    answered: BTreeSet<u64>,
    // how often in a row a box did not take the record (2: that often or more)
    refused: u8,
    head: String,
}

fn record_of(st: &Stripe) -> String {
    blake3::hash(&st.encode()).to_hex()[..32].to_string()
}

fn numbers(p: &BTreeSet<u64>) -> String {
    p.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

type Marks = BTreeMap<String, Mark>;

// the account's head as a mark names it (`Account::head`, in hex)
const HEAD: usize = 80;

// a line a stripe, its last word of a fixed length: one cut short by a stop
// is passed over and the stripe done again
fn read_marks(dir: &Dir) -> Marks {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    let set = |s: &str| s.split(',').filter(|p| !p.is_empty()).map(|p| p.parse().ok()).collect::<Option<BTreeSet<u64>>>();
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            let [name, record, at, places, answered, refused, head] = w[..] else { return None };
            let mark = Mark { record: record.into(), at: at.parse().ok()?, places: set(places)?, answered: set(answered)?, refused: refused.parse().ok()?, head: head.into() };
            (mark.head.len() == HEAD).then(|| (name.to_string(), mark))
        })
        .collect()
}

fn write_marks(dir: &Dir, marks: &Marks) {
    let mut text = String::new();
    for (name, m) in marks {
        text.push_str(&format!("{name} {} {} {} {} {} {}\n", m.record, m.at, numbers(&m.places), numbers(&m.answered), m.refused, m.head));
    }
    if let Ok(_turn) = dir.writing() {
        let _ = std::fs::write(dir.join(FILE), text);
    }
}

// place: how often in a row it did not answer, and until when it is left out
type Quiet = BTreeMap<u64, (u32, u64)>;

// None: the file is there but could not be read, so it is neither used nor
// written over; only a missing one is no box left out
fn read_quiet(dir: &Dir) -> Option<Quiet> {
    let bytes = match crate::kept::read(&dir.join(QUIET)) {
        Ok(bytes) => bytes.unwrap_or_default(),
        Err(_) => return None,
    };
    let text = String::from_utf8_lossy(&bytes);
    Some(text.lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            Some((w.next()?.parse().ok()?, (w.next()?.parse().ok()?, w.next()?.parse().ok()?)))
        })
        .collect())
}

fn write_quiet(dir: &Dir, quiet: &Quiet) {
    let text: String = quiet.iter().map(|(p, (n, until))| format!("{p} {n} {until}\n")).collect();
    if let Ok(_turn) = dir.writing() {
        let _ = std::fs::write(dir.join(QUIET), text);
    }
}

fn pause(times: u32) -> u64 {
    PAUSE.saturating_mul(1 << (times - 1).min(10)).min(AGAIN)
}

// A box quiet at the last look is no answering one, however it answers for its
// room: left out until its pause is over, then asked for one record, and only
// an answer to that brings it back
fn leave_quiet(dir: &Dir, stores: &mut Stores, stripes: &[Stripe], at: u64) {
    let Some(mut quiet) = read_quiet(dir) else { return };
    let before = quiet.clone();
    quiet.retain(|place, (times, until)| {
        let Some(store) = stores.get(place) else { return true };
        // a clock set back leaves no box out for longer than a pause
        if at < *until && *until - at <= AGAIN {
            stores.remove(place);
            return true;
        }
        let Some(st) = stripes.iter().find(|st| st.holders.iter().any(|h| h.place == *place)) else { return false };
        if store.get(&keep_name(&st.bundle, st.k, st.m)).map_or_else(|e| told(&e), |_| true) {
            return false;
        }
        *times = times.saturating_add(1);
        *until = at.saturating_add(pause(*times));
        stores.remove(place);
        true
    });
    if quiet != before {
        write_quiet(dir, &quiet);
    }
}

// How far above the account's own records one that no key of it signed may
// stand and still be passed: a branch taken back is a few above. A number past
// it is a box's invention, and going above it would leave no revision for a
// later decision
pub(crate) const NEAR: u64 = 1 << 32;

// The highest revision there: a box takes no record below the one it holds,
// whoever signed that, a device revoked since too
pub(crate) fn top(records: &[Keep], ever: &Signers) -> u64 {
    let ours = records.iter().filter(|kp| kp.valid(ever)).map(|kp| kp.rev).max().unwrap_or(0);
    records.iter().map(|kp| kp.rev).filter(|r| *r <= ours.saturating_add(NEAR)).max().unwrap_or(0)
}

// how a stripe's turn ended
enum End {
    // every box concerned that answers has the record; whether one was signed
    Done(bool, BTreeSet<u64>),
    // a box answered that it does not take it
    Refused(BTreeSet<u64>),
    // a box did not answer, or a newer decision came meanwhile
    Again,
}

struct Decision {
    st: Stripe,
    kept: Vec<Holder>,
    rev: u64,
    seen: Vec<u64>,
}

/// The stripes whose keep record is due, to be done by `step` on as many
/// threads as wanted. Nothing of the client is held
pub struct Keeps {
    stores: Stores,
    device: Arc<dyn DeviceKey>,
    signers: Signers,
    // and those the account had before
    ever: Signers,
    owner: [u8; 32],
    worker_key: Option<[u8; 32]>,
    arbiter: Arc<dyn Arbiter>,
    head: String,
    at: u64,
    // with none due: when the oldest record is to be signed again
    until: u64,
    due: Vec<Stripe>,
    receipts: Option<HashMap<u64, HashSet<String>>>,
    next: AtomicUsize,
    done: AtomicUsize,
    signed: AtomicUsize,
    waiting: AtomicUsize,
    unheard: Mutex<BTreeMap<u64, usize>>,
    marks: Mutex<(Marks, Instant)>,
    dir: Dir,
    ended: Option<Arc<AtomicBool>>,
}

impl Client {
    /// The keep records due now, asked of this client or its read copy
    pub fn keeps_due(&self) -> Keeps {
        self.keeps(false)
    }

    pub(crate) fn keeps(&self, all: bool) -> Keeps {
        self.keeps_of(all, answering(&self.stores))
    }

    // as `keeps_due`, with the boxes that answer already known
    pub(crate) fn keeps_among(&self, stores: Stores) -> Keeps {
        self.keeps_of(false, stores)
    }

    fn keeps_of(&self, all: bool, mut stores: Stores) -> Keeps {
        let stripes: Vec<Stripe> = self.cat.bundles.values().filter_map(|b| b.stripe.clone()).collect();
        let (at, head) = (self.now(), hex(&self.account().head()));
        // a pass asked for by hand asks them all
        if !all {
            leave_quiet(&self.dir, &mut stores, &stripes, at);
        }
        let mut marks = read_marks(&self.dir);
        let names: HashSet<String> = stripes.iter().map(|st| keep_name(&st.bundle, st.k, st.m)).collect();
        marks.retain(|n, _| names.contains(n));
        let mut due: Vec<Stripe> = stripes
            .into_iter()
            .filter(|st| {
                all || marks.get(&keep_name(&st.bundle, st.k, st.m)).is_none_or(|m| {
                    m.record != record_of(st)
                        || m.head != head
                        || at < m.at
                        || at - m.at >= AGAIN
                        || m.refused == 1
                        || m.places.iter().copied().filter(|p| stores.contains_key(p)).collect::<BTreeSet<_>>() != m.answered
                })
            })
            .collect();
        // and no later than a box left out for its silence is to be tried again
        let paused = read_quiet(&self.dir).into_iter().flat_map(BTreeMap::into_values).map(|(_, until)| until).filter(|until| *until > at).min();
        let until = marks.values().map(|m| m.at.saturating_add(AGAIN)).chain(paused).min().unwrap_or(at.saturating_add(AGAIN));
        // first those not done, or that failed, at the last pass
        due.sort_by_key(|st| marks.get(&keep_name(&st.bundle, st.k, st.m)).is_some_and(|m| m.at > 0 && m.refused == 0));
        let receipts = (due.len() >= LISTED).then(|| {
            stores.iter().filter_map(|(p, s)| Some((*p, s.list("receipts/").ok()?.into_iter().collect()))).collect()
        });
        Keeps {
            stores,
            device: self.device_key(),
            signers: self.signers(),
            ever: self.account().signers_ever(),
            owner: self.owner(),
            worker_key: self.worker_key,
            arbiter: self.arbiter.clone(),
            head,
            at,
            until,
            due,
            receipts,
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            signed: AtomicUsize::new(0),
            waiting: AtomicUsize::new(0),
            unheard: Default::default(),
            marks: Mutex::new((marks, Instant::now())),
            dir: self.dir.clone(),
            ended: self.revoked.clone(),
        }
    }
}

// the boxes that answer now, asked side by side
fn answering(stores: &Stores) -> Stores {
    let way = crate::boxes::carried();
    std::thread::scope(|sc| {
        let asks: Vec<_> = stores.iter().map(|(p, s)| (p, s, sc.spawn(|| crate::boxes::carry_on(&way, || s.free().is_ok())))).collect();
        asks.into_iter().filter_map(|(p, s, a)| a.join().unwrap_or(false).then(|| (*p, s.clone()))).collect()
    })
}

impl Keeps {
    pub fn due(&self) -> usize {
        self.due.len()
    }

    pub fn done(&self) -> usize {
        self.done.load(SeqCst)
    }

    /// How many stripes got a new record so far
    pub fn signed(&self) -> usize {
        self.signed.load(SeqCst)
    }

    /// With no stripe due: until when that holds, as far as time goes
    pub(crate) fn none_until(&self) -> Option<u64> {
        self.due.is_empty().then_some(self.until)
    }

    /// How many stripes a box refused a second time in a row in this pass:
    /// they wait for the hourly round
    pub fn waiting(&self) -> usize {
        self.waiting.load(SeqCst)
    }

    /// The next stripe done; false when none is left or the device was
    /// locked: a later pass goes on from there
    pub fn step(&self) -> bool {
        if self.over() {
            return false;
        }
        let Some(known) = self.due.get(self.next.fetch_add(1, SeqCst)) else { return false };
        let silent = self.unheard.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let there = |p: &u64| silent.get(p).is_none_or(|n| *n < UNHEARD);
        let asks = Asks {
            stores: self.stores.iter().filter(|(p, _)| there(p)).map(|(p, s)| (*p, s.clone())).collect(),
            receipts: self.receipts.as_ref(),
            unheard: Cell::new(None),
            read: Default::default(),
        };
        let name = keep_name(&known.bundle, known.k, known.m);
        match self.decide(&asks, known).map_or(End::Again, |d| self.give(&asks, known, d)) {
            End::Done(wrote, places) => {
                self.done.fetch_add(1, SeqCst);
                self.signed.fetch_add(wrote as usize, SeqCst);
                self.note(&asks, known, places, 0);
            }
            // the next pass goes by what that box holds now; refused then
            // too, the stripe waits for the hourly round
            End::Refused(places) => {
                let before = self.marks.lock().unwrap_or_else(|e| e.into_inner()).0.get(&name).map_or(0, |m| m.refused);
                self.waiting.fetch_add((before == 1) as usize, SeqCst);
                self.note(&asks, known, places, (before + 1).min(2));
            }
            End::Again => {
                let mut m = self.marks.lock().unwrap_or_else(|e| e.into_inner());
                match m.0.get_mut(&name) {
                    Some(m) if m.refused > 0 => m.at = 0,
                    _ => drop(m.0.remove(&name)),
                }
                drop(m);
                if let Some(p) = asks.unheard.get() {
                    let mut unheard = self.unheard.lock().unwrap_or_else(|e| e.into_inner());
                    let times = unheard.entry(p).or_default();
                    *times += 1;
                    if *times == UNHEARD && !self.over() {
                        if let Some(mut quiet) = read_quiet(&self.dir) {
                            quiet.entry(p).or_insert((1, self.at.saturating_add(pause(1))));
                            write_quiet(&self.dir, &quiet);
                        }
                    }
                }
            }
        }
        true
    }

    /// What is done so far written down, while the sitting lasts
    pub fn save(&self) {
        if self.over() {
            return;
        }
        let mut m = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        write_marks(&self.dir, &m.0);
        m.1 = Instant::now();
    }

    fn over(&self) -> bool {
        self.ended.as_ref().is_some_and(|e| e.load(SeqCst))
    }

    fn note(&self, asks: &Asks, known: &Stripe, places: BTreeSet<u64>, refused: u8) {
        let answered = places.iter().copied().filter(|p| asks.stores.contains_key(p)).collect();
        let mark = Mark { record: record_of(known), at: self.at, places, answered, refused, head: self.head.clone() };
        let mut m = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        m.0.insert(keep_name(&known.bundle, known.k, known.m), mark);
        if m.1.elapsed() >= NOTE && !self.over() {
            write_marks(&self.dir, &m.0);
            m.1 = Instant::now();
        }
    }

    // The owner decides where each piece is kept, and only that lets a box
    // drop a copy, only for a higher place (core::repair::give_way_to). The
    // decision rests on the owner's own facts: its last signed record and
    // copies it checks whole itself; never a receipt or a box's list. Of the
    // places the last record keeps a piece at, the highest whole one stays,
    // with those that do not answer (they may come back whole); a place it
    // did not keep comes in only when none of them is whole, the highest that
    // checks out. With no earlier record every listed place is kept.
    fn decide(&self, asks: &Asks, known: &Stripe) -> Option<Decision> {
        let st = self.freshest(asks, known);
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        let name = keep_name(&st.bundle, st.k, st.m);
        // the boxes the stripe lists, and those a record of the owner keeps a
        // piece at: the new record goes to them too
        let mut records: Vec<(u64, Keep)> = Vec::new();
        let (mut ask, mut asked) = (places.clone(), BTreeSet::new());
        while let Some(p) = ask.pop_first() {
            asked.insert(p);
            let Some(bytes) = asks.get(&p, &name) else { continue };
            let Some(kp) = self.record(&st, &bytes) else { continue };
            if kp.valid(&self.signers) {
                ask.extend(kp.kept.iter().map(|h| h.place).filter(|p| !asked.contains(p)));
            }
            asks.read.borrow_mut().insert(bytes);
            records.push((p, kp));
        }
        // of two of one revision, that of a box the stripe lists
        records.sort_by_key(|(p, _)| (places.contains(p), *p));
        let records: Vec<Keep> = records.into_iter().map(|(_, kp)| kp).collect();
        let top = top(&records, &self.ever);
        let last = records.into_iter().filter(|kp| kp.valid(&self.signers)).max_by_key(|kp| kp.rev);
        let mut kept: Vec<Holder> = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        for i in 0..st.n() as u64 {
            // the newest rebuild of the piece this device has seen, for the
            // Worker: only receipts the Worker signed (or, with no Worker,
            // this device's own arbiter), so a box cannot plant one; with
            // no key known, 0. It does not enter the choice below
            let rname = repair::receipt_name(&st.bundle, st.k, st.m, i);
            seen.push(
                places
                    .iter()
                    .filter_map(|p| repair::Receipt::decode(&asks.receipt(p, &rname)?).ok())
                    .filter(|r| repair::Lease::of(self.owner, &st, i).is_some_and(|l| r.matches(&l)))
                    .filter(|r| match &self.worker_key {
                        Some(k) => r.signed_by(k),
                        None => self.arbiter.trusts(r),
                    })
                    .map(|r| r.gen)
                    .max()
                    .unwrap_or(0),
            );
            let listed: BTreeSet<u64> = st.holders.iter().filter(|h| h.piece == i).map(|h| h.place).collect();
            let at = |p: u64| Holder { piece: i, place: p, gen: 0 };
            let Some(last) = last.as_ref() else {
                kept.extend(listed.into_iter().map(at));
                continue;
            };
            let before: BTreeSet<u64> = last.kept.iter().filter(|h| h.piece == i).map(|h| h.place).collect();
            let all: BTreeSet<u64> = before.union(&listed).copied().collect();
            let chosen = if all.len() < 2 {
                None
            } else {
                // a place already keeping another piece of the stripe comes
                // last: two pieces kept on one box is no spread, and the
                // recovery commit would place the piece elsewhere again,
                // round after round, while this record lets it go there
                let others: BTreeSet<u64> = kept.iter().chain(st.holders.iter().filter(|h| h.piece != i)).map(|h| h.place).collect();
                let pick = |free_only: bool| {
                    let fits = |p: &u64| (!free_only || !others.contains(p)) && asks.whole(p, &st, i as u32);
                    before.iter().rev().copied().find(&fits).or_else(|| listed.iter().rev().copied().find(|p| !before.contains(p) && fits(p)))
                };
                pick(true).or_else(|| pick(false)).map(|c| {
                    let mut keep: BTreeSet<u64> = before.iter().copied().filter(|p| !asks.stores.contains_key(p)).collect();
                    keep.insert(c);
                    keep
                })
            };
            kept.extend(chosen.unwrap_or(all).into_iter().map(at));
        }
        asks.unheard.get().is_none().then(|| Decision { st, kept, rev: top.saturating_add(1), seen })
    }

    // a record of this stripe, whoever signed it
    fn record(&self, st: &Stripe, bytes: &[u8]) -> Option<Keep> {
        Keep::decode(bytes).ok().filter(|kp| (kp.bundle, kp.k, kp.m) == (st.bundle, st.k, st.m))
    }

    fn freshest(&self, asks: &Asks, known: &Stripe) -> Stripe {
        let name = stripe_name(&known.bundle, known.k, known.m);
        let mut best = known.clone();
        for p in asks.stores.keys() {
            if let Some(b) = asks.get(p, &name) {
                crate::client::join_holders(&mut best, &b, known, &self.signers);
            }
        }
        best
    }

    // The record on every box concerned that does not say the same already.
    // Refused when a box did not take it: it holds a higher revision than was
    // known here, whose signer may not count
    fn give(&self, asks: &Asks, known: &Stripe, d: Decision) -> End {
        let name = keep_name(&d.st.bundle, d.st.k, d.st.m);
        let places: BTreeSet<u64> = d.st.holders.iter().chain(&d.kept).chain(&known.holders).map(|h| h.place).collect();
        let to: BTreeSet<u64> = d.st.holders.iter().chain(&d.kept).map(|h| h.place).collect();
        let mut put = Vec::new();
        for p in to.iter().filter(|p| asks.stores.contains_key(p)) {
            let bytes = asks.get(p, &name);
            let old = bytes.as_ref().and_then(|b| self.record(&d.st, b));
            let new = bytes.is_some_and(|b| !asks.read.borrow().contains(&b));
            if asks.unheard.get().is_some() || (new && old.as_ref().is_some_and(|o| o.rev >= d.rev && o.valid(&self.signers))) {
                return End::Again;
            }
            if !old.is_some_and(|o| o.valid(&self.signers) && o.kept == d.kept && o.seen == d.seen) {
                put.push(p);
            }
        }
        if put.is_empty() {
            return End::Done(false, places);
        }
        if self.over() {
            return End::Again;
        }
        let mut keep = Keep { bundle: d.st.bundle, k: d.st.k, m: d.st.m, rev: d.rev, seen: d.seen, kept: d.kept, signer: [0; 32], signature: [0; 64] };
        keep.sign(self.device.as_ref());
        let bytes = keep.encode();
        let (mut wrote, mut taken) = (false, true);
        for p in put {
            match asks.stores[p].put(&name, &bytes) {
                Ok(()) => wrote = true,
                Err(e) => {
                    taken = false;
                    if !told(&e) {
                        asks.unheard.set(Some(*p));
                    }
                }
            }
        }
        match (taken, asks.unheard.get()) {
            (true, _) => End::Done(wrote, places),
            (false, None) => End::Refused(places),
            (false, Some(_)) => End::Again,
        }
    }
}
