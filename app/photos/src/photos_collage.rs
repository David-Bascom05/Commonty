//! Collages in the app (docs/design/photos.md, Collages: the spec): made,
//! changed, kept, shown in the library and saved as a file. The sums are
//! commonty-photos-collage's, what is stored is the store's
//! (library/collages.rs); here the photos for them are found and read.
//! The window holds the collage it works on and asks for each change that
//! moves photos; nothing is kept until it says so.
#[allow(unused_imports)]
use crate::prelude::*;
use crate::photos_collage_film as film;
use crate::photos_collage_together::{self as together, Its};
use crate::photos::{library_of, whole_edit, Sending, Store, WRITERS};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::OfSitting;
use commonty_fonts::Shelf;
use commonty_photos_collage::{self as collage, Change, Collage, Fresh, Page, RgbImage, Size, Sources, Tile};
use commonty_photos_core::{exif, fingerprint, library::Item, pack, recipe::Recipe};
use commonty_photos_pieces::{sets, Kept, Piece, Words};
use commonty_photos_store::library::{collages, read_original, Upload};
use commonty_photos_store::{library as store, stickers, Blobs, Photos, Shared};

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The longer side of the small pictures held for templates and first sums.
const SMALL: u32 = 360;
const MOST_SMALL: usize = 600;
/// The picture in the library: as large as the collage, within these.
const MOST_LONG: u32 = 20_000;
const LEAST_LONG: u32 = 2048;
const MOST_PIXELS: u64 = 40_000_000;

type Small = Arc<Mutex<BTreeMap<(String, u64), Arc<RgbImage>>>>;
#[derive(Default)]
struct Held(Small);
impl OfSitting for Held { const APP: &'static str = "photos"; }

/// The photos, fonts and stickers of a collage, as this person may see them.
pub struct From<'a> { d: &'a Device, lib: Arc<Photos>, shared: Arc<Shared>, open: bool, small: Small,
    // a collage of a shared album's: its photos are the album's
    of: Option<together::In> }

fn named(photo: &str) -> Result<[u8; 32], String> { fingerprint::parse(photo).ok_or_else(|| "not a photo's id".into()) }
fn edit_key(r: Option<&Recipe>) -> u64 { r.map_or(0, |r| { let h = blake3::hash(&serde_json::to_vec(r).unwrap_or_default()); u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap_or_default()) }) }

impl<'a> From<'a> {
    pub fn new(d: &'a Device, open: bool) -> Result<Self, String> {
        let shared = library_of(d)?;
        let small = d.this_sitting().and_then(|s| s.memory(|h: &mut Held| h.0.clone())).ok_or("locked")?;
        Ok(From { d, lib: shared.read(), shared, open, small, of: None })
    }
    /// For what the window asks: in the album it names, if it names one.
    fn asked(d: &'a Device, a: &Value, open: bool) -> Result<Self, String> {
        let of = a["together"].as_str().map(|album| together::In::new(d, album)).transpose()?;
        Ok(From { of, ..From::new(d, open)? })
    }

    // a photo this person may see now: asked before any picture of it is given,
    // one held here too. None for one that is gone
    fn seen(&self, t: &Tile) -> Result<Option<&Item>, String> {
        self.d.photos_unlocked()?;
        if let Some(of) = &self.of { return if of.photos.contains_key(&t.photo) && t.kept.is_none() { Ok(None) } else { Err("no such photo".into()) }; }
        let id = named(&t.photo)?;
        if !self.open && self.lib.collage_hidden(&Store(self.d), &only(t))? { return Err("no such photo".into()); }
        Ok(self.lib.library().get(&id))
    }

