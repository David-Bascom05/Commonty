//! iPhone: each secret sealed to a key that the Secure Enclave made and keeps
//! (app/ios, Enclave.swift), which it uses only with the person there: Face
//! ID, Touch ID or the phone's passcode. Keeping a secret needs the public
//! half alone and asks nobody; opening one asks.
//!
//! Two files, in a folder that goes into no backup: `enclave.key`, what the
//! Enclave gave of its key (of use to no other phone), and a file for each
//! secret: one byte 1, an ephemeral P-256 key, the nonce, and the secret under
//! ChaCha20-Poly1305 with a key drawn by HKDF-SHA-256 from the two keys'
//! agreement, its name and both public halves. The keychain holds nothing, so
//! iCloud's has nothing to carry
use crate::{check_name, random, read_if_there, remove_private, tidy_private, write_private, Error, KeyStore, Result, Secret};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::PublicKey;
use sha2::Sha256;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroizing;

/// A public key as 04, x, y
const POINT: usize = 65;
const NONCE: usize = 12;
const TAG: usize = 16;
const KEY: &str = "enclave.key";

/// What holds the key: a phone's Enclave, or a test's
pub trait Enclave: Send + Sync {
    /// where the key is, in words a person reads
    fn place(&self) -> &'static str;
    /// whether a key bound to the person could be made now
    fn ready(&self) -> Result<()>;
    /// a new key: its public half (04, x, y), then what opens it again here
    fn make(&self) -> Result<Vec<u8>>;
    /// the agreement of the key `kept` with `peer`, once the person is there
    fn agree(&self, peer: &[u8], kept: &[u8]) -> Result<Secret>;
    /// the person, asked now
    fn person(&self, reason: &str) -> Result<()>;
}

pub struct EnclaveStore<E> {
    dir: PathBuf,
    enclave: E,
    /// one key is made, however many threads keep their first secret
    making: Mutex<()>,
}

fn bad(what: &str) -> Error {
    Error::Failed(format!("{what}: not a sealed key file"))
}

fn sealing_key(shared: &[u8], name: &str, ephemeral: &[u8], own: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(b"commonty/enclave/1"), shared)
        .expand_multi_info(&[name.as_bytes(), &[0], ephemeral, own], key.as_mut())
        .map_err(|_| Error::Failed("no sealing key".into()))?;
    Ok(key)
}

impl<E: Enclave> EnclaveStore<E> {
    pub fn with(dir: PathBuf, enclave: E) -> EnclaveStore<E> {
        EnclaveStore { dir, enclave, making: Mutex::new(()) }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.sealed"))
    }

    // the public half and the Enclave's own blob
    fn key(&self, make: bool) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        let _one = self.making.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.dir.join(KEY);
        let both = match read_if_there(&path)? {
            Some(both) => both,
            None if !make => return Ok(None),
            None => {
                let both = self.enclave.make()?;
                write_private(&path, &both)?;
                both
            }
        };
        if both.len() <= POINT {
            return Err(bad(KEY));
        }
        let (own, kept) = both.split_at(POINT);
        Ok(Some((own.to_vec(), kept.to_vec())))
    }
}

impl<E: Enclave> KeyStore for EnclaveStore<E> {
    fn id(&self) -> &'static str {
        "enclave"
    }
    fn kind(&self) -> &'static str {
        self.enclave.place()
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn ready(&self) -> Result<()> {
        self.enclave.ready()
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        self.ready()?;
        let (own, _) = self.key(true)?.ok_or(Error::Gone)?;
        let to = PublicKey::from_sec1_bytes(&own).map_err(|_| bad(KEY))?;
        // p256's own way to a fresh key takes a generator of numbers; this is the system's
        let mine = loop {
            let bytes = Zeroizing::new(random::<32>()?);
            if let Ok(k) = p256::SecretKey::from_slice(bytes.as_ref()) {
                break k;
            }
        };
        let ephemeral = mine.public_key().to_encoded_point(false);
        let shared = p256::ecdh::diffie_hellman(mine.to_nonzero_scalar(), to.as_affine());
        let key = sealing_key(shared.raw_secret_bytes(), name, ephemeral.as_bytes(), &own)?;
        let nonce = random::<NONCE>()?;
        let sealed = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()))
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: secret, aad: name.as_bytes() })
            .map_err(|_| Error::Failed("the key could not be sealed".into()))?;
        write_private(&self.path(name), &[&[1], ephemeral.as_bytes(), &nonce, &sealed].concat())
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(bytes) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        if bytes.first() != Some(&1) || bytes.len() < 1 + POINT + NONCE + TAG {
            return Err(bad(name));
        }
        let (ephemeral, rest) = bytes[1..].split_at(POINT);
        let (nonce, sealed) = rest.split_at(NONCE);
        let (own, kept) = self.key(false)?.ok_or(Error::Gone)?;
        let shared = self.enclave.agree(ephemeral, &kept)?;
        let key = sealing_key(&shared, name, ephemeral, &own)?;
        let open = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()))
            .decrypt(Nonce::from_slice(nonce), Payload { msg: sealed, aad: name.as_bytes() })
            .map_err(|_| Error::Refused)?;
        Ok(Some(Zeroizing::new(open)))
    }
    fn delete_key(&self, name: &str) -> Result<()> {
        check_name(name)?;
        remove_private(&self.path(name))
    }
    fn tidy(&self) -> Result<()> {
        tidy_private(&self.dir)
    }
    fn presence(&self, reason: &str) -> Result<()> {
        self.enclave.person(reason)
    }
}

