use crate::boxes::PieceStore;
use crate::erasure;
use crate::piece;
use crate::stripe::{parse_stripe_name, piece_name, stripe_name, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::order::Hash;
use commonty_storage_core::place::Place;
use commonty_storage_core::repair::{plan, tasks_for, Report as Seen, LOST};
use commonty_storage_core::throttle::{take, Bucket};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

// One rebuild of one piece. The fixed rule picks a repairer from what each box
// sees; boxes that see different silences can each pick themselves, so a box
// must also hold the lease for the piece before it writes the rebuilt copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lease {
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub piece: u64,
}

pub const LEASE_FOR: u64 = 600;

// Who settles which box rebuilds: a Cloudflare Worker in the fleet, a local
// table here. `seen_gen` is the newest generation of the piece the claimant
// knows of; a claim from a box that has not seen the last committed rebuild
// is refused, so a stale view cannot rebuild the same loss twice.
pub trait Arbiter: Send + Sync {
    fn claim(&self, lease: &Lease, by: u64, seen_gen: u64, now: u64) -> bool;
    // the rebuilt copy is written and recorded; false if the lease was lost
    fn commit(&self, lease: &Lease, by: u64, gen: u64, now: u64) -> bool;
}

// who holds a lease, until when, and the newest generation committed under it
type LeaseState = (u64, u64, Option<u64>);

#[derive(Default)]
pub struct LocalArbiter {
    table: Mutex<BTreeMap<Lease, LeaseState>>,
}

impl Arbiter for LocalArbiter {
    fn claim(&self, lease: &Lease, by: u64, seen_gen: u64, now: u64) -> bool {
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let e = t.entry(*lease).or_insert((by, 0, None));
        if e.2.is_some_and(|g| g > seen_gen) {
            return false;
        }
        if e.0 != by && now < e.1 {
            return false;
        }
        e.0 = by;
        e.1 = now + LEASE_FOR;
        true
    }

    fn commit(&self, lease: &Lease, by: u64, gen: u64, now: u64) -> bool {
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        match t.get_mut(lease) {
            Some(e) if e.0 == by && now < e.1 => {
                e.1 = 0;
                e.2 = Some(e.2.map_or(gen, |g| g.max(gen)));
                true
            }
            _ => false,
        }
    }
}

// no arbiter: what the naive rule does, kept to show the race in tests
pub struct NoArbiter;

impl Arbiter for NoArbiter {
    fn claim(&self, _: &Lease, _: u64, _: u64, _: u64) -> bool {
        true
    }
    fn commit(&self, _: &Lease, _: u64, _: u64, _: u64) -> bool {
        true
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
}

impl Report {
    pub fn changed(&self) -> bool {
        self.rebuilt + self.removed + self.bad_pieces + self.records_sent > 0
    }

    pub fn add(&mut self, o: &Report) {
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
fn good_piece(store: &dyn PieceStore, st: &Stripe, piece: u32) -> Option<Vec<u8>> {
    let fp = st.fingerprints.get(piece as usize)?;
    let file = store.get(&piece_name(&st.bundle, st.k, st.m, piece)).ok()?;
    let (head, data) = piece::verify(&file, fp).ok()?;
    if head.len != st.piece_len || head.index != piece || head.bundle != st.bundle {
        return None;
    }
    Some(data.to_vec())
}

// A cheap sign that a sibling holds a piece: its header, checked against the
// signed fingerprint. A box answering "yes" proves nothing; this costs a few
// kilobytes, and the Worker's spot checks cover the data behind it.
fn header_ok(store: &dyn PieceStore, st: &Stripe, piece: u32) -> bool {
    let Some(fp) = st.fingerprints.get(piece as usize) else {
        return false;
    };
    let size = piece::header_size_for(st.piece_len) as u64;
    let Ok(bytes) = store.get_range(&piece_name(&st.bundle, st.k, st.m, piece), 0, size) else {
        return false;
    };
    match piece::parse_header(&bytes, fp) {
        Ok(h) => h.len == st.piece_len && h.index == piece && h.bundle == st.bundle,
        Err(_) => false,
    }
}

// a place for each piece, no place used twice (augmenting paths; n is small)
fn distinct_places(choices: &[Vec<u64>]) -> bool {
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
        if !assign(i, choices, &mut owner, &mut BTreeSet::new()) {
            return false;
        }
    }
    true
}

// Holder lists and revisions are written by boxes, so they are hints, never
// proof. A box drops its own copy of `piece` only when, without it, every
// piece of the stripe is verified in full on a different place: then a lying
// or failing place can cost the stripe at most the one piece it holds.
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
    choices.iter().all(|c| !c.is_empty()) && distinct_places(&choices)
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
}

// Repair's bytes-per-second budget: a token bucket from the core, a minute of
// traffic saved up at most. A rebuild costs the k pieces read and the one
// written, paid in parts no larger than the bucket; what was paid towards a
// rebuild that has to wait is kept for its next try, so a big piece is slowed
// and never stuck, and the core's bound holds for every byte.
pub struct Throttle {
    pub rate: u64,
    pub burst: u64,
    // the bucket, and bytes already paid towards a rebuild still waiting
    state: Mutex<(Option<Bucket>, u64)>,
}

impl Throttle {
    pub fn new(rate: u64) -> Throttle {
        let burst = rate.saturating_mul(60).max(1);
        Throttle {
            rate,
            burst,
            state: Mutex::new((None, 0)),
        }
    }

