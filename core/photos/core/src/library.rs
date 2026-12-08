//! A library's state (photos.md): its photos by fingerprint, what the
//! member said of each (favourite, hidden, caption, albums, edits), Trash
//! with the retention the member sets, and the timeline built from it.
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
    #[serde(with = "hex32")]
    pub fp: Fingerprint,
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
    #[serde(default)]
    pub edits: Option<Recipe>,
    // where it came from: a device's folder, an import
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub name: String,
    #[serde(with = "hex32s")]
    pub items: Vec<Fingerprint>,
    #[serde(default)]
    pub created: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub items: BTreeMap<String, Item>,
    #[serde(default)]
    pub albums: BTreeMap<String, Album>,
    #[serde(default = "default_trash_days")]
    pub trash_days: u32,
}
fn default_trash_days() -> u32 { DEFAULT_TRASH_DAYS }
impl Default for Library {
    fn default() -> Self { Self { items: BTreeMap::new(), albums: BTreeMap::new(), trash_days: DEFAULT_TRASH_DAYS } }
}

/// What adding a photo did.
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    New,
    // the same photo was there: kept once; details it lacked filled in
    Already,
}

/// Which photos a view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Timeline,
    Favourites,
    Hidden,
    Trash,
}

fn key(fp: &Fingerprint) -> String { hex::encode(fp) }

impl Library {
    pub fn get(&self, fp: &Fingerprint) -> Option<&Item> { self.items.get(&key(fp)) }

    /// Add a photo; one already here is kept once (by its fingerprint), and
    /// gets the place, caption or camera it lacked, never loses its own.
    pub fn add(&mut self, item: Item) -> Added {
        match self.items.get_mut(&key(&item.fp)) {
            Some(old) => {
                if old.place.is_none() { old.place = item.place; }
                if old.caption.is_none() { old.caption = item.caption; }
                if old.camera.is_none() { old.camera = item.camera; }
                Added::Already
            }
            None => {
                self.items.insert(key(&item.fp), item);
                Added::New
            }
        }
    }

    fn with(&mut self, fp: &Fingerprint, f: impl FnOnce(&mut Item)) -> Result<(), String> {
        f(self.items.get_mut(&key(fp)).ok_or("no such photo")?);
        Ok(())
    }
    pub fn favourite(&mut self, fp: &Fingerprint, on: bool) -> Result<(), String> { self.with(fp, |i| i.favourite = on) }
    pub fn hide(&mut self, fp: &Fingerprint, on: bool) -> Result<(), String> { self.with(fp, |i| i.hidden = on) }
    pub fn caption(&mut self, fp: &Fingerprint, text: Option<String>) -> Result<(), String> {
        if text.as_ref().is_some_and(|t| t.len() > 4096) { return Err("a caption that long".into()); }
        self.with(fp, |i| i.caption = text)
    }
    pub fn edit(&mut self, fp: &Fingerprint, recipe: Option<Recipe>) -> Result<(), String> {
        if let Some(r) = &recipe { r.check()?; }
        self.with(fp, |i| i.edits = recipe.filter(|r| !r.is_empty()))
    }
    pub fn trash(&mut self, fp: &Fingerprint, now: i64) -> Result<(), String> { self.with(fp, |i| { i.trashed.get_or_insert(now); }) }
    pub fn restore(&mut self, fp: &Fingerprint) -> Result<(), String> { self.with(fp, |i| i.trashed = None) }

    pub fn set_trash_days(&mut self, days: u32) -> Result<(), String> {
        if days == 0 || days > MOST_TRASH_DAYS { return Err(format!("keep Trash between 1 and {MOST_TRASH_DAYS} days")); }
        self.trash_days = days;
        Ok(())
    }

    /// What leaves Trash for good now: its time is up, or `all` (emptying it).
    /// They leave the library and every album; the caller deletes their files.
    pub fn purge(&mut self, now: i64, all: bool) -> Vec<Fingerprint> {
        let keep = i64::from(self.trash_days) * DAY;
        let gone: Vec<String> = self.items.iter()
            .filter(|(_, i)| i.trashed.is_some_and(|t| all || now.saturating_sub(t) >= keep))
            .map(|(k, _)| k.clone()).collect();
        let mut out = Vec::new();
        for k in gone {
            if let Some(i) = self.items.remove(&k) { out.push(i.fp); }
        }
        for a in self.albums.values_mut() { a.items.retain(|fp| !out.contains(fp)); }
        out
    }

