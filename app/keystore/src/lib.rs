//! Where the device's key is kept (docs/design/app.md): the TPM on Linux and
//! Windows, the login keychain on Mac, the Android keystore, an iPhone's
//! Secure Enclave; a PIN-sealed file where none of those can be had. Each store keeps small secrets by
//! name; what it hands back is wiped when dropped
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

mod file;
#[cfg(any(target_os = "linux", windows, test))]
mod long;
pub use file::{stretch, FileStore, STRONG_KIB, STRONG_PASSES};
#[cfg(target_os = "linux")]
mod secret;
#[cfg(target_os = "linux")]
mod tpm;
#[cfg(target_os = "linux")]
pub use {secret::SecretStore, tpm::TpmStore};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod hello;
#[cfg(windows)]
pub use windows::{DpapiStore, PlatformStore};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::KeychainStore;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::{kept_in, AndroidStore};
#[cfg(any(target_os = "ios", test))]
mod enclave;
#[cfg(target_os = "ios")]
pub use enclave::{for_photos, forget_photos};

pub type Secret = Zeroizing<Vec<u8>>;

/// Where the store asks for the person (Android), how long after they proved
/// it is them the key works: the idle lock's default, 30 minutes
pub const AUTH_WINDOW_SECS: i32 = 30 * 60;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// the PIN was wrong, or the store refused the person
    Refused,
    /// a PIN is needed and none was given
    NeedsPin,
    /// the system's own check has to be passed first (Android's lock
    /// screen): it has been asked for, then try again
    Confirm,
    /// the key kept here cannot be opened on this device any more (its TPM
    /// was cleared): the device is set up again by signing in another way
    Gone,
    /// the phone has no screen lock, without which its secure hardware makes
    /// no key that needs the person: set one first
    NoLock,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused => write!(f, "refused: wrong PIN, or not allowed"),
            Error::NeedsPin => write!(f, "the device PIN is needed"),
            Error::Confirm => write!(f, "confirm it is you on this device, then unlock again"),
            Error::Gone => write!(f, "this device's key is gone: sign in another way to set it up again"),
            Error::NoLock => write!(f, "Set a screen lock on this phone first"),
            Error::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait KeyStore: Send + Sync {
    /// how `open` names it in the file that says which store this device uses
    fn id(&self) -> &'static str;
    /// where the secrets are, in words a person reads
    fn kind(&self) -> &'static str;
    /// whether `put` and `get` want the device PIN
    fn needs_pin(&self) -> bool;
    /// whether a key could be made and kept now, asked before anything is
    /// (`NoLock`: a phone without a screen lock). Never a weaker key instead
    fn ready(&self) -> Result<()> {
        Ok(())
    }
    /// keep `secret` under `name`, replacing what was there
    fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> Result<()>;
    /// the secret kept under `name`, if there is one
    fn get(&self, name: &str, pin: Option<&str>) -> Result<Option<Secret>>;
    /// The secret under `name` forgotten, if there is one. A store that keeps
    /// nothing under the PIN has nothing to do
    fn delete_key(&self, name: &str) -> Result<()> {
        check_name(name)
    }
    /// What a `put` cut short left goes. No other may be under way
    fn tidy(&self) -> Result<()> {
        Ok(())
    }
    /// The person, here now, before something an unlocked app alone may
    /// not do (revoking, a new way in, handing over, letting programs in):
    /// asked every time. A store whose key wants the PIN is that check
    /// already, as the key is opened with it again; the others ask the
    /// system for the person (Windows Hello, the Mac's password or Touch
    /// ID). `reason` is shown where the system shows one
    fn presence(&self, reason: &str) -> Result<()> {
        let _ = reason;
        Ok(())
    }
}

/// Names are the app's own: short, lowercase, no paths
pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then_some(())
        .ok_or_else(|| Error::Failed(format!("not a key name: {name:?}")))
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| Error::Failed(format!("no randomness: {e}")))?;
    Ok(b)
}

/// Write a file readable by this user alone, whole or not at all
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| Error::Failed("no folder".into()))?;
    fs::create_dir_all(dir)?;
    let tmp: PathBuf = dir.join(format!(
        ".{}.new",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    sync_folder(dir)
}

/// The file gone from its folder, on the disk when this returns
pub(crate) fn remove_private(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    }
    path.parent().map_or(Ok(()), sync_folder)
}

// a name given or taken away, on the disk; a file system that has no such
// step is asked for none
fn sync_folder(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    match fs::File::open(dir)?.sync_all() {
        Err(e) if !matches!(e.kind(), std::io::ErrorKind::InvalidInput | std::io::ErrorKind::Unsupported) => return Err(e.into()),
        _ => {}
    }
    let _ = dir;
    Ok(())
}

