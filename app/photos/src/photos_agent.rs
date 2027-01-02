//! Photos for programs on this computer (photos.md, Programs and services;
//! agent.md): the requests commonty_agent let through, answered within the
//! grant the person chose. A program reaches the whole library or only the
//! albums it was given, never Hidden or Trash; it adds only with "Read and
//! add", and edits only with "Edit photos". Everything here reads the library as the window does.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_shared_take::picked::Picked;
use crate::photos::{library_of, Store};
use commonty_agent::proto::{Grant, LookChange, Request, Risk};
use commonty_agent::server::Reply;
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_store::library::{Upload, BIG};
use crate::photos::Bring;
use crate::photos_many::{self, What};
use crate::photos_select::{select, selected, By};
use commonty_photos_store::{Added, Given};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::collections::HashMap;
use commonty_app_device::sitting::{OfSitting, Sitting};
use std::sync::{Arc, Condvar, Mutex};

type Key = [u8; 32];

const ASK_EVERY: u64 = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asking {
    #[default]
    Open,
    // one question about more is up: every original waits on its answer
    Pending,
    // the person said no: no more originals until the program is allowed again
    Denied,
}

#[derive(Default)]
struct Count {
    served: u64,
    allowed: u64,
    state: Asking,
}

/// Originals each program was given in this sitting, or photos it edited:
/// past each thousand, one question, and every request for one waits on it; a
/// Deny holds until the program is allowed Photos again or the app locks
#[derive(Default)]
pub struct Originals {
    // they are edits that are counted
    edits: bool,
    counts: Mutex<HashMap<String, Count>>,
    answered: Condvar,
}

impl Originals {
    /// One more original for `program`, asking first when it is past what
    /// was allowed. Refused while a Deny holds
    pub fn take(&self, program: &str, every: u64, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<(), String> {
        let mut m = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let c = m.entry(program.to_string()).or_insert_with(|| Count { allowed: every, ..Count::default() });
            match c.state {
                Asking::Denied => return Err(format!("not done: you said no to more {} in the Commonty app", if self.edits { "edits" } else { "originals" })),
                Asking::Pending => {
                    m = self.answered.wait(m).unwrap_or_else(|e| e.into_inner());
                }
                Asking::Open if c.served < c.allowed => {
                    c.served += 1;
                    return Ok(());
                }
                Asking::Open => {
                    c.state = Asking::Pending;
                    drop(m);
                    let yes = confirm(if self.edits { Risk::EditPhotos { count: every } } else { Risk::ExportPhotos { count: every } });
                    m = self.counts.lock().unwrap_or_else(|e| e.into_inner());
                    let c = m.entry(program.to_string()).or_default();
                    match yes {
                        Ok(true) => {
                            c.allowed += every;
                            c.state = Asking::Open;
                        }
                        Ok(false) | Err(_) => c.state = Asking::Denied,
                    }
                    self.answered.notify_all();
                    yes?;
                }
            }
        }
    }

    /// Allowed Photos again: its count starts again
    pub fn allowed(&self, program: &str) {
        self.counts.lock().unwrap_or_else(|e| e.into_inner()).remove(program);
        self.answered.notify_all();
    }

    fn clear(&self) {
        self.counts.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.answered.notify_all();
    }
}

struct Counts { originals: Arc<Originals>, edits: Arc<Originals> }
impl Default for Counts {
    fn default() -> Self { Counts { originals: Arc::default(), edits: Arc::new(Originals { edits: true, ..Originals::default() }) } }
}
impl OfSitting for Counts {
    const APP: &'static str = "photos";
}
impl Drop for Counts {
    // what waits for an answer waits no more
    fn drop(&mut self) { self.originals.clear(); self.edits.clear(); }
}

/// The counts of a sitting: each starts again after a lock
pub fn originals(s: &Sitting) -> Option<Arc<Originals>> { s.memory(|c: &mut Counts| c.originals.clone()) }
fn edits(s: &Sitting) -> Option<Arc<Originals>> { s.memory(|c: &mut Counts| c.edits.clone()) }
/// A program allowed Photos again: both its counts start again
pub fn allowed(s: &Sitting, program: &str) {
    for c in [originals(s), edits(s)].into_iter().flatten() { c.allowed(program); }
}

pub(crate) fn id_of(s: &str) -> Result<Key, String> {
    commonty_photos_core::fingerprint::parse(s).ok_or_else(|| "not a photo's id".into())
}

// what the grant reaches: None the whole library (shown, not in Trash),
// else the photos of its albums
pub(crate) fn reach(lib: &commonty_photos_store::Photos, grant: &Grant) -> Option<BTreeSet<Key>> {
    let albums = grant.albums.as_ref()?;
    Some(lib.albums_shown(false).into_iter().filter(|(k, _, _)| albums.contains(k)).flat_map(|(_, _, items)| items).collect())
}

pub(crate) fn reached(lib: &commonty_photos_store::Photos, grant: &Grant, id: &Key) -> Option<Item> {
    let i = lib.get(id, false)?;
    if i.trashed.is_some() {
        return None;
    }
    match reach(lib, grant) {
        Some(set) if !set.contains(id) => None,
        _ => Some(i.clone()),
    }
}

// What each program moved to Trash in this sitting: it may
// take just that back, by when: one the person put there again is theirs
#[derive(Default)]
struct Trashed(HashMap<String, HashMap<Key, i64>>);
impl OfSitting for Trashed {
    const APP: &'static str = "photos";
}

fn done(did: photos_many::Did) -> Result<Reply, String> {
    did.error.map_or_else(|| Ok(Reply::Json(json!({ "changed": did.changed.len() }))), Err)
}

fn album_ok(grant: &Grant, album: &str) -> Result<(), String> {
    match &grant.albums {
        Some(a) if !a.iter().any(|x| x == album) => Err("this program was not given that album".into()),
        _ => Ok(()),
    }
}

