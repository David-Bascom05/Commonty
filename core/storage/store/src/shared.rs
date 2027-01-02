// A file shared by reference (an album pointing at its owner's copy,
// storage.md, Key hierarchy): what its owner hands the readers, the keys
// that sign the owner's stripes and each chunk's own key, plain hash and
// where its sealed bytes sit (Client::shared_file), as bytes to seal in the
// shared space; and how a reader without the owner's keys reads it from the
// boxes. The reader's stores answer piece and stripe names of the owner's
// space (at a box, the album's `ref/<storage>/` names); nothing else of that
// space is asked for.
//
// Everything here comes from another member or a box: every size and index
// is checked before it sizes an allocation or picks a piece, every stripe
// must be signed by the owner's keys, and a chunk counts only when it opens
// to the hash named for it.
use crate::boxes::{hurried_first, hurry, quick, PieceStore};
use crate::client::SharedChunk;
use crate::codec::{Reader, Writer};
use crate::keys::Signers;
use crate::pipeline::MAX_CHUNK;
use crate::stripe::{piece_name, stripe_name, Stripe};
use crate::{crypto, erasure, piece, Error};
use commonty_storage_core::nearest::{by_distance, nearest};
use commonty_storage_core::order::Hash;
use commonty_storage_core::ratio::valid_ratio;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

const MAGIC: &[u8] = b"commonty shared file v1";
// a bundle is about 16 MiB (pipeline::BUNDLE_TARGET) and one chunk more
pub const MOST_BUNDLE: u64 = 64 << 20;
// the owner's device keys a shared file may name
const MOST_DEVICES: usize = 256;

/// A shared file: the keys that sign its owner's stripes, and its chunks.
#[derive(Clone, Debug)]
pub struct SharedFile {
    pub signers: Signers,
    pub chunks: Vec<SharedChunk>,
}

pub fn encode(f: &SharedFile) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(MAGIC);
    w.raw(&f.signers.owner);
    match &f.signers.root {
        Some(r) => {
            w.bool(true);
            w.raw(r);
        }
        None => w.bool(false),
    }
    w.u64(f.signers.devices.len() as u64);
    for d in &f.signers.devices {
        w.raw(d);
    }
    w.u64(f.chunks.len() as u64);
    for c in &f.chunks {
        w.raw(&c.id);
        w.u64(c.len);
        w.raw(&c.key);
        w.raw(&c.hash);
        w.u64(c.offset);
        w.u32(c.sealed);
        w.bytes(&c.stripe.encode());
    }
    w.buf
}

pub fn decode(bytes: &[u8]) -> Result<SharedFile, Error> {
    let mut r = Reader::new(bytes);
    if r.raw(MAGIC.len())? != MAGIC {
        return Err(Error::Corrupt("not a shared file"));
    }
    let owner = r.hash()?;
    let root = if r.bool()? { Some(r.hash()?) } else { None };
    let n = r.count(32)?;
    if n > MOST_DEVICES {
        return Err(Error::Corrupt("too many devices"));
    }
    let mut devices = Vec::with_capacity(n);
    for _ in 0..n {
        devices.push(r.hash()?);
    }
    // each chunk takes at least its fixed fields and a stripe's length
    let n = r.count(32 + 8 + 32 + 32 + 8 + 4 + 4)?;
    let mut chunks = Vec::with_capacity(n);
    for _ in 0..n {
        let c = SharedChunk {
            id: r.hash()?,
            len: r.u64()?,
            key: r.hash()?,
            hash: r.hash()?,
            offset: r.u64()?,
            sealed: r.u32()?,
            stripe: Stripe::decode(r.bytes()?)?,
        };
        check_chunk(&c)?;
        chunks.push(c);
    }
    if !r.done() {
        return Err(Error::Corrupt("bytes after a shared file"));
    }
    Ok(SharedFile { signers: Signers { owner, root, devices }, chunks })
}

/// The bundles a shared file's chunks are in: what its readers are granted.
pub fn bundles(chunks: &[SharedChunk]) -> BTreeSet<Hash> {
    chunks.iter().map(|c| c.stripe.bundle).collect()
}

// a stripe whose sizes can be believed: a ratio boxes use, one fingerprint
// and one root per piece, pieces neither empty nor huge, and a bundle that
// fits its data pieces
pub fn check_stripe(s: &Stripe) -> Result<(), Error> {
    let bad = Err(Error::Tampered("a stripe that cannot be"));
    if !valid_ratio(s.k as u64, s.m as u64) {
        return bad;
    }
    let n = s.n() as usize;
    if s.fingerprints.len() != n || s.roots.len() != n {
        return bad;
    }
    if s.piece_len == 0 || s.piece_len > MOST_BUNDLE || s.len == 0 || s.len > MOST_BUNDLE {
        return bad;
    }
    match s.piece_len.checked_mul(s.k as u64) {
        Some(data) if s.len <= data && commonty_storage_core::ratio::piece_len(s.len, s.k as u64) == Some(s.piece_len) => Ok(()),
        _ => bad,
    }
}

