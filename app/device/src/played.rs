//! A part of a video read for the window's player (Photos' and Movies'):
//! its bytes, where they start, and the whole file's length
pub struct Played { pub bytes: Vec<u8>, pub start: u64, pub total: u64 }
