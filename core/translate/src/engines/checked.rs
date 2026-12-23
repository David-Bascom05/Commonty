//! Two recognisers as one. A small streaming one writes each word as it is
//! said; a large one, on a chip of its own, hears the segment again now and
//! then and at its end, and its words take the place of the small one's as
//! far as it has heard. It is never waited for, except at the end.

use super::{Heard, Recogniser};
use crate::audio::RATE;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

struct Ask {
    segment: u64,
    pcm: Zeroizing<Vec<i16>>,
}

struct Answer {
    segment: u64,
    samples: usize,
    heard: Result<Heard, String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// new sound between two checks
    pub every_ms: usize,
    /// sound the small one hears past a word before it writes it
    pub ahead_ms: usize,
    /// how long the end of a segment may wait for its check
    pub wait_ms: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Pace { every_ms: 2500, ahead_ms: 600, wait_ms: 1500 }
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
    busy: bool,
    /// the small one's words when so many samples had come
    history: Vec<(usize, usize)>,
    /// the check to use: how much it heard, its words
    checked: Option<(usize, String)>,
    pub checks: usize,
}

impl<S: Recogniser> Checked<S> {
    pub fn new<L: Recogniser + Send + 'static>(small: S, mut large: L, pace: Pace) -> Self {
        let (ask, asks) = channel::<Ask>();
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            for a in asks {
                let heard = large.recognise(a.segment, &a.pcm, true);
                if answer.send(Answer { segment: a.segment, samples: a.pcm.len(), heard }).is_err() {
                    return;
                }
            }
        });
        Checked { small, ask, answers, pace, segment: u64::MAX, asked: 0, busy: false, history: Vec::new(), checked: None, checks: 0 }
    }

    fn check(&mut self, pcm: &[i16]) {
        self.busy = self.ask.send(Ask { segment: self.segment, pcm: Zeroizing::new(pcm.to_vec()) }).is_ok();
        self.asked = pcm.len();
        self.checks += usize::from(self.busy);
    }

    fn take(&mut self, a: Answer) {
        self.busy = false;
        // one that failed is only a check that was not made
        if let (true, Ok(heard)) = (a.segment == self.segment, a.heard) {
            if !heard.text.trim().is_empty() {
                self.checked = Some((a.samples, heard.text));
            }
        }
    }
}

impl<S: Recogniser> Recogniser for Checked<S> {
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
        if segment != self.segment {
            (self.segment, self.asked, self.checked) = (segment, 0, None);
            self.history.clear();
        }
        // at the end the large one starts at once, while the small one ends
        while let Ok(a) = self.answers.try_recv() {
            self.take(a);
        }
        if last && !self.busy {
            self.check(pcm);
        }
        let heard = self.small.recognise(segment, pcm, last)?;
        self.history.push((pcm.len(), heard.text.len()));
        if last {
            let by = Instant::now() + Duration::from_millis(self.pace.wait_ms);
            while self.busy {
                match self.answers.recv_timeout(by.saturating_duration_since(Instant::now())) {
                    Ok(a) => self.take(a),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => self.busy = false,
                }
                if !self.busy && self.asked < pcm.len() {
                    self.check(pcm); // the one that was under way had not heard the end
                }
            }
        } else if !self.busy && pcm.len() >= self.asked + self.pace.every_ms * RATE / 1000 {
            self.check(pcm);
        }
        let Some((samples, words)) = &self.checked else { return Ok(heard) };
        // the small one's words from after what the large one heard
        let past = samples + self.pace.ahead_ms * RATE / 1000;
        let cut = match self.history.iter().find(|(n, _)| *n >= past) {
            _ if *samples >= pcm.len() => heard.text.len(),
            Some((_, length)) => *length,
            None => return if last { Ok(Heard { text: words.clone(), lang: heard.lang }) } else { Ok(heard) },
        };
        let rest = heard.text.get(cut..).unwrap_or_default();
        Ok(Heard { text: format!("{words}{rest}"), lang: heard.lang })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A letter for each 100 ms, `late` of them behind
    struct Letters(char, usize, u64);
    impl Recogniser for Letters {
        fn recognise(&mut self, _: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
            std::thread::sleep(Duration::from_millis(self.2));
            let n = (pcm.len() / (RATE / 10)).saturating_sub(if last { 0 } else { self.1 });
            Ok(Heard { text: self.0.to_string().repeat(n), lang: None })
        }
    }

    #[test]
    fn the_large_ones_words_as_far_as_it_heard() {
        let pace = Pace { every_ms: 300, ahead_ms: 200, wait_ms: 1000 };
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
        assert_eq!(r.recognise(0, &pcm[..RATE * 13 / 10], true).unwrap().text, "L".repeat(13));
        assert!(!r.recognise(1, &pcm[..RATE / 2], false).unwrap().text.contains('L'), "a new segment starts anew");
    }

    #[test]
    fn a_large_one_too_slow_or_broken_is_done_without() {
        struct Broken;
        impl Recogniser for Broken {
            fn recognise(&mut self, _: u64, _: &[i16], _: bool) -> Result<Heard, String> {
                Err("broken".into())
            }
        }
        let pace = Pace { wait_ms: 50, ..Pace::default() };
        let pcm = vec![0i16; RATE];
        assert_eq!(Checked::new(Letters('s', 2, 0), Letters('L', 0, 400), pace).recognise(0, &pcm, true).unwrap().text, "s".repeat(10));
        assert_eq!(Checked::new(Letters('s', 2, 0), Broken, pace).recognise(0, &pcm, true).unwrap().text, "s".repeat(10));
    }
}
