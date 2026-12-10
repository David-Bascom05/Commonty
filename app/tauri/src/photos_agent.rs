//! Photos for programs on this computer (photos.md, Programs and services;
//! agent.md): the requests commonty_agent let through, answered within the
//! grant the person chose. A program reaches the whole library or only the
//! albums it was given, never Hidden or Trash; it adds only with "Read and
//! add". Everything here reads the library as the window does.
use crate::device::Device;
use crate::photos::{library_of, Store};
use commonty_agent::proto::{Grant, Request, Risk};
use commonty_agent::server::Reply;
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Given};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

type Key = [u8; 32];

/// Originals given out since the app unlocked: each thousand more asks
static ORIGINALS: AtomicU64 = AtomicU64::new(0);
const ASK_EVERY: u64 = 1000;
// a file read whole before it is added; larger ones stream in
const WHOLE: u64 = 256 << 20;

/// The app locked: the count starts again
pub(crate) fn forget() {
    ORIGINALS.store(0, Ordering::SeqCst);
}

fn id_of(s: &str) -> Result<Key, String> {
    commonty_photos_core::fingerprint::parse(s).ok_or_else(|| "not a photo's id".into())
}

// what the grant reaches: None the whole library (shown, not in Trash),
// else the photos of its albums
fn reach(lib: &commonty_photos_store::Photos, grant: &Grant) -> Option<BTreeSet<Key>> {
    let albums = grant.albums.as_ref()?;
    Some(lib.albums_shown(false).into_iter().filter(|(k, _, _)| albums.contains(k)).flat_map(|(_, _, items)| items).collect())
}

fn reached(lib: &commonty_photos_store::Photos, grant: &Grant, id: &Key) -> Option<Item> {
    let i = lib.get(id, false)?;
    if i.trashed.is_some() {
        return None;
    }
    match reach(lib, grant) {
        Some(set) if !set.contains(id) => None,
        _ => Some(i.clone()),
    }
}

fn album_ok(grant: &Grant, album: &str) -> Result<(), String> {
    match &grant.albums {
        Some(a) if !a.iter().any(|x| x == album) => Err("this program was not given that album".into()),
        _ => Ok(()),
    }
}

fn write_ok(grant: &Grant) -> Result<(), String> {
    if grant.write { Ok(()) } else { Err("this program may only read Photos".into()) }
}

fn view(i: &Item, albums: &[(String, String, Vec<Key>)]) -> Value {
    json!({
        "id": hex::encode(i.id), "taken": i.taken, "name": i.name, "kind": i.kind,
        "media": if i.media == 1 { "video" } else { "photo" }, "bytes": i.bytes,
        "width": i.width, "height": i.height, "favourite": i.favourite, "caption": i.caption,
        "camera": i.camera, "place": i.place.as_ref().map(|p| json!({ "lat": p.lat, "lon": p.lon })),
        "edited": i.edits.as_ref().is_some_and(|r| !r.is_empty()),
        "albums": albums.iter().filter(|(_, _, items)| items.contains(&i.id)).map(|(k, _, _)| k).collect::<Vec<_>>(),
    })
}

// the photos a list or an export picks, newest first
#[allow(clippy::too_many_arguments)]
fn pick(lib: &commonty_photos_store::Photos, grant: &Grant, favourites: bool, album: Option<&str>, from: Option<i64>, to: Option<i64>,
    text: Option<&str>, kind: Option<&str>) -> Result<Vec<Item>, String> {
    if let Some(a) = album { album_ok(grant, a)?; }
    let reach = reach(lib, grant);
    let albums = lib.albums_shown(false);
    let in_album: Option<BTreeSet<Key>> = match album {
        Some(a) => Some(albums.iter().find(|(k, _, _)| k == a).ok_or("no such album")?.2.iter().copied().collect()),
        None => None,
    };
    let words = text.map(|t| t.to_lowercase());
    let mut out: Vec<Item> = lib.library().items.values()
        .filter(|i| !i.hidden && i.trashed.is_none())
        .filter(|i| reach.as_ref().is_none_or(|r| r.contains(&i.id)))
        .filter(|i| in_album.as_ref().is_none_or(|r| r.contains(&i.id)))
        .filter(|i| !favourites || i.favourite)
        .filter(|i| from.is_none_or(|f| i.taken >= f) && to.is_none_or(|t| i.taken <= t))
        .filter(|i| match kind { Some("video") => i.media == 1, Some("photo") => i.media != 1, _ => true })
        .filter(|i| words.as_ref().is_none_or(|w| {
            [Some(&i.name), i.caption.as_ref(), i.camera.as_ref(), i.from.as_ref()].into_iter().flatten().any(|s| s.to_lowercase().contains(w.as_str()))
        }))
        .cloned().collect();
    out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
    Ok(out)
}

impl Device {
    /// The person's albums, to choose from when allowing a program Photos;
    /// none while Photos is not open here
    pub(crate) fn photos_album_names(&self) -> Vec<Value> {
        let Ok(p) = library_of(self) else { return Vec::new() };
        let lib = p.read().unwrap_or_else(|e| e.into_inner());
        lib.albums_shown(false).into_iter().map(|(k, name, items)| json!({ "id": k, "name": name, "count": items.len() })).collect()
    }

