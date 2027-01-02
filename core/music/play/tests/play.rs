//! The player on the null output: gapless play with delay and padding cut,
//! the next track opened ahead, the controls, the state another device
//! carries on from, ReplayGain, which copy plays on a metered network
//! (T18), and what the player holds in memory.
mod common;

use common::*;
use commonty_music_play::gain::{self, Gain};
use commonty_music_play::player::{Refused, AHEAD_MS};
use commonty_music_play::{encode_small, LockedQueue, Network, Repeat, State};

const R: u32 = 44_100;

#[test]
fn gapless_cuts_delay_and_padding() {
    let whole = tone(R, 2, 88_200, 440.0, 0.5);
    let split = 57_330 * 2;
    let junk = |frames: usize| vec![12_345i16; frames * 2];
    let file = |lead: usize, body: &[i16], tail: usize| {
        let mut s = junk(lead);
        s.extend_from_slice(body);
        s.extend(junk(tail));
        wav(R, 2, &s)
    };
    let (a, b) = (file(1000, &whole[..split], 700), file(300, &whole[split..], 500));
    let mut lib = Lib::default();
    let mut ta = entry("a", &a);
    (ta.delay, ta.padding) = (1000, 700);
    let mut tb = entry("b", &b);
    (tb.delay, tb.padding) = (300, 500);
    let ra = lib.add_entry(ta, a, None);
    let rb = lib.add_entry(tb, b, None);

    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &[ra, rb]).unwrap(), 0).unwrap();
    let got = clock.take(88_200 + 4410);
    let want = to_f32(&whole);
    let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "the join or the cut is off by {worst}");
    assert!(got[want.len()..].iter().all(|&s| s == 0.0), "silence after the queue");
    assert!(!p.status().playing);
}

#[test]
fn next_track_is_opened_and_decoded_ahead() {
    let mut lib = Lib::default();
    let ra = lib.add("a", wav(R, 2, &tone(R, 2, 4 * 44_100, 440.0, 0.3)));
    let rb = lib.add("b", wav(R, 2, &tone(R, 2, 4 * 44_100, 660.0, 0.3)));
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &[ra, rb]).unwrap(), 0).unwrap();
    clock.take(3 * 44_100 + 22_050);
    assert_eq!(p.status().at, 0, "still on the first track");
    eventually("the next track's first second decoded before the current ends", || p.status().next_ready_ms.is_some_and(|ms| ms >= 1000));
    assert_eq!(lib.opened(), ["a", "b"]);
    clock.take(22_050 + 100);
    assert_eq!(p.status().at, 1);
}

#[test]
fn next_plays_what_was_opened_while_the_song_before_played() {
    let mut lib = Lib::default();
    let refs: Vec<_> = ["a", "b", "c"].iter().map(|n| lib.add(n, wav(R, 2, &tone(R, 2, 30 * 44_100, 440.0, 0.3)))).collect();
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    // each is open long before the one that plays ends, and is not opened again by the press
    for (at, all) in [(0, vec!["a", "b"]), (1, vec!["a", "b", "c"]), (2, vec!["a", "b", "c"])] {
        clock.take(441);
        assert_eq!(p.status().at, at);
        if at < 2 {
            eventually("the next song is ready", || { clock.take(1); p.status().next_ready_ms.is_some_and(|ms| ms >= 1000) });
        }
        assert_eq!(lib.opened(), all);
        p.next().unwrap();
    }
}

// the next song opened ahead could not be read then: it is opened again when it is its turn
#[test]
fn a_next_song_that_failed_ahead_of_its_turn_is_tried_again() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    struct Away(Arc<AtomicUsize>, Arc<Slow>);
    impl commonty_music_play::FileHandle for Away {
        fn open(&self) -> std::io::Result<Arc<dyn commonty_music_play::RangeSource>> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 { Err(std::io::Error::other("away")) } else { Ok(self.1.clone()) }
        }
    }
    struct Two(Arc<Slow>, Arc<AtomicUsize>);
    impl commonty_music_play::Library for Two {
        fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<commonty_music_play::Item, commonty_music_play::Error> {
            let original: Arc<dyn commonty_music_play::FileHandle> = if r.id == "b" { Arc::new(Away(self.1.clone(), self.0.clone())) } else { Arc::new(SlowFile(self.0.clone())) };
            Ok(commonty_music_play::Item { track_ref: r.clone(), track: entry(&r.id, &self.0.bytes), original, small: None })
        }
    }
    let gate = Arc::new(Gate { open: std::sync::Mutex::new(true), cv: Default::default(), reading: Default::default() });
    let opens = Arc::new(AtomicUsize::new(0));
    let lib = Two(Arc::new(Slow { bytes: wav(R, 2, &tone(R, 2, 30 * 44_100, 440.0, 0.3)), gate }), opens.clone());
    let refs = ["a", "b"].map(|id| commonty_music_core::entry::TrackRef::new("me", id));
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    eventually("the next song is tried", || { clock.take(1); opens.load(Ordering::SeqCst) == 1 });
    std::thread::sleep(std::time::Duration::from_millis(50));
    p.next().unwrap();
    assert!(clock.take(4410).iter().any(|s| *s != 0.0), "it sounds");
    assert_eq!((p.status().at, p.status().last_error), (1, None));
}

