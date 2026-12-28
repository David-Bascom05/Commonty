//! Decoding by range, exact seeks, the resampler, our Ogg framing, the
//! small Opus copy (length, quality, pre-skip, tags), and hostile files
//! (T11): a broken file ends its own track, never the player.
mod common;

use common::*;
use commonty_music_core::entry::Track;
use commonty_music_core::tags::{self, Codec, Tags};
use commonty_music_play::decode::Decoder;
use commonty_music_play::ogg;
use commonty_music_play::resample::Resampler;
use commonty_music_play::{encode_small, Error, LockedQueue, RangeSource};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use std::sync::Arc;

const R: u32 = 44_100;

fn decode_all(bytes: Vec<u8>, delay: u32, padding: u32) -> (Decoder, Vec<f32>) {
    let mut d = Decoder::open(Arc::new(bytes), delay, padding, None).expect("opens");
    let mut out = Vec::new();
    while d.read(&mut out).expect("decodes") {}
    (d, out)
}

fn aiff(rate_44100: &[i16], channels: u16) -> Vec<u8> {
    let frames = (rate_44100.len() / usize::from(channels)) as u32;
    let mut comm = Vec::new();
    comm.extend_from_slice(&channels.to_be_bytes());
    comm.extend_from_slice(&frames.to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    // 44100 as an 80-bit extended float
    comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
    let mut ssnd = vec![0u8; 8];
    for s in rate_44100 {
        ssnd.extend_from_slice(&s.to_be_bytes());
    }
    let mut body = b"AIFF".to_vec();
    for (id, c) in [(b"COMM", comm), (b"SSND", ssnd)] {
        body.extend_from_slice(id);
        body.extend_from_slice(&(c.len() as u32).to_be_bytes());
        body.extend_from_slice(&c);
    }
    let mut v = b"FORM".to_vec();
    v.extend_from_slice(&(body.len() as u32).to_be_bytes());
    v.extend_from_slice(&body);
    v
}

#[test]
fn wav_flac_and_aiff_decode_exactly() {
    let s = tone(R, 2, 20_000, 1000.0, 0.6);
    let want = to_f32(&s);
    for (name, bytes) in [("wav", wav(R, 2, &s)), ("flac", flac(R, 2, &s)), ("aiff", aiff(&s, 2))] {
        let (d, got) = decode_all(bytes, 0, 0);
        assert_eq!((d.rate(), d.channels()), (R, 2), "{name}");
        assert_eq!(got, want, "{name}");
    }
    assert_eq!(entry("f", &flac(R, 2, &s)).codec, Codec::Flac);
}

#[test]
fn seeks_land_on_the_exact_frame() {
    let s = tone(R, 2, 60_000, 700.0, 0.5);
    let want = to_f32(&s);
    for bytes in [wav(R, 2, &s), flac(R, 2, &s)] {
        let mut d = Decoder::open(Arc::new(bytes), 0, 0, None).unwrap();
        for at in [30_011u64, 4096, 0, 59_000] {
            d.seek(at).unwrap();
            let mut got = Vec::new();
            while got.len() < 1000 * 2 && d.read(&mut got).unwrap() {}
            let n = got.len().min(1000 * 2);
            assert_eq!(&got[..n], &want[at as usize * 2..at as usize * 2 + n], "seek to {at}");
        }
    }
}

#[test]
fn delay_and_padding_are_cut() {
    let s = tone(R, 1, 10_000, 500.0, 0.5);
    let (_, got) = decode_all(wav(R, 1, &s), 123, 456);
    assert_eq!(got, to_f32(&s[123..10_000 - 456]));
    let mut d = Decoder::open(Arc::new(wav(R, 1, &s)), 123, 456, None).unwrap();
    d.seek(1000).unwrap();
    let mut got = Vec::new();
    while d.read(&mut got).unwrap() {}
    assert_eq!(got, to_f32(&s[1123..10_000 - 456]), "a seek counts from after the delay");
}

#[test]
fn the_resampler_keeps_the_signal() {
    for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000)] {
        let n = from as usize;
        let src: Vec<f32> = (0..n).map(|i| (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / f64::from(from)).sin() as f32 * 0.5).collect();
        let mut r = Resampler::new(from, to, 1);
        let mut out = Vec::new();
        for c in src.chunks(1234) {
            r.process(c, &mut out);
        }
        r.flush(&mut out);
        let want_len = (n as u64 * u64::from(to)).div_ceil(u64::from(from)) as usize;
        assert_eq!(out.len(), want_len, "{from} to {to}");
        let ideal: Vec<f32> = (0..out.len()).map(|i| (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / f64::from(to)).sin() as f32 * 0.5).collect();
        let edge = 64;
        let s = snr(&ideal[edge..out.len() - edge], &out[edge..out.len() - edge]);
        assert!(s > 50.0, "{from} to {to}: {s:.1} dB");
    }
}

