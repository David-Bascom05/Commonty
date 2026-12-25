//! The notes of records a box has not confirmed (repair::deliver)
use commonty_storage::boxes::{unasked, MemStore, PieceStore};
use commonty_storage::keys::{Keys, Signers};
use commonty_storage::repair::{deliver, run_box, Again, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Report, Throttle, Unmetered};
use commonty_storage::stripe::{stripe_name, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::place::Place;
use std::io;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const T0: u64 = 1_800_000_000;

// a box that takes a record as a box of 0.46 does, never over a newer one; or
// answers no; or has no frame for it; or does not answer
struct Box_ { mem: MemStore, room: AtomicUsize, mood: AtomicU8, asked: AtomicUsize, never: Mutex<BTreeSet<String>> }
impl Box_ {
    fn asked(&self) -> io::Result<&MemStore> {
        self.asked.fetch_add(1, SeqCst);
        match self.mood.load(SeqCst) {
            2 => Err(unasked("relay budget".into())),
            3 => Err(io::Error::new(io::ErrorKind::TimedOut, "no answer")),
            4 => Err(io::Error::other("the disk failed")),
            _ => Ok(&self.mem),
        }
    }
}
impl PieceStore for Box_ {
    #[allow(deprecated)] // fetch_update supports the repository's Rust 1.85 MSRV.
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        let mem = self.asked()?;
        let newer = |old: &[u8]| Stripe::decode(old).is_ok_and(|o| Stripe::decode(b).is_ok_and(|s| o.rev > s.rev));
        if self.mood.load(SeqCst) == 1 || self.never.lock().unwrap().contains(n) || mem.get(n).is_ok_and(|old| newer(&old)) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "an older record"));
        }
        // each record a frame, of those the relay has left
        if n.starts_with("stripes/") {
            self.room.fetch_update(SeqCst, SeqCst, |r| r.checked_sub(1)).map_err(|_| unasked("relay budget".into()))?;
        }
        mem.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.asked()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn record(keys: &Keys, x: u8, rev: u64, places: &[u64]) -> Stripe {
    let holders = places.iter().enumerate().map(|(i, p)| Holder { piece: i as u64, place: *p, gen: 0 }).collect();
    let mut st = Stripe { bundle: [x; 32], k: 2, m: 1, piece_len: commonty_storage_core::ratio::piece_len(200, 2).unwrap(), len: 200, fingerprints: vec![[0; 32]; 3], roots: vec![[0; 32]; 3], signer: [0; 32], signature: [0; 64], rev, holders };
    st.sign(keys.signer());
    st
}

struct World { keys: Keys, mine: Arc<MemStore>, other: Arc<Box_>, fleet: Fleet, again: Again }

fn world(stripes: u8) -> World {
    world_of(Keys::generate().unwrap(), stripes)
}

fn world_of(keys: Keys, stripes: u8) -> World {
    let mine = Arc::new(MemStore::new(1 << 30));
    let other = Arc::new(Box_ { mem: MemStore::new(1 << 30), room: usize::MAX.into(), mood: 0.into(), asked: 0.into(), never: Default::default() });
    let place = |id| Place { id, region: 1, home: 1, box_id: id, up: true, free: 1 << 30 };
    let fleet = Fleet { places: vec![place(1), place(2)], stores: vec![Some(mine.clone()), Some(other.clone())] };
    let w = World { keys, mine, other, fleet, again: Again::default() };
    for x in 0..stripes {
        let st = record(&w.keys, x, 5, &[1, 2, 3]);
        w.mine.put(&stripe_name(&st.bundle, 2, 1), &st.encode()).unwrap();
        w.mine.put(&stripe_name(&st.bundle, 2, 1).replace("stripes/", "unsent/2/"), b"1").unwrap();
    }
    w
}

