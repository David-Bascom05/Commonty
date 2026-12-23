//! The app's Mail (docs/design/email.md): the inbox opened on this device,
//! member mail sealed here, drafts, addresses and aliases
mod drafts;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_mail;
mod fetchers;
mod lists;
pub mod mail;
mod saves;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::mail::MailExt;
}

/// Registers Mail's part in the device's own work, before the window starts
pub fn register() {
    commonty_app_device::hooks::register("mail", &Mail);
}

struct Mail;

impl commonty_app_device::hooks::Service for Mail {
    fn keep_keys(&self, dir: &std::path::Path, client: &commonty_storage::client::Client, _epoch: u64) {
        saves::keep_keys(dir, client);
    }
    fn after_sync(&self, dir: &std::path::Path, client: &mut commonty_storage::client::Client) {
        if let Err(e) = drafts::push(dir, client) {
            eprintln!("mail: drafts left for the next sync: {e}");
        }
    }
    fn boxes_known(&self, device: &commonty_app_device::device::Device, boxes: &[commonty_app_device::hooks::BoxSeen]) {
        fetchers::name(device, boxes);
    }
}
