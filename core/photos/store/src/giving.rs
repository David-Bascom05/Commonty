//! What a person lets go into a family library by itself (docs/design/photos.md,
//! Photos that go in by themselves): their own choice for each library,
//! `photos/giving/<library>`, and the mark of each photo that was ever in it,
//! `photos/given/<library>/<n>`. One that went in once never does again by
//! itself, so what was taken out stays out. Both are the account's: nobody
//! else writes them. What does not read gives nothing.
use crate::looked::{join as both, marks, Looked};
use crate::news::{mark, What};
use crate::Blobs;
use commonty_photos_core::library::Library;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Id = [u8; 32];

/// Which photos go in: with `since`, all taken from then on; else those in
/// the person's own albums named here
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    // the library, as the window names it
    pub album: String,
    pub on: bool,
    #[serde(default)]
    pub since: Option<i64>,
    #[serde(default)]
    pub albums: Vec<String>,
    // when it was chosen, in milliseconds: the later of two devices' counts
    pub at: i64,
}

/// The copies the person saved of their edited photos, marked as a library's
/// photos are, under a name no library has
pub const COPIES: &str = "copies";
const GIVING: &str = "photos/giving/";
// the marks are in this many files, so that 100,000 photos fit
const PARTS: u8 = 16;

fn short(album: &str) -> String { blake3::hash(album.as_bytes()).to_hex()[..32].to_string() }
fn part_name(album: &str, n: u8) -> String { format!("photos/given/{}/{n}", short(album)) }
fn part(m: &str) -> u8 { m.bytes().next().and_then(|c| char::from(c).to_digit(16)).map_or(0, |d| d as u8 % PARTS) }
fn parsed(b: &[u8]) -> Result<Choice, String> { serde_json::from_slice(b).map_err(|e| format!("what goes into the family library by itself does not read: {e}")) }

/// Every library the person chose something for
pub fn choices(b: &dyn Blobs) -> Result<Vec<Choice>, String> {
    // (what two devices chose at once lies beside the first until it is joined)
    let names: BTreeSet<String> = b.list(GIVING)?.into_iter().filter_map(|(n, _)| Some(format!("{GIVING}{}", n.strip_prefix(GIVING)?.get(..32)?))).collect();
    names.iter().filter_map(|n| now(b, n, later).transpose()).map(|x| parsed(&x?)).collect()
}

pub fn choice(b: &dyn Blobs, album: &str) -> Result<Option<Choice>, String> {
    now(b, &format!("{GIVING}{}", short(album)), later)?.map(|x| parsed(&x)).transpose()
}

// a record as all devices have it: what two wrote at once is joined first
pub(crate) fn now(b: &dyn Blobs, name: &str, join: commonty_storage::merged::Join) -> Result<Option<Vec<u8>>, String> {
    if b.list(name)?.is_empty() { return Ok(None); }
    b.update(name, join, &mut |_| Ok(None))
}

/// The person chose; `c.at` is now
pub fn choose(b: &dyn Blobs, mut c: Choice) -> Result<(), String> {
    b.update(&format!("{GIVING}{}", short(&c.album)), later, &mut |now| {
        if let Some(was) = now {
            let was = parsed(was)?;
            // by a clock that is behind too
            c.at = c.at.max(was.at + 1);
        }
        serde_json::to_vec(&c).map(Some).map_err(|e| e.to_string())
    }).map(|_| ())
}

// the later choice; of two at once, the one that gives less
fn later(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (x, y) = (parsed(a).ok()?, parsed(b).ok()?);
    let order = |c: &Choice, raw: &[u8]| (c.at, !c.on, raw.to_vec());
    Some(if order(&x, a) >= order(&y, b) { a } else { b }.to_vec())
}

/// The marks of what was ever in this library of the person's
pub fn given(b: &dyn Blobs, album: &str) -> Result<BTreeSet<String>, String> {
    if b.list(&format!("photos/given/{}/", short(album)))?.is_empty() { return Ok(BTreeSet::new()); }
    let mut all = BTreeSet::new();
    for n in 0..PARTS {
        let Some(x) = now(b, &part_name(album, n), both)? else { continue };
        all.extend(marks(&serde_json::from_slice(&x).map_err(|e| format!("what went into the family library does not read: {e}"))?));
    }
    Ok(all)
}

