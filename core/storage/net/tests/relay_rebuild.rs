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
use commonty_storage_core::disks::disk_place;
use relay_world::{world, CLOCK};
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

// A box that was gone and is heard from is asked again in the next round,
// whatever held its questions back
#[test]
fn a_box_heard_from_counts_as_back_in_the_next_round() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 8);
    w.midnight();
    w.boxes[3].up.store(false, Ordering::SeqCst);
    w.rounds(12);
    let r = &w.boxes[0].repair;
    r.peers.forget();
    r.round();
    assert!(r.silence(w.place(3), now()) >= 600);
    // it is back, and its own round asks the others
    w.boxes[3].up.store(true, Ordering::SeqCst);
    w.boxes[3].repair.round();
    // a minute later, with the relay frames of a new minute
    skip(60);
    r.round();
    // answered in this round: a second or two at most since
    let silent = r.silence(w.place(3), now());
    assert!(silent < 60, "{silent}");
}
