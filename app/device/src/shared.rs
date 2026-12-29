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

mod across;
mod items;
mod names;
pub(crate) mod opened;
mod placed;
mod waiting;
pub use items::Item;
pub use names::Rename;
pub use placed::To;
/// Music's kind in an access record: the first four have names there, a later one its number
pub const MUSIC: commonty_accounts_core::access::Service = commonty_accounts_core::access::Service::Later(5);

/// The services `k` reaches anything in that this app has a screen for
pub fn sections(a: &commonty_accounts_core::access::Access, k: &Key) -> Vec<commonty_accounts_core::access::Service> {
    use commonty_accounts_core::access;
    let mut out = access::sections(a, k);
    if access::reaches_service(a, k, MUSIC) { out.push(MUSIC); }
    out
}

// Session metadata is durable when it changes, not on every read/open.
fn atomic_write(root:&std::path::Path,name:&str,bytes:&[u8],faults:Option<&commonty_storage::boxes::Faults>)->std::io::Result<()> {
    if faults.is_none() && std::fs::metadata(root.join(name)).is_ok_and(|meta|meta.len()==bytes.len() as u64)
        && read_limited(&root.join(name),bytes.len()).is_ok_and(|old|old==bytes){return Ok(());}
    durable_write(root,name,bytes,faults)
}

// the same for a call that has the client: nothing more once the app was
// locked and unlocked since, whose calls read and write the same files
fn write_in(turn:&commonty_storage::folder::Turn,root:&std::path::Path,name:&str,bytes:&[u8])->Result<(),String> {
    let _turn=turn.take().map_err(|_|"locked")?;
    atomic_write(root,name,bytes,None).map_err(|e|e.to_string())
}

// The same for what is kept after a shared change, where a test fills the disk
fn keep_in(turn:&commonty_storage::folder::Turn,root:&std::path::Path,name:&str,bytes:&[u8],faults:Option<&commonty_storage::boxes::Faults>)->Result<(),String> {
    let _turn=turn.take().map_err(|_|"locked")?;
    atomic_write(root,name,bytes,faults).map_err(|e|e.to_string())
}

pub(crate) fn read_limited(path:&std::path::Path,limit:usize)->std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes=Vec::new();std::fs::File::open(path)?.take(limit as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()>limit{return Err(std::io::Error::other("shared metadata exceeds read budget"));}Ok(bytes)
}

pub(crate) struct Way(pub(crate) Arc<dyn DeviceKey>);
impl Speaker for Way {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { self.0.sign(bytes) }
}

impl Device {
    pub fn create_shared_namespace(&self,record:&str,service:&str)->Result<Namespace,String>{
        let creation=commonty_accounts_keys::content::Creation::new(record,service)?;
        let namespace=creation.namespace();
        let sealed=creation.seal_local(self.read_copy()?.device_key().as_ref())?;
        let path=format!("creations/{}/{}/{}",namespace.record,namespace.service,namespace.thing);
        atomic_write(&self.dir.join("shared"),&path,&sealed,None).map_err(|e|e.to_string())?;
        Ok(namespace)
    }
}