impl World {
    fn deliver(&mut self, now: u64, silent: u64) -> Report {
        self.deliver_until(now, silent, &|| false)
    }
    fn deliver_until(&mut self, now: u64, silent: u64, over: &dyn Fn() -> bool) -> Report {
        let (mut again, mut report) = (std::mem::take(&mut self.again), Report::default());
        again.round(&[self.keys.owner()], now, |_, again| {
            report = self.turn(again, now, silent, over);
            again.at.is_none()
        });
        self.again = again;
        report
    }
    // this member's turn in a round
    fn turn(&self, again: &mut Again, now: u64, silent: u64, over: &dyn Fn() -> bool) -> Report {
        self.other.asked.store(0, SeqCst);
        deliver(&self.fleet, &Signers::root(self.keys.owner()), &|p| if p == 2 { silent } else { 0 }, &|p| p > 9, &Unmetered, again, now, over)
    }
    fn notes(&self) -> usize { self.mine.list("unsent/").unwrap().len() }
    fn there(&self, x: u8) -> Option<u64> {
        self.other.mem.get(&stripe_name(&[x; 32], 2, 1)).ok().map(|b| Stripe::decode(&b).unwrap().rev)
    }
}

#[test]
fn the_record_sent_is_the_one_here_now() {
    let mut w = world(1);
    let now = record(&w.keys, 0, 9, &[1, 2, 4]);
    w.mine.put(&stripe_name(&now.bundle, 2, 1), &now.encode()).unwrap();
    assert_eq!(w.deliver(T0, 0).records_sent, 1);
    assert_eq!((w.there(0), w.notes()), (Some(9), 0));
}

#[test]
fn a_box_with_a_newer_record_has_confirmed() {
    let mut w = world(1);
    let newer = record(&w.keys, 0, 6, &[1, 2, 4]);
    w.other.mem.put(&stripe_name(&newer.bundle, 2, 1), &newer.encode()).unwrap();
    w.deliver(T0, 0);
    assert_eq!((w.there(0), w.notes()), (Some(6), 0));
}

#[test]
fn a_note_goes_with_the_record_or_when_the_record_names_the_box_no_more() {
    let mut w = world(2);
    w.mine.delete(&stripe_name(&[0; 32], 2, 1)).unwrap();
    let without = record(&w.keys, 1, 6, &[1, 4, 3]);
    w.mine.put(&stripe_name(&without.bundle, 2, 1), &without.encode()).unwrap();
    w.deliver(T0, 0);
    assert_eq!((w.notes(), w.other.asked.load(SeqCst)), (0, 0));
}

#[test]
fn a_box_that_says_no_is_asked_ever_more_seldom_and_one_away_not_at_all() {
    let mut w = world(20);
    w.other.mood.store(1, SeqCst);
    let mut tries = 0;
    for round in 0..7 * 96 {
        w.deliver(T0 + round * 900, 0);
        let asked = w.other.asked.load(SeqCst);
        assert!(asked <= 3, "{asked} questions in a round");
        tries += usize::from(asked > 0);
    }
    assert!((8..=14).contains(&tries), "{tries} rounds of a week");
    w.other.mood.store(0, SeqCst);
    w.deliver(T0 + 8 * 86_400, 86_400);
    assert_eq!((w.notes(), w.other.asked.load(SeqCst)), (20, 0));
    // heard from again, it is not made to wait for its last no
    assert_eq!(w.deliver(T0 + 8 * 86_400 + 900, 0).records_sent, 20);
    assert_eq!(w.notes(), 0);
}

#[test]
fn records_with_no_frame_are_put_off_and_counted() {
    let mut w = world(20);
    w.other.mood.store(2, SeqCst);
    let r = w.deliver(T0, 0);
    assert_eq!((r.put_off, r.waiting, w.notes()), (20, 0, 20));
    w.other.mood.store(0, SeqCst);
    assert_eq!(w.deliver(T0 + 900, 0).records_sent, 20);
}

#[test]
fn one_members_refused_record_holds_up_no_other_member() {
    let (mut a, mut b) = (world(3), world(3));
    a.other.mood.store(1, SeqCst);
    a.deliver(T0, 0);
    assert_eq!(a.notes(), 3);
    // the same box, the same memory of it, another owner's space
    std::mem::swap(&mut a.again, &mut b.again);
    assert_eq!(b.deliver(T0 + 1, 0).records_sent, 3);
    // a box that does not answer is asked for nobody
    std::mem::swap(&mut a.again, &mut b.again);
    a.other.mood.store(3, SeqCst);
    a.deliver(T0 + 900, 0);
    std::mem::swap(&mut a.again, &mut b.again);
    let c = record(&b.keys, 9, 5, &[1, 2, 3]);
    b.mine.put(&stripe_name(&c.bundle, 2, 1), &c.encode()).unwrap();
    b.mine.put(&stripe_name(&c.bundle, 2, 1).replace("stripes/", "unsent/2/"), b"1").unwrap();
    b.deliver(T0 + 901, 0);
    assert_eq!((b.other.asked.load(SeqCst), b.notes()), (0, 1));
}

