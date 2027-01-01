//! The app's Music (docs/design/music.md): the person's own library opened
//! on this device, Import, the player on the system's output, and the covers
//! the window's `photo:` scheme serves
mod catalogue;
pub mod music;
mod music_archive;
mod music_cast;
mod music_cast_serve;
mod music_family;
mod music_folders;
mod music_here;
mod music_history;
#[cfg(any(target_os = "linux", windows))]
mod music_keys;
mod music_lookup;
mod music_named;
mod music_links;
mod music_network;
// the phone's own controls: a computer has none
#[cfg(any(test, target_os = "android"))]
mod music_phone;
mod music_podcast;
mod podcast_news;
mod music_queue;
// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod e2e_queue;
#[cfg(all(test, unix))]
mod e2e_family;
#[cfg(all(test, unix))]
mod turn_test;
#[cfg(all(test, target_os = "linux"))]
mod e2e_here;
#[cfg(all(test, unix))]
mod e2e_links;
mod music_servers;
mod music_remote;
mod music_server;
mod music_sound;
mod music_times;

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
    // new songs in the watched folders come in, and what other devices added is kept
    fn after_unlock(&self, device: &Device) {
        music_folders::look(device);
        music_here::read_again(device);
    }
    // the queue and the place in its song go up with the last send
    fn closing(&self, device: &Device) {
        music::closing(device);
    }
    fn linked(&self, device: &Device, from: &[String]) -> Option<Result<(String, Vec<commonty_app_device::links::Want>), String>> {
        Some(music_links::linked(device, from))
    }
    fn link_leaves(&self, device: &Device, from: &[String]) -> Option<String> {
        music_links::leaves(device, from)
    }
    // no longer a member of the account: not even a queue kept whole plays on
    fn revoked(&self, _: &commonty_app_device::device::Device) {
        music::revoked();
    }
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        music_here::kept_files(device, id)
    }
    // a song that came from another device is kept with its album or playlist
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains("music") {
            // before a link says what is in it
            music::read_later(device);
            music_here::read_again(device);
        }
    }
}

/// Music, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("music", &Music);
}