    // the picture a device draws of it, upright, its longer side `long` if it
    // has as much, as it is edited there
    fn drawn(&self, t: &Tile, long: u32) -> Result<RgbImage, String> {
        let (i, b, edit) = (self.seen(t)?, Store(self.d), t.edit.as_ref());
        if let Some(of) = &self.of {
            let Its { w, h, video, .. } = of.photos.get(&t.photo).copied().ok_or("no such photo")?;
            let (_, _, cw, ch) = edit.map_or((0, 0, w, h), |e| e.frame(w, h));
            let whole = u64::from(long) * u64::from(w.max(h)) / u64::from(cw.max(ch).max(1));
            if whole > u64::from(pack::Size::Screen.pixels()) && !video {
                match of.picture(self.d, &t.photo, true).and_then(|o| commonty_photos_render::drawn_with(&o, edit.unwrap_or(&Recipe::default()), None, self)) {
                    Ok(img) => return Ok(collage::smaller(img, long.saturating_mul(2))),
                    Err(e) => eprintln!("photos: a collage takes a shared photo's screen picture: {e}"),
                }
            }
            return self.with(&of.picture(self.d, &t.photo, false)?, edit, Some((w, h)), long);
        }
        if let Some(k) = &t.kept { return self.with(&collages::picture(&b, k)?, edit, None, long); }
        let i = i.ok_or("no such photo")?;
        // what is cut away was drawn too: as much more of the whole is read
        let (_, _, cw, ch) = edit.map_or((0, 0, t.w, t.h), |e| e.frame(i.width, i.height));
        let whole = (u64::from(long) * u64::from(i.width.max(i.height)) / u64::from(cw.max(ch).max(1))) as u32;
        if whole > pack::Size::Screen.pixels() && i.media != 1 {
            // one whose file this device cannot draw is drawn from its picture
            match read_original(&b, &self.lib.original_at(&i.id, self.open)?).and_then(|o| commonty_photos_render::drawn_with(&o, edit.unwrap_or(&Recipe::default()), None, self)) {
                Ok(img) => return Ok(collage::smaller(img, long.saturating_mul(2))),
                Err(e) => eprintln!("photos: a collage takes a photo's screen picture: {e}"),
            }
        }
        let size = if whole <= pack::Size::Half.pixels() { pack::Size::Half } else { pack::Size::Screen };
        self.with(&self.shared.image(&b, size, &i.id, self.open)?, edit, Some((i.width, i.height)), long)
    }
    // a picture of it with its edit; `whole`: the size of what the picture is a smaller one of
    fn with(&self, jpeg: &[u8], edit: Option<&Recipe>, whole: Option<(u32, u32)>, long: u32) -> Result<RgbImage, String> {
        match edit { Some(r) => commonty_photos_render::drawn_with(jpeg, r, whole, self).map(|i| collage::smaller(i, long.saturating_mul(2))), None => collage::read(jpeg, long.saturating_mul(2)) }
    }

    /// How large a photo is, or the shape of its picture where its file does not say.
    pub(crate) fn sized(&self, i: &Item) -> Result<(u32, u32), String> {
        if i.width > 0 && i.height > 0 { return Ok((i.width, i.height)); }
        let p = collage::read(&self.shared.image(&Store(self.d), pack::Size::Screen, &i.id, self.open)?, pack::Size::Screen.pixels())?;
        Ok(p.dimensions())
    }

    fn small(&self, t: &Tile) -> Result<Arc<RgbImage>, String> {
        self.seen(t)?;
        let key = (self.of.as_ref().map(|o| format!("{}/{}", o.album, t.photo)).or_else(|| t.kept.clone()).unwrap_or_else(|| t.photo.clone()), edit_key(t.edit.as_ref()));
        let held = || self.small.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = held().get(&key) { return Ok(i.clone()); }
        let img = Arc::new(collage::smaller(self.drawn(t, SMALL)?, SMALL));
        let mut all = held();
        if all.len() >= MOST_SMALL { all.clear(); }
        all.insert(key, img.clone());
        Ok(img)
    }

