//! This device's own key pair for storage (storage's keys::DeviceKey): its
//! secret is kept by the app's key store and is in memory only while the app
//! is unlocked. Never the owner's master key, never a plain file
use commonty_app_keystore::KeyStore;
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Key, KeySigner};
use commonty_storage::Error;
use zeroize::Zeroizing;

pub const DEVICE_KEY: &str = "device-key";
/// the key a device being set up again makes, until it signs in with it
pub const DEVICE_KEY_AGAIN: &str = "device-key-again";
/// The same while the first name's key is the only one to the storage in
/// place (again.rs)
pub const DEVICE_KEY_AGAIN_2: &str = "device-key-again-2";
/// what an unlock says when the key store's key is gone (keystore Error::Gone)
pub const KEY_GONE: &str = "this device's key is gone";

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
        HeldKey::load_named(store, DEVICE_KEY, pin)
    }

    /// A new key under `name`, replacing what was there: a device being set
    /// up again, once the person signs in another way
    pub fn make(store: &dyn KeyStore, name: &str, pin: Option<&str>) -> Result<HeldKey, String> {
        if store.needs_pin() {
            check_new_pin(pin.unwrap_or_default())?;
        }
        let mut k = Zeroizing::new(vec![0u8; 32]);
        getrandom::getrandom(&mut k).map_err(|e| format!("no randomness: {e}"))?;
        store.put(name, &k, pin).map_err(|e| e.to_string())?;
        HeldKey::load_named(store, name, pin)
    }

    /// The key `make` left under `name`. Never another in its place: a storage
    /// is sealed to that one
    pub(crate) fn made(store: &dyn KeyStore, name: &str, pin: Option<&str>) -> Result<HeldKey, String> {
        match store.get(name, pin) {
            Ok(None) => Err("no new key was made for this device".into()),
            _ => HeldKey::load_named(store, name, pin),
        }
    }

    pub fn load_named(store: &dyn KeyStore, name: &str, pin: Option<&str>) -> Result<HeldKey, String> {
        let got = match store.get(name, pin) {
            Err(commonty_app_keystore::Error::Gone) => return Err(KEY_GONE.into()),
            other => other.map_err(|e| e.to_string())?,
        };
        let secret = match got {
            Some(k) => k,
            None => {
                if store.needs_pin() {
                    check_new_pin(pin.unwrap_or_default())?;
                }
                let mut k = Zeroizing::new(vec![0u8; 32]);
                getrandom::getrandom(&mut k).map_err(|e| format!("no randomness: {e}"))?;
                store.put(name, &k, pin).map_err(|e| e.to_string())?;
                // read back: a store that kept something else is found now
                store
                    .get(name, pin)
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

/// The person again, before something that needs more than an unlocked
/// app (turning Developer settings on, a login that asks for the PIN): the key store's own check, the PIN
/// where it wants one, and the key it opens must be the one this device holds
pub fn confirm(store: &dyn KeyStore, pin: Option<&str>, public: &Key, what: &str) -> Result<(), String> {
    store.presence(&format!("Commonty: {what}")).map_err(|e| format!("not confirmed: {e}"))?;
    let secret = match store.get(DEVICE_KEY, pin) {
        Ok(Some(k)) => k,
        Ok(None) => return Err("this device has no key yet".into()),
        Err(commonty_app_keystore::Error::Refused) => return Err("wrong PIN".into()),
        Err(e) => return Err(e.to_string()),
    };
    let bytes: Zeroizing<[u8; 32]> =
        Zeroizing::new(secret.as_slice().try_into().map_err(|_| "the device key is damaged")?);
    if FileDeviceKey::from_secret(*bytes).public() != *public {
        return Err("the key store holds another key than this device's".into());
    }
    Ok(())
}

/// The device key kept under a new PIN: opened with the current one, put
/// back under the new, and read back with it. The key itself stays the same;
/// it is never written anywhere else. `public` is the key this device holds
/// now, so a store that hands back another is caught before anything changes
pub fn change_pin(store: &dyn KeyStore, now: &str, new: &str, public: &Key) -> Result<(), String> {
    if !store.needs_pin() {
        return Err(format!("{} keeps this device's key without a PIN", store.kind()));
    }
    check_new_pin(new)?;
    let secret = match store.get(DEVICE_KEY, Some(now)) {
        Ok(Some(k)) => k,
        Ok(None) => return Err("this device has no key yet".into()),
        Err(commonty_app_keystore::Error::Refused) => return Err("wrong PIN".into()),
        Err(e) => return Err(e.to_string()),
    };
    let bytes: Zeroizing<[u8; 32]> =
        Zeroizing::new(secret.as_slice().try_into().map_err(|_| "the device key is damaged")?);
    if FileDeviceKey::from_secret(*bytes).public() != *public {
        return Err("the key store holds another key than this device's".into());
    }
    store.put(DEVICE_KEY, &secret, Some(new)).map_err(|e| e.to_string())?;
    let back = store.get(DEVICE_KEY, Some(new)).ok().flatten();
    if back.as_deref().map(|b| b.as_slice()) != Some(secret.as_slice()) {
        // kept under the PIN it had, as before
        store.put(DEVICE_KEY, &secret, Some(now)).map_err(|e| e.to_string())?;
        return Err("the key store did not keep the key under the new PIN".into());
    }
    Ok(())
}

/// The key a device set up again made, under `name`, kept as its device key from now on
/// (read back under `pin`); the one it replaces is not opened
pub fn promote(store: &dyn KeyStore, name: &str, pin: Option<&str>) -> Result<(), String> {
    let secret = store
        .get(name, pin)
        .map_err(|e| if matches!(e, commonty_app_keystore::Error::Gone) { KEY_GONE.to_string() } else { e.to_string() })?
        .ok_or("no new key was made for this device")?;
    crate::again::step();
    store.put(DEVICE_KEY, &secret, pin).map_err(|e| e.to_string())?;
    let back = store.get(DEVICE_KEY, pin).map_err(|e| e.to_string())?;
    if back.as_deref().map(|b| b.as_slice()) != Some(secret.as_slice()) {
        return Err("the key store did not keep the new device key".into());
    }
    Ok(())
}

impl HeldKey {
    /// The device key's Ed25519 secret, for the transport's node key: it
    /// proves to a box the key the account lists (docs/design/transport.md)
    pub fn transport_secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.signing_key().to_bytes())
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
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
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
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        for bad in [None, Some(""), Some("12345"), Some("1234567"), Some("12345a"), Some("１２３４５６")] {
            let err = HeldKey::load(&store, bad).err().unwrap();
            assert_eq!(err, "the device PIN must be exactly 6 digits", "{bad:?}");
        }
        assert!(store.get(DEVICE_KEY, Some("123456")).unwrap().is_none(), "nothing kept");
        HeldKey::load(&store, Some("123456")).unwrap();
    }

    #[test]
    fn a_new_pin_opens_the_same_key_and_the_old_one_no_longer_does() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        let a = HeldKey::load(&store, Some("246802")).unwrap();
        let me = a.public();
        assert_eq!(change_pin(&store, "111111", "135790", &me).unwrap_err(), "wrong PIN");
        assert_eq!(change_pin(&store, "246802", "1357", &me).unwrap_err(), "the device PIN must be exactly 6 digits");
        assert!(change_pin(&store, "246802", "135790", &[9; 32]).is_err(), "another key is not re-kept");
        HeldKey::load(&store, Some("246802")).unwrap();
        change_pin(&store, "246802", "135790", &me).unwrap();
        let b = HeldKey::load(&store, Some("135790")).unwrap();
        assert_eq!(b.public(), me);
        assert_eq!(b.seal_public(), a.seal_public());
        assert!(HeldKey::load(&store, Some("246802")).is_err(), "the old PIN no longer opens it");
    }

    #[test]
    fn an_existing_key_opens_with_its_pin_whatever_its_length() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        let k = vec![7u8; 32];
        store.put(DEVICE_KEY, &k, Some("4321")).unwrap();
        HeldKey::load(&store, Some("4321")).unwrap();
    }
}
