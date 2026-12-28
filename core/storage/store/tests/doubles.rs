//! Four boxes, 2+1. One is off for a while, its piece is rebuilt on the
//! fourth, and it comes back: the piece is there twice, and no device looks.
//! Then another box dies. Every box holds a piece, so nothing had room and
//! nothing was rebuilt (storage-mixed, 2026-12-23; release 0.46 too)
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Signers;
use commonty_storage::repair::{good_piece, receipt_name, missing, run_box, Arbiter, Claim, Fleet, FullCheck, Helpers, Lease, LocalArbiter, Quiet, Receipt, Report, Throttle};
use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::URGENT_AFTER;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

// The leases, as the storage Worker keeps them: `long` after the last rebuild a
// claim that does not know of it is no longer refused, and is told of it but by
// an `old` Worker. And each piece rebuilt, which box was given a claim and
// which gave it back
struct Leases { local: LocalArbiter, long: AtomicBool, old: AtomicBool, made: Mutex<[usize; 3]>, claimed: Mutex<Vec<(Lease, u64)>>, released: Mutex<Vec<(Lease, u64)>> }
impl Leases {
    fn new() -> Leases {
        Leases { local: LocalArbiter::from_seed([5; 32]), long: false.into(), old: false.into(), made: Default::default(), claimed: Mutex::default(), released: Mutex::default() }
    }
    // claims that came to nothing and were not given back
    fn left_open(&self) -> usize {
        self.claimed.lock().unwrap().len() - self.released.lock().unwrap().len() - self.made.lock().unwrap().iter().sum::<usize>()
    }
}
impl Arbiter for Leases {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen: u64, now: u64) -> Claim {
        let said = match self.local.claim(lease, by, target, if self.long.load(SeqCst) { u64::MAX } else { seen }, now) {
            Claim::Granted(_) if self.old.load(SeqCst) => Claim::Granted(None),
            said => said,
        };
        if said.granted() {
            self.claimed.lock().unwrap().push((*lease, by));
        }
        said
    }
    fn release(&self, lease: &Lease, by: u64) {
        self.released.lock().unwrap().push((*lease, by));
        self.local.release(lease, by);
    }
    fn commit(&self, lease: &Lease, by: u64, now: u64) -> Option<Receipt> {
        let r = self.local.commit(lease, by, now)?;
        self.made.lock().unwrap()[lease.piece as usize] += 1;
        Some(r)
    }
    fn trusts(&self, r: &Receipt) -> bool {
        self.local.trusts(r)
    }
}

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    st: Stripe,
    owner: Signers,
    arbiter: Leases,
    throttle: Throttle,
    quiet: Quiet,
    silent: BTreeMap<u64, u64>,
    now: u64,
}

// places 1 to 4; pieces 0, 1, 2 at 1, 2, 3
fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, s) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    let data: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
    let bundle = *blake3::hash(&data).as_bytes();
    let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
    let mut st = Stripe {
        bundle,
        k: 2,
        m: 1,
        piece_len: len as u64,
        len: data.len() as u64,
        fingerprints: vec![],
        roots: vec![],
        signer: [0; 32],
        signature: [0; 64],
        rev: 1,
        holders: vec![],
    };
    for (j, p) in pieces.iter().enumerate() {
        let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
        st.fingerprints.push(fp);
        st.roots.push(fp);
        st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
        boxes[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
    }
    st.sign(c.device_key().as_ref());
    for s in &boxes[..3] {
        s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
    }
    let owner = c.signers();
    World { _dir: dir, c, boxes, st, owner, arbiter: Leases::new(), throttle: Throttle::new(1 << 30), quiet: Quiet::default(), silent: BTreeMap::new(), now: 2_000_000 }
}

impl World {
    fn away(&mut self, place: u64, silent_for: u64) {
        self.boxes[place as usize - 1].offline.store(true, SeqCst);
        self.silent.insert(place, silent_for);
    }

    fn back(&mut self, place: u64) {
        self.boxes[place as usize - 1].offline.store(false, SeqCst);
        self.silent.remove(&place);
    }

