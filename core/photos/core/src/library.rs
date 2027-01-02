//! A library's state (photos.md): its entries, what the member said of each
//! (favourite, hidden, caption, albums, edits), Trash with the retention the
//! member sets, and the timeline built from it.
//!
//! Dedup never loses an original (photos.md, Duplicates, David's rule): an
//! entry is never merged into another, replaced or removed for being the
//! same as another. Two entries may share stored bytes only when the bytes
//! were compared and found identical; anything unsure stores a new copy.
//! Stored bytes are freed only when no entry refers to them, counted again
//! from the entries just before freeing.
use crate::dates::{self, Dates};
use crate::fingerprint::Fingerprint;
use crate::index::{self, Entry, Media};
use crate::recipe::Recipe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DAY: i64 = 86_400;
pub const DEFAULT_TRASH_DAYS: u32 = 30;
pub const MOST_TRASH_DAYS: u32 = 3650;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
}

/// What is known of one photo or video, from its own details and the member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    // this entry's own id: random, never derived from the photo
    #[serde(with = "hex32")]
    pub id: [u8; 32],
    // the keyed fingerprint of its original, and where those bytes are kept
    // (`content`): the fingerprint's text, or with "-n" after a collision
    #[serde(with = "hex32")]
    pub fp: Fingerprint,
    pub content: String,
    pub taken: i64,
    #[serde(default)]
    pub offset_minutes: i16,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub media: u8,
    #[serde(default)]
    pub duration_ms: u32,
    // the file's own name, and the type it was
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub camera: Option<String>,
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub screenshot: bool,
    #[serde(default)]
    pub favourite: bool,
    #[serde(default)]
    pub hidden: bool,
    // when it went to Trash
    #[serde(default)]
    pub trashed: Option<i64>,
    // without its marks' opacities, which the store keeps beside the entry
    #[serde(default)]
    pub edits: Option<Recipe>,
    // where it came from: a device's folder, an import
    #[serde(default)]
    pub from: Option<String>,
    // when this entry was last changed, on the device that changed it: of
    // two copies made at once on two devices, the later wins
    #[serde(default)]
    pub changed: i64,
    // its date read from the file itself (a video's movie header, a HEIC's
    // EXIF) by this version or later: an earlier one dated those by when
    // the file was copied, and a pass reads them again once (photos.md)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dated: bool,
    // what a later version keeps here
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub name: String,
    // entry ids
    #[serde(with = "hex32s")]
    pub items: Vec<[u8; 32]>,
    #[serde(default)]
    pub created: i64,
    // what a later version keeps here
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// What an album has besides its name and photos, in a file of its own: a
/// version that does not know these writes the album and leaves them be
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    #[serde(default)]
    pub about: String,
    /// the entry chosen as the cover, in hex
    #[serde(default)]
    pub cover: Option<String>,
    /// shown in the order the person put them, not by date
    #[serde(default)]
    pub by_hand: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub items: BTreeMap<String, Item>,
    #[serde(default)]
    pub albums: BTreeMap<String, Album>,
    #[serde(default)]
    pub details: BTreeMap<String, Details>,
    #[serde(default = "default_trash_days")]
    pub trash_days: u32,
}
fn default_trash_days() -> u32 { DEFAULT_TRASH_DAYS }
impl Default for Library {
    fn default() -> Self { Self { items: BTreeMap::new(), albums: BTreeMap::new(), details: BTreeMap::new(), trash_days: DEFAULT_TRASH_DAYS } }
}

/// Where a new upload's original goes.
#[derive(Debug, PartialEq, Eq)]
pub enum Keep {
    // bytes already kept here were read back and are identical: no new copy
    Same(String),
    // store a new copy here (nothing identical, a collision, or unsure)
    New(String),
}

/// Which photos a view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Timeline,
    /// Kept, and out of the timeline
    Archive,
    Favourites,
    Hidden,
    /// Hidden photos in Trash.
    HiddenTrash,
    Trash,
}

fn key(fp: &Fingerprint) -> String { hex::encode(fp) }

