//! The app's Passwords (docs/design/passwords.md): the Bitwarden server on
//! loopback (commonty-passwords), its records in the member's storage, its
//! unlock (the key store's PIN step) and its settings, built on the device
//! (commonty-app-device) and told what it does through its hooks. The window
//! gives it a `Shell` (events and bringing itself forward) when it starts
pub mod icons;
pub mod passwords;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::passwords::PasswordsExt;
}

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_storage::client::Client;
use std::path::Path;

struct Passwords;

impl Service for Passwords {
    // unlocked: the server answers its apps with the member's storage
    fn keep_keys(&self, dir: &Path, _client: &Client, _epoch: u64) {
        passwords::unlocked(dir);
    }
    // an idle lock, and a lock: Passwords closes, forgetting its keys
    fn forget_keys(&self, dir: &Path) {
        passwords::locked(dir);
    }
    fn forget(&self, device: &Device) {
        passwords::locked(&device.dir);
    }
    // a sync or a change of the member's own space: the open index reads its records again
    fn records_changed(&self, device: &Device) {
        passwords::synced(&device.dir);
    }
}

/// Passwords, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("passwords", &Passwords);
}
