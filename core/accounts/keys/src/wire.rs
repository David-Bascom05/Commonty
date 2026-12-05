// What a group's log carries, beside MLS's own encoding: the place in the
// access record and names log a commit was made at, the bundle the Worker
// stores, and the keys message sealed in each bundle.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroize;

// a commit's authenticated data: the access record's length and the names
// log's it was judged at, and the set's record epoch there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    pub record: u64,
    pub names: u64,
    pub epoch: u64,
}

impl Tag {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(24);
        b.extend_from_slice(&self.record.to_be_bytes());
        b.extend_from_slice(&self.names.to_be_bytes());
        b.extend_from_slice(&self.epoch.to_be_bytes());
        b
    }

    pub fn parse(b: &[u8]) -> Option<Tag> {
        if b.len() != 24 {
            return None;
        }
        let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]));
        Some(Tag {
            record: n(0),
            names: n(8),
            epoch: n(16),
        })
    }

    // a later commit never judges at an earlier place, nor goes back an epoch
    pub fn follows(&self, prev: &Tag) -> bool {
        self.record >= prev.record && self.names >= prev.names && self.epoch >= prev.epoch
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
    pub keys: Vec<(u64, [u8; 32])>,
}

// far above any record's epochs for one set
const MAX_KEYS: usize = 1 << 16;

impl KeysMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.tag.bytes();
        b.extend_from_slice(&(self.keys.len() as u32).to_be_bytes());
        for (e, k) in &self.keys {
            b.extend_from_slice(&e.to_be_bytes());
            b.extend_from_slice(k);
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<KeysMsg> {
        let tag = Tag::parse(b.get(..24)?)?;
        let n = u32::from_be_bytes(b.get(24..28)?.try_into().ok()?) as usize;
        if n > MAX_KEYS || b.len() != 28 + n * 40 {
            return None;
        }
        let mut keys = Vec::with_capacity(n);
        for i in 0..n {
            let at = 28 + i * 40;
            let e = u64::from_be_bytes(b[at..at + 8].try_into().ok()?);
            let mut k = [0u8; 32];
            k.copy_from_slice(&b[at + 8..at + 40]);
            keys.push((e, k));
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
        let t = Tag { record: 3, names: 9, epoch: 4 };
        assert_eq!(Tag::parse(&t.bytes()), Some(t));
        assert_eq!(Tag::parse(&[0; 23]), None);
        let b = Bundle { commit: vec![1, 2], welcome: None, keys: vec![3] };
        assert_eq!(Bundle::decode(&b.encode()), Some(b));
        let m = KeysMsg { tag: t, keys: vec![(1, [7; 32]), (4, [8; 32])] };
        let e = m.encode();
        assert_eq!(KeysMsg::decode(&e), Some(m));
        assert_eq!(KeysMsg::decode(&e[..e.len() - 1]), None);
        assert!(t.follows(&Tag { record: 3, names: 9, epoch: 4 }));
        assert!(!t.follows(&Tag { record: 4, names: 0, epoch: 0 }));
    }
}