/// This phone's own
#[cfg(target_os = "ios")]
pub struct Phone;

#[cfg(target_os = "ios")]
impl From<commonty_app_ios::Refusal> for Error {
    fn from(r: commonty_app_ios::Refusal) -> Error {
        use commonty_app_ios::Refusal;
        match r {
            Refusal::Person => Error::Refused,
            Refusal::NoPasscode => Error::NoLock,
            Refusal::Gone => Error::Gone,
            Refusal::Failed(why) => {
                eprintln!("keystore: {why}");
                Error::Failed("The iPhone's secure key store failed. Restart the phone, then try again.".into())
            }
        }
    }
}

#[cfg(target_os = "ios")]
impl Enclave for Phone {
    fn place(&self) -> &'static str {
        // asked of Swift, whose build decides: never said of a path not taken
        static PLACE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        PLACE.get_or_init(|| commonty_app_ios::call("enclave.where", &[]).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| "no key store".into()))
    }
    fn ready(&self) -> Result<()> {
        Ok(commonty_app_ios::call("enclave.ready", &[]).map(|_| ())?)
    }
    fn make(&self) -> Result<Vec<u8>> {
        let both = commonty_app_ios::call("enclave.make", &[])?;
        eprintln!("keystore: the device key's key made in {}", self.place());
        Ok(both)
    }
    fn agree(&self, peer: &[u8], kept: &[u8]) -> Result<Secret> {
        Ok(Zeroizing::new(commonty_app_ios::call("enclave.agree", &[peer, kept].concat())?))
    }
    fn person(&self, reason: &str) -> Result<()> {
        Ok(commonty_app_ios::call("person.ask", reason.as_bytes()).map(|_| ())?)
    }
}

/// This phone's Enclave with a key that needs nobody there, once the phone was
/// unlocked after a restart
#[cfg(target_os = "ios")]
pub struct Sending;

#[cfg(target_os = "ios")]
impl Enclave for Sending {
    fn place(&self) -> &'static str {
        Phone.place()
    }
    fn ready(&self) -> Result<()> {
        Ok(())
    }
    fn make(&self) -> Result<Vec<u8>> {
        Ok(commonty_app_ios::call("sending.make", &[])?)
    }
    fn agree(&self, peer: &[u8], kept: &[u8]) -> Result<Secret> {
        Ok(Zeroizing::new(commonty_app_ios::call("sending.agree", &[peer, kept].concat())?))
    }
    fn person(&self, _: &str) -> Result<()> {
        Err(Error::Refused)
    }
}

/// For Photos on a locked phone (docs/design/add-key.md, On an iPhone), and for
/// nothing else. `Gone` when the Enclave no longer has the key that sealed it.
/// It and its key lie in `dir`: who removes them has let go of both
#[cfg(target_os = "ios")]
pub fn for_photos(dir: PathBuf) -> impl KeyStore {
    EnclaveStore::with(dir, Sending)
}

