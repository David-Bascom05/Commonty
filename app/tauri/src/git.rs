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
        | Action::PackageDelete { .. }
        // merging and opening a pull request need git beside the app
        | Action::NewPull { .. }
        | Action::Merge { .. }
        | Action::Revise { .. } => true,
        // talking needs no git: a phone opens issues, comments and reviews
        Action::Issues { .. }
        | Action::Issue { .. }
        | Action::NewIssue { .. }
        | Action::Comment { .. }
        | Action::SetIssue { .. }
        | Action::Review { .. } => false,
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
        // the number counter, for a new issue or pull request: the users
        // Worker, asked by this device for its account
        let users = self.users().ok();
        let account = self.account_key().ok();
        let names_key = crate::signin::Config::from_fleet().names_key;
        self.with_client_mut(|c| {
            if sync {
                if let Err(e) = c.sync() {
                    eprintln!("git: not synced first: {e}");
                }
            }
            let local = match (&users, account) {
                (Some(u), Some(a)) => {
                    let counter = Counter { users: u.clone(), account: a, device: c.device_key() };
                    crate::git::local(&self.dir.join("git"), &me).with_counter(std::sync::Arc::new(counter), names_key)
                }
                // no counter: nothing new is opened, but what others opened
                // still reads, checked against the counter's key
                _ => {
                    let mut l = crate::git::local(&self.dir.join("git"), &me);
                    l.names_key = names_key;
                    l
                }
            };
            local.run(c, action)
        })
    }
}


/// Issue and pull request numbers from the users Worker (docs/design/git.md,
/// Numbers), asked with this device's key for its account
struct Counter {
    users: std::sync::Arc<commonty_accounts::Users>,
    account: [u8; 32],
    device: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>,
}

struct Way<'a>(&'a dyn commonty_storage::keys::DeviceKey);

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