impl Library {
    pub fn get(&self, id: &[u8; 32]) -> Option<&Item> { self.items.get(&key(id)) }

    /// Where a new upload's bytes go. A stored original with the same
    /// fingerprint and size is reused only if `identical` read it back and
    /// found every byte the same; a fingerprint alone is never enough, and
    /// an error or a "no" stores a new copy under a key of its own.
    pub fn place(&self, fp: &Fingerprint, bytes: u64, identical: impl Fn(&str) -> Result<bool, String>) -> Keep {
        self.place_with(fp, bytes, identical, |_| false)
    }

    /// The same, where `taken(key)` says stored bytes or a freeing mark are
    /// already at that key in storage: a new copy never goes there.
    pub fn place_with(&self, fp: &Fingerprint, bytes: u64, identical: impl Fn(&str) -> Result<bool, String>,
        taken: impl Fn(&str) -> bool) -> Keep {
        let mut seen: Vec<&str> = self.items.values().filter(|i| i.fp == *fp && i.bytes == bytes).map(|i| i.content.as_str()).collect();
        seen.sort_unstable();
        seen.dedup();
        for content in seen {
            if identical(content) == Ok(true) { return Keep::Same(content.to_string()); }
        }
        Keep::New(self.fresh_content(fp, &taken))
    }

    // a content key no entry uses and nothing is stored at: the
    // fingerprint, else it with "-1", "-2"..
    fn fresh_content(&self, fp: &Fingerprint, taken: &dyn Fn(&str) -> bool) -> String {
        let used: std::collections::BTreeSet<&str> = self.items.values().map(|i| i.content.as_str()).collect();
        let base = key(fp);
        let free = |k: &str| !used.contains(k) && !taken(k);
        if free(&base) { return base; }
        (1u64..).map(|n| format!("{base}-{n}")).find(|k| free(k)).unwrap_or(base)
    }

    /// Put in an entry as stored, replacing this device's copy of it.
    pub fn take(&mut self, mut item: Item) {
        dates::settle(&mut item);
        self.items.insert(key(&item.id), item);
    }
    /// Drop this device's copy of an entry (it left storage).
    pub fn drop_entry(&mut self, id: &[u8; 32]) -> Option<Item> { self.items.remove(&key(id)) }

    /// Add an entry. It never changes, merges with or removes another, even
    /// one of the same photo: each keeps its own dates, albums and edits.
    pub fn add(&mut self, item: Item) -> Result<(), String> {
        if self.items.contains_key(&key(&item.id)) { return Err("an entry with that id is there already".into()); }
        if item.content.is_empty() { return Err("an entry needs its stored original".into()); }
        self.items.insert(key(&item.id), item);
        Ok(())
    }

    /// Other entries whose originals are identical bytes to this one's (they
    /// share stored bytes): to suggest, never to merge.
    pub fn identical_to(&self, id: &[u8; 32]) -> Vec<[u8; 32]> {
        let Some(me) = self.get(id) else { return Vec::new() };
        self.items.values().filter(|i| i.id != *id && i.content == me.content).map(|i| i.id).collect()
    }

    /// An entry whose original is stored under this key, one in Trash too. Not
    /// an edited copy: it may become a file of its own, without the rest.
    pub fn holding(&self, content: &str) -> Option<[u8; 32]> {
        self.items.values().find(|i| i.content == content && crate::copies::original_of(i).is_none()).map(|i| i.id)
    }