    /// These photos on their way into a collage, with the edits they have.
    fn fresh(&self, ids: &[[u8; 32]]) -> Result<Vec<Fresh>, String> {
        let one = |id: &[u8; 32]| -> Result<Fresh, String> {
            if let Some(of) = &self.of {
                let photo = hex::encode(id);
                let i = of.photos.get(&photo).copied().ok_or("no such photo")?;
                let small = self.small(&Tile { w: i.w, h: i.h, ..tile_of(&photo) })?;
                let (w, h) = if i.w == 0 || i.h == 0 { small.dimensions() } else { (i.w, i.h) };
                return Ok(Fresh { photo, edit: None, w, h, taken: i.taken, favourite: false, seen: collage::see(&small), faces: Vec::new() });
            }
            let i = self.lib.get(id, self.open).filter(|i| i.trashed.is_none()).ok_or("no such photo")?;
            let edit = whole_edit(self.d, i)?;
            let (_, _, w, h) = edit.as_ref().map_or((0, 0, i.width, i.height), |r| r.frame(i.width, i.height));
            let photo = hex::encode(id);
            let small = self.small(&Tile { edit: edit.clone(), w, h, ..tile_of(&photo) }).map_err(|_| format!("{} has no picture yet", i.name))?;
            // a file that does not say its size, or says another
            let (w, h) = if w == 0 || h == 0 { (small.width(), small.height()) } else { (w, h) };
            Ok(Fresh { photo, edit, w, h, taken: i.taken, favourite: i.favourite, seen: collage::see(&small), faces: Vec::new() })
        };
        let hands = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
        let each = ids.len().div_ceil(hands).max(1);
        std::thread::scope(|s| {
            let all: Vec<_> = ids.chunks(each).map(|c| s.spawn(move || c.iter().map(one).collect::<Result<Vec<_>, _>>())).collect();
            all.into_iter().map(|h| h.join().map_err(|_| "a photo could not be read".to_string())?).collect::<Result<Vec<Vec<_>>, _>>().map(|v| v.concat())
        })
    }

    fn dates(&self, c: &Collage) -> Option<(i64, i64)> {
        if let Some(of) = &self.of { let all = || c.photos().into_iter().filter_map(|p| of.photos.get(p)).map(|i| i.taken); return Some((all().min()?, all().max()?)); }
        let all: Vec<i64> = c.photos().into_iter().filter_map(|p| self.lib.library().get(&fingerprint::parse(p)?)).map(|i| i.taken).collect();
        Some((*all.iter().min()?, *all.iter().max()?))
    }

    // (a collage that came from the window names photos: each must be shown)
    pub(crate) fn may(&self, c: &Collage) -> Result<(), String> {
        c.check()?;
        if let Some(of) = &self.of { return if c.kept().is_empty() && c.photos().iter().all(|p| of.photos.contains_key(*p)) { Ok(()) } else { Err("no such photo".into()) }; }
        if !self.open && self.lib.collage_hidden(&Store(self.d), c)? { return Err("no such photo".into()); }
        Ok(())
    }
}

// a collage of one photo, to ask of it what is asked of collages
fn only(t: &Tile) -> Collage {
    Collage { title: String::new(), size: Size::px(100.0, 100.0), pages: vec![Page { id: "p".into(), tiles: vec![t.clone()], ..Page::default() }], made: 0, changed: 0, other: Default::default() }
}
fn tile_of(photo: &str) -> Tile {
    Tile { id: "t".into(), photo: photo.into(), edit: None, w: 1, h: 1, focus: (0.5, 0.5), faces: Vec::new(), score: 1.0, color: None, view: None, placed: false, at: None, z: 0.0, locked: false, frame: None, kept: None, other: Default::default() }
}

impl Shelf for From<'_> { fn read(&self, id: &str, file: &str) -> Option<Arc<[u8]>> { self.d.read(id, file) } }
impl Kept for From<'_> {
    fn sticker(&self, of: &str) -> Option<Arc<[u8]>> { match &self.of { Some(album) => album.sticker(self.d, of).map(Into::into), None => sticker(self.d, of) } }
}
pub(crate) fn sticker(d: &Device, of: &str) -> Option<Arc<[u8]>> {
    if let Some(id) = of.strip_prefix("own:") { return d.emoji_picture(id).ok().map(|(_, b)| b.into()); }
    stickers::picture(&Store(d), of).map(Into::into)
}
impl Sources for From<'_> {
    fn photo(&self, t: &Tile, long: u32) -> Result<RgbImage, String> {
        if long <= SMALL { return self.small(t).map(|i| (*i).clone()); }
        self.drawn(t, long)
    }
}

/// Shown again only if no photo in it is Hidden.
pub fn may_show(lib: &Photos, b: &dyn Blobs, entry: &[u8; 32]) -> Result<(), String> {
    let Some(id) = lib.library().get(entry).and_then(collages::of) else { return Ok(()) };
    if lib.collage_hidden(b, &collages::read(b, id)?)? { return Err("A photo in this collage is hidden".into()); }
    Ok(())
}

