use crate::account::ACCOUNT;
use crate::boxes::PieceStore;
use crate::codec::{Reader, Writer};
use crate::erasure;
use crate::keys::{verify, Signers};
use crate::piece;
use crate::stripe::{hex, keep_name, parse_stripe_name, piece_name, stripe_name, Keep, Stripe};
use crate::Error;
use commonty_storage_core::durable::Holder;
use commonty_storage_core::order::Hash;
use commonty_storage_core::place::Place;
use commonty_storage_core::repair::{give_way_to, plan, repairer, tasks_for, threshold, Report as Seen, Task, LOST, URGENT_AFTER};
use commonty_storage_core::throttle::{take, Bucket};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

// One rebuild of one piece. The fixed rule picks a repairer from what each box
// sees; boxes that see different silences can each pick themselves, so a box
// must also hold the lease for the piece before it writes the rebuilt copy.
//
// The Worker is told only the owner and the piece's id (piece_id), never
// the stripe: it cannot tell which pieces belong together, and only a box
// holding the stripe's record can make the id (docs/design/addresses.md,
// Repair). The rest stays on the boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lease {
    // whose space the stripe is in: receipts name it, so one owner's cannot
    // stand for another's piece
    pub owner: Hash,
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub piece: u64,
    // piece_id of the piece's signed fingerprint: all the Worker hears of it
    pub id: Hash,
    // the piece's Merkle root and length, told the Worker at the commit so
    // it can spot-check the rebuilt copy by its id alone
    pub root: Hash,
    pub piece_len: u64,
}

// The id a piece is named by to the Worker: from its fingerprint, which only
// the owner-signed stripe record (and the piece) carries
pub fn piece_id(fingerprint: &Hash) -> Hash {
    blake3::derive_key("commonty repair piece v1", fingerprint)
}

impl Lease {
    // the lease of piece `piece` of `st`, in `owner`'s space
    pub fn of(owner: Hash, st: &Stripe, piece: u64) -> Option<Lease> {
        let fp = st.fingerprints.get(piece as usize)?;
        Some(Lease {
            owner,
            bundle: st.bundle,
            k: st.k,
            m: st.m,
            piece,
            id: piece_id(fp),
            root: st.roots.get(piece as usize).copied().unwrap_or([0; 32]),
            piece_len: st.piece_len,
        })
    }
}

pub const LEASE_FOR: u64 = 600;

// What stays free on a disk that gets a piece only for a better spread: room
// is for what is saved first
pub const MOVE_LEAVES: u64 = 10 << 30;

// How long a stripe stays badly spread before a piece is copied for it, by how
// often copies were made that are gone from where they were put: at once with
// none. A box of 0.47 lets the copy go again once the owner's record leaves it
// out; then after a day, two, four, up to 64
fn spread_after(let_go: u64) -> u64 {
    if let_go == 0 { 0 } else { 86_400 << (let_go - 1).min(6) }
}

// What the arbiter signs when a rebuild is committed: piece `lease.piece` of
// the stripe now lives at `place`, generation `gen`. It is the Worker's word
// only, and deletes nothing: copies go only for the owner's Keep record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub owner: Hash,
    // the piece's id (piece_id), as the lease named it
    pub id: Hash,
    pub place: u64,
    pub gen: u64,
    pub by: [u8; 32],
    pub sig: [u8; 64],
    // a receipt as boxes and Workers up to 0.46 write it, naming the stripe
    // and the piece where this one names the id (0 then): taken while any
    // box or Worker of that kind is about (docs/design/addresses.md, Mixed
    // releases)
    pub stripe: Option<StripePiece>,
}

// one piece of one stripe, as the leases and receipts of 0.46 name it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripePiece {
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub piece: u64,
}

const RECEIPT_V2: &[u8; 28] = b"commonty storage receipt v2\0";
const RECEIPT_V3: &[u8; 28] = b"commonty storage receipt v3\0";

impl Receipt {
    pub fn message(owner: &Hash, id: &Hash, place: u64, gen: u64) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(RECEIPT_V3);
        w.raw(owner);
        w.raw(id);
        w.u64(place);
        w.u64(gen);
        w.buf
    }

    pub fn stripe_message(owner: &Hash, p: &StripePiece, place: u64, gen: u64) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(RECEIPT_V2);
        w.raw(owner);
        w.raw(&p.bundle);
        w.u32(p.k);
        w.u32(p.m);
        w.u64(p.piece);
        w.u64(place);
        w.u64(gen);
        w.buf
    }

    // what the arbiter signed
    fn signed(&self) -> Vec<u8> {
        match &self.stripe {
            Some(p) => Receipt::stripe_message(&self.owner, p, self.place, self.gen),
            None => Receipt::message(&self.owner, &self.id, self.place, self.gen),
        }
    }

    // the receipt of this lease's piece
    pub fn matches(&self, lease: &Lease) -> bool {
        self.owner == lease.owner
            && match &self.stripe {
                Some(p) => (p.bundle, p.k, p.m, p.piece) == (lease.bundle, lease.k, lease.m, lease.piece),
                None => self.id == lease.id,
            }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.signed();
        b.extend_from_slice(&self.by);
        b.extend_from_slice(&self.sig);
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Receipt, Error> {
        let mut r = Reader::new(bytes);
        let kind = r.raw(28)?;
        let (v2, v3) = (kind == RECEIPT_V2, kind == RECEIPT_V3);
        if !v2 && !v3 {
            return Err(Error::Corrupt("not a receipt"));
        }
        let owner = r.hash()?;
        let (id, stripe) = if v2 {
            let p = StripePiece { bundle: r.hash()?, k: r.u32()?, m: r.u32()?, piece: r.u64()? };
            ([0; 32], Some(p))
        } else {
            (r.hash()?, None)
        };
        let place = r.u64()?;
        let gen = r.u64()?;
        let by = r.hash()?;
        let sig: [u8; 64] = r.raw(64)?.try_into().map_err(|_| Error::Corrupt("sig"))?;
        if !r.done() {
            return Err(Error::Corrupt("receipt"));
        }
        Ok(Receipt { owner, id, place, gen, by, sig, stripe })
    }

    pub fn signed_by(&self, key: &[u8; 32]) -> bool {
        &self.by == key && verify(key, &self.signed(), &self.sig)
    }
}

// where the newest receipt for a piece is kept, beside the piece
pub fn receipt_name(bundle: &Hash, k: u32, m: u32, piece: u64) -> String {
    format!("receipts/{}.{}-{}.{}", hex(bundle), k, m, piece)
}

// "receipts/<bundle>.<k>-<m>.<piece>": the stripe and the piece
pub fn parse_receipt_name(name: &str) -> Option<(Hash, u32, u32, u64)> {
    let rest = name.strip_prefix("receipts/")?;
    let (stripe, piece) = rest.rsplit_once('.')?;
    let (bundle, k, m) = parse_stripe_name(&format!("stripes/{stripe}"))?;
    let piece: u64 = piece.parse().ok()?;
    (receipt_name(&bundle, k, m, piece) == name).then_some((bundle, k, m, piece))
}

// what an arbiter answers a claim
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    // with the last generation committed, a hint only; None from a Worker of
    // an older release, which does not say
    Granted(Option<u64>),
    // or not reached
    Refused,
}
impl Claim {
    pub fn granted(self) -> bool {
        matches!(self, Claim::Granted(_))
    }
}

// Who settles which box rebuilds: a Cloudflare Worker in the fleet, a local
// table here. `seen_gen` is the newest generation of the piece the claimant
// knows of; a claim from a box that has not seen the last committed rebuild
// is refused, so a stale view cannot rebuild the same loss twice.
//
// The arbiter signs only what it decided itself: the target is bound when the
// lease is granted (never the claimant's own place: a repairer holds a
// sibling, and a place that is the only holder of one is never a target), and the
// generation is the last committed one plus one, whatever the claimant says.
pub trait Arbiter: Send + Sync {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen_gen: u64, now: u64) -> Claim;
    // the rebuilt copy is written to the target bound at the claim: the
    // signed receipt, or None if the lease was lost
    fn commit(&self, lease: &Lease, by: u64, now: u64) -> Option<Receipt>;
    // the holder gives its claim back: nothing came of it
    fn release(&self, _lease: &Lease, _by: u64) {}
    // a receipt this arbiter signed
    fn trusts(&self, r: &Receipt) -> bool;
}

// the lease of one piece: who holds it, until when, for which target, and
// the newest generation committed
#[derive(Clone, Copy, Debug)]
struct LeaseState {
    holder: u64,
    until: u64,
    target: u64,
    gen: Option<u64>,
}

pub struct LocalArbiter {
    table: Mutex<BTreeMap<Lease, LeaseState>>,
    key: SigningKey,
}

impl LocalArbiter {
    // a new key; no randomness, no arbiter
    pub fn new() -> Result<LocalArbiter, Error> {
        Ok(LocalArbiter::from_seed(crate::crypto::random_bytes()?))
    }

    // the same key every time, from a secret the caller keeps
    pub fn from_seed(seed: [u8; 32]) -> LocalArbiter {
        LocalArbiter {
            table: Mutex::new(BTreeMap::new()),
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }
}

impl Arbiter for LocalArbiter {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen_gen: u64, now: u64) -> Claim {
        if target == by {
            return Claim::Refused;
        }
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let e = t.entry(*lease).or_insert(LeaseState {
            holder: by,
            until: 0,
            target,
            gen: None,
        });
        if e.gen.is_some_and(|g| g > seen_gen) {
            return Claim::Refused;
        }
        if e.holder != by && now < e.until {
            return Claim::Refused;
        }
        e.holder = by;
        e.until = now + LEASE_FOR;
        e.target = target;
        Claim::Granted(Some(e.gen.unwrap_or(0)))
    }

    fn commit(&self, lease: &Lease, by: u64, now: u64) -> Option<Receipt> {
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let e = t.get_mut(lease)?;
        if e.holder != by || now >= e.until {
            return None;
        }
        let gen = e.gen.map_or(1, |g| g.saturating_add(1));
        e.until = 0;
        e.gen = Some(gen);
        let place = e.target;
        Some(Receipt {
            owner: lease.owner,
            id: lease.id,
            place,
            gen,
            by: self.key(),
            sig: self
                .key
                .sign(&Receipt::message(&lease.owner, &lease.id, place, gen))
                .to_bytes(),
            stripe: None,
        })
    }

    fn release(&self, lease: &Lease, by: u64) {
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = t.get_mut(lease).filter(|e| e.holder == by) {
            e.until = 0;
        }
    }

    fn trusts(&self, r: &Receipt) -> bool {
        r.signed_by(&self.key())
    }
}

// no arbiter: what the naive rule does, kept to show the race in tests. It
// grants everything and signs nothing anyone trusts.
pub struct NoArbiter;

static NO_ARBITER_TARGETS: Mutex<BTreeMap<(Lease, u64), u64>> = Mutex::new(BTreeMap::new());

impl Arbiter for NoArbiter {
    fn claim(&self, lease: &Lease, by: u64, target: u64, _: u64, _: u64) -> Claim {
        NO_ARBITER_TARGETS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((*lease, by), target);
        Claim::Granted(Some(0))
    }
    fn commit(&self, lease: &Lease, by: u64, _: u64) -> Option<Receipt> {
        let place = *NO_ARBITER_TARGETS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(*lease, by))?;
        Some(Receipt {
            owner: lease.owner,
            id: lease.id,
            place,
            gen: 1,
            by: [0; 32],
            sig: [0; 64],
            stripe: None,
        })
    }
    fn trusts(&self, _: &Receipt) -> bool {
        false
    }
}

// The boxes as one box sees them: where each is, and a way to reach it (the
// relay, in the fleet). `stores[i]` belongs to `places[i]`.
pub struct Fleet {
    pub places: Vec<Place>,
    pub stores: Vec<Option<Arc<dyn PieceStore>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    // Incremental integrity validation has not completed its required cycle.
    pub scrub_pending: bool,
    pub stripes: usize,
    pub rebuilt: usize,
    pub removed: usize,
    pub bad_pieces: usize,
    pub waiting: usize,
    pub stuck: usize,
    pub no_room: usize,
    // newer stripe records handed to siblings that had missed them
    pub records_sent: usize,
    // rebuilds this box was due to do but another box held the lease for
    pub lease_refused: usize,
    // rebuilds put off because the repair budget was spent
    pub throttled: usize,
    // pieces of the stripes seen that no reachable box holds, and the
    // stripes missing any (status --json on a box)
    pub missing_pieces: usize,
    pub short_stripes: usize,
    // redundant copies left out of the stripe record whose bytes a recovery
    // commitment still pins: retained until the pin expires, then reclaimed
    pub retained: usize,
    // stripes with a holder this box did not ask, its relay budget spent:
    // nothing known against that holder, nothing done
    pub not_asked: usize,
    // rebuilds due that wait for the relay's frames
    pub put_off: usize,
    // pieces this box's records miss, all of them, while a box is gone, and
    // the boxes only the Cloudflare relay reaches, which is why
    pub behind: usize,
    pub relay_only: Vec<String>,
}

