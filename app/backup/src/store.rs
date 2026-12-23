// The engine's store over the storage client (core/storage/NOTES.md,
// Backups). The client is lent for one step at a time (a chunk put, a
// record read, one try at the commit) and handed back between, so the
// window and sync never wait behind a backup (storage's Reading on the
// device rules). Records are storage's: written once at commit, which
// answers "not uploaded" until every bundle is Stored, so the commit is
// tried again with the client given back meanwhile. What the engine changes
// on a committed backup (its checks) is kept beside it, at
// `.commonty/backup-checks/`, and taken only when it differs from the
// committed record in its checks and nothing else.

use commonty_backup::snapshot::Snapshot;
use commonty_backup::store::{BackupStore, ChunkCheck, ChunkId, ChunkRef};
use commonty_backup::{Error, Result};
use commonty_storage::client::{BackupId, Check, SessionId};
use commonty_storage::catalog::ChunkRef as StoreRef;
use commonty_storage::client::Client;
use commonty_storage::crypto::Compression;
use std::collections::HashMap;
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

/// Tries `step` until it is not refused for being locked, saying so in
/// `locked` while it waits; gives up only when `stop` is set
pub fn while_locked<T>(stop: &AtomicBool, locked: &AtomicBool, poll: std::time::Duration, mut step: impl FnMut() -> std::result::Result<T, String>) -> std::result::Result<T, String> {
    loop {
        match step() {
            Err(e) if e == "locked" => {
                locked.store(true, Ordering::SeqCst);
                if stop.load(Ordering::SeqCst) {
                    locked.store(false, Ordering::SeqCst);
                    return Err("stopped while locked".into());
                }
                std::thread::sleep(poll);
            }
            other => {
                locked.store(false, Ordering::SeqCst);
                return other;
            }
        }
    }
}

pub struct ClientStore {
    lend: Lend,
    // set while the app is locked and this backup waits for the unlock
    pub locked: Arc<AtomicBool>,
    // how often a locked app is looked at again
    pub poll: std::time::Duration,
    how: Compression,
    // chunk lengths this store has seen: put, pinned, or read from a list
    lens: Mutex<HashMap<ChunkId, u32>>,
    // the chunks each session put or pinned, which its commit names
    sessions: Mutex<HashMap<String, Vec<StoreRef>>>,
    pub stop: Arc<AtomicBool>,
    // how long to wait between tries at a commit whose bundles are still going up
    pub retry: std::time::Duration,
}

fn store_err(e: impl std::fmt::Display) -> Error {
    Error::Store(e.to_string())
}

pub fn backup_id(device: &str, time: &str) -> Result<BackupId> {
    let t: u64 = time.parse().map_err(|_| Error::Refused(format!("not a backup time: {time}")))?;
    BackupId::new(device, t).map_err(store_err)
}

fn session_id(s: &str) -> Result<SessionId> {
    SessionId::parse(s).ok_or_else(|| Error::Refused("not an upload session".into()))
}

impl ClientStore {
    pub fn new(lend: Lend) -> Self {
        ClientStore {
            lend,
            locked: Arc::new(AtomicBool::new(false)),
            poll: std::time::Duration::from_millis(500),
            how: Compression::Default,
            lens: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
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
        // locked: the backup waits, holding no keys (only its session and the
        // chunk ids it has seen), and goes on by itself after the next unlock
        while_locked(&self.stop, &self.locked, self.poll, || {
            (self.lend)(&mut |c: &mut Client| {
                if let Some(f) = f.take() {
                    out = Some(f(c));
                }
            })
        })
        .map_err(Error::Store)?;
        out.ok_or_else(|| Error::Store("locked".into()))
    }

    fn learn(&self, refs: &[StoreRef]) {
        let mut l = self.lens.lock().unwrap_or_else(|e| e.into_inner());
        for r in refs {
            l.insert(r.id, r.len as u32);
        }
    }

    // a backup's chunk lengths, so its chunks can be read
    pub fn open(&self, id: &BackupId) -> Result<()> {
        let id = id.clone();
        let refs = self.with(move |c| c.backup_chunks(&id))?;
        self.learn(&refs);
        Ok(())
    }

    fn checks_path(id: &BackupId) -> String {
        format!("{CHECKS}{}/{:020}", id.device, id.time)
    }

    fn committed(&self, id: &BackupId) -> Result<Vec<u8>> {
        let id2 = id.clone();
        Ok(self.with(move |c| c.backup_get(&id2))?.body)
    }
}

// the engine's checks on a committed backup, and nothing else of it, may change
fn only_checks_differ(base: &Snapshot, new: &Snapshot) -> bool {
    let mut a = new.clone();
    a.checks = base.checks.clone();
    a.damaged = base.damaged.clone();
    a.pinned = base.pinned;
    a == *base
}

impl BackupStore for ClientStore {
    fn name(&self, data: &[u8]) -> ChunkId {
        self.with(|c| Ok(commonty_storage::pipeline::name_chunks(c.ring().naming(), data, &[(0, data.len())])[0]))
            .unwrap_or([0; 32])
    }