#[test]
fn songs_added_play_after_the_last_and_only_in_the_queue_they_are_for() {
    let mut lib = Lib::default();
    let refs: Vec<_> = ["a", "b", "c"].iter().map(|n| lib.add(n, wav(8000, 1, &tone(8000, 1, 8000, 440.0, 0.3)))).collect();
    let (p, clock) = player(8000, 1);
    let queue = |i: usize| LockedQueue::build(&lib, &refs[i..=i]).unwrap();
    p.set_queue(queue(0), 0).unwrap();
    let of = p.alive();
    clock.run_ms(500);
    assert!(p.add(&of, queue(1)).unwrap());
    clock.run_ms(1000);
    assert_eq!((p.status().at, p.status().playing), (1, true), "on into the one added");
    // played out before more came: it goes on
    clock.run_ms(2000);
    assert!(!p.status().playing);
    assert!(p.add(&of, queue(2)).unwrap());
    clock.run_ms(300);
    assert_eq!((p.status().at, p.status().playing, p.snapshot().queue.len()), (2, true, 3));
    // paused, it stays so; and what comes for a queue put away is not in the new one
    p.pause();
    assert!(p.add(&of, queue(0)).unwrap());
    assert!(!p.status().playing);
    p.set_queue(queue(1), 0).unwrap();
    assert!(!p.add(&of, queue(2)).unwrap());
    assert_eq!(p.snapshot().queue.len(), 1);
    // a list repeated goes through what was added before it begins again
    p.set_repeat(Repeat::All).unwrap();
    clock.run_ms(900);
    assert!(p.add(&p.alive(), queue(2)).unwrap());
    clock.run_ms(500);
    assert_eq!(p.status().at, 1);
}

#[test]
fn the_queue_is_changed_by_hand_while_it_plays() {
    let mut lib = Lib::default();
    let names = ["a", "b", "c", "d", "x", "y"];
    let refs: Vec<_> = names.iter().map(|n| lib.add(n, wav(8000, 1, &tone(8000, 1, 8000, 440.0, 0.3)))).collect();
    let (p, clock) = player(8000, 1);
    let queue = |some: &[usize]| LockedQueue::build(&lib, &some.iter().map(|&i| refs[i].clone()).collect::<Vec<_>>()).unwrap();
    // the songs as they will play, and the one that does
    let now = || {
        let s = p.snapshot();
        let name = |i: usize| names[refs.iter().position(|r| *r == s.queue[i]).unwrap()];
        (s.order.iter().map(|&i| name(i)).collect::<String>(), s.order.get(s.at).map(|&i| name(i)).unwrap_or("-"))
    };
    assert_eq!(p.insert(queue(&[4]), true), Err(Refused::Empty));
    p.set_queue(queue(&[0, 1, 2, 3]), 1).unwrap();
    clock.run_ms(100);
    let at = p.status().position_ms;
    p.insert(queue(&[4]), true).unwrap();
    p.insert(queue(&[5, 0]), false).unwrap();
    assert_eq!(now(), ("abxcdya".into(), "b"));
    assert!(p.status().position_ms >= at && p.status().playing, "what plays goes on");
    // the second of a song that stands twice, and one already gone
    p.take_out(6, &refs[0]).unwrap();
    p.take_out(5, &refs[5]).unwrap();
    p.take_out(5, &refs[5]).unwrap();
    assert_eq!(now(), ("abxcd".into(), "b"));
    p.move_to(4, 0, &refs[3]).unwrap();
    assert_eq!(now(), ("dabxc".into(), "b"));
    p.move_to(0, 9, &refs[3]).unwrap();
    p.move_to(1, 3, &refs[1]).unwrap();
    assert_eq!(now(), ("axcbd".into(), "b"));
    p.move_to(3, 1, &refs[1]).unwrap();
    // shuffled and back, the order made by hand stands
    p.set_shuffle(true).unwrap();
    assert_eq!(now().1, "b");
    p.insert(queue(&[5]), true).unwrap();
    assert!(now().0.starts_with("by"));
    p.set_shuffle(false).unwrap();
    assert_eq!(now(), ("abyxcd".into(), "b"));
    assert!(!p.status().by_hand);
    // it plays in that order, through what was opened ahead before the change
    clock.run_ms(700);
    eventually("the next song opened ahead", || { clock.run_ms(1); p.status().next_ready_ms.is_some() });
    p.move_to(3, 2, &refs[4]).unwrap();
    clock.run_ms(400);
    assert_eq!(now(), ("abxycd".into(), "x"));
    assert!(p.status().by_hand);
    // the one that plays taken out: the next, playing as it was
    p.take_out(2, &refs[4]).unwrap();
    assert_eq!((now(), p.status().playing), (("abycd".into(), "y"), true));
    p.pause();
    p.take_out(2, &refs[5]).unwrap();
    assert_eq!((now(), p.status().playing), (("abcd".into(), "c"), false));
    p.play().unwrap();
    // the first of two alike pressed is the first, the second the second
    p.insert(queue(&[0]), false).unwrap();
    p.play_item(4).unwrap();
    assert_eq!(p.status().at, 4);
    // taken out at the end it stops; one more goes on
    p.take_out(4, &refs[0]).unwrap();
    assert_eq!((now(), p.status().playing), (("abcd".into(), "d"), false));
    p.insert(queue(&[4]), true).unwrap();
    clock.run_ms(100);
    assert_eq!((now(), p.status().playing), (("abcdx".into(), "x"), true));
    // paused at the last song is not played out: nothing starts by itself
    p.pause();
    p.insert(queue(&[5]), false).unwrap();
    assert_eq!((now(), p.status().playing), (("abcdxy".into(), "x"), false));
    // the last one goes, and with it the queue
    p.set_queue(queue(&[0]), 0).unwrap();
    p.take_out(0, &refs[0]).unwrap();
    assert!(p.snapshot().queue.is_empty() && !p.status().playing);
    // locked, nothing goes in or out
    p.set_queue(queue(&[0, 1]), 0).unwrap();
    p.lock();
    assert_eq!(p.insert(queue(&[4]), true), Err(Refused::Locked));
    assert_eq!(p.take_out(1, &refs[1]), Err(Refused::Locked));
    assert_eq!(p.move_to(1, 0, &refs[1]), Err(Refused::Locked));
}

