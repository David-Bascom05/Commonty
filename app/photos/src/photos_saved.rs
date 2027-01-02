//! An edit saved as a copy (docs/design/photos.md, Saving an edit): a new
//! photo beside the one that was opened, which stays as it was. Only the
//! albums named are told.
use crate::photos::{library_of, shown_as, Store};
use commonty_app_device::device::Device;
use commonty_photos_core::recipe::Recipe;
use serde_json::{json, Value};

/// Saves `recipe` as a copy of `of`, into these albums of the library. Its id
/// and its edit's number; `unfiled`: why it is in the library alone, where it
/// did not go into an album.
pub(crate) fn copy(device: &Device, of: &[u8; 32], recipe: &Recipe, albums: &[String], shown: bool) -> Result<Value, String> {
    let (p, b) = (library_of(device)?, Store(device));
    let pictures = {
        let lib = p.read();
        // no copy is made for an album that is not there
        if let Some(a) = albums.iter().find(|a| !lib.library().albums.contains_key(*a)) { return Err(format!("no such album: {a}")); }
        lib.copied(&b, of, shown)?
    };
    let now = commonty_app_device::device::now() as i64;
    let mut lib = p.write();
    lib.check(&[*of], shown)?;
    let id = lib.copy(&b, of, recipe, pictures, now)?;
    drop(lib);
    crate::photos_giving::stays(device, &id);
    let mut lib = p.write();
    let mut said = json!({ "id": hex::encode(id), "edit": lib.library().get(&id).and_then(shown_as) });
    for a in albums {
        if let Err(e) = lib.album(&b, a, |l| l.album_add(a, &[id])) { said["unfiled"] = json!(e); }
    }
    Ok(said)
}

/// Whether an edit of this photo is saved as a new one: always, but for a copy
/// in no album, which is changed itself. What is in an album stays as it is.
pub(crate) fn anew(lib: &commonty_photos_store::Photos, of: &commonty_photos_core::library::Item) -> bool {
    commonty_photos_core::copies::original_of(of).is_none() || lib.albums_shown(true).iter().any(|(_, _, items)| items.contains(&of.id))
}

/// After photos were deleted for good, by another device too
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> {
    if a.now == crate::photos_after::Now::Gone { alone(a.device); }
    Ok(())
}

/// Copies whose original is gone for good become files of their own, behind
/// the window: after Trash was emptied.
pub(crate) fn alone(device: &Device) {
    let Ok(p) = library_of(device) else { return };
    if !commonty_photos_store::copies::waiting(&p.read()) { return; }
    device.behind("photos", move |s| { commonty_photos_store::copies::write_out_all(&p, &Store(s.device()), s.device(), commonty_app_device::device::now() as i64); });
}
