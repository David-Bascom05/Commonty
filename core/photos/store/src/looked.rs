//! What the person has looked at in the shared albums (docs/design/photos.md,
//! What is new): one record of the account's for each album,
//! `photos/looked/<album>`, with the mark (news.rs) of each photo and comment
//! of others they have seen. Marks are only added, so what two devices saw
//! apart is joined as both.
use crate::Blobs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

// a mark's length, and how many that are gone from the album are kept
const MARK: usize = 12;
const MOST_GONE: usize = 10_000;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Looked {
    // the marks one after the other, in order
    #[serde(default)]
    pub seen: String,
    // what a later version keeps here
    #[serde(flatten)]
    more: Map<String, Value>,
}

fn name(album: &str) -> String { format!("photos/looked/{}", &blake3::hash(album.as_bytes()).to_hex()[..32]) }
fn good(m: &str) -> bool { m.len() == MARK && m.bytes().all(|c| c.is_ascii_hexdigit()) }
pub(crate) fn marks(l: &Looked) -> BTreeSet<String> {
    l.seen.as_bytes().chunks(MARK).filter_map(|m| std::str::from_utf8(m).ok()).filter(|m| good(m)).map(String::from).collect()
}

/// What the person has seen of an album; None: they never looked at it. A
/// record that is there and does not come or read is an error, so that what
/// was seen is not called new
pub fn read(b: &dyn Blobs, album: &str) -> Result<Option<BTreeSet<String>>, String> {
    let name = name(album);
    match b.get(&name) {
        Ok(x) => serde_json::from_slice(&x).map(|l| Some(marks(&l))).map_err(|e| format!("what was looked at does not read: {e}")),
        Err(_) if !b.list(&name)?.iter().any(|f| f.0 == name) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The person saw these too. `there`: all that the album has now. What is
/// there already is not written again.
pub fn add(b: &dyn Blobs, album: &str, new: &BTreeSet<String>, there: &BTreeSet<String>) -> Result<(), String> {
    b.update(&name(album), join, &mut |now| {
        let mut l: Looked = match now {
            Some(x) => serde_json::from_slice(x).map_err(|_| "what was looked at does not read, so it is left as it is")?,
            None => Looked::default(),
        };
        let mut all = marks(&l);
        let had = all.len();
        all.extend(new.iter().filter(|m| good(m)).cloned());
        if now.is_some() && all.len() == had { return Ok(None); }
        // what is gone goes too, once it is most of what is kept: a photo that
        // does not read today is no new one tomorrow
        if all.len() > 2 * there.len() + MOST_GONE { all.retain(|m| there.contains(m) || new.contains(m)); }
        l.seen = all.into_iter().collect();
        serde_json::to_vec(&l).map(Some).map_err(|e| e.to_string())
    }).map(|_| ())
}

pub(crate) fn join(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Looked>(x).ok();
    let (a, b) = (read(a)?, read(b)?);
    let seen = marks(&a).union(&marks(&b)).cloned().collect();
    // one order, whichever way round
    let text = |l: &Looked| serde_json::to_string(&l.more).unwrap_or_default();
    let (first, second) = if text(&a) >= text(&b) { (a, b) } else { (b, a) };
    let mut more = second.more;
    more.extend(first.more);
    serde_json::to_vec(&Looked { seen, more }).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(seen: &[&str], more: &str) -> Vec<u8> { format!(r#"{{"seen":"{}"{more}}}"#, seen.concat()).into_bytes() }
    const A: &str = "aaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbb";

    #[test]
    fn what_two_devices_saw_apart_is_both_either_way_round() {
        let (a, b) = (one(&[A], r#","x":1"#), one(&[B], r#","y":2"#));
        let ab = join(None, &a, &b).unwrap();
        assert_eq!(ab, join(None, &b, &a).unwrap());
        let l: Looked = serde_json::from_slice(&ab).unwrap();
        assert_eq!((marks(&l), l.more.len()), ([A.to_string(), B.to_string()].into(), 2));
    }

    #[test]
    fn a_damaged_record_is_never_taken_for_an_empty_one() {
        assert!(join(None, b"not it", &one(&[A], "")).is_none());
        // a mark cut short names nothing
        let l: Looked = serde_json::from_slice(&one(&[A, "bbbb"], "")).unwrap();
        assert_eq!(marks(&l), [A.to_string()].into());
    }

    // a box that has the record and does not give it
    struct Away;
    impl Blobs for Away {
        fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("no box answers".into()) }
        fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { panic!("written over") }
        fn delete(&self, _: &str) -> Result<(), String> { panic!("deleted") }
        fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![(prefix.into(), "1".into())]) }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    #[test]
    fn a_record_that_does_not_come_is_not_an_empty_one() {
        assert!(read(&Away, "a").is_err());
        assert!(add(&Away, "a", &[A.to_string()].into(), &[A.to_string()].into()).is_err());
    }
}
