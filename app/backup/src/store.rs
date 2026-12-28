// The engine's store over the storage client (core/storage/NOTES.md,
// Backups). The client is lent for one step at a time (a chunk put, a
// record read, one try at the commit) and handed back between, so the
// window and sync never wait behind a backup (storage's Reading on the
// device rules). Records are storage's: written once at commit, which
// answers "not uploaded" until every bundle is Stored, so the commit is
// tried again with the client given back meanwhile. A committed record is
// never written again: each check of it is a small file of its own under
// `.commonty/backup-checks/<device>/<time>/`.

use commonty_backup::snapshot::{CheckRecord, Snapshot};
use commonty_backup::store::{BackupStore, ChunkCheck, ChunkId, ChunkRef};
use commonty_backup::{Error, Result};
use commonty_storage::client::{BackupId, Check, SessionId};
use commonty_storage::catalog::ChunkRef as StoreRef;
use commonty_storage::client::Client;
use commonty_storage::crypto::Compression;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const CHECKS: &str = ".commonty/backup-checks/";

// one step with the client: the closure is called with it, or the lend
// fails (locked)
pub type Lend = Arc<dyn Fn(&mut dyn FnMut(&mut Client)) -> std::result::Result<(), String> + Send + Sync>;

// What the folder backup needs beyond the engine's store: chunks a parent
// backup holds pinned to this upload without reading them again
pub trait Sink: BackupStore {
    // per chunk, whether it is still stored (else it must be put again)
    fn pin(&mut self, session: &str, refs: &[ChunkRef]) -> Result<Vec<bool>>;
    fn begin(&mut self) -> Result<String>;
    fn abort(&mut self, session: &str) -> Result<()>;
}

pub struct ClientStore {
    lend: Lend,
    how: Compression,
    // chunk lengths this store has seen: put, pinned, or read from a list
    lens: Mutex<HashMap<ChunkId, u32>>,
    // backups whose record was read and whose chunk list was not, yet
    lists: Mutex<Vec<BackupId>>,
    // the upload under way, and the chunks it put or pinned
    upload: Option<(String, HashMap<ChunkId, u32>)>,
    pub stop: Arc<AtomicBool>,
    // how long to wait between tries at a commit whose bundles are still going up
    pub retry: std::time::Duration,
}

fn store_err(e: impl std::fmt::Display) -> Error {
    Error::Store(e.to_string())
}

fn stopped() -> Error {
    Error::Refused("stopped".into())
}

pub fn backup_id(device: &str, time: &str) -> Result<BackupId> {
    let t: u64 = time.parse().map_err(|_| Error::Refused(format!("not a backup time: {time}")))?;
    BackupId::new(device, t).map_err(store_err)
}

fn session_id(s: &str) -> Result<SessionId> {
    SessionId::parse(s).ok_or_else(|| Error::Refused("not an upload session".into()))
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ClientStore {
    pub fn new(lend: Lend) -> Self {
        ClientStore {
            lend,
            how: Compression::Default,
            lens: Mutex::new(HashMap::new()),
            lists: Mutex::new(vec![]),
            upload: None,
            stop: Arc::new(AtomicBool::new(false)),
            retry: std::time::Duration::from_secs(5),
        }
    }

    pub fn with_compression(mut self, how: Compression) -> Self {
        self.how = how;
        self
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Client) -> std::result::Result<T, commonty_storage::Error>) -> Result<T> {
        self.with_raw(f)?.map_err(store_err)
    }

    // storage's own error kept, for the commit to tell "not uploaded yet"
    fn with_raw<T>(&self, f: impl FnOnce(&mut Client) -> std::result::Result<T, commonty_storage::Error>) -> Result<std::result::Result<T, commonty_storage::Error>> {
        let mut f = Some(f);
        let mut out = None;
        (self.lend)(&mut |c: &mut Client| {
            if let Some(f) = f.take() {
                out = Some(f(c));
            }
        })
        .map_err(Error::Store)?;
        out.ok_or_else(|| Error::Store("locked".into()))
    }

    // a chunk's length; the lists of the backups read so far are read when one
    // of their chunks is first asked for, not when a page only lists backups
    fn len_of(&self, id: &ChunkId) -> Result<Option<u32>> {
        if let Some(l) = self.upload.as_ref().and_then(|(_, c)| c.get(id)) {
            return Ok(Some(*l));
        }
        loop {
            if let Some(l) = locked(&self.lens).get(id) {
                return Ok(Some(*l));
            }
            let Some(b) = locked(&self.lists).last().cloned() else { return Ok(None) };
            let of = b.clone();
            let refs = self.with(move |c| c.backup_chunks(&of))?;
            locked(&self.lens).extend(refs.iter().map(|r| (r.id, r.len as u32)));
            locked(&self.lists).retain(|x| *x != b);
        }
    }

    fn holds(&mut self, session: &str) -> Result<&mut HashMap<ChunkId, u32>> {
        match &mut self.upload {
            Some((s, chunks)) if s == session => Ok(chunks),
            _ => Err(Error::Refused("not the upload under way".into())),
        }
    }

    fn checks_dir(id: &BackupId) -> String {
        format!("{CHECKS}{}/{:020}/", id.device, id.time)
    }
}

