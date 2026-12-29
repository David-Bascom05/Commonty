//! What a link to photos or an album shows to people without Commonty
//! (links.md, Photos): each photo as the person sees it, with its edits, and
//! never where it was taken. The library's own files and keys stay here. An
//! album shared in an organisation has a link from whoever manages it: they
//! already say who sees it.
use crate::photos::{edited_name, library_now, library_of, whole_edit, Store};
use crate::photos_albums::PhotosAlbumsExt;
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Made, Want};
use commonty_photos_core::index::civil;
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_core::{fingerprint, whereabouts};
use commonty_photos_store::library::{read_original, Photos, MOST_READ};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Id = [u8; 32];

/// The page's names for a photo's smaller pictures, beside its `whole`.
const TILE: &str = "tile";
const SCREEN: &str = "screen";
/// A video's index is read whole to take the place out of it.
const MOST_INDEX: u64 = 64 << 20;

/// `from`: `album/<id>`, `shared/<album>`, or `photo/<id>` for each.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    if let [one] = from {
        if let Some(album) = one.strip_prefix("shared/") {
            return shared(device, album);
        }
    }
    let shared = library_now(device)?;
    let lib = shared.read();
    let (mut title, mut ids): (String, Vec<Id>) = (String::new(), Vec::new());
    for f in from {
        if let Some(album) = f.strip_prefix("album/") {
            // an album that is deleted shows nothing; its photos stay
            if let Some(a) = lib.library().albums.get(album) {
                title = a.name.clone();
                ids.extend(&a.items);
            }
        } else {
            ids.push(f.strip_prefix("photo/").and_then(fingerprint::parse).ok_or("say which photos")?);
        }
    }
    let mut seen = BTreeSet::new();
    // hidden and deleted ones are in no link, whatever else is open here
    let mut items: Vec<&Item> = ids.iter().filter(|i| seen.insert(**i)).filter_map(|i| lib.get(i, false)).filter(|i| i.trashed.is_none() && !i.hidden).collect();
    if title.is_empty() {
        title = match &items[..] {
            [one] => one.name.clone(),
            all => format!("{} photos", all.len()),
        };
    }
    items.sort_by(|a, b| a.taken.cmp(&b.taken).then(a.id.cmp(&b.id)));
    let mut names = BTreeSet::new();
    Ok((title, items.into_iter().map(|i| want(&lib, i, &mut names)).collect()))
}

/// An album shared in an organisation. The person's own photos in it go as
/// from their library, with their edits and not when hidden or deleted there;
/// everyone else's as they were added.
fn shared(device: &Device, album: &str) -> Result<(String, Vec<Want>), String> {
    let v = device.shared_for_link(album)?;
    let title = v["name"].as_str().unwrap_or("Album").to_string();
    if v["canManage"] != true {
        return Ok((title, Vec::new()));
    }
    let entries: Vec<&Value> = v["entries"].as_array().into_iter().flatten().collect();
    let theirs = |e: &&&Value| e["mine"] != true;
    let ids: Vec<&str> = entries.iter().filter(theirs).filter(|e| e["media"] == 1).filter_map(|e| e["id"].as_str()).collect();
    let sizes = sizes(device, album, &ids);
    let lib = library_now(device)?;
    let lib = lib.read();
    let mut all: Vec<(i64, Id, &Value)> = entries.into_iter().filter_map(|e| Some((e["taken"].as_i64()?, e["id"].as_str().and_then(fingerprint::parse)?, e))).collect();
    all.sort_by_key(|(taken, id, _)| (*taken, *id));
    let mut names = BTreeSet::new();
    let wants = all.into_iter().filter_map(|(_, id, e)| match e["mine"] == true {
        true => lib.get(&id, false).filter(|i| i.trashed.is_none() && !i.hidden).map(|i| want(&lib, i, &mut names)),
        false => Some(theirs_as_given(album, e, sizes.get(e["id"].as_str()?).cloned(), &mut names)),
    });
    Ok((title, wants.collect()))
}

