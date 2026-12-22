//! Linux without a usable TPM: the desktop's keyring (Secret Service: GNOME
//! Keyring, KWallet), which the login unlocks. Any program in the session
//! can add items with our attributes or change an item's value, so `get`
//! reads only the item `put` made (its path is written down) in the default
//! collection, and refuses a value not sealed under the key in our folder.
//! An unsandboxed program running as this user can read that folder too
use crate::{check_name, random, read_if_there, write_private, Error, KeyStore, Result, Secret};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use secret_service::blocking::{Collection, SecretService};
use secret_service::EncryptionType;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;
use zvariant::OwnedObjectPath;

const APP: &str = "org.commonty.app";
const MAGIC: &[u8; 4] = b"CSS1";
const NONCE: usize = 24;

pub struct SecretStore {
    dir: PathBuf,
}

fn failed(e: secret_service::Error) -> Error {
    Error::Failed(format!("keyring: {e}"))
}

fn attributes(name: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", APP), ("name", name)])
}

fn aad(name: &str) -> Vec<u8> {
    format!("{APP}\0{name}").into_bytes()
}

fn seal(key: &[u8; 32], name: &str, secret: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE] = random()?;
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: secret, aad: &aad(name) })
        .map_err(|_| Error::Failed("sealing failed".into()))?;
    let mut out = Vec::with_capacity(4 + NONCE + sealed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Refused unless the app sealed `bytes` under `key` for `name`
fn open_sealed(key: &[u8; 32], name: &str, bytes: &[u8]) -> Result<Secret> {
    if bytes.len() < 4 + NONCE + 16 || &bytes[..4] != MAGIC {
        return Err(Error::Refused);
    }
    let (nonce, sealed) = bytes[4..].split_at(NONCE);
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: &aad(name) })
        .map(Zeroizing::new)
        .map_err(|_| Error::Refused)
}

/// A keyring session that has answered one plain call first. gnome-keyring
/// 46.1 records a caller from an idle queued as its message arrives, and a
/// call queued in the same moment can run before it: an OpenSession then
/// finds no record and the daemon aborts (SIGTRAP), dropping every caller's
/// calls ("Message recipient disconnected", CI, about one run in 200). The
/// Collections property needs no record, and once it has answered the record
/// comes before anything sent after
fn connect() -> std::result::Result<SecretService<'static>, secret_service::Error> {
    let conn = zbus::blocking::Connection::session()?;
    conn.call_method(
        Some("org.freedesktop.secrets"),
        "/org/freedesktop/secrets",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &("org.freedesktop.Secret.Service", "Collections"),
    )?;
    SecretService::connect_with_existing(EncryptionType::Dh, conn)
}

/// Whether `item` is one of `collection`'s own items
fn inside(collection: &Collection, item: &str) -> bool {
    item.strip_prefix(collection.collection_path.as_str())
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|leaf| !leaf.is_empty() && !leaf.contains('/'))
}

impl SecretStore {
    /// None when no keyring answers on the session bus. `dir` holds the
    /// sealing key and which keyring item holds each secret
    pub fn open(dir: PathBuf) -> Option<SecretStore> {
        let ss = connect().ok()?;
        ss.get_default_collection().ok()?;
        Some(SecretStore { dir })
    }

    fn key_path(&self) -> PathBuf {
        self.dir.join("keyring.key")
    }