#[test]
fn a_record_refused_for_good_holds_up_no_other_record() {
    let mut w = world(20);
    let bad = stripe_name(&[0; 32], 2, 1);
    w.other.never.lock().unwrap().insert(bad);
    let mut asked = 0;
    for round in 0..96 {
        w.deliver(T0 + round * 900, 0);
        if round > 0 {
            assert_eq!(w.notes(), 1, "round {round}");
        }
        asked += w.other.asked.load(SeqCst);
    }
    assert!(asked < 40, "{asked} frames a day");
}

#[test]
fn a_record_not_the_owners_or_under_another_name_is_not_sent() {
    let mut w = world(3);
    let foreign = record(&Keys::generate().unwrap(), 0, 6, &[1, 2, 3]);
    w.mine.put(&stripe_name(&foreign.bundle, 2, 1), &foreign.encode()).unwrap();
    let other = record(&w.keys, 7, 6, &[1, 2, 3]);
    w.mine.put(&stripe_name(&[1; 32], 2, 1), &other.encode()).unwrap();
    assert_eq!(w.deliver(T0, 0).records_sent, 1);
    assert_eq!((w.notes(), w.there(0), w.there(1), w.there(2)), (0, None, None, Some(5)));
}

#[test]
fn a_round_that_is_over_stops_at_any_note_and_the_next_goes_on_there() {
    let mut w = world(20);
    let n = Cell::new(0);
    let over = |most: u32| { let n = &n; move || { n.set(n.get() + 1); n.get() > most } };
    // the box is away: nothing is sent, and still the walk ends in time
    w.deliver_until(T0, 86_400, &over(5));
    assert_eq!(n.replace(0), 6);
    assert_eq!(w.deliver_until(T0 + 900, 0, &over(100)).records_sent, 15);
    assert_eq!(w.deliver(T0 + 1800, 0).records_sent, 5);
}

#[test]
fn a_note_of_a_box_that_is_gone_goes_and_one_of_a_place_not_known_now_stays() {
    let mut w = world(1);
    let st = record(&w.keys, 0, 6, &[1, 8, 12]);
    w.mine.put(&stripe_name(&st.bundle, 2, 1), &st.encode()).unwrap();
    for place in [8, 12] {
        w.mine.put(&stripe_name(&st.bundle, 2, 1).replace("stripes/", &format!("unsent/{place}/")), b"1").unwrap();
    }
    w.deliver(T0, 0);
    let left = w.mine.list("unsent/").unwrap();
    assert!(left.len() == 1 && left[0].starts_with("unsent/8/"), "{left:?}");
}

// a round over several members' spaces, as service.rs goes over them, with one
// memory of the box; how many questions it cost
fn round(worlds: &mut [World], again: &mut Again, now: u64) -> usize {
    worlds.sort_by_key(|w| w.keys.owner());
    let owners: Vec<_> = worlds.iter().map(|w| w.keys.owner()).collect();
    let mut asked = 0;
    again.round(&owners, now, |owner, again| {
        let w = worlds.iter().find(|w| w.keys.owner() == *owner).unwrap();
        w.turn(again, now, 0, &|| false);
        asked += w.other.asked.load(SeqCst);
        again.at.is_none()
    });
    asked
}

// n members, in the order a round goes over them
fn members(n: u8) -> Vec<Keys> {
    let mut keys: Vec<_> = (1..=n).map(|i| Keys::from_master([i; 32])).collect();
    keys.sort_by_key(|k| k.owner());
    keys
}

// the notes left of the members the box does not fail with
fn left(worlds: &[World]) -> usize {
    worlds.iter().filter(|w| w.other.mood.load(SeqCst) == 0).map(World::notes).sum()
}

