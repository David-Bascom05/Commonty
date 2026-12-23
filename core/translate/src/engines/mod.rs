//! The models, behind three traits: the session knows nothing of which
//! runtime or chip runs them.

pub mod checked;
pub mod llama;
pub mod process;

use crate::Lang;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    /// the language, where the recogniser says
    pub lang: Option<Lang>,
}

pub trait Recogniser {
    /// The words of the current segment's audio so far. Called again with
    /// more of the same segment; `segment` changes when a new one starts, so
    /// a streaming recogniser can feed only what is new. `last`: the segment
    /// is over, and what it holds back to hear more is to come out.
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    pub text: String,
    /// the bytes at the front of `text` the engine is sure of; 0 where it
    /// does not say
    pub sure: usize,
}

impl From<String> for Translation {
    fn from(text: String) -> Self {
        Translation { text, sure: 0 }
    }
}

pub trait Translator {
    /// A translation of `source` that starts with `committed`. Unless `last`,
    /// more is coming, and it may stop short of the end.
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<Translation, String>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spoken {
    /// from asking to the first sound
    pub first_ms: f64,
    pub audio_ms: f64,
    /// from asking until the last of the sound is made: the computer is busy
    pub total_ms: f64,
    /// silences while playback waits for more sound
    pub stall_ms: f64,
}

pub trait Speaker {
    fn speak(&mut self, lang: Lang, text: &str) -> Result<Spoken, String>;
}
