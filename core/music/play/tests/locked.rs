//! Playing while locked (music.md, Threats T19): locked, nothing outside
//! the queue opens; next, previous and seek stay within it; the queue's
//! file keys go when it is cleared, when it plays out while locked, a day
//! after the lock, replaced after unlock, on quit and on lock-out; no unlock is needed after a pause of any length.
mod common;

use common::*;
use commonty_music_core::entry::TrackRef;
use commonty_music_play::{LockedQueue, Refused, Repeat};

const R: u32 = 8000;

fn library() -> (Lib, Vec<TrackRef>) {
    let mut lib = Lib::default();
    let refs = (0..4).map(|i| lib.add(&format!("t{i}"), wav(R, 1, &tone(R, 1, 8000 * 5, 300.0 + 40.0 * f64::from(i), 0.4)))).collect();
    (lib, refs)
}

#[test]
fn locked_nothing_outside_the_queue_opens() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[..2]).unwrap(), 0).unwrap();
    clock.take(800);
    p.lock();

    assert_eq!(p.play_ref(&refs[3]), Err(Refused::NotInQueue), "another track");
    assert_eq!(p.set_shuffle(true), Err(Refused::Locked));
    assert_eq!(p.set_repeat(Repeat::All), Err(Refused::Locked));
    assert_eq!(p.set_original_on_data(true), Err(Refused::Locked));
    // a queue can only be made from the open library; even one made
    // before the lock is refused while locked
    let early = LockedQueue::build(&lib, &refs[2..]).unwrap();
    assert_eq!(p.set_queue(early, 0), Err(Refused::Locked));
    let state = p.snapshot();
    assert_eq!(p.restore(LockedQueue::build(&lib, &state.queue).unwrap(), &state), Err(Refused::Locked));

    for _ in 0..3 {
        p.next().unwrap();
        clock.take(800);
        p.previous().unwrap();
        p.seek(4500).unwrap();
        clock.take(800);
    }
    assert!(lib.opened().iter().all(|f| f == "t0" || f == "t1"), "opened {:?}", lib.opened());
    let now = p.status().track.unwrap();
    assert!(now == refs[0] || now == refs[1]);
}

#[test]
fn locked_next_previous_and_seek_stay_within_the_queue() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[1..3]).unwrap(), 0).unwrap();
    p.lock();
    p.previous().unwrap();
    assert_eq!(p.status().track.as_ref(), Some(&refs[1]), "previous at the start stays at the start");
    p.next().unwrap();
    assert_eq!(p.status().track.as_ref(), Some(&refs[2]));
    p.next().unwrap();
    assert!(!p.status().playing, "past the end it stops, it does not reach outside");
    p.play().unwrap();
    p.seek(60_000).unwrap();
    assert!(p.status().position_ms <= 5000, "seek stays within the track");
    // while the queue lives, a track of it plays
    p.play_ref(&refs[1]).unwrap();
    assert_eq!(p.status().track.as_ref(), Some(&refs[1]), "a track of the queue plays");
    // its last track played out, locked: the queue ends with its keys
    p.play_ref(&refs[2]).unwrap();
    p.seek(60_000).unwrap();
    for _ in 0..50 {
        clock.take(8000);
        if !p.status().playing {
            break;
        }
    }
    assert_eq!(p.play_ref(&refs[1]), Err(Refused::Empty), "played out while locked, the queue is gone");
    assert_eq!(lib.live_keys(), 0);
    assert!(lib.opened().iter().all(|f| f == "t1" || f == "t2"));
}

#[test]
fn keys_go_when_the_queue_is_cleared() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[..3]).unwrap(), 0).unwrap();
    clock.take(400);
    p.lock();
    assert_eq!(lib.live_keys(), 3);
    p.clear();
    assert_eq!(lib.live_keys(), 0);
    assert_eq!(p.play(), Err(Refused::Empty));
}

#[test]
fn keys_go_when_the_queue_plays_out_while_locked() {
    let (lib, refs) = library();
    let played_out = |p: &commonty_music_play::Player, clock: &commonty_music_play::NullClock| {
        for _ in 0..400 {
            clock.take(2000);
            if !p.status().playing {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("five seconds never played out");
    };
    // unlocked, a queue played out stays, to be played again
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[..1]).unwrap(), 0).unwrap();
    played_out(&p, &clock);
    assert_eq!(lib.live_keys(), 1);
    assert!(p.play().is_ok());
    drop(p);
    // locked, nothing of it is kept once it has played out
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[1..2]).unwrap(), 0).unwrap();
    clock.take(400);
    p.lock();
    assert_eq!(lib.live_keys(), 1);
    played_out(&p, &clock);
    assert_eq!(lib.live_keys(), 0, "played out while locked: its keys go");
    assert_eq!(p.play(), Err(Refused::Empty));
}

