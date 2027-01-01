//! A library Commonty exported, brought back (photos.md, Exporting the
//! library): its zips, or the folder they were unpacked in, read where they
//! lie. Each photo keeps the id it had, so one imported again, or after a
//! stop, is the same photo, and its albums are known from the start. Where
//! the import is going on is said as any import's is (photos_import.rs).
use crate::photos::{library_of, Bring, PhotosExt, Store};
use crate::photos_import::{own_picked, progress, Progress, PhotosImportExt, ONE};
use commonty_app_device::device::{now, Device};
use commonty_photos_core::export::Album;
use commonty_photos_import::own::{self, Own};
use commonty_photos_store::library::{Photos, Upload, BIG};
use commonty_photos_store::{Added, Given};
use std::collections::BTreeMap;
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

// how it ended: at its end, or to go on by itself later
enum End { Done, Later(&'static str) }

fn run(device: &Device, paths: Vec<PathBuf>) {
    let Some(s) = device.this_sitting() else { return };
    let set = |f: &dyn Fn(&mut Progress)| progress(&s, |p| f(p));
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set(&|p| *p = Progress { running: true, stage: "Reading files".into(), ..Progress::default() });
    let found = match keep(device, &paths).and_then(|()| own::read(&paths)) {
        Ok(f) => f,
        Err(e) => {
            // nothing of it can be read: not asked for again by itself
            if let Err(e) = keep(device, &[]) { eprintln!("photos: {e}"); }
            return device.photos_import_failed(&e);
        }
    };
    let total = found.photos.len();
    set(&|p| { p.total = total; p.failed.clone_from(&found.refused); p.stage = "Importing".into(); });
    let end = match photos(device, &found.photos, &set) {
        Ok((ids, End::Done)) => { set(&|p| p.stage = "Albums".into()); albums(device, &found.albums, &ids).map(|()| End::Done) }
        Ok((_, later)) => Ok(later),
        Err(e) => Err(e),
    };
    // locked meanwhile: it goes on after the next unlock
    if !s.now() || device.photos_unlocked().is_err() { return; }
    let stage = match end {
        Ok(End::Done) => { if let Err(e) = keep(device, &[]) { eprintln!("photos: {e}"); } "Done" }
        Ok(End::Later(why)) => why,
        Err(e) => { set(&|p| p.failed.push(e.clone())); "Not finished" }
    };
    set(&|p| { p.running = false; p.stage = stage.into(); p.waiting = p.total - p.done; });
}

// every photo in, and the id each has here
fn photos(device: &Device, all: &[Own], set: &dyn Fn(&dyn Fn(&mut Progress))) -> Result<(BTreeMap<Id, Id>, End), String> {
    let mut ids = BTreeMap::new();
    let refuse = |o: &Own, why: &str| set(&|p| { p.failed.push(format!("{}: {why}", o.photo.file)); p.done += 1; });
    let mut at = 0;
    while at < all.len() {
        device.photos_unlocked()?;
        let (mut batch, mut held): (Vec<(&Own, Bring)>, u64) = (Vec::new(), 0);
        while at < all.len() && batch.len() < BATCH && held < BIG {
            let o = &all[at];
            at += 1;
            match one(device, o) {
                Ok(Ready::Here(id)) => { edits(device, o, &id)?; ids.insert(o.id, id); set(&|p| p.done += 1); }
                Ok(Ready::Bring(b)) => { held += o.bytes.len; batch.push((o, b)); }
                Err(e) => refuse(o, &e),
            }
        }
        if batch.is_empty() { continue; }
        let (which, files): (Vec<&Own>, Vec<Bring>) = batch.into_iter().unzip();
        let before = device.refused_for_room();
        let brought = device.photos_bring(files);
        if let Err(e) = &brought { if device.refused_for_room() == before { return Err(e.clone()); } }
        let Ok((added, away)) = brought else { return Ok((ids, End::Later("Waiting for room on this device's disk"))) };
        let mut later = None;
        for (o, (a, _, no_room)) in which.into_iter().zip(added) {
            match a {
                Added::Entry { id, .. } => { edits(device, o, &id)?; ids.insert(o.id, id); set(&|p| p.done += 1); }
                Added::Failed(_) if no_room => later = Some("Waiting for room on this device's disk"),
                Added::Failed(_) if away => later = Some("Waiting for your boxes"),
                Added::Failed(e) => refuse(o, &e),
            }
        }
        if let Some(why) = later { return Ok((ids, End::Later(why))); }
    }
    Ok((ids, End::Done))
}

enum Ready { Here(Id), Bring(Bring) }

// one photo, whole as it was exported: here already, or to be brought in
fn one(device: &Device, o: &Own) -> Result<Ready, String> {
    if !o.whole().map_err(|e| e.to_string())? { return Err("not as it was exported".into()); }
    let mut h = blake3::Hasher::new();
    h.update_reader(o.bytes.open().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let (p, b) = (library_of(device)?, Store(device));
    let mut id = o.id;
    for next in [Some(o.other_id()), None] {
        let Some(trashed) = p.read().library().get(&id).map(|i| i.trashed.is_some()) else {
            return bring(o, id).map(Ready::Bring);
        };
        if p.read().made_from(&b, &id, h.finalize().as_bytes())? {
            // the person wants what they import
            if trashed { p.write().change(&b, &id, now() as i64, |l| l.restore(&id))?; }
            return Ok(Ready::Here(id));
        }
        // another photo has its id here: that one is not touched
        if let Some(next) = next { id = next; }
    }
    Err("another photo has its place".into())
}

fn bring(o: &Own, id: Id) -> Result<Bring, String> {
    let p = &o.photo;
    let given = Given {
        taken: Some(p.taken_seconds), offset_minutes: Some(p.offset_minutes), place: p.place.as_ref().map(|x| (x.lat, x.lon)),
        caption: p.caption.clone(), favourite: p.favourite, hidden: p.hidden, id: Some(id),
    };
    let mut up = Upload { name: p.name.clone(), bytes: Vec::new(), from: Some(own::FROM.into()), modified: p.taken_seconds, given };
    if o.bytes.len >= BIG {
        let bytes = o.bytes.clone();
        return Ok(Bring::Parts(Box::new(move || Ok(Box::new(std::io::BufReader::new(bytes.open()?)))), up));
    }
    o.bytes.open().and_then(|mut f| f.read_to_end(&mut up.bytes)).map_err(|e| e.to_string())?;
    Ok(Bring::Whole(up))
}

// how it was edited, over none alone: an edit made here since stays
fn edits(device: &Device, o: &Own, id: &Id) -> Result<(), String> {
    let Some(r) = &o.photo.edits else { return Ok(()) };
    let p = library_of(device)?;
    if p.read().library().get(id).is_none_or(|i| i.edits.is_some()) { return Ok(()); }
    let put = p.write().edit(&Store(device), id, now() as i64, Some(r.clone()));
    put
}

// the albums in their order, with their words and covers
fn albums(device: &Device, all: &[Album], ids: &BTreeMap<Id, Id>) -> Result<(), String> {
    let (p, b) = (library_of(device)?, Store(device));
    let here = |id: &String| commonty_photos_core::fingerprint::parse(id).and_then(|i| ids.get(&i)).copied();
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
