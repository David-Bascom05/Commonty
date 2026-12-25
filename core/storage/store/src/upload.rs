//! Sealed bundles going up to the boxes in steps, so the client is held only
//! between them: `take_upload` (which bundle, where things are), `prepare`
//! (the boxes' room asked, pieces cut and signed, with no client), `start_upload`
//! (where this attempt writes, on disk before it writes), `send` (pieces,
//! stripe and keep records, with no client) and `finish_upload` (the stripe
//! recorded). Reads and saves go on between the steps: an upload never holds
//! them up (the app's uploader, upload_elsewhere). The same order as
//! `write_stripe`: a crash anywhere leaves only strays that clean_strays finds.
//! A sync may run between any two steps, and the client may be closed and
//! opened again: nothing deletes the pieces of an upload under way.
use super::whole::Opens;
use super::*;
use crate::keys::DeviceKey;
use crate::pipeline::PieceFile;

// what placement reads of the client: copied, so it runs with no client
pub(super) struct PlaceView {
    all: Vec<(u64, BoxRec)>,
    located: HashMap<u64, (String, String)>,
    stores: HashMap<u64, Arc<dyn PieceStore>>,
    drained: BTreeMap<u64, u64>,
    own: Option<u64>,
    protected: bool,
    protected_places: Vec<Place>,
}

impl PlaceView {
    // the places, and each one's total bytes (0 when its box does not say)
    pub(super) fn places_and_totals(&self) -> (Vec<Place>, Vec<u64>) {
        // how this thread treats its boxes goes to the ones that ask
        let way = crate::boxes::carried();
        self.all
            .par_iter()
            .map(|(id, b)| {
                let space = self.stores.get(id).map(|s| crate::boxes::carry_on(&way, || s.space()));
                let unknown = (locate::UNKNOWN.to_string(), locate::UNKNOWN.to_string());
                let (region, home) = self.located.get(&b.place).unwrap_or(&unknown);
                let (free, total) = match &space {
                    Some(Ok(ft)) => *ft,
                    _ => (0, 0),
                };
                let p = Place {
                    id: *id,
                    region: hash64(region),
                    home: hash64(&format!("{region}\n{home}")),
                    box_id: hash64(&format!("{region}\n{home}\n{}", b.name)),
                    free,
                    up: matches!(space, Some(Ok(_))),
                };
                (p, total)
            })
            .unzip()
    }

    pub(super) fn local_places(&self, places: &[Place], totals: &[u64]) -> Vec<u64> {
        let Some(own) = self.own else {
            return vec![];
        };
        let Some(home) = places.iter().find(|p| p.id == own).map(|p| p.home) else {
            return vec![];
        };
        let (mut used, mut total) = (0u64, 0u64);
        for (p, &t) in places.iter().zip(totals) {
            if p.up && t > 0 {
                used = used.saturating_add(t.saturating_sub(p.free));
                total = total.saturating_add(t);
            }
        }
        places
            .iter()
            .zip(totals)
            .filter(|(p, &t)| {
                p.up && p.home == home
                    && !self.drained.contains_key(&p.id)
                    && may_take_local(t.saturating_sub(p.free), t, used, total)
            })
            .map(|(p, _)| p.id)
            .collect()
    }
}

pub(super) fn without_drained(drained: &BTreeMap<u64, u64>, mut places: Vec<Place>) -> Vec<Place> {
    for p in &mut places {
        if drained.contains_key(&p.id) {
            p.free = 0;
        }
    }
    places
}

// What stops an upload with nowhere to put its pieces: no room, only once
// some box said how much it has; none answering is boxes away, never "no
// room" (2026-12-20: every box asked at an app's start, before any was
// reached, said "no room on the boxes for 3 pieces" with hundreds of GB free)
pub(super) fn nowhere<'a>(places: &[Place], pieces: u64, stores: impl IntoIterator<Item = &'a Arc<dyn PieceStore>>) -> Error {
    if places.iter().any(|p| p.up) {
        return Error::NoRoom { pieces };
    }
    let asked = places.len();
    // asked once more, on this path only: a box that refuses is not away
    match stores.into_iter().any(|s| s.space().is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)) {
        true => Error::BoxesRefused { asked },
        false => Error::BoxesAway { asked },
    }
}

