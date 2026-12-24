//! A box's side of the feed: the spaces it has seen change, the devices that
//! follow them here, the boxes that want to hear of them, and the devices
//! parked here while away.

use crate::wake::{Batcher, WakeItem};
use crate::wire::{self, Follow, Frame, Key, SKEW};
use crate::{now, prefix_ok, random, seal_signal, topic_of, SpaceId, Topic};
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Transport};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// signals kept per space for devices that come back
pub const RING: usize = 256;
/// spaces one follow may name; follows a connection may send in a minute
/// (each is checked off the async threads, one at a time a connection)
pub const MOST_WANTS: usize = 64;
pub const FOLLOWS_A_MINUTE: usize = 10;
/// a change told twice (written to several boxes) within this is one signal
pub const SEEN_FOR: Duration = Duration::from_secs(60);
/// how long a device away is kept, with a push handle, and without one
pub const PARKED_PUSH: u64 = 30 * 86_400;
pub const PARKED_BARE: u64 = 3_600;
/// a device with no push handle is woken (its fallback socket) at most this often
pub const BARE_EVERY: u64 = 300;
const DIAL: Duration = Duration::from_secs(10);
/// frames waiting for one follower or box (each at most wire::MOST): one
/// that falls this far behind is let go, and sent afresh when it comes back
pub const QUEUE: usize = 1024;
/// a record passed on is not passed on again within this, whoever sends it
pub const FORWARDED_FOR: Duration = Duration::from_secs(600);
/// a linked box asks the other for everything again (records it could take
/// only after what it lacks, `Carry::take_from`): first after this, the wait
/// doubling while asking brings nothing new, up to AGAIN_MOST; back to this
/// only once a take from that box after asking kept something. An answer is
/// every record held, sent at most once in AGAIN_EVERY per link
pub const AGAIN_EVERY: Duration = Duration::from_secs(5);
pub const AGAIN_MOST: Duration = Duration::from_secs(3600);
/// a box whose link closes this soon after it is first asked again on it
/// does not know `Again` (an older release): it is not asked for OLD_FOR
pub const AGAIN_OLD_WITHIN: Duration = Duration::from_secs(10);
pub const AGAIN_OLD_FOR: Duration = Duration::from_secs(86_400);
const MOST_FORWARDED: usize = 50_000;

// One session's outgoing frames: never more than QUEUE wait
#[derive(Clone)]
struct Out {
    tx: mpsc::Sender<Frame>,
    conn: Conn,
}

impl Out {
    fn new(conn: &Conn) -> (Out, mpsc::Receiver<Frame>) {
        let (tx, rx) = mpsc::channel(QUEUE);
        (Out { tx, conn: conn.clone() }, rx)
    }

    fn send(&self, f: Frame) -> bool {
        match self.tx.try_send(f) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.conn.close("too far behind");
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }
}

/// What the box's own records say a device may read: the same rule as its
/// reads (storage's PieceServer and shared gate), answered from memory
pub trait Gate: Send + Sync + 'static {
    /// a personal space ("o/<owner>/") to a device the newest account link
    /// lists; a shared one ("s/...") to a holder of its current reader key,
    /// `reader`, whose signature over the follow was checked already
    fn may_read(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool;
    /// the same when a device follows: may ask the records' source afresh
    /// (the shared gate asks the users Worker), where `may_read` goes by
    /// what is kept
    fn may_follow(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.may_read(device, prefix, reader)
    }
    /// the two-second sweep: what is kept only, never a question elsewhere
    /// (a signal is checked with `may_read` before it goes)
    fn may_keep(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.may_read(device, prefix, reader)
    }
    /// this box keeps the space itself: another box's word on it counts only then
    fn serves(&self, prefix: &str) -> bool;
}

/// Signed records the feed carries for another part of the box (the private
/// networks' records): it checks them, keeps the newer ones, and says what
/// each device may be sent. The feed itself never looks inside one.
pub trait Carry: Send + Sync + 'static {
    /// records that came from a device, another box or this box's own
    /// programs: the ones it kept (checked, newer than what it held)
    fn take(&self, recs: Vec<Vec<u8>>) -> Vec<Vec<u8>>;
    /// the same, from that key (a device or another box), so what it holds
    /// for a sender is bounded per sender; and whether records came in this
    /// batch that it can take only after what it lacks and could not hold:
    /// the boxes are asked for everything again (`Frame::Again`)
    fn take_from(&self, recs: Vec<Vec<u8>>, _from: &Key) -> (Vec<Vec<u8>>, bool) {
        (self.take(recs), false)
    }
    /// everything kept, for another box
    fn all(&self) -> Vec<Vec<u8>>;
    /// what one device may be sent
    fn for_device(&self, device: &Key) -> Vec<Vec<u8>>;
    /// moves when who may have what may have changed (a removal): every
    /// follower is looked at afresh, as if sent nothing yet
    fn epoch(&self) -> u64 {
        0
    }
    /// a name this box stored, as records (an account chain is one)
    fn stored(&self, _name: &str, _body: &[u8]) -> Vec<Vec<u8>> {
        vec![]
    }
}

// a follower's id, its device and its wants, looked at outside the lock
type SubWants = (u64, Key, Vec<(SpaceId, Want)>);

struct Log {
    seq: u64,
    ring: VecDeque<(u64, Topic)>,
}

#[derive(Clone)]
struct Want {
    prefix: String,
    reader: Option<Key>,
}

struct Sub {
    device: Key,
    wants: HashMap<SpaceId, Want>,
    tx: Out,
    conn: Conn,
    // the records sent it already, by their hash, under the carry's epoch
    sent: HashSet<[u8; 32]>,
    epoch: u64,
}

