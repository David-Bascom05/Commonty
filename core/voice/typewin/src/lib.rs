//! Dictation's hotkey and typing on Windows (docs/design/dictation.md, The
//! global hotkey, Typing into other apps). The real code is in `imp`, built
//! on Windows only; this file is what the other systems see: nothing. The
//! numbers it uses (virtual-key codes, UTF-16 units) are `commonty_voice::keys`,
//! tested everywhere.
#[cfg(windows)]
mod front;
#[cfg(windows)]
mod imp;
#[cfg(windows)]
mod selected;
#[cfg(windows)]
pub use front::*;
#[cfg(windows)]
pub use imp::*;
#[cfg(windows)]
pub use selected::{secret, selected, takes_text};
