//! Files and private repository objects in an independently owned namespace.
//! Keys follow storage's key hierarchy (docs/design/storage.md, Key
//! hierarchy): the manifest is sealed under the epoch's space key, from the
//! MLS exporter; each new epoch seals the one before into the manifest's
//! chain; each file has a random key wrapped under the epoch key and each
//! chunk a random key, listed in the file's signed entry. A revoke
//! re-encrypts nothing. Names and logical content hashes appear only inside
//! the encrypted manifest. Untrusted boxes receive 2+1 erasure pieces and
//! encrypted manifest replicas.
use crate::{KeyRing, SetState};
use commonty_accounts::{transport::Transport, Speaker, Users};
use commonty_accounts_core::{access::{self, Where}, content::{Head, Operation}, log::Key};
use commonty_accounts_worker::content::{Namespace, Receipt};
use commonty_storage::{boxes::PieceStore, crypto, erasure};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc, io::{self, Read}};
use zeroize::Zeroizing;

const CHUNK: usize = 1024 * 1024;
const MANIFEST_MAX: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 100_000;
// what a small file takes in the list, its signature the most of it
const FILE_TAKES: usize = 4_600;
fn room(files: usize, bytes: usize) -> usize {
    let each = bytes.checked_div(files).unwrap_or(0).max(FILE_TAKES);
    (MANIFEST_MAX.saturating_sub(bytes) / each).min(MAX_FILES.saturating_sub(files))
}

