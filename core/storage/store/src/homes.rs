// Homes worked out by boxes and devices, never by a Worker
// (docs/design/addresses.md, Homes). A box that takes a connection from
// another box of the fleet sees the address it came from; it signs, with no
// address in it, that it saw the box (`saw`), that two other boxes came from
// one address (`same`), or that a box reached it from its own house network
// (`with`). Homes are the linked groups of the statements of the last
// HOMES_FOR seconds:
//
// - no statement says boxes are apart, so a lying observer can only merge
//   homes, which spreads pieces less, never further than is true;
// - a box cannot place itself: `saw` and `same` count only from an observer
//   that is neither of the boxes they name; `with` makes only its observer
//   less independent;
// - a box no observer saw is in the shared unknown home, never one of its own;
// - a group of boxes is a home of its own only when a trusted observer
//   outside it saw one of them (the boxes the fleet's owner named, or the
//   owner's own boxes, as the caller says). Boxes seen only by untrusted
//   boxes, each other included, are in the shared unknown home: boxes that
//   vouch for each other cannot pass for separate homes, so a lie can merge
//   homes but never split one.
//
// This is the one source of homes: placement, repair and protection all read
// it, and the owner's own name for a home (locate::Named) only overrides it.

use crate::keys::verify;
use crate::locate::UNKNOWN;
use crate::stripe::hex;
use std::collections::{BTreeMap, BTreeSet};

pub type Key = [u8; 32];

// what an owner's device gives the boxes for its own name of a home: a
// keyed hash of the name under a secret only the owner's devices hold (the
// catalog's naming key, Client::home_label), the same on all of them, so
// nobody else can tell the name or test a guess
pub fn label(secret: &Key, name: &str) -> String {
    let k = blake3::derive_key("commonty home label v1", secret);
    hex(&blake3::keyed_hash(&k, name.as_bytes()).as_bytes()[..16])
}

// statements count this long: a box that moved leaves its old home after it
pub const HOMES_FOR: u64 = 14 * 24 * 60 * 60;
// a statement from further ahead of this node's clock is refused
pub const AHEAD: u64 = 5 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    // the observer saw box `a` connect
    Saw,
    // boxes `a` and `b` came to the observer from one address
    Same,
    // box `a` reached the observer from the observer's own house network
    With,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Statement {
    pub kind: Kind,
    pub observer: Key,
    pub a: Key,
    // `Same` only; `a` < `b`
    pub b: Option<Key>,
    pub at: u64,
    pub sig: [u8; 64],
}

pub fn message(kind: Kind, observer: &Key, a: &Key, b: Option<&Key>, at: u64) -> String {
    match kind {
        Kind::Saw => format!("commonty home saw v1\n{}\n{}\n{at}", hex(observer), hex(a)),
        Kind::Same => format!(
            "commonty home same v1\n{}\n{}\n{}\n{at}",
            hex(observer),
            hex(a),
            b.map(|b| hex(b)).unwrap_or_default()
        ),
        Kind::With => format!("commonty home with v1\n{}\n{}\n{at}", hex(observer), hex(a)),
    }
}

