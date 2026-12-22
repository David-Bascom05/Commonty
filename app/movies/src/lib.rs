//! The app's Movies (docs/design/movies.md): the library opened on this
//! device, the player's conversions, casting to a TV and AirPlay
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
pub mod movies;
pub mod movies_airplay;
pub mod movies_cast;
pub mod movies_cast_auth;
pub mod movies_convert;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_storage::client::Client;
use std::path::Path;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::movies::MoviesExt;
    pub use crate::movies_cast::MoviesCastExt;
    pub use crate::movies_convert::MoviesConvertExt;
}

struct Movies;

impl Service for Movies {
    fn keep_keys(&self, dir: &Path, client: &Client, epoch: u64) {
        movies::keep_keys(dir, client, epoch);
    }
    fn forget_keys(&self, dir: &Path) {
        movies::forget_keys(dir);
    }
    fn forget(&self, device: &Device) {
        movies::forget(device);
    }
    fn held(&self, device: &Device) -> u64 {
        movies::recent_held(device)
    }
    fn boxes_changed(&self) {
        movies_convert::boxes_changed();
    }
}

/// Movies, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("movies", &Movies);
}