#[derive(Clone)]
pub struct BoxStore {
    // A stable physical disk identity. Never place two pieces on one disk.
    pub disk: Key,
    /// Explicit owner-pinned physical failure domains, never Worker claims.
    pub home:Option<u64>,
    pub region:Option<u64>,
    pub store: Arc<dyn PieceStore>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct File {
    size: u64,
    time: u64,
    chunks: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Logical {
    salt: Key,
    files: BTreeMap<String, File>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Chunk {
    size: usize,
    sealed: usize,
    piece_len: usize,
    pieces: Vec<String>,
    disks: Vec<Key>,
    // crypto::key_commit of the key it is sealed under; chunks from before it
    // have none and are held to their name alone
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<Key>,
    // its own random key; chunks from before file keys have none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<Key>,
    // a chunk without its own key: the epoch whose space key sealed it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    epoch: Option<KeyId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    logical: Logical,
    chunks: BTreeMap<String, Chunk>,
    // the epoch chain, newest first: each link's key seals the key before
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chain: Vec<ChainLink>,
    // each file's signed entry; files from before file keys have none
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    entries: BTreeMap<String, FileEntry>,
    // a file that was renamed: what its author signed, under the name it had.
    // App 0.14 passes over it, and leaves it out when it changes the item
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    renamed: BTreeMap<String, Renamed>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Renamed {
    name: String,
    // none: a file from before entries, whose author nothing says
    entry: Option<FileEntry>,
}
/// Which space key: the key set's place, epoch and generation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct KeyId {
    place: String,
    epoch: u64,
    generation: u64,
}
impl KeyId {
    fn of(at: &Where, epoch: u64, generation: u64) -> Self {
        Self { place: hex::encode(commonty_accounts_worker::mls::place_bytes(at)), epoch, generation }
    }
    fn place(&self) -> Option<Where> {
        commonty_accounts_worker::mls::place_from(&hex::decode(&self.place).ok()?)
    }
    // the name the chain's rule (core content::reaches) walks by: a digest
    // of the key's identity, never of the key
    fn name(&self, namespace: &Namespace) -> Key {
        let mut b = b"commonty key id v1\0".to_vec();
        b.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
        b.extend(serde_json::to_vec(self).expect("key id serialization"));
        digest(&b)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChainLink {
    from: KeyId,
    to: KeyId,
    sealed: String,
}
/// A file's entry: its key wrapped under an epoch's space key, the key's
/// commitment, its chunk list sealed under its key, and who wrote it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileEntry {
    id: Key,
    purpose: String,
    epoch: KeyId,
    wrap: String,
    commit: Key,
    body: String,
    author: Author,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Author {
    account: Key,
    by: Key,
    at: u64,
    names: u64,
    access: u64,
    signature: String,
}
// what a file key opens: its chunks in order, each with its key and where it is
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyChunk {
    id: String,
    key: Key,
    chunk: Chunk,
}
pub const PURPOSE_ORIGINAL: &str = "original";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry { pub name: String, pub size: u64, pub time: u64 }

/// An open namespace. A fresh `open` syncs MLS and obtains a challenged head
/// from the ordering authority. Its signer is the caller's active way, never
/// a synthetic organisation root or the founder's personal storage key.
pub struct Content<'a> {
    users: &'a Users,
    account: Key,
    owner: Key,
    way: &'a dyn Speaker,
    namespace: Namespace,
    boxes: &'a [BoxStore],
    receipt: Option<Receipt>,
    manifest_bytes: u64,
    manifest: Manifest,
    // every space key this device reaches: the current one, the one the
    // manifest was sealed under, and all the chain gives from them
    keys: BTreeMap<KeyId, Zeroizing<Key>>,
    reader_keys: BTreeMap<KeyId, Zeroizing<Key>>,
    // the epoch new writes are sealed under, and its key
    current: KeyId,
    key: Zeroizing<Key>,
    // the epoch the loaded manifest is sealed under
    sealed_under: Option<KeyId>,
    // files written here and not committed yet: their entries are signed at commit
    pending: BTreeSet<String>,
    // the access changes read at open, for checking entries' authors
    changes: Vec<commonty_accounts_worker::orgs::Stored>,
    // authors already checked, and entries already opened
    checked: std::sync::Mutex<BTreeSet<Checked>>,
    head: Head,
    write: bool,
    bootstrap:bool,
    bootstrap_anchors:Vec<commonty_storage::recovery_certificate::Binding>,
    protection_witnesses:Vec<commonty_storage::recovery_certificate::ProtectionLatchReceipt>,
    recovery_checks: std::sync::Mutex<recovery::Checks>,
    recovery_work_budget: u64,
    recovery_scrub: bool,
    store_first: bool,
    /// how a second version is called (set_second)
    second: Option<String>,
    recovery_known:BTreeSet<String>,
    recovery_frontier:BTreeSet<String>,
    recovery_sources:BTreeMap<String,String>,
}

// an author checked: account, way, time, names and access positions, epoch
type Checked = (Key, Key, u64, u64, u64, KeyId);
fn err(e: impl std::fmt::Display) -> String { e.to_string() }
fn digest(bytes: &[u8]) -> Key { *blake3::hash(bytes).as_bytes() }
// where a deleted file of an item stands: under when, and the name it had. A
// file of the item like any other, so an app that does not know of it (0.14)
// shows it, and loses it no more than another
const TRASH: &str = ".commonty/trash/";
/// The name of the file or folder `name` in its item's Trash, deleted at `at`
pub fn trash_name(name: &str, at: u64) -> String { format!("{TRASH}{at}/{name}") }
/// When what stands under `name` was deleted, and the name it had; None: it
/// is not in Trash
pub fn trashed(name: &str) -> Option<(u64, &str)> {
    let (at, name) = name.strip_prefix(TRASH)?.split_once('/')?;
    Some((at.parse().ok()?, name))
}
fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4096 && !name.contains(['\\', '\0'])
        && name.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}
/// `plan.txt` as `plan (note).txt`: the note before the ending, in the name's
/// last part alone
pub fn with_note(name: &str, note: &str) -> String {
    let start = name.rfind('/').map_or(0, |i| i + 1);
    // a name that begins with its only dot has no ending
    let dot = name[start..].rfind('.').filter(|i| *i > 0).map_or(name.len(), |i| start + i);
    format!("{} ({note}){}", &name[..dot], &name[dot..])
}
fn derived(key: &Key, namespace: &Namespace, at: &Where, epoch: u64, generation: u64) -> Key {
    let mut context = b"commonty shared content data v1\0".to_vec();
    context.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
    context.extend(commonty_accounts_worker::mls::place_bytes(at));
    context.extend(epoch.to_be_bytes());
    context.extend(generation.to_be_bytes());
    *blake3::keyed_hash(key, &context).as_bytes()
}
fn labelled(label: &[u8], namespace: &Namespace) -> Vec<u8> {
    let mut b = label.to_vec();
    b.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
    b
}
// the epoch chain: `from`'s key seals `to`'s
fn chain_aad(namespace: &Namespace, from: &KeyId, to: &KeyId) -> Vec<u8> {
    let mut b = labelled(b"commonty epoch v1\0", namespace);
    b.extend(from.name(namespace));
    b.extend(to.name(namespace));
    b
}
// a file key wrapped under an epoch's key, bound to the file and its purpose
fn wrap_aad(namespace: &Namespace, epoch: &KeyId, id: &Key, purpose: &str) -> Vec<u8> {
    let mut b = labelled(b"commonty wrap v1\0", namespace);
    b.extend(epoch.name(namespace));
    b.extend(id);
    b.extend(purpose.as_bytes());
    b
}
// a file's chunk list, sealed under its key
fn body_aad(namespace: &Namespace, id: &Key) -> Vec<u8> {
    let mut b = labelled(b"commonty file v1\0", namespace);
    b.extend(id);
    b
}
// what an entry's author signs: the file as the manifest lists it, and its entry
fn entry_bytes(owner: &Key, namespace: &Namespace, name: &str, file: &File, entry: &FileEntry) -> Vec<u8> {
    let mut e = entry.clone();
    e.author.signature.clear();
    let mut b = b"commonty shared file entry v1\0".to_vec();
    b.extend_from_slice(owner);
    b.extend(serde_json::to_vec(&(namespace, name, file, &e)).expect("entry serialization"));
    b
}
fn key_hex(sealed: &str) -> Result<Vec<u8>, String> { hex::decode(sealed).map_err(err) }
fn to_key(plain: &[u8]) -> Result<Zeroizing<Key>, String> {
    Ok(Zeroizing::new(plain.try_into().map_err(|_| "a sealed key of the wrong length")?))
}
fn aad(namespace: &Namespace) -> Vec<u8> {
    let mut b = b"commonty shared manifest v1\0".to_vec();
    b.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
    b
}
fn prefix(namespace: &Namespace) -> String {
    format!("s/{}/{}/{}/", namespace.record, namespace.service, namespace.thing)
}

/// What opening a namespace needs before any box is asked: the ring synced,
/// the current key, and the reader key made from it, named at the Worker.
/// A creation witness can only name an internally generated unpredictable
/// namespace. Imported names cannot be presented as a new bootstrap.
pub struct Creation {namespace:Namespace,secret:Zeroizing<Key>,anchors:Vec<commonty_storage::recovery_certificate::Binding>}
impl Creation {
    fn thing(record:&str,service:&str,secret:&Key)->String {
        let mut bytes=b"commonty fresh shared namespace v1\0".to_vec();bytes.extend(record.as_bytes());bytes.push(0);bytes.extend(service.as_bytes());bytes.extend(secret);
        hex::encode(digest(&bytes))
    }
    pub fn new(record:&str,service:&str)->Result<Self,String>{
        let secret=Zeroizing::new(crypto::random_bytes::<32>().map_err(err)?);
        let namespace=Namespace{record:record.into(),service:service.into(),thing:Self::thing(record,service,&secret)};
        namespace.parsed().map_err(|e|e.message())?;Ok(Self{namespace,secret,anchors:vec![]})
    }
    pub fn bind_anchors(&mut self,boxes:&[BoxStore])->Result<(),String>{
        if !self.anchors.is_empty(){return Ok(());}
        let box_=boxes.iter().find(|b|b.home.is_some_and(|h|h!=0) && b.store.retention_capability().unwrap_or(false)).ok_or("new shared namespace awaits a pinned retention authority")?;
        self.anchors.push(commonty_storage::recovery_certificate::Binding{authority:box_.store.authority_key().map_err(err)?,
            place:u64::from_le_bytes(box_.disk[..8].try_into().unwrap()),home:box_.home.unwrap(),region:box_.region.unwrap_or(0)});Ok(())
    }
    pub fn namespace(&self)->Namespace{self.namespace.clone()}
    pub fn seal_local(&self,device:&dyn commonty_storage::keys::DeviceKey)->Result<Vec<u8>,String>{
        let plain=Zeroizing::new(serde_json::to_vec(&(self.namespace.clone(),*self.secret,self.anchors.clone())).map_err(err)?);
        commonty_storage::keys::seal_to(&device.seal_public(),&plain).map_err(err)
    }
    pub fn open_local(bytes:&[u8],device:&dyn commonty_storage::keys::DeviceKey)->Result<Self,String>{
        let plain=Zeroizing::new(device.unseal(bytes).map_err(err)?);
        let (namespace,secret,anchors):(Namespace,Key,Vec<commonty_storage::recovery_certificate::Binding>)=serde_json::from_slice(&plain).map_err(err)?;
        if namespace.thing!=Self::thing(&namespace.record,&namespace.service,&secret){return Err("invalid fresh shared namespace witness".into());}
        namespace.parsed().map_err(|e|e.message())?;Ok(Self{namespace,secret:Zeroizing::new(secret),anchors})
    }
}

pub struct Prepared {
    namespace: Namespace,
    chain: commonty_accounts_worker::orgs::Chain,
    write: bool,
    set: access::KeySet,
    id: (u64, u64),
    key: Zeroizing<Key>,
    reader: Zeroizing<Key>,
}
impl Prepared {
    /// The seed of the namespace's reader key: a box takes reads signed with
    /// it (FileDeviceKey::from_secret), from whoever holds the current key.
    pub fn reader(&self) -> &Zeroizing<Key> { &self.reader }
}

/// The reader key's seed for one content key: anyone holding that key makes
/// the same one, and nobody else can.
pub fn reader_seed(key: &Key, namespace: &Namespace, at: &Where, epoch: u64, generation: u64) -> Zeroizing<Key> {
    let mut context = b"commonty shared content reader v1\0".to_vec();
    context.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
    context.extend(commonty_accounts_worker::mls::place_bytes(at));
    context.extend(epoch.to_be_bytes());
    context.extend(generation.to_be_bytes());
    Zeroizing::new(*blake3::keyed_hash(key, &context).as_bytes())
}
pub fn reader_public(seed: &Key) -> Key {
    use commonty_storage::keys::{FileDeviceKey, KeySigner};
    FileDeviceKey::from_secret(*seed).public()
}

/// The reader key's seed this ring makes for a namespace under `access`
/// (the record as read), asking nobody: what a device follows the space's
/// changes with (docs/design/feed.md). A box refuses it until a writer has
/// named it, as `Content::prepare` would.
pub fn current_reader(ring: &KeyRing, access: &access::Access, namespace: &Namespace) -> Result<Zeroizing<Key>, String> {
    let (record, service, thing) = namespace.parsed().map_err(|e| e.message())?;
    let set = access::keyset_of(access, service, &thing);
    let (id, raw) = ring.newest(&record, &set.at, set.epoch).ok_or("no current shared key")?;
    let raw = Zeroizing::new(raw);
    Ok(reader_seed(&raw, namespace, &set.at, id.0, id.1))
}
struct ReaderKey(commonty_storage::keys::FileDeviceKey);
impl Speaker for ReaderKey {
    fn public(&self) -> Key { commonty_storage::keys::KeySigner::public(&self.0) }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { commonty_storage::keys::KeySigner::sign(&self.0, bytes) }
}

impl<'a> Content<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn open(users: &'a Users, transport: &dyn Transport, account: Key, way: &'a dyn Speaker,
        ring: &mut KeyRing, namespace: Namespace, boxes: &'a [BoxStore]) -> Result<Self, String> {
        let prepared = Self::prepare(users, transport, account, way, ring, namespace)?;
        Self::open_prepared(users, account, way, ring, prepared, boxes)
    }

    /// Sync the keys and name this namespace's reader key at the Worker if it
    /// is not the current one yet. A device behind the reader the Worker
    /// holds stops: it never names an older key.
    pub fn prepare(users: &Users, transport: &dyn Transport, account: Key, way: &dyn Speaker,
        ring: &mut KeyRing, namespace: Namespace) -> Result<Prepared, String> {
        let (record, service, thing) = namespace.parsed().map_err(|e| e.message())?;
        let synced = ring.sync(users, transport, &record)?;
        let chain = users.access_read(&record, &account, way)?;
        let write = access::allows(&chain.access, &account, &Where::Thing(service, thing), access::Rung::Write);
        let set = access::keyset_of(&chain.access, service, &thing);
        if !synced.sets.iter().any(|(at, state)| access::same_where(at, &set.at)
            && matches!(state, SetState::Ready(epoch) if *epoch == set.epoch)) {
            return Err("the shared encryption keys are still synchronising".into());
        }
        let mut tries = 0;
        let (id, raw, reader) = loop {
            let (id, raw) = ring.newest(&record, &set.at, set.epoch).ok_or("no current shared key")?;
            let raw = Zeroizing::new(raw);
            let reader = reader_seed(&raw, &namespace, &set.at, id.0, id.1);
            let public = reader_public(&reader);
            let gate = users.content_gate(&namespace)?;
            if gate.reader() == Some(public) { break (id, raw, reader); }
            if gate.reader.is_some() && gate.generation > id.1 { return Err("the shared encryption keys are still synchronising".into()); }
            // only writers name the reader key; a reader waits for one
            if !write { return Err("this shared item opens once someone who can change it has opened it since its keys changed".into()); }
            let signer = ReaderKey(commonty_storage::keys::FileDeviceKey::from_secret(*reader));
            let members = ring.members(&record, &set.at).ok_or("the shared encryption keys are still synchronising")?;
            match users.content_reader(&namespace, &account, way, &commonty_accounts_worker::mls::place_bytes(&set.at), id.0, id.1, &members, &signer) {
                Ok(()) => break (id, raw, reader),
                // a way in the group is gone and this key is the one it holds:
                // sync, which commits its removal and starts the next key
                Err(_) if tries == 0 => { tries += 1; ring.sync(users, transport, &record)?; }
                Err(e) => return Err(e),
            }
        };
        let key = Zeroizing::new(derived(&raw, &namespace, &set.at, id.0, id.1));
        Ok(Prepared { namespace, chain, write, set, id, key, reader })
    }

    pub fn open_prepared(users: &'a Users, account: Key, way: &'a dyn Speaker, ring: &mut KeyRing,
        prepared: Prepared, boxes: &'a [BoxStore]) -> Result<Self, String> {
        let Prepared { namespace, chain, write, set, id, key, reader } = prepared;
        let (record, _, _) = namespace.parsed().map_err(|e| e.message())?;
        let receipt = users.content_read(&namespace, &account, way)?;
        let head = Head { sequence: receipt.as_ref().map_or(0, |r| r.request.version.sequence.saturating_add(1)),
            ciphertext: [0; 32], blob_root: [0;32], blob_bytes: 0, blob_count: 0, logical: [0; 32], protected: [0; 32], keyset: set.at, epoch: id.0, generation: id.1,
            names: users.records().len() as u64, access: chain.changes.len() as u64, deleted: false };
        let current = KeyId::of(&set.at, id.0, id.1);
        let mut keys = BTreeMap::new();
        keys.insert(current.clone(), Zeroizing::new(*key));
        let (manifest, sealed_under, manifest_bytes) = if let Some(r) = &receipt {
            let h = r.request.version.parsed().map_err(|e| e.message())?;
            if h.deleted { return Err("this shared item was deleted".into()); }
            // anti-rollback: never seal under an epoch older than the head's
            if !commonty_accounts_core::content::monotone(&h, &Head { sequence: h.sequence, names: h.names, access: h.access, ..head }) {
                return Err("the shared keys here are older than the item's: synchronise first".into());
            }
            let under = KeyId::of(&h.keyset, h.epoch, h.generation);
            let old = match ring.key_at(&record, &h.keyset, (h.epoch, h.generation)) {
                Some(raw) => Zeroizing::new(derived(&raw, &namespace, &h.keyset, h.epoch, h.generation)),
                None if under == current => Zeroizing::new(*key),
                None => return Err("the keys for this shared item are still synchronising".into()),
            };
            let name = format!("{}manifests/{}", prefix(&namespace), hex::encode(h.ciphertext));
            let bytes = boxes.iter().find_map(|b| b.store.get_range(&name,0,(MANIFEST_MAX+41) as u64).ok().filter(|x| x.len() <= MANIFEST_MAX + 40 && digest(x) == h.ciphertext))
                .ok_or("the encrypted shared manifest is unavailable")?;
            let plain = Zeroizing::new(crypto::open(&old, &aad(&namespace), &bytes).map_err(err)?);
            let mut manifest: Manifest = serde_json::from_slice(&plain).map_err(err)?;
            keys.insert(under.clone(), old);
            walk_chain(&namespace, &manifest.chain, &under, &mut keys)?;
            // chunks sealed before file keys, under the space key of the head
            // that carried them: named so, they keep opening after the epoch moves
            for c in manifest.chunks.values_mut() {
                if c.key.is_none() && c.epoch.is_none() { c.epoch = Some(under.clone()); }
            }
            if digest(&serde_json::to_vec(&manifest.logical).map_err(err)?) != h.logical { return Err("the shared manifest commitment does not match".into()); }
            if protected(&namespace, &manifest.logical)? != h.protected { return Err("the protected shared settings commitment does not match".into()); }
            validate(&manifest)?;
            let root = inventory(&namespace, &manifest, h.ciphertext, bytes.len() as u64)?.root();
            if root != r.request.version.blobs() { return Err("the shared blob admission does not match its manifest".into()); }
            (manifest, Some(under), bytes.len() as u64)
        } else {
            (Manifest { logical: Logical { salt: crypto::random_bytes().map_err(err)?, files: BTreeMap::new() }, chunks: BTreeMap::new(),
                chain: Vec::new(), entries: BTreeMap::new(), renamed: BTreeMap::new() }, None, 0)
        };
        let mut reader_keys=BTreeMap::new();
        reader_keys.insert(current.clone(),reader);
        for id in keys.keys(){
            let at=id.place().ok_or("invalid retained shared keyset")?;
            if let Some(raw)=ring.key_at(&record,&at,(id.epoch,id.generation)){
                reader_keys.insert(id.clone(),reader_seed(&raw,&namespace,&at,id.epoch,id.generation));
            }
        }
        Ok(Self { users, account, owner: chain.create.whose, way, namespace, boxes, receipt, manifest_bytes, manifest, keys, reader_keys, current, key,
            sealed_under, pending: BTreeSet::new(), changes: chain.changes, checked: Default::default(), head, write,bootstrap:false,bootstrap_anchors:vec![],protection_witnesses:vec![],recovery_checks:Default::default(),recovery_work_budget:64*1024*1024,recovery_scrub:false,store_first:false,second:None,recovery_known:Default::default(),recovery_frontier:Default::default(),recovery_sources:Default::default() })
    }

    pub fn authorize_creation(&mut self,creation:&Creation)->Result<(),String>{
        if creation.namespace!=self.namespace{return Err("creation witness belongs to another namespace".into());}
        if creation.anchors.is_empty(){return Err("creation witness has no durable bootstrap authority".into());}
        self.bootstrap_anchors=creation.anchors.clone();self.bootstrap=true;Ok(())
    }
    /// The app's: a write is stored as best it can be and protected after
    /// (maintain_recovery), never refused for want of protection
    pub fn set_store_first(&mut self){self.store_first=true;}
    /// What stands in the name of a file saved over one that somebody else
    /// changed meanwhile: "Ann's version, 26 Dec 16.20". Without it the name
    /// is the edit's number
    pub fn set_second(&mut self, note: &str) { self.second = Some(note.into()); }
    // The name such a file is kept under: the one it has already, by `same`,
    // as when the answer to its first commit was lost; else one that is free
    fn second_name(&self, name: &str, id: &Key, same: impl Fn(&str) -> bool) -> String {
        let numbered = format!("{name}.conflict-{}", hex::encode(id));
        let Some(note) = self.second.as_ref().filter(|_| !same(&numbered)) else { return numbered };
        let mut n = 1u64;
        loop {
            let at = if n == 1 { with_note(name, note) } else { with_note(name, &format!("{note}, {n}")) };
            if same(&at) || !self.manifest.logical.files.contains_key(&at) { return at; }
            n += 1;
        }
    }
    pub fn recovery_protected(&self)->bool{commonty_storage::protection::ON && self.recovery_protected_somewhere()}
    fn recovery_protected_somewhere(&self)->bool{!self.bootstrap || self.boxes.iter().any(|b|b.store.retention_protected(&prefix(&self.namespace)).unwrap_or(false))}

    /// Who wrote a file: its signed entry's account, once checked against
    /// the access record (Write at the entry's ordered position). None for a
    /// file from before entries, whose author nothing says. Another name does
    /// not make it another's: what its author signed goes with it.
    pub fn author(&self, name: &str) -> Result<Option<Key>, String> {
        Ok(self.signed(name)?.map(|(account, _)| account))
    }
    /// The same, with the length of the access record it was judged at: what
    /// the author might do then is read from the record up to there.
    pub fn signed(&self, name: &str) -> Result<Option<(Key, u64)>, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        let (name, entry) = match self.manifest.renamed.get(name) {
            Some(r) => (r.name.as_str(), r.entry.as_ref()),
            None => (name, self.manifest.entries.get(name)),
        };
        let Some(entry) = entry else { return Ok(None) };
        self.check_author(name, file, entry)?;
        Ok(Some((entry.author.account, entry.author.access)))
    }
    /// About how many more small files its list has room for
    pub fn room(&self) -> Result<usize, String> {
        Ok(room(self.manifest.logical.files.len(), serde_json::to_vec(&self.manifest).map_err(err)?.len()))
    }
    /// The item's files, without what is in its Trash
    pub fn entries(&self) -> Vec<Entry> {
        self.every_entry().into_iter().filter(|e| trashed(&e.name).is_none()).collect()
    }
    /// With what is in its Trash too, under the names it has there (`trashed`)
    pub fn every_entry(&self) -> Vec<Entry> {
        self.manifest.logical.files.iter().map(|(name, f)| Entry { name: name.clone(), size: f.size, time: f.time }).collect()
    }
    /// Names a file's bytes as they are now: another content, another
    /// version. For a reader that keeps what it has read
    pub fn version(&self, name: &str) -> Option<String> {
        let f = self.manifest.logical.files.get(name)?;
        Some(blake3::hash(&serde_json::to_vec(&(f.size, f.time, &f.chunks)).ok()?).to_hex().to_string())
    }
    pub fn admission(&self, path: &str) -> Result<commonty_accounts_worker::content::Admission, String> {
        let receipt = self.receipt.as_ref().ok_or("this shared content is not admitted yet")?;
        let ciphertext = receipt.request.version.parsed().map_err(|e| e.message())?.ciphertext;
        let tree = inventory(&self.namespace, &self.manifest, ciphertext, self.manifest_bytes)?;
        if tree.root() != receipt.request.version.blobs() { return Err("pending content does not match its admitted head".into()); }
        Ok(commonty_accounts_worker::content::Admission { receipt: receipt.clone(), proof: tree.proof(path)? })
    }
    /// Whether the manifest is still sealed under an older epoch than the
    /// current one. Moving it on re-seals the manifest alone, with a link of
    /// the epoch chain; no chunk is touched (storage.md, Key hierarchy).
    pub fn needs_reseal(&self) -> bool { self.sealed_under.as_ref().is_some_and(|u| *u != self.current) }
    pub fn namespace(&self) -> &Namespace { &self.namespace }
    /// The boxes this namespace was opened with (its reader key's stores).
    pub fn boxes(&self) -> &[BoxStore] { self.boxes }
    pub fn owner(&self) -> Key { self.owner }
    pub fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        let capacity = usize::try_from(file.size).map_err(err)?;
        let mut data = Vec::new();
        data.try_reserve(capacity).map_err(err)?;
        for (id, key, chunk) in self.file_chunks(name)? { data.extend_from_slice(&self.read_with(&id, &key, &chunk)?); }
        if data.len() != capacity { return Err("the shared file length does not match".into()); }
        Ok(data)
    }
    /// A file's key, for a link (after `#`): it opens this file alone.
    pub fn file_key(&self, name: &str) -> Result<Zeroizing<Key>, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        let entry = self.manifest.entries.get(name).ok_or("this file was stored before file keys; it has no key of its own")?;
        self.check_author(name, file, entry)?;
        self.unwrap_entry(entry)
    }
    // the key a space key id names, as this device reaches it
    fn space_key(&self, id: &KeyId) -> Result<&Zeroizing<Key>, String> {
        self.keys.get(id).ok_or_else(|| "the keys for this shared item are still synchronising".into())
    }
    fn unwrap_entry(&self, entry: &FileEntry) -> Result<Zeroizing<Key>, String> {
        let epoch = self.space_key(&entry.epoch)?;
        let key = to_key(&Zeroizing::new(crypto::open(epoch, &wrap_aad(&self.namespace, &entry.epoch, &entry.id, &entry.purpose), &key_hex(&entry.wrap)?)
            .map_err(|_| "a shared file key does not open")?))?;
        if crypto::key_commit(&key) != entry.commit { return Err("the shared file key commitment does not match".into()); }
        Ok(key)
    }
    // An entry's author: its signature, and Write at the positions it names
    // (core::content, checked as the Worker checks a head's). Checked once per
    // author and epoch.
    fn check_author(&self, name: &str, file: &File, entry: &FileEntry) -> Result<(), String> {
        let bytes = entry_bytes(&self.users.owner(), &self.namespace, name, file, entry);
        let a = &entry.author;
        let seen = (a.account, a.by, a.at, a.names, a.access, entry.epoch.clone());
        if self.checked.lock().unwrap_or_else(|e| e.into_inner()).contains(&seen) {
            return commonty_accounts_worker::content::entry_signature(&a.by, &bytes, &a.signature)
                .map_err(|_| "a shared file's signature does not verify".to_string());
        }
        let at = entry.epoch.place().ok_or("a shared file entry names an unknown key set")?;
        let head = Head { sequence: 0, ciphertext: [0; 32], blob_root: [0; 32], blob_bytes: 0, blob_count: 0, logical: [0; 32], protected: [0; 32],
            keyset: at, epoch: entry.epoch.epoch, generation: entry.epoch.generation, names: entry.author.names, access: entry.author.access, deleted: false };
        let names_key = self.users.pinned_names_key()?;
        commonty_accounts_worker::content::entry_policy(&self.users.owner(), &names_key, self.users.admins(), &self.users.records(), &self.changes,
            &self.namespace, &a.account, &a.by, a.at, &head, &bytes, &a.signature)
            .map_err(|e| format!("a shared file was not written by someone who could: {}", e.message()))?;
        self.checked.lock().unwrap_or_else(|e| e.into_inner()).insert(seen);
        Ok(())
    }
    // A file's chunks in order with their keys. A file with an entry: its
    // author checked, its key unwrapped and checked against the commitment,
    // its chunk list opened and held to the manifest's (nothing dropped,
    // added or reordered). A file from before: each chunk's own key or its
    // epoch's space key.
    fn file_chunks(&self, name: &str) -> Result<Vec<(Key, Zeroizing<Key>, Chunk)>, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        if let Some(entry) = self.manifest.entries.get(name) {
            self.check_author(name, file, entry)?;
            let key = self.unwrap_entry(entry)?;
            let body = Zeroizing::new(crypto::open(&key, &body_aad(&self.namespace, &entry.id), &key_hex(&entry.body)?)
                .map_err(|_| "a shared file's chunk list does not open")?);
            let body: Vec<BodyChunk> = serde_json::from_slice(&body).map_err(err)?;
            return body_chunks(body, file);
        }
        file.chunks.iter().map(|id| {
            let c = self.manifest.chunks.get(id).ok_or("a shared chunk is missing from the manifest")?;
            let key = match (&c.key, &c.epoch) {
                (Some(k), _) => Zeroizing::new(*k),
                (None, Some(e)) => self.space_key(e)?.clone(),
                (None, None) => return Err("a shared chunk names no key".into()),
            };
            Ok((hex::decode(id).map_err(err)?.try_into().map_err(|_| "bad shared chunk id")?, key, c.clone()))
        }).collect()
    }
    fn read_with(&self, id: &Key, key: &Key, c: &Chunk) -> Result<Zeroizing<Vec<u8>>, String> {
        read_chunk(self.boxes, &prefix(&self.namespace), &self.manifest.logical.salt, id, key, c)
    }
    /// One file, to read by range once the namespace is closed: its chunks
    /// and their keys, and the boxes that hold them. A large file (a film)
    /// plays from it without the namespace opened for every read.
    pub fn range_file(&self, name: &str) -> Result<SharedFile, String> {
        let size = self.manifest.logical.files.get(name).ok_or("no such shared file")?.size;
        let mut at = 0u64;
        let chunks = self.file_chunks(name)?.into_iter().map(|(id, key, c)| {
            let start = at;
            at += c.size as u64;
            (id, key, c, start)
        }).collect();
        if at != size { return Err("the shared file length does not match".into()); }
        let reader = self.reader_keys.get(&self.current).ok_or("this shared item has no reader key yet")?.clone();
        Ok(SharedFile { chunks, size, reader, boxes: self.boxes.to_vec(), prefix: prefix(&self.namespace), salt: self.manifest.logical.salt, cache:Default::default() })
    }
    // a chunk sealed under a random key of its own
    fn write_chunk(&self, id: &Key, plain: &[u8]) -> Result<Chunk, String> {
        let stores = self.distinct_boxes()?;
        let key = Zeroizing::new(crypto::random_bytes::<32>().map_err(err)?);
        let sealed = crypto::seal_chunk(&key, id, plain).map_err(err)?;
        let (piece_len, pieces) = erasure::split(&sealed, 2, 1).map_err(err)?;
        let mut hashes = Vec::new();
        let mut disks = Vec::new();
        // the boxes side by side, each one's pieces one after another: a piece
        // sets its room aside from what the box holds then
        type Line<'b> = Vec<(&'b BoxStore, String, &'b Vec<u8>)>;
        let mut lines: Vec<(Key, Line<'_>)> = Vec::new();
        for (p, b) in pieces.iter().zip(stores) {
            let hash = hex::encode(digest(p));
            let name=format!("{}pieces/{hash}",prefix(&self.namespace));
            match lines.iter_mut().find(|(disk, _)| *disk == b.disk) {
                Some((_, line)) => line.push((b, name, p)),
                None => lines.push((b.disk, vec![(b, name, p)])),
            }
            hashes.push(hash);
            disks.push(b.disk);
        }
        let send = |line: &Line<'_>| line.iter().filter(|(b, name, p)| {
            commonty_storage::recovery::reserve_write(b.store.as_ref(),name,p).is_ok() && b.store.put(name,p).is_ok()
        }).count();
        let way = commonty_storage::boxes::carried();
        let saved: usize = std::thread::scope(|sc| {
            let (way, send) = (&way, &send);
            let others: Vec<_> = lines.iter().skip(1).map(|(_, line)| sc.spawn(move || commonty_storage::boxes::carry_on(way, || send(line)))).collect();
            let first = lines.first().map_or(0, |(_, line)| send(line));
            first + others.into_iter().map(|t| t.join().unwrap_or(0)).sum::<usize>()
        });
        if saved < 2 { return Err("not enough independent boxes accepted the shared data".into()); }
        Ok(Chunk { size: plain.len(), sealed: sealed.len(), piece_len, pieces: hashes, disks, commit: Some(crypto::key_commit(&key)), key: Some(*key), epoch: None })
    }
    fn distinct_boxes(&self) -> Result<Vec<&BoxStore>, String> {
        let mut disks=BTreeSet::new();let mut homes=BTreeSet::new();
        let distinct:Vec<_>=self.boxes.iter().filter(|b|disks.insert(b.disk)).collect();
        if distinct.is_empty(){return Err("shared content needs a reachable storage disk".into());}
        // off: three homes when there are, as pieces of a member's own files
        if !commonty_storage::protection::ON {
            let apart:Vec<_>=distinct.iter().copied().filter(|b|b.home.is_some_and(|h|h!=0 && homes.insert(h))).take(3).collect();
            return Ok(if apart.len()==3{apart}else{distinct.into_iter().cycle().take(3).collect()});
        }
        let protected=self.recovery_protected();
        let independent:Vec<_>=distinct.iter().copied().filter(|b|b.home.is_some_and(|h|h!=0 && homes.insert(h)) && b.store.retention_capability().unwrap_or(false)).take(3).collect();
        if independent.len()==3{return Ok(independent);}
        if protected && !self.store_first{return Err("protected shared writes await capacity in three independent homes".into());}
        Ok(distinct.into_iter().cycle().take(3).collect())
    }
    // A file's signed entry under the current epoch: a fresh file key
    // wrapped under the space key, its chunk list sealed under it.
    fn make_entry(&self, name: &str, at: u64) -> Result<FileEntry, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        let id: Key = crypto::random_bytes().map_err(err)?;
        let key = Zeroizing::new(crypto::random_bytes::<32>().map_err(err)?);
        let body: Vec<BodyChunk> = file.chunks.iter().map(|c| {
            let chunk = self.manifest.chunks.get(c).ok_or("a shared chunk is missing from the manifest")?.clone();
            // never a space key in a file's body: a link holder would get it
            let k = chunk.key.ok_or("a file key covers only chunks with keys of their own")?;
            Ok(BodyChunk { id: c.clone(), key: k, chunk })
        }).collect::<Result<_, String>>()?;
        let body = Zeroizing::new(serde_json::to_vec(&body).map_err(err)?);
        let mut entry = FileEntry { id, purpose: PURPOSE_ORIGINAL.into(), epoch: self.current.clone(),
            wrap: hex::encode(crypto::seal(&self.key, &wrap_aad(&self.namespace, &self.current, &id, PURPOSE_ORIGINAL), &*key).map_err(err)?),
            commit: crypto::key_commit(&key),
            body: hex::encode(crypto::seal(&key, &body_aad(&self.namespace, &id), &body).map_err(err)?),
            author: Author { account: self.account, by: self.way.public(), at, names: self.head.names, access: self.head.access, signature: String::new() } };
        entry.author.signature = hex::encode(self.way.sign(&entry_bytes(&self.users.owner(), &self.namespace, name, file, &entry)));
        Ok(entry)
    }
    // Optional, per space: every chunk sealed anew under a fresh key of its
    // own, and every file's entry made again. Never needed for a revoke.
    fn reencrypt_chunks(&mut self) -> Result<(), String> {
        let mut chunks = BTreeMap::new();
        for name in self.manifest.logical.files.keys() {
            for (id, key, c) in self.file_chunks(name)? {
                let text = hex::encode(id);
                if chunks.contains_key(&text) { continue; }
                let plain = self.read_with(&id, &key, &c)?;
                chunks.insert(text, self.write_chunk(&id, &plain)?);
            }
        }
        self.manifest.chunks = chunks;
        self.pending = self.manifest.logical.files.keys().cloned().collect();
        Ok(())
    }
    pub fn put(&mut self, name: &str, data: &[u8], time: u64) -> Result<(), String> {
        self.put_reader(name, &mut io::Cursor::new(data), time)
    }
    /// Consume bounded chunks. A failed reader leaves the old file entry
    /// intact; partially stored ciphertext is unreferenced and reclaimable.
    pub fn put_reader(&mut self, name: &str, input: &mut dyn Read, time: u64) -> Result<(), String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        if !valid_name(name) { return Err("invalid shared filename".into()); }
        if !self.manifest.logical.files.contains_key(name) && self.manifest.logical.files.len() >= MAX_FILES { return Err("this shared item contains too many files".into()); }
        self.fill(name, File { size: 0, time, chunks: Vec::new() }, input)
    }
    /// Puts more after what the file `name` has, so that a long one is stored
    /// in steps, each committed. `at` is how long it is now, which must be
    /// whole MiB: another device that went on with it meanwhile is not mixed in.
    pub fn append_reader(&mut self, name: &str, at: u64, input: &mut dyn Read, time: u64) -> Result<(), String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?.clone();
        if file.size != at || at % CHUNK as u64 != 0 { return Err("this shared file is not as long as that".into()); }
        self.fill(name, File { time, ..file }, input)
    }
    // `file` with what `input` has after what it has
    fn fill(&mut self, name: &str, file: File, input: &mut dyn Read) -> Result<(), String> {
        let File { mut size, time, chunks: mut ids } = file;
        let mut chunk = Zeroizing::new(vec![0; CHUNK]);
        loop {
            let mut used = 0;
            while used < CHUNK {
                match input.read(&mut chunk[used..]) {
                    Ok(0) => break,
                    Ok(n) => used += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.to_string()),
                }
            }
            if used == 0 { break; }
            let plain = &chunk[..used];
            let id = crypto::chunk_id(&self.manifest.logical.salt, plain);
            let text = hex::encode(id);
            // dedup inside this namespace only, by the salted fingerprint; a
            // chunk from before chunk keys is stored again with a key of its own
            if self.manifest.chunks.get(&text).is_none_or(|c| c.key.is_none()) { self.manifest.chunks.insert(text.clone(), self.write_chunk(&id, plain)?); }
            ids.push(text);
            size = size.checked_add(used as u64).ok_or("shared file too large")?;
            if used < CHUNK { break; }
        }
        self.manifest.logical.files.insert(name.into(), File { size, time, chunks: ids });
        self.manifest.entries.remove(name);
        self.manifest.renamed.remove(name);
        self.pending.insert(name.into());
        Ok(())
    }
    pub fn reader(&self, name: &str) -> Result<impl Read + '_, String> {
        Ok(ContentReader { content: self, chunks: self.file_chunks(name)?.into(), chunk: Zeroizing::new(Vec::new()), at: 0 })
    }
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        self.manifest.logical.files.remove(name).ok_or("no such shared file")?;
        self.manifest.entries.remove(name);
        self.manifest.renamed.remove(name);
        self.pending.remove(name);
        Ok(())
    }
    /// The same file under another name: its bytes, size and time stay, and no
    /// chunk is written. Whoever renames it signs its entry, which holds its name
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        if !valid_name(to) { return Err("invalid shared filename".into()); }
        if self.manifest.logical.files.contains_key(to) { return Err("a shared file has this name".into()); }
        let file = self.manifest.logical.files.remove(from).ok_or("no such shared file")?;
        self.manifest.logical.files.insert(to.into(), file);
        let entry = self.manifest.entries.remove(from);
        let first = self.manifest.renamed.remove(from);
        // written here just now: signed once, under its new name
        if self.pending.remove(from) && first.is_none() {
            self.pending.insert(to.into());
            return Ok(());
        }
        match first.unwrap_or_else(|| Renamed { name: from.into(), entry }) {
            // its author's own again
            Renamed { name, entry: Some(entry) } if name == to => { self.manifest.entries.insert(name, entry); }
            r => { self.manifest.renamed.insert(to.into(), r); self.pending.insert(to.into()); }
        }
        Ok(())
    }
    /// Commit all pending file/ref edits atomically. For a CAS conflict, reopen
    /// and retain the local edit as a conflict; never overwrite a newer head.
    pub fn commit(&mut self) -> Result<Receipt, String> { self.finish(Operation::Edit) }
    pub fn delete(&mut self) -> Result<Receipt, String> {
        self.head.deleted = true;
        let result = self.finish(Operation::Delete);
        if result.is_err() { self.head.deleted = false; }
        result
    }
    /// Moves the manifest to the current epoch: sealed anew under its key,
    /// the key before sealed into the chain. No chunk is read or written.
    pub fn reseal(&mut self) -> Result<Receipt, String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        self.finish(Operation::Reseal)
    }
    /// Optional, for a space that wants it: every chunk sealed again under a
    /// fresh key, in the background. A revoke never needs it.
    pub fn reencrypt(&mut self) -> Result<Receipt, String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        self.reencrypt_chunks()?;
        self.finish(Operation::Reseal)
    }
    fn finish(&mut self, operation: Operation) -> Result<Receipt, String> {
        if self.receipt.as_ref().is_some_and(|r| r.request.version.sequence == u64::MAX) { return Err("content sequence exhausted".into()); }
        if !self.write { return Err("you may only read this shared item".into()); }
        if !commonty_accounts_core::content::may_seal(self.current.epoch, self.current.generation, self.head.epoch, self.head.generation) {
            return Err("only the current shared key seals".into());
        }
        let live: BTreeSet<_> = self.manifest.logical.files.values().flat_map(|f| f.chunks.iter().cloned()).collect();
        self.manifest.chunks.retain(|id, _| live.contains(id));
        let files = &self.manifest.logical.files;
        self.manifest.entries.retain(|name, _| files.contains_key(name));
        self.manifest.renamed.retain(|name, _| files.contains_key(name));
        let before = (self.manifest.entries.clone(), self.manifest.chain.clone());
        let result = self.seal_and_commit(operation);
        if result.is_err() { (self.manifest.entries, self.manifest.chain) = before; }
        result
    }
    fn seal_and_commit(&mut self, operation: Operation) -> Result<Receipt, String> {
        let pending: Vec<String> = self.pending.iter().filter(|n| self.manifest.logical.files.contains_key(*n)).cloned().collect();
        if !pending.is_empty() {
            let at = self.users.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
            for name in pending {
                let entry = self.make_entry(&name, at)?;
                self.manifest.entries.insert(name, entry);
            }
        }
        // the epoch chain: the key the manifest was sealed under, sealed
        // under the current one, so whoever holds the current key reads all
        if let Some(under) = self.sealed_under.clone().filter(|u| *u != self.current) {
            let old = self.space_key(&under)?.clone();
            let sealed = crypto::seal(&self.key, &chain_aad(&self.namespace, &self.current, &under), &*old).map_err(err)?;
            self.manifest.chain.insert(0, ChainLink { from: self.current.clone(), to: under, sealed: hex::encode(sealed) });
        }
        let plain = Zeroizing::new(serde_json::to_vec(&self.manifest).map_err(err)?);
        if plain.len() > MANIFEST_MAX { return Err("this shared manifest is full".into()); }
        let sealed = crypto::seal(&self.key, &aad(&self.namespace), &plain).map_err(err)?;
        self.head.ciphertext = digest(&sealed);
        self.head.logical = digest(&serde_json::to_vec(&self.manifest.logical).map_err(err)?);
        self.head.protected = protected(&self.namespace, &self.manifest.logical)?;
        let blobs = inventory(&self.namespace, &self.manifest, self.head.ciphertext, sealed.len() as u64)?.root();
        self.head.blob_root = hex::decode(&blobs.hash).map_err(err)?.try_into().map_err(|_| "invalid admission root")?;
        self.head.blob_bytes = blobs.bytes;
        self.head.blob_count = blobs.count;
        let name = format!("{}manifests/{}", prefix(&self.namespace), hex::encode(self.head.ciphertext));
        let accepted = self.distinct_boxes()?.iter().filter(|b| b.store.put(&name, &sealed).is_ok()).count();
        if accepted < 2 { return Err("not enough boxes accepted the encrypted shared manifest".into()); }
        let admitted = match self.commit_recovery_manifest(&sealed) {
            Ok(()) => true,
            // stored, and admitted later (maintain_recovery); until then the
            // older manifests stay
            Err(e) if self.store_first => { eprintln!("shared protection pending: {e}"); false }
            Err(e) => return Err(e),
        };
        let previous = self.receipt.as_ref().map(|r| r.request.version.parsed().map(|h| h.ciphertext).map_err(|e| e.message())).transpose()?.unwrap_or([0; 32]);
        let receipt = self.users.content_commit(&self.namespace, &self.account, self.way, &previous, &self.head, operation)?;
        self.receipt = Some(receipt.clone());
        if admitted { self.retire_legacy_manifests(&name); }
        self.manifest_bytes = sealed.len() as u64;
        self.head.sequence = self.head.sequence.saturating_add(1);
        self.sealed_under = Some(self.current.clone());
        self.pending.clear();
        Ok(receipt)
    }
}
fn read_chunk(boxes: &[BoxStore], prefix: &str, salt: &Key, id: &Key, key: &Key, c: &Chunk) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut budget=u64::MAX;let mut requests=0;
    read_chunk_budgeted(boxes,prefix,salt,id,key,c,&mut budget,&mut requests)?.ok_or("shared read budget exhausted".into())
}
fn read_pieces_budgeted(boxes:&[BoxStore],prefix:&str,c:&Chunk,remaining:&mut u64,requests:&mut usize)->Result<Option<Vec<Option<Vec<u8>>>>,String>{
    let mut pieces=vec![None;3];
    // Try all original locations before searching alternate holders. One lost
    // home should not cause a scan of the entire fleet for its missing shard.
    for fallback in [false,true] {
        for (i,(hash,disk)) in c.pieces.iter().zip(&c.disks).enumerate() {
            if pieces[i].is_some(){continue;}
            let name=format!("{prefix}pieces/{hash}");
            for b in boxes.iter().filter(|b|(&b.disk!=disk)==fallback) {
                let cap=c.piece_len as u64+1;
                if *remaining<cap || *requests>=256{return Ok(None);}*requests+=1;
                if let Ok(bytes)=b.store.get_range(&name,0,cap) {
                    *remaining=remaining.saturating_sub(bytes.len() as u64);
                    if bytes.len()==c.piece_len && hex::encode(digest(&bytes))==*hash{pieces[i]=Some(bytes);break;}
                }
            }
            if pieces.iter().flatten().count()==2{break;}
        }
        if pieces.iter().flatten().count()==2{break;}
    }
    Ok(Some(pieces))
}
#[allow(clippy::too_many_arguments)]
fn read_chunk_budgeted(boxes: &[BoxStore], prefix: &str, salt: &Key, id: &Key, key: &Key, c: &Chunk, remaining:&mut u64,requests:&mut usize) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let Some(pieces)=read_pieces_budgeted(boxes,prefix,c,remaining,requests)?else{return Ok(None);};
    let data = erasure::restore_data(&pieces, 2, 1, c.piece_len).map_err(err)?;
    let mut sealed = erasure::join(&data, 2, c.sealed);
    let mut plain = Zeroizing::new(vec![0; c.size]);
    if c.commit.is_some_and(|k| k != crypto::key_commit(key)) { return Err("the shared chunk key commitment does not match".into()); }
    crypto::open_chunk(key, salt, id, &mut sealed, &mut plain)
        .map_err(|_| "the shared chunk commitment does not match")?;
    Ok(Some(plain))
}

