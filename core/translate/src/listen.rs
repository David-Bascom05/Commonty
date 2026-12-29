//! The listening half: one stream that is never cut, for a recogniser is
//! worst at a beginning. Only its words are cut into lines.

use crate::audio::{self, RATE};
use crate::{text, Error, Lang};
use zeroize::Zeroize;

/// Writes as it hears, and never changes what it wrote
pub trait Recogniser: Send {
    /// The words that this new sound, right after the last, brought out
    fn hear(&mut self, pcm: &[i16]) -> Result<String, Error>;
    /// Nothing more is coming: what is held back comes out, and the next
    /// sound begins afresh
    fn finish(&mut self) -> Result<String, Error>;
    /// It says itself, by writing nothing, when nobody speaks: how loud the
    /// sound is then does not matter
    fn pause(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub line: u64,
    pub lang: Lang,
    pub text: String,
    /// the line is over
    pub last: bool,
}

/// Silence that ends a line
const PAUSE_MS: usize = 640;
/// While words still come nobody has paused, however quiet it sounds: a voice
/// across the table can lie under the noise threshold
const WORDLESS_MS: usize = 480;
/// Silence after which the recogniser is given more of it at once: it writes
/// the last word only when it has heard on, and would wait for that as long
/// as it takes to come. Shorter, and it falls inside words
const SETTLE_MS: usize = 480;
/// What the recogniser takes at once, and the most of these it is given
const BLOCK: usize = RATE * 480 / 1000;
const BLOCKS: usize = 5;
/// Words after which a line ends at the next mark, and at any word
const LONG: usize = 24;
const LONGEST: usize = 48;

pub struct Follower {
    asr: Box<dyn Recogniser>,
    noise: audio::Noise,
    /// samples since the last sound, and since the recogniser last wrote
    quiet: usize,
    wordless: usize,
    /// how much of the silence it was given is still to come from the microphone
    ahead: usize,
    text: String,
    /// how much of `text` was in a phrase already
    given: usize,
    line: u64,
}

impl Follower {
    pub fn new(asr: Box<dyn Recogniser>) -> Self {
        Follower { asr, noise: audio::Noise::default(), quiet: 0, wordless: 0, ahead: 0, text: String::new(), given: 0, line: 0 }
    }

    pub fn into_recogniser(self) -> Box<dyn Recogniser> {
        self.asr
    }

    /// Hears `pcm` and zeroes it. A phrase, if anything is new.
    pub fn hear(&mut self, pcm: &mut [i16], end: bool) -> Result<Option<Phrase>, Error> {
        let had = self.text.len();
        if !pcm.is_empty() {
            let new = self.write(pcm);
            pcm.zeroize();
            let new = new?;
            if !new.trim().is_empty() {
                self.wordless = 0;
            }
            self.text += &new;
        }
        if end {
            self.text += &self.asr.finish()?;
        }
        if self.text.trim().is_empty() {
            return Ok(None);
        }
        let cut = self.cut(end);
        if cut.is_none() && self.text.len() == had {
            return Ok(None);
        }
        let rest = cut.map(|at| self.text.split_off(at.min(self.text.len())));
        let text = self.text.trim().to_string();
        let phrase = Phrase { line: self.line, lang: text::detect(&text), text, last: rest.is_some() };
        if let Some(rest) = rest {
            self.text = rest;
            self.line += 1;
            self.given = 0;
        } else {
            self.given = self.text.len();
        }
        Ok(Some(phrase))
    }

    /// What the recogniser writes on hearing `pcm`
    fn write(&mut self, pcm: &[i16]) -> Result<String, Error> {
        self.noise.hear(pcm);
        let threshold = self.noise.threshold();
        let had = self.quiet;
        match audio::speech_end(pcm, threshold) {
            Some(at) => self.quiet = pcm.len() - at,
            None => self.quiet += pcm.len(),
        }
        self.wordless += pcm.len();
        // it had this much silence already. A voice across the table can lie
        // under the threshold: anything near it is heard
        if self.ahead >= pcm.len() && audio::speech_end(pcm, threshold / 2.0).is_none() {
            self.ahead -= pcm.len();
            return Ok(String::new());
        }
        self.ahead = 0;
        let mut new = self.asr.hear(pcm)?;
        let settle = RATE * SETTLE_MS / 1000;
        if had < settle && self.quiet >= settle && !self.asr.pause() {
            // the room's own silence, as it will go on
            let mut silence: Vec<i16> = pcm.iter().copied().cycle().take(BLOCK).collect();
            for n in 1..=BLOCKS {
                let late = self.asr.hear(&silence);
                self.ahead += BLOCK;
                let late = late.inspect_err(|_| silence.zeroize())?;
                new += &late;
                if n > 1 && late.trim().is_empty() {
                    break;
                }
            }
            silence.zeroize();
        }
        Ok(new)
    }

