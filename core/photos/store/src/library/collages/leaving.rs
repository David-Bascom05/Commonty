//! What collages need of photos (parts.rs). One that has a photo keeps its
//! picture of it before that photo leaves Trash for good. What of a collage
//! cannot be read is needed, and nothing leaves; a Hidden photo leaves no
//! picture in a collage that is not; the picture is drawn with the photo's
//! edit, never the bare one.
use super::*;
use crate::parts::{Needs, Part, Stays};
use commonty_photos_collage::Tile;

type Id = [u8; 32];

/// The part that answers for them (parts.rs)
pub struct Collages;
impl Part for Collages {
    fn stays(&self, b: &dyn Blobs, lib: &Library, leaving: &[Id]) -> Result<Stays, String> {
        let leaving: BTreeMap<Id, &Item> = leaving.iter().filter_map(|i| Some((*i, lib.get(i)?))).collect();
        // what was cut out of a Hidden one stays Hidden
        crate::stickers::leaving(b, &leaving.values().filter(|i| i.hidden).map(|i| hex::encode(i.id)).collect::<Vec<_>>())?;
        // collages with a picture that is not Hidden
        let shown: BTreeSet<&str> = lib.items.values().filter(|i| !i.hidden).filter_map(|i| of(i)).collect();
        let mut stays = Stays::default();
        for (id, _) in all(b)? {
            let c = read(b, &id)?;
            let mut to = c.clone();
            let mut of_it = Vec::new();
            for t in to.pages.iter_mut().flat_map(|p| &mut p.tiles).filter(|t| t.kept.is_none()) {
                let Some(i) = fingerprint::parse(&t.photo).and_then(|n| leaving.get(&n)) else { continue };
                match keep(b, shown.contains(id.as_str()), i, t) {
                    Ok(()) => of_it.push(i.id),
                    Err(e) => { eprintln!("photos: a collage has this photo, and its picture could not be kept: {e}"); stays.photos.insert(i.id); }
                }
            }
            if of_it.is_empty() { continue; }
            // the record says so before the photo goes
            if let Err(e) = save(b, &id, Some(&c), &to) { eprintln!("photos: collage {id} not saved, so its photos stay: {e}"); stays.photos.extend(of_it); }
        }
        if !stays.photos.is_empty() { stays.failed = Some("some photos could not be kept in their collages, so they stay in Trash".into()); }
        Ok(stays)
    }

    // a collage whose picture left Trash goes too, and the pictures it alone
    // had kept
    fn gone(&self, b: &dyn Blobs, was: &Library, is: &Library, ids: &[Id]) {
        let left: BTreeSet<&str> = ids.iter().filter_map(|i| was.get(i)).filter_map(|i| of(i)).collect();
        for id in left {
            if is.items.values().any(|i| of(i) == Some(id)) { continue; }
            if let Err(e) = leave(b, id) { eprintln!("photos: a collage's record stays: {e}"); }
        }
    }

    // a photo a collage shows and has no picture of: one put in it on one
    // device while another deleted the photo
    fn needs(&self, b: &dyn Blobs) -> Result<Needs, String> {
        let mut photos = BTreeSet::new();
        for (id, _) in all(b)? { photos.extend(read(b, &id)?.pages.iter().flat_map(|p| &p.tiles).filter(|t| t.kept.is_none()).filter_map(|t| fingerprint::parse(&t.photo))); }
        Ok(Needs { photos, ..Needs::default() })
    }
}

fn leave(b: &dyn Blobs, id: &str) -> Result<(), String> {
    let had = read(b, id)?.kept();
    let mut used = BTreeSet::new();
    for (other, _) in all(b)?.into_iter().filter(|(o, _)| o != id) { used.extend(read(b, &other)?.kept()); }
    remove(b, id)?;
    for k in had.difference(&used) { for folder in PICTURES { let _ = b.delete(&format!("{folder}{k}")); } }
    Ok(())
}

// what hides something in an edit, or is put on the photo, is in the other too
fn covers(edit: &Recipe, all: &Recipe) -> bool { all.markup.iter().all(|m| edit.markup.contains(m)) }

// the picture of one tile, kept before its photo leaves. One changed
// meanwhile does not leave (Facts::delete)
fn keep(b: &dyn Blobs, shown_there: bool, i: &Item, t: &mut Tile) -> Result<(), String> {
    if i.hidden && shown_there { return Err("it is Hidden, and the collage is not yet".into()); }
    let own = i.edits.clone().filter(|r| !r.is_empty());
    // as the collage shows it; but what was put over the photo since, or
    // covered in it, is never left out
    let shown = t.edit.take().filter(|r| !r.is_empty());
    let (edit, another) = match (shown, own) {
        (Some(s), Some(o)) if covers(&s, &o) => (Some(s), false),
        (_, Some(o)) => (Some(o), true),
        (s, None) => (s, false),
    };
    let bare = b.get(&screen_name(&i.id))?;
    // (words in a font that did not come with the app are in the app's own here)
    let on = crate::stickers::On { b, shelf: &commonty_photos_pieces::Bare };
    let picture = match &edit { Some(r) => commonty_photos_render::edited_with(&bare, r, None, &on)?, None => bare };
    let size = commonty_photos_collage::read(&picture, u32::MAX)?;
    if another { (t.w, t.h, t.focus, t.view) = (size.width(), size.height(), (0.5, 0.5), None); t.faces.clear(); }
    let name = blake3::hash(&picture).to_hex().to_string();
    b.put(&format!("{}{name}", PICTURES[usize::from(i.hidden)]), &picture)?;
    t.kept = Some(name);
    Ok(())
}
