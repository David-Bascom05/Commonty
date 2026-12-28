//! This device's own key pair for storage (storage's keys::DeviceKey): its
//! secret is kept by the app's key store and is in memory only while the app
//! is unlocked. Never the owner's master key, never a plain file
use commonty_app_keystore::KeyStore;
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Key, KeySigner};
use commonty_storage::Error;
use std::path::Path;
use zeroize::Zeroizing;

pub const DEVICE_KEY: &str = "device-key";
/// the key a device being set up again makes, until it signs in with it
pub const DEVICE_KEY_AGAIN: &str = "device-key-again";
/// The same while the first name's key is the only one to the storage in
/// place (again.rs)
pub const DEVICE_KEY_AGAIN_2: &str = "device-key-again-2";
/// what an unlock says when the key store's key is gone (keystore Error::Gone)
pub const KEY_GONE: &str = "this device's key is gone";

/// Passwords' keys for the Bitwarden apps of this device, kept under the same
/// PIN (commonty_passwords::KEY_NAME). Passwords makes new ones when there are
/// none, and those apps sign in once more
pub const PASSWORDS_KEYS: &str = "passwords-keys";
// Passwords' keys under a new PIN, beside those in place until the device key
// is under it too: whichever PIN is the device's, one of the two opens
const PASSWORDS_KEYS_NEXT: &str = "passwords-keys-next";
// in the app's folder while every key here is under the one PIN; with `HELD`
// in it, all but Passwords' keys, which something is still sealed with
const ONE_PIN: &str = "one-pin";
const HELD: &[u8] = b"held";
// what Passwords seals with them on this device alone: unfinished entries, a
// folder of them, and the passwords made lately
pub const PASSWORDS_UNFINISHED: &str = "passwords-unfinished";
pub const PASSWORDS_MADE: &str = "passwords-made";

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

/// Every key kept under a new PIN: opened with the current one, put back
/// under the new, and read back with it. The keys themselves stay the same;
/// they are never written anywhere else. `public` is the key this device holds
/// now, so a store that hands back another is caught before anything changes.
///
/// Until the device key is under the new PIN the one it had opens this device,
/// and from then on the new one; Passwords' keys are there under both till
/// then. A change that stops is put right at the next unlock (`one_pin`)
pub fn change_pin(store: &dyn KeyStore, dir: &Path, now: &str, new: &str, public: &Key) -> Result<(), String> {
    use commonty_app_keystore::Error;
    if !store.needs_pin() {
        return Err(format!("{} keeps this device's key without a PIN", store.kind()));
    }
    check_new_pin(new)?;
    let text = |e: Error| e.to_string();
    let secret = match store.get(DEVICE_KEY, Some(now)) {
        Ok(Some(k)) => k,
        Ok(None) => return Err("this device has no key yet".into()),
        Err(Error::Refused) => return Err("wrong PIN".into()),
        Err(e) => return Err(e.to_string()),
    };
    let bytes: Zeroizing<[u8; 32]> =
        Zeroizing::new(secret.as_slice().try_into().map_err(|_| "the device key is damaged")?);
    if FileDeviceKey::from_secret(*bytes).public() != *public {
        return Err("the key store holds another key than this device's".into());
    }
    not_one_pin(dir)?;
    spares_out(store, dir)?;
    next_in_place(store, now)?;
    let mut held = false;
    let passwords = match store.get(PASSWORDS_KEYS, Some(now)) {
        Err(Error::Refused | Error::Gone) => {
            held = !passwords_out(store, dir)?;
            None
        }
        other => other.map_err(text)?,
    };
    let kept = passwords.map_or(Ok(()), |k| put_whole(store, PASSWORDS_KEYS_NEXT, &k, new)).and_then(|()| put_whole(store, DEVICE_KEY, &secret, new));
    if let Err(e) = kept {
        // the key is not lost if the new entry is unreadable
        store.put(DEVICE_KEY, &secret, Some(now)).map_err(text)?;
        store.delete_key(PASSWORDS_KEYS_NEXT).map_err(text)?;
        return Err(e);
    }
    // the PIN is the new one from here: what fails now is done at the next unlock
    match next_in_place(store, new) {
        Ok(()) => is_one_pin(dir, held),
        Err(e) => eprintln!("Passwords' keys are not in place under the new PIN yet: {e}"),
    }
    Ok(())
}

