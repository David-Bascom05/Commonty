//! Four boxes in four houses that only the Cloudflare relay joins, at a box's
//! real allowance of it (relay_budget::BOX), over days: the boxes' own repair,
//! servers and budget, the process's clock moved on instead of waited for. On
//! 2026-12-23 a box lost there was never rebuilt: a round spent its frames
//! asking for free space and looking after pieces nobody missed
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage::boxes::PieceStore;
use commonty_storage_net::relay_budget::{Urgency, BOOK, BOX, CHECKS};
use commonty_storage_net::wire::{now, skip};
use commonty_storage::repair::{emptied, emptied_name, EMPTIED};
use commonty_storage::stripe::{piece_name, Stripe};
use commonty_storage_core::disks::disk_place;
use commonty_storage_core::durable::Holder;
use relay_world::{mixed, world, World, CLOCK};
use std::sync::atomic::Ordering;

#[test]
fn a_box_lost_behind_the_relay_is_rebuilt_and_pieces_are_looked_after() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    // healthy: looked after, every frame of a check's
    let sum = w.day();
    for (b, r) in w.boxes.iter().zip(&sum) {
        assert_eq!((r.stuck, r.missing_pieces, r.rebuilt, r.no_room, r.behind), (0, 0, 0, 0, 0), "{r:?}");
        let (sent, _) = b.budget.counts();
        println!("a healthy day: {sent} frames");
        assert!(sent as u32 > CHECKS / 2, "{sent}: nothing looked after");
        assert!((sent as u32) < BOX.day - BOOK.day, "{sent}: no frame left for a loss");
    }
    // one goes, for good
    w.boxes[3].up.store(false, Ordering::SeqCst);
    let lost = w.missing();
    assert_eq!(lost, 30);
    let before: Vec<u64> = w.boxes.iter().map(|b| b.budget.counts().0).collect();
    let sum = w.day();
    let rebuilt: Vec<usize> = sum.iter().map(|r| r.rebuilt).collect();
    let frames: Vec<u64> = w.boxes.iter().zip(&before).map(|(b, n)| b.budget.counts().0 - n).collect();
    println!("the day after: {rebuilt:?} of {lost} rebuilt, {frames:?} frames");
    let waiting: usize = w.boxes.iter().map(|b| b.disk.list("incoming/").unwrap().len()).sum();
    assert_eq!(waiting, 0, "pieces sent without their record");
    assert_eq!((rebuilt.iter().sum::<usize>(), w.missing()), (lost, 0), "{sum:?}");
    // nor a frame of the book's
    for b in &w.boxes[..3] {
        assert!((0..BOOK.day).all(|i| b.budget.take(Urgency::Urgent, now() + 60 * u64::from(i / 2)).is_ok()));
        assert!(b.disk.list("").unwrap().iter().all(|n| !n.contains("rebuild/")), "a piece read stays");
    }
}

// A box behind the relay is asked for its disks once a day. A disk pulled
// before this box started is on none of its answers: missed after two of them,
// and before that not, as it may be a new one
#[test]
fn a_disk_pulled_behind_the_relay_is_missed_after_a_day() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(3, 1);
    let r = &w.boxes[0].repair;
    let silent = || r.silence(disk_place(w.place(1), 1), now());
    w.midnight();
    w.rounds(48);
    assert_eq!(silent(), 0, "half a day, one answer");
    w.rounds(96);
    assert!(silent() >= 86_400 - 900, "{}", silent());
    assert_eq!(r.silence(w.place(1), now()), 0);
}

// A box gets an empty disk and answers as before: whoever finds one piece gone
// asks for the rest it is to hold, and so do the others once they get a record
// of what was rebuilt. (stripes, how many of its pieces are lost, in how long)
fn an_empty_disk(stripes: u32, lost: usize, within: u64, start: u64) -> u64 {
    let w = mixed(4, stripes);
    w.midnight();
    skip(start);
    w.listed.replace(w.listed.boxes());
    w.rounds(1);
    for name in w.boxes[3].disk.list("").unwrap() {
        if name.contains("pieces/") || name.contains("stripes/") {
            w.boxes[3].disk.delete(&name).unwrap();
        }
    }
    assert_eq!(w.missing(), lost);
    let before: Vec<u64> = w.boxes.iter().map(|b| b.budget.counts().0).collect();
    let began = now();
    while w.missing() > 0 && now() < began + within {
        w.rounds(1);
    }
    let took = now() - began;
    let frames: Vec<u64> = w.boxes.iter().zip(&before).map(|(b, n)| b.budget.counts().0 - n).collect();
    println!("{lost} pieces of an empty disk, from {:.1} h: {:.2} h, {frames:?} frames, {} left", start as f64 / 3600.0, took as f64 / 3600.0, w.missing());
    assert_eq!(w.missing(), 0, "after {took} s, {frames:?} frames");
    assert_eq!(w.waiting(), (0, 0));
    took
}

