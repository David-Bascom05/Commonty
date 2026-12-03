//! Where the device's key is kept (docs/design/app.md): the TPM on Linux and
//! Windows, the login keychain on Mac, the Android keystore; a PIN-sealed
//! file where none of those can be had. Each store keeps small secrets by
//! name; what it hands back is wiped when dropped
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

mod file;
pub use file::FileStore;

pub type Secret = Zeroizing<Vec<u8>>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// the PIN was wrong, or the store refused the person
    Refused,
    /// a PIN is needed and none was given
    NeedsPin,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused => write!(f, "refused: wrong PIN, or not allowed"),
            Error::NeedsPin => write!(f, "the device PIN is needed"),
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
    /// where the secrets are, in words a person reads
    fn kind(&self) -> &'static str;
    /// whether `put` and `get` want the device PIN
    fn needs_pin(&self) -> bool;
    /// keep `secret` under `name`, replacing what was there
    fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> Result<()>;
    /// the secret kept under `name`, if there is one
    fn get(&self, name: &str, pin: Option<&str>) -> Result<Option<Secret>>;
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
    Ok(())
}

pub(crate) fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The best store this device has. `dir` is the app's own data folder
pub fn open(dir: &Path) -> Box<dyn KeyStore> {
    Box::new(FileStore::new(dir.join("keys")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain() {
        assert!(check_name("device-key").is_ok());
        for bad in ["", "../x", "a/b", "Key", "a b", &"a".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
