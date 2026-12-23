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

    // Games is listed once the controller offers it: a box can run a game
    fn offered(&self, device: &Device) -> bool {
        device.bound().is_some_and(|b| games::live().offered(&games::Live::new(device), &b.username))
    }

    fn running(&self, device: &Device) -> Vec<serde_json::Value> {
        games::live().running(&games::Live::new(device))
    }

    // stopped at the controller: each box stops its game with the world backed up
    fn stop(&self, device: &Device, ids: &[String]) -> Result<(), String> {
        for id in ids {
            let changed = games::controller_call(device, "game-change", &serde_json::json!({ "id": id, "do": "stop" })).map_err(games::plain)?;
            games::live().stopped(&games::Live::new(device), &changed);
        }
        Ok(())
    }
}

/// Games, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("games", &Games);
}