/// These photos with the collages among them last.
pub(crate) fn last(lib: &Photos, ids: &mut [[u8; 32]]) { ids.sort_by_key(|i| lib.library().get(i).and_then(collages::of).is_some()); }

/// After photos were hidden here: the collages that have one are too. Which
/// those are, and what went wrong.
pub(crate) fn hide_with(lib: &mut Photos, b: &dyn Blobs, now: i64) -> (Vec<[u8; 32]>, Option<String>) {
    let hidden = |lib: &Photos| -> Vec<[u8; 32]> { lib.library().items.values().filter(|i| i.hidden && collages::of(i).is_some()).map(|i| i.id).collect() };
    let was = hidden(lib);
    let error = lib.hide_collages(b, now).err();
    (hidden(lib).into_iter().filter(|i| !was.contains(i)).collect(), error)
}

/// Photos were hidden, here or by another device: the collages that have it are Hidden here too.
pub fn hide(d: &Device) {
    let done = library_of(d).and_then(|p| {
        // (asked first of the library as it stands: nearly always there is none)
        if !p.read().library().items.values().any(|i| !i.hidden && collages::of(i).is_some()) { return Ok(0); }
        // every other part hears of the collages too (photos_after.rs)
        crate::photos_after::around(d, &p, || p.write().hide_collages(&Store(d), now() as i64))
    });
    if let Err(e) = done { eprintln!("photos: collages not looked through for hidden photos: {e}"); }
}

/// What follows a change to photos.
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> {
    if a.now == crate::photos_after::Now::Hidden { hide(a.device); }
    Ok(())
}

fn id_of(v: &Value) -> Result<&str, String> { v.as_str().ok_or_else(|| "say which collage".into()) }
fn given<T: for<'d> Deserialize<'d>>(v: &Value, what: &str) -> Result<T, String> { serde_json::from_value(v.clone()).map_err(|e| format!("{what}: {e}")) }

fn ids(v: &Value) -> Result<Vec<[u8; 32]>, String> {
    let all = v.as_array().map(|a| a.iter().map(|x| named(x.as_str().unwrap_or_default())).collect::<Result<Vec<_>, _>>()).transpose()?.unwrap_or_default();
    if all.len() > collage::MOST_TILES { return Err(format!("a page holds {} photos at most", collage::MOST_TILES)); }
    Ok(all)
}

fn picture(img: &RgbImage) -> Result<Value, String> { Ok(json!({ "width": img.width(), "height": img.height(), "jpeg": B64.encode(collage::jpeg(img, 88, 72)?) })) }

/// A new one of these photos: the program's way too (photos_agent.rs).
pub fn begin(from: &From, photos: &[[u8; 32]], template: Option<&str>, size: Option<&str>, title: &str) -> Result<Collage, String> {
    let size = match size { Some(s) => Size::read(s)?, None => Size::read(template.and_then(collage::template).map_or("post", |t| t.size.as_str()))? };
    Collage::new(title, size, template, &from.fresh(photos)?, now() as i64)
}

/// The first page as it is in the library, made and put there.
pub fn show(d: &Device, id: &str, c: &Collage, open: bool) -> Result<[u8; 32], String> {
    let from = From::new(d, open)?;
    from.may(c)?;
    let (w, h) = c.size.pixels();
    let long = w.max(h);
    let to = long.clamp(LEAST_LONG, MOST_LONG).min((f64::from(long) * (MOST_PIXELS as f64 / (f64::from(w) * f64::from(h))).sqrt()) as u32);
    let width = (u64::from(w) * u64::from(to) / u64::from(long)).max(8) as u32;
    let img = collage::draw(c, c.pages.first().ok_or("a collage of no page")?, width, false, &from)?;
    let bytes = collage::jpeg(&img, 92, 72)?;
    drop(img);
    let hidden = from.lib.collage_hidden(&Store(d), c)?;
    let p = from.shared.clone();
    // as any other photo is added, saved on this device and sent by its sync
    let _one = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
    let mut b = Sending::new(d);
    b.here = true;
    let mut made = store::make(&p.read().fp_key(), Upload { name: format!("{}.jpg", title(c)), bytes, from: Some("collage".into()), modified: c.made, given: Default::default() });
    made.compared_with_none();
    let placed = p.read().place(&b, &mut made)?;
    d.photos_unlocked()?;
    let ready = store::store(&b, made, placed)?;
    p.show_collage(&b, collages::Picture { id: id.into(), ready, hidden, made: c.made }, now() as i64)
}