    // one round of the box at `place`, over what it reaches
    fn round_of(&self, place: u64, fleet: &Fleet) -> Report {
        let h = Helpers {
            spots: 0,
            arbiter: &self.arbiter,
            throttle: &self.throttle,
            now: self.now,
            full: FullCheck::ALWAYS,
            quiet: &self.quiet,
            frames: &commonty_storage::repair::Unmetered,
        };
        run_box(fleet, place as usize - 1, &self.owner, &|p| self.silent.get(&p).copied().unwrap_or(0), &h)
    }

    fn round(&self, places: &[u64]) -> usize {
        places.iter().map(|p| self.round_of(*p, &self.c.fleet()).rebuilt).sum()
    }

    // which boxes that answer hold a piece whole
    fn holds(&self, piece: u32) -> Vec<u64> {
        (1..=self.boxes.len() as u64).filter(|p| good_piece(self.boxes[*p as usize - 1].as_ref(), &self.st, piece).is_some()).collect()
    }

    // box 1 away and back: piece 0 at 1 and 4, for good (4 is the higher place)
    fn doubled() -> World {
        let mut w = world();
        w.away(1, URGENT_AFTER + 1);
        assert_eq!(w.round(&[2, 3]), 1);
        w.back(1);
        assert_eq!(w.round(&[1, 2, 3, 4]), 0);
        assert_eq!(w.round(&[1, 2, 3, 4]), 0);
        assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1, 4], vec![2], vec![3]));
        w
    }
}

#[test]
fn a_lost_piece_goes_to_the_box_that_only_holds_a_double() {
    let mut w = World::doubled();
    w.away(2, URGENT_AFTER - 1);
    assert_eq!(w.round(&[1, 3, 4]), 0, "not due yet");
    w.away(2, URGENT_AFTER + 1);
    assert_eq!(w.round(&[1, 3, 4]), 1, "found no room");
    // nothing was taken away for it
    assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1, 4], vec![1], vec![3]));
    assert_eq!(w.round(&[1, 3, 4]), 0, "once");
    // the box with the newest copy dies next: the double was the piece
    w.away(4, URGENT_AFTER + 1);
    w.round(&[1, 3]);
    w.round(&[1, 3]);
    assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1], vec![1], vec![3]));
    // and with the third gone too, the first alone still has enough
    w.away(3, URGENT_AFTER + 1);
    w.round(&[1]);
    assert_eq!((w.holds(0), w.holds(1)), (vec![1], vec![1]));
    // all back: nothing is lost by it
    for p in 2..=4 {
        w.back(p);
    }
    for _ in 0..3 {
        w.round(&[1, 2, 3, 4]);
    }
    assert!((0..3).all(|i| !w.holds(i).is_empty()));
}

// Whichever box does the work, with boxes of 0.46 beside it that find no room
#[test]
fn any_one_box_that_knows_the_rule_is_enough() {
    for new in [3, 4] {
        let mut w = World::doubled();
        w.away(2, 2 * URGENT_AFTER);
        assert_eq!(w.round(&[new]), 1, "box {new}");
        assert_eq!(w.holds(1), [1]);
        assert_eq!(w.round(&[3, 4]), 0, "once");
    }
}

// The one box that knows the rule holds only the double. The room is on itself,
// where no box gets a lease: its own copy counts as the piece, and the lost one
// goes to the box with the other copy
#[test]
fn the_box_with_the_double_is_enough_too() {
    let mut w = World::doubled();
    w.away(2, 2 * URGENT_AFTER - 1);
    assert_eq!(w.round(&[1]), 0, "the others' turn first");
    w.away(2, 2 * URGENT_AFTER);
    assert_eq!(w.round(&[1]), 1);
    assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1, 4], vec![4], vec![3]));
    assert_eq!(w.round(&[1, 3, 4]), 0, "once");
    // any one more may go
    for gone in [1, 3, 4] {
        w.away(gone, 1);
        assert!((0..3).filter(|i| !w.holds(*i).is_empty()).count() >= 2, "box {gone}");
        w.back(gone);
    }
    // all back, nothing is lost by it
    w.back(2);
    for _ in 0..3 {
        w.round(&[1, 2, 3, 4]);
    }
    assert!((0..3).all(|i| !w.holds(i).is_empty()));
}

