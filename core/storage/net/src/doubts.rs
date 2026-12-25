//! What a box saw at a member's site that is not what the member deployed
//! (docs/design/sites.md, A box is not trusted), signed by the box that saw it
//! and passed on with the reach book. Only a hint: the member's own device
//! asks for that file itself, and judges by what it gets.
use crate::reach::{timely, unhex, verify, MOST_STATEMENTS};
use crate::wire::{hex, Key};
use ed25519_dalek::{Signer, SigningKey};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// a device that is off for a week still hears of it
pub const DOUBT_FOR: u64 = 7 * 24 * 60 * 60;
// of one box: a lying one can only waste a member's few requests
pub const MOST_DOUBTS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    // the site, `name--member`, and the file's name in its deployment
    pub label: String,
    pub file: String,
    pub at: u64,
}

impl Seen {
    fn shape_ok(&self) -> bool {
        (1..=63).contains(&self.label.len())
            && self.label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && (1..=1024).contains(&self.file.len())
            && !self.file.contains(char::is_control)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Doubt {
    pub box_key: Key,
    pub seen: Seen,
    pub sig: [u8; 64],
}

fn message(box_key: &Key, s: &Seen) -> String {
    format!("commonty site doubt v1\n{}\n{}\n{}\n{}", hex(box_key), s.label, s.at, s.file)
}

impl Doubt {
    pub fn signed(key: &SigningKey, seen: Seen) -> Doubt {
        let box_key = key.verifying_key().to_bytes();
        let sig = Signer::sign(key, message(&box_key, &seen).as_bytes()).to_bytes();
        Doubt { box_key, seen, sig }
    }

    pub fn current(&self, t: u64) -> bool {
        self.seen.shape_ok() && timely(self.seen.at, t, DOUBT_FOR) && verify(&self.box_key, &message(&self.box_key, &self.seen), &self.sig)
    }

    pub fn to_json(&self) -> Value {
        json!({ "box": hex(&self.box_key), "seen": self.seen, "sig": hex(&self.sig) })
    }

    pub fn from_json(v: &Value) -> Option<Doubt> {
        let bytes = |v: &Value| unhex(v.as_str()?);
        Some(Doubt { box_key: bytes(&v["box"])?.try_into().ok()?, seen: Seen::deserialize(&v["seen"]).ok()?, sig: bytes(&v["sig"])?.try_into().ok()? })
    }
}

// each box's newest MOST_DOUBTS that stand, one a file
pub fn newest(all: impl IntoIterator<Item = Doubt>, t: u64) -> Vec<Doubt> {
    let mut by: BTreeMap<(Key, String, String), Doubt> = BTreeMap::new();
    for d in all.into_iter().filter(|d| d.current(t)) {
        let of = (d.box_key, d.seen.label.clone(), d.seen.file.clone());
        if by.get(&of).is_none_or(|o| d.seen.at > o.seen.at) {
            by.insert(of, d);
        }
    }
    let mut out: Vec<Doubt> = by.into_values().collect();
    out.sort_by_key(|d| std::cmp::Reverse(d.seen.at));
    let mut per: BTreeMap<Key, usize> = BTreeMap::new();
    out.retain(|d| {
        let n = per.entry(d.box_key).or_insert(0);
        *n += 1;
        *n <= MOST_DOUBTS
    });
    out.truncate(MOST_STATEMENTS);
    out.sort();
    out
}

// where the box's program for sites writes what it saw, beside `doors`
pub fn file(doors: &Path) -> PathBuf {
    doors.with_file_name("doubts.json")
}

pub fn read(doors: &Path) -> Vec<Seen> {
    let text = commonty_storage::kept::read(&file(doors)).ok().flatten();
    let mut all: Vec<Seen> = text.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.truncate(MOST_DOUBTS);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubt_counts_only_as_its_box_signed_it_and_for_a_week() {
        let t = crate::wire::now();
        let seen = |file: &str, at| Seen { label: "blog--ann".into(), file: file.into(), at };
        let by = |n: u8, s: Seen| Doubt::signed(&SigningKey::from_bytes(&[n; 32]), s);
        let good = by(1, seen("a.js", t));
        assert_eq!(Doubt::from_json(&good.to_json()), Some(good.clone()));
        assert!(good.current(t) && !good.current(t + DOUBT_FOR));
        assert!(!by(1, seen("a.js", t + 3600)).current(t), "from later");
        assert!(!by(1, seen("a\nb", t)).current(t));
        let mut other = good.clone();
        other.seen.file = "b.js".into();
        assert!(!other.current(t), "not what was signed");

        // one box cannot push another's out, nor is a file named twice
        let flood = (0..100).map(|n| by(2, seen(&format!("{n}.js"), t)));
        let all = newest(flood.chain([good.clone(), by(1, seen("a.js", t - 9))]), t);
        assert_eq!(all.len(), MOST_DOUBTS + 1);
        assert!(all.contains(&good));

        // it goes with the book, not to guests
        let mut book = crate::reach::Book::default();
        assert_eq!(book.merge(crate::reach::Book { doubts: vec![good.clone()], ..Default::default() }), 1);
        let back = crate::reach::Book::from_json(&book.to_json(), &[0; 32], t);
        assert_eq!(back.doubted("blog--ann"), ["a.js"]);
        assert!(back.doubted("shop--ann").is_empty() && back.for_guest().doubts.is_empty());
        book.keep_only(&[]);
        assert!(book.doubts.is_empty(), "of listed boxes only");
    }
}
