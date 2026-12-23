//! The app's shared-content session. MLS state is always device-sealed at rest,
//! loaded only under the same lock/idle/agent guard as personal content, and
//! dropped before releasing that guard. No organisation root secret exists.
use crate::device::{now, Device};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::{content::{BoxStore, Content}, KeyRing};
use commonty_accounts_worker::content::Namespace;
use commonty_storage::{boxes::{atomic_write as durable_write, PieceStore}, keys::{seal_to, DeviceKey}};
use commonty_storage_net::{remote::{parse_spec, RemoteStore}, shared::SharedStore};
use std::sync::Arc;
use zeroize::Zeroizing;

// Session metadata is durable when it changes, not on every read/open.
fn atomic_write(root:&std::path::Path,name:&str,bytes:&[u8],faults:Option<&commonty_storage::boxes::Faults>)->std::io::Result<()> {
    if faults.is_none() && std::fs::metadata(root.join(name)).is_ok_and(|meta|meta.len()==bytes.len() as u64)
        && read_limited(&root.join(name),bytes.len()).is_ok_and(|old|old==bytes){return Ok(());}
    durable_write(root,name,bytes,faults)
}

fn read_limited(path:&std::path::Path,limit:usize)->std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes=Vec::new();std::fs::File::open(path)?.take(limit as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()>limit{return Err(std::io::Error::other("shared metadata exceeds read budget"));}Ok(bytes)
}

struct Way(Arc<dyn DeviceKey>);
impl Speaker for Way {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { self.0.sign(bytes) }
}

impl Device {
    fn create_shared_namespace(&self,record:&str,service:&str)->Result<Namespace,String>{
        let creation=commonty_accounts_keys::content::Creation::new(record,service)?;
        let namespace=creation.namespace();
        let sealed=self.with_client(|client|creation.seal_local(client.device_key().as_ref()))?;
        let path=format!("creations/{}/{}/{}",namespace.record,namespace.service,namespace.thing);
        atomic_write(&self.dir.join("shared"),&path,&sealed,None).map_err(|e|e.to_string())?;
        Ok(namespace)
    }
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
        #[cfg(any(test, feature = "testing"))]
        self.shared_opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let users: Arc<Users> = self.users()?;
        let account = self.account_key()?;
        self.with_client_lent(|client| {
            let device = client.device_key();
            self.shared_inbox_key(device.as_ref(), account)?;
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let record = namespace.parsed().map_err(|e| e.message())?.0;
            let chain = users.access_read(&record, &account, way.as_ref())?;
            let mut pins: std::collections::BTreeMap<String, String> = match read_limited(&root.join("owners.json"),16*1024*1024) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
                Err(e) => return Err(e.to_string()),
            };
            let owner = hex::encode(chain.create.whose);
            if pins.get(&owner).is_some_and(|old| old != &namespace.record) { return Err("this shared owner was shown under a different record".into()); }
            pins.insert(owner, namespace.record.clone());
            atomic_write(&root, "owners.json", &serde_json::to_vec(&pins).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            let path = root.join("keyring.sealed");
            match read_limited(&root.join("heads.json"),16*1024*1024) {
                Ok(bytes) => users.remember_content(&serde_json::from_slice::<Vec<commonty_accounts_worker::content::Receipt>>(&bytes).map_err(|e| e.to_string())?)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
                Err(e) => return Err(e.to_string()),
            }
            let mut ring = match read_limited(&path,16*1024*1024+65536) {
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
                    if read_limited(&root.join("keyring.sealed"),16*1024*1024+65536).ok().and_then(|sealed|device.unseal(&sealed).ok())
                        .is_some_and(|old|Zeroizing::new(old).as_slice()==bytes.as_slice()){return Ok(());}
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
            let locations=client.pinned_recovery_locations().map_err(|e|e.to_string())?;
            let boxes: Vec<_> = match &prepared {
                Ok(p) => client.cat.boxes.iter().filter_map(|b| {
                    let (key, routes) = parse_spec(&b.path)?;
                    if commonty_storage_net::config::place_id(&key) != b.place { return None; }
                    let open: commonty_storage_net::shared::Opener = Arc::new(move |signer| Arc::new(RemoteStore::new(key, signer, routes.clone())) as Arc<dyn PieceStore>);
                    let store = Arc::new(SharedStore::new(key, open, p.reader(), users.clone(), account, way.clone(), namespace.clone()));
                    Some(BoxStore { disk: key, home:locations.get(&b.place).map(|p|p.0),region:locations.get(&b.place).map(|p|p.1),store: store as Arc<dyn PieceStore> })
                }).collect(),
                Err(_) => Vec::new(),
            };
            let opened = prepared.and_then(|p| Content::open_prepared(&users, account, way.as_ref(), &mut ring, p, &boxes));
            save(ring.save())?;
            atomic_write(&root, "heads.json", &serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            if writing && opened.is_ok() && users.state()?.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()) {
                let backed_up = save_archive(client, account, &device.public(), &ring.export_keys());
                if writing { backed_up?; }
            }
            let result = opened.and_then(|mut content| {
                content.set_store_first();
                let creation_path=format!("creations/{}/{}/{}",namespace.record,namespace.service,namespace.thing);
                let protected_path=format!("{creation_path}.protected");
                let homes:std::collections::BTreeSet<_>=boxes.iter().filter(|b|b.store.retention_capability().unwrap_or(false)).filter_map(|b|b.home).collect();
                let namespace_prefix=format!("s/{}/{}/{}/",namespace.record,namespace.service,namespace.thing);
                if homes.len()>=3 || boxes.iter().any(|b|b.store.retention_protected(&namespace_prefix).unwrap_or(false)) {
                    atomic_write(&root,&protected_path,b"protected policy\n",None).map_err(|e|e.to_string())?;
                }
                if !root.join(&protected_path).exists() {
                    if let Ok(bytes)=read_limited(&root.join(&creation_path),1024*1024) {
                        let mut creation=commonty_accounts_keys::content::Creation::open_local(&bytes,device.as_ref())?;
                        // with no home known yet there is no box to anchor it
                        // on: left for a later write
                        if creation.bind_anchors(&boxes).is_ok() {
                            atomic_write(&root,&creation_path,&creation.seal_local(device.as_ref())?,None).map_err(|e|e.to_string())?;
                            content.authorize_creation(&creation)?;
                        }
                    }
                }
                let roots_path=format!("recovery-roots/{}/{}/{}.signed",namespace.record,namespace.service,namespace.thing);
                let backup=format!("shared-keys/{}-{}-{}-{}.roots",hex::encode(device.public()),namespace.record,namespace.service,namespace.thing);
                match read_limited(&root.join(&roots_path),commonty_storage::recovery::MAX_ENVELOPE/8) {
                    Ok(bytes)=>content.import_recovery_roots(&bytes)?,
                    Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{
                        // Union all device-authenticated surviving checkpoints;
                        // no untrusted holder chooses which history to forget.
                        for store in client.cat.boxes.iter().filter_map(|b|client.store(b.place)) {
                            if let Ok(bytes)=store.get_range(&backup,0,(commonty_storage::recovery::MAX_ENVELOPE/8+1) as u64){content.import_recovery_roots(&bytes)?;}
                        }
                    },
                    Err(e)=>return Err(e.to_string()),
                }
                let result=run(&mut content,client,&device);
                if writing {
                    let bytes=content.export_recovery_roots()?;
                    if bytes.len()>commonty_storage::recovery::MAX_ENVELOPE/8{return Err("shared root checkpoint exceeds auxiliary metadata budget".into());}
                    atomic_write(&root,&roots_path,&bytes,None).map_err(|e|e.to_string())?;
                    let mut accepted=0;
                    for store in client.cat.boxes.iter().filter_map(|b|client.store(b.place)) {
                        if store.get_range(&backup,0,(commonty_storage::recovery::MAX_ENVELOPE/8+1) as u64).ok().as_deref()==Some(bytes.as_slice()) || store.put(&backup,&bytes).is_ok(){accepted+=1;}
                    }
                    if accepted==0{return Err("shared remembered roots need a reachable recovery disk".into());}
                    client.retain_recovery_auxiliary(&backup,&bytes).map_err(|e|e.to_string())?;
                    commit_when_it_can(client);
                }
                result
            });
            atomic_write(&root, "heads.json", &serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
            result
        })
    }
}

/// CI settings no borrow of a shared repository reaches, whatever its rung
fn owners_alone(action: &commonty_git::app::Action) -> bool {
    use commonty_git::app::Action;
    matches!(action, Action::Secrets { .. } | Action::SecretSet { .. } | Action::SecretDelete { .. } | Action::OnFailure { .. })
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
            let local = commonty_git::app::Local::new(&dir, &username).within({
                let sitting = self.this_sitting();
                move || sitting.as_ref()?.stands()
            });
            let mut storage = commonty_git::shared::SharedStorage::new(content, device.clone(), dir)?;
            local.run(&mut storage, action)
        })
    }
}

