//! What a link shows, sealed so that a browser opens it with its own
//! AES-256-GCM. The parts of what is shown lie one after the other in packs,
//! each under a key of its own, in segments that open alone; the list names
//! them and holds their keys. A box sees packs and their lengths.

use crate::added::Adds;
use crate::link::{Key, Keys};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use zeroize::Zeroizing;

/// Plain bytes in a segment; the last of a part has what is left.
pub const SEGMENT: usize = 256 * 1024;
pub(crate) const TAG: usize = 16;
const NONCE: usize = 12;
/// The sealed list is this long or a multiple, so its length says little of
/// how many names there are or how long.
const STEP: usize = 4096;
/// A list larger than this is not made and not read.
pub const MOST_LIST: usize = 16 << 20;

const PART: &[u8] = b"commonty link part v1";
const NAMES: &[u8] = b"commonty link list v1";

/// Where sealed bytes lie, and what opens them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub pack: u32,
    /// Of its first sealed byte in the pack.
    pub at: u64,
    /// Plain bytes.
    pub size: u64,
    #[serde(with = "hex_key")]
    pub key: Zeroizing<Key>,
}

/// One thing a link shows: a file, a photo, a song, a film, a text. What only
/// one app knows of it is in `about`, which this crate does not read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// What it is saved as, with its folders: `Summer/beach.jpg`.
    pub name: String,
    /// By what each is for: [`WHOLE`], and what its app adds (a small picture,
    /// a cover).
    pub parts: BTreeMap<String, Sealed>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub about: Value,
}

/// The part every item has: all of it, which is what is downloaded.
pub const WHOLE: &str = "whole";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// Which app made it, so that the page shows it as that app does. A page
    /// that does not know it offers each item's whole.
    pub kind: String,
    /// What the page is headed with.
    pub title: String,
    pub items: Vec<Item>,
    /// How many more there will be: they are still being sent.
    #[serde(default, skip_serializing_if = "none")]
    pub coming: u64,
    /// Whoever opens it may add files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adds: Option<Adds>,
    /// How many may open it, each once, so that the page asks first; 0 for any
    /// number.
    #[serde(default, skip_serializing_if = "no_count")]
    pub opens: u32,
}

fn no_count(n: &u32) -> bool {
    *n == 0
}

fn none(n: &u64) -> bool {
    *n == 0
}

mod hex_key {
    use super::{Key, Zeroizing};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(key: &Zeroizing<Key>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&Zeroizing::new(hex::encode(key.as_slice())))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Zeroizing<Key>, D::Error> {
        let text = Zeroizing::new(String::deserialize(d)?);
        let mut key = Zeroizing::new([0; 32]);
        hex::decode_to_slice(text.as_bytes(), key.as_mut_slice()).map_err(serde::de::Error::custom)?;
        Ok(key)
    }
}

pub(crate) fn random<const N: usize>() -> io::Result<Zeroizing<[u8; N]>> {
    let mut out = Zeroizing::new([0; N]);
    getrandom::getrandom(out.as_mut_slice()).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(out)
}

// A segment's place and whether it is the last are in its nonce: none can be
// moved, dropped or cut off. A key seals one part once, so none comes twice
fn nonce(n: u32, last: bool) -> [u8; NONCE] {
    let mut out = [0; NONCE];
    out[7..11].copy_from_slice(&n.to_be_bytes());
    out[11] = last.into();
    out
}

fn segments(size: u64) -> u64 {
    size.div_ceil(SEGMENT as u64).max(1)
}

/// How many bytes a part of `size` takes sealed.
pub fn sealed_len(size: u64) -> u64 {
    size + segments(size) * TAG as u64
}

/// Seals one part at `at` of `pack`, into `out`.
pub fn seal_part(pack: u32, at: u64, from: &mut dyn Read, out: &mut dyn Write) -> io::Result<Sealed> {
    seal_part_with(random::<32>()?, pack, at, from, out)
}

/// The key seals this one part and nothing else, ever.
pub(crate) fn seal_part_with(key: Zeroizing<Key>, pack: u32, at: u64, from: &mut dyn Read, out: &mut dyn Write) -> io::Result<Sealed> {
    let cipher = Aes256Gcm::new(key.as_slice().into());
    let mut take = |into: &mut Zeroizing<Vec<u8>>| {
        into.clear();
        (&mut *from).take(SEGMENT as u64).read_to_end(into)
    };
    let (mut now, mut next) = (Zeroizing::new(Vec::new()), Zeroizing::new(Vec::new()));
    take(&mut now)?;
    let mut size = 0;
    for n in 0..=u32::MAX {
        // a short segment has nothing after it
        next.clear();
        if now.len() == SEGMENT {
            take(&mut next)?;
        }
        let last = next.is_empty();
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce(n, last)), Payload { msg: &now, aad: PART })
            .map_err(|_| io::Error::other("a segment could not be sealed"))?;
        out.write_all(&sealed)?;
        size += now.len() as u64;
        if last {
            return Ok(Sealed { pack, at, size, key });
        }
        std::mem::swap(&mut now, &mut next);
    }
    Err(io::Error::other("this is too large for a link"))
}

