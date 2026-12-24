use crate::keys::Key;
use crate::Error;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, Tag, XChaCha20Poly1305, XNonce};
use commonty_storage_core::order::Hash;
use commonty_storage_core::pad::padme;

pub const NONCE: usize = 24;
pub const TAG: usize = 16;
pub const OVERHEAD: usize = NONCE + TAG;

// A chunk's codec, the first byte of its sealed payload: lossless only, so a
// chunk always reads back bit for bit. New codecs take new numbers.
pub const CODEC_NONE: u8 = 0;
pub const CODEC_ZSTD: u8 = 1;
const ZSTD_LEVEL: i32 = 1;
// compression is tried on this much of a chunk first; data that does not
// shrink there (photos, video, music) is stored raw without more work
const SAMPLE: usize = 64 * 1024;
// chunks sealed since the codec byte bind this tag with their name, so an old
// chunk can never be taken for a new one or the other way round
const CHUNK_V2: &[u8; 17] = b"commonty chunk v2";

// a chunk's name: BLAKE3 keyed to the owner, so equal chunks share a name and
// a box learns nothing from it
pub fn chunk_id(key: &Key, data: &[u8]) -> Hash {
    *blake3::keyed_hash(key, data).as_bytes()
}

// A commitment to a key, recorded beside what it seals: XChaCha20-Poly1305
// does not commit to its key, so a sealed thing that opens under two keys
// (an invisible salamander) is told apart by this, never by the tag alone.
pub fn key_commit(key: &Key) -> Hash {
    blake3::derive_key("commonty file key commit", key)
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut b = [0u8; N];
    #[cfg(feature = "seeded-chance")]
    if seeded::fill(&mut b) {
        return Ok(b);
    }
    getrandom::getrandom(&mut b).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    Ok(b)
}

/// A test's own chance in place of the system's, on the thread that asks for
/// it, so that a seed is one run. Never in a release
#[cfg(feature = "seeded-chance")]
pub mod seeded {
    use std::cell::Cell;

    thread_local! {
        static NEXT: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
    }

    pub fn seed(seed: u64) {
        NEXT.with(|n| n.set(Some((seed, 0))));
    }

    pub(super) fn fill(out: &mut [u8]) -> bool {
        NEXT.with(|n| {
            let Some((seed, at)) = n.get() else { return false };
            n.set(Some((seed, at + 1)));
            blake3::Hasher::new().update(&seed.to_le_bytes()).update(&at.to_le_bytes()).finalize_xof().fill(out);
            true
        })
    }
}

// XChaCha20-Poly1305 with a random nonce, bound to `aad`: nonce, ciphertext, tag
pub fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    let nonce: [u8; NONCE] = random_bytes()?;
    let mut out = Vec::with_capacity(plain.len() + OVERHEAD);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(plain);
    let cipher = XChaCha20Poly1305::new(key.into());
    let tag = cipher
        .encrypt_in_place_detached(XNonce::from_slice(&nonce), aad, &mut out[NONCE..])
        .map_err(|_| Error::Crypto)?;
    out.extend_from_slice(&tag);
    Ok(out)
}

fn chunk_aad(id: &Hash) -> [u8; 49] {
    let mut a = [0u8; 49];
    a[..17].copy_from_slice(CHUNK_V2);
    a[17..].copy_from_slice(id);
    a
}

fn zstd_shrinks(plain: &[u8]) -> Option<Vec<u8>> {
    if plain.len() > SAMPLE {
        let sample = zstd::bulk::compress(&plain[..SAMPLE], ZSTD_LEVEL).ok()?;
        if sample.len() >= SAMPLE - SAMPLE / 32 {
            return None;
        }
    }
    let packed = zstd::bulk::compress(plain, ZSTD_LEVEL).ok()?;
    (packed.len() < plain.len()).then_some(packed)
}

// codec byte, then the body's length, then the body, then zeros
const HEAD: usize = 5;

// how long a chunk's sealed payload is for a body of `body` bytes: padded to
// its Padmé length, so a box learns only the top bits of a compressed size
pub fn padded_len(body: usize) -> usize {
    padme((body + HEAD) as u64) as usize
}