// whichever of ten members it fails with: a bit each, in a round's order
#[test]
fn a_box_that_fails_with_some_members_records_takes_the_others() {
    let keys = members(10);
    let mut late = Vec::new();
    for bad in (1u32..1 << 10).filter(|b| b.count_ones() <= 6) {
        let mut worlds: Vec<World> = keys.iter().map(|k| world_of(k.clone(), 2)).collect();
        for (_, w) in worlds.iter().enumerate().filter(|(i, _)| bad >> i & 1 == 1) {
            w.other.mood.store(4, SeqCst);
        }
        let mut again = Again::default();
        round(&mut worlds, &mut again, T0);
        if bad.count_ones() < 3 {
            assert_eq!(left(&worlds), 0, "{bad:010b}, in the same round");
        }
        for r in 1..4 {
            round(&mut worlds, &mut again, T0 + r * 900);
        }
        if left(&worlds) > 0 {
            late.push(format!("{bad:010b}: {}", left(&worlds)));
        }
    }
    assert!(late.is_empty(), "within the hour (the first member is the last bit): {late:?}");
}

// a failing box is tried with a few of them at a time, each time with those
// after the last: thirty that fail are gone through in a day
#[test]
fn many_members_a_box_fails_with_do_not_keep_it_from_those_after_them() {
    let mut worlds: Vec<World> = members(34).into_iter().map(|k| world_of(k, 1)).collect();
    for w in &worlds[..30] {
        w.other.mood.store(4, SeqCst);
    }
    let mut again = Again::default();
    for r in 0..96 {
        round(&mut worlds, &mut again, T0 + r * 900);
    }
    assert_eq!(left(&worlds), 0);
}

// The same for no answer at all: a box that hangs on what one member has for
// it, and answers everything else
#[test]
fn a_box_that_does_not_answer_for_some_members_takes_the_others() {
    let keys = members(10);
    let mut late = Vec::new();
    for (first, n) in (0..10).flat_map(|f| (1..=6).map(move |n| (f, n))) {
        let mut worlds: Vec<World> = keys.iter().map(|k| world_of(k.clone(), 2)).collect();
        for i in 0..n {
            worlds[(first + i) % 10].other.mood.store(3, SeqCst);
        }
        let mut again = Again::default();
        for r in 0..96 {
            round(&mut worlds, &mut again, T0 + r * 900);
            if n == 1 && r == 1 && left(&worlds) > 0 {
                late.push(format!("member {first}, after a quarter of an hour: {}", left(&worlds)));
            }
        }
        if left(&worlds) > 0 {
            late.push(format!("{n} from {first} on, after a day: {}", left(&worlds)));
        }
    }
    assert!(late.is_empty(), "{late:?}");
}

// Two boxes, each failing with a run of the 34 members; which runs, and for
// each how many hours until both had every record they take (a day at most)
fn two_boxes(keys: &[Keys], runs: [(usize, usize); 2]) -> Option<u64> {
    let n = keys.len();
    let fails = |b: usize, i: usize| (i + n - runs[b].0) % n < runs[b].1;
    let mut thirds = Vec::new();
    let mut worlds: Vec<World> = keys.iter().enumerate().map(|(i, k)| {
        let mut w = world_of(k.clone(), 1);
        let third = Arc::new(Box_ { mem: MemStore::new(1 << 30), room: usize::MAX.into(), mood: 0.into(), asked: 0.into(), never: Default::default() });
        w.fleet.places.push(Place { id: 3, box_id: 3, ..w.fleet.places[1] });
        w.fleet.stores.push(Some(third.clone()));
        w.mine.put(&stripe_name(&[0; 32], 2, 1).replace("stripes/", "unsent/3/"), b"1").unwrap();
        for (b, at) in [&w.other, &third].into_iter().enumerate() {
            at.mood.store(if fails(b, i) { 4 } else { 0 }, SeqCst);
        }
        thirds.push(third);
        w
    }).collect();
    let owed = |w: &World, i: usize| (0..2).any(|b| !fails(b, i) && !w.mine.list(&format!("unsent/{}/", b + 2)).unwrap().is_empty());
    let mut again = Again::default();
    (0..96).find(|r| {
        round(&mut worlds, &mut again, T0 + r * 900);
        !worlds.iter().enumerate().any(|(i, w)| owed(w, i))
    }).map(|r| r / 4)
}

// each box is gone through at its own pace: what one fails with does not
// decide where the other begins
#[test]
fn two_boxes_that_fail_with_different_members_both_take_all_the_others() {
    let keys = members(34);
    for (a, b) in [(6, 12), (30, 30)] {
        let mut hours = Vec::new();
        for x in (0..34).step_by(3) {
            for y in (0..34).step_by(3) {
                hours.push(two_boxes(&keys, [(x, a), (y, b)]));
            }
        }
        let never = hours.iter().filter(|h| h.is_none()).count();
        println!("{a} and {b}: longest {:?} h, {never} of {} not in a day", hours.iter().flatten().max(), hours.len());
        assert_eq!(never, 0, "{a} and {b}");
    }
}

