//! How loud a song is, measured (ITU-R BS.1770: K-weighted, in blocks of
//! 400 ms, the quiet ones left out), for files whose tags do not say it
//! (docs/design/music.md, Playing).
use crate::{decode::Decoder, resample, Error, RangeSource};
use commonty_music_core::entry::{Loud, Track};
use std::f64::consts::PI;
use std::sync::Arc;

/// What ReplayGain 2 brings a song to, in LUFS
const TARGET: f64 = -18.0;
/// Below this a block is silence
const SILENCE: f64 = -70.0;

#[derive(Clone, Copy, Default)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Filter {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    /// The two filters of the K-weighting, for any rate: the head's shelf,
    /// then the high pass.
    fn weighting(rate: f64) -> [Filter; 2] {
        let (k, q) = ((PI * 1681.974450955533 / rate).tan(), 0.7071752369554196);
        let high = 10f64.powf(3.999843853973347 / 20.0);
        let band = high.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Filter {
            b: [(high + band * k / q + k * k) / a0, 2.0 * (k * k - high) / a0, (high - band * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        };
        let (k, q) = ((PI * 38.13547087602444 / rate).tan(), 0.5003270373238773);
        let a0 = 1.0 + k / q + k * k;
        let pass = Filter { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], z: [0.0; 2] };
        [shelf, pass]
    }
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

fn mean(of: &[f64]) -> f64 {
    of.iter().sum::<f64>() / of.len() as f64
}

/// Takes interleaved samples, in parts of any length.
pub struct Meter {
    channels: usize,
    filters: Vec<[Filter; 2]>,
    /// frames in 100 ms, a quarter of a block
    step: usize,
    frames: usize,
    power: f64,
    quarters: Vec<f64>,
    peak: f32,
}

impl Meter {
    pub fn new(rate: u32, channels: usize) -> Meter {
        Meter {
            channels,
            filters: vec![Filter::weighting(f64::from(rate)); channels],
            step: (rate as usize / 10).max(1),
            frames: 0,
            power: 0.0,
            quarters: Vec::new(),
            peak: 0.0,
        }
    }

    pub fn add(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.channels) {
            for (s, [shelf, pass]) in frame.iter().zip(&mut self.filters) {
                self.peak = self.peak.max(s.abs());
                let y = pass.run(shelf.run(f64::from(*s)));
                self.power += y * y;
            }
            self.frames += 1;
            if self.frames == self.step {
                self.quarters.push(self.power / self.step as f64);
                (self.frames, self.power) = (0, 0.0);
            }
        }
    }

    /// In LUFS; None for silence, or less than one block.
    pub fn loudness(&self) -> Option<f64> {
        let mut blocks: Vec<f64> = self.quarters.windows(4).map(mean).filter(|&p| lufs(p) > SILENCE).collect();
        if blocks.is_empty() {
            return None;
        }
        let gate = lufs(mean(&blocks)) - 10.0;
        blocks.retain(|&p| lufs(p) > gate);
        Some(lufs(mean(&blocks)))
    }

    /// What brings it to the loudness of every other song, as ReplayGain's tags say it.
    pub fn loud(&self) -> Option<Loud> {
        let gain = ((TARGET - self.loudness()?) * 100.0).round() as i32;
        Some(Loud { gain, peak: (f64::from(self.peak) * 1_000_000.0).round() as u32 })
    }
}

/// A whole song, as it is heard: in stereo at most.
pub fn measure(track: &Track, src: Arc<dyn RangeSource>) -> Result<Option<Loud>, Error> {
    let mut dec = Decoder::open(src, track.delay, track.padding, None)?;
    let ch = dec.channels().min(2);
    let mut meter = Meter::new(dec.rate(), ch);
    let (mut raw, mut mapped, mut more) = (Vec::new(), Vec::new(), true);
    while more {
        raw.clear();
        more = dec.read(&mut raw)?;
        mapped.clear();
        resample::channels(&raw, dec.channels(), ch, &mut mapped);
        meter.add(&mapped);
    }
    Ok(meter.loud())
}
