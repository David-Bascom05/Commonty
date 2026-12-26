//! Repositories in shared spaces (docs/design/shared-content.md): each read or
//! change checked against the space's access record, then answered by
//! `commonty_git` over the space's content.
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Speak;

/// CI settings no borrow of a shared repository reaches, whatever its rung
fn owners_alone(action: &commonty_git::app::Action) -> bool {
    use commonty_git::app::Action;
    matches!(
        action,
        Action::Secrets { .. }
            | Action::SecretSet { .. }
            | Action::SecretDelete { .. }
            | Action::Environments { .. }
            | Action::EnvironmentSet { .. }
            | Action::EnvironmentDelete { .. }
            | Action::EnvironmentWaiting { .. }
            | Action::EnvironmentApprove { .. }
            | Action::OnFailure { .. }
    )
}

// Which repository of a space is which of its things, as last looked at in
// this sitting: a page asks for the one it shows and not for all of them
#[derive(Default)]
struct Found(std::collections::BTreeMap<(String, String), Namespace>);
impl commonty_app_device::sitting::OfSitting for Found {
    const APP: &'static str = "git";
}

const GONE: &str = "no such repository";

// the repository an action is about, of those a shared one answers; any
// other is refused, its rung not thought about
fn named(action: &commonty_git::app::Action) -> Option<&String> {
    use commonty_git::app::Action;
    match action {
        Action::Repo { repo } | Action::Refresh { repo: Some(repo) } | Action::Branches { repo } | Action::Tags { repo } | Action::Tree { repo, .. }
        | Action::Blob { repo, .. } | Action::Bytes { repo, .. } | Action::Commits { repo, .. } | Action::Commit { repo, .. } | Action::Readme { repo, .. } | Action::Archive { repo, .. }
        | Action::Describe { repo, .. } | Action::Visibility { repo, .. } | Action::Last { repo, .. } | Action::Paths { repo, .. }
        | Action::Create { repo, .. } | Action::Rename { repo, .. } | Action::Delete { repo } | Action::NewBranch { repo, .. }
        | Action::DeleteBranch { repo, .. } | Action::About { repo, .. } | Action::Releases { repo } | Action::Packages { repo }
        | Action::Runs { repo } | Action::Caches { repo } | Action::Actions { repo } => Some(repo),
        _ => None,
    }
}

/// What shared.rs adds to the device
pub trait SharedGitExt {
    fn shared_git(&self, namespace: Namespace, action: commonty_git::app::Action) -> Result<serde_json::Value, String>;
    fn shared_git_route(&self, record: &str, action: commonty_git::app::Action) -> Result<serde_json::Value, String>;
    fn shared_git_agent(&self, owner_name: &str, request: commonty_agent::proto::Request,
        input: Option<&std::path::Path>, confirm: &mut dyn FnMut(commonty_agent::proto::Risk) -> Result<bool, String>) -> Result<commonty_agent::server::Reply, String>;
}