// a chunk whose sizes can be believed: no larger than any chunk is made,
// sealed no larger than that chunk can seal to, and inside its bundle
fn check_chunk(c: &SharedChunk) -> Result<(), Error> {
    check_stripe(&c.stripe)?;
    let bad = Err(Error::Tampered("a shared chunk that cannot be"));
    if c.len > MAX_CHUNK as u64 {
        return bad;
    }
    let sealed = c.sealed as u64;
    if sealed < crypto::OVERHEAD as u64 || sealed > (crypto::padded_len(c.len as usize) + crypto::OVERHEAD) as u64 {
        return bad;
    }
    match c.offset.checked_add(sealed) {
        Some(end) if end <= c.stripe.len => Ok(()),
        _ => bad,
    }
}

/// A shared file's length: its chunks' lengths, each checked, summed.
pub fn length(f: &SharedFile) -> Result<u64, Error> {
    f.chunks.iter().try_fold(0u64, |n, c| {
        check_chunk(c)?;
        n.checked_add(c.len).ok_or(Error::Tampered("a shared file that cannot be"))
    })
}

/// Reads one owner's shared files from the boxes that hold the owner's
/// pieces, by the place each box has in the owner's stripes.
pub struct RefReader {
    owner: Hash,
    stores: HashMap<u64, Arc<dyn PieceStore>>,
    ranker: Arc<dyn crate::client::Ranker>,
}

