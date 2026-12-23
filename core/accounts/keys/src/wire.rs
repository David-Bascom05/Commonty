// What a group's log carries, beside MLS's own encoding: the place in the
// access record and names log a commit was made at, the bundle the Worker
// stores, and the keys message sealed in each bundle.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroize;

// A set's key is named by its record epoch and a generation within it: the
// generation starts at 0 with the epoch and moves on with every commit that
// removes a leaf (a way revoked, an account gone from the fleet), so a
// removed device never derives the key new data is sealed under.
pub type KeyId = (u64, u64);

// a commit's authenticated data: the access record's length and the names
// log's it was judged at, the key the group holds after it, the log position
// it was posted at, and whether this commit starts that key (the first of its
// epoch, or one that removes a leaf). The Worker reads it in the clear: it
// takes a bundle only at the position `after` names (mls.rs)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    pub record: u64,
    pub names: u64,
    pub epoch: u64,
    pub gen: u64,
    pub after: u64,
    pub starts: bool,
}

pub const TAG_LEN: usize = 41;

impl Tag {
    pub fn id(&self) -> KeyId {
        (self.epoch, self.gen)
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(TAG_LEN);
        for n in [self.record, self.names, self.epoch, self.gen, self.after] {
            b.extend_from_slice(&n.to_be_bytes());
        }
        b.push(self.starts as u8);
        b
    }

    pub fn parse(b: &[u8]) -> Option<Tag> {
        if b.len() != TAG_LEN || b[40] > 1 {
            return None;
        }
        let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]));
        Some(Tag {
            record: n(0),
            names: n(8),
            epoch: n(16),
            gen: n(24),
            after: n(32),
            starts: b[40] == 1,
        })
    }

    // the tag a commit after `prev` carries at record epoch `epoch`: a new
    // epoch starts generation 0, a commit that removes a leaf starts the
    // next generation, any other keeps the key
    pub fn next(prev: Option<&Tag>, record: u64, names: u64, epoch: u64, removes: bool, after: u64) -> Tag {
        let (gen, starts) = match prev {
            Some(p) if p.epoch == epoch => (if removes { p.gen + 1 } else { p.gen }, removes),
            _ => (0, true),
        };
        Tag { record, names, epoch, gen, after, starts }
    }

    // a later commit never judges at an earlier place, nor goes back a key,
    // nor stands earlier in the log
    pub fn follows(&self, prev: &Tag) -> bool {
        self.record >= prev.record && self.names >= prev.names && self.id() >= prev.id() && self.after > prev.after
    }
}

// one log entry: a commit, its Welcome when it adds anyone, and the keys
// message in the epoch the commit starts
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub commit: Vec<u8>,
    pub welcome: Option<Vec<u8>>,
    pub keys: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct BundleJson {
    c: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    w: Option<String>,
    k: String,
}

impl Bundle {
    pub fn encode(&self) -> Vec<u8> {
        let v: Value = json!(BundleJson {
            c: B64.encode(&self.commit),
            w: self.welcome.as_ref().map(|w| B64.encode(w)),
            k: B64.encode(&self.keys),
        });
        v.to_string().into_bytes()
    }

    pub fn decode(b: &[u8]) -> Option<Bundle> {
        let j: BundleJson = serde_json::from_slice(b).ok()?;
        Some(Bundle {
            commit: B64.decode(j.c).ok()?,
            welcome: match j.w {
                Some(w) => Some(B64.decode(w).ok()?),
                None => None,
            },
            keys: B64.decode(j.k).ok()?,
        })
    }
}

// every key of the set its sender holds, by record epoch, with the commit's tag
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeysMsg {
    pub tag: Tag,
    pub keys: Vec<(KeyId, [u8; 32])>,
}

// far above any record's epochs for one set
const MAX_KEYS: usize = 1 << 16;

