//! One in-person conversation: audio chunks in; words for the screen, the
//! earbuds and the phone's speaker out, while the speaker is still talking.

use crate::audio::{self, RATE};
use crate::engines::{Heard, Later, Recogniser, Streaming, Translator};
use crate::policy::{Committer, Policy};
use crate::{text, Lang};
use std::time::Duration;
use zeroize::Zeroize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// both sides translated: theirs to me, mine to them
    Conversation,
    /// only the other language, only to me; nothing is ever said aloud
    Listen,
}

/// Where a translated phrase is spoken
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sink {
    Ears,
    Speaker,
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub mine: Lang,
    pub mode: Mode,
    /// voice and on-screen text, either or both
    pub voice: bool,
    pub screen: bool,
    pub policy: Policy,
    /// the newest source units not yet given to the translator, as the
    /// recogniser often changes them
    pub source_hold: usize,
    /// but not where they were heard the same in two steps
    pub steady: bool,
    /// a pause this long ends a segment
    pub pause_ms: usize,
    /// a segment this long is ended anyway, so a pass stays quick
    pub most_ms: usize,
    /// silence after the last sound with which the recogniser has heard it
    /// for good; until then it is asked again
    pub settle_ms: usize,
    /// how long a segment's last translation waits for better words
    pub later_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mine: Lang::En, mode: Mode::Conversation, voice: true, screen: true, policy: Policy::Agree, source_hold: 1, steady: false, pause_ms: 600, most_ms: 10_000, settle_ms: 200, later_ms: 1500 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// what was heard in this segment so far
    Heard { lang: Lang, text: String, last: bool },
    /// newly committed translation, for the screen
    Show { lang: Lang, new: String },
    /// what may follow it, still open: shown grey, and replaced by the next
    /// `whole`: the units of the translation as it now stands, shown or not
    Draft { lang: Lang, text: String, whole: usize },
    /// a phrase to say
    Say { sink: Sink, lang: Lang, text: String },
    /// the segment's translation, whole
    Done { from: Lang, source: String, translation: String },
}

/// Audio before the first sound of a segment that is kept
const LEAD: usize = RATE / 5;

/// What was heard of a segment so far
#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub segment: u64,
    pub from: Lang,
    pub text: String,
    /// the segment is over: nothing more of it is coming
    pub last: bool,
    /// then: better words for all of it, which may still come
    pub later: Option<Later>,
}

/// The listening half: audio in, what was heard out. It shares nothing with
/// the translating half, so each can run on a chip of its own.
pub struct Ears<R> {
    pub asr: R,
    pause_ms: usize,
    most_ms: usize,
    settle_ms: usize,
    pcm: Vec<i16>,
    segment: u64,
    /// speech has begun: from here the segment's audio only grows, as an
    /// engine that hears only what is new relies on
    open: bool,
    /// our own voice is coming out of the phone's speaker
    speaking: bool,
    noise: audio::Noise,
    /// the last answer, and where the speech in it ended, while nothing more
    /// has been said
    heard: Option<(Heard, usize)>,
}

impl<R: Recogniser> Ears<R> {
    pub fn new(settings: &Settings, asr: R) -> Self {
        // room for the longest segment up front, so audio is never left
        // behind in a smaller buffer that growing gave back
        let room = (settings.most_ms + 5_000) * RATE / 1000;
        Ears { asr, pause_ms: settings.pause_ms, most_ms: settings.most_ms, settle_ms: settings.settle_ms, pcm: Vec::with_capacity(room), segment: 0, open: false, speaking: false, noise: audio::Noise::default(), heard: None }
    }

    /// Audio as captured. What does not fit before the next step is dropped.
    pub fn push(&mut self, pcm: &[i16]) {
        if !self.speaking {
            let room = self.pcm.capacity() - self.pcm.len();
            self.noise.hear(pcm);
            self.pcm.extend_from_slice(&pcm[..pcm.len().min(room)]);
        }
    }

