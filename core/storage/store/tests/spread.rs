//! Two disks of one box are lost with it. Three boxes, 2+1, the third with a
//! second disk: the first is away until its piece is rebuilt there, and comes
//! back empty
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{Client, Untold};
use commonty_storage::repair::{good_piece, run_box, FullCheck, Helpers, LocalArbiter, Quiet, Report, Throttle, MOVE_LEAVES};
use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::URGENT_AFTER;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct World {
    _dir: TempDir,
    c: Client,
    // each disk: its place, the box it is in, its files
    disks: Vec<(u64, usize, Arc<MemStore>)>,
    st: Stripe,
    arbiter: LocalArbiter,
    throttle: Throttle,
    // each box's own clocks, by disk
    quiet: Vec<Quiet>,
    now: u64,
    silent: BTreeMap<u64, u64>,
}

impl World {
    // boxes 0, 1, ... with that many disks each; `at`: the disk of each piece
    fn new(boxes: &[u64], at: &[usize]) -> World {
        let dir = TempDir::new().unwrap();
        let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
        let mut disks = Vec::new();
        for (b, _) in boxes.iter().enumerate() {
            let s = Arc::new(MemStore::new(1 << 40));
            c.attach(b as u64 + 1, "r", &format!("h{b}"), &format!("b{b}"), s.clone());
            disks.push((b as u64 + 1, b, s));
        }
        for (b, n) in boxes.iter().enumerate() {
            for d in 1..*n {
                let s = Arc::new(MemStore::new(1 << 40));
                disks.push((c.attach_disk(b as u64 + 1, d, s.clone()).unwrap(), b, s));
            }
        }
        c.set_ratio("", 2, 1).unwrap();
        c.put("a", &(0..40_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
        c.sync().unwrap();
        // the stripe as saved, its pieces and records laid where asked
        let name = disks.iter().find_map(|(_, _, s)| s.list("stripes/").unwrap().into_iter().next()).unwrap();
        let mut st = disks.iter().find_map(|(_, _, s)| s.get(&name).ok()).map(|b| Stripe::decode(&b).unwrap()).unwrap();
        let files: Vec<Vec<u8>> = (0..3).map(|i| disks.iter().find_map(|(_, _, s)| s.get(&piece_name(&st.bundle, 2, 1, i)).ok()).unwrap()).collect();
        st.holders = at.iter().enumerate().map(|(i, d)| Holder { piece: i as u64, place: disks[*d].0, gen: 0 }).collect();
        for (_, _, s) in &disks {
            for top in ["pieces/", "stripes/", "keep/"] {
                s.list(top).unwrap().iter().for_each(|n| s.delete(n).unwrap());
            }
        }
        for (i, d) in at.iter().enumerate() {
            disks[*d].2.put(&piece_name(&st.bundle, 2, 1, i as u32), &files[i]).unwrap();
            disks[*d].2.put(&name, &st.encode()).unwrap();
        }
        let quiet = disks.iter().map(|_| Quiet::default()).collect();
        World { _dir: dir, c, disks, st, arbiter: LocalArbiter::from_seed([5; 32]), throttle: Throttle::new(1 << 30), quiet, now: 2_000_000, silent: BTreeMap::new() }
    }

    fn away(&mut self, b: usize, silent_for: u64) {
        for (p, _, s) in self.disks.iter().filter(|d| d.1 == b) {
            s.offline.store(true, SeqCst);
            self.silent.insert(*p, silent_for);
        }
    }

    fn back(&mut self, b: usize) {
        for (p, _, s) in self.disks.iter().filter(|d| d.1 == b) {
            s.offline.store(false, SeqCst);
            self.silent.remove(p);
        }
    }

    fn empty(&self, b: usize) {
        for (_, _, s) in self.disks.iter().filter(|d| d.1 == b) {
            for top in ["pieces/", "stripes/", "keep/", "receipts/"] {
                s.list(top).unwrap().iter().for_each(|n| s.delete(n).unwrap());
            }
        }
    }

    fn round_of(&self, disk: usize) -> Report {
        let fleet = self.c.fleet();
        let me = fleet.places.iter().position(|p| p.id == self.disks[disk].0).unwrap();
        let h = Helpers { spots: 0, arbiter: &self.arbiter, throttle: &self.throttle, now: self.now, full: FullCheck::ALWAYS, quiet: &self.quiet[disk], frames: &commonty_storage::repair::Unmetered };
        run_box(&fleet, me, &self.c.signers(), &|p| self.silent.get(&p).copied().unwrap_or(0), &h)
    }

    // (rebuilt, let go)
    fn round(&self, order: &[usize]) -> (usize, usize) {
        order.iter().filter(|d| !self.silent.contains_key(&self.disks[**d].0)).map(|d| self.round_of(*d)).fold((0, 0), |a, r| (a.0 + r.rebuilt, a.1 + r.removed))
    }

    // the boxes that have a piece whole
    fn holds(&self, piece: u32) -> Vec<usize> {
        self.disks.iter().filter(|d| good_piece(d.2.as_ref(), &self.st, piece).is_some()).map(|d| d.1).collect()
    }

    // enough is left whichever one box is lost
    fn survives(&self) -> bool {
        let boxes = self.disks.iter().map(|d| d.1).max().unwrap() + 1;
        (0..boxes).all(|b| (0..3).filter(|i| self.holds(*i).iter().any(|x| *x != b)).count() >= 2)
    }

    fn said(&self) -> bool {
        let (s, untold) = self.c.spread_held(Duration::from_secs(5)).unwrap();
        assert_eq!(untold, Untold::default());
        s.box_failures > 0
    }

    fn files(&self) -> Vec<Vec<(String, Vec<u8>)>> {
        self.disks.iter().map(|d| ["pieces/", "stripes/", "keep/"].iter().flat_map(|t| d.2.list(t).unwrap()).map(|n| (n.clone(), d.2.get(&n).unwrap())).collect()).collect()
    }

    // the owner's word: each piece on that disk
    fn keep(&self, rev: u64, at: [usize; 3]) {
        let mut k = Keep { bundle: self.st.bundle, k: 2, m: 1, rev, kept: vec![], seen: vec![99; 3], signer: [0; 32], signature: [0; 64] };
        k.kept = at.iter().enumerate().map(|(i, d)| Holder { piece: i as u64, place: self.disks[*d].0, gen: 0 }).collect();
        k.sign(self.c.device_key().as_ref());
        for d in &self.disks {
            d.2.put(&keep_name(&self.st.bundle, 2, 1), &k.encode()).unwrap();
        }
    }
}

fn orders(of: &[usize]) -> Vec<Vec<usize>> {
    if of.is_empty() {
        return vec![vec![]];
    }
    of.iter().flat_map(|f| orders(&of.iter().copied().filter(|x| x != f).collect::<Vec<_>>()).into_iter().map(move |o| [vec![*f], o].concat())).collect()
}

// disks 0, 1, 2 are the boxes' first ones, 3 is box 2's second
const BOXES: [u64; 3] = [1, 1, 2];

#[test]
fn a_box_back_empty_gets_a_piece_again() {
    for order in orders(&[0, 1, 2, 3]) {
        let mut w = World::new(&BOXES, &[3, 1, 0]);
        assert!(w.survives() && w.said());
        w.away(0, URGENT_AFTER + 1);
        let rebuilt: usize = (0..3).map(|_| w.round(&order).0).sum();
        assert_eq!((rebuilt, w.holds(0), w.holds(2).len()), (1, vec![2], 1), "{order:?}");
        w.back(0);
        w.empty(0);
        assert!(!w.survives() && !w.said(), "{order:?}: the state this is about");
        let moved: usize = (0..4).map(|_| w.round(&order).0).sum();
        assert_eq!(moved, 1, "{order:?}");
        assert!(w.survives() && w.said(), "{order:?}: {:?}", [w.holds(0), w.holds(1), w.holds(2)]);
        let is = w.files();
        for _ in 0..100 {
            assert_eq!(w.round(&order), (0, 0), "{order:?}");
        }
        assert!(w.files() == is, "{order:?}");
    }
}

// Two boxes emptied in turn, each back before the other goes: a rebuild is no
// copy let go, and nothing waits for a day
#[test]
fn two_boxes_emptied_in_turn_leave_a_piece_on_each() {
    for order in orders(&[0, 1, 2, 3]) {
        for (first, second) in [(0, 1), (1, 0)] {
            let mut w = World::new(&BOXES, &[3, 1, 0]);
            for b in [first, second] {
                w.away(b, URGENT_AFTER + 1);
                (0..4).for_each(|_| { w.round(&order); });
                w.back(b);
                w.empty(b);
                (0..6).for_each(|_| { w.round(&order); });
                assert!(w.survives(), "{order:?}, {first} then {second}, {b} back: {:?}", [w.holds(0), w.holds(1), w.holds(2)]);
            }
            let is = w.files();
            (0..100).for_each(|_| assert_eq!(w.round(&order), (0, 0), "{order:?}"));
            assert!(w.files() == is, "{order:?}");
        }
    }
}

// Two boxes have the same piece, the third both others: no box is without one
#[test]
fn a_box_with_a_double_alone_takes_a_piece_too() {
    for order in orders(&[0, 1, 2, 3]) {
        let w = World::new(&BOXES, &[0, 2, 3]);
        let (first, name) = (&w.disks[0].2, piece_name(&w.st.bundle, 2, 1, 0));
        w.disks[1].2.put(&name, &first.get(&name).unwrap()).unwrap();
        let record = stripe_name(&w.st.bundle, 2, 1);
        w.disks[1].2.put(&record, &first.get(&record).unwrap()).unwrap();
        assert!(!w.survives() && !w.said());
        let moved: usize = (0..4).map(|_| w.round(&order).0).sum();
        assert_eq!(moved, 1, "{order:?}");
        assert!(w.survives() && w.said(), "{order:?}");
        assert_eq!((0..100).map(|_| w.round(&order)).max(), Some((0, 0)));
    }
}

// Spread as well as the boxes allow: a hundred rounds write and move nothing
#[test]
fn a_healthy_spread_is_left_alone() {
    for (boxes, at) in [(&[1, 1, 1][..], [0, 1, 2]), (&BOXES, [0, 1, 2]), (&BOXES, [0, 1, 3]), (&[1, 1, 1, 2], [1, 3, 4]), (&[1, 2], [0, 1, 2]), (&[2, 2], [0, 1, 2]), (&[3], [0, 1, 2])] {
        if boxes == [1, 1, 1, 2] {
            // that one can be spread better: once, then it is one of these
            let w = World::new(boxes, &at);
            assert_eq!((0..100).map(|_| w.round(&[0, 1, 2, 3, 4]).0).sum::<usize>(), 1);
            assert!(w.survives());
            continue;
        }
        let w = World::new(boxes, &at);
        let all: Vec<usize> = (0..w.disks.len()).collect();
        // the first round may write a record's first revision
        w.round(&all);
        let is = w.files();
        for _ in 0..100 {
            assert_eq!(w.round(&all), (0, 0), "{boxes:?}");
        }
        assert!(w.files() == is, "{boxes:?}");
    }
}

// A copy is not let go when that leaves two pieces on one box alone, whatever
// the owner's record says; where there are no more boxes, it is
#[test]
fn a_copy_that_keeps_the_boxes_apart_stays() {
    let mut w = World::new(&BOXES, &[3, 1, 0]);
    w.away(0, URGENT_AFTER + 1);
    (0..3).for_each(|_| { w.round(&[1, 2, 3]); });
    w.back(0);
    w.empty(0);
    (0..3).for_each(|_| { w.round(&[0, 1, 2, 3]); });
    assert!(w.survives());
    let mut rev = 0;
    for at in [[3, 1, 2], [3, 1, 0], [0, 1, 2]] {
        rev += 1;
        w.keep(rev, at);
        for _ in 0..5 {
            assert_eq!(w.round(&[0, 1, 2, 3]).0, 0, "{at:?}");
        }
        assert!(w.survives(), "{at:?}");
    }

    let w = World::new(&[1, 2], &[0, 1, 2]);
    let (last, name) = (&w.disks[2].2, piece_name(&w.st.bundle, 2, 1, 2));
    w.disks[0].2.put(&name, &last.get(&name).unwrap()).unwrap();
    w.keep(1, [0, 1, 2]);
    let higher = w.disks[2].0 > w.disks[0].0;
    let gone: usize = (0..5).map(|_| w.round(&[0, 1, 2]).1).sum();
    assert_eq!(gone, higher as usize);
}

impl World {
    // the state of the first test, with box 0 back and empty
    fn stacked() -> World {
        let mut w = World::new(&BOXES, &[3, 1, 0]);
        w.away(0, URGENT_AFTER + 1);
        (0..3).for_each(|_| { w.round(&[1, 2, 3]); });
        w.back(0);
        w.empty(0);
        assert!(!w.survives());
        w
    }

    // Box 0 as one of 0.47: it lets its copy go once the owner's record, made
    // after a sync that saw it, leaves the piece on box 2's first disk; with
    // nothing left of the stripe its record goes too
    fn old_lets_go(&self) -> bool {
        let (s, name) = (&self.disks[0].2, piece_name(&self.st.bundle, 2, 1, 2));
        let is = s.exists(&name).unwrap() && self.holds(2).contains(&2);
        if is {
            s.delete(&name).unwrap();
            s.delete(&stripe_name(&self.st.bundle, 2, 1)).unwrap();
        }
        is
    }
}

// A box of 0.47 lets the copy go each time: one more within a hundred rounds,
// then after a day, two, four, and it never stops for good
#[test]
fn a_copy_let_go_again_is_not_made_again_and_again() {
    for order in orders(&[1, 2, 3]) {
        let mut w = World::stacked();
        let hundred = |w: &World| -> usize { (0..100).map(|_| { let n = w.round(&order).0; w.old_lets_go(); n }).sum() };
        assert_eq!(hundred(&w), 1, "{order:?}");
        let mut days = Vec::new();
        for day in 1..=8 {
            w.now += 86_400;
            if hundred(&w) > 0 {
                days.push(day);
            }
        }
        assert!(days.len() >= 2 && days.len() <= 3, "{order:?}: copied on days {days:?}");
        assert!(days.windows(2).all(|d| d[1] - d[0] >= 2), "{order:?}: {days:?}");
        // box 0 updated: the next copy stays
        w.now += 64 * 86_400;
        let made: usize = (0..100).map(|_| w.round(&[0, 1, 2, 3]).0).sum();
        assert_eq!((made, w.survives()), (1, true), "{order:?}");
    }
}

// Room is for what is saved: a box with little left gets no piece for this,
// and what is saved next still goes there
#[test]
fn nothing_is_moved_to_a_box_that_is_nearly_full() {
    let mut w = World::stacked();
    w.disks[0].2.capacity.store(MOVE_LEAVES, SeqCst);
    // what changed since: each disk's number and the file's name
    let changed = |was: &[Vec<(String, Vec<u8>)>]| -> Vec<(usize, String)> {
        let is = w.files();
        (0..is.len()).flat_map(|d| is[d].iter().filter(|f| !was[d].contains(f)).chain(was[d].iter().filter(|f| !is[d].contains(f))).map(move |f| (d, f.0.clone())).collect::<Vec<_>>()).collect()
    };
    // the first round finds box 0 without its piece, and the records say so
    let is = w.files();
    assert_eq!(w.round(&[0, 1, 2, 3]), (0, 0));
    let first = changed(&is);
    assert!(first.iter().all(|(_, n)| n.starts_with("stripes/")), "{first:?}");
    let is = w.files();
    for _ in 0..100 {
        assert_eq!(w.round(&[0, 1, 2, 3]), (0, 0));
    }
    assert_eq!(changed(&is), []);
    let before = w.disks[0].2.list("pieces/").unwrap().len();
    for i in 0..4u8 {
        w.c.put(&format!("b{i}"), &vec![i; 300_000]).unwrap();
    }
    w.c.sync().unwrap();
    assert!(w.disks[0].2.list("pieces/").unwrap().len() > before, "saved there all the same");
    w.disks[0].2.capacity.store(1 << 40, SeqCst);
    (0..4).for_each(|_| { w.round(&[0, 1, 2, 3]); });
    assert!(w.survives());
}

// A box is emptied whose piece is also on another box beside a second piece of
// the file: it goes to a box of its own first, not onto that one alone
#[test]
fn a_box_emptied_leaves_the_pieces_on_a_box_each() {
    // boxes 0, 1 and 3 with one disk, 2 with two (its second is disk 4)
    let mut w = World::new(&[1, 1, 2, 1], &[0, 1, 2]);
    let (bundle, listed) = w.c.cat.bundles.values().find_map(|b| Some((b.id, b.stripe.clone()?))).unwrap();
    let b = [0usize, 1, 3].into_iter().find(|b| listed.holders.iter().any(|h| h.place == w.disks[*b].0)).unwrap();
    let e = [0usize, 1, 3].into_iter().find(|x| *x != b).unwrap();
    // piece 0 on box b and on box 2's second disk, 1 on its first, 2 on e
    let files: Vec<Vec<u8>> = (0..3).map(|i| w.disks[i].2.get(&piece_name(&bundle, 2, 1, i as u32)).unwrap()).collect();
    (0..4).for_each(|x| w.empty(x));
    let at = [(0usize, b), (0, 4), (1, 2), (2, e)];
    w.st.holders = at.iter().map(|(i, d)| Holder { piece: *i as u64, place: w.disks[*d].0, gen: 0 }).collect();
    w.st.rev += 5;
    for (i, d) in at {
        w.disks[d].2.put(&piece_name(&bundle, 2, 1, i as u32), &files[i]).unwrap();
        w.disks[d].2.put(&stripe_name(&bundle, 2, 1), &w.st.encode()).unwrap();
    }
    let place = w.disks[b].0;
    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();
    for _ in 0..2 {
        w.c.drain(place).unwrap();
    }
    assert!(w.disks[b].2.list("pieces/").unwrap().is_empty(), "emptied");
    assert!(w.survives(), "{:?}", [w.holds(0), w.holds(1), w.holds(2)]);
}

// A box that is off is named at once, and the count is not called confirmed
#[test]
fn a_silent_box_leaves_the_count_unconfirmed() {
    let mut w = World::new(&BOXES, &[3, 1, 0]);
    let all = w.c.spread_held(Duration::from_secs(5)).unwrap();
    assert_eq!((all.0.box_failures, all.1), (1, Untold::default()));
    w.away(1, 1);
    let began = std::time::Instant::now();
    let (_, Untold { silent, unfinished: _ }) = w.c.spread_held(Duration::from_secs(5)).unwrap();
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!((silent.clone(), w.c.boxes_of(&silent)), (vec![2], vec!["b1".to_string()]));
    w.back(1);
    // its second disk is the same box
    w.disks[3].2.offline.store(true, SeqCst);
    let (_, Untold { silent, unfinished: _ }) = w.c.spread_held(Duration::from_secs(5)).unwrap();
    assert_eq!(w.c.boxes_of(&silent), ["b2"]);
}

// answers how much room it has, and asked what it holds, nothing at all or
// page after page without end
struct Mute(MemStore, Option<Arc<AtomicU64>>);
impl PieceStore for Mute {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, _: &str) -> std::io::Result<Vec<String>> { loop { std::thread::park() } }
    fn list_page(&self, folder: &str, _: &str, most: usize) -> std::io::Result<Vec<String>> {
        let Some(pages) = &self.1 else { loop { std::thread::park() } };
        let page = pages.fetch_add(1, SeqCst);
        Ok((0..most).map(|i| format!("{folder}{page:012}-{i:06}")).collect())
    }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

#[test]
fn a_box_that_never_answers_is_waited_for_no_longer_than_said() {
    let mut w = World::new(&BOXES, &[3, 1, 0]);
    w.c.attach(2, "r", "h1", "b1", Arc::new(Mute(MemStore::new(1 << 40), None)));
    let began = std::time::Instant::now();
    let (_, Untold { silent, unfinished: _ }) = w.c.spread_held(Duration::from_millis(500)).unwrap();
    assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    assert_eq!(w.c.boxes_of(&silent), ["b1"]);
}

#[test]
fn a_box_that_never_stops_telling_is_not_believed_nor_asked_for_ever() {
    let mut w = World::new(&BOXES, &[3, 1, 0]);
    let pages = Arc::new(AtomicU64::new(0));
    w.c.attach(2, "r", "h1", "b1", Arc::new(Mute(MemStore::new(1 << 40), Some(pages.clone()))));
    let began = std::time::Instant::now();
    let (_, untold) = w.c.spread_held(Duration::from_millis(500)).unwrap();
    assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    assert!(untold.silent.is_empty());
    assert_eq!(w.c.boxes_of(&untold.unfinished), ["b1"]);
    std::thread::sleep(Duration::from_millis(500));
    let asked = pages.load(SeqCst);
    std::thread::sleep(Duration::from_millis(500));
    assert!(asked > 1 && pages.load(SeqCst) == asked, "asked on after nobody listens");
}

// Any number may stand in a box's own list: only the arbiter's receipts say
// how often a piece was copied
#[test]
fn a_box_that_lists_a_huge_number_puts_nothing_off() {
    for of in [vec![0], vec![0, 1, 2]] {
        let w = World::stacked();
        for (_, _, s) in &w.disks {
            for name in s.list("stripes/").unwrap() {
                let mut st = Stripe::decode(&s.get(&name).unwrap()).unwrap();
                st.holders.iter_mut().filter(|h| of.contains(&h.piece)).for_each(|h| h.gen = u64::MAX);
                s.put(&name, &st.encode()).unwrap();
            }
        }
        let made: usize = (0..3).map(|_| w.round(&[1, 2, 3]).0).sum();
        assert_eq!((made, w.survives()), (1, true), "{of:?}");
    }
}
