//! The member's repositories on this device, as `commonty_git::app` reads
//! them; the device's control and shared spaces read them too (Git's own
//! is commonty-app-git)
use commonty_git::app::Local;
use serde_json::Value;
use std::path::Path;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = serde_json::from_str(crate::signin::FLEET).unwrap_or_default();
    fleet["gitUrl"].as_str().unwrap_or("https://git.commonty.org").trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`
pub fn local(dir: &Path, username: &str) -> Local {
    Local::new(dir, username).with_site(&site())
}
