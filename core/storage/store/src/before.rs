//! What this person's earlier storage on this device never sent, taken into
//! the one it has now (a device set up again). It is taken in as a sync would
//! take it from a box: what the earlier device would tell, its versions under
//! their own names, so one that a box has too is the same version, whichever
//! comes first. The contents only that storage holds are copied before it.
use super::*;

/// What came of it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakenIn {
    /// files with something new here
    pub taken: usize,
    /// files with content that is nowhere else and could not be read there:
    /// the old storage is kept
    pub unread: Vec<String>,
}

// plain bytes of a file held at once
const AT_ONCE: u64 = 16 << 20;

impl Client {
    /// Takes in what `old` holds and this storage does not. With nothing
    /// unread, all of `old` is here or on the boxes. Stopped anywhere and run
    /// again it takes nothing twice
    pub fn take_unsent(&mut self, old: &Client) -> Result<TakenIn, Error> {
        if old.account.owner != self.account.owner {
            return Err(Error::Refused("the earlier storage is another account's".into()));
        }
        // in a bundle that never went up whole, whoever knows of its versions:
        // a catalog is told before what it names is on the boxes
        let alone = |id: &Hash| old.cat.chunks.get(id).and_then(|l| old.cat.bundles.get(&l.bundle)).is_some_and(|b| b.state != BundleState::Stored);
        let (mut paths, mut unread): (BTreeSet<Vec<u8>>, BTreeMap<VersionId, Vec<u8>>) = Default::default();
        for v in &old.cat.index.versions {
            let let_go = |c: &Catalog| contains_id(&c.index.forgotten, &v.id);
            if v.deleted || let_go(&old.cat) || let_go(&self.cat) {
                continue;
            }
            let refs = match old.cat.manifests.get(&v.content) {
                Some(refs) => refs.iter().filter(|r| alone(&r.id) && !self.has_chunk(&r.id)).cloned().collect::<Vec<_>>(),
                // another device's, on its way there as here
                None if v.id.device != old.cat.device => continue,
                None => {
                    unread.insert(v.id, v.path.clone());
                    continue;
                }
            };
            if refs.is_empty() {
                continue;
            }
            match self.copy_chunks(old, &refs) {
                Ok(()) => drop(paths.insert(v.path.clone())),
                Err(Copying::Unread(e)) => {
                    eprintln!("storage: {} was not sent and does not read in the old storage: {e}", String::from_utf8_lossy(&v.path));
                    unread.insert(v.id, v.path.clone());
                }
                Err(Copying::Failed(e)) => return Err(e),
            }
        }
        let mut told = Catalog::decode(&old.cat.encode(true))?;
        // one that cannot be read comes only as what a readable one was made
        // from: alone it would be on its way for ever
        let parents: BTreeMap<VersionId, Option<VersionId>> = told.index.versions.iter().map(|v| (v.id, v.parent)).collect();
        let mut left: BTreeSet<VersionId> = unread.keys().copied().collect();
        for v in told.index.versions.iter().filter(|v| !unread.contains_key(&v.id)) {
            let mut at = v.parent;
            while let Some(p) = at.filter(|p| left.remove(p)) {
                at = parents.get(&p).copied().flatten();
            }
        }
        told.index.versions.retain(|v| !left.contains(&v.id));
        let known: BTreeSet<VersionId> = self.cat.index.versions.iter().map(|v| v.id).collect();
        paths.extend(told.index.versions.iter().filter(|v| !known.contains(&v.id)).map(|v| v.path.clone()));
        self.cat.absorb(&told);
        self.rebuild_parents();
        self.find_coming();
        self.attach_known_boxes();
        if !paths.is_empty() {
            self.note_write()?;
            self.save()?;
        }
        let unread: BTreeSet<Vec<u8>> = unread.into_values().collect();
        Ok(TakenIn { taken: paths.len(), unread: unread.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect() })
    }

    fn copy_chunks(&mut self, old: &Client, refs: &[ChunkRef]) -> Result<(), Copying> {
        let mut rest = refs;
        while !rest.is_empty() {
            // some at a time: a film is not held whole
            let mut held = 0;
            let n = rest.iter().take_while(|r| { held += r.len; held <= AT_ONCE }).count().max(1);
            let (now, later) = rest.split_at(n);
            rest = later;
            let (mut data, mut cuts, mut ids) = (Vec::new(), Vec::new(), Vec::new());
            for r in now {
                let plain = old.read_chunk(r).map_err(Copying::Unread)?;
                cuts.push((data.len(), plain.len()));
                ids.push(r.id);
                data.extend(plain);
            }
            let prepared = pipeline::prepare(&data, &cuts, &ids, &|id: &Hash| self.has_chunk(id)).map_err(Copying::Failed)?;
            self.append_chunks(prepared).map_err(Copying::Failed)?;
            self.commit_log().map_err(Copying::Failed)?;
        }
        Ok(())
    }

    // The last catalog a device told, taken in from each box that answers:
    // around its removal, since from then on nobody reads it. `read`: what
    // was taken in already
    pub(super) fn take_last_catalog(&mut self, device: u64, read: &mut BTreeSet<Hash>) -> Result<(), Error> {
        let name = format!("index/{device:016x}");
        let mut any = false;
        for sealed in self.stores.values().filter_map(|s| s.get(&name).ok()).collect::<Vec<_>>() {
            if !read.insert(*blake3::hash(&sealed).as_bytes()) {
                continue;
            }
            let Some(c) = self.open_catalog(&name, &sealed).filter(|c| c.device == device) else { continue };
            self.cat.absorb(&c);
            any = true;
        }
        if any {
            self.rebuild_parents();
            self.find_coming();
            self.save()?;
        }
        Ok(())
    }

    // a catalog sealed under any generation its device knew
    pub(super) fn open_catalog(&self, name: &str, sealed: &[u8]) -> Option<Catalog> {
        let plain = self.ring.gens.values().rev().find_map(|k| crypto::open(&k.index, name.as_bytes(), sealed).ok())?;
        Catalog::decode(&plain).ok()
    }
}

enum Copying {
    // the old storage does not give it
    Unread(Error),
    // this one does not take it: nothing more is tried
    Failed(Error),
}