impl Report {
    pub fn changed(&self) -> bool {
        self.rebuilt + self.removed + self.retained + self.bad_pieces + self.records_sent > 0
    }

    pub fn add(&mut self, o: &Report) {
        self.scrub_pending |= o.scrub_pending;
        self.stripes += o.stripes;
        self.rebuilt += o.rebuilt;
        self.removed += o.removed;
        self.bad_pieces += o.bad_pieces;
        self.waiting += o.waiting;
        self.stuck += o.stuck;
        self.no_room += o.no_room;
        self.records_sent += o.records_sent;
        self.lease_refused += o.lease_refused;
        self.throttled += o.throttled;
        self.missing_pieces += o.missing_pieces;
        self.short_stripes += o.short_stripes;
        self.retained += o.retained;
        self.not_asked += o.not_asked;
        self.put_off += o.put_off;
        self.behind = self.behind.max(o.behind);
        for b in o.relay_only.iter().filter(|b| !self.relay_only.contains(b)).cloned().collect::<Vec<_>>() {
            self.relay_only.push(b);
        }
    }
}

impl Fleet {
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> {
        let i = self.places.iter().position(|p| p.id == place)?;
        if !self.places[i].up {
            return None;
        }
        self.stores[i].as_ref()
    }
}

// a piece checked whole against the signed fingerprint
pub fn good_piece(store: &dyn PieceStore, st: &Stripe, piece: u32) -> Option<Vec<u8>> {
    good_file(store, &piece_name(&st.bundle, st.k, st.m, piece), st, piece)
}

fn good_file(store: &dyn PieceStore, name: &str, st: &Stripe, piece: u32) -> Option<Vec<u8>> {
    good_bytes(&store.get(name).ok()?, st, piece)
}

/// The data of a piece's file, checked whole against the signed fingerprint
pub(crate) fn good_bytes(file: &[u8], st: &Stripe, piece: u32) -> Option<Vec<u8>> {
    let (head, data) = piece::verify(file, st.fingerprints.get(piece as usize)?).ok()?;
    if head.len != st.piece_len || head.index != piece || head.bundle != st.bundle {
        return None;
    }
    Some(data.to_vec())
}

// A piece's header checked against the signed fingerprint, and its length:
// what a round checks of a box's own piece whose full read is not due, and
// what a device asks of every piece before it lets its cached copy go
pub fn shape_ok(store: &dyn PieceStore, st: &Stripe, piece: u32) -> bool {
    let end = piece::header_size_for(st.piece_len) as u64 + st.piece_len;
    let name = piece_name(&st.bundle, st.k, st.m, piece);
    header_ok(store, st, piece)
        && store.get_range(&name, end - 1, 2).is_ok_and(|b| b.len() == 1)
}

// A cheap sign that a sibling holds a piece: its header, checked against the
// signed fingerprint. A box answering "yes" proves nothing; this costs a few
// kilobytes, and the Worker's spot checks cover the data behind it.
fn header_state(store: &dyn PieceStore, st: &Stripe, piece: u32, spots: u32) -> Word {
    let Some(fp) = st.fingerprints.get(piece as usize) else {
        return Word::Lost;
    };
    let size = piece::header_size_for(st.piece_len) as u64;
    let name = piece_name(&st.bundle, st.k, st.m, piece);
    match store.get_range(&name, 0, size) {
        Ok(bytes) => match piece::parse_header(&bytes, fp) {
            Ok(h) if h.len == st.piece_len && h.index == piece && h.bundle == st.bundle => match spot_leaf(&h, spots) {
                Some(leaf) => block_state(store, &name, size, &h, leaf),
                None => Word::Holds,
            },
            _ => Word::Lost,
        },
        Err(e) => no_answer(&e),
    }
}

// What is known of a holder's piece after asking for it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    // whole at its header, against the signed fingerprint
    Holds,
    // other bytes, or the box's own word that it holds none
    Lost,
    // no answer to this, or a forged or unreadable one: lost only once the
    // silence is long enough
    Silent,
    // this box may not ask (boxes::NotAsked): what was known stands
    NotAsked,
    // not asked, the box did not answer before in this round (round.rs):
    // silent
    Away,
    // not asked, the round is over: no word
    Over,
}

// only the store's own word that it holds no such piece; a forged or
// unreadable answer, a transport error or any other kind may come from
// the path, so it is silence and follows the silence deadline
fn no_answer(e: &std::io::Error) -> Word {
    if crate::boxes::says_absent(e) {
        Word::Lost
    } else if crate::boxes::not_asked(e) {
        Word::NotAsked
    } else if crate::round::is_away(e) {
        Word::Away
    } else if crate::round::is_over(e) {
        Word::Over
    } else {
        Word::Silent
    }
}

fn header_ok(store: &dyn PieceStore, st: &Stripe, piece: u32) -> bool {
    header_state(store, st, piece, 0) == Word::Holds
}

pub const SPOT_EVERY: u32 = 8;

// a block to read of a piece whose header checked out: one time in `every`
// on average, so a round reads headers mostly
fn spot_leaf(h: &piece::Header, every: u32) -> Option<u64> {
    if every == 0 || h.blocks.is_empty() {
        return None;
    }
    let r = crate::crypto::random_bytes().unwrap_or([0; 32]);
    if r[8] as u32 % every != 0 {
        return None;
    }
    Some(u64::from_le_bytes(r[..8].try_into().unwrap_or_default()) % h.blocks.len() as u64)
}

// one block of the piece read and checked against the header the owner's
// fingerprint vouches for: the sibling's spot check of a copy, the boxes'
// own (the Worker never sees which pieces are siblings). The answer is
// header_state's: a block that does not come is silence, never a loss
fn block_state(store: &dyn PieceStore, name: &str, header: u64, h: &piece::Header, leaf: u64) -> Word {
    let at = leaf * piece::BLOCK as u64;
    let len = h.len.saturating_sub(at).min(piece::BLOCK as u64);
    match store.get_range(name, header + at, len) {
        Ok(b) if b.len() as u64 == len && h.blocks.get(leaf as usize).is_some_and(|x| blake3::hash(&b).as_bytes() == x) => Word::Holds,
        Ok(_) => Word::Lost,
        Err(e) => no_answer(&e),
    }
}

// a place for each piece, no place used twice
pub(crate) fn distinct_places(choices: &[Vec<u64>]) -> bool {
    apart(choices).len() == choices.len()
}

// As many pieces as can sit on a place each, with it: (place, piece). By box
// when the choices are boxes: two disks of one box are lost with it.
// (augmenting paths; n is small)
pub(crate) fn apart(choices: &[Vec<u64>]) -> Vec<(u64, usize)> {
    fn assign(
        i: usize,
        choices: &[Vec<u64>],
        owner: &mut Vec<(u64, usize)>,
        seen: &mut BTreeSet<u64>,
    ) -> bool {
        for &p in &choices[i] {
            if !seen.insert(p) {
                continue;
            }
            match owner.iter().position(|o| o.0 == p) {
                None => {
                    owner.push((p, i));
                    return true;
                }
                Some(at) => {
                    let other = owner[at].1;
                    if assign(other, choices, owner, seen) {
                        owner[at] = (p, i);
                        return true;
                    }
                }
            }
        }
        false
    }
    let mut owner: Vec<(u64, usize)> = Vec::new();
    for i in 0..choices.len() {
        assign(i, choices, &mut owner, &mut BTreeSet::new());
    }
    owner
}

// The record a box has under a stripe's name, whoever signed it: none too when
// it does not answer
fn record_at(s: &dyn PieceStore, name: &str) -> Option<Stripe> {
    s.get(name).ok().and_then(|b| Stripe::decode(&b).ok())
}

// Holder lists and revisions are written by boxes, so they are hints, never
// proof. A box drops its own copy of `piece` only when, without it, every
// piece of the stripe is verified in full on a different place: then a lying
// or failing place can cost the stripe at most the one piece it holds. Nor may
// it leave the pieces on fewer boxes than they are on with it.
fn safe_to_drop(fleet: &Fleet, st: &Stripe, my_place: u64, piece: u64) -> bool {
    let mut choices: Vec<Vec<u64>> = vec![Vec::new(); st.n() as usize];
    for h in &st.holders {
        if h.piece >= st.n() as u64 || (h.piece == piece && h.place == my_place) {
            continue;
        }
        let slot = &mut choices[h.piece as usize];
        if slot.contains(&h.place) {
            continue;
        }
        if let Some(s) = fleet.store(h.place) {
            if good_piece(s.as_ref(), st, h.piece as u32).is_some() {
                slot.push(h.place);
            }
        }
    }
    let boxes = |choices: &[Vec<u64>]| {
        apart(&choices.iter().map(|c| c.iter().map(|p| box_of(&fleet.places, *p)).collect()).collect::<Vec<_>>()).len()
    };
    let without = boxes(&choices);
    let whole = choices.iter().all(|c| !c.is_empty()) && distinct_places(&choices);
    whole && {
        choices[piece as usize].push(my_place);
        without == boxes(&choices)
    }
}

// the box a place is a disk of; one of no known box is a box of its own
pub(crate) fn box_of(places: &[Place], place: u64) -> u64 {
    places.iter().find(|p| p.id == place).map_or(place, |p| p.box_id)
}

// The newest generation of a piece this box can know of: the lists' hints and
// the receipts on this box and the stripe's other boxes. A claim naming less
// is refused, so it must survive list entries going (a box that was wiped, a
// copy dropped). A lying Worker can only make claims fail here.
fn known_gen(fleet: &Fleet, st: &Stripe, me: usize, lease: &Lease, arbiter: &dyn Arbiter) -> u64 {
    let listed = listed_gen(st, lease.piece);
    newest_receipt(fleet, st, me, lease, arbiter).map_or(listed, |r| r.gen.max(listed))
}

fn listed_gen(st: &Stripe, piece: u64) -> u64 {
    st.holders.iter().filter(|h| h.piece == piece).map(|h| h.gen).max().unwrap_or(0)
}

fn newest_receipt(fleet: &Fleet, st: &Stripe, me: usize, lease: &Lease, arbiter: &dyn Arbiter) -> Option<Receipt> {
    let my_place = fleet.places[me].id;
    let rname = receipt_name(&st.bundle, st.k, st.m, lease.piece);
    let mut places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
    places.insert(my_place);
    places
        .into_iter()
        .filter_map(|p| {
            if p == my_place {
                fleet.stores[me].as_ref()
            } else {
                fleet.store(p)
            }
        })
        .filter_map(|s| s.get(&rname).ok())
        .filter_map(|b| Receipt::decode(&b).ok())
        .filter(|r| r.matches(lease) && arbiter.trusts(r))
        .max_by_key(|r| r.gen)
}

// The owner's keep record in this box's store, if it is the newest this box
// has acted on and no sibling of the stripe holds a newer one: an old record
// put back is refused, so it cannot bring back an old decision.
fn fresh_keep(fleet: &Fleet, st: &Stripe, me: usize, owner: &Signers) -> Option<Keep> {
    let mine = fleet.stores[me].as_ref()?;
    let my_place = fleet.places[me].id;
    let name = keep_name(&st.bundle, st.k, st.m);
    let valid = |b: Vec<u8>| {
        Keep::decode(&b)
            .ok()
            .filter(|kp| kp.valid(owner) && (kp.bundle, kp.k, kp.m) == (st.bundle, st.k, st.m))
    };
    let kp = mine.get(&name).ok().and_then(valid)?;
    let seen = format!("keepseen/{}.{}-{}", hex(&st.bundle), st.k, st.m);
    let mark = mine
        .get(&seen)
        .ok()
        .and_then(|b| <[u8; 8]>::try_from(b.as_slice()).ok())
        .map_or(0, u64::from_le_bytes);
    let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
    let newer_elsewhere = places
        .into_iter()
        .filter(|p| *p != my_place)
        .filter_map(|p| fleet.store(p))
        .filter_map(|s| s.get(&name).ok())
        .filter_map(valid)
        .any(|o| o.rev > kp.rev);
    if kp.rev < mark || newer_elsewhere {
        return None;
    }
    if kp.rev > mark && mine.put(&seen, &kp.rev.to_le_bytes()).is_err() {
        return None;
    }
    Some(kp)
}