// the parts of one read, at the same time: a phone away from home waits one
// round trip for them, not one each
fn side_by_side<A: Sync>(parts: &[A], read: impl Fn(&A) -> Result<Vec<u8>, Error> + Sync) -> Result<Vec<Vec<u8>>, Error> {
    if let [one] = parts {
        return Ok(vec![read(one)?]);
    }
    let (read, hurry) = (&read, hurry());
    std::thread::scope(|s| {
        let each: Vec<_> = parts.iter().map(|p| { let hurry = hurry.clone(); s.spawn(move || hurry.with(|| read(p))) }).collect();
        each.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

impl RefReader {
    /// `owner`: the storage the stores reach (the album's grant names it).
    pub fn new(owner: Hash, stores: HashMap<u64, Arc<dyn PieceStore>>) -> RefReader {
        RefReader { owner, stores, ranker: Arc::new(crate::client::Flat) }
    }

    pub(crate) fn nearest_first(mut self, ranker: Arc<dyn crate::client::Ranker>) -> RefReader {
        self.ranker = ranker;
        self
    }

    fn distances(&self, stripe: &Stripe) -> Vec<u64> {
        let of = |i| stripe.holders.iter().filter(move |h| h.piece == i && self.stores.contains_key(&h.place)).map(|h| self.ranker.distance(h.place)).min();
        (0..stripe.n() as u64).map(|i| of(i).unwrap_or(u64::MAX)).collect()
    }

    /// The whole file: every stripe signed by the owner's keys, every chunk
    /// opened with its own key and held to the hash named for it.
    pub fn read(&self, f: &SharedFile) -> Result<Vec<u8>, Error> {
        if f.signers.owner != self.owner {
            return Err(Error::Tampered("a shared file of another owner"));
        }
        let mut out = Vec::new();
        for c in &f.chunks {
            out.extend_from_slice(&self.chunk(&f.signers, c)?);
        }
        Ok(out)
    }

    /// `[offset, offset+len)` of the file, cut at its end (a video played
    /// by ranges): only the chunks covering it are read, each checked as
    /// `read` checks it.
    pub fn range(&self, f: &SharedFile, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        self.range_with(f, offset, len, true)
    }

    fn range_with(&self, f: &SharedFile, offset: u64, len: u64, hashed: bool) -> Result<Vec<u8>, Error> {
        if f.signers.owner != self.owner {
            return Err(Error::Tampered("a shared file of another owner"));
        }
        let end = offset.saturating_add(len).min(length(f)?);
        let mut out = Vec::with_capacity(end.saturating_sub(offset).min(MOST_BUNDLE) as usize);
        let mut at = 0u64;
        for c in &f.chunks {
            let next = at + c.len;
            if next > offset && at < end {
                let bytes = self.chunk_with(&f.signers, c, hashed)?;
                let from = (offset.max(at) - at) as usize;
                let to = (end.min(next) - at) as usize;
                out.extend_from_slice(bytes.get(from..to).ok_or(Error::Tampered("a chunk shorter than named"))?);
            }
            if next >= end {
                break;
            }
            at = next;
        }
        Ok(out)
    }

    /// The same range of a file a box converts for its owner (movies.md,
    /// Playing; Client::keyed_file): each chunk held to its own key's tag,
    /// its sealed bytes to the stripes the owner signed, and no hash.
    pub fn range_keyed(&self, f: &SharedFile, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        self.range_with(f, offset, len, false)
    }

    /// Chunk `i` of a file a box converts, opened as `range_keyed` opens
    /// each (the converter keeps those it reads, storage-net convert.rs).
    pub fn chunk_keyed(&self, f: &SharedFile, i: usize) -> Result<Vec<u8>, Error> {
        if f.signers.owner != self.owner {
            return Err(Error::Tampered("a shared file of another owner"));
        }
        let c = f.chunks.get(i).ok_or(Error::Corrupt("chunk index"))?;
        self.chunk_with(&f.signers, c, false)
    }

    fn chunk(&self, signers: &Signers, c: &SharedChunk) -> Result<Vec<u8>, Error> {
        self.chunk_with(signers, c, true)
    }

    fn chunk_with(&self, signers: &Signers, c: &SharedChunk, hashed: bool) -> Result<Vec<u8>, Error> {
        check_chunk(c)?;
        if !c.stripe.valid(signers) {
            return Err(Error::Tampered("a stripe its owner did not sign"));
        }
        let at = (c.offset, c.sealed as u64);
        let mut sealed = match self.bundle_range(&c.stripe, at.0, at.1) {
            Ok(b) => b,
            // the pieces moved since the entry was made: the boxes' word on where
            Err(_) => self.bundle_range(&self.fresher(&c.stripe), at.0, at.1)?,
        };
        let mut out = vec![0u8; c.len as usize];
        if hashed {
            crypto::open_chunk_hashed(&c.key, &c.id, &c.hash, &mut sealed, &mut out)?;
        } else {
            crypto::open_chunk_keyed(&c.key, &c.id, &mut sealed, &mut out)?;
        }
        Ok(out)
    }

    // the stripe with the holders the boxes list now; only its unsigned
    // holder list is taken, and only from a record with the same signed facts
    pub(crate) fn fresher(&self, known: &Stripe) -> Stripe {
        let mut best = known.clone();
        let name = stripe_name(&known.bundle, known.k, known.m);
        for s in self.stores.values() {
            let Some(st) = s.get(&name).ok().and_then(|b| Stripe::decode(&b).ok()) else {
                continue;
            };
            let same = (st.bundle, st.k, st.m, st.piece_len, st.len) == (known.bundle, known.k, known.m, known.piece_len, known.len)
                && st.fingerprints == known.fingerprints
                && st.roots == known.roots;
            if !same {
                continue;
            }
            for h in st.holders {
                if h.piece < known.n() as u64 && !best.holders.contains(&h) && best.holders.len() < 4 * known.n() as usize {
                    best.holders.push(h);
                }
            }
        }
        best
    }

    // [offset, offset+len) of the bundle (checked inside it), from the nearest
    // k pieces as the client reads it (`Client::fetch_range`), else rebuilt
    // from any k
    pub(crate) fn bundle_range(&self, stripe: &Stripe, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let plen = stripe.piece_len;
        let end = offset.checked_add(len).filter(|e| *e <= stripe.len && plen > 0).ok_or(Error::Tampered("range beyond its bundle"))?;
        let mut parts = Vec::new();
        let mut pos = offset;
        while pos < end {
            let p = u32::try_from(pos / plen).map_err(|_| Error::Corrupt("piece index"))?;
            let take = (end - pos).min(plen - pos % plen);
            parts.push((p, pos % plen, take));
            pos += take;
        }
        let quick = quick();
        hurried_first(|| {
            let near = nearest(&self.distances(stripe), stripe.k as u64);
            let read = side_by_side(&parts, |&(p, within, take)| {
                if near.len() == stripe.k as usize && !near.contains(&(p as u64)) {
                    if let Ok(b) = self.decoded(stripe, &near, p, within, take) {
                        return Ok(b);
                    }
                }
                self.piece_range(stripe, p, within, take).or_else(|e| {
                    if !quick { return self.rebuilt(stripe, p, within, take); }
                    let others: Vec<u64> = by_distance(&self.distances(stripe)).into_iter().filter(|i| *i != p as u64).take(stripe.k as usize).collect();
                    if others.len() == stripe.k as usize { self.decoded(stripe, &others, p, within, take) } else { Err(e) }
                })
            })?;
            Ok(read.concat())
        })
    }

    // part of data piece `p`, from the same 64-byte-aligned range of the
    // pieces `near` (k of them)
    fn decoded(&self, stripe: &Stripe, near: &[u64], p: u32, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let from = offset / 64 * 64;
        let to = (offset + len).div_ceil(64).saturating_mul(64).min(stripe.piece_len);
        let got = side_by_side(near, |&i| self.piece_range(stripe, i as u32, from, to - from))?;
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; stripe.n() as usize];
        for (i, b) in near.iter().zip(got) {
            pieces[*i as usize] = Some(b);
        }
        let data = erasure::restore_data(&pieces, stripe.k as usize, stripe.m as usize, (to - from) as usize)?;
        let at = (offset - from) as usize;
        data.get(p as usize).and_then(|d| d.get(at..at + len as usize)).map(<[u8]>::to_vec).ok_or(Error::Corrupt("range beyond its piece"))
    }

    fn piece_range(&self, stripe: &Stripe, p: u32, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let fp = stripe.fingerprints.get(p as usize).ok_or(Error::Corrupt("piece index"))?;
        let name = piece_name(&stripe.bundle, stripe.k, stripe.m, p);
        let mut last = Error::NotEnoughPieces { have: 0, need: 1 };
        for h in stripe.holders.iter().filter(|h| h.piece == p as u64) {
            let Some(store) = self.stores.get(&h.place) else { continue };
            let attempt = (|| {
                let head = store.get_range(&name, 0, piece::header_size_for(stripe.piece_len) as u64)?;
                let head = piece::parse_header(&head, fp)?;
                if head.len != stripe.piece_len || head.index != p || head.bundle != stripe.bundle {
                    return Err(Error::Tampered("piece header names another piece"));
                }
                let (first, start, span) = piece::block_span(&head, offset, len);
                let bytes = store.get_range(&name, head.size() as u64 + start, span)?;
                if bytes.len() as u64 != span {
                    return Err(Error::Tampered("piece shorter than its header says"));
                }
                piece::check_blocks(&head, first, &bytes)?;
                let from = (offset - start) as usize;
                bytes
                    .get(from..from + len as usize)
                    .map(<[u8]>::to_vec)
                    .ok_or(Error::Tampered("piece shorter than its header says"))
            })();
            match attempt {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    // data piece `p`'s range, decoded from whole pieces any k boxes hold
    fn rebuilt(&self, stripe: &Stripe, p: u32, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; stripe.n() as usize];
        let mut have = 0;
        for i in by_distance(&self.distances(stripe)).into_iter().map(|i| i as u32) {
            if have == stripe.k as usize {
                break;
            }
            let Some(fp) = stripe.fingerprints.get(i as usize) else { break };
            let name = piece_name(&stripe.bundle, stripe.k, stripe.m, i);
            for h in stripe.holders.iter().filter(|h| h.piece == i as u64) {
                let Some(store) = self.stores.get(&h.place) else { continue };
                let Ok(file) = store.get(&name) else { continue };
                if let Ok((head, data)) = piece::verify(&file, fp) {
                    if head.len == stripe.piece_len && head.index == i && head.bundle == stripe.bundle {
                        if let Some(slot) = pieces.get_mut(i as usize) {
                            *slot = Some(data.to_vec());
                            have += 1;
                        }
                        break;
                    }
                }
            }
        }
        let data = erasure::restore_data(&pieces, stripe.k as usize, stripe.m as usize, stripe.piece_len as usize)?;
        let end = offset.checked_add(len).ok_or(Error::Corrupt("range beyond its piece"))?;
        data.get(p as usize)
            .and_then(|piece| piece.get(offset as usize..end as usize))
            .map(<[u8]>::to_vec)
            .ok_or(Error::Corrupt("range beyond its piece"))
    }
}

/// A box as a shared file's reader reaches it: the owner's piece and stripe
/// names under `prefix` (at a box, the namespace's `ref/<storage>/`), read
/// only.
pub struct Prefixed {
    inner: Arc<dyn PieceStore>,
    prefix: String,
}

impl Prefixed {
    pub fn new(inner: Arc<dyn PieceStore>, prefix: String) -> Prefixed {
        Prefixed { inner, prefix }
    }
}

fn read_only() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, "a shared file is read only")
}

impl PieceStore for Prefixed {
    fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { Err(read_only()) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.inner.get(&format!("{}{name}", self.prefix)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.inner.get_range(&format!("{}{name}", self.prefix), offset, len)
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.inner.exists(&format!("{}{name}", self.prefix)) }
    fn delete(&self, _: &str) -> std::io::Result<()> { Err(read_only()) }
    fn list(&self, _: &str) -> std::io::Result<Vec<String>> { Err(read_only()) }
    fn free(&self) -> std::io::Result<u64> { self.inner.free() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { self.inner.takes_checkpoints() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        crate::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    crate::no_retention!();
}
