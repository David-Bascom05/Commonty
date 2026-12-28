//! Files sealed straight from their source and sent to the boxes, with no
//! copy in this device's cache (photos.md, Import): their chunks are sealed
//! into a bundle held in memory, each full bundle goes up through the
//! upload steps (upload.rs) and is recorded Stored, and the files' versions
//! are committed once every bundle is. For files already on this device: a
//! second, encrypted copy of them here would only fill the disk.
//!
//! Chunks moved out of a bundle (cleanup, re-encryption, a file shared from
//! before chunk keys) go the same way: each is where it was until the bundle
//! it moves to is Stored. The cache keeps that bundle like any other this
//! device uploaded.
//!
//! And the other way: a bundle Stored on the boxes leaves this device's
//! cache once its pieces are checked there (`Cached`), so the cache holds
//! only what has no other copy.
//!
//! The client is held only while a part is sealed and while a step is
//! recorded, never while pieces travel. A crash leaves only strays
//! (`clean_strays`) and pins that run out: nothing names a chunk that is
//! not on the boxes.
use super::*;

// one file of a direct save: its chunks in order, its size, its pins
struct DirectFile {
    path: String,
    refs: Vec<ChunkRef>,
    size: u64,
    pinned: Vec<Hash>,
}

/// Files being saved straight to the boxes, together: their chunks share
/// bundles, so many small files make few bundles. Versions are committed
/// once every bundle went up (`direct_commit`).
pub struct Direct {
    files: Vec<DirectFile>,
    size_hint: u64,
    // the bundle being filled, in memory: its id and generation, sealed
    // bytes, chunks
    bundle: Option<(Hash, u64)>,
    bytes: Vec<u8>,
    chunks: Vec<(Hash, ChunkLoc)>,
    seen: HashSet<Hash>,
}

impl Direct {
    /// Bytes of the file being taken so far.
    pub fn size(&self) -> u64 {
        self.files.last().map_or(0, |f| f.size)
    }
}

// The bundle chunks are being moved to, in memory
#[derive(Default)]
struct Moved {
    bytes: Vec<u8>,
    chunks: Vec<(Hash, ChunkLoc)>,
    target: Option<(u64, u64)>,
    large: bool,
}

impl Moved {
    fn push(&mut self, (id, loc, sealed): (Hash, ChunkLoc, Vec<u8>)) {
        self.chunks.push((id, ChunkLoc { offset: self.bytes.len() as u64, ..loc }));
        self.bytes.extend_from_slice(&sealed);
    }
}

impl Client {
    // Chunks out of their bundles into new ones, sent as they fill: which of
    // the bundles are through. One with a chunk that does not open stays as it
    // is. A chunk with a key of its own is copied as it is: its key goes with
    // it, whatever the bundles' generations. One from before chunk keys moves
    // to the new form here (storage.md, Key hierarchy, Moving to it): opened
    // and sealed under a random key of its own. Nothing is re-encrypted for a
    // revoke. `fresh`: sealed anew under a new key even so.
    pub(super) fn move_chunks(&mut self, bundles: &[(Hash, Vec<Hash>)], fresh: bool) -> Result<Vec<Hash>, Error> {
        let (mut to, mut done) = (Moved::default(), Vec::new());
        for (b, here) in bundles {
            let taken = match here.iter().map(|id| self.to_move(id, fresh)).collect::<Result<Vec<_>, _>>() {
                Err(e @ (Error::Crypto | Error::Tampered(_))) if !fresh => {
                    eprintln!("storage: bundle {} is not repacked: {e}", hex(&b[..6]));
                    continue;
                }
                taken => taken?,
            };
            let wanted = self.wanted_for(b);
            let large = self.own_home.is_some() && self.cat.bundles.get(b).is_some_and(|rec| self.holds_large_file(rec));
            for (id, loc, sealed) in taken {
                if to.bytes.len() as u64 >= BUNDLE_TARGET || to.chunks.len() >= BUNDLE_CHUNKS {
                    self.send_moved(std::mem::take(&mut to), true)?;
                }
                to.target = to.target.into_iter().chain(wanted).reduce(stronger);
                to.large |= large;
                to.push((id, loc, sealed));
            }
            done.push(*b);
        }
        self.send_moved(to, false)?;
        Ok(done)
    }