/// What a box needs to read one chunk of a file made public, and for nothing
/// else (docs/design/buckets.md). Of what is sealed it opens that chunk alone.
/// With it goes the space's reader key, which a box asks before it gives a
/// piece: it fetches what is sealed, opens none of it, writes nothing, and
/// stops working when the key set moves. The
/// salt is the space's: with it, someone can tell whether bytes they already
/// have are some chunk of this space, so give openers only of a space all of
/// whose files are public. No disk or box is named.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opener {
    prefix: String,
    id: Key,
    key: Key,
    salt: Key,
    size: usize,
    sealed: usize,
    piece_len: usize,
    pieces: [String; 3],
    reader: Key,
}

impl Opener {
    /// The plain bytes' length it gives.
    pub fn size(&self) -> usize {
        self.size
    }

    // whoever made it chose every field: nothing is read or allocated past a
    // chunk's size, and only a space's pieces are named
    fn well_formed(&self) -> bool {
        let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let parts: Vec<&str> = self.prefix.split('/').collect();
        self.size <= CHUNK
            && self.sealed <= CHUNK + 65536
            && self.piece_len <= CHUNK
            && self.sealed <= self.piece_len.saturating_mul(2)
            && self.pieces.iter().all(|p| hex(p))
            && matches!(parts.as_slice(), ["s", record, service, thing, ""]
                if hex(record) && hex(thing) && !service.is_empty() && service.bytes().all(|b| b.is_ascii_lowercase()))
    }