fn flac_entry(id: &str, s: &[i16], channels: u8) -> (Track, Vec<u8>) {
    let bytes = flac(R, channels, s);
    (entry(id, &bytes), bytes)
}

#[test]
fn the_small_copy_is_opus_of_the_same_length_and_sound() {
    let s = tone(R, 2, 2 * 44_100, 1000.0, 0.5);
    let (t, bytes) = flac_entry("a", &s, 2);
    let mut small = Vec::new();
    let made = encode_small(&t, Arc::new(bytes), &mut small).unwrap();
    assert_eq!((made.frames, made.channels, made.bytes), (96_000, 2, small.len() as u64));
    // at most about 128 kbit/s for 2 s with the headers; VBR spends less on a tone
    assert!(small.len() > 4_000 && small.len() < 40_000, "{} bytes", small.len());

    let r = tags::read(&small[..]).unwrap();
    assert_eq!((r.codec, r.rate, r.channels), (Codec::Opus, 48_000, 2));
    assert!(r.delay > 0, "pre-skip set");
    assert_eq!(r.length_ms, Some(2000));

    let (d, got) = decode_all(small, 0, 0);
    assert_eq!((d.rate(), d.channels(), d.frames()), (48_000, 2, Some(96_000)));
    assert!((got.len() / 2).abs_diff(96_000) <= 960, "length within a frame: {}", got.len() / 2);
    let ideal: Vec<f32> = (0..96_000)
        .flat_map(|i| (0..2).map(move |c| ((2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48_000.0 + c as f64 * 0.5).sin() * 0.5 * 32767.0 / 32768.0) as f32))
        .collect();
    let n = got.len().min(ideal.len());
    let s = snr(&ideal[4800..n - 4800], &got[4800..n - 4800]);
    assert!(s > 15.0, "{s:.1} dB");
}

#[test]
fn the_small_copy_keeps_mono_and_the_tags() {
    let s = tone(R, 1, 44_100, 440.0, 0.5);
    let (mut t, bytes) = flac_entry("m", &s, 1);
    t.read = Tags {
        title: Some("Song of the Test".into()),
        artists: vec!["One".into(), "Two".into()],
        album: Some("Album".into()),
        album_artists: vec!["One".into()],
        track: Some(3),
        tracks: Some(12),
        disc: Some(1),
        discs: Some(2),
        year: Some(1997),
        genres: vec!["Jazz".into()],
        isrc: Some("USRC17607839".into()),
        mb_recording: Some("8f3471b5-7e6a-48da-86a9-c1c07a0f47ae".into()),
        rg_track_gain: Some(-612),
        rg_track_peak: Some(988_553),
        rg_album_gain: Some(-500),
        rg_album_peak: Some(999_000),
        compilation: true,
        ..Default::default()
    };
    t.edited.title = Some("Edited Title".into());
    let mut small = Vec::new();
    let made = encode_small(&t, Arc::new(bytes), &mut small).unwrap();
    assert_eq!(made.channels, 1);
    let r = tags::read(&small[..]).unwrap();
    assert_eq!(r.channels, 1);
    assert_eq!(r.tags, t.tags(), "the tags shown, edits included");
}

#[test]
fn no_small_copy_for_small_lossy_originals() {
    let s = tone(R, 2, 4410, 440.0, 0.5);
    let (mut t, bytes) = flac_entry("x", &s, 2);
    t.codec = Codec::Mp3;
    t.bitrate = Some(160);
    assert!(matches!(encode_small(&t, Arc::new(bytes.clone()), &mut Vec::new()), Err(Error::NotWanted)));
    t.bitrate = Some(320);
    assert!(encode_small(&t, Arc::new(bytes), &mut Vec::new()).is_ok());
}

/// A file read over a network: each part of 64 KB is asked for once and counted
struct Away(Vec<u8>, std::sync::Mutex<std::collections::BTreeSet<u64>>);
impl commonty_music_play::RangeSource for Away {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn far(&self) -> bool {
        true
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read_at(at, buf)?;
        self.1.lock().unwrap().extend((n > 0).then_some(at >> 16));
        Ok(n)
    }
}

