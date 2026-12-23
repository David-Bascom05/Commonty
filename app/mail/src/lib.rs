//! The app's Mail (docs/design/email.md): the inbox opened on this device,
//! member mail sealed here, addresses and aliases
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_mail;
mod fetchers;
mod lists;
pub mod mail;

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
    fn take_in_mail(&self, device: &commonty_app_device::device::Device) -> Result<(), String> {
        mail::MailExt::take_in_mail(device).map(|_| ())
    }
    // it holds nothing of its own: lists are read from storage each time, and
    // a message's files being written are the device's, gone with its client
    fn forget(&self, _: &commonty_app_device::device::Device, _: u64) {}
    fn boxes_known(&self, device: &commonty_app_device::device::Device, boxes: &[commonty_app_device::hooks::BoxSeen]) {
        fetchers::name(device, boxes);
    }
}