// One box's round: for each stripe it holds a piece of, ask the siblings,
// let the core plan, and do the part the plan gives this box. It reads and
// writes only encrypted pieces and signed records; it holds no key.
// what a round needs besides the boxes: who settles leases, the repair
// budget, and the time
pub struct Helpers<'a> {
    pub arbiter: &'a dyn Arbiter,
    pub throttle: &'a Throttle,
    pub now: u64,
    // which of the box's own pieces this round reads in full
    pub full: FullCheck,
    // how long each holder has not served its piece
    pub quiet: &'a Quiet,
    // a sibling's copy whose header checks out has a random block read too,
    // one time in this many: SPOT_EVERY; 0 never, 1 always
    pub spots: u32,
    pub frames: &'a dyn Frames,
}

// What asking a box costs that only the Cloudflare relay reaches: this box has
// few frames a day (relay_budget.rs in core/storage/net). Repair says before
// each stripe, and again before a rebuild, what the next questions are for;
// one with no frame for it is not asked (boxes::NotAsked), at no cost
pub trait Frames {
    // the stripe is only looked after
    fn look(&self);
    // a piece of it is to be rebuilt, which takes about `frames`: whether
    // they are there, all of them. If not, none is left for the stripe
    fn rebuild(&self, frames: u32) -> bool;
    // whether looking after it took any
    fn looked(&self) -> bool {
        false
    }
    // whether this is a box's own round, which keeps notes (deliver); a
    // device repairing by hand does not, no later round of it is sure
    fn notes(&self) -> bool {
        false
    }
    // what another box said of a piece it is to hold, asked just now
    fn said(&self, _place: u64, _holds: bool) {}
    // whether the owner's account has still to go to a box in this round
    fn owes_account(&self, _owner: &[u8; 32], _place: u64) -> bool {
        true
    }
}

// every box is asked, always
pub struct Unmetered;
impl Frames for Unmetered {
    fn look(&self) {}
    fn rebuild(&self, _: u32) -> bool {
        true
    }
}

// (piece, place) as the records on the other holders name them
fn copies_told(fleet: &Fleet, st: &Stripe, my_place: u64) -> BTreeSet<(u64, u64)> {
    let name = stripe_name(&st.bundle, st.k, st.m);
    let others: BTreeSet<u64> = st.holders.iter().map(|h| h.place).filter(|p| *p != my_place).collect();
    others.into_iter()
        .filter_map(|p| record_at(fleet.store(p)?.as_ref(), &name))
        .filter(|r| r.content_commitment() == st.content_commitment())
        .flat_map(|r| r.holders)
        .map(|h| (h.piece, h.place))
        .collect()
}

// the most a rebuild of one stripe sends: of each holder its receipt, its
// record, read and sent, and the account; k pieces of at most two messages,
// and the piece, its receipt and record to the box it goes to
fn frames_for(st: &Stripe) -> u32 {
    5 * st.n() + 2 * st.k
}

// When each holder (place, piece) first failed to serve its piece. A box that
// stays up and answers everything else but never that one piece is silent for
// that piece alone, and the piece is rebuilt once that silence passes the
// deadline. Kept on disk, so a restart does not start the clocks again.
pub struct Quiet {
    file: Option<(std::path::PathBuf, String)>,
    scale: u64,
    // holder -> (first unanswered, last unanswered), in the caller's clock
    since: Mutex<BTreeMap<String, (u64, u64)>>,
    dirty: std::sync::atomic::AtomicBool,
    // the pieces a box refused, and why: each is said once, not every round
    refused: Mutex<BTreeMap<String, String>>,
}

// Another box's words as they may be kept and printed: on one line, nothing in
// them a terminal acts on, at most 200 bytes
fn said(words: &str) -> String {
    let mut out = String::new();
    for c in words.chars() {
        let c = if matches!(c, '\'' | '"') { c.to_string() } else { c.escape_debug().to_string() };
        if out.len() + c.len() > 200 {
            break;
        }
        out += &c;
    }
    out
}

// a holder not asked about for this long has gone (rebuilt elsewhere, or its
// stripe deleted): its clock is dropped
const QUIET_FORGOTTEN: u64 = 4 * WEEK;
const QUIET_MAX_FILE: u64 = 16 << 20;

impl Default for Quiet {
    fn default() -> Self {
        Quiet::new(None, 1)
    }
}

impl Quiet {
    fn new(file: Option<(std::path::PathBuf, String)>, scale: u64) -> Quiet {
        Quiet { file, scale: scale.max(1), since: Mutex::new(BTreeMap::new()), dirty: false.into(), refused: Mutex::default() }
    }

    // the clocks kept in `dir`/`name`; an unreadable file starts them again
    pub fn open(dir: &std::path::Path, name: &str, scale: u64) -> Quiet {
        use std::io::Read;
        let q = Quiet::new(Some((dir.to_path_buf(), name.to_string())), scale);
        let mut bytes = Vec::new();
        let read = std::fs::File::open(dir.join(name))
            .and_then(|f| f.take(QUIET_MAX_FILE + 1).read_to_end(&mut bytes));
        if read.is_ok() && bytes.len() as u64 <= QUIET_MAX_FILE {
            if let Ok(m) = serde_json::from_slice::<BTreeMap<String, (u64, u64)>>(&bytes) {
                *q.since.lock().unwrap_or_else(|e| e.into_inner()) = m;
            }
        }
        q
    }

    fn key(owner: &[u8], place: u64, st: &Stripe, piece: u32) -> String {
        format!("{}/{}/{}/{piece}", hex(owner), place, stripe_name(&st.bundle, st.k, st.m))
    }

    // the holder did not serve its piece now: how long it has not, counted
    // from the first time
    fn unanswered(&self, key: String, now: u64) -> u64 {
        let mut m = self.since.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry(key).or_insert((now, now));
        e.1 = now.max(e.1);
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        now.saturating_sub(e.0).saturating_mul(self.scale)
    }

    /// This box was itself off for so long: no holder's silence
    pub fn was_off(&self, secs: u64) {
        let mut m = self.since.lock().unwrap_or_else(|e| e.into_inner());
        if secs > 0 && !m.is_empty() {
            m.values_mut().for_each(|(first, last)| (*first, *last) = (first.saturating_add(secs), last.saturating_add(secs)));
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    // not asked now: as long as it was when last asked
    fn standing(&self, key: &str) -> u64 {
        let m = self.since.lock().unwrap_or_else(|e| e.into_inner());
        m.get(key).map_or(0, |(first, last)| last.saturating_sub(*first).saturating_mul(self.scale))
    }

    // whether this refusal of a stripe's piece is news; `why` as `said` made it
    fn refused(&self, stripe: String, why: String) -> bool {
        let mut m = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= 4096 && !m.contains_key(&stripe) {
            m.clear();
        }
        m.insert(stripe, why.clone()) != Some(why)
    }

    // the holder answered for its piece (it serves it, or said it is gone)
    fn answered(&self, key: &str) {
        let mut m = self.since.lock().unwrap_or_else(|e| e.into_inner());
        if m.remove(key).is_some() {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    // writes the clocks down if they changed
    pub fn save(&self, now: u64) -> std::io::Result<()> {
        let Some((dir, name)) = &self.file else { return Ok(()) };
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        let bytes = {
            let mut m = self.since.lock().unwrap_or_else(|e| e.into_inner());
            m.retain(|_, (_, last)| now.saturating_sub(*last).saturating_mul(self.scale) < QUIET_FORGOTTEN);
            serde_json::to_vec(&*m).map_err(std::io::Error::other)?
        };
        crate::boxes::atomic_write(dir, name, &bytes, None).inspect_err(|_| {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        })
    }
}

// What came of asking a box whether it is there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Answered,
    Silent,
    // boxes::NotAsked
    NotAsked,
}

// How long each place has been silent, round by round: since its last answer,
// or since the start for one never heard. Only this box's own refusal to ask
// holds the clock, in the round of the refusal and no longer: a place the
// round says nothing of (a box off the list, a disk its box no longer names)
// grows silent like one that does not answer.
pub struct Silences {
    started: u64,
    round: u64,
    at: BTreeMap<u64, Heard>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    pub at: u64,
    started: u64,
    silent: BTreeMap<u64, (u64, Option<u64>)>,
}

#[derive(Clone, Copy)]
struct Heard {
    // the last answer, or, with nothing against the place since, the last
    // round that did not ask
    from: u64,
    // the last question in vain since then
    vain: Option<u64>,
    // the last round that did not ask
    unasked: u64,
}

impl Silences {
    pub fn new(started: u64) -> Silences {
        Silences { started, round: 0, at: BTreeMap::new() }
    }

    /// To be kept over a restart: for how long each has been silent, not since
    /// when, so the time this box is itself off counts against nobody
    pub fn keep(&self, now: u64) -> Kept {
        let ago = |t: u64| now.saturating_sub(t);
        Kept { at: now, started: ago(self.started), silent: self.at.iter().map(|(p, h)| (*p, (ago(h.from), h.vain.map(ago)))).collect() }
    }

    pub fn kept(k: &Kept, now: u64) -> Silences {
        let since = |ago: u64| now.saturating_sub(ago);
        let at = k.silent.iter().map(|(p, (from, vain))| (*p, Heard { from: since(*from), vain: vain.map(since), unasked: 0 })).collect();
        Silences { started: since(k.started), round: 0, at }
    }

    // a round begins: what the last one did not ask no longer holds
    pub fn begin(&mut self) {
        self.round += 1;
    }

    pub fn note(&mut self, place: u64, asked: Asked, now: u64) {
        let e = self.at.entry(place).or_insert(Heard { from: self.started, vain: None, unasked: 0 });
        match asked {
            Asked::Answered => (e.from, e.vain) = (now, None),
            Asked::Silent => e.vain = Some(now),
            Asked::NotAsked => {
                e.unasked = self.round;
                if e.vain.is_none() {
                    e.from = now;
                }
            }
        }
    }

    pub fn places(&self) -> impl Iterator<Item = u64> + '_ {
        self.at.keys().copied()
    }

    pub fn of(&self, place: u64, now: u64) -> u64 {
        match self.at.get(&place) {
            Some(e) if e.unasked == self.round => e.vain.map_or(0, |v| v.saturating_sub(e.from)),
            Some(e) => now.saturating_sub(e.from),
            None => now.saturating_sub(self.started),
        }
    }
}

// A box reads each of its own pieces in full once every `every` seconds, each
// at its own moment in that span, so a round reads only the pieces whose
// moment fell since the last round began (`since`; 0, every piece: a box's
// first round after it starts); the others have their
// header checked against the signed fingerprint and their length. ZFS
// checksums cover silent rot in between. `every` 0 reads every piece in full
// every round (ALWAYS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullCheck {
    pub since: u64,
    pub every: u64,
}

pub const WEEK: u64 = 7 * 24 * 60 * 60;

impl FullCheck {
    pub const ALWAYS: FullCheck = FullCheck { since: 0, every: 0 };