/// How long each of these videos is, or why it is not known: a few asked side
/// by side the first time. Where none answers the rest is not asked now.
fn sizes(device: &Device, album: &str, ids: &[&str]) -> BTreeMap<String, Result<u64, String>> {
    let began = Instant::now();
    let mut out = BTreeMap::new();
    for some in ids.chunks(8) {
        let got: Vec<Result<u64, String>> = std::thread::scope(|s| {
            let asked: Vec<_> = some.iter().map(|id| s.spawn(|| device.shared_video_size(album, id))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("a video could not be read".into()))).collect()
        });
        let none = got.iter().all(Result::is_err) && began.elapsed() > Duration::from_secs(20);
        out.extend(some.iter().map(|id| id.to_string()).zip(got));
        if none {
            break;
        }
    }
    for id in ids {
        out.entry(id.to_string()).or_insert_with(|| Err("a video could not be read".into()));
    }
    out
}

/// Another member's photo. An entry has no name: it is called by when it was
/// taken. What it says of itself is a member's word and goes no further than
/// these numbers and one of these endings.
fn theirs_as_given(album: &str, e: &Value, size: Option<Result<u64, String>>, names: &mut BTreeSet<String>) -> Want {
    let (album, id) = (album.to_string(), e["id"].as_str().unwrap_or_default().to_string());
    let kind = e["kind"].as_str().unwrap_or_default().to_ascii_lowercase();
    let n = |k: &str| e[k].as_i64().unwrap_or(0);
    let at = n("taken").saturating_add(n("offset") * 60).clamp(-5_000_000_000, 250_000_000_000);
    let ((y, m, d), s) = (civil(at.div_euclid(86_400)), at.rem_euclid(86_400));
    let taken = format!("{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}", s / 3600, s / 60 % 60, s % 60);
    let version = format!("{id}.shared.1");
    let thing = Some(id.clone());
    let mut about = json!({ "w": n("width"), "h": n("height") });
    let part = move |album: &str, id: &str, what: &str| format!("{album}/{what}/{id}");
    let tile = e["tile"].as_str().map(|t| part(&album, &format!("{id}-{t}"), "t"));
    let small = move |d: &Device| -> Result<Made, String> { tile.iter().map(|t| Ok((TILE.to_string(), nowhere(d.photo_shared_bytes(t)?)?))).collect() };
    if let Some(size) = size {
        about["length"] = json!(n("duration"));
        let end = ["mp4", "mov", "m4v", "webm", "mkv", "avi"].into_iter().find(|x| *x == kind).unwrap_or("mp4");
        // named to the person by the links, and nothing else waits for it
        let size = match size {
            Ok(n) => n,
            Err(e) => return Want { name: free(format!("{taken}.{end}"), names), version, thing: thing.clone(), size: 0, about, from: From::Made(Box::new(move |_| Err(e.clone()))) },
        };
        let (index, at) = (Arc::new(Mutex::new(None)), part(&album, &id, "m"));
        let read = move |d: &Device, from: u64, to: u64| {
            film(&index, size, &|from, len| {
                let got = d.shared_video(&at, from, len)?;
                if got.total == size { Ok(got.bytes) } else { Err("it changed meanwhile".into()) }
            }, from, to)
        };
        return Want { name: free(format!("{taken}.{end}"), names), version, thing: thing.clone(), size, about, from: From::Read(Box::new(read), Box::new(small)) };
    }
    let end = match kind.as_str() {
        "jpg" | "jpeg" => Some("jpg"),
        k => ["png", "webp", "gif", "avif", "heic", "heif"].into_iter().find(|x| *x == k),
    };
    let from = From::Made(Box::new(move |d| {
        let screen = nowhere(d.photo_shared_bytes(&part(&album, &id, "s"))?)?;
        // what a browser cannot open is given as the picture made of it
        let whole = match end {
            Some(_) => nowhere(d.photo_shared_bytes(&part(&album, &id, "o"))?)?,
            None => screen.clone(),
        };
        let mut made = vec![(commonty_app_device::links::WHOLE.to_string(), whole), (SCREEN.into(), screen)];
        made.extend(small(d)?);
        Ok(made)
    }));
    // about what a photo is, until it is made
    Want { name: free(format!("{taken}.{}", end.unwrap_or("jpg")), names), version, thing: thing.clone(), size: 3 << 20, about, from }
}

