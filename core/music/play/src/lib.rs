//! Commonty Music's player (docs/design/music.md, Playing; Playing while
//! locked; Quality): our own, so play is gapless, the codecs are the same
//! on every system, and it plays on with the window closed or the phone
//! locked. Files are read by range from the store and decrypted in memory;
//! nothing plaintext is written to disk.
pub mod decode;
pub mod encode;
mod flac;
pub mod equalizer;
pub mod gain;
pub mod loudness;
pub mod ogg;
pub mod output;
pub mod player;
pub mod quality;
pub mod queue;
pub mod resample;
pub mod source;
pub mod stretch;

pub use encode::{encode_small, Small};
pub use gain::Gain;
pub use output::{CpalOutput, NullClock, NullOutput, OutFormat, Output};
pub use player::{Alive, Clock, Feed, Heard, Listened, Player, Refused, Sleep, Status, CLOCK_BACK_MS, LOCKED_MOST_MS};
pub use quality::{Network, Version};
pub use queue::{FileHandle, Item, Library, LockedQueue, Of, Repeat, State};
pub use source::RangeSource;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// a format, codec or layout the player does not take
    Unsupported(String),
    /// a file broken where it matters
    Broken(String),
    Encode(String),
    Output(String),
    /// no small copy for a lossy original small enough already
    NotWanted,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "read failed: {e}"),
            Error::Unsupported(w) => write!(f, "not supported: {w}"),
            Error::Broken(w) => write!(f, "broken file: {w}"),
            Error::Encode(w) => write!(f, "encoding failed: {w}"),
            Error::Output(w) => write!(f, "audio output: {w}"),
            Error::NotWanted => write!(f, "no small copy is made for this file"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