    /// Hears what has arrived. Nothing, where nobody speaks. `end`: no more
    /// audio is coming.
    pub fn hear(&mut self, end: bool) -> Result<Option<Phrase>, String> {
        let threshold = self.noise.threshold();
        if !self.open {
            if !self.forget_silence(threshold) {
                return Ok(None);
            }
            self.open = true;
        }
        // what comes after a pause is another segment's, also where so much
        // came at once that the next words are already here
        let pause = audio::pause(&self.pcm, threshold, self.pause_ms);
        let upto = pause.unwrap_or(self.pcm.len());
        // silence since the last words changes none of them
        let spoken = audio::speech_end(&self.pcm[..upto], threshold).unwrap_or(0);
        // the longer someone goes on, the shorter a breath ends the segment,
        // so that the longest is seldom reached, in the middle of a word
        let (long, quiet) = (upto * 1000 / RATE, (upto - spoken) * 1000 / RATE);
        let breath = match long * 10 / self.most_ms.max(1) {
            0..5 => self.pause_ms,
            5..8 => self.pause_ms / 2,
            _ => self.pause_ms / 4,
        };
        let last = pause.is_some() || end || long >= self.most_ms || quiet >= breath.max(1);
        let heard = match self.heard.take() {
            Some((heard, at)) if spoken <= at => heard,
            _ => self.asr.recognise(self.segment, &self.pcm[..upto], last)?,
        };
        let from = heard.lang.unwrap_or_else(|| text::detect(&heard.text));
        let phrase = Phrase { segment: self.segment, from, text: heard.text.clone(), last, later: heard.later.clone() };
        if last {
            self.forget(upto);
            self.forget_silence(threshold);
            self.segment += 1;
            self.open = false;
        } else {
            // the last sounds of a word need a little silence after them
            self.heard = (upto >= spoken + self.settle_ms * RATE / 1000).then_some((heard, spoken));
        }
        Ok(Some(phrase))
    }

    /// Lets go of what lies before the next speech; false where there is none
    fn forget_silence(&mut self, threshold: f32) -> bool {
        let start = audio::speech_start(&self.pcm, threshold);
        self.forget(start.unwrap_or(self.pcm.len()).saturating_sub(LEAD));
        start.is_some()
    }

    fn forget(&mut self, n: usize) {
        if n > 0 {
            let len = self.pcm.len();
            self.pcm.copy_within(n.., 0);
            self.pcm[len - n..].zeroize();
            self.pcm.truncate(len - n);
        }
    }
}

/// The listening half, whichever recogniser it has
pub trait Listen {
    fn push(&mut self, pcm: &[i16]);
    /// What is new of what was heard, if anything. `end`: no more audio is coming.
    fn hear(&mut self, end: bool) -> Result<Option<Phrase>, String>;
}

impl<R: Recogniser> Listen for Ears<R> {
    fn push(&mut self, pcm: &[i16]) {
        Ears::push(self, pcm);
    }

    fn hear(&mut self, end: bool) -> Result<Option<Phrase>, String> {
        Ears::hear(self, end)
    }
}

/// Listens with one stream that is never cut: a streaming recogniser hears a
/// word better for all that came before it, and worst at a beginning. Only
/// its words are cut into segments, for the translator.
pub struct Follower<S> {
    pub asr: S,
    pause_ms: usize,
    pcm: Vec<i16>,
    noise: audio::Noise,
    /// silence since the last sound, in samples
    quiet: usize,
    /// samples since the recogniser last wrote something
    wordless: usize,
    text: String,
    segment: u64,
}

/// Words after which a segment ends at the next mark or breath, and at any word
const LONG: usize = 24;
const LONGEST: usize = 48;
/// While words still come, nobody has paused, however quiet it sounds: a voice
/// across the table can lie under the noise threshold.
const WORDLESS_MS: usize = 480;

impl<S: Streaming> Follower<S> {
    /// `settings.settle_ms`: the silence with which the recogniser has
    /// written all it heard; a pause is never shorter
    pub fn new(settings: &Settings, asr: S) -> Self {
        Follower { asr, pause_ms: settings.pause_ms.max(settings.settle_ms), pcm: Vec::with_capacity(RATE), noise: audio::Noise::default(), quiet: 0, wordless: 0, text: String::new(), segment: 0 }
    }

