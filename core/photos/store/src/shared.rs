//! Shared albums (photos.md, Sharing). An album shared with members is a
//! Photos namespace in its owner's access record (shared-content.md): its
//! key reaches only those granted it, and boxes never learn who reads or
//! writes it. What is shared is copied in, encrypted under the album's key:
//! each account's own library stays under its own keys, so removing a photo
//! from a shared album never touches anyone's library.
//!
//! In the namespace:
//!   album.json              the album's name
//!   e/<entry>/item.json     what the album shows of a photo (Shared)
//!   e/<entry>/g, g2, h, s   its grid tiles, half and screen pictures (JPEG)
//!   e/<entry>/o             its original as kept (kept.rs), rebuilt byte for byte
use crate::library::{Blobs, Photos};
use commonty_photos_core::pack::Size;
use serde::{Deserialize, Serialize};

/// The namespace, as shared-content opens it for this device.
pub trait Space {
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn remove(&mut self, name: &str) -> Result<(), String>;
    fn names(&self) -> Vec<String>;
}

pub const SIZES: [Size; 4] = [Size::Grid, Size::Grid2x, Size::Half, Size::Screen];
const ALBUM: &str = "album.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Album {
    pub name: String,
}

/// A photo as a shared album shows it: no library id, nothing from the
/// sharer's library but what the album needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    pub entry: String,
    pub taken: i64,
    pub offset_minutes: i16,
    pub width: u32,
    pub height: u32,
    pub media: u8,
    pub duration_ms: u32,
    pub name: String,
    pub kind: String,
    pub place: Option<(f64, f64)>,
    pub caption: Option<String>,
    /// the account that added it (hex): only it, or the album's owner, takes it out
    pub by: String,
    pub added: i64,
}

fn entry_ok(e: &str) -> bool { e.len() == 32 && e.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }
fn item_name(e: &str) -> String { format!("e/{e}/item.json") }

pub fn album(space: &dyn Space) -> Result<Album, String> {
    serde_json::from_slice(&space.get(ALBUM)?).map_err(|e| e.to_string())
}

pub fn name_album(space: &mut dyn Space, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 { return Err("an album's name is 1 to 200 characters".into()); }
    space.put(ALBUM, &serde_json::to_vec(&Album { name: name.into() }).map_err(|e| e.to_string())?)
}

/// Copies these photos of this library into the album: their pictures and
/// originals, under new entry ids. Hidden photos are never shared.
pub fn add(space: &mut dyn Space, lib: &Photos, b: &dyn Blobs, ids: &[[u8; 32]], by: &str, now: i64) -> Result<Vec<String>, String> {
    let mut added = Vec::new();
    for id in ids {
        let item = lib.library().get(id).filter(|i| !i.hidden && i.trashed.is_none()).ok_or("no such photo")?;
        let entry = hex::encode(getrandom16()?);
        for size in SIZES {
            space.put(&format!("e/{entry}/{}", size.name()), &lib.image(b, size, id, false)?)?;
        }
        space.put(&format!("e/{entry}/o"), &lib.kept(b, id)?)?;
        let shared = Shared {
            entry: entry.clone(), taken: item.taken, offset_minutes: item.offset_minutes, width: item.width, height: item.height,
            media: item.media, duration_ms: item.duration_ms, name: item.name.clone(), kind: item.kind.clone(),
            place: item.place.as_ref().map(|p| (p.lat, p.lon)), caption: item.caption.clone(), by: by.into(), added: now,
        };
        // the item last: an entry shows only once all of it is there
        space.put(&item_name(&entry), &serde_json::to_vec(&shared).map_err(|e| e.to_string())?)?;
        added.push(entry);
    }
    Ok(added)
}

fn getrandom16() -> Result<[u8; 16], String> {
    commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())
}

/// The album's photos, newest first.
pub fn entries(space: &dyn Space) -> Vec<Shared> {
    let mut out: Vec<Shared> = space.names().iter()
        .filter_map(|n| n.strip_prefix("e/").and_then(|r| r.strip_suffix("/item.json")).filter(|e| entry_ok(e)).map(str::to_owned))
        .filter_map(|e| serde_json::from_slice::<Shared>(&space.get(&item_name(&e)).ok()?).ok().filter(|s| s.entry == e))
        .collect();
    out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.entry.cmp(&b.entry)));
    out
}

/// One of an entry's pictures.
pub fn picture(space: &dyn Space, entry: &str, size: Size) -> Result<Vec<u8>, String> {
    if !entry_ok(entry) { return Err("no such photo".into()); }
    space.get(&format!("e/{entry}/{}", size.name()))
}

/// An entry's original, rebuilt byte for byte.
pub fn original(space: &dyn Space, entry: &str) -> Result<Vec<u8>, String> {
    if !entry_ok(entry) { return Err("no such photo".into()); }
    commonty_photos_core::kept::restore(&space.get(&format!("e/{entry}/o"))?, &crate::library::CODECS)
}

/// Takes an entry out of the album: whoever added it, or the album's owner
/// (`owner`). Nobody's library changes.
pub fn remove(space: &mut dyn Space, entry: &str, me: &str, owner: bool) -> Result<(), String> {
    if !entry_ok(entry) { return Err("no such photo".into()); }
    let s: Shared = serde_json::from_slice(&space.get(&item_name(entry))?).map_err(|e| e.to_string())?;
    if s.by != me && !owner { return Err("only who added a photo, or the album's owner, takes it out".into()); }
    space.remove(&item_name(entry))?;
    for size in SIZES { let _ = space.remove(&format!("e/{entry}/{}", size.name())); }
    space.remove(&format!("e/{entry}/o"))
}

#[cfg(test)]
mod tests;