    fn with(&mut self, id: &[u8; 32], f: impl FnOnce(&mut Item)) -> Result<(), String> {
        f(self.items.get_mut(&key(id)).ok_or("no such photo")?);
        Ok(())
    }
    pub fn favourite(&mut self, id: &[u8; 32], on: bool) -> Result<(), String> { self.with(id, |i| i.favourite = on) }
    pub fn hide(&mut self, id: &[u8; 32], on: bool) -> Result<(), String> { self.with(id, |i| i.hidden = on) }
    pub fn caption(&mut self, id: &[u8; 32], text: Option<String>) -> Result<(), String> {
        if text.as_ref().is_some_and(|t| t.len() > 4096) { return Err("a caption that long".into()); }
        self.with(id, |i| i.caption = text)
    }
    pub fn edit(&mut self, id: &[u8; 32], recipe: Option<Recipe>) -> Result<(), String> {
        if let Some(r) = &recipe { r.check()?; }
        self.with(id, |i| i.edits = recipe.filter(|r| !r.is_empty()).map(Recipe::solid))
    }
    /// Its date, place, words and facts as in `from`, all else as it is.
    pub fn set_details(&mut self, id: &[u8; 32], from: &Item) -> Result<(), String> {
        self.with(id, |i| {
            (i.taken, i.offset_minutes, i.place, i.favourite) = (from.taken, from.offset_minutes, from.place.clone(), from.favourite);
            i.caption.clone_from(&from.caption);
            i.set_facts(&from.facts());
        })
    }
    pub fn trash(&mut self, id: &[u8; 32], now: i64) -> Result<(), String> { self.with(id, |i| { i.trashed.get_or_insert(now); }) }
    pub fn restore(&mut self, id: &[u8; 32]) -> Result<(), String> { self.with(id, |i| i.trashed = None) }
    /// Its date as the file itself says, read once: moved there when the one
    /// it has is more than a day later (a copy's), never otherwise.
    pub fn redate(&mut self, id: &[u8; 32], own: Option<(i64, Option<i16>)>) -> Result<bool, String> {
        let mut moved = false;
        self.with(id, |i| {
            i.dated = true;
            if let Some((taken, offset)) = own {
                let mut d = i.dates();
                d.file_only = false;
                // what the person said stays over it
                if let Some(file) = &mut d.own {
                    if file.taken > taken.saturating_add(86_400) { (file.taken, file.offset) = (taken, offset.unwrap_or(file.offset)); }
                }
                if d.own.is_none() && i.taken > taken.saturating_add(86_400) {
                    i.taken = taken;
                    if let Some(o) = offset { i.offset_minutes = o; }
                    moved = true;
                }
                let before = i.taken;
                i.set_dates(&d);
                moved |= i.taken != before;
            }
        })?;
        Ok(moved)
    }

    /// A raw entry as its own file says, once read (`raw::details`): a raw
    /// one (an earlier version may have called it something else), the
    /// size of its preview upright, its camera if none was known, and
    /// dated by `redate`'s rule. Whether it moved.
    pub fn raw_seen(&mut self, id: &[u8; 32], kind: &str, size: (u32, u32), camera: Option<String>, own: Option<(i64, Option<i16>)>) -> Result<bool, String> {
        self.with(id, |i| {
            i.media = 2;
            i.kind = kind.to_string();
            (i.width, i.height) = size;
            if i.camera.is_none() { i.camera = camera; }
        })?;
        self.redate(id, own)
    }

    /// Correct its date or its place (dates.rs).
    pub fn correct(&mut self, id: &[u8; 32], change: &dates::Change, now: i64) -> Result<(), String> {
        let mut done = Ok(());
        self.with(id, |i| done = dates::make(i, change, now))?;
        done
    }
    /// A correction undone: whether anything was put back.
    pub fn correct_undo(&mut self, id: &[u8; 32], was: &Dates, made: &Dates, now: i64) -> Result<bool, String> {
        let mut back = false;
        self.with(id, |i| back = dates::undo(i, was, made, now))?;
        Ok(back)
    }

    pub fn set_trash_days(&mut self, days: u32) -> Result<(), String> {
        if days == 0 || days > MOST_TRASH_DAYS { return Err(format!("keep Trash between 1 and {MOST_TRASH_DAYS} days")); }
        self.trash_days = days;
        Ok(())
    }

    /// The entries that leave Trash for good now: their time is up, or `all`
    /// (emptying it). Only entries in Trash ever leave; they leave every
    /// album. Their stored bytes are not touched here: see `unreferenced`.
    pub fn purge(&mut self, now: i64, all: bool) -> Vec<Item> {
        let keep = i64::from(self.trash_days) * DAY;
        let gone: Vec<String> = self.items.iter()
            .filter(|(_, i)| i.trashed.is_some_and(|t| all || now.saturating_sub(t) >= keep))
            .map(|(k, _)| k.clone()).collect();
        let out: Vec<Item> = gone.iter().filter_map(|k| self.items.remove(k)).collect();
        for a in self.albums.values_mut() { a.items.retain(|id| !out.iter().any(|i| i.id == *id)); }
        out
    }

