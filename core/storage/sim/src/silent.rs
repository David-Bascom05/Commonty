//! A device and four boxes running the real client and the real box repair,
//! over stores that may not answer. Any call of any store, made by the device
//! or by a box (to its own store or a sibling's), may for any length of time
//! get no answer (and have landed or not), "busy", a refusal, a late answer,
//! or be answered after the caller gave up. Nothing is ever damaged, so the
//! rule is plain: no answer is never a fact about a piece. Nothing is deleted,
//! signed away or copied again for it.
use commonty_sim::{Fail, Model, Rng, Run};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::repair::{run_box, Arbiter, Fleet, FullCheck, Helpers, Lease, LocalArbiter, Quiet, Receipt, Throttle};
use commonty_storage::stripe::Keep;
use commonty_storage::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const BOXES: usize = 4;
/// no rebuild is due for a silence shorter than this
const URGENT: u64 = commonty_storage_core::repair::URGENT_AFTER;
/// the device as a caller; boxes are 0..BOXES
pub const DEVICE: u8 = BOXES as u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// nothing came back; the call was never done
    Lost,
    /// nothing came back; the call was done
    Landed,
    Busy,
    Refused,
    /// the right answer, minutes later
    Late,
    /// nothing came back, and a write is done some steps later
    After,
}

/// which calls of a store go unanswered
pub const READS: u8 = 1; // get, get_range
pub const LOOKS: u8 = 2; // exists, list, list_page, free, space
pub const WRITES: u8 = 4; // put, delete
pub const RETENTION: u8 = 8; // recovery commits, latches, certificates

