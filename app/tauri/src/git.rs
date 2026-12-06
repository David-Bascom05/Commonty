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
        | Action::Visibility { .. } => true,
        Action::Repos
        | Action::Repo { .. }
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
        | Action::Public { .. } => false,
    }
}

/// The window's places to start from (the list, a repository's card) take
/// in what other devices pushed first, as far as the boxes answer
pub fn wants_sync(a: &Action) -> bool {
    matches!(a, Action::Repos | Action::Repo { .. })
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

impl Device {
    /// Mirror authenticated refs and lend the resulting bare repository only
    /// inside this synchronous unlocked sitting. The caller streams/encrypts
    /// its bundle here; it must not queue work that later reopens the path.
    pub(crate) fn with_ci_repository<T>(&self, space: Option<&str>, repo: &str,
        run: impl FnOnce(&Path, &commonty_git::app::Card, &std::collections::BTreeMap<String, String>, &dyn commonty_storage::keys::DeviceKey) -> Result<T, String>) -> Result<T, String> {
        use commonty_accounts_core::{access::{allows, Rung, Service, Where}, policy::Purpose};
        if cfg!(target_os = "android") { return Err("start CI from a desktop".into()); }
        let users = self.users()?;
        let account = self.account_key()?;
        let job_allowed = || -> Result<(), String> {
            if !users.state()?.access(&account, Purpose::JobSubmit, crate::device::now()) {
                return Err("this account cannot start new jobs".into());
            }
            Ok(())
        };
        if let Some(record) = space {
            let mut matching = Vec::new();
            for ns in self.shared_namespaces(record, Service::Git)? {
                let cards = self.shared_git(ns.clone(), Action::Repos)?;
                if cards.as_array().ok_or("invalid repository list")?.iter().any(|c| c["name"].as_str() == Some(repo)) {
                    matching.push(ns);
                }
            }
            if matching.len() != 1 { return Err("the shared repository is missing or its name conflicts".into()); }
            let ns = matching.remove(0);
            let (record, _, thing) = ns.parsed().map_err(|e| e.message())?;
            let dir = self.dir.join("git-shared").join(hex::encode(record)).join(&ns.thing);
            return self.with_shared_device(ns, false, |content, device| {
                job_allowed()?;
                let chain = users.access_read(&record, &account, &crate::signin::Speak(device.as_ref()))?;
                if !allows(&chain.access, &account, &Where::Thing(Service::Git, thing), Rung::Write) {
                    return Err("starting CI requires write access to this repository".into());
                }
                let username = users.state()?.username(&chain.create.whose).ok_or("shared owner has no name")?;
                let local = Local::new(&dir, &username);
                let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir.clone())?;
                let (card, refs) = local.mirror(&mut storage, repo)?;
                run(&local.bare(repo), &card, &refs, device.as_ref())
            });
        }
        let username = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        self.with_client_mut(|client| {
            job_allowed()?;
            client.sync().map_err(|e| e.to_string())?;
            let local = local(&self.dir.join("git"), &username);
            let (card, refs) = local.mirror(client, repo)?;
            run(&local.bare(repo), &card, &refs, client.device_key().as_ref())
        })
    }
}