    // the window (since, now] of a cycle `every` long, for the rounds of a box
    // that last began one at `since`
    pub fn due(&self, bundle: &Hash, piece: u32, now: u64) -> bool {
        if self.every == 0 || now.saturating_sub(self.since) >= self.every {
            return true;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&bundle[..8]);
        let at = u64::from_le_bytes(b).wrapping_add((piece as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) % self.every;
        let (a, z) = (self.since % self.every, now % self.every);
        if a <= z {
            a < at && at <= z
        } else {
            at > a || at <= z
        }
    }
}

// Repair's bytes-per-second budget: a token bucket from the core, a minute of
// traffic saved up at most. A rebuild costs the k pieces read and the one
// written, paid in parts no larger than the bucket (the core refuses more).
// Rebuilds waiting for budget queue in the order they first asked, and new
// tokens pay the oldest first; what a rebuild has paid stays with that
// rebuild. So no rebuild starves: one waits at most for the bytes queued
// before it, its own and nothing after, at `rate`, less what the bucket holds.
// Entries nobody asked about for STALE_AFTER seconds are dropped.
pub struct Throttle {
    pub rate: u64,
    pub burst: u64,
    state: Mutex<ThrottleState>,
}

pub const STALE_AFTER: u64 = 3600;

struct Waiting {
    rebuild: Lease,
    bytes: u64,
    paid: u64,
    asked: u64,
}

struct ThrottleState {
    bucket: Option<Bucket>,
    queue: Vec<Waiting>,
}

impl Throttle {
    pub fn new(rate: u64) -> Throttle {
        let burst = rate.saturating_mul(60).max(1);
        Throttle {
            rate,
            burst,
            state: Mutex::new(ThrottleState {
                bucket: None,
                queue: Vec::new(),
            }),
        }
    }

    // May `rebuild` (costing `bytes`) go ahead now? True once it is paid in full.
    pub fn take(&self, rebuild: &Lease, bytes: u64, now: u64) -> bool {
        if self.rate == 0 {
            return true;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|w| {
            w.rebuild == *rebuild || w.paid >= w.bytes || now.saturating_sub(w.asked) < STALE_AFTER
        });
        match st.queue.iter_mut().find(|w| w.rebuild == *rebuild) {
            Some(w) => {
                w.asked = now;
                // the same rebuild asking again with another size starts over
                if w.bytes != bytes {
                    w.bytes = bytes;
                    w.paid = w.paid.min(bytes);
                }
            }
            None => st.queue.push(Waiting {
                rebuild: *rebuild,
                bytes,
                paid: 0,
                asked: now,
            }),
        }
        let mut b = st.bucket.unwrap_or(Bucket {
            tokens: self.burst,
            last: now,
        });
        // pay the oldest first; stop at the first that cannot be paid in full
        'queue: for w in st.queue.iter_mut() {
            while w.paid < w.bytes {
                let part = (w.bytes - w.paid).min(self.burst);
                let (ok, next) = take(b, now, self.rate, self.burst, part);
                b = next;
                if !ok {
                    break 'queue;
                }
                w.paid += part;
            }
        }
        st.bucket = Some(b);
        let at = st.queue.iter().position(|w| w.rebuild == *rebuild);
        match at {
            Some(i) if st.queue[i].paid >= st.queue[i].bytes => {
                st.queue.remove(i);
                true
            }
            _ => false,
        }
    }

    // a rebuild that will not happen (another box did it): its place goes
    pub fn abandon(&self, rebuild: &Lease) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|w| w.rebuild != *rebuild);
    }

    // after a round: rebuilds nobody asked about at `now` are no longer due
    pub fn forget_unasked(&self, now: u64) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|w| w.asked >= now);
    }

    pub fn waiting(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue
            .len()
    }
}

pub fn run_box(
    fleet: &Fleet,
    me: usize,
    owner: &Signers,
    silence: &dyn Fn(u64) -> u64,
    h: &Helpers,
) -> Report {
    let mut report = Report::default();
    let mut after = String::new();
    loop {
        match run_box_batch(fleet, me, owner, silence, h, &after, 32, u64::MAX) {
            Ok((part, next, done, _, _)) => { report.add(&part); after = next; if done { break; } }
            Err(_) => { report.waiting += 1; break; }
        }
    }
    report
}

/// Bounded, resumable scan. The cursor advances only after the whole selected
/// stripe work finishes. A failed listing is not an empty/completed inventory.
#[allow(clippy::too_many_arguments)]
pub fn run_box_batch(
    fleet: &Fleet, me: usize, owner: &Signers, silence: &dyn Fn(u64) -> u64,
    h: &Helpers, after: &str, limit: usize, read_budget: u64,
) -> std::io::Result<(Report, String, bool, u64, usize)> {
    let mine = fleet.stores[me].as_ref().ok_or_else(|| std::io::Error::other("local disk unavailable"))?;
    let page = mine.list_page("stripes/", after, limit.clamp(1, 32))?;
    let done = page.len() < limit.clamp(1, 32);
    let mut selected = Vec::new();
    let mut estimated = 0u64;
    for name in &page {
        // Charge the worst full local validation for each extant local copy.
        // Header checks, repairs and replayed work after a crash remain safe.
        let cost = if read_budget == u64::MAX { 0 } else { match mine.get(name).ok().and_then(|b| Stripe::decode(&b).ok()) {
            Some(st) if crate::shared::check_stripe(&st).is_ok() && st.valid(owner) => {
                let copies = (0..st.n()).filter(|i| mine.exists(&piece_name(&st.bundle, st.k, st.m, *i)).unwrap_or(true)).count() as u64;
                copies.saturating_mul((piece::header_size_for(st.piece_len) as u64).saturating_add(st.piece_len))
            }
            _ => 0,
        }};
        if cost > read_budget.saturating_sub(estimated) { break; }
        estimated = estimated.saturating_add(cost);
        selected.push(name.clone());
    }
    if selected.is_empty() && !page.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "scrub stripe exceeds remaining read budget"));
    }
    let (report, looked) = run_box_names(fleet, me, owner, silence, h, &selected);
    // the round was over before the rest: the next goes on there. No piece
    // waits for that and the pass is no worse, it is only not done, which
    // `complete` says
    let complete = done && looked == page.len();
    let next = looked.checked_sub(1).and_then(|i| selected.get(i)).cloned().unwrap_or_else(|| after.to_owned());
    Ok((report, next, complete, estimated, looked))
}

