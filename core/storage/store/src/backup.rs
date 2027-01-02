//! Storage for device backups (docs/design/device-backups.md): the chunks a
//! backup engine puts, its upload sessions (the write barrier for uploads
//! that take hours and survive a crash), its sealed records and chunk lists
//! in the member's own space, deleting and "Recently deleted", read-back
//! checks from the boxes, and sizes. core/storage/NOTES.md, Backups, has the
//! API as the engine uses it.
use super::*;
use crate::crypto::Compression;
use commonty_storage_core::waiting::{self, Watch};

// where backups live in the personal space; Files and the drive hide the
// whole `.commonty/` folder, as they do the app's settings
pub const BACKUPS: &str = ".commonty/backups/";
// an upload's chunks so far, synced, so other devices' cleanup keeps them
const UPLOADING: &str = ".commonty/backups/.uploading/";
const LIST: &str = ".chunks";
/// How long a deleted backup waits in "Recently deleted", at least: it goes when
/// a device that cleans up has watched it for that long (`waiting`)
pub const RECENTLY_DELETED: u64 = waiting::KEPT;
// an upload session nothing has touched for this long stops pinning: its
// device was lost, or the engine gave it up without saying so
pub const SESSION_LAPSE: u64 = 14 * 86_400;

const SESSIONS: &str = "backup-sessions";
// how long this device has watched each deletion wait; its own, never synced
const WATCHED: &str = "backup-deletions";
const WATCHED_MAGIC: &[u8; 8] = b"CTYBDEL1";
const SESSION_MAGIC: &[u8; 8] = b"CTYBSES1";
const LIST_MAGIC: &[u8; 8] = b"CTYBLST1";
const RECORD_MAGIC: &[u8; 8] = b"CTYBREC1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub [u8; 16]);

impl SessionId {
    pub fn hex(&self) -> String {
        hex(&self.0)
    }
    pub fn parse(s: &str) -> Option<SessionId> {
        let b = ::hex::decode(s).ok()?;
        Some(SessionId(b.try_into().ok()?))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub started: u64,
    // the last put, pin or resume; the session lapses SESSION_LAPSE after it
    pub touched: u64,
    pub chunks: usize,
}

// A backup: the device it belongs to (the engine's name for it, never a
// path) and when it was taken, seconds since 1970
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BackupId {
    pub device: String,
    pub time: u64,
}

impl BackupId {
    pub fn new(device: &str, time: u64) -> Result<BackupId, Error> {
        let ok = !device.is_empty()
            && device.len() <= 128
            && !device.starts_with('.')
            && !device.contains(['/', '\\', '\0']);
        if !ok {
            return Err(Error::Refused(format!("not a usable device name for a backup: {device:?}")));
        }
        Ok(BackupId { device: device.to_string(), time })
    }
    fn record_path(&self) -> String {
        format!("{BACKUPS}{}/{:020}", self.device, self.time)
    }
    fn list_path(&self) -> String {
        format!("{}{LIST}", self.record_path())
    }
    // a record's path back to its id; lists and uploads are not records
    fn of_record(path: &[u8]) -> Option<BackupId> {
        let rest = std::str::from_utf8(path).ok()?.strip_prefix(BACKUPS)?;
        let (device, time) = rest.split_once('/')?;
        if time.len() != 20 || !time.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        BackupId::new(device, time.parse().ok()?).ok()
    }
}

impl std::fmt::Display for BackupId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.device, self.time)
    }
}

