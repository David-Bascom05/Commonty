use crate::boxes::{atomic_write, DirStore, Faults, PieceStore};
use crate::catalog::{
    log_header, log_record, read_log, BoxRec, BundleRec, BundleState, Catalog, ChunkLoc, ChunkRef,
    Entry, Setting,
};
use crate::codec::Writer;
use crate::crypto::{self, chunk_id, open, random_bytes, seal};
use crate::erasure;
use crate::keys::Keys;
use crate::piece::{self, Header};
use crate::pipeline::{self, BUNDLE_TARGET};
use crate::repair::{self, Fleet};
use crate::stripe::{hex, parse_stripe_name, piece_name, stripe_name, Stripe};
use crate::Error;
use commonty_storage_core::durable::Holder;
use commonty_storage_core::gc::{bundle_fate, BundleFate};
use commonty_storage_core::history::{thin, Policy, DEFAULT_THIN};
use commonty_storage_core::index::{
    compare_version, conflict_name, contains_id, forget, listing, Version, VersionId,
};
use commonty_storage_core::order::{compare_bytes, Hash};
use commonty_storage_core::place::{
    choose, roomy_disks, spread, up_boxes, up_disks, up_regions, Place, Spread,
};
use commonty_storage_core::ratio::{
    self, effective_ratio, in_folder, ratio_for, valid_ratio, Step,
};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// files above this size thin their history by default (docs/design/storage.md)
pub const LARGE_FILE: u64 = 8 * 1024 * 1024;
// how long a pin holds if its save never finishes (a crash)
pub const PIN_FOR: u64 = 86_400;
// the log is folded into a fresh catalog once it grows past this
pub const LOG_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    // the name to show and to ask for: the path, or its conflict name
    pub name: String,
    pub path: String,
    pub version: VersionId,
    pub size: u64,
    pub time: u64,
    pub conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub version: VersionId,
    pub time: u64,
    pub size: u64,
    pub deleted: bool,
    pub device: String,
}

#[derive(Clone, Debug, Default)]
pub struct FlushReport {
    pub uploaded: usize,
    pub migrated: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    pub devices: usize,
    pub published: usize,
    pub flush: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GcReport {
    pub condemned: usize,
    pub deleted: usize,
    pub waiting_for_devices: usize,
    pub worth_repacking: usize,
}

#[derive(Clone, Debug)]
pub struct BoxStatus {
    pub rec: BoxRec,
    pub up: bool,
    pub free: u64,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub boxes: Vec<BoxStatus>,
    pub files: usize,
    pub stored_bundles: usize,
    pub pending_bundles: usize,
    // the weakest stripe's spread: what the owner can count on
    pub worst: Option<Spread>,
    pub ratios: Vec<RatioLine>,
    pub warnings: Vec<String>,
}

// a target ratio, the folders that ask for it, and how many bundles are
// stored at which effective ratio
#[derive(Clone, Debug)]
pub struct RatioLine {
    pub folders: Vec<String>,
    pub target: (u64, u64),
    pub effective: Vec<((u64, u64), usize)>,
}

pub struct Client {
    dir: PathBuf,
    keys: Keys,
    pub cat: Catalog,
    stores: HashMap<u64, Arc<dyn PieceStore>>,
    parents: HashSet<VersionId>,
    headers: Mutex<HashMap<Hash, Arc<Header>>>,
    // fixed time for tests and the simulation; otherwise the clock
    pub clock: Option<u64>,
    // injected crashes for the device's own files
    pub faults: Option<Arc<Faults>>,
    // who may rebuild which piece (the Worker's job in the fleet)
    pub arbiter: Arc<dyn repair::Arbiter>,
    // changes since the last save, waiting for the next log record
    pending: Vec<Entry>,
    // bytes in the log file
    log_len: u64,
}

fn private_dir(dir: &Path) -> Result<(), Error> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        b.mode(0o700);
        b.create(dir)?;
        // an existing directory is tightened too
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    b.create(dir)?;
    Ok(())
}

fn hash64(s: &str) -> u64 {
    let h = blake3::hash(s.as_bytes());
    u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap_or_default())
}

fn clean_path(path: &str) -> Result<String, Error> {
    let p: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if p.is_empty() || p.contains(&"..") {
        return Err(Error::Refused(format!("not a usable path: {path:?}")));
    }
    Ok(p.join("/"))
}

fn stronger(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    // more parity first, then the smaller k (a larger share of spare)
    if (a.1, u64::MAX - a.0) >= (b.1, u64::MAX - b.0) {
        a
    } else {
        b
    }
}

impl Client {
    pub fn init(dir: &Path, device_name: &str) -> Result<(Client, String), Error> {
        let keys = Keys::generate()?;
        let recovery = keys.recovery_key();
        Ok((Client::create(dir, device_name, keys)?, recovery))
    }

    // a new device from the recovery key alone; add boxes and sync to get the files back
    pub fn recover(dir: &Path, device_name: &str, recovery: &str) -> Result<Client, Error> {
        Client::create(dir, device_name, Keys::from_recovery(recovery)?)
    }

    // a second device of the same owner (approval by an existing device is later work)
    pub fn create(dir: &Path, device_name: &str, keys: Keys) -> Result<Client, Error> {
        if dir.join("key").exists() {
            return Err(Error::Refused(format!(
                "{} is already set up",
                dir.display()
            )));
        }
        // only the owner may look inside: made private before the key exists
        private_dir(dir)?;
        private_dir(&dir.join("cache"))?;
        atomic_write(dir, "key", keys.master(), None)?;
        let mut cat = Catalog {
            device: u64::from_le_bytes(random_bytes::<8>()?),
            device_name: device_name.to_string(),
            ..Catalog::default()
        };
        cat.devices.insert(cat.device, device_name.to_string());
        let c = Client {
            dir: dir.to_path_buf(),
            keys,
            cat,
            stores: HashMap::new(),
            parents: HashSet::new(),
            headers: Mutex::new(HashMap::new()),
            clock: None,
            faults: None,
            arbiter: Arc::new(repair::LocalArbiter::default()),
            pending: Vec::new(),
            log_len: 0,
        };
        let mut c = c;
        c.save()?;
        Ok(c)
    }

