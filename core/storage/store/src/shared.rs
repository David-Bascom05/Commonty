// A file shared by reference (an album pointing at its owner's copy,
// storage.md, Key hierarchy): what its owner hands the readers, each chunk's
// own key, plain hash and where its sealed bytes sit (Client::shared_chunks),
// as bytes to seal in the shared space; and how a reader without the owner's
// keys reads it from the boxes. The reader's stores answer piece and stripe
// names of the owner's space (at a box, the album's `ref/<storage>/` names);
// nothing else of that space is asked for.
use crate::boxes::PieceStore;
use crate::client::SharedChunk;
use crate::codec::{Reader, Writer};
use crate::stripe::{piece_name, stripe_name, Stripe};
use crate::{crypto, erasure, piece, Error};
use commonty_storage_core::order::Hash;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

const MAGIC: &[u8] = b"commonty shared file v1";
// a sealed chunk is at most a few MiB; a stripe record a few KiB
const MOST_CHUNKS: usize = 1 << 20;

pub fn encode(chunks: &[SharedChunk]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(MAGIC);
    w.u64(chunks.len() as u64);
    for c in chunks {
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

pub fn decode(bytes: &[u8]) -> Result<Vec<SharedChunk>, Error> {
    let mut r = Reader::new(bytes);
    if r.raw(MAGIC.len())? != MAGIC {
        return Err(Error::Corrupt("not a shared file"));
    }
    let n = r.count(32 + 8 + 32 + 32 + 8 + 4)?.min(MOST_CHUNKS);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(SharedChunk {
            id: r.hash()?,
            len: r.u64()?,
            key: r.hash()?,
            hash: r.hash()?,
            offset: r.u64()?,
            sealed: r.u32()?,
            stripe: Stripe::decode(r.bytes()?)?,
        });
    }
    if !r.done() {
        return Err(Error::Corrupt("bytes after a shared file"));
    }
    Ok(out)
}

/// The bundles a shared file's chunks are in: what its readers are granted.
pub fn bundles(chunks: &[SharedChunk]) -> BTreeSet<Hash> {
    chunks.iter().map(|c| c.stripe.bundle).collect()
}

/// Reads shared files from the boxes that hold the owner's pieces, by the
/// place each box has in the owner's stripes.
pub struct RefReader {
    stores: HashMap<u64, Arc<dyn PieceStore>>,
}

impl RefReader {
    pub fn new(stores: HashMap<u64, Arc<dyn PieceStore>>) -> RefReader {
        RefReader { stores }
    }

    /// The whole file: every chunk opened with its own key and held to the
    /// hash the sealed entry names for it.
    pub fn read(&self, chunks: &[SharedChunk]) -> Result<Vec<u8>, Error> {
        let mut out = Vec::with_capacity(chunks.iter().map(|c| c.len as usize).sum());
        for c in chunks {
            out.extend_from_slice(&self.chunk(c)?);
        }
        Ok(out)
    }

    pub fn chunk(&self, c: &SharedChunk) -> Result<Vec<u8>, Error> {
        if c.sealed as u64 > c.stripe.len || c.offset > c.stripe.len - c.sealed as u64 {
            return Err(Error::Tampered("chunk beyond its bundle"));
        }
        let mut sealed = match self.range(&c.stripe, c.offset, c.sealed as u64) {
            Ok(b) => b,
            // the pieces moved since the entry was made: the boxes' word on where
            Err(_) => self.range(&self.fresher(&c.stripe), c.offset, c.sealed as u64)?,
        };
        let mut out = vec![0u8; c.len as usize];
        crypto::open_chunk_hashed(&c.key, &c.id, &c.hash, &mut sealed, &mut out)?;
        Ok(out)
    }

    // the stripe with the holders the boxes list now; only its unsigned
    // holder list is taken, and only from a record with the same signed facts
    fn fresher(&self, known: &Stripe) -> Stripe {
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
                if h.piece < known.n() as u64 && !best.holders.contains(&h) {
                    best.holders.push(h);
                }
            }
        }
        best
    }

    // [offset, offset+len) of the bundle: from its data pieces, else rebuilt
    // from any k pieces
    fn range(&self, stripe: &Stripe, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let plen = stripe.piece_len;
        if plen == 0 {
            return Err(Error::Corrupt("a stripe of empty pieces"));
        }
        let mut out = Vec::with_capacity(len as usize);
        let mut pos = offset;
        while pos < offset + len {
            let p = (pos / plen) as u32;
            let within = pos % plen;
            let take = (offset + len - pos).min(plen - within);
            match self.piece_range(stripe, p, within, take) {
                Ok(b) => out.extend_from_slice(&b),
                Err(_) => out.extend_from_slice(&self.rebuilt(stripe, p, within, take)?),
            }
            pos += take;
        }
        Ok(out)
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
                Ok(bytes[from..from + len as usize].to_vec())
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
        for i in 0..stripe.n() {
            if have == stripe.k as usize {
                break;
            }
            let fp = &stripe.fingerprints[i as usize];
            let name = piece_name(&stripe.bundle, stripe.k, stripe.m, i);
            for h in stripe.holders.iter().filter(|h| h.piece == i as u64) {
                let Some(store) = self.stores.get(&h.place) else { continue };
                let Ok(file) = store.get(&name) else { continue };
                if let Ok((head, data)) = piece::verify(&file, fp) {
                    if head.len == stripe.piece_len {
                        pieces[i as usize] = Some(data.to_vec());
                        have += 1;
                        break;
                    }
                }
            }
        }
        let data = erasure::restore_data(&pieces, stripe.k as usize, stripe.m as usize, stripe.piece_len as usize)?;
        let piece = data.get(p as usize).ok_or(Error::Corrupt("piece index"))?;
        piece
            .get(offset as usize..(offset + len) as usize)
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
}
