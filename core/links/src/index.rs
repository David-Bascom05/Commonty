//! What a box is told of a member's links. Of each: until when it holds,
//! whether a password is asked for, and where its sealed bytes lie. No name,
//! no type, no key that opens anything of the member's.
//!
//! The index is one text for all links of a member. The users Worker orders
//! which one holds (`commonty_accounts_limited::ordered`), so ending a link is
//! one order, and a box serves only by the index the Worker names.

use crate::link::Key;
use commonty_buckets::public::Chunk;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Links a member may have at once.
pub const MOST_LINKS: usize = 1_000;
/// An index longer than this is not read.
pub const MOST_INDEX: usize = 1 << 20;
/// One link's parts, and all of a member's together.
pub const MOST_PARTS: u64 = 32 << 20;
pub const MOST_ALL_PARTS: u64 = 128 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970 when it ends; 0 for no end.
    pub until: u64,
    /// The SHA-256 of the proof that the password is known, hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<String>,
    /// The SHA-256 of its [`Parts`], hex, and their length.
    pub parts: String,
    pub parts_len: u64,
    /// Whoever opens it may add files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adds: bool,
    /// How many may open it, each once; 0 for any number.
    #[serde(default, skip_serializing_if = "any")]
    pub opens: u32,
}

fn any(opens: &u32) -> bool {
    *opens == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub number: u64,
    /// By [`crate::link::Link::id`], hex.
    pub links: BTreeMap<String, Entry>,
}

/// The stored chunks of a link's packs. A pack is written once and never
/// again under its number: what changes goes into a new one, and one that
/// nothing shown is in is left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    /// The pack that holds the list.
    pub list: u32,
    /// The number the next pack gets: higher than any before it, also than
    /// those left out since.
    pub next: u32,
    pub packs: BTreeMap<u32, Vec<Chunk>>,
}

fn digest_ok(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn digest(bytes: &[u8]) -> Key {
    Sha256::digest(bytes).into()
}

impl Index {
    /// A struct of numbers and strings always serialises.
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// The index in `bytes`, if it is one a box may hold.
    pub fn read(bytes: &[u8]) -> Option<Index> {
        if bytes.len() > MOST_INDEX {
            return None;
        }
        let index: Index = serde_json::from_slice(bytes).ok()?;
        let mut all = 0u64;
        for (id, e) in &index.links {
            let lock = e.lock.as_deref().is_none_or(digest_ok);
            if !digest_ok(id) || !digest_ok(&e.parts) || !lock || e.parts_len > MOST_PARTS {
                return None;
            }
            all += e.parts_len;
        }
        (index.links.len() <= MOST_LINKS && all <= MOST_ALL_PARTS).then_some(index)
    }
}

impl Parts {
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// What a link's entry says of them.
    pub fn entry(&self, until: u64, lock: Option<Key>) -> Entry {
        let bytes = self.bytes();
        Entry { until, lock: lock.map(hex::encode), parts: hex::encode(digest(&bytes)), parts_len: bytes.len() as u64, adds: false, opens: 0 }
    }

    /// How long a pack is; None where there is none.
    pub fn len_of(&self, pack: u32) -> Option<u64> {
        self.packs.get(&pack)?.iter().try_fold(0u64, |all, c| all.checked_add(c.len))
    }

    /// The chunks that hold bytes `from..to` of a pack, and the part of each.
    /// None where the pack has no such bytes.
    pub fn range(&self, pack: u32, from: u64, to: u64) -> Option<Vec<(Chunk, u64, u64)>> {
        let mut at = 0u64;
        let mut out = Vec::new();
        for c in self.packs.get(&pack)? {
            let end = at.checked_add(c.len)?;
            let (a, b) = (from.max(at), to.min(end));
            if a < b {
                out.push((c.clone(), a - at, b - at));
            }
            at = end;
        }
        (from < to && to <= at).then_some(out)
    }
}