/// The key `for_photos` has in `dir` goes: what it sealed is `Gone`
#[cfg(target_os = "ios")]
pub fn forget_photos(dir: &std::path::Path) -> Result<()> {
    remove_private(&dir.join(KEY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A test's Enclave: a key in memory, and a person who is there or not
    #[derive(Clone, Default)]
    struct Made {
        away: Arc<AtomicBool>,
        asked: Arc<AtomicUsize>,
        made: Arc<AtomicUsize>,
        no_passcode: Arc<AtomicBool>,
    }

    impl Enclave for Made {
        fn place(&self) -> &'static str {
            "a test's"
        }
        fn ready(&self) -> Result<()> {
            if self.no_passcode.load(Ordering::SeqCst) { Err(Error::NoLock) } else { Ok(()) }
        }
        fn make(&self) -> Result<Vec<u8>> {
            self.made.fetch_add(1, Ordering::SeqCst);
            let k = p256::SecretKey::from_slice(&random::<32>()?).unwrap();
            Ok([k.public_key().to_encoded_point(false).as_bytes(), k.to_bytes().as_slice()].concat())
        }
        fn agree(&self, peer: &[u8], kept: &[u8]) -> Result<Secret> {
            self.person("")?;
            let k = p256::SecretKey::from_slice(kept).map_err(|_| Error::Gone)?;
            let peer = PublicKey::from_sec1_bytes(peer).map_err(|_| Error::Refused)?;
            Ok(Zeroizing::new(p256::ecdh::diffie_hellman(k.to_nonzero_scalar(), peer.as_affine()).raw_secret_bytes().to_vec()))
        }
        fn person(&self, _: &str) -> Result<()> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if self.away.load(Ordering::SeqCst) { Err(Error::Refused) } else { Ok(()) }
        }
    }

    #[test]
    fn keeping_asks_nobody_and_opening_asks_the_person() {
        let dir = tempfile::tempdir().unwrap();
        let made = Made::default();
        let s = EnclaveStore::with(dir.path().into(), made.clone());
        assert_eq!(s.get("device-key", None).unwrap(), None);
        made.away.store(true, Ordering::SeqCst);
        s.put("device-key", b"one", None).unwrap();
        s.put("device-key", b"two", None).unwrap();
        s.put("passwords-keys", b"three", None).unwrap();
        assert_eq!((made.asked.load(Ordering::SeqCst), made.made.load(Ordering::SeqCst)), (0, 1));
        assert_eq!(s.get("device-key", None), Err(Error::Refused), "nobody there");
        made.away.store(false, Ordering::SeqCst);
        assert_eq!(s.get("device-key", None).unwrap().unwrap().as_slice(), b"two");
        // the app started again
        let again = EnclaveStore::with(dir.path().into(), made);
        assert_eq!(again.get("passwords-keys", None).unwrap().unwrap().as_slice(), b"three");
        again.delete_key("passwords-keys").unwrap();
        assert_eq!(again.get("passwords-keys", None).unwrap(), None);
    }

    #[test]
    fn nothing_on_the_disk_is_the_secret_or_stands_in_for_another() {
        let dir = tempfile::tempdir().unwrap();
        let s = EnclaveStore::with(dir.path().into(), Made::default());
        let secret = b"a secret that must not be seen";
        s.put("device-key", secret, None).unwrap();
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(e.unwrap().path()).unwrap();
            assert!(!bytes.windows(secret.len()).any(|w| w == secret));
        }
        // one secret's file under another's name, or a changed one, opens nothing
        std::fs::copy(s.path("device-key"), s.path("passwords-keys")).unwrap();
        assert_eq!(s.get("passwords-keys", None), Err(Error::Refused));
        let mut bytes = std::fs::read(s.path("device-key")).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(s.path("device-key"), &bytes).unwrap();
        assert_eq!(s.get("device-key", None), Err(Error::Refused));
        std::fs::write(s.path("device-key"), &bytes[..40]).unwrap();
        assert!(matches!(s.get("device-key", None), Err(Error::Failed(_))));
    }

    #[test]
    fn another_phone_s_enclave_opens_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = EnclaveStore::with(dir.path().into(), Made::default());
        s.put("device-key", b"one", None).unwrap();
        // the sealed files carried off without the key, and beside another's
        let key = dir.path().join(KEY);
        std::fs::remove_file(&key).unwrap();
        assert_eq!(s.get("device-key", None), Err(Error::Gone));
        s.put("passwords-keys", b"two", None).unwrap();
        assert_eq!(s.get("device-key", None), Err(Error::Refused));
    }

    #[test]
    fn a_phone_without_a_passcode_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let made = Made::default();
        made.no_passcode.store(true, Ordering::SeqCst);
        let s = EnclaveStore::with(dir.path().into(), made.clone());
        assert_eq!(s.ready(), Err(Error::NoLock));
        assert_eq!(s.put("device-key", b"one", None), Err(Error::NoLock));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(made.made.load(Ordering::SeqCst), 0);
    }
}
