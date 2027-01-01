//! The app's Passwords (docs/design/passwords.md): the Bitwarden server on
//! loopback (commonty-passwords), its records in the member's storage, its
//! unlock (the key store's PIN step) and its settings, built on the device
//! (commonty-app-device) and told what it does through its hooks. The window
//! gives it a `Shell` (events and bringing itself forward) when it starts
pub mod checks;
pub mod folders;
pub mod passwords;
mod passwords_here;
/// Reading other managers' files, as the server does (the window walk reads one with it)
pub use commonty_passwords::import;
mod passwords_links;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::passwords::PasswordsExt;
}

use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::Sitting;
use commonty_storage::client::Client;

struct Passwords;

impl Service for Passwords {
    // unlocked: the server answers its apps with the member's storage
    fn keep_keys(&self, sitting: &Sitting, _client: &Client) {
        passwords::unlocked(&sitting.device().dir);
    }
    fn forget(&self, device: &Device, _: u64) {
        passwords::locked(&device.dir);
    }
    fn revoked(&self, _: &Device) {
        passwords::left();
    }
    // after the unlock's sync, and whenever one changes: the folders shared with the member
    fn after_unlock(&self, device: &Device) {
        passwords::folders_read(device, None);
    }
    fn shared_changed(&self, device: &Device, ns: &Namespace) -> Option<Result<(), String>> {
        folders::is_one(ns).then(|| {
            passwords::folders_read(device, Some(ns));
            Ok(())
        })
    }
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        passwords_here::kept_files(device, id)
    }
    // after a sync: the files of attachments no entry names any more
    fn client_synced(&self, device: &Device, _: &Client) {
        passwords::let_files_go(device);
        passwords::bring_away(device);
    }
    // a sync or a change of the member's own space: the open index reads its records again
    fn records_changed(&self, device: &Device) {
        passwords::synced(&device.dir);
        passwords::note_sends(device);
    }
    fn linked(&self, device: &Device, from: &[String]) -> Option<Result<(String, Vec<commonty_app_device::links::Want>), String>> {
        Some(passwords_links::linked(device, from))
    }
    fn links_open_so_often(&self) -> bool {
        true
    }
    fn link_asks(&self, device: &Device, from: &[String]) -> Result<bool, String> {
        passwords_links::asks(device, from)
    }
}

/// Passwords, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("passwords", &Passwords);
}
