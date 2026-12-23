//! A session on a clock. Audio arrives at the speed of speech; each step
//! takes as long as it really takes; while one runs, audio waits. The
//! result is what a person would have heard, and when, without playing
//! anything or waiting for it. One thing computes at a time: a phone that
//! runs recognition and translation on different chips can only do better.

use crate::audio::{self, RATE};
use crate::engines::{Recogniser, Speaker, Translator};
use crate::session::{Event, Session};
use crate::{text, Lang};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    /// from the first sound to the last, ms
    pub speech_ms: f64,
    pub audio_ms: f64,
    /// from the first sound to the first translated words on screen, ms
    pub first_text_ms: Option<f64>,
    /// and to the first translated sound
    pub first_audio_ms: Option<f64>,
    /// the time of each translated unit on screen, from the first sound
    pub text_at: Vec<f64>,
    /// when a unit was first seen in each place, though it may have changed
    pub seen_at: Vec<f64>,
    /// open words shown, and places in them that changed
    pub open: usize,
    pub changed: usize,
    /// the time each translated unit starts to be heard
    pub voice_at: Vec<f64>,
    /// from the last sound to the end of the translated speech
    pub voice_tail_ms: Option<f64>,
    /// time spent in steps and in making the voice
    pub compute_ms: f64,
    pub worst_step_ms: f64,
    pub source: String,
    pub translation: String,
}

/// A segment's words in sight, solid and still open, and how steady the
/// open ones are
#[derive(Debug, Clone, Default)]
pub struct Sight {
    units: Vec<String>,
    /// when each place was first filled
    pub first: Vec<f64>,
    /// words shown while still open, and how many places then changed
    pub open: usize,
    pub changed: usize,
}

impl Sight {
    /// `text`: all that is in sight from `at` on
    pub fn show(&mut self, text: &str, at: f64) {
        let units = text::units(text);
        let same = |i: usize, u: &str| units.get(i).is_some_and(|n| text::key(n) == text::key(u));
        self.changed += self.units.iter().enumerate().filter(|(i, u)| !same(*i, u)).count();
        self.open += units.len().saturating_sub(self.units.len());
        self.first.resize(self.first.len().max(units.len()), at);
        self.units = units;
    }

    /// The segment is over: the times of the places its translation fills
    pub fn close(&mut self, translation: &str) -> Vec<f64> {
        self.units.clear();
        let mut first = std::mem::take(&mut self.first);
        first.truncate(text::units(translation).len());
        first
    }
}

/// How a voice is timed where none is run: a fixed delay to the first sound
/// and a speaking rate, made at no cost to the rest
pub struct Assumed {
    pub first_ms: f64,
}

impl Speaker for Assumed {
    fn speak(&mut self, lang: Lang, text: &str) -> Result<crate::engines::Spoken, String> {
        let per = match lang {
            Lang::En => 350.0,
            Lang::Zh => 220.0,
        };
        Ok(crate::engines::Spoken { first_ms: self.first_ms, audio_ms: per * text::units(text).len() as f64, total_ms: 0.0, stall_ms: 0.0 })
    }
}

