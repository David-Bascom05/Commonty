//! The player on the null output: gapless play with delay and padding cut,
//! the next track opened ahead, the controls, the state another device
//! carries on from, ReplayGain, which copy plays on a metered network
//! (T18), and what the player holds in memory.
mod common;

use common::*;
use commonty_music_play::gain::{self, Gain};
use commonty_music_play::player::AHEAD_MS;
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
    p.pause();
    let cap = 2 * AHEAD_MS + 2 * 4096 * 1000 / u64::from(R) + 100;
    eventually("the decoder fills its buffer", || p.status().buffered_ms >= AHEAD_MS - 100);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let b = p.status().buffered_ms;
    assert!(b <= cap, "{b} ms decoded ahead, cap {cap}");
}

/// A file whose reads wait until the test lets them go: a decoder stuck in
/// a slow read of the store.
struct Gate {
    open: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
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
    let gate = Arc::new(Gate { open: std::sync::Mutex::new(false), cv: Default::default() });
    let slow = Arc::new(Slow { bytes: wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.3)), gate: gate.clone() });
    let lib = SlowLib(slow);
    let r = commonty_music_core::entry::TrackRef::new("me", "slow");
    let (p, _clock) = player(R, 2);
    let p = Arc::new(p);
    p.set_queue(LockedQueue::build(&lib, std::slice::from_ref(&r)).unwrap(), 0).unwrap();

    // dropping the stream waits for its decoder, stuck in the read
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

// ---- a live stream (internet radio): read forward from where it is, no length, no seek

struct Radio {
    bytes: Vec<u8>,
    seekable_open_called: std::sync::atomic::AtomicBool,
}
impl commonty_music_play::FileHandle for Radio {
    fn open(&self) -> std::io::Result<std::sync::Arc<dyn commonty_music_play::RangeSource>> {
        self.seekable_open_called.store(true, std::sync::atomic::Ordering::SeqCst);
        Err(std::io::Error::other("a live stream is not opened by range"))
    }
    fn live(&self) -> Option<std::io::Result<Box<dyn std::io::Read + Send + Sync>>> {
        Some(Ok(Box::new(std::io::Cursor::new(self.bytes.clone()))))
    }
}
struct Station(std::sync::Arc<Radio>, commonty_music_core::entry::Track);
impl commonty_music_play::Library for Station {
    fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<commonty_music_play::Item, commonty_music_play::Error> {
        Ok(commonty_music_play::Item { track_ref: r.clone(), track: self.1.clone(), original: self.0.clone(), small: None })
    }
}

#[test]
fn a_live_stream_plays_forward_without_a_size_and_is_never_opened_by_range() {
    let s = tone(R, 2, 20_000, 440.0, 0.5);
    let bytes = wav(R, 2, &s);
    let mut track = entry("radio", &bytes);
    track.length_ms = None;
    let radio = std::sync::Arc::new(Radio { bytes, seekable_open_called: Default::default() });
    let (p, clock) = player(R, 2);
    let r = commonty_music_core::entry::TrackRef::new("radio", "radio");
    p.set_queue(LockedQueue::build(&Station(radio.clone(), track), &[r]).unwrap(), 0).unwrap();
    let got = clock.take(20_000);
    let want = to_f32(&s);
    let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "the live samples are the stream's: off by {worst}");
    assert!(!radio.seekable_open_called.load(std::sync::atomic::Ordering::SeqCst), "never opened by range");
    // a position asked for is not honoured: a live stream has none to go to
    p.seek(5_000).ok();
    assert!(p.status().length_ms.is_none());
}

#[test]
fn volume_is_heard_at_once_and_kept_across_tracks() {
    let mut lib = Lib::default();
    let ra = lib.add("a", wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.5)));
    let rb = lib.add("b", wav(R, 2, &tone(R, 2, 44_100, 440.0, 0.5)));
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &[ra, rb]).unwrap(), 0).unwrap();
    let peak = |s: &[f32]| s.iter().fold(0f32, |m, x| m.max(x.abs()));
    let full = peak(&clock.take(4410));
    assert!((full - 0.5).abs() < 0.01 && p.status().volume == 100);
    p.set_volume(50);
    let half = peak(&clock.take(4410));
    assert!((half - 0.5 * 0.25).abs() < 0.01, "half the slider is a quarter of the amplitude: {half}");
    assert_eq!(p.status().volume, 50);
    // the next track keeps it, and a value past the top is the top
    clock.take(44_100);
    assert_eq!(p.status().at, 1);
    assert!((peak(&clock.take(4410)) - 0.125).abs() < 0.01);
    p.set_volume(0);
    assert!(clock.take(4410).iter().all(|&s| s == 0.0), "silent at 0");
    p.set_volume(250);
    assert_eq!(p.status().volume, 100);
}