#[test]
fn a_wait_for_sound_is_told_once_per_press_and_jump() {
    let mut lib = Lib::default();
    let refs: Vec<_> = ["a", "b"].iter().map(|n| lib.add(n, wav(8000, 1, &tone(8000, 1, 80_000, 440.0, 0.3)))).collect();
    let (p, clock) = player(8000, 1);
    let queue = || LockedQueue::build(&lib, &refs).unwrap();
    let told = || p.heard().iter().map(|h| h.jump).collect::<Vec<_>>();
    // what was asked before the queue was ready is in it
    let since = std::time::Instant::now() - std::time::Duration::from_millis(700);
    p.set_queue_since(queue(), 0, since).unwrap();
    assert!(p.heard().is_empty(), "no sound yet");
    clock.take(800);
    let first = p.heard();
    assert!(first.len() == 1 && !first[0].jump && first[0].ms >= 700, "{first:?}");
    clock.take(800);
    assert!(p.heard().is_empty(), "each once");
    p.seek(5000).unwrap();
    clock.take(800);
    assert_eq!(told(), [true]);
    p.next().unwrap();
    clock.take(800);
    assert_eq!(told(), [false]);
    // begun where it was left: one press
    p.set_queue(queue(), 0).unwrap();
    p.seek(5000).unwrap();
    clock.take(800);
    assert_eq!(told(), [false]);
    // the next song by itself, a jump while paused and one stopped waiting for are no waits
    p.seek(9950).unwrap();
    clock.take(1600);
    assert_eq!((told(), p.status().at), (vec![true], 1));
    p.pause();
    p.seek(1000).unwrap();
    p.play().unwrap();
    clock.take(800);
    p.seek(2000).unwrap();
    p.pause();
    p.play().unwrap();
    clock.take(800);
    assert!(p.heard().is_empty());
}

#[test]
fn controls() {
    let r = 8000;
    let secs = |s: usize| s * 8000;
    let mut lib = Lib::default();
    let src: Vec<Vec<i16>> = (0..3).map(|i| tone(r, 1, secs(10), 200.0 + 100.0 * f64::from(i), 0.4)).collect();
    let refs: Vec<_> = src.iter().enumerate().map(|(i, s)| lib.add(&format!("t{i}"), wav(r, 1, s))).collect();
    let (p, clock) = player(r, 1);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();

    clock.take(secs(1));
    p.next().unwrap();
    assert_eq!((p.status().at, p.status().position_ms), (1, 0));
    clock.take(secs(4));
    assert_eq!(p.status().position_ms, 4000);
    p.previous().unwrap();
    assert_eq!((p.status().at, p.status().position_ms), (1, 0), "past 3 s, previous restarts");
    clock.take(secs(1));
    p.previous().unwrap();
    assert_eq!(p.status().at, 0, "within 3 s, previous goes back");
    p.previous().unwrap();
    assert_eq!((p.status().at, p.status().position_ms), (0, 0), "the first track restarts");

    p.seek(5000).unwrap();
    let got = clock.take(secs(1));
    assert_eq!(got, to_f32(&src[0][secs(5)..secs(6)]), "seek lands on the exact frame");
    assert_eq!(p.status().position_ms, 6000);

    p.pause();
    assert!(clock.take(secs(1)).iter().all(|&s| s == 0.0));
    assert_eq!(p.status().position_ms, 6000);
    p.play().unwrap();

    p.set_repeat(Repeat::All).unwrap();
    p.play_ref(&refs[2]).unwrap();
    p.seek(9900).unwrap();
    clock.take(secs(1) / 2);
    assert_eq!(p.status().at, 0, "repeat all wraps to the first");
    p.set_repeat(Repeat::One).unwrap();
    p.seek(9900).unwrap();
    clock.take(secs(1) / 2);
    assert_eq!(p.status().at, 0, "repeat one plays the same again");
    assert!(p.status().position_ms < 1000);
    p.set_repeat(Repeat::Off).unwrap();
    p.play_ref(&refs[2]).unwrap();
    p.seek(9900).unwrap();
    clock.take(secs(1) / 2);
    assert!(!p.status().playing, "the queue ends");
    p.next().unwrap();
    assert!(!p.status().playing);

    p.play_ref(&refs[1]).unwrap();
    p.set_shuffle(true).unwrap();
    let s = p.snapshot();
    assert_eq!(s.order[s.at], 1, "the current track stays current");
    let mut sorted = s.order.clone();
    sorted.sort();
    assert_eq!(sorted, [0, 1, 2]);
    p.set_shuffle(false).unwrap();
    let s = p.snapshot();
    assert_eq!((s.order.as_slice(), s.at), ([0, 1, 2].as_slice(), 1));
}

