#![allow(dead_code)]
//! Test media made in memory (WAV, a verbatim FLAC, Opus from our own
//! encoder), a library whose file handles log every open and count their
//! keys, and a player on the null output. Nothing here opens a sound
//! device or plays anything.
use commonty_music_core::entry::{Track, TrackRef};
use commonty_music_core::tags;
use commonty_music_play::{Error, FileHandle, Item, Library, NullClock, NullOutput, OutFormat, Player, RangeSource};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, Weak};

/// A sine at `freq` Hz, `amp` of full scale, as 16-bit frames; channel
/// `c` is shifted in phase so the sides differ.
pub fn tone(rate: u32, channels: usize, frames: usize, freq: f64, amp: f64) -> Vec<i16> {
    let mut v = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        for c in 0..channels {
            let t = i as f64 / f64::from(rate);
            let s = (2.0 * std::f64::consts::PI * freq * t + c as f64 * 0.5).sin() * amp;
            v.push((s * 32767.0).round() as i16);
        }
    }
    v
}

/// What a decoder gives for 16-bit samples.
pub fn to_f32(s: &[i16]) -> Vec<f32> {
    s.iter().map(|&x| f32::from(x) / 32768.0).collect()
}

pub fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&channels.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    v.extend_from_slice(&(channels * 2).to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

fn crc8(d: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in d {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn crc16(d: &[u8]) -> u16 {
    let mut c = 0u16;
    for &b in d {
        c ^= u16::from(b) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
        }
    }
    c
}

/// A FLAC file of verbatim subframes, 16-bit, blocks of 4096.
pub fn flac(rate: u32, channels: u8, samples: &[i16]) -> Vec<u8> {
    let ch = usize::from(channels);
    let total = (samples.len() / ch) as u64;
    let mut v = b"fLaC".to_vec();
    v.push(0x80);
    v.extend_from_slice(&[0, 0, 34]);
    v.extend_from_slice(&4096u16.to_be_bytes());
    v.extend_from_slice(&4096u16.to_be_bytes());
    v.extend_from_slice(&[0; 6]);
    let packed = (u64::from(rate) << 44) | (u64::from(channels - 1) << 41) | (15u64 << 36) | total;
    v.extend_from_slice(&packed.to_be_bytes());
    v.extend_from_slice(&[0; 16]);
    for (n, block) in samples.chunks(4096 * ch).enumerate() {
        let frames = block.len() / ch;
        let mut f = vec![0xFF, 0xF8, 0x70, ((channels - 1) << 4) | 0x08];
        // the frame number, UTF-8 coded
        if n < 0x80 {
            f.push(n as u8);
        } else {
            f.push(0xC0 | (n >> 6) as u8);
            f.push(0x80 | (n & 0x3F) as u8);
        }
        f.extend_from_slice(&((frames - 1) as u16).to_be_bytes());
        f.push(crc8(&f));
        for c in 0..ch {
            f.push(0x02);
            for i in 0..frames {
                f.extend_from_slice(&block[i * ch + c].to_be_bytes());
            }
        }
        let c = crc16(&f);
        f.extend_from_slice(&c.to_be_bytes());
        v.extend_from_slice(&f);
    }
    v
}

/// A track entry for a file, read by our own tag reader.
pub fn entry(id: &str, bytes: &[u8]) -> Track {
    let r = tags::read(bytes).expect("test media reads");
    Track::from_read(id, &format!("content-{id}"), bytes.len() as u64, &r, 0)
}

/// One file's key, as the store derives it per file. Tests watch these to
/// see when the player has let go of them.
pub struct FileKey(pub String);

pub struct Handle {
    name: String,
    bytes: Arc<Vec<u8>>,
    key: Arc<FileKey>,
    log: Arc<Mutex<Vec<String>>>,
}

impl FileHandle for Handle {
    fn open(&self) -> io::Result<Arc<dyn RangeSource>> {
        assert!(!self.key.0.is_empty());
        self.log.lock().unwrap().push(self.name.clone());
        Ok(self.bytes.clone())
    }
}

struct Stored {
    track: Track,
    original: Arc<Vec<u8>>,
    small: Option<Arc<Vec<u8>>>,
}

/// The open library: the only maker of queue items.
#[derive(Default)]
pub struct Lib {
    files: HashMap<String, Stored>,
    /// every file opened, by name ("<id>" or "<id>.small")
    pub log: Arc<Mutex<Vec<String>>>,
    keys: Mutex<Vec<Weak<FileKey>>>,
}

impl Lib {
    pub fn add(&mut self, id: &str, bytes: Vec<u8>) -> TrackRef {
        let t = entry(id, &bytes);
        self.add_entry(t, bytes, None)
    }

    pub fn add_entry(&mut self, track: Track, bytes: Vec<u8>, small: Option<Vec<u8>>) -> TrackRef {
        let id = track.id.clone();
        self.files.insert(id.clone(), Stored { track, original: Arc::new(bytes), small: small.map(Arc::new) });
        TrackRef::new("me", &id)
    }

    /// File keys the player (or anyone) still holds.
    pub fn live_keys(&self) -> usize {
        self.keys.lock().unwrap().iter().filter(|w| w.strong_count() > 0).count()
    }

    pub fn opened(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn handle(&self, name: String, bytes: &Arc<Vec<u8>>) -> Arc<dyn FileHandle> {
        let key = Arc::new(FileKey(format!("key of {name}")));
        self.keys.lock().unwrap().push(Arc::downgrade(&key));
        Arc::new(Handle { name, bytes: bytes.clone(), key, log: self.log.clone() })
    }
}

impl Library for Lib {
    fn item(&self, r: &TrackRef) -> Result<Item, Error> {
        let s = self.files.get(&r.id).ok_or_else(|| Error::Io(io::Error::new(io::ErrorKind::NotFound, "no such track")))?;
        Ok(Item {
            track_ref: r.clone(),
            track: s.track.clone(),
            original: self.handle(r.id.clone(), &s.original),
            small: s.small.as_ref().map(|b| self.handle(format!("{}.small", r.id), b)),
        })
    }
}

pub fn player(rate: u32, channels: u16) -> (Player, NullClock) {
    let (out, clock) = NullOutput::new(OutFormat { rate, channels });
    (Player::new(Box::new(out), 7).expect("player"), clock)
}

/// Wait until `f` holds, for things a decoding thread does in its own time.
pub fn eventually(what: &str, f: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "never: {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Signal to noise of `got` against `want`, in dB.
pub fn snr(want: &[f32], got: &[f32]) -> f64 {
    let (mut s, mut n) = (0f64, 0f64);
    for (a, b) in want.iter().zip(got) {
        s += f64::from(*a).powi(2);
        n += f64::from(a - b).powi(2);
    }
    10.0 * (s / n.max(1e-20)).log10()
}

pub fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0f32, |m, x| m.max(x.abs()))
}
