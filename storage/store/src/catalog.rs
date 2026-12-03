use crate::codec::{Reader, Writer};
use crate::stripe::Stripe;
use crate::Error;
use commonty_storage_core::history::Policy;
use commonty_storage_core::index::{merge, sort_ids, sort_versions, Index, Version, VersionId};
use commonty_storage_core::order::Hash;
use commonty_storage_core::ratio::Rule;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// where a chunk's sealed bytes sit inside a bundle
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkLoc {
    pub bundle: Hash,
    pub offset: u64,
    pub sealed: u32,
    pub plain: u32,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxRec {
    pub place: u64,
    pub path: String,
    pub region: String,
    pub home: String,
    pub name: String,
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
}

const MAGIC: &[u8; 12] = b"CTYCATALOG02";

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
        let mut w = Writer::default();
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
        }
        let mut chunks: Vec<(&Hash, &ChunkLoc)> = self
            .chunks
            .iter()
            .filter(|(_, l)| !shared || bundles.iter().any(|b| b.id == l.bundle))
            .collect();
        chunks.sort_by_key(|(h, _)| **h);
        w.u64(chunks.len() as u64);
        for (h, l) in chunks {
            w.raw(h);
            w.raw(&l.bundle);
            w.u64(l.offset);
            w.u32(l.sealed);
            w.u32(l.plain);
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
        w.u64(self.seen.len() as u64);
        for (p, t) in &self.seen {
            w.u64(*p);
            w.u64(*t);
        }
        w.u64(self.pins.len() as u64);
        for (c, t) in &self.pins {
            w.raw(c);
            w.u64(*t);
        }
        w.buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Catalog, Error> {
        let mut r = Reader::new(bytes);
        if r.raw(MAGIC.len())? != MAGIC {
            return Err(Error::Corrupt("not a catalog"));
        }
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
            c.bundles.insert(
                id,
                BundleRec {
                    id,
                    len,
                    state,
                    chunks,
                    stripe,
                    old,
                },
            );
        }
        let n = r.count(80)?;
        for _ in 0..n {
            let id = r.hash()?;
            c.chunks.insert(
                id,
                ChunkLoc {
                    bundle: r.hash()?,
                    offset: r.u64()?,
                    sealed: r.u32()?,
                    plain: r.u32()?,
                },
            );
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
            match self.chunks.get(id) {
                // two devices stored the same chunk: everyone settles on the lower bundle
                Some(mine) if mine.bundle <= loc.bundle => {}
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
