//! The live translator's engine, for the app to run in its own process
//! (docs/design/translator-live.md). Sound goes in as the microphone hears
//! it; words come out as `Event`s while the person is still talking.
//!
//! ```text
//! let engine = Engine::load(&folder)?;  // seconds: not on the screen's thread
//! let events = engine.start(Talk { theirs: Lang::Zh, mine: Lang::En, listen_only: false })?;
//! // the microphone's thread             // another thread
//! engine.feed(&samples);                 for event in events { show(event) }
//! engine.stop();                         // the last words come, then `events` ends
//! engine.unload();                       // the memory is given back
//! ```
//!
//! - `engine`: the whole interface
//! - `pack`: the models' files, their hashes and licences
//! - `standin` (feature `stand-in`): scripted words, for screens and tests
//! - `voice`: the translations spoken while they are made (a prototype)

mod audio;
mod commit;
#[cfg(test)]
mod contract;
pub mod engine;
mod listen;
#[cfg(any(target_os = "android", target_os = "linux"))]
mod native;
pub mod pack;
#[cfg(any(test, feature = "stand-in"))]
pub mod standin;
mod talk;
mod text;
pub mod voice;

pub use engine::{Engine, Error, Event, Talk};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Zh,
}