#[test]
fn another_device_carries_on() {
    let r = 8000;
    let mut lib = Lib::default();
    let src: Vec<Vec<i16>> = (0..3).map(|i| tone(r, 1, 8000 * 6, 300.0 + 50.0 * f64::from(i), 0.4)).collect();
    let refs: Vec<_> = src.iter().enumerate().map(|(i, s)| lib.add(&format!("t{i}"), wav(r, 1, s))).collect();
    let (p, clock) = player(r, 1);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 1).unwrap();
    p.set_shuffle(true).unwrap();
    p.set_repeat(Repeat::All).unwrap();
    clock.take(8000 * 2);
    let state = p.snapshot();
    assert_eq!(state.position_ms, 2000);
    let sent: State = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();

    let (q, clock2) = player(r, 1);
    q.restore(LockedQueue::build(&lib, &sent.queue).unwrap(), &sent).unwrap();
    assert_eq!(q.snapshot(), state);
    assert_eq!(clock2.take(8000), to_f32(&src[1][8000 * 2..8000 * 3]), "the other device plays on from the same place");

    let mut wrong = sent.clone();
    wrong.order = vec![0, 0, 1];
    assert!(q.restore(LockedQueue::build(&lib, &sent.queue).unwrap(), &wrong).is_err());
}

#[test]
fn replaygain_by_track_and_album_without_clipping() {
    let mut t = commonty_music_core::tags::Tags { rg_track_gain: Some(-600), rg_album_gain: Some(-300), ..Default::default() };
    assert!((gain::factor(Gain::Track, &t) - 0.501).abs() < 0.001);
    assert!((gain::factor(Gain::Album, &t) - 0.708).abs() < 0.001);
    assert_eq!(gain::factor(Gain::Off, &t), 1.0);
    t.rg_album_gain = None;
    assert!((gain::factor(Gain::Album, &t) - 0.501).abs() < 0.001, "album falls back to track");
    // +6 dB on a peak of 0.9 would clip: held to 1 / 0.9
    let loud = commonty_music_core::tags::Tags { rg_track_gain: Some(600), rg_track_peak: Some(900_000), ..Default::default() };
    assert!((gain::factor(Gain::Track, &loud) - 1.0 / 0.9).abs() < 1e-4);

    let mut lib = Lib::default();
    let bytes = wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.5));
    let mut e = entry("a", &bytes);
    e.read.rg_track_gain = Some(-600);
    let ra = lib.add_entry(e, bytes, None);
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &[ra]).unwrap(), 0).unwrap();
    let got = clock.take(22_050);
    assert!((peak(&got) - 0.5 * 0.501).abs() < 0.003, "peak {}", peak(&got));
}

// Songs whose files do not say how loud they are, one ten times as strong as the other, are heard alike
#[test]
fn songs_without_tags_are_measured_and_come_out_alike() {
    use commonty_music_play::loudness::{measure, Meter};
    // the standard's own check: 997 Hz in both channels at -23 dB of full scale is -23 LUFS, at every rate
    for rate in [44_100, 48_000, 96_000] {
        let level = 10f32.powf(-23.0 / 20.0);
        let mut m = Meter::new(rate, 2);
        for i in 0..rate * 5 { let s = level * (f64::from(i) * 997.0 * std::f64::consts::TAU / f64::from(rate)).sin() as f32; m.add(&[s, s]); }
        let before = m.loudness().unwrap();
        assert!((before + 23.0).abs() < 0.1, "{rate}: {before}");
        // silence after it does not make it a quiet song
        m.add(&vec![0.0; rate as usize * 20]);
        assert!((m.loudness().unwrap() - before).abs() < 0.3);
    }
    assert!(Meter::new(R, 2).loud().is_none(), "nothing to go by");

    let heard = |strength: f64| {
        let bytes = wav(R, 2, &tone(R, 2, 88_200, 440.0, strength));
        let mut e = entry("a", &bytes);
        assert!(e.read.rg_track_gain.is_none());
        e.loud = measure(&e, std::sync::Arc::new(bytes.clone())).unwrap();
        let mut lib = Lib::default();
        let r = lib.add_entry(e, bytes, None);
        let (p, clock) = player(R, 2);
        p.set_queue(LockedQueue::build(&lib, &[r]).unwrap(), 0).unwrap();
        peak(&clock.take(22_050))
    };
    let (quiet, loud) = (heard(0.06), heard(0.6));
    assert!((quiet / loud - 1.0).abs() < 0.02, "{quiet} and {loud}");

    // what the file says goes before what was measured
    let mut e = entry("a", &wav(R, 2, &tone(R, 2, 4410, 440.0, 0.5)));
    e.loud = Some(commonty_music_core::entry::Loud { gain: -100, peak: 1 });
    assert_eq!(e.level().rg_track_gain, Some(-100));
    e.read.rg_track_gain = Some(-600);
    assert_eq!((e.level().rg_track_gain, e.level().rg_track_peak), (Some(-600), None));
}

#[test]
fn metered_network_plays_the_small_copy_unless_asked_t18() {
    let original = wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.4));
    let t = entry("a", &original);
    let mut small = Vec::new();
    encode_small(&t, std::sync::Arc::new(original.clone()), &mut small).unwrap();
    let mut lib = Lib::default();
    let ra = lib.add_entry(t, original.clone(), Some(small));
    let rb = lib.add("b", wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.4)));
    let (p, clock) = player(48_000, 2);
    let play = |r: &commonty_music_core::entry::TrackRef| {
        p.set_queue(LockedQueue::build(&lib, std::slice::from_ref(r)).unwrap(), 0).unwrap();
        let got = clock.take(4800);
        assert!(peak(&got) > 0.1, "it plays");
    };

    play(&ra);
    p.set_network(Network { metered: true });
    play(&ra);
    p.set_original_on_data(true).unwrap();
    play(&ra);
    p.set_original_on_data(false).unwrap();
    play(&rb);
    assert_eq!(lib.opened(), ["a", "a.small", "a", "b"], "Wi-Fi: original; data: small copy; data with the toggle: original; no small copy: original");
}