    /// Which chunk it opens, whatever the reader key: the same name, the same
    /// bytes.
    pub fn chunk(&self) -> String {
        format!("{}{}", self.prefix, hex::encode(self.id))
    }

    /// The seed of the key reads of its pieces are signed with
    /// (`FileDeviceKey::from_secret`).
    pub fn reader(&self) -> &Key {
        &self.reader
    }

    /// The chunk, from whichever of `boxes` hold two of its pieces.
    pub fn read(&self, boxes: &[BoxStore]) -> Result<Vec<u8>, String> {
        if !self.well_formed() {
            return Err("this is not a chunk's opener".into());
        }
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; 3];
        for (i, hash) in self.pieces.iter().enumerate() {
            let name = format!("{}pieces/{hash}", self.prefix);
            pieces[i] = boxes.iter().find_map(|b| {
                let bytes = b.store.get_range(&name, 0, self.piece_len as u64 + 1).ok()?;
                (bytes.len() == self.piece_len && hex::encode(digest(&bytes)) == *hash).then_some(bytes)
            });
            if pieces.iter().flatten().count() == 2 {
                break;
            }
        }
        let data = erasure::restore_data(&pieces, 2, 1, self.piece_len).map_err(err)?;
        let mut sealed = erasure::join(&data, 2, self.sealed);
        let mut plain = vec![0; self.size];
        crypto::open_chunk(&self.key, &self.salt, &self.id, &mut sealed, &mut plain)
            .map_err(|_| "the chunk's commitment does not match")?;
        Ok(plain)
    }
}