fn title(c: &Collage) -> &str { Some(c.title.trim()).filter(|t| !t.is_empty()).unwrap_or("Collage") }

/// Every collage of the library, the last changed first; one without a picture
/// yet (the app stopped before it was made) too.
pub fn list(d: &Device, open: bool) -> Result<Vec<Value>, String> {
    let p = library_of(d)?.read();
    let b = Store(d);
    let mut out = Vec::new();
    for (id, _) in collages::all(&b)? {
        let entry = p.collage_entry(&id);
        if entry.is_some_and(|i| i.trashed.is_some() || (i.hidden && !open)) { continue; }
        let Ok(c) = collages::read(&b, &id) else { continue };
        if !open && p.collage_hidden(&b, &c)? { continue; }
        out.push((c.changed, json!({ "id": id, "title": c.title, "changed": c.changed, "entry": entry.map(|i| hex::encode(i.id)),
            "w": c.size.w, "h": c.size.h, "pages": c.pages.len(), "photos": c.photos().len() })));
    }
    out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    Ok(out.into_iter().map(|(_, v)| v).collect())
}

pub fn templates() -> Value {
    json!(collage::templates().iter().map(|t| json!({ "id": t.id, "name": t.name, "group": t.group, "least": t.least, "most": t.most, "size": t.size })).collect::<Vec<_>>())
}
pub fn sizes() -> Value {
    json!(collage::sizes().iter().map(|s| json!({ "id": s.id, "name": s.name, "kind": s.kind, "size": s.size })).collect::<Vec<_>>())
}

/// The collages that have any of these photos, by title.
pub fn having(d: &Device, photos: &[[u8; 32]], open: bool) -> Result<Vec<Value>, String> {
    let p = library_of(d)?.read();
    let b = Store(d);
    let want: Vec<String> = photos.iter().map(hex::encode).collect();
    let mut out = Vec::new();
    for (id, _) in collages::all(&b)? {
        let Ok(c) = collages::read(&b, &id) else { continue };
        let gone = p.collage_entry(&id).is_some_and(|i: &Item| i.trashed.is_some());
        if gone || !c.photos().into_iter().any(|x| want.iter().any(|w| w == x)) { continue; }
        // that a Hidden one has it is not said while Hidden is closed
        if !open && p.collage_hidden(&b, &c)? { continue; }
        out.push(json!({ "id": id, "title": title(&c) }));
    }
    Ok(out)
}

pub(crate) fn read(d: &Device, id: &str, open: bool) -> Result<Collage, String> {
    let c = collages::read(&Store(d), id)?;
    From::new(d, open)?.may(&c).map_err(|_| "no such collage")?;
    Ok(c)
}

// the one the window names: the library's, or a shared album's
fn of(d: &Device, a: &Value, id: &str, open: bool) -> Result<Collage, String> {
    match a["together"].as_str() { Some(album) => together::read(d, album, id), None => read(d, id, open) }
}

/// One change that moves photos, `photos` those it brings.
pub(crate) fn change(from: &From, c: &mut Collage, what: &Change, photos: &[[u8; 32]]) -> Result<(), String> {
    let dates = from.dates(c);
    c.change(what, &from.fresh(photos)?, dates, now() as i64)
}

/// Kept, made from `was`; what another device did meanwhile is in the answer.
pub(crate) fn keep(d: &Device, id: &str, was: Option<&Collage>, mut c: Collage, now: i64) -> Result<Collage, String> {
    c.changed = now.max(was.map_or(0, |w| w.changed.saturating_add(1)));
    collages::save(&Store(d), id, was, &c)
}