#[test]
fn what_is_held_in_memory_is_bounded() {
    let mut lib = Lib::default();
    let ra = lib.add("a", wav(R, 2, &tone(R, 2, 30 * 44_100, 440.0, 0.3)));
    let rb = lib.add("b", wav(R, 2, &tone(R, 2, 30 * 44_100, 440.0, 0.3)));
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &[ra, rb]).unwrap(), 0).unwrap();
    clock.take(441);
    // the next track is made ready once this one has enough and plays on;
    // looked at once both decoders have stopped at a full buffer
    eventually("the decoder fills its buffer", || p.status().buffered_ms >= AHEAD_MS / 2 + 500);
    clock.take(441);
    let held = std::cell::Cell::new(0);
    eventually("the decoders fill their buffers", || {
        let before = held.replace(p.status().buffered_ms);
        std::thread::sleep(std::time::Duration::from_millis(100));
        held.get() > 2 * AHEAD_MS - 300 && held.get() == before
    });
    let held = held.get();
    assert!(held <= 2 * AHEAD_MS, "{held} ms decoded ahead, no more than {} may be", 2 * AHEAD_MS);
}

/// A file whose reads wait until the test lets them go: a decoder stuck in
/// a slow read of the store.
struct Gate {
    open: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
    reading: std::sync::atomic::AtomicBool,
}

struct Slow {
    bytes: Vec<u8>,
    gate: std::sync::Arc<Gate>,
}

impl commonty_music_play::RangeSource for Slow {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.gate.reading.store(true, std::sync::atomic::Ordering::Release);
        let mut open = self.gate.open.lock().unwrap();
        while !*open {
            open = self.gate.cv.wait(open).unwrap();
        }
        self.bytes.read_at(at, buf)
    }
}

struct SlowFile(std::sync::Arc<Slow>);

impl commonty_music_play::FileHandle for SlowFile {
    fn open(&self) -> std::io::Result<std::sync::Arc<dyn commonty_music_play::RangeSource>> {
        Ok(self.0.clone())
    }
}

struct SlowLib(std::sync::Arc<Slow>);

impl commonty_music_play::Library for SlowLib {
    fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<commonty_music_play::Item, commonty_music_play::Error> {
        Ok(commonty_music_play::Item {
            track_ref: r.clone(),
            track: entry(&r.id, &self.0.bytes),
            original: std::sync::Arc::new(SlowFile(self.0.clone())),
            small: None,
        })
    }
}

#[test]
fn a_busy_decoder_never_holds_up_the_controls() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let gate = Arc::new(Gate { open: std::sync::Mutex::new(false), cv: Default::default(), reading: AtomicBool::new(false) });
    let slow = Arc::new(Slow { bytes: wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.3)), gate: gate.clone() });
    let lib = SlowLib(slow);
    let r = commonty_music_core::entry::TrackRef::new("me", "slow");
    let (p, _clock) = player(R, 2);
    let p = Arc::new(p);
    p.set_queue(LockedQueue::build(&lib, std::slice::from_ref(&r)).unwrap(), 0).unwrap();

    // dropping the stream waits for its decoder, stuck in the read: one that
    // has not begun to read yet ends at once, and then nothing is waited for
    eventually("the decoder reads", || gate.reading.load(Ordering::Acquire));
    let cleared = Arc::new(AtomicBool::new(false));
    let clearing = {
        let (p, cleared) = (p.clone(), cleared.clone());
        std::thread::spawn(move || {
            p.clear();
            cleared.store(true, Ordering::Release);
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(100));

    // meanwhile every other control answers
    let (tx, rx) = std::sync::mpsc::channel();
    let q = p.clone();
    std::thread::spawn(move || {
        let _ = q.status();
        q.pause();
        q.set_network(Network { metered: true });
        let _ = q.snapshot();
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok(), "a control waited on the busy decoder");
    assert!(!cleared.load(Ordering::Acquire), "the clear is still waiting for the decoder, as it should");

    *gate.open.lock().unwrap() = true;
    gate.cv.notify_all();
    clearing.join().unwrap();
    assert!(cleared.load(Ordering::Acquire));
    assert!(p.status().track.is_none());
}

#[test]
fn volume_goes_there_without_a_click_and_stays() {
    let whole = to_f32(&tone(R, 2, 88_200, 440.0, 0.5));
    let mut lib = Lib::default();
    let file = wav(R, 2, &tone(R, 2, 88_200, 440.0, 0.5));
    let a = lib.add_entry(entry("a", &file), file, None);
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, std::slice::from_ref(&a)).unwrap(), 0).unwrap();
    assert_eq!(clock.take(4410), whole[..8820], "full volume leaves the samples as they are");
    p.set_volume(0.25);
    let got = clock.take(8820);
    let want = &whole[8820..];
    // each frame's part of the sample moves by no more than the ramp's step
    let parts: Vec<f32> = got.iter().zip(want).filter(|(_, w)| w.abs() > 0.1).map(|(g, w)| g / w).collect();
    assert!(parts.windows(2).all(|w| w[1] <= w[0] + 1e-4 && w[0] - w[1] < 0.05), "a step is heard");
    assert!(got[8820..].iter().zip(&want[8820..]).all(|(g, w)| (g - w * 0.25).abs() < 1e-4));
    // the next queue is as loud; none at all is silence
    p.set_volume(0.0);
    p.pause();
    p.set_volume(0.0);
    p.set_queue(LockedQueue::build(&lib, &[a]).unwrap(), 0).unwrap();
    assert!(clock.take(4410).iter().all(|s| *s == 0.0));
    p.set_volume(f32::NAN);
    clock.take(4410);
    assert_ne!(clock.take(441)[200], 0.0);
}

