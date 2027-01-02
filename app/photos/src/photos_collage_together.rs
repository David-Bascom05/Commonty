//! Collages made together in a shared album (photos.md, Collages: the spec;
//! the store's album_collages.rs). The window works on one as on a collage of
//! the library, with the album named beside each request (`together`): its
//! photos are then the album's, read as the album reads them.
use crate::photos::library_of;
use crate::photos_albums::PhotosAlbumsExt;
use crate::photos_collage::sticker as own_sticker;
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::OfSitting;
use commonty_photos_collage::Collage;
use commonty_photos_pieces::What;
use commonty_photos_store::{album_collages as store, library::collages};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

// who was first is asked again this often, one who saved at the same moment
const AGAIN: u32 = 6;

/// A photo of the album, as much as a collage needs to know.
#[derive(Clone, Copy)]
pub struct Its { pub w: u32, pub h: u32, pub taken: i64, pub video: bool }

/// The album a collage is in, with the photos it has.
pub struct In { pub album: String, pub photos: HashMap<String, Its> }

impl In {
    /// As this device last read it; read now where it has not been.
    pub fn new(d: &Device, album: &str) -> Result<In, String> {
        let mut v = d.photos_shared(&json!({ "do": "sharedOpen", "album": album }))?;
        if v.is_null() { v = d.photos_shared(&json!({ "do": "sharedSync", "album": album }))?; }
        let n = |e: &Value, k: &str| e[k].as_u64().unwrap_or(0) as u32;
        let photos = v["entries"].as_array().into_iter().flatten().filter_map(|e| Some((e["id"].as_str()?.to_string(),
            Its { w: n(e, "width"), h: n(e, "height"), taken: e["taken"].as_i64().unwrap_or(0), video: e["media"] == 1 }))).collect();
        Ok(In { album: v["album"].as_str().ok_or("no such album")?.into(), photos })
    }
    /// Its screen picture, or the original where more is asked for.
    pub fn picture(&self, d: &Device, photo: &str, large: bool) -> Result<Vec<u8>, String> {
        if !self.photos.contains_key(photo) { return Err("no such photo".into()); }
        d.photo_shared_bytes(&format!("{}/{}/{photo}", self.album, if large { "o" } else { "s" }))
    }
    /// A sticker somebody put there: this person's own, one read before, or the album's.
    pub fn sticker(&self, d: &Device, of: &str) -> Option<Vec<u8>> {
        if let Some(b) = own_sticker(d, of) { return Some(b.to_vec()); }
        let hash = of.strip_prefix("pic:")?;
        let local = format!("photos/sa/c/{}/{hash}", self.album);
        let right = |b: &Vec<u8>| blake3::hash(b).to_hex().as_str() == hash;
        if let Some(b) = library_of(d).ok()?.read().recent_get(&local).filter(right) { return Some(b); }
        let b = d.shared_space(&self.album, false, &mut |s| Ok(store::sticker(s, of))).ok()??;
        d.shared_tile_keep_named(&local, &b);
        Some(b)
    }
}

// this device's hand in one: another device of the same person's is another
#[derive(Default)]
struct Hand(String);
impl OfSitting for Hand { const APP: &'static str = "photos"; }
fn hand(d: &Device) -> Result<String, String> {
    let new = collages::new_id()?;
    d.this_sitting().and_then(|s| s.memory(|h: &mut Hand| { if h.0.is_empty() { h.0 = new; } h.0.clone() })).ok_or_else(|| "locked".into())
}

fn kept(album: &str) -> String { format!("c/{album}") }

/// The album's collages: as last read, or `now` from the album.
pub fn list(d: &Device, album: &str, fresh: bool) -> Result<Value, String> {
    if !fresh { return Ok(d.shared_cache_get(&kept(album)).unwrap_or(Value::Null)); }
    let all = d.shared_space(album, false, &mut |s| Ok(store::all(s, now() as i64)))?;
    let v = json!(all.iter().map(|(id, c)| json!({ "id": id, "title": c.title, "photos": c.photos().len(), "w": c.size.w, "h": c.size.h, "collage": c })).collect::<Vec<_>>());
    if let Err(e) = d.shared_cache_put(&kept(album), &v) { eprintln!("photos: an album's collages not kept: {e}"); }
    Ok(v)
}

pub fn read(d: &Device, album: &str, id: &str) -> Result<Collage, String> { d.shared_space(album, false, &mut |s| store::read(s, id, now() as i64)) }

/// What the person made of `was`; the collage as everyone has it then.
pub fn save(d: &Device, album: &str, id: &str, was: Option<&Collage>, mut to: Collage) -> Result<Collage, String> {
    // the person's own stickers go along, each under its picture's name
    let mut pictures = BTreeMap::new();
    for p in to.pages.iter_mut().flat_map(|p| &mut p.pieces) {
        let What::Sticker(s) = &mut p.what else { continue };
        if !s.of.starts_with("own:") && !s.of.starts_with("pic:") { continue; }
        // (one that is not here is somebody's who put it in the album)
        let Some(b) = own_sticker(d, &s.of) else { continue };
        s.of = format!("pic:{}", blake3::hash(&b).to_hex());
        pictures.insert(s.of.clone(), b.to_vec());
    }
    let hand = hand(d)?;
    let mut n = 0;
    loop {
        n += 1;
        match d.shared_space(album, true, &mut |s| store::save(s, id, was, &to, &hand, &pictures, now() as i64)) {
            Err(e) if n < AGAIN && first(&e) => std::thread::sleep(std::time::Duration::from_millis(50 * u64::from(n))),
            r => return r,
        }
    }
}
// another save came first: the space is read again, and this one put to it
fn first(e: &str) -> bool { e.contains("ContentStale") }

pub fn remove(d: &Device, album: &str, id: &str) -> Result<(), String> {
    d.shared_space(album, true, &mut |s| store::remove(s, id, now() as i64))?;
    if let Some(Value::Array(mut all)) = d.shared_cache_get(&kept(album)) {
        all.retain(|c| c["id"] != id);
        let _ = d.shared_cache_put(&kept(album), &json!(all));
    }
    Ok(())
}