    pub fn open(dir: &Path) -> Result<Client, Error> {
        let master: [u8; 32] = fs::read(dir.join("key"))?
            .try_into()
            .map_err(|_| Error::Corrupt("key file"))?;
        let cat = Catalog::decode(&fs::read(dir.join("catalog"))?)?;
        let mut c = Client {
            dir: dir.to_path_buf(),
            keys: Keys::from_master(master),
            cat,
            stores: HashMap::new(),
            parents: HashSet::new(),
            headers: Mutex::new(HashMap::new()),
            clock: None,
            faults: None,
            arbiter: Arc::new(repair::LocalArbiter::default()),
            pending: Vec::new(),
            log_len: 0,
        };
        // the saves since the catalog was last written whole
        let log = fs::read(dir.join("log")).unwrap_or_default();
        let (records, valid) = read_log(&log, c.cat.snapshot);
        for r in records {
            for e in r {
                c.cat.apply(e);
            }
        }
        if valid == 0 {
            c.save()?;
        } else {
            if log.len() > valid {
                // a record a crash cut short: never applied, so dropped
                OpenOptions::new()
                    .write(true)
                    .open(dir.join("log"))?
                    .set_len(valid as u64)?;
            }
            c.log_len = valid as u64;
        }
        for b in c.cat.boxes.clone() {
            if let Ok(s) = DirStore::open(Path::new(&b.path)) {
                c.stores.insert(b.place, Arc::new(s));
            }
        }
        // bytes appended to an open bundle after the last save belong to nothing
        for b in c.cat.bundles.values() {
            if b.state != BundleState::Stored {
                let p = c.cache_path(&b.id);
                if fs::metadata(&p).map(|m| m.len() > b.len).unwrap_or(false) {
                    OpenOptions::new().write(true).open(&p)?.set_len(b.len)?;
                }
            }
        }
        c.rebuild_parents();
        Ok(c)
    }

    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    pub fn now(&self) -> u64 {
        self.clock.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
    }

    // The whole catalog written anew, and an empty log begun after it. Saves in
    // between only append to the log (`commit_log`).
    pub fn save(&mut self) -> Result<(), Error> {
        self.pending.clear();
        self.cat.snapshot += 1;
        atomic_write(
            &self.dir,
            "catalog",
            &self.cat.encode(false),
            self.faults.as_deref(),
        )?;
        let head = log_header(self.cat.snapshot);
        atomic_write(&self.dir, "log", &head, self.faults.as_deref())?;
        self.log_len = head.len() as u64;
        Ok(())
    }

    // One save's changes as one log record: written, flushed to disk, done.
    // A crash part way leaves a record that fails its checksum on reopening.
    fn commit_log(&mut self) -> Result<(), Error> {
        let entries = std::mem::take(&mut self.pending);
        if self.log_len == 0 || self.log_len > LOG_LIMIT {
            return self.save();
        }
        let rec = log_record(&entries);
        let step = |f: Option<&Faults>| f.map_or(Ok(()), |f| f.step());
        step(self.faults.as_deref())?;
        let mut f = OpenOptions::new().append(true).open(self.dir.join("log"))?;
        let half = rec.len() / 2;
        f.write_all(&rec[..half])?;
        step(self.faults.as_deref())?;
        f.write_all(&rec[half..])?;
        step(self.faults.as_deref())?;
        f.sync_all()?;
        self.log_len += rec.len() as u64;
        Ok(())
    }

    fn rebuild_parents(&mut self) {
        self.parents = self
            .cat
            .index
            .versions
            .iter()
            .filter_map(|v| v.parent)
            .collect();
    }

    fn cache_path(&self, bundle: &Hash) -> PathBuf {
        self.dir.join("cache").join(hex(bundle))
    }

    // Boxes

    pub fn add_box(
        &mut self,
        path: &Path,
        region: &str,
        home: &str,
        name: &str,
    ) -> Result<u64, Error> {
        let store = DirStore::create(path)?;
        let path = fs::canonicalize(path)?.to_string_lossy().into_owned();
        let place = hash64(&path);
        self.register(place, &path, region, home, name, Arc::new(store));
        self.save()?;
        Ok(place)
    }

    // a box that is not a directory (tests and the simulation use memory)
    pub fn attach(
        &mut self,
        place: u64,
        region: &str,
        home: &str,
        name: &str,
        store: Arc<dyn PieceStore>,
    ) {
        self.register(place, &format!("mem:{place}"), region, home, name, store);
    }

    fn register(
        &mut self,
        place: u64,
        path: &str,
        region: &str,
        home: &str,
        name: &str,
        store: Arc<dyn PieceStore>,
    ) {
        if !self.cat.boxes.iter().any(|b| b.place == place) {
            self.cat.boxes.push(BoxRec {
                place,
                path: path.to_string(),
                region: region.to_string(),
                home: home.to_string(),
                name: name.to_string(),
            });
        }
        self.stores.insert(place, store);
    }

    pub fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> {
        self.stores.get(&place)
    }

    pub fn places(&self) -> Vec<Place> {
        self.cat
            .boxes
            .par_iter()
            .map(|b| {
                let free = self.stores.get(&b.place).map(|s| s.free());
                Place {
                    id: b.place,
                    region: hash64(&b.region),
                    home: hash64(&format!("{}\n{}", b.region, b.home)),
                    box_id: hash64(&format!("{}\n{}\n{}", b.region, b.home, b.name)),
                    free: free.as_ref().map_or(0, |f| *f.as_ref().unwrap_or(&0)),
                    up: matches!(free, Some(Ok(_))),
                }
            })
            .collect()
    }

    // Saving