#[derive(Clone)]
struct Parked {
    seal: Key,
    push: Vec<u8>,
    wants: Vec<Want>,
    since: u64,
    woken: u64,
}

struct Link {
    tx: Out,
    interest: HashSet<SpaceId>,
    // when this box first asked it for everything again on this link
    // (AGAIN_OLD_WITHIN)
    first_asked: Option<Instant>,
    // when this box last sent it everything again, and whether it is to
    // once AGAIN_EVERY has passed
    served: Option<Instant>,
    serve_due: bool,
}

/// Asking one linked box for everything again, by its key, so it outlives
/// the link: the wait doubles while asking brings nothing new, and goes back
/// to AGAIN_EVERY only when a take from that box after asking kept
/// something. A device's record, or this box's own, makes it due but never
/// shortens the wait.
#[derive(Clone, Debug)]
pub struct Asking {
    wait: Duration,
    next: Option<Instant>,
    asked: bool,
    due: bool,
    old_until: Option<Instant>,
}

impl Default for Asking {
    fn default() -> Self {
        Asking { wait: AGAIN_EVERY, next: None, asked: false, due: false, old_until: None }
    }
}

impl Asking {
    /// a record from it, or one this box could not take, wants everything again
    pub fn want(&mut self) {
        self.due = true;
    }
    /// a take from it kept something: after asking, the wait starts over
    pub fn kept(&mut self) {
        if self.asked {
            self.asked = false;
            self.wait = AGAIN_EVERY;
            self.next = None;
        }
    }
    /// whether to send `Again` now; if so it is counted as sent
    pub fn ask(&mut self, now: Instant) -> bool {
        if !self.due || self.old_until.is_some_and(|t| now < t) || self.next.is_some_and(|t| now < t) {
            return false;
        }
        self.due = false;
        self.asked = true;
        self.next = Some(now + self.wait);
        self.wait = (self.wait * 2).min(AGAIN_MOST);
        true
    }
    /// its link closed: soon after the first `Again` on it, an older box
    pub fn closed(&mut self, first_asked: Option<Instant>, now: Instant) {
        if first_asked.is_some_and(|t| now.duration_since(t) < AGAIN_OLD_WITHIN) {
            self.old_until = Some(now + AGAIN_OLD_FOR);
        }
    }
    pub fn is_old(&self, now: Instant) -> bool {
        self.old_until.is_some_and(|t| now < t)
    }
}

#[derive(Default)]
struct State {
    logs: HashMap<SpaceId, Log>,
    subs: HashMap<u64, Sub>,
    links: HashMap<u64, (NodeKey, Link)>,
    parked: HashMap<Key, Parked>,
    seen: HashMap<[u8; 16], Instant>,
    // records passed on to the linked boxes, by their hash
    forwarded: HashMap<[u8; 32], Instant>,
    // asking each linked box for everything again, by its key
    asking: HashMap<NodeKey, Asking>,
    next: u64,
}

pub struct Hub {
    me: NodeKey,
    run: u64,
    gate: Arc<dyn Gate>,
    state: Mutex<State>,
    batcher: Option<Arc<Batcher>>,
    parked_file: Option<PathBuf>,
    interest_changed: tokio::sync::Notify,
    carry: std::sync::OnceLock<Arc<dyn Carry>>,
    /// box links made, and `Again` sent, since it started: for tests and logs
    pub links_made: std::sync::atomic::AtomicU64,
    pub asked_again: std::sync::atomic::AtomicU64,
}

/// what a signal goes out to, found under the lock and sent outside it
struct Fanout {
    subs: Vec<(u64, Key, Want, Out)>,
    parked: Vec<(Key, Parked)>,
    links: Vec<Out>,
}