    // What still opens of bundles marked lost, sealed anew into new ones: which
    // of them are through. A chunk that no box has whole stays; one that a box
    // not answering now may have is an error, once all others moved
    pub(super) fn move_what_opens(&mut self, bundles: &[(Hash, Vec<Hash>)]) -> Result<Vec<Hash>, Error> {
        let (mut done, mut away) = (Vec::new(), None);
        for (b, here) in bundles {
            let mut opens = Vec::new();
            for id in here {
                match self.to_move(id, true) {
                    Ok(_) => opens.push(*id),
                    Err(e) => {
                        let at = self.cat.chunks.get(id).map(|l| ChunkRef { id: *id, len: l.plain as u64 });
                        let lost = self.backup_verify(at.as_slice()).chunks.iter().all(|(_, c)| matches!(c, crate::client::Check::Failed(_)));
                        if !lost {
                            away = Some(e);
                        }
                    }
                }
            }
            if self.move_chunks(&[(*b, opens.clone())], true)?.len() == 1 && opens.len() == here.len() {
                done.push(*b);
            }
        }
        away.map_or(Ok(done), Err)
    }

    // a chunk as it goes into its new bundle, opened here before
    pub(super) fn to_move(&self, id: &Hash, fresh: bool) -> Result<(Hash, ChunkLoc, Vec<u8>), Error> {
        let loc = *self.cat.chunks.get(id).ok_or(Error::Corrupt("chunk"))?;
        let (sealed, key) = match loc.key {
            Some(k) if !fresh => {
                let opens = |s: &[u8]| crypto::open_chunk(&k, self.ring.naming(), id, &mut s.to_vec(), &mut vec![0; loc.plain as usize]);
                let mut sealed = self.read_sealed(&loc.bundle, loc.offset, loc.sealed as u64)?;
                if opens(&sealed).is_err() && self.cat.bundles.get(&loc.bundle).is_some_and(|b| b.stripe.is_some()) {
                    sealed = self.sealed_from_boxes(&loc)?;
                }
                opens(&sealed)?;
                (sealed, k)
            }
            _ => {
                let plain = self.read_chunk(&ChunkRef { id: *id, len: loc.plain as u64 })?;
                let key: Key = random_bytes()?;
                (crypto::seal_chunk(&key, id, &plain)?, key)
            }
        };
        Ok((*id, ChunkLoc { sealed: sealed.len() as u32, key: Some(key), ..loc }, sealed))
    }

    /// A file's next chunks from before chunk keys, as many as fill a bundle,
    /// sealed under keys of their own to go up (`Upload::prepare` and the
    /// steps after it); None when it has none left. `shared_chunks` sends
    /// what is left itself, with the client held. `sent`: what the calls
    /// before gave; a merge can bring a chunk's place on another device back
    /// in between, and then it stops
    pub fn own_keys(&self, name: &str, sent: &mut HashSet<Hash>) -> Result<Option<Upload>, Error> {
        let v = self.resolve(name)?;
        let mut to = Moved { target: Some(ratio_for(&self.cat.rules(), &v.path)), large: self.own_home.is_some() && v.size >= LOCAL_FILE, ..Moved::default() };
        let (mut seen, mut more) = (HashSet::new(), false);
        for r in self.manifest(v)? {
            if self.cat.chunks.get(&r.id).is_none_or(|l| l.key.is_some()) || !seen.insert(r.id) {
                continue;
            }
            if sent.contains(&r.id) {
                return Err(Error::Refused("this file changed on another device meanwhile: try again".into()));
            }
            if to.bytes.len() as u64 >= BUNDLE_TARGET || to.chunks.len() >= BUNDLE_CHUNKS {
                more = true;
                break;
            }
            to.push(self.to_move(&r.id, true)?);
        }
        sent.extend(to.chunks.iter().map(|c| c.0));
        if to.chunks.is_empty() { Ok(None) } else { self.moved_upload(to, more).map(Some) }
    }

