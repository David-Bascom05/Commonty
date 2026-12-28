//! The equalizer (music.md, Gaps 4): a row of second-order filters, one an
//! octave, on what plays before the volume. Raised bands lower the whole by
//! as much as the row raises at its highest, so that nothing clips. Flat, it
//! leaves every sample as it is.
use std::f64::consts::PI;

/// The middle of each band, in Hz.
pub const BANDS: [u16; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
/// The most a band raises or lowers, in tenths of a decibel.
pub const MOST: i16 = 120;
/// Each band, in tenths of a decibel.
pub type Curve = [i16; BANDS.len()];

/// One octave wide.
const Q: f64 = std::f64::consts::SQRT_2;
/// How long the old curve gives way to a new one, in seconds.
const TURN: f32 = 0.05;

/// A second-order filter's numbers, a0 divided out: b0 b1 b2 a1 a2.
type Biquad = [f64; 5];

/// A peak at `hz` of `tenths` of a decibel (R. Bristow-Johnson's cookbook).
fn peak(rate: u32, hz: f64, tenths: i16) -> Biquad {
    let a = 10f64.powf(f64::from(tenths) / 400.0);
    let w = 2.0 * PI * hz / f64::from(rate);
    let (c, alpha) = (w.cos(), w.sin() / (2.0 * Q));
    let a0 = 1.0 + alpha / a;
    [(1.0 + alpha * a) / a0, -2.0 * c / a0, (1.0 - alpha * a) / a0, -2.0 * c / a0, (1.0 - alpha / a) / a0]
}

/// How much `f` raises `hz`, as a factor.
fn gain_at(f: &Biquad, rate: u32, hz: f64) -> f64 {
    let w = 2.0 * PI * hz / f64::from(rate);
    let size = |x0: f64, x1: f64, x2: f64| (x0 + x1 * w.cos() + x2 * (2.0 * w).cos()).hypot(x1 * w.sin() + x2 * (2.0 * w).sin());
    size(f[0], f[1], f[2]) / size(1.0, f[3], f[4])
}

struct Row {
    filters: Vec<Biquad>,
    /// what each filter keeps of each channel
    kept: Vec<[f64; 2]>,
    lower: f64,
}

impl Row {
    fn new(rate: u32, channels: usize, curve: &Curve) -> Row {
        // a band the output's rate does not reach is left out
        let filters: Vec<Biquad> = BANDS
            .iter()
            .zip(curve)
            .filter(|(hz, g)| **g != 0 && f64::from(**hz) < f64::from(rate) * 0.45)
            .map(|(hz, g)| peak(rate, f64::from(*hz), (*g).clamp(-MOST, MOST)))
            .collect();
        // the row at its highest: neighbours add up, so it is looked for, 24 places an octave
        let top = f64::from(rate) / 2.0;
        let highest = (0..).map(|i| 16.0 * 2f64.powf(f64::from(i) / 24.0)).take_while(|hz| *hz < top).map(|hz| filters.iter().map(|f| gain_at(f, rate, hz)).product()).fold(1.0, f64::max);
        Row { kept: vec![[0.0; 2]; filters.len() * channels], filters, lower: 1.0 / highest }
    }

    fn sample(&mut self, channel: usize, x: f32) -> f32 {
        let mut x = f64::from(x) * self.lower;
        let n = self.filters.len();
        for (f, z) in self.filters.iter().zip(&mut self.kept[channel * n..]) {
            let y = f[0] * x + z[0];
            z[0] = f[1] * x - f[3] * y + z[1];
            z[1] = f[2] * x - f[4] * y;
            x = y;
        }
        x as f32
    }
}

pub(crate) struct Equalizer {
    rate: u32,
    channels: usize,
    curve: Curve,
    row: Option<Row>,
    /// the curve before, while it gives way, and how far it has
    was: Option<Option<Row>>,
    turned: f32,
}

impl Equalizer {
    pub fn new(rate: u32, channels: usize) -> Equalizer {
        Equalizer { rate, channels, curve: [0; BANDS.len()], row: None, was: None, turned: 0.0 }
    }

    pub fn set(&mut self, curve: Curve) {
        if curve == self.curve {
            return;
        }
        self.curve = curve;
        let row = curve.iter().any(|g| *g != 0).then(|| Row::new(self.rate, self.channels, &curve));
        self.was = Some(std::mem::replace(&mut self.row, row));
        self.turned = 0.0;
    }

    pub fn run(&mut self, out: &mut [f32]) {
        if self.row.is_none() && self.was.is_none() {
            return;
        }
        let step = 1.0 / (self.rate as f32 * TURN);
        for frame in out.chunks_mut(self.channels) {
            for (c, s) in frame.iter_mut().enumerate() {
                let new = self.row.as_mut().map_or(*s, |r| r.sample(c, *s));
                let old = self.was.as_mut().map(|w| w.as_mut().map_or(*s, |r| r.sample(c, *s)));
                *s = old.map_or(new, |old| old + (new - old) * self.turned).clamp(-1.0, 1.0);
            }
            if self.was.is_some() {
                self.turned += step;
                if self.turned >= 1.0 {
                    self.was = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a sine of `hz` comes out, against how it went in.
    fn through(curve: Curve, hz: f64) -> f64 {
        let mut e = Equalizer::new(48_000, 1);
        e.set(curve);
        let mut v: Vec<f32> = (0..96_000).map(|i| (2.0 * PI * hz * f64::from(i) / 48_000.0).sin() as f32 * 0.5).collect();
        e.run(&mut v);
        f64::from(v[48_000..].iter().fold(0f32, |a, s| a.max(s.abs()))) / 0.5
    }

    #[test]
    fn a_raised_band_stands_out_and_the_highest_keeps_its_height() {
        let mut c = [0; 10];
        c[5] = 60; // 1000 Hz, 6 dB
        assert!((through(c, 1000.0) - 1.0).abs() < 0.01, "what is raised most comes out as loud as it went in");
        assert!((through(c, 60.0) - 0.501).abs() < 0.02, "the rest is 6 dB lower");
        c[5] = -60;
        assert!((through(c, 1000.0) - 0.501).abs() < 0.01);
        assert!((through(c, 60.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn every_band_raised_to_the_most_is_no_louder_than_full_scale() {
        for hz in [31.0, 90.0, 700.0, 3000.0, 12_000.0] {
            assert!(through([MOST; 10], hz) <= 1.01, "{hz}");
        }
    }

    #[test]
    fn flat_leaves_every_sample_and_a_change_makes_no_click() {
        let mut e = Equalizer::new(48_000, 2);
        let sound: Vec<f32> = (0..9600).map(|i| (f64::from(i / 2) * 2.0 * PI * 200.0 / 48_000.0).sin() as f32 * 0.5).collect();
        let mut v = sound.clone();
        e.run(&mut v);
        assert_eq!(v, sound);
        e.set([MOST, MOST, MOST, 0, 0, 0, 0, 0, 0, 0]);
        e.run(&mut v);
        let steps = v.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0f32, f32::max);
        let before = sound.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0f32, f32::max);
        assert!(steps < before * 2.0, "{steps} beside {before}");
        e.set([0; 10]);
        e.run(&mut v);
        let mut v = sound.clone();
        e.run(&mut v);
        assert_eq!(v, sound, "flat again");
    }
}
