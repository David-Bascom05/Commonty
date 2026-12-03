//! The last resort: each secret in a file sealed with a key made from the
//! device PIN (Argon2id). Nothing rate-limits guesses here, unlike a TPM, so
//! it is only used where no hardware or system store can be had
use crate::{check_name, random, read_if_there, write_private, Error, KeyStore, Result, Secret};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use std::path::PathBuf;
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"CKF1";
const SALT: usize = 16;
const NONCE: usize = 24;

pub struct FileStore {
    dir: PathBuf,
    params: Params,
}

impl FileStore {
    pub fn new(dir: PathBuf) -> FileStore {
        // 64 MiB, three passes: about a quarter second here
        FileStore::with_cost(dir, 64 * 1024, 3)
    }

    /// Cheaper settings, for tests
    pub fn with_cost(dir: PathBuf, kib: u32, passes: u32) -> FileStore {
        FileStore {
            dir,
            params: Params::new(kib, passes, 1, Some(32)).expect("argon2 settings"),
        }
    }

    fn key(&self, pin: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
        if pin.is_empty() {
            return Err(Error::NeedsPin);
        }
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
            .hash_password_into(pin.as_bytes(), salt, key.as_mut())
            .map_err(|e| Error::Failed(format!("argon2: {e}")))?;
        Ok(key)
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
        let key = self.key(pin.ok_or(Error::NeedsPin)?, &salt)?;
        let sealed = XChaCha20Poly1305::new(key.as_ref().into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: secret,
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| Error::Failed("sealing failed".into()))?;
        let mut out = Vec::with_capacity(4 + SALT + NONCE + sealed.len());
        out.extend_from_slice(MAGIC);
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
        if bytes.len() < 4 + SALT + NONCE + 16 || &bytes[..4] != MAGIC {
            return Err(Error::Failed(format!("{name}: not a sealed key file")));
        }
        let (salt, rest) = bytes[4..].split_at(SALT);
        let (nonce, sealed) = rest.split_at(NONCE);
        let key = self.key(pin.ok_or(Error::NeedsPin)?, salt)?;
        let open = XChaCha20Poly1305::new(key.as_ref().into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| Error::Refused)?;
        Ok(Some(Zeroizing::new(open)))
    }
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

    #[test]
    fn a_file_moved_to_another_name_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        s.put("a", b"one", Some("1234")).unwrap();
        std::fs::copy(dir.path().join("keys/a.sealed"), dir.path().join("keys/b.sealed")).unwrap();
        assert_eq!(s.get("b", Some("1234")).unwrap_err(), Error::Refused);
    }
}