/// The window's `photos` command, "collage..." and "sticker...".
pub fn asked(d: &Device, what: &str, a: &Value) -> Result<Value, String> {
    d.photos_unlocked()?;
    let open = d.hidden_open();
    let b = Store(d);
    let now = now() as i64;
    match what {
        "collages" => Ok(json!(list(d, open)?)),
        // those of a shared album: as last seen, and as they are
        "collagesTogether" => together::list(d, a["together"].as_str().ok_or("say which shared album")?, a["now"] == true),
        "collageParts" => Ok(json!({ "templates": templates(), "sizes": sizes() })),
        "collagesWith" => Ok(json!(having(d, &ids(&a["ids"])?, open)?)),
        "collageNew" => {
            let c = begin(&From::asked(d, a, open)?, &ids(&a["ids"])?, a["template"].as_str(), a["size"].as_str(), a["title"].as_str().unwrap_or_default())?;
            Ok(json!({ "id": collages::new_id()?, "collage": c }))
        }
        "collageOpen" => { let id = id_of(&a["id"])?; Ok(json!({ "id": id, "collage": of(d, a, id, open)? })) }
        "collageChange" => {
            let from = From::asked(d, a, open)?;
            let mut c: Collage = given(&a["collage"], "a collage")?;
            from.may(&c)?;
            let what: Change = given(&a["change"], "a change")?;
            change(&from, &mut c, &what, &ids(&a["ids"])?)?;
            Ok(json!({ "collage": c }))
        }
        // an older step of it with what others did since (collage/carry.js)
        "collageMend" => {
            let from = From::asked(d, a, open)?;
            let mut c: Collage = given(&a["collage"], "a collage")?;
            c.mend()?;
            from.may(&c)?;
            Ok(json!({ "collage": c }))
        }
        "collageSave" => {
            let from = From::asked(d, a, open)?;
            let c: Collage = given(&a["collage"], "a collage")?;
            from.may(&c)?;
            let was: Option<Collage> = if a["was"].is_null() { None } else { Some(given(&a["was"], "a collage")?) };
            if let Some(album) = a["together"].as_str() { return Ok(json!({ "collage": together::save(d, album, id_of(&a["id"])?, was.as_ref(), c)? })); }
            Ok(json!({ "collage": keep(d, id_of(&a["id"])?, was.as_ref(), c, now)? }))
        }
        "collageShow" => { let id = id_of(&a["id"])?; Ok(json!({ "entry": hex::encode(show(d, id, &read(d, id, open)?, open)?) })) }
        // one that is in the library goes to Trash as its picture does
        "collageRemove" => {
            let id = id_of(&a["id"])?;
            if let Some(album) = a["together"].as_str() { together::remove(d, album, id)?; return Ok(json!({ "ok": true })); }
            read(d, id, open)?;
            let p = library_of(d)?;
            let entry = p.read().collage_entry(id).map(|i| i.id);
            match entry {
                Some(e) => if let Some(e) = crate::photos_many::each(d, &p, crate::photos_many::What::Trash, &[e], now).error { return Err(e); },
                None => collages::remove(&b, id)?,
            }
            Ok(json!({ "ok": true }))
        }
        // what lies under a page, a photo with its edit, a thing put on it:
        // the same pixels a file of it has
        "collageGround" => {
            let from = From::asked(d, a, open)?;
            let page: Page = given(&a["page"], "a page")?;
            let n = |k: &str| a[k].as_u64().filter(|n| (1..=4096).contains(n)).map(|n| n as u32).ok_or("no such size");
            let (w, h) = (n("width")?, n("height")?);
            picture(&collage::draw_ground(&page, w, h, w.min(h) as f32, &from)?)
        }
        "collagePhoto" => {
            let from = From::asked(d, a, open)?;
            let t: Tile = given(&a["tile"], "a photo")?;
            let long = a["long"].as_u64().filter(|n| (1..=4096).contains(n)).ok_or("no such size")? as u32;
            picture(&collage::smaller(from.photo(&t, long)?, long))
        }
        // a photo of it with another edit, from the photo editor: its shape,
        // and where the eye goes, are that picture's
        "collageEdited" => {
            let from = From::asked(d, a, open)?;
            let t: Tile = given(&a["tile"], "a photo")?;
            if from.of.is_some() || t.kept.is_some() { return Err("this photo can't be edited here".into()); }
            let i = from.seen(&t)?.filter(|i| i.trashed.is_none()).ok_or("no such photo")?;
            let (w, h) = from.sized(i)?;
            if let Some(r) = &t.edit { r.check()?; }
            let (_, _, w, h) = t.edit.as_ref().map_or((0, 0, w, h), |r| r.frame(w, h));
            let mut t = Tile { w, h, view: None, faces: Vec::new(), ..t };
            let seen = collage::see(&*from.small(&t)?);
            (t.focus, t.score, t.color) = (seen.focus, seen.score, Some(seen.color));
            Ok(json!({ "tile": t }))
        }
        "collagePiece" => {
            let from = From::asked(d, a, open)?;
            let p: Piece = given(&a["piece"], "a thing put there")?;
            let side = a["side"].as_f64().filter(|s| (1.0..=8192.0).contains(s)).ok_or("no such size")? as f32;
            let g = p.draw(side, &from)?;
            if g.width == 0 || g.height == 0 { return Ok(json!({ "left": 0, "top": 0, "width": 0, "height": 0 })); }
            Ok(json!({ "left": g.left, "top": g.top, "width": g.width, "height": g.height, "png": B64.encode(collage::png_over(g.width, g.height, g.rgba)?) }))
        }
        // what of it plays, and a small video of a page to look at
        "collageMoves" if a["together"].is_string() => Ok(json!({ "moves": 0, "can": false })),
        "collageMoves" => { let (n, can) = film::moves(d, &given(&a["collage"], "a collage")?, open); Ok(json!({ "moves": n, "can": can })) }
        "collagePlay" => {
            let c: Collage = given(&a["collage"], "a collage")?;
            let page = c.pages.iter().position(|p| a["page"] == p.id.as_str()).ok_or("no such page")? as u64 + 1;
            Ok(json!({ "mp4": B64.encode(film::make(d, &c, film::Film { page: Some(page), music: None, small: true }, open)?) }))
        }
        // a small one of a page, as it is or as another template makes it
        "collagePreview" => {
            let from = From::asked(d, a, open)?;
            let mut c: Collage = given(&a["collage"], "a collage")?;
            from.may(&c)?;
            if !a["change"].is_null() { c.change(&given(&a["change"], "a change")?, &[], from.dates(&c), now)?; }
            let page = match a["page"].as_str() { Some(p) => c.pages.iter().find(|x| x.id == p), None => c.pages.first() }.ok_or("no such page")?;
            let width = a["width"].as_u64().filter(|n| (8..=1024).contains(n)).ok_or("no such size")? as u32;
            picture(&collage::draw(&c, page, width, false, &from)?)
        }
        "stickers" => Ok(own(d, open)),
        "stickerCut" => crate::photos_cutout::window(d, a, open),
        "stickerKeep" => {
            let png = B64.decode(a["picture"].as_str().unwrap_or_default()).map_err(|_| "no picture")?;
            Ok(json!(stickers::keep(&b, &png)?))
        }
        "stickerForget" => { stickers::forget(&b, a["id"].as_str().ok_or("say which")?)?; Ok(own(d, open)) }
        "stickerStyle" => { stickers::keep_style(&b, a["name"].as_str().unwrap_or_default(), &given::<Words>(&a["words"], "a style")?)?; Ok(own(d, open)) }
        _ => Err("no such thing to do".into()),
    }
}