#[test]
fn a_jump_in_a_far_flac_lands_exactly_and_asks_for_little() {
    // two minutes, louder and quieter, so that the file is not written evenly
    let s: Vec<i16> = (0..120).flat_map(|k| tone(R, 2, R as usize, 300.0 + f64::from(k), 0.5)).collect();
    let (t, mut bytes) = flac_entry("f", &s, 2);
    let far = |b: &[u8]| std::sync::Arc::new(Away(b.to_vec(), Default::default()));
    let check = |file: &std::sync::Arc<Away>, most: usize| {
        let mut d = Decoder::open(file.clone(), t.delay, t.padding, None).unwrap();
        for at in [100 * 44_100u64, 1_234_567, 5_290_000, 100, 60 * 44_100 + 1, 0] {
            file.1.lock().unwrap().clear();
            d.seek(at).unwrap();
            let mut got = Vec::new();
            while got.len() < 2000 && d.read(&mut got).unwrap() {}
            let from = at as usize * 2;
            let n = got.len().min(2000).min(s.len() - from);
            assert!(n > 0 && got[..n] == to_f32(&s[from..from + n])[..], "exactly at {at}");
            let asked = file.1.lock().unwrap().len();
            assert!(asked <= most, "{asked} parts for the jump to {at}");
        }
    };
    check(&far(&bytes), 4);
    // a file that does not say how long it is: the library's own search, as exact
    bytes[21] &= 0xF0;
    bytes[22..26].fill(0);
    check(&far(&bytes), 64);
}

fn small_copy(seconds: usize) -> Vec<u8> {
    let s = tone(R, 2, seconds * 44_100, 600.0, 0.5);
    let (t, bytes) = flac_entry("s", &s, 2);
    let mut small = Vec::new();
    encode_small(&t, Arc::new(bytes), &mut small).unwrap();
    small
}

#[test]
fn opus_seeks_by_granule() {
    let small = small_copy(6);
    let (_, all) = decode_all(small.clone(), 0, 0);
    let mut d = Decoder::open(Arc::new(small), 0, 0, None).unwrap();
    for at in [150_000u64, 20_000, 1000, 0] {
        d.seek(at).unwrap();
        let mut got = Vec::new();
        while got.len() < 4800 * 2 && d.read(&mut got).unwrap() {}
        let want = &all[at as usize * 2..at as usize * 2 + 4800 * 2];
        let s = snr(want, &got[..4800 * 2]);
        assert!(s > 30.0, "seek to {at}: {s:.1} dB");
    }
}

#[test]
fn ogg_pages_carry_large_packets_and_catch_damage() {
    let big: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
    let mut w = ogg::Writer::new(Vec::new(), 9);
    w.packet(b"head", 0).unwrap();
    w.flush().unwrap();
    w.packet(&big, 10).unwrap();
    w.packet(&[1, 2, 3], 20).unwrap();
    w.packet(&[0u8; 255], 30).unwrap();
    let (bytes, _) = w.finish().unwrap();
    let src: Arc<dyn RangeSource> = Arc::new(bytes.clone());
    let mut p = ogg::Packets::new(src, 0, None);
    let got: Vec<Vec<u8>> = std::iter::from_fn(|| p.packet().unwrap().map(|p| p.data)).collect();
    assert_eq!(got, [b"head".to_vec(), big.clone(), vec![1, 2, 3], vec![0u8; 255]]);

    let mut bad = bytes;
    let at = bad.len() / 2;
    bad[at] ^= 0x40;
    let mut p = ogg::Packets::new(Arc::new(bad), 0, None);
    let r: Result<Vec<_>, _> = std::iter::from_fn(|| p.packet().transpose()).collect();
    assert!(matches!(r, Err(ogg::Error::Broken(_))));
}

fn opus_head_page(channels: u8, family: u8) -> Vec<u8> {
    let mut h = b"OpusHead".to_vec();
    h.extend_from_slice(&[1, channels, 0x38, 1, 0x80, 0xbb, 0, 0, 0, 0, family]);
    let mut w = ogg::Writer::new(Vec::new(), 1);
    w.packet(&h, 0).unwrap();
    w.flush().unwrap();
    w.packet(b"OpusTags\0\0\0\0\0\0\0\0", 0).unwrap();
    w.flush().unwrap();
    w.packet(&[0xFC, 0xFF, 0xFE], 960).unwrap();
    w.finish().unwrap().0
}

#[test]
fn opus_layouts_we_do_not_take_are_refused() {
    for (ch, fam) in [(0u8, 0u8), (3, 0), (6, 1), (255, 255)] {
        assert!(matches!(Decoder::open(Arc::new(opus_head_page(ch, fam)), 0, 0, None), Err(Error::Unsupported(_))), "{ch} channels, family {fam}");
    }
}

