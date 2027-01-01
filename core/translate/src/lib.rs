//! The live translator's engine, for the app to run in its own process
//! (docs/design/translator-live.md). Sound goes in as the microphone hears
//! it; words come out as `Event`s while the person is still talking.
//!
//! ```text
//! let engine = Engine::load(&folder)?;  // seconds: not on the screen's thread
//! let talk = Talk { theirs: Lang::Zh, mine: Lang::En, listen_only: false };
//! let events = engine.start(talk, &begin)?; // `begin`: runs work on a thread of the app's
//! // the microphone's thread             // another thread
//! engine.feed(&samples);                 for event in events { show(event) }
//! engine.stop();                         // the last words come, then `events` ends
//! engine.unload();                       // the memory is given back
//! ```
//!
//! - `engine`: the whole interface; `Engine::write` is for typed text, a piece
//!   (`pieces`) at a time
//! - `pack`: the models' files, their hashes and licences
//! - `tongues`: the languages for typed text
//! - `standin` (feature `stand-in`): scripted words, for screens and tests

mod audio;
mod clock;
mod commit;
#[cfg(test)]
mod contract_test;
pub mod engine;
mod listen;
#[cfg(any(target_os = "android", target_os = "linux"))]
mod native;
pub mod pack;
#[cfg(any(test, feature = "stand-in"))]
pub mod standin;
mod talk;
mod text;
pub mod tongues;

/// Times of day as a clock shows them, as the model gets them; `last`: the text
/// is whole
pub use clock::told as times_told;
pub use engine::{Engine, Error, Event, Talk};
pub use text::{detect, pieces};
pub use tongues::Tongue;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Zh,
}
