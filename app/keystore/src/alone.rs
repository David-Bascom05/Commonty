//! A key that opens with nobody there, and on this device alone: the private
//! networks' while Commonty is locked (docs/design/network-locked.md, Where
//! the key lies). Never the device's own key, which wants the person. Without
//! hardware for it there is none of this, and the key is not written at all
use crate::{Result, Secret};
use std::path::Path;

/// The most it keeps under one name: a key, nothing longer
pub const LONGEST: usize = 64;

pub trait Alone: Send + Sync {
    /// keep `secret` under `name`, replacing what was there
    fn put(&self, name: &str, secret: &[u8]) -> Result<()>;
    /// the secret kept under `name`, if there is one; `Error::Gone` when this
    /// device does not open it any more, and a new one is to be made
    fn get(&self, name: &str) -> Result<Option<Secret>>;
    /// deleted; one that is not there is no error
    fn forget(&self, name: &str) -> Result<()>;
}

/// In `dir`, where this device has the hardware for it
pub fn alone(dir: &Path) -> Option<Box<dyn Alone>> {
    let _ = dir;
    #[cfg(target_os = "linux")]
    return Some(Box::new(crate::tpm::AloneInTpm::open(dir.to_path_buf())?));
    #[cfg(target_os = "android")]
    return Some(Box::new(crate::android::AloneInKeystore::new(dir.to_path_buf())));
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    None
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn delete(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
