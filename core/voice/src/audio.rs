//! Audio in memory only (dictation.md, History and Privacy): a fixed buffer
//! for one session, zeroed when the session ends and when it is dropped,
//! and a resampler from whatever the system gives to 16 kHz mono.

use zeroize::Zeroize;

pub const RATE: u32 = 16_000;

/// The longest dictation kept: ten minutes. Longer speech is a recording.
pub const MAX_SECONDS: usize = 600;

pub struct AudioBuffer {
    samples: Vec<f32>,
    len: usize,
}

impl AudioBuffer {
    pub fn new(max_seconds: usize) -> Self {
        AudioBuffer { samples: vec![0.0; max_seconds * RATE as usize], len: 0 }
    }

    /// Appends; returns how many samples did not fit (the session ends).
    pub fn push(&mut self, pcm: &[f32]) -> usize {
        let room = self.samples.len() - self.len;
        let n = room.min(pcm.len());
        self.samples[self.len..self.len + n].copy_from_slice(&pcm[..n]);
        self.len += n;
        pcm.len() - n
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples[..self.len]
    }

    /// Nothing more is kept.
    pub fn is_full(&self) -> bool {
        self.len == self.samples.len()
    }

    pub fn seconds(&self) -> f32 {
        self.len as f32 / RATE as f32
    }

    /// Zeroes everything heard. Called when recognition finishes or the
    /// session is cancelled.
    pub fn clear(&mut self) {
        self.samples.zeroize();
        self.samples.resize(self.samples.capacity().max(self.samples.len()), 0.0);
        self.len = 0;
    }

    /// For the tests that prove nothing is left.
    pub fn raw(&self) -> &[f32] {
        &self.samples
    }
}

impl Drop for AudioBuffer {
    fn drop(&mut self) {
        self.samples.zeroize();
    }
}

/// Mixes interleaved channels down and resamples linearly to 16 kHz,
/// keeping its place across chunks. Speech recognisers band-limit far below
/// 8 kHz; a short moving average before decimation keeps aliasing out.
pub struct Resampler {
    from: u32,
    channels: usize,
    pos: f64,
    last: f32,
    history: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, channels: usize) -> Self {
        assert!(from > 0 && channels > 0);
        Resampler { from, channels, pos: 0.0, last: 0.0, history: Vec::new() }
    }

    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        let mono = interleaved
            .chunks_exact(self.channels)
            .map(|f| f.iter().sum::<f32>() / self.channels as f32);
        let taps = (self.from / RATE).max(1) as usize;
        let mut smoothed = Vec::with_capacity(interleaved.len() / self.channels);
        for s in mono {
            self.history.push(s);
            if self.history.len() > taps {
                self.history.remove(0);
            }
            smoothed.push(self.history.iter().sum::<f32>() / self.history.len() as f32);
        }
        let step = self.from as f64 / RATE as f64;
        // positions are relative to the first new sample; `last` is at -1
        let n = smoothed.len();
        if n == 0 {
            return;
        }
        loop {
            if self.pos < 0.0 {
                let f = (self.pos + 1.0) as f32;
                out.push(self.last + (smoothed[0] - self.last) * f);
            } else {
                let i = self.pos.floor() as usize;
                let f = (self.pos - i as f64) as f32;
                if i >= n {
                    break;
                }
                if f == 0.0 {
                    out.push(smoothed[i]);
                } else if i + 1 < n {
                    out.push(smoothed[i] + (smoothed[i + 1] - smoothed[i]) * f);
                } else {
                    break;
                }
            }
            self.pos += step;
        }
        if let Some(&l) = smoothed.last() {
            self.last = l;
        }
        self.pos -= smoothed.len() as f64;
        smoothed.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_zeroes_every_sample() {
        let mut b = AudioBuffer::new(1);
        b.push(&vec![0.5; 8000]);
        assert_eq!(b.seconds(), 0.5);
        b.clear();
        assert!(b.raw().iter().all(|&s| s == 0.0));
        assert_eq!(b.samples().len(), 0);
    }

    #[test]
    fn stops_at_its_size() {
        let mut b = AudioBuffer::new(1);
        assert_eq!(b.push(&vec![0.1; 20000]), 4000);
        assert_eq!(b.samples().len(), 16000);
    }

    fn sine(rate: u32, hz: f32, secs: f32, channels: usize) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .flat_map(|i| std::iter::repeat_n((2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin(), channels))
            .collect()
    }

    fn zero_crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count()
    }

    #[test]
    fn resamples_48k_stereo_in_chunks() {
        let input = sine(48_000, 440.0, 1.0, 2);
        let mut r = Resampler::new(48_000, 2);
        let mut out = Vec::new();
        for chunk in input.chunks(2 * 480) {
            r.process(chunk, &mut out);
        }
        assert!((out.len() as i64 - 16_000).abs() <= 2, "{}", out.len());
        // 440 Hz stays 440 Hz: about 880 zero crossings a second
        let zc = zero_crossings(&out);
        assert!((870..=890).contains(&zc), "{zc}");
    }

    #[test]
    fn sixteen_k_passes_through() {
        let input = sine(16_000, 300.0, 0.5, 1);
        let mut r = Resampler::new(16_000, 1);
        let mut out = Vec::new();
        r.process(&input, &mut out);
        assert_eq!(out.len(), input.len());
        assert!(out.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
    }
}
