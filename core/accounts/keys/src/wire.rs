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
// log's it was judged at, the key the group holds after it, and whether this
// commit starts that key (the first of its epoch, or one that removes)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    pub record: u64,
    pub names: u64,
    pub epoch: u64,
    pub gen: u64,
    pub starts: bool,
}

impl Tag {
    pub fn id(&self) -> KeyId {
        (self.epoch, self.gen)
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(33);
        for n in [self.record, self.names, self.epoch, self.gen] {
            b.extend_from_slice(&n.to_be_bytes());
        }
        b.push(self.starts as u8);
        b
    }

    pub fn parse(b: &[u8]) -> Option<Tag> {
        if b.len() != 33 || b[32] > 1 {
            return None;
        }
        let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]));
        Some(Tag {
            record: n(0),
            names: n(8),
            epoch: n(16),
            gen: n(24),
            starts: b[32] == 1,
        })
    }

    // a later commit never judges at an earlier place, nor goes back a key;
    // generations are not used yet: every key is generation 0, started by
    // the first commit of its epoch
    pub fn follows(&self, prev: &Tag) -> bool {
        self.record >= prev.record
            && self.names >= prev.names
            && self.id() >= prev.id()
            && self.gen == 0
            && self.starts == (self.epoch != prev.epoch)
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
        let tag = Tag::parse(b.get(..33)?)?;
        let n = u32::from_be_bytes(b.get(33..37)?.try_into().ok()?) as usize;
        if n > MAX_KEYS || b.len() != 37 + n * 48 {
            return None;
        }
        let mut keys = Vec::with_capacity(n);
        for i in 0..n {
            let at = 37 + i * 48;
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
        let t = Tag { record: 3, names: 9, epoch: 4, gen: 2, starts: true };
        assert_eq!(Tag::parse(&t.bytes()), Some(t));
        assert_eq!(Tag::parse(&[0; 32]), None);
        let b = Bundle { commit: vec![1, 2], welcome: None, keys: vec![3] };
        assert_eq!(Bundle::decode(&b.encode()), Some(b));
        let m = KeysMsg { tag: t, keys: vec![((1, 0), [7; 32]), ((4, 2), [8; 32])] };
        let e = m.encode();
        assert_eq!(KeysMsg::decode(&e), Some(m));
        assert_eq!(KeysMsg::decode(&e[..e.len() - 1]), None);
        // generations are not used yet: a tag with one follows nothing
        assert!(!t.follows(&Tag { record: 3, names: 9, epoch: 4, gen: 1, starts: false }));
        assert!(Tag { gen: 0, starts: true, ..t }.follows(&Tag { record: 3, names: 9, epoch: 3, gen: 0, starts: false }));
        assert!(!t.follows(&Tag { record: 4, names: 0, epoch: 0, gen: 0, starts: false }));
    }
}

#[cfg(test)]
mod follows {
    use super::Tag;

    #[test]
    fn a_tag_keeps_generation_zero_and_starts_only_a_new_epoch() {
        let t = |epoch, gen, starts| Tag { record: 5, names: 5, epoch, gen, starts };
        let prev = t(3, 0, true);
        assert!(t(3, 0, false).follows(&prev));
        assert!(t(4, 0, true).follows(&prev));
        assert!(!t(4, 0, false).follows(&prev));
        assert!(!t(3, 0, true).follows(&prev));
        assert!(!t(3, 1, false).follows(&prev));
        assert!(!t(2, 0, true).follows(&prev));
    }
}
