//! Windows: the person, here now, by Windows Hello. A key the TPM holds for
//! this app (Windows Hello's own key credential) signs a fresh challenge,
//! and the TPM signs only after the person's gesture: the Hello PIN, a
//! face or a finger, every time. No Hello set up, no sensitive action:
//! it fails closed and says how to set one up
use crate::{Error, Result};
use windows::core::HSTRING;
use windows::Security::Credentials::{
    KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus,
};
use windows::Security::Cryptography::CryptographicBuffer;

const NAME: &str = "Commonty app presence";

pub const NOT_SET_UP: &str =
    "Windows Hello is not set up on this computer: set up a PIN in Settings, Accounts, Sign-in options, then try again";

fn failed(what: &str, e: windows::core::Error) -> Error {
    Error::Failed(format!("Windows Hello, {what}: {e}"))
}

/// Whether Windows Hello can be asked here
pub fn available() -> bool {
    KeyCredentialManager::IsSupportedAsync().and_then(|o| o.join()).unwrap_or(false)
}

fn status(s: KeyCredentialStatus) -> Result<()> {
    match s {
        KeyCredentialStatus::Success => Ok(()),
        KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => Err(Error::Refused),
        KeyCredentialStatus::NotFound => Err(Error::Failed(NOT_SET_UP.into())),
        other => Err(Error::Failed(format!("Windows Hello said no ({})", other.0))),
    }
}

pub fn presence(_reason: &str) -> Result<()> {
    if !available() {
        return Err(Error::Failed(NOT_SET_UP.into()));
    }
    let name = HSTRING::from(NAME);
    let mut found = KeyCredentialManager::OpenAsync(&name)
        .and_then(|o| o.join())
        .map_err(|e| failed("opening the key", e))?;
    if found.Status().map_err(|e| failed("opening the key", e))? != KeyCredentialStatus::Success {
        // made once, with the person's gesture, kept by the TPM
        found = KeyCredentialManager::RequestCreateAsync(&name, KeyCredentialCreationOption::ReplaceExisting)
            .and_then(|o| o.join())
            .map_err(|e| failed("making the key", e))?;
        status(found.Status().map_err(|e| failed("making the key", e))?)?;
    }
    let key = found.Credential().map_err(|e| failed("the key", e))?;
    let challenge = CryptographicBuffer::GenerateRandom(32).map_err(|e| failed("a challenge", e))?;
    let signed = key
        .RequestSignAsync(&challenge)
        .and_then(|o| o.join())
        .map_err(|e| failed("asking the person", e))?;
    status(signed.Status().map_err(|e| failed("asking the person", e))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub's Windows runners have no Windows Hello: there it must fail
    /// closed, saying how to set it up. Where Hello is set up, this would
    /// wait for a person, so it is not asked
    #[test]
    fn no_hello_no_sensitive_action() {
        if available() {
            eprintln!("Windows Hello is set up here: the gesture cannot be tested without a person");
            return;
        }
        assert_eq!(presence("test"), Err(Error::Failed(NOT_SET_UP.into())));
        let s = crate::DpapiStore::new(std::env::temp_dir().join(format!("hello-{}", std::process::id())));
        use crate::KeyStore;
        assert!(s.presence("test").is_err(), "the store asks Hello too");
    }
}