    /// Of these stored originals, the ones no entry refers to, counted from
    /// the entries now (an entry in Trash still refers). Call it on the
    /// library as saved, just before freeing; free only what it returns.
    pub fn unreferenced(&self, contents: &[String]) -> Vec<String> {
        let used: std::collections::BTreeSet<&str> = self.items.values().flat_map(crate::copies::contents).collect();
        let mut out: Vec<String> = contents.iter().filter(|c| !c.is_empty() && !used.contains(c.as_str())).cloned().collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn album_new(&mut self, id: &str, name: &str, now: i64) -> Result<(), String> {
        if name.trim().is_empty() || name.len() > 256 { return Err("an album needs a name".into()); }
        if self.albums.contains_key(id) { return Err("that album is there already".into()); }
        self.albums.insert(id.into(), Album { name: name.trim().into(), items: Vec::new(), created: now, other: Default::default() });
        Ok(())
    }
    pub fn album_rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        if name.trim().is_empty() || name.len() > 256 { return Err("an album needs a name".into()); }
        self.albums.get_mut(id).ok_or("no such album")?.name = name.trim().into();
        Ok(())
    }
    /// The photos named come first, as they are named; any other keeps its
    /// place after them.
    pub fn album_order(&mut self, id: &str, entries: &[[u8; 32]]) -> Result<(), String> {
        let a = self.albums.get_mut(id).ok_or("no such album")?;
        let mut order: Vec<[u8; 32]> = Vec::with_capacity(a.items.len());
        for e in entries.iter().filter(|e| a.items.contains(e)) { if !order.contains(e) { order.push(*e); } }
        let rest: Vec<[u8; 32]> = a.items.iter().filter(|e| !order.contains(e)).copied().collect();
        order.extend(rest);
        a.items = order;
        Ok(())
    }
    pub fn album_add(&mut self, id: &str, entries: &[[u8; 32]]) -> Result<(), String> {
        for e in entries { if self.get(e).is_none() { return Err("no such photo".into()); } }
        let a = self.albums.get_mut(id).ok_or("no such album")?;
        for e in entries { if !a.items.contains(e) { a.items.push(*e); } }
        Ok(())
    }
    /// Taking a photo out of an album never deletes it (photos.md, Sharing).
    pub fn album_remove(&mut self, id: &str, entries: &[[u8; 32]]) -> Result<(), String> {
        self.albums.get_mut(id).ok_or("no such album")?.items.retain(|x| !entries.contains(x));
        Ok(())
    }

    fn shows(&self, i: &Item, view: View) -> bool {
        self.lead(i).is_none() && match view {
            View::Timeline => !i.hidden && i.trashed.is_none() && !i.archived(),
            View::Archive => !i.hidden && i.trashed.is_none() && i.archived(),
            View::Favourites => i.favourite && !i.hidden && i.trashed.is_none(),
            View::Hidden => i.hidden && i.trashed.is_none(),
            View::HiddenTrash => i.hidden && i.trashed.is_some(),
            View::Trash => i.trashed.is_some(),
        }
    }

    pub fn entries(&self, view: View) -> Vec<Entry> {
        self.items.values().filter(|i| self.shows(i, view)).map(entry).collect()
    }

    /// The timeline's summary and month shards (index.rs) for a view.
    pub fn index(&self, view: View) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) { index::build(&self.entries(view)) }
}

