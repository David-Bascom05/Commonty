//! The translation spoken while it is still being made: one utterance a line,
//! given each word as it becomes final (docs/design/translator-voice-live.md).
//! A prototype: no voice in the app implements `Voice` yet.
//!
//! The player pulls the sound as it needs it, so the voice is never far ahead
//! of what has been heard, and words that come late can still be fitted on.

use crate::text::ends_clause;
use crate::{Error, Event, Lang};
use std::collections::VecDeque;

/// What `Voice::pull` gives: 24,000 samples a second, one channel
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub pcm: Vec<i16>,
    pub state: State,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// there is more to say
    #[default]
    Speaking,
    /// all that was given is said, and the utterance is not over
    Waiting,
    /// the utterance is over
    Over,
}

/// Speaks one running utterance at a time
pub trait Voice: Send {
    /// Begins an utterance, or goes on with the one begun. `last`: it ends
    /// after these words, which may then be none. The first call of an
    /// utterance has a word in it.
    fn say(&mut self, lang: Lang, words: &str, last: bool) -> Result<(), Error>;

    /// At most `most` samples of what comes next
    fn pull(&mut self, most: usize) -> Result<Sound, Error>;

    /// Gives up the utterance begun, if any: the next `say` begins one
    fn stop(&mut self);
}

struct Line {
    number: u64,
    lang: Lang,
    /// all that is final
    solid: String,
    /// bytes of `solid` that are whole words
    whole: usize,
    /// bytes of `solid` the voice has been given
    given: usize,
    done: bool,
    /// the voice has been told the utterance ends
    ended: bool,
}

/// Follows one talk's events and speaks its translations in their order
pub struct Mouth<V> {
    pub voice: V,
    lines: VecDeque<Line>,
    /// lines below this have been spoken, or given up, and are not begun again
    next: u64,
}

impl<V: Voice> Mouth<V> {
    pub fn new(voice: V) -> Self {
        Mouth { voice, lines: VecDeque::new(), next: 0 }
    }

    pub fn hear(&mut self, event: &Event) {
        match event {
            Event::Translated { line, lang, solid, open } if *line >= self.next => {
                let at = match self.lines.iter().position(|l| l.number == *line) {
                    Some(at) => at,
                    None => {
                        self.lines.push_back(Line { number: *line, lang: *lang, solid: String::new(), whole: 0, given: 0, done: false, ended: false });
                        self.lines.len() - 1
                    }
                };
                let l = &mut self.lines[at];
                l.solid.clone_from(solid);
                l.whole = l.whole.max(whole_words(*lang, solid, open));
            }
            Event::Done { line } => {
                if let Some(l) = self.lines.iter_mut().find(|l| l.number == *line) {
                    l.whole = l.solid.len();
                    l.done = true;
                }
            }
            // the talk broke off: nothing more of it is said
            Event::Failed { .. } => {
                self.lines.clear();
                self.voice.stop();
            }
            _ => {}
        }
    }

    fn spoken(&mut self) {
        if let Some(l) = self.lines.pop_front() {
            self.next = l.number + 1;
        }
    }

    /// Nothing is left to say
    pub fn is_quiet(&self) -> bool {
        self.lines.is_empty()
    }

    /// A line the voice fails at is left out, so the next can be said
    fn give_up(&mut self, error: Error) -> Error {
        self.spoken();
        self.voice.stop();
        error
    }

    /// At most `most` samples. None, when nothing can be said yet.
    pub fn pull(&mut self, most: usize) -> Result<Vec<i16>, Error> {
        while let Some(l) = self.lines.front_mut() {
            let new = l.solid.get(l.given..l.whole).unwrap_or_default();
            let words = new.chars().any(char::is_alphanumeric);
            if l.given == 0 && !words {
                if l.done {
                    self.spoken(); // nothing in it to say
                    continue;
                }
                break;
            }
            if !l.ended && (words || l.done) {
                // Qwen3-TTS babbles on past Mandarin that just stops
                let open_end = l.done && l.lang == Lang::Zh && !ends_clause(l.solid.get(..l.whole).unwrap_or_default());
                let closed = if open_end { format!("{new}。") } else { new.to_string() };
                if let Err(error) = self.voice.say(l.lang, &closed, l.done) {
                    return Err(self.give_up(error));
                }
                l.given = l.whole;
                l.ended = l.done;
            }
            let sound = match self.voice.pull(most) {
                Ok(sound) => sound,
                Err(error) => return Err(self.give_up(error)),
            };
            if sound.state == State::Over {
                self.spoken();
                if sound.pcm.is_empty() {
                    continue;
                }
            }
            return Ok(sound.pcm);
        }
        Ok(Vec::new())
    }
}