/// A shared file's chunks, read by range (`Content::range_file`). Its keys
/// open this file alone; it is dropped with the rest when the device locks.
pub struct SharedFile {
    // One authenticated plaintext chunk per stream; bounded by CHUNK.
    cache: std::sync::Mutex<Option<(Key, Zeroizing<Vec<u8>>)>>,
    chunks: Vec<(Key, Zeroizing<Key>, Chunk, u64)>,
    size: u64,
    boxes: Vec<BoxStore>,
    prefix: String,
    salt: Key,
    reader: Zeroizing<Key>,
}
impl SharedFile {
    pub fn size(&self) -> u64 { self.size }
    /// An opener for each chunk, in order: whoever holds them reads this
    /// file, and the holder of one needs nothing else.
    pub fn openers(&self) -> Vec<Opener> {
        self.chunks.iter().filter_map(|(id, key, c, _)| Some(Opener {
            prefix: self.prefix.clone(), id: *id, key: **key, salt: self.salt,
            size: c.size, sealed: c.sealed, piece_len: c.piece_len, pieces: c.pieces.clone().try_into().ok()?, reader: *self.reader,
        })).collect()
    }
    /// `len` bytes from `at`, fewer only at the end.
    pub fn read_range(&self, at: u64, len: u64) -> Result<Vec<u8>, String> {
        let end = at.saturating_add(len).min(self.size);
        let mut out = Vec::new();
        for (id, key, c, start) in &self.chunks {
            let (s, e) = (*start, start + c.size as u64);
            if e <= at || s >= end { continue; }
            let mut cache = self.cache.lock().map_err(|_| "shared read cache poisoned")?;
            if cache.as_ref().is_none_or(|(cached, _)| cached != id) {
                *cache = Some((*id, read_chunk(&self.boxes, &self.prefix, &self.salt, id, key, c)?));
            }
            let plain = &cache.as_ref().expect("cached authenticated chunk").1;
            out.extend_from_slice(&plain[(at.max(s) - s) as usize..(end.min(e) - s) as usize]);
        }
        Ok(out)
    }
}