// put, and read back the same
fn put_whole(store: &dyn KeyStore, name: &str, secret: &[u8], pin: &str) -> Result<(), String> {
    store.put(name, secret, Some(pin)).map_err(|e| e.to_string())?;
    match store.get(name, Some(pin)) {
        Ok(Some(back)) if back.as_slice() == secret => Ok(()),
        _ => Err("the key store did not keep the key under the new PIN".into()),
    }
}

// Passwords' keys as a new PIN left them beside those in place: taken if
// `pin`, the device's, opens them, else those in place are the ones it opens
fn next_in_place(store: &dyn KeyStore, pin: &str) -> Result<(), String> {
    use commonty_app_keystore::Error;
    match store.get(PASSWORDS_KEYS_NEXT, Some(pin)) {
        Ok(None) => return Ok(()),
        Ok(Some(k)) => put_whole(store, PASSWORDS_KEYS, &k, pin)?,
        Err(Error::Refused | Error::Gone) => {}
        Err(e) => return Err(e.to_string()),
    }
    store.delete_key(PASSWORDS_KEYS_NEXT).map_err(|e| e.to_string())
}

/// At an unlock with `pin`, which opened the device key: what is still under
/// another PIN goes, whatever left it there (a change cut short, setting the
/// device up again). Looked for until it is known that nothing is: a wrong PIN
/// counts at the TPM, so not at every unlock
pub(crate) fn one_pin(store: &dyn KeyStore, dir: &Path, pin: &str) -> Result<(), String> {
    use commonty_app_keystore::Error;
    let text = |e: Error| e.to_string();
    spares_out(store, dir)?;
    match std::fs::read(dir.join(ONE_PIN)) {
        Ok(is) if is != HELD || sealed_with_passwords_keys(dir) => return Ok(()),
        _ => {}
    }
    store.tidy().map_err(text)?;
    next_in_place(store, pin)?;
    let held = match store.get(PASSWORDS_KEYS, Some(pin)) {
        Err(Error::Refused | Error::Gone) => !passwords_out(store, dir)?,
        other => other.map(|_| false).map_err(text)?,
    };
    is_one_pin(dir, held);
    Ok(())
}

/// Whether something of the person's opens with Passwords' keys alone. What
/// cannot be looked at counts as there
pub fn sealed_with_passwords_keys(dir: &Path) -> bool {
    let none = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let unfinished = match std::fs::read_dir(dir.join(PASSWORDS_UNFINISHED)) {
        // one cut short while it was written has the earlier one beside it
        Ok(mut all) => all.any(|e| e.map_or(true, |e| e.path().extension().is_none_or(|x| x != "tmp"))),
        Err(e) => !none(&e),
    };
    unfinished || std::fs::symlink_metadata(dir.join(PASSWORDS_MADE)).map_or_else(|e| !none(&e), |_| true)
}

// Passwords' keys, which the device's PIN does not open, go; not while
// something is sealed with them. Whether they went
fn passwords_out(store: &dyn KeyStore, dir: &Path) -> Result<bool, String> {
    if sealed_with_passwords_keys(dir) {
        return Ok(false);
    }
    store.delete_key(PASSWORDS_KEYS).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Whether Passwords' keys are known to be under another PIN than the
/// device's: the store is not asked for them again with this one, which would
/// count as a wrong PIN each time. A note that cannot be read says nothing: it is asked
pub fn passwords_shut(dir: &Path) -> bool {
    match commonty_storage::kept::read(&dir.join(ONE_PIN)) {
        Ok(is) => is.is_some_and(|is| is.as_slice() == HELD),
        Err(e) => {
            eprintln!("whether every key is under one PIN cannot be read: {e}");
            false
        }
    }
}

/// Noted, once the device's own PIN did not open them. Where nothing is known
/// yet the next unlock looks at every key (`one_pin`)
pub fn passwords_are_shut(dir: &Path) {
    if dir.join(ONE_PIN).exists() {
        is_one_pin(dir, true);
    }
}

/// Passwords' keys kept under `pin`, the device's, in the place of those
/// there. A stop on the way leaves the earlier ones, or is put right at the
/// next unlock (`one_pin`)
pub fn keep_passwords_keys(store: &dyn KeyStore, dir: &Path, keys: &[u8], pin: Option<&str>) -> Result<(), String> {
    let Some(pin) = pin.filter(|_| store.needs_pin()) else {
        return store.put(PASSWORDS_KEYS, keys, pin).map_err(|e| e.to_string());
    };
    let known = dir.join(ONE_PIN).exists();
    not_one_pin(dir)?;
    put_whole(store, PASSWORDS_KEYS_NEXT, keys, pin)?;
    next_in_place(store, pin)?;
    if known {
        is_one_pin(dir, false);
    }
    Ok(())
}

/// Before a key goes under a PIN the others may not be under
pub(crate) fn not_one_pin(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(ONE_PIN)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => commonty_storage::boxes::sync_dir(dir).map_err(|e| e.to_string()),
    }
}

