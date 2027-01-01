//! A library Commonty exported, brought back (photos.md, Exporting the
//! library): its zips, or the folder they were unpacked in, read where they
//! lie. Each photo keeps the id it had, so one imported again, or after a
//! stop, is the same photo, and its albums are known from the start. Where
//! the import is going on is said as any import's is (photos_import.rs).
use crate::photos::{library_of, Bring, PhotosExt, Store};
use crate::photos_import::{own_begun, own_ended, own_picked, progress, stopped, Progress, PhotosImportExt, ONE};
use commonty_app_device::device::{now, Device};
use commonty_photos_core::export::Album;
use commonty_photos_core::facts::{As, Facts, Import, With};
use commonty_photos_core::fingerprint;
use commonty_photos_import::own::{self, Own};
use commonty_photos_store::library::{Photos, Upload, BIG};
use commonty_photos_store::{Added, Given};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;

// the zips of an import not at its end, sealed on this device
const KEPT: &str = "import-own";
const BATCH: usize = 8;
type Id = [u8; 32];

/// What the person picked, brought in.
pub fn start(device: &Device) {
    let Some(s) = device.this_sitting() else { return };
    match own_picked(&s) {
        p if p.is_empty() => device.photos_import_failed("pick the zips first"),
        p => run(device, p),
    }
}

/// One that stopped: a lock, the app closed, the boxes away.
pub(crate) fn go_on(device: &Device) {
    let kept = library_of(device).and_then(|p| p.read().local(KEPT));
    match kept.map(|b| b.and_then(|b| serde_json::from_slice::<Vec<PathBuf>>(&b).ok()).unwrap_or_default()) {
        Ok(p) if !p.is_empty() => run(device, p),
        Ok(_) => {}
        Err(e) => eprintln!("photos: {e}"),
    }
}

fn keep(device: &Device, paths: &[PathBuf]) -> Result<(), String> {
    library_of(device)?.read().put_local(KEPT, &serde_json::to_vec(paths).map_err(|e| e.to_string())?)
}

/// What waits is let go.
pub(crate) fn forget(device: &Device) -> Result<(), String> { keep(device, &[]) }

