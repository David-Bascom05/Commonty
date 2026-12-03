//! How a device joins an account and opens it (docs/design/accounts.md,
//! Signing in). Not built yet: the shape the pieces plug into.
//!
//! - Approve: a device already in approves this one from the code or QR code
//!   it shows (storage's device join). After that this device opens with its
//!   own login: the key store's unlock (Device::unlock), gated by the system.
//! - SecurityKey: a security key, spoken to directly (libfido2 or
//!   authenticator-rs); its hmac-secret unlocks the account key. Every system.
//! - NativePasskey: a passkey run by the system itself, Android's Credential
//!   Manager and Windows' webauthn.dll; its PRF unlocks the account key.
//!
//! No passkey step ever runs in the window or any web page.
use commonty_app_core::commands::SignIn as Way;

pub trait SignIn: Send + Sync {
    /// the ways besides approval this device offers: "securityKey", "nativePasskey"
    fn ways(&self) -> Vec<String>;
    fn approve(&self, code: &str) -> Result<(), String>;
    fn security_key(&self) -> Result<(), String>;
    fn native_passkey(&self) -> Result<(), String>;
}

/// What there is until sign-in is built
pub struct NotYet;

impl SignIn for NotYet {
    fn ways(&self) -> Vec<String> {
        Vec::new()
    }
    fn approve(&self, _code: &str) -> Result<(), String> {
        Err("approving a new device is not built yet".into())
    }
    fn security_key(&self) -> Result<(), String> {
        Err("security keys are not built yet".into())
    }
    fn native_passkey(&self) -> Result<(), String> {
        Err("passkeys are not built yet".into())
    }
}

pub fn run(by: &dyn SignIn, way: &Way) -> Result<(), String> {
    match way {
        Way::Approve { code } => by.approve(code),
        Way::SecurityKey => by.security_key(),
        Way::NativePasskey => by.native_passkey(),
    }
}