/// These were in it: they never go in again by themselves
pub fn gave(b: &dyn Blobs, album: &str, ids: &[Id]) -> Result<(), String> {
    let mut parts: BTreeMap<u8, Vec<String>> = BTreeMap::new();
    for m in ids.iter().map(marked) { parts.entry(part(&m)).or_default().push(m); }
    for (n, new) in parts {
        b.update(&part_name(album, n), both, &mut |now| {
            let mut l: Looked = match now {
                Some(x) => serde_json::from_slice(x).map_err(|_| "what went into the family library does not read, so it is left as it is")?,
                None => Looked::default(),
            };
            let mut all = marks(&l);
            let had = all.len();
            all.extend(new.iter().cloned());
            if all.len() == had { return Ok(None); }
            l.seen = all.into_iter().collect();
            serde_json::to_vec(&l).map(Some).map_err(|e| e.to_string())
        })?;
    }
    Ok(())
}

pub fn marked(id: &Id) -> String { mark(What::Photo, &hex::encode(id)) }

/// The photos a choice lets in, newest first: never a hidden one, nor one in Trash
pub fn lets(lib: &Library, c: &Choice) -> Vec<Id> {
    if !c.on { return Vec::new(); }
    let mut ids: Vec<(i64, Id)> = match c.since {
        Some(t) => lib.items.values().filter(|i| i.taken >= t).map(|i| (i.taken, i.id)).collect(),
        None => c.albums.iter().filter_map(|a| lib.albums.get(a)).flat_map(|a| &a.items).filter_map(|id| lib.get(id)).map(|i| (i.taken, i.id)).collect(),
    };
    ids.retain(|(_, id)| lib.get(id).is_some_and(|i| !i.hidden && i.trashed.is_none()));
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.dedup();
    ids.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(at: i64, on: bool) -> Choice { Choice { album: "a".into(), on, since: Some(5), at, ..Default::default() } }
    fn raw(c: &Choice) -> Vec<u8> { serde_json::to_vec(c).unwrap() }

    #[test]
    fn the_later_choice_counts_and_of_two_at_once_the_one_that_gives_nothing() {
        for (a, b, on) in [(choice(1, true), choice(2, false), false), (choice(3, true), choice(2, false), true), (choice(2, true), choice(2, false), false)] {
            for (x, y) in [(&a, &b), (&b, &a)] { assert_eq!(parsed(&later(None, &raw(x), &raw(y)).unwrap()).unwrap().on, on); }
        }
        // a damaged one decides nothing
        assert!(later(None, b"?", &raw(&choice(1, true))).is_none());
    }

    #[test]
    fn a_choice_lets_in_what_it_names_and_never_a_hidden_photo_or_one_in_trash() {
        let mut lib = Library::default();
        let item = |n: u8, taken: i64| -> commonty_photos_core::library::Item {
            serde_json::from_value(serde_json::json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": "c", "taken": taken, "bytes": 1, "width": 1, "height": 1, "media": 0, "name": "n", "kind": "jpg" })).unwrap()
        };
        for (n, taken) in [(1, 4), (2, 5), (3, 9), (4, 9), (5, 9)] { lib.items.insert(hex::encode([n; 32]), item(n, taken)); }
        lib.items.get_mut(&hex::encode([4; 32])).unwrap().hidden = true;
        lib.items.get_mut(&hex::encode([5; 32])).unwrap().trashed = Some(1);
        assert_eq!(lets(&lib, &choice(1, true)), [[3; 32], [2; 32]]);
        assert!(lets(&lib, &choice(1, false)).is_empty(), "turned off");
        lib.albums.insert("x".into(), serde_json::from_value(serde_json::json!({ "name": "Kids", "items": [hex::encode([1; 32]), hex::encode([4; 32])] })).unwrap());
        let of = |albums: &[&str]| Choice { since: None, albums: albums.iter().map(|a| a.to_string()).collect(), ..choice(1, true) };
        assert_eq!(lets(&lib, &of(&["x", "gone"])), [[1; 32]]);
        assert!(lets(&lib, &of(&[])).is_empty(), "nothing chosen");
    }

    // a box that has the records and does not give them
    struct Away;
    impl Blobs for Away {
        fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("no box answers".into()) }
        fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { panic!("written over") }
        fn delete(&self, _: &str) -> Result<(), String> { panic!("deleted") }
        fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![(if prefix.ends_with('/') { format!("{prefix}0") } else { prefix.into() }, "1".into())]) }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    #[test]
    fn a_choice_that_does_not_come_lets_nothing_in() {
        assert!(choices(&Away).is_err() && super::choice(&Away, "a").is_err() && given(&Away, "a").is_err());
        assert!(choose(&Away, choice(1, true)).is_err() && gave(&Away, "a", &[[0; 32]]).is_err());
    }
}