// The ratio a bundle of `len` bytes can have now: its target, or less when
// there are fewer disks with room than pieces (one piece per disk, ever).
pub(super) fn effective_for(places: &[Place], target: (u64, u64), len: u64) -> Option<(u64, u64)> {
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

pub(super) fn spread_warnings(places: &[Place], chosen: &[u64], m: u64) -> Vec<String> {
    let s = spread(places, chosen, m);
    let mut w = Vec::new();
    if m > 0 && s.box_failures == 0 {
        w.push("losing a single box can lose files: add boxes".into());
    } else if m > 0 && s.home_failures == 0 {
        w.push("every piece is in one home: a fire or theft there loses files".into());
    }
    w
}

pub(super) fn put_stripe_records(stores: &HashMap<u64, Arc<dyn PieceStore>>, st: &Stripe) -> Result<(), Error> {
    let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
    let bytes = st.encode();
    for p in places {
        if let Some(s) = stores.get(&p) {
            s.put(&stripe_name(&st.bundle, st.k, st.m), &bytes)?;
        }
    }
    Ok(())
}

// The same past a box that does not take it; whether all did
pub(super) fn put_stripe_records_each(stores: &HashMap<u64, Arc<dyn PieceStore>>, st: &Stripe) -> bool {
    let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
    let (name, bytes) = (stripe_name(&st.bundle, st.k, st.m), st.encode());
    places.iter().filter_map(|p| stores.get(p)).filter(|s| s.put(&name, &bytes).is_err()).count() == 0
}

// The owner's record of where each piece is kept, signed, on every listed
// box that does not have this list already; whether any took it
pub(super) fn put_keep(stores: &HashMap<u64, Arc<dyn PieceStore>>, device: &dyn DeviceKey, signers: &Signers,
    st: &Stripe, kept: &[Holder], rev: u64, seen: Vec<u64>) -> bool {
    let mut keep = Keep {
        bundle: st.bundle,
        k: st.k,
        m: st.m,
        rev,
        seen,
        kept: kept.iter().map(|h| Holder { gen: 0, ..*h }).collect(),
        signer: [0; 32],
        signature: [0; 64],
    };
    keep.sign(device);
    let name = keep_name(&st.bundle, st.k, st.m);
    let bytes = keep.encode();
    let places: BTreeSet<u64> = st.holders.iter().chain(kept).map(|h| h.place).collect();
    let mut wrote = false;
    for p in places {
        let Some(s) = stores.get(&p) else {
            continue;
        };
        let same = s
            .get(&name)
            .ok()
            .and_then(|b| Keep::decode(&b).ok())
            .is_some_and(|old| old.valid(signers) && old.kept == keep.kept && old.seen == keep.seen);
        if !same && s.put(&name, &bytes).is_ok() {
            wrote = true;
        }
    }
    wrote
}

// where a bundle's sealed bytes are: this device's cache, or memory for a
// file sent straight from its source (direct.rs)
pub(super) enum Source {
    Cache(PathBuf),
    Memory(Arc<Vec<u8>>),
}

/// A sealed bundle to go up, as the client said it: nothing of the client
/// is held.
pub struct Upload {
    pub(super) rec: BundleRec,
    pub(super) target: (u64, u64),
    pub(super) source: Source,
    pub(super) opens: Opens,
    pub(super) device: Arc<dyn DeviceKey>,
    pub(super) signers: Signers,
    pub(super) view: PlaceView,
    pub(super) large: bool,
    // a bundle sent straight from its source: its chunks, recorded only
    // once it is Stored (direct.rs)
    pub(super) direct: Option<Vec<(Hash, ChunkLoc)>>,
    // the device's folder, when its cache keeps the bundle too
    pub(super) keep: Option<PathBuf>,
    // another upload of the same move follows: recovery is committed with the
    // last one
    pub(super) more: bool,
}

// The bundles whose pieces are on their way, in this process: from
// `start_upload` until the Prepared goes, whichever client is open meanwhile
// (a lock closes one, the unlock opens another). A process that dies sends
// nothing more, so it need not outlive it
static SENDING: std::sync::Mutex<BTreeMap<Hash, usize>> = std::sync::Mutex::new(BTreeMap::new());

struct Sending(Hash);

impl Sending {
    fn begin(id: Hash) -> Sending {
        *SENDING.lock().unwrap_or_else(|e| e.into_inner()).entry(id).or_default() += 1;
        Sending(id)
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let mut all = SENDING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = all.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.0);
            }
        }
    }
}

pub(super) fn is_sending(id: &Hash) -> bool {
    SENDING.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id)
}

