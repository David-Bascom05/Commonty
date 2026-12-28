//! One file of a shared space (docs/design/shared-content.md) as a box needs
//! it to convert it for a member (docs/design/movies.md, A family library on
//! a box): the file's chunks with a key each, the space's salt and the
//! reader key a box asks before it gives a piece. It opens this file and no
//! other: the reader key fetches what is sealed, opens none of it, writes
//! nothing, and stops working when the key set moves.
//!
//! The salt tells whether bytes already known are some chunk of the space,
//! so this goes only to a box whose owner can read the space.
//!
//! Everything here comes from a device over the network: every size is
//! checked before it sizes a buffer, and only a space's pieces are named.
use crate::codec::{Reader, Writer};
use crate::{crypto, erasure, Error};
use std::collections::HashMap;
use std::sync::Arc;
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"commonty space file v1\0";
/// A chunk of a shared space at most (accounts-keys content.rs).
pub const MOST_CHUNK: u32 = 1 << 20;
const MOST_SEALED: u32 = MOST_CHUNK + 65536;
const MOST_BOXES: usize = 4096;
// id, key, three sizes, three pieces and where each was put
const CHUNK_BYTES: usize = 32 + 32 + 3 * 4 + 3 * (32 + 4);

type Key = [u8; 32];

/// Asks one box for a blob's first bytes, so many at most, as the file's reader.
pub type Ask = Arc<dyn Fn(&str, u64) -> std::io::Result<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
pub struct Chunk {
    pub id: Key,
    pub key: Zeroizing<Key>,
    pub size: u32,
    pub sealed: u32,
    pub piece_len: u32,
    pub pieces: [Key; 3],
    /// the boxes the pieces were put on: asked first
    pub at: [Key; 3],
}

#[derive(Clone)]
pub struct SpaceFile {
    /// "s/<record>/<service>/<thing>/"
    pub prefix: String,
    pub salt: Key,
    /// the seed of the key reads are signed with
    pub reader: Zeroizing<Key>,
    pub chunks: Vec<Chunk>,
}

fn prefix_ok(p: &str) -> bool {
    let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let parts: Vec<&str> = p.split('/').collect();
    matches!(parts.as_slice(), ["s", record, service, thing, ""]
        if hex(record) && hex(thing) && !service.is_empty() && service.len() <= 64 && service.bytes().all(|b| b.is_ascii_lowercase()))
}

impl SpaceFile {
    pub fn len(&self) -> u64 {
        self.chunks.iter().map(|c| u64::from(c.size)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut boxes: Vec<Key> = Vec::new();
        let mut index: HashMap<Key, u32> = HashMap::new();
        for at in self.chunks.iter().flat_map(|c| c.at) {
            index.entry(at).or_insert_with(|| {
                boxes.push(at);
                boxes.len() as u32 - 1
            });
        }
        if boxes.len() > MOST_BOXES {
            return Err(Error::Corrupt("too many boxes"));
        }
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.str(&self.prefix);
        w.raw(&self.salt);
        w.raw(&self.reader[..]);
        w.u64(boxes.len() as u64);
        for b in &boxes {
            w.raw(b);
        }
        w.u64(self.chunks.len() as u64);
        for c in &self.chunks {
            w.raw(&c.id);
            w.raw(&c.key[..]);
            w.u32(c.size);
            w.u32(c.sealed);
            w.u32(c.piece_len);
            for (piece, at) in c.pieces.iter().zip(&c.at) {
                w.raw(piece);
                w.u32(index[at]);
            }
        }
        Ok(w.buf)
    }

    pub fn decode(bytes: &[u8]) -> Result<SpaceFile, Error> {
        let mut r = Reader::new(bytes);
        if r.raw(MAGIC.len())? != MAGIC {
            return Err(Error::Corrupt("not a shared space's file"));
        }
        let prefix = r.string()?;
        if !prefix_ok(&prefix) {
            return Err(Error::Corrupt("not a shared space"));
        }
        let salt = r.hash()?;
        let reader = Zeroizing::new(r.hash()?);
        let n = r.count(32)?;
        if n > MOST_BOXES {
            return Err(Error::Corrupt("too many boxes"));
        }
        let boxes = (0..n).map(|_| r.hash()).collect::<Result<Vec<Key>, _>>()?;
        let n = r.count(CHUNK_BYTES)?;
        let mut chunks = Vec::with_capacity(n);
        for _ in 0..n {
            let (id, key) = (r.hash()?, Zeroizing::new(r.hash()?));
            let (size, sealed, piece_len) = (r.u32()?, r.u32()?, r.u32()?);
            if size == 0 || sealed == 0 || size > MOST_CHUNK || sealed > MOST_SEALED || piece_len > MOST_CHUNK || sealed > piece_len.saturating_mul(2) {
                return Err(Error::Corrupt("a chunk's sizes"));
            }
            let (mut pieces, mut at) = ([[0; 32]; 3], [[0; 32]; 3]);
            for i in 0..3 {
                pieces[i] = r.hash()?;
                at[i] = *boxes.get(r.u32()? as usize).ok_or(Error::Corrupt("a box not named"))?;
            }
            chunks.push(Chunk { id, key, size, sealed, piece_len, pieces, at });
        }
        if !r.done() {
            return Err(Error::Corrupt("bytes after a file"));
        }
        Ok(SpaceFile { prefix, salt, reader, chunks })
    }

    /// Chunk `i`, from two of its pieces: each asked of the box it was put
    /// on, then of the others.
    pub fn read(&self, i: usize, boxes: &[(Key, Ask)]) -> Result<Vec<u8>, String> {
        let c = self.chunks.get(i).ok_or("no such chunk")?;
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; 3];
        let mut why = "its boxes do not answer".to_string();
        'found: for elsewhere in [false, true] {
            for (n, (hash, at)) in c.pieces.iter().zip(&c.at).enumerate() {
                if pieces[n].is_some() {
                    continue;
                }
                let name = format!("{}pieces/{}", self.prefix, hex::encode(hash));
                for (_, ask) in boxes.iter().filter(|(k, _)| (k != at) == elsewhere) {
                    match ask(&name, u64::from(c.piece_len) + 1) {
                        Ok(b) if b.len() == c.piece_len as usize && blake3::hash(&b).as_bytes() == hash => {
                            pieces[n] = Some(b);
                            break;
                        }
                        Ok(_) => why = "a piece that is not the one named".into(),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => why = e.to_string(),
                    }
                }
                if pieces.iter().flatten().count() == 2 {
                    break 'found;
                }
            }
        }
        if pieces.iter().flatten().count() < 2 {
            return Err(format!("a part of the film cannot be read: {why}"));
        }
        let data = erasure::restore_data(&pieces, 2, 1, c.piece_len as usize).map_err(|e| e.to_string())?;
        let mut sealed = erasure::join(&data, 2, c.sealed as usize);
        let mut plain = vec![0; c.size as usize];
        crypto::open_chunk(&c.key, &self.salt, &c.id, &mut sealed, &mut plain).map_err(|_| "a chunk that is not the one named")?;
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{MemStore, PieceStore};

