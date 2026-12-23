use crate::codec::{Reader, Writer};
use crate::stripe::Stripe;
use crate::Error;
use commonty_storage_core::history::Policy;
use commonty_storage_core::index::{
    compare_version, merge, sort_ids, sort_versions, Index, Version, VersionId,
};
use commonty_storage_core::order::Hash;
use commonty_storage_core::ratio::Rule;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

// where a chunk's sealed bytes sit inside a bundle
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkLoc {
    pub bundle: Hash,
    pub offset: u64,
    pub sealed: u32,
    pub plain: u32,
    // its own random key (storage.md, Key hierarchy); none for a chunk from
    // before chunk keys, sealed under its bundle's generation
    pub key: Option<Hash>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRef {
    pub id: Hash,
    pub len: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BundleState {
    // still taking chunks, on this device only
    Open,
    // closed, waiting to be uploaded
    Sealed,
    // its pieces are on boxes
    Stored,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleRec {
    pub id: Hash,
    pub len: u64,
    pub state: BundleState,
    pub chunks: Vec<ChunkRef>,
    pub stripe: Option<Stripe>,
    // the stripe being replaced by a ratio change, kept until the new one is whole
    pub old: Option<Stripe>,
    // the owner key generation its chunks are sealed under
    pub gen: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxRec {
    pub place: u64,
    pub path: String,
    pub region: String,
    pub home: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceKey {
    pub public: [u8; 32],
    pub sealed: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stray {
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub piece: u32,
    pub place: u64,
}

// a folder setting and when it was made: the latest wins when devices merge
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting<T> {
    pub folder: String,
    pub value: T,
    pub time: u64,
    pub device: u64,
}

// Everything a device knows about its owner's files. Saved whole and
// atomically; the shared part is sealed and published for other devices.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub device: u64,
    pub device_name: String,
    pub seq: u64,
    pub index: Index,
    pub manifests: HashMap<Hash, Vec<ChunkRef>>,
    pub chunks: HashMap<Hash, ChunkLoc>,
    pub bundles: BTreeMap<Hash, BundleRec>,
    pub ratios: Vec<Setting<(u64, u64)>>,
    pub keep: Vec<Setting<Policy>>,
    pub boxes: Vec<BoxRec>,
    pub devices: BTreeMap<u64, String>,
    // bundles marked for cleanup, and which devices have seen the mark
    pub condemned: BTreeMap<Hash, BTreeSet<u64>>,
    // bundles deleted for good, so an older copy of a catalog cannot bring them back
    pub gone: BTreeSet<Hash>,
    // when each place last answered
    pub seen: BTreeMap<u64, u64>,
    // chunks saves in progress use, and until when (see Client::pin)
    pub pins: BTreeMap<Hash, u64>,
    // which save of this file the log on disk continues (see Client::save)
    pub snapshot: u64,
    // every device's own key, sealed under a key from the master key, so the
    // recovery key recovers them too
    pub device_keys: BTreeMap<u64, DeviceKey>,
    // devices the owner retired: cleanup stops waiting for them
    pub retired: BTreeSet<u64>,
    // pieces an upload left where it no longer belongs, still to delete
    pub strays: Vec<Stray>,
    // bytes per second repair may move, 0 for no limit
    pub repair_rate: u64,
}

/// The client's catalog, shared with its read copies (`Client::read_copy`): a
/// copy costs a pointer. The client changes one no copy holds. For that it
/// keeps the one before too, and brings it up to date by what was changed
/// since, so that a save costs the same however many files there are. The
/// changes a save or an upload makes go through the calls below, which note
/// them; any other (`DerefMut`: a sync, cleanup) lets the one before go, and the next save
/// beside a read copy copies the whole once
#[derive(Debug, Default)]
pub struct Shared {
    now: Arc<Held>,
    spare: Option<(Arc<Held>, Vec<Changed>)>,
}

#[derive(Clone, Debug, Default)]
struct Held {
    cat: Catalog,
    // the versions another was made from
    parents: BTreeSet<VersionId>,
}

// what the one before lacks: its value is taken from the one now
#[derive(Debug)]
enum Changed {
    Version(Version),
    Manifest(Hash),
    Chunk(Hash),
    Bundle(Hash),
    Pin(Hash),
    Strays,
}

// more than this is not worth noting
const MOST_CHANGED: usize = 4096;

impl Held {
    // whether it was not there
    fn insert_version(&mut self, v: Version) -> bool {
        let vs = &mut self.cat.index.versions;
        let at = vs.partition_point(|x| compare_version(x, &v) == std::cmp::Ordering::Less);
        if vs.get(at).is_some_and(|x| *x == v) {
            return false;
        }
        self.parents.extend(v.parent);
        vs.insert(at, v);
        true
    }

    fn follow(&mut self, now: &Catalog, changed: Vec<Changed>) {
        let cat = &mut self.cat;
        (cat.seq, cat.snapshot) = (now.seq, now.snapshot);
        for c in &changed {
            match c {
                Changed::Version(_) => {}
                Changed::Strays => cat.strays.clone_from(&now.strays),
                Changed::Manifest(h) => match now.manifests.get(h) {
                    Some(v) => drop(cat.manifests.insert(*h, v.clone())),
                    None => drop(cat.manifests.remove(h)),
                },
                Changed::Chunk(h) => match now.chunks.get(h) {
                    Some(v) => drop(cat.chunks.insert(*h, *v)),
                    None => drop(cat.chunks.remove(h)),
                },
                Changed::Bundle(h) => match now.bundles.get(h) {
                    Some(v) => drop(cat.bundles.insert(*h, v.clone())),
                    None => drop(cat.bundles.remove(h)),
                },
                Changed::Pin(h) => match now.pins.get(h) {
                    Some(v) => cat.pins.insert(*h, *v),
                    None => cat.pins.remove(h),
                }
                .map_or((), |_| ()),
            }
        }
        for c in changed {
            if let Changed::Version(v) = c {
                self.insert_version(v);
            }
        }
    }
}

impl Shared {
    pub fn new(cat: Catalog) -> Shared {
        Shared { now: Arc::new(Held { cat, parents: BTreeSet::new() }), spare: None }
    }

    /// Whether another holder (a read copy) shares this catalog now
    pub fn is_shared(&self) -> bool {
        Arc::strong_count(&self.now) > 1
    }

    /// Whether the one before is kept: the next change copies nothing whole
    pub fn keeps_both(&self) -> bool {
        self.spare.is_some()
    }

    // the one now, held by nobody else
    fn own(&mut self) -> &mut Held {
        if self.is_shared() {
            let next = match self.spare.take() {
                Some((mut before, changed)) if Arc::strong_count(&before) == 1 => {
                    Arc::make_mut(&mut before).follow(&self.now.cat, changed);
                    debug_assert!(self.now.parents.len() == before.parents.len() && self.now.cat.index.versions.len() == before.cat.index.versions.len());
                    before
                }
                _ => Arc::new(Held::clone(&self.now)),
            };
            self.spare = Some((std::mem::replace(&mut self.now, next), Vec::new()));
        }
        Arc::make_mut(&mut self.now)
    }

    fn note(&mut self, c: Changed) {
        if let Some((_, changed)) = &mut self.spare {
            changed.push(c);
            if changed.len() > MOST_CHANGED {
                self.spare = None;
            }
        }
    }

    pub fn parents(&self) -> &BTreeSet<VersionId> {
        &self.now.parents
    }

    pub fn rebuild_parents(&mut self) {
        let held = self.own();
        held.parents = held.cat.index.versions.iter().filter_map(|v| v.parent).collect();
        self.spare = None;
    }

    pub fn next_id(&mut self) -> VersionId {
        self.own().cat.next_id()
    }

    pub fn next_snapshot(&mut self) {
        self.own().cat.snapshot += 1;
    }

    // the core's insert, done in place: the same canonical order without a copy
    pub fn insert_version(&mut self, v: Version) -> bool {
        let new = self.own().insert_version(v.clone());
        self.note(Changed::Version(v));
        new
    }

    pub fn put_manifest(&mut self, h: Hash, refs: Vec<ChunkRef>) {
        self.own().cat.manifests.insert(h, refs);
        self.note(Changed::Manifest(h));
    }

    /// What the chunk was before
    pub fn put_chunk(&mut self, id: Hash, loc: ChunkLoc) -> Option<ChunkLoc> {
        let was = self.own().cat.chunks.insert(id, loc);
        self.note(Changed::Chunk(id));
        was
    }

    pub fn bundle_mut(&mut self, id: &Hash) -> Option<&mut BundleRec> {
        self.note_bundle(*id).get_mut(id)
    }

    pub fn put_bundle(&mut self, b: BundleRec) {
        self.note_bundle(b.id).insert(b.id, b);
    }

    pub fn remove_bundle(&mut self, id: &Hash) {
        self.note_bundle(*id).remove(id);
    }

    fn note_bundle(&mut self, id: Hash) -> &mut BTreeMap<Hash, BundleRec> {
        self.own();
        self.note(Changed::Bundle(id));
        &mut self.own().cat.bundles
    }

    pub fn strays_mut(&mut self) -> &mut Vec<Stray> {
        self.own();
        self.note(Changed::Strays);
        &mut self.own().cat.strays
    }

    /// Pinned until then; None: no longer
    pub fn pin(&mut self, id: Hash, until: Option<u64>) {
        let pins = &mut self.own().cat.pins;
        match until {
            Some(t) => pins.insert(id, t),
            None => pins.remove(&id),
        };
        self.note(Changed::Pin(id));
    }
}

/// For a read copy: what the client keeps for its own next change is not its
impl Clone for Shared {
    fn clone(&self) -> Shared {
        Shared { now: self.now.clone(), spare: None }
    }
}

impl From<Catalog> for Shared {
    fn from(c: Catalog) -> Shared {
        Shared::new(c)
    }
}

impl std::ops::Deref for Shared {
    type Target = Catalog;
    fn deref(&self) -> &Catalog {
        &self.now.cat
    }
}

impl std::ops::DerefMut for Shared {
    fn deref_mut(&mut self) -> &mut Catalog {
        // changed in a way not noted
        self.own();
        self.spare = None;
        &mut Arc::make_mut(&mut self.now).cat
    }
}

const MAGIC: &[u8; 12] = b"CTYCATALOG05";
// before chunks had keys of their own
const MAGIC_04: &[u8; 12] = b"CTYCATALOG04";
// before bundles recorded their generation (all 0)
const MAGIC_03: &[u8; 12] = b"CTYCATALOG03";

impl Catalog {
    pub fn rules(&self) -> Vec<Rule> {
        self.ratios
            .iter()
            .map(|s| Rule {
                folder: s.folder.as_bytes().to_vec(),
                k: s.value.0,
                m: s.value.1,
            })
            .collect()
    }

    pub fn next_id(&mut self) -> VersionId {
        self.seq += 1;
        VersionId {
            device: self.device,
            seq: self.seq,
        }
    }

    pub fn encode(&self, shared: bool) -> Vec<u8> {
        self.encode_writer(shared,Writer::default(),false).buf
    }

    pub fn encode_bounded(&self,shared:bool,limit:usize)->Result<Vec<u8>,Error> {
        self.encode_writer(shared,Writer::bounded(limit),false).finish()
    }

    pub fn check_encoded_budget(&self,limit:usize)->Result<(),Error> {self.encode_writer(false,Writer::hashing_bounded(limit),false).finish().map(|_|())}
    pub fn quiet_digest(&self,shared:bool)->[u8;32] {self.encode_writer(shared,Writer::hashing(),true).digest()}
    fn encode_writer(&self,shared:bool,mut w:Writer,quiet:bool)->Writer {
        w.raw(MAGIC);
        w.u64(self.device);
        w.str(&self.device_name);
        w.u64(self.seq);
        w.u64(self.index.versions.len() as u64);
        for v in &self.index.versions {
            put_version(&mut w, v);
        }
        w.u64(self.index.forgotten.len() as u64);
        for id in &self.index.forgotten {
            w.u64(id.device);
            w.u64(id.seq);
        }
        let mut manifests: Vec<(&Hash, &Vec<ChunkRef>)> = self.manifests.iter().collect();
        manifests.sort_by_key(|(h, _)| **h);
        w.u64(manifests.len() as u64);
        for (h, refs) in manifests {
            w.raw(h);
            w.u64(refs.len() as u64);
            for r in refs {
                w.raw(&r.id);
                w.u64(r.len);
            }
        }
        // a device's open and unsent bundles stay private until uploaded
        let bundles: Vec<&BundleRec> = self
            .bundles
            .values()
            .filter(|b| !shared || b.state == BundleState::Stored)
            .collect();
        w.u64(bundles.len() as u64);
        for b in &bundles {
            put_bundle(&mut w, b);
        }
        let mut chunks: Vec<(&Hash, &ChunkLoc)> = self
            .chunks
            .iter()
            .filter(|(_, l)| !shared || self.bundles.get(&l.bundle).is_some_and(|b| b.state == BundleState::Stored))
            .collect();
        chunks.sort_by_key(|(h, _)| **h);
        w.u64(chunks.len() as u64);
        for (h, l) in chunks {
            w.raw(h);
            put_loc(&mut w, l);
        }
        w.u64(self.ratios.len() as u64);
        for s in &self.ratios {
            put_setting_head(&mut w, s);
            w.u64(s.value.0);
            w.u64(s.value.1);
        }
        w.u64(self.keep.len() as u64);
        for s in &self.keep {
            put_setting_head(&mut w, s);
            put_policy(&mut w, &s.value);
        }
        w.u64(self.boxes.len() as u64);
        for b in &self.boxes {
            w.u64(b.place);
            w.str(&b.path);
            w.str(&b.region);
            w.str(&b.home);
            w.str(&b.name);
        }
        w.u64(self.devices.len() as u64);
        for (d, name) in &self.devices {
            w.u64(*d);
            w.str(name);
        }
        w.u64(self.condemned.len() as u64);
        for (b, seen_by) in &self.condemned {
            w.raw(b);
            w.u64(seen_by.len() as u64);
            for d in seen_by {
                w.u64(*d);
            }
        }
        w.u64(self.gone.len() as u64);
        for b in &self.gone {
            w.raw(b);
        }
        w.u64(if quiet{0}else{self.seen.len() as u64});
        for (p, t) in self.seen.iter().filter(|_|!quiet) {
            w.u64(*p);
            w.u64(*t);
        }
        w.u64(self.pins.len() as u64);
        for (c, t) in &self.pins {
            w.raw(c);
            w.u64(*t);
        }
        w.u64(if quiet{0}else{self.snapshot});
        w.u64(self.device_keys.len() as u64);
        for (d, k) in &self.device_keys {
            w.u64(*d);
            w.raw(&k.public);
            w.bytes(&k.sealed);
        }
        w.u64(self.retired.len() as u64);
        for d in &self.retired {
            w.u64(*d);
        }
        let strays: &[Stray] = if shared { &[] } else { &self.strays };
        w.u64(strays.len() as u64);
        for x in strays {
            w.raw(&x.bundle);
            w.u32(x.k);
            w.u32(x.m);
            w.u32(x.piece);
            w.u64(x.place);
        }
        w.u64(self.repair_rate);
        w
    }

    pub fn decode(bytes: &[u8]) -> Result<Catalog, Error> {
        let mut r = Reader::new(bytes);
        let (gens, keys) = match r.raw(MAGIC.len())? {
            m if m == MAGIC => (true, true),
            m if m == MAGIC_04 => (true, false),
            m if m == MAGIC_03 => (false, false),
            _ => return Err(Error::Corrupt("not a catalog")),
        };
        let mut c = Catalog {
            device: r.u64()?,
            device_name: r.string()?,
            seq: r.u64()?,
            ..Catalog::default()
        };
        let n = r.count(8)?;
        let mut versions = Vec::with_capacity(n);
        for _ in 0..n {
            versions.push(get_version(&mut r)?);
        }
        let n = r.count(16)?;
        let mut forgotten = Vec::with_capacity(n);
        for _ in 0..n {
            forgotten.push(VersionId {
                device: r.u64()?,
                seq: r.u64()?,
            });
        }
        // canonical order is the core's; a file that breaks it is rebuilt, not trusted
        c.index = Index {
            versions: if commonty_storage_core::index::versions_canonical(&versions) {
                versions
            } else {
                sort_versions(&versions)
            },
            forgotten: if commonty_storage_core::index::ids_canonical(&forgotten) {
                forgotten
            } else {
                sort_ids(&forgotten)
            },
        };
        let n = r.count(40)?;
        for _ in 0..n {
            let h = r.hash()?;
            let m = r.count(40)?;
            let mut refs = Vec::with_capacity(m);
            for _ in 0..m {
                refs.push(ChunkRef {
                    id: r.hash()?,
                    len: r.u64()?,
                });
            }
            c.manifests.insert(h, refs);
        }
        let n = r.count(40)?;
        for _ in 0..n {
            let b = get_bundle(&mut r, gens)?;
            c.bundles.insert(b.id, b);
        }
        let n = r.count(80)?;
        for _ in 0..n {
            let id = r.hash()?;
            c.chunks.insert(id, get_loc(&mut r, keys)?);
        }
        let n = r.count(24)?;
        for _ in 0..n {
            let (folder, time, device) = get_setting_head(&mut r)?;
            let value = (r.u64()?, r.u64()?);
            c.ratios.push(Setting {
                folder,
                value,
                time,
                device,
            });
        }
        let n = r.count(24)?;
        for _ in 0..n {
            let (folder, time, device) = get_setting_head(&mut r)?;
            let value = get_policy(&mut r)?;
            c.keep.push(Setting {
                folder,
                value,
                time,
                device,
            });
        }
        let n = r.count(40)?;
        for _ in 0..n {
            c.boxes.push(BoxRec {
                place: r.u64()?,
                path: r.string()?,
                region: r.string()?,
                home: r.string()?,
                name: r.string()?,
            });
        }
        let n = r.count(16)?;
        for _ in 0..n {
            let d = r.u64()?;
            c.devices.insert(d, r.string()?);
        }
        let n = r.count(40)?;
        for _ in 0..n {
            let b = r.hash()?;
            let m = r.count(8)?;
            let mut set = BTreeSet::new();
            for _ in 0..m {
                set.insert(r.u64()?);
            }
            c.condemned.insert(b, set);
        }
        let n = r.count(32)?;
        for _ in 0..n {
            c.gone.insert(r.hash()?);
        }
        let n = r.count(16)?;
        for _ in 0..n {
            let p = r.u64()?;
            c.seen.insert(p, r.u64()?);
        }
        let n = r.count(40)?;
        for _ in 0..n {
            let id = r.hash()?;
            c.pins.insert(id, r.u64()?);
        }
        c.snapshot = r.u64()?;
        let n = r.count(48)?;
        for _ in 0..n {
            let d = r.u64()?;
            let public = r.hash()?;
            let sealed = r.bytes()?.to_vec();
            c.device_keys.insert(d, DeviceKey { public, sealed });
        }
        let n = r.count(8)?;
        for _ in 0..n {
            c.retired.insert(r.u64()?);
        }
        let n = r.count(52)?;
        for _ in 0..n {
            c.strays.push(Stray {
                bundle: r.hash()?,
                k: r.u32()?,
                m: r.u32()?,
                piece: r.u32()?,
                place: r.u64()?,
            });
        }
        c.repair_rate = r.u64()?;
        if !r.done() {
            return Err(Error::Corrupt("trailing bytes"));
        }
        Ok(c)
    }

    // Takes in what another device published. The index merges by the core's
    // rules; the rest is content-addressed or last-writer-wins per setting.
    pub fn absorb(&mut self, other: &Catalog) {
        self.index = merge(&self.index, &other.index);
        for (h, refs) in &other.manifests {
            self.manifests.entry(*h).or_insert_with(|| refs.clone());
        }
        self.gone.extend(other.gone.iter().copied());
        for g in &self.gone {
            self.bundles.remove(g);
            self.condemned.remove(g);
        }
        for (id, b) in &other.bundles {
            if b.state != BundleState::Stored || self.gone.contains(id) {
                continue;
            }
            match self.bundles.get_mut(id) {
                None => {
                    self.bundles.insert(*id, b.clone());
                }
                Some(mine) => {
                    let newer = match (&mine.stripe, &b.stripe) {
                        (Some(a), Some(o)) => o.rev > a.rev,
                        (None, Some(_)) => true,
                        _ => false,
                    };
                    if mine.state != BundleState::Stored || newer {
                        *mine = b.clone();
                    }
                }
            }
        }
        for (id, loc) in &other.chunks {
            if self.gone.contains(&loc.bundle) {
                continue;
            }
            // a location in a bundle marked for cleanup (repacked away) loses,
            // then one under an older generation (rewritten after a revoke);
            // otherwise two devices that stored one chunk settle on the lower bundle
            let doomed =
                |b: &Hash| self.condemned.contains_key(b) || other.condemned.contains_key(b);
            let older = |b: &Hash| {
                let g = self
                    .bundles
                    .get(b)
                    .or_else(|| other.bundles.get(b))
                    .map_or(0, |r| r.gen);
                u64::MAX - g
            };
            match self.chunks.get(id) {
                Some(mine)
                    if (doomed(&mine.bundle), older(&mine.bundle), mine.bundle)
                        <= (doomed(&loc.bundle), older(&loc.bundle), loc.bundle) => {}
                _ => {
                    self.chunks.insert(*id, *loc);
                }
            }
        }
        merge_settings(&mut self.ratios, &other.ratios);
        merge_settings(&mut self.keep, &other.keep);
        for b in &other.boxes {
            if !self.boxes.iter().any(|m| m.place == b.place) {
                self.boxes.push(b.clone());
            }
        }
        for (d, name) in &other.devices {
            self.devices.entry(*d).or_insert_with(|| name.clone());
        }
        for (b, seen_by) in &other.condemned {
            if self.gone.contains(b) {
                continue;
            }
            self.condemned
                .entry(*b)
                .or_default()
                .extend(seen_by.iter().copied());
        }
        for (p, t) in &other.seen {
            let e = self.seen.entry(*p).or_insert(*t);
            *e = (*e).max(*t);
        }
        for (d, k) in &other.device_keys {
            self.device_keys.entry(*d).or_insert_with(|| k.clone());
        }
        self.retired.extend(other.retired.iter().copied());
        for (c, t) in &other.pins {
            let e = self.pins.entry(*c).or_insert(*t);
            *e = (*e).max(*t);
        }
    }
}

fn merge_settings<T: Clone>(mine: &mut Vec<Setting<T>>, theirs: &[Setting<T>]) {
    for s in theirs {
        match mine.iter_mut().find(|m| m.folder == s.folder) {
            None => mine.push(s.clone()),
            Some(m) => {
                if (s.time, s.device) > (m.time, m.device) {
                    *m = s.clone();
                }
            }
        }
    }
    mine.sort_by(|a, b| a.folder.cmp(&b.folder));
}

fn put_setting_head<T>(w: &mut Writer, s: &Setting<T>) {
    w.str(&s.folder);
    w.u64(s.time);
    w.u64(s.device);
}

fn get_setting_head(r: &mut Reader) -> Result<(String, u64, u64), Error> {
    Ok((r.string()?, r.u64()?, r.u64()?))
}

fn put_policy(w: &mut Writer, p: &Policy) {
    match *p {
        Policy::Forever => w.u8(0),
        Policy::Thin { all_for, daily_for } => {
            w.u8(1);
            w.u64(all_for);
            w.u64(daily_for);
        }
        Policy::KeepFor { secs } => {
            w.u8(2);
            w.u64(secs);
        }
    }
}

fn get_policy(r: &mut Reader) -> Result<Policy, Error> {
    Ok(match r.u8()? {
        0 => Policy::Forever,
        1 => Policy::Thin {
            all_for: r.u64()?,
            daily_for: r.u64()?,
        },
        2 => Policy::KeepFor { secs: r.u64()? },
        _ => return Err(Error::Corrupt("policy")),
    })
}

fn put_version(w: &mut Writer, v: &Version) {
    w.u64(v.id.device);
    w.u64(v.id.seq);
    w.bytes(&v.path);
    match v.parent {
        None => w.bool(false),
        Some(p) => {
            w.bool(true);
            w.u64(p.device);
            w.u64(p.seq);
        }
    }
    w.raw(&v.content);
    w.u64(v.size);
    w.u64(v.time);
    w.bool(v.deleted);
}

fn get_version(r: &mut Reader) -> Result<Version, Error> {
    let id = VersionId {
        device: r.u64()?,
        seq: r.u64()?,
    };
    let path = r.bytes()?.to_vec();
    let parent = if r.bool()? {
        Some(VersionId {
            device: r.u64()?,
            seq: r.u64()?,
        })
    } else {
        None
    };
    Ok(Version {
        id,
        path,
        parent,
        content: r.hash()?,
        size: r.u64()?,
        time: r.u64()?,
        deleted: r.bool()?,
    })
}

fn put_loc(w: &mut Writer, l: &ChunkLoc) {
    w.raw(&l.bundle);
    w.u64(l.offset);
    w.u32(l.sealed);
    w.u32(l.plain);
    match &l.key {
        None => w.bool(false),
        Some(k) => {
            w.bool(true);
            w.raw(k);
        }
    }
}

fn get_loc(r: &mut Reader, keys: bool) -> Result<ChunkLoc, Error> {
    Ok(ChunkLoc {
        bundle: r.hash()?,
        offset: r.u64()?,
        sealed: r.u32()?,
        plain: r.u32()?,
        key: if keys && r.bool()? { Some(r.hash()?) } else { None },
    })
}

fn put_bundle(w: &mut Writer, b: &BundleRec) {
    w.raw(&b.id);
    w.u64(b.len);
    w.u8(b.state as u8);
    w.u64(b.chunks.len() as u64);
    for c in &b.chunks {
        w.raw(&c.id);
        w.u64(c.len);
    }
    for s in [&b.stripe, &b.old] {
        match s {
            None => w.bool(false),
            Some(s) => {
                w.bool(true);
                w.bytes(&s.encode());
            }
        }
    }
    w.u64(b.gen);
}

fn get_bundle(r: &mut Reader, with_gen: bool) -> Result<BundleRec, Error> {
    let id = r.hash()?;
    let len = r.u64()?;
    let state = match r.u8()? {
        0 => BundleState::Open,
        1 => BundleState::Sealed,
        2 => BundleState::Stored,
        _ => return Err(Error::Corrupt("bundle state")),
    };
    let m = r.count(40)?;
    let mut chunks = Vec::with_capacity(m);
    for _ in 0..m {
        chunks.push(ChunkRef {
            id: r.hash()?,
            len: r.u64()?,
        });
    }
    let mut stripes = [None, None];
    for s in &mut stripes {
        if r.bool()? {
            *s = Some(Stripe::decode(r.bytes()?)?);
        }
    }
    let [stripe, old] = stripes;
    let gen = if with_gen { r.u64()? } else { 0 };
    Ok(BundleRec {
        id,
        len,
        state,
        chunks,
        stripe,
        old,
        gen,
    })
}

// The index log: what each save changed, appended to the file `log` so a save
// costs its own size, not the whole catalog's. Each record carries its length
// and a BLAKE3 checksum; a record cut short by a crash fails the check and is
// dropped with everything after it. The log names the catalog save it
// continues, so an old log is never replayed over a newer catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Version(Version),
    Manifest(Hash, Vec<ChunkRef>),
    Chunk(Hash, ChunkLoc),
    Bundle(Box<BundleRec>),
    Seq(u64),
}

pub const LOG_MAGIC: &[u8; 8] = b"CTYLOG03";
// before chunks had keys of their own
const LOG_MAGIC_02: &[u8; 8] = b"CTYLOG02";
// before bundles recorded their generation
const LOG_MAGIC_01: &[u8; 8] = b"CTYLOG01";

pub fn log_header(snapshot: u64) -> Vec<u8> {
    header_with(LOG_MAGIC, snapshot)
}

fn header_with(magic: &[u8; 8], snapshot: u64) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(magic);
    w.u64(snapshot);
    w.buf
}

pub fn log_record(entries: &[Entry]) -> Vec<u8> {
    frame_record(&record_payload(entries))
}

// one record's bytes, as framed: its length and hash, then itself
pub fn frame_record(payload: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u64(payload.len() as u64);
    w.raw(blake3::hash(payload).as_bytes());
    w.raw(payload);
    w.buf
}

pub fn record_payload(entries: &[Entry]) -> Vec<u8> {
    let mut p = Writer::default();
    p.u64(entries.len() as u64);
    for e in entries {
        match e {
            Entry::Version(v) => {
                p.u8(0);
                put_version(&mut p, v);
            }
            Entry::Manifest(h, refs) => {
                p.u8(1);
                p.raw(h);
                p.u64(refs.len() as u64);
                for r in refs {
                    p.raw(&r.id);
                    p.u64(r.len);
                }
            }
            Entry::Chunk(id, l) => {
                p.u8(2);
                p.raw(id);
                put_loc(&mut p, l);
            }
            Entry::Bundle(b) => {
                p.u8(3);
                put_bundle(&mut p, b);
            }
            Entry::Seq(n) => {
                p.u8(4);
                p.u64(*n);
            }
        }
    }
    p.buf
}

fn get_record(payload: &[u8], gens: bool, keys: bool) -> Result<Vec<Entry>, Error> {
    let mut r = Reader::new(payload);
    let n = r.count(1)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(match r.u8()? {
            0 => Entry::Version(get_version(&mut r)?),
            1 => {
                let h = r.hash()?;
                let m = r.count(40)?;
                let mut refs = Vec::with_capacity(m);
                for _ in 0..m {
                    refs.push(ChunkRef {
                        id: r.hash()?,
                        len: r.u64()?,
                    });
                }
                Entry::Manifest(h, refs)
            }
            2 => {
                let id = r.hash()?;
                Entry::Chunk(id, get_loc(&mut r, keys)?)
            }
            3 => Entry::Bundle(Box::new(get_bundle(&mut r, gens)?)),
            4 => Entry::Seq(r.u64()?),
            _ => return Err(Error::Corrupt("log entry")),
        });
    }
    Ok(out)
}

// the whole records of a log for catalog save `snapshot`, and how many bytes
// of the file they fill; a log for another save gives nothing
pub fn read_log(bytes: &[u8], snapshot: u64) -> (Vec<Vec<Entry>>, usize) {
    read_log_with(bytes, snapshot, None).map_or((vec![], 0), |l| (l.records, l.whole))
}

pub type OpenRecord = dyn Fn(&[u8]) -> Option<Vec<u8>>;

/// What a log holds for its catalog
#[derive(Default)]
pub struct LogRead {
    pub records: Vec<Vec<Entry>>,
    /// the bytes from the start that are whole records
    pub whole: usize,
    /// something was lost that a crash does not explain: a record that does
    /// not read with good ones after it, or a log begun after another catalog
    pub damaged: bool,
}

const HEAD: usize = 16;
const FRAME: usize = 40;

// the record framed at `at`, checked by its own hash: its payload and end
fn framed(bytes: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let head = bytes.get(at..at.checked_add(FRAME)?)?;
    let len = usize::try_from(u64::from_le_bytes(head[..8].try_into().ok()?)).ok()?;
    let end = (at + FRAME).checked_add(len)?;
    let payload = bytes.get(at + FRAME..end)?;
    (len > 0 && blake3::hash(payload).as_bytes() == &head[8..]).then_some((payload, end))
}

// where the next good record after a damaged one at `at` begins
fn after_damage(bytes: &[u8], at: usize) -> Option<usize> {
    (at + 1..bytes.len()).find(|p| framed(bytes, *p).is_some())
}

// whether `next` is where the damaged record at `at` says it ends
fn says_so(bytes: &[u8], at: usize, next: usize) -> bool {
    bytes.get(at..at + 8).and_then(|l| Some(u64::from_le_bytes(l.try_into().ok()?))) == Some((next - at).saturating_sub(FRAME) as u64)
}

/// The records of a log for catalog save `snapshot`, each opened first when
/// the log is sealed at rest. A crash can cut the last record short, and it
/// was never reported done: it is left out without a word. Any other record
/// that does not read is `damaged`, and those after it are read all the same,
/// each by its own check. A record of a newer version is an error: nothing of
/// it may be dropped
pub fn read_log_with(bytes: &[u8], snapshot: u64, open: Option<&OpenRecord>) -> Result<LogRead, Error> {
    let mut out = LogRead::default();
    // a log begun and not yet on the disk: none, cut in its header, or zeros
    if bytes.len() < HEAD || bytes.iter().all(|b| *b == 0) {
        return Ok(out);
    }
    let of = u64::from_le_bytes(bytes[8..HEAD].try_into().unwrap_or_default());
    let now = (true, true);
    let said = [(LOG_MAGIC, now), (LOG_MAGIC_02, (true, false)), (LOG_MAGIC_01, (false, false))].into_iter().find(|(m, _)| bytes.starts_with(&m[..])).map(|x| x.1);
    // whether the first record opens under this very catalog, in this form
    let reads = |(gens, keys): (bool, bool)| {
        let first = framed(bytes, HEAD).and_then(|(p, _)| open?(p));
        first.is_some_and(|p| get_record(&p, gens, keys).is_ok())
    };
    let (gens, keys) = match said {
        Some(form) if of == snapshot && (form == now || open.is_none() || reads(form)) => {
            out.whole = HEAD;
            form
        }
        // its head is damaged, not its records
        _ if reads(now) => {
            out.damaged = true;
            now
        }
        // the log before the catalog just saved, which holds all of it; one
        // after a later catalog than this has saves this lacks
        Some(_) if of != snapshot => {
            out.damaged = of > snapshot && bytes.len() > HEAD;
            return Ok(out);
        }
        None if !bytes.starts_with(&LOG_MAGIC[..6]) => {
            out.damaged = true;
            return Ok(out);
        }
        _ => return Err(newer()),
    };
    let mut at = HEAD;
    while at < bytes.len() {
        let Some((payload, end)) = framed(bytes, at) else {
            let Some(next) = after_damage(bytes, at) else { break };
            out.damaged = true;
            // nothing in a sealed record can pass for one; in a plain one a
            // name could, so there the damaged one's own length has to agree
            if open.is_none() && !says_so(bytes, at, next) {
                break;
            }
            at = next;
            continue;
        };
        at = end;
        let opened;
        let payload = match open {
            Some(f) => match f(payload) {
                Some(p) => {
                    opened = p;
                    &opened[..]
                }
                None => {
                    out.damaged = true;
                    continue;
                }
            },
            None => payload,
        };
        out.records.push(get_record(payload, gens, keys).map_err(|_| newer())?);
        if !out.damaged {
            out.whole = end;
        }
    }
    Ok(out)
}

fn newer() -> Error {
    Error::Refused("a newer version of Commonty saved files here: update the app to open them".into())
}

impl Catalog {
    pub fn apply(&mut self, e: Entry) {
        match e {
            Entry::Version(v) => {
                let vs = &mut self.index.versions;
                let at = vs.partition_point(|x| compare_version(x, &v) == std::cmp::Ordering::Less);
                if vs.get(at) != Some(&v) {
                    vs.insert(at, v);
                }
            }
            Entry::Manifest(h, refs) => {
                self.manifests.insert(h, refs);
            }
            Entry::Chunk(id, l) => {
                // A chunk appended at the end of a still-open bundle extends
                // it here: the log need not repeat the bundle's whole chunk list
                // for every small file (see Client::append_chunks).
                if let Some(rec) = self.bundles.get_mut(&l.bundle) {
                    if rec.state == BundleState::Open && l.offset == rec.len && !self.chunks.contains_key(&id) {
                        rec.chunks.push(ChunkRef { id, len: l.sealed as u64 });
                        rec.len += l.sealed as u64;
                    }
                }
                self.chunks.insert(id, l);
            }
            Entry::Bundle(b) => {
                self.bundles.insert(b.id, *b);
            }
            Entry::Seq(n) => self.seq = self.seq.max(n),
        }
    }
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn a_newer_versions_log_is_an_error_not_an_empty_one() {
        let record = log_record(&[Entry::Seq(7)]);
        let ours = [log_header(3), record.clone()].concat();
        let read = read_log_with(&ours, 3, None).unwrap();
        assert_eq!((read.records.len(), read.whole, read.damaged), (1, ours.len(), false));
        // a later form, then a later kind of entry in this one
        let form = [&b"CTYLOG04"[..], &3u64.to_le_bytes(), &record].concat();
        assert!(read_log_with(&form, 3, None).is_err());
        let mut entry = record_payload(&[Entry::Seq(7)]);
        entry[8] = 200;
        assert!(read_log_with(&[log_header(3), frame_record(&entry)].concat(), 3, None).is_err());
        // the log before this catalog holds nothing it lacks; one after a later catalog does
        assert!(!read_log_with(&ours, 4, None).unwrap().damaged);
        assert!(read_log_with(&ours, 2, None).unwrap().damaged);
    }
}

#[cfg(test)]
mod shared_tests {
    use super::*;

    // Any order of changes, with read copies taken and dropped between them:
    // the client's catalog is the one plain changes make, and a read copy
    // stays as it was when it was taken
    #[test]
    fn the_one_before_brought_up_to_date_is_the_same_catalog() {
        let same = |a: &Catalog, b: &Catalog| {
            assert_eq!((a.seq, a.snapshot, &a.index, &a.manifests, &a.chunks, &a.bundles, &a.pins, &a.strays), (b.seq, b.snapshot, &b.index, &b.manifests, &b.chunks, &b.bundles, &b.pins, &b.strays));
        };
        let mut rng = 7u64;
        let mut next = |n: u64| {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (rng >> 33) % n
        };
        let (mut shared, mut plain) = (Shared::new(Catalog::default()), Catalog::default());
        let mut copies: Vec<(Shared, Catalog)> = Vec::new();
        for step in 0..4000 {
            let id = [next(40) as u8; 32];
            match next(12) {
                0 | 1 => {
                    let (a, b) = (shared.next_id(), plain.next_id());
                    assert_eq!(a, b);
                    let parent = plain.index.versions.get(next(50) as usize).map(|v| v.id);
                    let v = Version { id: a, path: vec![b'a' + next(9) as u8], parent, content: id, size: 1, time: step, deleted: next(5) == 0 };
                    assert!(shared.insert_version(v.clone()) && !shared.insert_version(v.clone()));
                    plain.apply(Entry::Version(v));
                }
                2 => {
                    let refs = vec![ChunkRef { id, len: step }];
                    shared.put_manifest(id, refs.clone());
                    plain.manifests.insert(id, refs);
                }
                3 => {
                    let loc = ChunkLoc { bundle: id, offset: step, sealed: 1, plain: 1, key: None };
                    assert_eq!(shared.put_chunk(id, loc), plain.chunks.insert(id, loc));
                }
                4 => {
                    let b = BundleRec { id, len: step, state: BundleState::Open, chunks: vec![], stripe: None, old: None, gen: 0 };
                    shared.put_bundle(b.clone());
                    plain.bundles.insert(id, b);
                }
                5 => {
                    let (a, b) = (shared.bundle_mut(&id), plain.bundles.get_mut(&id));
                    assert_eq!(a.is_some(), b.is_some());
                    for b in [a, b].into_iter().flatten() {
                        b.len += 1;
                    }
                }
                6 => {
                    shared.remove_bundle(&id);
                    plain.bundles.remove(&id);
                }
                7 => {
                    let until = Some(step).filter(|_| next(2) == 0);
                    shared.pin(id, until);
                    match until {
                        Some(t) => plain.pins.insert(id, t),
                        None => plain.pins.remove(&id),
                    };
                }
                8 => {
                    let stray = Stray { bundle: id, k: 1, m: 1, piece: 0, place: step };
                    shared.strays_mut().push(stray);
                    plain.strays.push(stray);
                    shared.next_snapshot();
                    plain.snapshot += 1;
                }
                // as a sync changes it, not noted
                9 if next(8) == 0 => {
                    shared.manifests.remove(&id);
                    plain.manifests.remove(&id);
                }
                10 | 11 => copies.push((shared.clone(), plain.clone())),
                _ => {}
            }
            while copies.len() > next(4) as usize {
                let (copy, was) = copies.remove(0);
                same(&copy, &was);
            }
            same(&shared, &plain);
            assert_eq!(*shared.parents(), plain.index.versions.iter().filter_map(|v| v.parent).collect());
        }
    }
}
