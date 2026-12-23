//! Four boxes, 2+1. One is off for a while, its piece is rebuilt on the
//! fourth, and it comes back: the piece is there twice, and no device looks.
//! Then another box dies. Every box holds a piece, so nothing had room and
//! nothing was rebuilt (storage-mixed, 2026-12-23; release 0.46 too)
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Signers;
use commonty_storage::repair::{good_piece, missing, run_box, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Report, Throttle};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::URGENT_AFTER;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use tempfile::TempDir;

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    st: Stripe,
    owner: Signers,
    arbiter: LocalArbiter,
    throttle: Throttle,
    quiet: Quiet,
    silent: BTreeMap<u64, u64>,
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
    World { _dir: dir, c, boxes, st, owner, arbiter: LocalArbiter::from_seed([5; 32]), throttle: Throttle::new(1 << 30), quiet: Quiet::default(), silent: BTreeMap::new() }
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
            now: 2_000_000,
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
        (1..=4).filter(|p| good_piece(self.boxes[*p as usize - 1].as_ref(), &self.st, piece).is_some()).collect()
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

// The one new box holds only the double, both others are of 0.46 (storage-mixed,
// 2026-12-23). The room is on itself, where no box gets a lease: its own copy
// counts as the piece, and the lost one goes to the box with the other copy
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