pub(crate) fn write_ok(grant: &Grant) -> Result<(), String> {
    if grant.write { Ok(()) } else { Err("this program may only read Photos".into()) }
}

fn edit_ok(grant: &Grant) -> Result<(), String> {
    if grant.edit { Ok(()) } else { Err("this program may not edit photos".into()) }
}

// the edit a photo shows, by its number: 0 as it was taken
fn edit_of(i: &Item) -> i64 { crate::photos::shown_as(i).unwrap_or(0) }

// what a tool may look at: the screen's picture, read once it is asked for
pub(crate) struct Screen<'a> { by: By, lib: &'a commonty_photos_store::Photos, b: Store<'a>, grant: &'a Grant, id: Key, picture: std::cell::OnceCell<Result<commonty_photos_render::RgbImage, String>> }
impl<'a> Screen<'a> {
    pub(crate) fn of(lib: &'a commonty_photos_store::Photos, b: Store<'a>, grant: &'a Grant, id: Key) -> Self { Self { by: By::Program(String::new()), lib, b, grant, id, picture: std::cell::OnceCell::new() } }
    fn bytes(&self) -> Result<Vec<u8>, String> { self.lib.image(&self.b, Size::Screen, &self.id, false) }
}
impl commonty_photos_render::ask::Seen for Screen<'_> {
    fn picture(&self) -> Result<&commonty_photos_render::RgbImage, String> {
        self.picture.get_or_init(|| commonty_photos_render::source(&self.bytes()?)).as_ref().map_err(Clone::clone)
    }
    fn size(&self) -> Result<(u32, u32), String> { self.lib.get(&self.id, false).map(|i| (i.width, i.height)).ok_or_else(|| "no such photo".into()) }
    fn sticker(&self, of: &str) -> Result<(), String> { crate::photos_cutout::reached(self.b.0, self.lib, self.grant, of) }
    fn selected(&self, id: &str) -> Result<commonty_photos_select::Mask, String> { crate::photos_select::selected(self.b.0, &self.by, &self.id, id) }
    fn look(&self, name: &str) -> Result<commonty_photos_core::recipe::Recipe, String> { commonty_photos_store::looks::read(&self.b).find(name).map(|l| l.edit()) }
    // only one it reaches, never Hidden or Trash: nothing else is said of it
    fn edit(&self, id: &str) -> Result<commonty_photos_core::recipe::Recipe, String> {
        let item = reached(self.lib, self.grant, &id_of(id)?).filter(|i| i.media != 1).ok_or("no such photo")?;
        Ok(commonty_photos_store::marks::read(&self.b, &item)?.edits.unwrap_or_default())
    }
    fn people(&self) -> Result<Vec<commonty_photos_core::found::Person>, String> { Ok(crate::photos_portrait::people(self.b.0, &self.id, false)?.people.clone()) }
    fn people_of(&self, id: &str) -> Result<Vec<commonty_photos_core::found::Person>, String> { crate::photos_portrait::people_in(self.b.0, &self.other(id)?) }
    fn other(&self, id: &str) -> Result<commonty_photos_render::RgbImage, String> {
        let item = reached(self.lib, self.grant, &id_of(id)?).filter(|i| i.media != 1).ok_or("no such photo")?;
        let edit = commonty_photos_store::marks::read(&self.b, &item)?.edits.unwrap_or_default();
        commonty_photos_render::drawn_with(&self.lib.image(&self.b, Size::Screen, &item.id, false)?, &edit, Some((item.width, item.height)), &commonty_photos_store::stickers::On { b: &self.b, shelf: self.b.0 })
    }
}

// the editor's: the same tools on the edit it is at, its selections its own
pub(crate) fn ask_window(device: &Device, id: &Key, hidden: bool, r: &mut commonty_photos_core::recipe::Recipe, tools: &serde_json::Map<String, Value>) -> Result<serde_json::Map<String, Value>, String> {
    struct Window<'a> { device: &'a Device, id: Key, picture: commonty_photos_render::RgbImage }
    impl commonty_photos_render::ask::Seen for Window<'_> {
        fn picture(&self) -> Result<&commonty_photos_render::RgbImage, String> { Ok(&self.picture) }
        fn selected(&self, id: &str) -> Result<commonty_photos_select::Mask, String> { crate::photos_select::selected(self.device, &By::Window, &self.id, id) }
        // never one in Hidden or Trash: the edit keeps it, and is seen where they are not
        fn other(&self, id: &str) -> Result<commonty_photos_render::RgbImage, String> {
            let (p, id, b) = (library_of(self.device)?, id_of(id)?, Store(self.device));
            let lib = p.read();
            let item = lib.get(&id, false).filter(|i| i.media != 1 && i.trashed.is_none()).ok_or("no such photo")?;
            let edit = commonty_photos_store::marks::read(&b, item)?.edits.unwrap_or_default();
            commonty_photos_render::drawn(&lib.image(&b, Size::Screen, &id, false)?, &edit, Some((item.width, item.height)))
        }
    }
    let bytes = library_of(device)?.read().image(&Store(device), Size::Screen, id, hidden)?;
    let w = Window { device, id: *id, picture: commonty_photos_render::source(&bytes)? };
    commonty_photos_render::ask::ask(r, tools, &w)
}

