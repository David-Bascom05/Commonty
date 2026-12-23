//! Where speech starts and where it pauses, by loudness over the room's
//! noise. A trained detector (Silero, through whisper.cpp) replaces this
//! where the room is noisy (docs/design/translator.md, Custom work).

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

    /// The threshold for a whole recording: from its quieter tenth
    pub fn of(pcm: &[i16]) -> f32 {
        let mut levels: Vec<f32> = pcm.chunks_exact(FRAME).map(rms).collect();
        levels.sort_by(f32::total_cmp);
        let floor = levels.get(levels.len() / 10).copied().unwrap_or(0.0);
        (floor * OVER).clamp(QUIETEST, LOUDEST)
    }
}

/// The first sample of the first frame louder than `threshold`
pub fn speech_start(pcm: &[i16], threshold: f32) -> Option<usize> {
    pcm.chunks(FRAME).position(|f| rms(f) > threshold).map(|i| i * FRAME)
}

/// The end of the last loud frame
pub fn speech_end(pcm: &[i16], threshold: f32) -> Option<usize> {
    let last = pcm.chunks(FRAME).rposition(|f| rms(f) > threshold)?;
    Some(((last + 1) * FRAME).min(pcm.len()))
}

/// Where the first pause of `ms` after speech is over, if there is one
pub fn pause(pcm: &[i16], threshold: f32, ms: usize) -> Option<usize> {
    let most = (ms * RATE / 1000).div_ceil(FRAME).max(1);
    let (mut quiet, mut spoken) = (0, false);
    for (i, f) in pcm.chunks(FRAME).enumerate() {
        if rms(f) > threshold {
            (quiet, spoken) = (0, true);
        } else {
            quiet += 1;
            if spoken && quiet >= most {
                return Some(((i + 1) * FRAME).min(pcm.len()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_speech_between_silences() {
        for loud in [30, 3000] {
            let mut pcm = vec![0i16; RATE];
            pcm.extend(vec![loud; RATE / 2]);
            pcm.extend(vec![1i16; RATE]);
            let threshold = Noise::of(&pcm);
            assert_eq!(speech_start(&pcm, threshold), Some(RATE));
            assert_eq!(speech_end(&pcm, threshold), Some(RATE + RATE / 2));
            assert_eq!(pause(&pcm, threshold, 600), Some(RATE + RATE / 2 + 600 * RATE / 1000));
            assert_eq!(pause(&pcm, threshold, 1100), None);
            assert_eq!(speech_start(&pcm[..RATE], threshold), None);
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