    /// Where the words so far end a segment, in bytes, if they do
    fn cut(&self, end: bool) -> Option<usize> {
        let quiet = self.quiet * 1000 / RATE;
        if end || quiet >= self.pause_ms && self.wordless * 1000 / RATE >= WORDLESS_MS {
            return Some(self.text.len());
        }
        let units = text::units(&self.text);
        if units.len() < LONG {
            return None;
        }
        // the last mark that leaves a segment worth having before it
        let mut at = 0;
        let mark = units.iter().map(|u| (at += u.len(), at, text::ends_clause(u))).enumerate().filter(|(i, (_, _, ends))| *ends && *i + 1 >= LONG / 2).last();
        let spare = self.text.len() - self.text.trim_start().len();
        match mark {
            Some((_, (_, at, _))) => Some(spare + at),
            None if units.len() >= LONGEST => Some(self.text.len()),
            None => None,
        }
    }
}

impl<S: Streaming> Listen for Follower<S> {
    fn push(&mut self, pcm: &[i16]) {
        self.noise.hear(pcm);
        self.pcm.extend_from_slice(pcm);
    }

    fn hear(&mut self, end: bool) -> Result<Option<Phrase>, String> {
        let had = self.text.len();
        if !self.pcm.is_empty() {
            match audio::speech_end(&self.pcm, self.noise.threshold()) {
                Some(at) => self.quiet = self.pcm.len() - at,
                None => self.quiet += self.pcm.len(),
            }
            let new = self.asr.hear(&self.pcm);
            self.wordless += self.pcm.len();
            self.pcm.zeroize();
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
        let phrase = Phrase { segment: self.segment, from: text::detect(&text), text, last: rest.is_some(), later: None };
        if let Some(rest) = rest {
            self.text = rest;
            self.segment += 1;
        }
        Ok(Some(phrase))
    }
}

/// The translating half: what was heard in, words for the screen and the
/// voices out
pub struct Interpreter<T> {
    settings: Settings,
    pub mt: T,
    committer: Committer,
    translated: String,
    unsaid: String,
    /// the last words heard, as they were
    heard: String,
}

impl<T: Translator> Interpreter<T> {
    pub fn new(settings: Settings, mt: T) -> Self {
        Interpreter { settings, mt, committer: Committer::default(), translated: String::new(), unsaid: String::new(), heard: String::new() }
    }

    /// The phrases of a segment in order; some may be left out, the last never
    pub fn take(&mut self, phrase: &Phrase) -> Result<Vec<Event>, String> {
        let mut events = Vec::new();
        let Phrase { from, last, .. } = *phrase;
        // only what is not yet solid can still follow them
        let better = phrase.later.as_ref().and_then(|l| l.wait(Duration::from_millis(self.settings.later_ms)));
        let heard = better.as_ref().unwrap_or(&phrase.text);
        if !heard.is_empty() {
            events.push(Event::Heard { lang: from, text: heard.clone(), last });
            if !(self.settings.mode == Mode::Listen && from == self.settings.mine) {
                self.translate(from, heard, last, &mut events)?;
            }
        }
        if last {
            self.committer = Committer::default();
            self.translated.clear();
            self.unsaid.clear();
            self.heard.clear();
        }
        Ok(events)
    }

