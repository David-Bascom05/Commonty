//! The member's repositories on this device, as `commonty_git::app` reads
//! them; the device's control and shared spaces read them too (Git's own
//! is commonty-app-git)
use crate::device::Device;
use commonty_git::app::Local;
use serde_json::Value;
use std::path::Path;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = serde_json::from_str(crate::signin::FLEET).unwrap_or_default();
    fleet["gitUrl"].as_str().unwrap_or("https://git.commonty.org").trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`, for the sitting the
/// device is in: it holds nothing in memory past it
pub fn local(device: &Device, dir: &Path, username: &str) -> Local {
    let sitting = device.this_sitting();
    let mut l = Local::new(dir, username).with_site(&site()).within(move || sitting.as_ref()?.stands());
    // the names counter's key: pull requests are read with it, by the CI
    // pass too (pulls.rs)
    l.names_key = crate::signin::Config::from_fleet().names_key;
    l
}

/// The number counter for a new issue or pull request: the users Worker,
/// asked by this device for its account
pub struct Counter {
    pub users: std::sync::Arc<commonty_accounts::Users>,
    pub account: [u8; 32],
    pub device: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>,
}

/// The device speaking to the users Worker
pub struct Way<'a>(pub &'a dyn commonty_storage::keys::DeviceKey);

impl commonty_accounts::Speaker for Way<'_> {
    fn public(&self) -> [u8; 32] {
        self.0.public()
    }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] {
        self.0.sign(bytes)
    }
}

impl commonty_git::talk::Counter for Counter {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        self.users.git_number(&self.account, &Way(self.device.as_ref()), rid, subject)
    }
}