/// `clock` reads milliseconds that only go forward
pub fn run<R: Recogniser, T: Translator>(
    session: &mut Session<R, T>,
    voice: &mut dyn Speaker,
    pcm: &[i16],
    chunk_ms: usize,
    clock: &dyn Fn() -> f64,
) -> Result<Run, String> {
    let chunk = (chunk_ms.max(20)) * RATE / 1000;
    let threshold = audio::Noise::of(pcm);
    let start = audio::speech_start(pcm, threshold).unwrap_or(0) as f64 * 1000.0 / RATE as f64;
    let end = audio::speech_end(pcm, threshold).unwrap_or(0) as f64 * 1000.0 / RATE as f64;
    // silence after, so the last pause is heard as it would be
    let mut all = pcm.to_vec();
    all.extend(std::iter::repeat_n(0, (session.settings.pause_ms.min(600) + chunk_ms) * RATE / 1000));
    let mut run = Run { speech_ms: end - start, audio_ms: pcm.len() as f64 * 1000.0 / RATE as f64, ..Run::default() };
    let (mut now, mut fed, mut voice_free) = (0.0f64, 0usize, 0.0f64);
    let (mut sight, mut solid) = (Sight::default(), String::new());
    while fed < all.len() {
        // the next chunk's end, or everything that came while we worked
        now = now.max((fed + chunk).min(all.len()) as f64 * 1000.0 / RATE as f64);
        let upto = ((now * RATE as f64 / 1000.0) as usize / chunk * chunk).max(fed + chunk).min(all.len());
        session.push(&all[fed..upto]);
        fed = upto;
        let before = clock();
        let events = session.step(fed == all.len())?;
        let took = clock() - before;
        now += took;
        run.compute_ms += took;
        run.worst_step_ms = run.worst_step_ms.max(took);
        for event in events {
            match event {
                Event::Show { new, .. } => {
                    let at = now - start;
                    run.first_text_ms.get_or_insert(at);
                    run.text_at.extend(text::units(&new).iter().map(|_| at));
                    solid += &new;
                }
                Event::Say { lang, text, .. } => {
                    let spoken = voice.speak(lang, &text)?;
                    let begins = (now + spoken.first_ms).max(voice_free);
                    let lasts = spoken.audio_ms + spoken.stall_ms;
                    voice_free = begins + lasts;
                    now += spoken.total_ms;
                    run.compute_ms += spoken.total_ms;
                    let units = text::units(&text).len();
                    run.first_audio_ms.get_or_insert(begins - start);
                    run.voice_at.extend((0..units).map(|i| begins - start + lasts * i as f64 / units as f64));
                    run.voice_tail_ms = Some(voice_free - end);
                }
                Event::Draft { text, .. } => sight.show(&format!("{solid}{text}"), now - start),
                Event::Done { source, translation, .. } => {
                    run.seen_at.append(&mut sight.close(&translation));
                    solid.clear();
                    for (all, part) in [(&mut run.source, source), (&mut run.translation, translation)] {
                        if !all.is_empty() {
                            all.push(' ');
                        }
                        all.push_str(part.trim());
                    }
                }
                Event::Heard { .. } => {}
            }
        }
    }
    (run.open, run.changed) = (sight.open, sight.changed);
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::Heard;
    use crate::session::tests::{tone, Echo, Script};
    use crate::session::Settings;
    use std::cell::Cell;
    use std::rc::Rc;

    struct Costs<E>(E, Rc<Cell<f64>>, f64);

    impl<E: Recogniser> Recogniser for Costs<E> {
        fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
            self.1.set(self.1.get() + self.2);
            self.0.recognise(segment, pcm, last)
        }
    }

    fn timed(asr_ms: f64) -> Run {
        spoken(asr_ms, &mut Assumed { first_ms: 100.0 })
    }

    fn spoken(asr_ms: f64, voice: &mut dyn Speaker) -> Run {
        let now = Rc::new(Cell::new(0.0));
        let asr = Costs(Script("我们明天早上九点见面好吗"), now.clone(), asr_ms);
        let mut session = Session::new(Settings::default(), asr, Echo);
        let mut pcm = vec![0; RATE / 2];
        pcm.extend(tone(2400));
        run(&mut session, voice, &pcm, 500, &|| now.get()).unwrap()
    }

    #[test]
    fn words_come_while_the_speaker_talks() {
        let r = timed(0.0);
        assert_eq!(r.speech_ms, 2400.0);
        assert!(r.first_audio_ms.unwrap() < r.speech_ms, "{r:?}");
        assert!(r.first_text_ms.unwrap() < r.first_audio_ms.unwrap());
        assert_eq!(text::units(&r.translation).len(), r.text_at.len());
    }

    #[test]
    fn a_slow_voice_holds_up_everything() {
        struct Slow(f64, f64);
        impl Speaker for Slow {
            fn speak(&mut self, lang: Lang, text: &str) -> Result<crate::engines::Spoken, String> {
                let assumed = Assumed { first_ms: 100.0 }.speak(lang, text)?;
                Ok(crate::engines::Spoken { total_ms: self.0, stall_ms: self.1, ..assumed })
            }
        }
        let (free, busy, stalls) = (timed(0.0), spoken(0.0, &mut Slow(900.0, 0.0)), spoken(0.0, &mut Slow(0.0, 500.0)));
        assert_eq!(busy.first_text_ms, free.first_text_ms);
        assert!(busy.text_at.last() > free.text_at.last(), "making the voice takes time from the next step");
        assert!(busy.compute_ms >= 900.0);
        assert!(stalls.voice_tail_ms.unwrap() >= free.voice_tail_ms.unwrap() + 500.0);
        assert_eq!(stalls.text_at, free.text_at);
    }

    #[test]
    fn slower_engines_show_as_later_words() {
        let (fast, slow) = (timed(0.0), timed(400.0));
        assert!(slow.first_text_ms.unwrap() >= fast.first_text_ms.unwrap() + 400.0);
        assert!(slow.compute_ms > 0.0 && slow.worst_step_ms == 400.0);
    }
}
