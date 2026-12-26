//! Dictation's hotkey and typing on macOS (docs/design/dictation.md, The
//! global hotkey, Typing into other apps). The real code is in `imp`, built on
//! macOS only; the numbers it uses (key codes, modifier flags, runs of 20
//! UTF-16 units) are `commonty_voice::keys::mac`, tested everywhere.
#[cfg(target_os = "macos")]
mod imp;
#[cfg(target_os = "macos")]
pub use imp::*;
