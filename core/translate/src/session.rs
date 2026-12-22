//! One in-person conversation: audio chunks in; words for the screen, the
//! earbuds and the phone's speaker out, while the speaker is still talking.

use crate::audio::{self, RATE};
use crate::engines::{Recogniser, Translator};
use crate::policy::{Committer, Policy};
use crate::{text, Lang};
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
    /// a pause this long ends a segment
    pub pause_ms: usize,
    /// a segment this long is ended anyway, so a pass stays quick
    pub most_ms: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mine: Lang::En, mode: Mode::Conversation, voice: true, screen: true, policy: Policy::Agree, source_hold: 1, pause_ms: 600, most_ms: 10_000 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// what was heard in this segment so far
    Heard { lang: Lang, text: String, last: bool },
    /// newly committed translation, for the screen
    Show { lang: Lang, new: String },
    /// a phrase to say
    Say { sink: Sink, lang: Lang, text: String },
    /// the segment's translation, whole
    Done { from: Lang, source: String, translation: String },
}

/// Audio before the first sound of a segment that is kept
const LEAD: usize = RATE / 5;

pub struct Session<R, T> {
    pub settings: Settings,
    pub asr: R,
    pub mt: T,
    pcm: Vec<i16>,
    segment: u64,
    /// speech has begun: from here the segment's audio only grows, as an
    /// engine that hears only what is new relies on
    open: bool,
    committer: Committer,
    translated: String,
    unsaid: String,
    /// our own voice is coming out of the phone's speaker
    speaking: bool,
    noise: audio::Noise,
}

impl<R: Recogniser, T: Translator> Session<R, T> {
    pub fn new(settings: Settings, asr: R, mt: T) -> Self {
        // room for the longest segment up front, so audio is never left
        // behind in a smaller buffer that growing gave back
        let room = (settings.most_ms + 5_000) * RATE / 1000;
        Session { settings, asr, mt, pcm: Vec::with_capacity(room), segment: 0, open: false, committer: Committer::default(), translated: String::new(), unsaid: String::new(), speaking: false, noise: audio::Noise::default() }
    }

    /// While our translation plays on the phone's speaker the microphone
    /// hears it, and it must not be translated back
    pub fn speaking(&mut self, on: bool) {
        self.speaking = on;
    }

    /// Audio as captured. What does not fit before the next step is dropped.
    pub fn push(&mut self, pcm: &[i16]) {
        if !self.speaking {
            let room = self.pcm.capacity() - self.pcm.len();
            self.noise.hear(pcm);
            self.pcm.extend_from_slice(&pcm[..pcm.len().min(room)]);
        }
    }

    /// The audio held, for the tests that show none is kept
    pub fn held(&self) -> &[i16] {
        &self.pcm
    }

    /// Works on what has arrived. `end`: no more audio is coming.
    pub fn step(&mut self, end: bool) -> Result<Vec<Event>, String> {
        let threshold = self.noise.threshold();
        if !self.open {
            let start = audio::speech_start(&self.pcm, threshold);
            self.forget(start.unwrap_or(self.pcm.len()).saturating_sub(LEAD));
            if start.is_none() {
                return Ok(Vec::new());
            }
            self.open = true;
        }
        let last = end || audio::trailing_silence_ms(&self.pcm, threshold) >= self.settings.pause_ms || self.pcm.len() * 1000 / RATE >= self.settings.most_ms;
        let heard = self.asr.recognise(self.segment, &self.pcm)?;
        let mut events = Vec::new();
        if !heard.text.is_empty() {
            let from = heard.lang.unwrap_or_else(|| text::detect(&heard.text));
            events.push(Event::Heard { lang: from, text: heard.text.clone(), last });
            if !(self.settings.mode == Mode::Listen && from == self.settings.mine) {
                self.translate(from, &heard.text, last, &mut events)?;
            }
        }
        if last {
            self.close();
        }
        Ok(events)
    }

