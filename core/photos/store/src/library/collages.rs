//! Collages as they are kept (photos.md, Collages: the spec). A collage is a
//! small record of its own. What is seen of it in the timeline, put in albums
//! and shared is its picture: a photo like any other, whose entry says which
//! collage it is of. So whoever is given a collage has the picture, and
//! nothing of the photos in it.
//!
//!   photos/collages/d/<id>      the collage
//!   photos/collages/p/<hash>    the picture kept of a photo that is gone for good
//!   photos/collages/h/<hash>    the same of one that was Hidden
use super::*;
use commonty_photos_collage::{join, Collage};

mod leaving;
pub use leaving::Collages;

/// Where a collage's record is (the app saves it through core's saves)
pub const DOCS: &str = "photos/collages/d/";
const PICTURES: [&str; 2] = ["photos/collages/p/", "photos/collages/h/"];
// in the entry of its picture
const KEY: &str = "collage";

fn doc(id: &str) -> Result<String, String> { if an_id(id) { Ok(format!("{DOCS}{id}")) } else { Err("no such collage".into()) } }
fn an_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

/// A name for a new one.
pub fn new_id() -> Result<String, String> { commonty_storage::crypto::random_bytes::<16>().map(hex::encode).map_err(|e| e.to_string()) }

/// The collage this entry is the picture of.
pub fn of(i: &Item) -> Option<&str> { i.other.get(KEY)?.as_str().filter(|id| an_id(id)) }

/// Every collage there is, with the stamp of its record.
pub fn all(b: &dyn Blobs) -> Result<Vec<(String, String)>, String> {
    Ok(b.list(DOCS)?.into_iter().filter_map(|(n, s)| Some((n.strip_prefix(DOCS).filter(|i| an_id(i))?.to_string(), s))).collect())
}

pub fn read(b: &dyn Blobs, id: &str) -> Result<Collage, String> {
    let c: Collage = serde_json::from_slice(&b.get(&doc(id)?)?).map_err(|_| "this collage does not read")?;
    c.check()?;
    Ok(c)
}

/// Kept as `mine`, made from `was` (none for a new one). What another device
/// or person did to it meanwhile is joined in, and comes back.
pub fn save(b: &dyn Blobs, id: &str, was: Option<&Collage>, mine: &Collage) -> Result<Collage, String> {
    mine.check()?;
    let json = |c: &Collage| serde_json::to_vec(c).map_err(|e| e.to_string());
    let (was, mine) = (was.map(json).transpose()?, json(mine)?);
    let wrote = b.update(&doc(id)?, join, &mut |now| match now {
        Some(now) => join(was.as_deref(), now, &mine).map(Some).ok_or_else(|| "this collage does not read, so it is left as it is".into()),
        None => Ok(Some(mine.clone())),
    })?;
    serde_json::from_slice(&wrote.unwrap_or(mine)).map_err(|e| e.to_string())
}

/// The record alone: one that never had a picture, or whose picture is gone.
pub fn remove(b: &dyn Blobs, id: &str) -> Result<(), String> { b.delete(&doc(id)?) }

/// The picture kept of a photo that is gone (`Tile::kept`).
pub fn picture(b: &dyn Blobs, kept: &str) -> Result<Vec<u8>, String> {
    if fingerprint::parse(kept).is_none() { return Err("no such picture".into()); }
    b.get(&format!("{}{kept}", PICTURES[0])).or_else(|_| b.get(&format!("{}{kept}", PICTURES[1])))
}

/// A collage's picture, made and sent (`store`), to be shown by `show_collage`.
pub struct Picture { pub id: String, pub ready: Ready, pub hidden: bool, pub made: i64 }

impl Photos {
    /// The entry of its picture, in Trash too: the latest, where two devices
    /// each made one.
    pub fn collage_entry(&self, id: &str) -> Option<&Item> {
        self.lib.items.values().filter(|i| of(i) == Some(id)).max_by_key(|i| (i.trashed.is_none(), i.changed, i.id))
    }

    /// Whether any photo in it is Hidden, or was when it left.
    pub fn collage_hidden(&self, b: &dyn Blobs, c: &Collage) -> Result<bool, String> {
        let hidden: BTreeSet<String> = b.list(PICTURES[1])?.into_iter().map(|(n, _)| n[PICTURES[1].len()..].to_string()).collect();
        Ok(c.pages.iter().flat_map(|p| &p.tiles).any(|t| t.kept.as_ref().is_some_and(|k| hidden.contains(k)) || fingerprint::parse(&t.photo).and_then(|i| self.lib.get(&i)).is_some_and(|i| i.hidden)))
    }

