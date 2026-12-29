//! Speech faster or slower at its own pitch (music.md, Podcasts): pieces of
//! the sound laid over each other where they fit best (WSOLA). Each round
//! gives `PIECE - OVER` and moves on by that much times the speed; where the
//! next piece begins is looked for within `LOOK`, so that voices meet in step.
const PIECE_MS: usize = 60;
const OVER_MS: usize = 10;
const LOOK_MS: usize = 15;

/// The speeds there are, in hundredths.
pub const SPEED_LEAST: u32 = 50;
pub const SPEED_MOST: u32 = 300;

pub struct Stretch {
    ch: usize,
    speed: u64,
    piece: usize,
    over: usize,
    look: usize,
    /// what is not used up yet, interleaved
    buf: Vec<f32>,
    /// the end of the piece before, to go over into the next
    tail: Vec<f32>,
    /// hundredths of a frame still to move on by
    rest: u64,
    fed: u64,
    given: u64,
}

impl Stretch {
    /// `speed` in hundredths; `channels` and `rate` as at the output.
    pub fn new(speed: u32, rate: u32, channels: usize) -> Stretch {
        let of = |ms: usize| (rate as usize * ms / 1000).max(1);
        let speed = u64::from(speed.clamp(SPEED_LEAST, SPEED_MOST));
        Stretch { ch: channels.max(1), speed, piece: of(PIECE_MS), over: of(OVER_MS), look: of(LOOK_MS), buf: Vec::new(), tail: Vec::new(), rest: 0, fed: 0, given: 0 }
    }

    /// Where within `look` the piece fits the end of the one before.
    fn fits(&self) -> usize {
        let one = |s: &[f32]| -> Vec<f32> { s.chunks_exact(self.ch).map(|f| f.iter().sum()).collect() };
        let (tail, ahead) = (one(&self.tail), one(&self.buf[..(self.look + self.over) * self.ch]));
        let mut best = (0, f32::MIN);
        for at in 0..self.look {
            let (mut like, mut loud) = (0f32, 1e-9f32);
            for (a, b) in tail.iter().zip(&ahead[at..]) {
                like += a * b;
                loud += b * b;
            }
            let like = like / loud.sqrt();
            if like > best.1 {
                best = (at, like);
            }
        }
        best.0
    }

    fn round(&mut self, out: &mut Vec<f32>) {
        let (ch, step) = (self.ch, self.piece - self.over);
        let at = if self.tail.is_empty() {
            self.tail = self.buf[..self.over * ch].to_vec();
            0
        } else {
            self.fits()
        };
        let piece = &self.buf[at * ch..(at + self.piece) * ch];
        for (i, (old, new)) in self.tail.iter().zip(piece).enumerate() {
            let x = (i / ch) as f32 / self.over as f32;
            out.push(old * (1.0 - x) + new * x);
        }
        out.extend_from_slice(&piece[self.over * ch..step * ch]);
        self.tail.clear();
        self.tail.extend_from_slice(&piece[step * ch..]);
        self.given += step as u64;
        let on = self.rest + step as u64 * self.speed;
        self.rest = on % 100;
        self.buf.drain(..((on / 100) as usize * ch).min(self.buf.len()));
    }

    /// The frames one round looks at and moves over.
    fn needs(&self) -> usize {
        (self.piece + self.look).max(((self.piece - self.over) as u64 * self.speed / 100) as usize + 1)
    }

    pub fn process(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        self.fed += (sound.len() / self.ch) as u64;
        self.buf.extend_from_slice(sound);
        while self.buf.len() >= self.needs() * self.ch {
            self.round(out);
        }
    }

    /// The end: as long as what came in says, to the frame.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let all = self.fed * 100 / self.speed;
        while self.given < all {
            self.buf.resize(self.needs() * self.ch, 0.0);
            self.round(out);
        }
        out.truncate(out.len() - ((self.given - all) as usize * self.ch).min(out.len()));
        self.given = all;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn said(speed: u32, ch: usize, secs: f32, hz: f32) -> Vec<f32> {
        let sound: Vec<f32> = (0..(secs * RATE as f32) as usize).flat_map(|i| vec![0.5 * (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin(); ch]).collect();
        let (mut s, mut out) = (Stretch::new(speed, RATE, ch), Vec::new());
        for part in sound.chunks(1000 * ch) {
            s.process(part, &mut out);
        }
        s.flush(&mut out);
        out
    }

    #[test]
    fn it_is_as_long_as_the_speed_says_and_at_its_own_pitch_without_a_click() {
        for (speed, ch) in [(50, 1), (80, 2), (100, 2), (125, 2), (150, 1), (200, 2), (300, 2)] {
            let out = said(speed, ch, 2.0, 220.0);
            let frames = out.len() / ch;
            assert_eq!(frames as u64, 96_000 * 100 / u64::from(speed), "{speed}");
            let left: Vec<f32> = out.iter().step_by(ch).copied().take(frames - RATE as usize / 10).collect();
            // as many swings a second as before
            let ups = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / (left.len() as f32 / RATE as f32);
            assert!((ups - 220.0).abs() < 5.0, "{speed}: {ups} Hz");
            // no jump beyond what the tone itself makes in a frame, and no hole
            let most = left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(most < 0.03, "{speed}: a click of {most}");
            assert!(left.chunks(RATE as usize / 100).all(|c| c.iter().any(|s| s.abs() > 0.3)), "{speed}: a hole");
        }
    }

    #[test]
    fn the_shortest_sound_and_none_end_in_time() {
        assert!(said(150, 2, 0.0, 220.0).is_empty());
        assert_eq!(said(200, 2, 0.01, 220.0).len(), 480);
    }
}