// the same edit on many photos, each saved as a new copy, so that what it did
// is undone by taking those away. None is begun unless all may be edited; what
// fails after that is said beside what was made
fn many(device: &Device, p: &commonty_photos_store::Shared, grant: &Grant, e: &commonty_agent::proto::PhotosEdit, counted: &mut dyn FnMut() -> Result<(), String>) -> Result<Value, String> {
    let mut ids = Vec::new();
    for id in &e.ids { let id = id_of(id)?; if !ids.contains(&id) { ids.push(id); } }
    let b = Store(device);
    let to = |id: &Key| -> Result<commonty_photos_core::recipe::Recipe, String> {
        let lib = p.read();
        let item = reached(&lib, grant, id).ok_or("no such photo")?;
        if item.media == 1 { return Err("a video has no edits here".into()); }
        let mut to = commonty_photos_store::marks::read(&b, &item)?.edits.unwrap_or_default();
        let screen = Screen::of(&lib, Store(device), grant, *id);
        commonty_photos_render::ask::ask(&mut to, &e.tools, &screen)?;
        if to.is_empty() { return Err("nothing is left of its edits".into()); }
        Ok(to)
    };
    {
        let lib = p.read();
        if ids.iter().any(|id| reached(&lib, grant, id).is_none_or(|i| i.media == 1)) { return Err("no such photo, or a video".into()); }
    }
    // what is asked wrongly is wrong of all of them
    to(&ids[0])?;
    for _ in &ids { counted()?; }
    let (mut copies, mut failed) = (Vec::new(), Vec::new());
    for id in &ids {
        match to(id).and_then(|r| crate::photos_saved::copy(device, id, &r, e.album().map(String::from).as_slice(), false)) {
            Ok(mut said) => { said["of"] = json!(hex::encode(id)); copies.push(said); }
            Err(why) => failed.push(json!({ "of": hex::encode(id), "why": why })),
        }
    }
    Ok(json!({ "copies": copies, "failed": failed }))
}

fn people_ok(grant: &Grant) -> Result<(), String> {
    if grant.people { Ok(()) } else { Err("this program was not given the names of people".into()) }
}

pub(crate) fn view(i: &Item, albums: &[(String, String, Vec<Key>)]) -> Value {
    let when = commonty_photos_core::dates::date(i);
    json!({
        "id": hex::encode(i.id), "taken": i.taken, "name": i.name, "kind": i.kind,
        "media": if i.media == 1 { "video" } else { "photo" }, "bytes": i.bytes,
        "width": i.width, "height": i.height, "favourite": i.favourite, "archived": i.archived(), "caption": i.caption,
        "date": commonty_photos_core::dates::words(&when), "sure": when.sure.name(), "offset": when.offset,
        "camera": i.camera, "place": i.place.as_ref().map(|p| json!({ "lat": p.lat, "lon": p.lon })),
        "edited": i.edits.is_some(), "edit": edit_of(i),
        "albums": albums.iter().filter(|(_, _, items)| items.contains(&i.id)).map(|(k, _, _)| k).collect::<Vec<_>>(),
    })
}

// the photos a list or an export picks, newest first
#[allow(clippy::too_many_arguments)]
fn pick(lib: &commonty_photos_store::Photos, grant: &Grant, view: Option<&str>, album: Option<&str>, from: Option<i64>, to: Option<i64>,
    text: Option<&str>, kind: Option<&str>, read: &dyn Fn(&Item, &str) -> bool) -> Result<Vec<Item>, String> {
    if let Some(a) = album { album_ok(grant, a)?; }
    let reach = reach(lib, grant);
    let albums = lib.albums_shown(false);
    let in_album: Option<BTreeSet<Key>> = match album {
        Some(a) => Some(albums.iter().find(|(k, _, _)| k == a).ok_or("no such album")?.2.iter().copied().collect()),
        None => None,
    };
    let words = text.map(|t| t.to_lowercase());
    // as Photos' own search finds them too, by the day, the town and the names
    // of the albums this program was given, and of no other
    let given: Vec<_> = albums.iter().filter(|(k, ..)| grant.albums.as_ref().is_none_or(|l| l.contains(k))).cloned().collect();
    let of = crate::photos_search::albums_of(&given);
    let query = text.map(|t| crate::photos_search::Query::of(t, crate::photos::search_now(lib, None)).names(grant.people));
    let found = |i: &Item| query.as_ref().is_some_and(|q| q.finds_or(i, i.place.as_ref().and_then(|p| crate::map::near(p.lat, p.lon)), of.get(&i.id).map_or(&[][..], Vec::as_slice), &[], |w| read(i, w)));
    let mut out: Vec<Item> = lib.library().items.values()
        .filter(|i| !i.hidden && i.trashed.is_none() && lib.library().lead(i).is_none())
        .filter(|i| reach.as_ref().is_none_or(|r| r.contains(&i.id)))
        .filter(|i| in_album.as_ref().is_none_or(|r| r.contains(&i.id)))
        .filter(|i| match view { Some("favourites") => i.favourite, Some("archive") => i.archived(), Some("timeline") => !i.archived(), _ => true })
        .filter(|i| from.is_none_or(|f| i.taken >= f) && to.is_none_or(|t| i.taken <= t))
        .filter(|i| match kind { Some("video") => i.media == 1, Some("photo") => i.media != 1, _ => true })
        .filter(|i| words.as_ref().is_none_or(|w| {
            [Some(&i.name), i.caption.as_ref(), i.camera.as_ref(), i.from.as_ref()].into_iter().flatten().any(|s| s.to_lowercase().contains(w.as_str())) || found(i)
        }))
        .cloned().collect();
    out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
    Ok(out)
}

