//! What is kept back from a recovery contact (docs/design/recovery-contacts.md).
//! One small record for the account, `photos/kept-back`, read and written
//! here alone: the albums kept back, with all in them whatever other album it
//! is in; the photos kept back by themselves; and whether the original of an
//! edited photo is. Hidden and Trash are out without it.
//!
//! A photo that was in an album kept back stays kept back after it left, by
//! whatever way: `hold` says so of each before it goes.
use crate::Blobs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const NAME: &str = "photos/kept-back";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Set {
    out: bool,
    // when the person said so: of two devices' the later holds
    at: i64,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    albums: BTreeMap<String, Set>,
    // by their ids in hex
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    photos: BTreeMap<String, Set>,
    // the originals of edited photos: out until the person says otherwise
    #[serde(default, skip_serializing_if = "Option::is_none")]
    originals: Option<Set>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// What the person keeps back, by ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptBack {
    pub albums: BTreeSet<String>,
    pub photos: BTreeSet<String>,
    /// whether a contact gets the original of an edited photo too
    pub originals: bool,
}

/// An error where it can't be read now: never taken for "none".
pub fn read(b: &dyn Blobs) -> Result<KeptBack, String> {
    let kept = b.update(NAME, join, &mut |_| Ok(None))?.map_or(Ok(Kept::default()), |x| of(&x))?;
    let out = |all: BTreeMap<String, Set>| all.into_iter().filter(|(_, s)| s.out).map(|(id, _)| id).collect();
    Ok(KeptBack { albums: out(kept.albums), photos: out(kept.photos), originals: kept.originals.is_some_and(|s| !s.out) })
}

/// An album kept back, or let in with what is in it now (`holds`).
pub fn album(b: &dyn Blobs, album: &str, holds: &[[u8; 32]], out: bool, now: i64) -> Result<(), String> {
    change(b, &mut |all| {
        let mut changed = said(&mut all.albums, album, out, now);
        // those that left it before stay out: only the person's word lets them in
        for i in holds.iter().filter(|_| !out).map(hex::encode) {
            if all.photos.contains_key(&i) { changed |= said(&mut all.photos, &i, false, now); }
        }
        changed
    })
}

/// Photos kept back by themselves, or let in again.
pub fn photos(b: &dyn Blobs, ids: &[[u8; 32]], out: bool, now: i64) -> Result<(), String> {
    change(b, &mut |all| {
        let mut changed = false;
        for i in ids { changed |= said(&mut all.photos, &hex::encode(i), out, now); }
        changed
    })
}

/// Before photos leave `album`, which has `holds`: all of them, or `leaving`.
/// If it is kept back, each that goes stays so by itself. Whether any did.
pub fn hold(b: &dyn Blobs, album: &str, holds: &[[u8; 32]], leaving: Option<&[[u8; 32]]>, now: i64) -> Result<bool, String> {
    let go: Vec<[u8; 32]> = holds.iter().filter(|i| leaving.is_none_or(|l| l.contains(i))).copied().collect();
    if go.is_empty() || !read(b)?.albums.contains(album) { return Ok(false); }
    photos(b, &go, true, now).map(|()| true)
}

/// Whether a contact gets the originals of edited photos too.
pub fn originals(b: &dyn Blobs, on: bool, now: i64) -> Result<(), String> {
    change(b, &mut |all| {
        // as it is without a word of the person's
        let mut one = BTreeMap::from([(String::new(), all.originals.take().unwrap_or(Set { out: true, at: i64::MIN, other: Map::new() }))]);
        let changed = said(&mut one, "", !on, now);
        all.originals = one.remove("").filter(|s| s.at != i64::MIN);
        changed
    })
}

// `id` is out, or not, from now on; whether that is another word than before
fn said(all: &mut BTreeMap<String, Set>, id: &str, out: bool, now: i64) -> bool {
    if all.get(id).is_some_and(|s| s.out) == out { return false; }
    let (at, other) = all.remove(id).map_or((i64::MIN, Map::new()), |s| (s.at, s.other));
    // after what it takes the place of, whatever that device's clock said
    all.insert(id.into(), Set { out, at: now.max(at.saturating_add(1)), other });
    true
}