/// An upload with its pieces cut and signed and its places chosen.
pub struct Prepared {
    sending: std::sync::OnceLock<Sending>,
    rec: BundleRec,
    k: u64,
    m: u64,
    st: Stripe,
    chosen: Vec<u64>,
    files: Vec<PieceFile>,
    stores: HashMap<u64, Arc<dyn PieceStore>>,
    device: Arc<dyn DeviceKey>,
    signers: Signers,
    warnings: Vec<String>,
    direct: Option<Vec<(Hash, ChunkLoc)>>,
    keep: Option<(PathBuf, Arc<Vec<u8>>)>,
    kept: std::sync::OnceLock<Kept>,
    more: bool,
}

// The cache's copy of a bundle on its way: gone with the upload, unless the
// catalog names the bundle by then
struct Kept(Option<PathBuf>);

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

impl Client {
    pub(super) fn place_view(&self) -> PlaceView {
        let all = self
            .cat
            .boxes
            .iter()
            .map(|b| (b.place, b.clone()))
            .chain(self.disk_places.iter().filter_map(|(p, base)| {
                self.cat.boxes.iter().find(|b| b.place == *base).map(|b| (*p, b.clone()))
            }))
            .collect();
        PlaceView {
            protected: !self.store_first && self.protection_established(),
            protected_places: self.protection_homes().unwrap_or_default(),
            all,
            located: self.located(),
            stores: self.stores.clone(),
            drained: self.drained.clone(),
            own: self
                .own_home
                .as_ref()
                .and_then(|n| self.cat.boxes.iter().find(|b| &b.name == n))
                .map(|b| b.place),
        }
    }

    // the ratio this bundle's files ask for: the strongest of them
    pub(super) fn wanted_for(&self, id: &Hash) -> Option<(u64, u64)> {
        let rules = self.cat.rules();
        let mut out: Option<(u64, u64)> = None;
        for v in &self.cat.index.versions {
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            let Some(refs) = self.cat.manifests.get(&v.content) else { continue };
            if refs.iter().any(|c| self.cat.chunks.get(&c.id).is_some_and(|l| l.bundle == *id)) {
                let r = ratio_for(&rules, &v.path);
                out = Some(out.map_or(r, |o| stronger(o, r)));
            }
        }
        out
    }

    /// Bundles on this device still to go up: sealed, and an open one with
    /// anything in it. Quick: counted in memory.
    pub fn waiting_uploads(&self) -> usize {
        self.cat.bundles.values().filter(|b| (b.state == BundleState::Sealed && !self.stays_here(b)) || (b.state == BundleState::Open && b.len > 0)).count()
    }

    /// The next sealed bundle to go up, if there is one and this device is
    /// in the account. A bundle taken for the first time gets its name here.
    pub fn take_upload(&mut self) -> Option<Upload> {
        self.take_upload_after(None)
    }

    /// The same, the next after `after` (the one that last failed), so one
    /// bundle that cannot go up never holds the others back.
    pub fn take_upload_after(&mut self, after: Option<&Hash>) -> Option<Upload> {
        if self.take_in_first {
            return None;
        }
        self.account.member(&self.device.public())?;
        let waiting: Vec<Hash> = self.cat.bundles.values().filter(|b| b.state == BundleState::Sealed && !self.stays_here(b)).map(|b| b.id).collect();
        // in turn by the names they go under, those after `after` first; with
        // no box to ask, none gets its name yet
        let mut turns: Vec<(Hash, Hash)> = waiting.into_iter().filter_map(|id| Some((self.name_ahead(&id).ok()?, id))).collect();
        turns.sort_by_key(|(name, _)| (after.is_some_and(|a| name <= a), *name));
        let id = turns.into_iter().find_map(|(_, id)| {
            if self.stores.is_empty() {
                return Some(id);
            }
            self.name_to_send(&id).inspect_err(|e| eprintln!("storage: a bundle to send got no name yet: {e}")).ok()
        })?;
        let rec = self.cat.bundles.get(&id)?.clone();
        let target = self.wanted_for(&rec.id).unwrap_or_else(|| ratio_for(&self.cat.rules(), b""));
        Some(Upload {
            large: self.own_home.is_some() && self.holds_large_file(&rec),
            source: Source::Cache(self.cache_path(&rec.id)),
            opens: self.opens(&rec),
            direct: None,
            keep: None,
            more: false,
            target,
            rec,
            device: self.device.clone(),
            signers: self.signers(),
            view: self.place_view(),
        })
    }