impl BackupStore for ClientStore {
    // A client that is locked just then gives a name that is no chunk's: what
    // was read is then not taken, never the other way round
    fn name(&self, data: &[u8]) -> ChunkId {
        self.with(|c| Ok(commonty_storage::pipeline::name_chunks(c.ring().naming(), data, &[(0, data.len())])[0]))
            .unwrap_or([0; 32])
    }

    // while an upload is under way: whether it holds the chunk. One of an older
    // backup may be cleaned up before this one is committed
    fn has(&self, id: &ChunkId) -> bool {
        match &self.upload {
            Some((_, chunks)) => chunks.contains_key(id),
            None => matches!(self.len_of(id), Ok(Some(_))),
        }
    }

    fn put_chunk(&mut self, session: &str, data: &[u8]) -> Result<ChunkRef> {
        let s = session_id(session)?;
        self.holds(session)?;
        let how = self.how.clone();
        let refs = self.with(|c| c.backup_put(s, data, &how))?;
        let [r] = refs.as_slice() else {
            return Err(Error::Store(format!("a chunk came back as {} chunks", refs.len())));
        };
        let r = ChunkRef { id: r.id, len: r.len as u32 };
        self.holds(session)?.insert(r.id, r.len);
        Ok(r)
    }

    fn fetch(&self, id: &ChunkId, source: usize) -> Result<Option<Vec<u8>>> {
        // storage tries every piece and box itself, and opens the chunk
        // against its keyed name; there is one source here
        if source > 0 {
            return Ok(None);
        }
        let len = self.len_of(id)?.ok_or(Error::Missing(*id))?;
        let r = StoreRef { id: *id, len: len as u64 };
        Ok(Some(self.with(move |c| c.read_chunk(&r))?))
    }