// a chunk compressed where that shrinks it, then padded and sealed with its
// codec byte: nonce, ciphertext of (codec, length, body, zeros), tag
pub fn seal_chunk(key: &Key, id: &Hash, plain: &[u8]) -> Result<Vec<u8>, Error> {
    let packed = zstd_shrinks(plain);
    let (codec, body) = match &packed {
        Some(p) => (CODEC_ZSTD, p.as_slice()),
        None => (CODEC_NONE, plain),
    };
    let len = u32::try_from(body.len()).map_err(|_| Error::Refused("chunk too large".into()))?;
    let nonce: [u8; NONCE] = random_bytes()?;
    let padded = padded_len(body.len());
    let mut out = Vec::with_capacity(padded + OVERHEAD);
    out.extend_from_slice(&nonce);
    out.push(codec);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(body);
    out.resize(NONCE + padded, 0);
    let cipher = XChaCha20Poly1305::new(key.into());
    let tag = cipher
        .encrypt_in_place_detached(
            XNonce::from_slice(&nonce),
            &chunk_aad(id),
            &mut out[NONCE..],
        )
        .map_err(|_| Error::Crypto)?;
    out.extend_from_slice(&tag);
    Ok(out)
}

// the body of an opened payload: its length must fit, the payload must be
// exactly that length's padding, and the padding zeros
fn unpad(payload: &[u8]) -> Result<(u8, &[u8]), Error> {
    let bad = Error::Tampered("chunk padding");
    let head = payload
        .get(..HEAD)
        .ok_or(Error::Tampered("chunk padding"))?;
    let n = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if n > payload.len() - HEAD || padded_len(n) != payload.len() {
        return Err(bad);
    }
    let (body, pad) = payload[HEAD..].split_at(n);
    if pad.iter().any(|&b| b != 0) {
        return Err(bad);
    }
    Ok((head[0], body))
}

// A sealed chunk opened into `out`, which is exactly as long as the chunk's
// recorded plain size: decompression never writes more, so a chunk that
// claims to grow past it (a decompression bomb) is refused. Chunks sealed
// before codecs existed (no codec byte, the bare name as associated data)
// still open. `sealed` is decrypted in place. What opens must hash, keyed
// with `naming`, to `id` (the name the signed manifest gives it): a tag that
// verifies proves nothing of which plaintext was meant, since anyone who
// holds the key could have sealed it.
pub fn open_chunk(
    key: &Key,
    naming: &Key,
    id: &Hash,
    sealed: &mut [u8],
    out: &mut [u8],
) -> Result<(), Error> {
    open_chunk_unchecked(key, id, sealed, out)?;
    if chunk_id(naming, out) != *id {
        out.fill(0);
        return Err(Error::Tampered("chunk does not match its name"));
    }
    Ok(())
}

// The same for a reader who is not the owner (an album pointing at the
// owner's copy): it holds no naming key, so the chunk is held to the plain
// BLAKE3 hash of its plaintext that the signed entry it came by names.
pub fn open_chunk_hashed(
    key: &Key,
    id: &Hash,
    hash: &Hash,
    sealed: &mut [u8],
    out: &mut [u8],
) -> Result<(), Error> {
    open_chunk_unchecked(key, id, sealed, out)?;
    if blake3::hash(out).as_bytes() != hash {
        out.fill(0);
        return Err(Error::Tampered("chunk does not match its hash"));
    }
    Ok(())
}

// The same for a box converting one video for its owner (movies.md,
// Playing): it is handed the chunks' own keys over a connection the owner's
// device dialed, and no hash, since naming one means reading the whole file
// first. What it opens is held to its key's tag; the sealed bytes it reads
// are held, before that, to the stripes the owner signed (shared.rs).
pub fn open_chunk_keyed(key: &Key, id: &Hash, sealed: &mut [u8], out: &mut [u8]) -> Result<(), Error> {
    open_chunk_unchecked(key, id, sealed, out)
}

fn open_chunk_unchecked(
    key: &Key,
    id: &Hash,
    sealed: &mut [u8],
    out: &mut [u8],
) -> Result<(), Error> {
    if sealed.len() < OVERHEAD || sealed.len() > padded_len(out.len()) + OVERHEAD {
        return Err(Error::Tampered("chunk length"));
    }
    let (nonce, rest) = sealed.split_at_mut(NONCE);
    let at = rest.len() - TAG;
    let (body, tag) = rest.split_at_mut(at);
    let nonce: &[u8; NONCE] = (&*nonce).try_into().map_err(|_| Error::Crypto)?;
    let tag: &[u8; TAG] = (&*tag).try_into().map_err(|_| Error::Crypto)?;
    // the old format is exactly the plain size; a new chunk is that long only
    // by chance, so the old format is tried first there
    if body.len() == out.len() {
        out.copy_from_slice(body);
        if open_in_place(key, id, nonce, out, tag).is_ok() {
            return Ok(());
        }
    }
    open_in_place(key, &chunk_aad(id), nonce, body, tag)?;
    let (codec, data) = unpad(body)?;
    match codec {
        CODEC_NONE if data.len() == out.len() => {
            out.copy_from_slice(data);
            Ok(())
        }
        CODEC_ZSTD => {
            let n = zstd::bulk::Decompressor::new()
                .and_then(|mut d| d.decompress_to_buffer(data, out))
                .map_err(|_| Error::Tampered("chunk does not decompress to its size"))?;
            if n != out.len() {
                return Err(Error::Tampered("chunk does not decompress to its size"));
            }
            Ok(())
        }
        CODEC_NONE => Err(Error::Tampered("chunk length")),
        _ => Err(Error::Corrupt("a chunk codec this version does not know")),
    }
}

