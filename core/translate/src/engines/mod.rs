//! The models, behind three traits: the session knows nothing of which
//! runtime or chip runs them.

pub mod checked;
pub mod llama;
pub mod process;

use crate::Lang;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Heard {
    pub text: String,
    /// the language, where the recogniser says
    pub lang: Option<Lang>,
    /// better words for the same sound, which may still come
    pub later: Option<Later>,
}

/// Words on their way. Whoever needs them waits, and nobody else does.
#[derive(Debug, Clone, Default)]
pub struct Later(Arc<(Mutex<Option<Option<String>>>, Condvar)>);

impl PartialEq for Later {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Later {}

impl Later {
    /// `None`: they will not come
    pub fn give(&self, text: Option<String>) {
        *self.0 .0.lock().unwrap_or_else(PoisonError::into_inner) = Some(text);
        self.0 .1.notify_all();
    }

    pub fn wait(&self, most: Duration) -> Option<String> {
        let slot = self.0 .0.lock().unwrap_or_else(PoisonError::into_inner);
        let (slot, _) = self.0 .1.wait_timeout_while(slot, most, |s| s.is_none()).unwrap_or_else(PoisonError::into_inner);
        slot.clone().flatten()
    }
}

/// A recogniser that writes as it hears, and never changes what it wrote
pub trait Streaming {
    /// The words that this new sound, right after the last, brought out
    fn hear(&mut self, pcm: &[i16]) -> Result<String, String>;
    /// Nothing more is coming: what is held back to hear more comes out
    fn finish(&mut self) -> Result<String, String>;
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