    fn send_moved(&mut self, m: Moved, more: bool) -> Result<(), Error> {
        if m.chunks.is_empty() {
            return Ok(());
        }
        self.send_whole(self.moved_upload(m, more)?)
    }

    // the steps of an upload, one after the other
    pub(super) fn send_whole(&mut self, up: Upload) -> Result<(), Error> {
        let up = up.prepare()?;
        self.start_upload(&up)?;
        up.send()?;
        self.finish_upload(up).map(|_| ())
    }

    fn moved_upload(&self, m: Moved, more: bool) -> Result<Upload, Error> {
        let bundle: Hash = random_bytes()?;
        let chunks = m.chunks.into_iter().map(|(id, l)| (id, ChunkLoc { bundle, ..l })).collect();
        let target = m.target.unwrap_or_else(|| ratio_for(&self.cat.rules(), b""));
        let up = self.memory_upload(bundle, self.ring.current().0, m.bytes, chunks, target, m.large);
        Ok(Upload { keep: Some(self.dir.to_path_buf()), more, ..up })
    }

    /// Whether files can go straight to the boxes: this device is in the
    /// account and knows boxes. With none (an account before its first
    /// box) a file stays in this device's cache, as every save does.
    pub fn direct_possible(&self) -> bool {
        self.account.member(&self.device.public()).is_some() && !self.cat.boxes.is_empty()
    }

    /// A direct save, with no file in it yet.
    pub fn direct_begin(&self) -> Result<Direct, Error> {
        if !self.direct_possible() {
            return Err(Error::Refused("no boxes to save to yet".into()));
        }
        Ok(Direct { files: Vec::new(), size_hint: 0, bundle: None, bytes: Vec::new(), chunks: Vec::new(), seen: HashSet::new() })
    }

    /// The next file of a direct save: its parts follow (`direct_add`).
    /// `size_hint` is how large it is said to be (where its pieces go: a
    /// large file keeps one at home).
    pub fn direct_file(&self, d: &mut Direct, path: &str, size_hint: u64) -> Result<(), Error> {
        d.files.push(DirectFile { path: clean_path(path)?, refs: Vec::new(), size: 0, pinned: Vec::new() });
        d.size_hint = d.size_hint.max(size_hint);
        Ok(())
    }

    /// The next part of the current file, sealed into the bundle in memory;
    /// a full bundle comes back, to go up (`Upload::prepare`, `start_upload`,
    /// `Prepared::send`, `finish_upload`) before the next part is given.
    /// Consume a bounded prefix and return its byte count and optional upload.
    /// Send the upload before calling again with the remaining input. Total
    /// file size is unrestricted; at most 4 MiB is sealed per invocation.
    pub fn direct_add_part(&mut self, d: &mut Direct, data: &[u8]) -> Result<(usize, Option<Upload>), Error> {
        let used=data.len().min(4*1024*1024);
        self.direct_add(d,&data[..used]).map(|job|(used,job))
    }