// this box's round over the stripes named, whatever their turn
pub fn run_box_names(
    fleet: &Fleet, me: usize, owner: &Signers, silence: &dyn Fn(u64) -> u64,
    h: &Helpers, names: &[String],
) -> (Report, usize) {
    let (arbiter, now, quiet) = (h.arbiter, h.now, h.quiet);
    let mut report = Report::default();
    let Some(mine) = fleet.stores[me].clone() else {
        return (report, names.len());
    };
    // the places, without the boxes that do not answer in this round
    let mut places = fleet.places.clone();
    let my_place = fleet.places[me].id;
    // the owner's account goes with every record sent, so a sibling that has
    // not seen it yet can check the record's signer
    let account = mine.get(ACCOUNT).ok();
    let given = std::cell::RefCell::new(BTreeSet::new());
    let give = |place: u64, s: &Arc<dyn PieceStore>| {
        if let Some(a) = &account {
            if place != my_place && given.borrow_mut().insert(place) && h.frames.owes_account(&owner.owner, place) {
                let _ = s.put(ACCOUNT, a);
            }
        }
    };
    for (at, listed) in names.iter().enumerate() {
        let Some(named) = parse_stripe_name(listed) else {
            continue;
        };
        let Ok(bytes) = mine.get(listed) else {
            report.waiting += 1; report.scrub_pending = true; continue;
        };
        let Ok(mut st) = Stripe::decode(&bytes) else {
            report.waiting += 1; report.scrub_pending = true; continue;
        };
        // the record must be the owner's, and filed under its own name
        if crate::shared::check_stripe(&st).is_err() || !st.valid(owner) || named != (st.bundle, st.k, st.m) {
            report.waiting += 1; report.scrub_pending = true; continue;
        }
        let name = stripe_name(&st.bundle, st.k, st.m);
        report.stripes += 1;
        h.frames.look();
        let mut changed = false;
        // my own copies: read in full when their turn comes, else their header
        // and length, and in full when those look wrong; one bad in full is
        // thrown away (and rebuilt), a good one the record forgot is put back
        // The owner's record lets a copy of mine go when it keeps the piece at
        // a higher place, and its device had seen the rebuild that made my
        // copy (a record signed before it decided about another copy)
        let keep = fresh_keep(fleet, &st, me, owner);
        let lets_go = |st: &Stripe, i: u32| -> Option<u64> {
            let kp = keep.as_ref()?;
            let y = give_way_to(&kp.kept, i as u64, my_place)?;
            // not to a box with another piece of the stripe: that one's other
            // copy may go at the same moment, and both be there alone
            if st.holders.iter().any(|h| h.place == y && h.piece != i as u64) {
                return None;
            }
            // nor to another disk of its box, while each piece has a box of
            // its own
            let on = |place: u64| box_of(&fleet.places, place);
            if st.holders.iter().any(|h| on(h.place) == on(y) && h.piece != i as u64) {
                let mut listed = vec![Vec::new(); st.n() as usize];
                st.holders.iter().filter(|h| h.piece < st.n() as u64).for_each(|h| listed[h.piece as usize].push(on(h.place)));
                if distinct_places(&listed) {
                    return None;
                }
            }
            let lease = Lease::of(owner.owner, st, i as u64)?;
            let rebuilt_here = mine
                .get(&receipt_name(&st.bundle, st.k, st.m, i as u64))
                .ok()
                .and_then(|b| Receipt::decode(&b).ok())
                .filter(|r| r.matches(&lease) && r.place == my_place && arbiter.trusts(r))
                .map_or(0, |r| r.gen);
            (kp.seen.get(i as usize).copied().unwrap_or(0) >= rebuilt_here).then_some(y)
        };
        let mut own_good: BTreeSet<u32> = BTreeSet::new();
        for i in 0..st.n() {
            let pname = piece_name(&st.bundle, st.k, st.m, i);
            if !mine.exists(&pname).unwrap_or(false) {
                continue;
            }
            let listed = st.holders.iter().any(|h| h.piece == i as u64 && h.place == my_place);
            let good = if h.full.due(&st.bundle, i, now) || !shape_ok(mine.as_ref(), &st, i) {
                good_piece(mine.as_ref(), &st, i).is_some()
            } else {
                true
            };
            if !good {
                // a damaged copy kept as evidence (below) is counted once, while listed
                if listed { report.bad_pieces += 1; }
                let _ = mine.delete(&pname);
                // Retention may atomically restore a pinned alias from its
                // verified archive instead of removing it. A bad copy it keeps
                // (its archive damaged too) is evidence, not a holder: it
                // leaves the record, so another box rebuilds the piece
                if good_piece(mine.as_ref(), &st, i).is_none() {
                    let before = st.holders.len();
                    st.holders.retain(|h| !(h.piece == i as u64 && h.place == my_place));
                    changed |= st.holders.len() != before;
                    continue;
                }
            }
            own_good.insert(i);
            // a copy the owner let go stays out of the record while retention
            // keeps its bytes: put back, it would be let go again every round
            if !listed && lets_go(&st, i).is_some_and(|y| fleet.store(y).is_some_and(|s| good_piece(s.as_ref(), &st, i).is_some())) {
                continue;
            }
            if !listed {
                st.holders.push(Holder {
                    piece: i as u64,
                    place: my_place,
                    gen: 0,
                });
                changed = true;
            }
        }
        // a box holding nothing of the stripe (its copies went bad, or were
        // moved) has only an old record: it drops it and leaves the stripe to
        // the boxes that hold pieces
        let holds_any = (0..st.n()).any(|i| {
            mine.exists(&piece_name(&st.bundle, st.k, st.m, i))
                .unwrap_or(false)
        });
        if !holds_any {
            // the keep record stays: it shows the Worker the piece moved away
            if !owes(mine.as_ref(), &st) {
                let _ = mine.delete(&name);
            }
            report.stripes -= 1;
            continue;
        }
        let mut seen: Vec<Seen> = Vec::new();
        // the holders that answered for their piece now; `seen` has those not
        // asked as alive too, so that nothing is planned against them
        let mut heard: Vec<Holder> = Vec::new();
        let mut not_asked = false;
        let mut over = false;
        // places with a record of other content under this name, which may
        // refuse this one: none is a place for a piece of it
        let mut shut: BTreeSet<u64> = BTreeSet::new();
        let content = st.content_commitment();
        let asked = std::cell::RefCell::new(BTreeMap::new());
        let shuts = |place: u64| place != my_place && *asked.borrow_mut().entry(place).or_insert_with(|| {
            fleet.store(place).and_then(|s| record_at(s.as_ref(), &name)).is_some_and(|r| r.content_commitment() != content)
        });
        let (spots, frames) = (h.spots, h.frames);
        for h in &st.holders {
            let report_for = match fleet.store(h.place) {
                Some(s) => {
                    // a box that answered without the piece has lost it; one
                    // that did not answer (a timeout on a slow link) is only
                    // silent, as a box away is: rebuilding then made a copy
                    // the upload in flight was still writing
                    let present = if h.place == my_place {
                        if own_good.contains(&(h.piece as u32)) { Word::Holds } else { Word::Lost }
                    } else {
                        header_state(s.as_ref(), &st, h.piece as u32, spots)
                    };
                    // a box that answers for everything but this piece is
                    // silent for this piece: its own clock, which the box
                    // being up does not stop
                    let key = Quiet::key(&owner.owner, h.place, &st, h.piece as u32);
                    let silent_for = match present {
                        Word::Holds => { quiet.answered(&key); heard.push(*h); 0 }
                        Word::Lost => { quiet.answered(&key); LOST }
                        Word::Silent => silence(h.place).max(quiet.unanswered(key, now)),
                        // a box that answers now is asked before an old clock
                        // of this piece there counts
                        Word::NotAsked => match silence(h.place) {
                            0 => 0,
                            s => s.max(quiet.standing(&key)),
                        },
                        Word::Away => {
                            // nor is it a place for a piece
                            places.iter_mut().filter(|p| p.id == h.place).for_each(|p| p.up = false);
                            silence(h.place).max(quiet.unanswered(key, now))
                        }
                        Word::Over => { over = true; 0 }
                    };
                    if h.place != my_place && matches!(present, Word::Holds | Word::Lost) {
                        frames.said(h.place, present == Word::Holds);
                    }
                    not_asked |= present == Word::NotAsked;
                    Seen {
                        holder: *h,
                        alive: present == Word::Holds || (present == Word::NotAsked && silent_for == 0),
                        silent_for,
                    }
                }
                None => {
                    let silent_for = silence(h.place);
                    // a disk of a box not asked yet is in no list of places
                    not_asked |= silent_for == 0;
                    Seen { holder: *h, alive: silent_for == 0, silent_for }
                }
            };
            seen.push(report_for);
        }
        // nothing is known of this stripe: the next round begins with it. A
        // first one used the round up alone (none begins in a round that is
        // over, Repairer::round), and is passed: no box may stop repair there
        if over {
            report.stripes -= 1;
            if at == 0 {
                report.waiting += 1;
                report.scrub_pending = true;
            }
            return (report, at.max(1));
        }
        report.not_asked += not_asked as usize;
        // a box that said it lost its piece, and says it has another record
        // here, is no holder of that piece
        let mut left: Vec<Holder> = Vec::new();
        for r in seen.iter().filter(|r| !r.alive && r.silent_for == LOST) {
            if shut.contains(&r.holder.place) || shuts(r.holder.place) {
                shut.insert(r.holder.place);
                left.push(r.holder);
            }
        }
        let alive = (0..st.n() as u64)
            .filter(|i| seen.iter().any(|x| x.alive && x.holder.piece == *i))
            .count();
        let lack = (st.n() as usize).saturating_sub(alive);
        report.missing_pieces += lack;
        report.short_stripes += (lack > 0) as usize;
        let size = (piece::header_size_for(st.piece_len) as u64).saturating_add(st.piece_len);
        let mut places = places.clone();
        let planned = loop {
            places.iter_mut().filter(|p| shut.contains(&p.id)).for_each(|p| p.up = false);
            let p = plan(st.k as u64, st.m as u64, &seen, &places, size, &[]);
            let known = shut.len();
            // asked by a box that would send one there, once it has the frames:
            // for the other boxes' pieces too, so that all plan the same
            let sends = p.as_ref().is_some_and(|p| !tasks_for(p, my_place).is_empty());
            let to: Vec<u64> = p.iter().filter(|_| sends).flat_map(|p| &p.tasks).map(|t| t.target).collect();
            if !to.is_empty() && h.frames.rebuild(frames_for(&st)) {
                shut.extend(to.into_iter().filter(|t| shuts(*t)));
            }
            if shut.len() == known {
                break p;
            }
        };
        let Some(p) = planned else {
            continue;
        };
        // A box that came back still holds what was rebuilt elsewhere while it
        // was away: a double, which stays until an owner's device lets it go,
        // and for good when the rebuilt copy is at a higher place
        // (give_way_to). It counts as a holder, so with as many boxes as
        // pieces and doubles there was no room for the next lost piece. No
        // room is therefore asked again without the doubles (`remove`: every
        // copy but the newest one): a box with nothing else of the stripe may
        // take the piece. The double itself is not touched: should the newest
        // copy die, it is the piece. Holders not asked count as they did when
        // last heard: were one's copy gone, the piece only lands less spread
        let crowded = p.no_room > 0 && !p.remove.is_empty();
        let doubles = p.remove.clone();
        // no box gets a lease for a disk of its own
        let my_box = fleet.places[me].box_id;
        let here = |place: u64| place == my_place || fleet.places.iter().any(|q| q.id == place && q.box_id == my_box);
        let p = if crowded {
            let single: Vec<Seen> = seen.iter().copied().filter(|r| !doubles.contains(&r.holder)).collect();
            plan(st.k as u64, st.m as u64, &single, &places, size, &[]).unwrap_or(p)
        } else {
            p
        };
        report.waiting += p.waiting.len();
        report.no_room += if not_asked { 0 } else { p.no_room as usize };
        if p.stuck {
            report.stuck += 1;
        }
        let mut tasks = tasks_for(&p, my_place);
        if crowded {
            // the box whose turn it is may be of 0.46, which finds no room and
            // does nothing: after twice the wait any other holder does it, one
            // at a time by the lease
            let since = |piece: u64| seen.iter().filter(|r| r.holder.piece == piece).map(|r| r.silent_for).min().unwrap_or(LOST);
            let late = threshold(p.spare).saturating_mul(2);
            tasks.extend(p.tasks.iter().filter(|t| t.repairer != my_place && !here(t.target) && since(t.piece) >= late));
            // The room may be here, where only a double is. This box then
            // counts its own copy as the piece, and the room is where the
            // other copy is
            if p.tasks.iter().any(|t| here(t.target) && since(t.piece) >= late) {
                let own = |piece: u64| own_good.contains(&(piece as u32));
                let turned: Vec<Seen> = seen.iter().copied()
                    .filter(|r| if own(r.holder.piece) { r.holder.place == my_place } else { !doubles.contains(&r.holder) }).collect();
                let turned = plan(st.k as u64, st.m as u64, &turned, &places, size, &[]);
                tasks.extend(turned.iter().flat_map(|q| &q.tasks).filter(|t| !here(t.target) && since(t.piece) >= late));
            }
        }
        // Every piece is there, but two on one box alone (a copy let go since
        // the last lost one was rebuilt): losing it would cost both. One of
        // them counts as missing, for whichever box sees it first. A holder
        // away for less than the wait may come back with its copy
        let mut stacked = 0;
        if lack == 0 && !not_asked && p.tasks.is_empty() {
            let wait = threshold(p.spare.saturating_sub(1));
            let mut there: Vec<&Seen> = seen.iter().filter(|r| r.alive || r.silent_for < wait).collect();
            there.sort_by_key(|r| std::cmp::Reverse((r.holder.gen, r.holder.place)));
            let choices: Vec<Vec<u64>> = (0..st.n() as u64)
                .map(|i| there.iter().filter(|r| r.holder.piece == i).map(|r| r.holder.place).collect()).collect();
            let sits = apart(&choices);
            stacked = choices.len() - sits.len();
            if stacked > 0 {
                let one: Vec<Seen> = seen.iter().copied()
                    .filter(|r| sits.contains(&(r.holder.place, r.holder.piece as usize))).collect();
                let spread = plan(st.k as u64, st.m as u64, &one, &places, size, &[]);
                tasks.extend(spread.iter().flat_map(|q| &q.tasks).filter(|t| !here(t.target)));
            }
            // Nor on two disks of one box, while the stripe can be on more
            // boxes than it is: one piece goes to a box with nothing of it,
            // or else to one with no more than a double. Every move is one box
            // more, and no copy is let go that makes it one less
            // (safe_to_drop): it ends, and nothing goes back and forth
            let on = |place: u64| box_of(&fleet.places, place);
            let sits = apart(&choices.iter().map(|c| c.iter().map(|p| on(*p)).collect()).collect::<Vec<_>>());
            if tasks.is_empty() && sits.len() < choices.len() {
                let one: Vec<Seen> = sits.iter()
                    .filter_map(|(b, i)| there.iter().find(|r| r.holder.piece == *i as u64 && on(r.holder.place) == *b).map(|r| **r)).collect();
                let mut given = BTreeSet::new();
                let mut moves: Vec<Task> = Vec::new();
                for doubles in [false, true] {
                    let taken: BTreeSet<u64> = sits.iter().map(|(b, _)| *b)
                        .chain(seen.iter().filter(|r| if r.alive { !doubles } else { r.silent_for != LOST }).map(|r| on(r.holder.place))).collect();
                    let free: Vec<_> = places.iter().copied().map(|mut p| {
                        // one that did not say its room (u64::MAX) has none for this
                        p.free = if p.free == u64::MAX { 0 } else { p.free.saturating_sub(MOVE_LEAVES) };
                        p.up &= !taken.contains(&p.box_id) && p.free > size;
                        p
                    }).collect();
                    if moves.is_empty() && free.iter().any(|p| p.up) {
                        let spread = plan(st.k as u64, st.m as u64, &one, &free, size, &[]);
                        moves.extend(spread.iter().flat_map(|q| &q.tasks).filter(|t| !here(t.target) && given.insert(on(t.target))));
                    }
                }
                if !moves.is_empty() {
                    // the receipts stay when a copy and its record go. Only
                    // they count: what a box lists may be any number
                    let there = |piece: u64, place: u64| fleet.store(place).is_none() || there.iter().any(|r| (r.holder.piece, r.holder.place) == (piece, place));
                    let let_go = (0..st.n() as u64).filter_map(|i| Some((i, newest_receipt(fleet, &st, me, &Lease::of(owner.owner, &st, i)?, arbiter)?)))
                        .filter(|(i, r)| !there(*i, r.place)).fold(0u64, |n, (_, r)| n.saturating_add(r.gen));
                    // each wait on a clock of its own
                    if let_go > 0 && quiet.unanswered(Quiet::key(&owner.owner, let_go, &st, u32::MAX), now) < spread_after(let_go) {
                        report.waiting += moves.len();
                        moves.clear();
                    }
                }
                tasks.extend(moves);
            }
        }
        // left to another box: short all the same, and said so
        report.waiting += p.tasks.iter().filter(|t| !tasks.iter().any(|x| x.piece == t.piece)).count();
        report.waiting += stacked.saturating_sub(if p.tasks.is_empty() { tasks.len() } else { 0 });
        // a box asked just now is no nearer: begun without the frames, a
        // rebuild ends between a piece and its record
        if !tasks.is_empty() && !h.frames.rebuild(frames_for(&st)) && (not_asked || h.frames.looked()) {
            report.put_off += tasks.len();
            tasks.clear();
        }
        let rebuilt_before = report.rebuilt;
        if !tasks.is_empty() {
            // Admission precedes all full-piece reads and decode work. Keep
            // one reconstruction for the admitted tasks in this stripe.
            let mut reconstructed = None;
            let mut told = None;
            let owed = tasks.len();
            let before = report.rebuilt;
            {
                for t in tasks {
                    let Some(target) = fleet.store(t.target) else {
                        continue;
                    };
                    if shuts(t.target) {
                        report.waiting += 1;
                        continue;
                    }
                    let Some(lease) = Lease::of(owner.owner, &st, t.piece) else {
                        continue;
                    };
                    let cost = st.piece_len.saturating_mul(st.k as u64 + 1);
                    if !h.throttle.take(&lease, cost, now) {
                        report.throttled += 1;
                        continue;
                    }
                    let listed = listed_gen(&st, t.piece);
                    // As far as this box knows, never rebuilt before: claimed as
                    // that. The arbiter counts, and refuses or says so if it
                    // was: the other boxes are asked only about a piece that was,
                    // and a lost box's pieces cost the relay nothing more
                    let own = mine.get(&receipt_name(&st.bundle, st.k, st.m, t.piece)).is_ok();
                    let first = listed == 0 && !own;
                    let early = if first { arbiter.claim(&lease, my_place, t.target, 0, now) } else { Claim::Refused };
                    let claimed = early == Claim::Granted(Some(0));
                    // the piece is there after all: or the claim keeps the others from it
                    let give_back = || if early.granted() { arbiter.release(&lease, my_place) };
                    let receipt = if claimed { None } else { newest_receipt(fleet, &st, me, &lease, arbiter) };
                    // rebuilt by another a moment ago, its record not here yet
                    if let Some(r) = receipt.as_ref().filter(|r| r.gen > listed) {
                        if fleet.store(r.place).is_some_and(|s| header_state(s.as_ref(), &st, t.piece as u32, 1) == Word::Holds) {
                            st.holders.push(Holder { piece: t.piece, place: r.place, gen: r.gen });
                            changed = true;
                            give_back();
                            continue;
                        }
                    }
                    // another holder's list may name a copy that no box told this
                    // one of. A list is only a hint: the copy has to be there
                    let there = if claimed { None } else { Some(&*told.get_or_insert_with(|| copies_told(fleet, &st, my_place))) };
                    let there = there.into_iter().flatten().find(|(piece, place)| {
                        *piece == t.piece
                            && !st.holders.iter().any(|h| (h.piece, h.place) == (*piece, *place))
                            && fleet.store(*place).is_some_and(|s| header_state(s.as_ref(), &st, *piece as u32, 1) == Word::Holds)
                    });
                    if let Some((piece, place)) = there {
                        st.holders.push(Holder { piece: *piece, place: *place, gen: listed });
                        changed = true;
                        give_back();
                        continue;
                    }
                    // rebuilt before and let go since: not again on what was
                    // last heard of a holder, which may be why it was let go.
                    // That box is asked first
                    let gone = seen.iter().filter(|r| r.holder.piece == t.piece && !r.alive && r.silent_for < LOST);
                    let back = receipt.is_some() && gone.map(|r| r.holder).any(|h| {
                        // down or not: it was found silent, which is the point
                        let store = fleet.places.iter().position(|p| p.id == h.place).and_then(|i| fleet.stores[i].as_ref());
                        store.is_some_and(|s| {
                            s.ask_again_hourly();
                            let holds = header_state(s.as_ref(), &st, t.piece as u32, 1) == Word::Holds;
                            if holds {
                                quiet.answered(&Quiet::key(&owner.owner, h.place, &st, t.piece as u32));
                                // the box is back, not this piece alone
                                frames.said(h.place, true);
                            }
                            holds
                        })
                    });
                    if back {
                        give_back();
                        continue;
                    }
                    let seen_gen = receipt.map_or(listed, |r| r.gen.max(listed));
                    if !early.granted() && (first && seen_gen == 0 || !arbiter.claim(&lease, my_place, t.target, seen_gen, now).granted()) {
                        report.lease_refused += 1;
                        continue;
                    }
                    if reconstructed.is_none() {
                        reconstructed = gather(fleet, &st, &seen, mine.as_ref(), not_asked);
                    }
                    let written = reconstructed.as_ref().is_some_and(|all| {
                        let (file, fp) = piece::make(&st.bundle, t.piece as u32, st.k, st.m, &all[t.piece as usize]);
                        let pname = piece_name(&st.bundle, st.k, st.m, t.piece as u32);
                        if st.fingerprints.get(t.piece as usize) != Some(&fp) {
                            return false;
                        }
                        target.put(&pname, &file).inspect_err(|e| {
                            let why = said(&e.to_string());
                            if e.kind() == std::io::ErrorKind::PermissionDenied && quiet.refused(Quiet::key(&owner.owner, 0, &st, 0), why.clone()) {
                                eprintln!("commonty-storage: place {} refused {pname}: {why}", t.target);
                            }
                        }).is_ok()
                    });
                    let committed = written
                        .then(|| arbiter.commit(&lease, my_place, now))
                        .flatten()
                        .filter(|r| r.place == t.target);
                    if committed.is_none() {
                        // or this box's claim keeps the others from it
                        arbiter.release(&lease, my_place);
                    }
                    if let Some(receipt) = committed {
                        // the receipt goes beside the new copy, and here
                        let rname = receipt_name(&st.bundle, st.k, st.m, t.piece);
                        let _ = target.put(&rname, &receipt.encode());
                        let _ = mine.put(&rname, &receipt.encode());
                        st.holders.push(Holder {
                            piece: t.piece,
                            place: t.target,
                            // always above what the list said: a Worker
                            // counts the leases of 0.46 apart, and refuses
                            // a claim that names less than it counted
                            gen: receipt.gen.max(seen_gen.saturating_add(1)),
                        });
                        // it has it: an older clock of this piece there is over
                        quiet.answered(&Quiet::key(&owner.owner, t.target, &st, t.piece as u32));
                        report.rebuilt += 1;
                        changed = true;
                    }
                    // an uncommitted copy stays: deleting it could take a copy
                    // another box wrote and committed meanwhile
                }
            }
            if report.rebuilt - before == owed {
                for i in 0..st.n() {
                    let read = read_name(&st, i);
                    if mine.exists(&read).unwrap_or(false) {
                        let _ = mine.delete(&read);
                    }
                }
            } else if let Some(all) = reconstructed.as_ref().filter(|_| not_asked) {
                // read over the relay and not used: never read twice
                keep_read(mine.as_ref(), &st, all, &own_good);
            }
        }
        // A copy of mine goes only when the owner's record leaves it out and
        // keeps the piece at a higher place, whose copy checks out in full now,
        // and the rest is proven to stand without it. The Worker and the
        // holder lists cannot make a box delete a good copy.
        for i in 0..st.n() {
            let Some(y) = lets_go(&st, i) else {
                continue;
            };
            let pname = piece_name(&st.bundle, st.k, st.m, i);
            if !mine.exists(&pname).unwrap_or(false)
                || !fleet
                    .store(y)
                    .is_some_and(|s| good_piece(s.as_ref(), &st, i).is_some())
            {
                continue;
            }
            if !st
                .holders
                .iter()
                .any(|h| h.piece == i as u64 && h.place == y)
            {
                st.holders.push(Holder {
                    piece: i as u64,
                    place: y,
                    gen: 0,
                });
                changed = true;
            }
            if safe_to_drop(fleet, &st, my_place, i as u64) {
                let listed = st.holders.iter().any(|h| h.piece == i as u64 && h.place == my_place);
                if mine.delete(&pname).is_err() { continue; }
                // A recovery commitment still pins the copy: the store keeps its
                // bytes (retention), but the record leaves it out, so the next
                // commit no longer pins it and expiry reclaims it
                let kept = mine.exists(&pname).unwrap_or(true);
                if kept && !listed { continue; }
                // the newest generation known stays in the list: claims name it
                let gen = Lease::of(owner.owner, &st, i as u64).map_or(0, |lease| known_gen(fleet, &st, me, &lease, arbiter));
                st.holders
                    .retain(|h| !(h.piece == i as u64 && h.place == my_place));
                for h in st.holders.iter_mut() {
                    if h.piece == i as u64 && h.place == y {
                        h.gen = h.gen.max(gen);
                    }
                }
                if kept { report.retained += 1; } else { report.removed += 1; }
                changed = true;
            }
        }
        // holders that answered without their piece, once it lives elsewhere
        let before = st.holders.len();
        let lost: Vec<Holder> = seen
            .iter()
            .filter(|s| !s.alive && s.silent_for == LOST && fleet.store(s.holder.place).is_some())
            .map(|s| s.holder)
            .collect();
        let alive_pieces: BTreeSet<u64> = heard.iter().map(|h| h.piece).collect();
        let all = st.holders.clone();
        st.holders.retain(|h| !left.contains(h));
        st.holders.retain(|h| {
            let replaced = alive_pieces.contains(&h.piece)
                || all.iter().any(|o| o.piece == h.piece && o.gen > h.gen);
            !(lost.contains(h) && replaced)
        });
        changed |= st.holders.len() != before;
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        if changed {
            st.rev += 1;
            let bytes = st.encode();
            // after a rebuild a box must not go on without the record: the
            // target keeps its piece on no list until it comes, and a sibling
            // counts the piece as missing. One long away learns it when back
            let owed = |p: u64| h.frames.notes() && report.rebuilt > rebuilt_before && p != my_place && silence(p) < URGENT_AFTER;
            // the note, then the record here, then the others: cut anywhere,
            // a record that names a box is never without the note that the box
            // may not have it. With no room for either, nobody is told, and
            // the next round finds the piece missing as before
            let noted = places.iter().filter(|p| owed(**p)).all(|p| mine.put(&note_name(*p, &name), b"1").is_ok());
            if !noted || mine.put(&name, &bytes).is_err() {
                report.waiting += 1;
                continue;
            }
            for place in places.into_iter().filter(|p| *p != my_place) {
                if let Some(s) = fleet.store(place) {
                    give(place, s);
                    if hand(s.as_ref(), &name, &st).is_ok() && owed(place) {
                        let _ = mine.delete(&note_name(place, &name));
                    }
                }
            }
            if !st.holders.iter().any(|h| h.place == my_place) && !owes(mine.as_ref(), &st) {
                let _ = mine.delete(&name);
            }
        } else {
            // a sibling that was away has an older record: give it this one
            for place in places.into_iter().filter(|p| *p != my_place) {
                let Some(s) = fleet.store(place) else {
                    continue;
                };
                let theirs = s.get(&name).ok().and_then(|b| Stripe::decode(&b).ok());
                if theirs.as_ref().is_none_or(|t| t.rev < st.rev) {
                    give(place, s);
                }
                if theirs.is_none_or(|t| t.rev < st.rev) && s.put(&name, &st.encode()).is_ok() {
                    report.records_sent += 1;
                }
            }
        }
    }
    (report, names.len())
}

