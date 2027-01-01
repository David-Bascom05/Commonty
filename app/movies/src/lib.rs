//! The app's Movies (docs/design/movies.md): the library opened on this
//! device, the player's conversions, casting to a TV
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
#[cfg(all(test, target_os = "linux"))]
mod e2e_here;
// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod e2e_no_wait;
#[cfg(all(test, unix))]
mod e2e_tv;
#[cfg(all(test, unix))]
mod named_on_a_device;
#[cfg(all(test, unix))]
mod e2e_links;
#[cfg(all(test, unix))]
mod e2e_trash;
pub mod movies;
pub mod movies_cast;
pub mod movies_cast_film;
pub mod movies_convert;
pub mod movies_on_tv;
mod movies_tv;
mod movies_named;
pub mod movies_here;
mod movies_links;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::Sitting;
use commonty_app_device::tvs::{Record, TvPart};
use commonty_storage::client::Client;
use commonty_storage_net::tv_give::Giving;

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
    fn tv_folders(&self) -> &'static [&'static str] {
        &["movies/"]
    }
    fn tv_part(&self, device: &Device, given: &serde_json::Value, giving: &mut Giving) -> Result<TvPart, String> {
        movies_tv::part(device, given, giving)
    }
    fn tv_left(&self, device: &Device, record: &Record) -> Result<(), String> {
        movies_tv::take_places(device, record)
    }
    fn forget(&self, _: &Device, _: u64) {
        movies::forget();
    }
    fn held(&self, device: &Device) -> u64 {
        movies::recent_held(device)
    }
    fn linked(&self, device: &Device, from: &[String]) -> Option<Result<(String, Vec<commonty_app_device::links::Want>), String>> {
        Some(movies_links::linked(device, from))
    }

    // behind the unlock, which waits for no upload
    fn after_unlock(&self, device: &Device) {
        movies_here::read_again(device);
        device.behind("movies", |s| movies::MoviesExt::movies_resume(s.device()));
    }
    fn boxes_changed(&self) {
        movies_convert::boxes_changed();
    }
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        movies_here::kept_files(device, id)
    }
    // what arrived while the library was not being watched
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains("movies") {
            // before a link says what is in it
            movies::read_later(device);
            movies_here::read_again(device);
        }
    }
}

/// Movies, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("movies", &Movies);
}