/// Files broken in the ways that matter: each ends its own track, and the
/// good track after it plays.
#[test]
fn a_broken_file_ends_its_track_not_the_player() {
    let good = tone(R, 2, 44_100, 440.0, 0.5);
    let fl = flac(R, 2, &good);
    let small = small_copy(1);
    let mut broken: Vec<Vec<u8>> = vec![
        vec![],
        b"fLaC".to_vec(),
        fl[..60].to_vec(),
        fl[..fl.len() / 3].to_vec(),
        (0..5000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect(),
        small[..small.len() / 2].to_vec(),
        opus_head_page(2, 0),
    ];
    let mut flipped = small.clone();
    for i in (200..flipped.len()).step_by(97) {
        flipped[i] ^= 0x5a;
    }
    broken.push(flipped);
    let mut wav_lie = wav(R, 2, &good);
    // a data chunk that claims 4 GB
    let at = wav_lie.len() - good.len() * 2 - 4;
    wav_lie[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    broken.push(wav_lie);

    let mut lib = Lib::default();
    let mut refs = Vec::new();
    for (i, b) in broken.into_iter().enumerate() {
        let t = tags::read(&b[..]).ok().map(|r| Track::from_read(&format!("b{i}"), "c", b.len() as u64, &r, 0)).unwrap_or_else(|| {
            let mut t = entry("tmp", &wav(R, 2, &good));
            t.id = format!("b{i}");
            t
        });
        refs.push(lib.add_entry(t, b, None));
    }
    let good_ref = lib.add("good", wav(R, 2, &good));
    refs.push(good_ref.clone());
    let (p, clock) = player(R, 2);
    p.set_queue(LockedQueue::build(&lib, &refs).unwrap(), 0).unwrap();
    let mut heard = Vec::new();
    for _ in 0..40 {
        heard.extend(clock.take(44_100 / 4));
        if p.status().track.as_ref() == Some(&good_ref) {
            break;
        }
    }
    assert_eq!(p.status().track.as_ref(), Some(&good_ref), "the queue reached the good track");
    let got = clock.take(4410);
    assert!(peak(&got) > 0.4, "and it plays");
    let said = p.status().last_error.map(|(_, e)| e).unwrap_or_default();
    assert!(said.contains("would not play"), "the message names the song that would not play: {said}");
}

/// A source that counts what is read from it.
struct Counted {
    bytes: Vec<u8>,
    read: std::sync::atomic::AtomicU64,
}

impl RangeSource for Counted {
    fn size(&self) -> u64 {
        self.bytes.size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.bytes.read_at(at, buf)?;
        self.read.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(n)
    }
}

/// A real copy's headers, then megabytes of "OggS" pages whose headers lie:
/// each claims a full 64 KiB body and fails its checksum. Opening, reading
/// and seeking must give up after a bounded amount of reading, not scan
/// (or hang on) the whole file.
#[test]
fn a_file_full_of_fake_pages_is_given_up_on_quickly() {
    let small = small_copy(1);
    let head = ogg::page_at(&small, 0).unwrap().unwrap();
    let tags = ogg::page_at(&small, head.end()).unwrap().unwrap();
    let mut bytes = small[..tags.end() as usize].to_vec();
    let mut fake = b"OggS\0\0".to_vec();
    fake.extend_from_slice(&960i64.to_le_bytes());
    fake.extend_from_slice(&head.serial.to_le_bytes());
    fake.extend_from_slice(&[2, 0, 0, 0, 0xde, 0xad, 0xbe, 0xef, 255]);
    fake.extend(std::iter::repeat_n(255u8, 255));
    while bytes.len() < 16 << 20 {
        bytes.extend_from_slice(&fake);
    }
    let size = bytes.len() as u64;
    let src = Arc::new(Counted { bytes, read: Default::default() });
    let start = std::time::Instant::now();
    if let Ok(mut d) = Decoder::open(src.clone(), 0, 0, None) {
        let mut out = Vec::new();
        assert!(d.read(&mut out).is_err(), "the first fake page is refused");
        for at in [0u64, 20_000, 10_000_000, 1 << 40] {
            let _ = d.seek(at);
            let _ = d.read(&mut out);
        }
    }
    let read = src.read.load(std::sync::atomic::Ordering::Relaxed);
    assert!(read < 64 << 20, "{read} bytes read of a {size}-byte file");
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
}

/// An MP3 of silent frames, the first half small and the second large, its
/// first frame saying where each hundredth of the time is; `tag` bytes of tag
/// before it. With where the frames start.
fn uneven_mp3(tag: usize) -> (Vec<u8>, Vec<usize>) {
    const HALF: usize = 6000;
    let frame = |big: bool| {
        // MPEG-1 layer III, 44,100 Hz, stereo: 32 or 320 kbps
        let mut f = vec![0u8; if big { 144 * 320_000 / 44_100 } else { 144 * 32_000 / 44_100 }];
        f[..4].copy_from_slice(&[0xff, 0xfb, if big { 0xe0 } else { 0x10 }, 0]);
        f
    };
    let mut out = Vec::new();
    if tag > 0 {
        let n = tag - 10;
        out.extend([b'I', b'D', b'3', 4, 0, 0, (n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8]);
        out.resize(tag, 7);
    }
    let first = out.len();
    let mut starts = Vec::new();
    out.extend(frame(true));
    for i in 0..2 * HALF {
        starts.push(out.len());
        out.extend(frame(i >= HALF));
    }
    let len = out.len() - first;
    let toc: Vec<u8> = (0..100).map(|p| ((starts[p * 2 * HALF / 100] - first) * 256 / len) as u8).collect();
    let mut x = b"Xing\0\0\0\x07".to_vec();
    x.extend((2 * HALF as u32).to_be_bytes());
    x.extend((len as u32).to_be_bytes());
    x.extend(toc);
    out[first + 36..first + 36 + x.len()].copy_from_slice(&x);
    (out, starts)
}

/// Somewhere else: every read noted by its place.
struct Elsewhere(Vec<u8>, std::sync::Mutex<Vec<(u64, usize)>>);
impl RangeSource for Elsewhere {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read_at(at, buf)?;
        self.1.lock().unwrap().push((at, n));
        Ok(n)
    }
    fn far(&self) -> bool {
        true
    }
}

/// A jump in a song read over a network reads a little at the place jumped
/// to, by the file's own table, not all of the song before it; and a picture
/// in the tag is passed over, not read.
#[test]
fn a_jump_in_a_song_elsewhere_reads_only_near_its_place() {
    let (bytes, starts) = uneven_mp3(900_000);
    let size = bytes.len();
    let src = Arc::new(Elsewhere(bytes, Default::default()));
    let mut d = Decoder::open(src.clone(), 0, 0, None).unwrap();
    let mut out = Vec::new();
    assert!(d.read(&mut out).unwrap());
    let read = |src: &Elsewhere| std::mem::take(&mut *src.1.lock().unwrap());
    let opened = read(&src);
    assert!(opened.iter().map(|r| r.1).sum::<usize>() < 200_000, "the picture was read: {opened:?}");
    for part in [70, 20, 95, 50, 3] {
        let frame = starts.len() * part / 100;
        d.seek(frame as u64 * 1152).unwrap();
        out.clear();
        assert!(d.read(&mut out).unwrap(), "sound at {part} %");
        let r = read(&src);
        assert!(r.iter().map(|r| r.1).sum::<usize>() < 200_000, "{part} %: {r:?}");
        let near = r.iter().map(|(at, _)| (*at as i64 - starts[frame] as i64).abs()).min().unwrap();
        assert!(near < size as i64 / 50, "{part} %: {near} bytes from its place");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, rng_seed: RngSeed::Fixed(20261220), failure_persistence: None, ..ProptestConfig::default() })]

    /// Our Ogg checks and libopus over damaged copies: an error or audio,
    /// never a panic, and always an end.
    #[test]
    fn damaged_opus_never_panics(flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..24), cut in any::<usize>()) {
        thread_local!(static SMALL: Vec<u8> = small_copy(1));
        let mut b = SMALL.with(|s| s.clone());
        for (i, x) in flips {
            let n = b.len();
            b[i % n] ^= x;
        }
        b.truncate(b.len() - cut % (b.len() / 2));
        if let Ok(mut d) = Decoder::open(Arc::new(b), 0, 0, None) {
            let mut out = Vec::new();
            let mut steps = 0;
            while let Ok(true) = d.read(&mut out) {
                steps += 1;
                prop_assert!(steps < 10_000);
                out.clear();
            }
            let _ = d.seek(20_000);
            while let Ok(true) = d.read(&mut out) {
                out.clear();
            }
        }
    }

    #[test]
    fn random_pages_never_panic(b in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let mut b = b;
        if b.len() > 40 {
            b[..4].copy_from_slice(b"OggS");
            b[4] = 0;
            b[28..36].copy_from_slice(b"OpusHead");
        }
        let src: Arc<dyn RangeSource> = Arc::new(b.clone());
        let mut p = ogg::Packets::new(src, 0, None);
        for _ in 0..64 {
            if !matches!(p.packet(), Ok(Some(_))) {
                break;
            }
        }
        let _ = Decoder::open(Arc::new(b), 0, 0, None);
    }
}