// not written: looked for once more at the next unlock
fn is_one_pin(dir: &Path, held: bool) {
    if let Err(e) = commonty_storage::boxes::atomic_write(dir, ONE_PIN, if held { HELD } else { b"1" }, None) {
        eprintln!("that every key is under one PIN is not noted: {e}");
    }
}

// The names a device being set up again made its key under: this device's own
// is in its place, or it came to nothing. Not while one is still to be taken
fn spares_out(store: &dyn KeyStore, dir: &Path) -> Result<(), String> {
    if crate::again::taking_key(dir).map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    for name in [DEVICE_KEY_AGAIN, DEVICE_KEY_AGAIN_2] {
        store.delete_key(name).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The key a device set up again made, under `name`, kept as its device key from now on
/// (read back under `pin`); the one it replaces is not opened
pub fn promote(store: &dyn KeyStore, dir: &Path, name: &str, pin: Option<&str>) -> Result<(), String> {
    not_one_pin(dir)?;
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
        assert_eq!(change_pin(&store, dir.path(), "111111", "135790", &me).unwrap_err(), "wrong PIN");
        assert_eq!(change_pin(&store, dir.path(), "246802", "1357", &me).unwrap_err(), "the device PIN must be exactly 6 digits");
        assert!(change_pin(&store, dir.path(), "246802", "135790", &[9; 32]).is_err(), "another key is not re-kept");
        HeldKey::load(&store, Some("246802")).unwrap();
        change_pin(&store, dir.path(), "246802", "135790", &me).unwrap();
        let b = HeldKey::load(&store, Some("135790")).unwrap();
        assert_eq!(b.public(), me);
        assert_eq!(b.seal_public(), a.seal_public());
        assert!(HeldKey::load(&store, Some("246802")).is_err(), "the old PIN no longer opens it");
    }

    const EARLIER: &str = "111222";
    const OLD: &str = "246802";
    const NEW: &str = "135790";
    const KEY: [u8; 32] = [7; 32];
    const BITWARDEN: &[u8] = b"the Bitwarden apps' keys";

    // the app ends at the `left`-th change of the key store: that one is not
    // made, and nothing after it
    struct Ends<'a> {
        store: &'a dyn KeyStore,
        left: std::sync::atomic::AtomicUsize,
    }

    impl Ends<'_> {
        fn step(&self) -> commonty_app_keystore::Result<()> {
            use std::sync::atomic::Ordering::SeqCst;
            match self.left.load(SeqCst) {
                0 => Err(commonty_app_keystore::Error::Failed("the app has ended".into())),
                n => {
                    self.left.store(n - 1, SeqCst);
                    Ok(())
                }
            }
        }
    }

    impl KeyStore for Ends<'_> {
        fn id(&self) -> &'static str { "ends" }
        fn kind(&self) -> &'static str { "one that ends" }
        fn needs_pin(&self) -> bool { true }
        fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> commonty_app_keystore::Result<()> {
            self.step()?;
            self.store.put(name, secret, pin)
        }
        fn get(&self, name: &str, pin: Option<&str>) -> commonty_app_keystore::Result<Option<commonty_app_keystore::Secret>> { self.store.get(name, pin) }
        fn delete_key(&self, name: &str) -> commonty_app_keystore::Result<()> {
            self.step()?;
            self.store.delete_key(name)
        }
        fn tidy(&self) -> commonty_app_keystore::Result<()> { self.store.tidy() }
    }

    // nothing is asked of it but that the spares go
    struct NoGet<'a>(&'a dyn KeyStore);

    impl KeyStore for NoGet<'_> {
        fn id(&self) -> &'static str { "no get" }
        fn kind(&self) -> &'static str { "one that opens nothing" }
        fn needs_pin(&self) -> bool { true }
        fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> commonty_app_keystore::Result<()> { self.0.put(name, secret, pin) }
        fn get(&self, name: &str, _: Option<&str>) -> commonty_app_keystore::Result<Option<commonty_app_keystore::Secret>> { panic!("{name} was tried") }
        fn delete_key(&self, _: &str) -> commonty_app_keystore::Result<()> { Ok(()) }
    }

    fn opens(store: &dyn KeyStore, name: &str, pin: &str) -> bool {
        store.get(name, Some(pin)).is_ok_and(|k| k.is_some())
    }

    // the device's key under `OLD`, a spare of it under `EARLIER`
    fn as_it_was(store: &dyn KeyStore, passwords: &str) {
        store.put(DEVICE_KEY, &KEY, Some(OLD)).unwrap();
        store.put(DEVICE_KEY_AGAIN, &KEY, Some(EARLIER)).unwrap();
        store.put(PASSWORDS_KEYS, BITWARDEN, Some(passwords)).unwrap();
    }

    // nothing is kept under another PIN than `pin`. A TPM bears few wrong
    // ones: each name is tried with one
    fn only(store: &dyn KeyStore, pin: &str, other: &str, step: usize) {
        let own = store.get(DEVICE_KEY, Some(pin));
        assert_eq!(own.as_ref().map(|k| k.as_ref().map(|k| k.as_slice())), Ok(Some(&KEY[..])), "step {step}: the device's own PIN");
        for name in [DEVICE_KEY_AGAIN, DEVICE_KEY_AGAIN_2, PASSWORDS_KEYS_NEXT] {
            assert_eq!(store.get(name, Some(pin)).unwrap(), None, "step {step}: {name} is still there");
        }
        for name in [DEVICE_KEY, PASSWORDS_KEYS] {
            // a TPM that has locked itself says nothing of the PIN
            let answer = store.get(name, Some(other));
            assert!(matches!(answer, Ok(None) | Err(commonty_app_keystore::Error::Refused)), "step {step}: {name} with another PIN: {}", answer.map_or_else(|e| e.to_string(), |_| "it opens".into()));
        }
    }

    // what a test does with a key store and its folder, run in each kind
    type Within<'a> = &'a dyn Fn(&mut dyn FnMut(&dyn KeyStore, &Path));

    // `with` gives a new, empty key store to what it is handed, each time
    fn a_change_ended_at_each_step(with: Within) {
        let me = FileDeviceKey::from_secret(KEY).public();
        for passwords in [OLD, EARLIER] {
            let (mut n, mut done) = (0, false);
            while !done {
                with(&mut |store, dir| {
                    as_it_was(store, passwords);
                    let ends = Ends { store, left: n.into() };
                    let said = change_pin(&ends, dir, OLD, NEW, &me).is_ok();
                    done = ends.left.into_inner() > 0;
                    // the PIN the device has now, and the one it has not
                    let (is, not) = if said { (NEW, passwords) } else { (OLD, NEW) };
                    if !done {
                        one_pin(store, dir, is).unwrap();
                    }
                    // before the wrong PINs, after which a TPM locks itself
                    let there = store.get(PASSWORDS_KEYS, Some(is)).unwrap();
                    assert_eq!(there.as_ref().map(|k| k.as_slice()), (passwords == OLD).then_some(BITWARDEN), "step {n}: Passwords' keys");
                    only(store, is, not, n);
                });
                n += 1;
            }
            assert!(n > 4, "{n} steps");
        }
    }

    // an unlock ended at each step, then the next one
    fn an_unlock_ended_at_each_step(with: Within) {
        let (mut n, mut done) = (0, false);
        while !done {
            with(&mut |store, dir| {
                as_it_was(store, EARLIER);
                done = one_pin(&Ends { store, left: n.into() }, dir, OLD).is_ok();
                one_pin(store, dir, OLD).unwrap();
                only(store, OLD, EARLIER, n);
                assert_eq!(store.get(PASSWORDS_KEYS, Some(OLD)).unwrap(), None);
            });
            n += 1;
        }
        assert!(n > 2, "{n} steps");
    }

    #[test]
    fn a_new_pin_is_the_only_one_that_opens_anything_wherever_the_change_ends() {
        let with = |f: &mut dyn FnMut(&dyn KeyStore, &Path)| {
            let dir = tempfile::tempdir().unwrap();
            f(&FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1), dir.path());
        };
        a_change_ended_at_each_step(&with);
        an_unlock_ended_at_each_step(&with);
    }

    // a software TPM of its own each time: one locks itself after a few wrong
    // PINs. The system's own TPM is never asked
    #[cfg(target_os = "linux")]
    #[test]
    fn with_a_tpm_too() {
        use crate::e2e_recovery::{swtpm, tpm_store};
        if swtpm().is_none() {
            eprintln!("no COMMONTY_TEST_TCTI: the software TPM's part is run by keystore/test-session.sh");
            return;
        }
        let with = |f: &mut dyn FnMut(&dyn KeyStore, &Path)| {
            let (dir, tpm) = (tempfile::tempdir().unwrap(), swtpm().unwrap());
            f(tpm_store(dir.path(), &tpm).as_ref(), dir.path());
        };
        a_change_ended_at_each_step(&with);
        an_unlock_ended_at_each_step(&with);
    }

    // it is known once; a wrong PIN is not tried at each unlock
    #[test]
    fn an_unlock_looks_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        as_it_was(&store, OLD);
        one_pin(&store, dir.path(), OLD).unwrap();
        assert!(opens(&store, PASSWORDS_KEYS, OLD), "what is under the one PIN stays");
        store.put(PASSWORDS_KEYS, BITWARDEN, Some(EARLIER)).unwrap();
        one_pin(&store, dir.path(), OLD).unwrap();
        assert!(opens(&store, PASSWORDS_KEYS, EARLIER), "looked again");
        not_one_pin(dir.path()).unwrap();
        one_pin(&store, dir.path(), OLD).unwrap();
        assert_eq!(store.get(PASSWORDS_KEYS, Some(OLD)).unwrap(), None);
    }

    // an unfinished entry, or a password made lately, opens with them alone
    #[test]
    fn passwords_keys_stay_while_something_is_sealed_with_them() {
        let me = FileDeviceKey::from_secret(KEY).public();
        for what in ["passwords-unfinished/ab", PASSWORDS_MADE] {
            let dir = tempfile::tempdir().unwrap();
            let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
            as_it_was(&store, EARLIER);
            let file = dir.path().join(what);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"sealed").unwrap();

            one_pin(&store, dir.path(), OLD).unwrap();
            assert!(opens(&store, PASSWORDS_KEYS, EARLIER), "{what}: at an unlock");
            // no wrong PIN is tried again while it is there
            one_pin(&NoGet(&store), dir.path(), OLD).unwrap();
            change_pin(&store, dir.path(), OLD, NEW, &me).unwrap();
            assert!(opens(&store, PASSWORDS_KEYS, EARLIER), "{what}: at a new PIN");
            assert!(opens(&store, DEVICE_KEY, NEW) && !opens(&store, DEVICE_KEY, OLD));

            std::fs::remove_file(&file).unwrap();
            one_pin(&store, dir.path(), NEW).unwrap();
            assert_eq!(store.get(PASSWORDS_KEYS, Some(NEW)).unwrap(), None, "{what}: nothing needs them");
        }
        // under the device's own PIN they go along, with what they open
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        as_it_was(&store, OLD);
        std::fs::write(dir.path().join(PASSWORDS_MADE), b"sealed").unwrap();
        change_pin(&store, dir.path(), OLD, NEW, &me).unwrap();
        assert_eq!(store.get(PASSWORDS_KEYS, Some(NEW)).unwrap().unwrap().as_slice(), BITWARDEN);
    }

    // the only key to the storage in place is kept until it is the device's
    #[test]
    fn a_key_still_to_be_taken_stays() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        as_it_was(&store, OLD);
        std::fs::create_dir_all(dir.path().join(crate::device::AGAIN)).unwrap();
        crate::again::taking(dir.path(), DEVICE_KEY_AGAIN).unwrap();
        one_pin(&store, dir.path(), OLD).unwrap();
        assert!(opens(&store, DEVICE_KEY_AGAIN, EARLIER));
        crate::again::taken(dir.path()).unwrap();
        one_pin(&store, dir.path(), OLD).unwrap();
        assert_eq!(store.get(DEVICE_KEY_AGAIN, Some(EARLIER)).unwrap(), None);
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