// Two boxes that see different things: one does not reach the newest copy, so
// for it the double is the piece and there is no room; the other acts, once
#[test]
fn boxes_that_see_different_things_never_rebuild_twice_or_drop() {
    for order in [[3, 4], [4, 3]] {
        let mut w = World::doubled();
        w.away(2, 2 * URGENT_AFTER);
        let mut blind = w.c.fleet();
        blind.stores[3] = None;
        let mut rebuilt = 0;
        for place in order {
            rebuilt += if place == 3 { w.round_of(3, &blind).rebuilt } else { w.round(&[4]) };
        }
        assert_eq!(rebuilt, 1, "{order:?}");
        assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1, 4], vec![1], vec![3]), "{order:?}");
    }
}

// A box that leaves a due piece to another says that it waits
#[test]
fn a_piece_left_to_another_box_is_waiting() {
    let mut w = World::doubled();
    w.away(2, URGENT_AFTER + 1);
    let r = w.round_of(1, &w.c.fleet());
    assert_eq!((r.rebuilt, r.waiting), (0, 1), "{r:?}");
}

// Behind the relay a box looks first at the stripes its own records say are
// its to mend: with a double about, any holder's once the wait is twice over
#[test]
fn a_loss_beside_a_double_is_found_from_any_holders_records() {
    let mut w = World::doubled();
    w.away(2, 2 * URGENT_AFTER);
    for me in [1u64, 3, 4] {
        let m = missing(w.boxes[me as usize - 1].as_ref(), me, &w.owner, &|p| w.silent.get(&p).copied().unwrap_or(0), "", 10).unwrap();
        assert_eq!((m.pieces, m.mine.len()), (1, 1), "box {me}");
    }
}

fn orders(of: &[u64]) -> Vec<Vec<u64>> {
    if of.is_empty() {
        return vec![vec![]];
    }
    let mut out = Vec::new();
    for (i, first) in of.iter().enumerate() {
        let rest: Vec<u64> = of.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| *p).collect();
        out.extend(orders(&rest).into_iter().map(|o| [vec![*first], o].concat()));
    }
    out
}

impl World {
    // each piece on a box of its own, of those that answer, `without` left out
    fn apart(&self, without: &[u64]) -> bool {
        let at: Vec<Vec<u64>> = (0..3).map(|i| self.holds(i).into_iter().filter(|p| !without.contains(p)).collect()).collect();
        at[0].iter().any(|a| at[1].iter().any(|b| at[2].iter().any(|c| a != b && b != c && a != c)))
    }

    // a round of a box without the rules here: it rebuilds only where a box holds nothing of
    // the stripe, spreads nothing, and lets a copy go whatever else the box
    // that keeps the piece holds
    fn old_round(&self, place: u64) -> (usize, usize) {
        let up: Vec<u64> = (1..=self.boxes.len() as u64).filter(|p| !self.silent.contains_key(p)).collect();
        let empty = |p: &u64| (0..3).all(|i| !self.holds(i).contains(p));
        if (0..3).any(|i| self.holds(i).is_empty()) {
            return if up.iter().any(empty) { (self.round_of(place, &self.c.fleet()).rebuilt, 0) } else { (0, 0) };
        }
        let mine = &self.boxes[place as usize - 1];
        let Ok(keep) = mine.get(&keep_name(&self.st.bundle, 2, 1)) else { return (0, 0) };
        let keep = Keep::decode(&keep).unwrap();
        let mut gone = 0;
        for i in 0..3u32 {
            let kept: Vec<u64> = keep.kept.iter().filter(|h| h.piece == i as u64).map(|h| h.place).collect();
            let higher = kept.iter().any(|y| *y > place && self.holds(i).contains(y));
            if !self.holds(i).contains(&place) || kept.contains(&place) || !higher {
                continue;
            }
            let name = piece_name(&self.st.bundle, 2, 1, i);
            let copy = mine.get(&name).unwrap();
            mine.delete(&name).unwrap();
            if self.apart(&[]) { gone += 1 } else { mine.put(&name, &copy).unwrap() }
        }
        (0, gone)
    }

