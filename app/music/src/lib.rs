//! The app's Music (docs/design/music.md): the person's own library opened
//! on this device, Import, the player on the system's output, and the covers
//! the window's `photo:` scheme serves
pub mod music;
mod music_archive;
mod music_cast;
mod music_cast_serve;
mod music_heard;
mod music_lookup;
mod music_podcast;
mod music_radio;
mod music_servers;
mod music_remote;
mod music_server;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};

/// What this crate adds to the device
pub mod prelude {
    pub use crate::music::MusicExt;
}

struct Music;

impl Service for Music {
    // locked: the library is let go, a queue kept whole plays on, any other stops
    fn forget(&self, device: &Device, _ended: u64) {
        music::forget(device);
    }
}

/// Music, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("music", &Music);
}