    fn has(&self, id: &ChunkId) -> bool {
        self.lens.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id)
    }

    fn put_chunk(&mut self, session: &str, data: &[u8]) -> Result<ChunkRef> {
        let s = session_id(session)?;
        let how = self.how.clone();
        let refs = self.with(|c| c.backup_put(s, data, &how))?;
        let [r] = refs.as_slice() else {
            return Err(Error::Store(format!("a chunk came back as {} chunks", refs.len())));
        };
        self.learn(&refs);
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).entry(session.into()).or_default().push(*r);
        Ok(ChunkRef { id: r.id, len: r.len as u32 })
    }

    fn fetch(&self, id: &ChunkId, source: usize) -> Result<Option<Vec<u8>>> {
        // storage tries every piece and box itself, and opens the chunk
        // against its keyed name; there is one source here
        if source > 0 {
            return Ok(None);
        }
        let Some(len) = self.lens.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied() else {
            return Err(Error::Missing(*id));
        };
        let r = StoreRef { id: *id, len: len as u64 };
        Ok(Some(self.with(move |c| c.read_chunk(&r))?))
    }

    fn put_record(&mut self, device: &str, time: &str, bytes: &[u8]) -> Result<()> {
        let id = backup_id(device, time)?;
        let listed = {
            let id = id.clone();
            self.with(move |c| Ok(c.backup_list().iter().any(|e| e.id == id)))?
        };
        if listed {
            // a check recorded on a committed backup
            let base = Snapshot::decode(&self.committed(&id)?)?;
            let new = Snapshot::decode(bytes)?;
            if !only_checks_differ(&base, &new) {
                return Err(Error::Refused("a committed backup changes only in its checks".into()));
            }
            let path = Self::checks_path(&id);
            let body = bytes.to_vec();
            return self.with(move |c| c.put(&path, &body).map(|_| ()));
        }
        // the commit: every chunk the session put or pinned
        let s = {
            let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.keys().find(|k| SessionId::parse(k).is_some()).cloned()
        }
        .ok_or_else(|| Error::Refused("no upload to commit".into()))?;
        let sid = session_id(&s)?;
        let chunks = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&s).cloned().unwrap_or_default();
        loop {
            let (id2, body, ch) = (id.clone(), bytes.to_vec(), chunks.clone());
            match self.with_raw(move |c| c.backup_commit(sid, &id2, &body, &ch))? {
                Ok(_) => break,
                Err(commonty_storage::Error::NotUploaded(_)) => {
                    if self.stop.load(Ordering::Relaxed) {
                        return Err(Error::Refused("stopped while the last bundles went up".into()));
                    }
                    std::thread::sleep(self.retry);
                }
                Err(e) => return Err(store_err(e)),
            }
        }
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&s);
        Ok(())
    }

    fn get_record(&self, device: &str, time: &str) -> Result<Vec<u8>> {
        let id = backup_id(device, time)?;
        let base = self.committed(&id)?;
        let path = Self::checks_path(&id);
        let Ok(later) = self.with(move |c| c.get(&path)) else { return Ok(base) };
        match (Snapshot::decode(&base), Snapshot::decode(&later)) {
            (Ok(b), Ok(l)) if only_checks_differ(&b, &l) => Ok(later),
            _ => Ok(base),
        }
    }

    fn list_records(&self, device: &str) -> Result<Vec<String>> {
        let device = device.to_string();
        self.with(move |c| Ok(c.backup_list().into_iter().filter(|e| e.id.device == device).map(|e| e.id.time.to_string()).collect()))
    }

    fn delete_record(&mut self, device: &str, time: &str) -> Result<()> {
        let id = backup_id(device, time)?;
        self.with(move |c| c.backup_delete(&id, &id.to_string()))
    }

    fn unpin(&mut self, _session: &str) -> Result<()> {
        // the commit ended the session
        Ok(())
    }

    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>> {
        let lens = self.lens.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let refs: Vec<StoreRef> = ids.iter().filter_map(|id| lens.get(id).map(|l| StoreRef { id: *id, len: *l as u64 })).collect();
        let rb = self.with(move |c| Ok(c.backup_verify(&refs)))?;
        let got: HashMap<ChunkId, bool> = rb.chunks.iter().map(|(r, c)| (r.id, *c == Check::Ok)).collect();
        Ok(ids
            .iter()
            .map(|id| match got.get(id) {
                Some(true) => ChunkCheck::Good,
                Some(false) => ChunkCheck::Bad,
                None => ChunkCheck::Missing,
            })
            .collect())
    }

    fn forget(&mut self, _id: &ChunkId) -> Result<()> {
        // the backup is marked damaged in its checks; storage drops a chunk
        // whose pieces are gone when it repairs
        Ok(())
    }
}