/// The stickers that come with the app, and the person's own, with their text styles.
/// One cut out of a photo that is Hidden is there only while Hidden is open.
pub fn own(d: &Device, open: bool) -> Value {
    let mut k = stickers::read(&Store(d));
    match library_of(d) {
        Ok(p) => { let lib = p.read(); k.stickers.retain(|s| open || !crate::photos_cutout::hidden(&lib, s)); }
        Err(_) => k.stickers.clear(),
    }
    json!({ "sets": sets().iter().map(|s| json!({ "name": s.name, "set": s.set })).collect::<Vec<_>>(), "own": k.stickers, "styles": k.styles })
}

fn kind(a: &Value) -> Result<&'static str, String> {
    Ok(match a["as"].as_str().unwrap_or("jpeg") { "jpeg" | "jpg" => "jpg", "png" => "png", "pdf" => "pdf", "mp4" => "mp4", _ => return Err("a collage is saved as jpeg, png, pdf or mp4".into()) })
}

pub fn file_name(d: &Device, a: &Value) -> Result<String, String> {
    named_file(&of(d, a, id_of(&a["collage"])?, d.hidden_open())?, a)
}
fn named_file(c: &Collage, a: &Value) -> Result<String, String> {
    Ok(format!("{}{}.{}", title(c), a["page"].as_u64().filter(|_| c.pages.len() > 1).map_or(String::new(), |n| format!(" {n}")), kind(a)?))
}

