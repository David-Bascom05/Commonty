//! The app's Mail (docs/design/email.md): the inbox opened on this device,
//! member mail sealed here, addresses and aliases
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_mail;
pub mod mail;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::mail::MailExt;
}

struct Mail;

impl commonty_app_device::hooks::Service for Mail {
    fn take_in_mail(&self, device: &commonty_app_device::device::Device) -> Result<(), String> {
        mail::MailExt::take_in_mail(device).map(|_| ())
    }
}

/// Mail, told what the device does (commonty_app_device::hooks)
pub fn register() {
    commonty_app_device::hooks::register("mail", &Mail);
}
