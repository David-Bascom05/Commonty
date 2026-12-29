//! The last resort: each secret in a file sealed with a key made from the
//! device PIN (Argon2id). Nothing rate-limits guesses here, unlike a TPM, so
//! it is only used where no hardware or system store can be had, and each
//! guess costs the same Argon2id settings as a password (STRONG). A file sealed
//! under the older settings (CKF1) still opens, and is sealed again under the
//! strong ones when it does
use crate::{check_name, random, read_if_there, write_private, Error, KeyStore, Result, Secret};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use std::path::PathBuf;
use zeroize::Zeroizing;

// the first files: 64 MiB, three passes, the settings not written down
const MAGIC_V1: &[u8; 4] = b"CKF1";
// the settings written after the magic (KiB, passes; u32 LE each), and
// sealed with the secret as its associated data
const MAGIC: &[u8; 4] = b"CKF2";
const SALT: usize = 16;
const NONCE: usize = 24;
const COST: usize = 8;

/// Argon2id for the PIN here and for a password's OPAQUE key stretching
/// (accounts' password.rs): KiB and passes, one lane. Measured 2026-12-14
/// (docs/design/accounts.md, Passwords and PINs)
pub const STRONG_KIB: u32 = 128 * 1024;
pub const STRONG_PASSES: u32 = 3;
const V1_KIB: u32 = 64 * 1024;
const V1_PASSES: u32 = 3;
// what a file may ask for: a planted file never makes an unlock run for minutes
const MOST_KIB: u32 = 1024 * 1024;
const MOST_PASSES: u32 = 16;

pub struct FileStore {
    dir: PathBuf,
    // what new files are sealed with
    kib: u32,
    passes: u32,
    // what a CKF1 file was sealed with
    v1: (u32, u32),
}

/// A key made from a PIN, each guess at it as dear as `kib` and `passes` say
pub fn stretch(pin: &str, salt: &[u8], kib: u32, passes: u32) -> Result<Zeroizing<[u8; 32]>> {
    if pin.is_empty() {
        return Err(Error::NeedsPin);
    }
    if kib > MOST_KIB || passes > MOST_PASSES {
        return Err(Error::Failed("the key file asks for more than any PIN takes".into()));
    }
    let params = Params::new(kib, passes, 1, Some(32)).map_err(|e| Error::Failed(format!("argon2: {e}")))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pin.as_bytes(), salt, key.as_mut())
        .map_err(|e| Error::Failed(format!("argon2: {e}")))?;
    Ok(key)
}

impl FileStore {
    pub fn new(dir: PathBuf) -> FileStore {
        FileStore { dir, kib: STRONG_KIB, passes: STRONG_PASSES, v1: (V1_KIB, V1_PASSES) }
    }

    /// Cheaper settings, for tests: new files and CKF1 files alike
    pub fn with_cost(dir: PathBuf, kib: u32, passes: u32) -> FileStore {
        FileStore { dir, kib, passes, v1: (kib, passes) }
    }

    fn open(&self, name: &str, bytes: &[u8], pin: &str) -> Result<(Secret, bool)> {
        let (kib, passes, head, rest, old) = if bytes.starts_with(MAGIC) && bytes.len() >= 4 + COST {
            let kib = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
            let passes = u32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
            (kib, passes, &bytes[..4 + COST], &bytes[4 + COST..], false)
        } else if bytes.starts_with(MAGIC_V1) {
            (self.v1.0, self.v1.1, &bytes[..0], &bytes[4..], true)
        } else {
            return Err(Error::Failed(format!("{name}: not a sealed key file")));
        };
        if rest.len() < SALT + NONCE + 16 {
            return Err(Error::Failed(format!("{name}: not a sealed key file")));
        }
        let (salt, rest) = rest.split_at(SALT);
        let (nonce, sealed) = rest.split_at(NONCE);
        let key = stretch(pin, salt, kib, passes)?;
        let open = XChaCha20Poly1305::new(key.as_ref().into())
            .decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: &aad(name, head) })
            .map_err(|_| Error::Refused)?;
        let weaker = old || kib < self.kib || passes < self.passes;
        Ok((Zeroizing::new(open), weaker))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.sealed"))
    }
}

impl KeyStore for FileStore {
    fn id(&self) -> &'static str {
        "file"
    }

    fn kind(&self) -> &'static str {
        "a file sealed with the device PIN"
    }

    fn needs_pin(&self) -> bool {
        true
    }

    fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let salt: [u8; SALT] = random()?;
        let nonce: [u8; NONCE] = random()?;
        let key = stretch(pin.ok_or(Error::NeedsPin)?, &salt, self.kib, self.passes)?;
        let mut out = Vec::with_capacity(4 + COST + SALT + NONCE + secret.len() + 16);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.kib.to_le_bytes());
        out.extend_from_slice(&self.passes.to_le_bytes());
        let sealed = XChaCha20Poly1305::new(key.as_ref().into())
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: secret, aad: &aad(name, &out) })
            .map_err(|_| Error::Failed("sealing failed".into()))?;
        out.extend_from_slice(&salt);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        write_private(&self.path(name), &out)
    }

    fn get(&self, name: &str, pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(bytes) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        let pin = pin.ok_or(Error::NeedsPin)?;
        let (open, weaker) = self.open(name, &bytes, pin)?;
        if weaker {
            // the right PIN, under older settings: sealed again under the
            // strong ones, kept as it was if that fails
            if let Err(e) = self.put(name, &open, Some(pin)) {
                eprintln!("{name}: kept under the older PIN settings ({e})");
            }
        }
        Ok(Some(open))
    }

    fn delete_key(&self, name: &str) -> Result<()> {
        check_name(name)?;
        crate::remove_private(&self.path(name))
    }

    fn tidy(&self) -> Result<()> {
        crate::tidy_private(&self.dir)
    }
}