    fn translate(&mut self, from: Lang, heard: &str, last: bool, events: &mut Vec<Event>) -> Result<(), String> {
        let to = match from {
            Lang::En => Lang::Zh,
            Lang::Zh => Lang::En,
        };
        let units = text::units(heard);
        let keep = if last { units.len() } else { units.len().saturating_sub(self.settings.source_hold) };
        let source = units[..keep].concat();
        let mut new = String::new();
        // offline says nothing before the pause, so nothing is made before it
        let wanted = last || (source != self.translated && self.settings.policy != Policy::Offline);
        if !source.is_empty() && wanted {
            let committed = self.committer.committed();
            let hypothesis = self.mt.translate(from, to, &source, &committed, last)?;
            new = self.committer.offer(self.settings.policy, &hypothesis, keep, last);
            self.translated = source;
        }
        let mine = from == self.settings.mine;
        if !new.is_empty() && self.settings.screen {
            events.push(Event::Show { lang: to, new: new.clone() });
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

    fn forget(&mut self, n: usize) {
        if n > 0 {
            let len = self.pcm.len();
            self.pcm.copy_within(n.., 0);
            self.pcm[len - n..].zeroize();
            self.pcm.truncate(len - n);
        }
    }

    fn close(&mut self) {
        let n = self.pcm.len();
        self.forget(n);
        self.segment += 1;
        self.open = false;
        self.committer = Committer::default();
        self.translated.clear();
        self.unsaid.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engines::Heard;

    /// Hears one word of a script for every 200 ms of audio
    pub struct Script(pub &'static str);

    impl Recogniser for Script {
        fn recognise(&mut self, _: u64, pcm: &[i16]) -> Result<Heard, String> {
            let threshold = audio::Noise::of(pcm);
            let end = audio::speech_end(pcm, 0.001_f32.max(threshold)).unwrap_or(0);
            let start = audio::speech_start(pcm, 0.001_f32.max(threshold)).unwrap_or(0);
            let n = (end - start) / (RATE / 5);
            Ok(Heard { text: text::units(self.0).into_iter().take(n).collect(), lang: None })
        }
    }

    /// Says each source unit back in the other language's form
    pub struct Echo;

    impl Translator for Echo {
        fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, _: bool) -> Result<String, String> {
            let n = text::units(source).len();
            let done = text::units(committed).len();
            let unit = if to == Lang::En { " word" } else { "字" };
            Ok(format!("{committed}{}", unit.repeat(n.saturating_sub(done))))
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
        assert!(!sinks(&events).is_empty() && !events.iter().any(|e| matches!(e, Event::Show { .. })));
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
        let spare = s.pcm.spare_capacity_mut();
        assert!(spare.iter().take(RATE).all(|x| unsafe { x.assume_init() } == 0));
    }

    #[test]
    fn a_segments_audio_only_grows() {
        /// Fails if a segment's audio is not the last call's and more
        struct Growing(u64, Vec<i16>, usize);
        impl Recogniser for Growing {
            fn recognise(&mut self, segment: u64, pcm: &[i16]) -> Result<Heard, String> {
                if segment != self.0 {
                    (self.0, self.1) = (segment, Vec::new());
                }
                assert!(pcm.starts_with(&self.1), "the front of the segment moved");
                self.1 = pcm.to_vec();
                self.2 += 1;
                Ok(Heard { text: "words".into(), lang: None })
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
        assert!(s.asr.2 > 10);
    }

    #[test]
    fn a_long_speech_is_cut_and_the_buffer_never_grows() {
        let mut s = Session::new(Settings { most_ms: 2000, ..Settings::default() }, Script("a b c d e f g h i j k l"), Echo);
        let room = s.pcm.capacity();
        for _ in 0..40 {
            s.push(&tone(500));
            s.step(false).unwrap();
        }
        s.push(&tone(60_000));
        assert_eq!(s.pcm.capacity(), room);
        assert!(s.segment >= 8);
    }
}
