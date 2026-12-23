//! Two recognisers as one. A small streaming one writes each word as it is
//! said; a large one, on a chip of its own, hears the segment again now and
//! then and at its end, and its words take the place of the small one's as
//! far as it has heard. Listening never waits for it: at a segment's end its
//! words are handed on as `Later`.

use super::{Heard, Later, Recogniser};
use crate::audio::RATE;
use std::sync::mpsc::{channel, Receiver, Sender};
use zeroize::Zeroizing;

struct Ask {
    segment: u64,
    pcm: Zeroizing<Vec<i16>>,
    /// at a segment's end: whom to tell
    end: Option<Later>,
}

struct Answer {
    segment: u64,
    samples: usize,
    text: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// new sound between two checks
    pub every_ms: usize,
    /// sound the small one hears past a word before it writes it
    pub ahead_ms: usize,
}

impl Default for Pace {
    fn default() -> Self {
        Pace { every_ms: 2500, ahead_ms: 600 }
    }
}

pub struct Checked<S> {
    small: S,
    ask: Sender<Ask>,
    answers: Receiver<Answer>,
    pace: Pace,
    segment: u64,
    /// samples of this segment in the last check asked for
    asked: usize,
    /// checks asked for and not answered
    open: usize,
    /// the small one's words when so many samples had come
    history: Vec<(usize, usize)>,
    /// the check to use: how much it heard, its words
    checked: Option<(usize, String)>,
}

impl<S: Recogniser> Checked<S> {
    pub fn new<L: Recogniser + Send + 'static>(small: S, mut large: L, pace: Pace) -> Self {
        let (ask, asks) = channel::<Ask>();
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            for a in asks {
                // one that failed is only a check that was not made
                let heard = large.recognise(a.segment, &a.pcm, true).ok();
                let text = heard.map(|h| h.text).filter(|t| !t.trim().is_empty());
                if let Some(end) = a.end {
                    end.give(text.clone());
                }
                if answer.send(Answer { segment: a.segment, samples: a.pcm.len(), text }).is_err() {
                    return;
                }
            }
        });
        Checked { small, ask, answers, pace, segment: u64::MAX, asked: 0, open: 0, history: Vec::new(), checked: None }
    }

    fn check(&mut self, pcm: &[i16], end: Option<Later>) {
        self.open += usize::from(self.ask.send(Ask { segment: self.segment, pcm: Zeroizing::new(pcm.to_vec()), end }).is_ok());
        self.asked = pcm.len();
    }
}

impl<S: Recogniser> Recogniser for Checked<S> {
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
        if segment != self.segment {
            (self.segment, self.asked, self.checked) = (segment, 0, None);
            self.history.clear();
        }
        while let Ok(a) = self.answers.try_recv() {
            self.open = self.open.saturating_sub(1);
            if let (true, Some(text)) = (a.segment == segment, a.text) {
                self.checked = Some((a.samples, text));
            }
        }
        let later = last.then(Later::default);
        if last {
            self.check(pcm, later.clone());
        }
        let heard = self.small.recognise(segment, pcm, last)?;
        self.history.push((pcm.len(), heard.text.len()));
        if self.open == 0 && pcm.len() >= self.asked + self.pace.every_ms * RATE / 1000 {
            self.check(pcm, None);
        }
        // the small one's words from after what the large one heard
        let text = self.checked.as_ref().and_then(|(samples, words)| {
            let past = samples + self.pace.ahead_ms * RATE / 1000;
            let (_, cut) = self.history.iter().find(|(n, _)| *n >= past)?;
            Some(format!("{words}{}", heard.text.get(*cut..).unwrap_or_default()))
        });
        Ok(Heard { text: text.unwrap_or(heard.text), lang: heard.lang, later })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A letter for each 100 ms, `late` of them behind
    struct Letters(char, usize, u64);
    impl Recogniser for Letters {
        fn recognise(&mut self, _: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
            std::thread::sleep(Duration::from_millis(self.2));
            let n = (pcm.len() / (RATE / 10)).saturating_sub(if last { 0 } else { self.1 });
            Ok(Heard { text: self.0.to_string().repeat(n), ..Heard::default() })
        }
    }

    #[test]
    fn the_large_ones_words_as_far_as_it_heard() {
        let pace = Pace { every_ms: 300, ahead_ms: 200 };
        let mut r = Checked::new(Letters('s', 2, 0), Letters('L', 0, 5), pace);
        let pcm = vec![0i16; 2 * RATE];
        let mut seen = String::new();
        for tenth in 1..=12 {
            let text = r.recognise(0, &pcm[..tenth * RATE / 10], false).unwrap().text;
            assert_eq!(text.len(), tenth.saturating_sub(2), "each moment has one word, whoever wrote it");
            assert!(!text.contains("sL"), "{text}");
            seen = text;
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(seen.starts_with("LLL") && seen.ends_with('s'), "{seen}");
        let end = r.recognise(0, &pcm[..RATE * 13 / 10], true).unwrap();
        assert_eq!(end.later.unwrap().wait(Duration::from_secs(1)), Some("L".repeat(13)));
        assert!(!r.recognise(1, &pcm[..RATE / 2], false).unwrap().text.contains('L'), "a new segment starts anew");
    }

    #[test]
    fn listening_does_not_wait_and_a_broken_one_is_done_without() {
        struct Broken;
        impl Recogniser for Broken {
            fn recognise(&mut self, _: u64, _: &[i16], _: bool) -> Result<Heard, String> {
                Err("broken".into())
            }
        }
        let pcm = vec![0i16; RATE];
        let began = std::time::Instant::now();
        let end = Checked::new(Letters('s', 2, 0), Letters('L', 0, 400), Pace::default()).recognise(0, &pcm, true).unwrap();
        assert!(began.elapsed() < Duration::from_millis(300));
        assert_eq!(end.text, "s".repeat(10));
        assert_eq!(end.later.clone().unwrap().wait(Duration::from_millis(20)), None, "not yet");
        assert_eq!(end.later.unwrap().wait(Duration::from_secs(2)), Some("L".repeat(10)));
        let end = Checked::new(Letters('s', 2, 0), Broken, Pace::default()).recognise(0, &pcm, true).unwrap();
        assert_eq!(end.later.unwrap().wait(Duration::from_secs(1)), None);
    }
}
