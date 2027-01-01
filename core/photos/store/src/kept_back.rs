//! The albums kept back from a recovery contact (docs/design/recovery-contacts.md).
//! One small record for the account, `photos/kept-back`, read and written
//! here alone. What is in such an album is out, whatever other album it is in;
//! Hidden and Trash are out without it.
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
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// The albums kept back, by their ids. An error where it can't be read now:
/// never taken for "none".
pub fn albums(b: &dyn Blobs) -> Result<BTreeSet<String>, String> {
    let kept = b.update(NAME, join, &mut |_| Ok(None))?.map_or(Ok(Kept::default()), |x| of(&x))?;
    Ok(kept.albums.into_iter().filter(|(_, s)| s.out).map(|(id, _)| id).collect())
}

pub fn set(b: &dyn Blobs, album: &str, out: bool, now: i64) -> Result<(), String> {
    b.update(NAME, join, &mut |was| {
        let mut all = was.map_or(Ok(Kept::default()), of)?;
        if all.albums.get(album).is_some_and(|s| s.out) == out {
            return Ok(None);
        }
        let (at, other) = all.albums.remove(album).map_or((i64::MIN, Map::new()), |s| (s.at, s.other));
        // after what it takes the place of, whatever that device's clock said
        all.albums.insert(album.into(), Set { out, at: now.max(at.saturating_add(1)), other });
        serde_json::to_vec(&all).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(())
}

fn of(x: &[u8]) -> Result<Kept, String> {
    serde_json::from_slice(x).map_err(|_| "which albums are kept back does not read".into())
}

// Two devices' copies: of each album the later word, and out where that does
// not tell. The same whichever way round
fn join(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, b) = (of(a).ok()?, of(b).ok()?);
    let weight = |s: &Set| (s.at, s.out, serde_json::to_string(&s.other).unwrap_or_default());
    for (id, theirs) in b.albums {
        if a.albums.get(&id).is_none_or(|mine| weight(&theirs) > weight(mine)) {
            a.albums.insert(id, theirs);
        }
    }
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
        serde_json::to_vec(&Kept { albums, other: Map::new() }).unwrap()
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
}