    pub fn take(&self, bytes: u64, now: u64) -> bool {
        if self.rate == 0 {
            return true;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = st.0.unwrap_or(Bucket {
            tokens: self.burst,
            last: now,
        });
        let mut paid = st.1;
        while paid < bytes {
            let part = (bytes - paid).min(self.burst);
            let (ok, next) = take(b, now, self.rate, self.burst, part);
            b = next;
            if !ok {
                *st = (Some(b), paid);
                return false;
            }
            paid += part;
        }
        *st = (Some(b), 0);
        true
    }
}

pub fn run_box(
    fleet: &Fleet,
    me: usize,
    owner: &[u8; 32],
    silence: &dyn Fn(u64) -> u64,
    h: &Helpers,
) -> Report {
    let (arbiter, now) = (h.arbiter, h.now);
    let mut report = Report::default();
    let Some(mine) = fleet.stores[me].clone() else {
        return report;
    };
    let my_place = fleet.places[me].id;
    for listed in mine.list("stripes/").unwrap_or_default() {
        let Some(named) = parse_stripe_name(&listed) else {
            continue;
        };
        let Ok(bytes) = mine.get(&listed) else {
            continue;
        };
        let Ok(mut st) = Stripe::decode(&bytes) else {
            continue;
        };
        // the record must be the owner's, and filed under its own name
        if !st.valid(owner) || named != (st.bundle, st.k, st.m) {
            continue;
        }
        let name = stripe_name(&st.bundle, st.k, st.m);
        report.stripes += 1;
        let mut changed = false;
        // my own copies are checked in full; a bad one is thrown away, a good
        // one the record forgot is put back in it
        for i in 0..st.n() {
            let pname = piece_name(&st.bundle, st.k, st.m, i);
            if !mine.exists(&pname).unwrap_or(false) {
                continue;
            }
            if good_piece(mine.as_ref(), &st, i).is_none() {
                report.bad_pieces += 1;
                let _ = mine.delete(&pname);
            } else if !st
                .holders
                .iter()
                .any(|h| h.piece == i as u64 && h.place == my_place)
            {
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
            let _ = mine.delete(&name);
            report.stripes -= 1;
            continue;
        }
        let mut seen: Vec<Seen> = Vec::new();
        for h in &st.holders {
            let report_for = match fleet.store(h.place) {
                Some(s) => {
                    let present = if h.place == my_place {
                        good_piece(s.as_ref(), &st, h.piece as u32).is_some()
                    } else {
                        header_ok(s.as_ref(), &st, h.piece as u32)
                    };
                    Seen {
                        holder: *h,
                        alive: present,
                        silent_for: if present { 0 } else { LOST },
                    }
                }
                None => Seen {
                    holder: *h,
                    alive: false,
                    silent_for: silence(h.place),
                },
            };
            seen.push(report_for);
        }
        let size = (piece::header_size_for(st.piece_len) as u64).saturating_add(st.piece_len);
        let Some(p) = plan(st.k as u64, st.m as u64, &seen, &fleet.places, size, &[]) else {
            continue;
        };
        report.waiting += p.waiting.len();
        report.no_room += p.no_room as usize;
        if p.stuck {
            report.stuck += 1;
        }
        let tasks = tasks_for(&p, my_place);
        if !tasks.is_empty() {
            if let Some(all) = gather(fleet, &st, &seen) {
                for t in tasks {
                    let data = &all[t.piece as usize];
                    let (file, fp) = piece::make(&st.bundle, t.piece as u32, st.k, st.m, data);
                    if st.fingerprints.get(t.piece as usize) != Some(&fp) {
                        continue;
                    }
                    let Some(target) = fleet.store(t.target) else {
                        continue;
                    };
                    let cost = st.piece_len.saturating_mul(st.k as u64 + 1);
                    if !h.throttle.take(cost, now) {
                        report.throttled += 1;
                        continue;
                    }
                    let lease = Lease {
                        bundle: st.bundle,
                        k: st.k,
                        m: st.m,
                        piece: t.piece,
                    };
                    let seen_gen = st
                        .holders
                        .iter()
                        .filter(|h| h.piece == t.piece)
                        .map(|h| h.gen)
                        .max()
                        .unwrap_or(0);
                    if !arbiter.claim(&lease, my_place, seen_gen, now) {
                        report.lease_refused += 1;
                        continue;
                    }
                    let pname = piece_name(&st.bundle, st.k, st.m, t.piece as u32);
                    let had = target.exists(&pname).unwrap_or(true);
                    if target.put(&pname, &file).is_err() {
                        continue;
                    }
                    if arbiter.commit(&lease, my_place, t.gen, now) {
                        st.holders.push(Holder {
                            piece: t.piece,
                            place: t.target,
                            gen: t.gen,
                        });
                        report.rebuilt += 1;
                        changed = true;
                    } else if !had {
                        // the lease ran out under us: the copy is not ours to keep
                        let _ = target.delete(&pname);
                    }
                }
            }
        }
        // a copy rebuilt elsewhere while this box was away goes, once the
        // rest is proven to stand without it
        for r in &p.remove {
            // the list may also say this box holds the piece's newest copy
            // (rebuilt away and back again): then the file is the live one
            let still_mine = st
                .holders
                .iter()
                .any(|h| h.piece == r.piece && h.place == my_place && h != r);
            if r.place == my_place && !still_mine && safe_to_drop(fleet, &st, my_place, r.piece) {
                let _ = mine.delete(&piece_name(&st.bundle, st.k, st.m, r.piece as u32));
                st.holders.retain(|h| h != r);
                report.removed += 1;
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
        let alive_pieces: BTreeSet<u64> = seen
            .iter()
            .filter(|s| s.alive)
            .map(|s| s.holder.piece)
            .collect();
        let all = st.holders.clone();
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
            for place in places {
                if let Some(s) = fleet.store(place) {
                    let _ = s.put(&name, &bytes);
                }
            }
            if !st.holders.iter().any(|h| h.place == my_place) {
                let _ = mine.delete(&name);
            }
        } else {
            // a sibling that was away has an older record: give it this one
            for place in places.into_iter().filter(|p| *p != my_place) {
                let Some(s) = fleet.store(place) else {
                    continue;
                };
                let theirs = s.get(&name).ok().and_then(|b| Stripe::decode(&b).ok());
                if theirs.is_none_or(|t| t.rev < st.rev) && s.put(&name, &st.encode()).is_ok() {
                    report.records_sent += 1;
                }
            }
        }
    }
    report
}

// every piece of a stripe, rebuilt from any k good ones the siblings hold
fn gather(fleet: &Fleet, st: &Stripe, seen: &[Seen]) -> Option<Vec<Vec<u8>>> {
    let (k, m) = (st.k as usize, st.m as usize);
    let mut pieces: Vec<Option<Vec<u8>>> = vec![None; k + m];
    let mut have = 0;
    for s in seen.iter().filter(|s| s.alive) {
        let i = s.holder.piece as usize;
        if i >= k + m || pieces[i].is_some() {
            continue;
        }
        if let Some(store) = fleet.store(s.holder.place) {
            if let Some(data) = good_piece(store.as_ref(), st, i as u32) {
                pieces[i] = Some(data);
                have += 1;
                if have == k {
                    break;
                }
            }
        }
    }
    erasure::restore(&pieces, k, m, st.piece_len as usize).ok()
}

#[cfg(test)]
mod tests {
    use super::{distinct_places, Throttle};

    // a rebuild bigger than the bucket is paid in parts and goes through
    // once enough time has passed, never sooner
    #[test]
    fn a_big_rebuild_is_paid_in_parts() {
        let t = Throttle::new(100);
        assert_eq!(t.burst, 6000);
        let mut done_at = None;
        for now in 0..400u64 {
            if t.take(20_000, now) {
                done_at = Some(now);
                break;
            }
        }
        let at = done_at.expect("never went through");
        // 6000 saved up, the other 14000 at 100 a second
        assert!((140..=141).contains(&at), "{at}");
        assert!(!t.take(7000, at), "the bucket is empty");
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