// how it ended: at its end, by the person, or to go on by itself later
#[derive(PartialEq)]
enum End { Done, Stopped, Later(&'static str) }

// says how far it is, where any import's progress is read
type Told<'a> = dyn Fn(&dyn Fn(&mut Progress)) + 'a;

// what came of it so far
#[derive(Default)]
struct Came { ids: BTreeMap<Id, Id>, came: usize, already: usize, failed: Vec<(String, String)> }

fn run(device: &Device, paths: Vec<PathBuf>) {
    let Some(s) = device.this_sitting() else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = own_begun(device, &s) { return eprintln!("photos: {e}"); }
    let set = |f: &dyn Fn(&mut Progress)| progress(&s, |p| f(p));
    let stop = std::cell::Cell::new(false);
    let going = || { if stopped(&s) { stop.set(true); } s.now() && !stop.get() };
    let found = match keep(device, &paths).and_then(|()| own::read(&paths, &going)) {
        Ok(f) => f,
        // locked: read again after the next unlock
        Err(_) if !s.now() => return,
        Err(e) => {
            // nothing of it can be read: not asked for again by itself
            if let Err(e) = forget(device) { eprintln!("photos: {e}"); }
            return device.photos_import_failed(&e);
        }
    };
    let total = found.photos.len();
    set(&|p| { p.total = total; p.failed.clone_from(&found.refused); p.stage = "Importing".into(); });
    let mut c = Came::default();
    let end = photos(device, &found.photos, &set, &going, &mut c).and_then(|end| {
        if matches!(end, End::Later(_)) { return Ok(end); }
        set(&|p| p.stage = "Albums".into());
        albums(device, &found.albums, &c.ids).map(|()| end)
    });
    // locked meanwhile: it goes on after the next unlock
    if !s.now() || device.photos_unlocked().is_err() { return; }
    let stage = match end {
        Ok(End::Later(why)) => why,
        Ok(end) => {
            if let Err(e) = forget(device) { eprintln!("photos: {e}"); }
            if end == End::Stopped { "Stopped" } else { "Done" }
        }
        Err(e) => { c.failed.push(("The import".into(), e)); "Not finished" }
    };
    let over = matches!(stage, "Done" | "Stopped");
    let here = |a: &&Album| a.photos.iter().any(|p| fingerprint::parse(p).is_some_and(|i| c.ids.contains_key(&i)));
    let (left, named) = (total - c.ids.len() - c.failed.len().min(total - c.ids.len()), found.albums.iter().filter(here).map(|a| a.id.clone()).collect::<BTreeSet<_>>());
    c.failed.extend(found.refused.into_iter().map(|r| r.split_once(": ").map_or_else(|| (r.clone(), String::new()), |(f, w)| (f.into(), w.into()))));
    own_ended(device, c.came, c.already, named, c.failed, if over { left } else { 0 });
    set(&|p| { p.running = false; p.stage = stage.into(); p.waiting = if over { 0 } else { left }; });
}

// every photo in, and the id each has here
fn photos(device: &Device, all: &[Own], set: &Told, going: &dyn Fn() -> bool, c: &mut Came) -> Result<End, String> {
    let refuse = |c: &mut Came, o: &Own, why: &str| {
        set(&|p| { p.failed.push(format!("{}: {why}", o.photo.file)); p.done += 1; });
        c.failed.push((o.photo.file.clone(), why.into()));
    };
    let mut at = 0;
    while at < all.len() {
        device.photos_unlocked()?;
        let (mut batch, mut held): (Vec<(&Own, Bring)>, u64) = (Vec::new(), 0);
        while at < all.len() && batch.len() < BATCH && held < BIG {
            if !going() { return Ok(End::Stopped); }
            let o = &all[at];
            // its photo is in this very batch
            if o.photo.motion_of.as_ref().is_some_and(|m| batch.iter().any(|(b, _)| b.photo.id == *m)) { break; }
            at += 1;
            match one(device, o, &c.ids) {
                Ok(Ready::Here(id)) => { settle(device, o, &id)?; c.ids.insert(o.id, id); c.already += 1; set(&|p| p.done += 1); }
                Ok(Ready::Bring(b)) => { held += o.bytes.len; batch.push((o, *b)); }
                Err(e) => refuse(c, o, &e),
            }
        }
        if batch.is_empty() { continue; }
        let (which, files): (Vec<&Own>, Vec<Bring>) = batch.into_iter().unzip();
        let before = device.refused_for_room();
        let (added, away) = match device.photos_bring(files) {
            Ok(x) => x,
            Err(_) if device.refused_for_room() != before => return Ok(End::Later(FULL)),
            Err(e) => return Err(e),
        };
        let mut later = None;
        for (o, (a, _, no_room)) in which.into_iter().zip(added) {
            match a {
                Added::Entry { id, .. } => { settle(device, o, &id)?; c.ids.insert(o.id, id); c.came += 1; set(&|p| p.done += 1); }
                Added::Failed(_) if no_room => later = Some(FULL),
                Added::Failed(_) if away => later = Some("Waiting for your boxes"),
                Added::Failed(e) => refuse(c, o, &e),
            }
        }
        if let Some(why) = later { return Ok(End::Later(why)); }
    }
    Ok(End::Done)
}
const FULL: &str = "Waiting for room on this device's disk";

enum Ready { Here(Id), Bring(Box<Bring>) }

// one photo, whole as it was exported: here already, or to be brought in
fn one(device: &Device, o: &Own, ids: &BTreeMap<Id, Id>) -> Result<Ready, String> {
    let hash = o.whole().map_err(|e| e.to_string())?.ok_or("not as it was exported")?;
    let (p, b) = (library_of(device)?, Store(device));
    let mut id = o.id;
    for next in [Some(o.other_id()), None] {
        let Some(trashed) = p.read().library().get(&id).map(|i| i.trashed.is_some()) else {
            return bring(o, id, ids).map(|b| Ready::Bring(Box::new(b)));
        };
        if p.read().made_from(&b, &id, &hash)? {
            // the person wants what they import
            if trashed { if let Some(e) = crate::photos_many::each(device, &p, crate::photos_many::What::Restore, &[id], now() as i64).error { return Err(e); } }
            return Ok(Ready::Here(id));
        }
        // another photo has its id here: that one is not touched
        if let Some(next) = next { id = next; }
    }
    Err("another photo has its place".into())
}

fn bring(o: &Own, id: Id, ids: &BTreeMap<Id, Id>) -> Result<Bring, String> {
    let p = &o.photo;
    let with = p.motion_of.as_deref().and_then(fingerprint::parse).and_then(|m| ids.get(&m)).map(|of| With { of: *of, part: As::Motion });
    let facts = Facts { people: p.people.clone(), archived: p.archived, with, bare: false, import: Some(Import { export: "Commonty".into(), at: 0 }), ..Facts::default() };
    let given = Given {
        taken: Some(p.taken_seconds), offset: Some(p.offset_minutes), place: p.place.as_ref().map(|x| (x.lat, x.lon)),
        caption: p.caption.clone(), favourite: p.favourite, hidden: p.hidden, trashed: None, id: Some(id), facts,
    };
    let mut up = Upload { name: p.name.clone(), bytes: Vec::new(), from: Some(own::FROM.into()), modified: p.taken_seconds, given };
    if o.bytes.len >= BIG {
        let bytes = o.bytes.clone();
        return Ok(Bring::Parts(Box::new(move || Ok(Box::new(std::io::BufReader::new(bytes.open()?)))), up));
    }
    o.bytes.open().and_then(|mut f| f.read_to_end(&mut up.bytes)).map_err(|e| e.to_string())?;
    Ok(Bring::Whole(up))
}

// what the file itself says otherwise (its clock, a place since taken away),
// and how it was edited: only while nobody has changed it here
fn settle(device: &Device, o: &Own, id: &Id) -> Result<(), String> {
    let (p, b, x) = (library_of(device)?, Store(device), &o.photo);
    let Some(was) = p.read().library().get(id).cloned().filter(|i| i.untouched()) else { return Ok(()) };
    let mut is = was.clone();
    (is.taken, is.offset_minutes, is.place, is.caption, is.favourite) = (x.taken_seconds, x.offset_minutes, x.place.clone(), x.caption.clone(), x.favourite);
    let read = was.dates().own.map_or(was.place.clone(), |o| o.place);
    is.set_dates(&x.dates(read));
    if is != was { p.write().change_own(&b, id, now() as i64, |l| l.set_details(id, &is))?; }
    let Some(r) = x.edits.clone().filter(|_| was.edits.is_none()) else { return Ok(()) };
    let put = p.write().edit(&b, id, now() as i64, Some(r));
    put
}

// the albums in their order, with their words and covers
fn albums(device: &Device, all: &[Album], ids: &BTreeMap<Id, Id>) -> Result<(), String> {
    let (p, b) = (library_of(device)?, Store(device));
    let here = |id: &String| fingerprint::parse(id).and_then(|i| ids.get(&i)).copied();
    for a in all {
        device.photos_unlocked()?;
        let photos: Vec<Id> = a.photos.iter().filter_map(here).collect();
        // all of it is in zips that were not chosen
        if photos.is_empty() && !a.photos.is_empty() { continue; }
        let mut lib = p.write();
        let fresh = !lib.library().albums.contains_key(&a.id);
        put(&mut lib, &b, a, &photos, fresh)?;
        if fresh {
            let (about, cover, by_hand) = (a.about.chars().take(1000).collect::<String>(), a.cover.as_ref().and_then(here).map(hex::encode), a.by_hand);
            lib.album_details(&b, &a.id, |d| { d.about = about; d.cover = cover; d.by_hand = by_hand; })?;
        }
    }
    Ok(())
}
fn put(lib: &mut Photos, b: &Store, a: &Album, photos: &[Id], fresh: bool) -> Result<(), String> {
    lib.album(b, &a.id, |l| {
        if fresh { l.album_new(&a.id, &a.name, a.created_seconds)?; }
        l.album_add(&a.id, photos)?;
        // more of its zips came: in the export's order, unless it has others since
        if l.albums.get(&a.id).is_some_and(|x| x.items.iter().all(|i| photos.contains(i))) { l.album_order(&a.id, photos)?; }
        Ok(())
    })
}

#[cfg(all(test, unix))]
mod tests;