impl Hub {
    pub fn new(me: NodeKey, gate: Arc<dyn Gate>, batcher: Option<Arc<Batcher>>, parked_file: Option<PathBuf>) -> Arc<Hub> {
        let hub = Hub {
            me,
            run: u64::from_le_bytes(random()).max(1),
            gate,
            state: Mutex::new(State::default()),
            batcher,
            parked_file,
            interest_changed: tokio::sync::Notify::new(),
            carry: std::sync::OnceLock::new(),
            links_made: Default::default(),
            asked_again: Default::default(),
        };
        hub.load_parked();
        Arc::new(hub)
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn run_id(&self) -> u64 {
        self.run
    }

    /// What carries the box's signed records; set once
    pub fn set_carry(&self, carry: Arc<dyn Carry>) {
        let _ = self.carry.set(carry);
        self.interest_changed.notify_one();
    }

    /// Records from this box's own programs, or from a device or another
    /// box: the ones kept go to every linked box and to each follower that
    /// may have them. Blocking: the records are checked here.
    pub fn offer(&self, recs: Vec<Vec<u8>>) -> usize {
        self.offer_from(recs, None, None)
    }

    // records a device sent: held for it, if early, within its own share
    fn offer_device(&self, recs: Vec<Vec<u8>>, device: Key) -> usize {
        self.offer_from(recs, None, Some(device))
    }

    // The same, from the link `from`: what is kept goes to every other
    // link, and a record passed on lately is not passed on again, so boxes
    // never send each other the same records round and round
    fn offer_from(&self, recs: Vec<Vec<u8>>, from: Option<u64>, device: Option<Key>) -> usize {
        let Some(carry) = self.carry.get() else { return 0 };
        if recs.is_empty() {
            return 0;
        }
        let link_key = from.and_then(|id| self.st().links.get(&id).map(|(k, _)| *k));
        // what the sender itself just said: the rest of what is kept now was
        // waiting here, and the sender may not have it
        let told: HashSet<[u8; 32]> = recs.iter().map(|r| *blake3::hash(r).as_bytes()).collect();
        let (kept, again) = match link_key.map(|k| k.0).or(device) {
            Some(k) => carry.take_from(recs, &k),
            None => carry.take_from(recs, &[0; 32]),
        };
        {
            // records that came before what they need and could not be held:
            // the box that sent them, or every linked box when a device or
            // this box's own sent them, is asked for everything again, each
            // within its own wait; only that box's own record shortens it
            let mut st = self.st();
            if let Some(k) = link_key {
                let a = st.asking.entry(k).or_default();
                if !kept.is_empty() {
                    a.kept();
                }
                if again {
                    a.want();
                }
            } else if again {
                let linked: Vec<NodeKey> = st.links.values().map(|(k, _)| *k).collect();
                for k in linked {
                    st.asking.entry(k).or_default().want();
                }
            }
        }
        if again {
            self.ask_due();
        }
        if kept.is_empty() {
            return 0;
        }
        let (fresh, links) = {
            let mut st = self.st();
            let t = Instant::now();
            if st.forwarded.len() > MOST_FORWARDED {
                st.forwarded.retain(|_, at| t.duration_since(*at) < FORWARDED_FOR);
            }
            let mut fresh = vec![];
            for r in &kept {
                let h = *blake3::hash(r).as_bytes();
                if st.forwarded.get(&h).is_some_and(|at| t.duration_since(*at) < FORWARDED_FOR) {
                    continue;
                }
                if st.forwarded.len() <= MOST_FORWARDED {
                    st.forwarded.insert(h, t);
                }
                fresh.push(r.clone());
            }
            // each link, and whether it is the one these records came on
            let links: Vec<(bool, Out)> = st.links.iter().map(|(id, (_, l))| (Some(*id) == from, l.tx.clone())).collect();
            (fresh, links)
        };
        for (theirs, tx) in links {
            let mut out = fresh.clone();
            if theirs {
                out.retain(|r| !told.contains(blake3::hash(r).as_bytes()));
            }
            if out.is_empty() {
                continue;
            }
            for f in wire::record_frames(out) {
                if !tx.send(f) {
                    break;
                }
            }
        }
        // what a device may have can change with any record: each is looked at
        self.send_records(None);
        // a box with records links to the others even with no follower
        self.interest_changed.notify_one();
        kept.len()
    }

    // each follower (or one) sent the records it may have and was not sent
    fn send_records(&self, only: Option<u64>) {
        let Some(carry) = self.carry.get() else { return };
        let subs: Vec<(u64, Key)> = self.st().subs.iter().filter(|(id, _)| only.is_none_or(|o| o == **id)).map(|(id, s)| (*id, s.device)).collect();
        for (id, device) in subs {
            let epoch = carry.epoch();
            let recs = carry.for_device(&device);
            let mut st = self.st();
            let Some(sub) = st.subs.get_mut(&id) else { continue };
            if sub.epoch != epoch {
                sub.sent.clear();
                sub.epoch = epoch;
            }
            let new: Vec<Vec<u8>> = recs.into_iter().filter(|r| sub.sent.insert(*blake3::hash(r).as_bytes())).collect();
            for f in wire::record_frames(new) {
                if !sub.tx.send(f) {
                    break;
                }
            }
        }
    }

    /// A name this box stored or deleted: a signal when it makes one
    /// (`topic_of`), to its followers, to the boxes interested, and a wake
    /// for the devices parked here. True when it made a new signal.
    pub fn stored(&self, name: &str, body: &[u8]) -> bool {
        self.stored_from(name, body, None)
    }

    /// As `stored`, for a change `from` this device: it is not told of its own
    pub fn stored_by(&self, name: &str, body: &[u8], from: &Key) -> bool {
        self.stored_from(name, body, Some(from))
    }

    fn stored_from(&self, name: &str, body: &[u8], from: Option<&Key>) -> bool {
        if let Some((prefix, inner)) = crate::split(name) {
            if prefix.starts_with("s/") && inner.starts_with("notes/") {
                self.note(prefix, body);
                return false;
            }
        }
        if let Some(c) = self.carry.get() {
            let recs = c.stored(name, body);
            if !recs.is_empty() {
                self.offer(recs);
            }
        }
        let Some((prefix, topic)) = topic_of(name) else {
            return false;
        };
        self.signal(prefix, topic, crate::change_id(name, body), true, from)
    }

    /// Another box's word that it stored a change in `prefix`: taken only
    /// for a space this box serves, and never passed on
    pub fn origin(&self, prefix: &str, topic: Topic, change: [u8; 16]) -> bool {
        prefix_ok(prefix) && self.gate.serves(prefix) && self.signal(prefix, topic, change, false, None)
    }

    /// A change told by another program on this box (local.rs), or a
    /// controller event for the owner: a name alone
    pub fn told(&self, name: &str) -> bool {
        self.stored(name, &now().to_le_bytes())
    }

    fn signal(&self, prefix: &str, topic: Topic, change: [u8; 16], ours: bool, from: Option<&Key>) -> bool {
        let space = SpaceId::of(prefix);
        let (seq, out) = {
            let mut st = self.st();
            let t = Instant::now();
            if st.seen.get(&change).is_some_and(|at| t.duration_since(*at) < SEEN_FOR) {
                return false;
            }
            if st.seen.len() > 50_000 {
                st.seen.retain(|_, at| t.duration_since(*at) < SEEN_FOR);
            }
            st.seen.insert(change, t);
            let log = st.logs.entry(space).or_insert_with(|| Log { seq: 0, ring: VecDeque::new() });
            log.seq += 1;
            let seq = log.seq;
            log.ring.push_back((seq, topic));
            if log.ring.len() > RING {
                log.ring.pop_front();
            }
            let subs = st
                .subs
                .iter()
                .filter(|(_, s)| Some(&s.device) != from)
                .filter_map(|(id, s)| s.wants.get(&space).map(|w| (*id, s.device, w.clone(), s.tx.clone())))
                .collect();
            let live: HashSet<Key> = st.subs.values().map(|s| s.device).collect();
            let parked = st
                .parked
                .iter()
                .filter(|(d, p)| !live.contains(*d) && Some(*d) != from && p.wants.iter().any(|w| w.prefix == prefix))
                .map(|(d, p)| (*d, p.clone()))
                .collect();
            let links = if ours {
                st.links.values().filter(|(_, l)| l.interest.contains(&space)).map(|(_, l)| l.tx.clone()).collect()
            } else {
                vec![]
            };
            (seq, Fanout { subs, parked, links })
        };
        let mut refused = vec![];
        for (id, device, want, tx) in out.subs {
            // looked at again before every signal: a device revoked since it
            // followed is sent nothing
            if self.gate.may_read(&device, &want.prefix, want.reader.as_ref()) {
                let _ = tx.send(Frame::Signal { space, seq, topic });
            } else {
                refused.push((id, space));
            }
        }
        for tx in out.links {
            let _ = tx.send(Frame::Origin { prefix: prefix.to_string(), topic, change });
        }
        let mut gone = vec![];
        let mut woken = vec![];
        for (device, p) in out.parked {
            let want = p.wants.iter().find(|w| w.prefix == prefix);
            if !want.is_some_and(|w| self.gate.may_read(&device, &w.prefix, w.reader.as_ref())) {
                gone.push(device);
                continue;
            }
            let t = now();
            if p.push.is_empty() && t.saturating_sub(p.woken) < BARE_EVERY {
                continue;
            }
            if let (Some(b), Some(sealed)) = (&self.batcher, seal_signal(&p.seal, &space, seq, topic)) {
                if b.add(WakeItem { device, push: p.push.clone(), sealed, note: vec![] }) {
                    woken.push(device);
                }
            }
        }
        if !refused.is_empty() || !gone.is_empty() || !woken.is_empty() {
            let mut st = self.st();
            for (id, space) in refused {
                let empty = st.subs.get_mut(&id).is_some_and(|s| {
                    s.wants.remove(&space);
                    s.wants.is_empty()
                });
                if empty {
                    // nothing it may read here: gone at once, never parked
                    if let Some(s) = st.subs.remove(&id) {
                        s.conn.close("no longer allowed");
                    }
                }
            }
            let t = now();
            for d in &woken {
                if let Some(p) = st.parked.get_mut(d) {
                    p.woken = t;
                }
            }
            for d in &gone {
                st.parked.remove(d);
            }
            drop(st);
            if !gone.is_empty() {
                self.save_parked();
            }
        }
        true
    }

    /// A shared space's preview, as a member's app stored it (`notes/<hash>`,
    /// written before the change it tells of): a wake carrying it for each
    /// phone parked here that follows the space and may read it now. No
    /// signal and nothing to other boxes: the app stores it on every box, and
    /// the change itself signals as always (a phone woken for the preview is
    /// not woken again for it within 30 seconds). Notes from the box's own
    /// disk only; the box never opens one
    fn note(&self, prefix: &str, body: &[u8]) {
        let Some(b) = &self.batcher else { return };
        if body.len() < crate::notify::ID_LEN + crate::notify::OVERHEAD || body.len() > crate::notify::MOST_NOTE {
            return;
        }
        let space = SpaceId::of(prefix);
        let (seq, parked): (u64, Vec<(Key, Parked)>) = {
            let st = self.st();
            let live: HashSet<Key> = st.subs.values().map(|s| s.device).collect();
            let seq = st.logs.get(&space).map_or(0, |l| l.seq);
            let parked = st
                .parked
                .iter()
                .filter(|(d, p)| !live.contains(*d) && !p.push.is_empty() && p.wants.iter().any(|w| w.prefix == prefix))
                .map(|(d, p)| (*d, p.clone()))
                .collect();
            (seq, parked)
        };
        let mut woken = vec![];
        for (device, p) in parked {
            let want = p.wants.iter().find(|w| w.prefix == prefix);
            if !want.is_some_and(|w| self.gate.may_read(&device, &w.prefix, w.reader.as_ref())) {
                continue;
            }
            let Some(sealed) = seal_signal(&p.seal, &space, seq, Topic::Shared) else { continue };
            if b.add(WakeItem { device, push: p.push.clone(), sealed, note: body.to_vec() }) {
                woken.push(device);
            }
        }
        if !woken.is_empty() {
            let mut st = self.st();
            let t = now();
            for d in &woken {
                if let Some(p) = st.parked.get_mut(d) {
                    p.woken = t;
                }
            }
        }
    }

    /// Every follower and parked device looked at again against the box's
    /// records: after a newer account chain or access record, and every two
    /// seconds. Returns how many wants it dropped.
    pub fn recheck(&self) -> usize {
        let (subs, parked) = {
            let st = self.st();
            let subs: Vec<SubWants> = st
                .subs
                .iter()
                .map(|(id, s)| (*id, s.device, s.wants.iter().map(|(k, w)| (*k, w.clone())).collect()))
                .collect();
            let parked: Vec<(Key, Vec<Want>)> = st.parked.iter().map(|(d, p)| (*d, p.wants.clone())).collect();
            (subs, parked)
        };
        let mut dropped = 0;
        let mut drop_subs = vec![];
        for (id, device, wants) in subs {
            for (space, w) in wants {
                if !self.gate.may_keep(&device, &w.prefix, w.reader.as_ref()) {
                    drop_subs.push((id, space));
                }
            }
        }
        let mut drop_parked = vec![];
        for (device, wants) in parked {
            let keep: Vec<Want> = wants.iter().filter(|w| self.gate.may_keep(&device, &w.prefix, w.reader.as_ref())).cloned().collect();
            if keep.len() != wants.len() {
                dropped += wants.len() - keep.len();
                drop_parked.push((device, keep));
            }
        }
        let t = now();
        let mut st = self.st();
        for (id, space) in &drop_subs {
            let empty = st.subs.get_mut(id).is_some_and(|s| {
                if s.wants.remove(space).is_some() {
                    dropped += 1;
                }
                s.wants.is_empty()
            });
            if empty {
                if let Some(s) = st.subs.remove(id) {
                    s.conn.close("no longer allowed");
                }
            }
        }
        for (device, keep) in drop_parked {
            if keep.is_empty() {
                st.parked.remove(&device);
            } else if let Some(p) = st.parked.get_mut(&device) {
                p.wants = keep;
            }
        }
        let before = st.parked.len();
        st.parked.retain(|_, p| t.saturating_sub(p.since) < if p.push.is_empty() { PARKED_BARE } else { PARKED_PUSH });
        let expired = before - st.parked.len();
        drop(st);
        if dropped + expired > 0 {
            self.save_parked();
            self.interest_changed.notify_one();
        }
        dropped
    }

    /// The spaces this box wants to hear of from other boxes: its
    /// followers' and its parked devices'
    pub fn interest(&self) -> (Vec<SpaceId>, Vec<Key>) {
        let st = self.st();
        let mut spaces: HashSet<SpaceId> = st.subs.values().flat_map(|s| s.wants.keys().copied()).collect();
        spaces.extend(st.parked.values().flat_map(|p| p.wants.iter().map(|w| SpaceId::of(&w.prefix))));
        let mut present: Vec<Key> = st.subs.values().map(|s| s.device).collect();
        present.sort();
        present.dedup();
        let mut spaces: Vec<SpaceId> = spaces.into_iter().collect();
        spaces.sort();
        (spaces, present)
    }

    /// The box stopping: every follower and link closed (followers move
    /// to the next box)
    pub fn close_all(&self) {
        let st = self.st();
        for s in st.subs.values() {
            s.conn.close("the box is stopping");
        }
    }

    /// FCM no longer knows this device's token: it is kept without it
    pub fn push_gone(&self, device: &Key) {
        let changed = self.st().parked.get_mut(device).map(|p| std::mem::take(&mut p.push)).is_some_and(|p| !p.is_empty());
        if changed {
            self.save_parked();
        }
    }

    pub fn followers(&self) -> usize {
        self.st().subs.len()
    }

    pub fn parked(&self) -> Vec<Key> {
        self.st().parked.keys().copied().collect()
    }

    /// One connection the transport accepted on `ALPN`: a device that
    /// follows, or another box
    pub async fn handle(self: Arc<Self>, conn: Conn) {
        match conn.peer().kind {
            Kind::Box => {
                if let Ok(s) = conn.accept().await {
                    self.link(conn, s).await;
                }
            }
            Kind::Device => {
                if let Ok(s) = conn.accept().await {
                    self.follower(conn, s).await;
                }
            }
        }
    }

    async fn follower(self: Arc<Self>, conn: Conn, s: commonty_transport::Stream) {
        let commonty_transport::Stream { send: mut tx_half, recv: mut rx_half } = s;
        let (tx, mut rx) = Out::new(&conn);
        let writer = tokio::spawn(async move {
            while let Some(f) = rx.recv().await {
                if wire::write(&mut tx_half, &f).await.is_err() {
                    break;
                }
            }
        });
        let mut id = None;
        let mut last: Option<(Key, Vec<u8>, Vec<Want>)> = None;
        let mut window = (Instant::now(), 0usize);
        loop {
            // a connection closed from either side ends here, whatever its
            // streams do
            let frame = tokio::select! {
                f = wire::read(&mut rx_half) => f,
                _ = conn.closed() => break,
            };
            let f = match frame {
                Ok(Frame::Follow(f)) => f,
                // records the device holds (its organisations' access
                // records, the log as it read it): checked like any other
                Ok(Frame::Records(recs)) if self.carry.get().is_some() => {
                    window.1 += 1;
                    if window.1 > FOLLOWS_A_MINUTE * 4 {
                        break;
                    }
                    let hub = self.clone();
                    let device = conn.key().0;
                    let _ = tokio::task::spawn_blocking(move || hub.offer_device(recs, device)).await;
                    continue;
                }
                _ => break,
            };
            // a flood of follows ends the connection: each may ask the
            // records' source, so they are few, small and one at a time
            if window.0.elapsed() >= Duration::from_secs(60) {
                window = (Instant::now(), 0);
            }
            window.1 += 1;
            if window.1 > FOLLOWS_A_MINUTE || f.wants.len() > MOST_WANTS {
                break;
            }
            // the records may be read from disk, or asked of the users Worker
            let (hub, c, t) = (self.clone(), conn.clone(), tx.clone());
            let taken = tokio::task::spawn_blocking(move || hub.take_follow(&c, f, &t, id)).await.ok().flatten();
            match taken {
                Some((sub, seal, push, wants)) => {
                    id = Some(sub);
                    last = Some((seal, push, wants));
                    if self.carry.get().is_some() {
                        let hub = self.clone();
                        let _ = tokio::task::spawn_blocking(move || hub.send_records(Some(sub))).await;
                    }
                }
                None => break,
            }
        }
        if let Some(id) = id {
            let device = conn.key().0;
            let mut st = self.st();
            let wants: Vec<Want> = st.subs.remove(&id).map(|s| s.wants.into_values().collect()).unwrap_or_default();
            let still = st.subs.values().any(|s| s.device == device);
            if let (false, false, Some((seal, push, _))) = (still, wants.is_empty(), last) {
                // away now: woken here until it follows somewhere again
                st.parked.insert(device, Parked { seal, push, wants, since: now(), woken: 0 });
            }
            drop(st);
            self.save_parked();
            self.interest_changed.notify_one();
        }
        // what was answered goes out before the connection ends
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
        conn.close("done");
    }

    // A follow taken, or None to end the connection: a follow signed by
    // another key, for another box, or out of time
    fn take_follow(&self, conn: &Conn, mut f: Follow, tx: &Out, id: Option<u64>) -> Option<(u64, Key, Vec<u8>, Vec<Want>)> {
        if f.device != conn.key().0 || f.to != self.me.0 || f.time.abs_diff(now()) > SKEW || !f.verify() {
            return None;
        }
        let mut wants = HashMap::new();
        let mut kept = vec![];
        let mut answers = vec![];
        for w in &f.wants {
            let space = SpaceId::of(&w.prefix);
            let reader = w.proof.map(|(k, _)| k);
            let ok = prefix_ok(&w.prefix) && self.gate.may_follow(&f.device, &w.prefix, reader.as_ref());
            if ok {
                let want = Want { prefix: w.prefix.clone(), reader };
                wants.insert(space, want.clone());
                kept.push(want);
            }
            answers.push((space, ok, w.run, w.seq));
        }
        if wants.is_empty() {
            // nothing it may read here: told so, then closed
            for (space, _, _, _) in answers {
                let _ = tx.send(Frame::Followed { space, ok: false, run: self.run, seq: 0 });
            }
            return None;
        }
        let mut st = self.st();
        for (space, ok, run, seq) in answers {
            let (now_seq, missed) = match st.logs.get(&space) {
                Some(l) => {
                    let missed: Option<Vec<(u64, Topic)>> = if !ok {
                        Some(vec![])
                    } else if run == 0 && seq == 0 {
                        // a device new to this box looked at everything as it started
                        Some(vec![])
                    } else if run != self.run || seq > l.seq {
                        None
                    } else if seq == l.seq {
                        Some(vec![])
                    } else if l.ring.front().is_some_and(|(first, _)| *first <= seq + 1) {
                        Some(l.ring.iter().filter(|(s, _)| *s > seq).copied().collect())
                    } else {
                        None
                    };
                    (l.seq, missed)
                }
                None => (0, if !ok || (run == 0 && seq == 0) || (run == self.run && seq == 0) { Some(vec![]) } else { None }),
            };
            let _ = tx.send(Frame::Followed { space, ok, run: self.run, seq: now_seq });
            if !ok {
                continue;
            }
            match missed {
                Some(m) => {
                    for (seq, topic) in m {
                        let _ = tx.send(Frame::Signal { space, seq, topic });
                    }
                }
                None => {
                    let _ = tx.send(Frame::Gap { space, run: self.run, seq: now_seq });
                }
            }
        }
        let sub = id.unwrap_or_else(|| {
            st.next += 1;
            st.next
        });
        let (sent, epoch) = st.subs.remove(&sub).map(|s| (s.sent, s.epoch)).unwrap_or_default();
        st.subs.insert(sub, Sub { device: f.device, wants, tx: tx.clone(), conn: conn.clone(), sent, epoch });
        let was_parked = st.parked.remove(&f.device).is_some();
        drop(st);
        if let Some(b) = &self.batcher {
            b.forget(&f.device);
        }
        if was_parked {
            self.save_parked();
        }
        self.interest_changed.notify_one();
        Some((sub, f.seal, std::mem::take(&mut f.push), kept))
    }

    // A box to box session, either way: each side says its interest when it
    // changes, and sends `origin` for the spaces the other is interested in
    async fn link(self: Arc<Self>, conn: Conn, s: commonty_transport::Stream) {
        let commonty_transport::Stream { send: mut tx_half, recv: mut rx_half } = s;
        let (tx, mut rx) = Out::new(&conn);
        let id = {
            let mut st = self.st();
            st.next += 1;
            let id = st.next;
            self.links_made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            st.links.insert(id, (conn.key(), Link { tx: tx.clone(), interest: HashSet::new(), first_asked: None, served: None, serve_due: false }));
            id
        };
        let writer = tokio::spawn(async move {
            while let Some(f) = rx.recv().await {
                if wire::write(&mut tx_half, &f).await.is_err() {
                    break;
                }
            }
        });
        let (spaces, present) = self.interest();
        let _ = tx.send(Frame::Interest { spaces, present });
        self.send_all(&tx).await;
        // what was asked again inside AGAIN_EVERY goes once it has passed
        let ticker = {
            let hub = self.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(AGAIN_EVERY).await;
                    let serve = {
                        let mut st = hub.st();
                        let Some((_, l)) = st.links.get_mut(&id) else { break };
                        let serve = l.serve_due && l.served.is_none_or(|t| t.elapsed() >= AGAIN_EVERY);
                        if serve {
                            (l.serve_due, l.served) = (false, Some(Instant::now()));
                        }
                        serve.then(|| l.tx.clone())
                    };
                    hub.ask_due();
                    if let Some(tx) = serve {
                        hub.send_all(&tx).await;
                    }
                }
            })
        };
        while let Ok(frame) = wire::read(&mut rx_half).await {
            match frame {
                Frame::Interest { spaces, present } => {
                    let mut st = self.st();
                    if let Some((_, l)) = st.links.get_mut(&id) {
                        l.interest = spaces.into_iter().collect();
                    }
                    // following another box now: no longer parked here
                    let before = st.parked.len();
                    for d in &present {
                        st.parked.remove(d);
                    }
                    let changed = st.parked.len() != before;
                    drop(st);
                    if changed {
                        self.save_parked();
                        self.interest_changed.notify_one();
                    }
                }
                Frame::Origin { prefix, topic, change } => {
                    let hub = self.clone();
                    let _ = tokio::task::spawn_blocking(move || hub.origin(&prefix, topic, change)).await;
                }
                Frame::Records(recs) => {
                    let hub = self.clone();
                    let _ = tokio::task::spawn_blocking(move || hub.offer_from(recs, Some(id), None)).await;
                }
                // the other box could not take some records yet: every
                // record held, in order, at most once in AGAIN_EVERY
                Frame::Again => {
                    let now = {
                        let mut st = self.st();
                        match st.links.get_mut(&id) {
                            Some((_, l)) if l.served.is_none_or(|t| t.elapsed() >= AGAIN_EVERY) => {
                                l.served = Some(Instant::now());
                                true
                            }
                            Some((_, l)) => {
                                l.serve_due = true;
                                false
                            }
                            None => false,
                        }
                    };
                    if now {
                        self.send_all(&tx).await;
                    }
                }
                _ => break,
            }
        }
        ticker.abort();
        {
            // a link closed right after it was first asked again: an older box
            let mut st = self.st();
            if let Some((k, l)) = st.links.remove(&id) {
                st.asking.entry(k).or_default().closed(l.first_asked, Instant::now());
            }
        }
        writer.abort();
        conn.close("done");
    }

    // every record held, to one linked box, in the order it is taken in
    async fn send_all(&self, tx: &Out) {
        let Some(carry) = self.carry.get().cloned() else { return };
        let recs = tokio::task::spawn_blocking(move || carry.all()).await.unwrap_or_default();
        for f in wire::record_frames(recs) {
            if !tx.send(f) {
                break;
            }
        }
    }

    // each linked box due to be asked for everything again, whose wait has
    // passed and that knows `Again`: asked on one of its links
    fn ask_due(&self) {
        let now = Instant::now();
        let mut st = self.st();
        let State { links, asking, .. } = &mut *st;
        let mut done: HashSet<NodeKey> = HashSet::new();
        for (k, l) in links.values_mut() {
            if done.contains(k) {
                continue;
            }
            if asking.entry(*k).or_default().ask(now) {
                done.insert(*k);
                l.first_asked.get_or_insert(now);
                self.asked_again.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let _ = l.tx.send(Frame::Again);
            }
        }
    }

    /// Keeps a link to each of the fleet's other boxes while this box has
    /// any interest, and tells every link its interest when it changes
    pub async fn keep_links(self: Arc<Self>, transport: Arc<dyn Transport>, boxes: Arc<dyn Fn() -> Vec<NodeAddr> + Send + Sync>) {
        let mut said: Option<(Vec<SpaceId>, Vec<Key>)> = None;
        loop {
            let _ = tokio::time::timeout(Duration::from_secs(60), self.interest_changed.notified()).await;
            // changes that come together go as one
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now_interest = self.interest();
            let carries = self.carry.get().is_some();
            if !now_interest.0.is_empty() || carries {
                let linked: HashSet<NodeKey> = self.st().links.values().map(|(k, _)| *k).collect();
                for addr in boxes() {
                    if addr.key == self.me || linked.contains(&addr.key) {
                        continue;
                    }
                    let (hub, t) = (Arc::downgrade(&self), transport.clone());
                    tokio::spawn(async move { dial_link(hub, t, addr).await });
                }
            }
            if said.as_ref() != Some(&now_interest) {
                let (spaces, present) = now_interest.clone();
                for (_, l) in self.st().links.values() {
                    let _ = l.tx.send(Frame::Interest { spaces: spaces.clone(), present: present.clone() });
                }
                said = Some(now_interest);
            }
        }
    }

    /// Looks at every follower and parked device every two seconds
    pub async fn sweep(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let hub = self.clone();
            let _ = tokio::task::spawn_blocking(move || hub.recheck()).await;
        }
    }

    fn load_parked(&self) {
        let Some(path) = &self.parked_file else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let mut st = self.st();
        for line in text.lines() {
            if let Some((d, p)) = parse_parked(line) {
                st.parked.insert(d, p);
            }
        }
    }

    fn save_parked(&self) {
        let Some(path) = &self.parked_file else {
            return;
        };
        let text: String = self.st().parked.iter().map(|(d, p)| format_parked(d, p) + "\n").collect();
        let tmp = path.with_extension("new");
        let done = std::fs::write(&tmp, text).and_then(|_| std::fs::File::open(&tmp)?.sync_all()).and_then(|_| std::fs::rename(&tmp, path));
        if let Err(e) = done {
            eprintln!("feed: keeping parked devices: {e}");
        }
    }
}