    pub fn put(&mut self, path: &str, data: &[u8]) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(&self.keys, data, &cuts);
        // pinned before the dedup check: cleanup cannot take a chunk this save reuses
        self.pin(&ids);
        let prepared = {
            let known = |id: &Hash| self.has_chunk(id);
            pipeline::prepare(&self.keys, data, &cuts, &ids, &known)?
        };
        let refs = self.append_chunks(prepared)?;
        let v = self.commit(&path, refs, data.len() as u64, false);
        self.unpin(&ids);
        v
    }

    // a reader is taken in segments, so a file larger than memory can be saved
    pub fn put_reader(&mut self, path: &str, mut reader: impl Read) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let mut refs = Vec::new();
        let mut size = 0u64;
        let mut pinned = Vec::new();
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
            let ids = pipeline::name_chunks(&self.keys, data, &cuts);
            self.pin(&ids);
            pinned.extend_from_slice(&ids);
            let prepared = {
                let known = |id: &Hash| self.has_chunk(id);
                pipeline::prepare(&self.keys, data, &cuts, &ids, &known)?
            };
            refs.extend(self.append_chunks(prepared)?);
            size += filled as u64;
            if filled < buf.len() {
                break;
            }
        }
        let v = self.commit(&path, refs, size, false);
        self.unpin(&pinned);
        v
    }

    // Pins: chunks a save in progress uses. Cleanup treats them as used, so a
    // chunk found by the dedup check cannot go before its version is saved.
    pub fn pin(&mut self, ids: &[Hash]) {
        let until = self.now() + PIN_FOR;
        for id in ids {
            self.cat.pins.insert(*id, until);
        }
    }

    pub fn unpin(&mut self, ids: &[Hash]) {
        for id in ids {
            self.cat.pins.remove(id);
        }
    }

    // a chunk counts as stored unless its bundle is marked for cleanup
    fn has_chunk(&self, id: &Hash) -> bool {
        match self.cat.chunks.get(id) {
            Some(loc) => {
                self.cat.bundles.contains_key(&loc.bundle)
                    && !self.cat.condemned.contains_key(&loc.bundle)
            }
            None => false,
        }
    }

    fn open_bundle(&mut self) -> Result<Hash, Error> {
        if let Some(b) = self
            .cat
            .bundles
            .values()
            .find(|b| b.state == BundleState::Open)
        {
            return Ok(b.id);
        }
        let id: Hash = random_bytes()?;
        self.cat.bundles.insert(
            id,
            BundleRec {
                id,
                len: 0,
                state: BundleState::Open,
                chunks: vec![],
                stripe: None,
                old: None,
            },
        );
        Ok(id)
    }

    fn append_chunks(&mut self, prepared: Vec<pipeline::Prepared>) -> Result<Vec<ChunkRef>, Error> {
        let mut refs = Vec::with_capacity(prepared.len());
        let mut file: Option<(Hash, File)> = None;
        let mut touched: Vec<File> = Vec::new();
        let mut bundles_touched: Vec<Hash> = Vec::new();
        for p in prepared {
            refs.push(ChunkRef {
                id: p.id,
                len: p.len as u64,
            });
            let Some(sealed) = p.sealed else { continue };
            if self.has_chunk(&p.id) {
                continue;
            }
            let bundle = self.open_bundle()?;
            if file.as_ref().map(|f| f.0) != Some(bundle) {
                if let Some((_, f)) = file.take() {
                    touched.push(f);
                }
                let f = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.cache_path(&bundle))?;
                file = Some((bundle, f));
            }
            if let Some((_, f)) = file.as_mut() {
                f.write_all(&sealed)?;
            }
            let rec = self
                .cat
                .bundles
                .get_mut(&bundle)
                .ok_or(Error::Corrupt("open bundle"))?;
            self.cat.chunks.insert(
                p.id,
                ChunkLoc {
                    bundle,
                    offset: rec.len,
                    sealed: sealed.len() as u32,
                    plain: p.len as u32,
                },
            );
            rec.len += sealed.len() as u64;
            rec.chunks.push(ChunkRef {
                id: p.id,
                len: sealed.len() as u64,
            });
            if rec.len >= BUNDLE_TARGET {
                rec.state = BundleState::Sealed;
            }
            if let Some(loc) = self.cat.chunks.get(&p.id) {
                self.pending.push(Entry::Chunk(p.id, *loc));
            }
            if !bundles_touched.contains(&bundle) {
                bundles_touched.push(bundle);
            }
        }
        for b in bundles_touched {
            if let Some(rec) = self.cat.bundles.get(&b) {
                self.pending.push(Entry::Bundle(Box::new(rec.clone())));
            }
        }
        if let Some((_, f)) = file {
            touched.push(f);
        }
        for f in touched {
            f.sync_all()?;
        }
        Ok(refs)
    }

    fn manifest_hash(&self, refs: &[ChunkRef]) -> Hash {
        let mut w = Writer::default();
        w.raw(b"manifest");
        for r in refs {
            w.raw(&r.id);
            w.u64(r.len);
        }
        chunk_id(&self.keys.chunk_id, &w.buf)
    }

    fn path_range(&self, path: &str) -> std::ops::Range<usize> {
        let v = &self.cat.index.versions;
        let p = path.as_bytes();
        let start = v.partition_point(|x| compare_bytes(&x.path, p) == Ordering::Less);
        let end = v.partition_point(|x| compare_bytes(&x.path, p) != Ordering::Greater);
        start..end
    }

    // the version holding the name at `path`, deleted ones last
    fn head_of(&self, path: &str) -> Option<&Version> {
        let mut best: Option<&Version> = None;
        for v in &self.cat.index.versions[self.path_range(path)] {
            if self.parents.contains(&v.id) || contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            best = match best {
                None => Some(v),
                Some(b) => {
                    let better = (!v.deleted, v.time, v.id.device, v.id.seq)
                        > (!b.deleted, b.time, b.id.device, b.id.seq);
                    Some(if better { v } else { b })
                }
            };
        }
        best
    }

    fn commit(
        &mut self,
        path: &str,
        refs: Vec<ChunkRef>,
        size: u64,
        deleted: bool,
    ) -> Result<VersionId, Error> {
        let content = self.manifest_hash(&refs);
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs);
        let parent = self.head_of(path).map(|v| v.id);
        let id = self.cat.next_id();
        let v = Version {
            id,
            path: path.as_bytes().to_vec(),
            parent,
            content,
            size,
            time: self.now(),
            deleted,
        };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        self.commit_log()?;
        Ok(id)
    }

    // the core's insert, done in place: the same canonical order without a copy
    fn insert_version(&mut self, v: Version) {
        let vs = &mut self.cat.index.versions;
        let at = vs.partition_point(|x| compare_version(x, &v) == Ordering::Less);
        if vs.get(at).is_some_and(|x| *x == v) {
            return;
        }
        if let Some(p) = v.parent {
            self.parents.insert(p);
        }
        vs.insert(at, v);
    }

    pub fn delete(&mut self, name: &str) -> Result<(), Error> {
        let v = self.resolve(name)?.clone();
        let refs = vec![];
        let content = self.manifest_hash(&refs);
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs);
        let id = self.cat.next_id();
        let gone = Version {
            id,
            path: v.path.clone(),
            parent: Some(v.id),
            content,
            size: 0,
            time: self.now(),
            deleted: true,
        };
        self.pending.push(Entry::Version(gone.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(gone);
        self.commit_log()
    }

    pub fn restore(&mut self, path: &str, version: VersionId) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let old = self
            .cat
            .index
            .versions
            .iter()
            .find(|v| v.id == version && !contains_id(&self.cat.index.forgotten, &v.id))
            .cloned()
            .ok_or_else(|| {
                Error::NotFound(format!("version {}:{}", version.device, version.seq))
            })?;
        let refs = self
            .cat
            .manifests
            .get(&old.content)
            .cloned()
            .ok_or(Error::Corrupt("manifest"))?;
        self.commit(&path, refs, old.size, false)
    }

    // Reading

    pub fn list(&self) -> Vec<Listed> {
        let idx = &self.cat.index;
        listing(idx)
            .into_iter()
            .map(|e| {
                let v = &idx.versions[e.at as usize];
                let path = String::from_utf8_lossy(&v.path).into_owned();
                let name = if e.conflict {
                    let device = self
                        .cat
                        .devices
                        .get(&v.id.device)
                        .cloned()
                        .unwrap_or_else(|| format!("{:x}", v.id.device));
                    String::from_utf8_lossy(&conflict_name(&v.path, device.as_bytes())).into_owned()
                } else {
                    path.clone()
                };
                Listed {
                    name,
                    path,
                    version: v.id,
                    size: v.size,
                    time: v.time,
                    conflict: e.conflict,
                }
            })
            .collect()
    }

    // a listed name to its version: a path's current version, or a conflict copy
    pub fn resolve(&self, name: &str) -> Result<&Version, Error> {
        let path = clean_path(name)?;
        if let Some(v) = self.head_of(&path) {
            if !v.deleted {
                return Ok(v);
            }
        }
        for l in self.list() {
            if l.name == path {
                if let Some(v) = self.cat.index.versions.iter().find(|v| v.id == l.version) {
                    return Ok(v);
                }
            }
        }
        Err(Error::NotFound(name.to_string()))
    }

    pub fn get(&self, name: &str) -> Result<Vec<u8>, Error> {
        let v = self.resolve(name)?;
        self.read_version(v)
    }

    pub fn read_version(&self, v: &Version) -> Result<Vec<u8>, Error> {
        let refs = self
            .cat
            .manifests
            .get(&v.content)
            .ok_or(Error::Corrupt("manifest"))?;
        let total: u64 = refs.iter().map(|r| r.len).sum();
        if total != v.size {
            return Err(Error::Corrupt("file size does not match its record"));
        }
        // each chunk decrypted straight into its own part of the file
        let mut out = vec![0u8; total as usize];
        let mut slots: Vec<&mut [u8]> = Vec::with_capacity(refs.len());
        let mut rest: &mut [u8] = &mut out;
        for r in refs {
            let (slot, tail) = rest.split_at_mut(r.len as usize);
            slots.push(slot);
            rest = tail;
        }
        slots
            .into_par_iter()
            .zip(refs.par_iter())
            .try_for_each(|(slot, r)| self.read_chunk_into(r, slot))?;
        Ok(out)
    }

    // a chunk into `out` (its exact length): from the device's cache with no
    // copy, else through read_chunk
    pub fn read_chunk_into(&self, r: &ChunkRef, out: &mut [u8]) -> Result<(), Error> {
        let loc = self
            .cat
            .chunks
            .get(&r.id)
            .ok_or_else(|| Error::NotUploaded(hex(&r.id)[..12].to_string()))?;
        if out.len() as u64 != r.len || loc.sealed as u64 != r.len + crypto::OVERHEAD as u64 {
            return Err(Error::Tampered("chunk length"));
        }
        #[cfg(unix)]
        if let Ok(f) = File::open(self.cache_path(&loc.bundle)) {
            use std::os::unix::fs::FileExt;
            if f.metadata()?.len() >= loc.offset + loc.sealed as u64 {
                let mut nonce = [0u8; crypto::NONCE];
                let mut tag = [0u8; crypto::TAG];
                f.read_exact_at(&mut nonce, loc.offset)?;
                f.read_exact_at(out, loc.offset + crypto::NONCE as u64)?;
                f.read_exact_at(&mut tag, loc.offset + crypto::NONCE as u64 + r.len)?;
                return crypto::open_in_place(&self.keys.data, &r.id, &nonce, out, &tag);
            }
        }
        out.copy_from_slice(&self.read_chunk(r)?);
        Ok(())
    }

    pub fn manifest(&self, v: &Version) -> Result<&[ChunkRef], Error> {
        self.cat
            .manifests
            .get(&v.content)
            .map(|m| m.as_slice())
            .ok_or(Error::Corrupt("manifest"))
    }

    pub fn read_chunk(&self, r: &ChunkRef) -> Result<Vec<u8>, Error> {
        let loc = self
            .cat
            .chunks
            .get(&r.id)
            .ok_or_else(|| Error::NotUploaded(hex(&r.id)[..12].to_string()))?;
        let sealed = self.read_sealed(&loc.bundle, loc.offset, loc.sealed as u64)?;
        let plain = open(&self.keys.data, &r.id, &sealed)?;
        if plain.len() as u64 != r.len {
            return Err(Error::Tampered("chunk length"));
        }
        Ok(plain)
    }

    fn read_sealed(&self, bundle: &Hash, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let rec = self
            .cat
            .bundles
            .get(bundle)
            .ok_or_else(|| Error::NotUploaded(hex(bundle)[..12].to_string()))?;
        let cache = self.cache_path(bundle);
        if let Ok(mut f) = File::open(&cache) {
            if f.metadata()?.len() >= offset + len {
                f.seek(SeekFrom::Start(offset))?;
                let mut out = vec![0u8; len as usize];
                f.read_exact(&mut out)?;
                return Ok(out);
            }
        }
        let stripe = rec
            .stripe
            .as_ref()
            .ok_or_else(|| Error::NotUploaded(hex(bundle)[..12].to_string()))?;
        if let Ok(b) = self.fetch_range(stripe, offset, len) {
            return Ok(b);
        }
        // a data piece is missing or bad: rebuild the bundle from any k and keep it
        let stripe = self.freshest_stripe(stripe);
        let whole = self.fetch_bundle(&stripe)?;
        let _ = atomic_write(&self.dir, &format!("cache/{}", hex(bundle)), &whole, None);
        let end = (offset + len) as usize;
        whole
            .get(offset as usize..end)
            .map(|s| s.to_vec())
            .ok_or(Error::Corrupt("chunk beyond its bundle"))
    }

    // The stripe as all reachable boxes describe it. Only the owner-signed part
    // is trusted; the holder lists are hints from boxes, so they are joined,
    // never taken from whoever claims the highest revision.
    pub fn freshest_stripe(&self, known: &Stripe) -> Stripe {
        let mut best = known.clone();
        let name = stripe_name(&known.bundle, known.k, known.m);
        for s in self.stores.values() {
            let Ok(bytes) = s.get(&name) else { continue };
            let Ok(st) = Stripe::decode(&bytes) else {
                continue;
            };
            let same = (st.bundle, st.k, st.m) == (known.bundle, known.k, known.m)
                && st.fingerprints == known.fingerprints
                && st.piece_len == known.piece_len
                && st.len == known.len;
            if !same || !st.valid(&self.keys.owner()) {
                continue;
            }
            for &h in &st.holders {
                if h.piece < st.n() as u64 && !best.holders.contains(&h) {
                    best.holders.push(h);
                }
            }
            best.rev = best.rev.max(st.rev);
        }
        best
    }

    fn holders_of(&self, stripe: &Stripe, piece: u32) -> Vec<Holder> {
        let mut hs: Vec<Holder> = stripe
            .holders
            .iter()
            .filter(|h| h.piece == piece as u64)
            .copied()
            .collect();
        hs.sort_by_key(|h| std::cmp::Reverse(h.gen));
        hs
    }

    fn header(
        &self,
        store: &dyn PieceStore,
        name: &str,
        stripe: &Stripe,
        piece: u32,
    ) -> Result<Arc<Header>, Error> {
        let fp = stripe
            .fingerprints
            .get(piece as usize)
            .ok_or(Error::Corrupt("piece index"))?;
        if let Some(h) = self
            .headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(fp)
        {
            return Ok(h.clone());
        }
        let size = piece::header_size_for(stripe.piece_len);
        let bytes = store.get_range(name, 0, size as u64)?;
        let h = piece::parse_header(&bytes, fp)?;
        if h.len != stripe.piece_len || h.index != piece || h.bundle != stripe.bundle {
            return Err(Error::Tampered("piece header names another piece"));
        }
        let h = Arc::new(h);
        self.headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(*fp, h.clone());
        Ok(h)
    }

    // part of one piece's data, checked block by block
    fn read_piece_range(
        &self,
        stripe: &Stripe,
        piece: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, Error> {
        let mut last = Error::NotEnoughPieces { have: 0, need: 1 };
        for h in self.holders_of(stripe, piece) {
            let Some(store) = self.stores.get(&h.place) else {
                continue;
            };
            let name = piece_name(&stripe.bundle, stripe.k, stripe.m, piece);
            let attempt = (|| {
                let head = self.header(store.as_ref(), &name, stripe, piece)?;
                let (first, start, span) = piece::block_span(&head, offset, len);
                let bytes = store.get_range(&name, head.size() as u64 + start, span)?;
                if bytes.len() as u64 != span {
                    return Err(Error::Tampered("piece shorter than its header says"));
                }
                piece::check_blocks(&head, first, &bytes)?;
                let from = (offset - start) as usize;
                Ok(bytes[from..from + len as usize].to_vec())
            })();
            match attempt {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    // A byte range of a bundle straight from its data pieces: the code is
    // systematic, so the data pieces are the bundle itself, and a read touches
    // only the pieces and blocks it needs.
    pub fn fetch_range(&self, stripe: &Stripe, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let plen = stripe.piece_len;
        let mut parts = Vec::new();
        let mut pos = offset;
        let end = offset + len;
        while pos < end {
            let piece = (pos / plen) as u32;
            let within = pos % plen;
            let take = (end - pos).min(plen - within);
            parts.push((piece, within, take));
            pos += take;
        }
        let read: Vec<Vec<u8>> = parts
            .par_iter()
            .map(|&(p, o, l)| self.read_piece_range(stripe, p, o, l))
            .collect::<Result<_, _>>()?;
        Ok(read.concat())
    }

    fn fetch_piece(&self, stripe: &Stripe, piece: u32) -> Option<Vec<u8>> {
        let fp = stripe.fingerprints.get(piece as usize)?;
        for h in self.holders_of(stripe, piece) {
            let Some(store) = self.stores.get(&h.place) else {
                continue;
            };
            if let Ok(file) = store.get(&piece_name(&stripe.bundle, stripe.k, stripe.m, piece)) {
                if let Ok((head, data)) = piece::verify(&file, fp) {
                    if head.len == stripe.piece_len {
                        return Some(data.to_vec());
                    }
                }
            }
        }
        None
    }

    // the whole bundle from any k good pieces, data pieces tried first
    pub fn fetch_bundle(&self, stripe: &Stripe) -> Result<Vec<u8>, Error> {
        let (k, m) = (stripe.k as usize, stripe.m as usize);
        let mut pieces: Vec<Option<Vec<u8>>> = (0..k as u32)
            .into_par_iter()
            .map(|i| self.fetch_piece(stripe, i))
            .collect();
        pieces.resize(k + m, None);
        if pieces.iter().flatten().count() < k {
            let parity: Vec<Option<Vec<u8>>> = (k as u32..(k + m) as u32)
                .into_par_iter()
                .map(|i| self.fetch_piece(stripe, i))
                .collect();
            for (i, p) in parity.into_iter().enumerate() {
                pieces[k + i] = p;
            }
        }
        let all = erasure::restore(&pieces, k, m, stripe.piece_len as usize)?;
        Ok(erasure::join(&all, k, stripe.len as usize))
    }

    pub fn reader(&self, name: &str) -> Result<crate::reader::FileReader<'_>, Error> {
        let v = self.resolve(name)?;
        crate::reader::FileReader::new(self, v)
    }

    // History

    pub fn history(&self, name: &str) -> Result<Vec<HistoryEntry>, Error> {
        let path = clean_path(name)?;
        let mut out: Vec<HistoryEntry> = self.cat.index.versions[self.path_range(&path)]
            .iter()
            .filter(|v| !contains_id(&self.cat.index.forgotten, &v.id))
            .map(|v| HistoryEntry {
                version: v.id,
                time: v.time,
                size: v.size,
                deleted: v.deleted,
                device: self
                    .cat
                    .devices
                    .get(&v.id.device)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect();
        out.sort_by(|a, b| {
            (b.time, b.version.device, b.version.seq).cmp(&(
                a.time,
                a.version.device,
                a.version.seq,
            ))
        });
        if out.is_empty() {
            return Err(Error::NotFound(name.to_string()));
        }
        Ok(out)
    }

    pub fn set_keep(&mut self, folder: &str, policy: Policy) -> Result<(), Error> {
        let folder = if folder.trim_matches('/').is_empty() {
            String::new()
        } else {
            clean_path(folder)?
        };
        let s = Setting {
            folder,
            value: policy,
            time: self.now(),
            device: self.cat.device,
        };
        self.cat.keep.retain(|x| x.folder != s.folder);
        self.cat.keep.push(s);
        self.save()
    }

    fn policy_for(&self, path: &[u8], largest: u64) -> Policy {
        let mut best: Option<&Setting<Policy>> = None;
        for s in &self.cat.keep {
            if in_folder(s.folder.as_bytes(), path)
                && best.is_none_or(|b| s.folder.len() > b.folder.len())
            {
                best = Some(s);
            }
        }
        match best {
            Some(s) => s.value,
            None if largest >= LARGE_FILE => DEFAULT_THIN,
            None => Policy::Forever,
        }
    }

    // forgets the versions the history rules no longer keep; returns how many
    pub fn thin_history(&mut self) -> Result<usize, Error> {
        let now = self.now();
        let vs = &self.cat.index.versions;
        let mut gone = Vec::new();
        let mut start = 0;
        while start < vs.len() {
            let mut end = start + 1;
            while end < vs.len() && vs[end].path == vs[start].path {
                end += 1;
            }
            let live: Vec<&Version> = vs[start..end]
                .iter()
                .filter(|v| !contains_id(&self.cat.index.forgotten, &v.id))
                .collect();
            let largest = live.iter().map(|v| v.size).max().unwrap_or(0);
            let policy = self.policy_for(&vs[start].path, largest);
            let times: Vec<u64> = live.iter().map(|v| v.time).collect();
            let heads: Vec<bool> = live.iter().map(|v| !self.parents.contains(&v.id)).collect();
            let keep = thin(&times, &heads, now, &policy);
            for (v, k) in live.iter().zip(keep) {
                if !k {
                    gone.push(v.id);
                }
            }
            start = end;
        }
        let n = gone.len();
        if n > 0 {
            self.cat.index = forget(&self.cat.index, &gone);
            self.save()?;
        }
        Ok(n)
    }

    // deleting for good, which needs the path typed again
    pub fn purge(&mut self, name: &str, confirm: &str) -> Result<usize, Error> {
        let path = clean_path(name)?;
        if clean_path(confirm).ok().as_deref() != Some(path.as_str()) {
            return Err(Error::Refused(
                "purging needs the path typed again to confirm".into(),
            ));
        }
        let ids: Vec<VersionId> = self.cat.index.versions[self.path_range(&path)]
            .iter()
            .map(|v| v.id)
            .collect();
        if ids.is_empty() {
            return Err(Error::NotFound(name.to_string()));
        }
        self.cat.index = forget(&self.cat.index, &ids);
        self.save()?;
        Ok(ids.len())
    }

    // Ratios and uploading

    pub fn set_ratio(&mut self, folder: &str, k: u64, m: u64) -> Result<(), Error> {
        if !valid_ratio(k, m) {
            return Err(Error::BadRatio);
        }
        let folder = if folder.trim_matches('/').is_empty() {
            String::new()
        } else {
            clean_path(folder)?
        };
        let s = Setting {
            folder,
            value: (k, m),
            time: self.now(),
            device: self.cat.device,
        };
        self.cat.ratios.retain(|x| x.folder != s.folder);
        self.cat.ratios.push(s);
        self.save()
    }

    // each bundle's ratio: the strongest any kept version using it asks for
    pub fn wanted_ratios(&self) -> HashMap<Hash, (u64, u64)> {
        let rules = self.cat.rules();
        let mut out: HashMap<Hash, (u64, u64)> = HashMap::new();
        let mut by_bundle_default = |b: Hash, r: (u64, u64)| {
            let e = out.entry(b).or_insert(r);
            *e = stronger(*e, r);
        };
        for v in &self.cat.index.versions {
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            let r = ratio_for(&rules, &v.path);
            if let Some(refs) = self.cat.manifests.get(&v.content) {
                for c in refs {
                    if let Some(loc) = self.cat.chunks.get(&c.id) {
                        by_bundle_default(loc.bundle, r);
                    }
                }
            }
        }
        out
    }

    // The ratio a bundle of `len` bytes can have now: its target, or less when
    // there are fewer disks with room than pieces (one piece per disk, ever).
    pub fn effective_for(
        &self,
        places: &[Place],
        target: (u64, u64),
        len: u64,
    ) -> Option<(u64, u64)> {
        let mut disks = places.iter().filter(|p| p.up).count() as u64;
        loop {
            let (k, m) = effective_ratio(target.0, target.1, disks)?;
            let plen = ratio::piece_len(len, k)?;
            let size = piece::header_size_for(plen) as u64 + plen;
            let roomy = roomy_disks(places, size);
            if roomy >= k + m {
                return Some((k, m));
            }
            if roomy >= disks {
                return None;
            }
            disks = roomy;
        }
    }

    pub fn flush(&mut self) -> Result<FlushReport, Error> {
        let mut report = FlushReport::default();
        for b in self.cat.bundles.values_mut() {
            if b.state == BundleState::Open && b.len > 0 {
                b.state = BundleState::Sealed;
            }
        }
        let wanted = self.wanted_ratios();
        let default = ratio_for(&self.cat.rules(), b"");
        let places = self.places();
        let sealed: Vec<Hash> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Sealed)
            .map(|b| b.id)
            .collect();
        for id in sealed {
            let target = wanted.get(&id).copied().unwrap_or(default);
            let len = self.cat.bundles.get(&id).map_or(0, |b| b.len);
            let eff = self
                .effective_for(&places, target, len)
                .ok_or(Error::NoRoom {
                    pieces: target.0 + target.1,
                })?;
            if eff != target {
                report.warnings.push(shortfall(eff, target));
            }
            let warning = self.upload(&id, eff)?;
            report.warnings.extend(warning);
            report.uploaded += 1;
            self.save()?;
        }
        let stored: Vec<Hash> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored)
            .map(|b| b.id)
            .collect();
        for id in stored {
            let Some(rec) = self.cat.bundles.get(&id) else {
                continue;
            };
            let Some(cur) = rec.stripe.as_ref().map(|s| (s.k as u64, s.m as u64)) else {
                continue;
            };
            if rec.old.is_some() {
                self.migrate(&id, cur)?;
                report.migrated += 1;
                continue;
            }
            let target = wanted.get(&id).copied().unwrap_or(cur);
            let Some(eff) = self.effective_for(&places, target, rec.len) else {
                continue;
            };
            // A new target re-encodes; the same target only grows with the
            // disks. A box that is away for a while never shrinks a stripe.
            let on_path = (1..=target.0 + target.1)
                .any(|d| effective_ratio(target.0, target.1, d) == Some(cur));
            let grows = eff.0 + eff.1 > cur.0 + cur.1;
            if eff != cur && (!on_path || grows) {
                self.migrate(&id, eff)?;
                report.migrated += 1;
            }
        }
        Ok(report)
    }

    fn bundle_bytes(&self, rec: &BundleRec) -> Result<Vec<u8>, Error> {
        if let Ok(b) = fs::read(self.cache_path(&rec.id)) {
            if b.len() as u64 >= rec.len {
                return Ok(b[..rec.len as usize].to_vec());
            }
        }
        match &rec.stripe {
            Some(s) => self.fetch_bundle(&self.freshest_stripe(s)),
            None => Err(Error::Corrupt("bundle missing from the cache")),
        }
    }

    // pieces made, signed, placed and written; the stripe record beside them
    fn write_stripe(
        &self,
        rec: &BundleRec,
        k: u64,
        m: u64,
        rev: u64,
    ) -> Result<(Stripe, Vec<String>), Error> {
        let bytes = self.bundle_bytes(rec)?;
        let (plen, files) = pipeline::pieces(&rec.id, &bytes, k as usize, m as usize)?;
        let mut st = Stripe {
            bundle: rec.id,
            k: k as u32,
            m: m as u32,
            piece_len: plen,
            len: rec.len,
            fingerprints: files.iter().map(|f| f.fingerprint).collect(),
            roots: files.iter().map(|f| f.root).collect(),
            owner: [0; 32],
            signature: [0; 64],
            rev,
            holders: vec![],
        };
        st.sign(&self.keys);
        let places = self.places();
        let size = files.first().map_or(0, |f| f.file.len() as u64);
        let chosen = choose(&places, &[], k + m, size).ok_or(Error::NoRoom { pieces: k + m })?;
        st.holders = chosen
            .iter()
            .enumerate()
            .map(|(i, &place)| Holder {
                piece: i as u64,
                place,
                gen: 0,
            })
            .collect();
        files
            .par_iter()
            .zip(chosen.par_iter())
            .enumerate()
            .try_for_each(|(i, (f, place))| -> Result<(), Error> {
                let file = &f.file;
                let store = self
                    .stores
                    .get(place)
                    .ok_or(Error::Corrupt("place without a store"))?;
                store.put(&piece_name(&rec.id, k as u32, m as u32, i as u32), file)?;
                Ok(())
            })?;
        self.put_stripe_records(&st)?;
        Ok((st.clone(), self.spread_warnings(&places, &chosen, m)))
    }

    fn put_stripe_records(&self, st: &Stripe) -> Result<(), Error> {
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        let bytes = st.encode();
        for p in places {
            if let Some(s) = self.stores.get(&p) {
                s.put(&stripe_name(&st.bundle, st.k, st.m), &bytes)?;
            }
        }
        Ok(())
    }

    fn upload(&mut self, id: &Hash, (k, m): (u64, u64)) -> Result<Vec<String>, Error> {
        let rec = self
            .cat
            .bundles
            .get(id)
            .cloned()
            .ok_or(Error::Corrupt("bundle"))?;
        let (st, warnings) = self.write_stripe(&rec, k, m, 1)?;
        if let Some(r) = self.cat.bundles.get_mut(id) {
            r.stripe = Some(st);
            r.state = BundleState::Stored;
        }
        Ok(warnings)
    }

    fn drop_stripe(&self, st: &Stripe) {
        for h in &st.holders {
            if let Some(s) = self.stores.get(&h.place) {
                let _ = s.delete(&piece_name(&st.bundle, st.k, st.m, h.piece as u32));
                let _ = s.delete(&stripe_name(&st.bundle, st.k, st.m));
            }
        }
    }

    // A ratio change, step by step as the core's migration says: the new set
    // written in full and recorded before any old piece goes.
    fn migrate(&mut self, id: &Hash, (k, m): (u64, u64)) -> Result<(), Error> {
        let rec = self
            .cat
            .bundles
            .get(id)
            .cloned()
            .ok_or(Error::Corrupt("bundle"))?;
        let Some(cur) = rec.stripe.clone() else {
            return Ok(());
        };
        let (old, new) = match rec.old.clone() {
            // a migration that stopped after the switch: only the dropping is left
            Some(old) => (old, cur),
            None => {
                if (cur.k as u64, cur.m as u64) == (k, m) {
                    return Ok(());
                }
                let mut mig =
                    ratio::start(cur.k as u64, cur.m as u64, k, m).ok_or(Error::BadRatio)?;
                let (new, _) = self.write_stripe(&rec, k, m, cur.rev + 1)?;
                while let Step::WriteNew(i) = ratio::next_step(&mig) {
                    mig = ratio::apply(&mig, Step::WriteNew(i));
                }
                debug_assert_eq!(ratio::current(&mig), (k, m));
                if let Some(r) = self.cat.bundles.get_mut(id) {
                    r.old = Some(cur.clone());
                    r.stripe = Some(new.clone());
                }
                self.save()?;
                (cur, new)
            }
        };
        debug_assert!(new.k != old.k || new.m != old.m);
        self.drop_stripe(&self.freshest_stripe(&old));
        if let Some(r) = self.cat.bundles.get_mut(id) {
            r.old = None;
        }
        self.save()
    }

    fn spread_warnings(&self, places: &[Place], chosen: &[u64], m: u64) -> Vec<String> {
        let s = spread(places, chosen, m);
        let mut w = Vec::new();
        if m > 0 && s.box_failures == 0 {
            w.push("losing a single box can lose files: add boxes".into());
        } else if m > 0 && s.home_failures == 0 {
            w.push("every piece is in one home: a fire or theft there loses files".into());
        }
        w
    }

    // Devices

    pub fn sync(&mut self) -> Result<SyncReport, Error> {
        let mut report = SyncReport::default();
        if let Err(e) = self.flush() {
            report.flush = Some(e.to_string());
        }
        let mine = format!("index/{:016x}", self.cat.device);
        // Published before taking anything in: a device must be known to the
        // others before it can reuse their chunks, or cleanup would not wait for it.
        let first = seal(&self.keys.index, mine.as_bytes(), &self.cat.encode(true))?;
        let mut reached = 0;
        for s in self.stores.values() {
            if s.put(&mine, &first).is_ok() {
                reached += 1;
            }
        }
        if reached == 0 {
            return Ok(report);
        }
        let mut theirs: HashMap<u64, Catalog> = HashMap::new();
        for s in self.stores.values() {
            let Ok(names) = s.list("index/") else {
                continue;
            };
            for name in names {
                if name == mine {
                    continue;
                }
                let Ok(sealed) = s.get(&name) else { continue };
                let Ok(plain) = crypto::open(&self.keys.index, name.as_bytes(), &sealed) else {
                    continue;
                };
                let Ok(c) = Catalog::decode(&plain) else {
                    continue;
                };
                if theirs.get(&c.device).is_none_or(|old| old.seq < c.seq) {
                    theirs.insert(c.device, c);
                }
            }
        }
        for c in theirs.values() {
            self.cat.absorb(c);
        }
        report.devices = theirs.len();
        let me = self.cat.device;
        self.cat.devices.insert(me, self.cat.device_name.clone());
        for seen_by in self.cat.condemned.values_mut() {
            seen_by.insert(me);
        }
        for (place, store) in &self.stores {
            if store.free().is_ok() {
                self.cat.seen.insert(*place, self.now());
            }
        }
        self.rebuild_parents();
        self.save()?;
        let sealed = seal(&self.keys.index, mine.as_bytes(), &self.cat.encode(true))?;
        for s in self.stores.values() {
            if s.put(&mine, &sealed).is_ok() {
                report.published += 1;
            }
        }
        Ok(report)
    }

    // Cleanup

    // Two rounds: a bundle nothing uses is first marked, and deleted only once
    // every device has published a catalog that saw the mark, because a device
    // stops reusing a marked bundle's chunks once it has seen the mark.
    pub fn gc(&mut self) -> Result<GcReport, Error> {
        // the newest catalog of every device that could still be using a bundle
        self.sync()?;
        let mut report = GcReport::default();
        let mut live: Vec<Hash> = Vec::new();
        for v in &self.cat.index.versions {
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            if let Some(refs) = self.cat.manifests.get(&v.content) {
                live.extend(refs.iter().map(|r| r.id));
            }
        }
        let now = self.now();
        live.extend(
            self.cat
                .pins
                .iter()
                .filter(|(_, until)| **until > now)
                .map(|(id, _)| *id),
        );
        live.sort_unstable();
        live.dedup();
        let devices: BTreeSet<u64> = self
            .cat
            .devices
            .keys()
            .copied()
            .chain([self.cat.device])
            .collect();
        let me = self.cat.device;
        let stored: Vec<BundleRec> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored)
            .cloned()
            .collect();
        for b in stored {
            let ids: Vec<Hash> = b.chunks.iter().map(|c| c.id).collect();
            let sizes: Vec<u64> = b.chunks.iter().map(|c| c.len).collect();
            match bundle_fate(&ids, &sizes, &live) {
                BundleFate::Delete => {
                    let seen = self.cat.condemned.entry(b.id).or_default();
                    if seen.is_empty() {
                        report.condemned += 1;
                    }
                    seen.insert(me);
                    if devices.is_subset(seen) {
                        for st in [&b.stripe, &b.old].into_iter().flatten() {
                            self.drop_stripe(&self.freshest_stripe(st));
                        }
                        self.cat.bundles.remove(&b.id);
                        self.cat.condemned.remove(&b.id);
                        self.cat.gone.insert(b.id);
                        self.cat.chunks.retain(|_, l| l.bundle != b.id);
                        let _ = fs::remove_file(self.cache_path(&b.id));
                        report.deleted += 1;
                    } else {
                        report.waiting_for_devices += 1;
                    }
                }
                BundleFate::Repack => report.worth_repacking += 1,
                BundleFate::Keep => {}
            }
        }
        self.save()?;
        Ok(report)
    }

    // Repair and status

    pub fn fleet(&self) -> Fleet {
        let places = self.places();
        let stores = places
            .iter()
            .map(|p| self.stores.get(&p.id).cloned())
            .collect();
        Fleet { places, stores }
    }

    // Runs every reachable box's own repair round (in the fleet each box does
    // this alone, with no keys), then takes in the stripe records they left.
    pub fn repair(&mut self, assume_lost: bool) -> Result<repair::Report, Error> {
        let now = self.now();
        let fleet = self.fleet();
        for p in &fleet.places {
            if p.up {
                self.cat.seen.insert(p.id, now);
            }
        }
        let seen = self.cat.seen.clone();
        let silence = |place: u64| -> u64 {
            if assume_lost {
                return commonty_storage_core::repair::LOST;
            }
            match seen.get(&place) {
                Some(t) => now.saturating_sub(*t),
                None => commonty_storage_core::repair::LOST,
            }
        };
        let owner = self.keys.owner();
        let mut total = repair::Report::default();
        // rounds until quiet: a returning box learns in one round what it missed,
        // and drops its stale copies in the next
        for _ in 0..4 {
            let mut round = repair::Report::default();
            for i in 0..fleet.places.len() {
                if fleet.places[i].up {
                    round.add(&repair::run_box(
                        &fleet,
                        i,
                        &owner,
                        &silence,
                        self.arbiter.as_ref(),
                        now,
                    ));
                }
            }
            let changed = round.changed();
            if total.stripes == 0 {
                total = round;
            } else {
                total.rebuilt += round.rebuilt;
                total.removed += round.removed;
                total.bad_pieces += round.bad_pieces;
                total.records_sent += round.records_sent;
                total.waiting = round.waiting;
                total.stuck = round.stuck;
                total.no_room = round.no_room;
            }
            if !changed {
                break;
            }
        }
        self.refresh_stripes();
        self.save()?;
        Ok(total)
    }

    // the catalog's stripe records brought up to date from the boxes
    pub fn refresh_stripes(&mut self) {
        let ids: Vec<Hash> = self.cat.bundles.keys().copied().collect();
        for id in ids {
            let Some(st) = self.cat.bundles.get(&id).and_then(|b| b.stripe.clone()) else {
                continue;
            };
            let fresh = self.freshest_stripe(&st);
            if fresh.rev > st.rev || fresh.holders != st.holders {
                if let Some(b) = self.cat.bundles.get_mut(&id) {
                    b.stripe = Some(fresh);
                }
            }
        }
    }

    pub fn status(&self) -> Status {
        let places = self.places();
        let boxes: Vec<BoxStatus> = self
            .cat
            .boxes
            .iter()
            .zip(&places)
            .map(|(b, p)| BoxStatus {
                rec: b.clone(),
                up: p.up,
                free: p.free,
            })
            .collect();
        let mut worst: Option<Spread> = None;
        let mut stored = 0;
        let mut pending = 0;
        for b in self.cat.bundles.values() {
            match (&b.state, &b.stripe) {
                (BundleState::Stored, Some(st)) => {
                    stored += 1;
                    let chosen: Vec<u64> = (0..st.n() as u64)
                        .map(|i| {
                            st.holders
                                .iter()
                                .filter(|h| h.piece == i)
                                .map(|h| h.place)
                                .next()
                                .unwrap_or(u64::MAX)
                        })
                        .collect();
                    let s = spread(&places, &chosen, st.m as u64);
                    worst = Some(match worst {
                        None => s,
                        Some(w) => Spread {
                            pieces: w.pieces.max(s.pieces),
                            regions: w.regions.min(s.regions),
                            homes: w.homes.min(s.homes),
                            boxes: w.boxes.min(s.boxes),
                            disks: w.disks.min(s.disks),
                            region_failures: w.region_failures.min(s.region_failures),
                            home_failures: w.home_failures.min(s.home_failures),
                            box_failures: w.box_failures.min(s.box_failures),
                            disk_failures: w.disk_failures.min(s.disk_failures),
                        },
                    });
                }
                (BundleState::Stored, None) => {}
                _ if b.len > 0 => pending += 1,
                _ => {}
            }
        }
        let mut warnings = Vec::new();
        let (k, m) = ratio_for(&self.cat.rules(), b"");
        let disks = up_disks(&places);
        let nboxes = up_boxes(&places);
        if self.cat.boxes.is_empty() {
            warnings.push("NO BOXES: files are only on this device".to_string());
        } else {
            if nboxes <= 1 {
                warnings.push(format!(
                    "ONE BOX: the {k}+{m} ratio only protects against a disk failing; losing the box loses everything"
                ));
            }
            if disks < k + m {
                warnings.push(format!(
                    "FEWER DISKS THAN PIECES: {} ({disks} disk(s), {} region(s) for {} pieces)",
                    shortfall(effective_ratio(k, m, disks).unwrap_or((0, 0)), (k, m)),
                    up_regions(&places),
                    k + m
                ));
            }
            let down = places.iter().filter(|p| !p.up).count();
            if down > 0 {
                warnings.push(format!("{down} box(es) cannot be reached"));
            }
        }
        if let Some(w) = &worst {
            if w.box_failures == 0 && m > 0 {
                warnings.push("some files do not survive losing one box".into());
            }
        }
        if pending > 0 {
            warnings.push(format!(
                "{pending} bundle(s) saved here but not uploaded yet"
            ));
        }
        // target against effective ratio, per target, with the folders asking for it
        let wanted = self.wanted_ratios();
        let mut ratios: Vec<RatioLine> = Vec::new();
        for b in self.cat.bundles.values() {
            let Some(st) = &b.stripe else { continue };
            let target = wanted.get(&b.id).copied().unwrap_or((k, m));
            let eff = (st.k as u64, st.m as u64);
            let line = match ratios.iter_mut().position(|l| l.target == target) {
                Some(i) => &mut ratios[i],
                None => {
                    let mut folders: Vec<String> = self
                        .cat
                        .ratios
                        .iter()
                        .filter(|r| r.value == target)
                        .map(|r| {
                            if r.folder.is_empty() {
                                "/".to_string()
                            } else {
                                r.folder.clone()
                            }
                        })
                        .collect();
                    if target == (k, m) && !folders.contains(&"/".to_string()) {
                        folders.insert(0, "/".to_string());
                    }
                    ratios.push(RatioLine {
                        folders,
                        target,
                        effective: vec![],
                    });
                    let at = ratios.len() - 1;
                    &mut ratios[at]
                }
            };
            match line.effective.iter_mut().find(|e| e.0 == eff) {
                Some(e) => e.1 += 1,
                None => line.effective.push((eff, 1)),
            }
            if eff != target {
                let w = shortfall(eff, target);
                if !warnings.iter().any(|x| x.contains(&w)) {
                    warnings.push(w);
                }
            }
        }
        ratios.sort_by_key(|r| r.target);
        Status {
            ratios,
            boxes,
            files: listing(&self.cat.index).len(),
            stored_bundles: stored,
            pending_bundles: pending,
            worst,
            warnings,
        }
    }
}

pub fn shortfall(eff: (u64, u64), target: (u64, u64)) -> String {
    format!(
        "only {} of {} pieces stored ({}+{} instead of {}+{}): not enough disks/boxes/homes/regions; add more",
        eff.0 + eff.1,
        target.0 + target.1,
        eff.0,
        eff.1,
        target.0,
        target.1
    )
}

pub fn parse_version(s: &str) -> Option<VersionId> {
    let (d, q) = s.split_once(':')?;
    Some(VersionId {
        device: u64::from_str_radix(d, 16).ok()?,
        seq: q.parse().ok()?,
    })
}

pub fn show_version(v: &VersionId) -> String {
    format!("{:x}:{}", v.device, v.seq)
}

pub fn stripe_names_on(store: &dyn PieceStore) -> Vec<(Hash, u32, u32)> {
    store
        .list("stripes/")
        .unwrap_or_default()
        .iter()
        .filter_map(|n| parse_stripe_name(n))
        .collect()
}