struct ContentReader<'a, 'b> {
    content: &'a Content<'b>,
    chunks: std::collections::VecDeque<(Key, Zeroizing<Key>, Chunk)>,
    chunk: Zeroizing<Vec<u8>>,
    at: usize,
}
impl Read for ContentReader<'_, '_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() { return Ok(0); }
        while self.at == self.chunk.len() {
            let Some((id, key, c)) = self.chunks.front() else { return Ok(0); };
            self.chunk = self.content.read_with(id, key, c).map_err(io::Error::other)?;
            self.chunks.pop_front();
            self.at = 0;
        }
        let count = out.len().min(self.chunk.len() - self.at);
        out[..count].copy_from_slice(&self.chunk[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

// A file's chunk list as its entry gives it, held to the manifest's: the
// same chunks in the same order (none dropped, added or moved), each key
// matching the commitment beside it.
fn body_chunks(body: Vec<BodyChunk>, file: &File) -> Result<Vec<(Key, Zeroizing<Key>, Chunk)>, String> {
    if body.len() != file.chunks.len() || body.iter().zip(&file.chunks).any(|(b, id)| b.id != *id) {
        return Err("a shared file's chunks do not match its entry".into());
    }
    body.into_iter().map(|b| {
        if b.chunk.commit != Some(crypto::key_commit(&b.key)) { return Err("the shared chunk key commitment does not match".into()); }
        Ok((hex::decode(&b.id).map_err(err)?.try_into().map_err(|_| "bad shared chunk id")?, Zeroizing::new(b.key), b.chunk))
    }).collect()
}

// The keys the chain gives from those known, newest link first, as core
// content::reaches walks it: a link opens only under a key already reached.
fn walk_chain(namespace: &Namespace, chain: &[ChainLink], from: &KeyId, keys: &mut BTreeMap<KeyId, Zeroizing<Key>>) -> Result<(), String> {
    let mut known = from.clone();
    for link in chain {
        if link.from != known { continue; }
        let Some(k) = keys.get(&link.from) else { break };
        let old = to_key(&Zeroizing::new(crypto::open(k, &chain_aad(namespace, &link.from, &link.to), &key_hex(&link.sealed)?)
            .map_err(|_| "a link of the shared key chain does not open")?))?;
        keys.entry(link.to.clone()).or_insert(old);
        known = link.to.clone();
    }
    Ok(())
}

fn validate(manifest: &Manifest) -> Result<(), String> {
    if manifest.logical.files.len() > MAX_FILES { return Err("shared manifest too large".into()); }
    for (name, file) in &manifest.logical.files {
        if !valid_name(name) { return Err("invalid shared filename".into()); }
        let mut size = 0u64;
        for id in &file.chunks {
            let c = manifest.chunks.get(id).ok_or("missing shared chunk")?;
            if c.size > CHUNK || c.sealed > CHUNK + 65536 || c.piece_len > CHUNK || c.pieces.len() != 3 || c.disks.len() != 3
                || hex::decode(id).map_err(err)?.len() != 32
                || c.pieces.iter().any(|p| hex::decode(p).map_or(true, |b| b.len() != 32)) { return Err("invalid shared chunk shape".into()); }
            size = size.checked_add(c.size as u64).ok_or("shared file too large")?;
        }
        if size != file.size { return Err("shared file size mismatch".into()); }
    }
    Ok(())
}

fn protected(namespace: &Namespace, logical: &Logical) -> Result<Key, String> {
    if namespace.service != "git" { return Ok([0; 32]); }
    let meta: BTreeMap<_, _> = logical.files.iter().filter(|(name, _)| {
        let parts: Vec<_> = name.split('/').collect();
        matches!(parts.as_slice(), ["git", _, "meta", _])
    }).collect();
    Ok(digest(&serde_json::to_vec(&(logical.salt, meta)).map_err(err)?))
}

fn inventory(namespace: &Namespace, manifest: &Manifest, ciphertext: Key, sealed: u64) -> Result<commonty_accounts_worker::blobs::Tree, String> {
    use commonty_accounts_worker::blobs::{Blob, Tree};
    let pre = prefix(namespace);
    let mut blobs = BTreeMap::new();
    for chunk in manifest.chunks.values() {
        for hash in &chunk.pieces {
            let path = format!("{pre}pieces/{hash}");
            let blob = Blob { path: path.clone(), bytes: chunk.piece_len as u64, hash: hash.clone() };
            if blobs.insert(path, blob.clone()).is_some_and(|old| old != blob) { return Err("conflicting shared blob length".into()); }
        }
    }
    let hash = hex::encode(ciphertext);
    let path = format!("{pre}manifests/{hash}");
    blobs.insert(path.clone(), Blob { path, bytes: sealed, hash });
    Tree::new(blobs.into_values().collect())
}

/// A local edit intent, stored only inside the device's sealed outbox. Its
/// base is a fingerprint of the exact file metadata/chunk list last read,
/// not permission to write. Replay always opens fresh Content first.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEdit {
    pub namespace: Namespace,
    pub id: Key,
    pub name: String,
    pub base: Option<Key>,
    pub time: u64,
    pub bytes: Vec<u8>,
}
impl Drop for FileEdit {
    fn drop(&mut self) { use zeroize::Zeroize; self.bytes.zeroize(); }
}
impl FileEdit {
    pub fn new(namespace: Namespace, name: &str, bytes: &[u8], time: u64) -> Result<Self, String> {
        if !valid_name(name) { return Err("invalid shared filename".into()); }
        namespace.parsed().map_err(|e| e.message())?;
        Ok(Self { namespace, id: crypto::random_bytes().map_err(err)?, name: name.into(), base: None, time, bytes: bytes.into() })
    }
}
impl Content<'_> {
    pub fn file_edit(&self, name: &str, bytes: &[u8], time: u64) -> Result<FileEdit, String> {
        let mut edit = FileEdit::new(self.namespace.clone(), name, bytes, time)?;
        edit.base = self.file_fingerprint(name)?;
        Ok(edit)
    }
    /// What tells a file as it is now from what it is later: its bytes and its
    /// time, not its name. None: no such file
    pub fn mark(&self, name: &str) -> Result<Option<Key>, String> { self.file_fingerprint(name) }
    /// The name the file of this mark has; None if none has it, or several
    pub fn marked(&self, mark: &Key) -> Result<Option<String>, String> {
        let mut found = None;
        for name in self.manifest.logical.files.keys().filter(|n| trashed(n).is_none()) {
            if self.file_fingerprint(name)?.as_ref() != Some(mark) { continue; }
            if found.is_some() { return Ok(None); }
            found = Some(name.clone());
        }
        Ok(found)
    }
    fn file_fingerprint(&self, name: &str) -> Result<Option<Key>, String> {
        self.manifest.logical.files.get(name).map(|f| serde_json::to_vec(f).map(|b| digest(&b)).map_err(err)).transpose()
    }
    fn contains_edit(&self, name: &str, edit: &FileEdit) -> bool {
        let Some(file) = self.manifest.logical.files.get(name) else { return false; };
        file.size == edit.bytes.len() as u64 && file.chunks.iter().map(String::as_str).eq(
            edit.bytes.chunks(CHUNK).map(|b| hex::encode(crypto::chunk_id(&self.manifest.logical.salt, b))).collect::<Vec<_>>().iter().map(String::as_str))
    }
    /// Preserve concurrent changes instead of overwriting a head that moved
    /// while the device was offline. The conflict name is stable across retry,
    /// including a lost commit response. The final manifest still uses CAS.
    pub fn apply_file_edit(&mut self, edit: &FileEdit) -> Result<String, String> {
        if edit.namespace != self.namespace { return Err("the edit belongs to another shared namespace".into()); }
        if !self.write { return Err("you may only read this shared item".into()); }
        if !valid_name(&edit.name) { return Err("invalid shared filename".into()); }
        if self.contains_edit(&edit.name, edit) { return Ok(edit.name.clone()); }
        let name = if self.file_fingerprint(&edit.name)? == edit.base {
            edit.name.clone()
        } else {
            self.second_name(&edit.name, &edit.id, |n| self.contains_edit(n, edit))
        };
        if self.contains_edit(&name, edit) { return Ok(name); }
        // Never overwrite even a malicious/conflicting file at the reserved
        // conflict name. Leave the sealed intent for explicit resolution.
        if name != edit.name && self.manifest.logical.files.contains_key(&name) {
            return Err("the conflict filename is already occupied".into());
        }
        self.put(&name, &edit.bytes, edit.time)?;
        Ok(name)
    }
}