/// A file on a network that can be away, or a server that has lost it.
struct Web {
    bytes: Vec<u8>,
    away: std::sync::atomic::AtomicBool,
    /// the network goes at this byte: none from here on is answered; 0 is never
    until: std::sync::atomic::AtomicU64,
    lost: std::sync::atomic::AtomicBool,
    asked_away: std::sync::atomic::AtomicUsize,
}

impl commonty_music_play::RangeSource for Web {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    fn far(&self) -> bool {
        true
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::sync::atomic::Ordering::SeqCst;
        if self.lost.load(SeqCst) {
            return Err(std::io::Error::other("not there"));
        }
        let until = Some(self.until.load(SeqCst)).filter(|u| *u > 0).unwrap_or(u64::MAX);
        if self.away.load(SeqCst) || at >= until {
            self.asked_away.fetch_add(1, SeqCst);
            return Err(std::io::ErrorKind::NotConnected.into());
        }
        // small parts, as from a server: most of the song is still to come
        let n = buf.len().min(4096).min((until - at).try_into().unwrap_or(usize::MAX));
        self.bytes.read_at(at, &mut buf[..n])
    }
}

struct WebLib(Vec<std::sync::Arc<Web>>);

struct WebFile(std::sync::Arc<Web>);

impl commonty_music_play::FileHandle for WebFile {
    fn open(&self) -> std::io::Result<std::sync::Arc<dyn commonty_music_play::RangeSource>> {
        Ok(self.0.clone())
    }
}

impl commonty_music_play::Library for WebLib {
    fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<commonty_music_play::Item, commonty_music_play::Error> {
        let w = self.0[r.id.parse::<usize>().unwrap()].clone();
        Ok(commonty_music_play::Item { track_ref: r.clone(), track: entry(&r.id, &w.bytes), original: std::sync::Arc::new(WebFile(w)), small: None })
    }
}

fn web(songs: &[&[i16]]) -> (WebLib, Vec<commonty_music_core::entry::TrackRef>) {
    let lib = WebLib(songs.iter().map(|s| std::sync::Arc::new(Web { bytes: wav(R, 2, s), away: Default::default(), until: Default::default(), lost: Default::default(), asked_away: Default::default() })).collect());
    let refs = (0..songs.len()).map(|i| commonty_music_core::entry::TrackRef::new("web", &i.to_string())).collect();
    (lib, refs)
}

#[test]
fn a_network_that_goes_in_the_middle_of_a_song_costs_silence_and_nothing_of_it() {
    use std::sync::atomic::Ordering::SeqCst;
    let whole = tone(R, 2, 20 * 44_100, 440.0, 0.5);
    let (lib, refs) = web(&[&whole, &whole]);
    let (p, clock) = player(R, 2);
    // two and a half seconds in: a place in the song, as what the player has
    // ahead by any moment is a matter of how fast it reads
    lib.0[0].until.store(44 + 4 * 110_250, SeqCst);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    let mut got = clock.take(2 * 44_100);
    eventually("a read met the network away", || lib.0[0].asked_away.load(SeqCst) > 1);
    // back by itself while the player waits for the sound: nobody presses anything
    let back = lib.0.to_vec();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(600));
        back.iter().for_each(|w| w.until.store(0, SeqCst));
    });
    got.extend(clock.take(18 * 44_100));
    t.join().unwrap();
    let worst = to_f32(&whole).iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "a part of the song is missing or came twice: {worst}");
    let s = p.status();
    assert!(s.last_error.is_none() && s.playing, "{:?}", s.last_error);
}

#[test]
fn a_song_is_let_go_of_at_once_while_the_network_is_away_and_one_its_server_lost_is_passed_over() {
    use std::sync::atomic::Ordering::SeqCst;
    let whole = tone(R, 2, 20 * 44_100, 440.0, 0.5);
    let (lib, refs) = web(&[&whole, &whole]);
    let (p, clock) = player(R, 2);
    lib.0[0].away.store(true, SeqCst);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    eventually("it waits", || lib.0[0].asked_away.load(SeqCst) > 1);
    let t = std::time::Instant::now();
    p.next().unwrap();
    assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
    assert!(clock.take(4410).iter().any(|s| *s != 0.0));
    assert_eq!(p.status().at, 1);
    // no network's fault: said, and gone past, as ever
    lib.0[0].away.store(false, SeqCst);
    lib.0[0].lost.store(true, SeqCst);
    p.play_item(0).unwrap();
    clock.take(4410);
    let s = p.status();
    assert_eq!(s.at, 1);
    assert!(s.last_error.is_some());
}

/// A song of `ms` at one steady height, so that what is heard says which song it is.
fn steady(lib: &mut Lib, id: &str, ms: usize, height: i16, album: Option<(&str, u16)>) -> commonty_music_core::entry::TrackRef {
    let bytes = wav(R, 1, &vec![height; ms * 441 / 10]);
    let mut t = entry(id, &bytes);
    t.length_ms = Some(ms as u64);
    if let Some((name, n)) = album {
        t.edited.album = Some(name.into());
        t.edited.track = Some(n);
    }
    lib.add_entry(t, bytes, None)
}