    /// Collages in the library that have a photo now Hidden are Hidden too.
    /// How many it hid.
    pub fn hide_collages(&mut self, b: &dyn Blobs, now: i64) -> Result<usize, String> {
        let shown: Vec<([u8; 32], String)> = self.lib.items.values().filter(|i| !i.hidden).filter_map(|i| Some((i.id, of(i)?.to_string()))).collect();
        let mut n = 0;
        for (entry, id) in shown {
            // one that cannot be read may have one: not shown until it is known
            let hide = match read(b, &id) { Ok(c) => self.collage_hidden(b, &c)?, Err(_) => b.list(&doc(&id)?)?.iter().any(|(n, _)| n.ends_with(&id)) };
            if hide { self.change(b, &entry, now, |l| l.hide(&entry, true))?; n += 1; }
        }
        Ok(n)
    }

    /// Its picture is in the library in place of the last one: with the same
    /// date, caption, heart and albums. The last one goes at once and not to
    /// Trash: it was made from the collage, which is there.
    pub fn show_collage(&mut self, b: &dyn Blobs, p: Picture, now: i64) -> Result<[u8; 32], String> {
        let old: Vec<[u8; 32]> = self.lib.items.values().filter(|i| of(i) == Some(&p.id)).map(|i| i.id).collect();
        let mut ready = p.ready;
        let i = &mut ready.item;
        i.other.insert(KEY.into(), p.id.clone().into());
        (i.taken, i.hidden) = (p.made, p.hidden);
        if let Some(l) = self.collage_entry(&p.id) {
            (i.taken, i.offset_minutes, i.favourite, i.hidden) = (l.taken, l.offset_minutes, l.favourite, p.hidden || l.hidden);
            (i.caption, i.place) = (l.caption.clone(), l.place.clone());
            i.set_dates(&l.dates());
        }
        let id = match self.commit(b, vec![ready], now)?.pop() {
            Some(Added::Entry { id, .. }) => id,
            Some(Added::Failed(e)) => return Err(e),
            None => return Err("the collage's picture was not kept".into()),
        };
        // in each album where the last one was, and its cover, before that goes
        let in_albums: Vec<String> = self.lib.albums.iter().filter(|(_, a)| a.items.iter().any(|i| old.contains(i))).map(|(k, _)| k.clone()).collect();
        for a in in_albums {
            self.album(b, &a, |l| {
                let Some(a) = l.albums.get_mut(&a) else { return Ok(()) };
                if let Some(at) = a.items.iter().position(|x| old.contains(x)) { a.items[at] = id; }
                a.items.retain(|x| !old.contains(x));
                Ok(())
            })?;
        }
        let was = |c: &String| fingerprint::parse(c).is_some_and(|c| old.contains(&c));
        let covered: Vec<String> = self.lib.details.iter().filter(|(_, d)| d.cover.as_ref().is_some_and(was)).map(|(k, _)| k.clone()).collect();
        for a in covered { self.album_details(b, &a, |d| d.cover = Some(hex::encode(id)))?; }
        self.facts.replaced(&old, now)?;
        self.without(&old);
        // what cannot go now goes with the next `tidy`
        for n in old.iter().flat_map(|i| [screen_name(i), half_name(i)]) { let _ = b.delete(&n); self.let_go(&n); }
        if let Err(e) = self.untiled(b, &old.into_iter().collect()) { eprintln!("photos: tiles of a collage's last picture left for later: {e}"); }
        self.save()?;
        Ok(id)
    }

    // the packs its last picture's tiles are in
    pub(crate) fn collage_packs(&self, id: &str) -> Vec<String> {
        let old = self.lib.items.values().filter(|i| of(i) == Some(id)).map(|i| i.id).collect();
        [Size::Grid, Size::Grid2x].into_iter().flat_map(|s| self.packs_with(s, &old)).collect()
    }
}

impl Picture {
    // the month its tile goes in
    pub(crate) fn month(&self, p: &Photos) -> u32 { p.collage_entry(&self.id).map_or_else(|| month_of(&Item { taken: self.made, ..self.ready.item.clone() }), month_of) }
}
