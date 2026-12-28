//! How long a stretch of sound Qwen3-ASR is given at once (its languages are the runtime's: `commonty_ai_runtime::asr_lang`).
pub use commonty_ai_runtime::asr_lang::{code_of, name_of, supports, LANGUAGES};

/// The longest stretch given to the model at once, and how far from it a cut may be looked for.
const WINDOW: usize = 28 * 16_000;
const LOOK: usize = 3 * 16_000;

/// The stretches `pcm` is given in: all of it when it is short, otherwise cut at the quietest place
/// within three seconds before each limit, so that a word is not cut through.
pub fn windows(pcm: &[f32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < pcm.len() {
        let end = start + WINDOW;
        if end >= pcm.len() {
            out.push((start, pcm.len()));
            break;
        }
        // the quietest 50 ms in the last LOOK before the limit
        let from = end - LOOK;
        let step = 800;
        let mut best = (f32::MAX, end);
        let mut at = from;
        while at + step <= end {
            let e: f32 = pcm[at..at + step].iter().map(|s| s * s).sum();
            if e < best.0 {
                best = (e, at + step / 2);
            }
            at += step / 2;
        }
        out.push((start, best.1));
        start = best.1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_recording_is_one_window_and_a_long_one_is_cut_in_a_quiet_place() {
        assert_eq!(windows(&vec![0.1; 16_000 * 10]), [(0, 160_000)]);
        // 60 s of a tone with a silence at 26.5 s: the cut falls in it
        let mut pcm = vec![0.3f32; 16_000 * 60];
        for s in &mut pcm[(26.2 * 16_000.0) as usize..(26.8 * 16_000.0) as usize] {
            *s = 0.0;
        }
        let w = windows(&pcm);
        assert_eq!(w.len(), 3);
        assert!((26.2 * 16_000.0..26.8 * 16_000.0).contains(&(w[0].1 as f32)), "{:?}", w);
        // no sample is lost or doubled
        assert_eq!(w[0].0, 0);
        assert!(w.windows(2).all(|p| p[0].1 == p[1].0));
        assert_eq!(w.last().unwrap().1, pcm.len());
        assert!(w.iter().all(|(a, b)| b - a <= 28 * 16_000));
    }
}