    // one round of each in `order`, those of `new` with the rules
    fn mixed(&self, order: &[u64], new: &[u64]) -> (usize, usize) {
        let mut sum = (0, 0);
        for p in order {
            let (a, b) = if new.contains(p) {
                let r = self.round_of(*p, &self.c.fleet());
                (r.rebuilt, r.removed)
            } else {
                self.old_round(*p)
            };
            sum = (sum.0 + a, sum.1 + b);
        }
        sum
    }

    // the owner's word: each piece kept there alone
    fn keep(&self, rev: u64, at: [u64; 3]) {
        let kept = at.iter().enumerate().map(|(i, p)| Holder { piece: i as u64, place: *p, gen: 0 }).collect();
        let mut k = Keep { bundle: self.st.bundle, k: 2, m: 1, rev, seen: vec![99; 3], kept, signer: [0; 32], signature: [0; 64] };
        k.sign(self.c.device_key().as_ref());
        for b in &self.boxes {
            let _ = b.put(&keep_name(&self.st.bundle, 2, 1), &k.encode());
        }
    }

    fn another_box(&mut self) {
        let b = Arc::new(MemStore::new(1 << 40));
        self.boxes.push(b.clone());
        let n = self.boxes.len();
        self.c.attach(n as u64, &format!("r{n}"), &format!("h{n}"), &format!("b{n}"), b);
    }

    // box 2 lost and its piece put beside the other double, by box 1: pieces
    // 0 at 1 and 4, 1 at 4 (and 2, away), 2 at 3
    fn mended() -> World {
        let mut w = World::doubled();
        w.away(2, 2 * URGENT_AFTER);
        assert_eq!(w.round(&[1]), 1);
        assert_eq!((w.holds(0), w.holds(1), w.holds(2)), (vec![1, 4], vec![4], vec![3]));
        w
    }
}

// what each box holds, and a world put back to it: making one anew takes longer
// than what is tried on it
type Kept = Vec<Vec<(String, Vec<u8>)>>;
impl World {
    fn held(&self) -> Kept {
        self.boxes.iter().map(|b| {
            let off = b.offline.swap(false, SeqCst);
            let all = b.list("").unwrap().into_iter().map(|n| (n.clone(), b.get(&n).unwrap())).collect();
            b.offline.store(off, SeqCst);
            all
        }).collect()
    }

    fn put_back(&mut self, to: &Kept) {
        for (b, held) in self.boxes.iter().zip(to) {
            b.offline.store(false, SeqCst);
            for n in b.list("").unwrap() {
                b.delete(&n).unwrap();
            }
            for (n, bytes) in held {
                b.put(n, bytes).unwrap();
            }
        }
        self.silent.clear();
        self.arbiter = Leases::new();
        self.throttle = Throttle::new(1 << 30);
        self.quiet = Quiet::default();
    }
}

const ALL: [u64; 4] = [1, 2, 3, 4];

fn mixes() -> Vec<Vec<u64>> {
    (1..16u64).map(|m| ALL.into_iter().filter(|p| m >> (p - 1) & 1 == 1).collect()).collect()
}

// Whoever is lost, with one to four boxes that have the rules, in any order: the
// piece is rebuilt once, and when the lost box is back nothing more moves
#[test]
fn every_mix_rebuilds_once_and_rests() {
    let mut w = World::doubled();
    let start = w.held();
    for new in mixes() {
        for lost in ALL {
            let left: Vec<u64> = ALL.into_iter().filter(|p| *p != lost).collect();
            for order in orders(&left) {
                w.put_back(&start);
                let missed = w.holds(1) == [lost] || w.holds(2) == [lost];
                w.away(lost, 2 * URGENT_AFTER);
                let rebuilt: usize = (0..3).map(|_| w.mixed(&order, &new).0).sum();
                let able = left.iter().any(|p| new.contains(p));
                assert_eq!(rebuilt, (missed && able) as usize, "new {new:?}, lost {lost}, order {order:?}");
                w.back(lost);
                for _ in 0..4 {
                    assert_eq!(w.mixed(&ALL, &new), (0, 0), "new {new:?}, lost {lost}, order {order:?}");
                }
                assert!(w.apart(&[]));
            }
        }
    }
}

