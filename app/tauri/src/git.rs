//! Git on this device (docs/design/git.md, API): the window's `git` command,
//! answered by `commonty_git::app`. The member's own repositories, private
//! ones included, are mirrored from storage into the app's data folder
//! (`git/`) and read there; other members' public ones are read from the
//! site by the app for the window. Nothing here is reached while locked
use crate::device::Device;
use commonty_git::app::{Action, Local};
use serde_json::Value;
use std::path::Path;

/// What the window sent, as the library's action: first only what the
/// pages send, every name, ref and path checked (core's git.rs), then read
/// again by the library
pub fn action(v: Value) -> Result<Action, String> {
    let window: commonty_app_core::git::Git = serde_json::from_value(v.clone()).map_err(|e| format!("not a git action: {e}"))?;
    window.check()?;
    serde_json::from_value(v).map_err(|e| format!("not a git action: {e}"))
}

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = serde_json::from_str(crate::signin::FLEET).unwrap_or_default();
    fleet["gitUrl"].as_str().unwrap_or("https://git.commonty.org").trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`
pub fn local(dir: &Path, username: &str) -> Local {
    Local::new(dir, username).with_site(&site())
}

/// What writes to the member's repositories; phones only read. Every
/// action is named, so a new one must be placed here
pub fn changes(a: &Action) -> bool {
    match a {
        Action::Describe { .. }
        | Action::Create { .. }
        | Action::Rename { .. }
        | Action::Delete { .. }
        | Action::NewBranch { .. }
        | Action::DeleteBranch { .. }
        | Action::Visibility { .. }
        | Action::RunDelete { .. }
        | Action::ReleaseNew { .. }
        | Action::ReleaseDelete { .. }
        | Action::CacheDelete { .. }
        | Action::ActionUpdate { .. }
        | Action::ActionAdd { .. }
        | Action::PackageDelete { .. } => true,
        Action::Repos
        | Action::Repo { .. }
        | Action::Refresh { .. }
        | Action::Branches { .. }
        | Action::Tags { .. }
        | Action::Tree { .. }
        | Action::Blob { .. }
        | Action::Commits { .. }
        | Action::Commit { .. }
        | Action::Readme { .. }
        | Action::Search { .. }
        | Action::SearchCode { .. }
        | Action::Last { .. }
        | Action::Paths { .. }
        | Action::Runs { .. }
        | Action::RunSave { .. }
        | Action::Releases { .. }
        | Action::ReleaseSave { .. }
        | Action::Caches { .. }
        | Action::Actions { .. }
        | Action::ActionUpdates { .. }
        | Action::Packages { .. }
        | Action::PackageSave { .. }
        | Action::Public { .. } => false,
    }
}

/// A fresh look takes in what other devices pushed first, as far as the
/// boxes answer; every other read answers from the copy as it is, at once
/// (the window asks for the fresh look behind them)
pub fn wants_sync(a: &Action) -> bool {
    matches!(a, Action::Refresh { .. })
}

impl Device {
    pub fn git(&self, action: Action) -> Result<Value, String> {
        self.git_in(self.settings().space.as_deref(), action)
    }
    pub(crate) fn git_in(&self, space: Option<&str>, action: Action) -> Result<Value, String> {
        if cfg!(target_os = "android") && changes(&action) {
            return Err("Git only reads on a phone".into());
        }
        if let Some(record) = space {
            return self.shared_git_route(record, action);
        }
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("this device is not signed in to an account")?;
        let local = local(&self.dir.join("git"), &me);
        if let Action::Public { path, query } = &action {
            // the site's public reads need no key, so the device is not held
            // while the site answers; still only while unlocked
            self.with_client(|_| Ok(()))?;
            return local.public(path, query);
        }
        let sync = wants_sync(&action);
        self.with_client_mut(|c| {
            if sync {
                if let Err(e) = c.sync() {
                    eprintln!("git: not synced first: {e}");
                }
            }
            local.run(c, action)
        })
    }
}

