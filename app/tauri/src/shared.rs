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
    pub(crate) fn shared_namespace(&self, service: &str, thing: Key) -> Option<Namespace> {
        self.settings().space.map(|record| Namespace { record, service: service.into(), thing: hex::encode(thing) })
    }

    pub(crate) fn with_shared<T>(&self, namespace: Namespace, writing: bool, run: impl FnOnce(&mut Content<'_>) -> Result<T, String>) -> Result<T, String> {
        let users: Arc<Users> = self.users()?;
        let account = self.account_key()?;
        self.with_client_mut(|client| {
            let device = client.device_key();
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let path = root.join("keyring.sealed");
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
            let boxes: Vec<_> = client.cat.boxes.iter().filter_map(|b| {
                let (key, routes) = parse_spec(&b.path)?;
                if commonty_storage_net::config::place_id(&key) != b.place { return None; }
                let raw: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(key, device.clone(), routes));
                let store = Arc::new(SharedStore::new(raw, users.clone(), account, way.clone(), namespace.clone()));
                Some(BoxStore { disk: key, store: store as Arc<dyn PieceStore> })
            }).collect();
            let opened = Content::open(&users, self.cfg.transport.as_ref(), account, way.as_ref(), &mut ring, namespace, &boxes);
            save(ring.save())?;
            if opened.is_ok() && users.state()?.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()) {
                let backed_up = save_archive(client, account, &device.public(), &ring.export_keys());
                if writing { backed_up?; }
            }
            opened.and_then(|mut content| run(&mut content))
        })
    }

    pub(crate) fn shared_save(&self, namespace: Namespace, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.with_shared(namespace, true, |content| {
            content.put(name, bytes, now())?;
            content.commit().map(|_| ())
        })
    }
}

/// Git's existing verifier operates on a shared encrypted manifest. Its owner
/// is the organisation's stable names-log identity. Historical Git signatures
/// already inside the attested manifest remain usable after the writer leaves;
/// new mutations are authorized by the content receipt and protected-meta root.
struct SharedGit<'a, 'b> {
    content: &'a mut Content<'b>,
    owner: Key,
    signers: commonty_storage::keys::Signers,
    device: Arc<dyn DeviceKey>,
    dir: std::path::PathBuf,
    dirty: bool,
}
impl commonty_git::storage::Storage for SharedGit<'_, '_> {
    fn owner(&self) -> Key { self.owner }
    fn signers(&self) -> commonty_storage::keys::Signers { self.signers.clone() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.device.clone() }
    fn dir(&self) -> &std::path::Path { &self.dir }
    fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] { &[] }
    fn store(&self, _: u64) -> Option<&Arc<dyn PieceStore>> { None }
    fn list(&self) -> Vec<commonty_storage::client::Listed> {
        self.content.entries().into_iter().map(|e| commonty_storage::client::Listed {
            name: e.name.clone(), path: e.name,
            version: commonty_storage_core::index::VersionId { device: 0, seq: 0 },
            size: e.size, time: e.time, conflict: false,
        }).collect()
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.content.get(name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.content.put(name, data, now())?;
        self.dirty = true;
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.content.remove(name)?;
        self.dirty = true;
        Ok(())
    }
    fn sync(&mut self) -> Result<(), String> {
        if self.dirty { self.content.commit()?; self.dirty = false; }
        Ok(())
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        let mut data = Zeroizing::new(Vec::new());
        reader.read_to_end(&mut data).map_err(|e| e.to_string())?;
        self.put(name, &data)
    }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> {
        Ok(Box::new(std::io::Cursor::new(self.content.get(name)?)))
    }
}

impl Device {
    pub(crate) fn shared_git(&self, namespace: Namespace, action: commonty_git::app::Action) -> Result<serde_json::Value, String> {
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
            Action::Create { .. } | Action::NewBranch { .. } | Action::DeleteBranch { .. } => Rung::Write,
            _ => Rung::Read,
        };
        if !allows(&chain.access, &account, &scope, need) { return Err("you may not make that change to this shared repository".into()); }
        // Shared private bytes never go through personal public-storage paths.
        if matches!(action, Action::Create { public: true, .. } | Action::Visibility { public: true, .. }) {
            return Err("publish a shared repository only through its organisation's public namespace".into());
        }
        let owner = chain.create.whose;
        let username = users.state()?.username(&owner).ok_or("the shared owner has no name")?;
        let dir = self.dir.join("git-shared").join(hex::encode(record));
        self.with_shared(namespace, need != Rung::Read, |content| {
            let mut signers = commonty_storage::keys::Signers { owner, root: None, devices: vec![device.public()] };
            for entry in content.entries() {
                if entry.name.contains("/meta/") {
                    if let Some(meta) = commonty_git::record::Meta::decode(&content.get(&entry.name)?) { signers.devices.push(meta.signer); }
                } else if entry.name.contains("/tips/") {
                    if let Some(tip) = commonty_git::record::TipRecord::decode(&content.get(&entry.name)?) { signers.devices.push(tip.signer); }
                }
            }
            signers.devices.sort();
            signers.devices.dedup();
            let local = commonty_git::app::Local::new(&dir, &username);
            let mut storage = SharedGit { content, owner, signers, device: device.clone(), dir, dirty: false };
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
