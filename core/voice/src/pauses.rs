//! Where a dictation that is being spoken can be taken in pieces (docs/design/dictation.md, Written while it is spoken): the
//! loudness of each moment against how loud this person speaks. A piece ends where the person paused, and what is quiet
//! after the last word is left out. Decided only by what has been said, so the pieces are the same however the sound arrives.
use crate::audio::RATE;

/// Loudness is looked at 20 ms at a time.
const FRAME: usize = RATE as usize / 50;
/// This much quieter than the person's loud moments (in decibels) is no speech.
const QUIET: usize = 35;
/// What is kept after the last loud moment: a soft ending is quieter than a word.
const AFTER: usize = FRAME * 7;
/// The least that must have been heard after the last loud moment.
const SOFT: usize = FRAME * 3;
/// What is kept before the first loud moment after a pause.
const BEFORE: usize = FRAME * 15;
/// A piece this long ends at the next pause of `PAUSE`; one of `LONGEST` ends at its quietest moment since `LOOK` before.
const SOON: usize = RATE as usize * 12;
const PAUSE: usize = FRAME * 25;
const LONGEST: usize = RATE as usize * 20;
const LOOK: usize = RATE as usize * 5;
/// The same for an engine that begins anew with each answer: the shorter a piece, the less there is to do again (`Pauses::short`).
const SHORT_SOON: usize = RATE as usize * 5;
const SHORT_PAUSE: usize = FRAME * 15;
const SHORT_LONGEST: usize = RATE as usize * 11;

/// Samples from `.0` to `.1` of the recording.
pub type Piece = (usize, usize);

pub struct Pauses {
    /// from what length a piece ends at a pause, how long that pause is, and the longest a piece gets
    soon: usize,
    pause: usize,
    longest: usize,
    /// how many frames were as loud as this, in decibels above the softest there is
    heard: [u32; 128],
    frames: usize,
    /// up to where the sound was looked at
    at: usize,
    /// where the piece that is spoken now begins, and where its last loud moment ended (none yet: only quiet since the last piece)
    start: usize,
    loud: Option<usize>,
    /// where the last loud moment of all ended
    last: Option<usize>,
    /// the last place where the person stopped for a moment, since the last piece
    rest: Option<usize>,
    /// how loud each frame of this piece was
    piece: Vec<u8>,
    ended: Vec<Piece>,
}

impl Default for Pauses {
    fn default() -> Self {
        Pauses { soon: SOON, pause: PAUSE, longest: LONGEST, heard: [0; 128], frames: 0, at: 0, start: 0, loud: None, last: None, rest: None, piece: Vec::new(), ended: Vec::new() }
    }
}

fn decibels(frame: &[f32]) -> usize {
    let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
    (10.0 * (power + 1e-12).log10() + 120.0).clamp(0.0, 127.0) as usize
}

impl Pauses {
    /// How loud this person's loud moments are: a tenth of all moments are louder. A clap does not move it.
    fn loudness(&self) -> usize {
        let mut above = 0;
        (0..128).rev().find(|&d| {
            above += self.heard[d] as usize;
            above * 10 > self.frames
        }).unwrap_or(0)
    }

    /// From now on the pieces are short ones.
    pub fn short(&mut self) {
        (self.soon, self.pause, self.longest) = (SHORT_SOON, SHORT_PAUSE, SHORT_LONGEST);
    }

    /// Looks at what was said since the last time; `all` is the recording from its beginning.
    pub fn hear(&mut self, all: &[f32]) {
        while self.at + FRAME <= all.len() {
            let level = decibels(&all[self.at..self.at + FRAME]);
            self.heard[level] += 1;
            self.frames += 1;
            let begin = self.at;
            self.at += FRAME;
            if level + QUIET >= self.loudness() {
                if self.loud.is_none() {
                    // the pause before a piece is no part of it
                    self.start = self.start.max(begin.saturating_sub(BEFORE));
                    self.piece = vec![level as u8; (begin - self.start) / FRAME];
                }
                self.loud = Some(self.at);
                self.last = self.loud;
            }
            if self.loud.is_some() {
                self.piece.push(level as u8);
            }
            let Some(loud) = self.loud else { continue };
            if self.at == loud + AFTER {
                self.rest = Some(self.at);
            }
            let long = self.at - self.start;
            if long >= self.soon && self.at - loud >= self.pause {
                self.end(loud + AFTER);
            } else if long >= self.longest {
                // the quietest 200 ms of the last seconds
                let first = self.piece.len() - LOOK / FRAME;
                let sum = |i: usize| self.piece[i..i + 10].iter().map(|l| *l as u32).sum::<u32>();
                let quietest = (first..self.piece.len() - 10).min_by_key(|i| sum(*i)).unwrap_or(first);
                let left = self.piece.len() - quietest - 5;
                let levels = self.piece.split_off(quietest + 5);
                self.end(self.at - left * FRAME);
                // the rest of what was looked at is the next piece's
                self.loud = (loud > self.start).then_some(loud);
                self.piece = levels;
            }
        }
    }

