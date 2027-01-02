//! Collages for programs and the command line (agent.md, `photos.collages`,
//! `photos.collage`, `photos.stickers`): made of the photos a program
//! reaches, and every part of one set after. One with a photo it does not
//! reach is not there for it, as a Hidden one is for nobody.
use crate::photos::library_of;
use crate::photos_collage::{self as one, From};
use commonty_agent::proto::{Grant, PhotosCollage};
use commonty_app_device::device::{now, Device};
use commonty_photos_collage::{Change, Collage, Size};
use commonty_photos_core::fingerprint;
use commonty_photos_pieces::What;
use commonty_photos_store::{library::collages, Photos};
use serde_json::{json, Value};
use std::collections::BTreeSet;

type Key = [u8; 32];

// whether all of it is this program's to see
fn whole(lib: &Photos, grant: &Grant, c: &Collage) -> bool {
    if grant.albums.is_none() { return true; }
    // a picture kept of a photo that is gone is of no album
    c.kept().is_empty() && c.photos().into_iter().all(|p| fingerprint::parse(p).is_some_and(|k| crate::photos_agent::reached(lib, grant, &k).is_some()))
}

fn read(d: &Device, grant: &Grant, id: &str) -> Result<Collage, String> {
    let c = one::read(d, id, false).map_err(|_| "no such collage")?;
    let lib = library_of(d)?.read();
    if lib.collage_entry(id).is_some_and(|i| i.hidden || i.trashed.is_some()) || !whole(&lib, grant, &c) { return Err("no such collage".into()); }
    Ok(c)
}

/// Those there are, with the templates and sizes one can have; or one, whole.
pub fn list(d: &Device, grant: &Grant, of: Option<&str>) -> Result<Value, String> {
    if let Some(id) = of { return Ok(json!({ "id": id, "collage": read(d, grant, id)? })); }
    let all: Vec<Value> = one::list(d, false)?.into_iter().filter(|c| c["id"].as_str().is_some_and(|id| read(d, grant, id).is_ok())).collect();
    Ok(json!({ "collages": all, "templates": one::templates(), "sizes": one::sizes() }))
}

/// One as a file, and its name. As many photos as it has count as originals
/// given (`taken`), for a large page of few photos is no less.
pub fn file(d: &Device, grant: &Grant, id: &str, kind: &str, page: Option<u64>, taken: &mut dyn FnMut() -> Result<(), String>) -> Result<(String, Vec<u8>), String> {
    for _ in read(d, grant, id)?.photos() { taken()?; }
    // (asked again: a question may have waited while it changed)
    read(d, grant, id)?;
    one::file_open(d, &json!({ "collage": id, "as": kind, "page": page }), false)
}

/// Makes one, or changes one: in this order the whole of it as given, its
/// shape, its template, its title, more photos. Its picture is made anew.
pub fn make(d: &Device, grant: &Grant, ask: &PhotosCollage) -> Result<Value, String> {
    let ids = ask.ids.iter().map(|s| fingerprint::parse(s).ok_or_else(|| "not a photo's id".to_string())).collect::<Result<Vec<Key>, _>>()?;
    let from = From::new(d, false)?;
    {
        let lib = library_of(d)?.read();
        if ids.iter().any(|k| crate::photos_agent::reached(&lib, grant, k).is_none()) { return Err("no such photo".into()); }
    }
    let template = ask.template.as_deref().map(|t| Some(t).filter(|t| *t != "grid"));
    let (id, was, mut c) = match &ask.of {
        None => (collages::new_id()?, None, one::begin(&from, &ids, template.flatten(), ask.size.as_deref(), ask.title.as_deref().unwrap_or_default())?),
        Some(id) => { let c = read(d, grant, id)?; (id.clone(), Some(c.clone()), c) }
    };
    if let Some(to) = &ask.set {
        let to: Collage = serde_json::from_value(to.clone()).map_err(|e| format!("a collage: {e}"))?;
        to.check()?;
        given(d, grant, &c, &to)?;
        c = to;
    }
    if ask.of.is_some() {
        let mut steps = Vec::new();
        let first = c.pages.first().ok_or("a collage of no page")?.id.clone();
        if let Some(s) = &ask.size { steps.push((Change::Size { size: Size::read(s)? }, &[][..])); }
        if let Some(t) = template { for p in &c.pages { steps.push((Change::Template { page: p.id.clone(), template: t.map(str::to_string) }, &[][..])); } }
        if !ids.is_empty() { steps.push((Change::Add { page: first }, &ids[..])); }
        if let Some(t) = &ask.title { c.title = t.trim().into(); }
        for (what, photos) in steps { one::change(&from, &mut c, &what, photos)?; }
    }
    c.check()?;
    drop(from);
    // what its picture shows is asked once more as it is drawn (`show`)
    let c = one::keep(d, &id, was.as_ref(), c, now() as i64)?;
    let entry = one::show(d, &id, &c, false)?;
    Ok(json!({ "id": id, "photo": hex::encode(entry), "title": c.title, "pages": c.pages.len(), "photos": c.photos().len() }))
}

// `to` came from a program, as a whole: each picture in it is one it reaches,
// or was in the collage before
fn given(d: &Device, grant: &Grant, was: &Collage, to: &Collage) -> Result<(), String> {
    let tiles = |c: &Collage| c.pages.iter().flat_map(|p| &p.tiles).map(|t| (t.photo.clone(), t.kept.clone())).collect::<BTreeSet<_>>();
    let own = |c: &Collage| c.pages.iter().flat_map(|p| &p.pieces).filter_map(|p| match &p.what { What::Sticker(s) if !s.of.starts_with("set:") => Some(s.of.clone()), _ => None }).collect::<BTreeSet<_>>();
    let lib = library_of(d)?.read();
    for (photo, kept) in tiles(to).difference(&tiles(was)) {
        let reached = kept.is_none() && fingerprint::parse(photo).is_some_and(|k| crate::photos_agent::reached(&lib, grant, &k).is_some());
        if !reached { return Err("no such photo".into()); }
    }
    for of in own(to).difference(&own(was)) { crate::photos_cutout::reached(d, &lib, grant, of)?; }
    Ok(())
}

/// The stickers there are; of the person's own, those this program reaches.
pub fn stickers(d: &Device, grant: &Grant) -> Value {
    let mut all = one::own(d, false);
    if let (Ok(p), Some(own)) = (library_of(d), all["own"].as_array_mut()) {
        let lib = p.read();
        own.retain(|s| s["id"].as_str().is_some_and(|of| crate::photos_cutout::reached(d, &lib, grant, of).is_ok()));
        // which photo is between the person and the app
        for s in own.iter_mut().filter_map(Value::as_object_mut) { s.remove("from"); }
    }
    all
}
