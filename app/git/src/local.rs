//! The member's repositories on this device, as `commonty_git::app` reads
//! them
use commonty_app_device::device::Device;
use commonty_git::app::Local;
use serde_json::Value;
use std::path::Path;

use crate::git::Counter;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = commonty_app_device::signin::fleet();
    // a test is given none: a name nothing answers at
    fleet["gitUrl"].as_str().unwrap_or(if commonty_app_device::signin::refused() { "https://git.invalid" } else { "https://git.commonty.org" }).trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`, for the sitting the
/// device is in: it holds nothing in memory past it
pub fn local(device: &Device, dir: &Path, username: &str) -> Local {
    let sitting = device.this_sitting();
    let mut l = Local::new(dir, username).with_site(&site()).within(move || sitting.as_ref()?.stands());
    // the names counter's key: pull requests are read with it, by the CI
    // pass too (pulls.rs)
    l.names_key = device.cfg.names_key;
    l
}

/// `local`, with which a new issue or pull request takes its number as the
/// window's does, where the users service is there to ask
pub fn counted(device: &Device, local: Local) -> Local {
    let (Ok(users), Ok(account)) = (device.users(), device.account_key()) else { return local };
    let Ok(key) = device.by("git").with_client_mut(|c| Ok(c.device_key())) else { return local };
    let names_key = local.names_key;
    local.with_counter(std::sync::Arc::new(Counter { users, account, device: key }), names_key)
}

#[cfg(test)]
mod tests {
    // the running app's device is built from the fleet's settings, and what it
    // reads repositories with carries the names counter's key: without it no
    // pull request's opening counts
    // the device stand-in is Unix-only (commonty_app_device::testing)
    #[cfg(unix)]
    #[test]
    fn the_running_apps_repositories_are_read_with_the_names_key() {
        let tmp = tempfile::tempdir().unwrap();
        let device = commonty_app_device::testing::again(tmp.path());
        let named = commonty_app_device::signin::Config::from_fleet().names_key;
        assert!(named.is_some(), "fleet.json names the counter's key");
        assert_eq!(super::local(&device, &tmp.path().join("git"), "ann").names_key, named);
    }
}