    /// Compatibility API for bounded input parts. Use direct_add_part for
    /// arbitrarily large input slices without holding all sealed output.
    pub fn direct_add(&mut self, d: &mut Direct, data: &[u8]) -> Result<Option<Upload>, Error> {
        if data.len()>4*1024*1024 {
            return Err(Error::Refused("direct input part exceeds 4 MiB; use direct_add_part".into()));
        }
        if data.is_empty() {
            return Ok(None);
        }
        let Some(file) = d.files.last_mut() else {
            return Err(Error::Corrupt("a part with no file"));
        };
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        // pinned before the dedup check, as `put` does
        self.pin(&ids);
        file.pinned.extend_from_slice(&ids);
        let prepared = {
            let seen = &d.seen;
            let known = |id: &Hash| self.has_chunk(id) || seen.contains(id);
            pipeline::prepare(data, &cuts, &ids, &known)?
        };
        file.size += data.len() as u64;
        let gen = self.ring.current().0;
        for p in prepared {
            file.refs.push(ChunkRef { id: p.id, len: p.len as u64 });
            let Some(sealed) = p.sealed else { continue };
            let bundle = match d.bundle {
                Some((b, _)) => b,
                None => {
                    let b: Hash = random_bytes()?;
                    d.bundle = Some((b, gen));
                    b
                }
            };
            d.seen.insert(p.id);
            d.chunks.push((
                p.id,
                ChunkLoc { bundle, offset: d.bytes.len() as u64, sealed: sealed.len() as u32, plain: p.len as u32, key: p.key },
            ));
            d.bytes.extend_from_slice(&sealed);
        }
        if d.bytes.len() as u64 >= BUNDLE_TARGET {
            return Ok(Some(self.direct_upload(d)));
        }
        Ok(None)
    }

    /// What is left in memory once every file is taken, to go up last.
    pub fn direct_last(&mut self, d: &mut Direct) -> Option<Upload> {
        (!d.bytes.is_empty() && d.bundle.is_some()).then(|| self.direct_upload(d))
    }

    fn direct_upload(&self, d: &mut Direct) -> Upload {
        let (id, gen) = d.bundle.take().unwrap_or(([0; 32], self.ring.current().0));
        let bytes = std::mem::take(&mut d.bytes);
        let chunks = std::mem::take(&mut d.chunks);
        d.seen.clear();
        // the strongest ratio its files ask for
        let rules = self.cat.rules();
        let target = d.files.iter().map(|f| ratio_for(&rules, f.path.as_bytes())).reduce(stronger).unwrap_or_else(|| ratio_for(&rules, b""));
        let large = self.own_home.is_some() && d.size_hint.max(d.size()) >= LOCAL_FILE;
        self.memory_upload(id, gen, bytes, chunks, target, large)
    }

    fn memory_upload(&self, id: Hash, gen: u64, bytes: Vec<u8>, chunks: Vec<(Hash, ChunkLoc)>, target: (u64, u64), large: bool) -> Upload {
        self.made(id);
        let rec = BundleRec {
            id,
            len: bytes.len() as u64,
            state: BundleState::Sealed,
            chunks: chunks.iter().map(|(id, loc)| ChunkRef { id: *id, len: loc.sealed as u64 }).collect(),
            stripe: None,
            old: None,
            gen,
        };
        Upload {
            large,
            source: upload::Source::Memory(Arc::new(bytes)),
            opens: self.opens_at(gen, chunks.iter().copied()),
            target,
            rec,
            device: self.device.clone(),
            signers: self.signers(),
            view: self.place_view(),
            direct: Some(chunks),
            keep: None,
            more: false,
        }
    }