#[test]
fn an_empty_disk_behind_the_relay_is_filled_within_hours() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    an_empty_disk(16, 12, 3 * 3600, 8 * 3600);
}

// more than a day's frames may hold: the rest on the next day
#[test]
fn an_empty_disk_of_three_times_as_much_is_filled_too() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    an_empty_disk(48, 36, 26 * 3600, 0);
}

fn frames(w: &World) -> u64 {
    w.boxes.iter().map(|b| b.budget.counts().0).sum()
}

// One piece gone and the rest in place: it is rebuilt, a few others are asked
// for, and that is all
#[test]
fn a_box_that_lost_one_piece_is_not_asked_for_all_of_them() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 48);
    w.midnight();
    w.rounds(1);
    let st = &w.stripes[3];
    let piece = st.holders.iter().find(|h| h.place == w.place(3)).unwrap().piece as u32;
    w.boxes[3].space.delete(&piece_name(&st.bundle, 2, 1, piece)).unwrap();
    // two boxes are told of it as by a record of what a third rebuilt
    let before = frames(&w);
    for b in &w.boxes[..2] {
        b.space.put(&emptied_name(w.place(3)), b"1").unwrap();
    }
    let sum = w.rounds(2);
    let asked = frames(&w) - before;
    println!("{asked} frames, {sum:?}");
    assert!(asked < 80, "{asked}");
    assert!(sum.iter().map(|r| r.rebuilt).sum::<usize>() <= 1 && w.boxes[..2].iter().all(|b| b.space.list(EMPTIED).unwrap().is_empty()));
    // told again and again, it is not begun again that day
    for b in &w.boxes[..2] {
        b.space.put(&emptied_name(w.place(3)), b"1").unwrap();
    }
    let before = frames(&w);
    w.rounds(2);
    assert!(frames(&w) - before < 40, "{}", frames(&w) - before);
}

// A record of what was rebuilt says which box lost a piece: the box it came to
// begins to look, with no find of its own
#[test]
fn a_record_of_a_rebuild_tells_which_box_lost_its_piece() {
    let w = world(4, 1);
    let st = &w.stripes[0];
    let line = |piece, i: usize, gen| Holder { piece, place: w.place(i), gen };
    let with = |holders: Vec<Holder>| { let mut n = st.clone(); n.holders = holders; n.rev += 1; n };
    let told = |n: &Stripe| emptied(st, n).into_iter().collect::<Vec<_>>();
    assert_eq!(told(&with(vec![line(0, 0, 0), line(1, 1, 0), line(2, 3, 1)])), [w.place(2)], "rebuilt elsewhere");
    assert_eq!(told(&with(vec![line(0, 0, 0), line(1, 1, 0), line(2, 2, 1)])), [w.place(2)], "or on its new disk");
    assert_eq!(told(&with(vec![line(0, 0, 0), line(1, 1, 0), line(2, 2, 0), line(2, 3, 1)])), [0u64; 0], "a box away keeps its line");
    assert_eq!(told(&with(vec![line(0, 0, 0), line(1, 1, 0)])), [0u64; 0], "nothing made since");
}

// and it writes that down when the record comes
#[test]
fn the_other_holder_is_told_by_the_rebuilt_pieces_record() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 1);
    w.midnight();
    for name in w.boxes[2].disk.list("").unwrap().iter().filter(|n| n.contains("pieces/") || n.contains("stripes/")) {
        w.boxes[2].disk.delete(name).unwrap();
    }
    for _ in 0..90 {
        w.listed.replace(w.listed.boxes());
        for b in [0, 1] {
            w.boxes[b].repair.peers.forget();
            w.boxes[b].repair.round();
            if w.missing() == 0 {
                assert_eq!(w.boxes[1 - b].space.list(EMPTIED).unwrap(), [emptied_name(w.place(2))]);
                return;
            }
        }
        skip(900);
    }
    panic!("not rebuilt in a day");
}
