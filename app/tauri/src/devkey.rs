//! This device's own key pair for storage (storage's keys::DeviceKey): its
//! secret is kept by the app's key store and is in memory only while the app
//! is unlocked. Never the owner's master key, never a plain file
use commonty_app_keystore::KeyStore;
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Key, KeySigner};
use commonty_storage::Error;
use zeroize::Zeroizing;

pub const DEVICE_KEY: &str = "device-key";

pub struct HeldKey(FileDeviceKey);

pub const PIN_LENGTH: usize = 6;

/// A new device PIN is exactly 6 digits. Only checked when one is set: an
/// existing key opens with the PIN it was made with
pub fn check_new_pin(pin: &str) -> Result<(), String> {
    if pin.len() == PIN_LENGTH && pin.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(format!("the device PIN must be exactly {PIN_LENGTH} digits"))
    }
}

impl HeldKey {
    /// The device's key, opened with the system's own check; the first
    /// unlock makes it
    pub fn load(store: &dyn KeyStore, pin: Option<&str>) -> Result<HeldKey, String> {
        let secret = match store.get(DEVICE_KEY, pin).map_err(|e| e.to_string())? {
            Some(k) => k,
            None => {
                if store.needs_pin() {
                    check_new_pin(pin.unwrap_or_default())?;
                }
                let mut k = Zeroizing::new(vec![0u8; 32]);
                getrandom::getrandom(&mut k).map_err(|e| format!("no randomness: {e}"))?;
                store.put(DEVICE_KEY, &k, pin).map_err(|e| e.to_string())?;
                // read back: a store that kept something else is found now
                store
                    .get(DEVICE_KEY, pin)
                    .map_err(|e| e.to_string())?
                    .filter(|back| back.as_slice() == k.as_slice())
                    .ok_or("the key store did not keep the device key")?
            }
        };
        let bytes: Zeroizing<[u8; 32]> = Zeroizing::new(
            secret
                .as_slice()
                .try_into()
                .map_err(|_| "the device key is damaged")?,
        );
        Ok(HeldKey(FileDeviceKey::from_secret(*bytes)))
    }
}

impl KeySigner for HeldKey {
    fn public(&self) -> Key {
        self.0.public()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        KeySigner::sign(&self.0, message)
    }
}

impl DeviceKey for HeldKey {
    fn seal_public(&self) -> Key {
        self.0.seal_public()
    }
    fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.0.unseal(sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_keystore::FileStore;
    use commonty_storage::keys::seal_to;

    #[test]
    fn the_key_stores_window_is_the_idle_lock() {
        assert_eq!(
            commonty_app_keystore::AUTH_WINDOW_SECS as u64,
            commonty_app_core::lock::DEFAULT_IDLE_MINUTES * 60
        );
    }

    #[test]
    fn made_once_kept_in_the_store_and_opened_with_the_pin_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("keys"));
        let a = HeldKey::load(&store, Some("246802")).unwrap();
        let b = HeldKey::load(&store, Some("246802")).unwrap();
        assert_eq!(a.public(), b.public());
        assert_eq!(a.seal_public(), b.seal_public());
        assert!(HeldKey::load(&store, Some("135790")).is_err());
        let sealed = seal_to(&a.seal_public(), b"generation").unwrap();
        assert_eq!(b.unseal(&sealed).unwrap(), b"generation");
        let msg = b"a record";
        assert!(commonty_storage::keys::verify(&a.public(), msg, &b.sign(msg)));
    }

    #[test]
    fn a_new_pin_is_exactly_six_digits() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("keys"));
        for bad in [None, Some(""), Some("12345"), Some("1234567"), Some("12345a"), Some("１２３４５６")] {
            let err = HeldKey::load(&store, bad).err().unwrap();
            assert_eq!(err, "the device PIN must be exactly 6 digits", "{bad:?}");
        }
        assert!(store.get(DEVICE_KEY, Some("123456")).unwrap().is_none(), "nothing kept");
        HeldKey::load(&store, Some("123456")).unwrap();
    }

    #[test]
    fn an_existing_key_opens_with_its_pin_whatever_its_length() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("keys"));
        let k = vec![7u8; 32];
        store.put(DEVICE_KEY, &k, Some("4321")).unwrap();
        HeldKey::load(&store, Some("4321")).unwrap();
    }
}