impl Sink for ClientStore {
    fn pin(&mut self, session: &str, refs: &[ChunkRef]) -> Result<Vec<bool>> {
        let s = session_id(session)?;
        let r: Vec<StoreRef> = refs.iter().map(|c| StoreRef { id: c.id, len: c.len as u64 }).collect();
        let r2 = r.clone();
        let ok = self.with(move |c| c.backup_pin(s, &r2))?;
        let kept: Vec<StoreRef> = r.iter().zip(&ok).filter(|(_, k)| **k).map(|(r, _)| *r).collect();
        self.learn(&kept);
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).entry(session.into()).or_default().extend(kept);
        Ok(ok)
    }

    fn begin(&mut self) -> Result<String> {
        let s = self.with(|c| c.backup_begin())?.hex();
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(s.clone(), vec![]);
        Ok(s)
    }

    fn abort(&mut self, session: &str) -> Result<()> {
        let s = session_id(session)?;
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(session);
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

#[cfg(test)]
mod locked_tests {
    use super::while_locked;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::time::Duration;

    #[test]
    fn a_backup_goes_on_by_itself_after_the_unlock() {
        let (stop, locked) = (AtomicBool::new(false), AtomicBool::new(false));
        let mut refused = 0;
        let seen = std::cell::Cell::new(false);
        let r = while_locked(&stop, &locked, Duration::from_millis(1), || {
            if refused < 3 {
                refused += 1;
                seen.set(seen.get() || locked.load(SeqCst) || refused == 1);
                Err("locked".to_string())
            } else {
                Ok(7)
            }
        });
        assert_eq!(r, Ok(7));
        assert_eq!(refused, 3);
        assert!(!locked.load(SeqCst), "the waiting is over once it goes on");
    }

    #[test]
    fn other_errors_and_a_stop_end_it() {
        let (stop, locked) = (AtomicBool::new(false), AtomicBool::new(false));
        let r: Result<(), String> = while_locked(&stop, &locked, Duration::from_millis(1), || Err("box refused".into()));
        assert_eq!(r, Err("box refused".to_string()));
        stop.store(true, SeqCst);
        let r: Result<(), String> = while_locked(&stop, &locked, Duration::from_millis(1), || Err("locked".into()));
        assert!(r.is_err());
        assert!(!locked.load(SeqCst));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_committed_backup_changes_only_in_its_checks() {
        let base = Snapshot::new("a1", "100", commonty_backup::snapshot::BackupKind::Folders);
        let mut checked = base.clone();
        checked.checks.push(commonty_backup::snapshot::CheckRecord { kind: commonty_backup::snapshot::CheckKind::Full, when: 5, ok: true, bad: vec![] });
        assert!(only_checks_differ(&base, &checked));
        let mut moved = checked.clone();
        moved.exclusions.push(b"/x".to_vec());
        assert!(!only_checks_differ(&base, &moved));
        assert!(backup_id("a1", "x").is_err());
        assert_eq!(backup_id("a1", "100").unwrap().time, 100);
    }
}