// Two at once: while one has the lease no other begins, and one that has not
// read the record of a rebuild just done takes the piece as it is
#[test]
fn a_rebuild_is_done_by_one_box_alone() {
    let mut w = World::doubled();
    w.away(2, 2 * URGENT_AFTER);
    let lease = commonty_storage::repair::Lease::of(w.owner.owner, &w.st, 1).unwrap();
    use commonty_storage::repair::Arbiter;
    assert!(w.arbiter.claim(&lease, 3, 1, 0, 2_000_000).granted());
    let r = w.round_of(1, &w.c.fleet());
    assert_eq!((r.rebuilt, r.lease_refused), (0, 1));

    // and one back later than the Worker refuses it, with its record from before
    for (long, old) in [(false, false), (true, false), (true, true)] {
        let mut w = World::doubled();
        w.arbiter.old.store(old, SeqCst);
        w.away(2, 2 * URGENT_AFTER);
        let name = stripe_name(&w.st.bundle, 2, 1);
        let before = w.boxes[2].get(&name).unwrap();
        assert_eq!(w.round(&[1]), 1);
        w.boxes[2].put(&name, &before).unwrap();
        w.arbiter.long.store(long, SeqCst);
        assert_eq!(w.round(&[3]), 0, "rebuilt twice, long {long}, old {old}");
        assert_eq!(w.holds(1), [4]);
    }
}

// After the mend each box cleans up, in any order, whatever the owner's word
// keeps, with the lost box away or back with its old piece
#[test]
fn no_cleaning_leaves_two_pieces_on_one_box_alone() {
    let mut w = World::mended();
    let start = w.held();
    for new in mixes() {
        for back in [false, true] {
            for (zero, one) in [(1, 2), (1, 4), (4, 2), (4, 4)] {
                for order in orders(if back { &ALL } else { &[1, 3, 4] }) {
                    w.put_back(&start);
                    if !back {
                        w.away(2, 2 * URGENT_AFTER);
                    }
                    w.keep(1, [zero, one, 3]);
                    let said = format!("new {new:?}, back {back}, kept {zero} {one}, order {order:?}");
                    let sums: Vec<_> = (0..4).map(|_| w.mixed(&order, &new)).collect();
                    assert_eq!(sums.iter().map(|s| s.0).sum::<usize>(), 0, "{said}");
                    assert_eq!(sums[3], (0, 0), "{said}");
                    assert!(w.apart(&[]), "{said}: {:?}", [w.holds(0), w.holds(1), w.holds(2)]);
                }
            }
        }
    }
}

// Two boxes that would each let a copy go to the box with both could do so at
// the same moment, each counting on the other's: neither does
#[test]
fn no_copy_goes_to_a_box_with_another_piece() {
    let mut w = World::mended();
    w.back(2);
    w.keep(1, [4, 4, 3]);
    for me in [1, 2] {
        assert_eq!(w.round_of(me, &w.c.fleet()).removed, 0, "box {me}");
    }
    assert_eq!((w.holds(0), w.holds(1)), (vec![1, 4], vec![2, 4]));
}

// The box with two pieces dies next: the file is there, and whole again as
// soon as a box has room
#[test]
fn the_box_with_two_pieces_may_die() {
    for order in orders(&[1, 3]) {
        let mut w = World::mended();
        w.away(4, 2 * URGENT_AFTER);
        assert_eq!((w.holds(0), w.holds(2)), (vec![1], vec![3]));
        w.another_box();
        assert_eq!(w.round(&order), 1);
        assert_eq!(w.holds(1), [5]);
        assert!(w.apart(&[]));
    }
}

