use crate::codec::{Reader, Writer};
use crate::Error;
use commonty_storage_core::order::Hash;

// A piece on a box: a header naming the stripe it belongs to, a BLAKE3 hash
// of every block, then the data. The piece's fingerprint is the hash of the
// header, block hashes included, so checking it and then each block read
// checks every byte used, even when only part of the piece is read.
pub const BLOCK: usize = 64 * 1024;
const MAGIC: &[u8; 8] = b"CTYPIECE";
const FIXED: usize = 8 + 32 + 4 + 4 + 4 + 8 + 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub bundle: Hash,
    pub index: u32,
    pub k: u32,
    pub m: u32,
    pub len: u64,
    pub blocks: Vec<Hash>,
}

impl Header {
    pub fn size(&self) -> usize {
        FIXED + 32 * self.blocks.len()
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.raw(&self.bundle);
        w.u32(self.index);
        w.u32(self.k);
        w.u32(self.m);
        w.u64(self.len);
        w.u32(BLOCK as u32);
        for b in &self.blocks {
            w.raw(b);
        }
        w.buf
    }

    pub fn fingerprint(&self) -> Hash {
        *blake3::hash(&self.encode()).as_bytes()
    }
}

fn block_count(len: u64) -> u64 {
    len.div_ceil(BLOCK as u64)
}

// header bytes needed before the block hashes can be read
pub const fn fixed_size() -> usize {
    FIXED
}

pub fn make(bundle: &Hash, index: u32, k: u32, m: u32, data: &[u8]) -> (Vec<u8>, Hash) {
    let blocks = data
        .chunks(BLOCK)
        .map(|b| *blake3::hash(b).as_bytes())
        .collect();
    let h = Header {
        bundle: *bundle,
        index,
        k,
        m,
        len: data.len() as u64,
        blocks,
    };
    let mut file = h.encode();
    let fp = *blake3::hash(&file).as_bytes();
    file.extend_from_slice(data);
    (file, fp)
}

/// Frame an owned shard without keeping a second full payload allocation.
/// The header is small (one digest per 64 KiB block); the shard allocation is
/// extended and its payload moved in place.
pub fn make_owned(bundle:&Hash,index:u32,k:u32,m:u32,mut data:Vec<u8>)->(Vec<u8>,Hash){
    let h=Header{bundle:*bundle,index,k,m,len:data.len() as u64,
        blocks:data.chunks(BLOCK).map(|b|*blake3::hash(b).as_bytes()).collect()};
    let header=h.encode();let fingerprint=*blake3::hash(&header).as_bytes();
    let len=data.len();data.reserve_exact(header.len());data.resize(len+header.len(),0);
    data.copy_within(..len,header.len());data[..header.len()].copy_from_slice(&header);
    (data,fingerprint)
}

/// The fingerprint of the piece `data` makes and the digest of its whole file,
/// the file itself never put together.
pub fn digests(bundle: &Hash, index: u32, k: u32, m: u32, data: &[u8]) -> (Hash, Hash) {
    let blocks = data.chunks(BLOCK).map(|b| *blake3::hash(b).as_bytes()).collect();
    let header = Header { bundle: *bundle, index, k, m, len: data.len() as u64, blocks }.encode();
    let mut file = blake3::Hasher::new();
    file.update(&header).update(data);
    (*blake3::hash(&header).as_bytes(), *file.finalize().as_bytes())
}

// the data length a header's fixed part announces, to know how many block
// hashes follow
pub fn announced_len(fixed: &[u8]) -> Result<u64, Error> {
    let mut r = Reader::new(fixed);
    if r.raw(8)? != MAGIC {
        return Err(Error::Tampered("not a piece"));
    }
    r.raw(32 + 12)?;
    let len = r.u64()?;
    if r.u32()? as usize != BLOCK {
        return Err(Error::Tampered("unknown block size"));
    }
    Ok(len)
}

pub fn header_size_for(len: u64) -> usize {
    FIXED + 32 * block_count(len) as usize
}

// a header checked against the fingerprint the owner signed
pub fn parse_header(bytes: &[u8], fingerprint: &Hash) -> Result<Header, Error> {
    let len = announced_len(bytes.get(..FIXED).ok_or(Error::Tampered("short header"))?)?;
    let size = header_size_for(len);
    let head = bytes.get(..size).ok_or(Error::Tampered("short header"))?;
    if blake3::hash(head).as_bytes() != fingerprint {
        return Err(Error::Tampered(
            "piece header does not match its fingerprint",
        ));
    }
    let mut r = Reader::new(head);
    r.raw(8)?;
    let bundle = r.hash()?;
    let index = r.u32()?;
    let k = r.u32()?;
    let m = r.u32()?;
    let len = r.u64()?;
    r.u32()?;
    let mut blocks = Vec::with_capacity(block_count(len) as usize);
    for _ in 0..block_count(len) {
        blocks.push(r.hash()?);
    }
    Ok(Header {
        bundle,
        index,
        k,
        m,
        len,
        blocks,
    })
}

// a whole piece file checked: its data, or Tampered
pub fn verify<'a>(file: &'a [u8], fingerprint: &Hash) -> Result<(Header, &'a [u8]), Error> {
    let h = parse_header(file, fingerprint)?;
    let data = &file[h.size()..];
    if data.len() as u64 != h.len {
        return Err(Error::Tampered("piece has the wrong length"));
    }
    check_blocks(&h, 0, data)?;
    Ok((h, data))
}

