//! A rebuild over the relay, cut short at each point the storage Worker's
//! limits or a lost answer can cut it: is it finished, and if not, is it
//! mended? (docs/design/storage.md, Repair)
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage::repair::LocalArbiter;
use commonty_storage_net::wire::Op;
use relay_world::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

// the made-up clock is the process's: one world at a time
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

// a frame a rebuild sends to the box its piece goes to
fn is_piece(f: &Frame) -> bool {
    f.op == Op::Put && f.name.contains("/pieces/")
}

// One box gone for good, the Worker's own limits, over seeds: its clock some
// seconds ahead of the boxes', each frame some seconds on its way, the round
// begun anywhere in a minute, members' devices using their share or not. No
// rebuild is cut short: no piece is left without its record
fn seeds(range: std::ops::Range<u64>) {
    let _one = alone();
    let mut bad = vec![];
    for seed in range.clone() {
        let r = *blake3::hash(&seed.to_le_bytes()).as_bytes();
        let (ahead, phase, slow, members) = (u64::from(r[0]) % 60, u64::from(r[1]) % 60, u64::from(r[2]) % 3, u32::from(r[3]) % 4);
        let rules = workers_rules_with(ahead, Arc::default(), members);
        let w = world(4, 12, Arc::new(move |f| {
            commonty_storage_net::wire::skip(slow);
            rules(f)
        }));
        w.boxes[3].up.store(false, Ordering::SeqCst);
        let cut = std::cell::Cell::new(0);
        w.days_from(phase, 1, |w| {
            cut.set(cut.get().max(w.waiting()));
            w.missing() == 0
        });
        let refused = w.log.lock().unwrap().iter().filter(|(_, x)| matches!(x, Way::Refused { .. })).count();
        if cut.get() + w.missing() > 0 {
            println!("seed {seed}: Worker {ahead} s ahead, round at :{phase:02}, {slow} s a frame, members {members}: {refused} refused, {} without a record, {} missing after a day\n{}", cut.get(), w.missing(), w.cut());
            bad.push(seed);
        } else if refused > 0 {
            println!("seed {seed}: {refused} refused, none cut short");
        }
    }
    assert!(bad.is_empty(), "cut short: {} of {} seeds, {bad:?}", bad.len(), range.count());
}
#[test]
fn the_workers_limits_never_cut_a_rebuild_short_1() {
    seeds(0..250);
}
#[test]
fn the_workers_limits_never_cut_a_rebuild_short_2() {
    seeds(250..500);
}

// The fleet goes quiet between a rebuild's piece and its record, until
// midnight: the day after, the piece is whole and on record
#[test]
fn a_rebuild_the_quiet_mode_cut_short_is_finished_the_day_after() {
    let _one = alone();
    let quiet = Arc::new(AtomicU64::new(0));
    let rules = workers_rules(0, quiet.clone());
    let set = quiet.clone();
    let w = world(4, 40, Arc::new(move |f| {
        let way = rules(f);
        if is_piece(f) && way == Way::Through && set.load(Ordering::SeqCst) == 0 {
            set.store((f.at / DAY + 1) * DAY, Ordering::SeqCst);
        }
        way
    }));
    w.boxes[3].up.store(false, Ordering::SeqCst);
    w.days(1, |_| false);
    assert!(quiet.load(Ordering::SeqCst) > 0);
    w.days(1, |_| false);
    assert_eq!((w.waiting(), w.missing()), (0, 0), "(without a record, missing), a day after quiet ended\n{}", w.cut());
}

// One stripe of many loses a piece: on boxes 0, 1 and 4, all others on 0, 1
// and 2; box 4 goes for good, box 3 is empty
fn one_lost(stripes: u32, policy: Policy) -> World {
    let w = laid(5, stripes, policy, Arc::new(LocalArbiter::from_seed([42; 32])), &|x, j| if x == 0 { [0, 1, 4][j] } else { j });
    w.boxes[4].up.store(false, Ordering::SeqCst);
    w
}

// `way` for the `nth` frame from the first the rebuild writes on (0: that one), once
fn cut_at(nth: u64, way: Way) -> Policy {
    let seen = AtomicU64::new(u64::MAX);
    Arc::new(move |f| {
        if f.op == Op::Put && seen.load(Ordering::SeqCst) == u64::MAX {
            seen.store(0, Ordering::SeqCst);
        } else if seen.load(Ordering::SeqCst) == u64::MAX {
            return Way::Through;
        }
        if seen.fetch_add(1, Ordering::SeqCst) == nth { way.clone() } else { Way::Through }
    })
}

