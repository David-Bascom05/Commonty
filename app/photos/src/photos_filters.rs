//! The device's part of the editor's Filters (docs/design/photos.md, Filters:
//! the spec): the looks there are, the person's own and how they change, and
//! another photo's colours. The window and a program ask through here alike.
use commonty_photos_core::{looks::{Look, LOOKS}, preset, recipe::Recipe};
use commonty_photos_render::RgbImage;
use commonty_photos_store::looks::{self, Change, Looks};
use commonty_photos_store::Blobs;
use serde_json::{json, Value};

// `draws`: whether this version can draw every tool in it
fn said(l: &Look) -> Value { json!({ "name": l.name, "draws": l.unknown().is_none() }) }
fn own(l: &Looks, id: &str) -> Value {
    l.saved.iter().find(|s| s.id == id).map_or(Value::Null, |s| { let mut v = said(&s.look()); v["id"] = json!(s.id); v })
}

/// Those the app comes with, by their groups, and the person's own.
pub fn list(b: &dyn Blobs) -> Value {
    let mine = looks::read(b);
    json!({
        "looks": LOOKS.iter().map(|g| { let mut v = said(&g.look()); v["group"] = json!(g.group); v }).collect::<Vec<_>>(),
        "own": mine.saved.iter().map(|s| own(&mine, &s.id)).collect::<Vec<_>>(),
    })
}

/// An edit's light and colours under a name, one of the person's looks from now on.
pub fn make(b: &dyn Blobs, name: &str, of: &Recipe) -> Result<Value, String> {
    let l = looks::change(b, &Change::Make { name, tools: &of.tools })?;
    Ok(l.saved.last().map_or(Value::Null, |s| own(&l, &s.id)))
}

/// One of Lightroom's presets, and what it sets that has no counterpart here.
/// A name that is taken has a number after it, as a file brought in has.
pub fn import(b: &dyn Blobs, name: Option<&str>, file: &[u8]) -> Result<Value, String> {
    let p = preset::preset(file)?;
    let (wanted, now) = (name.unwrap_or(&p.look.name).trim(), looks::read(b));
    let short: String = wanted.chars().take(commonty_photos_core::looks::LONGEST_NAME - 4).collect();
    let name = (1..100).map(|n| if n == 1 { wanted.to_string() } else { format!("{short} {n}") }).find(|n| !now.taken(n)).ok_or("a look has that name already")?;
    let l = looks::change(b, &Change::Make { name: &name, tools: &p.look.tools })?;
    let mut v = l.saved.last().map_or(Value::Null, |s| own(&l, &s.id));
    v["missing"] = json!(p.missing);
    Ok(v)
}

pub fn rename(b: &dyn Blobs, look: &str, name: &str) -> Result<Value, String> {
    let id = looks::read(b).own(look)?.id.clone();
    Ok(own(&looks::change(b, &Change::Rename { look: &id, name })?, &id))
}

pub fn delete(b: &dyn Blobs, look: &str) -> Result<Value, String> {
    looks::change(b, &Change::Delete { look })?;
    Ok(json!({ "deleted": true }))
}

/// A photo as it is seen, its edit and all, to take its colours from.
pub fn seen(screen: &[u8], edit: Option<&Recipe>, whole: (u32, u32)) -> Result<RgbImage, String> {
    match edit {
        Some(r) => commonty_photos_render::source(&commonty_photos_render::edited_of(screen, r, whole)?),
        None => commonty_photos_render::source(screen),
    }
}
