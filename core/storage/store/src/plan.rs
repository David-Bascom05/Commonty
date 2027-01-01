//! Files read with no client held (photos.md, Browsing): where each of a
//! file's chunks is, in this device's cache or on the boxes, and the key
//! that opens it, taken from the client while it is here (`Client::plans`,
//! `Client::plan`). A sync can hold the client for minutes; a picture read
//! by its plan never waits for it.
//!
//! Each chunk is read from this device's cache first (a bundle not yet
//! Stored has no other copy), else from the boxes, and held to its name
//! with the account's naming key, as the client's own reads are.
use super::*;

// a key's bytes overwritten as it goes, the writes kept by the compiler
fn wipe(k: &mut Key) {
    for b in k.iter_mut() {
        // SAFETY: a valid, aligned, exclusive reference to a byte
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

struct Ctx {
    naming: Key,
    cache: PathBuf,
    renamed: crate::client::Renamed,
    reader: crate::shared::RefReader,
    dir: Dir,
    here: Arc<super::here::Here>,
}

impl Drop for Ctx {
    fn drop(&mut self) {
        wipe(&mut self.naming);
    }
}

struct PlanChunk {
    id: Hash,
    len: u64,
    key: Key,
    bundle: Hash,
    offset: u64,
    sealed: u32,
    stripe: Option<Arc<Stripe>>,
    stored: bool,
}

/// One file's plan.
pub struct FilePlan {
    chunks: Vec<PlanChunk>,
    ctx: Arc<Ctx>,
    // whether its chunks stay on the device once read (here.rs)
    stays: bool,
}

impl Drop for FilePlan {
    fn drop(&mut self) {
        for c in &mut self.chunks {
            wipe(&mut c.key);
        }
    }
}

/// Many files' plans, their stripes shared.
#[derive(Default)]
pub struct Plans {
    files: HashMap<String, Arc<FilePlan>>,
}

impl Plans {
    pub fn get(&self, name: &str) -> Option<Arc<FilePlan>> {
        self.files.get(name).cloned()
    }
    pub fn insert(&mut self, name: &str, plan: Arc<FilePlan>) {
        self.files.insert(name.to_string(), plan);
    }
    pub fn remove(&mut self, name: &str) {
        self.files.remove(name);
    }
    pub fn len(&self) -> usize {
        self.files.len()
    }
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

impl FilePlan {
    /// The file's length.
    pub fn len(&self) -> u64 {
        self.chunks.iter().map(|c| c.len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every chunk is in a bundle Stored on the boxes: this device's copy of
    /// the file is not its only one.
    pub fn stored(&self) -> bool {
        self.chunks.iter().all(|c| c.stored && c.stripe.is_some())
    }

    /// [offset, offset+len) of the file, clipped to its end.
    pub fn range(&self, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let end = offset.saturating_add(len).min(self.len());
        let mut out = vec![0u8; end.saturating_sub(offset) as usize];
        let mut rest: &mut [u8] = &mut out;
        let mut at = 0u64;
        for c in &self.chunks {
            let next = at + c.len;
            if next > offset && at < end {
                let from = (offset.max(at) - at) as usize;
                let to = (end.min(next) - at) as usize;
                let (part, tail) = std::mem::take(&mut rest).split_at_mut(to - from);
                rest = tail;
                // a chunk wanted whole is opened where it goes, no copy made
                if part.len() as u64 == c.len {
                    self.chunk(c, part)?;
                } else {
                    let mut whole = vec![0u8; c.len as usize];
                    self.chunk(c, &mut whole)?;
                    part.copy_from_slice(&whole[from..to]);
                }
            }
            if next >= end {
                break;
            }
            at = next;
        }
        Ok(out)
    }

    /// Where the chunk that holds byte `offset` begins, and its length: a
    /// `range` of exactly this opens one chunk. None past the end.
    pub fn chunk_at(&self, offset: u64) -> Option<(u64, u64)> {
        let mut at = 0;
        self.chunks.iter().find_map(|c| {
            at += c.len;
            (at > offset).then_some((at - c.len, c.len))
        })
    }

    // `out`: exactly the chunk's length
    fn chunk(&self, c: &PlanChunk, out: &mut [u8]) -> Result<(), Error> {
        let on_disk = self.cached(c);
        let sent = on_disk.is_none();
        let mut sealed = match on_disk {
            Some(b) => b,
            None => {
                let stripe = c.stripe.as_ref().ok_or_else(|| Error::NotUploaded(hex(&c.bundle)[..12].to_string()))?;
                let r = &self.ctx.reader;
                match r.bundle_range(stripe, c.offset, c.sealed as u64) {
                    Ok(b) => b,
                    // the pieces moved since the plan was made: the boxes' word on where
                    Err(_) => r.bundle_range(&r.fresher(stripe), c.offset, c.sealed as u64)?,
                }
            }
        };
        // opening it decrypts in place: what stays is the bytes as they came
        let stays = (sent && self.stays).then(|| sealed.clone());
        crypto::open_chunk(&c.key, &self.ctx.naming, &c.id, &mut sealed, out)?;
        if let Some(b) = stays {
            self.ctx.here.lately(&self.ctx.dir, &c.id, &b);
        }
        Ok(())
    }

    fn cached(&self, c: &PlanChunk) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        if let Some(b) = self.ctx.here.get(&self.ctx.dir, &c.id, c.sealed as u64) {
            return Some(b);
        }
        let mut f = crate::client::cached_file(&self.ctx.cache, &self.ctx.renamed, &c.bundle).ok()?;
        if f.metadata().ok()?.len() < c.offset.saturating_add(c.sealed as u64) {
            return None;
        }
        f.seek(SeekFrom::Start(c.offset)).ok()?;
        let mut out = vec![0u8; c.sealed as usize];
        f.read_exact(&mut out).ok()?;
        Some(out)
    }
}

impl Client {
    fn plan_ctx(&self) -> Arc<Ctx> {
        Arc::new(Ctx {
            naming: *self.ring.naming(),
            cache: self.dir.join("cache"),
            renamed: self.renamed.clone(),
            reader: crate::shared::RefReader::new(self.signers().owner, self.stores.clone()),
            dir: self.dir.clone(),
            here: self.here.clone(),
        })
    }

    fn file_plan(&self, v: &Version, ctx: &Arc<Ctx>, stripes: &mut HashMap<Hash, Arc<Stripe>>) -> Result<FilePlan, Error> {
        let mut chunks = Vec::new();
        for r in self.manifest(v)? {
            let loc = self.cat.chunks.get(&r.id).ok_or_else(|| Error::NotUploaded(hex(&r.id)[..12].to_string()))?;
            let rec = self.cat.bundles.get(&loc.bundle).ok_or_else(|| Error::NotUploaded(hex(&loc.bundle)[..12].to_string()))?;
            // its own key, or for a chunk from before chunk keys its generation's
            let key = match &loc.key {
                Some(k) => *k,
                None => self.ring.gen(rec.gen)?.data,
            };
            let stripe = rec.stripe.as_ref().map(|s| stripes.entry(loc.bundle).or_insert_with(|| Arc::new(s.clone())).clone());
            chunks.push(PlanChunk {
                id: r.id,
                len: r.len,
                key,
                bundle: loc.bundle,
                offset: loc.offset,
                sealed: loc.sealed,
                stripe,
                stored: rec.state == BundleState::Stored,
            });
        }
        Ok(FilePlan { chunks, ctx: ctx.clone(), stays: self.stays(v) })
    }

    /// Where `name`'s current version is and what opens it, for reads with
    /// no client held. Quick: the catalog alone.
    pub fn plan(&self, name: &str) -> Result<Arc<FilePlan>, Error> {
        if self.is_revoked() {
            return Err(Error::Refused("locked".into()));
        }
        let v = self.resolve(name)?.clone();
        Ok(Arc::new(self.file_plan(&v, &self.plan_ctx(), &mut HashMap::new())?))
    }

    /// The same of one of a path's versions, as its history names it: one
    /// deleted since reads as long as the history has it
    pub fn plan_version(&self, path: &str, version: crate::VersionId) -> Result<Arc<FilePlan>, Error> {
        if self.is_revoked() {
            return Err(Error::Refused("locked".into()));
        }
        let v = self.version_of(path, version)?;
        Ok(Arc::new(self.file_plan(v, &self.plan_ctx(), &mut HashMap::new())?))
    }

    /// The plans of every file whose name starts with one of `prefixes`.
    /// The catalog alone; files it cannot place are left out.
    pub fn plans(&self, prefixes: &[&str]) -> Plans {
        if self.is_revoked() {
            return Plans::default();
        }
        let ctx = self.plan_ctx();
        let mut stripes = HashMap::new();
        let mut out = Plans::default();
        for (v, conflict) in self.cat.index.listing(&BTreeSet::new()) {
            if conflict || v.deleted || is_folder_entry(&v.path) || !prefixes.iter().any(|p| v.path.starts_with(p.as_bytes())) {
                continue;
            }
            if let Ok(p) = self.file_plan(v, &ctx, &mut stripes) {
                out.files.insert(String::from_utf8_lossy(&v.path).into_owned(), Arc::new(p));
            }
        }
        out
    }
}