// Only the relay reaches the box: ten records a day get through, whoever's.
// One member with a hundred of them does not take every day's
#[test]
fn a_days_frames_do_not_all_go_to_the_first_member() {
    let mut worlds: Vec<World> = members(5).into_iter().enumerate().map(|(i, k)| world_of(k, if i == 0 { 100 } else { 1 })).collect();
    let mut again = Again::default();
    let sent = |worlds: &[World]| 104 - worlds.iter().map(World::notes).sum::<usize>();
    for day in 0..3 {
        let before = sent(&worlds);
        for r in 0..96 {
            worlds.sort_by_key(|w| w.keys.owner());
            let owners: Vec<_> = worlds.iter().map(|w| w.keys.owner()).collect();
            again.round(&owners, T0 + day * 86_400 + r * 900, |owner, again| {
                let i = owners.iter().position(|o| o == owner).unwrap();
                // as many of this member's as there are frames for
                let left = 10 - (sent(&worlds) - before);
                worlds[i].other.room.store(left, SeqCst);
                worlds[i].turn(again, T0 + day * 86_400 + r * 900, 0, &|| false);
                again.at.is_none()
            });
        }
        assert_eq!(sent(&worlds) - before, 10);
    }
    let left: Vec<usize> = worlds.iter().map(World::notes).collect();
    assert_eq!(left, [74, 0, 0, 0, 0]);
}

// one member's record a box says no to again and again is that member's, not
// the box's fault: what another member then has for it goes in the next round
#[test]
fn a_record_refused_again_and_again_holds_up_no_other_member() {
    for other in [0, 1] {
        let mut late = Vec::new();
        for tries in 1..40 {
            let mut worlds: Vec<World> = members(2).into_iter().enumerate().map(|(i, k)| world_of(k, if i == other { 0 } else { 1 })).collect();
            worlds[1 - other].other.mood.store(4, SeqCst);
            let mut again = Again::default();
            for r in 0..tries {
                round(&mut worlds, &mut again, T0 + r * 900);
            }
            let w = &worlds[other];
            let st = record(&w.keys, 0, 5, &[1, 2, 3]);
            w.mine.put(&stripe_name(&st.bundle, 2, 1), &st.encode()).unwrap();
            w.mine.put(&stripe_name(&st.bundle, 2, 1).replace("stripes/", "unsent/2/"), b"1").unwrap();
            round(&mut worlds, &mut again, T0 + tries * 900);
            if left(&worlds) > 0 {
                late.push(tries);
            }
        }
        assert!(late.is_empty(), "member {other} waits after so many rounds: {late:?}");
    }
}

// This box rebuilt a piece at another one, which did not get the record, and
// then lost its own: the record stays until the other has it
#[test]
fn a_box_that_lost_its_own_pieces_still_hands_on_the_record_it_owes() {
    let mut w = world(1);
    let (arbiter, throttle, quiet) = (LocalArbiter::new().unwrap(), Throttle::new(0), Quiet::default());
    let round = |w: &World| {
        let h = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: T0, full: FullCheck::ALWAYS, quiet: &quiet, frames: &Unmetered };
        run_box(&w.fleet, 0, &Signers::root(w.keys.owner()), &|_| 0, &h)
    };
    assert_eq!(w.mine.list("pieces/").unwrap().len(), 0);
    assert_eq!(round(&w).stripes, 0);
    w.deliver(T0, 0);
    assert_eq!((w.there(0), w.notes()), (Some(5), 0));
    // then it has nothing to keep it for
    round(&w);
    assert!(w.mine.list("stripes/").unwrap().is_empty());
}

#[test]
fn a_box_that_fails_for_every_member_is_asked_little() {
    for mood in [3, 4] {
        let mut worlds: Vec<World> = (0..100).map(|_| world(20)).collect();
        for w in &worlds {
            w.other.mood.store(mood, SeqCst);
        }
        let mut again = Again::default();
        let asked: usize = (0..96).map(|r| round(&mut worlds, &mut again, T0 + r * 900)).sum();
        assert!(asked <= 80, "{asked} questions a day");
    }
}
