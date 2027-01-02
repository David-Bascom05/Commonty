//! What is selected in a photo, kept as a sticker of the person's own
//! (photos.md, Markup: the spec). A cut-out is a part of a photo, so it is
//! seen where that photo is: not while the photo is Hidden, and not by a
//! program that does not reach it.
use crate::photos::{id, library_of, PhotosExt, Store};
use crate::photos_select::{selected, By};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use commonty_agent::proto::{Grant, PhotosCutout};
use commonty_app_device::device::Device;
use commonty_photos_core::{fingerprint, pack::Size, recipe::Recipe};
use commonty_photos_select::Mask;
use commonty_photos_store::{library as store, stickers, Photos};
use serde_json::{json, Value};

/// Whether it came from a photo that is Hidden, or was when it was deleted.
pub fn hidden(lib: &Photos, s: &stickers::Own) -> bool {
    let Some(from) = s.from.as_deref().and_then(fingerprint::parse) else { return s.hidden };
    lib.get(&from, true).map_or(s.hidden, |i| i.hidden)
}

/// Whether a program may use this sticker of the person's: one that was given
/// some albums has those cut out of their photos.
pub fn reached(d: &Device, lib: &Photos, grant: &Grant, of: &str) -> Result<(), String> {
    let own = stickers::read(&Store(d)).stickers.into_iter().find(|s| s.id == of);
    let from = own.as_ref().and_then(|s| s.from.as_deref()).and_then(fingerprint::parse);
    let ok = match (&own, &grant.albums) {
        (Some(s), None) => !hidden(lib, s),
        (Some(_), Some(_)) => from.is_some_and(|f| crate::photos_agent::reached(lib, grant, &f).is_some()),
        (None, _) => false,
    };
    if ok && stickers::picture(&Store(d), of).is_some() { Ok(()) } else { Err("no such sticker".into()) }
}

// cut from the original, where this device draws it and it is at hand
fn cut(d: &Device, photo: &[u8; 32], open: bool, r: &Recipe, mask: &Mask, outline: Option<&str>, quick: bool) -> Result<Vec<u8>, String> {
    let b = Store(d);
    let (screen, name, whole) = {
        let p = library_of(d)?;
        let lib = p.read();
        let i = lib.get(photo, open).filter(|i| i.media != 1).ok_or("no such photo")?;
        (lib.image(&b, Size::Screen, photo, open)?, lib.original_at(photo, open)?, (i.width, i.height))
    };
    let on = stickers::On { b: &b, shelf: d };
    if !quick {
        // (one too large to hold is cut from the screen's picture)
        let small = u64::from(whole.0) * u64::from(whole.1) <= 60_000_000;
        if let Some(o) = small.then(|| store::read_original(&b, &name).ok()).flatten().filter(|o| commonty_photos_render::source(o).is_ok()) {
            return commonty_photos_render::sticker(&o, r, None, mask, outline, &on);
        }
    }
    commonty_photos_render::sticker(&screen, r, Some(whole), mask, outline, &on)
}

/// The editor's: `{ id, selection, recipe, outline?, look? }`, `look` for a
/// picture of it that is not kept.
pub fn window(d: &Device, a: &Value, open: bool) -> Result<Value, String> {
    let i = id(a)?;
    let mask = selected(d, &By::Window, &i, a["selection"].as_str().ok_or("what is selected?")?)?;
    let r = crate::photos::recipe(&a["recipe"])?.unwrap_or_default();
    let look = a["look"] == true;
    let png = cut(d, &i, open, &r, &mask, a["outline"].as_str(), look)?;
    // Hidden closed while it was cut
    if library_of(d)?.read().get(&i, d.hidden_open()).is_none() { return Err("no such photo".into()); }
    if look { return Ok(json!({ "png": B64.encode(png) })); }
    Ok(json!(stickers::keep_of(&Store(d), &png, Some(hex::encode(i)))?))
}

/// A program's, `photos.cutout`: with the edit that is saved.
pub fn program(d: &Device, program: &str, grant: &Grant, ask: &PhotosCutout) -> Result<Value, String> {
    let i = fingerprint::parse(&ask.id).ok_or("not a photo's id")?;
    let item = || Ok::<_, String>(crate::photos_agent::reached(&library_of(d)?.read(), grant, &i).ok_or("no such photo")?);
    let r = crate::photos::whole_edit(d, &item()?)?.unwrap_or_default();
    let mask = selected(d, &By::Program(program.into()), &i, &ask.selection)?;
    let png = cut(d, &i, false, &r, &mask, ask.outline.as_deref(), false)?;
    item()?;
    let s = stickers::keep_of(&Store(d), &png, Some(ask.id.clone()))?;
    Ok(json!({ "id": s.id, "tall": s.tall }))
}