    fn translate(&mut self, from: Lang, heard: &str, last: bool, events: &mut Vec<Event>) -> Result<(), String> {
        let to = match from {
            Lang::En => Lang::Zh,
            Lang::Zh => Lang::En,
        };
        let units = text::units(heard);
        // a word heard the same twice has ended
        let steady = self.heard == heard;
        let keep = if last || (steady && self.settings.steady) { units.len() } else { units.len().saturating_sub(self.settings.source_hold) };
        self.heard = heard.to_string();
        let source = units[..keep].concat();
        let mut new = String::new();
        let mut draft = None;
        // offline says nothing before the pause, so nothing is made before it
        let wanted = last || (source != self.translated && self.settings.policy != Policy::Offline);
        if !source.is_empty() && wanted {
            let committed = self.committer.committed();
            let made = self.mt.translate(from, to, &source, &committed, last)?;
            let sure = text::units(made.text.get(..made.sure).unwrap_or_default()).len();
            new = self.committer.offer(self.settings.policy, &made.text, keep, sure, last);
            // where the engine says what it is sure of, only that is shown open
            let open = if made.sure > 0 { made.text.get(..made.sure).unwrap_or_default() } else { &made.text };
            let solid = self.committer.committed();
            draft = Some((open.strip_prefix(&solid).unwrap_or_default().to_string(), text::units(&made.text).len()));
            self.translated = source;
        }
        let mine = from == self.settings.mine;
        if !new.is_empty() && self.settings.screen {
            events.push(Event::Show { lang: to, new: new.clone() });
        }
        if let (true, Some((text, whole))) = (self.settings.screen, draft) {
            events.push(Event::Draft { lang: to, text, whole });
        }
        if self.settings.voice {
            self.unsaid += &new;
            // a voice sounds broken one word at a time: say a few, or a clause
            let enough = if to == Lang::En { 3 } else { 4 };
            if !self.unsaid.trim().is_empty() && (last || text::ends_clause(&self.unsaid) || text::units(&self.unsaid).len() >= enough) {
                let sink = if mine { Sink::Speaker } else { Sink::Ears };
                events.push(Event::Say { sink, lang: to, text: std::mem::take(&mut self.unsaid).trim().to_string() });
            }
        }
        if last {
            events.push(Event::Done { from, source: heard.to_string(), translation: self.committer.committed() });
        }
        Ok(())
    }
}

pub struct Session<R, T> {
    pub settings: Settings,
    pub ears: Ears<R>,
    pub interpreter: Interpreter<T>,
}

impl<R: Recogniser, T: Translator> Session<R, T> {
    pub fn new(settings: Settings, asr: R, mt: T) -> Self {
        Session { settings, ears: Ears::new(&settings, asr), interpreter: Interpreter::new(settings, mt) }
    }

    /// While our translation plays on the phone's speaker the microphone
    /// hears it, and it must not be translated back
    pub fn speaking(&mut self, on: bool) {
        self.ears.speaking = on;
    }

    pub fn push(&mut self, pcm: &[i16]) {
        self.ears.push(pcm);
    }

    /// The audio held, for the tests that show none is kept
    pub fn held(&self) -> &[i16] {
        &self.ears.pcm
    }

