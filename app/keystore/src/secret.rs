//! Linux without a usable TPM: the desktop's keyring (Secret Service: GNOME
//! Keyring, KWallet), which the login unlocks
use crate::{check_name, Error, KeyStore, Result, Secret};
use secret_service::blocking::SecretService;
use secret_service::EncryptionType;
use std::collections::HashMap;
use zeroize::Zeroizing;

const APP: &str = "org.commonty.app";

pub struct SecretStore;

fn failed(e: secret_service::Error) -> Error {
    Error::Failed(format!("keyring: {e}"))
}

fn attributes(name: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", APP), ("name", name)])
}

impl SecretStore {
    /// None when no keyring answers on the session bus
    pub fn open() -> Option<SecretStore> {
        let ss = SecretService::connect(EncryptionType::Dh).ok()?;
        ss.get_default_collection().ok()?;
        Some(SecretStore)
    }
}

impl KeyStore for SecretStore {
    fn id(&self) -> &'static str {
        "secret-service"
    }

    fn kind(&self) -> &'static str {
        "the desktop keyring"
    }

    fn needs_pin(&self) -> bool {
        false
    }

    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let ss = SecretService::connect(EncryptionType::Dh).map_err(failed)?;
        let collection = ss.get_default_collection().map_err(failed)?;
        collection.ensure_unlocked().map_err(|_| Error::Refused)?;
        collection
            .create_item(
                &format!("Commonty {name}"),
                attributes(name),
                secret,
                true,
                "application/octet-stream",
            )
            .map_err(failed)?;
        Ok(())
    }

    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let ss = SecretService::connect(EncryptionType::Dh).map_err(failed)?;
        let found = ss.search_items(attributes(name)).map_err(failed)?;
        let item = match (found.unlocked.into_iter().next(), found.locked.into_iter().next()) {
            (Some(i), _) => i,
            (None, Some(i)) => {
                i.unlock().map_err(|_| Error::Refused)?;
                i
            }
            (None, None) => return Ok(None),
        };
        Ok(Some(Zeroizing::new(item.get_secret().map_err(failed)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only inside a private session bus with its own keyring
    // (COMMONTY_TEST_SECRET_SERVICE=1, set by app/keystore/test-session.sh):
    // never the person's own keyring
    #[test]
    fn kept_in_the_keyring_by_name() {
        if std::env::var("COMMONTY_TEST_SECRET_SERVICE").as_deref() != Ok("1") {
            eprintln!("no private keyring: run app/keystore/test-session.sh");
            return;
        }
        let s = SecretStore::open().expect("the private keyring answers");
        assert_eq!(s.get("test-absent", None).unwrap(), None);
        s.put("test-key", b"first", None).unwrap();
        s.put("test-key", b"second", None).unwrap();
        assert_eq!(s.get("test-key", None).unwrap().unwrap().as_slice(), b"second");
        s.put("test-other", b"other", None).unwrap();
        assert_eq!(s.get("test-key", None).unwrap().unwrap().as_slice(), b"second");
    }
}