#[test]
fn one_song_fades_into_the_next_and_an_album_in_its_order_does_not() {
    let mut lib = Lib::default();
    let a = steady(&mut lib, "a", 12_000, 8192, None);
    let b = steady(&mut lib, "b", 12_000, 16_384, None);
    let (p, clock) = player(R, 1);
    p.set_fade(2000);
    p.set_queue(LockedQueue::build(&lib, &[a, b]).unwrap(), 0).unwrap();
    let sec = R as usize;
    let got = clock.take(10 * sec);
    eventually("the next song is ready", || { p.status().next_ready_ms.is_some_and(|m| m > 500) });
    assert!(got.iter().all(|s| (s - 0.25).abs() < 1e-4), "ten seconds of the first alone");
    let fade = clock.take(2 * sec);
    let half = std::f32::consts::FRAC_1_SQRT_2 * 0.75;
    assert!((fade[0] - 0.25).abs() < 0.01 && (fade[sec] - half).abs() < 0.01 && (fade[2 * sec - 1] - 0.5).abs() < 0.01, "{} {} {}", fade[0], fade[sec], fade[2 * sec - 1]);
    assert_eq!((p.status().at, p.status().position_ms), (1, 2000), "the second is what plays, from where it came in");
    assert!(clock.take(10 * sec).iter().all(|s| (s - 0.5).abs() < 1e-4));
    assert!(!{ clock.take(10); p.status().playing }, "both to their ends, and the end");

    let (c, d) = (steady(&mut lib, "c", 9000, 8192, Some(("One", 1))), steady(&mut lib, "d", 9000, 16_384, Some(("One", 2))));
    p.set_queue(LockedQueue::build(&lib, &[c.clone(), d.clone()]).unwrap(), 0).unwrap();
    let got = clock.take(18 * sec);
    assert!(got[..9 * sec].iter().all(|s| (s - 0.25).abs() < 1e-4) && got[9 * sec..].iter().all(|s| (s - 0.5).abs() < 1e-4), "gapless, and no fade");
    // the same two the other way round are no album in its order
    p.set_queue(LockedQueue::build(&lib, &[d, c]).unwrap(), 0).unwrap();
    clock.take(8 * sec);
    assert_eq!(p.status().at, 1);
}

#[test]
fn a_press_in_a_fade_goes_on_from_the_song_that_comes() {
    let mut lib = Lib::default();
    let refs = ["a", "b", "c"].map(|n| steady(&mut lib, n, 12_000, 8192, None));
    let (p, clock) = player(R, 1);
    p.set_fade(3000);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    clock.take(10 * R as usize);
    assert_eq!(p.status().at, 1);
    p.next().unwrap();
    assert_eq!(p.status().at, 2);
    assert!(clock.take(R as usize).iter().all(|s| (s - 0.25).abs() < 1e-4), "nothing of the songs before is left");
    p.clear();
    assert_eq!(lib.live_keys(), 0);
}

#[test]
fn the_sleep_timer_stops_after_minutes_the_song_or_the_album() {
    use commonty_music_play::Sleep;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    let mut lib = Lib::default();
    let refs = [steady(&mut lib, "a", 3000, 8192, Some(("One", 1))), steady(&mut lib, "b", 3000, 8192, Some(("One", 2))), steady(&mut lib, "c", 30_000, 8192, Some(("Two", 1)))];
    let (p, clock) = player(R, 1);
    let time = Arc::new(AtomicU64::new(1000));
    let t = time.clone();
    p.set_clock(Arc::new(move || t.load(Ordering::SeqCst)));
    let build = || LockedQueue::build(&lib, &refs).unwrap();
    let sec = R as usize;
    p.set_fade(1000);

    p.set_queue(build(), 0).unwrap();
    p.set_sleep(Sleep::Song).unwrap();
    let got = clock.take(4 * sec);
    assert!(got[..3 * sec].iter().all(|s| (s - 0.25).abs() < 1e-4) && got[3 * sec..].iter().all(|s| *s == 0.0), "the song whole, then nothing");
    let s = p.status();
    assert_eq!((s.playing, s.at, s.position_ms, s.sleep), (false, 1, 0, Sleep::Off), "the next one waits at its start");
    p.play().unwrap();
    assert!(clock.take(sec).iter().all(|s| (s - 0.25).abs() < 1e-4), "and the timer is over");

    p.set_queue(build(), 0).unwrap();
    p.set_sleep(Sleep::Album).unwrap();
    assert!(clock.take(6 * sec).iter().all(|s| (s - 0.25).abs() < 1e-4));
    clock.take(100);
    assert_eq!((p.status().playing, p.status().at), (false, 2));

    p.play().unwrap();
    p.sleep_in(60_000).unwrap();
    assert_eq!(p.status().sleep_left_ms, Some(60_000));
    assert!(clock.take(sec).iter().all(|s| (s - 0.25).abs() < 1e-4));
    time.store(61_000, Ordering::SeqCst);
    let got = clock.take(6 * sec);
    assert!((got[0] - 0.25).abs() < 0.01 && got[2 * sec] < 0.2 && got[2 * sec] > 0.1 && *got.last().unwrap() == 0.0, "quieter, then nothing");
    assert_eq!((p.status().playing, p.status().sleep), (false, Sleep::Off));
    p.play().unwrap();
    assert!(clock.take(sec).iter().all(|s| (s - 0.25).abs() < 1e-4), "as loud as before");
}