    /// Works on what has arrived. `end`: no more audio is coming.
    pub fn step(&mut self, end: bool) -> Result<Vec<Event>, String> {
        match self.ears.hear(end)? {
            Some(phrase) => self.interpreter.take(&phrase),
            None => Ok(Vec::new()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engines::Translation;

    /// Hears one word of a script for every 200 ms of audio
    pub struct Script(pub &'static str);

    impl Recogniser for Script {
        fn recognise(&mut self, _: u64, pcm: &[i16], _: bool) -> Result<Heard, String> {
            let threshold = audio::Noise::of(pcm);
            let end = audio::speech_end(pcm, 0.001_f32.max(threshold)).unwrap_or(0);
            let start = audio::speech_start(pcm, 0.001_f32.max(threshold)).unwrap_or(0);
            let n = (end - start) / (RATE / 5);
            Ok(Heard { text: text::units(self.0).into_iter().take(n).collect(), ..Heard::default() })
        }
    }

    /// Says each source unit back in the other language's form
    pub struct Echo;

    impl Translator for Echo {
        fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, _: bool) -> Result<Translation, String> {
            let n = text::units(source).len();
            let done = text::units(committed).len();
            let unit = if to == Lang::En { " word" } else { "字" };
            Ok(format!("{committed}{}", unit.repeat(n.saturating_sub(done))).into())
        }
    }

    pub fn tone(ms: usize) -> Vec<i16> {
        vec![3000; ms * RATE / 1000]
    }

    fn run(settings: Settings, script: &'static str) -> Vec<Event> {
        let mut s = Session::new(settings, Script(script), Echo);
        let mut all = tone(2000);
        all.extend(vec![0; RATE]);
        let mut events = Vec::new();
        for chunk in all.chunks(RATE / 2) {
            s.push(chunk);
            events.extend(s.step(false).unwrap());
        }
        assert!(s.held().len() <= LEAD);
        events
    }

    #[test]
    fn silence_is_heard_once() {
        struct Counting(usize);
        impl Recogniser for Counting {
            fn recognise(&mut self, _: u64, _: &[i16], _: bool) -> Result<Heard, String> {
                self.0 += 1;
                Ok(Heard { text: "hello".into(), lang: Some(Lang::En), later: None })
            }
        }
        let mut s = Session::new(Settings { mine: Lang::Zh, pause_ms: 1000, ..Settings::default() }, Counting(0), Echo);
        s.push(&tone(400));
        s.step(false).unwrap();
        for _ in 0..4 {
            s.push(&vec![0; RATE / 4]);
            s.step(false).unwrap();
        }
        assert!(s.held().len() <= LEAD, "the pause ended it");
        assert_eq!(s.ears.asr.0, 2, "once while speaking and once with silence after");
    }

    #[test]
    fn a_pause_inside_what_came_ends_the_segment_there() {
        let mut s = Session::new(Settings::default(), Script("我们明天早上九点见面好吗"), Echo);
        let mut all = tone(1000);
        all.extend(vec![0; RATE]);
        all.extend(tone(1000));
        s.push(&all);
        let done = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Done { .. }));
        assert!(done(&s.step(false).unwrap()));
        assert!(!s.held().is_empty(), "the next words are kept");
        assert!(done(&s.step(true).unwrap()));
    }

    #[test]
    fn a_breath_ends_a_long_segment() {
        let ends_after = |ms: usize| {
            let mut s = Session::new(Settings::default(), Script("我们明天早上九点见面好吗"), Echo);
            s.push(&tone(ms));
            s.push(&vec![0; RATE * 2 / 5]);
            s.step(false).unwrap().iter().any(|e| matches!(e, Event::Done { .. }))
        };
        assert!(!ends_after(2000), "400 ms is no pause early on");
        assert!(ends_after(6000));
    }

    /// Writes a unit of a script for each 200 ms of sound, wherever it lies
    struct Writer(Vec<String>, usize, usize);
    impl Streaming for Writer {
        fn hear(&mut self, pcm: &[i16]) -> Result<String, String> {
            self.1 += pcm.iter().filter(|s| **s != 0).count();
            let upto = (self.1 / (RATE / 5)).min(self.0.len());
            let new = self.0[self.2.min(upto)..upto].concat();
            self.2 = self.2.max(upto);
            Ok(new)
        }

        fn finish(&mut self) -> Result<String, String> {
            Ok(String::new())
        }
    }

    #[test]
    fn a_stream_is_cut_in_its_words_and_loses_none() {
        let script = "我们明天早上九点见面好吗，如果你来不了就先给我打一个电话，然后我们再说别的事情。那就这样吧";
        let mut f = Follower::new(&Settings::default(), Writer(text::units(script), 0, 0));
        let (mut done, mut segments, mut last) = (String::new(), 0, String::new());
        let mut sound = tone(9_000);
        sound.extend(vec![0; RATE]);
        for chunk in sound.chunks(RATE / 4) {
            f.push(chunk);
            if let Some(p) = f.hear(false).unwrap() {
                assert!(p.last || p.text.starts_with(&last), "words are only added");
                last = if p.last { String::new() } else { p.text.clone() };
                if p.last {
                    done += &p.text;
                    segments += 1;
                }
            }
        }
        assert_eq!(done, script);
        assert!(segments >= 2, "long talk is cut at a mark");
        assert!(f.hear(true).unwrap().is_none());
        assert!(f.pcm.is_empty());
    }

    #[test]
    fn a_voice_under_the_noise_is_not_cut_word_by_word() {
        let script = "这样的话我们可以安排到晚上吗";
        let mut f = Follower::new(&Settings::default(), Writer(text::units(script), 0, 0));
        let mut sound: Vec<i16> = tone(3_000).iter().map(|s| s.signum()).collect();
        sound.extend(vec![0; RATE * 2]);
        let done: Vec<String> = sound.chunks(RATE / 4).filter_map(|chunk| {
            f.push(chunk);
            f.hear(false).unwrap().filter(|p| p.last).map(|p| p.text)
        }).collect();
        assert_eq!(done, [script], "one breath, one segment, ended by the pause");
    }

    fn sinks(events: &[Event]) -> Vec<Sink> {
        events.iter().filter_map(|e| match e { Event::Say { sink, .. } => Some(*sink), _ => None }).collect()
    }

    #[test]
    fn theirs_to_my_ears_while_they_talk() {
        let events = run(Settings::default(), "我们明天早上九点见面好吗");
        let first_say = events.iter().position(|e| matches!(e, Event::Say { .. })).unwrap();
        let end = events.iter().position(|e| matches!(e, Event::Heard { last: true, .. })).unwrap();
        assert!(first_say < end, "speech starts before they stop");
        assert!(sinks(&events).iter().all(|&s| s == Sink::Ears));
    }

    #[test]
    fn mine_to_the_speaker_but_never_in_listen_mode() {
        let script = "see you tomorrow morning at nine then okay";
        assert!(sinks(&run(Settings::default(), script)).iter().all(|&s| s == Sink::Speaker));
        let listen = Settings { mode: Mode::Listen, ..Settings::default() };
        let events = run(listen, script);
        assert!(events.iter().all(|e| matches!(e, Event::Heard { .. })), "{events:?}");
        assert!(sinks(&run(listen, "我们明天早上九点见面好吗")).iter().all(|&s| s == Sink::Ears));
    }

    #[test]
    fn voice_and_text_are_each_optional() {
        let text_only = Settings { voice: false, ..Settings::default() };
        let events = run(text_only, "我们明天见面好吗");
        assert!(sinks(&events).is_empty() && events.iter().any(|e| matches!(e, Event::Show { .. })));
        let voice_only = Settings { screen: false, ..Settings::default() };
        let events = run(voice_only, "我们明天见面好吗");
        assert!(!sinks(&events).is_empty() && !events.iter().any(|e| matches!(e, Event::Show { .. } | Event::Draft { .. })));
    }

    #[test]
    fn our_own_voice_is_not_heard_as_speech() {
        let mut s = Session::new(Settings::default(), Script("hello there"), Echo);
        s.speaking(true);
        s.push(&tone(1000));
        assert!(s.held().is_empty());
        assert!(s.step(true).unwrap().is_empty());
    }

    #[test]
    fn audio_is_zeroed_as_it_is_done_with() {
        let mut s = Session::new(Settings::default(), Script("hello there"), Echo);
        s.push(&tone(1000));
        s.step(true).unwrap();
        assert!(s.held().is_empty());
        // SAFETY of the check: within capacity, and zeroed before truncation
        let spare = s.ears.pcm.spare_capacity_mut();
        assert!(spare.iter().take(RATE).all(|x| unsafe { x.assume_init() } == 0));
    }

    #[test]
    fn a_segments_audio_only_grows() {
        /// Fails if a segment's audio is not the last call's and more
        struct Growing(u64, Vec<i16>, usize);
        impl Recogniser for Growing {
            fn recognise(&mut self, segment: u64, pcm: &[i16], _: bool) -> Result<Heard, String> {
                if segment != self.0 {
                    (self.0, self.1) = (segment, Vec::new());
                }
                assert!(pcm.starts_with(&self.1), "the front of the segment moved");
                self.1 = pcm.to_vec();
                self.2 += 1;
                Ok(Heard { text: "words".into(), ..Heard::default() })
            }
        }
        // quiet speech, then a fan loud enough that its start no longer counts
        let mut s = Session::new(Settings { most_ms: 9_000, ..Settings::default() }, Growing(0, Vec::new(), 0), Echo);
        s.push(&vec![2; RATE]);
        s.step(false).unwrap();
        for i in 0..30i16 {
            s.push(&(0..RATE / 2).map(|n| 20 + i * 12 + (n % 7) as i16).collect::<Vec<_>>());
            s.step(false).unwrap();
        }
        assert!(s.ears.asr.2 > 10);
    }

    #[test]
    fn a_long_speech_is_cut_and_the_buffer_never_grows() {
        let mut s = Session::new(Settings { most_ms: 2000, ..Settings::default() }, Script("a b c d e f g h i j k l"), Echo);
        let room = s.ears.pcm.capacity();
        for _ in 0..40 {
            s.push(&tone(500));
            s.step(false).unwrap();
        }
        s.push(&tone(60_000));
        assert_eq!(s.ears.pcm.capacity(), room);
        assert!(s.ears.segment >= 8);
    }
}
