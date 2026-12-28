//! How a locked phone seals a file for its drop, and how an unlocked device
//! opens it (docs/design/add-key.md, "How a photo is sealed"). The phone holds
//! no key of the account: each file gets a content key used once, and the last
//! part, the header, carries it, sealed to the account's inbox key and signed
//! by the add key. Nothing here reads a disk, a clock or the network.
use crate::adder::{MOST_PARTS, PART_MOST};
use crate::codec::{Reader, Writer};
use crate::crypto::{key_commit, open, random_bytes, NONCE, OVERHEAD, TAG};
use crate::keys::{seal_to, verify, Key, KeySigner, Ring};
use crate::Error;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use commonty_storage_core::inbox::takes;
use commonty_storage_core::pad::padme;
use sha2::{Digest, Sha256};
use std::io::Read;

/// How much of a file one part holds
pub const PART: usize = 4 << 20;
const PART_DOMAIN: &[u8] = b"commonty drop part v1";
const HEADER_DOMAIN: &[u8] = b"commonty drop header v1";
const MAGIC: &[u8; 8] = b"CTYDROP1";

/// One file on its way: its name in the drop and the key of its parts, both
/// random and used for this file's bytes alone
#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub id: [u8; 16],
    pub key: Key,
}

impl Drop for Item {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.key.zeroize();
    }
}

impl Item {
    pub fn new() -> Result<Item, Error> {
        Ok(Item { id: random_bytes()?, key: random_bytes()? })
    }
}

/// The file's bytes as they were when it was read through, before anything of
/// it was sealed: what every later run is held to
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub len: u64,
    pub sha256: [u8; 32],
    /// each part's own SHA-256
    pub parts: Vec<[u8; 32]>,
}

/// How many parts a file of this length has: one at least
pub fn parts_of(len: u64) -> u64 {
    len.div_ceil(PART as u64).max(1)
}

/// The length of part `n` of a file this long
pub(crate) fn part_len(len: u64, n: u64) -> Option<usize> {
    (n < parts_of(len)).then(|| (len - n * PART as u64).min(PART as u64) as usize)
}

impl Fixed {
    /// The file read through once
    pub fn read(mut file: impl Read) -> Result<Fixed, Error> {
        let (mut whole, mut parts, mut len) = (Sha256::new(), vec![], 0u64);
        let mut buf = vec![0u8; PART];
        loop {
            let n = fill(&mut file, &mut buf)?;
            if n > 0 || parts.is_empty() {
                if parts.len() as u64 + 1 >= MOST_PARTS {
                    return Err(Error::Refused("the file is larger than a phone's uploads may be".into()));
                }
                whole.update(&buf[..n]);
                parts.push(Sha256::digest(&buf[..n]).into());
                len += n as u64;
            }
            if n < PART {
                return Ok(Fixed { len, sha256: whole.finalize().into(), parts });
            }
        }
    }
}