    /// Where this attempt writes, kept on disk before it writes; false when
    /// the bundle is no longer waiting to go up (taken meanwhile).
    pub fn start_upload(&mut self, p: &Prepared) -> Result<bool, Error> {
        if p.direct.is_none() && !self.still_sealed(&p.rec) {
            return Ok(false);
        }
        let _ = p.sending.set(Sending::begin(p.rec.id));
        // one note a piece, an earlier attempt's of the same place with it:
        // `finish_upload` looks for them
        self.cat.strays.retain(|x| !p.wrote(x));
        for (i, &place) in p.chosen.iter().enumerate() {
            self.cat.strays.push(Stray { bundle: p.rec.id, k: p.k as u32, m: p.m as u32, piece: i as u32, place });
        }
        self.note_uploads()?;
        Ok(true)
    }

    /// The pieces are where they belong: the stripe recorded, the bundle
    /// stored. Its warnings, as a flush gives them.
    pub fn finish_upload(&mut self, mut p: Prepared) -> Result<Vec<String>, Error> {
        if p.direct.is_none() && !self.still_sealed(&p.rec) {
            return Ok(Vec::new());
        }
        let id = p.rec.id;
        let kept = p.kept.take();
        // the catalog on the disk has the notes too: written whole without
        // them, so that no app finds them there once this is done
        let noted = self.noted.iter().any(|x| p.wrote(x));
        // a note gone since `start_upload` is a piece deleted since: nothing
        // is recorded as stored then, and the bundle goes up again
        if self.cat.strays.iter().filter(|x| p.wrote(x)).count() != p.chosen.len() {
            return Err(Error::Refused("the pieces of an upload were cleaned up before it was done: it is sent again".into()));
        }
        // a move makes no version, which a flush goes by: said before a place
        // changes, for a move that ends before its last upload
        if p.keep.is_some() {
            self.commit_again()?;
        }
        self.cat.strays.retain(|x| !p.wrote(x));
        if let Some(mut kept) = kept {
            kept.0 = None;
        }
        match p.direct {
            // sent straight from its source: its chunks are known from now on,
            // where they are on the boxes and nowhere else
            Some(chunks) => {
                let mut rec = p.rec;
                rec.stripe = Some(p.st);
                rec.state = BundleState::Stored;
                for (cid, loc) in chunks {
                    self.pending.push(Entry::Chunk(cid, loc));
                    self.cat.chunks.insert(cid, loc);
                }
                self.pending.push(Entry::Bundle(Box::new(rec.clone())));
                self.cat.bundles.insert(id, rec);
            }
            None => {
                if let Some(r) = self.cat.bundles.get_mut(&id) {
                    r.stripe = Some(p.st);
                    r.state = BundleState::Stored;
                    self.pending.push(Entry::Bundle(Box::new(r.clone())));
                }
            }
        }
        if noted {
            self.save()?;
        } else {
            self.append_log()?;
        }
        let mut warnings = p.warnings;
        // A partially uploaded catalog cannot be acknowledged. Batch its
        // immutable admission at the last queued bundle instead of repeatedly
        // traversing retained history for an inevitably pending save.
        if p.more || self.waiting_uploads()>0 || !crate::protection::ON {return Ok(warnings);}
        match self.commit_recovery() {
            Ok(p) if p.current_protected => {},
            Ok(_) => warnings.push("BEST EFFORT: complete home-loss protection is not established".into()),
            Err(e) => warnings.push(format!("RECOVERY COMMIT PENDING: {e}")),
        }
        Ok(warnings)
    }

    fn still_sealed(&self, rec: &BundleRec) -> bool {
        self.cat
            .bundles
            .get(&rec.id)
            .is_some_and(|b| b.state == BundleState::Sealed && b.len == rec.len && b.stripe.is_none())
    }
}

impl Upload {
    /// The bundle this is for.
    pub fn bundle(&self) -> Hash {
        self.rec.id
    }