/// What photos_agent.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosAgentExt {
    fn photos_album_names(&self) -> Vec<Value>;
    fn photos_has_people(&self) -> bool;
    fn photos_agent(&self, req: Request, program: &str, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String>;
    fn photos_agent_served(&self, req: Request, program: &str, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String>;
}

impl PhotosAgentExt for Device {
    /// The person's albums, to choose from when allowing a program Photos;
    /// none while Photos is not open here
    fn photos_album_names(&self) -> Vec<Value> {
        let Ok(p) = library_of(self) else { return Vec::new() };
        let lib = p.read();
        lib.albums_shown(false).into_iter().map(|(k, name, items)| json!({ "id": k, "name": name, "count": items.len() })).collect()
    }

    /// Whether there are names of people to give a program leave for
    fn photos_has_people(&self) -> bool { crate::photos_switches::on(self, crate::photos_people::KEY) }

    /// A Photos request from a program, within `grant`; an import counted
    /// where Photos shows an import's progress
    fn photos_agent(&self, req: Request, program: &str, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        let importing = matches!(req, Request::PhotosImport { .. });
        let r = self.photos_agent_served(req, program, grant, input, confirm);
        if importing {
            self.photos_program_imported(r.as_ref().err().cloned());
        }
        r
    }

    fn photos_agent_served(&self, req: Request, program: &str, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.photos_unlocked()?;
        let s = self.this_sitting().ok_or("locked")?;
        let p = library_of(self)?;
        let b = Store(self);
        let now = commonty_app_device::device::now() as i64;
        let adding = matches!(req, Request::PhotosAlbumAdd { .. });
        match req {
            Request::PhotosList { view: v, album, from, to, text, kind, person, looks_like, limit, after } => {
                let like = looks_like.map(|l| crate::photos_by_look::like(&s, &l));
                // (worked out before the library is held)
                let theirs = person.map(|who| { people_ok(grant)?; crate::photos_people::photos_of(self, &who) }).transpose()?;
                let words = crate::photos_words::open(self);
                let lib = p.read();
                let mut all = pick(&lib, grant, v.as_deref(), album.as_deref(), from, to, text.as_deref(), kind.as_deref(), &|i, w| crate::photos_words::says(&words.read(), i, w))?;
                all.retain(|i| theirs.as_ref().is_none_or(|t| t.contains(&hex::encode(i.id))));
                if let Some(l) = like {
                    let place: std::collections::HashMap<Key, usize> = l.iter().enumerate().map(|(n, (i, _))| (*i, n)).collect();
                    all.retain(|i| place.contains_key(&i.id));
                    all.sort_by_key(|i| place[&i.id]);
                }
                let start = match after {
                    Some(a) => all.iter().position(|i| hex::encode(i.id) == a).map_or(all.len(), |n| n + 1),
                    None => 0,
                };
                let limit = limit.unwrap_or(100) as usize;
                let albums = lib.albums_shown(false);
                let page: Vec<Value> = all.iter().skip(start).take(limit).map(|i| view(i, &albums)).collect();
                Ok(Reply::Json(json!({ "photos": page, "more": all.len() > start + limit })))
            }
            Request::Find { .. } => {
                let only = crate::photos_find::Photos { albums: grant.albums.clone(), names: grant.people, family: false };
                commonty_app_device::find::for_program(self, req, Some(&only)).map(Reply::Json)
            }
            Request::PhotosGet { id, what, format, size } => {
                let i = id_of(&id)?;
                // each thousand originals more in a sitting asks first, before
                // the library is held (others wait on the question meanwhile)
                let out = crate::photos_live::of(&what);
                if out.is_some() || matches!(what.as_str(), "original" | "edited" | "developed" | "corrected") {
                    originals(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                }
                let lib = p.read();
                let item = reached(&lib, grant, &i).ok_or("no such photo")?;
                if let Some(part) = out.map(|o| crate::photos_live::source(&lib, &item, o, false)).transpose()?.flatten() {
                    drop(lib);
                    let bytes = crate::photos_live::made(&part, commonty_photos_store::library::read_original(&b, &part.at)?)?;
                    return Ok(Reply::Then(json!({ "size": bytes.len(), "name": part.name, "taken": item.taken }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]));
                }
                // the still of one with edits is how it shows
                let whole = if what == "edited" || out.is_some() { crate::photos::whole_edit(self, &item)? } else { None };
                let copy = crate::photos_types::asked(&item, &what, format.as_deref(), size)?;
                let bytes = match what.as_str() {
                    "screen" => lib.image(&b, Size::Screen, &i, false)?,
                    "grid" => lib.image(&b, Size::Grid2x, &i, false)?,
                    _ => {
                        let original = lib.original(&b, &i, false)?;
                        match (&copy, &whole) {
                            _ if what == "corrected" => crate::photos_copy::copy(&item, &original)?,
                            (Some(c), r) => c.made(self, &item, &original, r.as_ref())?,
                            (None, Some(r)) => crate::photos::edited_file(self, &item, &original, r)?,
                            (None, None) => original,
                        }
                    }
                };
                let name = if what == "corrected" { crate::photos_copy::name(&item) } else if let Some(c) = &copy { c.name(&item.name, &what, whole.is_some()) } else if whole.is_some() { crate::photos::edited_name(&item.name) } else { item.name.clone() };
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
                let given = Given { taken, place, caption, ..Given::default() };
                let up = |bytes: Vec<u8>| Upload { name: name.clone(), bytes, from: Some("a program".into()), modified: now, given: given.clone() };
                if let Some(a) = &album {
                    if !p.read().albums_shown(false).iter().any(|(k, _, _)| k == a) { return Err("no such album".into()); }
                }
                // one file in memory at most: a large one is read in parts,
                // and sent from its file straight to the boxes either way
                let _ = size;
                let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
                let one = if len >= BIG { Bring::Big(Picked::at(file.to_path_buf()), up(Vec::new())) } else { Bring::Whole(up(std::fs::read(file).map_err(|e| e.to_string())?)) };
                let (mut added, _) = self.photos_bring(vec![one])?;
                let (id, shared) = match added.pop().ok_or("nothing was added")?.0 {
                    Added::Entry { id, shared } => (id, shared),
                    Added::Failed(e) => return Err(e),
                };
                if let Some(a) = album {
                    p.write().album(&b, &a, |l| l.album_add(&a, &[id]))?;
                }
                Ok(Reply::Json(json!({ "id": hex::encode(id), "already": shared })))
            }
            Request::PhotosExport { album, from, to, text, .. } => {
                let words = crate::photos_words::open(self);
                let lib = p.read();
                let ids: Vec<String> = pick(&lib, grant, None, album.as_deref(), from, to, text.as_deref(), None, &|i, w| crate::photos_words::says(&words.read(), i, w))?.iter().map(|i| hex::encode(i.id)).collect();
                Ok(Reply::Json(json!({ "ids": ids })))
            }
            #[cfg(not(target_os = "android"))]
            Request::PhotosExportZips { .. } | Request::PhotosExportState if grant.albums.is_some() => Err("this needs the permission to read all of Photos".into()),
            #[cfg(not(target_os = "android"))]
            Request::PhotosExportZips { to, album, year, size } => {
                // never the hidden ones: only the person ticks those
                let ask = crate::photos_export::Ask { to: to.into(), album, year, size, ..Default::default() };
                crate::photos_export::start(self, ask, &None).map(|n| Reply::Json(json!({ "photos": n })))
            }
            #[cfg(not(target_os = "android"))]
            Request::PhotosExportState => crate::photos_export::state_for_program(self).map(Reply::Json),
            Request::PhotosPeople => {
                people_ok(grant)?;
                let named = crate::photos_people::all_names(self)?;
                let lib = p.read();
                let list: Vec<Value> = named.into_iter().filter_map(|(key, name, photos)| {
                    let count = photos.iter().filter(|i| id_of(i).is_ok_and(|i| reached(&lib, grant, &i).is_some())).count();
                    (count > 0).then(|| json!({ "id": key, "name": name, "count": count }))
                }).collect();
                Ok(Reply::Json(json!(list)))
            }
            Request::PhotosAlbums => {
                let lib = p.read();
                let list: Vec<Value> = lib.albums_shown(false).into_iter()
                    .filter(|(k, _, _)| grant.albums.as_ref().is_none_or(|a| a.contains(k)))
                    .map(|(k, name, items)| json!({ "id": k, "name": name, "count": items.len() })).collect();
                Ok(Reply::Json(json!(list)))
            }
            Request::FontsList => Ok(Reply::Json(self.fonts_list()?)),
            Request::PhotosMemories { day, from, to } => {
                let reach = reach(&p.read(), grant);
                Ok(Reply::Json(crate::photos_memories::program(self, day.as_deref(), from.as_deref(), to.as_deref(), reach.as_ref())?))
            }
            Request::PhotosVideo { from, to, title, .. } => {
                write_ok(grant)?;
                if grant.albums.is_some() { return Err("this program was given albums alone, and a video is added to the library".into()); }
                let music = input.map(std::fs::read).transpose().map_err(|e| e.to_string())?;
                let id = crate::photos_film::program(self, &from, &to, title, music, || s.now())?;
                Ok(Reply::Json(json!({ "id": hex::encode(id) })))
            }
            Request::PhotosCollages { of: Some(id), kind: Some(kind), page } => {
                let counted = originals(&s).ok_or("locked")?;
                let (name, bytes) = crate::photos_collage_agent::file(self, grant, &id, &kind, page, &mut || counted.take(program, ASK_EVERY, confirm))?;
                Ok(Reply::Then(json!({ "size": bytes.len(), "name": name }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]))
            }
            Request::PhotosCollages { of, .. } => Ok(Reply::Json(crate::photos_collage_agent::list(self, grant, of.as_deref())?)),
            Request::PhotosCollage(ask) => {
                write_ok(grant)?;
                Ok(Reply::Json(crate::photos_collage_agent::make(self, grant, &ask)?))
            }
            Request::PhotosCutout(ask) => {
                write_ok(grant)?;
                Ok(Reply::Json(crate::photos_cutout::program(self, program, grant, &ask)?))
            }
            Request::PhotosStickers => Ok(Reply::Json(crate::photos_collage_agent::stickers(self, grant))),
            Request::PhotosAlbumAdd { album, ids } | Request::PhotosAlbumRemove { album, ids } => {
                write_ok(grant)?;
                album_ok(grant, &album)?;
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                let mut lib = p.write();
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
            Request::PhotosText { id } => {
                let item = reached(&p.read(), grant, &id_of(&id)?).ok_or("no such photo")?;
                Ok(Reply::Json(crate::photos_words::for_program(self, &item)))
            }
            Request::PhotosTrash { ids } => {
                write_ok(grant)?;
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                {
                    let lib = p.read();
                    if keys.iter().any(|k| reached(&lib, grant, k).is_none()) { return Err("no such photo".into()); }
                }
                let did = photos_many::each(self, &p, What::Trash, &keys, now);
                s.memory(|t: &mut Trashed| t.0.entry(program.to_string()).or_default().extend(did.changed.iter().map(|k| (*k, now))));
                did.error.map_or_else(|| Ok(Reply::Json(json!({ "trashed": keys.len() }))), Err)
            }
            Request::PhotosSelect(a) => {
                let i = id_of(&a.id)?;
                let may = || { let lib = p.read(); reached(&lib, grant, &i).filter(|i| i.media != 1).ok_or("no such photo") };
                may()?;
                if a.cutout {
                    // it is read from the original, and counts as one
                    originals(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                    let mask = selected(self, &By::Program(program.into()), &i, a.selection.as_deref().ok_or("say which selection")?)?;
                    let item = may()?;
                    let r = commonty_photos_store::marks::read(&b, &item)?.edits.unwrap_or_default();
                    let bytes = crate::photos_select::cut(self, &item, &mask, &r)?;
                    return Ok(Reply::Then(json!({ "selection": a.selection, "part": mask.part(), "size": bytes.len() }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]));
                }
                // the library is not held while the photo is looked at
                let (mut said, mask, shade) = select(self, &By::Program(program.into()), &i, false, a.selection.as_deref(), a.how.as_deref(), &a.ask)?;
                let bytes = { may()?; p.read().image(&b, Size::Screen, &i, false)? };
                let bytes = commonty_photos_render::marked(&commonty_photos_render::source(&bytes)?, &mask, shade.as_ref())?;
                said["size"] = bytes.len().into();
                Ok(Reply::Then(said, vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]))
            }
            Request::PhotosFaces { id } => {
                let i = id_of(&id)?;
                let may = || { let lib = p.read(); reached(&lib, grant, &i).map(|_| ()).ok_or("no such photo") };
                may()?;
                let here = crate::photos_portrait::people(self, &i, false)?;
                may()?;
                Ok(Reply::Json(crate::photos_portrait::faces(&here)))
            }
            Request::PhotosEdit(mut e) => {
                edit_ok(grant)?;
                if crate::photos_dates_agent::its(&e) {
                    return crate::photos_dates_agent::edit(self, &p, &e, program, grant, &mut |n| {
                        let edits = edits(&s).ok_or("locked")?;
                        (0..n).try_for_each(|_| edits.take(program, ASK_EVERY, confirm))
                    }).map(Reply::Json);
                }
                if let Some(a) = e.album() {
                    write_ok(grant)?;
                    album_ok(grant, a)?;
                }
                if !e.ids.is_empty() && e.tools.contains_key("motion") { return Err("how a film plays is set for one photo at a time".into()); }
                if !e.ids.is_empty() { return many(self, &p, grant, &e, &mut || edits(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)).map(Reply::Json); }
                let i = id_of(&e.id)?;
                if reached(&p.read(), grant, &i).is_some_and(|item| item.media == 1) && !e.tools.contains_key("portrait") {
                    if e.preview { return Err("a video has no preview here".into()); }
                    let (from, to) = crate::photos_trim::asked(&e.tools)?;
                    edits(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                    // (the question may have stood long: still one it reaches)
                    if reached(&p.read(), grant, &i).is_none() { return Err("no such photo".into()); }
                    return crate::photos_trim::save(self, &i, from, to, e.album().map(String::from).as_slice(), false).map(Reply::Json);
                }
                // how its film plays: set on the photo itself, as in the window,
                // for a copy has no film
                crate::photos_live::trimmed(&mut e.tools)?;
                if let Some(m) = e.tools.get("motion") {
                    if e.tools.len() > 1 || e.preview || e.another || e.album().is_some() { return Err("how a film plays is set by itself".into()); }
                    let may = |lib: &commonty_photos_store::Photos| reached(lib, grant, &i).is_some_and(|x| e.was.is_none_or(|n| n == edit_of(&x)));
                    if !may(&p.read()) { return Err("no such photo, or its edit was changed meanwhile".into()); }
                    { let lib = p.read(); if !lib.get(&i, false).is_some_and(|x| crate::photos_live::has_film(&lib, x)) { return Err("this photo has no film".into()); } }
                    edits(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                    let mut lib = p.write();
                    // (the question may have stood long)
                    if !may(&lib) { return Err("no such photo, or its edit was changed meanwhile".into()); }
                    let set = crate::photos_live::set(&mut lib, &b, &i, now, m)?;
                    return Ok(Reply::Json(json!({ "id": e.id, "edit": lib.get(&i, false).map_or(0, edit_of), "motion": set })));
                }
                let changed = || "its edit was changed meanwhile: look at it again, and say which edit this is made on".to_string();
                if reached(&p.read(), grant, &i).is_some_and(|item| item.media == 1) {
                    let may = || reached(&p.read(), grant, &i).map(|_| ()).ok_or("no such photo".to_string());
                    let (Some(set), 1) = (e.tools.get("portrait"), e.tools.len()) else { return Err("a video is trimmed or has portrait set, one at a time".into()) };
                    let lib = p.read();
                    let others = Screen::of(&lib, Store(self), grant, i);
                    if e.preview {
                        let (jpeg, set) = crate::photos_portrait_film::preview(self, &i, false, set, &others)?;
                        may()?;
                        return Ok(Reply::Then(json!({ "size": jpeg.len(), "portrait": set }), vec![Box::new(std::io::Cursor::new(jpeg)) as Box<dyn Read + Send>]));
                    }
                    edits(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                    return crate::photos_portrait_film::save(self, &i, false, set, &others, &|_, _| { self.photos_unlocked()?; may() }).map(Reply::Json);
                }
                let made = {
                    // (the library as it stands, held by nobody: however long
                    // a tool draws, nothing waits for it)
                    let lib = p.read();
                    let item = reached(&lib, grant, &i).ok_or("no such photo")?;
                    if e.was.is_some_and(|n| n != edit_of(&item)) { return Err(changed()); }
                    let was = commonty_photos_store::marks::read(&b, &item)?;
                    let mut to = was.edits.clone().unwrap_or_default();
                    let screen = Screen { by: By::Program(program.into()), ..Screen::of(&lib, Store(self), grant, i) };
                    let done = commonty_photos_render::ask::ask(&mut to, &e.tools, &screen)?;
                    if e.preview {
                        let bytes = crate::photos::edited_here(self, &screen.bytes()?, &to, Some((item.width, item.height)))?;
                        let mut said = json!({ "size": bytes.len(), "was": edit_of(&item) });
                        for (k, v) in done { said[k] = v; }
                        return Ok(Reply::Then(said, vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]));
                    }
                    (was, to, done, crate::photos_saved::anew(&lib, &item) || e.another)
                };
                let (was, to, done, new) = made;
                // asked before the library is held (others wait on it meanwhile)
                edits(&s).ok_or("locked")?.take(program, ASK_EVERY, confirm)?;
                if new {
                    // (the question may have stood long: still one it reaches)
                    if reached(&p.read(), grant, &i).is_none_or(|item| e.was.is_some_and(|n| n != edit_of(&item))) { return Err(changed()); }
                    let mut said = crate::photos_saved::copy(self, &i, &to, e.album().map(String::from).as_slice(), false)?;
                    for (k, v) in done { said[k] = v; }
                    return Ok(Reply::Json(said));
                }
                let mut lib = p.write();
                // the question may have stood long: still one it reaches
                let item = reached(&lib, grant, &i).ok_or("no such photo")?;
                // (and not put into an album meanwhile, where it stays as it is)
                if crate::photos_saved::anew(&lib, &item) { return Err(changed()); }
                // what was there stays beside it, one Undo away in the editor
                let seen = was.unseen(&[]);
                let before: Vec<_> = was.edits.iter().filter(|r| **r != to).cloned().collect();
                if lib.edit_over(&b, &i, now, Some(to), was.edits.clone(), &seen, &before)?.is_some() { return Err(changed()); }
                if let Some(a) = e.album() { lib.album(&b, a, |l| l.album_add(a, &[i]))?; }
                let mut said = json!({ "id": e.id, "edit": lib.get(&i, false).map_or(0, edit_of) });
                for (k, v) in done { said[k] = v; }
                Ok(Reply::Json(said))
            }
            // back out of Trash, which no program sees: only what this one put there
            Request::PhotosRestore { ids } => {
                write_ok(grant)?;
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                let own = s.memory(|t: &mut Trashed| t.0.get(program).cloned()).flatten().unwrap_or_default();
                {
                    let lib = p.read();
                    let given = |k: &Key| grant.albums.as_ref().is_none_or(|l| l.iter().any(|a| lib.library().albums.get(a).is_some_and(|a| a.items.contains(k))));
                    if keys.iter().any(|k| own.get(k).is_none_or(|at| lib.get(k, false).is_none_or(|i| i.trashed != Some(*at))) || !given(k)) { return Err("no such photo".into()); }
                }
                done(photos_many::each(self, &p, What::Restore, &keys, now))
            }
            Request::PhotosFavourite { .. } | Request::PhotosArchive { .. } | Request::PhotosHide { .. } => {
                write_ok(grant)?;
                let (ids, what) = match req { Request::PhotosFavourite { ids, on } => (ids, What::Favourite(on)), Request::PhotosArchive { ids, on } => (ids, What::Archive(on)), Request::PhotosHide { ids } => (ids, What::Hide(true)), _ => unreachable!() };
                let keys = ids.iter().map(|s| id_of(s)).collect::<Result<Vec<_>, _>>()?;
                {
                    let lib = p.read();
                    if keys.iter().any(|k| reached(&lib, grant, k).is_none()) { return Err("no such photo".into()); }
                }
                done(photos_many::many(self, &p, what, &keys, now, false)?)
            }
            Request::PhotosLooks { change } => {
                use crate::photos_filters as filters;
                edit_ok(grant)?;
                Ok(Reply::Json(match change {
                    None => filters::list(&b),
                    Some(LookChange::Make { name, photo }) => {
                        let item = reached(&p.read(), grant, &id_of(&photo)?).ok_or("no such photo")?;
                        filters::make(&b, &name, &commonty_photos_store::marks::read(&b, &item)?.edits.unwrap_or_default())?
                    }
                    Some(LookChange::Import { name, preset }) => filters::import(&b, name.as_deref(), preset.as_bytes())?,
                    Some(LookChange::Rename { look, name }) => filters::rename(&b, &look, &name)?,
                    Some(LookChange::Delete { look }) => filters::delete(&b, &look)?,
                }))
            }
            Request::PhotosSimilar { .. } | Request::PhotosCompare { .. } | Request::PhotosPropose { .. } => crate::photos_proposed::agent(self, req, grant),
            _ => Err("not a Photos request".into()),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    // what a program does to many photos: a hidden or trashed one is no photo
    // to it, and out of Trash comes only what it put there itself
    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn a_program_restores_only_what_it_trashed_and_what_it_hides_is_gone_to_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = crate::photos_undo::tests::device(tmp.path(), 4);
        let hex: Vec<String> = ids.iter().map(|i| i.as_str().unwrap().to_string()).collect();
        let ask = |who: &str, grant: &Grant, req: Request| match d.photos_agent(req, who, grant, None, &mut |_| Ok(true)) { Ok(Reply::Json(v)) => Ok(v), Ok(_) => panic!(), Err(e) => Err(e) };
        let all = Grant::all();
        let trashed = || d.photos(&json!({ "do": "summary", "view": "trash" })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
        assert_eq!(ask("a", &all, Request::PhotosFavourite { ids: hex.clone(), on: true }).unwrap()["changed"], 4);
        assert_eq!(ask("a", &all, Request::PhotosFavourite { ids: hex.clone(), on: true }).unwrap()["changed"], 0);
        assert!(ask("a", &Grant::read_only(), Request::PhotosFavourite { ids: hex.clone(), on: false }).is_err());
        // archived, it is still a photo to a program, and it needs the right to sort
        assert!(ask("a", &Grant::read_only(), Request::PhotosArchive { ids: hex[..1].to_vec(), on: true }).is_err());
        assert!(ask("a", &Grant { write: true, edit: false, albums: Some(vec!["a".repeat(32)]), people: false }, Request::PhotosArchive { ids: hex[..1].to_vec(), on: true }).is_err());
        assert_eq!(ask("a", &all, Request::PhotosArchive { ids: hex[..1].to_vec(), on: true }).unwrap()["changed"], 1);
        let listed = |view: Option<&str>| ask("a", &all, Request::PhotosList { view: view.map(Into::into), album: None, from: None, to: None, text: None, kind: None, person: None, looks_like: None, limit: None, after: None }).unwrap()["photos"].as_array().unwrap().len();
        assert_eq!((listed(None), listed(Some("timeline")), listed(Some("archive"))), (4, 3, 1));
        assert_eq!(ask("a", &all, Request::PhotosArchive { ids: hex.clone(), on: false }).unwrap()["changed"], 1);
        ask("a", &all, Request::PhotosTrash { ids: hex[..2].to_vec() }).unwrap();
        d.photos(&json!({ "do": "trash", "id": ids[2] })).unwrap();
        // another program, one the person trashed, and a grant of other albums
        assert!(ask("b", &all, Request::PhotosRestore { ids: hex[..1].to_vec() }).is_err());
        assert!(ask("a", &all, Request::PhotosRestore { ids: hex[1..3].to_vec() }).is_err());
        assert!(ask("a", &Grant { write: true, edit: false, albums: Some(vec!["a".repeat(32)]), people: false }, Request::PhotosRestore { ids: hex[..1].to_vec() }).is_err());
        assert!(ask("a", &Grant::read_only(), Request::PhotosRestore { ids: hex[..1].to_vec() }).is_err());
        assert_eq!(trashed(), 3, "nothing was restored");
        assert_eq!(ask("a", &all, Request::PhotosRestore { ids: hex[..1].to_vec() }).unwrap()["changed"], 1);
        assert!(ask("a", &all, Request::PhotosRestore { ids: hex[..1].to_vec() }).is_err(), "it is not in Trash now");
        assert_eq!(ask("a", &all, Request::PhotosHide { ids: hex[3..].to_vec() }).unwrap()["changed"], 1);
        assert!(ask("a", &all, Request::PhotosFavourite { ids: hex[3..].to_vec(), on: false }).is_err());
        d.lock(commonty_app_core::lock::Why::Asked);
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        assert!(ask("a", &all, Request::PhotosRestore { ids: hex[1..2].to_vec() }).is_err(), "a lock ends it");
    }

    // a program searches as the person does, but an album it was not given is
    // not told by its name
    #[test]
    fn a_program_finds_by_date_and_by_its_own_albums_names_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = crate::photos_undo::tests::device(tmp.path(), 2);
        for (k, name) in [("a", "Trip"), ("b", "Surprise")] { d.photos(&json!({ "do": "albumNew", "album": k.repeat(32), "name": name })).unwrap(); d.photos(&json!({ "do": "albumAdd", "album": k.repeat(32), "ids": [ids[0]] })).unwrap(); }
        let find = |grant: &Grant, text: &str| {
            let req = serde_json::from_value::<Request>(json!({ "do": "photos.list", "text": text })).unwrap();
            match d.photos_agent(req, "a", grant, None, &mut |_| Ok(true)).unwrap() { Reply::Json(v) => v["photos"].as_array().unwrap().len(), _ => panic!() }
        };
        let (all, some) = (Grant::all(), Grant { write: false, edit: false, albums: Some(vec!["a".repeat(32)]), people: false });
        // taken 2026-12-24
        for (text, n) in [("december 2026", 2), ("winter 2026", 2), ("summer", 0), ("surprise", 1), ("trip december", 1), ("1.jp", 1)] { assert_eq!(find(&all, text), n, "{text}"); }
        for (text, n) in [("december 2026", 1), ("trip", 1), ("surprise", 0)] { assert_eq!(find(&some, text), n, "{text}"); }
    }

    // Many requests at once past the limit: one question, all waiting on it;
    // a Deny refuses every one after it until the program is allowed again
    #[test]
    fn one_question_for_many_and_a_deny_holds() {
        let o = Arc::new(Originals::default());
        let asked = Arc::new(AtomicU64::new(0));
        for _ in 0..3 {
            o.take("p", 3, &mut |_| Ok(true)).unwrap();
        }
        let answer = Arc::new(Mutex::new(false));
        let threads: Vec<_> = (0..8).map(|_| {
            let (o, asked, answer) = (o.clone(), asked.clone(), answer.clone());
            std::thread::spawn(move || o.take("p", 3, &mut |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(50));
                Ok(*answer.lock().unwrap())
            }))
        }).collect();
        let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(asked.load(Ordering::SeqCst), 1, "one question for all of them");
        assert!(results.iter().all(|r| r.is_err()), "nothing past the limit after a Deny: {results:?}");
        assert!(o.take("p", 3, &mut |_| Ok(true)).is_err(), "the Deny holds without asking again");
        assert!(o.take("q", 3, &mut |_| Ok(true)).is_ok(), "another program has its own count");
        o.allowed("p");
        assert!(o.take("p", 3, &mut |_| Ok(true)).is_ok(), "allowed again: counted again");
    }

    // edits are counted as originals are, and apart from them
    #[test]
    fn each_thousand_edits_is_asked_about() {
        let c = Counts::default();
        let mut asked = Vec::new();
        for _ in 0..4 { c.edits.take("p", 3, &mut |r| { asked.push(r); Ok(true) }).unwrap(); }
        assert_eq!(asked, [Risk::EditPhotos { count: 3 }]);
        c.originals.take("p", 3, &mut |_| panic!("the first original")).unwrap();
        for _ in 0..2 { c.edits.take("p", 3, &mut |_| Ok(true)).unwrap(); }
        assert!(c.edits.take("p", 3, &mut |_| Ok(false)).unwrap_err().contains("said no"));
        assert!(c.edits.take("p", 3, &mut |_| Ok(true)).unwrap_err().contains("more edits"), "the Deny holds");
    }

    #[test]
    fn an_allow_lets_the_next_thousand_through() {
        let o = Originals::default();
        let mut asked = 0;
        for _ in 0..7 {
            o.take("p", 3, &mut |_| { asked += 1; Ok(true) }).unwrap();
        }
        assert_eq!(asked, 2, "asked at 4 and 7");
    }
}
