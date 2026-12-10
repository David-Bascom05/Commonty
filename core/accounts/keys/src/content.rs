//! Files and private repository objects in an independently owned namespace.
//! Manifests and chunks are sealed on the client with an MLS exporter key.
//! Names and logical content hashes appear only inside the encrypted manifest.
//! Untrusted boxes receive 2+1 erasure pieces and encrypted manifest replicas.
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

#[derive(Clone)]
pub struct BoxStore {
    // A stable physical disk identity. Never place two pieces on one disk.
    pub disk: Key,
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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    logical: Logical,
    chunks: BTreeMap<String, Chunk>,
}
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
    old_key: Option<Zeroizing<Key>>,
    key: Zeroizing<Key>,
    head: Head,
    write: bool,
}

fn err(e: impl std::fmt::Display) -> String { e.to_string() }
fn digest(bytes: &[u8]) -> Key { *blake3::hash(bytes).as_bytes() }
fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4096 && !name.contains(['\\', '\0'])
        && name.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}
fn derived(key: &Key, namespace: &Namespace, at: &Where, epoch: u64, generation: u64) -> Key {
    let mut context = b"commonty shared content data v1\0".to_vec();
    context.extend(serde_json::to_vec(namespace).expect("namespace serialization"));
    context.extend(commonty_accounts_worker::mls::place_bytes(at));
    context.extend(epoch.to_be_bytes());
    context.extend(generation.to_be_bytes());
    *blake3::keyed_hash(key, &context).as_bytes()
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
        let Prepared { namespace, chain, write, set, id, key, .. } = prepared;
        let (record, _, _) = namespace.parsed().map_err(|e| e.message())?;
        let receipt = users.content_read(&namespace, &account, way)?;
        let head = Head { sequence: receipt.as_ref().map_or(0, |r| r.request.version.sequence.saturating_add(1)),
            ciphertext: [0; 32], blob_root: [0;32], blob_bytes: 0, blob_count: 0, logical: [0; 32], protected: [0; 32], keyset: set.at, epoch: id.0, generation: id.1,
            names: users.records().len() as u64, access: chain.changes.len() as u64, deleted: false };
        let (manifest, old_key, manifest_bytes) = if let Some(r) = &receipt {
            let h = r.request.version.parsed().map_err(|e| e.message())?;
            if h.deleted { return Err("this shared item was deleted".into()); }
            let old = ring.key_at(&record, &h.keyset, (h.epoch, h.generation)).ok_or("the keys for this shared item are still synchronising")?;
            let old = Zeroizing::new(derived(&old, &namespace, &h.keyset, h.epoch, h.generation));
            let name = format!("{}manifests/{}", prefix(&namespace), hex::encode(h.ciphertext));
            let bytes = boxes.iter().find_map(|b| b.store.get(&name).ok().filter(|x| x.len() <= MANIFEST_MAX + 40 && digest(x) == h.ciphertext))
                .ok_or("the encrypted shared manifest is unavailable")?;
            let plain = Zeroizing::new(crypto::open(&old, &aad(&namespace), &bytes).map_err(err)?);
            let manifest: Manifest = serde_json::from_slice(&plain).map_err(err)?;
            if digest(&serde_json::to_vec(&manifest.logical).map_err(err)?) != h.logical { return Err("the shared manifest commitment does not match".into()); }
            if protected(&namespace, &manifest.logical)? != h.protected { return Err("the protected shared settings commitment does not match".into()); }
            validate(&manifest)?;
            let root = inventory(&namespace, &manifest, h.ciphertext, bytes.len() as u64)?.root();
            if root != r.request.version.blobs() { return Err("the shared blob admission does not match its manifest".into()); }
            (manifest, Some(old), bytes.len() as u64)
        } else {
            (Manifest { logical: Logical { salt: crypto::random_bytes().map_err(err)?, files: BTreeMap::new() }, chunks: BTreeMap::new() }, None, 0)
        };
        Ok(Self { users, account, owner: chain.create.whose, way, namespace, boxes, receipt, manifest_bytes, manifest, old_key, key, head, write })
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.manifest.logical.files.iter().map(|(name, f)| Entry { name: name.clone(), size: f.size, time: f.time }).collect()
    }
    pub fn admission(&self, path: &str) -> Result<commonty_accounts_worker::content::Admission, String> {
        let receipt = self.receipt.as_ref().ok_or("this shared content is not admitted yet")?;
        let ciphertext = receipt.request.version.parsed().map_err(|e| e.message())?.ciphertext;
        let tree = inventory(&self.namespace, &self.manifest, ciphertext, self.manifest_bytes)?;
        if tree.root() != receipt.request.version.blobs() { return Err("pending content does not match its admitted head".into()); }
        Ok(commonty_accounts_worker::content::Admission { receipt: receipt.clone(), proof: tree.proof(path)? })
    }
    pub fn needs_reseal(&self) -> bool { self.old_key.as_ref().is_some_and(|old| **old != *self.key) }
    pub fn namespace(&self) -> &Namespace { &self.namespace }
    pub fn owner(&self) -> Key { self.owner }
    pub fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        let capacity = usize::try_from(file.size).map_err(err)?;
        let mut data = Vec::new();
        data.try_reserve(capacity).map_err(err)?;
        for id in &file.chunks { data.extend_from_slice(&self.read_chunk(id)?); }
        if data.len() != capacity { return Err("the shared file length does not match".into()); }
        Ok(data)
    }
    fn read_chunk(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let c = self.manifest.chunks.get(id).ok_or("a shared chunk is missing from the manifest")?;
        let id: Key = hex::decode(id).map_err(err)?.try_into().map_err(|_| "bad shared chunk id")?;
        let mut pieces = Vec::new();
        for (hash, disk) in c.pieces.iter().zip(&c.disks) {
            let name = format!("{}pieces/{hash}", prefix(&self.namespace));
            let p = self.boxes.iter().filter(|b| &b.disk == disk).find_map(|b| b.store.get(&name).ok())
                .filter(|p| p.len() == c.piece_len && hex::encode(digest(p)) == *hash);
            pieces.push(p);
        }
        let data = erasure::restore_data(&pieces, 2, 1, c.piece_len).map_err(err)?;
        let mut sealed = erasure::join(&data, 2, c.sealed);
        let mut plain = Zeroizing::new(vec![0; c.size]);
        let key = self.old_key.as_ref().unwrap_or(&self.key);
        if c.commit.is_some_and(|k| k != crypto::key_commit(key)) { return Err("the shared chunk key commitment does not match".into()); }
        crypto::open_chunk(key, &self.manifest.logical.salt, &id, &mut sealed, &mut plain)
            .map_err(|_| "the shared chunk commitment does not match")?;
        Ok(plain)
    }
    fn write_chunk(&self, id: &Key, plain: &[u8]) -> Result<Chunk, String> {
        let stores = self.distinct_boxes()?;
        let sealed = crypto::seal_chunk(&self.key, id, plain).map_err(err)?;
        let (piece_len, pieces) = erasure::split(&sealed, 2, 1).map_err(err)?;
        let mut hashes = Vec::new();
        let mut disks = Vec::new();
        let mut saved = 0;
        for (p, b) in pieces.iter().zip(stores) {
            let hash = hex::encode(digest(p));
            if b.store.put(&format!("{}pieces/{hash}", prefix(&self.namespace)), p).is_ok() { saved += 1; }
            hashes.push(hash);
            disks.push(b.disk);
        }
        if saved < 2 { return Err("not enough independent boxes accepted the shared data".into()); }
        Ok(Chunk { size: plain.len(), sealed: sealed.len(), piece_len, pieces: hashes, disks, commit: Some(crypto::key_commit(&self.key)) })
    }
    fn distinct_boxes(&self) -> Result<Vec<&BoxStore>, String> {
        let mut disks = BTreeSet::new();
        let stores: Vec<_> = self.boxes.iter().filter(|b| disks.insert(b.disk)).take(3).collect();
        if stores.len() < 3 { return Err("shared content needs three independent storage disks".into()); }
        Ok(stores)
    }
    fn reseal_chunks(&mut self) -> Result<(), String> {
        if self.old_key.as_ref().is_some_and(|old| **old != *self.key) {
            let mut chunks = BTreeMap::new();
            for id in self.manifest.chunks.keys() {
                let plain = self.read_chunk(id)?;
                let key: Key = hex::decode(id).map_err(err)?.try_into().map_err(|_| "bad shared chunk id")?;
                chunks.insert(id.clone(), self.write_chunk(&key, &plain)?);
            }
            self.manifest.chunks = chunks;
        }
        self.old_key = None;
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
        self.reseal_chunks()?;
        let mut ids = Vec::new();
        let mut size = 0u64;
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
            if !self.manifest.chunks.contains_key(&text) { self.manifest.chunks.insert(text.clone(), self.write_chunk(&id, plain)?); }
            ids.push(text);
            size = size.checked_add(used as u64).ok_or("shared file too large")?;
            if used < CHUNK { break; }
        }
        self.manifest.logical.files.insert(name.into(), File { size, time, chunks: ids });
        Ok(())
    }
    pub fn reader(&self, name: &str) -> Result<impl Read + '_, String> {
        let file = self.manifest.logical.files.get(name).ok_or("no such shared file")?;
        Ok(ContentReader { content: self, ids: file.chunks.clone().into(), chunk: Zeroizing::new(Vec::new()), at: 0 })
    }
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        self.reseal_chunks()?;
        self.manifest.logical.files.remove(name).ok_or("no such shared file")?;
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
    pub fn reseal(&mut self) -> Result<Receipt, String> {
        if !self.write { return Err("you may only read this shared item".into()); }
        self.reseal_chunks()?;
        self.finish(Operation::Reseal)
    }
    fn finish(&mut self, operation: Operation) -> Result<Receipt, String> {
        if self.receipt.as_ref().is_some_and(|r| r.request.version.sequence == u64::MAX) { return Err("content sequence exhausted".into()); }
        if !self.write { return Err("you may only read this shared item".into()); }
        self.reseal_chunks()?;
        let live: BTreeSet<_> = self.manifest.logical.files.values().flat_map(|f| f.chunks.iter().cloned()).collect();
        self.manifest.chunks.retain(|id, _| live.contains(id));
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
        let previous = self.receipt.as_ref().map(|r| r.request.version.parsed().map(|h| h.ciphertext).map_err(|e| e.message())).transpose()?.unwrap_or([0; 32]);
        let receipt = self.users.content_commit(&self.namespace, &self.account, self.way, &previous, &self.head, operation)?;
        self.receipt = Some(receipt.clone());
        self.manifest_bytes = sealed.len() as u64;
        self.head.sequence = self.head.sequence.saturating_add(1);
        Ok(receipt)
    }
}
struct ContentReader<'a, 'b> {
    content: &'a Content<'b>,
    ids: std::collections::VecDeque<String>,
    chunk: Zeroizing<Vec<u8>>,
    at: usize,
}
impl Read for ContentReader<'_, '_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() { return Ok(0); }
        while self.at == self.chunk.len() {
            let Some(id) = self.ids.front() else { return Ok(0); };
            self.chunk = self.content.read_chunk(id).map_err(io::Error::other)?;
            self.ids.pop_front();
            self.at = 0;
        }
        let count = out.len().min(self.chunk.len() - self.at);
        out[..count].copy_from_slice(&self.chunk[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

fn validate(manifest: &Manifest) -> Result<(), String> {
    if manifest.logical.files.len() > MAX_FILES { return Err("shared manifest too large".into()); }
    for (name, file) in &manifest.logical.files {
        if !valid_name(name) { return Err("invalid shared filename".into()); }
        let mut size = 0u64;
        for id in &file.chunks {
            let c = manifest.chunks.get(id).ok_or("missing shared chunk")?;
            if c.size > CHUNK || c.sealed > CHUNK + 65536 || c.piece_len > CHUNK || c.pieces.len() != 3 || c.disks.len() != 3
                || c.disks.iter().collect::<BTreeSet<_>>().len() != 3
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
            format!("{}.conflict-{}", edit.name, hex::encode(edit.id))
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