impl Device {
    /// Whether a new thing of this kind can be made in the record now: the users
    /// service, every app its people use and all of this account's boxes take it.
    /// A screen offers it once this says so, by itself (accounts.md, The access record)
    pub fn takes_kind(&self, record: &Key, kind: commonty_accounts_core::access::Service) -> Result<bool, String> {
        let users = self.users()?;
        let account = self.account_key()?;
        let stores: Vec<_> = self.with_client(|c| {
            users.access_read(record, &account, &Way(c.device_key()))?;
            Ok(c.cat.boxes.iter().map(|b| c.store(b.place).cloned()).collect())
        })?;
        Ok(users.everybody_knows(record, kind)
            && !stores.is_empty()
            && stores.iter().all(|s| s.as_ref().is_some_and(|s| s.takes_later_kinds().unwrap_or(false))))
    }
    /// How many shared changes were made whose copy this device could not
    /// keep: more after a change than before it says so of that one
    pub fn shared_unkept(&self) -> u64 {
        self.unkept.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn not_kept(&self, why: &str) {
        eprintln!("shared: changed, this device's copy not kept: {why}");
        self.unkept.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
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
        self.with_client_lent(|client| {
            let device = client.device_key();
            self.shared_inbox_key(device.as_ref(), account)?;
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let turn = client.turn();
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
            write_in(&turn, &root, "owners.json", &serde_json::to_vec(&pins).map_err(|e| e.to_string())?)?;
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
                let turn = turn.clone();
                Arc::new(move |bytes: Zeroizing<Vec<u8>>| -> Result<(), String> {
                    if read_limited(&root.join("keyring.sealed"),16*1024*1024+65536).ok().and_then(|sealed|device.unseal(&sealed).ok())
                        .is_some_and(|old|Zeroizing::new(old).as_slice()==bytes.as_slice()){return Ok(());}
                    let sealed = seal_to(&device.seal_public(), &bytes).map_err(|e| e.to_string())?;
                    write_in(&turn, &root, "keyring.sealed", &sealed)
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
            write_in(&turn, &root, "heads.json", &serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?)?;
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
                    write_in(&turn, &root, &protected_path,b"protected policy\n")?;
                }
                if !root.join(&protected_path).exists() {
                    if let Ok(bytes)=read_limited(&root.join(&creation_path),1024*1024) {
                        let mut creation=commonty_accounts_keys::content::Creation::open_local(&bytes,device.as_ref())?;
                        // with no home known yet there is no box to anchor it
                        // on: left for a later write
                        if creation.bind_anchors(&boxes).is_ok() {
                            write_in(&turn, &root, &creation_path,&creation.seal_local(device.as_ref())?)?;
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
                let kept = (|| -> Result<(), String> { if writing {
                    let bytes=content.export_recovery_roots()?;
                    if bytes.len()>commonty_storage::recovery::MAX_ENVELOPE/8{return Err("shared root checkpoint exceeds auxiliary metadata budget".into());}
                    keep_in(&turn, &root, &roots_path, &bytes, client.faults.as_deref())?;
                    // a list of no roots is not kept: a missing one reads so
                    if content.remembers_recovery_roots() {
                        let mut accepted=0;
                        for store in client.cat.boxes.iter().filter_map(|b|client.store(b.place)) {
                            if store.get_range(&backup,0,(commonty_storage::recovery::MAX_ENVELOPE/8+1) as u64).ok().as_deref()==Some(bytes.as_slice()) || store.put(&backup,&bytes).is_ok(){accepted+=1;}
                        }
                        if accepted==0{return Err("shared remembered roots need a reachable recovery disk".into());}
                        client.retain_recovery_auxiliary(&backup,&bytes).map_err(|e|e.to_string())?;
                    }
                    commit_when_it_can(client);
                } Ok(()) })();
                if let Err(e) = kept {
                    // the change is made and others see it: never said to have
                    // failed for what this device could not keep of it
                    if result.is_err() { eprintln!("shared: {e}"); } else { self.not_kept(&e); }
                }
                result
            });
            let seen = serde_json::to_vec(&users.content_seen()).map_err(|e| e.to_string())?;
            if let Err(e) = keep_in(&turn, &root, "heads.json", &seen, client.faults.as_deref()) {
                if !writing || result.is_err() { return Err(e); }
                self.not_kept(&e);
            }
            result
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
            files.extend(self.with_shared(namespace, false, |content| {
                let mut things: Vec<_> = content.entries().into_iter().map(|entry| {
                    commonty_app_core::commands::Thing { namespace: Some(id.clone()), name: entry.name, size: entry.size, time: entry.time, unsent: false, label: None }
                }).collect();
                self.seconds_shown(content, &mut things);
                Ok(things)
            })?);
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

/// A name at a space's top, and who may read it: each person's name, and
/// whether they may change it too
pub type Readers = (String, Vec<(String, bool)>);

/// Whether a person may put files into a shared space, or take them out again:
/// the window offers it only then, and every way in asks `space_writes`, the
/// drive and the terminal too. On once large spaces keep their lists in parts
pub(crate) const SPACE_WRITES: bool = false;

impl Device {
    /// Whether files may go into a shared space here (`SPACE_WRITES`)
    pub fn space_writes(&self) -> bool {
        self.space_writes.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn may_write_space(&self) -> Result<(), String> {
        if self.space_writes() { Ok(()) } else { Err("Files cannot go into a shared space in this version".into()) }
    }
    fn shared_file_namespace(&self, record: &str, name: &str) -> Result<Namespace, String> {
        self.shared_place(record, name, &self.shared_things(record)?)
    }
    // where a file called `name` goes, with `files` what is there
    fn shared_place(&self, record: &str, name: &str, files: &[commonty_app_core::commands::Thing]) -> Result<Namespace, String> {
        let folder = name.split('/').next().ok_or("missing shared filename")?;
        let mut scopes: std::collections::BTreeSet<_> = files.iter().filter(|file| file.name.split('/').next() == Some(folder))
            .filter_map(|file| file.namespace.clone()).collect();
        // none there yet: with what this device is sending into that folder,
        // whose first file may be a long one
        if scopes.is_empty() { scopes.extend(self.shared_going_to(record, folder)?); }
        if scopes.len() > 1 { return Err(TWO_PLACES.into()); }
        let thing = match scopes.into_iter().next() {
            Some(thing) => thing,
            None => return self.create_shared_namespace(record,"files"),
        };
        Ok(Namespace { record: record.into(), service: "files".into(), thing })
    }
    /// Who can read what is put into each of `tops` of a space, the names at
    /// its top: their usernames, the person's own first, and whether they may
    /// change it
    pub fn shared_readers(&self, record: &str, tops: &[String]) -> Result<Vec<Readers>, String> {
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        let (users, account) = (self.users()?, self.account_key()?);
        let st = self.fresh_state()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let a = users.access_read(&commonty_accounts::users::hex32(record)?, &account, &Way(device))?.access;
        if !allows(&a, &account, &Where::Service(Service::Files), Rung::Write) { return Err(MAY_NOT.into()); }
        let people = crate::given::people(&a);
        let files = self.shared_things(record)?;
        tops.iter().map(|top| {
            let (_, service, thing) = self.shared_place(record, top, &files)?.parsed().map_err(|e| e.message())?;
            let mut names: Vec<(String, bool)> = people.iter().filter(|k| allows(&a, k, &Where::Thing(service, thing), Rung::Read))
                .map(|k| (st.username(k).unwrap_or_else(|| hex::encode(&k[..4])), allows(&a, k, &Where::Thing(service, thing), Rung::Write))).collect();
            let me = st.username(&account);
            names.sort_by_key(|n| (Some(&n.0) != me.as_ref(), n.0.clone()));
            Ok((top.clone(), names))
        }).collect()
    }
    // why the file kept at `path` cannot go, if waiting does not help: the
    // space says no, or its folder has two places. None: it may yet
    fn refused_for_good(&self, path: &std::path::Path, why: &str) -> Option<(StreamIntent, String)> {
        use commonty_accounts_core::access::{allows, Rung, Service, Where};
        let sealed = read_limited(path, 16 * 1024 * 1024 + 4096).ok()?;
        let (device, intent) = self.with_client(|c| {
            let plain = Zeroizing::new(c.device_key().unseal(&sealed).map_err(|e| e.to_string())?);
            Ok((c.device_key(), serde_json::from_slice::<StreamIntent>(&plain).map_err(|e| e.to_string())?))
        }).ok()?;
        if why == TWO_PLACES { return Some((intent, "Two folders there have this name".into())); }
        let (record, account) = (commonty_accounts::users::hex32(&intent.record).ok()?, self.account_key().ok()?);
        let no = match self.users().ok()?.access_read(&record, &account, &Way(device)) {
            Ok(c) => {
                let at = intent.edit.as_ref().and_then(|e| e.namespace.parsed().ok()).map_or(Where::Service(Service::Files), |(_, s, t)| Where::Thing(s, t));
                !allows(&c.access, &account, &at, Rung::Write)
            }
            Err(e) => not_theirs(&e),
        };
        no.then(|| (intent, MAY_NOT.into()))
    }
    /// One refused is tried again with the next turn, or given up: what is
    /// kept of it goes, the file it was made from stays where it is
    pub(crate) fn shared_again(&self, kept: &str) {
        if let Some(s) = self.this_sitting() { s.memory(|g: &mut Going| g.refused.remove(kept)); }
    }
    pub(crate) fn shared_drop(&self, kept: &str) -> Result<(), String> {
        let at = self.dir.join("shared/outbox").join(kept);
        if at.exists() { commonty_storage::outbox::acknowledge(&self.dir.join("shared/outbox-data"), &at).map_err(|e| e.to_string())?; }
        self.beside_done(kept);
        self.shared_again(kept);
        Ok(())
    }
    fn is_refused(&self, path: &std::path::Path) -> bool {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
        self.this_sitting().and_then(|s| s.memory(|g: &mut Going| g.refused.contains_key(name))).unwrap_or(false)
    }
    fn refused_why(&self, kept: &str) -> Option<String> {
        self.this_sitting().and_then(|s| s.memory(|g: &mut Going| g.refused.get(kept).cloned())).flatten()
    }
    // where the files kept for `folder` of a space go, if one has its place.
    // Those kept are read once a sitting, then `save_stream_intent` tells
    fn shared_going_to(&self, record: &str, folder: &str) -> Result<Option<String>, String> {
        let sitting = self.this_sitting().ok_or("locked")?;
        if sitting.memory(|g: &mut Going| g.read) != Some(true) {
            let kept = match std::fs::read_dir(self.dir.join("shared/outbox")) {
                Ok(d) => d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "stream")).collect(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e.to_string()),
            };
            for path in kept {
                // one that does not read is told of when its turn comes
                let Ok(sealed) = read_limited(&path, 16 * 1024 * 1024 + 4096) else { continue };
                let intent = self.with_client(|c| Ok(c.device_key().unseal(&sealed).ok().and_then(|b| serde_json::from_slice::<StreamIntent>(&Zeroizing::new(b)).ok())))?;
                if let (Some(i), Some(name)) = (intent, path.file_name().and_then(|n| n.to_str())) { sitting.memory(|g: &mut Going| g.goes(name, &i)); }
            }
            sitting.memory(|g: &mut Going| g.read = true);
        }
        let of = (record.to_string(), folder.to_string());
        let found = sitting.memory(|g: &mut Going| g.to.get(&of).cloned()).flatten();
        // sent, or given up, it counts no more: the space itself says
        Ok(found.filter(|(kept, _)| self.dir.join("shared/outbox").join(kept).exists()).map(|(_, thing)| thing))
    }
    pub fn shared_save_file(&self,record:&str,name:&str,bytes:&[u8])->Result<(),String>{
        self.shared_save_reader(record,name,&mut std::io::Cursor::new(bytes))
    }
    /// Kept on this device for a shared space, sealed, until `shared_give`
    /// or a round of its own sends it. Never over another: a name taken there
    /// by then is kept beside it
    pub(crate) fn shared_queue(&self,record:&str,name:&str,input:&mut dyn std::io::Read)->Result<(),String>{
        self.may_write_space()?;
        self.queue_shared_reader(record,name,input,None,None).map(|_|())
    }
    /// One turn of sending what is kept; true: there is more
    pub(crate) fn shared_give(&self)->Result<bool,String>{
        // a rename waits for what was saved before it, and may free a name
        if let Err(e)=self.names_left(){eprintln!("shared: renamed here, sent later: {e}");}
        self.shared_outbox()?;
        self.names_left()?;
        self.across_left()?;
        self.shared_left()
    }
    pub(crate) fn shared_left(&self)->Result<bool,String>{
        if self.names_wait()? || self.across_waits()?{return Ok(true);}
        match std::fs::read_dir(self.dir.join("shared/outbox")){
            // one refused waits for the person
            Ok(mut left)=>Ok(left.any(|e|e.is_ok_and(|e|e.file_name().to_string_lossy().ends_with(".stream") && !self.is_refused(&e.path()) && !self.is_held(&e.path())))),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),
            Err(e)=>Err(e.to_string()),
        }
    }
    pub(crate) fn shared_save_reader(&self,record:&str,name:&str,input:&mut dyn std::io::Read)->Result<(),String>{
        self.may_write_space()?;
        // renamed here and not sent yet: saved under the name it has there, and
        // sent before the rename
        let was=self.space_was(record,name).unwrap_or_else(|e|{eprintln!("shared: what is renamed here is not known: {e}");Some((name.into(),Vec::new()))});
        let Some((name,renames))=was else{
            self.queue_shared_reader(record,name,input,None,None)?;self.shared_send();return Ok(());
        };let name=name.as_str();
        let edit=self.shared_file_namespace(record,name).and_then(|namespace|self.with_shared(namespace,false,|content|content.file_edit(name,&[],now()))).ok();
        let (edit,after)=self.space_over(record,name,edit)?;
        let kept=self.queue_shared_reader(record,name,input,edit,after)?;
        self.names_after(&renames,&kept)?;
        if let Err(error)=self.shared_outbox(){eprintln!("shared file saved locally, awaiting sync: {error}");}Ok(())
    }

}

impl Device {
    /// Publish packages even before a person opens a shared file. Remaining
    /// writers refresh old representations after grant/device changes. Each
    /// namespace is its own durable CAS checkpoint; retries reopen its current
    /// head and cannot overwrite a concurrent edit.
    pub fn shared_maintenance(&self) -> Result<(), String> {
        let result=self.shared_maintenance_pass();
        let renames=self.names_wait().unwrap_or(false) || self.across_waits().unwrap_or(false);
        match self.names_left(){
            Err(e)=>eprintln!("shared: renamed here, sent later: {e}"),
            // what a rename held up goes now, not with the next round
            Ok(())=>if renames && self.shared_left().unwrap_or(false){self.shared_send();}
        }
        if let Err(error)=&result {
            let status=commonty_app_core::commands::SharedProtection{pending:1,checked_at:now(),error:Some(error.clone()),..Default::default()};
            let bytes=serde_json::to_vec(&status).map_err(|e|e.to_string())?;
            atomic_write(&self.dir.join("shared"),"protection.json",&bytes,None).map_err(|e|e.to_string())?;
        }
        result
    }
    /// Who said yes to an organisation comes in, by whoever of its people is
    /// here first and may take them in: the service says so with the records
    /// (`Listed::accepted`)
    pub fn take_in(&self, users: &Users, records: &[commonty_accounts::access::Listed], account: &Key, way: &dyn Speaker) {
        use commonty_accounts_core::access::{allows, Kind, Rung, Where};
        let held = || users.access_held().iter().map(|(_, c)| c.len()).sum::<usize>();
        let before = held();
        for r in records.iter().filter(|r| r.accepted) {
            let one = || -> Result<(), String> {
                let a = users.access_read(&r.record, account, way)?.access;
                if a.kind == Kind::Personal || !allows(&a, account, &Where::Everything, Rung::Manage) { return Ok(()); }
                let came = users.access_take_in(&r.record, account, way);
                // the record as it is with them in it, for the box: also where
                // it stopped halfway, those before are in
                users.access_read(&r.record, account, way)?;
                came.map(|_| ())
            };
            // one that cannot be read never stops the others, nor the upkeep
            if let Err(e) = one() { eprintln!("organisations: who said yes is not in yet: {e}"); }
        }
        // the network goes by what the box has
        if held() > before { self.hand_over(); }
    }
    fn shared_maintenance_pass(&self) -> Result<(), String> {
        use commonty_accounts_core::access::{self, Rung, Where, Service};
        let schedule_path=self.dir.join("shared/maintenance-cycle.json");
        let mut cycle:commonty_app_core::recovery_schedule::RecoveryCycle=match read_limited(&schedule_path,1024*1024){
            Ok(bytes)=>serde_json::from_slice(&bytes).map_err(|e|e.to_string())?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Default::default(),
            Err(e)=>return Err(e.to_string()),
        };
        if !cycle.due(now()){return Ok(());}
        let users = self.users()?;
        match read_limited(&self.dir.join("shared/heads.json"),16*1024*1024) {
            Ok(bytes)=>users.remember_content(&serde_json::from_slice::<Vec<commonty_accounts_worker::content::Receipt>>(&bytes).map_err(|e|e.to_string())?)?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.to_string()),
        }
        let account = self.account_key()?;
        // before the client is held, and whether or not a box is there
        let records = {
            let way = Way(self.with_client_lent(|c| Ok(c.device_key()))?);
            let records = users.access_mine(&account, &way, now())?;
            self.take_in(&users, &records, &account, &way);
            records
        };
        let (listed, readers, failed) = self.with_client_lent(|client| {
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
                let root = root.clone(); let device = device.clone(); let turn = client.turn();
                Arc::new(move |bytes: Zeroizing<Vec<u8>>| {
                    if read_limited(&root.join("keyring.sealed"),16*1024*1024+65536).ok().and_then(|sealed|device.unseal(&sealed).ok())
                        .is_some_and(|old|Zeroizing::new(old).as_slice()==bytes.as_slice()){return Ok(());}
                    let sealed = seal_to(&device.seal_public(), &bytes).map_err(|e| e.to_string())?;
                    write_in(&turn, &root, "keyring.sealed", &sealed)
                })
            };
            ring.set_persist(persist.clone());
            ring.publish(self.cfg.transport.as_ref())?;
            // a record that cannot be read or synced stops its own upkeep, never the
            // other spaces'; without the users service at all, everything waits
            let mut failed: std::collections::BTreeMap<Key, String> = std::collections::BTreeMap::new();
            for entry in &records {
                if let Err(error) = ring.sync(&users, self.cfg.transport.as_ref(), &entry.record) {
                    users.info()?;
                    failed.insert(entry.record, error);
                }
            }
            persist(ring.save())?;
            if users.state()?.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()) {
                save_archive(client, account, &device.public(), &ring.export_keys())?;
            }
            // each namespace this account reads, once; and the reader key
            // the live change feed follows it with (feed.rs)
            let mut listed = Vec::new();let mut listed_bytes=0usize;
            let mut readers = std::collections::BTreeMap::new();
            for entry in &records {
                if failed.contains_key(&entry.record) { continue; }
                let chain = match users.access_read(&entry.record, &account, way.as_ref()) {
                    Ok(chain) => chain,
                    Err(error) => { users.info()?; failed.insert(entry.record, error); continue; }
                };
                // kept for when nobody can be asked (items.rs)
                if let Err(e) = users.state().and_then(|st| self.people_keep(&hex::encode(entry.record), &chain.access, &st)) { eprintln!("shared: who can read a space is not kept: {e}"); }
                for service in [Service::Files, Service::Git, Service::Photos, Service::Movies, commonty_accounts_worker::orgs::PASSWORDS, MUSIC] {
                    // a later kind has items only where its key set was made (`Op::Open`)
                    let made = chain.access.keys.iter().any(|set| matches!(set.at, Where::Service(s) | Where::Thing(s, _) if access::same_service(s, service)));
                    if !made || !access::reaches_service(&chain.access, &account, service) { continue; }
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
            Ok((listed, readers, failed))
        })?;
        // a space passed over this time keeps the live feed it had
        let mut readers = readers;
        for (prefix, seed) in self.feed.readers() {
            if failed.keys().any(|record| prefix.starts_with(&format!("s/{}/", hex::encode(record)))) { readers.entry(prefix).or_insert(seed); }
        }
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
        self.shared_outbox()?;
        match failed.into_values().next() { Some(error) => Err(error), None => Ok(()) }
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
                    // all of it is gone from there: there is nothing to give anybody
                    if service == Service::Files && entries.is_empty() { return Ok(None); }
                    let name = match service {
                        Service::Git => entries.iter().find(|e| e.name.contains("/meta/")).and_then(|e| e.name.split('/').nth(1)),
                        _ => entries.first().and_then(|e| e.name.split('/').next()),
                    };
                    Ok(Some(name.map(str::to_owned).unwrap_or_else(|| format!("Shared item {}", &thing[..8]))))
                })?;
                let Some(label) = label else { continue };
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
/// Where the files being sent into shared spaces go: (space, top folder) to
/// (the kept file, its namespace)
#[derive(Default)]
struct Going {
    to: std::collections::BTreeMap<(String, String), (String, String)>,
    read: bool,
    /// the kept files the space refused, and why: not tried until the person says so
    refused: std::collections::BTreeMap<String, String>,
}
// the users service's own word that the space is not this person's: a clock
// that is wrong or an account that is held is no such word
pub(crate) fn not_theirs(e: &str) -> bool {
    e.contains("refused: NotHolder")
}
const TWO_PLACES: &str = "this folder name conflicts; choose its shared namespace";
pub(crate) const MAY_NOT: &str = "You cannot add files there";
impl crate::sitting::OfSitting for Going {
    const APP: &'static str = "files";
}
impl Going {
    fn goes(&mut self, kept: &str, intent: &StreamIntent) {
        let Some(edit) = &intent.edit else { return };
        let folder = intent.name.split('/').next().unwrap_or_default();
        self.to.insert((intent.record.clone(), folder.into()), (kept.into(), edit.namespace.thing.clone()));
    }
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
        atomic_write(&self.dir.join("shared/outbox"),name,&sealed,None).map_err(|e|e.to_string())?;
        if let Some(s)=self.this_sitting(){s.memory(|g:&mut Going|g.goes(name,intent));}
        Ok(())
    }
    pub fn queue_shared_file(&self,record:&str,name:&str,bytes:&[u8])->Result<(),String>{
        self.may_write_space()?;
        self.queue_shared_reader(record,name,&mut std::io::Cursor::new(bytes),None,None).map(|_|())
    }
    fn queue_shared_reader(&self,record:&str,name:&str,input:&mut dyn std::io::Read,edit:Option<commonty_accounts_keys::content::FileEdit>,after:Option<String>)->Result<String,String>{
        self.queue_shared_as(None,record,name,input,edit,after)
    }
    // under an id that is known before it is kept, if one is given
    fn queue_shared_as(&self,id:Option<Key>,record:&str,name:&str,input:&mut dyn std::io::Read,edit:Option<commonty_accounts_keys::content::FileEdit>,after:Option<String>)->Result<String,String>{
        self.queue_shared_own(None,id,record,name,input,edit,after)
    }
    // an app's own file, if `own`: how it goes is kept before it can go
    #[allow(clippy::too_many_arguments)]
    fn queue_shared_own(&self,own:Option<items::Own>,id:Option<Key>,record:&str,name:&str,input:&mut dyn std::io::Read,edit:Option<commonty_accounts_keys::content::FileEdit>,after:Option<String>)->Result<String,String>{
        commonty_accounts::users::hex32(record)?;
        let checked=commonty_accounts_keys::content::FileEdit::new(Namespace{record:record.into(),service:"files".into(),thing:hex::encode([1;32])},name,&[],now())?;
        let (account,public):(Key,Key)=serde_json::from_slice(&read_limited(&self.dir.join("shared/inbox-public.json"),4096).map_err(|_|"unlock this device once before saving shared files while locked")?).map_err(|e|e.to_string())?;
        if account!=self.account_key()?{return Err("shared inbox belongs to another account".into());}
        let id=edit.as_ref().map_or(id.unwrap_or(checked.id),|edit|edit.id);let time=edit.as_ref().map_or(checked.time,|edit|edit.time);
        let staged=commonty_storage::outbox::stage(&self.dir.join("shared/outbox-data"),id,&public,input).map_err(|e|e.to_string())?;
        let filename=format!("{}.stream",hex::encode(id));
        let intent=StreamIntent{account,record:record.into(),name:name.into(),time,id,source:staged.source().clone(),edit,progress:None,chain:[0;32]};
        self.keep_after(&filename,after,own)?;
        self.save_stream_intent(&filename,&intent)?;staged.keep();Ok(filename)
    }
    fn stream_outbox_item(&self,path:&std::path::Path)->Result<(),String>{
        let sealed=read_limited(path,16*1024*1024+4096).map_err(|e|e.to_string())?;
        let mut intent:StreamIntent=self.with_client(|client|{let plain=Zeroizing::new(client.device_key().unseal(&sealed).map_err(|e|e.to_string())?);serde_json::from_slice(&plain).map_err(|e|e.to_string())})?;
        if intent.account!=self.account_key()? || intent.id!=intent.source.id{return Err("queued source belongs to another account or intent".into());}
        let filename=path.file_name().and_then(|name|name.to_str()).ok_or("invalid shared outbox name")?;
        if intent.edit.is_none(){
            let namespace=self.shared_file_namespace(&intent.record,&intent.name)?;
            let mut edit=commonty_accounts_keys::content::FileEdit::new(namespace,&intent.name,&[],intent.time)?;edit.id=intent.id;intent.edit=Some(edit);
            self.save_stream_intent(filename,&intent)?;
        }
        self.space_item_named(filename,&mut intent)?;
        let own=self.beside(filename).own;
        let namespace=intent.edit.as_ref().unwrap().namespace.clone();
        // its file is there no more: held, before anything is written
        let second=self.second_said(intent.time);
        let (mut lost,mut went)=(None,None);
        let complete=self.with_shared_client(namespace.clone(),true,|content,_,device|{
            content.set_second(&second);
            // an app's own is written beside what somebody did meanwhile, and asks nothing
            if own.is_none(){lost=placed::gone(content,intent.edit.as_ref().unwrap())?;}
            if lost.is_some(){return Ok(false);}
            content.set_recovery_work_budget(8<<20);
            if intent.progress.is_none(){
                let mut base=intent.edit.as_ref().unwrap().base;
                if let Some(own)=&own{
                    let edit=intent.edit.as_mut().unwrap();
                    (edit.name,base)=items::base_of(content,own,edit)?;intent.name=edit.name.clone();
                }
                let edit=intent.edit.as_ref().unwrap();
                let header=commonty_accounts_keys::content::FileEdit{namespace:edit.namespace.clone(),id:edit.id,name:edit.name.clone(),base,time:edit.time,bytes:vec![]};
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
                let name=content.finish_streaming_edit(&progress)?;content.commit()?;went=Some((content.mark(&name)?,name));Ok(true)
            })();
            // A failed final admission may mean staged pieces disappeared.
            // Keep the encrypted source and rebuild from it on a later turn.
            if result.is_ok() || (!progress.complete() && result.as_ref().err().is_none_or(|error|!error.contains("context changed"))){intent.progress=Some(progress);}else{intent.progress=None;intent.chain=[0;32];}
            self.save_stream_intent(filename,&intent)?;result
        })?;
        if let Some(lost)=lost{return self.space_lost(filename,lost);}
        if complete {
            if let Some((mark,name))=went{self.space_listed_with(&namespace.record,&namespace.thing,&name,(intent.source.bytes,intent.time),mark)?;self.names_follow(filename,&namespace.thing,&intent.name,&name)?;self.space_followed(filename,&namespace,&name,mark)?;self.across_sent(filename,&namespace.thing,&name)?;}
            commonty_storage::outbox::acknowledge(&self.dir.join("shared/outbox-data"),path).map_err(|e|e.to_string())?;
            self.beside_done(filename);
            self.space_item_told(own);
        }
        Ok(())
    }
    fn migrate_legacy_outbox(&self,path:&std::path::Path)->Result<(),String>{
        // Existing all-in-one JSON remains readable within an explicit safe
        // compatibility bound. New intents never store file bytes in JSON.
        let sealed=read_limited(path,16*1024*1024+4096).map_err(|e|e.to_string())?;
        let pending:PendingFile=self.with_client(|client|{let plain=Zeroizing::new(client.device_key().unseal(&sealed).map_err(|e|e.to_string())?);serde_json::from_slice(&plain).map_err(|e|e.to_string())})?;
        match &pending {
            PendingFile::Unresolved{account,record,name,bytes,time}=>{if *account!=self.account_key()?{return Err("queued file belongs to another account".into());}let namespace=self.shared_file_namespace(record,name)?;let header=commonty_accounts_keys::content::FileEdit::new(namespace,name,&[],*time)?;self.queue_shared_reader(record,name,&mut std::io::Cursor::new(bytes),Some(header),None)?;},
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
                    self.queue_shared_reader(&edit.namespace.record,&edit.name,&mut std::io::Cursor::new(&edit.bytes),Some(header),None)?;
                }
            },
        }
        std::fs::remove_file(path).map_err(|e|e.to_string())?;Ok(())
    }
    fn shared_outbox(&self) -> Result<(), String> {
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
                if !commonty_storage::outbox::discover_legacy(&self.dir.join("shared/outbox-data"),&dir).map_err(|e|e.to_string())?{return Ok(());}discovered.insert(self.dir.clone());
            }
        }
        // each waiting file once, in turn, so that a save is not left behind an
        // older one; after three failures the rest wait for the next pass
        // (away from the boxes each would fail slowly)
        let (mut tried, mut held) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        let behind = self.names_before()?;
        let mut failures = Vec::new();
        while tried.len() < 32 && failures.len() < 3 {
            let Some(path)=commonty_storage::outbox::next_intent(&self.dir.join("shared/outbox-data"),&dir).map_err(|e|e.to_string())? else { break };
            // one that waits for another gets its turn once that one is sent
            if self.is_refused(&path) || self.is_held(&path) || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| behind.contains(n)) {
                if !held.insert(path) { break; }
                continue;
            }
            if !tried.insert(path.clone()) { break; }
            let attempt=if path.extension().and_then(|extension|extension.to_str())==Some("stream"){self.stream_outbox_item(&path)}else{self.migrate_legacy_outbox(&path)};
            let Err(error) = attempt else { held.clear(); continue };
            // one that is refused holds up no other: Files shows it, with why
            match (self.refused_for_good(&path, &error), path.file_name().and_then(|n| n.to_str()), self.this_sitting()) {
                (Some((intent, why)), Some(kept), Some(s)) => {
                    s.memory(|g: &mut Going| g.refused.insert(kept.to_string(), why.clone()));
                    self.upload_refused(kept, &intent.record, &intent.name, intent.source.bytes, why);
                    self.space_item_told(self.beside(kept).own);
                }
                _ => failures.push(error),
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(format!("{} shared files remain safely queued: {}", failures.len(), failures.join("; "))) }
    }
}