/// which names they are about
pub const PIECES: u8 = 1;
pub const STRIPES: u8 = 2;
pub const KEEPS: u8 = 4;
pub const OTHERS: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silence {
    /// the caller it happens to, or every caller
    pub from: Option<u8>,
    pub on: u8,
    pub how: How,
    pub calls: u8,
    pub names: u8,
    /// for how many steps
    pub len: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// a file saved and uploaded
    Save { name: u8, size: u32 },
    Silent(Silence),
    /// every box runs its repair round
    Rounds,
    Sync,
    /// the device clears the pieces earlier uploads left
    Clean,
    Pass { secs: u32 },
    /// a box switched off, and on again: its pieces stay
    Away { on: u8 },
    Back,
    /// the arbiter does not answer
    NoArbiter { len: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// the only copy of a piece deleted
    LastCopy,
    /// something of a stripe deleted by a caller its store had not answered
    Deleted,
    /// the owner's record stopped naming a whole copy not answered for
    SignedAway,
    /// a piece copied elsewhere because reads of it went unanswered, from a
    /// box that did say how much room it has
    Copied,
    /// the same from a box that answered not even that: counted as down at
    /// once, and its piece placed again
    CopiedFromSilent,
    /// a box called a piece damaged, and none is
    CalledBad,
    /// after the faults stopped a saved file does not read back
    Unreadable,
    Panic,
}

#[derive(Default)]
struct Now {
    step: usize,
    silences: Vec<(usize, Silence)>,
    arbiter_until: usize,
    /// the step whose late answers have been waited for
    waited: usize,
    /// since when each box has been switched off
    off: [Option<u64>; BOXES],
    /// since when (caller, store, stripe) has gone unanswered
    since: BTreeMap<(u8, u8, String), u64>,
    /// (caller, store, stripe) reads not answered in this action
    unanswered: BTreeSet<(u8, u8, String)>,
    /// (caller, store, name) reads not answered in this action
    unread: BTreeSet<(u8, u8, String)>,
    /// the pieces each store held when this action began
    before: Vec<BTreeSet<String>>,
    /// deletions of this action that are wrong if the stripe is still in use
    deleted: Vec<(String, Kind, String)>,
    /// the pieces among them that no other box held
    pieces: Vec<(String, String)>,
    /// (caller, store) asked for its room and not answered in this action
    mute: BTreeSet<(u8, u8)>,
    /// writes to be done later: store, name, bytes (None: delete)
    later: Vec<(usize, u8, String, Option<Vec<u8>>)>,
    broken: Option<(Kind, String)>,
    counts: BTreeMap<&'static str, u64>,
}

trait Disk {
    /// the pieces of the stripe on this disk, on or off
    fn pieces_of(&self, stripe: &str) -> Vec<String>;
}

impl Disk for MemStore {
    fn pieces_of(&self, stripe: &str) -> Vec<String> {
        let off = self.offline.swap(false, Ordering::SeqCst);
        let mut names = self.list("pieces/").unwrap_or_default();
        self.offline.store(off, Ordering::SeqCst);
        names.retain(|n| about(n).0 == stripe);
        names
    }
}

struct World {
    raw: Vec<Arc<MemStore>>,
    now: Mutex<Now>,
    clock: AtomicU64,
}

/// the stripe a name is about, and which kind of name it is
fn about(name: &str) -> (String, u8) {
    if let Some(rest) = name.strip_prefix("pieces/") {
        let file = rest.split('/').nth(1).unwrap_or("");
        (file.rsplit_once('.').map_or(file, |x| x.0).to_string(), PIECES)
    } else if let Some(rest) = name.strip_prefix("stripes/") {
        (rest.to_string(), STRIPES)
    } else if let Some(rest) = name.strip_prefix("keep/") {
        (rest.to_string(), KEEPS)
    } else {
        (String::new(), OTHERS)
    }
}

impl World {
    fn fate(&self, from: u8, on: u8, call: u8, name: &str) -> Option<How> {
        let (stripe, class) = about(name);
        let mut now = self.now.lock().unwrap();
        let step = now.step;
        let found = now.silences.iter().find(|(since, s)| {
            s.on == on && s.from.is_none_or(|f| f == from) && s.calls & call != 0
                && (s.names & class != 0 || call == LOOKS && name.len() < 8)
                && step < since + s.len as usize
        });
        let Some(how) = found.map(|f| f.1.how) else {
            if call == READS {
                now.since.remove(&(from, on, stripe));
            }
            return None;
        };
        *now.counts.entry("unanswered_calls").or_default() += 1;
        if how != How::Late && call == LOOKS && name.is_empty() {
            now.mute.insert((from, on));
        }
        if how != How::Late && call & (READS | LOOKS) != 0 {
            now.unread.insert((from, on, name.to_string()));
            let at = self.clock.load(Ordering::SeqCst);
            now.since.entry((from, on, stripe.clone())).or_insert(at);
            now.unanswered.insert((from, on, stripe));
        }
        // one wait a step, however many calls were late in it
        if how == How::Late && now.waited != step + 1 {
            now.waited = step + 1;
            self.clock.fetch_add(400, Ordering::SeqCst);
        }
        Some(how)
    }

    fn holds(&self, name: &str, but: u8) -> bool {
        (0..BOXES as u8).any(|i| i != but && self.holds_at(name, i))
    }

    // what is on the disk, whether or not the box is on
    fn holds_at(&self, name: &str, on: u8) -> bool {
        let s = &self.raw[on as usize];
        let off = s.offline.swap(false, Ordering::SeqCst);
        let held = s.exists(name).unwrap_or(false);
        s.offline.store(off, Ordering::SeqCst);
        held
    }

    /// unanswered, or off, for longer than any rebuild waits
    fn long_silent(&self, from: u8, on: u8, stripe: &str) -> bool {
        let at = self.clock.load(Ordering::SeqCst);
        let now = self.now.lock().unwrap();
        [now.since.get(&(from, on, stripe.to_string())).copied(), now.off[on as usize]].into_iter().flatten().any(|first| at - first >= URGENT)
    }

    fn found(&self, kind: Kind, detail: String) {
        self.now.lock().unwrap().broken.get_or_insert((kind, detail));
    }

    /// a delete about to be done, judged
    fn deleting(&self, from: u8, on: u8, name: &str) {
        let (stripe, class) = about(name);
        if class & (PIECES | STRIPES) == 0 || !self.holds_at(name, on) {
            return;
        }
        // a box lets a copy go for a higher place's, and the record once all
        // that is left under it (bytes a recovery commit pins) is held higher:
        // neither rests on what was not answered
        let higher = |name: &str| (on + 1..BOXES as u8).any(|p| self.holds_at(name, p));
        let gave_way = match class {
            PIECES => higher(name),
            _ => self.raw[on as usize].pieces_of(&stripe).iter().all(|n| higher(n)),
        };
        // whether anything still wants it is known once the action is over
        let last = class == PIECES && !self.holds(name, on);
        let mut now = self.now.lock().unwrap();
        if last {
            now.pieces.push((stripe.clone(), name.to_string()));
        }
        // a device goes by the record the box sends; a box, by anything its
        // own store did not say
        let silent = if from == DEVICE {
            now.unread.contains(&(from, on, format!("stripes/{stripe}")))
        } else {
            now.unanswered.contains(&(from, on, stripe.clone())) && !gave_way
        };
        if silent {
            now.deleted.push((stripe, Kind::Deleted, format!("by {from} on box {on}: {name}")));
        }
    }

    /// a write about to be done, judged
    fn putting(&self, from: u8, on: u8, name: &str, bytes: &[u8]) {
        let (stripe, class) = about(name);
        if class == PIECES {
            let now = self.now.lock().unwrap();
            // only what was stored before: a new upload may try box after box
            let silent = (0..BOXES as u8).find(|&p| p != on && now.before[p as usize].contains(name) && now.unanswered.contains(&(from, p, stripe.clone())));
            // a box quiet for long is rebuilt by design
            drop(now);
            let silent = silent.filter(|&p| !self.long_silent(from, p, &stripe));
            let now = self.now.lock().unwrap();
            let kind = if silent.is_some_and(|p| now.mute.contains(&(from, p)) || now.off[p as usize].is_some()) { Kind::CopiedFromSilent } else { Kind::Copied };
            drop(now);
            if let Some(p) = silent {
                if !self.holds_at(name, on) {
                    self.found(kind, format!("by {from} to box {on}, box {p} holds it: {name}"));
                }
            }
        }
        if class == KEEPS && from == DEVICE {
            let Ok(new) = Keep::decode(bytes) else { return };
            let old = self.raw.iter().filter_map(|s| s.get(name).ok()).filter_map(|b| Keep::decode(&b).ok()).max_by_key(|k| k.rev);
            let Some(old) = old else { return };
            for h in &old.kept {
                let at = (h.place - 1) as u8;
                let piece = commonty_storage::stripe::piece_name(&new.bundle, new.k, new.m, h.piece as u32);
                // kept, or let go for a higher place's copy that was there
                // before, which needs no answer from this one
                // So is a box given another piece: one box, one piece. And one
                // long silent is given up by design
                let before = |p: u64| self.now.lock().unwrap().before[(p - 1) as usize].contains(&piece);
                if new.kept.iter().any(|n| n.piece == h.piece && (n.place == h.place || n.place > h.place && before(n.place)))
                    || new.kept.iter().any(|n| n.piece != h.piece && n.place == h.place)
                    || self.long_silent(from, at, &stripe)
                {
                    continue;
                }
                // another copy kept in its place is the one double let go,
                // unless this one was asked after and did not answer
                let now = self.now.lock().unwrap();
                let silent = now.unread.contains(&(from, at, piece.clone()));
                drop(now);
                if self.holds_at(&piece, at) && silent {
                    self.found(Kind::SignedAway, format!("box {at}'s copy of {piece}"));
                }
            }
        }
    }
}

/// one box's store as one caller reaches it
struct Seen {
    world: Arc<World>,
    from: u8,
    on: u8,
}

fn error(how: How) -> io::Error {
    match how {
        How::Busy => io::Error::other("busy"),
        How::Refused => io::Error::new(io::ErrorKind::PermissionDenied, "refused"),
        _ => io::Error::new(io::ErrorKind::TimedOut, "no answer"),
    }
}

impl Seen {
    fn raw(&self) -> &MemStore {
        &self.world.raw[self.on as usize]
    }

    fn ask<T>(&self, call: u8, name: &str, done: impl FnOnce(&MemStore) -> io::Result<T>) -> io::Result<T> {
        match self.world.fate(self.from, self.on, call, name) {
            None | Some(How::Late) => done(self.raw()),
            Some(how) => {
                if how == How::Landed {
                    let _ = done(self.raw());
                }
                Err(error(how))
            }
        }
    }

    fn write(&self, name: &str, bytes: Option<&[u8]>) -> io::Result<()> {
        let act = |s: &MemStore| {
            match bytes {
                Some(b) => {
                    self.world.putting(self.from, self.on, name, b);
                    s.put(name, b)
                }
                None => {
                    self.world.deleting(self.from, self.on, name);
                    s.delete(name)
                }
            }
        };
        match self.world.fate(self.from, self.on, WRITES, name) {
            Some(How::After) => {
                let mut now = self.world.now.lock().unwrap();
                let due = now.step + 2;
                now.later.push((due, self.on, name.to_string(), bytes.map(<[u8]>::to_vec)));
                Err(error(How::After))
            }
            None | Some(How::Late) => act(self.raw()),
            Some(how) => {
                if how == How::Landed {
                    let _ = act(self.raw());
                }
                Err(error(how))
            }
        }
    }
}

impl PieceStore for Seen {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.write(name, Some(bytes))
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.ask(READS, name, |s| s.get(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.ask(READS, name, |s| s.get_range(name, offset, len))
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.ask(LOOKS, name, |s| s.exists(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.write(name, None)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.ask(LOOKS, prefix, |s| s.list(prefix))
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.ask(LOOKS, prefix, |s| s.list_page(prefix, after, limit))
    }
    fn free(&self) -> io::Result<u64> {
        self.ask(LOOKS, "", MemStore::free)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.ask(LOOKS, "", |s| s.space())
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.ask(LOOKS, "", |s| s.disks())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.ask(LOOKS, "", |s| s.takes_checkpoints())
    }
    fn retention_capability(&self) -> io::Result<bool> {
        self.ask(RETENTION, "", |s| s.retention_capability())
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        self.ask(RETENTION, name, |s| s.commit_recovery(name, bytes, dependencies))
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        self.ask(RETENTION, name, |s| s.commit_recovery_listed(name, bytes, list))
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        self.ask(RETENTION, namespace, |s| s.retention_protected(namespace))
    }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        self.ask(RETENTION, namespace, |s| s.latch_protection(namespace))
    }
    fn protection_receipt(&self, namespace: &str) -> io::Result<Vec<u8>> {
        self.ask(RETENTION, namespace, |s| s.protection_receipt(namespace))
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        self.ask(RETENTION, "", |s| s.authority_key())
    }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> {
        self.ask(RETENTION, namespace, |s| s.shared_challenge(namespace))
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> {
        self.ask(RETENTION, namespace, |s| s.authorize_shared(namespace, commit, authorization))
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        self.ask(RETENTION, name, |s| s.retirement_proof(name))
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        self.ask(RETENTION, name, |s| s.recovery_receipt(name, epoch))
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.ask(RETENTION, name, |s| s.admit_recovery_certificate(name, bytes))
    }
    fn reserve_capacity(&self, namespace: &str, total: u64) -> io::Result<u64> {
        self.ask(RETENTION, namespace, |s| s.reserve_capacity(namespace, total))
    }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> {
        self.ask(RETENTION, namespace, |s| s.capacity_grant(namespace))
    }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> {
        self.ask(RETENTION, namespace, |s| s.charged_usage(namespace))
    }
}

struct Arbitration {
    world: Arc<World>,
    inner: LocalArbiter,
}

impl Arbitration {
    fn up(&self) -> bool {
        let now = self.world.now.lock().unwrap();
        now.step >= now.arbiter_until
    }
}

impl Arbiter for Arbitration {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen_gen: u64, now: u64) -> bool {
        self.up() && self.inner.claim(lease, by, target, seen_gen, now)
    }
    fn commit(&self, lease: &Lease, by: u64, now: u64) -> Option<Receipt> {
        self.up().then(|| self.inner.commit(lease, by, now)).flatten()
    }
    fn trusts(&self, r: &Receipt) -> bool {
        self.inner.trusts(r)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Silent {
    pub steps: u32,
}

impl Default for Silent {
    fn default() -> Silent {
        Silent { steps: 24 }
    }
}

impl Model for Silent {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        // half the seeds keep every box on and time short; the other half
        // switch a box off for long enough that repair makes second copies
        let long = seed % 2 == 1;
        let mut steps = vec![Step::Save { name: 0, size: 1 + r.below(300_000) as u32 }];
        for _ in 0..self.steps {
            steps.push(match r.below(100) {
                0..=13 => {
                    let most = if r.chance(30) { 300_000 } else { 3000 };
                    Step::Save { name: r.below(4) as u8, size: 1 + r.below(most) as u32 }
                }
                14..=47 => {
                    let from = match r.below(4) {
                        0 => None,
                        1 => Some(DEVICE),
                        2 => Some(r.below(BOXES as u64) as u8),
                        _ => Some(u8::MAX),
                    };
                    let on = r.below(BOXES as u64) as u8;
                    Step::Silent(Silence {
                        // a box and its own store
                        from: if from == Some(u8::MAX) { Some(on) } else { from },
                        on,
                        how: [How::Lost, How::Landed, How::Busy, How::Refused, How::Late, How::After][r.below(6) as usize],
                        calls: if r.chance(40) { READS } else { 1 + r.below(15) as u8 },
                        names: if r.chance(60) { 15 } else { 1 + r.below(15) as u8 },
                        len: 1 + r.below(8) as u8,
                    })
                }
                48..=66 => Step::Rounds,
                67..=80 => Step::Sync,
                81..=87 => Step::Clean,
                88..=91 if long => Step::Away { on: r.below(BOXES as u64) as u8 },
                92..=93 if long => Step::Back,
                94..=95 => Step::NoArbiter { len: 1 + r.below(6) as u8 },
                _ => Step::Pass { secs: if long { [60, 700, 90_000, 800_000][r.below(4) as usize] } else { 1 + r.below(20) as u32 } },
            });
        }
        steps
    }

    fn run(&self, _seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drive(steps, run))).unwrap_or_else(|why| {
            let why = why.downcast_ref::<String>().map(String::as_str).or(why.downcast_ref::<&str>().copied());
            Err(Fail { kind: Kind::Panic, detail: why.unwrap_or_default().to_string() })
        })
    }
}

fn bytes(id: u64, len: u32) -> Vec<u8> {
    let mut r = Rng(id);
    (0..len).map(|_| r.next_u64() as u8).collect()
}

fn tally(run: &mut Run, what: &'static str, n: usize) {
    for _ in 0..n {
        run.count(what);
    }
}

struct Sim {
    world: Arc<World>,
    client: Client,
    arbiter: Arc<Arbitration>,
    quiet: Vec<Quiet>,
    throttle: Throttle,
    away: Option<u8>,
    heard: [u64; BOXES],
    held: BTreeMap<u8, Vec<u8>>,
    /// the layouts the catalog used as the step began
    used: BTreeSet<String>,
}

impl Sim {
    fn rounds(&mut self, run: &mut Run) {
        let now = self.world.clock.load(Ordering::SeqCst);
        let owner = self.client.signers();
        let mut places = self.client.fleet().places;
        places.sort_by_key(|p| p.id);
        for me in 0..places.len() {
            if self.away == Some(me as u8) {
                continue;
            }
            for (i, p) in places.iter_mut().enumerate() {
                p.up = self.away != Some(i as u8);
                if p.up {
                    self.heard[i] = now;
                }
            }
            let fleet = Fleet {
                places: places.clone(),
                stores: (0..places.len())
                    .map(|on| Some(Arc::new(Seen { world: self.world.clone(), from: me as u8, on: on as u8 }) as Arc<dyn PieceStore>))
                    .collect(),
            };
            let heard = self.heard;
            let silence = move |place: u64| now.saturating_sub(heard[(place - 1) as usize]);
            self.begin();
            let r = run_box(
                &fleet,
                me,
                &owner,
                &silence,
                &Helpers { spots: 1,
                    arbiter: self.arbiter.as_ref(),
                    throttle: &self.throttle,
                    now,
                    full: FullCheck::ALWAYS,
                    quiet: &self.quiet[me],
                    frames: &commonty_storage::repair::Unmetered,
                },
            );
            run.op();
            run.say(|| format!("  box {me}: rebuilt {} removed {} bad {} waiting {}", r.rebuilt, r.removed, r.bad_pieces, r.waiting));
            tally(run, "rebuilt", r.rebuilt);
            tally(run, "removed", r.removed);
            if r.bad_pieces > 0 {
                self.world.found(Kind::CalledBad, format!("box {me}: {}", r.bad_pieces));
            }
        }
    }

    fn layouts(&self) -> BTreeSet<String> {
        let name = |st: &commonty_storage::stripe::Stripe| format!("{}.{}-{}", commonty_storage::stripe::hex(&st.bundle), st.k, st.m);
        self.client.cat.bundles.values().filter_map(|b| b.stripe.as_ref().map(name)).collect()
    }

    fn step(&mut self, i: usize, step: Step, run: &mut Run) {
        self.used = self.layouts();
        {
            let due: Vec<_> = {
                let mut now = self.world.now.lock().unwrap();
                now.step = i;
                let (due, later) = std::mem::take(&mut now.later).into_iter().partition(|w| w.0 <= i);
                now.later = later;
                due
            };
            for (_, on, name, bytes) in due {
                let s = &self.world.raw[on as usize];
                let _ = match bytes {
                    Some(b) => s.put(&name, &b),
                    None => s.delete(&name),
                };
            }
        }
        self.begin();
        self.client.clock = Some(self.world.clock.load(Ordering::SeqCst));
        match step {
            Step::Save { name, size } => {
                let data = bytes(i as u64 + 1, size);
                run.op();
                let saved = self.client.put(&format!("f{name}"), &data).is_ok();
                if saved {
                    self.held.insert(name, data);
                }
                if let Err(e) = self.client.flush() {
                    run.count("uploads_waiting");
                    run.say(|| format!("  upload waits: {e}"));
                }
            }
            Step::Silent(s) => {
                self.world.now.lock().unwrap().silences.push((i + 1, s));
                run.count("silences");
            }
            Step::Rounds => self.rounds(run),
            Step::Sync => {
                run.op();
                if let Err(e) = self.client.sync() {
                    run.say(|| format!("  sync: {e}"));
                }
            }
            Step::Clean => {
                tally(run, "strays_cleared", self.client.clean_strays());
            }
            Step::Pass { secs } => {
                self.world.clock.fetch_add(secs as u64, Ordering::SeqCst);
            }
            Step::Away { on } => {
                if self.away.is_none() {
                    self.away = Some(on);
                    self.world.raw[on as usize].offline.store(true, Ordering::SeqCst);
                    run.count("away");
                    self.world.now.lock().unwrap().off[on as usize] = Some(self.world.clock.load(Ordering::SeqCst));
                }
            }
            Step::Back => {
                if let Some(on) = self.away.take() {
                    self.world.raw[on as usize].offline.store(false, Ordering::SeqCst);
                    self.world.now.lock().unwrap().off[on as usize] = None;
                }
            }
            Step::NoArbiter { len } => {
                self.world.now.lock().unwrap().arbiter_until = i + 1 + len as usize;
            }
        }
    }

    /// what each action is judged against
    fn begin(&self) {
        let before = self
            .world
            .raw
            .iter()
            .map(|s| {
                let off = s.offline.swap(false, Ordering::SeqCst);
                let names = s.list("pieces/").unwrap_or_default().into_iter().collect();
                s.offline.store(off, Ordering::SeqCst);
                names
            })
            .collect();
        let mut now = self.world.now.lock().unwrap();
        now.unanswered.clear();
        now.unread.clear();
        now.mute.clear();
        now.before = before;
    }

    fn broken(&self) -> Result<(), Fail<Kind>> {
        let (gone, pieces) = {
            let mut now = self.world.now.lock().unwrap();
            (std::mem::take(&mut now.deleted), std::mem::take(&mut now.pieces))
        };
        let wanted = self.layouts();
        for (stripe, kind, what) in gone {
            if wanted.contains(&stripe) {
                self.world.found(kind, what);
            }
        }
        for (stripe, name) in pieces {
            // a ratio changed there and back in one step: what was left of
            // the layout not in use went, and was written again after
            let again = !self.used.contains(&stripe) && (0..BOXES as u8).any(|on| self.world.holds_at(&name, on));
            if wanted.contains(&stripe) && !again {
                self.world.found(Kind::LastCopy, format!("the only copy gone: {name}"));
            }
        }
        match self.world.now.lock().unwrap().broken.clone() {
            Some((kind, detail)) => Err(Fail { kind, detail }),
            None => Ok(()),
        }
    }
}

fn drive(steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
    let failed = |e: &dyn std::fmt::Display| Fail { kind: Kind::Panic, detail: e.to_string() };
    let shm = std::path::Path::new("/dev/shm");
    let t = if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.map_err(|e| failed(&e))?;
    let start = 1_800_000_000;
    let world = Arc::new(World {
        raw: (0..BOXES).map(|_| Arc::new(MemStore::retaining(1 << 30))).collect(),
        now: Mutex::new(Now::default()),
        clock: AtomicU64::new(start),
    });
    let (mut client, _) = Client::init(&t.path().join("client"), "sim").map_err(|e| failed(&e))?;
    let arbiter = Arc::new(Arbitration { world: world.clone(), inner: LocalArbiter::from_seed([3; 32]) });
    client.arbiter = arbiter.clone();
    client.clock = Some(start);
    for on in 0..BOXES as u8 {
        let store = Arc::new(Seen { world: world.clone(), from: DEVICE, on });
        client.attach(on as u64 + 1, &format!("r{on}"), &format!("h{on}"), &format!("b{on}"), store);
    }
    let mut sim = Sim {
        world: world.clone(),
        client,
        arbiter,
        quiet: (0..BOXES).map(|_| Quiet::default()).collect(),
        throttle: Throttle::new(0),
        away: None,
        heard: [start; BOXES],
        held: BTreeMap::new(),
        used: BTreeSet::new(),
    };
    for (i, step) in steps.iter().enumerate() {
        run.step(i);
        run.say(|| format!("{step:?}"));
        sim.step(i, *step, run);
        sim.broken()?;
    }
    // the faults stop: everything settles, and nothing saved is missing
    {
        let mut now = world.now.lock().unwrap();
        now.silences.clear();
        now.arbiter_until = 0;
    }
    let mut at = steps.len() + 3;
    for _ in 0..3 {
        for step in [Step::Back, Step::Sync, Step::Rounds, Step::Pass { secs: 700 }, Step::Sync, Step::Clean] {
            run.step(at);
            sim.step(at, step, run);
            sim.broken()?;
            at += 1;
        }
    }
    for on in 0..BOXES as u8 {
        let store = Arc::new(Seen { world: world.clone(), from: DEVICE, on });
        sim.client.attach(on as u64 + 1, &format!("r{on}"), &format!("h{on}"), &format!("b{on}"), store);
    }
    for sub in ["cache", "keep"] {
        let _ = std::fs::remove_dir_all(t.path().join("client").join(sub));
    }
    for (name, data) in &sim.held {
        match sim.client.get(&format!("f{name}")) {
            Ok(b) if &b == data => {}
            Ok(_) => return Err(Fail { kind: Kind::Unreadable, detail: format!("f{name}: other bytes") }),
            Err(e) => return Err(Fail { kind: Kind::Unreadable, detail: format!("f{name}: {e}") }),
        }
    }
    let now = world.now.lock().unwrap();
    for (k, v) in &now.counts {
        tally(run, k, *v as usize);
    }
    Ok(())
}
