//! The app's game servers (docs/design/games.md): the window's `games`
//! command on this device, the servers' worlds kept in the owner's storage,
//! the library's covers, and guests at a server
#[cfg(all(test, unix))]
mod e2e_guests;
pub mod games;
pub mod games_covers;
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
    // the covers' share of the recently viewed budget
    fn held(&self, device: &Device) -> u64 {
        games_covers::held(device)
    }
}

/// Games, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("games", &Games);
}