/// It as a file: every page as a PDF, or one (`page`, from 1) as a picture.
pub fn file(d: &Device, a: &Value) -> Result<(String, Vec<u8>), String> { file_open(d, a, d.hidden_open()) }
pub(crate) fn file_open(d: &Device, a: &Value, open: bool) -> Result<(String, Vec<u8>), String> {
    let c = of(d, a, id_of(&a["collage"])?, open)?;
    if a["together"].is_string() && kind(a)? == "mp4" { return Err(film::STILL.into()); }
    if kind(a)? == "mp4" { return Ok((named_file(&c, a)?, film::make(d, &c, film::Film { page: a["page"].as_u64(), music: None, small: false }, open)?)); }
    Ok((named_file(&c, a)?, made_from(d, &c, kind(a)?, a["page"].as_u64(), &From::asked(d, a, open)?)?))
}

/// The same of a collage at hand.
pub fn made(d: &Device, c: &Collage, kind: &str, page: Option<u64>, open: bool) -> Result<Vec<u8>, String> {
    made_from(d, c, kind, page, &From::new(d, open)?)
}
fn made_from(d: &Device, c: &Collage, kind: &str, page: Option<u64>, from: &From) -> Result<Vec<u8>, String> {
    from.may(c)?;
    let (w, h) = c.size.pixels();
    // a strip for a chat may be longer than a file of a picture can be
    let by = (65_000.0 / f64::from(w.max(h))).min((MOST_PIXELS as f64 * 4.0 / (f64::from(w) * f64::from(h))).sqrt()).min(1.0);
    let width = (f64::from(w) * by).max(8.0) as u32;
    let dpi = (c.size.dots() * 25.4).round() as u16;
    let dpi = if dpi > 200 { dpi } else { 72 };
    if kind == "pdf" {
        let mut pages = Vec::new();
        for p in &c.pages {
            d.photos_unlocked()?;
            let img = collage::draw(c, p, width, true, from)?;
            pages.push((img.width(), img.height(), collage::jpeg(&img, 92, dpi)?));
        }
        return collage::pdf(title(c), &c.size, &pages);
    }
    let p = c.pages.get(page.unwrap_or(1).max(1) as usize - 1).ok_or("no such page")?;
    let img = collage::draw(c, p, width, false, from)?;
    if kind == "png" { collage::png(&img) } else { Ok(exif::with_taken(&collage::jpeg(&img, 92, dpi)?, c.made, 0)) }
}

/// The video, with a piece of music the person picked in the system's own dialog.
#[cfg(not(target_os = "android"))]
pub fn film_with(d: &Device, a: &Value, music: &std::path::Path) -> Result<Vec<u8>, String> {
    let c = read(d, id_of(&a["collage"])?, d.hidden_open())?;
    if std::fs::metadata(music).map_err(|e| e.to_string())?.len() > commonty_storage_ffmpeg::film::MUSIC_MOST as u64 { return Err("that music is too long for a video".into()); }
    let music = Some(std::fs::read(music).map_err(|e| e.to_string())?);
    film::make(d, &c, film::Film { page: a["page"].as_u64(), music, small: false }, d.hidden_open())
}

/// Every page as a picture of its own, into a folder the person picked.
/// Nothing there is written over. How many.
#[cfg(not(target_os = "android"))]
pub fn pages_to(d: &Device, a: &Value, folder: &std::path::Path) -> Result<usize, String> {
    let (c, from) = (of(d, a, id_of(&a["collage"])?, d.hidden_open())?, From::asked(d, a, d.hidden_open())?);
    let kind = kind(a)?;
    for n in 1..=c.pages.len() {
        d.photos_unlocked()?;
        crate::photos::save_new(folder, &format!("{} {n}.{kind}", title(&c)), &made_from(d, &c, kind, Some(n as u64), &from)?)?;
    }
    Ok(c.pages.len())
}
