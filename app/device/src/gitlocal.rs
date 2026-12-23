//! The member's repositories on this device, as `commonty_git::app` reads
//! them; the device's control and shared spaces read them too (Git's own
//! is commonty-app-git)
use crate::device::Device;
use commonty_git::app::Local;
use serde_json::Value;
use std::path::Path;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = crate::signin::fleet();
    // a test is given none: a name nothing answers at
    fleet["gitUrl"].as_str().unwrap_or(if crate::signin::refused() { "https://git.invalid" } else { "https://git.commonty.org" }).trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`, for the sitting the
/// device is in: it holds nothing in memory past it
pub fn local(device: &Device, dir: &Path, username: &str) -> Local {
    let sitting = device.this_sitting();
    Local::new(dir, username).with_site(&site()).within(move || sitting.as_ref()?.stands())
}
