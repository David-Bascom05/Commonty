//! The app's shared-content session. MLS state is always device-sealed at rest,
//! loaded only under the same lock/idle/agent guard as personal content, and
//! dropped before releasing that guard. No organisation root secret exists.
use crate::device::{now, Device};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::{content::{BoxStore, Content}, KeyRing};
use commonty_accounts_worker::content::Namespace;
use commonty_storage::{boxes::{atomic_write, PieceStore}, keys::{seal_to, DeviceKey}};
use commonty_storage_net::{remote::{parse_spec, RemoteStore}, shared::SharedStore};
use std::sync::Arc;
use zeroize::Zeroizing;

struct Way(Arc<dyn DeviceKey>);
impl Speaker for Way {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { self.0.sign(bytes) }
}

impl Device {
    pub fn with_shared<T>(&self, namespace: Namespace, writing: bool, run: impl FnOnce(&mut Content<'_>) -> Result<T, String>) -> Result<T, String> {
        self.with_shared_device(namespace, writing, |content, _| run(content))
    }
    pub fn with_shared_device<T>(&self, namespace: Namespace, writing: bool,
        run: impl FnOnce(&mut Content<'_>, &Arc<dyn DeviceKey>) -> Result<T, String>) -> Result<T, String> {
        self.with_shared_client(namespace, writing, |content, _, device| run(content, device))
    }
    /// The same with this account's own storage beside it (an album that
    /// points at its adder's copy reads that copy's chunk keys from it).
    pub fn with_shared_client<T>(&self, namespace: Namespace, writing: bool,
        run: impl FnOnce(&mut Content<'_>, &mut commonty_storage::Client, &Arc<dyn DeviceKey>) -> Result<T, String>) -> Result<T, String> {
        let users: Arc<Users> = self.users()?;
        let account = self.account_key()?;
        self.with_client_mut(|client| {
            let device = client.device_key();
            self.shared_inbox_key(device.as_ref(), account)?;
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let record = namespace.parsed().map_err(|e| e.message())?.0;
            let chain = users.access_read(&record, &account, way.as_ref())?;
            let mut pins: std::collections::BTreeMap<String, String> = match std::fs::read(root.join("owners.json")) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
                Err(e) => return Err(e.to_string()),
            };
            let owner = hex::encode(chain.create.whose);
            if pins.get(&owner).is_some_and(|old| old != &namespace.record) { return Err("this shared owner was shown under a different record".into()); }
            pins.insert(owner, namespace.record.clone());
            atomic_write(&root, "owners.json", &serde_json::to_vec(&pins).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            let path = root.join("keyring.sealed");
            match std::fs::read(root.join("heads.json")) {
                Ok(bytes) => users.remember_content(&serde_json::from_slice::<Vec<commonty_accounts_worker::content::Receipt>>(&bytes).map_err(|e| e.to_string())?)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
                Err(e) => return Err(e.to_string()),
            }
            let mut ring = match std::fs::read(&path) {
                Ok(sealed) => {
                    let bytes = Zeroizing::new(device.unseal(&sealed).map_err(|e| e.to_string())?);
                    KeyRing::load_saved(users.owner(), account, way.clone(), &bytes)?
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => KeyRing::new(users.owner(), account, way.clone()),
                Err(e) => return Err(e.to_string()),
            };
            restore_archives(client, account, &mut ring)?;
            let save = {
                let root = root.clone();
                let device = device.clone();
                Arc::new(move |bytes: Zeroizing<Vec<u8>>| -> Result<(), String> {
                    let sealed = seal_to(&device.seal_public(), &bytes).map_err(|e| e.to_string())?;
                    atomic_write(&root, "keyring.sealed", &sealed, None).map_err(|e| e.to_string())
                })
            };
            ring.set_persist(save.clone());
            ring.publish(self.cfg.transport.as_ref())?;
            // Boxes see the namespace's reader key and write tickets, never
            // this device's key (shared-content.md, Who reads and writes).
            let prepared = Content::prepare(&users, self.cfg.transport.as_ref(), account, way.as_ref(), &mut ring, namespace.clone());
            // the reader key the Worker names now: the feed follows with it
            if let Ok(p) = &prepared { self.feed.set_reader(crate::feed::shared_prefix(&namespace), p.reader().clone()); }
            let boxes: Vec<_> = match &prepared {
                Ok(p) => client.cat.boxes.iter().filter_map(|b| {
                    let (key, routes) = parse_spec(&b.path)?;
                    if commonty_storage_net::config::place_id(&key) != b.place { return None; }
                    let open: commonty_storage_net::shared::Opener = Arc::new(move |signer| Arc::new(RemoteStore::new(key, signer, routes.clone())) as Arc<dyn PieceStore>);
                    let store = Arc::new(SharedStore::new(key, open, p.reader(), users.clone(), account, way.clone(), namespace.clone()));
                    Some(BoxStore { disk: key, store: store as Arc<dyn PieceStore> })
                }).collect(),
                Err(_) => Vec::new(),
            };
            let opened = prepared.and_then(|p| Content::open_prepared(&users, account, way.as_ref(), &mut ring, p, &boxes));
            save(ring.save())?;
            atomic_write(&root, "heads.json", &serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            if opened.is_ok() && users.state()?.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()) {
                let backed_up = save_archive(client, account, &device.public(), &ring.export_keys());
                if writing { backed_up?; }
            }
            let result = opened.and_then(|mut content| run(&mut content, client, &device));
            atomic_write(&root, "heads.json", &serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            result
        })
    }
}

impl Device {
    pub fn shared_git(&self, namespace: Namespace, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        use commonty_git::app::Action;
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let (record, _, thing) = namespace.parsed().map_err(|e| e.message())?;
        let chain = users.access_read(&record, &account, &crate::signin::Speak(device.as_ref()))?;
        let scope = Where::Thing(Service::Git, thing);
        let need = match &action {
            Action::Delete { .. } => Rung::Owner,
            Action::Describe { .. } | Action::Rename { .. } | Action::Visibility { .. } => Rung::Manage,
            Action::Create { .. } | Action::NewBranch { .. } | Action::DeleteBranch { .. } | Action::RunDelete { .. }
            | Action::ReleaseNew { .. } | Action::ReleaseDelete { .. } | Action::CacheDelete { .. }
            | Action::PackageDelete { .. } => Rung::Write,
            _ => Rung::Read,
        };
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
            let local = commonty_git::app::Local::new(&dir, &username);
            let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir)?;
            local.run(&mut storage, action)
        })
    }
}

const ARCHIVES: &str = "shared-keys/";
const ARCHIVE_MAGIC: &[u8; 8] = b"CTYKEYS1";
fn archive_key(client: &commonty_storage::Client, generation: u64) -> Result<Zeroizing<Key>, String> {
    let key = client.ring().gen(generation).map_err(|e| e.to_string())?;
    Ok(Zeroizing::new(blake3::derive_key("commonty shared recovery archive v1", &key.data)))
}
fn archive_aad(account: Key, path: &str) -> Vec<u8> {
    let mut aad = b"commonty shared recovery archive v1\0".to_vec();
    aad.extend(account);
    aad.extend(path.as_bytes());
    aad
}
fn open_archive(client: &commonty_storage::Client, account: Key, path: &str, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    if bytes.len() < 16 || bytes.len() > 16 * 1024 * 1024 + 64 || &bytes[..8] != ARCHIVE_MAGIC { return Err("invalid shared recovery envelope".into()); }
    let generation = u64::from_be_bytes(bytes[8..16].try_into().map_err(|_| "invalid generation")?);
    let key = archive_key(client, generation)?;
    commonty_storage::crypto::open(&key, &archive_aad(account, path), &bytes[16..]).map(Zeroizing::new).map_err(|e| e.to_string())
}
fn restore_archives(client: &commonty_storage::Client, account: Key, ring: &mut KeyRing) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for store in client.cat.boxes.iter().filter_map(|b| client.store(b.place)) {
        for path in store.list(ARCHIVES).unwrap_or_default() {
            if !path.starts_with(ARCHIVES) { continue; }
            let Ok(bytes) = store.get(&path) else { continue };
            if !seen.insert((path.clone(), *blake3::hash(&bytes).as_bytes())) { continue; }
            let Ok(plain) = open_archive(client, account, &path, &bytes) else { continue };
            ring.import_keys(&plain)?;
        }
    }
    Ok(())
}
fn save_archive(client: &mut commonty_storage::Client, account: Key, device: &Key, plain: &[u8]) -> Result<(), String> {
    let path = format!("{ARCHIVES}{}.sealed", hex::encode(device));
    let generation = client.account().gen();
    let key = archive_key(client, generation)?;
    let mut bytes = ARCHIVE_MAGIC.to_vec();
    bytes.extend(generation.to_be_bytes());
    bytes.extend(commonty_storage::crypto::seal(&key, &archive_aad(account, &path), plain).map_err(|e| e.to_string())?);
    // A small recovery envelope is replicated, not a catalog entry a Files
    // capability could read as plaintext. A new shared content key is not
    // used until two independent personal stores retain its recovery copy.
    let mut disks = std::collections::BTreeSet::new();
    let accepted = client.cat.boxes.iter().filter(|b| disks.insert(b.place)).filter_map(|b| client.store(b.place))
        .filter(|store| {
            if let Ok(old) = store.get(&path) {
                if old.get(8..16) == Some(generation.to_be_bytes().as_slice())
                    && open_archive(client, account, &path, &old).is_ok_and(|old| old.as_slice() == plain) { return true; }
            }
            store.put(&path, &bytes).is_ok()
        }).count();
    if accepted < 2 { return Err("the shared recovery keys need two reachable storage disks".into()); }
    Ok(())
}

impl Device {
    pub fn shared_namespaces(&self, record: &str, service: commonty_accounts_core::access::Service) -> Result<Vec<Namespace>, String> {
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        users.content_namespaces(&commonty_accounts::users::hex32(record)?, service, &account, &Way(device))
    }
    pub fn shared_things(&self, record: &str) -> Result<Vec<commonty_app_core::commands::Thing>, String> {
        let mut files = Vec::new();
        for namespace in self.shared_namespaces(record, commonty_accounts_core::access::Service::Files)? {
            let id = namespace.thing.clone();
            files.extend(self.with_shared(namespace, false, |content| Ok(content.entries().into_iter().map(|entry| {
                commonty_app_core::commands::Thing { namespace: Some(id.clone()), name: entry.name, size: entry.size, time: entry.time }
            }).collect::<Vec<_>>()))?);
        }
        Ok(files)
    }
    pub fn shared_view(&self, name: &str, thing: Option<&str>) -> Result<commonty_app_core::commands::View, String> {
        let record = self.settings().space.ok_or("choose a shared space first")?;
        let namespace = if let Some(thing) = thing {
            // Parsing validates shape; Content verifies current permissions.
            let namespace = Namespace { record, service: "files".into(), thing: thing.into() };
            namespace.parsed().map_err(|e| e.message())?;
            namespace
        } else {
            let matches: Vec<_> = self.shared_things(&record)?.into_iter().filter(|f| f.name == name).collect();
            if matches.len() != 1 { return Err("choose the shared file from its folder".into()); }
            Namespace { record, service: "files".into(), thing: matches[0].namespace.clone().ok_or("missing shared namespace")? }
        };
        self.with_shared(namespace, false, |content| {
            let entry = content.entries().into_iter().find(|entry| entry.name == name).ok_or("no such shared file")?;
            if entry.size > commonty_app_core::commands::VIEW_LIMIT as u64 {
                return Ok(commonty_app_core::commands::View { name: name.into(), size: entry.size, text: None });
            }
            Ok(commonty_app_core::commands::view(name, &content.get(name)?))
        })
    }
}

impl Device {
    pub fn shared_git_route(&self, record: &str, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
        use commonty_git::app::Action;
        // shared repositories are looked at fresh each time already
        let action = match action {
            Action::Refresh { repo: Some(repo) } => Action::Repo { repo },
            Action::Refresh { repo: None } => Action::Repos,
            a => a,
        };
        if let Action::Public { path, query } = &action {
            self.with_client(|_| Ok(()))?;
            return crate::gitlocal::local(&self.dir.join("git"), "").public(path, query);
        }
        let mut found = Vec::new();
        let mut roots = Vec::new();
        for namespace in self.shared_namespaces(record, commonty_accounts_core::access::Service::Git)? {
            let cards = self.shared_git(namespace.clone(), Action::Repos)?;
            for card in cards.as_array().ok_or("invalid shared repository list")? {
                let owner = card["owner"].as_str().ok_or("repository owner missing")?.to_owned();
                let name = card["name"].as_str().ok_or("repository name missing")?.to_owned();
                roots.push((self.dir.join("git-shared").join(record).join(&namespace.thing), owner, name));
                found.push((namespace.clone(), card.clone()));
            }
        }
        if matches!(&action, Action::Repos) {
            let mut cards: Vec<_> = found.into_iter().map(|(_, card)| card).collect();
            cards.sort_by(|a, b| b["updated"].as_i64().cmp(&a["updated"].as_i64()).then(a["name"].as_str().cmp(&b["name"].as_str())));
            return Ok(serde_json::Value::Array(cards));
        }
        if matches!(&action, Action::Search { .. } | Action::SearchCode { .. }) {
            return commonty_git::shared::search(&roots, action);
        }
        let name = match &action {
            Action::Repo { repo } | Action::Branches { repo } | Action::Tags { repo } | Action::Tree { repo, .. }
            | Action::Blob { repo, .. } | Action::Commits { repo, .. } | Action::Commit { repo, .. } | Action::Readme { repo, .. }
            | Action::Describe { repo, .. } | Action::Visibility { repo, .. } | Action::Last { repo, .. } | Action::Paths { repo, .. }
            | Action::Create { repo, .. } | Action::Rename { repo, .. } | Action::Delete { repo } | Action::NewBranch { repo, .. }
            | Action::DeleteBranch { repo, .. } => repo,
            _ => return Err("not a shared repository action".into()),
        };
        let matching: Vec<_> = found.iter().filter(|(_, card)| card["name"].as_str() == Some(name)).collect();
        let namespace = if matches!(&action, Action::Create { .. }) {
            if !matching.is_empty() { return Err("a repository with that name is already here".into()); }
            Namespace { record: record.into(), service: "git".into(), thing: hex::encode(commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?) }
        } else {
            if matching.len() != 1 { return Err("the shared repository is missing or its name conflicts".into()); }
            matching[0].0.clone()
        };
        if let Action::Rename { to, .. } = &action {
            if found.iter().any(|(_, card)| card["name"].as_str() == Some(to)) { return Err("a repository with that name is already here".into()); }
        }
        self.shared_git(namespace, action)
    }
}

impl Device {
    fn shared_file_namespace(&self, record: &str, name: &str) -> Result<Namespace, String> {
        let folder = name.split('/').next().ok_or("missing shared filename")?;
        let files = self.shared_things(record)?;
        let scopes: std::collections::BTreeSet<_> = files.iter().filter(|file| file.name.split('/').next() == Some(folder))
            .filter_map(|file| file.namespace.clone()).collect();
        if scopes.len() > 1 { return Err("this folder name conflicts; choose its shared namespace".into()); }
        let thing = match scopes.into_iter().next() {
            Some(thing) => thing,
            None => hex::encode(commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?),
        };
        Ok(Namespace { record: record.into(), service: "files".into(), thing })
    }
    pub fn shared_save_file(&self, record: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let mut staged = false;
        let result = (|| -> Result<(), String> {
            let namespace = self.shared_file_namespace(record, name)?;
            self.with_shared(namespace, true, |content| {
                let edit = content.file_edit(name, bytes, now())?;
                let id = format!("{:016x}-{}.sealed", edit.time, hex::encode(edit.id));
                let pending = PendingFile::Ready { account: self.account_key()?, edit };
                self.keep_shared_file(&id, &pending)?;
                staged = true;
                let PendingFile::Ready { edit, .. } = &pending else { unreachable!() };
                content.apply_file_edit(edit)?;
                content.commit()?;
                std::fs::remove_file(self.dir.join("shared/outbox").join(id)).map_err(|e| e.to_string())
            })
        })();
        if let Err(error) = result {
            if !staged { self.queue_shared_file(record, name, bytes)?; }
            eprintln!("shared file saved locally, awaiting sync: {error}");
        }
        Ok(())
    }
}

impl Device {
    /// IPC scopes come from the helper's explicit URL, never whichever space
    /// the window happens to have selected. Every borrow rechecks the current
    /// unlocked sitting and shared policy before lending decrypted storage.
    pub fn shared_git_agent(&self, owner_name: &str, request: commonty_agent::proto::Request,
        input: Option<&std::path::Path>, confirm: &mut dyn FnMut(commonty_agent::proto::Risk) -> Result<bool, String>) -> Result<commonty_agent::server::Reply, String> {
        use commonty_agent::{proto::Request, server::Reply};
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        request.check()?;
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let way = Way(device.clone());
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
        let local = crate::gitlocal::local(&dir, owner_name);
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

impl Device {
    /// Publish packages even before a person opens a shared file. Remaining
    /// writers refresh old representations after grant/device changes. Each
    /// namespace is its own durable CAS checkpoint; retries reopen its current
    /// head and cannot overwrite a concurrent edit.
    pub fn shared_maintenance(&self) -> Result<(), String> {
        use commonty_accounts_core::access::{self, Rung, Where, Service};
        let users = self.users()?;
        let account = self.account_key()?;
        let (listed, readers) = self.with_client_mut(|client| {
            let device = client.device_key();
            self.shared_inbox_key(device.as_ref(), account)?;
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let mut ring = match std::fs::read(root.join("keyring.sealed")) {
                Ok(sealed) => {
                    let plain = Zeroizing::new(device.unseal(&sealed).map_err(|e| e.to_string())?);
                    KeyRing::load_saved(users.owner(), account, way.clone(), &plain)?
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => KeyRing::new(users.owner(), account, way.clone()),
                Err(e) => return Err(e.to_string()),
            };
            restore_archives(client, account, &mut ring)?;
            let persist = {
                let root = root.clone(); let device = device.clone();
                Arc::new(move |bytes: Zeroizing<Vec<u8>>| {
                    let sealed = seal_to(&device.seal_public(), &bytes).map_err(|e| e.to_string())?;
                    atomic_write(&root, "keyring.sealed", &sealed, None).map_err(|e| e.to_string())
                })
            };
            ring.set_persist(persist.clone());
            ring.publish(self.cfg.transport.as_ref())?;
            let records = users.access_mine(&account, way.as_ref(), now())?;
            for entry in &records { ring.sync(&users, self.cfg.transport.as_ref(), &entry.record)?; }
            persist(ring.save())?;
            if users.state()?.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()) {
                save_archive(client, account, &device.public(), &ring.export_keys())?;
            }
            // each namespace this account reads, once; and the reader key
            // the live change feed follows it with (feed.rs)
            let mut listed = Vec::new();
            let mut readers = std::collections::BTreeMap::new();
            for entry in &records {
                let chain = users.access_read(&entry.record, &account, way.as_ref())?;
                for service in [Service::Files, Service::Git, Service::Photos, Service::Movies] {
                    if !access::sections(&chain.access, &account).iter().any(|s| access::same_service(*s, service)) { continue; }
                    for namespace in users.content_namespaces(&entry.record, service, &account, way.as_ref())? {
                        if let Ok(seed) = commonty_accounts_keys::content::current_reader(&ring, &chain.access, &namespace) {
                            readers.insert(crate::feed::shared_prefix(&namespace), seed);
                        }
                        listed.push((chain.access.clone(), service, namespace));
                    }
                }
            }
            Ok((listed, readers))
        })?;
        self.feed.set_shared(readers);
        // the preview keys of the spaces followed now (notify.rs)
        #[cfg(target_os = "android")]
        {
            let settings = self.settings();
            crate::notify::again(&|s| settings.preview_on(s), &self.feed.readers());
        }
        for (access_, service, namespace) in listed {
            let thing = namespace.parsed().map_err(|e| e.message())?.2;
            if access::allows(&access_, &account, &Where::Thing(service, thing), Rung::Write) {
                self.with_shared(namespace, true, |content| {
                    if content.needs_reseal() { content.reseal()?; }
                    Ok(())
                })?;
            }
        }
        self.shared_outbox()
    }
}

impl Device {
    pub fn shared_choices(&self, record: &str) -> Result<Vec<serde_json::Value>, String> {
        use commonty_accounts_core::access::{self, Service};
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let id = commonty_accounts::users::hex32(record)?;
        let chain = users.access_read(&id, &account, &Way(device))?;
        let mut choices = Vec::new();
        for service in access::sections(&chain.access, &account) {
            let service_name = commonty_accounts_worker::orgs::service_name(service);
            for namespace in self.shared_namespaces(record, service)? {
                let thing = namespace.thing.clone();
                let label = self.with_shared(namespace, false, |content| {
                    let entries = content.entries();
                    let name = match service {
                        Service::Git => entries.iter().find(|e| e.name.contains("/meta/")).and_then(|e| e.name.split('/').nth(1)),
                        _ => entries.first().and_then(|e| e.name.split('/').next()),
                    };
                    Ok(name.map(str::to_owned).unwrap_or_else(|| format!("Shared item {}", &thing[..8])))
                })?;
                choices.push(serde_json::json!({"service":service_name,"at":{"thing":[service_name,thing]},"label":label}));
            }
        }
        Ok(choices)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum PendingFile {
    Unresolved { account: Key, record: String, name: String, bytes: Vec<u8>, time: u64 },
    Ready { account: Key, edit: commonty_accounts_keys::content::FileEdit },
}
impl Drop for PendingFile {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Self::Unresolved { bytes, .. } = self { bytes.zeroize(); }
    }
}

impl Device {
    fn shared_inbox_key(&self, device: &dyn DeviceKey, account: Key) -> Result<(), String> {
        // Only a public encryption key and account binding remain available
        // while locked. Neither MLS keys nor private filenames are in this row.
        atomic_write(&self.dir.join("shared"), "inbox-public.json",
            &serde_json::to_vec(&(account, device.seal_public())).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())
    }
    fn keep_shared_file(&self, id: &str, pending: &PendingFile) -> Result<(), String> {
        let (account, public): (Key, Key) = serde_json::from_slice(&std::fs::read(self.dir.join("shared/inbox-public.json"))
            .map_err(|_| "unlock this device once before saving shared files while locked")?).map_err(|e| e.to_string())?;
        let wanted = match pending { PendingFile::Unresolved { account, .. } | PendingFile::Ready { account, .. } => account };
        if account != *wanted || account != self.account_key()? { return Err("the shared inbox belongs to another account".into()); }
        let plain = Zeroizing::new(serde_json::to_vec(pending).map_err(|e| e.to_string())?);
        let sealed = seal_to(&public, &plain).map_err(|e| e.to_string())?;
        atomic_write(&self.dir.join("shared/outbox"), id, &sealed, None).map_err(|e| e.to_string())
    }
    pub fn queue_shared_file(&self, record: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        commonty_accounts::users::hex32(record)?;
        // Validate the same path grammar before accepting an unresolved local
        // intent. No upload is attempted or authorized while locked/offline.
        let namespace = Namespace { record: record.into(), service: "files".into(), thing: hex::encode([1;32]) };
        let checked = commonty_accounts_keys::content::FileEdit::new(namespace, name, bytes, now())?;
        let id = format!("{:016x}-{}.sealed", now(), hex::encode(checked.id));
        self.keep_shared_file(&id, &PendingFile::Unresolved {
            account: self.account_key()?, record: record.into(), name: name.into(), bytes: bytes.into(), time: checked.time,
        })
    }
    fn shared_outbox(&self) -> Result<(), String> {
        let dir = self.dir.join("shared/outbox");
        let mut files = match std::fs::read_dir(&dir) {
            Ok(entries) => entries.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        files.sort();
        let mut failures = Vec::new();
        for path in files {
            let attempt = (|| -> Result<(), String> {
                let sealed = std::fs::read(&path).map_err(|e| e.to_string())?;
                let mut pending: PendingFile = self.with_client(|client| {
                    let plain = Zeroizing::new(client.device_key().unseal(&sealed).map_err(|e| e.to_string())?);
                    serde_json::from_slice(&plain).map_err(|e| e.to_string())
                })?;
                if let PendingFile::Unresolved { account, record, name, bytes, time } = &pending {
                    if *account != self.account_key()? { return Err("queued shared file belongs to another account".into()); }
                    let namespace = self.shared_file_namespace(record, name)?;
                    // With no prior file fingerprint, an existing remote file
                    // is always preserved under its name. The local intent is
                    // replayed as a conflict, never an assumed latest edit.
                    let edit = commonty_accounts_keys::content::FileEdit::new(namespace, name, bytes, *time)?;
                    let ready = PendingFile::Ready { account: *account, edit };
                    self.keep_shared_file(path.file_name().and_then(|n| n.to_str()).ok_or("invalid shared outbox name")?, &ready)?;
                    pending = ready;
                }
                let PendingFile::Ready { account, edit } = &pending else { return Err("unresolved shared file".into()); };
                if *account != self.account_key()? { return Err("queued shared file belongs to another account".into()); }
                self.with_shared(edit.namespace.clone(), true, |content| {
                    content.apply_file_edit(edit)?;
                    content.commit()?;
                    Ok(())
                })?;
                std::fs::remove_file(&path).map_err(|e| e.to_string())
            })();
            if let Err(error) = attempt { failures.push(error); }
        }
        if failures.is_empty() { Ok(()) } else { Err(format!("{} shared files remain safely queued: {}", failures.len(), failures.join("; "))) }
    }
}

/// Organisations are shown: someone added to a space opens its things on
/// their devices (the key ring, `commonty-accounts-keys`), and boxes do not
/// learn who (shared-content.md, Who reads and writes).
pub const ORGANISATIONS: bool = true;