    /// Every bundle is Stored: each file's version, committed.
    pub fn direct_commit(&mut self, d: Direct) -> Result<Vec<VersionId>, Error> {
        let pinned: Vec<Hash> = d.files.iter().flat_map(|f| f.pinned.iter().copied()).collect();
        let out = (|| {
            if !d.bytes.is_empty() {
                return Err(Error::Corrupt("a part of the files never went up"));
            }
            // every chunk they name is stored (now, or before they began)
            if let Some(r) = d.files.iter().flat_map(|f| &f.refs).find(|r| !self.has_chunk(&r.id)) {
                return Err(Error::NotUploaded(hex(&r.id)[..12].to_string()));
            }
            // all of them or none
            let added = d.files.into_iter().map(|f| self.add_version(&f.path, f.refs, f.size, false, Base::Head)).collect::<Vec<_>>();
            let new: Vec<VersionId> = added.iter().filter(|(_, new)| *new).map(|(id, _)| *id).collect();
            if new.is_empty() { self.settle()? } else { self.commit_new(&new)? }
            Ok(added.into_iter().map(|(id, _)| id).collect())
        })();
        self.unpin(&pinned);
        let versions=out?;
        // The direct upload's final versions must enter the immutable recovery
        // commitment before the caller sees a protected successful save.
        let established=self.protection_established();
        match self.commit_recovery() {
            _ if self.store_first => (),
            Ok(protection) if protection.established && !protection.current_protected=>return Err(Error::Refused("direct save awaits protected recovery admission".into())),
            Err(error) if established=>return Err(error),
            _=>(), // Bootstrap remains explicitly best effort in protection status.
        }
        Ok(versions)
    }

    /// A save given up part way: its pins go. Bundles that went up and are
    /// named by no version are cleaned like any other (gc).
    pub fn direct_abort(&mut self, d: Direct) {
        let pinned: Vec<Hash> = d.files.iter().flat_map(|f| f.pinned.iter().copied()).collect();
        self.unpin(&pinned);
    }
}

/// A bundle Stored on the boxes whose bytes are still in this device's
/// cache, and what checking it there needs: nothing of the client.
pub struct Cached {
    pub bundle: Hash,
    pub(super) stripe: Stripe,
    pub(super) stores: HashMap<u64, Arc<dyn PieceStore>>,
}

impl Cached {
    /// Every piece of its stripe is on a box that holds it now, its header
    /// checked against the signed fingerprint and its length whole: a box's
    /// word that it has the name is not enough to let the only other copy
    /// go. Slow (a few small reads per piece) and with no client.
    pub fn stored_safely(&self) -> bool {
        (0..self.stripe.n()).all(|piece| {
            self.stripe.holders.iter().filter(|h| h.piece == piece as u64).any(|h| {
                self.stores.get(&h.place).is_some_and(|s| crate::repair::shape_ok(s.as_ref(), &self.stripe, piece))
            })
        })
    }
}

impl Client {
    /// Bundles in this device's cache that are Stored on the boxes: the
    /// cache keeps no copy of them once each is checked there
    /// (`Cached::stored_safely`, then `drop_cached`). Quick.
    pub fn cached_stored(&self) -> Vec<Cached> {
        let Ok(dir) = fs::read_dir(self.dir.join("cache")) else { return Vec::new() };
        let on_disk: HashSet<String> = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        self.cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored && on_disk.contains(&hex(&b.id)))
            .filter_map(|b| Some(Cached { bundle: b.id, stripe: b.stripe.clone()?, stores: self.stores.clone() }))
            .collect()
    }

    /// The cached copy of a bundle checked as stored, gone: only while the
    /// bundle is still Stored under that same stripe. Reads go to the boxes
    /// from then on (`read_sealed`).
    pub fn drop_cached(&self, c: &Cached) -> bool {
        if self.is_copy() {
            return false;
        }
        let same = self.cat.bundles.get(&c.bundle).is_some_and(|b| {
            b.state == BundleState::Stored
                && b.stripe.as_ref().is_some_and(|s| (s.k, s.m, s.len, &s.fingerprints) == (c.stripe.k, c.stripe.m, c.stripe.len, &c.stripe.fingerprints))
        });
        same && self.dir.remove(self.cache_path(&c.bundle)).is_ok()
    }

    /// Every Stored bundle's cached copy that is checked on the boxes, gone,
    /// with the client held throughout (the command line, tests); the app
    /// checks with no client (its uploader). How many went.
    pub fn reclaim_cache(&mut self) -> usize {
        self.cached_stored().iter().filter(|c| c.stored_safely() && self.reads_here(&c.bundle) && self.drop_cached(c)).count()
    }
}