// a CKF1 file's associated data is the name alone, as it always was
fn aad(name: &str, head: &[u8]) -> Vec<u8> {
    let mut a = head.to_vec();
    a.extend_from_slice(name.as_bytes());
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &tempfile::TempDir) -> FileStore {
        FileStore::with_cost(dir.path().join("keys"), 64, 1)
    }

    #[test]
    fn a_secret_comes_back_with_the_pin_only() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        assert_eq!(s.get("device-key", Some("1234")).unwrap(), None);
        s.put("device-key", b"secret bytes", Some("1234")).unwrap();
        assert_eq!(
            s.get("device-key", Some("1234")).unwrap().as_deref().map(Vec::as_slice),
            Some(&b"secret bytes"[..])
        );
        assert_eq!(s.get("device-key", Some("1235")).unwrap_err(), Error::Refused);
        assert_eq!(s.get("device-key", None).unwrap_err(), Error::NeedsPin);
        assert_eq!(s.put("device-key", b"x", Some("")).unwrap_err(), Error::NeedsPin);
    }

    #[test]
    fn the_file_is_private_and_holds_no_plain_secret() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        s.put("device-key", b"plainly-visible", Some("1234")).unwrap();
        let path = dir.path().join("keys/device-key.sealed");
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(15).any(|w| w == b"plainly-visible"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    // a file as the first version wrote it: 64 MiB settings not written down
    // (here the test's), the name alone as associated data
    fn v1_file(s: &FileStore, name: &str, secret: &[u8], pin: &str) -> Vec<u8> {
        let salt = [3u8; SALT];
        let nonce = [4u8; NONCE];
        let key = stretch(pin, &salt, s.v1.0, s.v1.1).unwrap();
        let sealed = XChaCha20Poly1305::new(key.as_ref().into())
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: secret, aad: name.as_bytes() })
            .unwrap();
        [&MAGIC_V1[..], &salt, &nonce, &sealed].concat()
    }

    #[test]
    fn a_first_version_file_opens_and_is_sealed_again_under_the_strong_settings() {
        let dir = tempfile::tempdir().unwrap();
        let old = FileStore::with_cost(dir.path().join("keys"), 64, 1);
        let path = dir.path().join("keys/device-key.sealed");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, v1_file(&old, "device-key", b"kept", "123456")).unwrap();
        // the new code: the same CKF1 settings, stronger ones for new files
        let s = FileStore { dir: dir.path().join("keys"), kib: 128, passes: 2, v1: (64, 1) };
        assert_eq!(s.get("device-key", Some("654321")).unwrap_err(), Error::Refused);
        assert!(std::fs::read(&path).unwrap().starts_with(MAGIC_V1), "a wrong PIN changes nothing");
        assert_eq!(s.get("device-key", Some("123456")).unwrap().unwrap().as_slice(), b"kept");
        let now = std::fs::read(&path).unwrap();
        assert!(now.starts_with(MAGIC));
        assert_eq!(&now[4..12], &[128, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(s.get("device-key", Some("123456")).unwrap().unwrap().as_slice(), b"kept");
    }

    #[test]
    fn the_settings_cannot_be_weakened_or_inflated_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        s.put("device-key", b"kept", Some("123456")).unwrap();
        let path = dir.path().join("keys/device-key.sealed");
        let good = std::fs::read(&path).unwrap();
        let mut weaker = good.clone();
        weaker[4..8].copy_from_slice(&8u32.to_le_bytes());
        std::fs::write(&path, &weaker).unwrap();
        assert_eq!(s.get("device-key", Some("123456")).unwrap_err(), Error::Refused);
        let mut huge = good.clone();
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&path, &huge).unwrap();
        assert!(matches!(s.get("device-key", Some("123456")), Err(Error::Failed(_))));
    }

    #[test]
    fn new_files_take_the_strong_settings() {
        let s = FileStore::new(PathBuf::from("/nonexistent"));
        assert_eq!((s.kib, s.passes), (STRONG_KIB, STRONG_PASSES));
        assert_eq!(s.v1, (64 * 1024, 3));
    }

    #[test]
    fn a_name_removed_and_a_write_cut_short_leave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        s.tidy().unwrap();
        s.delete_key("spare").unwrap();
        s.put("device-key", b"kept", Some("1234")).unwrap();
        s.put("spare", b"kept", Some("1234")).unwrap();
        std::fs::copy(s.path("spare"), dir.path().join("keys/.device-key.sealed.new")).unwrap();
        s.delete_key("spare").unwrap();
        s.tidy().unwrap();
        let left: Vec<_> = std::fs::read_dir(dir.path().join("keys")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["device-key.sealed"]);
        assert_eq!(s.get("spare", Some("1234")).unwrap(), None);
        assert_eq!(s.get("device-key", Some("1234")).unwrap().unwrap().as_slice(), b"kept");
        assert!(s.delete_key("../device-key").is_err());
    }

    #[test]
    fn a_file_moved_to_another_name_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        s.put("a", b"one", Some("1234")).unwrap();
        std::fs::copy(dir.path().join("keys/a.sealed"), dir.path().join("keys/b.sealed")).unwrap();
        assert_eq!(s.get("b", Some("1234")).unwrap_err(), Error::Refused);
    }
}