    fn end(&mut self, at: usize) {
        self.ended.push((self.start, at));
        self.start = at;
        self.loud = None;
        self.rest = self.rest.filter(|r| *r > at);
        self.piece.clear();
    }

    /// Ends the piece that is being spoken at `at`, a pause in it: the caller knows that a sentence ended there. False if it has ended
    /// before that already.
    pub fn end_at(&mut self, at: usize) -> bool {
        let Some(loud) = self.loud.filter(|_| at > self.start && at <= self.at && (at - self.start).is_multiple_of(FRAME)) else { return false };
        let levels = self.piece.split_off((at - self.start) / FRAME);
        self.end(at);
        self.loud = (loud > at).then_some(loud);
        if self.loud.is_some() {
            self.piece = levels;
        }
        true
    }

    /// How much of what was looked at is quiet since the last loud moment; none before the first.
    pub fn quiet(&self) -> Option<usize> {
        self.last.map(|l| self.at - l)
    }

    /// The pieces that nothing more is added to.
    pub fn ended(&self) -> &[Piece] {
        &self.ended
    }

    /// The piece that is being spoken, up to its last word when the person has paused, or up to `len`, all there is.
    pub fn speaking(&self, len: usize) -> Option<Piece> {
        self.loud.map(|l| (self.start, (l + AFTER).min(len)))
    }

    /// Whether an answer for `piece` has every word of the piece that is being spoken: only quiet came after it.
    pub fn has_all(&self, piece: Piece) -> bool {
        self.loud.is_some_and(|l| piece.0 == self.start && piece.1 >= l + SOFT)
    }

    /// The piece that is being spoken, up to the last place where the person stopped for a moment.
    pub fn rested(&self) -> Option<Piece> {
        self.rest.map(|r| (self.start, r))
    }