/// Organisations are shown: someone added to a space opens its things on
/// their devices (the key ring, `commonty-accounts-keys`), and boxes do not
/// learn who (shared-content.md, Who reads and writes).
pub const ORGANISATIONS: bool = true;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_space_that_is_not_theirs_refuses_for_good() {
        use commonty_accounts_core::signin::SignInRefused::{NotSpeaker, Replayed};
        use commonty_accounts_worker::service::Failure;
        assert!(not_theirs(&Failure::Access("NotHolder".into()).message()));
        for f in [Failure::SignIn(Replayed), Failure::SignIn(NotSpeaker), Failure::Held, Failure::BadSignature] {
            assert!(!not_theirs(&f.message()), "{}", f.message());
        }
        assert!(!not_theirs("the users service cannot be reached"));
    }

    // a call lent the client before a lock, still at work after the unlock,
    // and one of this sitting's beside it
    #[test]
    fn an_older_call_writes_nothing_over_the_shared_keys_and_heads() {
        const FILES: [&str; 2] = ["keyring.sealed", "heads.json"];
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::device::tests::unlocked_device(tmp.path());
        let root = d.dir.join("shared");
        let write = |turn: &commonty_storage::folder::Turn, what: &[u8]| FILES.map(|f| write_in(turn, &root, f, what));
        let done = d.with_client_lent(|old| {
            let turn = old.turn();
            assert_eq!(write(&turn, b"first"), [Ok(()), Ok(())]);
            d.lock(commonty_app_core::lock::Why::Asked);
            d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
            d.with_client_lent(|new| {
                assert_eq!(write(&new.turn(), b"newer"), [Ok(()), Ok(())]);
                Ok(())
            })?;
            assert_eq!(write(&turn, b"older"), [Err("locked".into()), Err("locked".into())]);
            // the same bytes too: it says that it is over
            assert_eq!(write(&turn, b"newer"), [Err("locked".into()), Err("locked".into())]);
            Ok(())
        });
        assert_eq!(done, Ok(()));
        for f in FILES {
            assert_eq!(std::fs::read(root.join(f)).unwrap(), b"newer", "{f}");
        }
    }
}
