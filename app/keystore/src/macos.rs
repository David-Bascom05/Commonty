//! Mac: the login keychain, which the Mac login unlocks. Not the data
//! protection keychain or the Secure Enclave: both need an app signed with
//! a paid Apple account (docs/design/app.md)
use crate::{check_name, Error, KeyStore, Result, Secret};
use security_framework::passwords::{get_generic_password, set_generic_password};
use zeroize::Zeroizing;

const SERVICE: &str = "org.commonty.app";
const NOT_FOUND: i32 = -25300;
const AUTH_FAILED: i32 = -25293;
const USER_CANCELED: i32 = -128;

pub struct KeychainStore;

impl KeyStore for KeychainStore {
    fn id(&self) -> &'static str {
        "keychain"
    }
    fn kind(&self) -> &'static str {
        "the login keychain"
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        set_generic_password(SERVICE, name, secret).map_err(|e| match e.code() {
            AUTH_FAILED | USER_CANCELED => Error::Refused,
            _ => Error::Failed(format!("keychain: {e}")),
        })
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        match get_generic_password(SERVICE, name) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) if matches!(e.code(), AUTH_FAILED | USER_CANCELED) => Err(Error::Refused),
            Err(e) => Err(Error::Failed(format!("keychain: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs on GitHub's Mac runners, whose login keychain is unlocked
    #[test]
    fn kept_in_the_login_keychain() {
        let name = format!("test-{}", std::process::id());
        let s = KeychainStore;
        assert_eq!(s.get(&name, None).unwrap(), None);
        s.put(&name, b"one", None).unwrap();
        s.put(&name, b"two", None).unwrap();
        assert_eq!(s.get(&name, None).unwrap().unwrap().as_slice(), b"two");
        let _ = security_framework::passwords::delete_generic_password(SERVICE, &name);
    }
}