    /// Where the words so far end a line, in bytes, if they do
    fn cut(&self, end: bool) -> Option<usize> {
        let ms = |samples: usize| samples * 1000 / RATE;
        let silent = ms(self.quiet) >= PAUSE_MS || (self.asr.pause() && ms(self.wordless) >= PAUSE_MS);
        if end || (silent && ms(self.wordless) >= WORDLESS_MS) {
            return Some(self.text.len());
        }
        let units = text::units(&self.text);
        if units.len() < LONG {
            return None;
        }
        // the last mark that leaves a line worth having before it, and no word
        // after it that was given as this line's: it would be said twice
        let mut at = self.text.len() - self.text.trim_start().len();
        let mut mark = None;
        for (i, unit) in units.iter().enumerate() {
            at += unit.len();
            if i + 1 >= LONG / 2 && at >= self.given && text::ends_clause(unit) {
                mark = Some(at);
            }
        }
        mark.or((units.len() >= LONGEST).then_some(self.text.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a unit of a script for each 200 ms of sound that is not nothing
    struct Writer(Vec<String>, usize, usize);
    impl Recogniser for Writer {
        fn hear(&mut self, pcm: &[i16]) -> Result<String, Error> {
            self.1 += pcm.iter().filter(|s| **s != 0).count();
            let upto = (self.1 / (RATE / 5)).min(self.0.len());
            let new = self.0[self.2.min(upto)..upto].concat();
            self.2 = self.2.max(upto);
            Ok(new)
        }
        fn finish(&mut self) -> Result<String, Error> {
            Ok(String::new())
        }
    }

    fn lines(script: &str, mut sound: Vec<i16>) -> Vec<String> {
        let mut f = Follower::new(Box::new(Writer(text::units(script), 0, 0)));
        let mut out = Vec::new();
        let mut given = String::new();
        for chunk in sound.chunks_mut(RATE / 4) {
            if let Some(p) = f.hear(chunk, false).unwrap() {
                assert_eq!(p.line, out.len() as u64);
                // the words a line was given stay in it: they may be translated already
                assert!(p.text.starts_with(&given), "{given:?} became {:?}", p.text);
                given = p.text.clone();
                if p.last {
                    given.clear();
                    out.push(p.text);
                }
            }
        }
        assert!(sound.iter().all(|s| *s == 0), "heard sound is zeroed");
        out
    }

    /// Writes a block's words when it has heard the block after it, as the real one
    struct Late(Writer, usize, usize);
    impl Recogniser for Late {
        fn hear(&mut self, pcm: &[i16]) -> Result<String, Error> {
            let mut new = String::new();
            for s in pcm {
                self.1 += 1;
                self.2 += usize::from(*s != 0);
                if self.1 % BLOCK == 0 {
                    new += &self.0.hear(&[])?;
                    self.0 .1 = self.2;
                }
            }
            Ok(new)
        }
        fn finish(&mut self) -> Result<String, Error> {
            Ok(String::new())
        }
    }

    /// The lines with the time each was over
    fn late(script: &str, mut sound: Vec<i16>) -> Vec<(usize, String)> {
        let mut f = Follower::new(Box::new(Late(Writer(text::units(script), 0, 0), 0, 0)));
        let mut out = Vec::new();
        for (i, chunk) in sound.chunks_mut(RATE * 80 / 1000).enumerate() {
            if let Some(p) = f.hear(chunk, false).unwrap().filter(|p| p.last) {
                out.push(((i + 1) * 80, p.text));
            }
        }
        out
    }

    #[test]
    fn a_line_is_over_soon_after_its_last_word() {
        let script = "你好，请问附近有没有地铁站";
        // wherever in a block it falls
        for before in (0..480).step_by(40) {
            let sound = [vec![0; RATE * before / 1000], voice(2_600, 3000)].concat();
            let got = late(script, sound);
            assert_eq!(got.len(), 1, "{got:?}");
            assert_eq!(got[0].1, script);
            assert!(got[0].0 <= before + 2_600 + SETTLE_MS + WORDLESS_MS + 80, "{before}: {got:?}");
        }
    }

    #[test]
    fn a_low_voice_right_after_a_loud_one_is_heard_whole() {
        let script = "我们明天早上九点见面好吗我可以";
        // the second begins in the silence that was given ahead, under the noise threshold
        let mut sound = voice(2_000, 3000);
        sound.truncate(RATE * 2_600 / 1000);
        sound.extend(voice(1_000, 10));
        let got = late(script, sound);
        assert_eq!(got.iter().map(|g| g.1.as_str()).collect::<String>(), script);
        assert!(got.len() <= 2, "{got:?}");
    }

    fn voice(ms: usize, loud: i16) -> Vec<i16> {
        let mut pcm: Vec<i16> = (0..ms * RATE / 1000).map(|i| if i / 40 % 2 == 0 { loud } else { -loud }).collect();
        pcm.extend(vec![0; RATE * 2]);
        pcm
    }

    #[test]
    fn long_talk_is_cut_at_a_mark_and_loses_nothing() {
        let script = "我们明天早上九点见面好吗，如果你来不了就先给我打一个电话，然后我们再说别的事情。那就这样吧";
        let got = lines(script, voice(9_000, 3000));
        assert!(got.len() >= 2 && got[0].ends_with('，'), "{got:?}");
        assert_eq!(got.concat(), script);
    }

    #[test]
    fn a_mark_found_too_late_waits_for_the_next() {
        // the first comma is given before the line is long, the second is new
        let script = "我们明天早上九点见面好吗，如果你来不了就先给我打一个电话然后我们再说，别的事情以后再谈也可以的";
        let got = lines(script, voice(11_000, 3000));
        assert!(got[0].ends_with("再说，"), "{got:?}");
        assert_eq!(got.concat(), script);
    }

    #[test]
    fn a_voice_under_the_noise_is_not_cut_word_by_word() {
        let script = "这样的话我们可以安排到晚上吗";
        assert_eq!(lines(script, voice(3_000, 1)), [script]);
    }
}
