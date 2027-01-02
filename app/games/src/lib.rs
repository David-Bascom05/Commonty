//! The app's game servers (docs/design/games.md): the window's `games`
//! command on this device, the servers' worlds kept in the owner's storage,
//! the library's covers, and guests at a server
#[cfg(all(test, unix))]
mod e2e_guests;
mod find;
pub mod games;
pub mod games_covers;
pub mod games_mods;
pub mod games_worlds;
pub mod guests;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};

/// What this crate adds to the device
pub mod prelude {
    pub use crate::guests::GuestsExt;
}

struct Games;

impl Service for Games {
    fn finder(&self) -> Option<&'static dyn commonty_app_device::find::Finder> {
        Some(&find::Finds)
    }
    fn keep_keys(&self, sitting: &commonty_app_device::sitting::Sitting, client: &commonty_storage::client::Client) {
        if let Err(e) = games::seal_before(&sitting.device().dir, client.device_key().as_ref()) {
            eprintln!("games: the earlier list is not taken over yet: {e}");
        }
    }
    fn forget(&self, _: &Device, ended: u64) {
        games::live().forget(ended);
    }
    // the covers' share of the recently viewed budget
    fn held(&self, device: &Device) -> u64 {
        games_covers::held(device)
    }

    fn running(&self, device: &Device) -> Vec<serde_json::Value> {
        games::live().running(&games::Live::new(device))
    }

    // as its page's Stop: each game saves and stops before its server does
    fn stop(&self, device: &Device, ids: &[String]) -> Result<(), String> {
        let src: std::sync::Arc<dyn games::Source> = std::sync::Arc::new(games::Live::new(device));
        games::live().stop_all(&src, ids)
    }

}

/// Games, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("games", &Games);
}