// Cut between the piece and its record. After the lease's receipt the copy is
// found by it; before, no box can know of it, and the piece may be rebuilt
// once more. Either way it rests, each piece on a box of its own
#[test]
fn a_stop_before_the_record_comes_to_rest() {
    for receipt in [false, true] {
        for order in orders(&[1, 3, 4]) {
            let mut w = World::doubled();
            w.away(2, 2 * URGENT_AFTER);
            let name = stripe_name(&w.st.bundle, 2, 1);
            let before: Vec<_> = w.boxes.iter().map(|b| b.offline.load(SeqCst).then(Vec::new).unwrap_or_else(|| b.get(&name).unwrap())).collect();
            assert_eq!(w.round(&[1]), 1);
            for p in [1usize, 3, 4] {
                w.boxes[p - 1].put(&name, &before[p - 1]).unwrap();
                if !receipt {
                    for r in w.boxes[p - 1].list("receipts/").unwrap() {
                        w.boxes[p - 1].delete(&r).unwrap();
                    }
                }
            }
            if !receipt {
                w.arbiter = Leases::new();
            }
            let again: usize = (0..3).map(|_| w.round(&order)).sum();
            assert!(again <= !receipt as usize, "receipt {receipt}, {order:?}");
            assert_eq!((w.holds(0), w.holds(2)), (vec![1, 4], vec![3]), "receipt {receipt}, {order:?}");
            assert!(w.holds(1).contains(&4) && w.holds(1).len() <= 1 + again, "{:?}", w.holds(1));
            assert!(w.apart(&[]));
            assert_eq!(w.round(&order), 0);
        }
    }
}

// Two pieces on one box alone: said while no box has room, spread by any box
// that has the rules once one has, and at rest after it
#[test]
fn two_pieces_on_one_box_alone_are_spread_again_once() {
    for new in [vec![3], vec![4], vec![3, 4], vec![3, 4, 5]] {
        for order in orders(&[3, 4, 5]) {
            let mut w = World::mended();
            // box 1 taken off the account with its copy
            w.boxes[0].delete(&piece_name(&w.st.bundle, 2, 1, 0)).unwrap();
            w.away(1, 2 * URGENT_AFTER);
            assert!(!w.apart(&[]));
            let r = w.round_of(new[0], &w.c.fleet());
            assert_eq!((r.rebuilt, r.waiting), (0, 1), "{r:?}");
            w.another_box();
            let rebuilt: usize = (0..3).map(|_| w.mixed(&order, &new).0).sum();
            assert_eq!(rebuilt, 1, "new {new:?}, order {order:?}");
            assert!(w.apart(&[]));
            // the owner's word next, for either copy
            let moved = if w.holds(0).contains(&5) { 0 } else { 1 };
            for (rev, at) in [(1, 5), (2, 4)] {
                let mut kept = [4, 4, 3];
                kept[moved] = at;
                w.keep(rev, kept);
                let sums: Vec<_> = (0..5).map(|_| w.mixed(&order, &new)).collect();
                assert_eq!(sums.iter().map(|s| s.0).sum::<usize>(), 0, "new {new:?}, order {order:?}: {sums:?}");
                assert_eq!(sums[2..], [(0, 0); 3], "new {new:?}, order {order:?}");
                assert!(w.apart(&[]));
            }
        }
    }
}

// A rebuild that writes nothing keeps no other box from it: its claim would
// stand for ten minutes, past the turn of the box that took it
#[test]
fn a_rebuild_that_could_not_write_gives_its_claim_back() {
    let mut w = World::doubled();
    w.away(2, URGENT_AFTER + 1);
    for s in &w.boxes {
        s.fail_puts.store(true, SeqCst);
    }
    // the claims of the setting up are not this round's
    w.arbiter.claimed.lock().unwrap().clear();
    w.arbiter.released.lock().unwrap().clear();
    assert_eq!(w.round(&[1, 3, 4]), 0);
    let lease = Lease::of(w.owner.owner, &w.st, 1).unwrap();
    let claimed = w.arbiter.claimed.lock().unwrap().clone();
    assert!(claimed.iter().any(|(l, _)| *l == lease), "no box claimed the lost piece");
    assert_eq!(*w.arbiter.released.lock().unwrap(), claimed, "every claim given is given back, by its holder");
    // whichever box wrote nothing, a box that is not that one is not refused
    assert!(w.arbiter.claim(&lease, 9, 1, 0, 2_000_000).granted(), "another holds the claim");
}

