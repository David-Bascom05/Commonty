use commonty_accounts_keys::content::Content;
use commonty_storage::{boxes::PieceStore, keys::{Key, DeviceKey}};
use commonty_accounts_core::access::Where;
use commonty_accounts_worker::{orgs::Chain, service::State};
use commonty_git_core::collab;
use commonty_storage::keys::Signers;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The people of an organisation's repository, by the names log's account
/// keys: who writes here, every device that ever spoke for each (a removed
/// one signed what it signed) and the rung each held as time went by
pub struct People {
    pub me: Key,
    pub names: BTreeMap<Key, String>,
    devices: BTreeMap<Key, Vec<Key>>,
    pub access: collab::Access,
}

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

impl People {
    /// As the access record and the names log say, both checked by the
    /// caller; `at` is the repository. The history's index is the time.
    pub fn of(me: Key, chain: &Chain, state: &State, at: &Where) -> People {
        let mut p = People { me, names: BTreeMap::new(), devices: BTreeMap::new(), access: collab::Access { newest: u64::MAX, ..Default::default() } };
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

    /// Whose signature counts for what `k` wrote
    pub fn signers(&self, k: &Key) -> Signers {
        Signers { owner: *k, root: None, devices: self.devices.get(k).cloned().unwrap_or_default() }
    }
}

impl crate::collabapp::Names for People {
    fn key_of(&self, username: &str) -> Option<Key> { self.names.iter().find(|(_, n)| *n == username).map(|(k, _)| *k) }
    fn name_of(&self, key: &Key) -> Option<String> { self.names.get(key).cloned() }
}

/// Git's existing verifier operates on a shared encrypted manifest. Its owner
/// is the organisation's stable names-log identity. Historical Git signatures
/// already inside the attested manifest remain usable after the writer leaves;
/// new mutations are authorized by the content receipt and protected-meta root.
pub struct SharedStorage<'a, 'b> {
    content: &'a mut Content<'b>,
    owner: Key,
    signers: commonty_storage::keys::Signers,
    device: Arc<dyn DeviceKey>,
    dir: std::path::PathBuf,
    dirty: bool,
    people: Option<Arc<People>>,
    // one action's writes go out as one, at its end
    held: bool,
}
impl crate::storage::Storage for SharedStorage<'_, '_> {
    fn owner(&self) -> Key { self.owner }
    fn signers(&self) -> commonty_storage::keys::Signers { self.signers.clone() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.device.clone() }
    fn dir(&self) -> &std::path::Path { &self.dir }
    fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] { &[] }
    fn order(&self) -> Option<Arc<dyn crate::order::Order>> { None }
    fn store(&self, _: u64) -> Option<&Arc<dyn PieceStore>> { None }
    fn list(&self) -> Vec<commonty_storage::client::Listed> {
        self.content.entries().into_iter().map(|e| commonty_storage::client::Listed {
            name: e.name.clone(), path: e.name,
            version: commonty_storage_core::index::VersionId { device: 0, seq: 0 },
            size: e.size, time: e.time, conflict: false,
        }).collect()
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        // a record's name says its bytes: read from the boxes once
        let Some(id) = named_by_its_bytes(name) else { return self.content.get(name) };
        if !self.content.entries().iter().any(|e| e.name == name) { return self.content.get(name); }
        let kept = self.dir.join("records").join(crate::record::hex(&id));
        if let Ok(Some(b)) = commonty_storage::kept::read(&kept) {
            if crate::record::id_of(&b) == id { return Ok(b); }
        }
        let b = self.content.get(name)?;
        if crate::record::id_of(&b) == id && std::fs::create_dir_all(self.dir.join("records")).is_ok() {
            let _ = commonty_storage::kept::write(&kept, &b);
        }
        Ok(b)
    }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.content.put(name, data, crate::repo::now())?;
        self.dirty = true;
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.content.remove(name)?;
        self.dirty = true;
        Ok(())
    }
    fn delete_repository(&mut self, repo: &str) -> Option<Result<(), String>> {
        // the place goes with its repository, but not with a name the
        // repository is no longer under: then only that name's files
        let under = format!("git/{}/", commonty_git_core::name::repo_key(repo));
        let names: Vec<String> = self.content.entries().into_iter().map(|e| e.name).collect();
        if names.iter().any(|n| !n.starts_with(&under) && n.starts_with("git/") && n.contains("/meta/")) {
            let gone = names.iter().filter(|n| n.starts_with(&under)).try_for_each(|n| crate::storage::Storage::delete(self, n));
            return Some(gone.and_then(|()| crate::storage::Storage::sync(self)));
        }
        Some(self.content.delete().map(|_| { self.dirty = false; }))
    }
    fn people(&self) -> Option<Arc<People>> { self.people.clone() }
    fn sync(&mut self) -> Result<(), String> {
        if self.held { return Ok(()); }
        if self.dirty { self.content.commit()?; self.dirty = false; }
        Ok(())
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.content.put_reader(name, reader, crate::repo::now())?;
        self.dirty = true;
        Ok(())
    }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> {
        Ok(Box::new(self.content.reader(name)?))
    }
}