// `data` starts at block `first` and runs whole blocks (the last may be short)
pub fn check_blocks(h: &Header, first: usize, data: &[u8]) -> Result<(), Error> {
    for (i, b) in data.chunks(BLOCK).enumerate() {
        let want = h
            .blocks
            .get(first + i)
            .ok_or(Error::Tampered("block beyond the piece"))?;
        if blake3::hash(b).as_bytes() != want {
            return Err(Error::Tampered("piece block does not match its hash"));
        }
    }
    Ok(())
}

// the byte range of whole blocks covering [offset, offset+len) of the data
pub fn block_span(h: &Header, offset: u64, len: u64) -> (usize, u64, u64) {
    let first = (offset / BLOCK as u64) as usize;
    let start = first as u64 * BLOCK as u64;
    let end = (offset + len).div_ceil(BLOCK as u64) * BLOCK as u64;
    let end = end.min(h.len);
    (first, start, end.saturating_sub(start))
}

// A BLAKE3 Merkle tree over a piece's block hashes. Its root goes in the
// owner-signed stripe record, so a spot check can ask for one random block
// and the path to the root: answering needs that block's bytes.
fn node(l: &Hash, r: &Hash) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(b"\x01");
    h.update(l);
    h.update(r);
    *h.finalize().as_bytes()
}

// level by level, an odd last node carried up unchanged
fn levels(leaves: &[Hash]) -> Vec<Vec<Hash>> {
    let mut out = vec![leaves.to_vec()];
    while out.last().is_some_and(|l| l.len() > 1) {
        let prev = out.last().cloned().unwrap_or_default();
        let next = prev
            .chunks(2)
            .map(|p| {
                if p.len() == 2 {
                    node(&p[0], &p[1])
                } else {
                    p[0]
                }
            })
            .collect();
        out.push(next);
    }
    out
}

pub fn root_of(data: &[u8]) -> Hash {
    let leaves: Vec<Hash> = data
        .chunks(BLOCK)
        .map(|b| *blake3::hash(b).as_bytes())
        .collect();
    merkle_root(&leaves)
}

pub fn merkle_root(leaves: &[Hash]) -> Hash {
    levels(leaves)
        .last()
        .and_then(|l| l.first().copied())
        .unwrap_or(*blake3::hash(b"empty piece").as_bytes())
}

// the siblings from leaf `at` up to the root; None for a carried-up level
pub fn merkle_path(leaves: &[Hash], at: usize) -> Vec<Option<Hash>> {
    let mut path = Vec::new();
    let mut i = at;
    for level in levels(leaves).iter().take_while(|l| l.len() > 1) {
        let sib = i ^ 1;
        path.push(level.get(sib).copied());
        i /= 2;
    }
    path
}

pub fn merkle_check(root: &Hash, leaf: &Hash, at: usize, path: &[Option<Hash>]) -> bool {
    let mut h = *leaf;
    let mut i = at;
    for sib in path {
        if let Some(s) = sib {
            h = if i % 2 == 0 { node(&h, s) } else { node(s, &h) };
        } else if i % 2 == 1 {
            return false;
        }
        i /= 2;
    }
    i == 0 && &h == root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pieces_digests_are_those_of_its_file() {
        for len in [0, 1, BLOCK, 3 * BLOCK + 7] {
            let data: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let (file, fingerprint) = make(&[7; 32], 2, 3, 4, &data);
            assert_eq!(digests(&[7; 32], 2, 3, 4, &data), (fingerprint, *blake3::hash(&file).as_bytes()), "{len}");
        }
    }

    #[test]
    fn merkle_paths_check_out_and_wrong_ones_do_not() {
        for n in 1..20usize {
            let leaves: Vec<Hash> = (0..n)
                .map(|i| *blake3::hash(&[i as u8]).as_bytes())
                .collect();
            let root = merkle_root(&leaves);
            for at in 0..n {
                let path = merkle_path(&leaves, at);
                assert!(merkle_check(&root, &leaves[at], at, &path), "n {n} at {at}");
                assert!(!merkle_check(&root, &[9u8; 32], at, &path));
                if n > 1 {
                    assert!(
                        !merkle_check(&root, &leaves[at], (at + 1) % n, &path)
                            || leaves[at] == leaves[(at + 1) % n]
                    );
                }
            }
        }
    }

    #[test]
    fn any_changed_byte_is_found() {
        let data: Vec<u8> = (0..(BLOCK * 2 + 100)).map(|i| i as u8).collect();
        let (file, fp) = make(&[3u8; 32], 1, 2, 1, &data);
        assert_eq!(verify(&file, &fp).unwrap().1, &data[..]);
        // every header byte and a sample of data bytes
        let mut spots: Vec<usize> = (0..header_size_for(data.len() as u64)).collect();
        spots.extend((0..file.len()).step_by(997));
        for i in spots {
            let mut bad = file.clone();
            bad[i] ^= 0x40;
            assert!(verify(&bad, &fp).is_err(), "byte {i} changed unnoticed");
        }
        let mut short = file.clone();
        short.pop();
        assert!(verify(&short, &fp).is_err());
    }
}
