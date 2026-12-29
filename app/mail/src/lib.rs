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
mod records;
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
    fn boxes_known(&self, device: &commonty_app_device::device::Device, boxes: &[commonty_app_device::hooks::BoxSeen]) {
        fetchers::name(device, boxes);
    }
    fn kept_files(&self, device: &commonty_app_device::device::Device, id: &str) -> Result<Option<Vec<String>>, String> {
        mail_here::kept_files(device, id)
    }
    fn texts(&self, device: &commonty_app_device::device::Device, wanted: Option<&std::collections::HashSet<String>>, take: &mut dyn FnMut(commonty_app_device::hooks::Said<'_>) -> bool) -> Result<(), String> {
        asked::texts(device, wanted, take)
    }
}