impl<'a, 'b> SharedStorage<'a, 'b> {
    pub fn new(content: &'a mut Content<'b>, device: Arc<dyn DeviceKey>, dir: std::path::PathBuf) -> Result<Self, String> {
        let owner = content.owner();
        let mut signers = commonty_storage::keys::Signers { owner, root: None, devices: vec![device.public()] };
        for entry in content.entries() {
            if entry.name.contains("/meta/") {
                if let Some(meta) = crate::record::Meta::decode(&content.get(&entry.name)?) { signers.devices.push(meta.signer); }
            } else if entry.name.contains("/tips/") {
                if let Some(tip) = crate::record::TipRecord::decode(&content.get(&entry.name)?) { signers.devices.push(tip.signer); }
            }
        }
        signers.devices.sort();
        signers.devices.dedup();
        Ok(Self { content, owner, signers, device, dir, dirty: false, people: None, held: false })
    }

    pub fn with_people(mut self, people: Arc<People>) -> Self {
        self.people = Some(people);
        self
    }

    /// `f`'s writes as one change of the space: all of them or none
    pub fn at_once<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.held = true;
        let done = f(self);
        self.held = false;
        let done = done?;
        crate::storage::Storage::sync(self)?;
        Ok(done)
    }
}

// git/<repo>/<meta, tips or talk>/<id>
fn named_by_its_bytes(name: &str) -> Option<[u8; 32]> {
    let mut parts = name.split('/').skip(2);
    matches!(parts.next(), Some("meta" | "tips" | "talk")).then_some(())?;
    let id = crate::record::unhex32(parts.next()?)?;
    parts.next().is_none().then_some(id)
}

/// Search only repositories whose namespaces were just authorized and opened.
/// Revoked repositories may remain in a device's old mirror, but their cached
/// index is never included merely because it exists on disk.
pub fn search(roots: &[(std::path::PathBuf, String, String)], action: crate::app::Action) -> Result<serde_json::Value, String> {
    use commonty_git_view::{search::Index, Repo};
    use crate::app::Action;
    let mut index = Index::default();
    for (dir, owner, repo) in roots {
        if let Some(one) = Index::load_one(&dir.join("index"), owner, repo) { index.put(one); }
    }
    match action {
        Action::Search { q, page } => serde_json::to_value(index.repos(&q, page.unwrap_or(1), crate::repo::now() as i64)).map_err(|e| e.to_string()),
        Action::SearchCode { q, page, repo } => {
            let q = match repo { Some(repo) => format!("{q} repo:{repo}"), None => q };
            let open = |owner: &str, repo: &str| roots.iter().find(|(_, o, r)| o == owner && r == repo)
                .and_then(|(dir, _, _)| Repo::open(&dir.join("repos").join(format!("{}.git", commonty_git_core::name::repo_key(repo)))).ok());
            serde_json::to_value(index.code(&q, page.unwrap_or(1), &open)).map_err(|e| e.to_string())
        }
        _ => Err("not a shared search".into()),
    }
}