pub fn open(key: &Key, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, Error> {
    if sealed.len() < OVERHEAD {
        return Err(Error::Tampered("sealed data too short"));
    }
    let (nonce, rest) = sealed.split_at(NONCE);
    let (body, tag) = rest.split_at(rest.len() - TAG);
    let mut plain = body.to_vec();
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt_in_place_detached(
            XNonce::from_slice(nonce),
            aad,
            &mut plain,
            Tag::from_slice(tag),
        )
        .map_err(|_| Error::Tampered("chunk failed authentication"))?;
    Ok(plain)
}

// opens a sealed chunk whose ciphertext already sits in `body`, in place
pub fn open_in_place(
    key: &Key,
    aad: &[u8],
    nonce: &[u8; NONCE],
    body: &mut [u8],
    tag: &[u8; TAG],
) -> Result<(), Error> {
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt_in_place_detached(XNonce::from_slice(nonce), aad, body, Tag::from_slice(tag))
        .map_err(|_| Error::Tampered("chunk failed authentication"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize) -> Vec<u8> {
        let mut s = 0x9e3779b97f4a7c15u64;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                s as u8
            })
            .collect()
    }

    fn open_to(key: &Key, id: &Hash, sealed: &[u8], len: usize) -> Result<Vec<u8>, Error> {
        let mut out = vec![0u8; len];
        open_chunk_unchecked(key, id, &mut sealed.to_vec(), &mut out).map(|_| out)
    }

    // A chunk sealed under the right key whose plaintext is not the one its
    // name commits to (a member, or a key that opens it to something else):
    // refused, and nothing of it is left in `out`.
    #[test]
    fn a_chunk_opens_only_to_the_plaintext_its_name_commits_to() {
        let key = [3u8; 32];
        let naming = [9u8; 32];
        let good = noise(5000);
        let id = chunk_id(&naming, &good);
        let sealed = seal_chunk(&key, &id, &good).unwrap();
        let mut out = vec![0u8; good.len()];
        open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut out).unwrap();
        assert_eq!(out, good);
        // the same name, other bytes, sealed by someone holding the key
        let mut evil = good.clone();
        evil[17] ^= 1;
        let forged = seal_chunk(&key, &id, &evil).unwrap();
        let mut out = vec![0u8; good.len()];
        assert!(open_chunk(&key, &naming, &id, &mut forged.clone(), &mut out).is_err());
        assert!(out.iter().all(|&b| b == 0));
        // a chunk swapped in under another chunk's name
        let other = noise(4000);
        let swapped = seal_chunk(&key, &id, &other).unwrap();
        let mut out = vec![0u8; other.len()];
        assert!(open_chunk(&key, &naming, &id, &mut swapped.clone(), &mut out).is_err());
        // the right bytes under another naming key
        let mut out = vec![0u8; good.len()];
        assert!(open_chunk(&key, &[1u8; 32], &id, &mut sealed.clone(), &mut out).is_err());
    }

    #[test]
    fn key_commitments_differ_per_key_and_from_the_key() {
        assert_ne!(key_commit(&[1u8; 32]), key_commit(&[2u8; 32]));
        assert_ne!(key_commit(&[1u8; 32]), [1u8; 32]);
        assert_eq!(key_commit(&[1u8; 32]), key_commit(&[1u8; 32]));
    }

    #[test]
    fn chunks_round_trip_compressed_or_raw() {
        let key = [3u8; 32];
        let id = [5u8; 32];
        let text: Vec<u8> = b"the same line again and again\n".repeat(40_000);
        let sealed = seal_chunk(&key, &id, &text).unwrap();
        assert!(sealed.len() < text.len() / 10, "text compresses");
        assert_eq!(open_to(&key, &id, &sealed, text.len()).unwrap(), text);
        for len in [0, 1, 100, 70_000, 1 << 20] {
            let raw = noise(len);
            let sealed = seal_chunk(&key, &id, &raw).unwrap();
            // incompressible data is stored as it is, padded
            assert_eq!(sealed.len(), padded_len(raw.len()) + OVERHEAD);
            assert_eq!(
                padme((sealed.len() - OVERHEAD) as u64),
                (sealed.len() - OVERHEAD) as u64
            );
            assert_eq!(open_to(&key, &id, &sealed, len).unwrap(), raw);
            assert!(open_to(&key, &[6u8; 32], &sealed, len).is_err());
            assert!(open_to(&[4u8; 32], &id, &sealed, len).is_err());
        }
    }

    #[test]
    fn chunks_sealed_before_codecs_still_open() {
        let key = [3u8; 32];
        let id = [5u8; 32];
        for data in [noise(5000), vec![0u8; 5000]] {
            let old = seal(&key, &id, &data).unwrap();
            assert_eq!(open_to(&key, &id, &old, data.len()).unwrap(), data);
            assert!(open_to(&key, &id, &old, data.len() + 1).is_err());
        }
    }

    // a chunk recorded as 1000 bytes that decompresses to a megabyte, sealed
    // with the right key (as a device that turned would): refused, and never
    // more than 1000 bytes written
    #[test]
    fn a_decompression_bomb_is_refused() {
        let key = [3u8; 32];
        let id = [5u8; 32];
        let bomb = zstd::bulk::compress(&vec![0u8; 1 << 20], 19).unwrap();
        let sealed = seal(&key, &chunk_aad(&id), &payload(CODEC_ZSTD, &bomb)).unwrap();
        assert!(sealed.len() < 1000);
        assert!(open_to(&key, &id, &sealed, 1000).is_err());
        assert!(open_to(&key, &id, &sealed, (1 << 20) - 1).is_err());
        assert_eq!(
            open_to(&key, &id, &sealed, 1 << 20).unwrap(),
            vec![0u8; 1 << 20]
        );
        // and an unknown codec is refused, not guessed at
        let sealed = seal(&key, &chunk_aad(&id), &payload(7, &[1, 2, 3])).unwrap();
        assert!(open_to(&key, &id, &sealed, 3).is_err());
    }

    fn payload(codec: u8, body: &[u8]) -> Vec<u8> {
        let mut p = vec![codec];
        p.extend_from_slice(&(body.len() as u32).to_le_bytes());
        p.extend_from_slice(body);
        p.resize(padded_len(body.len()), 0);
        p
    }

    #[test]
    fn sealed_sizes_fall_on_padme_lengths() {
        let key = [3u8; 32];
        let id = [5u8; 32];
        for len in [10usize, 999, 4096, 77_777, 1_000_000] {
            for data in [noise(len), b"abcabcabd".repeat(len / 9 + 1)[..len].to_vec()] {
                let sealed = seal_chunk(&key, &id, &data).unwrap();
                let p = (sealed.len() - OVERHEAD) as u64;
                assert_eq!(padme(p), p);
                assert!(p as usize <= (len + HEAD) + (len + HEAD) / 8 + 1);
                assert_eq!(open_to(&key, &id, &sealed, len).unwrap(), data);
            }
        }
    }

    // payloads sealed with the right key but a length that lies: refused
    #[test]
    fn a_tampered_length_or_padding_is_refused() {
        let key = [3u8; 32];
        let id = [5u8; 32];
        let good = payload(CODEC_NONE, &[9u8; 100]);
        assert_eq!(
            open_to(&key, &id, &seal(&key, &chunk_aad(&id), &good).unwrap(), 100).unwrap(),
            vec![9u8; 100]
        );
        for n in [99u32, 101, 1000, u32::MAX] {
            let mut p = good.clone();
            p[1..5].copy_from_slice(&n.to_le_bytes());
            let sealed = seal(&key, &chunk_aad(&id), &p).unwrap();
            assert!(open_to(&key, &id, &sealed, 100).is_err(), "{n}");
        }
        let mut p = good.clone();
        p.push(0);
        assert!(open_to(&key, &id, &seal(&key, &chunk_aad(&id), &p).unwrap(), 100).is_err());
        let mut p = good;
        if let Some(last) = p.last_mut() {
            *last = 1;
        }
        assert!(open_to(&key, &id, &seal(&key, &chunk_aad(&id), &p).unwrap(), 100).is_err());
    }

    #[test]
    fn sealed_chunks_open_only_unchanged() {
        let key = [7u8; 32];
        let sealed = seal(&key, b"id", b"hello").unwrap();
        assert_eq!(open(&key, b"id", &sealed).unwrap(), b"hello");
        assert!(open(&key, b"other id", &sealed).is_err());
        assert!(open(&[8u8; 32], b"id", &sealed).is_err());
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open(&key, b"id", &bad).is_err());
        }
    }
}
