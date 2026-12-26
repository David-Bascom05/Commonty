//! Where speech ends, by loudness over the room's noise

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