const ARCHIVES: &str = "shared-keys/";

// The personal recovery commitment over what was just kept. A shared save is
// never refused for want of it: the sync commits again until it takes
// (Settings shows the account's protection meanwhile)
fn commit_when_it_can(client: &mut commonty_storage::Client) {
    if let Err(e) = client.commit_recovery() { eprintln!("shared recovery keys, protection pending: {e}"); }
}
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
    let mut seen=std::collections::BTreeSet::new();let mut remaining=commonty_storage::recovery::MAX_ENVELOPE/8;
    for store in client.cat.boxes.iter().filter_map(|b|client.store(b.place)) {
        let mut after=String::new();
        loop {
            let page=match store.list_page(ARCHIVES,&after,64){Ok(page)=>page,Err(_) if after.is_empty()=>break,Err(e)=>return Err(e.to_string())};
            if page.is_empty(){break;}
            for path in page {
                if !path.starts_with(ARCHIVES) || path<=after{return Err("shared archive inventory did not advance".into());}after=path.clone();
                if !path.ends_with(".sealed"){continue;}
                if path.len()>remaining{return Err("shared archive discovery exceeds metadata budget".into());}
                let Ok(bytes)=store.get_range(&path,0,remaining as u64+1)else{continue;};
                if bytes.len()>remaining{return Err("shared archive discovery exceeds metadata budget".into());}
                if !seen.insert((path.clone(),*blake3::hash(&bytes).as_bytes())){continue;}
                if path.len().saturating_add(bytes.len())>remaining{return Err("shared archive discovery exceeds metadata budget".into());}
                remaining-=path.len()+bytes.len();
                let Ok(plain)=open_archive(client,account,&path,&bytes)else{continue;};ring.import_keys(&plain)?;
            }
        }
    }
    Ok(())
}

