//! How long the others have been silent is known after a restart, without the
//! time this box was itself off
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage_net::relay_budget::BOX;
use commonty_storage_net::wire::now;
use relay_world::{shared, CLOCK};
use std::sync::atomic::Ordering;

const HOUR: u64 = 3600;

// Every piece can be missed for a day, as the stripe can lose one more. The
// boxes that are to rebuild it start anew every twenty hours
#[test]
fn boxes_restarted_every_day_rebuild_what_a_lost_box_had() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut w = shared(6, BOX, &[(6, 2, 2)], &|_, x, j| (x + j) % 6);
    w.midnight();
    w.boxes[5].up.store(false, Ordering::SeqCst);
    assert_eq!(w.lacks(0), 4);
    for _ in 0..4 {
        w.rounds(80);
        (0..5).for_each(|i| w.restart_one(i));
    }
    assert_eq!(w.lacks(0), 0);
}

#[test]
fn a_box_does_not_count_its_own_absence_against_the_others() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut w = shared(6, BOX, &[(6, 2, 2)], &|_, x, j| (x + j) % 6);
    w.midnight();
    w.rounds(1);
    // box 5 is away eight hours, then box 0 too, for two days. Over the relay
    // one that answered is asked again only after five
    w.boxes[5].up.store(false, Ordering::SeqCst);
    w.rounds(32);
    let before = w.boxes[0].repair.silence(w.place(5), now());
    w.boxes[0].up.store(false, Ordering::SeqCst);
    w.rounds(192);
    w.restart_one(0);
    let r = &w.boxes[0].repair;
    r.peers.forget();
    r.round();
    let silent = |i: usize| r.silence(w.place(i), now());
    assert!(before > 2 * HOUR && silent(5) + HOUR > before && silent(5) < before + HOUR, "{before} before, {} after", silent(5));
    assert!((1..5).all(|i| silent(i) < HOUR), "the others were there all along");
}