impl Statement {
    // a statement the observer signs: `Same` with its pair in order
    pub fn signed(kind: Kind, observer: &Key, a: Key, b: Option<Key>, at: u64, sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Statement {
        let (a, b) = match b {
            Some(b) if b < a => (b, Some(a)),
            other => (a, other),
        };
        let sig = sign(message(kind, observer, &a, b.as_ref(), at).as_bytes());
        Statement { kind, observer: *observer, a, b, at, sig }
    }

    // well formed, signed by its observer, and of its time at `t`
    pub fn valid(&self, t: u64) -> bool {
        let shape = match self.kind {
            Kind::Saw | Kind::With => self.b.is_none() && self.a != self.observer,
            Kind::Same => self.b.is_some_and(|b| self.a < b && b != self.observer) && self.a != self.observer,
        };
        shape
            && self.at <= t.saturating_add(AHEAD)
            && t.saturating_sub(self.at) < HOMES_FOR
            && verify(&self.observer, message(self.kind, &self.observer, &self.a, self.b.as_ref(), self.at).as_bytes(), &self.sig)
    }

    // every box it names (its observer included) is one of `listed`
    pub fn names_only(&self, listed: &BTreeSet<Key>) -> bool {
        listed.contains(&self.observer) && listed.contains(&self.a) && self.b.is_none_or(|b| listed.contains(&b))
    }

    // the same fact, whenever said: a newer statement of it replaces an older
    fn fact(&self) -> (Kind, Key, Key, Option<Key>) {
        (self.kind, self.observer, self.a, self.b)
    }

    pub fn to_json(&self) -> serde_json::Value {
        let kind = match self.kind {
            Kind::Saw => "saw",
            Kind::Same => "same",
            Kind::With => "with",
        };
        let mut v = serde_json::json!({ "kind": kind, "observer": hex(&self.observer), "a": hex(&self.a), "at": self.at, "sig": hex(&self.sig) });
        if let Some(b) = &self.b {
            v["b"] = serde_json::json!(hex(b));
        }
        v
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Statement> {
        let key = |s: &serde_json::Value| -> Option<Key> { unhex(s.as_str()?)?.try_into().ok() };
        let kind = match v["kind"].as_str()? {
            "saw" => Kind::Saw,
            "same" => Kind::Same,
            "with" => Kind::With,
            _ => return None,
        };
        let b = match &v["b"] {
            serde_json::Value::Null => None,
            other => Some(key(other)?),
        };
        Some(Statement {
            kind,
            observer: key(&v["observer"])?,
            a: key(&v["a"])?,
            b,
            at: v["at"].as_u64()?,
            sig: unhex(v["sig"].as_str()?)?.try_into().ok()?,
        })
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

// The newest valid statement of each fact by boxes of `listed`, about boxes
// of `listed`, at most `most` of them: what a node keeps and hands on
pub fn keep(statements: impl IntoIterator<Item = Statement>, listed: &BTreeSet<Key>, t: u64, most: usize) -> Vec<Statement> {
    newest(statements.into_iter().filter(|s| s.names_only(listed)), t, most)
}

// The newest valid statement of each fact, at most `most`, newest first
// kept when there are more
pub fn newest(statements: impl IntoIterator<Item = Statement>, t: u64, most: usize) -> Vec<Statement> {
    let mut newest: BTreeMap<(Kind, Key, Key, Option<Key>), Statement> = BTreeMap::new();
    for s in statements {
        if !s.valid(t) {
            continue;
        }
        if newest.get(&s.fact()).is_none_or(|o| s.at > o.at) {
            newest.insert(s.fact(), s);
        }
    }
    let mut out: Vec<Statement> = newest.into_values().collect();
    // the newest first when there are too many
    out.sort_by(|x, y| y.at.cmp(&x.at).then(x.cmp(y)));
    out.truncate(most);
    out.sort();
    out
}

// Each listed box's home: an opaque id shared by boxes linked by statements,
// "unknown" for a group no trusted observer outside it saw. Every node
// computes the same from the same statements and the same trusted set.
pub fn compute(statements: &[Statement], listed: &BTreeSet<Key>, trusted: &BTreeSet<Key>, t: u64) -> BTreeMap<Key, String> {
    let mut parent: BTreeMap<Key, Key> = listed.iter().map(|k| (*k, *k)).collect();
    fn root(parent: &mut BTreeMap<Key, Key>, k: Key) -> Key {
        let mut r = k;
        while parent[&r] != r {
            r = parent[&r];
        }
        let mut c = k;
        while parent[&c] != r {
            let n = parent[&c];
            parent.insert(c, r);
            c = n;
        }
        r
    }
    let join = |parent: &mut BTreeMap<Key, Key>, x: Key, y: Key| {
        let (rx, ry) = (root(parent, x), root(parent, y));
        if rx != ry {
            // the smaller key stands for the group: the same whatever order
            let (lo, hi) = if rx < ry { (rx, ry) } else { (ry, rx) };
            parent.insert(hi, lo);
        }
    };
    // every statement merges (merging is always safe); who saw whom is
    // kept, to be judged once the groups are known
    let kept = keep(statements.iter().cloned(), listed, t, usize::MAX);
    let mut seen_by: Vec<(Key, Key)> = Vec::new();
    for s in &kept {
        match s.kind {
            Kind::Saw => seen_by.push((s.a, s.observer)),
            Kind::Same => {
                let b = s.b.unwrap_or(s.a);
                seen_by.push((s.a, s.observer));
                seen_by.push((b, s.observer));
                join(&mut parent, s.a, b);
            }
            Kind::With => {
                seen_by.push((s.a, s.observer));
                join(&mut parent, s.a, s.observer);
            }
        }
    }
    // a group is observed when a trusted observer outside it saw a member
    let mut observed: BTreeSet<Key> = BTreeSet::new();
    for (a, by) in seen_by {
        if trusted.contains(&by) && root(&mut parent, a) != root(&mut parent, by) {
            observed.insert(a);
        }
    }
    let mut groups: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    for k in listed {
        let r = root(&mut parent, *k);
        groups.entry(r).or_default().push(*k);
    }
    let mut out = BTreeMap::new();
    for (r, members) in groups {
        // a group counts as a home once a trusted outsider saw any of it
        let seen = members.iter().any(|m| observed.contains(m));
        let id = if seen {
            format!("obs:{}", &hex(blake3::hash(&r).as_bytes())[..16])
        } else {
            UNKNOWN.to_string()
        };
        for m in members {
            out.insert(m, id.clone());
        }
    }
    out
}

// Where `want` copies of one thing go (docs/design/addresses.md, Copies
// across homes): a fixed function of the boxes, their homes and the copy's
// random id, so every box and device that holds the same book computes the
// same answer, offline too, and nothing is asked of a Worker. Each box is
// ranked by a hash of the id and its key; the best-ranked box of each home
// comes first, the homes in the order of their best box, then the rest by
// rank. The shared unknown home is one home. `fits` leaves out a box that
// has no room or will not take it (each box applies its own rules), so the
// copy is placed around it.
pub fn place(copy: &[u8; 32], want: usize, homes: &BTreeMap<Key, String>, fits: &dyn Fn(&Key) -> bool) -> Vec<Key> {
    let rank = |k: &Key| {
        let mut h = blake3::Hasher::new_derive_key("commonty place copy v1");
        h.update(copy);
        h.update(k);
        *h.finalize().as_bytes()
    };
    let mut boxes: Vec<(&Key, &String, [u8; 32])> = homes.iter().filter(|(k, _)| fits(k)).map(|(k, h)| (k, h, rank(k))).collect();
    boxes.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(b.0)));
    let mut out: Vec<Key> = Vec::new();
    let mut used: BTreeSet<&String> = BTreeSet::new();
    for (k, h, _) in &boxes {
        if out.len() < want && used.insert(*h) {
            out.push(**k);
        }
    }
    for (k, _, _) in &boxes {
        if out.len() < want && !out.contains(k) {
            out.push(**k);
        }
    }
    out
}

// How many homes the copies are in: below two, "reduced redundancy: every
// copy in one home", the boxes' and the app's to say
pub fn homes_used(copies: &[Key], homes: &BTreeMap<Key, String>) -> usize {
    copies.iter().filter_map(|k| homes.get(k)).collect::<BTreeSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn k(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }
    fn pk(n: u8) -> Key {
        k(n).verifying_key().to_bytes()
    }
    fn say(kind: Kind, by: u8, a: u8, b: Option<u8>, at: u64) -> Statement {
        let key = k(by);
        Statement::signed(kind, &pk(by), pk(a), b.map(pk), at, &|m| key.sign(m).to_bytes())
    }
    fn all(n: u8) -> BTreeSet<Key> {
        (1..=n).map(pk).collect()
    }

    // three houses: 1 and 2 together, 3 alone, 4 and 5 together seen on the
    // house network, 6 never seen
    #[test]
    fn homes_come_from_what_others_saw() {
        let t = 10_000_000;
        let s = vec![
            say(Kind::Same, 3, 1, Some(2), t),
            say(Kind::Saw, 1, 3, None, t),
            say(Kind::With, 4, 5, None, t),
            say(Kind::Saw, 1, 4, None, t),
        ];
        let h = compute(&s, &all(6), &all(6), t);
        assert_eq!(h[&pk(1)], h[&pk(2)]);
        assert_ne!(h[&pk(1)], h[&pk(3)]);
        assert_eq!(h[&pk(4)], h[&pk(5)]);
        assert_ne!(h[&pk(3)], h[&pk(4)]);
        assert_eq!(h[&pk(6)], UNKNOWN);
        assert!(h[&pk(1)].starts_with("obs:") && !h[&pk(1)].contains(&hex(&pk(1))));
        // the same from the statements in any order
        let mut r = s.clone();
        r.reverse();
        assert_eq!(compute(&r, &all(6), &all(6), t), h);
    }

    // a box cannot place itself or split anything: what it says of itself
    // is not taken, forged or stale statements are not, and lies only merge
    #[test]
    fn a_box_can_only_merge_homes() {
        let t = 10_000_000;
        // box 1 says it saw itself, and that it and 2 are one address
        let selfish = [say(Kind::Saw, 1, 1, None, t), say(Kind::Same, 1, 1, Some(2), t)];
        let h = compute(&selfish, &all(2), &all(2), t);
        assert_eq!((h[&pk(1)].as_str(), h[&pk(2)].as_str()), (UNKNOWN, UNKNOWN));
        // a statement another key signed, from the future, too old, or of a
        // box the list does not name
        let mut forged = say(Kind::Saw, 3, 1, None, t);
        forged.observer = pk(2);
        let stale = say(Kind::Saw, 3, 1, None, t - HOMES_FOR);
        let ahead = say(Kind::Saw, 3, 1, None, t + AHEAD + 1);
        let stranger = say(Kind::Saw, 9, 1, None, t);
        for s in [forged, stale, ahead, stranger] {
            assert_eq!(compute(&[s], &all(3), &all(3), t)[&pk(1)], UNKNOWN);
        }
        // seen apart by honest boxes, merged by a liar: one home, never two
        let honest = [say(Kind::Saw, 3, 1, None, t), say(Kind::Saw, 3, 2, None, t)];
        let h = compute(&honest, &all(3), &all(3), t);
        assert_ne!(h[&pk(1)], h[&pk(2)]);
        let lie = say(Kind::Same, 3, 1, Some(2), t);
        let h = compute(&[honest[0].clone(), honest[1].clone(), lie], &all(3), &all(3), t);
        assert_eq!(h[&pk(1)], h[&pk(2)]);
    }

    // a label is keyed by the owner's secret: another key, a public key
    // included, makes another, so a guess at the name cannot be tested
    #[test]
    fn a_label_tells_nothing_without_the_owners_secret() {
        let (secret, public) = ([3; 32], pk(3));
        assert_eq!(label(&secret, "garage"), label(&secret, "garage"));
        assert_ne!(label(&secret, "garage"), label(&secret, "attic"));
        assert_ne!(label(&secret, "garage"), label(&public, "garage"));
        assert!(!label(&secret, "garage").contains("garage"));
    }

    // statements kept: the newest of each fact, listed boxes only, at most
    // `most`, newest first; they read back as written
    #[test]
    fn what_is_kept_and_read_back() {
        let t = 10_000_000;
        let older = say(Kind::Same, 3, 2, Some(1), t - 50);
        let newer = say(Kind::Same, 3, 1, Some(2), t);
        let stranger = say(Kind::Saw, 9, 1, None, t);
        let kept = keep([older.clone(), newer.clone(), stranger], &all(3), t, 10);
        assert_eq!(kept, vec![newer.clone()]);
        assert_eq!(Statement::from_json(&newer.to_json()), Some(newer.clone()));
        assert!(newer.a < newer.b.unwrap(), "the pair in order");
        let many: Vec<_> = (0..5).map(|i| say(Kind::Saw, 3, 1 + (i % 2), None, t - i as u64)).collect();
        assert_eq!(keep(many, &all(3), t, 1).len(), 1);
    }

    // copies go to as many homes as there are before a second goes into
    // any; the answer is the same for anyone with the same book, and a box
    // that will not take it is placed around
    #[test]
    fn copies_spread_over_homes_the_same_for_everyone() {
        let homes: BTreeMap<Key, String> = [(1, "a"), (2, "a"), (3, "a"), (4, "b"), (5, UNKNOWN), (6, UNKNOWN)]
            .into_iter()
            .map(|(n, h)| (pk(n), h.to_string()))
            .collect();
        for c in 0..50u8 {
            let id = [c; 32];
            let three = place(&id, 3, &homes, &|_| true);
            assert_eq!(three.len(), 3);
            assert_eq!(homes_used(&three, &homes), 3, "one copy a home first");
            assert_eq!(place(&id, 3, &homes, &|_| true), three, "the same every time");
            let more = place(&id, 5, &homes, &|_| true);
            assert_eq!(&more[..3], &three[..], "more copies keep the first ones");
            let refused = three[0];
            let around = place(&id, 3, &homes, &|k| *k != refused);
            assert!(!around.contains(&refused) && around.len() == 3);
        }
        // the copies of different things land on different boxes
        let firsts: BTreeSet<Key> = (0..50u8).map(|c| place(&[c; 32], 1, &homes, &|_| true)[0]).collect();
        assert!(firsts.len() >= 4, "{}", firsts.len());
        assert!(place(&[0; 32], 2, &BTreeMap::new(), &|_| true).is_empty());
    }

    // boxes an untrusted party runs vouch for each other: each saw the
    // others, none said they share an address. Unless a trusted box outside
    // them saw them, they are all in the one shared unknown home, never
    // separate homes; a trusted observer's word makes them homes again
    #[test]
    fn boxes_vouching_for_each_other_are_one_home() {
        let t = 10_000_000;
        let mut s = Vec::new();
        for a in 1..=3u8 {
            for by in 1..=3u8 {
                if a != by {
                    s.push(say(Kind::Saw, by, a, None, t));
                }
            }
        }
        // 4 and 5 are trusted, and saw each other from different addresses
        s.push(say(Kind::Saw, 4, 5, None, t));
        s.push(say(Kind::Saw, 5, 4, None, t));
        let trusted: BTreeSet<Key> = [pk(4), pk(5)].into_iter().collect();
        let h = compute(&s, &all(5), &trusted, t);
        for n in 1..=3 {
            assert_eq!(h[&pk(n)], UNKNOWN, "colluder {n} passed for a home");
        }
        assert_ne!(h[&pk(4)], h[&pk(5)]);
        assert!(h[&pk(4)].starts_with("obs:"));
        let used: BTreeSet<&String> = h.values().collect();
        assert_eq!(used.len(), 3, "4's home, 5's home and the shared unknown one");
        // a trusted box saw 1: 1 alone is a home; 2 and 3 still are not
        s.push(say(Kind::Saw, 4, 1, None, t));
        let h = compute(&s, &all(5), &trusted, t);
        assert!(h[&pk(1)].starts_with("obs:"));
        assert_eq!((h[&pk(2)].as_str(), h[&pk(3)].as_str()), (UNKNOWN, UNKNOWN));
        // a trusted box that says it shares an address with 1 cannot vouch
        // for that group from inside it
        let inside = vec![say(Kind::With, 4, 1, None, t)];
        let h = compute(&inside, &all(5), &trusted, t);
        assert_eq!(h[&pk(1)], UNKNOWN);
    }
}