fn save_archive(client: &mut commonty_storage::Client, account: Key, device: &Key, plain: &[u8]) -> Result<(), String> {
    let path = format!("{ARCHIVES}{}.sealed", hex::encode(device));
    let generation = client.account().gen();
    let existing=client.cat.boxes.iter().filter_map(|b|client.store(b.place)).find_map(|store|store.get_range(&path,0,(commonty_storage::recovery::MAX_ENVELOPE/8+1) as u64).ok().filter(|old|
        old.get(8..16)==Some(generation.to_be_bytes().as_slice()) && open_archive(client,account,&path,old).is_ok_and(|decoded|decoded.as_slice()==plain)));
    let bytes=match existing {
        Some(bytes)=>bytes,
        None=>{
            let key=archive_key(client,generation)?;let mut bytes=ARCHIVE_MAGIC.to_vec();bytes.extend(generation.to_be_bytes());
            bytes.extend(commonty_storage::crypto::seal(&key,&archive_aad(account,&path),plain).map_err(|e|e.to_string())?);bytes
        }
    };
    client.retain_recovery_auxiliary(&path,&bytes).map_err(|e|e.to_string())?;
    client.retain_recovery_auxiliary(&format!("{path}.account"),&account).map_err(|e|e.to_string())?;
    // A small recovery envelope is replicated, not a catalog entry a Files
    // capability could read as plaintext. A new shared content key is not
    // used until personal recovery admission covers its recovery copy.
    let mut disks = std::collections::BTreeSet::new();
    let accepted = client.cat.boxes.iter().filter(|b| disks.insert(b.place)).filter_map(|b| client.store(b.place))
        .filter(|store| {
            if let Ok(old) = store.get_range(&path,0,(commonty_storage::recovery::MAX_ENVELOPE/8+1) as u64) {
                if old.get(8..16) == Some(generation.to_be_bytes().as_slice())
                    && open_archive(client, account, &path, &old).is_ok_and(|old| old.as_slice() == plain) { return true; }
            }
            store.put(&path, &bytes).is_ok()
        }).count();
    if accepted < 1 { return Err("the shared recovery keys need a reachable storage disk".into()); }
    commit_when_it_can(client);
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
            let key = crate::feed::shared_prefix(&namespace);
            let entries = self.with_shared(namespace, false, |content| Ok(content.entries()))?;
            self.remember_folders(key, &entries)?;
            files.extend(entries.into_iter().map(|entry| {
                commonty_app_core::commands::Thing { namespace: Some(id.clone()), name: entry.name, size: entry.size, time: entry.time }
            }));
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
            return crate::gitlocal::local(self, &self.dir.join("git"), "").public(path, query);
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
            self.create_shared_namespace(record,"git")?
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
    // The names at the top of one shared item, kept while unlocked: a save
    // looks for its folder among them without opening every item again. An
    // item with nothing in it yet is not kept, and is opened again
    fn remember_folders(&self, key: String, entries: &[commonty_accounts_keys::content::Entry]) -> Result<(), String> {
        let folders: std::collections::BTreeSet<String> = entries.iter().filter_map(|entry| entry.name.split('/').next().map(str::to_owned)).collect();
        if !folders.is_empty() {
            self.folders.lock().map_err(|e| e.to_string())?.insert(key, folders);
        }
        Ok(())
    }
    // The item a new save of `name` goes into: the one holding its folder, or
    // a new one. Opens only the items not seen since the unlock, so what a
    // save costs does not grow with what the space holds
    fn shared_file_namespace(&self, record: &str, name: &str) -> Result<Namespace, String> {
        let folder = name.split('/').next().ok_or("missing shared filename")?;
        let users = self.users()?;
        let account = self.account_key()?;
        let way = Way(self.with_client(|c| Ok(c.device_key()))?);
        let listed = users.content_listed(&commonty_accounts::users::hex32(record)?, commonty_accounts_core::access::Service::Files, &account, &way)?;
        let live = |namespace: &Namespace| -> Result<bool, String> {
            Ok(users.content_read(namespace, &account, &way)?.is_some_and(|receipt| !receipt.request.version.deleted))
        };
        let holds = |key: &str| -> Result<Option<bool>, String> {
            Ok(self.folders.lock().map_err(|e| e.to_string())?.get(key).map(|folders| folders.contains(folder)))
        };
        let mut scopes = Vec::new();
        for namespace in listed {
            let key = crate::feed::shared_prefix(&namespace);
            let found = match holds(&key)? {
                Some(found) => found && live(&namespace)?,
                None if live(&namespace)? => {
                    let entries = self.with_shared(namespace.clone(), false, |content| Ok(content.entries()))?;
                    self.remember_folders(key.clone(), &entries)?;
                    holds(&key)?.unwrap_or(false)
                }
                None => false,
            };
            if found {
                scopes.push(namespace);
            }
        }
        if scopes.len() > 1 { return Err("this folder name conflicts; choose its shared namespace".into()); }
        match scopes.pop() {
            Some(namespace) => Ok(namespace),
            None => self.create_shared_namespace(record, "files"),
        }
    }
    pub fn shared_save_file(&self,record:&str,name:&str,bytes:&[u8])->Result<(),String>{
        self.shared_save_reader(record,name,&mut std::io::Cursor::new(bytes))
    }
    pub(crate) fn shared_save_reader(&self,record:&str,name:&str,input:&mut dyn std::io::Read)->Result<(),String>{
        let edit=self.shared_file_namespace(record,name).and_then(|namespace|self.with_shared(namespace,false,|content|content.file_edit(name,&[],now()))).ok();
        self.queue_shared_reader(record,name,input,edit)?;
        if let Err(error)=self.shared_outbox(){eprintln!("shared file saved locally, awaiting sync: {error}");}Ok(())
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
        let local = crate::gitlocal::local(self, &dir, owner_name);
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
        let result=self.shared_maintenance_pass();
        if let Err(error)=&result {
            let status=commonty_app_core::commands::SharedProtection{pending:1,checked_at:now(),error:Some(error.clone()),..Default::default()};
            let bytes=serde_json::to_vec(&status).map_err(|e|e.to_string())?;
            atomic_write(&self.dir.join("shared"),"protection.json",&bytes,None).map_err(|e|e.to_string())?;
        }
        result
    }
    fn shared_maintenance_pass(&self) -> Result<(), String> {
        use commonty_accounts_core::access::{self, Rung, Where, Service};
        let schedule_path=self.dir.join("shared/maintenance-cycle.json");
        let mut cycle:commonty_app_core::recovery_schedule::RecoveryCycle=match read_limited(&schedule_path,1024*1024){
            Ok(bytes)=>serde_json::from_slice(&bytes).map_err(|e|e.to_string())?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Default::default(),
            Err(e)=>return Err(e.to_string()),
        };
        // what waits to be sent goes at every pass: only the look over the
        // spaces waits for its turn
        if !cycle.due(now()){return self.shared_outbox();}
        let users = self.users()?;
        match read_limited(&self.dir.join("shared/heads.json"),16*1024*1024) {
            Ok(bytes)=>users.remember_content(&serde_json::from_slice::<Vec<commonty_accounts_worker::content::Receipt>>(&bytes).map_err(|e|e.to_string())?)?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.to_string()),
        }
        let account = self.account_key()?;
        let (listed, readers) = self.with_client_lent(|client| {
            let device = client.device_key();
            self.shared_inbox_key(device.as_ref(), account)?;
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let mut ring = match read_limited(&root.join("keyring.sealed"),16*1024*1024+65536) {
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
                    if read_limited(&root.join("keyring.sealed"),16*1024*1024+65536).ok().and_then(|sealed|device.unseal(&sealed).ok())
                        .is_some_and(|old|Zeroizing::new(old).as_slice()==bytes.as_slice()){return Ok(());}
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
            let mut listed = Vec::new();let mut listed_bytes=0usize;
            let mut readers = std::collections::BTreeMap::new();
            for entry in &records {
                let chain = users.access_read(&entry.record, &account, way.as_ref())?;
                for service in [Service::Files, Service::Git, Service::Photos, Service::Movies] {
                    if !access::sections(&chain.access, &account).iter().any(|s| access::same_service(*s, service)) { continue; }
                    let mut namespaces=users.content_namespaces(&entry.record, service, &account, way.as_ref())?;
                    for receipt in users.content_seen(){
                        let namespace=receipt.request.namespace;
                        if namespace.record==hex::encode(entry.record)
                            && namespace.service==commonty_accounts_worker::orgs::service_name(service)
                            && !namespaces.contains(&namespace){namespaces.push(namespace);}
                    }
                    for namespace in namespaces {
                        if let Ok(seed) = commonty_accounts_keys::content::current_reader(&ring, &chain.access, &namespace) {
                            readers.insert(crate::feed::shared_prefix(&namespace), seed);
                        }
                        listed_bytes=listed_bytes.saturating_add(namespace.record.len()+namespace.service.len()+namespace.thing.len()+128);
                        if listed_bytes>1024*1024{return Err("shared namespace maintenance index exceeds capacity".into());}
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
        let names:std::collections::BTreeSet<_>=listed.iter().map(|(_,_,namespace)|crate::feed::shared_prefix(namespace)).collect();
        if names.iter().map(|name|name.len()+128).sum::<usize>()>1024*1024{return Err("shared namespace maintenance index exceeds capacity".into());}
        let selected=cycle.select(&names,now());
        for (access_, service, namespace) in listed {
            let namespace_name=crate::feed::shared_prefix(&namespace);
            if selected.as_ref()!=Some(&namespace_name){continue;}
            let thing = namespace.parsed().map_err(|e| e.message())?.2;
            let verification_path=format!("verification/{}/{}/{}.json",namespace.record,namespace.service,namespace.thing);
            let mut verification:serde_json::Value=read_limited(&self.dir.join("shared").join(&verification_path),1024*1024).ok()
                .and_then(|bytes|serde_json::from_slice(&bytes).ok()).filter(|value:&serde_json::Value|value.is_object()).unwrap_or_else(||serde_json::json!({}));
            let retry_at=verification["retryAt"].as_u64().unwrap_or(0);
            let result=if retry_at>now() && retry_at.saturating_sub(now())<=3600 {
                Err(verification["lastError"].as_str().unwrap_or("shared recovery retry is pending").to_string())
            }else if access::allows(&access_, &account, &Where::Thing(service, thing), Rung::Write) {
                self.with_shared(namespace, true, |content| {
                    content.set_recovery_work_budget(16<<20);
                    if content.needs_reseal() { content.reseal()?; }
                    let protected=content.maintain_recovery()?;
                    verification["continuing"]=serde_json::json!(false);
                    let last_scrub=verification["lastPlacementSuccess"].as_u64().unwrap_or(0);
                    if last_scrub==0 || last_scrub>now() || now().saturating_sub(last_scrub)>=86400 || !verification["placementProgress"].is_null() {
                        let previous=serde_json::from_value::<commonty_accounts_keys::content::ScrubProgress>(verification["placementProgress"].clone()).ok();
                        let step=content.scrub_recovery_page(previous.as_ref(),16<<20)?;
                        if step.complete {verification["lastPlacementSuccess"]=serde_json::json!(step.started);verification["placementProgress"]=serde_json::Value::Null;}
                        else {verification["placementProgress"]=serde_json::to_value(step.progress).map_err(|e|e.to_string())?;verification["continuing"]=serde_json::json!(true);}
                    }
                    let due=|last:u64|last==0 || last>now() || now().saturating_sub(last)>=7*86400;
                    if due(verification["lastRealSuccess"].as_u64().unwrap_or(0)) || !verification["realProgress"].is_null(){
                        let cursor=verification["cursor"].as_u64().unwrap_or(0) as usize;
                        let previous=serde_json::from_value::<commonty_accounts_keys::content::PlainProgress>(verification["realProgress"].clone()).ok();
                        let step=content.verify_recovery_sample_page(cursor,previous.as_ref(),16<<20)?;
                        verification["cursor"]=serde_json::json!(step.cursor);
                        if step.complete {
                            verification["realProgress"]=serde_json::Value::Null;
                            if let Some(next)=step.next_cursor {verification["cursor"]=serde_json::json!(next);verification["lastRealSuccess"]=serde_json::json!(step.started);}
                        }else {verification["realProgress"]=serde_json::to_value(step.progress).map_err(|e|e.to_string())?;verification["continuing"]=serde_json::json!(true);}
                    }
                    if due(verification["lastSyntheticSuccess"].as_u64().unwrap_or(0)){
                        content.verify_synthetic_recovery()?;verification["lastSyntheticSuccess"]=serde_json::json!(now());
                    }
                    if verification["continuing"].as_bool()==Some(true){Err("shared recovery verification continues within its work budget".into())}else{Ok(protected)}
                })
            }else{Err("shared recovery awaits verification by an authorized writer".into())};
            if result.is_ok() {
                verification["failures"]=serde_json::json!(0);
                verification["retryAt"]=serde_json::json!(0);
            }else if retry_at<=now() || retry_at.saturating_sub(now())>3600 {
                let continuing=verification["continuing"].as_bool()==Some(true);
                let failures=if continuing {0}else{verification["failures"].as_u64().unwrap_or(0).saturating_add(1).min(8)};
                let delay=if continuing {60}else{(30u64.saturating_mul(1u64<<failures)).min(3600)};
                verification["failures"]=serde_json::json!(failures);
                verification["retryAt"]=serde_json::json!(now().saturating_add(delay));
            }
            verification["lastError"]=serde_json::json!(result.as_ref().err());
            atomic_write(&self.dir.join("shared"),&verification_path,&serde_json::to_vec(&verification).map_err(|e|e.to_string())?,None).map_err(|e|e.to_string())?;
            cycle.finish(namespace_name,result,now());
            break;
        }
        let bytes=serde_json::to_vec(&cycle).map_err(|e|e.to_string())?;
        if bytes.len()>1024*1024{return Err("shared namespace maintenance state exceeds capacity".into());}
        atomic_write(&self.dir.join("shared"),"maintenance-cycle.json",&bytes,None).map_err(|e|e.to_string())?;
        let protection=cycle.status(&names);
        atomic_write(&self.dir.join("shared"),"protection.json",&serde_json::to_vec(&protection).map_err(|e|e.to_string())?,None).map_err(|e|e.to_string())?;
        self.shared_outbox()
    }

    pub(crate) fn shared_protection_status(&self)->Option<commonty_app_core::commands::SharedProtection>{
        read_limited(&self.dir.join("shared/protection.json"),1024*1024).ok().and_then(|bytes|serde_json::from_slice(&bytes).ok())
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
#[derive(serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamIntent {
    account:Key,record:String,name:String,time:u64,id:Key,
    source:commonty_storage::outbox::Source,
    edit:Option<commonty_accounts_keys::content::FileEdit>,
    progress:Option<commonty_accounts_keys::content::StreamingEdit>,
    chain:Key,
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
    fn save_stream_intent(&self,name:&str,intent:&StreamIntent)->Result<(),String>{
        let (account,public):(Key,Key)=serde_json::from_slice(&read_limited(&self.dir.join("shared/inbox-public.json"),4096).map_err(|_|"unlock this device once before saving shared files while locked")?).map_err(|e|e.to_string())?;
        if account!=intent.account || account!=self.account_key()?{return Err("shared inbox belongs to another account".into());}
        struct Bounded(Vec<u8>);
        impl std::io::Write for Bounded {fn write(&mut self,bytes:&[u8])->std::io::Result<usize>{if bytes.len()>(16*1024*1024usize).saturating_sub(self.0.len()){return Err(std::io::Error::other("shared intent metadata exceeds capacity"));}self.0.extend(bytes);Ok(bytes.len())}fn flush(&mut self)->std::io::Result<()>{Ok(())}}
        let mut writer=Bounded(Vec::new());serde_json::to_writer(&mut writer,intent).map_err(|e|e.to_string())?;let plain=Zeroizing::new(writer.0);
        let sealed=seal_to(&public,&plain).map_err(|e|e.to_string())?;
        atomic_write(&self.dir.join("shared/outbox"),name,&sealed,None).map_err(|e|e.to_string())
    }
    pub fn queue_shared_file(&self,record:&str,name:&str,bytes:&[u8])->Result<(),String>{
        self.queue_shared_reader(record,name,&mut std::io::Cursor::new(bytes),None).map(|_|())
    }
    fn queue_shared_reader(&self,record:&str,name:&str,input:&mut dyn std::io::Read,edit:Option<commonty_accounts_keys::content::FileEdit>)->Result<String,String>{
        commonty_accounts::users::hex32(record)?;
        let checked=commonty_accounts_keys::content::FileEdit::new(Namespace{record:record.into(),service:"files".into(),thing:hex::encode([1;32])},name,&[],now())?;
        let (account,public):(Key,Key)=serde_json::from_slice(&read_limited(&self.dir.join("shared/inbox-public.json"),4096).map_err(|_|"unlock this device once before saving shared files while locked")?).map_err(|e|e.to_string())?;
        if account!=self.account_key()?{return Err("shared inbox belongs to another account".into());}
        let id=edit.as_ref().map_or(checked.id,|edit|edit.id);let time=edit.as_ref().map_or(checked.time,|edit|edit.time);
        let staged=commonty_storage::outbox::stage(&self.dir.join("shared/outbox-data"),id,&public,input).map_err(|e|e.to_string())?;
        let filename=format!("{}.stream",hex::encode(id));
        let intent=StreamIntent{account,record:record.into(),name:name.into(),time,id,source:staged.source().clone(),edit,progress:None,chain:[0;32]};
        self.save_stream_intent(&filename,&intent)?;staged.keep();Ok(filename)
    }
    // `until`: other queued files of the same item go in the same commit while
    // there is time, so its list of files is written once for all of them
    fn stream_outbox_item(&self,path:&std::path::Path,until:std::time::Instant)->Result<(),String>{
        let sealed=read_limited(path,16*1024*1024+4096).map_err(|e|e.to_string())?;
        let mut intent:StreamIntent=self.with_client(|client|{let plain=Zeroizing::new(client.device_key().unseal(&sealed).map_err(|e|e.to_string())?);serde_json::from_slice(&plain).map_err(|e|e.to_string())})?;
        if intent.account!=self.account_key()? || intent.id!=intent.source.id{return Err("queued source belongs to another account or intent".into());}
        let filename=path.file_name().and_then(|name|name.to_str()).ok_or("invalid shared outbox name")?;
        if intent.edit.is_none(){
            let namespace=self.shared_file_namespace(&intent.record,&intent.name)?;
            let mut edit=commonty_accounts_keys::content::FileEdit::new(namespace,&intent.name,&[],intent.time)?;edit.id=intent.id;intent.edit=Some(edit);
            self.save_stream_intent(filename,&intent)?;
        }
        let namespace=intent.edit.as_ref().unwrap().namespace.clone();
        let key=crate::feed::shared_prefix(&namespace);
        // what the item holds once this is in it, kept for the next save
        let mut entries=Vec::new();
        let mut along=Vec::new();
        let complete=self.with_shared_client(namespace,true,|content,_,device|{
            content.set_recovery_work_budget(8<<20);
            if intent.progress.is_none(){
                let edit=intent.edit.as_ref().unwrap();
                let header=commonty_accounts_keys::content::FileEdit{namespace:edit.namespace.clone(),id:edit.id,name:edit.name.clone(),base:edit.base,time:edit.time,bytes:vec![]};
                intent.progress=Some(content.begin_streaming_edit(header,intent.source.bytes)?);intent.chain=[0;32];
            }
            let mut progress=intent.progress.take().unwrap();
            let result=(||->Result<bool,String>{
                for _ in 0..4 {
                    if progress.complete(){break;}
                    let index=progress.offset()/commonty_storage::outbox::CHUNK as u64;
                    let plain=commonty_storage::outbox::read_chunk(&self.dir.join("shared/outbox-data"),&intent.source,index,device.as_ref()).map_err(|e|e.to_string())?;
                    content.append_streaming_edit(&mut progress,&plain)?;intent.chain=commonty_storage::outbox::extend_chain(&intent.chain,&plain);
                }
                if !progress.complete(){return Ok(false);}
                if intent.chain!=intent.source.chain{return Err("queued source commitment mismatch".into());}
                content.finish_streaming_edit(&progress)?;
                along=self.queued_along(content,device.as_ref(),path,&intent,until)?;
                content.commit()?;
                #[cfg(any(test, feature = "testing"))]
                self.shared_commits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                entries=content.entries();Ok(true)
            })();
            // A failed final admission may mean staged pieces disappeared.
            // Keep the encrypted source and rebuild from it on a later turn.
            if result.is_ok() || (!progress.complete() && result.as_ref().err().is_none_or(|error|!error.contains("context changed"))){intent.progress=Some(progress);}else{intent.progress=None;intent.chain=[0;32];}
            self.save_stream_intent(filename,&intent)?;result
        })?;
        self.remember_folders(key,&entries)?;
        if complete {
            for sent in std::iter::once(path).chain(along.iter().map(std::path::PathBuf::as_path)) {
                commonty_storage::outbox::acknowledge(&self.dir.join("shared/outbox-data"),sent).map_err(|e|e.to_string())?;
            }
        }
        Ok(())
    }
    // Other queued files that go where `lead` goes, taken into the same
    // uncommitted change, oldest turn first. One that cannot be is left for a
    // turn of its own, which says why
    fn queued_along(&self,content:&mut Content<'_>,device:&dyn DeviceKey,path:&std::path::Path,lead:&StreamIntent,until:std::time::Instant)->Result<Vec<std::path::PathBuf>,String>{
        // the most files one commit carries
        const ALONG:usize=63;
        // and the most looked at that go elsewhere, so one file's turn does
        // not grow with the queue
        const ELSEWHERE:usize=64;
        let mut elsewhere=0;
        let (data,dir)=(self.dir.join("shared/outbox-data"),self.dir.join("shared/outbox"));
        let mut seen=std::collections::BTreeSet::from([path.to_path_buf()]);
        let mut taken=Vec::new();
        while taken.len()<ALONG && elsewhere<ELSEWHERE && std::time::Instant::now()<until {
            let Some(next)=commonty_storage::outbox::next_intent(&data,&dir).map_err(|e|e.to_string())? else{break};
            if !seen.insert(next.clone()){break;}
            if next.extension().and_then(|extension|extension.to_str())==Some("stream") && self.take_along(content,device,&next,lead).is_ok() {
                taken.push(next);
            } else {
                elsewhere+=1;
            }
        }
        Ok(taken)
    }
    fn take_along(&self,content:&mut Content<'_>,device:&dyn DeviceKey,path:&std::path::Path,lead:&StreamIntent)->Result<(),String>{
        let sealed=read_limited(path,16*1024*1024+4096).map_err(|e|e.to_string())?;
        let plain=Zeroizing::new(device.unseal(&sealed).map_err(|e|e.to_string())?);
        let intent:StreamIntent=serde_json::from_slice(&plain).map_err(|e|e.to_string())?;
        let namespace=&lead.edit.as_ref().ok_or("no item chosen")?.namespace;
        let folder=|name:&str|name.split('/').next().map(str::to_owned);
        let goes_there=match &intent.edit {
            Some(edit)=>edit.namespace==*namespace,
            None=>folder(&intent.name)==folder(&lead.name),
        };
        // a large one, or one begun already, takes its own turns
        if !goes_there || intent.account!=lead.account || intent.record!=lead.record || intent.id!=intent.source.id
            || intent.progress.is_some() || intent.source.bytes>4*commonty_storage::outbox::CHUNK as u64 {
            return Err("not for this commit".into());
        }
        let header=match &intent.edit {
            Some(edit)=>commonty_accounts_keys::content::FileEdit{namespace:edit.namespace.clone(),id:edit.id,name:edit.name.clone(),base:edit.base,time:edit.time,bytes:vec![]},
            None=>{let mut edit=commonty_accounts_keys::content::FileEdit::new(namespace.clone(),&intent.name,&[],intent.time)?;edit.id=intent.id;edit}
        };
        let mut progress=content.begin_streaming_edit(header,intent.source.bytes)?;
        let mut chain=[0;32];
        while !progress.complete() {
            let index=progress.offset()/commonty_storage::outbox::CHUNK as u64;
            let plain=commonty_storage::outbox::read_chunk(&self.dir.join("shared/outbox-data"),&intent.source,index,device).map_err(|e|e.to_string())?;
            content.append_streaming_edit(&mut progress,&plain)?;chain=commonty_storage::outbox::extend_chain(&chain,&plain);
        }
        if chain!=intent.source.chain{return Err("queued source commitment mismatch".into());}
        content.finish_streaming_edit(&progress)?;Ok(())
    }
    fn migrate_legacy_outbox(&self,path:&std::path::Path)->Result<(),String>{
        // Existing all-in-one JSON remains readable within an explicit safe
        // compatibility bound. New intents never store file bytes in JSON.
        let sealed=read_limited(path,16*1024*1024+4096).map_err(|e|e.to_string())?;
        let pending:PendingFile=self.with_client(|client|{let plain=Zeroizing::new(client.device_key().unseal(&sealed).map_err(|e|e.to_string())?);serde_json::from_slice(&plain).map_err(|e|e.to_string())})?;
        match &pending {
            PendingFile::Unresolved{account,record,name,bytes,time}=>{if *account!=self.account_key()?{return Err("queued file belongs to another account".into());}let namespace=self.shared_file_namespace(record,name)?;let header=commonty_accounts_keys::content::FileEdit::new(namespace,name,&[],*time)?;self.queue_shared_reader(record,name,&mut std::io::Cursor::new(bytes),Some(header))?;},
            PendingFile::Ready{account,edit}=>{
                if *account!=self.account_key()?{return Err("queued file belongs to another account".into());}
                let filename=format!("{}.stream",hex::encode(edit.id));
                let migrated=self.dir.join("shared/outbox").join(&filename);
                if migrated.exists(){
                    // A pathname is not evidence that the replacement is safe.
                    // Verify the complete bounded legacy source before retiring it.
                    let sealed=read_limited(&migrated,16*1024*1024+4096).map_err(|e|e.to_string())?;
                    self.with_client(|client|{
                        let device=client.device_key();let plain=Zeroizing::new(device.unseal(&sealed).map_err(|e|e.to_string())?);
                        let target:StreamIntent=serde_json::from_slice(&plain).map_err(|e|e.to_string())?;
                        if target.account!=*account || target.id!=edit.id || target.source.id!=edit.id || target.source.bytes!=edit.bytes.len() as u64
                            || target.edit.as_ref().is_none_or(|old|old.namespace!=edit.namespace || old.name!=edit.name || old.base!=edit.base || old.time!=edit.time){return Err("legacy queued replacement differs from its intent".into());}
                        let expected=edit.bytes.chunks(commonty_storage::outbox::CHUNK).fold([0;32],|chain,plain|commonty_storage::outbox::extend_chain(&chain,plain));
                        let mut actual=[0;32];
                        for index in 0..target.source.chunks {let plain=commonty_storage::outbox::read_chunk(&self.dir.join("shared/outbox-data"),&target.source,index,device.as_ref()).map_err(|e|e.to_string())?;actual=commonty_storage::outbox::extend_chain(&actual,&plain);}
                        if expected!=target.source.chain || actual!=expected{return Err("legacy queued replacement is incomplete or corrupt".into());}Ok(())
                    })?;
                }else{
                    let header=commonty_accounts_keys::content::FileEdit{namespace:edit.namespace.clone(),id:edit.id,name:edit.name.clone(),base:edit.base,time:edit.time,bytes:vec![]};
                    self.queue_shared_reader(&edit.namespace.record,&edit.name,&mut std::io::Cursor::new(&edit.bytes),Some(header))?;
                }
            },
        }
        std::fs::remove_file(path).map_err(|e|e.to_string())?;Ok(())
    }
    /// The upkeep behind the window, after an unlock and after the clock's
    /// sync: the look over the spaces, then every queued save there is time
    /// for. What time did not reach goes at the sync loop's next turn
    pub(crate) fn shared_upkeep(&self) -> Result<(), String> {
        let looked = self.shared_maintenance();
        let most = std::time::Duration::from_millis(self.outbox_ms.load(std::sync::atomic::Ordering::SeqCst));
        let sent = self.shared_send(most).map(|more| {
            if more {
                self.sync_soon();
            }
        });
        looked.and(sent)
    }

    // one queued save, for who must not be held up: a save and the window
    fn shared_outbox(&self) -> Result<(), String> {
        self.shared_send(std::time::Duration::ZERO).map(|_| ())
    }

    // Queued saves sent in turn until `most` has passed (one at least); true
    // when the time ended it
    pub(crate) fn shared_send(&self, most: std::time::Duration) -> Result<bool, String> {
        let began = std::time::Instant::now();
        self.with_client(|client|{
            let device=client.device_key();
            commonty_storage::outbox::reclaim(&self.dir.join("shared/outbox-data"),&self.dir.join("shared/outbox"),&mut |path,id|{
                let sealed=read_limited(path,16*1024*1024+4096)?;
                let plain=Zeroizing::new(device.unseal(&sealed)?);
                let intent:StreamIntent=serde_json::from_slice(&plain).map_err(|_|commonty_storage::Error::Corrupt("queued source intent"))?;
                if intent.source.id!=id || intent.id!=id{return Err(commonty_storage::Error::Corrupt("queued source intent binding"));}Ok(())
            }).map(|_|()).map_err(|e|e.to_string())
        })?;
        let dir = self.dir.join("shared/outbox");
        static DISCOVERED:std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>>>=std::sync::OnceLock::new();
        {let mut discovered=DISCOVERED.get_or_init(Default::default).lock().map_err(|e|e.to_string())?;
            if !discovered.contains(&self.dir){
                if discovered.len()>=64{return Err("too many shared outbox roots in one process".into());}
                if !commonty_storage::outbox::discover_legacy(&self.dir.join("shared/outbox-data"),&dir).map_err(|e|e.to_string())?{return Ok(false);}discovered.insert(self.dir.clone());
            }
        }
        let (failures, more) = send_queued(
            || commonty_storage::outbox::next_intent(&self.dir.join("shared/outbox-data"),&dir).map_err(|e|e.to_string()),
            |path| if path.extension().and_then(|extension|extension.to_str())==Some("stream"){self.stream_outbox_item(path,began+most)}else{self.migrate_legacy_outbox(path)},
            || began.elapsed() < most,
        )?;
        if failures.is_empty() { Ok(more) } else { Err(format!("{} shared files remain safely queued: {}", failures.len(), failures.join("; "))) }
    }
}

// Whether a send failed for want of something that comes back (the users
// service, a box, the keys, the unlock), so the rest would fare no better now
fn try_later(error: &str) -> bool {
    ["cannot be reached", "did not answer", "refused (429)", "refused (5", "reachable", "synchronising", "locked", "busy"]
        .iter()
        .any(|sign| error.contains(sign))
}

// The queued saves `next` gives in turn, sent while there is time. The first
// that says to try later ends it; one refused for itself is passed over, and
// those behind it go all the same. Why each that failed did, and whether it
// was the time that ended it
fn send_queued(
    mut next: impl FnMut() -> Result<Option<std::path::PathBuf>, String>,
    mut send: impl FnMut(&std::path::Path) -> Result<(), String>,
    time_left: impl Fn() -> bool,
) -> Result<(Vec<String>, bool), String> {
    let mut refused = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    // refused ones met again in a row: a whole turn of them ends it
    let mut again = 0;
    while let Some(path) = next()? {
        if refused.contains(&path) {
            again += 1;
            if again > refused.len() {
                break;
            }
            continue;
        }
        again = 0;
        if let Err(error) = send(&path) {
            let later = try_later(&error);
            failures.push(error);
            if later {
                break;
            }
            refused.insert(path);
        }
        if !time_left() {
            return Ok((failures, true));
        }
    }
    Ok((failures, false))
}

#[cfg(test)]
mod send_queued_tests {
    use super::send_queued;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::path::PathBuf;

    // A queue as the outbox's index gives it, in turn and round again. One
    // pass with time for `sends`: what it tried, why each failed, and whether
    // the time ended it
    fn pass(queue: &RefCell<VecDeque<String>>, answer: &dyn Fn(&str) -> Result<(), &'static str>, sends: usize) -> (Vec<String>, Vec<String>, bool) {
        let mut tried = Vec::new();
        let count = Cell::new(0);
        let (failures, more) = send_queued(
            || {
                let mut q = queue.borrow_mut();
                let Some(name) = q.pop_front() else { return Ok(None) };
                q.push_back(name.clone());
                Ok(Some(PathBuf::from(name)))
            },
            |path| {
                let name = path.to_str().unwrap();
                tried.push(name.to_string());
                count.set(count.get() + 1);
                let said = answer(name);
                if said.is_ok() {
                    queue.borrow_mut().retain(|n| n != name);
                }
                said.map_err(String::from)
            },
            || count.get() < sends,
        )
        .unwrap();
        (tried, failures, more)
    }

    fn queue(names: &[&str]) -> RefCell<VecDeque<String>> {
        RefCell::new(names.iter().map(|n| n.to_string()).collect())
    }

    const REFUSED: Result<(), &str> = Err("the users service refused (403): no");

    #[test]
    fn fifty_queued_go_in_as_many_passes_as_their_time_takes() {
        let names: Vec<String> = (0..50).map(|n| format!("note {n:02}")).collect();
        for (sends, passes) in [(100, 1), (28, 2), (1, 50)] {
            let q = queue(&names.iter().map(String::as_str).collect::<Vec<_>>());
            let mut n = 0;
            while !q.borrow().is_empty() {
                let (_, failures, more) = pass(&q, &|_| Ok(()), sends);
                assert!(failures.is_empty());
                n += 1;
                assert!(more || q.borrow().is_empty(), "left behind with no further pass asked for");
            }
            assert_eq!(n, passes, "time for {sends} a pass");
        }
    }

    #[test]
    fn a_refused_one_is_passed_over_and_try_later_ends_the_pass() {
        let q = queue(&["a", "b", "c"]);
        let (tried, failures, more) = pass(&q, &|n| if n == "b" { REFUSED } else { Ok(()) }, 100);
        assert_eq!((tried.join(""), failures.len(), more), ("abc".into(), 1, false));
        let q = queue(&["a", "b"]);
        assert_eq!(pass(&q, &|_| REFUSED, 100).0.join(""), "ab", "a turn of nothing but refused ones ends");
        for later in ["the users service cannot be reached: x", "the users service refused (503): x", "locked"] {
            let q = queue(&["a", "b", "c"]);
            let (tried, failures, more) = pass(&q, &|n| if n == "b" { Err(later) } else { Ok(()) }, 100);
            assert_eq!((tried.join(""), failures, more), ("ab".into(), vec![later.to_string()], false));
        }
    }
}

/// Organisations are shown: someone added to a space opens its things on
/// their devices (the key ring, `commonty-accounts-keys`), and boxes do not
/// learn who (shared-content.md, Who reads and writes).
pub const ORGANISATIONS: bool = true;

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
