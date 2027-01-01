use crate::keys::Key;
use crate::Error;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, Tag, XChaCha20Poly1305, XNonce};
use commonty_storage_core::order::Hash;
use commonty_storage_core::pad::padme;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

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
    getrandom::getrandom(&mut b).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    Ok(b)
}

// XChaCha20-Poly1305 with a random nonce, bound to `aad`: nonce, ciphertext, tag
pub fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    seal_at(key, random_bytes()?, aad, plain)
}

// The same, with a nonce made from what is sealed: equal content under one
// key is equal bytes, so a part that did not change is stored once. It tells a
// box which parts are equal, and nothing else
pub fn seal_same(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    let mut hash = blake3::Hasher::new_keyed(&blake3::derive_key("commonty content nonce v1", key));
    hash.update(&(aad.len() as u64).to_le_bytes());
    hash.update(aad);
    hash.update(plain);
    let mut nonce = [0u8; NONCE];
    nonce.copy_from_slice(&hash.finalize().as_bytes()[..NONCE]);
    seal_at(key, nonce, aad, plain)
}

fn seal_at(key: &Key, nonce: [u8; NONCE], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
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

// How hard a chunk is compressed. `Default` is what every file has had:
// level 1, a 64 KiB sample first. Backups (device-backups.md, Compression)
// take `Fixed` or `Adaptive`: a level-1 probe over the whole chunk, kept raw
// under 2% saved, else a stronger level, and every compressed body
// decompressed and compared before it is sealed. Every level decodes with
// the same code and the same codec byte: nothing about the format moves.
#[derive(Clone, Debug, Default)]
pub enum Compression {
    #[default]
    Default,
    Fixed(i32),
    Adaptive(Arc<Adaptive>),
}

pub const MIN_LEVEL: i32 = 3;
pub const MAX_LEVEL: i32 = 19;

// one thread's compress speed at each level, bytes a second, as measured on
// the laptop (device-backups.md, Measured): where the choice starts before
// anything is measured here
const SEED_RATES: [f64; 20] = [
    0.0, 700e6, 560e6, 440e6, 330e6, 250e6, 190e6, 150e6, 120e6, 100e6, 85e6, 70e6, 58e6, 46e6,
    38e6, 30e6, 22e6, 16e6, 11e6, 8e6,
];

// the highest level from 3 to 19 whose compressors, on `threads` cores, keep
// ahead of an upload of `upload` bytes a second; 3 when none does
pub fn choose_level(rates: &[f64; 20], threads: u64, upload: u64) -> i32 {
    let mut best = MIN_LEVEL;
    for level in MIN_LEVEL..=MAX_LEVEL {
        if rates[level as usize] * threads.max(1) as f64 >= upload as f64 {
            best = level;
        }
    }
    best
}

// The level that keeps up, from compress speeds measured as chunks go
// through. A level not measured yet is the seed table's, scaled by how this
// machine compares with the laptop at the level measured last.
#[derive(Debug)]
pub struct Adaptive {
    upload: AtomicU64,
    threads: u64,
    rates: Mutex<([Option<f64>; 20], f64)>,
}

impl Adaptive {
    pub fn new(upload_rate: u64, threads: usize) -> Arc<Adaptive> {
        Arc::new(Adaptive {
            upload: AtomicU64::new(upload_rate),
            threads: threads.max(1) as u64,
            rates: Mutex::new(([None; 20], 1.0)),
        })
    }

    // the upload's speed now, bytes a second (the engine's moving average)
    pub fn set_upload_rate(&self, rate: u64) {
        self.upload.store(rate, Ordering::Relaxed);
    }

    pub fn rates(&self) -> [f64; 20] {
        let (measured, scale) = *self.rates.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = [0.0; 20];
        for (l, o) in out.iter_mut().enumerate() {
            *o = measured[l].unwrap_or(SEED_RATES[l] * scale);
        }
        out
    }

    pub fn level(&self) -> i32 {
        choose_level(&self.rates(), self.threads, self.upload.load(Ordering::Relaxed))
    }

    fn record(&self, level: i32, bytes: usize, took: std::time::Duration) {
        let secs = took.as_secs_f64();
        if !(1..=MAX_LEVEL).contains(&level) || bytes < 4096 || secs <= 0.0 {
            return;
        }
        let rate = bytes as f64 / secs;
        let mut r = self.rates.lock().unwrap_or_else(|e| e.into_inner());
        let l = level as usize;
        let now = r.0[l].map_or(rate, |old| old * 0.8 + rate * 0.2);
        r.0[l] = Some(now);
        r.1 = now / SEED_RATES[l];
    }
}

// a backup chunk's body: None to store it raw
fn probe_then(plain: &[u8], level: i32, adaptive: Option<&Adaptive>) -> Option<Vec<u8>> {
    if plain.is_empty() {
        return None;
    }
    let probe = zstd::bulk::compress(plain, 1).ok()?;
    // under 2% saved: stored as it is, and no higher level tried
    if probe.len() * 50 > plain.len() * 49 {
        return None;
    }
    let level = level.clamp(1, MAX_LEVEL);
    let best = if level <= 1 {
        probe
    } else {
        let began = std::time::Instant::now();
        match zstd::bulk::compress(plain, level) {
            Ok(p) => {
                if let Some(a) = adaptive {
                    a.record(level, plain.len(), began.elapsed());
                }
                if p.len() < probe.len() { p } else { probe }
            }
            Err(_) => probe,
        }
    };
    // decompressed and compared before it is sealed: a compressor bug stores
    // the chunk raw, never wrong
    let mut back = vec![0u8; plain.len()];
    match zstd::bulk::Decompressor::new().and_then(|mut d| d.decompress_to_buffer(&best, &mut back)) {
        Ok(n) if n == plain.len() && back == plain => Some(best),
        _ => None,
    }
}

// the body `how` compresses a chunk to, or None where it is stored raw
pub fn compressed(plain: &[u8], how: &Compression) -> Option<Vec<u8>> {
    match how {
        Compression::Default => zstd_shrinks(plain),
        Compression::Fixed(level) => probe_then(plain, *level, None),
        Compression::Adaptive(a) => probe_then(plain, a.level(), Some(a)),
    }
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
    seal_chunk_with(key, id, plain, &Compression::Default)
}

// the same, compressed as `how` says
pub fn seal_chunk_with(key: &Key, id: &Hash, plain: &[u8], how: &Compression) -> Result<Vec<u8>, Error> {
    let packed = compressed(plain, how);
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