fn fill(file: &mut impl Read, buf: &mut [u8]) -> Result<usize, Error> {
    let mut at = 0;
    while at < buf.len() {
        match file.read(&mut buf[at..]) {
            Ok(0) => break,
            Ok(n) => at += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(at)
}

// what a part is bound to: whose drop and item it is in, its number, and
// whether it is the last
fn part_aad(adder: &Key, id: &[u8; 16], n: u64, last: bool) -> Vec<u8> {
    let mut a = PART_DOMAIN.to_vec();
    a.extend_from_slice(adder);
    a.extend_from_slice(id);
    a.extend_from_slice(&n.to_le_bytes());
    a.push(last as u8);
    a
}

/// Part `n`, sealed, or none when the file is no longer what was read
/// through: then the item is given up, and the file begins again under a new
/// name and key. The same part sealed twice is the same bytes, so a phone
/// that stopped halfway sends what the box already holds.
pub fn seal_part(item: &Item, adder: &Key, fixed: &Fixed, n: u64, plain: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let known = usize::try_from(n).ok().and_then(|n| fixed.parts.get(n));
    let (Some(known), Some(len)) = (known, part_len(fixed.len, n)) else {
        return Err(Error::Refused("the file has no such part".into()));
    };
    if plain.len() != len || Sha256::digest(plain).as_slice() != known {
        return Ok(None);
    }
    // the key seals one content per number, held to the hash above, so the
    // number is a nonce that never repeats
    let mut nonce = [0u8; NONCE];
    nonce[..8].copy_from_slice(&n.to_le_bytes());
    let padded = padme(len as u64) as usize;
    let mut out = Vec::with_capacity(padded + OVERHEAD);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(plain);
    out.resize(NONCE + padded, 0);
    let aad = part_aad(adder, &item.id, n, n + 1 == parts_of(fixed.len));
    let tag = XChaCha20Poly1305::new((&item.key).into())
        .encrypt_in_place_detached(XNonce::from_slice(&nonce), &aad, &mut out[NONCE..])
        .map_err(|_| Error::Crypto)?;
    out.extend_from_slice(&tag);
    Ok(Some(out))
}

/// What the phone says of the file
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    /// its media type, as the phone's gallery says it
    pub kind: String,
    /// the gallery's folder
    pub folder: String,
    /// when it was taken, in seconds
    pub time: u64,
}

/// A file's header, opened: signed by the add key in whose drop it lies
#[derive(Clone, PartialEq, Eq)]
pub struct Header {
    pub adder: Key,
    pub item: Item,
    pub about: About,
    pub len: u64,
    pub sha256: [u8; 32],
    /// the BLAKE3 of each sealed part, as a box is asked for it
    pub sealed: Vec<[u8; 32]>,
}

/// The last part, put down once every other is at the boxes. `sealed` is the
/// BLAKE3 of each sealed part in order.
pub fn seal_header(item: &Item, adder: &dyn KeySigner, about: &About, fixed: &Fixed, sealed: &[[u8; 32]], inbox: (u64, &Key)) -> Result<Vec<u8>, Error> {
    if sealed.len() as u64 != parts_of(fixed.len) {
        return Err(Error::Refused("a header names every part".into()));
    }
    let mut w = Writer::default();
    w.raw(&adder.public());
    w.raw(&item.id);
    w.raw(&item.key);
    w.raw(&key_commit(&item.key));
    for s in [&about.name, &about.kind, &about.folder] {
        w.str(s);
    }
    w.u64(about.time);
    w.u64(fixed.len);
    w.raw(&fixed.sha256);
    w.u64(sealed.len() as u64);
    for h in sealed {
        w.raw(h);
    }
    let sig = adder.sign(&header_message(inbox.0, &w.buf));
    // padded, so its length tells no more than the parts beside it do
    let mut plain = Writer::default();
    plain.bytes(&w.buf);
    plain.raw(&sig);
    let padded = padme(plain.buf.len() as u64) as usize;
    plain.buf.resize(padded, 0);
    let mut out = Writer::default();
    out.raw(MAGIC);
    out.u64(inbox.0);
    out.raw(&seal_to(inbox.1, &plain.buf)?);
    if out.buf.len() as u64 > PART_MOST {
        return Err(Error::Refused("a header is larger than a part".into()));
    }
    Ok(out.buf)
}

fn header_message(gen: u64, body: &[u8]) -> Vec<u8> {
    let mut m = HEADER_DOMAIN.to_vec();
    m.extend_from_slice(&gen.to_le_bytes());
    m.extend_from_slice(body);
    m
}

/// The header found at `drops/<adder>/<id>/header`: only what that add key
/// signed for that place counts. Whether a device of the account granted the
/// key is asked by whoever files the item in.
pub fn open_header(ring: &Ring, adder: &Key, id: &[u8; 16], b: &[u8]) -> Result<Header, Error> {
    let bad = || Error::Corrupt("a phone upload's header");
    let mut r = Reader::new(b);
    if r.raw(8)? != MAGIC {
        return Err(bad());
    }
    let gen = r.u64()?;
    if !takes(ring.current().0, gen) {
        return Err(Error::Refused(format!("a phone's upload of generation {gen}, newer than this device's keys")));
    }
    let plain = zeroize::Zeroizing::new(ring.gen(gen)?.inbox_open(r.rest())?);
    let mut p = Reader::new(&plain);
    let body = p.bytes()?;
    let sig: [u8; 64] = p.raw(64)?.try_into().map_err(|_| bad())?;
    if p.rest().iter().any(|b| *b != 0) {
        return Err(bad());
    }
    if !verify(adder, &header_message(gen, body), &sig) {
        return Err(Error::Tampered("a phone upload's header"));
    }
    let mut r = Reader::new(body);
    let (its_adder, its_id) = (r.hash()?, r.raw(16)?);
    if its_adder != *adder || its_id != id {
        return Err(Error::Tampered("a phone upload's header"));
    }
    let item = Item { id: *id, key: r.hash()? };
    if r.hash()? != key_commit(&item.key) {
        return Err(bad());
    }
    let about = About { name: r.string()?, kind: r.string()?, folder: r.string()?, time: r.u64()? };
    let (len, sha256) = (r.u64()?, r.hash()?);
    let n = r.count(32)?;
    if n as u64 != parts_of(len) || n as u64 >= MOST_PARTS {
        return Err(bad());
    }
    let sealed = (0..n).map(|_| r.hash()).collect::<Result<Vec<_>, _>>()?;
    if !r.done() {
        return Err(bad());
    }
    Ok(Header { adder: *adder, item, about, len, sha256, sealed })
}

/// Part `n` as a box gave it, checked against the header and opened
pub fn open_part(h: &Header, n: u64, sealed: &[u8]) -> Result<Vec<u8>, Error> {
    let bad = || Error::Tampered("a phone upload's part");
    let known = usize::try_from(n).ok().and_then(|n| h.sealed.get(n)).ok_or_else(bad)?;
    let len = part_len(h.len, n).ok_or_else(bad)?;
    if blake3::hash(sealed).as_bytes() != known || sealed.len() != padme(len as u64) as usize + NONCE + TAG {
        return Err(bad());
    }
    let mut plain = open(&h.item.key, &part_aad(&h.adder, &h.item.id, n, n + 1 == parts_of(h.len)), sealed)?;
    if plain[len..].iter().any(|b| *b != 0) {
        return Err(bad());
    }
    plain.truncate(len);
    Ok(plain)
}

/// The whole file, part by part in order: `part` reads one from a box, `each`
/// takes its bytes. Good only if this returns, since the last thing it does is
/// hold all of it to the file's SHA-256.
pub fn read_whole(
    h: &Header,
    part: &mut dyn FnMut(&str) -> Result<Vec<u8>, Error>,
    each: &mut dyn FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut whole = Sha256::new();
    for n in 0..parts_of(h.len) {
        let plain = open_part(h, n, &part(&crate::adder::drop_name(&h.adder, &h.item.id, Some(n)))?)?;
        whole.update(&plain);
        each(&plain)?;
    }
    if whole.finalize().as_slice() != h.sha256 {
        return Err(Error::Tampered("a phone's upload"));
    }
    Ok(())
}