#[test]
fn a_locked_queue_on_repeat_ends_a_day_after_the_lock_paused_or_playing() {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use std::sync::Arc;
    let (lib, refs) = library();
    for paused in [false, true] {
        let now = Arc::new(AtomicU64::new(1_000));
        let n = now.clone();
        let (p, clock) = player(R, 1);
        p.set_clock(Arc::new(move || n.load(SeqCst)));
        p.set_repeat(Repeat::All).unwrap();
        p.set_queue(LockedQueue::build(&lib, &refs[..2]).unwrap(), 0).unwrap();
        clock.take(400);
        p.lock();
        let alive = p.alive();
        if paused {
            p.pause();
        }
        // a refill while locked takes nothing from the library
        assert_eq!(p.set_queue(LockedQueue::build(&lib, &refs[2..]).unwrap(), 0), Err(Refused::Locked));
        assert_eq!(lib.live_keys(), 2);
        now.store(1_000 + commonty_music_play::LOCKED_MOST_MS - 1, SeqCst);
        clock.take(400);
        assert!(alive.is() && lib.live_keys() == 2, "a moment short of a day it goes on");
        assert_eq!(p.status().playing, !paused);
        now.store(1_000 + commonty_music_play::LOCKED_MOST_MS, SeqCst);
        // what holds the token hears it first, the player at its next touch
        assert!(!alive.is());
        assert!(!p.status().playing);
        assert_eq!(lib.live_keys(), 0, "a day after the lock its keys go");
        assert_eq!(p.play(), Err(Refused::Empty));
    }
    // the clock set back: a minute is a correction and plays on, an hour ends it for good
    for (back, lives) in [(60_000, true), (60 * 60_000, false)] {
        let now = Arc::new(AtomicU64::new(10 * 60 * 60_000));
        let n = now.clone();
        let (p, clock) = player(R, 1);
        p.set_clock(Arc::new(move || n.load(SeqCst)));
        p.set_queue(LockedQueue::build(&lib, &refs[..1]).unwrap(), 0).unwrap();
        p.lock();
        now.fetch_add(30 * 60_000, SeqCst);
        clock.take(400);
        now.fetch_sub(back, SeqCst);
        assert_eq!(p.alive().is(), lives, "{back} ms back");
        now.fetch_add(back, SeqCst);
        assert_eq!(p.alive().is(), lives, "and stays so: {back} ms back");
        assert_eq!(lib.live_keys(), usize::from(lives));
    }
    // unlocked, no day counts: an unlock in between starts no clock
    let now = Arc::new(AtomicU64::new(1_000));
    let n = now.clone();
    let (p, _clock) = player(R, 1);
    p.set_clock(Arc::new(move || n.load(SeqCst)));
    p.set_queue(LockedQueue::build(&lib, &refs[..1]).unwrap(), 0).unwrap();
    p.lock();
    p.unlock(&lib);
    now.store(1_000 + 3 * commonty_music_play::LOCKED_MOST_MS, SeqCst);
    assert!(p.alive().is() && lib.live_keys() == 1);
}

#[test]
fn keys_go_on_lock_out() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 2).unwrap();
    clock.take(400);
    p.lock();
    p.lock_out();
    assert_eq!(lib.live_keys(), 0);
    assert_eq!(p.next(), Err(Refused::Empty));
    assert!(clock.take(400).iter().all(|&s| s == 0.0));
}

#[test]
fn keys_go_on_quit() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    clock.take(400);
    p.lock();
    drop(p);
    assert_eq!(lib.live_keys(), 0);
    // the clock outlives the player, and plays nothing
    assert!(clock.take(400).iter().all(|&s| s == 0.0));
}

#[test]
fn a_new_queue_after_unlock_replaces_the_old_keys() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[..2]).unwrap(), 0).unwrap();
    clock.take(400);
    p.lock();
    p.unlock(&lib);
    p.set_queue(LockedQueue::build(&lib, &refs[2..3]).unwrap(), 0).unwrap();
    assert_eq!(lib.live_keys(), 1, "only the new queue's key");
}

#[test]
fn no_unlock_needed_after_a_long_pause() {
    let (lib, refs) = library();
    let (p, clock) = player(R, 1);
    p.set_queue(LockedQueue::build(&lib, &refs[..2]).unwrap(), 0).unwrap();
    clock.take(8000);
    p.lock();
    p.pause();
    clock.run_ms(6 * 60 * 60 * 1000);
    assert_eq!(p.status().position_ms, 1000);
    p.play().unwrap();
    let got = clock.take(8000);
    assert!(peak(&got) > 0.3, "plays on, locked, after six hours");
    assert_eq!(p.status().position_ms, 2000);
    p.next().unwrap();
    assert!(peak(&clock.take(800)) > 0.3);
}
