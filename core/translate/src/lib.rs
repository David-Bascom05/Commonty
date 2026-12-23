//! The live translator's engine (docs/design/translator.md). Speech goes in
//! as it is heard; translated words come out while the speaker is still
//! talking, and are never taken back once said.
//!
//! - `text`: words for Latin script, characters for Chinese
//! - `audio`: finding speech and pauses
//! - `policy`: which words of a changing translation are safe to say
//! - `session`: one conversation, from audio chunks to words for each ear
//! - `sim`: a session on a clock, for measuring
//! - `live`: a session in real time, both halves at once, for measuring
//! - `metrics`: lag, BLEU and chrF
//! - `engines`: the models, behind traits

pub mod audio;
pub mod engines;
pub mod live;
pub mod metrics;
pub mod policy;
pub mod session;
pub mod sim;
pub mod text;

use serde::{Deserialize, Serialize};

/// A language of step one
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Zh,
}