impl KeysMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.tag.bytes();
        b.extend_from_slice(&(self.keys.len() as u32).to_be_bytes());
        for ((e, g), k) in &self.keys {
            b.extend_from_slice(&e.to_be_bytes());
            b.extend_from_slice(&g.to_be_bytes());
            b.extend_from_slice(k);
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<KeysMsg> {
        let tag = Tag::parse(b.get(..TAG_LEN)?)?;
        let n = u32::from_be_bytes(b.get(TAG_LEN..TAG_LEN + 4)?.try_into().ok()?) as usize;
        if n > MAX_KEYS || b.len() != TAG_LEN + 4 + n * 48 {
            return None;
        }
        let mut keys = Vec::with_capacity(n);
        for i in 0..n {
            let at = TAG_LEN + 4 + i * 48;
            let e = u64::from_be_bytes(b[at..at + 8].try_into().ok()?);
            let g = u64::from_be_bytes(b[at + 8..at + 16].try_into().ok()?);
            let mut k = [0u8; 32];
            k.copy_from_slice(&b[at + 16..at + 48]);
            keys.push(((e, g), k));
        }
        Some(KeysMsg { tag, keys })
    }
}

impl Drop for KeysMsg {
    fn drop(&mut self) {
        for (_, k) in self.keys.iter_mut() {
            k.zeroize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let t = Tag { record: 3, names: 9, epoch: 4, gen: 2, after: 7, starts: true };
        assert_eq!(Tag::parse(&t.bytes()), Some(t));
        assert_eq!(Tag::parse(&[0; 40]), None);
        let b = Bundle { commit: vec![1, 2], welcome: None, keys: vec![3] };
        assert_eq!(Bundle::decode(&b.encode()), Some(b));
        let m = KeysMsg { tag: t, keys: vec![((1, 0), [7; 32]), ((4, 2), [8; 32])] };
        let e = m.encode();
        assert_eq!(KeysMsg::decode(&e), Some(m));
        assert_eq!(KeysMsg::decode(&e[..e.len() - 1]), None);
    }

    // what a group's log holds comes from a server: cut, changed or made up,
    // it is refused or read as exactly the bytes it was, never a panic
    #[test]
    fn bytes_from_a_server_are_refused_or_read_exactly() {
        let t = Tag { record: 3, names: 9, epoch: 4, gen: 2, after: 7, starts: true };
        let msg = KeysMsg { tag: t, keys: vec![((1, 0), [7; 32]), ((4, 2), [8; 32])] }.encode();
        let bundle = Bundle { commit: vec![1, 2], welcome: Some(vec![3]), keys: msg.clone() }.encode();
        let check = |b: &[u8]| {
            if let Some(t) = Tag::parse(b) {
                assert_eq!(t.bytes(), b);
            }
            if let Some(m) = KeysMsg::decode(b) {
                assert_eq!(m.encode(), b);
            }
            let _ = Bundle::decode(b);
        };
        for whole in [t.bytes(), msg, bundle] {
            for at in 0..whole.len() {
                check(&whole[..at]);
                for x in [1, 0x80, 0xff] {
                    let mut b = whole.clone();
                    b[at] ^= x;
                    check(&b);
                }
            }
            let mut longer = whole.clone();
            longer.push(0);
            check(&longer);
        }
        // a count far past what follows it
        let mut many = t.bytes();
        many.extend_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(KeysMsg::decode(&many), None);
    }

    #[test]
    fn a_new_epoch_starts_generation_zero_and_a_removal_the_next() {
        let prev = Tag { record: 5, names: 5, epoch: 3, gen: 1, after: 9, starts: true };
        let n = |epoch, removes| Tag::next(Some(&prev), 6, 6, epoch, removes, 10);
        assert_eq!((n(3, false).gen, n(3, false).starts), (1, false));
        assert_eq!((n(3, true).gen, n(3, true).starts), (2, true));
        assert_eq!((n(4, false).gen, n(4, false).starts), (0, true));
        assert_eq!((n(4, true).gen, n(4, true).starts), (0, true));
        let first = Tag::next(None, 1, 1, 0, false, 0);
        assert_eq!((first.gen, first.starts), (0, true));
        for e in [n(3, false), n(3, true), n(4, false)] {
            assert!(e.follows(&prev));
        }
        // never back a key, a place or a position
        assert!(!Tag { epoch: 2, ..n(4, false) }.follows(&prev));
        assert!(!Tag { record: 4, ..n(3, false) }.follows(&prev));
        assert!(!Tag { after: 9, ..n(3, false) }.follows(&prev));
        assert!(!Tag { gen: 0, ..n(3, false) }.follows(&prev));
    }
}
