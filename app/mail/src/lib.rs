//! The app's Mail (docs/design/email.md): the inbox opened on this device,
//! member mail sealed here, drafts, addresses and aliases
mod arrived;
mod asked;
mod drafts;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_mail;
mod fetchers;
mod lists;
pub mod mail;
mod mail_here;
mod old;
mod old_files;
mod opened;
mod outside;
mod pictures;
mod folders;
mod groups;
mod holiday;
mod labels;
mod later;
mod rules;
mod said;
mod server;
mod records;
mod send;
mod signature;
mod texts;
mod words;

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
    // the list it last read is in core's saves, the sitting's; a message's
    // files being written are the device's, gone with its client
    fn forget(&self, _: &commonty_app_device::device::Device, _: u64) {}
    fn revoked(&self, device: &commonty_app_device::device::Device) {
        texts::remove(device);
        opened::remove(device);
        old_files::remove(device);
    }
    // another device deleted some, or marked them as spam
    fn after_sync(&self, device: &commonty_app_device::device::Device) {
        opened::look(device);
        old::go_on(device);
        holiday::look(device);
    }
    fn after_unlock(&self, device: &commonty_app_device::device::Device) {
        old::go_on(device);
        holiday::look(device);
    }
    fn boxes_known(&self, device: &commonty_app_device::device::Device, boxes: &[commonty_app_device::hooks::BoxSeen]) {
        fetchers::name(device, boxes);
    }
    fn kept_files(&self, device: &commonty_app_device::device::Device, id: &str) -> Result<Option<Vec<String>>, String> {
        mail_here::kept_files(device, id)
    }
    fn texts(&self, device: &commonty_app_device::device::Device, wanted: Option<&std::collections::HashSet<String>>, take: &mut dyn FnMut(commonty_app_device::hooks::Said<'_>) -> bool) -> Result<(), String> {
        said::texts(device, wanted, take)
    }
}
