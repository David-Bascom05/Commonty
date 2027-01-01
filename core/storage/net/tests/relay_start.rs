//! What a box asks over the Cloudflare relay depends on what changed, not on
//! how often it starts
#[path = "support/relay_frames.rs"]
mod relay_frames;
use commonty_storage::repair::LocalArbiter;
use commonty_storage_net::wire::{now, skip, Op};
use relay_frames::*;
use std::sync::Arc;

// what each of four boxes sends in a day, started again `starts` times, and
// how many of all these frames ask for room or disks
fn a_day(starts: usize) -> (Vec<usize>, usize) {
    let mut w = set(4, 40, Arc::new(|_: &Frame| Way::Through), Arc::new(LocalArbiter::from_seed([42; 32])), &|x, j| (j + x) % 4, Setting::default());
    for i in 0..4 {
        w.keep(i);
    }
    let listed = w.listed.boxes();
    skip(DAY - now() % DAY);
    w.listed.replace(listed);
    for r in 0..95 {
        if starts > 0 && r % (96 / starts) == 0 {
            for i in 0..4 {
                w.restart_kept(i);
            }
        }
        w.on(ROUND, now() + 1, |_| false);
    }
    assert_eq!((w.missing(), w.waiting()), (0, 0));
    let log = w.log.lock().unwrap();
    let sent = (0..4).map(|b| log.iter().filter(|(f, _)| f.from == b).count()).collect();
    (sent, log.iter().filter(|(f, _)| matches!(f.op, Op::Free | Op::Disks)).count())
}

#[test]
fn a_box_started_eight_times_a_day_sends_what_one_left_running_does() {
    let (still, asked) = a_day(0);
    let (started, asked_again) = a_day(8);
    println!("a day: {still:?} left running, {started:?} started eight times; {asked} and {asked_again} for room and disks");
    assert_eq!(asked_again, asked, "asked for its start alone");
    for (a, b) in still.iter().zip(&started) {
        assert!(b.abs_diff(*a) <= 10, "{still:?} left running, {started:?} started eight times");
    }
}
