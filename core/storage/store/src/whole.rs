//! Whether a bundle's bytes open, asked before they are cut into pieces and
//! before a copy of them goes: every chunk on record in it, by its own key
//! and id. What it takes is copied from the client, so none is held.
use super::*;

pub struct Opens {
    naming: Key,
    // a chunk without its key does not open
    chunks: Vec<(Hash, ChunkLoc, Option<Key>)>,
}

impl Opens {
    fn chunk(&self, bytes: &[u8], (id, loc, key): &(Hash, ChunkLoc, Option<Key>)) -> bool {
        let Some(key) = key else { return false };
        let sealed = usize::try_from(loc.offset).ok().and_then(|at| bytes.get(at..at.checked_add(loc.sealed as usize)?));
        sealed.is_some_and(|s| crypto::open_chunk(key, &self.naming, id, &mut s.to_vec(), &mut vec![0; loc.plain as usize]).is_ok())
    }

    pub fn all(&self, bytes: &[u8]) -> bool {
        self.chunks.iter().all(|c| self.chunk(bytes, c))
    }

    // the chunks that open, and those that do not
    fn sorted(&self, bytes: &[u8]) -> (Vec<Hash>, Vec<Hash>) {
        let (mut good, mut bad) = (Vec::new(), Vec::new());
        for c in &self.chunks {
            if self.chunk(bytes, c) { good.push(c.0) } else { bad.push(c.0) }
        }
        (good, bad)
    }
}

impl Client {
    /// For the chunks on record in this bundle, and not in another by now
    pub fn opens(&self, rec: &BundleRec) -> Opens {
        let here = rec.chunks.iter().filter_map(|r| Some((r.id, *self.cat.chunks.get(&r.id).filter(|l| l.bundle == rec.id)?)));
        self.opens_at(rec.gen, here)
    }

    pub(super) fn opens_at(&self, gen: u64, chunks: impl Iterator<Item = (Hash, ChunkLoc)>) -> Opens {
        let old = self.ring.gen(gen).ok().map(|g| g.data);
        Opens { naming: *self.ring.naming(), chunks: chunks.map(|(id, l)| (id, l, l.key.or(old))).collect() }
    }

    /// Whether this device's copy of a bundle opens. Reads all of it
    pub fn reads_here(&self, bundle: &Hash) -> bool {
        self.cat.bundles.get(bundle).is_some_and(|rec| fs::read(self.cache_path(bundle)).is_ok_and(|b| self.opens(rec).all(&b)))
    }

    /// A bundle of this device that stays here: a chunk in it does not open,
    /// so it does not go up. It has the mark of a bundle cleanup is done with,
    /// so nothing saved counts on it; cleanup itself deletes only stored ones
    pub(super) fn stays_here(&self, b: &BundleRec) -> bool {
        b.state == BundleState::Sealed && self.cat.condemned.contains_key(&b.id)
    }

    /// How many bundles stay on this device: with any, not everything saved
    /// here is on the boxes, though nothing waits to go up
    pub fn staying(&self) -> usize {
        self.cat.bundles.values().filter(|b| self.stays_here(b)).count()
    }

    /// A bundle that has not gone up and does not open whole: the chunks that
    /// do go into another one, to go up with it, and this one stays as it is.
    /// False when it opens whole after all. Once a bundle
    pub fn set_apart(&mut self, bundle: &Hash) -> Result<bool, Error> {
        let Some(rec) = self.cat.bundles.get(bundle).filter(|b| b.state == BundleState::Sealed && !self.stays_here(b)).cloned() else {
            return Ok(false);
        };
        let bytes = kept::read(&self.cache_path(bundle))?.unwrap_or_default();
        let (good, bad) = self.opens(&rec).sorted(&bytes);
        if bad.is_empty() {
            return Ok(false);
        }
        let mut lost = 0;
        for id in bad {
            match self.also_in(&id, bundle) {
                Some(loc) => {
                    self.cat.chunks.insert(id, loc);
                    self.pending.push(Entry::Chunk(id, loc));
                }
                None => lost += 1,
            }
        }
        if lost > 0 {
            // written here like a save: they are not on the boxes yet
            let taken = good.iter().map(|id| {
                let (id, loc, sealed) = self.to_move(id, false)?;
                Ok(pipeline::Prepared { id, len: loc.plain as usize, sealed: Some(sealed), key: loc.key })
            }).collect::<Result<Vec<_>, Error>>()?;
            self.write_chunks(taken)?;
            let me = self.cat.device;
            self.cat.condemned.entry(*bundle).or_default().insert(me);
            self.unsaved = true;
            eprintln!("storage: {lost} chunk(s) of bundle {} do not open: it stays on this device", hex(&bundle[..6]));
        }
        self.seal_open()?;
        self.settle()?;
        Ok(true)
    }

    // where else a chunk is on record, and opens
    fn also_in(&self, id: &Hash, not: &Hash) -> Option<ChunkLoc> {
        let known = *self.cat.chunks.get(id)?;
        self.cat.bundles.values().filter(|b| b.id != *not && !self.cat.condemned.contains_key(&b.id)).find_map(|b| {
            let at = b.chunks.iter().position(|r| r.id == *id)?;
            let loc = ChunkLoc { bundle: b.id, offset: b.chunks[..at].iter().map(|r| r.len).sum(), sealed: u32::try_from(b.chunks[at].len).ok()?, ..known };
            let mut sealed = self.read_sealed(&b.id, loc.offset, loc.sealed as u64).ok()?;
            let key = known.key.or_else(|| Some(self.ring.gen(b.gen).ok()?.data))?;
            crypto::open_chunk(&key, self.ring.naming(), id, &mut sealed, &mut vec![0; loc.plain as usize]).ok()?;
            Some(loc)
        })
    }

    // A chunk whose copy here does not open, from the boxes. When all of the
    // bundle they hold opens it takes the place of the copy; otherwise the
    // copy stays: its other chunks may be the good ones
    pub(super) fn sealed_from_boxes(&self, loc: &ChunkLoc) -> Result<Vec<u8>, Error> {
        let rec = self.cat.bundles.get(&loc.bundle).ok_or(Error::Corrupt("bundle"))?;
        let stripe = rec.stripe.as_ref().ok_or_else(|| Error::NotUploaded(hex(&loc.bundle)[..12].to_string()))?;
        let whole = self.fetch_bundle_one_by_one(stripe)?;
        if self.opens(rec).all(&whole) {
            let path = self.cache_path(&loc.bundle);
            let _one = REBUILD_LOCKS[loc.bundle[0] as usize % REBUILD_LOCKS.len()].lock().unwrap_or_else(|e| e.into_inner());
            if path.exists() {
                let _ = atomic_write(&self.dir, &format!("cache/{}", hex(&loc.bundle)), &whole, None);
            }
        }
        let at = loc.offset as usize;
        whole.get(at..at + loc.sealed as usize).map(|s| s.to_vec()).ok_or(Error::Corrupt("chunk beyond its bundle"))
    }
}