#[test]
fn whoever_looks_on_is_told_of_another_song_a_pause_and_a_jump_and_not_of_time_going_by() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let mut lib = Lib::default();
    let refs = ["a", "b"].map(|n| steady(&mut lib, n, 3000, 8192, None));
    let (p, clock) = player(R, 1);
    let told = Arc::new(AtomicUsize::new(0));
    let t = told.clone();
    p.on_change(move || { t.fetch_add(1, Ordering::SeqCst); });
    let c = clock.clone();
    let output = std::thread::spawn(move || c.attend());
    let mut n = 0;
    let mut more = |what: &str| { eventually(what, || told.load(Ordering::SeqCst) > n); std::thread::sleep(std::time::Duration::from_millis(30)); n = told.load(Ordering::SeqCst); n };
    more("at first");
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    let before = more("a queue");
    for _ in 0..20 { clock.take(441); }
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(told.load(Ordering::SeqCst), before, "time going by is no news");
    p.pause();
    more("a pause");
    p.play().unwrap();
    more("play");
    p.seek(2000).unwrap();
    more("a jump");
    p.lock();
    clock.take(R as usize + 441);
    more("the next song, locked too");
    assert_eq!(p.status().at, 1);
    let weak = Arc::downgrade(&told);
    drop((p, told));
    output.join().unwrap();
    assert_eq!(weak.strong_count(), 0, "gone with the player");
}

// whoever looks on holds the player for a moment: the last to let go of it
#[test]
fn a_player_let_go_of_by_whoever_looks_on_ends_its_output() {
    use std::sync::{mpsc, Arc, Mutex};
    let (p, clock) = player(R, 1);
    let p = Arc::new(p);
    let (held, (there, came), (go, on)) = (Arc::new(Mutex::new(Some(p.clone()))), mpsc::channel(), mpsc::channel::<()>());
    let h = held.clone();
    p.on_change(move || {
        let last = h.lock().unwrap().take();
        there.send(()).unwrap();
        on.recv().unwrap();
        drop(last);
    });
    let output = std::thread::spawn(move || clock.attend());
    came.recv().unwrap();
    drop(p);
    go.send(()).unwrap();
    eventually("the output's thread ends", || output.is_finished());
    output.join().unwrap();
}

// for the person's history: what sounded, once each, however they went through it
#[test]
fn what_was_listened_to_is_told_once_with_how_long_it_sounded() {
    let mut lib = Lib::default();
    let refs = ["a", "b"].map(|n| steady(&mut lib, n, 6000, 8192, None));
    let (p, clock) = player(R, 1);
    p.set_clock(std::sync::Arc::new(|| 5_000));
    let told = || p.listened().into_iter().map(|l| (l.track.id, l.secs)).collect::<Vec<_>>();
    let r = R as usize;
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    clock.take(r);
    assert!(told().is_empty(), "what still plays is not over");
    // a pause and a jump leave it one listening, and what was jumped over did not sound
    p.pause();
    clock.take(3 * r);
    p.play().unwrap();
    p.seek(4000).unwrap();
    clock.take(2 * r + 441);
    assert_eq!(p.status().at, 1);
    let first = p.listened();
    assert_eq!(first.iter().map(|l| (l.track.clone(), l.at_ms, l.secs, l.length_ms)).collect::<Vec<_>>(), [(refs[0].clone(), 5_000, 3, Some(6000))]);
    assert!(told().is_empty(), "each once");
    // left for the one before, and back at the start of the same
    clock.take(r);
    p.previous().unwrap();
    assert_eq!(told(), [(refs[1].id.clone(), 1)]);
    // over again is another one
    p.set_repeat(Repeat::One).unwrap();
    clock.take(12 * r + 441);
    assert_eq!(told(), [(refs[0].id.clone(), 6), (refs[0].id.clone(), 6)]);
    // another queue, or none, ends what sounded
    clock.take(2 * r);
    p.set_queue(LockedQueue::build(&lib, &refs[1..]).unwrap(), 0).unwrap();
    assert_eq!(told(), [(refs[0].id.clone(), 2)]);
    clock.take(2 * r);
    p.clear();
    assert_eq!(told(), [(refs[1].id.clone(), 2)]);
}

#[test]
fn an_episode_is_said_faster_from_where_it_is_and_a_song_never() {
    let mut lib = Lib::default();
    let song = steady(&mut lib, "song", 3000, 8192, None);
    steady(&mut lib, "talk", 20_000, 8192, None);
    let talk = commonty_music_core::entry::TrackRef::new("said", "talk");
    let (p, clock) = player(R, 2);
    let sec = R as usize;
    p.set_speed("said", 200);
    p.set_queue(LockedQueue::build(&lib, &[song, talk]).unwrap(), 0).unwrap();
    clock.take(sec);
    assert_eq!((p.status().speed, p.status().position_ms), (100, 1000), "a song as it was made");
    p.play_item(1).unwrap();
    assert!(clock.take(2 * sec).iter().all(|s| (s - 0.25).abs() < 0.01), "nothing of it is louder or missing");
    assert_eq!((p.status().speed, p.status().position_ms), (200, 4000));
    p.set_speed("said", 100);
    assert_eq!(p.status().position_ms, 4000, "it goes on from there");
    clock.take(sec);
    assert_eq!(p.status().position_ms, 5000);
    p.set_speed("said", 300);
    clock.take(5 * sec + sec / 2);
    assert!(!p.status().playing, "over in a third of the time");
}