fn cut_short(nth: u64, way: Way, stripes: u32) -> Result<(), String> {
    let w = one_lost(stripes, cut_at(nth, way.clone()));
    let (sum, _) = w.days(1, |w| w.boxes[0].budget.counts().0 > 0 && w.unlisted() + w.waiting() == 0);
    let said: Vec<_> = sum.iter().map(|r| (r.rebuilt, r.behind, r.missing_pieces)).collect();
    let line = format!("{stripes} stripes, frame {nth} of the writing {way:?}: {} missing, {} not on record, {} without a record; each box's (rebuilt, behind, missing) {said:?}", w.missing(), w.unlisted(), w.waiting());
    println!("{line}");
    if w.unlisted() + w.waiting() == 0 { Ok(()) } else { Err(format!("{line}\n{}", w.cut())) }
}

// A rebuild cut short at any frame it writes is finished within a day,
// however many other stripes there are
fn finished_whatever_is_cut(way: Way) {
    let _one = alone();
    let bad: Vec<String> = (0..6).filter_map(|nth| cut_short(nth, way.clone(), 200).err()).collect();
    assert!(bad.is_empty(), "not finished:\n{}", bad.join("\n"));
}
#[test]
fn a_rebuild_is_finished_when_the_box_goes_for_a_moment() {
    finished_whatever_is_cut(Way::Away);
}
#[test]
fn a_rebuild_is_finished_when_the_boxes_mailbox_refuses_a_frame() {
    finished_whatever_is_cut(Way::Refused { wait: 60, spent: "sender", quiet: None });
}
#[test]
fn a_rebuild_is_finished_when_the_worker_refuses_this_box_a_while() {
    finished_whatever_is_cut(Way::Refused { wait: 60, spent: "", quiet: None });
}
#[test]
fn a_rebuild_is_finished_when_an_answer_is_lost() {
    finished_whatever_is_cut(Way::AnswerLost);
}

// Boxes rebuilding onto one box in the same minute, each within its own
// budget (its real one), while members' devices use the share of that box's
// mailbox they may: the Worker takes every frame of them
fn onto_one_box(boxes: usize, members: u32) -> Vec<(u64, usize, Way)> {
    use commonty_storage_net::relay_budget::{RelayBudget, Urgency, BOX};
    let rules = workers_rules_with(0, Arc::default(), members);
    let budgets: Vec<RelayBudget> = (0..boxes).map(|_| RelayBudget::new(BOX)).collect();
    let mut refused = vec![];
    for at in (DAY..DAY + 120).step_by(5) {
        for (from, b) in budgets.iter().enumerate() {
            if b.take(Urgency::Background, at).is_ok() {
                let way = rules(&Frame { at, from, to: 9, op: Op::Put, name: String::new() });
                if way != Way::Through {
                    refused.push((at - DAY, from, way));
                }
            }
        }
    }
    refused
}
#[test]
fn boxes_that_rebuild_onto_one_box_at_once_are_all_let_through() {
    for (boxes, members) in [(1, 0), (3, 0), (1, 3), (2, 3), (3, 3), (4, 0)] {
        let refused = onto_one_box(boxes, members);
        println!("{boxes} box(es), members {}: {} refused, first {:?}", if members > 0 { "busy" } else { "still" }, refused.len(), refused.first());
    }
    assert!(onto_one_box(2, 3).is_empty(), "refused inside a rebuild");
}

fn arbiter() -> Arc<LocalArbiter> {
    Arc::new(LocalArbiter::from_seed([42; 32]))
}

// A piece on a second disk that its box, reached over the relay alone, names
// no more (pulled, the box started again without it) is rebuilt
#[test]
fn a_disk_its_box_names_no_more_is_missed_over_the_relay() {
    use commonty_storage::boxes::PieceStore;
    let _one = alone();
    let w = laid(4, 3, Arc::new(|_| Way::Through), arbiter(), &|_, j| j);
    // a day in which all is well, rounds as often as a box makes them
    // (repair_every): the boxes know each other
    w.days_every(300, 0, 1, |_| false);
    let gone = commonty_storage_core::disks::disk_place(w.boxes[2].repair.my_place(), 1);
    for st in &w.stripes {
        let mut st = st.clone();
        st.holders[2].place = gone;
        for b in &w.boxes[..2] {
            b.space.put(&commonty_storage::stripe::stripe_name(&st.bundle, 2, 1), &st.encode()).unwrap();
        }
        let _ = w.boxes[2].space.delete(&commonty_storage::stripe::stripe_name(&st.bundle, 2, 1));
        w.boxes[2].space.delete(&commonty_storage::stripe::piece_name(&st.bundle, 2, 1, 2)).unwrap();
    }
    let (_, rounds) = w.on(300, commonty_storage_net::wire::now() + 4 * DAY, |w| w.missing() == 0);
    let silent = w.boxes[0].repair.silence(gone, commonty_storage_net::wire::now());
    println!("{rounds} rounds, {} missing, the disk silent for {silent} s", w.missing());
    assert_eq!(w.missing(), 0, "after {rounds} rounds; the disk counts as silent for {silent} s");
}