// "box `place` has not confirmed the record of this stripe", kept on this
// box's own disk in the owner's space: a piece sent waits there, on no list,
// until its record comes. One for each box of a stripe at most
pub const NOTES: &str = "unsent/";
fn note_name(place: u64, stripe: &str) -> String {
    format!("{NOTES}{place}/{}", stripe.trim_start_matches("stripes/"))
}

// whether a box is still to get this record from here: it stays until then
fn owes(mine: &dyn PieceStore, st: &Stripe) -> bool {
    let name = stripe_name(&st.bundle, st.k, st.m);
    st.holders.iter().any(|h| mine.exists(&note_name(h.place, &name)).unwrap_or(true))
}

// "box `place` answered without a piece it was to hold, and another box rebuilt
// it": kept on this box's own disk in the owner's space until its next round,
// which then asks for the rest that box is to hold
pub const EMPTIED: &str = "emptied/";
pub fn emptied_name(place: u64) -> String {
    format!("{EMPTIED}{place}")
}

/// The places that `new` says lost their piece since `old`: a holder gone from
/// it, with a later copy of the piece made since, there or at another place. A
/// box away keeps its line, and one that let a double go had the other listed
pub fn emptied(old: &Stripe, new: &Stripe) -> BTreeSet<u64> {
    let made = |h: &Holder| new.holders.iter().any(|n| {
        n.piece == h.piece && n.gen > h.gen
            && (n.place == h.place || !old.holders.iter().any(|o| (o.piece, o.place) == (n.piece, n.place)))
    });
    old.holders.iter().filter(|h| !new.holders.contains(h) && made(h)).map(|h| h.place).collect()
}

// this record given to a box, which has it or a newer one when this is Ok
fn hand(s: &dyn PieceStore, name: &str, st: &Stripe) -> std::io::Result<()> {
    s.put(name, &st.encode()).or_else(|e| {
        // only a box that answered no can have a newer one
        let newer = e.kind() == std::io::ErrorKind::PermissionDenied
            && s.get(name).ok().and_then(|b| Stripe::decode(&b).ok()).is_some_and(|t| t.rev >= st.rev);
        if newer { Ok(()) } else { Err(e) }
    })
}

// When a box that did not take a record is asked again: not before, and the
// wait, doubled up to a day
type Wait = (u64, u64);
const AGAIN: Wait = (900, 86_400);
// the records of so many members failing at one box, and none taken between:
// likely the box's own fault, as a broken disk. It is left alone too, but not
// for as long
const IN_A_ROW: usize = 3;
const FAULTY_MOST: u64 = 3 * 3600;
fn longer(was: Option<Wait>, now: u64, most: u64) -> Wait {
    let wait = was.map_or(AGAIN.0, |(_, w)| (w * 2).min(most));
    (now + wait, wait)
}

