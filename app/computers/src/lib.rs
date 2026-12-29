//! The app's remote computers (docs/design/compute.md): made, listed,
//! started, stopped, reached, and the images they start from
pub mod computers;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod desktop;
pub mod images;
pub mod kept;
pub mod keys;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod reach;
pub mod saves;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod terminal;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod wished;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::computers::ComputersExt;
    pub use crate::images::ImagesExt;
}

use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::Sitting;
use commonty_storage::client::Client;

struct Computers;

impl Service for Computers {
    // the device key for the controller, kept for this sitting
    fn keep_keys(&self, sitting: &Sitting, client: &Client) {
        computers::keep_key(sitting, client);
    }
    fn forget(&self, _: &commonty_app_device::device::Device, ended: u64) {
        computers::forget(ended);
        images::forget(ended);
    }
}

/// Remote computers, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("computers", &Computers);
}