/// A photo without its place, or an error.
fn nowhere(mut b: Vec<u8>) -> Result<Vec<u8>, String> {
    whereabouts::blank(&mut b);
    if whereabouts::says_where(&b) {
        return Err("where a photo was taken could not be taken out".into());
    }
    Ok(b)
}

/// A photo as it is given: `None` as it was taken, else which edits it shows.
fn edit_of(i: &Item) -> Option<i64> {
    i.edits.as_ref().filter(|r| i.media != 1 && !r.is_empty()).map(|_| i.changed)
}

/// What a browser cannot open, a raw file or one unknown here, is given as the
/// picture made of it.
fn as_picture(i: &Item) -> bool {
    i.media != 1 && !["jpeg", "png", "webp", "gif", "avif", "heic", "heif"].contains(&kind(i).as_str())
}

fn kind(i: &Item) -> String {
    let end = i.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if end == "jpg" { "jpeg".into() } else { end }
}

fn want(lib: &Photos, i: &Item, names: &mut BTreeSet<String>) -> Want {
    let (id, edit) = (i.id, edit_of(i));
    let name = match edit {
        Some(_) => edited_name(&i.name),
        None if as_picture(i) => format!("{}.jpg", i.name.rsplit_once('.').map_or(i.name.as_str(), |(n, _)| n)),
        None => i.name.clone(),
    };
    let (_, _, w, h) = i.edits.as_ref().filter(|_| edit.is_some()).map_or((0, 0, i.width, i.height), |r| r.frame(i.width, i.height));
    let mut about = json!({ "w": w, "h": h });
    if i.media == 1 {
        about["length"] = json!(i.duration_ms);
    }
    let tile = lib.has_tile(&i.id);
    let small = move |d: &Device| -> Result<Made, String> { if tile { Ok(vec![(TILE.into(), picture(d, &id, edit, Size::Grid2x)?)]) } else { Ok(Vec::new()) } };
    let from = if i.media == 1 {
        let index = Arc::new(Mutex::new(None));
        From::Read(Box::new(move |d, from, to| video(d, &id, &index, from, to)), Box::new(small))
    } else {
        From::Made(Box::new(move |d| {
            let mut made = vec![(commonty_app_device::links::WHOLE.to_string(), whole(d, &id, edit)?)];
            // what a browser shows at once, and all it can show of a HEIC
            if tile {
                made.push((SCREEN.into(), picture(d, &id, edit, Size::Screen)?));
            }
            made.extend(small(d)?);
            Ok(made)
        }))
    };
    // the number at the end: how a photo is made ready for a link. Another way
    // is another version
    Want { name: free(name, names), version: format!("{}.{}.1", hex::encode(id), edit.unwrap_or(0)), thing: Some(hex::encode(id)), size: i.bytes, about, from }
}

/// `IMG_1.jpg` twice in one album is two photos.
fn free(name: String, taken: &mut BTreeSet<String>) -> String {
    let name = name.replace(['/', '\\'], "_");
    let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
    let free = std::iter::once(name.clone()).chain((2..).map(|n| format!("{stem} ({n}){end}"))).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or(name);
    taken.insert(free.to_lowercase());
    free
}

/// The photo, if it still is what was to be given.
fn still(d: &Device, id: &Id, edit: Option<i64>) -> Result<Item, String> {
    let lib = library_of(d)?;
    let item = lib.read().get(id, false).filter(|i| i.trashed.is_none() && !i.hidden && edit_of(i) == edit).cloned();
    item.ok_or_else(|| "it changed meanwhile".into())
}