    /// A Photos request from a program, within `grant`
    pub(crate) fn photos_agent(&self, req: Request, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.photos_unlocked()?;
        let p = library_of(self)?;
        let b = Store(self);
        let now = crate::device::now() as i64;
        let adding = matches!(req, Request::PhotosAlbumAdd { .. });
        match req {
            Request::PhotosList { view: v, album, from, to, text, kind, limit, after } => {
                let lib = p.read().unwrap_or_else(|e| e.into_inner());
                let all = pick(&lib, grant, v.as_deref() == Some("favourites"), album.as_deref(), from, to, text.as_deref(), kind.as_deref())?;
                let start = match after {
                    Some(a) => all.iter().position(|i| hex::encode(i.id) == a).map_or(all.len(), |n| n + 1),
                    None => 0,
                };
                let limit = limit.unwrap_or(100) as usize;
                let albums = lib.albums_shown(false);
                let page: Vec<Value> = all.iter().skip(start).take(limit).map(|i| view(i, &albums)).collect();
                Ok(Reply::Json(json!({ "photos": page, "more": all.len() > start + limit })))
            }
            Request::PhotosGet { id, what } => {
                let i = id_of(&id)?;
                let lib = p.read().unwrap_or_else(|e| e.into_inner());
                let item = reached(&lib, grant, &i).ok_or("no such photo")?;
                let bytes = match what.as_str() {
                    "screen" => lib.image(&b, Size::Screen, &i, false)?,
                    "grid" => lib.image(&b, Size::Grid2x, &i, false)?,
                    _ => {
                        // each thousand originals more in a sitting asks first
                        let n = ORIGINALS.fetch_add(1, Ordering::SeqCst) + 1;
                        if n > ASK_EVERY && n % ASK_EVERY == 1 && !confirm(Risk::ExportPhotos { count: ASK_EVERY })? {
                            ORIGINALS.fetch_sub(1, Ordering::SeqCst);
                            return Err("not done: you said no in the Commonty app".into());
                        }
                        let original = lib.original(&b, &i, false)?;
                        match (&what[..], &item.edits) {
                            ("edited", Some(r)) if !r.is_empty() && item.media != 1 => commonty_photos_render::edited(&original, r)?,
                            _ => original,
                        }
                    }
                };
                let edited = what == "edited" && item.edits.as_ref().is_some_and(|r| !r.is_empty());
                let name = if edited { format!("{}-edited.jpg", item.name.rsplit_once('.').map_or(item.name.as_str(), |(n, _)| n)) } else { item.name.clone() };
                let size = bytes.len();
                Ok(Reply::Then(json!({ "size": size, "name": name, "taken": item.taken }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]))
            }
            Request::PhotosImport { name, size, taken, place, caption, album } => {
                write_ok(grant)?;
                match (&grant.albums, &album) {
                    (Some(_), None) => return Err("this program adds only to the albums it was given: say which".into()),
                    (_, Some(a)) => album_ok(grant, a)?,
                    _ => {}
                }
                let file = input.ok_or("no bytes came")?;
                let place = place.as_deref().and_then(|p| p.split_once(',')).and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)));
                let given = Given { taken, place, caption, favourite: false };
                let up = |bytes: Vec<u8>| Upload { name: name.clone(), bytes, from: Some("a program".into()), modified: now, given: given.clone() };
                let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
                if let Some(a) = &album {
                    if !lib.albums_shown(false).iter().any(|(k, _, _)| k == a) { return Err("no such album".into()); }
                }
                let added = if size > WHOLE {
                    let path = file.to_path_buf();
                    let open = move || std::fs::File::open(&path).map(|f| Box::new(f) as Box<dyn Read>);
                    lib.add_big(&b, &open, up(Vec::new()), now)?
                } else {
                    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
                    lib.add(&b, vec![up(bytes)], now)?.into_iter().next().ok_or("nothing was added")?
                };
                let (id, shared) = match added {
                    Added::Entry { id, shared } => (id, shared),
                    Added::Failed(e) => return Err(e),
                };
                if let Some(a) = album {
                    lib.album(&b, &a, |l| l.album_add(&a, &[id]))?;
                }
                Ok(Reply::Json(json!({ "id": hex::encode(id), "already": shared })))
            }
            Request::PhotosExport { album, from, to, text, .. } => {
                let lib = p.read().unwrap_or_else(|e| e.into_inner());
                let ids: Vec<String> = pick(&lib, grant, false, album.as_deref(), from, to, text.as_deref(), None)?.iter().map(|i| hex::encode(i.id)).collect();
                Ok(Reply::Json(json!({ "ids": ids })))
            }
            Request::PhotosAlbums => {
                let lib = p.read().unwrap_or_else(|e| e.into_inner());
                let list: Vec<Value> = lib.albums_shown(false).into_iter()
                    .filter(|(k, _, _)| grant.albums.as_ref().is_none_or(|a| a.contains(k)))
                    .map(|(k, name, items)| json!({ "id": k, "name": name, "count": items.len() })).collect();
                Ok(Reply::Json(json!(list)))
            }
            Request::PhotosAlbumAdd { album, ids } | Request::PhotosAlbumRemove { album, ids } => {
                write_ok(grant)?;
                album_ok(grant, &album)?;
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
                // only photos it reaches: a program given albums moves only their own
                for k in &keys {
                    if reached(&lib, grant, k).is_none() { return Err("no such photo".into()); }
                }
                if adding {
                    lib.album(&b, &album, |l| l.album_add(&album, &keys))?;
                } else {
                    lib.album(&b, &album, |l| l.album_remove(&album, &keys))?;
                }
                Ok(Reply::Json(json!({ "ok": true })))
            }
            Request::PhotosTrash { ids } => {
                write_ok(grant)?;
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
                for k in &keys {
                    if reached(&lib, grant, k).is_none() { return Err("no such photo".into()); }
                }
                for k in &keys {
                    lib.change(&b, k, now, |l| l.trash(k, now))?;
                }
                Ok(Reply::Json(json!({ "trashed": keys.len() })))
            }
            _ => Err("not a Photos request".into()),
        }
    }
}

