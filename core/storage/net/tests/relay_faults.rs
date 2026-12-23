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