// what the engine wrote (`body`: its snapshot record, opaque here) and what
// storage knows of the backup
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupRecord {
    pub id: BackupId,
    // distinct chunks the backup names, and their plain bytes
    pub chunks: u64,
    pub bytes: u64,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupEntry {
    pub id: BackupId,
    // when the record was committed, and when it was deleted
    pub saved: u64,
    pub deleted: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    // the boxes answered, and what they have is not the chunk
    Failed(String),
    // a box that has part of it did not answer: neither good nor bad
    Unknown(String),
}

// A read-back from the boxes: every chunk asked for, and every piece of the
// bundles they sit in that was missing or did not match its fingerprint
#[derive(Clone, Debug, Default)]
pub struct ReadBack {
    pub chunks: Vec<(ChunkRef, Check)>,
    pub bad_pieces: Vec<(Hash, u32)>,
    // pieces of which a box that should have them did not say
    pub unknown_pieces: Vec<(Hash, u32)>,
    pub bytes_read: u64,
}

impl ReadBack {
    pub fn all_ok(&self) -> bool {
        self.chunks.iter().all(|(_, c)| *c == Check::Ok)
    }
    /// Those known to be missing or altered
    pub fn failed(&self) -> Vec<Hash> {
        self.chunks.iter().filter(|(_, c)| matches!(c, Check::Failed(_))).map(|(r, _)| r.id).collect()
    }
    /// Those nothing is known of until a box that was away answers
    pub fn unknown(&self) -> Vec<Hash> {
        self.chunks.iter().filter(|(_, c)| matches!(c, Check::Unknown(_))).map(|(r, _)| r.id).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackupSize {
    pub chunks: u64,
    pub plain: u64,
    // sealed, padded bytes; and on the boxes, spares included
    pub sealed: u64,
    pub on_boxes: u64,
    // what deleting it would free on the boxes: chunks nothing else names
    pub freed: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Estimate {
    pub stored: u64,
    pub on_boxes: u64,
}

fn encode_list(refs: &[ChunkRef]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(LIST_MAGIC);
    w.u64(refs.len() as u64);
    for r in refs {
        w.raw(&r.id);
        w.u64(r.len);
    }
    w.buf
}

fn decode_list(b: &[u8]) -> Result<Vec<ChunkRef>, Error> {
    let mut r = crate::codec::Reader::new(b);
    if r.raw(8)? != LIST_MAGIC {
        return Err(Error::Corrupt("backup chunk list"));
    }
    let n = r.count(40)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(ChunkRef { id: r.hash()?, len: r.u64()? });
    }
    if !r.done() {
        return Err(Error::Corrupt("backup chunk list"));
    }
    Ok(out)
}

fn encode_record(rec: &BackupRecord, list: &Hash) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(RECORD_MAGIC);
    w.str(&rec.id.device);
    w.u64(rec.id.time);
    w.u64(rec.chunks);
    w.u64(rec.bytes);
    w.raw(list);
    w.bytes(&rec.body);
    w.buf
}

fn decode_record(b: &[u8]) -> Result<(BackupRecord, Hash), Error> {
    let mut r = crate::codec::Reader::new(b);
    if r.raw(8)? != RECORD_MAGIC {
        return Err(Error::Corrupt("backup record"));
    }
    let device = r.string()?;
    let time = r.u64()?;
    let chunks = r.u64()?;
    let bytes = r.u64()?;
    let list = r.hash()?;
    let body = r.bytes()?.to_vec();
    if !r.done() {
        return Err(Error::Corrupt("backup record"));
    }
    Ok((BackupRecord { id: BackupId { device, time }, chunks, bytes, body }, list))
}

fn sorted_refs(refs: &[ChunkRef]) -> Vec<ChunkRef> {
    let mut v = refs.to_vec();
    v.sort_by_key(|r| r.id);
    v.dedup_by(|a, b| a.id == b.id);
    v
}

// A session's file: the header and its start, then records appended as the
// upload goes (each its length, BLAKE3 and payload: when, then chunk ids).
// A crash can leave the last record torn: it is cut off before the next one
// is written (`session_append`), which would else stand behind it unread.
struct SessionLog {
    started: u64,
    touched: u64,
    ids: Vec<Hash>,
    // where the last whole record ends
    end: u64,
}

// `None`: damaged. A record that does not check with more behind it was not
// torn by a crash, and what follows it may pin chunks nobody can name
fn read_session(bytes: &[u8]) -> Option<SessionLog> {
    if bytes.len() < 16 || &bytes[..8] != SESSION_MAGIC {
        return None;
    }
    let started = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let mut log = SessionLog { started, touched: started, ids: Vec::new(), end: 16 };
    let mut at = 16;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let whole = rest.get(..40).and_then(|head| {
            let len = usize::try_from(u64::from_le_bytes(head[..8].try_into().ok()?)).ok()?;
            let payload = rest[40..].get(..len)?;
            (len >= 8 && (len - 8) % 32 == 0 && blake3::hash(payload).as_bytes() == &head[8..40]).then_some(payload)
        });
        let Some(payload) = whole else {
            // the file grew before its bytes came, or it ends in this record
            let said = rest.get(..8).and_then(|l| l.try_into().ok()).map_or(u64::MAX, u64::from_le_bytes);
            let last = said.saturating_add(40) >= rest.len() as u64 && (rest.len() < 8 || said >= 8 && (said - 8) % 32 == 0);
            return (last || rest.iter().all(|b| *b == 0)).then_some(log);
        };
        log.touched = log.touched.max(u64::from_le_bytes(payload[..8].try_into().ok()?));
        log.ids.extend(payload[8..].chunks_exact(32).map(|c| <Hash>::try_from(c).unwrap_or_default()));
        at += 40 + payload.len();
        log.end = at as u64;
    }
    Some(log)
}

fn encode_watched(w: &BTreeMap<VersionId, Watch>) -> Vec<u8> {
    let mut p = Writer::default();
    for (v, w) in w {
        for n in [v.device, v.seq, w.waited, w.last] {
            p.u64(n);
        }
    }
    [&WATCHED_MAGIC[..], &frame_record(&p.buf)].concat()
}

fn decode_watched(b: &[u8]) -> Option<BTreeMap<VersionId, Watch>> {
    let b = b.strip_prefix(WATCHED_MAGIC)?;
    let (head, payload) = b.split_at_checked(40)?;
    if payload.len() as u64 != u64::from_le_bytes(head[..8].try_into().ok()?) || payload.len() % 32 != 0 || blake3::hash(payload).as_bytes() != &head[8..] {
        return None;
    }
    let n = |r: &[u8], i: usize| r[8 * i..][..8].try_into().map_or(0, u64::from_le_bytes);
    Some(payload.chunks_exact(32).map(|r| (VersionId { device: n(r, 0), seq: n(r, 1) }, Watch { waited: n(r, 2), last: n(r, 3) })).collect())
}

impl Client {
    fn sessions_dir(&self) -> PathBuf {
        self.dir.join(SESSIONS)
    }

    fn session_path(&self, s: &SessionId) -> PathBuf {
        self.sessions_dir().join(s.hex())
    }

    fn read_session(&self, s: &SessionId) -> Result<SessionLog, Error> {
        // none only when there is no such file; a file that cannot be read is an error
        let bytes = crate::kept::read(&self.session_path(s))?.ok_or_else(|| Error::NotFound(format!("backup upload {}", s.hex())))?;
        read_session(&bytes).ok_or(Error::Corrupt("backup upload session"))
    }

    fn lapsed(&self, log: &SessionLog) -> bool {
        log.touched.saturating_add(SESSION_LAPSE) <= self.now()
    }

    // a live session's log, refusing one that lapsed
    fn live_session(&self, s: &SessionId) -> Result<SessionLog, Error> {
        let log = self.read_session(s)?;
        if self.lapsed(&log) {
            return Err(Error::Refused(format!(
                "backup upload {} was left too long and no longer holds its chunks: start again",
                s.hex()
            )));
        }
        Ok(log)
    }

    // Pins `ids` for the session, on the disk before anything relies on
    // them: the write barrier, as `put` pins, kept in a file of its own so
    // it lasts as long as the upload and through a crash. Written where the
    // last whole record ends, over what a crash or a full disk left there
    fn session_append(&self, s: &SessionId, log: &mut SessionLog, ids: &[Hash]) -> Result<(), Error> {
        let now = self.now();
        let mut p = Writer::default();
        p.u64(now);
        for id in ids {
            p.raw(id);
        }
        let rec = frame_record(&p.buf);
        let mut f = OpenOptions::new().write(true).open(self.session_path(s))?;
        f.set_len(log.end)?;
        f.seek(SeekFrom::Start(log.end))?;
        f.write_all(&rec)?;
        f.sync_all()?;
        log.end += rec.len() as u64;
        log.touched = log.touched.max(now);
        log.ids.extend_from_slice(ids);
        Ok(())
    }

    // this device's session files (named by their ids): none when the folder is not there yet; a
    // folder that cannot be read is an error, never "no sessions"
    fn session_files(&self) -> Result<Vec<PathBuf>, Error> {
        let dir = match fs::read_dir(self.sessions_dir()) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for e in dir {
            let e = e?;
            // only session files: anything else in the folder (a write in
            // progress, a lock) is not a session
            if e.file_name().to_str().and_then(SessionId::parse).is_some() {
                out.push(e.path());
            }
        }
        Ok(out)
    }

    // every chunk pinned by a session of this device that has not lapsed. A
    // session that cannot be read is an error: cleanup then frees nothing,
    // until the session is given up (`backup_abort`) or its file is old enough
    pub(super) fn session_pins(&self) -> Result<Vec<Hash>, Error> {
        let mut out = Vec::new();
        for path in self.session_files()? {
            // gone since the folder was listed: its session ended
            let Some(bytes) = crate::kept::read(&path)? else { continue };
            match read_session(&bytes) {
                Some(log) if !self.lapsed(&log) => out.extend(log.ids),
                Some(_) => {}
                None if self.untouched(&path) => {}
                None => return Err(Error::Corrupt("backup upload session")),
            }
        }
        Ok(out)
    }

    // a damaged session's file, not written to for SESSION_LAPSE as the disk
    // has it: its records no longer say
    fn untouched(&self, path: &Path) -> bool {
        let written = fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        written.is_some_and(|t| t.as_secs().saturating_add(SESSION_LAPSE) <= self.now())
    }

    /// Starts an upload session: every chunk put or pinned through it is
    /// kept from cleanup, on every device, until it is committed or aborted,
    /// across crashes and restarts, as long as something touches it within
    /// SESSION_LAPSE.
    pub fn backup_begin(&mut self) -> Result<SessionId, Error> {
        let id = SessionId(random_bytes()?);
        fs::create_dir_all(self.sessions_dir())?;
        let mut head = SESSION_MAGIC.to_vec();
        head.extend_from_slice(&self.now().to_le_bytes());
        // in this client's turn to write, as the rest of its folder
        let _turn = self.dir.writing()?;
        crate::boxes::atomic_write(&self.sessions_dir(), &id.hex(), &head, None)?;
        Ok(id)
    }

    /// This device's upload sessions, as left by a crash or a pause: the
    /// engine resumes or aborts each
    pub fn backup_sessions(&self) -> Result<Vec<Session>, Error> {
        let mut out = Vec::new();
        for path in self.session_files()? {
            let Some(id) = path.file_name().and_then(|n| n.to_str()).and_then(SessionId::parse) else { continue };
            let log = match self.read_session(&id) {
                Ok(l) => l,
                // gone since listed, or torn at its header: nothing to resume
                Err(Error::NotFound(_) | Error::Corrupt(_)) => continue,
                Err(e) => return Err(e),
            };
            let mut ids = log.ids.clone();
            ids.sort_unstable();
            ids.dedup();
            out.push(Session { id, started: log.started, touched: log.touched, chunks: ids.len() });
        }
        out.sort_by_key(|s| s.started);
        Ok(out)
    }

    /// Takes up a session again after a pause or a crash; refused once it
    /// has lapsed (start a new one: dedup skips whatever is still stored)
    pub fn backup_resume(&mut self, s: SessionId) -> Result<Session, Error> {
        let mut log = self.live_session(&s)?;
        self.session_append(&s, &mut log, &[])?;
        let mut ids = log.ids;
        ids.sort_unstable();
        ids.dedup();
        Ok(Session { id: s, started: log.started, touched: self.now(), chunks: ids.len() })
    }

    /// A stream cut into chunks with storage's FastCDC, named with the
    /// space's naming key, pinned to the session, deduplicated against the
    /// space's own index (never another space's), and the new ones
    /// compressed as `how` says and sealed into bundles. Returns the stream's
    /// chunks in order.
    pub fn backup_put(&mut self, s: SessionId, mut reader: impl Read, how: &Compression) -> Result<Vec<ChunkRef>, Error> {
        let mut log = self.live_session(&s)?;
        let mut refs = Vec::new();
        let mut buf = vec![0u8; pipeline::SEGMENT];
        loop {
            let mut filled = 0;
            while filled < buf.len() {
                let n = reader.read(&mut buf[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 {
                break;
            }
            let data = &buf[..filled];
            let cuts = pipeline::cut(data);
            let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
            // pinned before the dedup check: cleanup cannot take a chunk this
            // backup reuses
            self.session_append(&s, &mut log, &ids)?;
            let prepared = {
                let known = |id: &Hash| self.has_chunk(id);
                pipeline::prepare_with(data, &cuts, &ids, &known, how)?
            };
            refs.extend(self.append_chunks(prepared)?);
            if filled < buf.len() {
                break;
            }
        }
        if !self.pending.is_empty() {
            self.commit_log()?;
        }
        Ok(refs)
    }

    /// Pins chunks the backup reuses without reading them again (a file the
    /// parent backup holds unchanged). Says, per chunk, whether it is still
    /// stored: one that is not must be put again.
    pub fn backup_pin(&mut self, s: SessionId, refs: &[ChunkRef]) -> Result<Vec<bool>, Error> {
        let mut log = self.live_session(&s)?;
        let ids: Vec<Hash> = refs.iter().map(|r| r.id).collect();
        self.session_append(&s, &mut log, &ids)?;
        Ok(refs
            .iter()
            .map(|r| self.has_chunk(&r.id) && self.cat.chunks.get(&r.id).is_some_and(|l| l.plain as u64 == r.len))
            .collect())
    }

    /// The session's chunks so far, written as a list in the space, so the
    /// next sync tells every device's cleanup of them. Call it before each
    /// sync of a long upload; a crash between costs nothing (this device
    /// keeps the chunks from its own file meanwhile).
    pub fn backup_checkpoint(&mut self, s: SessionId) -> Result<(), Error> {
        let mut log = self.live_session(&s)?;
        let refs: Vec<ChunkRef> = sorted_refs(
            &log.ids
                .iter()
                .filter_map(|id| self.cat.chunks.get(id).map(|l| ChunkRef { id: *id, len: l.plain as u64 }))
                .collect::<Vec<_>>(),
        );
        let path = format!("{UPLOADING}{}{LIST}", s.hex());
        let bytes = encode_list(&refs);
        let chunks = self.put_file_chunks(&s, &mut log, &bytes)?;
        let made = self.stage_version(&path, chunks, bytes.len() as u64, false)?;
        self.commit_new(&[made])
    }

    /// Ends a session without a backup: its pins and its synced list go
    pub fn backup_abort(&mut self, s: SessionId) -> Result<(), Error> {
        if !self.session_path(&s).exists() {
            return Err(Error::NotFound(format!("backup upload {}", s.hex())));
        }
        self.forget_upload(&s)?;
        fs::remove_file(self.session_path(&s))?;
        Ok(())
    }

    fn forget_upload(&mut self, s: &SessionId) -> Result<(), Error> {
        let path = format!("{UPLOADING}{}{LIST}", s.hex());
        let ids: Vec<VersionId> = self.cat.index.versions.of_path(path.as_bytes()).iter().map(|v| v.id).collect();
        if !ids.is_empty() {
            self.change(|cat| cat.index.forget(&ids))?;
        }
        Ok(())
    }

    // a small file's chunks (a record or a list), pinned to the session, put
    // like any file
    fn put_file_chunks(&mut self, s: &SessionId, log: &mut SessionLog, data: &[u8]) -> Result<Vec<ChunkRef>, Error> {
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        self.session_append(s, log, &ids)?;
        let prepared = {
            let known = |id: &Hash| self.has_chunk(id);
            pipeline::prepare(data, &cuts, &ids, &known)?
        };
        self.append_chunks(prepared)
    }

    // the chunk's bundle has its pieces on boxes (storage.md: Stored)
    fn chunk_stored(&self, id: &Hash) -> bool {
        self.cat.chunks.get(id).is_some_and(|l| {
            self.cat
                .bundles
                .get(&l.bundle)
                .is_some_and(|b| b.state == BundleState::Stored && b.stripe.is_some())
        })
    }

    // a version staged for the next log record, as `commit` makes one
    fn stage_version(&mut self, path: &str, refs: Vec<ChunkRef>, size: u64, deleted: bool) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let content = self.manifest_hash(&refs);
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs.into());
        let parent = self.head_of(&path).map(|v| v.id);
        let id = self.cat.next_id();
        let v = Version {
            id,
            path: path.into_bytes(),
            parent,
            content,
            size,
            time: self.now(),
            deleted,
        };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        Ok(id)
    }

    fn exists_ever(&self, path: &str) -> bool {
        self.cat.index.versions.of_path(path.as_bytes())
            .iter()
            .any(|v| !contains_id(&self.cat.index.forgotten, &v.id))
    }

    /// Commits a backup: `chunks` (every chunk it names, each pinned by the
    /// session) must all be Stored on the boxes, and its record and chunk
    /// list too; only then are both written, in one log record, and the
    /// backup listed. Before that nothing lists it. With the app's uploader
    /// (upload_elsewhere) this answers NotUploaded until the bundles are up:
    /// call it again then. Ends the session.
    pub fn backup_commit(&mut self, s: SessionId, id: &BackupId, body: &[u8], chunks: &[ChunkRef]) -> Result<BackupRecord, Error> {
        let mut log = self.live_session(&s)?;
        let id = BackupId::new(&id.device, id.time)?;
        if self.exists_ever(&id.record_path()) || self.exists_ever(&id.list_path()) {
            return Err(Error::Refused(format!("a backup {id} exists already")));
        }
        let refs = sorted_refs(chunks);
        let pinned: HashSet<Hash> = log.ids.iter().copied().collect();
        if let Some(r) = refs.iter().find(|r| !pinned.contains(&r.id)) {
            return Err(Error::Refused(format!("chunk {} was not pinned by this upload", &hex(&r.id)[..12])));
        }
        for r in &refs {
            match self.cat.chunks.get(&r.id) {
                Some(l) if l.plain as u64 == r.len => {}
                Some(_) => return Err(Error::Corrupt("a backup chunk's length does not match")),
                // not one that waits for its upload: waiting would never end
                None => return Err(Error::Refused(format!("chunk {} of this backup is no longer kept: back up again", &hex(&r.id)[..12]))),
            }
        }
        let list = encode_list(&refs);
        let rec = BackupRecord {
            id: id.clone(),
            chunks: refs.len() as u64,
            bytes: refs.iter().map(|r| r.len).sum(),
            body: body.to_vec(),
        };
        let record = encode_record(&rec, blake3::hash(&list).as_bytes());
        let list_refs = self.put_file_chunks(&s, &mut log, &list)?;
        let record_refs = self.put_file_chunks(&s, &mut log, &record)?;
        if !self.upload_elsewhere {
            self.flush()?;
        }
        let waiting = refs
            .iter()
            .chain(&list_refs)
            .chain(&record_refs)
            .filter(|r| !self.chunk_stored(&r.id))
            .count();
        if waiting > 0 {
            // the last small pieces sit in a bundle nobody has closed: the
            // commit closes it itself and tells the sender (sync-on-save,
            // writes.rs), so it waits on the upload and not on the clock sync
            self.seal_open()?;
            if self.pending.is_empty() {
                self.note_write()?;
            } else {
                self.commit_log()?;
            }
            return Err(Error::NotUploaded(format!("{waiting} chunks of backup {id}")));
        }
        let made = [
            self.stage_version(&id.list_path(), list_refs, list.len() as u64, false)?,
            self.stage_version(&id.record_path(), record_refs, record.len() as u64, false)?,
        ];
        self.commit_new(&made)?;
        self.forget_upload(&s)?;
        fs::remove_file(self.session_path(&s))?;
        Ok(rec)
    }

    // every backup record path's newest version, and its list's
    fn backup_heads(&self) -> Vec<(BackupId, Version, Option<Version>)> {
        let p = BACKUPS.as_bytes();
        let vs = &self.cat.index.versions;
        let mut seen: BTreeSet<Vec<u8>> = BTreeSet::new();
        let mut out = Vec::new();
        for v in vs.iter().skip_while(|x| x.path.as_slice() < p) {
            if !v.path.starts_with(p) {
                break;
            }
            if !seen.insert(v.path.clone()) {
                continue;
            }
            let Some(id) = BackupId::of_record(&v.path) else { continue };
            let Some(head) = self.head_of(&id.record_path()).cloned() else { continue };
            let list = self.head_of(&id.list_path()).cloned();
            out.push((id, head, list));
        }
        out
    }

    /// The committed backups, newest first, from the device's own catalog
    /// (nothing is read): a record whose list is missing or deleted is not
    /// a backup
    pub fn backup_list(&self) -> Vec<BackupEntry> {
        let mut out: Vec<BackupEntry> = self
            .backup_heads()
            .into_iter()
            .filter(|(_, head, list)| !head.deleted && list.as_ref().is_some_and(|l| !l.deleted))
            .map(|(id, head, _)| BackupEntry { id, saved: head.time, deleted: None })
            .collect();
        out.sort_by(|a, b| (b.id.time, &b.id.device).cmp(&(a.id.time, &a.id.device)));
        out
    }

    /// "Recently deleted": deleted backups still within RECENTLY_DELETED,
    /// whose chunks cleanup keeps; newest deletion first
    pub fn backup_deleted(&self) -> Vec<BackupEntry> {
        let mut out: Vec<BackupEntry> = self
            .backup_heads()
            .into_iter()
            .filter(|(id, head, _)| head.deleted && self.last_kept(&id.record_path()).is_some())
            .map(|(id, head, _)| {
                let saved = self.last_kept(&id.record_path()).map_or(0, |v| v.time);
                BackupEntry { id, saved, deleted: Some(head.time) }
            })
            .collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.deleted));
        out
    }

    // the newest version of `path` that is not a deletion
    fn last_kept(&self, path: &str) -> Option<&Version> {
        self.cat.index.versions.of_path(path.as_bytes())
            .into_iter()
            .filter(|v| !v.deleted && !contains_id(&self.cat.index.forgotten, &v.id))
            .max_by_key(|v| (v.time, v.id.device, v.id.seq))
    }

    /// A backup's record, read and checked against its id and its list
    pub fn backup_get(&self, id: &BackupId) -> Result<BackupRecord, Error> {
        let (rec, list_hash) = self.read_backup(id)?;
        let list = self.read_list(id)?;
        if blake3::hash(&encode_list(&list)).as_bytes() != &list_hash {
            return Err(Error::Tampered("a backup's chunk list is not the one its record names"));
        }
        Ok(rec)
    }

    fn read_backup(&self, id: &BackupId) -> Result<(BackupRecord, Hash), Error> {
        let v = self
            .last_kept(&id.record_path())
            .ok_or_else(|| Error::NotFound(format!("backup {id}")))?;
        let (rec, list) = decode_record(&self.read_version(v)?)?;
        if rec.id != *id {
            return Err(Error::Tampered("a backup record names another backup"));
        }
        Ok((rec, list))
    }

    fn read_list(&self, id: &BackupId) -> Result<Vec<ChunkRef>, Error> {
        let v = self
            .last_kept(&id.list_path())
            .ok_or_else(|| Error::NotFound(format!("backup {id}")))?;
        decode_list(&self.read_version(v)?)
    }

    /// Every chunk the backup names (its chunk list), sorted by id
    pub fn backup_chunks(&self, id: &BackupId) -> Result<Vec<ChunkRef>, Error> {
        self.read_list(id)
    }

    /// Deletes a backup deliberately: `confirm` is its id as shown
    /// ("device/time"), typed again. Written as deletions that sync, so no
    /// other device brings it back; it waits in "Recently deleted" for
    /// RECENTLY_DELETED with its chunks kept.
    pub fn backup_delete(&mut self, id: &BackupId, confirm: &str) -> Result<(), Error> {
        if confirm != id.to_string() {
            return Err(Error::Refused("deleting a backup needs its name typed again to confirm".into()));
        }
        if !self.backup_list().iter().any(|e| e.id == *id) {
            return Err(Error::NotFound(format!("backup {id}")));
        }
        let made = [self.stage_version(&id.record_path(), vec![], 0, true)?, self.stage_version(&id.list_path(), vec![], 0, true)?];
        self.commit_new(&made)?;
        // its days are counted from here on, or from the next sync
        let _ = self.watch_deleted();
        Ok(())
    }

    /// Brings a backup back from "Recently deleted": while it is there, all of
    /// it is, whatever a clock says
    pub fn backup_undelete(&mut self, id: &BackupId) -> Result<(), Error> {
        if !self.backup_deleted().iter().any(|e| e.id == *id) {
            return Err(Error::NotFound(format!("recently deleted backup {id}")));
        }
        let mut staged = Vec::new();
        for path in [id.list_path(), id.record_path()] {
            let v = self.last_kept(&path).cloned().ok_or(Error::Corrupt("a deleted backup lost its versions"))?;
            let refs = self.cat.manifests.get(&v.content).map(|r| r.to_vec()).ok_or(Error::Corrupt("manifest"))?;
            staged.push((path, refs, v.size));
        }
        let made = staged.into_iter().map(|(path, refs, size)| self.stage_version(&path, refs, size, false)).collect::<Result<Vec<_>, _>>()?;
        self.commit_new(&made)
    }

    // the deletions this device has watched, and for how long. A file that does
    // not check is as none: the days are counted anew, so nothing goes sooner
    fn watched(&self) -> Result<BTreeMap<VersionId, Watch>, Error> {
        Ok(crate::kept::read(&self.dir.join(WATCHED))?.and_then(|b| decode_watched(&b)).unwrap_or_default())
    }

    /// One more look at the backups that wait in "Recently deleted"; each sync
    /// takes one
    pub(super) fn watch_deleted(&self) -> Result<(), Error> {
        self.look_at_deleted().map(drop)
    }

    // which deletions have waited long enough, by this device's watch and by
    // the date they carry
    fn look_at_deleted(&self) -> Result<BTreeSet<VersionId>, Error> {
        let waiting: BTreeMap<VersionId, u64> = self.backup_heads().into_iter().filter(|(_, head, _)| head.deleted).map(|(_, head, _)| (head.id, head.time)).collect();
        let before = if waiting.is_empty() && !self.dir.join(WATCHED).exists() { return Ok(BTreeSet::new()) } else { self.watched()? };
        let now = self.now();
        let after: BTreeMap<VersionId, Watch> = waiting.keys().map(|id| (*id, before.get(id).map_or(waiting::first_look(now), |w| waiting::look(w, now)))).collect();
        // written when it says something new: an hour more is little of 30
        // days, and a device that syncs all day writes no more than that
        let news = !after.keys().eq(before.keys()) || after.iter().any(|(id, w)| before.get(id).is_none_or(|b| w.last < b.last || w.last - b.last >= 3600));
        if news && !self.copy {
            crate::boxes::atomic_write(&self.dir, WATCHED, &encode_watched(&after), None)?;
        }
        Ok(after.into_iter().filter(|(id, w)| waiting::goes(w, waiting[id], now)).map(|(id, _)| id).collect())
    }

    // Forgets backups that waited in "Recently deleted" for long enough, and
    // synced lists of uploads that lapsed, so cleanup may free their chunks;
    // returns how many backups went. `heard`: the sync just before took in what
    // every other device wrote. Without it another device may have put a backup
    // back, or gone on with an upload, and none of theirs goes.
    pub(super) fn backup_expire(&mut self, heard: bool) -> Result<usize, Error> {
        let now = self.now();
        let mut gone: Vec<VersionId> = Vec::new();
        let mut n = 0;
        let over = self.look_at_deleted()?;
        for (id, head, _) in self.backup_heads() {
            if heard && over.contains(&head.id) {
                for path in [id.record_path(), id.list_path()] {
                    gone.extend(self.cat.index.versions.of_path(path.as_bytes()).iter().map(|v| v.id));
                }
                n += 1;
            }
        }
        let p = UPLOADING.as_bytes();
        let mine: BTreeSet<String> = self.backup_sessions()?.into_iter().map(|s| s.id.hex()).collect();
        let mut newest: BTreeMap<Vec<u8>, (u64, Vec<VersionId>)> = BTreeMap::new();
        for v in self.cat.index.versions.iter().filter(|v| v.path.starts_with(p)) {
            let e = newest.entry(v.path.clone()).or_default();
            e.0 = e.0.max(v.time);
            e.1.push(v.id);
        }
        for (path, (time, ids)) in newest {
            let own = std::str::from_utf8(&path[p.len()..])
                .ok()
                .and_then(|n| n.strip_suffix(LIST))
                .is_some_and(|h| mine.contains(h));
            // this device's own sessions lapse by their files (backup_abort
            // and lapsing take them); another device's list by its last write
            if heard && !own && time.saturating_add(SESSION_LAPSE) <= now {
                gone.extend(ids);
            }
        }
        let lapsed: Vec<SessionId> = self
            .backup_sessions()?
            .into_iter()
            .filter(|s| s.touched.saturating_add(SESSION_LAPSE) <= now)
            .map(|s| s.id)
            .collect();
        for s in lapsed {
            self.forget_upload(&s)?;
            let _ = fs::remove_file(self.session_path(&s));
        }
        for path in self.session_files()? {
            let damaged = crate::kept::read(&path)?.is_some_and(|b| read_session(&b).is_none());
            if damaged && self.untouched(&path) {
                let _ = fs::remove_file(&path);
            }
        }
        gone.retain(|v| !contains_id(&self.cat.index.forgotten, v));
        if !gone.is_empty() {
            self.change(|cat| cat.index.forget(&gone))?;
        }
        Ok(n)
    }

    // Every chunk any backup names: the lists of every version not
    // forgotten under the backups folder (committed, recently deleted, and
    // uploads in flight on any device), read again each time, never counted.
    // A list that cannot be read is an error: cleanup then frees nothing.
    pub(super) fn backups_chunks(&self) -> Result<Vec<Hash>, Error> {
        let p = BACKUPS.as_bytes();
        let mut out = Vec::new();
        for v in &self.cat.index.versions {
            if !v.path.starts_with(p) || !v.path.ends_with(LIST.as_bytes()) || v.deleted {
                continue;
            }
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            out.extend(decode_list(&self.read_version(v)?)?.into_iter().map(|r| r.id));
        }
        Ok(out)
    }

    /// Reads chunks back from the boxes, never from this device's cache:
    /// every piece of each bundle they sit in fetched and checked against
    /// its signed fingerprint, the bundle decoded from the pieces that
    /// check out, and each chunk opened and held to its keyed name (for
    /// personal storage the commitment to its plaintext and key). Missing
    /// or bad pieces are reported even when the chunk still decodes. A box
    /// that does not answer makes nothing bad: what hangs on it is Unknown.
    pub fn backup_verify(&self, chunks: &[ChunkRef]) -> ReadBack {
        let mut out = ReadBack::default();
        let mut by_bundle: BTreeMap<Hash, Vec<(ChunkRef, ChunkLoc)>> = BTreeMap::new();
        for r in sorted_refs(chunks) {
            match self.cat.chunks.get(&r.id) {
                Some(l) if l.plain as u64 == r.len => by_bundle.entry(l.bundle).or_default().push((r, *l)),
                Some(_) => out.chunks.push((r, Check::Failed("length does not match".into()))),
                None => out.chunks.push((r, Check::Failed("not stored".into()))),
            }
        }
        for (bundle, list) in by_bundle {
            let fail = |out: &mut ReadBack, why: String| {
                for (r, _) in &list {
                    out.chunks.push((*r, Check::Failed(why.clone())));
                }
            };
            let Some(rec) = self.cat.bundles.get(&bundle) else {
                fail(&mut out, "its bundle is gone".into());
                continue;
            };
            let Some(stripe) = rec.stripe.as_ref().filter(|_| rec.state == BundleState::Stored) else {
                fail(&mut out, "not uploaded".into());
                continue;
            };
            let stripe = self.freshest_stripe(stripe);
            let (k, m) = (stripe.k as usize, stripe.m as usize);
            let behind = crate::boxes::behind();
            let asked: Vec<_> = (0..stripe.n()).into_par_iter().map(|i| crate::boxes::as_behind(behind, || self.ask_piece(&stripe, i))).collect();
            let mut unknown = 0;
            for (i, p) in asked.iter().enumerate() {
                match p {
                    Ok(p) => out.bytes_read += p.len() as u64,
                    Err(NoPiece::Bad) => out.bad_pieces.push((bundle, i as u32)),
                    Err(NoPiece::Unknown) => {
                        unknown += 1;
                        out.unknown_pieces.push((bundle, i as u32));
                    }
                }
            }
            let pieces: Vec<Option<Vec<u8>>> = asked.into_iter().map(Result::ok).collect();
            let have = pieces.iter().flatten().count();
            if have < k && have + unknown >= k {
                let why = format!("only {have} of the {k} pieces needed could be read, {unknown} could not be asked for");
                out.chunks.extend(list.iter().map(|(r, _)| (*r, Check::Unknown(why.clone()))));
                continue;
            }
            if have < k {
                fail(&mut out, format!("only {have} of the {k} pieces needed could be read"));
                continue;
            }
            let bytes = match erasure::restore(&pieces, k, m, stripe.piece_len as usize) {
                Ok(all) => erasure::join(&all, k, stripe.len as usize),
                Err(e) => {
                    fail(&mut out, e.to_string());
                    continue;
                }
            };
            let gen_key = self.ring.gen(rec.gen).map(|g| g.data);
            for (r, l) in &list {
                let check = (|| {
                    let start = l.offset as usize;
                    let mut sealed = bytes
                        .get(start..start + l.sealed as usize)
                        .ok_or(Error::Corrupt("chunk beyond its bundle"))?
                        .to_vec();
                    let key = match &l.key {
                        Some(k) => *k,
                        None => *gen_key.as_ref().map_err(|_| Error::Corrupt("generation"))?,
                    };
                    let mut plain = vec![0u8; r.len as usize];
                    crypto::open_chunk(&key, self.ring.naming(), &r.id, &mut sealed, &mut plain)
                })();
                out.chunks.push((*r, match check {
                    Ok(()) => Check::Ok,
                    Err(e) => Check::Failed(e.to_string()),
                }));
            }
        }
        out
    }

    /// Chunks a check found bad: the bundles they sit in are read back once
    /// more, and one in which they are lost is not counted on any more, so
    /// whoever puts those bytes again, on any device, sends them again, and
    /// every backup that names them is whole again. What this device still has
    /// a good copy of, of all that sits there, goes up again by itself, as any
    /// save does. It is the mark cleanup
    /// uses, without this device's word for it: nothing is deleted while
    /// anything still names a chunk there. A box that does not answer marks
    /// nothing. Returns how many bundles were marked.
    pub fn backup_lost(&mut self, chunks: &[ChunkRef]) -> Result<usize, Error> {
        let at = |c: &Self, r: &ChunkRef| c.cat.chunks.get(&r.id).filter(|l| l.plain as u64 == r.len).map(|l| l.bundle);
        let counted: Vec<ChunkRef> = chunks
            .iter()
            .filter(|r| at(self, r).is_some_and(|b| self.cat.bundles.get(&b).is_some_and(|b| b.state == BundleState::Stored) && !self.cat.condemned.contains_key(&b)))
            .copied()
            .collect();
        if counted.is_empty() {
            return Ok(0);
        }
        let lost: BTreeSet<Hash> = self
            .backup_verify(&counted)
            .chunks
            .iter()
            .filter(|(_, c)| matches!(c, Check::Failed(_)))
            .filter_map(|(r, _)| at(self, r))
            .collect();
        for b in &lost {
            let there: Vec<Hash> = self.cat.bundles.get(b).map(|rec| rec.chunks.iter().map(|c| c.id).collect()).unwrap_or_default();
            // each opened before it counts; one that does not is not here
            let good = there
                .iter()
                .filter(|id| self.cat.chunks.get(*id).is_some_and(|l| l.bundle == *b))
                .filter_map(|id| self.to_move(id, false).ok())
                .map(|(id, loc, sealed)| pipeline::Prepared { id, len: loc.plain as usize, sealed: Some(sealed), key: loc.key })
                .collect();
            self.write_chunks(good)?;
        }
        if !lost.is_empty() {
            self.change(|cat| {
                for b in &lost {
                    cat.condemned.entry(*b).or_default();
                }
            })?;
        }
        Ok(lost.len())
    }

    /// What a backup takes, and what deleting it would free (chunks no file,
    /// pin or other backup names; reads every other backup's list)
    pub fn backup_size(&self, id: &BackupId) -> Result<BackupSize, Error> {
        let refs = self.read_list(id)?;
        let mut others = self.versions_chunks();
        others.extend(self.pinned_chunks());
        others.extend(self.session_pins()?);
        for e in self.backup_list().into_iter().chain(self.backup_deleted()) {
            if e.id != *id {
                others.extend(self.read_list(&e.id)?.into_iter().map(|r| r.id));
            }
        }
        // the record's and list's own chunks are named by their versions
        let others: HashSet<Hash> = others.into_iter().collect();
        let mut size = BackupSize { chunks: refs.len() as u64, ..BackupSize::default() };
        for r in &refs {
            size.plain += r.len;
            let Some(l) = self.cat.chunks.get(&r.id) else { continue };
            let factor = self
                .cat
                .bundles
                .get(&l.bundle)
                .and_then(|b| b.stripe.as_ref())
                .map_or((1, 0), |s| (s.k as u64, s.m as u64));
            let on_boxes = (l.sealed as u64).saturating_mul(factor.0 + factor.1) / factor.0.max(1);
            size.sealed += l.sealed as u64;
            size.on_boxes += on_boxes;
            if !others.contains(&r.id) {
                size.freed += on_boxes;
            }
        }
        Ok(size)
    }

    /// The likely stored size of `plain` bytes of new data, from a sample of
    /// it (the doc's 64 random megabytes) compressed as `how` would, chunk
    /// by chunk, and what that takes on the boxes at the backups folder's
    /// ratio, spares included. Dedup is not counted: a first backup
    /// assumes none.
    pub fn backup_estimate(&self, plain: u64, sample: &[u8], how: &Compression) -> Estimate {
        let cuts = pipeline::cut(sample);
        let stored_sample: u64 = cuts
            .par_iter()
            .map(|&(o, l)| {
                let body = crypto::compressed(&sample[o..o + l], how).map_or(l, |b| b.len());
                (crypto::padded_len(body) + crypto::OVERHEAD) as u64
            })
            .sum();
        let stored = if sample.is_empty() {
            plain
        } else {
            (plain as u128 * stored_sample as u128 / sample.len() as u128) as u64
        };
        let (k, m) = ratio_for(&self.cat.rules(), BACKUPS.as_bytes());
        Estimate { stored, on_boxes: (stored as u128 * (k + m) as u128 / k.max(1) as u128) as u64 }
    }

    // Whether this device may acknowledge a cleanup mark on `bundle`: never
    // while something it knows of, its own upload sessions and every
    // backup's list included, still has a chunk living there. A device that
    // cannot read a list acknowledges nothing.
    pub(super) fn acks(&self, unacked: &[Hash]) -> Vec<Hash> {
        if unacked.is_empty() {
            return vec![];
        }
        let Ok(live) = self.live_chunks() else { return vec![] };
        unacked
            .iter()
            .filter(|b| {
                self.cat.bundles.get(*b).is_none_or(|rec| {
                    !rec.chunks.iter().any(|c| {
                        live.binary_search(&c.id).is_ok() && self.cat.chunks.get(&c.id).is_some_and(|l| l.bundle == **b)
                    })
                })
            })
            .copied()
            .collect()
    }
}