/// The files `write_private` never gave their name
pub(crate) fn tidy_private(dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for e in entries {
        let e = e?;
        if e.file_name().to_str().is_some_and(|n| n.starts_with('.') && n.ends_with(".new")) {
            remove_private(&e.path())?;
        }
    }
    Ok(())
}

pub(crate) fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A store by its id, if this device can use it
fn by_id(id: &str, keys: &Path) -> Option<Box<dyn KeyStore>> {
    let _ = keys;
    match id {
        #[cfg(target_os = "linux")]
        "tpm" => Some(Box::new(TpmStore::open(keys.to_path_buf())?)),
        #[cfg(target_os = "linux")]
        "secret-service" => Some(Box::new(SecretStore::open(keys.to_path_buf())?)),
        #[cfg(windows)]
        "platform" => Some(Box::new(PlatformStore::open(keys.to_path_buf())?)),
        #[cfg(windows)]
        "dpapi" => Some(Box::new(DpapiStore::new(keys.to_path_buf()))),
        #[cfg(target_os = "macos")]
        "keychain" => Some(Box::new(KeychainStore)),
        #[cfg(target_os = "android")]
        "android" => Some(Box::new(AndroidStore::new(keys.to_path_buf()))),
        #[cfg(target_os = "ios")]
        "enclave" => Some(Box::new(enclave::EnclaveStore::with(keys.to_path_buf(), enclave::Phone))),
        // a phone's key is in its Enclave or nowhere: never in a file under a PIN
        #[cfg(not(target_os = "ios"))]
        "file" => Some(Box::new(FileStore::new(keys.to_path_buf()))),
        _ => None,
    }
}

/// Best first, for this system (docs/design/app.md)
pub const PREFERRED: &[&str] = if cfg!(target_os = "linux") {
    &["tpm", "secret-service", "file"]
} else if cfg!(windows) {
    &["platform", "dpapi"]
} else if cfg!(target_os = "macos") {
    &["keychain"]
} else if cfg!(target_os = "android") {
    &["android"]
} else if cfg!(target_os = "ios") {
    &["enclave"]
} else {
    &["file"]
};

/// What `open` gives when the store this device chose cannot be reached:
/// never a fresh store, which would make a new key beside the old one
struct Missing(String);

impl KeyStore for Missing {
    fn id(&self) -> &'static str {
        "missing"
    }
    fn kind(&self) -> &'static str {
        "a key store this device cannot reach now"
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn put(&self, _: &str, _: &[u8], _: Option<&str>) -> Result<()> {
        Err(Error::Failed(format!("the key store this device chose ({}) cannot be reached", self.0)))
    }
    fn get(&self, _: &str, _: Option<&str>) -> Result<Option<Secret>> {
        self.put("", &[], None).map(|()| None)
    }
}

/// The store this device keeps its keys in. `dir` is the app's own data
/// folder. The first open picks the best this system has and writes down
/// which; every later open uses that one or none, as a key sealed by one
/// store does not open in another
pub fn open(dir: &Path) -> Box<dyn KeyStore> {
    open_from(dir, PREFERRED)
}

fn open_from(dir: &Path, preferred: &[&str]) -> Box<dyn KeyStore> {
    let keys = dir.join("keys");
    let chosen = keys.join("store");
    if let Ok(Some(id)) = read_if_there(&chosen) {
        let id = String::from_utf8_lossy(&id).trim().to_string();
        return by_id(&id, &keys).unwrap_or_else(|| Box::new(Missing(id)));
    }
    for id in preferred {
        if let Some(store) = by_id(id, &keys) {
            if write_private(&chosen, id.as_bytes()).is_err() {
                return Box::new(Missing(id.to_string()));
            }
            return store;
        }
    }
    Box::new(Missing("none".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_choice_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let s = open_from(dir.path(), &["nothing-here", "file"]);
        assert_eq!(s.id(), "file");
        assert_eq!(std::fs::read(dir.path().join("keys/store")).unwrap(), b"file");
        // later, with a better store about, the device keeps its own
        assert_eq!(open_from(dir.path(), &["file"]).id(), "file");
        std::fs::write(dir.path().join("keys/store"), "tpm-that-left").unwrap();
        let gone = open_from(dir.path(), &["file"]);
        assert_eq!(gone.id(), "missing");
        assert!(gone.get("device-key", Some("1")).is_err());
        assert!(gone.put("device-key", b"x", Some("1")).is_err());
    }

    #[test]
    fn names_are_plain() {
        assert!(check_name("device-key").is_ok());
        for bad in ["", "../x", "a/b", "Key", "a b", &"a".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
