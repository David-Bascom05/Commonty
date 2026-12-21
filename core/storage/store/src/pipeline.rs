use crate::crypto::{chunk_id, random_bytes, seal_chunk_with, Compression};
use crate::erasure;
use crate::keys::Key;
use crate::piece;
use crate::Error;
use commonty_storage_core::order::Hash;
use rayon::prelude::*;

// content-defined chunk sizes: small enough to dedup edits, large enough that
// a movie is a few thousand chunks
pub const MIN_CHUNK: u32 = 256 * 1024;
pub const AVG_CHUNK: u32 = 1024 * 1024;
pub const MAX_CHUNK: u32 = 4 * 1024 * 1024;
// chunking runs on segments this large in parallel; a cut is forced at each
// segment end, costing dedup only around those points
pub const SEGMENT: usize = 64 * 1024 * 1024;
pub const BUNDLE_TARGET: u64 = 16 * 1024 * 1024;

// chunk boundaries as (offset, length)
pub fn cut(data: &[u8]) -> Vec<(usize, usize)> {
    if data.is_empty() {
        return vec![];
    }
    let segments: Vec<(usize, usize)> = (0..data.len())
        .step_by(SEGMENT)
        .map(|s| (s, (s + SEGMENT).min(data.len())))
        .collect();
    segments
        .par_iter()
        .flat_map_iter(|&(start, end)| {
            fastcdc::v2020::FastCDC::new(&data[start..end], MIN_CHUNK, AVG_CHUNK, MAX_CHUNK)
                .map(move |c| (start + c.offset, c.length))
                .collect::<Vec<_>>()
        })
        .collect()
}

pub struct Prepared {
    pub id: Hash,
    pub len: usize,
    // None when the chunk is already stored
    pub sealed: Option<Vec<u8>>,
    // the random key it is sealed under (storage.md, Key hierarchy)
    pub key: Option<Key>,
}

pub fn name_chunks(naming: &Key, data: &[u8], cuts: &[(usize, usize)]) -> Vec<Hash> {
    cuts.par_iter()
        .map(|&(o, l)| chunk_id(naming, &data[o..o + l]))
        .collect()
}

// compresses (where that helps) and seals the chunks `known` does not have,
// in parallel, each under a random key of its own
pub fn prepare(
    data: &[u8],
    cuts: &[(usize, usize)],
    ids: &[Hash],
    known: &(dyn Fn(&Hash) -> bool + Sync),
) -> Result<Vec<Prepared>, Error> {
    prepare_with(data, cuts, ids, known, &Compression::Default)
}

// the same, each chunk compressed as `how` says
pub fn prepare_with(
    data: &[u8],
    cuts: &[(usize, usize)],
    ids: &[Hash],
    known: &(dyn Fn(&Hash) -> bool + Sync),
    how: &Compression,
) -> Result<Vec<Prepared>, Error> {
    // the first copy of a chunk within this file is sealed, later ones refer to it
    let mut first = std::collections::HashSet::new();
    let fresh: Vec<bool> = ids
        .iter()
        .map(|id| !known(id) && first.insert(*id))
        .collect();
    cuts.par_iter()
        .zip(ids.par_iter())
        .zip(fresh.par_iter())
        .map(|((&(o, l), id), &fresh)| {
            let (sealed, key) = if fresh {
                let key: Key = random_bytes()?;
                (Some(seal_chunk_with(&key, id, &data[o..o + l], how)?), Some(key))
            } else {
                (None, None)
            };
            Ok(Prepared {
                id: *id,
                len: l,
                sealed,
                key,
            })
        })
        .collect()
}

pub struct PieceFile {
    pub file: Vec<u8>,
    pub fingerprint: Hash,
    // Merkle root over the piece's blocks, for spot checks
    pub root: Hash,
}

// a bundle's pieces as files ready for boxes, with their fingerprints
pub fn pieces(
    bundle: &Hash,
    bytes: &[u8],
    k: usize,
    m: usize,
) -> Result<(u64, Vec<PieceFile>), Error> {
    let (len, raw) = erasure::split(bytes, k, m)?;
    let files = raw
        .par_iter()
        .enumerate()
        .map(|(i, data)| {
            let (file, fingerprint) = piece::make(bundle, i as u32, k as u32, m as u32, data);
            PieceFile {
                file,
                fingerprint,
                root: piece::root_of(data),
            }
        })
        .collect();
    Ok((len as u64, files))
}