    fn item_path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.keyring-item"))
    }

    fn read_key(path: &Path) -> Result<Option<Zeroizing<[u8; 32]>>> {
        let Some(bytes) = read_if_there(path)?.map(Zeroizing::new) else {
            return Ok(None);
        };
        let key: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| Error::Failed("the keyring sealing key is damaged".into()))?;
        Ok(Some(Zeroizing::new(key)))
    }

    fn key_or_new(&self) -> Result<Zeroizing<[u8; 32]>> {
        if let Some(key) = Self::read_key(&self.key_path())? {
            return Ok(key);
        }
        let key = Zeroizing::new(random::<32>()?);
        write_private(&self.key_path(), key.as_ref())?;
        Ok(key)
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
        let key = self.key_or_new()?;
        let sealed = seal(&key, name, secret)?;
        let ss = connect().map_err(failed)?;
        let collection = ss.get_default_collection().map_err(failed)?;
        collection.ensure_unlocked().map_err(|_| Error::Refused)?;
        let item = collection
            .create_item(
                &format!("Commonty {name}"),
                attributes(name),
                &sealed,
                true,
                "application/octet-stream",
            )
            .map_err(failed)?;
        if !inside(&collection, item.item_path.as_str()) {
            return Err(Error::Failed("the keyring put the item outside its default collection".into()));
        }
        write_private(&self.item_path(name), item.item_path.as_str().as_bytes())
    }

    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(path) = read_if_there(&self.item_path(name))? else {
            return Ok(None);
        };
        let key = Self::read_key(&self.key_path())?
            .ok_or_else(|| Error::Failed("the keyring sealing key is missing".into()))?;
        let path = String::from_utf8(path).map_err(|_| Error::Refused)?;
        let path = OwnedObjectPath::try_from(path.trim()).map_err(|_| Error::Refused)?;
        let ss = connect().map_err(failed)?;
        let collection = ss.get_default_collection().map_err(failed)?;
        if !inside(&collection, path.as_str()) {
            return Err(Error::Refused);
        }
        let item = ss.get_item_by_path(path).map_err(failed)?;
        if item.is_locked().map_err(failed)? {
            item.unlock().map_err(|_| Error::Refused)?;
        }
        let bytes = Zeroizing::new(item.get_secret().map_err(failed)?);
        open_sealed(&key, name, &bytes).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_app_sealed_opens() {
        let key = [7u8; 32];
        let sealed = seal(&key, "device-key", b"secret").unwrap();
        assert_eq!(open_sealed(&key, "device-key", &sealed).unwrap().as_slice(), b"secret");
        assert_eq!(open_sealed(&[8u8; 32], "device-key", &sealed).unwrap_err(), Error::Refused);
        assert_eq!(open_sealed(&key, "other-key", &sealed).unwrap_err(), Error::Refused);
        assert_eq!(open_sealed(&key, "device-key", b"secret").unwrap_err(), Error::Refused);
        let mut flipped = sealed.clone();
        *flipped.last_mut().unwrap() ^= 1;
        assert_eq!(open_sealed(&key, "device-key", &flipped).unwrap_err(), Error::Refused);
    }

    fn private_keyring() -> bool {
        // Only inside a private session bus with its own keyring
        // (COMMONTY_TEST_SECRET_SERVICE=1, set by app/keystore/test-session.sh):
        // never the person's own keyring
        let ok = std::env::var("COMMONTY_TEST_SECRET_SERVICE").as_deref() == Ok("1");
        if !ok {
            eprintln!("no private keyring: run app/keystore/test-session.sh");
        }
        ok
    }

    #[test]
    fn kept_in_the_keyring_by_name() {
        if !private_keyring() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let s = SecretStore::open(dir.path().to_path_buf()).expect("the private keyring answers");
        assert_eq!(s.get("test-absent", None).unwrap(), None);
        s.put("test-key", b"first", None).unwrap();
        s.put("test-key", b"second", None).unwrap();
        assert_eq!(s.get("test-key", None).unwrap().unwrap().as_slice(), b"second");
        s.put("test-other", b"other", None).unwrap();
        assert_eq!(s.get("test-key", None).unwrap().unwrap().as_slice(), b"second");
        // the keyring holds the sealed value, not the secret
        let ss = connect().unwrap();
        let path = std::fs::read_to_string(dir.path().join("test-key.keyring-item")).unwrap();
        let raw = ss.get_item_by_path(path.as_str().try_into().unwrap()).unwrap().get_secret().unwrap();
        assert!(!raw.windows(6).any(|w| w == b"second"));
    }

    #[test]
    fn a_planted_item_is_never_used() {
        if !private_keyring() {
            return;
        }
        let ss = connect().unwrap();
        let default = ss.get_default_collection().unwrap();
        let other = ss
            .get_collection_by_alias("session")
            .or_else(|_| ss.create_collection("planted", ""))
            .expect("a second collection");
        assert_ne!(other.collection_path, default.collection_path);
        let plant = |c: &Collection, name: &str, value: &[u8]| {
            c.create_item("planted", attributes(name), value, false, "application/octet-stream")
                .unwrap()
                .item_path
                .to_string()
        };
        let dir = tempfile::tempdir().unwrap();
        let s = SecretStore::open(dir.path().to_path_buf()).unwrap();

        // items with the app's attributes, in any collection, are not looked up
        plant(&other, "test-planted", b"planted elsewhere");
        plant(&default, "test-planted", b"planted in default");
        assert_eq!(s.get("test-planted", None).unwrap(), None);

        s.put("test-planted", b"ours", None).unwrap();
        plant(&other, "test-planted", b"planted elsewhere");
        plant(&default, "test-planted", b"planted in default");
        assert_eq!(s.get("test-planted", None).unwrap().unwrap().as_slice(), b"ours");

        // the app's own item, its value replaced by another program
        let ours = std::fs::read_to_string(dir.path().join("test-planted.keyring-item")).unwrap();
        let item = ss.get_item_by_path(ours.as_str().try_into().unwrap()).unwrap();
        item.set_secret(b"substituted", "application/octet-stream").unwrap();
        assert_eq!(s.get("test-planted", None).unwrap_err(), Error::Refused);
        let foreign = seal(&[9u8; 32], "test-planted", b"substituted").unwrap();
        item.set_secret(&foreign, "application/octet-stream").unwrap();
        assert_eq!(s.get("test-planted", None).unwrap_err(), Error::Refused);
        // a value the app sealed for another name, copied over
        let key = SecretStore::read_key(&s.key_path()).unwrap().unwrap();
        item.set_secret(&seal(&key, "test-elsewhere", b"x").unwrap(), "application/octet-stream")
            .unwrap();
        assert_eq!(s.get("test-planted", None).unwrap_err(), Error::Refused);

        // the record pointed at an item outside the default collection
        let elsewhere = plant(&other, "test-planted", &seal(&key, "test-planted", b"moved").unwrap());
        std::fs::write(dir.path().join("test-planted.keyring-item"), &elsewhere).unwrap();
        assert_eq!(s.get("test-planted", None).unwrap_err(), Error::Refused);
    }
}