/// A pack whose parts are known before a byte of it is sealed, so that any
/// stretch of it can be made by itself: a long one is stored in steps, and
/// gone on with after a lock or by another device.
///
/// A key and a nonce must never seal two contents. So what `read` gives for a
/// part is always the same bytes: a stored version of a file, which never
/// changes, and not a file by its name.
pub struct Layout<'a>(pub &'a [Sealed]);

impl Layout<'_> {
    /// Places for parts of these sizes, one after the other, each with a key
    /// of its own.
    pub fn plan(pack: u32, sizes: &[u64]) -> io::Result<Vec<Sealed>> {
        let mut at = 0u64;
        let place = |size: &u64| {
            let one = Sealed { pack, at, size: *size, key: random::<32>()? };
            at = size.checked_add(segments(*size) * TAG as u64).and_then(|n| n.checked_add(at)).ok_or_else(|| io::Error::other("too large"))?;
            Ok(one)
        };
        sizes.iter().map(place).collect()
    }

    pub fn len(&self) -> u64 {
        self.0.last().map_or(0, |s| s.at + sealed_len(s.size))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The sealed bytes `from..to` of the pack. `read` gives the plain bytes of
    /// the part with that place in the layout, from one offset to another.
    pub fn stretch(&self, from: u64, to: u64, read: &mut dyn FnMut(usize, u64, u64) -> io::Result<Vec<u8>>) -> io::Result<Vec<u8>> {
        let step = (SEGMENT + TAG) as u64;
        let mut out = Vec::new();
        for (which, part) in self.0.iter().enumerate() {
            let end = part.at + sealed_len(part.size);
            if end <= from || part.at >= to {
                continue;
            }
            let cipher = Aes256Gcm::new(part.key.as_slice().into());
            let first = from.saturating_sub(part.at) / step;
            for n in first..segments(part.size) {
                let at = part.at + n * step;
                if at >= to {
                    break;
                }
                let (a, b) = (n * SEGMENT as u64, ((n + 1) * SEGMENT as u64).min(part.size));
                let plain = Zeroizing::new(if a < b { read(which, a, b)? } else { Vec::new() });
                if plain.len() as u64 != b.saturating_sub(a) {
                    return Err(io::Error::other("a part is not as long as it was"));
                }
                let number = u32::try_from(n).map_err(|_| io::Error::other("this is too large for a link"))?;
                let sealed = cipher
                    .encrypt(Nonce::from_slice(&nonce(number, n + 1 == segments(part.size))), Payload { msg: &plain, aad: PART })
                    .map_err(|_| io::Error::other("a segment could not be sealed"))?;
                let (skip, cut) = (from.saturating_sub(at) as usize, (to - at).min(sealed.len() as u64) as usize);
                out.extend_from_slice(&sealed[skip.min(cut)..cut]);
            }
        }
        Ok(out)
    }
}

impl Sealed {
    /// The part of the pack that holds the plain bytes `from..to`.
    pub fn span(&self, from: u64, to: u64) -> (u64, u64) {
        let step = (SEGMENT + TAG) as u64;
        let (first, end) = (from / SEGMENT as u64, to.div_ceil(SEGMENT as u64).max(1));
        (self.at + first * step, self.at + (end * step).min(sealed_len(self.size)))
    }

    /// Opens segment `n`, or says that it is not what was sealed.
    pub fn open(&self, n: u32, sealed: &[u8]) -> Option<Vec<u8>> {
        let last = u64::from(n) + 1 == segments(self.size);
        Aes256Gcm::new(self.key.as_slice().into())
            .decrypt(Nonce::from_slice(&nonce(n, last)), Payload { msg: sealed, aad: PART })
            .ok()
    }

    /// Opens all of it, from its sealed bytes.
    pub fn open_all(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() as u64 != sealed_len(self.size) {
            return None;
        }
        let mut out = Vec::new();
        for (n, segment) in sealed.chunks(SEGMENT + TAG).enumerate() {
            out.extend(self.open(n.try_into().ok()?, segment)?);
        }
        Some(out)
    }
}

impl List {
    /// The list for the link whose keys these are. Sealed anew at each change,
    /// under a nonce of its own.
    pub fn seal(&self, keys: &Keys) -> Result<Vec<u8>, String> {
        let mut plain = Zeroizing::new(serde_json::to_vec(self).map_err(|e| e.to_string())?);
        let whole = (plain.len() + NONCE + TAG).next_multiple_of(STEP);
        if whole > MOST_LIST {
            return Err("there is too much for one link".into());
        }
        // spaces after a JSON text mean nothing
        plain.resize(whole - NONCE - TAG, b' ');
        let nonce = random::<NONCE>().map_err(|e| e.to_string())?;
        let sealed = Aes256Gcm::new(keys.list.as_slice().into())
            .encrypt(Nonce::from_slice(nonce.as_slice()), Payload { msg: &plain, aad: &named(&keys.id) })
            .map_err(|_| "the list could not be sealed")?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    pub fn open(sealed: &[u8], keys: &Keys) -> Option<List> {
        let (nonce, sealed) = sealed.split_at_checked(NONCE)?;
        let plain = Aes256Gcm::new(keys.list.as_slice().into())
            .decrypt(Nonce::from_slice(nonce), Payload { msg: sealed, aad: &named(&keys.id) })
            .ok()?;
        serde_json::from_slice(&Zeroizing::new(plain)).ok()
    }
}

fn named(id: &Key) -> Vec<u8> {
    [NAMES, id].concat()
}