fn change(b: &dyn Blobs, f: &mut dyn FnMut(&mut Kept) -> bool) -> Result<(), String> {
    b.update(NAME, join, &mut |was| {
        let mut all = was.map_or(Ok(Kept::default()), of)?;
        if !f(&mut all) { return Ok(None); }
        serde_json::to_vec(&all).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(())
}

fn of(x: &[u8]) -> Result<Kept, String> {
    serde_json::from_slice(x).map_err(|_| "what is kept back does not read".into())
}

// of two devices' words the later, and out where that does not tell
fn later(a: &mut BTreeMap<String, Set>, b: BTreeMap<String, Set>) {
    let weight = |s: &Set| (s.at, s.out, serde_json::to_string(&s.other).unwrap_or_default());
    for (id, theirs) in b {
        if a.get(&id).is_none_or(|mine| weight(&theirs) > weight(mine)) { a.insert(id, theirs); }
    }
}

// Two devices' copies, the same whichever way round
fn join(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, b) = (of(a).ok()?, of(b).ok()?);
    later(&mut a.albums, b.albums);
    later(&mut a.photos, b.photos);
    let one = |s: Option<Set>| s.map(|s| (String::new(), s)).into_iter().collect::<BTreeMap<_, _>>();
    let mut originals = one(a.originals.take());
    later(&mut originals, one(b.originals));
    a.originals = originals.remove("");
    for (k, v) in b.other {
        let take = a.other.get(&k).is_none_or(|mine| v.to_string().cmp(&mine.to_string()).is_gt());
        if take {
            a.other.insert(k, v);
        }
    }
    serde_json::to_vec(&a).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(sets: &[(&str, bool, i64)]) -> Vec<u8> {
        let albums = sets.iter().map(|(k, out, at)| (k.to_string(), Set { out: *out, at: *at, other: Map::new() })).collect();
        serde_json::to_vec(&Kept { albums, ..Kept::default() }).unwrap()
    }

    #[test]
    fn two_devices_words_join_the_same_either_way_and_a_tie_keeps_back() {
        let (a, b) = (made(&[("x", true, 5), ("y", false, 9), ("z", false, 3)]), made(&[("x", false, 4), ("y", true, 9), ("w", true, 1)]));
        let (ab, ba) = (join(None, &a, &b).unwrap(), join(None, &b, &a).unwrap());
        assert_eq!(ab, ba);
        let all = of(&ab).unwrap().albums;
        let out: Vec<&str> = all.iter().filter(|s| s.1.out).map(|s| s.0.as_str()).collect();
        assert_eq!(out, ["w", "x", "y"]);
        assert!(join(None, b"{", &b).is_none(), "one that doesn't read is not written over");
    }

    #[test]
    fn what_a_later_version_keeps_stays() {
        let newer = br#"{"albums":{"x":{"out":true,"at":1,"why":"a"}},"people":["p"]}"#;
        let j: Value = serde_json::from_slice(&join(None, newer, &made(&[("y", true, 1)])).unwrap()).unwrap();
        assert_eq!((&j["albums"]["x"]["why"], &j["people"][0]), (&"a".into(), &"p".into()));
    }

    #[test]
    fn photos_and_originals_join_by_the_same_rule() {
        let of_ = |j: Value| serde_json::to_vec(&j).unwrap();
        let a = of_(serde_json::json!({ "photos": { "p": { "out": true, "at": 5 }, "q": { "out": false, "at": 7 } }, "originals": { "out": false, "at": 3 } }));
        let b = of_(serde_json::json!({ "photos": { "p": { "out": false, "at": 5 }, "q": { "out": true, "at": 6 } }, "originals": { "out": true, "at": 3 } }));
        let (ab, ba) = (join(None, &a, &b).unwrap(), join(None, &b, &a).unwrap());
        assert_eq!(ab, ba);
        let k = of(&ab).unwrap();
        assert!(k.photos["p"].out && !k.photos["q"].out && k.originals.unwrap().out);
    }
}