    // the commit: the chunks the record names, each held by the upload
    fn put_record(&mut self, device: &str, time: &str, bytes: &[u8]) -> Result<()> {
        let id = backup_id(device, time)?;
        let snap = Snapshot::decode(bytes)?;
        let named = snap.read_chunk_list(&*self)?;
        let Some((session, held)) = &self.upload else {
            return Err(Error::Refused("no upload to commit".into()));
        };
        let sid = session_id(session)?;
        let chunks = named
            .iter()
            .map(|id| held.get(id).map(|l| StoreRef { id: *id, len: *l as u64 }).ok_or(Error::Missing(*id)))
            .collect::<Result<Vec<_>>>()?;
        loop {
            let tried = self.with_raw(|c| c.backup_commit(sid, &id, bytes, &chunks))?;
            match tried {
                Ok(_) => break,
                Err(commonty_storage::Error::NotUploaded(_)) => {
                    // a second at a time, so a stop is heard
                    let until = std::time::Instant::now() + self.retry;
                    loop {
                        if self.stop.load(Ordering::Relaxed) {
                            return Err(stopped());
                        }
                        let left = until.saturating_duration_since(std::time::Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        std::thread::sleep(left.min(std::time::Duration::from_secs(1)));
                    }
                }
                Err(e) => return Err(store_err(e)),
            }
        }
        // the commit ended the session
        if let Some((_, chunks)) = self.upload.take() {
            locked(&self.lens).extend(chunks);
        }
        Ok(())
    }

    fn get_record(&self, device: &str, time: &str) -> Result<Vec<u8>> {
        let id = backup_id(device, time)?;
        let of = id.clone();
        let body = self.with(move |c| c.backup_get(&of))?.body;
        let mut lists = locked(&self.lists);
        if !lists.contains(&id) {
            lists.push(id);
        }
        Ok(body)
    }

    fn list_records(&self, device: &str) -> Result<Vec<String>> {
        let device = device.to_string();
        self.with(move |c| Ok(c.backup_list().into_iter().filter(|e| e.id.device == device).map(|e| e.id.time.to_string()).collect()))
    }

    fn delete_record(&mut self, device: &str, time: &str) -> Result<()> {
        let id = backup_id(device, time)?;
        self.with(move |c| c.backup_delete(&id, &id.to_string()))
    }

    fn put_check(&mut self, device: &str, time: &str, check: &CheckRecord) -> Result<()> {
        let id = backup_id(device, time)?;
        // two devices may check in the same second
        let mark = commonty_storage::crypto::random_bytes::<8>().map_err(store_err)?;
        let path = format!("{}{:020}-{:016x}", Self::checks_dir(&id), check.when, u64::from_be_bytes(mark));
        let body = check.encode();
        self.with(move |c| c.put(&path, &body).map(|_| ()))
    }

    // one that cannot be read now, or not by this version, keeps nobody from
    // the backup itself
    fn checks(&self, device: &str, time: &str) -> Result<Vec<CheckRecord>> {
        let dir = Self::checks_dir(&backup_id(device, time)?);
        let files = self.with(move |c| Ok(c.list_under(&dir).into_iter().map(|l| l.name).collect::<Vec<_>>()))?;
        let mut out = Vec::with_capacity(files.len());
        for f in files {
            let name = f.clone();
            match self.with(move |c| c.get(&name)).and_then(|b| CheckRecord::decode(&b)) {
                Ok(c) => out.push(c),
                Err(e) => eprintln!("backups: the check {f} is not read: {e}"),
            }
        }
        Ok(out)
    }

    fn unpin(&mut self, _session: &str) -> Result<()> {
        // the commit ended the session
        Ok(())
    }

    // A bundle at a time, the client given back between: a full check reads
    // the whole backup, and nothing may wait behind that
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>> {
        let mut refs = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(len) = self.len_of(id)? {
                refs.push(StoreRef { id: *id, len: len as u64 });
            }
        }
        let bundles = self.with(|c| {
            let mut by: BTreeMap<Option<ChunkId>, Vec<StoreRef>> = BTreeMap::new();
            for r in &refs {
                by.entry(c.cat.chunks.get(&r.id).map(|l| l.bundle)).or_default().push(*r);
            }
            Ok(by)
        })?;
        let mut got: HashMap<ChunkId, ChunkCheck> = HashMap::new();
        for refs in bundles.values() {
            if self.stop.load(Ordering::Relaxed) {
                return Err(stopped());
            }
            let rb = self.with(|c| Ok(c.backup_verify(refs)))?;
            got.extend(rb.chunks.iter().map(|(r, c)| {
                let c = match c {
                    Check::Ok => ChunkCheck::Good,
                    Check::Failed(_) => ChunkCheck::Bad,
                    Check::Unknown(_) => ChunkCheck::Unknown,
                };
                (r.id, c)
            }));
        }
        Ok(ids.iter().map(|id| got.get(id).copied().unwrap_or(ChunkCheck::Missing)).collect())
    }

    // storage looks for itself, and only then stops counting on it
    fn forget(&mut self, id: &ChunkId) -> Result<()> {
        let Some(len) = self.len_of(id)? else { return Ok(()) };
        let r = StoreRef { id: *id, len: len as u64 };
        self.with(move |c| c.backup_lost(&[r]).map(drop))
    }
}

