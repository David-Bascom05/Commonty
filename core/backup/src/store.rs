// What the engine needs of storage. The app implements it over the storage
// client (backup records at .commonty/backups, chunk-list-aware cleanup, the
// write barrier, reads that bypass the cache); `MemStore` is the in-memory
// one the tests use.

use crate::chunker::chunk_stream;
use crate::enc::{Reader, Writer};
use crate::snapshot::CheckRecord;
use crate::{Error, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;

pub type ChunkId = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ChunkRef {
    pub id: ChunkId,
    pub len: u32,
}

impl ChunkRef {
    pub fn write(&self, w: &mut Writer) {
        w.raw(&self.id).u32(self.len);
    }
    pub fn read(r: &mut Reader) -> Result<Self> {
        Ok(ChunkRef { id: r.array()?, len: r.u32()? })
    }
}

pub fn write_refs(w: &mut Writer, refs: &[ChunkRef]) {
    w.list(refs, |w, c| c.write(w));
}

pub fn read_refs(r: &mut Reader) -> Result<Vec<ChunkRef>> {
    r.list(ChunkRef::read)
}

// a chunk's state after reading it back from the boxes, not the device's cache
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChunkCheck {
    Good,
    // its pieces or keyed hash did not match, and repair could not make it whole
    Bad,
    Missing,
    // a box that may hold it did not answer: nothing is known, now
    Unknown,
}

pub trait BackupStore {
    // the chunk's keyed name in this space
    fn name(&self, data: &[u8]) -> ChunkId;
    fn has(&self, id: &ChunkId) -> bool;
    // stores one chunk (skipped by dedup when known), pinned to the upload
    // `session` by storage's write barrier until the session is unpinned
    fn put_chunk(&mut self, session: &str, data: &[u8]) -> Result<ChunkRef>;
    // the chunk as source `source` returns it (0 the nearest), unchecked;
    // None once there are no more sources
    fn fetch(&self, id: &ChunkId, source: usize) -> Result<Option<Vec<u8>>>;
    // backup records, at .commonty/backups/<device>/<time>
    fn put_record(&mut self, device: &str, time: &str, bytes: &[u8]) -> Result<()>;
    fn get_record(&self, device: &str, time: &str) -> Result<Vec<u8>>;
    fn list_records(&self, device: &str) -> Result<Vec<String>>;
    fn delete_record(&mut self, device: &str, time: &str) -> Result<()>;
    // a check of a committed backup, kept beside its record and never in it:
    // each is a thing of its own, so two devices that check, or one that
    // checks while another changes something, take nothing from each other
    fn put_check(&mut self, device: &str, time: &str, check: &CheckRecord) -> Result<()>;
    fn checks(&self, device: &str, time: &str) -> Result<Vec<CheckRecord>>;
    fn unpin(&mut self, session: &str) -> Result<()>;
    // read back from the boxes, decoded from pieces, never the device's cache
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>>;
    // a damaged chunk: the next backup uploads its content again
    fn forget(&mut self, id: &ChunkId) -> Result<()>;
}

// a stream cut as storage cuts files, each chunk stored
pub fn put_stream(
    store: &mut dyn BackupStore,
    session: &str,
    r: &mut dyn Read,
) -> Result<(Vec<ChunkRef>, u64)> {
    let mut refs = Vec::new();
    let len = chunk_stream(r, |c| {
        refs.push(store.put_chunk(session, c)?);
        Ok(())
    })?;
    Ok((refs, len))
}

pub fn put_bytes(store: &mut dyn BackupStore, session: &str, data: &[u8]) -> Result<Vec<ChunkRef>> {
    Ok(put_stream(store, session, &mut &data[..])?.0)
}

// a chunk checked against its keyed name, trying each source in turn; a
// chunk no source returns whole is never handed out
pub fn get_verified(store: &dyn BackupStore, c: &ChunkRef) -> Result<Vec<u8>> {
    let mut any = false;
    for source in 0.. {
        match store.fetch(&c.id, source)? {
            None => break,
            Some(d) => {
                any = true;
                if d.len() == c.len as usize && store.name(&d) == c.id {
                    return Ok(d);
                }
            }
        }
    }
    Err(if any { Error::Altered(c.id) } else { Error::Missing(c.id) })
}

pub fn get_all(store: &dyn BackupStore, refs: &[ChunkRef]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(refs.iter().map(|c| c.len as usize).sum());
    for c in refs {
        out.extend_from_slice(&get_verified(store, c)?);
    }
    Ok(out)
}

// storage stand-in: chunks named by a keyed BLAKE3, each kept on several
// "boxes" whose copies the tests may alter
pub struct MemStore {
    key: [u8; 32],
    pub copies: usize,
    pub chunks: HashMap<ChunkId, Vec<Vec<u8>>>,
    pub records: BTreeMap<(String, String), Vec<u8>>,
    pub pins: HashMap<String, BTreeSet<ChunkId>>,
    pub uploaded: u64,
    pub fetches: std::cell::Cell<u64>,
    pub checks: BTreeMap<(String, String), Vec<CheckRecord>>,
    // chunks only a box that is away holds
    pub away: BTreeSet<ChunkId>,
}

impl MemStore {
    pub fn new(key: [u8; 32]) -> Self {
        MemStore {
            key,
            copies: 2,
            chunks: HashMap::new(),
            records: BTreeMap::new(),
            pins: HashMap::new(),
            uploaded: 0,
            fetches: std::cell::Cell::new(0),
            checks: BTreeMap::new(),
            away: BTreeSet::new(),
        }
    }
    // one box's copy of a chunk changed (a byte flipped)
    pub fn alter(&mut self, id: &ChunkId, copy: usize) {
        if let Some(c) = self.chunks.get_mut(id) {
            if let Some(b) = c.get_mut(copy).and_then(|b| b.first_mut()) {
                *b ^= 0xff;
            }
        }
    }
}

impl BackupStore for MemStore {
    fn name(&self, data: &[u8]) -> ChunkId {
        *blake3::keyed_hash(&self.key, data).as_bytes()
    }
    fn has(&self, id: &ChunkId) -> bool {
        self.chunks.contains_key(id)
    }
    fn put_chunk(&mut self, session: &str, data: &[u8]) -> Result<ChunkRef> {
        let id = self.name(data);
        if !self.chunks.contains_key(&id) {
            self.uploaded += data.len() as u64;
            self.chunks.insert(id, vec![data.to_vec(); self.copies.max(1)]);
        }
        self.pins.entry(session.to_string()).or_default().insert(id);
        Ok(ChunkRef { id, len: data.len() as u32 })
    }
    fn fetch(&self, id: &ChunkId, source: usize) -> Result<Option<Vec<u8>>> {
        self.fetches.set(self.fetches.get() + 1);
        Ok(self.chunks.get(id).and_then(|c| c.get(source).cloned()))
    }
    fn put_record(&mut self, device: &str, time: &str, bytes: &[u8]) -> Result<()> {
        self.records.insert((device.into(), time.into()), bytes.to_vec());
        Ok(())
    }
    fn get_record(&self, device: &str, time: &str) -> Result<Vec<u8>> {
        self.records
            .get(&(device.to_string(), time.to_string()))
            .cloned()
            .ok_or_else(|| Error::Store(format!("no backup {device}/{time}")))
    }
    fn list_records(&self, device: &str) -> Result<Vec<String>> {
        Ok(self.records.keys().filter(|(d, _)| d == device).map(|(_, t)| t.clone()).collect())
    }
    fn delete_record(&mut self, device: &str, time: &str) -> Result<()> {
        self.records.remove(&(device.to_string(), time.to_string()));
        Ok(())
    }
    fn put_check(&mut self, device: &str, time: &str, check: &CheckRecord) -> Result<()> {
        self.checks.entry((device.into(), time.into())).or_default().push(check.clone());
        Ok(())
    }
    fn checks(&self, device: &str, time: &str) -> Result<Vec<CheckRecord>> {
        Ok(self.checks.get(&(device.to_string(), time.to_string())).cloned().unwrap_or_default())
    }
    fn unpin(&mut self, session: &str) -> Result<()> {
        self.pins.remove(session);
        Ok(())
    }
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>> {
        Ok(ids
            .iter()
            .map(|id| match self.chunks.get(id) {
                _ if self.away.contains(id) => ChunkCheck::Unknown,
                None => ChunkCheck::Missing,
                // repair: any whole copy makes the chunk good
                Some(c) if c.iter().any(|d| self.name(d) == *id) => ChunkCheck::Good,
                Some(_) => ChunkCheck::Bad,
            })
            .collect())
    }
    fn forget(&mut self, id: &ChunkId) -> Result<()> {
        self.chunks.remove(id);
        Ok(())
    }
}
