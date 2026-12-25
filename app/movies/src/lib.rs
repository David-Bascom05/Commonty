//! The app's Movies (docs/design/movies.md): the library opened on this
//! device, the player's conversions, casting to a TV and AirPlay
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod no_wait;
// ffmpeg's video, on Linux where the checks have it
#[cfg(all(test, target_os = "linux"))]
mod e2e_nowait;
pub mod movies;
pub mod movies_airplay;
pub mod movies_cast;
pub mod movies_cast_auth;
pub mod movies_convert;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::Sitting;
use commonty_storage::client::Client;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::movies::MoviesExt;
    pub use crate::movies_cast::MoviesCastExt;
    pub use crate::movies_convert::MoviesConvertExt;
}

struct Movies;

impl Service for Movies {
    fn keep_keys(&self, sitting: &Sitting, client: &Client) {
        movies::keep_keys(sitting, client);
    }
    fn forget(&self, _: &Device, _: u64) {
        movies::forget();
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
