//! The app's remote computers (docs/design/compute.md): made, listed,
//! started, stopped, reached, and the images they start from
pub mod computers;
pub mod images;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::computers::ComputersExt;
    pub use crate::images::ImagesExt;
}

use commonty_app_device::hooks::{self, Service};
use commonty_storage::client::Client;
use std::path::Path;

struct Computers;

impl Service for Computers {
    // the device key for the controller, kept for this sitting
    fn keep_keys(&self, dir: &Path, client: &Client, epoch: u64) {
        computers::keep_key(dir, client, epoch);
    }
    fn forget_keys(&self, dir: &Path) {
        computers::forget_key(dir);
    }
    fn forget(&self, device: &commonty_app_device::device::Device) {
        computers::forget_key(&device.dir);
    }
}

/// Remote computers, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("computers", &Computers);
}