// Whether the box itself answered, and with no: that is about the record or
// its owner. No answer (a timeout, no way there, one that is not the box's) is
// about the box
fn said_no(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{InvalidInput, NotFound, Other, PermissionDenied, Unsupported};
    !crate::round::is_away(e) && !crate::round::is_over(e) && matches!(e.kind(), PermissionDenied | InvalidInput | NotFound | Unsupported | Other)
}

#[derive(Default)]
pub struct Again {
    // boxes that did not answer, or failed for several members in a row
    boxes: BTreeMap<u64, Wait>,
    in_a_row: BTreeMap<u64, BTreeSet<Hash>>,
    // the last member it was so with, for each such box: it is asked for
    // the ones after, and from the first on once the round has passed the last
    tried: BTreeMap<u64, Hash>,
    // boxes that took no record of this owner: the others' are given to
    // them, and the next try begins after the one refused
    refused: BTreeMap<(Hash, u64), (Wait, String)>,
    // whose record was taken last in this round; and in the last one that
    // ran out of frames, which the next begins after
    sent: Option<Hash>,
    last: Option<Hash>,
    // the owner and the note a round was over at: the next goes on after it
    pub at: Option<(Hash, String)>,
}
impl Again {
    /// One round over `owners`, in order, from where the last one was over,
    /// for as long as `each` says to go on; else after the member that got
    /// the last of the relay's frames
    pub fn round(&mut self, owners: &[Hash], now: u64, mut each: impl FnMut(&Hash, &mut Again) -> bool) {
        let next = self.at.as_ref().map(|(at, _)| owners.partition_point(|o| o < at));
        let turn = self.last.as_ref().map(|last| owners.partition_point(|o| o <= last));
        let first = next.or(turn).unwrap_or(0) % owners.len().max(1);
        self.sent = None;
        self.tried.retain(|_, t| owners.last().is_some_and(|last| *t < *last));
        for (i, owner) in owners[first..].iter().chain(&owners[..first]).enumerate() {
            if !each(owner, self) {
                return;
            }
            if first + i + 1 == owners.len() {
                // a box left alone in this round has not been asked for those
                let boxes = &self.boxes;
                self.tried.retain(|place, _| boxes.get(place).is_some_and(|(at, _)| now < *at));
            }
        }
    }
}
// the frames one record takes: the account, the record, a look at a newer one
const NOTE_FRAMES: u32 = 3;

// The records noted, before a round looks for anything new: each as it is here
// now, never as it was when noted. A note goes when the box has this record or
// a newer one, or is no longer to have it. A box that fails is left for the
// rest of the round; one away is not asked until it is heard from. `gone`: a
// place that is no box's any more, `over`: the round's time is up
#[allow(clippy::too_many_arguments)]
pub fn deliver(
    fleet: &Fleet, owner: &Signers, silence: &dyn Fn(u64) -> u64, gone: &dyn Fn(u64) -> bool,
    frames: &dyn Frames, again: &mut Again, now: u64, over: &dyn Fn() -> bool,
) -> Report {
    let mut report = Report::default();
    let Some(mine) = fleet.stores.first().and_then(|s| s.clone()) else { return report };
    let account = mine.get(ACCOUNT).ok();
    let mut given = BTreeSet::new();
    // the boxes left for this round, and whether for want of frames
    let mut passed: BTreeMap<u64, bool> = BTreeMap::new();
    // boxes that answer again: the notes passed over for that go after all
    let (mut answers, mut second) = (BTreeSet::new(), false);
    let mut after = again.at.take().filter(|(o, _)| *o == owner.owner).map_or(String::new(), |(_, n)| n);
    while let Ok(page) = mine.list_page(NOTES, &after, 512) {
        if page.is_empty() {
            if second || answers.is_empty() {
                break;
            }
            (second, after) = (true, String::new());
            continue;
        }
        for note in page {
            if over() {
                again.at = Some((owner.owner, after));
                report.waiting += 1;
                return report;
            }
            after = note.clone();
            let Some((place, rest)) = note.strip_prefix(NOTES).and_then(|n| n.split_once('/')).and_then(|(p, r)| Some((p.parse::<u64>().ok()?, r))) else { continue };
            if second && !answers.contains(&place) {
                continue;
            }
            if gone(place) {
                let _ = mine.delete(&note);
                continue;
            }
            if silence(place) >= URGENT_AFTER {
                again.boxes.remove(&place);
                again.in_a_row.remove(&place);
                again.refused.remove(&(owner.owner, place));
                continue;
            }
            let name = format!("stripes/{rest}");
            let st = match mine.get(&name) {
                Ok(b) => Stripe::decode(&b).ok(),
                Err(e) if crate::boxes::says_absent(&e) => None,
                Err(_) => continue,
            };
            // only a record a round would act on (run_box_names) is sent
            let good = |st: &Stripe| crate::shared::check_stripe(st).is_ok() && st.valid(owner)
                && stripe_name(&st.bundle, st.k, st.m) == name && st.holders.iter().any(|h| h.place == place);
            let Some(st) = st.filter(good) else {
                let _ = mine.delete(&note);
                continue;
            };
            if let Some(unasked) = passed.get(&place) {
                report.put_off += usize::from(*unasked);
                continue;
            }
            let of = (owner.owner, place);
            let refused = again.refused.get(&of);
            if again.tried.get(&place).is_some_and(|t| owner.owner <= *t) || again.boxes.get(&place).is_some_and(|(at, _)| now < *at) || refused.is_some_and(|((at, _), n)| now < *at || note <= *n) {
                continue;
            }
            let Some(s) = fleet.store(place) else { continue };
            // refused, only a box reached directly answers
            frames.rebuild(NOTE_FRAMES);
            if let Some(a) = account.as_ref().filter(|_| given.insert(place)) {
                let _ = s.put(ACCOUNT, a);
            }
            match hand(s.as_ref(), &name, &st) {
                Ok(()) => {
                    let _ = mine.delete(&note);
                    again.boxes.remove(&place);
                    again.in_a_row.remove(&place);
                    if again.refused.remove(&of).is_some_and(|(_, n)| !n.is_empty()) {
                        answers.insert(place);
                    }
                    report.records_sent += 1;
                    again.sent = Some(owner.owner);
                }
                Err(e) => {
                    let unasked = crate::boxes::not_asked(&e);
                    passed.insert(place, unasked);
                    if unasked {
                        report.put_off += 1;
                        again.last = again.sent.take().or(again.last);
                    } else {
                        if !crate::round::is_over(&e) {
                            let was = again.boxes.get(&place).copied();
                            let wait = longer(refused.map(|r| r.0), now, AGAIN.1);
                            again.refused.insert(of, (wait, note));
                            // no answer is asked after once, but it may be this
                            // record the box hangs on: the next try is another's
                            let failed = again.in_a_row.entry(place).or_default();
                            failed.insert(owner.owner);
                            if !said_no(&e) || failed.len() >= IN_A_ROW {
                                again.boxes.insert(place, longer(was, now, FAULTY_MOST));
                                again.in_a_row.remove(&place);
                                again.tried.insert(place, owner.owner);
                            }
                        }
                        report.waiting += 1;
                    }
                }
            }
        }
    }
    // all were tried after the one refused: the next time from the first on
    for ((o, place), ((at, _), n)) in again.refused.iter_mut() {
        if *o == owner.owner && now >= *at && !passed.contains_key(place) { n.clear(); }
    }
    report
}

// every piece of a stripe, rebuilt from any k good ones the siblings hold
// a piece read for a rebuild that is not done yet, kept on this box's own
// disk in the owner's space; no box is served one (server.rs, may)
pub const READ: &str = "rebuild/";
fn read_name(st: &Stripe, piece: u32) -> String {
    format!("{READ}{}.{}-{}.{piece}", hex(&st.bundle), st.k, st.m)
}
fn keep_read(mine: &dyn PieceStore, st: &Stripe, data: &[Vec<u8>], own: &BTreeSet<u32>) {
    // any k do, and this box's own copies are there anyway
    for i in (0..st.n()).filter(|i| !own.contains(i)).take((st.k as usize).saturating_sub(own.len())) {
        let name = read_name(st, i);
        let (file, fp) = piece::make(&st.bundle, i, st.k, st.m, &data[i as usize]);
        if st.fingerprints.get(i as usize) == Some(&fp) && !mine.exists(&name).unwrap_or(true) {
            let _ = mine.put(&name, &file);
        }
    }
}
fn gather(fleet: &Fleet, st: &Stripe, seen: &[Seen], mine: &dyn PieceStore, keep: bool) -> Option<Vec<Vec<u8>>> {
    let (k, m) = (st.k as usize, st.m as usize);
    let mut pieces: Vec<Option<Vec<u8>>> = vec![None; k + m];
    let mut have = 0;
    // read for it before
    for i in 0..st.n() {
        if have < k && mine.exists(&read_name(st, i)).unwrap_or(false) {
            pieces[i as usize] = good_file(mine, &read_name(st, i), st, i);
            have += pieces[i as usize].is_some() as usize;
        }
    }
    let mut fresh: Vec<u32> = Vec::new();
    for s in seen.iter().filter(|s| s.alive) {
        if have >= k {
            break;
        }
        let i = s.holder.piece as usize;
        if i >= k + m || pieces[i].is_some() {
            continue;
        }
        if let Some(store) = fleet.store(s.holder.place) {
            if let Some(data) = good_piece(store.as_ref(), st, i as u32) {
                pieces[i] = Some(data);
                have += 1;
                fresh.push(i as u32);
            }
        }
    }
    if have < k && keep {
        for i in fresh.into_iter().filter(|i| !mine.exists(&piece_name(&st.bundle, st.k, st.m, *i)).unwrap_or(true)) {
            if let Some(data) = &pieces[i as usize] {
                let _ = mine.put(&read_name(st, i), &piece::make(&st.bundle, i, st.k, st.m, data).0);
            }
        }
    }
    erasure::restore(&pieces, k, m, st.piece_len as usize).ok()
}

// a stripe with a piece to be rebuilt: how many more it can lose, and the
// relay's frames a rebuild may take
pub struct Due {
    pub spare: u64,
    pub frames: u32,
    pub name: String,
}

// Stripes this box holds a record of that miss a piece, by the holders the
// record names and how long each has been silent: read on this box alone, no
// box asked
#[derive(Default)]
pub struct Missing {
    pub pieces: usize,
    // the stripes with one due whose rebuild falls to this box
    pub mine: Vec<Due>,
    // where to go on; None once the records are all read
    pub next: Option<String>,
}

