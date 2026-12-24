//! The member's repositories on this device, as `commonty_git::app` reads
//! them
use commonty_app_device::device::Device;
use commonty_git::app::Local;
use serde_json::Value;
use std::path::Path;

use crate::git::Counter;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = serde_json::from_str(commonty_app_device::signin::FLEET).unwrap_or_default();
    fleet["gitUrl"].as_str().unwrap_or("https://git.commonty.org").trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`, for the sitting the
/// device is in: it holds nothing in memory past it
pub fn local(device: &Device, dir: &Path, username: &str) -> Local {
    let sitting = device.this_sitting();
    Local::new(dir, username).with_site(&site()).within(move || sitting.as_ref()?.stands())
}

/// `local`, with which a new issue or pull request takes its number as the
/// window's does, where the users service is there to ask
pub fn counted(device: &Device, local: Local) -> Local {
    let (Ok(users), Ok(account)) = (device.users(), device.account_key()) else { return local };
    let Ok(key) = device.by("git").with_client_mut(|c| Ok(c.device_key())) else { return local };
    let names_key = local.names_key;
    local.with_counter(std::sync::Arc::new(Counter { users, account, device: key }), names_key)
}