#[path="content_recovery.rs"]
mod recovery;

pub use recovery::export_shared as export_recovery;

pub use recovery::export_shared_streaming as export_recovery_streaming;

pub use recovery::{ScrubProgress,ScrubStep,PlainProgress,PlainStep};

#[path = "content_stream.rs"]
mod stream;
pub use stream::StreamingEdit;

#[cfg(test)]
mod tests {
    use super::*;

    fn ns(thing: u8) -> Namespace {
        Namespace { record: hex::encode([1u8; 32]), service: "photos".into(), thing: hex::encode([thing; 32]) }
    }
    fn id(epoch: u64) -> KeyId { KeyId { place: "00".into(), epoch, generation: 0 } }
    fn chunk(key: &Key) -> Chunk {
        Chunk { size: 1, sealed: 41, piece_len: 21, pieces: vec![], disks: vec![], commit: Some(crypto::key_commit(key)), key: Some(*key), epoch: None }
    }

    // App 0.14 reads the list of an item in which a file was renamed: it knows
    // a file and its entry, and nothing of the name before
    #[test]
    fn an_older_app_reads_an_item_with_a_renamed_file() {
        #[derive(Deserialize)]
        struct Older { logical: Logical, chunks: BTreeMap<String, Chunk>, #[serde(default)] chain: Vec<ChainLink>, #[serde(default)] entries: BTreeMap<String, FileEntry> }
        let entry = FileEntry { id: [1; 32], purpose: PURPOSE_ORIGINAL.into(), epoch: id(1), wrap: String::new(), commit: [2; 32], body: String::new(),
            author: Author { account: [3; 32], by: [4; 32], at: 1, names: 1, access: 1, signature: String::new() } };
        let file = File { size: 1, time: 1, chunks: vec![] };
        let mut m = Manifest { logical: Logical { salt: [0; 32], files: [("new".to_string(), file)].into() }, chunks: BTreeMap::new(), chain: vec![],
            entries: [("new".to_string(), entry.clone())].into(), renamed: BTreeMap::new() };
        assert!(!serde_json::to_string(&m).unwrap().contains("renamed"), "nothing new is stored where nothing was renamed");
        m.renamed.insert("new".into(), Renamed { name: "old".into(), entry: Some(entry) });
        let older: Older = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(older.logical.files.contains_key("new") && older.entries.contains_key("new") && older.chunks.is_empty() && older.chain.is_empty());
    }

    // A wrap moved to another file, another namespace, another epoch or
    // another purpose does not open: a server cannot substitute keys.
    #[test]
    fn a_list_says_how_many_files_it_still_takes() {
        assert_eq!(room(0, 100), MANIFEST_MAX / FILE_TAKES);
        // large files have large entries
        assert_eq!(room(10, 100_000), (MANIFEST_MAX - 100_000) / 10_000);
        assert_eq!((room(3_647, MANIFEST_MAX), room(MAX_FILES, 1)), (0, 0));
    }

    #[test]
    fn a_file_key_opens_only_in_its_own_context() {
        let (space, file_key) = ([5u8; 32], [6u8; 32]);
        let wrap = crypto::seal(&space, &wrap_aad(&ns(1), &id(3), &[7; 32], PURPOSE_ORIGINAL), &file_key).unwrap();
        assert_eq!(crypto::open(&space, &wrap_aad(&ns(1), &id(3), &[7; 32], PURPOSE_ORIGINAL), &wrap).unwrap(), file_key);
        for aad in [wrap_aad(&ns(1), &id(3), &[8; 32], PURPOSE_ORIGINAL), wrap_aad(&ns(2), &id(3), &[7; 32], PURPOSE_ORIGINAL),
            wrap_aad(&ns(1), &id(2), &[7; 32], PURPOSE_ORIGINAL), wrap_aad(&ns(1), &id(3), &[7; 32], "pack"),
            chain_aad(&ns(1), &id(3), &id(2)), body_aad(&ns(1), &[7; 32])] {
            assert!(crypto::open(&space, &aad, &wrap).is_err());
        }
        assert!(crypto::open(&[9u8; 32], &wrap_aad(&ns(1), &id(3), &[7; 32], PURPOSE_ORIGINAL), &wrap).is_err());
    }

    // Chunks dropped, added or reordered against the signed manifest, or a
    // chunk key that is not the one committed (a key switch): refused.
    #[test]
    fn a_body_must_match_the_files_chunks_and_commitments() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let body = |x: &[(&str, Key)]| x.iter().map(|(i, k)| BodyChunk { id: (*i).into(), key: *k, chunk: chunk(k) }).collect::<Vec<_>>();
        let (ia, ib) = (hex::encode([3u8; 32]), hex::encode([4u8; 32]));
        let file = File { size: 2, time: 0, chunks: vec![ia.clone(), ib.clone()] };
        assert!(body_chunks(body(&[(&ia, a), (&ib, b)]), &file).is_ok());
        assert!(body_chunks(body(&[(&ib, b), (&ia, a)]), &file).is_err(), "reordered");
        assert!(body_chunks(body(&[(&ia, a)]), &file).is_err(), "dropped");
        assert!(body_chunks(body(&[(&ia, a), (&ib, b), (&ib, b)]), &file).is_err(), "added");
        let mut switched = body(&[(&ia, a), (&ib, b)]);
        switched[1].key = [9u8; 32];
        assert!(body_chunks(switched, &file).is_err(), "key switch");
    }

