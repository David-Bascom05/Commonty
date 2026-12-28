//! Repositories in shared spaces (docs/design/shared-content.md): each read or
//! change checked against the space's access record, then answered by
//! `commonty_git` over the space's content.
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Speak;
use commonty_git::shared::{collab, People};
use std::sync::Arc;

fn rung(r: Option<commonty_accounts_core::access::Rung>) -> collab::Rung {
    use commonty_accounts_core::access::Rung;
    match r {
        None => collab::Rung::None,
        Some(Rung::Read) => collab::Rung::Read,
        Some(Rung::Comment) => collab::Rung::Comment,
        Some(Rung::Write) => collab::Rung::Write,
        Some(Rung::Manage) => collab::Rung::Manage,
        Some(Rung::Owner) => collab::Rung::Owner,
    }
}

// The newest time there is, inside the stretch that has no end
const NOW: u64 = u64::MAX - 1;

// The people of the repository `at` as the access record and the names log
// say, both checked by the caller. The history's index is the time.
fn people(me: [u8; 32], chain: &commonty_accounts_worker::orgs::Chain, state: &commonty_accounts_worker::service::State, at: &commonty_accounts_core::access::Where) -> People {
    let mut p = People { me, names: Default::default(), devices: Default::default(), access: collab::Access { newest: NOW, ..Default::default() } };
    // the times a rung may have been lost at, each ending a stretch
    let ends: Vec<u64> = chain.before.iter().map(|b| b.0).chain([u64::MAX]).collect();
    for a in &state.names.accounts {
        if rung(chain.rung_then(&a.key, at, 0)) == collab::Rung::None {
            continue;
        }
        let Some(i) = commonty_accounts_core::signin::find(&state.signin, &a.key) else { continue };
        let w = &state.signin.accounts[i];
        p.names.insert(a.key, String::from_utf8_lossy(a.name.bytes()).into_owned());
        p.devices.insert(a.key, w.ways.iter().map(|w| w.key).chain(w.removed.iter().copied()).collect());
        p.access.rungs.push((a.key, rung(chain.rung_then(&a.key, at, u64::MAX))));
        let mut from = 0;
        for until in &ends {
            if *until > from {
                p.access.history.push((a.key, rung(chain.rung_then(&a.key, at, from)), from, *until));
                from = *until;
            }
        }
    }
    // an empty history would stand for no record at all
    if p.access.history.is_empty() {
        p.access.history.push(([0; 32], collab::Rung::None, 0, u64::MAX));
    }
    p
}

// another member's change came first, and nothing of this one was taken
fn came_second(e: &str) -> bool {
    e.contains("ContentStale") || e.contains("StaleContentPolicy")
}
const TRIES: usize = 4;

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
        | Action::Runs { repo } | Action::Caches { repo } | Action::Actions { repo }
        | Action::Issues { repo, .. } | Action::Issue { repo, .. } | Action::PullDiff { repo, .. }
        | Action::NewIssue { repo, .. } | Action::NewPull { repo, .. } | Action::Comment { repo, .. } | Action::LineComment { repo, .. }
        | Action::SetIssue { repo, .. } | Action::Review { repo, .. } | Action::Merge { repo, .. } | Action::Revise { repo, .. }
        | Action::Watch { repo, .. } | Action::Star { repo, .. } => Some(repo),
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

