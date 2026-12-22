//! The app's Mail (docs/design/email.md): the inbox opened on this device,
//! member mail sealed here, addresses and aliases
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_mail;
mod lists;
pub mod mail;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::mail::MailExt;
}