    // The chain opens backwards only: the newest key reaches every older
    // one, an older key never a newer one, a forged link nothing.
    #[test]
    fn the_epoch_chain_opens_backwards_only() {
        let n = ns(1);
        let k = |i: u8| Zeroizing::new([i; 32]);
        let link = |from: u64, to: u64, by: &Key, sealed: &Key| ChainLink { from: id(from), to: id(to),
            sealed: hex::encode(crypto::seal(by, &chain_aad(&n, &id(from), &id(to)), sealed).unwrap()) };
        let chain = vec![link(3, 2, &k(3), &k(2)), link(2, 1, &k(2), &k(1))];
        let mut keys = BTreeMap::from([(id(3), k(3))]);
        walk_chain(&n, &chain, &id(3), &mut keys).unwrap();
        assert_eq!(keys.len(), 3);
        assert_eq!(*keys[&id(1)], [1u8; 32]);
        let mut old = BTreeMap::from([(id(2), k(2))]);
        walk_chain(&n, &chain, &id(2), &mut old).unwrap();
        assert!(!old.contains_key(&id(3)), "an older key never reaches a newer one");
        let forged = vec![link(3, 2, &k(8), &k(2))];
        assert!(walk_chain(&n, &forged, &id(3), &mut BTreeMap::from([(id(3), k(3))])).is_err());
        // the names the core rule walks agree with the keys reached
        let links: Vec<_> = chain.iter().map(|l| commonty_accounts_core::content::Link { from: l.from.name(&n), to: l.to.name(&n) }).collect();
        assert!(commonty_accounts_core::content::reaches(&links, &id(3).name(&n), &id(1).name(&n)));
        assert!(!commonty_accounts_core::content::reaches(&links, &id(1).name(&n), &id(3).name(&n)));
    }
}