// the answer, and whether a pull request's branch went on past its last revision
fn shared_once(d: &Device, namespace: Namespace, action: commonty_git::app::Action) -> Result<(serde_json::Value, bool), String> {
    use commonty_accounts_core::access::{allows, Rung, Service, Where};
    use commonty_git::app::Action;
    let users = d.users()?;
    let account = d.account_key()?;
    let device = d.with_client(|c| Ok(c.device_key()))?;
    let (record, _, thing) = namespace.parsed().map_err(|e| e.message())?;
    let chain = users.access_read(&record, &account, &Speak(device.as_ref()))?;
    let scope = Where::Thing(Service::Git, thing);
    let need = match &action {
        Action::Delete { .. } => Rung::Owner,
        Action::Describe { .. } | Action::Rename { .. } | Action::Visibility { .. } => Rung::Manage,
        Action::Create { .. } | Action::NewBranch { .. } | Action::DeleteBranch { .. } | Action::RunDelete { .. }
        | Action::ReleaseNew { .. } | Action::ReleaseDelete { .. } | Action::CacheDelete { .. }
        | Action::PackageDelete { .. }
        // a space's content is changed by those who may write there
        | Action::NewIssue { .. } | Action::NewPull { .. } | Action::Comment { .. } | Action::LineComment { .. }
        | Action::SetIssue { .. } | Action::Review { .. } | Action::Merge { .. } | Action::Revise { .. } | Action::Star { on: Some(_), .. } => Rung::Write,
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
    let state = users.state()?;
    let username = state.username(&owner).ok_or("the shared owner has no name")?;
    let people = Arc::new(people(account, &chain, &state, &scope));
    let writer = people.names.get(&account).cloned().unwrap_or_default();
    let names_key = users.pinned_names_key().ok();
    let counter = Arc::new(crate::git::Counter { users: users.clone(), account, device: device.clone() });
    let may_write = allows(&chain.access, &account, &scope, Rung::Write);
    // what the member hears of is theirs, not the space's: kept in their own
    // files, by the repository's id
    let place = format!("{}/{}", hex::encode(record), namespace.thing);
    if let Action::Watch { number, level: Some(level), .. } = &action {
        d.with_client_mut(|c| commonty_git::notify::choose(c, &place, *number, level))?;
    }
    let said = d.with_client(|c| Ok(commonty_git::notify::heard::of(c, &place)))?;
    let theirs = commonty_git::notify::Theirs { place, said };
    let dir = d.dir.join("git-shared").join(hex::encode(record)).join(&namespace.thing);
    let answer = d.with_shared(namespace, need != Rung::Read, |content| {
        // this device's own copy may still have it by a name it lost
        if let Some(repo) = named(&action).filter(|_| !matches!(action, Action::Create { .. })) {
            let record = format!("git/{}/meta/", repo.to_ascii_lowercase());
            if !content.entries().iter().any(|e| e.name.starts_with(&record)) { return Err(GONE.into()); }
        }
        let local = commonty_git::app::Local::new(&dir, &username).within({
            let sitting = d.this_sitting();
            move || sitting.as_ref()?.stands()
        }).with_pieces(crate::local::pieces(d)).with_shapes(crate::local::shapes(d))
            .with_counter(counter, names_key).with_names(people.clone()).with_person(&writer).with_theirs(theirs);
        let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir)?.with_people(people);
        if need == Rung::Read { storage = storage.reading(); }
        // counted before it is answered: nothing counts a shared one behind
        if let Action::About { repo, reference } = &action {
            local.run(&mut storage, Action::Repo { repo: repo.clone() })?;
            local.count_about(repo, reference.as_deref())?;
        }
        let answer = local.run(&mut storage, action.clone())?;
        // a pull request whose branch went on gets its new revision, by
        // whoever may write one and opens its page
        let on = match &action {
            Action::Issue { repo, number, .. } if may_write && !cfg!(target_os = "android") => commonty_git::collabapp::went_on(&mut storage, &local, repo, *number)?,
            _ => false,
        };
        Ok((answer, on))
    })?;
    // the member's own list of what they starred is theirs, not the space's
    if let Action::Star { repo, on: Some(on), .. } = &action {
        d.with_client_mut(|c| commonty_git::stars::listed(c, &username, repo, *on))?;
    }
    Ok(answer)
}

fn is_called(card: &serde_json::Value, name: &str) -> bool {
    card["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

impl SharedGitExt for Device {
    fn shared_git(&self, namespace: Namespace, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
        use commonty_git::app::Action;
        for _ in 1..TRIES {
            match shared_once(self, namespace.clone(), action.clone()) {
                Err(e) if came_second(&e) => {}
                Ok((answer, true)) => {
                    let Action::Issue { repo, number, .. } = &action else { return Ok(answer) };
                    // not to be written now: the page as it stands
                    if let Err(e) = self.shared_git(namespace.clone(), Action::Revise { repo: repo.clone(), number: *number }) {
                        eprintln!("git: #{number}: its new revision is not written: {e}");
                        return Ok(answer);
                    }
                }
                answer => return answer.map(|(v, _)| v),
            }
        }
        shared_once(self, namespace, action).map(|(v, _)| v)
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
        // what the member hears of in every repository of the space
        if let Action::Notifications { most } = &action {
            let mut heard = Vec::new();
            for namespace in self.shared_namespaces(record, commonty_accounts_core::access::Service::Git)? {
                heard.push(self.shared_git(namespace, action.clone())?);
            }
            return Ok(commonty_git::notify::together(heard, most.unwrap_or(100).min(500)));
        }
        if let Action::NotificationsRead { .. } = &action {
            for namespace in self.shared_namespaces(record, commonty_accounts_core::access::Service::Git)? {
                self.shared_git(namespace, action.clone())?;
            }
            return Ok(serde_json::Value::Null);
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
        let mut local = local;
        // a merge is judged with the pull requests read
        local.names_key = users.pinned_names_key().ok();
        let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
            let chain = users.access_read(&record, &account, &way)?;
            let at = Where::Thing(Service::Git, thing);
            let people = Arc::new(people(account, &chain, &state, &at));
            if chain.create.whose != owner || !allows(&chain.access, &account, &at, need) {
                return Err("you may not make that shared Git request".into());
            }
            self.with_shared(namespace.clone(), need != Rung::Read, |content| {
                let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir.clone())?.with_people(people);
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