impl Sink for ClientStore {
    fn pin(&mut self, session: &str, refs: &[ChunkRef]) -> Result<Vec<bool>> {
        let s = session_id(session)?;
        self.holds(session)?;
        let r: Vec<StoreRef> = refs.iter().map(|c| StoreRef { id: c.id, len: c.len as u64 }).collect();
        let ok = self.with(move |c| c.backup_pin(s, &r))?;
        let held = self.holds(session)?;
        held.extend(refs.iter().zip(&ok).filter(|(_, k)| **k).map(|(r, _)| (r.id, r.len)));
        Ok(ok)
    }

    // one upload at a time: one that failed before is given up, and what it
    // sent is found again by its bytes until cleanup takes it
    fn begin(&mut self) -> Result<String> {
        let s = self.with(|c| c.backup_begin())?.hex();
        let before = self.upload.replace((s.clone(), HashMap::new()));
        if let Some((old, _)) = before {
            let old = session_id(&old)?;
            // one that lapsed is gone already, and any other lapses
            let _ = self.with(move |c| c.backup_abort(old));
        }
        Ok(s)
    }

    fn abort(&mut self, session: &str) -> Result<()> {
        let s = session_id(session)?;
        if self.upload.as_ref().is_some_and(|(u, _)| u == session) {
            self.upload = None;
        }
        self.with(move |c| c.backup_abort(s))
    }
}

// The engine's in-memory store as a sink, for tests
pub struct MemSink {
    pub mem: commonty_backup::store::MemStore,
    n: u64,
}

impl MemSink {
    pub fn new() -> Self {
        MemSink { mem: commonty_backup::store::MemStore::new([7; 32]), n: 0 }
    }
}

impl Default for MemSink {
    fn default() -> Self {
        Self::new()
    }
}

impl BackupStore for MemSink {
    fn name(&self, d: &[u8]) -> ChunkId { self.mem.name(d) }
    fn has(&self, id: &ChunkId) -> bool { self.mem.has(id) }
    fn put_chunk(&mut self, s: &str, d: &[u8]) -> Result<ChunkRef> { self.mem.put_chunk(s, d) }
    fn fetch(&self, id: &ChunkId, s: usize) -> Result<Option<Vec<u8>>> { self.mem.fetch(id, s) }
    fn put_record(&mut self, d: &str, t: &str, b: &[u8]) -> Result<()> { self.mem.put_record(d, t, b) }
    fn get_record(&self, d: &str, t: &str) -> Result<Vec<u8>> { self.mem.get_record(d, t) }
    fn list_records(&self, d: &str) -> Result<Vec<String>> { self.mem.list_records(d) }
    fn delete_record(&mut self, d: &str, t: &str) -> Result<()> { self.mem.delete_record(d, t) }
    fn put_check(&mut self, d: &str, t: &str, c: &CheckRecord) -> Result<()> { self.mem.put_check(d, t, c) }
    fn checks(&self, d: &str, t: &str) -> Result<Vec<CheckRecord>> { self.mem.checks(d, t) }
    fn unpin(&mut self, s: &str) -> Result<()> { self.mem.unpin(s) }
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>> { self.mem.verify_from_boxes(ids) }
    fn forget(&mut self, id: &ChunkId) -> Result<()> { self.mem.forget(id) }
}

impl Sink for MemSink {
    fn pin(&mut self, session: &str, refs: &[ChunkRef]) -> Result<Vec<bool>> {
        Ok(refs
            .iter()
            .map(|r| {
                let ok = self.mem.has(&r.id);
                if ok {
                    self.mem.pins.entry(session.to_string()).or_default().insert(r.id);
                }
                ok
            })
            .collect())
    }
    fn begin(&mut self) -> Result<String> {
        self.n += 1;
        Ok(format!("s{}", self.n))
    }
    fn abort(&mut self, session: &str) -> Result<()> {
        self.mem.unpin(session)
    }
}