/// How much of `solid` is whole words: an English word may still be growing
/// when `open` goes on without a space
fn whole_words(lang: Lang, solid: &str, open: &str) -> usize {
    if lang != Lang::En || !open.starts_with(|c: char| c.is_alphanumeric() || c == '\'') {
        return solid.len();
    }
    solid.rfind(char::is_whitespace).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says four samples for each call of `say`, then waits or is over
    #[derive(Default)]
    struct Told {
        said: Vec<(String, bool)>,
        left: usize,
        last: bool,
        /// ends the utterance by itself, as at its longest
        ends_early: bool,
        refuses: bool,
        stopped: usize,
    }

    impl Voice for Told {
        fn say(&mut self, _: Lang, words: &str, last: bool) -> Result<(), Error> {
            if std::mem::take(&mut self.refuses) {
                return Err(Error::NotLoaded);
            }
            self.said.push((words.to_string(), last));
            self.left += 4;
            self.last = last;
            Ok(())
        }

        fn pull(&mut self, most: usize) -> Result<Sound, Error> {
            let n = self.left.min(most);
            self.left -= n;
            let state = match (self.left, self.last) {
                (0, true) => State::Over,
                (0, false) if self.ends_early => State::Over,
                (0, false) => State::Waiting,
                _ => State::Speaking,
            };
            Ok(Sound { pcm: vec![1; n], state })
        }

        fn stop(&mut self) {
            self.stopped += 1;
            self.left = 0;
        }
    }

    fn translated(line: u64, solid: &str, open: &str) -> Event {
        Event::Translated { line, lang: Lang::En, solid: solid.into(), open: open.into() }
    }

    fn drain(mouth: &mut Mouth<Told>) {
        while !mouth.pull(64).unwrap().is_empty() {}
    }

    fn said(mouth: &Mouth<Told>) -> Vec<(&str, bool)> {
        mouth.voice.said.iter().map(|(w, l)| (w.as_str(), *l)).collect()
    }

    #[test]
    fn each_word_is_given_once_and_the_end_is_told() {
        let mut mouth = Mouth::new(Told::default());
        mouth.hear(&translated(0, "We also", " hope"));
        drain(&mut mouth);
        mouth.hear(&translated(0, "We also hope to", ""));
        drain(&mut mouth);
        mouth.hear(&Event::Done { line: 0 });
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("We also", false), (" hope to", false), ("", true)]);
        assert!(mouth.is_quiet());
    }

    #[test]
    fn a_word_still_growing_waits_until_it_is_whole() {
        let mut mouth = Mouth::new(Told::default());
        mouth.hear(&translated(0, "We fin", "alize it"));
        drain(&mut mouth);
        mouth.hear(&translated(0, "We finalize", " it"));
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("We", false), (" finalize", false)]);
    }

    #[test]
    fn the_next_line_waits_for_this_one_to_be_over() {
        let mut mouth = Mouth::new(Told::default());
        mouth.hear(&translated(0, "One.", ""));
        mouth.hear(&translated(1, "Two.", ""));
        mouth.hear(&Event::Done { line: 1 });
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("One.", false)], "the first line may still grow");
        mouth.hear(&Event::Done { line: 0 });
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("One.", false), ("", true), ("Two.", true)]);
    }

    #[test]
    fn a_mandarin_line_cut_off_in_a_sentence_is_closed() {
        let mut mouth = Mouth::new(Told::default());
        for (line, solid) in [(0, "联合国还希望"), (1, "最终成立。")] {
            mouth.hear(&Event::Translated { line, lang: Lang::Zh, solid: solid.into(), open: String::new() });
            mouth.hear(&Event::Done { line });
        }
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("联合国还希望。", true), ("最终成立。", true)]);
    }

    #[test]
    fn a_line_the_voice_ended_itself_is_not_begun_again() {
        let mut mouth = Mouth::new(Told { ends_early: true, ..Told::default() });
        mouth.hear(&translated(0, "One", ""));
        drain(&mut mouth);
        mouth.hear(&translated(0, "One two", ""));
        mouth.hear(&Event::Done { line: 0 });
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("One", false)]);
        assert!(mouth.is_quiet());
    }

    #[test]
    fn a_line_the_voice_refuses_does_not_hold_up_the_next() {
        let mut mouth = Mouth::new(Told { refuses: true, ..Told::default() });
        mouth.hear(&translated(0, "One.", ""));
        mouth.hear(&translated(1, "Two.", ""));
        assert_eq!(mouth.pull(64), Err(Error::NotLoaded));
        drain(&mut mouth);
        assert_eq!((said(&mouth), mouth.voice.stopped), (vec![("Two.", false)], 1));
    }

    #[test]
    fn a_talk_that_fails_is_spoken_no_further() {
        let mut mouth = Mouth::new(Told::default());
        mouth.hear(&translated(0, "One", ""));
        assert!(!mouth.pull(2).unwrap().is_empty());
        mouth.hear(&Event::Failed { error: Error::NotLoaded, say: String::new() });
        assert_eq!(mouth.pull(64), Ok(Vec::new()));
        assert_eq!((mouth.is_quiet(), mouth.voice.stopped), (true, 1));
    }

    #[test]
    fn a_line_without_words_says_nothing_and_holds_nothing_up() {
        let mut mouth = Mouth::new(Told::default());
        mouth.hear(&translated(0, "…", ""));
        assert_eq!(mouth.pull(64), Ok(Vec::new()));
        mouth.hear(&Event::Done { line: 0 });
        mouth.hear(&translated(1, "Yes.", ""));
        drain(&mut mouth);
        assert_eq!(said(&mouth), [("Yes.", false)]);
    }
}