// One box's mailbox takes nothing of anyone all day: what does not need that
// box is rebuilt as if it were not there, and no frames go on what does
#[test]
fn a_box_that_refuses_all_day_holds_up_no_other_rebuild() {
    let _one = alone();
    let run = |refuses: bool| {
        let w = laid(6, 30, Arc::new(move |f| {
            if refuses && f.to == 2 { Way::Refused { wait: DAY - f.at % DAY, spent: "sender", quiet: None } } else { Way::Through }
        }), arbiter(), &|x, j| if x % 2 == 0 { [0, 1, 5][j] } else { [2, 3, 5][j] });
        w.boxes[5].up.store(false, Ordering::SeqCst);
        w.days(1, |_| false);
        let whole = w.stripes.iter().step_by(2).filter(|st| (0..3).all(|p| w.boxes[..5].iter().any(|b| commonty_storage::repair::good_piece(&b.space, st, p).is_some()))).count();
        let frames: Vec<u64> = w.boxes.iter().map(|b| b.budget.counts().0).collect();
        let log = w.log.lock().unwrap();
        println!("refuses {refuses}: {whole} of 15 that need not box 2, frames {frames:?}, refused {}, receipts read {}", log.iter().filter(|(_, w)| matches!(w, Way::Refused { .. })).count(),
            log.iter().filter(|(f, _)| f.op == Op::Range && f.name.contains("/receipts/")).count());
        whole
    };
    let (free, held) = (run(false), run(true));
    assert!(held >= free, "{held} of the {free} rebuilt with no box refusing");
}

// A box that starts again every three hours counts its frames from nothing,
// the Worker does not: what it began is finished all the same
#[test]
fn a_box_that_starts_again_leaves_no_rebuild_half_done() {
    let _one = alone();
    let mut w = set(4, 80, workers_rules(0, Arc::default()), arbiter(), &|_, j| [0, 1, 3][j], Setting::default());
    w.boxes[3].up.store(false, Ordering::SeqCst);
    let mut most = 0;
    for i in 0..8 {
        let mut n = 0;
        while n < 12 {
            w.listed.replace(w.listed.boxes());
            for b in &w.boxes[..3] {
                b.repair.peers.forget();
                b.repair.round();
            }
            most = most.max(w.waiting());
            commonty_storage_net::wire::skip(ROUND);
            n += 1;
        }
        println!("start {i}: {} missing, {} without a record, {} frames", w.missing(), w.waiting(), w.log.lock().unwrap().len());
        w.restart(0);
        w.restart(1);
        commonty_storage_net::wire::skip(2);
    }
    assert_eq!(most, 0, "sent without a record\n{}", w.cut());
}

// Two boxes rebuild two pieces of one stripe in the same moment: both end up
// on record, and nothing is sent over and over
#[test]
fn two_boxes_that_rebuild_one_stripe_at_once_lose_neither_piece() {
    let _one = alone();
    let cell: Arc<std::sync::OnceLock<std::sync::Weak<World>>> = Arc::default();
    let (inner, once) = (cell.clone(), std::sync::atomic::AtomicBool::new(false));
    let w = Arc::new(set(6, 60, Arc::new(move |f| {
        // the other's whole round while the first box's piece is on its way
        if is_piece(f) && !once.swap(true, Ordering::SeqCst) {
            if let Some(w) = inner.get().and_then(|w| w.upgrade()) {
                w.boxes[1 - f.from].repair.round();
            }
        }
        Way::Through
    }), arbiter(), &|x, j| if x == 0 { [0, 1, 4, 5][j] } else { [0, 1, 2, 3][j] }, Setting { m: 2, ..Setting::default() }));
    assert!(cell.set(Arc::downgrade(&w)).is_ok());
    for i in [4, 5] {
        w.boxes[i].up.store(false, Ordering::SeqCst);
    }
    let (_, rounds) = w.days(1, |_| false);
    let sent: Vec<String> = w.log.lock().unwrap().iter().filter(|(f, _)| is_piece(f)).map(|(f, _)| format!("{}:{:02} box{}->box{} {}", f.at % DAY / 3600, f.at % 3600 / 60, f.from, f.to, &f.name[f.name.len() - 2..])).collect();
    println!("{rounds} rounds, pieces sent: {sent:?}");
    assert_eq!((w.unlisted(), w.waiting()), (0, 0), "(not on record, without a record)");
    assert!(sent.len() <= 2, "sent again: {sent:?}");
}

