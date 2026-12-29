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
/// Without a word for so long a line is over however loud it is: in a café
/// nothing ever falls silent. The longest pause between a voice's words that
/// are one line, with what the recogniser takes to write
const SPEECHLESS_MS: usize = 1000;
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
/// So many words in Latin letters after Chinese are no name in it any more
const ANSWER: usize = 3;

pub struct Follower {
    asr: Box<dyn Recogniser>,
    noise: audio::Noise,
    place: audio::Place,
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
        Follower { asr, noise: audio::Noise::default(), place: audio::Place::default(), quiet: 0, wordless: 0, ahead: 0, text: String::new(), given: 0, line: 0 }
    }

    pub fn into_recogniser(self) -> Box<dyn Recogniser> {
        self.asr
    }

    /// Hears `pcm` and zeroes it. The phrases with anything new, the last of
    /// them the line that goes on.
    pub fn hear(&mut self, pcm: &mut [i16], end: bool) -> Result<Vec<Phrase>, Error> {
        if !pcm.is_empty() {
            let new = self.write(pcm);
            pcm.zeroize();
            let new = new?;
            if !new.trim().is_empty() {
                self.wordless = 0;
            }
            self.place.words(text::units(&new).len());
            self.text += &new;
        }
        if end {
            self.text += &self.asr.finish()?;
        }
        let mut phrases = Vec::new();
        while !self.text.trim().is_empty() {
            let (turn, sure) = turn(&self.text);
            let cut = turn.or_else(|| self.cut(end));
            let upto = cut.unwrap_or(sure).min(self.text.len());
            // what was given already stays in this line
            if cut.is_none() && upto <= self.given {
                break;
            }
            let text = self.text[..upto].trim().to_string();
            phrases.push(Phrase { line: self.line, lang: text::detect(&text), text, last: cut.is_some() });
            if cut.is_none() {
                self.given = upto;
                break;
            }
            self.text = self.text.split_off(upto);
            self.line += 1;
            self.given = 0;
        }
        Ok(phrases)
    }

    /// Voices hardly stand out here: much is misheard
    pub fn noisy(&self) -> bool {
        self.place.noisy
    }

    /// What the recogniser writes on hearing `pcm`
    fn write(&mut self, pcm: &[i16]) -> Result<String, Error> {
        self.noise.hear(pcm);
        self.place.hear(pcm);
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
        let silent = ms(self.quiet) >= PAUSE_MS || ms(self.wordless) >= SPEECHLESS_MS || (self.asr.pause() && ms(self.wordless) >= PAUSE_MS);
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

/// Where in a line's words the other person's language begins, in bytes: that
/// is a new line, however short the pause was. And how many of the words are
/// surely this line's: after Chinese, one or two words in Latin letters may be a
/// name in it or the start of an answer, and wait for what follows
fn turn(text: &str) -> (Option<usize>, usize) {
    let mut latin = 0; // words so far, and those since the last Chinese, with where they began
    let mut run: Option<(usize, usize)> = None;
    let mut inside = false; // a word in Latin letters
    for (i, c) in text.char_indices() {
        let before = &text[..i];
        if text::is_han(c) {
            if run.is_none() && text::detect(before) == Lang::En && (latin >= 2 || latin == 1 && text::ends_sentence(before)) {
                return (Some(i), i);
            }
            run = None;
        } else if c.is_ascii_alphabetic() && !inside {
            latin += 1;
            if run.is_some() || text::detect(before) == Lang::Zh {
                if run.is_none() && text::ends_sentence(before) {
                    return (Some(i), i);
                }
                let (from, words) = run.map_or((i, 1), |(from, words)| (from, words + 1));
                if words >= ANSWER {
                    return (Some(from), from);
                }
                run = Some((from, words));
            }
        }
        inside = c.is_ascii_alphabetic() || inside && c == '\'';
    }
    (None, run.map_or(text.len(), |(from, _)| from))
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
            for p in f.hear(chunk, false).unwrap() {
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
            for p in f.hear(chunk, false).unwrap().into_iter().filter(|p| p.last) {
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

    /// Writes a word for each of the first five blocks, and hears only noise then
    struct Five(usize);
    impl Recogniser for Five {
        fn hear(&mut self, pcm: &[i16]) -> Result<String, Error> {
            let had = self.0 / BLOCK;
            self.0 += pcm.len();
            Ok(if self.0 / BLOCK > had && had < 5 { " word".into() } else { String::new() })
        }
        fn finish(&mut self) -> Result<String, Error> {
            Ok(String::new())
        }
    }

    #[test]
    fn a_line_is_over_after_its_last_word_where_it_is_never_quiet() {
        let mut f = Follower::new(Box::new(Five(0)));
        let mut over = Vec::new();
        for n in 1..=100 {
            let mut loud: Vec<i16> = (0..RATE * 80 / 1000).map(|i| if i / 40 % 2 == 0 { 3000 } else { -3000 }).collect();
            over.extend(f.hear(&mut loud, false).unwrap().into_iter().filter(|p| p.last).map(|p| (n * 80, p.text)));
        }
        assert_eq!(over.len(), 1, "{over:?}");
        assert_eq!(over[0].1, "word word word word word");
        assert!((2_400 + SPEECHLESS_MS..=2_400 + SPEECHLESS_MS + 160).contains(&over[0].0), "{over:?}");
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
    fn an_answer_in_the_other_language_is_a_line_of_its_own_without_a_pause() {
        for (script, want) in [
            ("Where is the station? 在那边。 Thank you very much.", vec!["Where is the station?", "在那边。", "Thank you very much."]),
            // cut into, with no mark
            ("and we are 这决定了 what he said", vec!["and we are", "这决定了", "what he said"]),
            ("Yes. 好的，走吧。", vec!["Yes.", "好的，走吧。"]),
            // a name or a word of the other language is no turn
            ("我们用 Commonty Mail 发给你。", vec!["我们用 Commonty Mail 发给你。"]),
            ("OK 那就这样吧。", vec!["OK 那就这样吧。"]),
            ("他在 New York 等你", vec!["他在 New York 等你"]),
        ] {
            assert_eq!(lines(script, voice(6_000, 3000)), want);
        }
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