    /// The boxes' room asked, the ratio settled, the pieces cut and signed,
    /// their places chosen: slow, and with no client. Tampered or Corrupt:
    /// the bytes do not open whole (`Client::set_apart`)
    pub fn prepare(self) -> Result<Prepared, Error> {
        let (mut places, totals) = self.view.places_and_totals();
        if self.view.protected {
            for p in &mut places {
                match self.view.protected_places.iter().find(|old|old.id==p.id && old.up) {
                    Some(old) => {p.region=old.region;p.home=old.home;},
                    None => p.up=false,
                }
                p.up &= self.view.stores.get(&p.id).is_some_and(|s|s.retention_capability().unwrap_or(false));
            }
        }
        let places = without_drained(&self.view.drained, places);
        let rec = self.rec;
        let eff = effective_for(&places, self.target, rec.len).ok_or_else(|| nowhere(&places, self.target.0 + self.target.1, self.view.stores.values()))?;
        let mut warnings = Vec::new();
        if eff != self.target {
            warnings.push(shortfall(eff, self.target));
        }
        let (k, m) = eff;
        let bytes = match &self.source {
            Source::Cache(path) => match fs::read(path) {
                Ok(b) if b.len() as u64 >= rec.len => Arc::new(b),
                _ => return Err(Error::Corrupt("bundle missing from the cache")),
            },
            Source::Memory(b) if b.len() as u64 >= rec.len => b.clone(),
            Source::Memory(_) => return Err(Error::Corrupt("a bundle shorter than said")),
        };
        if !self.opens.all(&bytes[..rec.len as usize]) {
            return Err(Error::Tampered("a chunk in it does not open"));
        }
        let (plen, files) = pipeline::pieces(&rec.id, &bytes[..rec.len as usize], k as usize, m as usize)?;
        let keep = self.keep.map(|dir| (dir, bytes));
        let mut st = Stripe {
            bundle: rec.id,
            k: k as u32,
            m: m as u32,
            piece_len: plen,
            len: rec.len,
            fingerprints: files.iter().map(|f| f.fingerprint).collect(),
            roots: files.iter().map(|f| f.root).collect(),
            signer: [0; 32],
            signature: [0; 64],
            rev: 1,
            holders: vec![],
        };
        st.sign(self.device.as_ref());
        let size = files.first().map_or(0, |f| f.file.len() as u64);
        let mut chosen = choose(&places, &[], k + m, size).ok_or_else(|| nowhere(&places, k + m, self.view.stores.values()))?;
        // a large file keeps a data piece at home, when the spread allows it
        if self.large {
            let local = self.view.local_places(&places, &totals);
            if !local.is_empty() {
                chosen = local_first(&places, &[], &chosen, k, m, size, &local);
            }
        }
        st.holders = chosen.iter().enumerate().map(|(i, &place)| Holder { piece: i as u64, place, gen: 0 }).collect();
        if self.view.protected && !commonty_storage_core::durable::survives_home_loss(&st.holders,&places,k,m) {
            return Err(Error::Refused("protected upload is pending capacity in independent homes".into()));
        }
        warnings.extend(spread_warnings(&places, &chosen, m));
        Ok(Prepared { sending: Default::default(), rec, k, m, st, chosen, files, stores: self.view.stores, device: self.device, signers: self.signers, warnings, direct: self.direct, keep, kept: Default::default(), more: self.more })
    }
}

impl Prepared {
    // a note of a piece where this attempt writes it
    fn wrote(&self, x: &Stray) -> bool {
        x.bundle == self.rec.id && (x.k as u64, x.m as u64) == (self.k, self.m) && self.chosen.get(x.piece as usize) == Some(&x.place)
    }

    /// The pieces, the stripe record and the keep record written to the
    /// boxes: slow, and with no client.
    pub fn send(&self) -> Result<(), Error> {
        let (k, m) = (self.k as u32, self.m as u32);
        // the pool's threads are shared: without this a write could run under
        // what another caller's thread gives way to
        let way = crate::boxes::carried();
        self.files
            .par_iter()
            .zip(self.chosen.par_iter())
            .enumerate()
            .try_for_each(|(i, (f, place))| -> Result<(), Error> {
                crate::boxes::carry_on(&way, || {
                    let store = self.stores.get(place).ok_or(Error::Corrupt("place without a store"))?;
                    let name=piece_name(&self.rec.id,k,m,i as u32);
                    crate::recovery::reserve_write(store.as_ref(),&name,&f.file)?;
                    store.put(&name, &f.file)?;
                    Ok(())
                })
            })?;
        put_stripe_records(&self.stores, &self.st)?;
        put_keep(&self.stores, self.device.as_ref(), &self.signers, &self.st, &self.st.holders, 1, vec![0; self.st.n() as usize]);
        if let Some((dir, bytes)) = &self.keep {
            let name = format!("cache/{}", hex(&self.rec.id));
            // a file of this upload alone, whichever client finishes it
            crate::boxes::atomic_write(dir, &name, bytes, None)?;
            let _ = self.kept.set(Kept(Some(dir.join(name))));
        }
        Ok(())
    }

    /// The bundle this goes up for.
    pub fn bundle(&self) -> Hash {
        self.rec.id
    }
}