// The direct way to the boxes goes in the middle of a rebuild, just after its
// piece: over the relay the rest gets through, and with the relay quiet too the
// rebuild is finished once the way is back
fn the_way_goes(quiet: bool) {
    let _one = alone();
    type Then = Box<dyn Fn() + Send + Sync>;
    let then: Arc<std::sync::OnceLock<Then>> = Arc::default();
    let (go, seen) = (then.clone(), AtomicU64::new(0));
    let w = set(5, 40, Arc::new(|_| Way::Through), arbiter(), &|x, j| if x == 0 { [0, 1, 4][j] } else { j }, Setting {
        direct: Some(Arc::new(move |f| {
            if is_piece(f) && seen.fetch_add(1, Ordering::SeqCst) == 0 {
                go.get().unwrap()();
            }
        })), ..Setting::default() });
    let (near, budgets): (_, Vec<_>) = (w.near.clone(), w.boxes.iter().map(|b| b.budget.clone()).collect());
    assert!(then.set(Box::new(move || {
        near.store(false, Ordering::SeqCst);
        let t = commonty_storage_net::wire::now();
        budgets.iter().filter(|_| quiet).for_each(|b| b.heard(Some(&format!("quiet {}", t + 3 * 3600)), t));
    })).is_ok());
    w.boxes[4].up.store(false, Ordering::SeqCst);
    let went = |w: &World| !w.near.load(Ordering::SeqCst);
    let (_, before) = w.days(1, went);
    assert!(went(&w), "no rebuild in {before} rounds");
    println!("quiet {quiet}: the way gone, {} not on record, {} without a record", w.unlisted(), w.waiting());
    w.near.store(true, Ordering::SeqCst);
    let (_, rounds) = w.days(1, |w| w.unlisted() + w.waiting() == 0);
    assert_eq!((w.unlisted(), w.waiting()), (0, 0), "(not on record, without a record), the way back for {rounds} rounds");
    println!("finished after {rounds} rounds with the way back");
}
#[test]
fn a_direct_way_that_goes_inside_a_rebuild_leaves_it_to_the_relay() {
    the_way_goes(false);
}
#[test]
fn a_direct_way_that_goes_with_the_relay_quiet_leaves_nothing_half_done() {
    the_way_goes(true);
}

// Pieces that came without a record, for a rebuild that was done elsewhere
// in the end, do not keep a box from taking others for ever
#[test]
fn pieces_whose_record_never_came_make_room_again() {
    let _one = alone();
    // room for two pieces waiting; no record ever gets to box 3
    let w = set(5, 12, Arc::new(|f| {
        if f.to == 3 && f.op == Op::Put && f.name.contains("/stripes/") { Way::Away } else { Way::Through }
    }), arbiter(), &|_, j| j, Setting { staged: 1500, ..Setting::default() });
    // three pieces of stripes box 3 holds nothing of, as a rebuild sends them
    use commonty_storage::boxes::PieceStore;
    let budget = Arc::new(commonty_storage_net::relay_budget::RelayBudget::new(commonty_storage_net::relay_budget::BOX));
    let to3 = |x: usize| {
        let st = &w.stripes[x];
        let name = commonty_storage::stripe::piece_name(&st.bundle, 2, 1, 2);
        w.send(0, 3, &name, &w.boxes[2].space.get(&name).unwrap(), &budget)
    };
    let mut taken = 0;
    while taken < 12 && to3(taken).is_ok() {
        taken += 1;
        commonty_storage_net::wire::skip(60);
    }
    assert!((1..12).contains(&taken), "{taken} taken");
    let boxes = w.listed.boxes();
    commonty_storage_net::wire::skip(3 * DAY);
    w.listed.replace(boxes);
    w.expire(3);
    let again = to3(taken);
    assert!(again.is_ok(), "{taken} pieces wait three days for a record, and the box still takes no other: {again:?}");
}