fn is_called(card: &serde_json::Value, name: &str) -> bool {
    card["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

impl SharedGitExt for Device {
    fn shared_git(&self, namespace: Namespace, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        use commonty_git::app::Action;
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let (record, _, thing) = namespace.parsed().map_err(|e| e.message())?;
        let chain = users.access_read(&record, &account, &Speak(device.as_ref()))?;
        let scope = Where::Thing(Service::Git, thing);
        let need = match &action {
            Action::Delete { .. } => Rung::Owner,
            Action::Describe { .. } | Action::Rename { .. } | Action::Visibility { .. } => Rung::Manage,
            Action::Create { .. } | Action::NewBranch { .. } | Action::DeleteBranch { .. } | Action::RunDelete { .. }
            | Action::ReleaseNew { .. } | Action::ReleaseDelete { .. } | Action::CacheDelete { .. }
            | Action::PackageDelete { .. } => Rung::Write,
            _ => Rung::Read,
        };
        if owners_alone(&action) {
            return Err("a shared repository's CI settings are its owner's".into());
        }
        if matches!(action, Action::ActionUpdate { .. } | Action::ActionAdd { .. }) {
            return Err("a shared repository's actions are pinned by its pushes".into());
        }
        if !allows(&chain.access, &account, &scope, need) { return Err("you may not make that change to this shared repository".into()); }
        // Shared private bytes never go through personal public-storage paths.
        if matches!(action, Action::Create { public: true, .. } | Action::Visibility { public: true, .. }) {
            return Err("publish a shared repository only through its organisation's public namespace".into());
        }
        let owner = chain.create.whose;
        let username = users.state()?.username(&owner).ok_or("the shared owner has no name")?;
        let dir = self.dir.join("git-shared").join(hex::encode(record)).join(&namespace.thing);
        self.with_shared(namespace, need != Rung::Read, |content| {
            // this device's own copy may still have it by a name it lost
            if let Some(repo) = named(&action).filter(|_| !matches!(action, Action::Create { .. })) {
                let record = format!("git/{}/meta/", repo.to_ascii_lowercase());
                if !content.entries().iter().any(|e| e.name.starts_with(&record)) { return Err(GONE.into()); }
            }
            let local = commonty_git::app::Local::new(&dir, &username).within({
                let sitting = self.this_sitting();
                move || sitting.as_ref()?.stands()
            }).with_pieces(crate::local::pieces(self)).with_shapes(crate::local::shapes(self));
            let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir)?;
            // counted before it is answered: nothing counts a shared one behind
            if let Action::About { repo, reference } = &action {
                local.run(&mut storage, Action::Repo { repo: repo.clone() })?;
                local.count_about(repo, reference.as_deref())?;
            }
            local.run(&mut storage, action)
        })
    }
    fn shared_git_route(&self, record: &str, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
        use commonty_git::app::Action;
        let action = match action {
            Action::Refresh { repo: None } => Action::Repos,
            a => a,
        };
        if let Action::Public { path, query } = &action {
            self.with_client(|_| Ok(()))?;
            return crate::local::local(self, &self.dir.join("git"), "").public(path, query);
        }
        let name = named(&action).map(|n| n.to_ascii_lowercase());
        let sitting = self.this_sitting().ok_or("locked")?;
        let place = |n: &str| (record.to_string(), n.to_string());
        // these move names about: looked at anew, and after them
        let moves = matches!(&action, Action::Create { .. } | Action::Rename { .. } | Action::Delete { .. });
        if moves {
            sitting.memory(|Found(f)| f.retain(|(r, _), _| r != record));
        } else if let Some(known) = name.as_deref().and_then(|n| sitting.memory(|Found(f)| f.get(&place(n)).cloned()).flatten()) {
            match self.shared_git(known, action.clone()) {
                // renamed or deleted by another member: looked for below
                Err(e) if e == GONE => { sitting.memory(|Found(f)| f.retain(|(r, _), _| r != record)); }
                answer => return answer,
            }
        }
        let mut found = Vec::new();
        let mut roots = Vec::new();
        for namespace in self.shared_namespaces(record, commonty_accounts_core::access::Service::Git)? {
            // as the space has it now: what this device last saw may have
            // another name since
            let cards = self.shared_git(namespace.clone(), Action::Refresh { repo: None })?;
            for card in cards.as_array().ok_or("invalid shared repository list")? {
                let owner = card["owner"].as_str().ok_or("repository owner missing")?.to_owned();
                let name = card["name"].as_str().ok_or("repository name missing")?.to_owned();
                roots.push((self.dir.join("git-shared").join(record).join(&namespace.thing), owner, name));
                found.push((namespace.clone(), card.clone()));
            }
        }
        if !moves {
            sitting.memory(|Found(f)| {
                f.retain(|(r, _), _| r != record);
                let mut twice = std::collections::BTreeSet::new();
                for (namespace, card) in &found {
                    let key = place(&card["name"].as_str().unwrap_or_default().to_ascii_lowercase());
                    if f.insert(key.clone(), namespace.clone()).is_some() { twice.insert(key); }
                }
                f.retain(|k, _| !twice.contains(k));
            });
        }
        if matches!(&action, Action::Repos) {
            let mut cards: Vec<_> = found.into_iter().map(|(_, card)| card).collect();
            cards.sort_by(|a, b| b["updated"].as_i64().cmp(&a["updated"].as_i64()).then(a["name"].as_str().cmp(&b["name"].as_str())));
            return Ok(serde_json::Value::Array(cards));
        }
        if matches!(&action, Action::Search { .. } | Action::SearchCode { .. }) {
            return commonty_git::shared::search(&roots, action);
        }
        let name = named(&action).ok_or("not a shared repository action")?;
        // a repository is one by its name in any case, as everywhere in Git;
        // of two that differ in nothing else, the one written so
        let mut matching: Vec<_> = found.iter().filter(|(_, card)| is_called(card, name)).collect();
        if matching.len() > 1 { matching.retain(|(_, card)| card["name"].as_str() == Some(name)); }
        let namespace = if matches!(&action, Action::Create { .. }) {
            if !matching.is_empty() { return Err("a repository with that name is already here".into()); }
            self.create_shared_namespace(record,"git")?
        } else {
            if matching.len() != 1 { return Err("the shared repository is missing or its name conflicts".into()); }
            matching[0].0.clone()
        };
        if let Action::Rename { to, .. } = &action {
            // its own name in another case is no other's
            if found.iter().any(|(at, card)| *at != namespace && is_called(card, to)) { return Err("a repository with that name is already here".into()); }
        }
        self.shared_git(namespace, action)
    }
    /// IPC scopes come from the helper's explicit URL, never whichever space
    /// the window happens to have selected. Every borrow rechecks the current
    /// unlocked sitting and shared policy before lending decrypted storage.
    fn shared_git_agent(&self, owner_name: &str, request: commonty_agent::proto::Request,
        input: Option<&std::path::Path>, confirm: &mut dyn FnMut(commonty_agent::proto::Risk) -> Result<bool, String>) -> Result<commonty_agent::server::Reply, String> {
        use commonty_agent::{proto::Request, server::Reply};
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        request.check()?;
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let way = Speak(device.as_ref());
        let state = self.fresh_state()?;
        let owner = state.account_named(owner_name).ok_or("no such shared owner")?;
        let records = users.access_mine(&account, &way, now())?;
        let matching: Vec<_> = records.iter().filter(|entry| entry.whose == owner).collect();
        if matching.len() != 1 { return Err("no unambiguous shared access record for this owner".into()); }
        let record = matching[0].record;
        let name = match &request {
            Request::GitRepos => return self.shared_git_route(&hex::encode(record), commonty_git::app::Action::Repos).map(Reply::Json),
            Request::GitList { repo } | Request::GitFetch { repo, .. } | Request::GitPush { repo, .. }
            | Request::GitLfsUpload { repo, .. } | Request::GitLfsDownload { repo, .. } | Request::GitPublic { repo }
            | Request::GitPrivate { repo, .. } | Request::GitDescribe { repo, .. } | Request::GitDelete { repo }
            | Request::GitRuns { repo } | Request::GitChecks { repo, .. } | Request::GitRunOutput { repo, .. } | Request::GitRunDelete { repo, .. }
            | Request::GitReleases { repo } | Request::GitReleasePublish { repo, .. } | Request::GitReleaseDownload { repo, .. }
            | Request::GitReleaseDelete { repo, .. } | Request::GitCaches { repo } | Request::GitCacheDelete { repo, .. }
            | Request::GitActions { repo } | Request::GitActionUpdates { repo }
            | Request::GitPackages { repo } | Request::GitPackagePublish { repo, .. } | Request::GitPackageDownload { repo, .. }
            | Request::GitPackageDelete { repo, .. } => repo,
            Request::GitActionUpdate { .. } | Request::GitActionAdd { .. } => {
                return Err("a shared repository's actions are pinned by its pushes".into())
            }
            _ => return Err("not a shared Git request".into()),
        };
        let need = match &request {
            Request::GitDelete { .. } => Rung::Owner,
            Request::GitPublic { .. } | Request::GitPrivate { .. } | Request::GitDescribe { .. } => Rung::Manage,
            Request::GitPush { .. } | Request::GitLfsUpload { .. } | Request::GitRunDelete { .. }
            | Request::GitReleasePublish { .. } | Request::GitReleaseDelete { .. } | Request::GitCacheDelete { .. }
            | Request::GitPackagePublish { .. } | Request::GitPackageDelete { .. } => Rung::Write,
            _ => Rung::Read,
        };
        if matches!(&request, Request::GitPublic { .. } | Request::GitPrivate { .. }) {
            return Err("change a shared repository's visibility in the app".into());
        }
        let mut matches = Vec::new();
        for namespace in self.shared_namespaces(&hex::encode(record), Service::Git)? {
            let contains = self.with_shared(namespace.clone(), false, |content| Ok(content.entries().iter()
                .any(|entry| entry.name.starts_with(&format!("git/{}/meta/", name.to_ascii_lowercase())))))?;
            if contains { matches.push(namespace); }
        }
        if matches.len() != 1 { return Err("the shared repository is missing or its name conflicts".into()); }
        let namespace = matches.remove(0);
        let (_, _, thing) = namespace.parsed().map_err(|e| e.message())?;
        let dir = self.dir.join("git-shared").join(hex::encode(record)).join(&namespace.thing);
        let local = crate::local::local(self, &dir, owner_name);
        let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
            let chain = users.access_read(&record, &account, &way)?;
            if chain.create.whose != owner || !allows(&chain.access, &account, &Where::Thing(Service::Git, thing), need) {
                return Err("you may not make that shared Git request".into());
            }
            self.with_shared(namespace.clone(), need != Rung::Read, |content| {
                let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir.clone())?;
                f(&mut storage);
                Ok(())
            })
        };
        let mut scoped_confirmation = |risk: commonty_agent::proto::Risk| confirm(risk.in_owner(owner_name));
        commonty_git::serve::handle(&with, &local, request, input, &mut scoped_confirmation)
    }
}

#[cfg(test)]
mod owners_alone_tests {
    use super::owners_alone;

    #[test]
    fn a_shared_repositorys_secrets_and_ci_settings_are_refused() {
        let action = |json: serde_json::Value| serde_json::from_value::<commonty_git::app::Action>(json).unwrap();
        for refused in [
            serde_json::json!({ "do": "secrets", "repo": "a" }),
            serde_json::json!({ "do": "secretSet", "repo": "a", "name": "A", "value": "v" }),
            serde_json::json!({ "do": "secretDelete", "repo": "a", "name": "A" }),
            serde_json::json!({ "do": "onFailure", "repo": "a", "choice": "stop" }),
        ] {
            assert!(owners_alone(&action(refused)));
        }
        assert!(!owners_alone(&action(serde_json::json!({ "do": "runs", "repo": "a" }))));
        assert!(!owners_alone(&action(serde_json::json!({ "do": "runSummary", "repo": "a", "run": "1f" }))));
    }
}