pub fn missing(
    mine: &dyn PieceStore, me: u64, owner: &Signers, silence: &dyn Fn(u64) -> u64, after: &str, limit: usize,
) -> std::io::Result<Missing> {
    let page = mine.list_page("stripes/", after, limit)?;
    let mut out = Missing { next: page.last().filter(|_| page.len() >= limit).cloned(), ..Default::default() };
    for name in page {
        let Some(st) = mine.get(&name).ok().and_then(|b| Stripe::decode(&b).ok()) else { continue };
        if crate::shared::check_stripe(&st).is_err() || !st.valid(owner) {
            continue;
        }
        // the shortest silence of a piece's holders
        let of = |piece: u64| {
            let holders = st.holders.iter().filter(|h| h.piece == piece);
            holders.map(|h| if h.place == me { 0 } else { silence(h.place) }).min().unwrap_or(LOST)
        };
        let lost: Vec<(u64, u64)> = (0..st.n() as u64).map(|i| (i, of(i))).filter(|(_, s)| *s >= URGENT_AFTER).collect();
        out.pieces += lost.len();
        let Some(spare) = (st.n() as u64 - lost.len() as u64).checked_sub(st.k as u64) else { continue };
        let up: BTreeSet<u64> = st.holders.iter().map(|h| h.place).filter(|p| *p == me || silence(*p) < URGENT_AFTER).collect();
        let up: Vec<u64> = up.into_iter().collect();
        // with a double about, the box whose turn it is may find no room:
        // after twice the wait it is any holder's (run_box_names)
        let double = (0..st.n() as u64).any(|i| st.holders.iter().filter(|h| h.piece == i && up.contains(&h.place)).count() > 1);
        if lost.iter().any(|(piece, s)| *s >= threshold(spare) && (repairer(&up, *piece) == Some(me) || (double && *s >= 2 * threshold(spare)))) {
            out.mine.push(Due { spare, frames: frames_for(&st), name });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{block_state, distinct_places, header_state, Lease, Throttle, Word};

    // only a store's own word that a piece is absent, or bytes that fail their
    // fingerprint, count as lost; anything else, a forged answer among them,
    // is silence
    #[test]
    fn only_the_boxs_own_word_or_bad_bytes_make_a_piece_lost() {
        use crate::boxes::{absent, PieceStore};
        use std::io::{Error, ErrorKind};
        struct Answers(fn() -> Error);
        impl PieceStore for Answers {
            fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { Ok(()) }
            fn get(&self, _: &str) -> std::io::Result<Vec<u8>> { Err((self.0)()) }
            fn get_range(&self, _: &str, _: u64, _: u64) -> std::io::Result<Vec<u8>> { Err((self.0)()) }
            fn exists(&self, _: &str) -> std::io::Result<bool> { Ok(false) }
            fn delete(&self, _: &str) -> std::io::Result<()> { Ok(()) }
            fn list(&self, _: &str) -> std::io::Result<Vec<String>> { Ok(vec![]) }
            fn free(&self) -> std::io::Result<u64> { Ok(0) }
            fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
                crate::boxes::page_of(self.list(prefix)?, after, limit)
            }
            fn space(&self) -> std::io::Result<(u64, u64)> {
                self.free().map(|f| (f, 0))
            }
            fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
                Ok(vec![])
            }
            fn takes_checkpoints(&self) -> std::io::Result<bool> {
                Ok(true)
            }
            crate::no_retention!();
        }
        let st = crate::stripe::Stripe {
            bundle: [1; 32], k: 2, m: 1, piece_len: 100, len: 200,
            fingerprints: vec![[0; 32]; 3], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
        };
        // the box's word, and a local disk's
        assert_eq!(header_state(&Answers(|| absent("p")), &st, 0, 1), Word::Lost);
        assert_eq!(header_state(&Answers(|| Error::from_raw_os_error(2)), &st, 0, 1), Word::Lost);
        // a NotFound the path made up (an address, a forged reply), a forged
        // or unreadable answer, refusals, failures, timeouts: silence
        let silent: [fn() -> Error; 8] = [
            || Error::new(ErrorKind::NotFound, "no such address"),
            || Error::new(ErrorKind::InvalidData, "an answer not the box's own"),
            || Error::new(ErrorKind::PermissionDenied, "refused"),
            || Error::new(ErrorKind::InvalidInput, "bad"),
            || Error::other("failed"),
            || Error::from(ErrorKind::TimedOut),
            || Error::from(ErrorKind::WouldBlock),
            || Error::from(ErrorKind::ConnectionRefused),
        ];
        for e in silent {
            assert_eq!(header_state(&Answers(e), &st, 0, 1), Word::Silent, "{}", e());
        }
        // bytes the box really holds that fail their fingerprint: lost
        struct Corrupt;
        impl PieceStore for Corrupt {
            fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { Ok(()) }
            fn get(&self, _: &str) -> std::io::Result<Vec<u8>> { Ok(vec![7; 64]) }
            fn get_range(&self, _: &str, _: u64, _: u64) -> std::io::Result<Vec<u8>> { Ok(vec![7; 64]) }
            fn exists(&self, _: &str) -> std::io::Result<bool> { Ok(true) }
            fn delete(&self, _: &str) -> std::io::Result<()> { Ok(()) }
            fn list(&self, _: &str) -> std::io::Result<Vec<String>> { Ok(vec![]) }
            fn free(&self) -> std::io::Result<u64> { Ok(0) }
            fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
                crate::boxes::page_of(self.list(prefix)?, after, limit)
            }
            fn space(&self) -> std::io::Result<(u64, u64)> {
                self.free().map(|f| (f, 0))
            }
            fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
                Ok(vec![])
            }
            fn takes_checkpoints(&self) -> std::io::Result<bool> {
                Ok(true)
            }
            crate::no_retention!();
        }
        assert_eq!(header_state(&Corrupt, &st, 0, 1), Word::Lost);
    }

    // the spot check of a sibling's block: whole bytes pass, changed or
    // missing bytes are lost, and a read that did not come is silence
    #[test]
    fn a_siblings_block_is_lost_only_by_its_bytes_or_the_boxs_word() {
        use crate::boxes::{absent, MemStore, PieceStore};
        use crate::piece::{make, parse_header, BLOCK};
        let data = vec![5u8; BLOCK * 2 + 10];
        let (file, fp) = make(&[1; 32], 0, 2, 1, &data);
        let h = parse_header(&file, &fp).unwrap();
        let size = h.size() as u64;
        let with = |bytes: &[u8]| {
            let s = MemStore::default();
            s.put("p", bytes).unwrap();
            s
        };
        let good = with(&file);
        for leaf in 0..3 {
            assert_eq!(block_state(&good, "p", size, &h, leaf), Word::Holds);
        }
        let mut changed = file.clone();
        changed[h.size() + BLOCK + 3] ^= 1;
        let bad = with(&changed);
        assert_eq!([0, 1, 2].map(|l| block_state(&bad, "p", size, &h, l)), [Word::Holds, Word::Lost, Word::Holds]);
        // only the header kept
        assert_eq!(block_state(&with(&file[..h.size()]), "p", size, &h, 0), Word::Lost);
        struct Answers(fn() -> std::io::Error);
        impl PieceStore for Answers {
            fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { Ok(()) }
            fn get(&self, _: &str) -> std::io::Result<Vec<u8>> { Err((self.0)()) }
            fn get_range(&self, _: &str, _: u64, _: u64) -> std::io::Result<Vec<u8>> { Err((self.0)()) }
            fn exists(&self, _: &str) -> std::io::Result<bool> { Ok(true) }
            fn delete(&self, _: &str) -> std::io::Result<()> { Ok(()) }
            fn list(&self, _: &str) -> std::io::Result<Vec<String>> { Ok(vec![]) }
            fn free(&self) -> std::io::Result<u64> { Ok(0) }
            crate::no_retention!();
            fn list_page(&self, _: &str, _: &str, _: usize) -> std::io::Result<Vec<String>> { Ok(vec![]) }
            fn space(&self) -> std::io::Result<(u64, u64)> { Ok((0, 0)) }
            fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
            fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
        }
        assert_eq!(block_state(&Answers(|| absent("p")), "p", size, &h, 0), Word::Lost);
        assert_eq!(block_state(&Answers(|| std::io::ErrorKind::WouldBlock.into()), "p", size, &h, 0), Word::Silent, "a busy box");
        assert_eq!(block_state(&Answers(|| crate::boxes::unasked("relay budget".into())), "p", size, &h, 0), Word::NotAsked);
    }

    // a holder that stays silent is rebuilt once its silence passes the
    // relaxed deadline, never sooner
    #[test]
    fn a_holder_silent_past_the_deadline_is_rebuilt() {
        use commonty_storage_core::durable::Holder;
        use commonty_storage_core::repair::{plan, Report, RELAXED_AFTER};
        let places: Vec<commonty_storage_core::place::Place> = (1..=4u64)
            .map(|id| commonty_storage_core::place::Place { id, home: id, region: id, box_id: id, free: 1 << 30, up: true })
            .collect();
        let seen = |silent: u64| -> Vec<Report> {
            vec![
                Report { holder: Holder { piece: 0, place: 1, gen: 0 }, alive: true, silent_for: 0 },
                Report { holder: Holder { piece: 1, place: 2, gen: 0 }, alive: true, silent_for: 0 },
                Report { holder: Holder { piece: 2, place: 3, gen: 0 }, alive: false, silent_for: silent },
            ]
        };
        let soon = plan(2, 1, &seen(60), &places, 1000, &[]).unwrap();
        assert!(soon.tasks.is_empty(), "rebuilt while only briefly silent");
        let late = plan(2, 1, &seen(RELAXED_AFTER + 1), &places, 1000, &[]).unwrap();
        assert!(!late.tasks.is_empty(), "never rebuilt however long it stays silent");
    }

    fn rebuild(n: u8) -> Lease {
        Lease {
            owner: [0; 32],
            bundle: [n; 32],
            k: 2,
            m: 1,
            piece: 0,
            id: [n; 32],
            root: [0; 32],
            piece_len: 0,
        }
    }

    // a rebuild bigger than the bucket is paid in parts and goes through
    // once enough time has passed, never sooner
    #[test]
    fn a_big_rebuild_is_paid_in_parts() {
        let t = Throttle::new(100);
        assert_eq!(t.burst, 6000);
        let at = (0..400u64)
            .find(|now| t.take(&rebuild(1), 20_000, *now))
            .expect("never went through");
        // 6000 saved up, the other 14000 at 100 a second
        assert_eq!(at, 140);
        assert!(!t.take(&rebuild(2), 7000, at), "the bucket is empty");
        assert_eq!(t.waiting(), 1);
        t.abandon(&rebuild(2));
        assert_eq!(t.waiting(), 0);
    }

    // Small rebuilds asking every second, before and after a big one, cannot
    // take what the big one paid: it finishes when the bytes queued before it
    // and its own are paid, and over every window no more than the budget goes.
    #[test]
    fn small_rebuilds_do_not_starve_a_big_one() {
        for smalls_first in [0u8, 5] {
            let t = Throttle::new(100);
            let mut next_small = 10u8;
            let mut waiting_small: Vec<u8> = vec![];
            let mut grants: Vec<(u64, u64)> = vec![];
            for _ in 0..smalls_first {
                if t.take(&rebuild(next_small), 1000, 0) {
                    grants.push((0, 1000));
                } else {
                    waiting_small.push(next_small);
                }
                next_small += 1;
            }
            let mut big_done = None;
            for now in 0..600u64 {
                if big_done.is_none() && t.take(&rebuild(1), 20_000, now) {
                    big_done = Some(now);
                    grants.push((now, 20_000));
                }
                // a new small one each second, and every waiting one asks again
                waiting_small.push(next_small);
                next_small = next_small.wrapping_add(1).max(10);
                waiting_small.retain(|n| {
                    if t.take(&rebuild(*n), 1000, now) {
                        grants.push((now, 1000));
                        false
                    } else {
                        true
                    }
                });
            }
            // the bound: everything queued before it and itself, less the saved-up minute
            let ahead = smalls_first as u64 * 1000;
            let bound = (ahead + 20_000 - 6000) / 100;
            let done = big_done.expect("the big rebuild starved");
            assert!(done <= bound, "done at {done}, bound {bound}");
            // bytes are paid as tokens arrive and handed over when the rebuild
            // asks again, so what has gone by any moment is within the budget
            let mut sum = 0;
            for g in &grants {
                sum += g.1;
                assert!(sum <= 6000 + 100 * g.0, "budget broken at {}: {sum}", g.0);
            }
        }
    }

    #[test]
    fn another_boxs_words_are_short_and_on_one_line() {
        use super::said;
        assert_eq!(said("this box's room is \"full\": é"), "this box's room is \"full\": é");
        assert_eq!(said("a\nb\r\x1b[2J\0\u{202e}"), "a\\nb\\r\\u{1b}[2J\\0\\u{202e}");
        assert_eq!(said(&"x".repeat(1 << 20)), "x".repeat(200));
        // cut between two characters, not inside one or its escape
        assert_eq!(said(&"é".repeat(300)), "é".repeat(100));
        assert_eq!(said(&"\n".repeat(300)), "\\n".repeat(100));
        assert_eq!(said(&("x".repeat(199) + "é")).len(), 199);
        assert_eq!(said(&("x".repeat(197) + "\x1b")).len(), 197);
    }

    #[test]
    fn a_refusal_is_said_once_for_each_stripe_and_reason() {
        let q = super::Quiet::default();
        let news = |s: &str, why: &str| q.refused(s.into(), why.into());
        assert!(news("a", "full") && news("b", "full"));
        assert!(!news("a", "full") && !news("b", "full"));
        assert!(news("a", "takes another") && !news("a", "takes another"));
    }

    #[test]
    fn distinct_places_needs_a_place_per_piece() {
        assert!(distinct_places(&[vec![1, 2], vec![1]]));
        assert!(!distinct_places(&[vec![1], vec![1]]));
        assert!(distinct_places(&[vec![1, 2, 3], vec![1, 2], vec![2]]));
        assert!(!distinct_places(&[vec![1, 2], vec![1, 2], vec![2, 1]]));
        assert!(distinct_places(&[]));
    }
}
