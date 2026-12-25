//! Sample rate conversion to the device's rate, and channels to its count.
//! A windowed-sinc polyphase filter (32 taps, 256 phases interpolated),
//! stepped by exact integer ratio so long tracks do not drift.
const HALF: usize = 16;
const TAPS: usize = 2 * HALF;
const PHASES: usize = 256;

pub struct Resampler {
    ch: usize,
    /// input frames per output frame, as `step / den`
    step: u64,
    den: u64,
    table: Vec<f32>,
    /// input frames kept, interleaved; `buf[0]` is input frame `base`
    buf: Vec<f32>,
    base: i64,
    /// the next output's position in input frames: `at + frac / den`
    at: i64,
    frac: u64,
    fed: i64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Resampler {
        let g = gcd(u64::from(from), u64::from(to)).max(1);
        let (step, den) = (u64::from(from) / g, u64::from(to) / g);
        // the cutoff sits below the lower of the two Nyquist rates
        let fc = (f64::from(to) / f64::from(from)).min(1.0) * 0.95;
        let mut table = vec![0f32; (PHASES + 1) * TAPS];
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row = &mut table[p * TAPS..(p + 1) * TAPS];
            let mut sum = 0.0;
            for (j, c) in row.iter_mut().enumerate() {
                let d = j as f64 - (HALF as f64 - 1.0) - frac;
                let x = d / HALF as f64;
                let w = if x.abs() >= 1.0 { 0.0 } else { 0.42 + 0.5 * (std::f64::consts::PI * x).cos() + 0.08 * (2.0 * std::f64::consts::PI * x).cos() };
                let s = if d == 0.0 { 1.0 } else { (std::f64::consts::PI * fc * d).sin() / (std::f64::consts::PI * fc * d) };
                let v = fc * s * w;
                *c = v as f32;
                sum += v;
            }
            for c in row.iter_mut() {
                *c = (f64::from(*c) / sum) as f32;
            }
        }
        // the frames before the first are silence
        let buf = vec![0f32; HALF * channels];
        Resampler { ch: channels, step, den, table, buf, base: -(HALF as i64), at: 0, frac: 0, fed: 0 }
    }

    /// Whether the rates differ at all.
    pub fn needed(from: u32, to: u32) -> bool {
        from != to
    }

    /// Feed interleaved input; converted frames are appended to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.buf.extend_from_slice(input);
        self.fed += (input.len() / self.ch) as i64;
        self.run(out, self.fed);
    }

    /// The input has ended: give out what is left.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        self.buf.extend(std::iter::repeat_n(0.0, HALF * self.ch));
        let end = self.fed;
        self.run(out, end);
    }

    fn run(&mut self, out: &mut Vec<f32>, limit: i64) {
        let have = self.base + (self.buf.len() / self.ch) as i64;
        let ch = self.ch;
        while self.at + (HALF as i64) < have && self.at < limit {
            let pf = self.frac as f64 * PHASES as f64 / self.den as f64;
            let p0 = (pf as usize).min(PHASES - 1);
            let a = (pf - p0 as f64) as f32;
            let r0 = &self.table[p0 * TAPS..(p0 + 1) * TAPS];
            let r1 = &self.table[(p0 + 1) * TAPS..(p0 + 2) * TAPS];
            let first = (self.at - HALF as i64 + 1 - self.base) as usize;
            for c in 0..ch {
                let mut acc = 0f32;
                for j in 0..TAPS {
                    let k = r0[j] + (r1[j] - r0[j]) * a;
                    acc += self.buf[(first + j) * ch + c] * k;
                }
                out.push(acc);
            }
            self.frac += self.step;
            self.at += (self.frac / self.den) as i64;
            self.frac %= self.den;
        }
        // drop the frames no later output reaches
        let keep_from = self.at - HALF as i64 + 1;
        if keep_from > self.base {
            let drop = ((keep_from - self.base) as usize).min(self.buf.len() / ch);
            self.buf.drain(..drop * ch);
            self.base += drop as i64;
        }
    }
}

/// Map interleaved frames from `from` channels to `to`: mono to both
/// sides, more to fewer by the front pair (with the centre folded in).
pub fn channels(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    if from == to {
        out.extend_from_slice(input);
        return;
    }
    for f in input.chunks_exact(from) {
        let (l, r) = match from {
            1 => (f[0], f[0]),
            2 => (f[0], f[1]),
            _ => (f[0] + std::f32::consts::FRAC_1_SQRT_2 * f[2], f[1] + std::f32::consts::FRAC_1_SQRT_2 * f[2]),
        };
        match to {
            1 => out.push(0.5 * (l + r)),
            _ => {
                out.push(l);
                out.push(r);
                out.extend(std::iter::repeat_n(0.0, to - 2));
            }
        }
    }
}
