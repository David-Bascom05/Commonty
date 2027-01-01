//! A RAW, and what a phone made its picture from, shown with the photo of
//! their shot (photos.md, Photo types), and the film in a motion photo.
use crate::photos::{library_of, Store};
use commonty_app_device::device::Device;
use commonty_photos_core::{facts::As, library::{Item, Library}, mp4::Faststart, pixel, kept::Codec};
use serde_json::{json, Value};

/// Each put with its photo, once files were added and after an unlock. Nothing
/// is read but the library itself; one that fails waits for the next time.
pub(crate) fn together(device: &Device) {
    let Ok(p) = library_of(device) else { return };
    let found = pixel::shots(p.read().library());
    let b = Store(device);
    for (id, with) in found {
        let done = p.write().change(&b, &id, commonty_app_device::device::now() as i64, |l| {
            // as it is now, and not when it was found
            if !pixel::shots_of(l, &id).contains(&(id, with)) { return Ok(()); }
            let f = l.get(&id).ok_or("no such photo")?.facts();
            l.set_facts(&id, &commonty_photos_core::facts::Facts { with: Some(with), ..f })
        });
        if let Err(e) = done { eprintln!("photos: files of one shot not put together: {e}"); return; }
    }
}

/// The other files of a photo's shot, for its details and the way to them:
/// the next one first, and round to those before. As the grid's entries are.
pub(crate) fn others(lib: &Library, i: &Item) -> Value {
    let of = |x: &Item| x.facts().with.filter(|w| w.part == As::Shot);
    let lead = of(i).and_then(|w| lib.get(&w.of)).unwrap_or(i);
    let parts = lib.parts(&lead.id);
    let mut all: Vec<&Item> = std::iter::once(lead).chain(parts.iter().filter_map(|p| lib.get(p)).filter(|p| of(p).is_some())).collect();
    if let Some(at) = all.iter().position(|x| x.id == i.id) { all.rotate_left(at); all.remove(0); }
    json!(all.iter().map(|p| json!({ "id": hex::encode(p.id), "name": p.name, "media": p.media, "w": p.width, "h": p.height, "taken": p.taken,
        "flags": u8::from(p.favourite), "edit": crate::photos::shown_as(p) })).collect::<Vec<_>>())
}

/// A motion photo's film as a window plays it: its index first
pub(crate) fn film(original: &[u8]) -> Result<Vec<u8>, String> {
    let f = pixel::film(original).ok_or("no film in it")?;
    // (what it is kept as begins with where the index was, 8 bytes)
    Ok(Faststart.shrink(f).map_or_else(|| f.to_vec(), |mut kept| { kept.drain(..8); kept }))
}
