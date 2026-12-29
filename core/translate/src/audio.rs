//! Where speech ends, by loudness over the room's noise

use std::collections::VecDeque;

pub const RATE: usize = 16_000;
const FRAME: usize = RATE / 50; // 20 ms
/// Speech is this many times as loud as the noise floor
const OVER: f32 = 4.0;
/// Bounds on the threshold, as RMS of full scale: microphones and rooms
/// differ by tens of decibels
const QUIETEST: f32 = 0.0004;
const LOUDEST: f32 = 0.01;

fn rms(frame: &[i16]) -> f32 {
    let sum: f64 = frame.iter().map(|&s| (s as f64 / 32768.0).powi(2)).sum();
    (sum / frame.len() as f64).sqrt() as f32
}

/// The room's noise floor, followed as audio arrives: it drops at once to a
/// quieter frame and rises slowly, about 1.6 times a second
#[derive(Debug, Clone, Copy)]
pub struct Noise {
    floor: f32,
}

impl Default for Noise {
    fn default() -> Self {
        Noise { floor: LOUDEST / OVER }
    }
}

impl Noise {
    pub fn hear(&mut self, pcm: &[i16]) {
        for frame in pcm.chunks_exact(FRAME) {
            self.floor = rms(frame).min(self.floor * 1.01).max(QUIETEST / OVER);
        }
    }

    /// A frame louder than this is speech
    pub fn threshold(&self) -> f32 {
        (self.floor * OVER).clamp(QUIETEST, LOUDEST)
    }
}

/// Whether voices stand out from the place: how far its loud moments are over
/// its quiet ones while words come. Only levels are kept, no sound
#[derive(Debug, Default)]
pub struct Place {
    levels: VecDeque<f32>,
    /// how many of `levels` came since the last look, and the words of each look
    since: usize,
    words: VecDeque<usize>,
    said: usize,
    /// the last look said otherwise than `noisy`: it takes two in a row
    other: bool,
    pub noisy: bool,
}

/// What it looks at, and how often: ten seconds, every two
const SPAN: usize = 10 * RATE / FRAME;
const LOOK: usize = 2 * RATE / FRAME;
/// Fewer words in that time tell nothing: nobody may be speaking
const WORDS: usize = 5;
/// Decibels between them. Measured with a café mixed in (translator-live.md): 13
/// where a third of the words are misheard, 17 where a sixth are, 22 and more in quiet
const NOISY: f32 = 14.5;
const CLEAR: f32 = 17.0;

impl Place {
    pub fn words(&mut self, new: usize) {
        self.said += new;
    }

    pub fn hear(&mut self, pcm: &[i16]) {
        for frame in pcm.chunks_exact(FRAME) {
            self.levels.push_back(20.0 * rms(frame).max(1e-5).log10());
            self.since += 1;
        }
        while self.levels.len() > SPAN {
            self.levels.pop_front();
        }
        if self.since < LOOK {
            return;
        }
        self.since = 0;
        self.words.push_back(std::mem::take(&mut self.said));
        if self.words.len() > SPAN / LOOK {
            self.words.pop_front();
        }
        if self.levels.len() < SPAN || self.words.iter().sum::<usize>() < WORDS {
            return;
        }
        let mut sorted: Vec<f32> = self.levels.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let (quiet, loud) = (sorted[SPAN / 10], sorted[SPAN * 95 / 100]);
        let now = quiet > 20.0 * QUIETEST.log10() && loud - quiet < if self.noisy { CLEAR } else { NOISY };
        let other = now != self.noisy;
        self.noisy ^= other && self.other;
        self.other = other && !self.other;
    }
}

/// The end of the last loud frame
pub fn speech_end(pcm: &[i16], threshold: f32) -> Option<usize> {
    let last = pcm.chunks(FRAME).rposition(|f| rms(f) > threshold)?;
    Some(((last + 1) * FRAME).min(pcm.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_ends_where_the_last_sound_does() {
        for loud in [30, 3000] {
            let pcm = [vec![1i16; RATE], vec![loud; RATE / 2], vec![1; RATE]].concat();
            let mut noise = Noise::default();
            noise.hear(&pcm[..RATE]);
            assert_eq!(speech_end(&pcm, noise.threshold()), Some(RATE + RATE / 2));
            assert_eq!(speech_end(&pcm[..RATE], noise.threshold()), None);
        }
    }

    #[test]
    fn a_place_is_noisy_while_voices_hardly_stand_out_and_only_if_somebody_speaks() {
        // half a second of voice, half a second of the place
        let turns = |place: &mut Place, voice: i16, room: i16, words: usize| {
            for _ in 0..16 {
                place.words(words);
                place.hear(&[vec![voice; RATE / 2], vec![room; RATE / 2]].concat());
            }
            place.noisy
        };
        let mut place = Place::default();
        assert!(!turns(&mut place, 3000, 100, 2));
        assert!(!turns(&mut place, 3000, 1000, 0), "nobody speaks");
        assert!(turns(&mut place, 3000, 1000, 2));
        assert!(turns(&mut place, 3000, 500, 2), "a little less: it does not come and go");
        assert!(!turns(&mut place, 3000, 300, 2));
        assert!(!turns(&mut place, 12, 3, 2), "a low voice in a silent room");
    }

    #[test]
    fn the_floor_follows_the_room() {
        let mut noise = Noise::default();
        let start = noise.threshold();
        noise.hear(&vec![5; RATE]);
        assert!(noise.threshold() < start / 10.0);
        // a fan comes on: its hum stops counting as speech
        let fan = vec![100; RATE * 6];
        assert!(rms(&fan[..FRAME]) > noise.threshold());
        noise.hear(&fan);
        assert!(rms(&fan[..FRAME]) < noise.threshold());
    }
}