// Two devices spread one stripe at once, one of them without box 3: box 2 has
// the one list, the others a newer one that does not name it, so it is given
// nothing. Its list has piece 0 on box 1, which let it go for the one on 3
#[test]
fn a_box_with_a_list_of_its_own_rebuilds_what_another_box_holds_once_at_most() {
    for (order, long) in orders(&ALL).into_iter().flat_map(|o| [(o.clone(), false), (o, true)]) {
        let w = world();
        w.arbiter.long.store(long, SeqCst);
        let (record, piece) = (stripe_name(&w.st.bundle, 2, 1), |i| piece_name(&w.st.bundle, 2, 1, i));
        let files: Vec<_> = (0..3).map(|i| w.boxes[i as usize].get(&piece(i)).unwrap()).collect();
        w.boxes[0].delete(&piece(0)).unwrap();
        w.boxes[2].delete(&piece(2)).unwrap();
        for (i, at) in [(0, 3), (1, 4), (2, 1), (2, 4)] {
            w.boxes[at - 1].put(&piece(i), &files[i as usize]).unwrap();
        }
        let list = |rev, at: &[(u64, u64)]| {
            let holders = at.iter().map(|(piece, place)| Holder { piece: *piece, place: *place, gen: 0 }).collect();
            Stripe { rev, holders, ..w.st.clone() }.encode()
        };
        for b in &w.boxes {
            b.put(&record, &list(20, &[(0, 3), (1, 4), (2, 1), (2, 4)])).unwrap();
        }
        w.boxes[1].put(&record, &list(5, &[(0, 1), (1, 2), (2, 4)])).unwrap();
        let rev = |b: &Vec<u8>| Stripe::decode(b).unwrap().rev;
        // one region, so that no box is the better place
        let mut fleet = w.c.fleet();
        fleet.places.iter_mut().for_each(|p| p.region = 1);
        for day in 1..=5 {
            // a device has seen all there is, and signs the same again
            w.keep(day, [3, 2, 4]);
            for place in &order {
                let before: Vec<_> = w.boxes.iter().map(|b| b.get(&record).unwrap()).collect();
                w.round_of(*place, &fleet);
                // whatever comes and goes, these stay
                assert!([(0, 3), (1, 2), (2, 4)].iter().all(|(i, p)| w.holds(*i).contains(p)), "order {order:?}, long {long}, day {day}");
                // no box takes an older record
                for (b, was) in w.boxes.iter().zip(&before) {
                    if b.get(&record).is_ok_and(|now| rev(&now) < rev(was)) {
                        b.put(&record, was).unwrap();
                    }
                }
            }
        }
        // a box asks the others only before a second time
        let made = *w.arbiter.made.lock().unwrap();
        assert!(made.iter().all(|n| *n <= 1), "order {order:?}, long {long}: {made:?}");
        assert!(w.apart(&[]), "order {order:?}, long {long}");
        assert_eq!(w.arbiter.left_open(), 0, "order {order:?}, long {long}");
    }
}

// Box 2 is lost, its piece rebuilt on box 4, and box 3 is long away meanwhile: it
// has the record from before. `known`: whether a list or receipt that answers
// says where the piece went
fn back_with_the_old_record(old: bool, known: bool) -> World {
    let mut w = World::doubled();
    w.arbiter.old.store(old, SeqCst);
    w.away(2, 2 * URGENT_AFTER);
    let name = stripe_name(&w.st.bundle, 2, 1);
    let before: Vec<_> = [0, 2].map(|i| w.boxes[i].get(&name).unwrap()).into();
    assert_eq!((w.round(&[1]), w.holds(1)), (1, vec![4]));
    w.arbiter.long.store(true, SeqCst);
    w.boxes[2].put(&name, &before[1]).unwrap();
    if !known {
        w.boxes[0].put(&name, &before[0]).unwrap();
        w.boxes[0].delete(&receipt_name(&w.st.bundle, 2, 1, 1)).unwrap();
    }
    w
}