async fn dial_link(hub: Weak<Hub>, t: Arc<dyn Transport>, addr: NodeAddr) {
    let Ok(Ok(conn)) = tokio::time::timeout(DIAL, t.dial(&addr, crate::ALPN)).await else {
        return;
    };
    if conn.peer().kind != Kind::Box {
        conn.close("not a box");
        return;
    }
    let Ok(s) = conn.open().await else {
        return;
    };
    if let Some(hub) = hub.upgrade() {
        hub.link(conn, s).await;
    }
}

// one parked device a line: device seal since woken push prefix[=reader] ...
fn format_parked(d: &Key, p: &Parked) -> String {
    let wants: Vec<String> = p
        .wants
        .iter()
        .map(|w| match &w.reader {
            Some(r) => format!("{}={}", w.prefix, hex::encode(r)),
            None => w.prefix.clone(),
        })
        .collect();
    let push = if p.push.is_empty() { "-".to_string() } else { hex::encode(&p.push) };
    format!("{} {} {} {} {} {}", hex::encode(d), hex::encode(p.seal), p.since, p.woken, push, wants.join(" "))
}

fn parse_parked(line: &str) -> Option<(Key, Parked)> {
    let mut it = line.split(' ');
    let key = |s: &str| -> Option<Key> {
        let mut k = [0u8; 32];
        hex::decode_to_slice(s, &mut k).ok()?;
        Some(k)
    };
    let d = key(it.next()?)?;
    let seal = key(it.next()?)?;
    let since = it.next()?.parse().ok()?;
    let woken = it.next()?.parse().ok()?;
    let push = match it.next()? {
        "-" => vec![],
        h => hex::decode(h).ok()?,
    };
    let wants = it
        .map(|w| match w.split_once('=') {
            Some((p, r)) => Some(Want { prefix: p.to_string(), reader: Some(key(r)?) }),
            None => Some(Want { prefix: w.to_string(), reader: None }),
        })
        .collect::<Option<Vec<_>>>()?;
    if wants.iter().any(|w| !prefix_ok(&w.prefix)) {
        return None;
    }
    Some((d, Parked { seal, push, wants, since, woken }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parked_devices_are_kept_line_by_line() {
        let p = Parked {
            seal: [2; 32],
            push: vec![1, 2, 3],
            wants: vec![
                Want { prefix: format!("o/{}/", "cd".repeat(32)), reader: None },
                Want { prefix: "s/r/files/x/".into(), reader: Some([5; 32]) },
            ],
            since: 10,
            woken: 11,
        };
        let line = format_parked(&[1; 32], &p);
        let (d, q) = parse_parked(&line).unwrap();
        assert_eq!(d, [1; 32]);
        assert_eq!((q.seal, q.push, q.since, q.woken), (p.seal, p.push, p.since, p.woken));
        assert_eq!(q.wants.len(), 2);
        assert_eq!(q.wants[1].reader, Some([5; 32]));
        assert!(parse_parked("zz").is_none());
    }

    // A record that stays early for good (an account the log will never
    // count) settles down: over a day, wanted again at every take and
    // nothing ever kept, the box is asked a few dozen times, not every 5 s
    #[test]
    fn asking_again_for_a_record_early_for_good_settles_down() {
        let start = Instant::now();
        let mut a = Asking::default();
        let mut asked = 0;
        let mut t = start;
        while t < start + Duration::from_secs(86_400) {
            // a take every second from that box, each wanting it again
            a.want();
            if a.ask(t) {
                asked += 1;
            }
            t += Duration::from_secs(1);
        }
        // 5 s doubling to an hour is 10 asks, then one an hour
        assert!(asked <= 40, "{asked} times in a day");
        assert!(asked >= 20, "{asked}: still asked now and then");
        // a take after asking that kept something: the wait starts over
        a.kept();
        a.want();
        assert!(a.ask(t));
        a.want();
        assert!(!a.ask(t + Duration::from_secs(4)));
        assert!(a.ask(t + AGAIN_EVERY));
    }

    // A record a device sent, or this box's own, makes asking due but never
    // shortens the wait: `want` alone after asking keeps the doubled wait
    #[test]
    fn a_device_cannot_make_boxes_send_everything_at_will() {
        let mut a = Asking::default();
        let t = Instant::now();
        a.want();
        assert!(a.ask(t));
        a.want();
        assert!(a.ask(t + AGAIN_EVERY));
        // the wait is 10 s now; devices wanting it at every second change nothing
        for s in 1..10 {
            a.want();
            assert!(!a.ask(t + AGAIN_EVERY + Duration::from_secs(s)));
        }
        assert!(a.ask(t + AGAIN_EVERY + Duration::from_secs(10)));
    }

    // A box that closes its link right after it is first asked again does not
    // know `Again`: it is not asked again for a day, so the two keep a link
    #[test]
    fn an_older_box_is_not_asked_again() {
        let mut a = Asking::default();
        let t = Instant::now();
        a.want();
        assert!(a.ask(t));
        a.closed(Some(t), t + Duration::from_secs(1));
        assert!(a.is_old(t + Duration::from_secs(2)));
        for h in 0..23 {
            a.want();
            assert!(!a.ask(t + Duration::from_secs(3600 * h + 2)));
        }
        // a link that closes long after it was asked is no sign of an older box
        let mut b = Asking::default();
        b.want();
        assert!(b.ask(t));
        b.closed(Some(t), t + AGAIN_OLD_WITHIN + Duration::from_secs(1));
        assert!(!b.is_old(t + AGAIN_OLD_WITHIN + Duration::from_secs(2)));
    }
}