pub fn entry(i: &Item) -> Entry {
    let mut flags = 0;
    if i.favourite { flags |= index::FAVOURITE; }
    if i.screenshot { flags |= index::SCREENSHOT; }
    if i.place.is_some() { flags |= index::HAS_PLACE; }
    if i.edits.is_some() { flags |= index::EDITED; }
    if i.archived() { flags |= index::ARCHIVED; }
    let media = match i.media { 1 => Media::Video, 2 => Media::Raw, 3 => Media::Animated, 4 => Media::MotionPhoto, _ => Media::Photo };
    Entry { id: i.id, taken: i.taken, offset_minutes: i.offset_minutes, bytes: i.bytes, width: i.width, height: i.height, media, flags, sure: dates::date(i).sure, duration_ms: i.duration_ms }
}

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(fp: &[u8; 32], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&hex::encode(fp)) }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<[u8; 32], D::Error> {
        crate::fingerprint::parse(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a fingerprint"))
    }
}
mod hex32s {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(fps: &[[u8; 32]], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(fps.iter().map(hex::encode))
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Vec<[u8; 32]>, D::Error> {
        Vec::<String>::deserialize(d)?.iter()
            .map(|t| crate::fingerprint::parse(t).ok_or_else(|| serde::de::Error::custom("not a fingerprint"))).collect()
    }
}

#[cfg(test)]
pub(crate) fn item(i: u8, taken: i64) -> Item {
    Item { id: [i; 32], fp: [i; 32], content: hex::encode([i; 32]), taken, offset_minutes: 0, bytes: 10, width: 4, height: 3, media: 0, duration_ms: 0,
        name: format!("IMG_{i}.JPG"), kind: "jpeg".into(), camera: None, place: None, caption: None, screenshot: false,
        favourite: false, hidden: false, trashed: None, edits: None, from: None, changed: 0, dated: false, other: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap as Map;

    // a library and the stored originals beside it, as the app keeps them
    struct World { lib: Library, stored: Map<String, Vec<u8>> }
    impl World {
        fn new() -> Self { World { lib: Library::default(), stored: Map::new() } }
        // an upload, with a fingerprint given (a test can force a collision)
        fn upload(&mut self, id: u8, fp: Fingerprint, bytes: &[u8], taken: i64) -> Keep {
            let stored = &self.stored;
            let place = self.lib.place(&fp, bytes.len() as u64, |c| stored.get(c).map(|b| b == bytes).ok_or_else(|| "unreadable".to_string()));
            let content = match &place { Keep::Same(c) => c.clone(), Keep::New(c) => { self.stored.insert(c.clone(), bytes.to_vec()); c.clone() } };
            self.lib.add(Item { id: [id; 32], fp, content, bytes: bytes.len() as u64, ..item(id, taken) }).unwrap();
            place
        }
        fn original(&self, id: u8) -> Option<&Vec<u8>> { self.stored.get(&self.lib.get(&[id; 32])?.content) }
    }

    #[test]
    fn identical_bytes_share_storage_and_both_entries_stay_with_their_own_details() {
        let mut w = World::new();
        assert!(matches!(w.upload(1, [7; 32], b"same photo", 100), Keep::New(_)));
        assert!(matches!(w.upload(2, [7; 32], b"same photo", 900), Keep::Same(_)));
        assert_eq!(w.stored.len(), 1);
        assert_eq!(w.lib.items.len(), 2, "never merged");
        w.lib.caption(&[2; 32], Some("from Takeout".into())).unwrap();
        w.lib.album_new("a", "Beach", 0).unwrap();
        w.lib.album_add("a", &[[1; 32]]).unwrap();
        assert_eq!(w.lib.get(&[1; 32]).unwrap().caption, None);
        assert_eq!(w.lib.get(&[2; 32]).unwrap().taken, 900);
        assert_eq!(w.lib.identical_to(&[1; 32]), [[2; 32]]);
        assert!(w.lib.add(item(1, 5)).is_err(), "an entry is never replaced");
    }

    #[test]
    fn a_fingerprint_collision_with_different_bytes_keeps_both() {
        let mut w = World::new();
        w.upload(1, [7; 32], b"first photo", 1);
        // same fingerprint and size, different bytes
        assert!(matches!(w.upload(2, [7; 32], b"other photo", 2), Keep::New(_)));
        assert_eq!(w.original(1).unwrap(), b"first photo");
        assert_eq!(w.original(2).unwrap(), b"other photo");
        // a stored copy that cannot be read back is never trusted
        w.stored.clear();
        w.stored.insert(w.lib.get(&[1; 32]).unwrap().content.clone(), b"first photo".to_vec());
        let place = w.lib.place(&[7; 32], 11, |_| Err("disk away".into()));
        assert!(matches!(place, Keep::New(ref c) if c != &w.lib.get(&[1; 32]).unwrap().content));
    }

    #[test]
    fn deleting_one_of_two_duplicates_keeps_the_other_and_its_bytes() {
        let mut w = World::new();
        w.upload(1, [7; 32], b"same photo", 1);
        w.upload(2, [7; 32], b"same photo", 2);
        w.lib.trash(&[1; 32], 0).unwrap();
        let gone = w.lib.purge(0, true);
        assert_eq!(gone.len(), 1);
        let contents: Vec<String> = gone.iter().map(|i| i.content.clone()).collect();
        assert!(w.lib.unreferenced(&contents).is_empty(), "the other still refers to the bytes");
        assert_eq!(w.original(2).unwrap(), b"same photo");
        // in Trash still counts as referring
        w.lib.trash(&[2; 32], 0).unwrap();
        assert!(w.lib.unreferenced(&contents).is_empty());
    }

    #[test]
    fn a_crash_anywhere_in_freeing_keeps_every_original_still_referred_to() {
        let mut w = World::new();
        for i in 1..=4u8 { w.upload(i, [i; 32], &[i; 5], i64::from(i)); }
        w.upload(5, [1; 32], &[1; 5], 9);
        w.lib.trash(&[1; 32], 0).unwrap();
        w.lib.trash(&[3; 32], 0).unwrap();
        let saved = w.lib.clone();
        let gone = w.lib.purge(0, true);
        let contents: Vec<String> = gone.iter().map(|i| i.content.clone()).collect();
        // crash before the purged library is saved: the old one, every original there
        for i in saved.items.values() { assert!(w.stored.contains_key(&i.content)); }
        // saved, then freeing stops after any number of deletes
        let free = w.lib.unreferenced(&contents);
        assert_eq!(free.len(), 1, "photo 1's bytes are still photo 5's");
        for stop in 0..=free.len() {
            let mut stored = w.stored.clone();
            for c in &free[..stop] { stored.remove(c); }
            for i in w.lib.items.values() { assert!(stored.contains_key(&i.content), "entry lost its original"); }
        }
    }

    #[test]
    fn views_and_trash_with_its_own_retention() {
        let mut l = Library::default();
        for i in 1..=4 { l.add(item(i, i64::from(i))).unwrap(); }
        l.favourite(&[1; 32], true).unwrap();
        l.hide(&[2; 32], true).unwrap();
        l.trash(&[3; 32], 1000).unwrap();
        let ids = |v| l.entries(v).iter().map(|e| e.id[0]).collect::<Vec<_>>();
        assert_eq!(ids(View::Timeline), [1, 4]);
        assert_eq!(ids(View::Favourites), [1]);
        assert_eq!(ids(View::Hidden), [2]);
        assert_eq!(ids(View::Trash), [3]);
        l.album_new("a", "Beach", 0).unwrap();
        l.album_add("a", &[[3; 32], [4; 32]]).unwrap();
        l.album_remove("a", &[[4; 32]]).unwrap();
        assert!(l.get(&[4; 32]).is_some(), "out of an album is not deleted");
        assert!(l.set_trash_days(0).is_err());
        l.set_trash_days(7).unwrap();
        assert!(l.purge(1000 + 6 * DAY, false).is_empty());
        assert_eq!(l.purge(1000 + 7 * DAY, false).iter().map(|i| i.id).collect::<Vec<_>>(), [[3; 32]]);
        assert!(l.albums["a"].items.is_empty());
        l.trash(&[4; 32], 5).unwrap();
        l.restore(&[4; 32]).unwrap();
        l.trash(&[1; 32], 5).unwrap();
        assert_eq!(l.purge(6, true).len(), 1, "emptying Trash takes it at once");
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Library>(&json).unwrap(), l);
    }
}