    fn film(bytes: &[u8], stores: &[(Key, Arc<MemStore>)]) -> SpaceFile {
        let salt = [5; 32];
        let prefix = format!("s/{}/movies/{}/", "ab".repeat(32), "cd".repeat(32));
        let chunks = bytes.chunks(1000).enumerate().map(|(n, plain)| {
            let key = [n as u8 + 1; 32];
            let id = crypto::chunk_id(&salt, plain);
            let sealed = crypto::seal_chunk(&key, &id, plain).unwrap();
            let (piece_len, cut) = erasure::split(&sealed, 2, 1).unwrap();
            let mut pieces = [[0; 32]; 3];
            for (i, p) in cut.iter().enumerate() {
                pieces[i] = *blake3::hash(p).as_bytes();
                stores[i].1.put(&format!("{prefix}pieces/{}", hex::encode(pieces[i])), p).unwrap();
            }
            Chunk { id, key: Zeroizing::new(key), size: plain.len() as u32, sealed: sealed.len() as u32, piece_len: piece_len as u32,
                pieces, at: [stores[0].0, stores[1].0, stores[2].0] }
        }).collect();
        SpaceFile { prefix, salt, reader: Zeroizing::new([9; 32]), chunks }
    }

    #[test]
    fn a_file_goes_over_whole_and_reads_from_any_two_of_its_boxes() {
        let stores: Vec<(Key, Arc<MemStore>)> = (0..3u8).map(|i| ([i + 1; 32], Arc::new(MemStore::new(1 << 20)))).collect();
        let bytes: Vec<u8> = (0..2500u32).map(|i| (i * 7 % 251) as u8).collect();
        let sent = film(&bytes, &stores).encode().unwrap();
        let asks: Vec<(Key, Ask)> = stores.iter().map(|(k, s)| { let s = s.clone(); (*k, Arc::new(move |name: &str, most| s.get_range(name, 0, most)) as Ask) }).collect();
        let f = SpaceFile::decode(&sent).unwrap();
        assert_eq!((f.len(), f.chunks.len()), (2500, 3));
        for some in [&asks[..], &asks[..2], &asks[1..]] {
            let got: Vec<u8> = (0..3).flat_map(|i| f.read(i, some).unwrap()).collect();
            assert_eq!(got, bytes);
        }
        assert!(f.read(0, &asks[..1]).is_err());
        assert!(f.read(3, &asks).is_err());
        // another chunk's key opens nothing of this one
        let mut other = f.clone();
        other.chunks[0].key = f.chunks[1].key.clone();
        assert!(other.read(0, &asks).is_err());
    }

    #[test]
    fn a_file_cut_short_or_made_up_is_refused() {
        let stores: Vec<(Key, Arc<MemStore>)> = (0..3u8).map(|i| ([i + 1; 32], Arc::new(MemStore::new(1 << 20)))).collect();
        let f = film(&[7; 1500], &stores);
        let sent = f.encode().unwrap();
        for n in 0..sent.len() {
            assert!(SpaceFile::decode(&sent[..n]).is_err(), "cut at {n}");
        }
        assert!(SpaceFile::decode(&[&sent[..], b"x"].concat()).is_err());
        let spoilt: [&dyn Fn(&mut SpaceFile); 6] = [
            &|f| (f.chunks[0].sealed, f.chunks[0].piece_len) = (0, 0),
            &|f| f.prefix = "someone/pieces/".into(),
            &|f| f.prefix = f.prefix.replace("movies", ".."),
            &|f| f.chunks[0].size = MOST_CHUNK + 1,
            &|f| f.chunks[0].piece_len = u32::MAX,
            &|f| f.chunks[0].sealed = f.chunks[0].piece_len * 2 + 1,
        ];
        for spoil in spoilt {
            let mut g = f.clone();
            spoil(&mut g);
            assert!(SpaceFile::decode(&g.encode().unwrap()).is_err());
        }
    }
}