    pub fn album_new(&mut self, id: &str, name: &str, now: i64) -> Result<(), String> {
        if name.trim().is_empty() || name.len() > 256 { return Err("an album needs a name".into()); }
        if self.albums.contains_key(id) { return Err("that album is there already".into()); }
        self.albums.insert(id.into(), Album { name: name.trim().into(), items: Vec::new(), created: now });
        Ok(())
    }
    pub fn album_add(&mut self, id: &str, fps: &[Fingerprint]) -> Result<(), String> {
        for fp in fps { if self.get(fp).is_none() { return Err("no such photo".into()); } }
        let a = self.albums.get_mut(id).ok_or("no such album")?;
        for fp in fps { if !a.items.contains(fp) { a.items.push(*fp); } }
        Ok(())
    }
    /// Taking a photo out of an album never deletes it (photos.md, Sharing).
    pub fn album_remove(&mut self, id: &str, fps: &[Fingerprint]) -> Result<(), String> {
        self.albums.get_mut(id).ok_or("no such album")?.items.retain(|x| !fps.contains(x));
        Ok(())
    }

    fn shows(&self, i: &Item, view: View) -> bool {
        match view {
            View::Timeline => !i.hidden && i.trashed.is_none(),
            View::Favourites => i.favourite && !i.hidden && i.trashed.is_none(),
            View::Hidden => i.hidden && i.trashed.is_none(),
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
    let media = match i.media { 1 => Media::Video, 2 => Media::Raw, 3 => Media::Animated, 4 => Media::MotionPhoto, _ => Media::Photo };
    Entry { fp: i.fp, taken: i.taken, offset_minutes: i.offset_minutes, bytes: i.bytes, width: i.width, height: i.height, media, flags, duration_ms: i.duration_ms }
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
    Item { fp: [i; 32], taken, offset_minutes: 0, bytes: 10, width: 4, height: 3, media: 0, duration_ms: 0,
        name: format!("IMG_{i}.JPG"), kind: "jpeg".into(), camera: None, place: None, caption: None, screenshot: false,
        favourite: false, hidden: false, trashed: None, edits: None, from: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_photo_twice_is_kept_once_and_gains_what_it_lacked() {
        let mut l = Library::default();
        assert_eq!(l.add(item(1, 100)), Added::New);
        let mut again = item(1, 999);
        again.place = Some(Place { lat: 42.36, lon: -71.06 });
        again.caption = Some("from Takeout".into());
        assert_eq!(l.add(again), Added::Already);
        let i = l.get(&[1; 32]).unwrap();
        assert_eq!(i.taken, 100);
        assert_eq!(i.caption.as_deref(), Some("from Takeout"));
        assert!(i.place.is_some());
        assert_eq!(l.items.len(), 1);
    }

    #[test]
    fn views_and_trash_with_its_own_retention() {
        let mut l = Library::default();
        for i in 1..=4 { l.add(item(i, i64::from(i))); }
        l.favourite(&[1; 32], true).unwrap();
        l.hide(&[2; 32], true).unwrap();
        l.trash(&[3; 32], 1000).unwrap();
        let fps = |v| l.entries(v).iter().map(|e| e.fp[0]).collect::<Vec<_>>();
        assert_eq!(fps(View::Timeline), [1, 4]);
        assert_eq!(fps(View::Favourites), [1]);
        assert_eq!(fps(View::Hidden), [2]);
        assert_eq!(fps(View::Trash), [3]);
        l.album_new("a", "Beach", 0).unwrap();
        l.album_add("a", &[[3; 32], [4; 32]]).unwrap();
        l.album_remove("a", &[[4; 32]]).unwrap();
        assert!(l.get(&[4; 32]).is_some(), "out of an album is not deleted");
        assert!(l.set_trash_days(0).is_err());
        l.set_trash_days(7).unwrap();
        assert!(l.purge(1000 + 6 * DAY, false).is_empty());
        assert_eq!(l.purge(1000 + 7 * DAY, false), [[3; 32]]);
        assert!(l.albums["a"].items.is_empty());
        l.trash(&[4; 32], 5).unwrap();
        l.restore(&[4; 32]).unwrap();
        l.trash(&[1; 32], 5).unwrap();
        assert_eq!(l.purge(6, true), [[1; 32]], "emptying Trash takes it at once");
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Library>(&json).unwrap(), l);
    }
}