/// A small picture of it, edits drawn. Where they cannot be, an error: what is
/// blurred is never given without the blur.
fn picture(d: &Device, id: &Id, edit: Option<i64>, size: Size) -> Result<Vec<u8>, String> {
    let item = still(d, id, edit)?;
    let edits = whole_edit(d, &item)?;
    if edits.is_some() != edit.is_some() {
        return Err("it changed meanwhile".into());
    }
    let plain = library_of(d)?.read().image(&Store(d), if edits.is_some() { Size::Screen } else { size }, id, false)?;
    let Some(r) = edits else { return Ok(plain) };
    let drawn = commonty_photos_render::edited(&plain, &r)?;
    if size == Size::Screen { Ok(drawn) } else { commonty_photos_render::fit(&drawn, size.pixels(), size.pixels()) }
}

fn whole(d: &Device, id: &Id, edit: Option<i64>) -> Result<Vec<u8>, String> {
    let item = still(d, id, edit)?;
    let edits = whole_edit(d, &item)?;
    if edits.is_some() != edit.is_some() {
        return Err("it changed meanwhile".into());
    }
    if edits.is_none() && as_picture(&item) {
        return picture(d, id, edit, Size::Screen);
    }
    // read with the library let go: it may come from a box
    let at = library_of(d)?.read().original_at(id, false)?;
    let mut out = read_original(&Store(d), &at)?;
    if let Some(r) = edits {
        // one this device cannot draw at its full size: its screen picture can be
        out = match commonty_photos_render::edited(&out, &r) {
            Ok(drawn) => drawn,
            Err(_) => picture(d, id, edit, Size::Screen)?,
        };
    }
    nowhere(out).map_err(|e| format!("{}: {e}", item.name))
}

type Index = Arc<Mutex<Option<(u64, Vec<u8>)>>>;

/// A part of a video, its index without the place.
fn video(d: &Device, id: &Id, index: &Index, from: u64, to: u64) -> Result<Vec<u8>, String> {
    still(d, id, None)?;
    let total = library_of(d)?.read().get(id, false).ok_or("no such video")?.bytes;
    film(index, total, &|at, len| Ok(library_of(d)?.read().video_range(&Store(d), id, false, at, len)?.0), from, to)
}

/// The same of any video, `part` reading from a byte on, at most so many.
fn film(index: &Index, total: u64, part: &dyn Fn(u64, u64) -> Result<Vec<u8>, String>, from: u64, to: u64) -> Result<Vec<u8>, String> {
    let read = |from: u64, to: u64| -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity((to - from) as usize);
        while from + (out.len() as u64) < to {
            let at = from + out.len() as u64;
            let bytes = part(at, (to - at).min(MOST_READ))?;
            if bytes.is_empty() {
                return Err("the video is cut short".into());
            }
            out.extend(bytes);
        }
        Ok(out)
    };
    let mut index = index.lock().unwrap_or_else(|p| p.into_inner());
    if index.is_none() {
        *index = Some(blanked(total, &read)?);
    }
    let mut out = read(from, to)?;
    if let Some((at, blank)) = &*index {
        let (a, b) = (from.max(*at), to.min(at + blank.len() as u64));
        if a < b {
            out[(a - from) as usize..(b - from) as usize].copy_from_slice(&blank[(a - at) as usize..(b - at) as usize]);
        }
    }
    Ok(out)
}

/// A video's index, wherever it is, and where; none of one that has none.
fn blanked(total: u64, read: &dyn Fn(u64, u64) -> Result<Vec<u8>, String>) -> Result<(u64, Vec<u8>), String> {
    let mut at = 0;
    for _ in 0..10_000 {
        if at + 16 > total {
            break;
        }
        let h = read(at, at + 16)?;
        let n = |a: usize, b: usize| h[a..b].iter().fold(0u64, |x, v| (x << 8) | u64::from(*v));
        let len = match n(0, 4) {
            0 => total - at,
            1 => n(8, 16),
            n => n,
        };
        if &h[4..8] == b"moov" {
            if len > MOST_INDEX || at + len > total {
                return Err("a video whose index cannot be read".into());
            }
            let mut moov = read(at, at + len)?;
            whereabouts::index(&mut moov);
            return Ok((at, moov));
        }
        if len < 8 {
            break;
        }
        at = at.saturating_add(len);
    }
    Ok((0, Vec::new()))
}