// It is given the lease before it finds the copy, sends nothing and gives the
// lease back: another box may claim it at once. That copy dies next, and the piece
// is rebuilt
#[test]
fn a_lease_not_used_is_given_back_at_once() {
    for old in [false, true] {
        let mut w = back_with_the_old_record(old, true);
        assert_eq!((w.round(&[3]), w.holds(1)), (0, vec![4]));
        assert_eq!(w.arbiter.left_open(), 0, "old {old}");
        let lease = Lease::of(w.owner.owner, &w.st, 1).unwrap();
        assert!(w.arbiter.claim(&lease, 1, 5, 1, w.now).granted(), "old {old}");
        w.arbiter.release(&lease, 1);
        w.away(4, 2 * URGENT_AFTER);
        w.another_box();
        assert_eq!((w.round(&[1, 3]), w.holds(1)), (1, vec![5]), "old {old}");
    }
}

// The arbiter counted a rebuild and no box that answers knows where it went: the
// piece is made again, and its line in the list counts on from the arbiter
#[test]
fn a_rebuild_nobody_knows_of_holds_none_up() {
    for old in [false, true] {
        let mut w = back_with_the_old_record(old, false);
        w.away(4, 2 * URGENT_AFTER);
        w.another_box();
        assert_eq!((w.round(&[3, 1]), w.holds(1)), (1, vec![5]), "old {old}");
        let st = Stripe::decode(&w.boxes[2].get(&stripe_name(&w.st.bundle, 2, 1)).unwrap()).unwrap();
        assert!(st.holders.contains(&Holder { piece: 1, place: 5, gen: 2 }), "old {old}: {:?}", st.holders);
        assert_eq!(w.round(&[1, 3, 5]), 0, "old {old}: at rest");
    }
}

// Box 1 is lost while box 2 is off, and then the box its piece was rebuilt on:
// box 2 comes back with a list from before both. Nothing is rebuilt for it, and no
// good copy goes
#[test]
fn a_list_from_before_two_losses_costs_no_rebuild() {
    for (order, long) in orders(&[2, 3, 5]).into_iter().flat_map(|o| [(o.clone(), false), (o, true)]) {
        let when = format!("order {order:?}, long {long}");
        let mut w = world();
        w.another_box();
        w.another_box();
        // piece 1 on box 5 too, so that the others can rebuild without box 2
        let (record, one) = (stripe_name(&w.st.bundle, 2, 1), piece_name(&w.st.bundle, 2, 1, 1));
        w.boxes[4].put(&one, &w.boxes[1].get(&one).unwrap()).unwrap();
        w.st.holders.push(Holder { piece: 1, place: 5, gen: 0 });
        w.st.rev += 1;
        for at in [1, 2, 3, 5] {
            w.boxes[at - 1].put(&record, &w.st.encode()).unwrap();
        }
        w.away(2, 1);
        for lost in 1..=2 {
            let at = if lost == 1 { 1 } else { w.holds(0)[0] };
            w.away(at, 2 * URGENT_AFTER);
            w.round(&[3, 5]);
            w.round(&[3, 5]);
            assert_eq!((*w.arbiter.made.lock().unwrap(), w.holds(0).len()), ([lost, 0, 0], 1), "{when}");
        }
        let last = w.holds(0)[0];
        w.back(2);
        w.arbiter.long.store(long, SeqCst);
        let stays = |w: &World, day: u64| {
            assert!([(0, last), (1, 2), (2, 3)].iter().all(|(i, p)| w.holds(*i).contains(p)), "{when}, day {day}");
            let made = *w.arbiter.made.lock().unwrap();
            assert_eq!(made, [2, 0, 0], "{when}, day {day}");
        };
        for day in 1..=5 {
            w.keep(day, [last, 2, 3]);
            for place in &order {
                w.round(&[*place]);
                stays(&w, day);
            }
        }
        // the lost ones are back with what they had
        for p in 1..=6 {
            w.back(p);
        }
        for day in 6..=8 {
            w.keep(day, [last, 2, 3]);
            for place in 1..=6 {
                w.round(&[place]);
                stays(&w, day);
            }
        }
        let made = *w.arbiter.made.lock().unwrap();
        (1..=6).for_each(|p| { w.round(&[p]); });
        assert_eq!(made, *w.arbiter.made.lock().unwrap(), "{when}: at rest");
        assert_eq!(w.arbiter.left_open(), 0, "{when}: every claim ends or is given back");
    }
}