    /// Whether the person has stopped speaking for a moment.
    pub fn paused(&self) -> bool {
        self.loud.is_some_and(|l| self.at >= l + AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: usize = RATE as usize;

    /// speech-like: loud and soft by turns, never as quiet as a pause
    fn speech(seconds: f32) -> Vec<f32> {
        (0..(seconds * S as f32) as usize).map(|i| (if (i / 2400) % 2 == 0 { 0.3 } else { 0.03 }) * (i as f32 * 0.3).sin()).collect()
    }
    fn quiet(seconds: f32) -> Vec<f32> {
        (0..(seconds * S as f32) as usize).map(|i| 0.0005 * (i as f32 * 0.7).sin()).collect()
    }
    fn pieces(pcm: &[f32], step: usize) -> Vec<Piece> {
        let mut p = Pauses::default();
        let mut at = 0;
        while at < pcm.len() {
            at = (at + step).min(pcm.len());
            p.hear(&pcm[..at]);
        }
        p.ended().iter().copied().chain(p.speaking(pcm.len())).collect()
    }
    fn near(a: usize, seconds: f32) -> bool {
        (a as f32 / S as f32 - seconds).abs() < 0.25
    }

    #[test]
    fn how_long_it_is_quiet_counts_from_the_last_word_also_after_a_piece_has_ended() {
        let mut p = Pauses::default();
        assert_eq!(p.quiet(), None);
        let pcm = [quiet(1.0), speech(14.0), quiet(4.0), speech(1.0)].concat();
        p.hear(&pcm[..15 * S]);
        assert!(p.quiet().unwrap() < S / 5);
        p.hear(&pcm[..19 * S]);
        assert!(!p.ended().is_empty() && near(p.quiet().unwrap(), 4.0), "{:?}", p.quiet());
        p.hear(&pcm);
        assert!(p.quiet().unwrap() < S / 5);
    }

    #[test]
    fn the_quiet_after_the_last_word_is_left_out() {
        let p = pieces(&[speech(3.0), quiet(2.0)].concat(), 320);
        assert_eq!(p.len(), 1);
        assert!(p[0].0 == 0 && p[0].1 > 3 * S && near(p[0].1, 3.1), "{p:?}");
        let mut q = Pauses::default();
        q.hear(&[speech(3.0), quiet(2.0)].concat());
        assert!(q.has_all((0, 3 * S + S / 10)) && !q.has_all((0, 3 * S)) && !q.has_all((S, 4 * S)));
        // still speaking: all there is
        assert_eq!(pieces(&speech(3.03), 320), [(0, speech(3.03).len())]);
    }

    #[test]
    fn long_speech_is_cut_at_a_pause_and_the_pause_is_in_no_piece() {
        let pcm = [speech(5.0), quiet(1.0), speech(8.0), quiet(3.0), speech(4.0)].concat();
        let p = pieces(&pcm, 320);
        assert_eq!(p.len(), 2, "not at the first pause, which is early: {p:?}");
        assert!(near(p[0].1, 14.1) && near(p[1].0, 16.8) && p[1].1 == pcm.len(), "{p:?}");
    }

    #[test]
    fn speech_without_a_pause_is_cut_at_its_quietest_moment_and_nothing_is_lost() {
        let mut pcm = speech(50.0);
        for s in &mut pcm[15 * S..15 * S + S / 5] {
            *s *= 0.1;
        }
        let p = pieces(&pcm, 320);
        assert!(near(p[0].1, 15.1), "{p:?}");
        assert!(p.windows(2).all(|w| w[0].1 == w[1].0) && p[0].0 == 0 && p.last().unwrap().1 == pcm.len(), "{p:?}");
        assert!(p.iter().all(|(a, b)| b - a <= LONGEST), "{p:?}");
    }

    #[test]
    fn a_piece_can_be_ended_at_an_earlier_pause_and_the_rest_goes_on() {
        let pcm = [speech(3.0), quiet(0.3), speech(3.0), quiet(0.3), speech(9.0), quiet(1.0)].concat();
        let mut p = Pauses::default();
        p.hear(&pcm[..3 * S + S / 4]);
        let first = p.speaking(pcm.len()).unwrap();
        assert!(p.paused());
        p.hear(&pcm[..5 * S]);
        assert_eq!(p.rested(), Some(first));
        assert!(p.end_at(first.1) && !p.end_at(first.1));
        assert_eq!(p.rested(), None);
        assert_eq!((p.ended(), p.speaking(5 * S)), (&[first][..], Some((first.1, 5 * S))));
        // the next piece's own length counts from there: 12 s and a pause
        p.hear(&pcm);
        assert_eq!(p.ended().len(), 2);
        assert!(near(p.ended()[1].1, 15.7), "{:?}", p.ended());
        // ended in the pause itself: nothing is being spoken
        let mut q = Pauses::default();
        q.hear(&pcm[..3 * S + S / 4]);
        let end = q.speaking(pcm.len()).unwrap().1;
        assert!(q.end_at(end));
        assert_eq!(q.speaking(pcm.len()), None);
    }

    #[test]
    fn the_pieces_are_the_same_however_the_sound_arrives() {
        let pcm = [quiet(1.0), speech(13.0), quiet(0.6), speech(25.0), quiet(1.0), speech(2.0), quiet(0.5)].concat();
        let whole = pieces(&pcm, pcm.len());
        assert!(whole.len() >= 3, "{whole:?}");
        for step in [160, 320, 1111, 16_000] {
            assert_eq!(pieces(&pcm, step), whole, "{step}");
        }
    }

    #[test]
    fn a_soft_word_a_clap_a_noisy_room_and_silence_lose_nothing() {
        // a clap before soft speech does not make the speech quiet
        let soft: Vec<f32> = speech(4.0).iter().map(|s| s * 0.05).collect();
        let p = pieces(&[vec![0.9; S / 20], soft].concat(), 320);
        assert_eq!(p.last().unwrap().1, 4 * S + S / 20);
        // a room as loud as a tenth of the speech: no pause is found, all is kept
        let room: Vec<f32> = quiet(3.0).iter().map(|s| s * 60.0).collect();
        let pcm = [speech(2.0), room].concat();
        assert_eq!(pieces(&pcm, 320), [(0, pcm.len())]);
        assert_eq!(pieces(&vec![0.0; 4 * S], 320), [(0, 4 * S)]);
        assert_eq!(pieces(&[0.1; 100], 320), []);
    }
}
