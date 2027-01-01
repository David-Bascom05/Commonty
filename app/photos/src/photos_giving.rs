//! Photos that go into the family library by themselves (docs/design/photos.md;
//! the record is commonty_photos_store::giving). Only the person's own choice
//! puts one in, a hidden one never goes, and one taken out stays out.
use crate::photos::{library_of, PhotosExt, Store};
use crate::photos_albums::{family, is_family, named, parse, PhotosAlbumsExt};
use crate::photos_talk::millis;
use commonty_accounts_worker::content::Namespace;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_org::org::OrgExt;
use commonty_photos_store::giving::{self, Choice};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, TryLockError};

type Key = [u8; 32];

// how many go in at once: between two such steps a change of mind is heard
const STEP: usize = 50;
// what another device hid or took out must be known here before one goes in
pub(crate) const FRESH: u64 = 3600;

fn id(v: &Value) -> Option<Key> { v.as_str().and_then(commonty_photos_core::fingerprint::parse) }
// the person's own photos in a library, as it was last read or is now
fn mine(view: &Value) -> BTreeSet<Key> {
    view["entries"].as_array().into_iter().flatten().filter(|e| e["by"] == "You").filter_map(|e| id(&e["id"])).collect()
}
fn kept(d: &Device, album: &str) -> Value { d.shared_cache_get(&format!("a/{album}")).unwrap_or(Value::Null) }

/// After a sync, after a choice, and after a photo was hidden: each family
/// library gets what its person's choice lets in, and gives up what they hid
pub(crate) fn round(d: &Device) {
    if d.photos_unlocked().is_err() || !crate::photos::used_here(d) { return; }
    let Ok(rounds) = crate::photos::parts(d).map(|p| p.of::<Rounds>()) else { return };
    // asked for while one runs, which may be past this photo: it goes round again
    rounds.asked.store(true, SeqCst);
    while rounds.asked.load(SeqCst) {
        let _one = match rounds.one.try_lock() { Ok(g) => g, Err(TryLockError::Poisoned(e)) => e.into_inner(), Err(TryLockError::WouldBlock) => return };
        rounds.asked.store(false, SeqCst);
        once(d);
    }
}

#[derive(Default)]
struct Rounds { one: Mutex<()>, asked: AtomicBool }
impl crate::photos_parts::Part for Rounds {
    fn locked(&self) {}
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, _: &Key) -> bool { false }
}

/// After photos were hidden: a family library does not keep them. It may wait
/// for a box, so behind the window; not reached now, the next round does it
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> {
    if a.now == crate::photos_after::Now::Hidden { a.device.behind("photos", |s| round(s.device())); }
    Ok(())
}

fn once(d: &Device) {
    if d.photos_unlocked().is_err() { return; }
    let chosen = match giving::choices(&Store(d)) { Ok(c) => c, Err(e) => return eprintln!("photos: {e}") };
    let mut families: BTreeSet<String> = chosen.iter().map(|c| c.album.clone()).collect();
    families.extend(d.shared_cache_get("albums").unwrap_or_default().as_array().into_iter().flatten().filter(|a| a["family"] == true).filter_map(|a| a["album"].as_str().map(String::from)));
    // and one that was only ever opened by itself: in no list yet, but its view is kept
    let orgs = d.org(&Org::List).unwrap_or_default();
    families.extend(orgs.as_array().into_iter().flatten().filter_map(|o| Some(named(&family(o["id"].as_str()?).ok()?))).filter(|a| !kept(d, a).is_null()));
    for album in &families {
        if let Err(e) = hidden_out(d, album) { eprintln!("photos: a hidden photo is still in the family library: {e}"); }
    }
    if chosen.iter().any(|c| c.on) && d.view_age().is_some_and(|a| a <= FRESH) {
        crate::photos::read_again(d);
        for c in chosen.iter().filter(|c| c.on) {
            if let Err(e) = give(d, c) { eprintln!("photos: nothing more goes into the family library now: {e}"); }
        }
    }
}

fn hidden_out(d: &Device, album: &str) -> Result<(), String> {
    let hidden: Vec<Key> = {
        // and what was drawn of a hidden one
        let drawn = crate::photos_copies::hidden(d, album)?;
        let lib = library_of(d)?;
        let l = lib.read();
        mine(&kept(d, album)).into_iter().filter(|i| drawn.contains(i) || l.library().get(i).is_some_and(|i| i.hidden)).collect()
    };
    if hidden.is_empty() { return Ok(()); }
    let ns = parse(album)?;
    out(d, &ns, &hidden);
    for ids in hidden.chunks(STEP) { d.shared_change(&ns, false, ids)?; }
    d.shared_sync(&ns).map(|_| ())
}

fn give(d: &Device, c: &Choice) -> Result<(), String> {
    let ns = parse(&c.album)?;
    if !is_family(&ns) || named(&ns) != c.album { return Err("not a family library".into()); }
    let b = Store(d);
    let lib = library_of(d)?;
    let mut given = giving::given(&b, &c.album)?;
    // what is in it, however it came there, is not put in again once it is out
    let note = |there: BTreeSet<Key>, given: &mut BTreeSet<String>| -> Result<(), String> {
        let new: Vec<Key> = there.into_iter().filter(|i| !given.contains(&giving::marked(i))).collect();
        giving::gave(&b, &c.album, &new)?;
        given.extend(new.iter().map(giving::marked));
        Ok(())
    };
    note(mine(&kept(d, &c.album)), &mut given)?;
    let goes = |given: &BTreeSet<String>| -> Vec<Key> { giving::lets(lib.read().library(), c).into_iter().filter(|i| !given.contains(&giving::marked(i))).collect() };
    if goes(&given).is_empty() { return Ok(()); }
    let now = d.shared_family(&ns.record)?;
    if now["canAdd"] != true { return Err("its members may only look at it".into()); }
    note(mine(&now), &mut given)?;
    // an edited copy has its original's date and may be the person's alone:
    // it goes only when they say so (photos-shared-albums.md, An edited photo in an album)
    let ids = by_itself(d, goes(&given))?;
    for step in ids.chunks(STEP) {
        d.photos_unlocked()?;
        // the person may have thought better of it, or hidden one
        if giving::choice(&b, &c.album)?.as_ref() != Some(c) { break; }
        let still: BTreeSet<Key> = by_itself(d, { let l = lib.read(); giving::lets(l.library(), c) })?.into_iter().collect();
        let step: Vec<Key> = step.iter().filter(|i| still.contains(*i)).copied().collect();
        if step.is_empty() { continue; }
        d.shared_change(&ns, true, &step)?;
        giving::gave(&b, &c.album, &step)?;
    }
    if !ids.is_empty() { d.shared_sync(&ns)?; }
    Ok(())
}

// The copies the person saved of their edited photos, marked as a library's
// photos are, under a name no library has
const COPIES: &str = "copies";

/// A copy was saved: it goes into no library by itself, also once it is a file
/// of its own and no edit shows that it was one. Saved it is: where this fails
/// its edit keeps it out, and it is marked below
pub(crate) fn stays(d: &Device, copy: &Key) {
    if let Err(e) = giving::gave(&Store(d), COPIES, &[*copy]) { eprintln!("photos: a copy is marked later: {e}"); }
}

/// Those of them that may go in by themselves at all; an edited one not marked
/// yet is marked
fn by_itself(d: &Device, ids: Vec<Key>) -> Result<Vec<Key>, String> {
    let copies = giving::given(&Store(d), COPIES)?;
    let (mut goes, mut edited) = (Vec::new(), Vec::new());
    {
        let lib = library_of(d)?;
        let l = lib.read();
        for i in ids.into_iter().filter(|i| !copies.contains(&giving::marked(i))) {
            match l.get(&i, false) { Some(x) if x.edits.is_none() => goes.push(i), Some(_) => edited.push(i), None => {} }
        }
    }
    if !edited.is_empty() { giving::gave(&Store(d), COPIES, &edited)?; }
    Ok(goes)
}

/// The person takes these out of a family library: none goes in by itself again
pub(crate) fn out(d: &Device, ns: &Namespace, ids: &[Key]) {
    if !is_family(ns) { return; }
    // (where the record does not read nothing goes in by itself either)
    if let Err(e) = giving::gave(&Store(d), &named(ns), ids) { eprintln!("photos: what was taken out not noted: {e}"); }
}

// what the window chose: `since`, or the person's own albums
fn chosen(d: &Device, album: &str, action: &Value) -> Result<Choice, String> {
    let albums: Vec<String> = action["albums"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
    let since = action["since"].as_i64();
    let there = { let lib = library_of(d)?; let l = lib.read(); albums.iter().all(|a| l.library().albums.contains_key(a)) };
    if !there || (since.is_none() && albums.is_empty()) || (since.is_some() && !albums.is_empty()) { return Err("say which photos".into()); }
    Ok(Choice { album: album.to_string(), on: true, since, albums, at: millis(), more: Default::default() })
}

/// The window's requests (giving.js)
pub(crate) fn asked(d: &Device, action: &Value) -> Result<Value, String> {
    let ns = parse(action["album"].as_str().unwrap_or_default())?;
    if !is_family(&ns) { return Err("not a family library".into()); }
    let album = named(&ns);
    let b = Store(d);
    let now = || -> Result<Value, String> {
        let c = giving::choice(&b, &album)?.unwrap_or_default();
        Ok(json!({ "on": c.on, "since": c.since, "albums": c.albums }))
    };
    match action["do"].as_str().unwrap_or_default() {
        "sharedGiving" => now(),
        // how many would go in now, before the person says yes
        "sharedGivingWould" => {
            let c = chosen(d, &album, action)?;
            let (given, there) = (giving::given(&b, &album)?, mine(&kept(d, &album)));
            let lib = library_of(d)?;
            let ids: Vec<Key> = { let l = lib.read(); giving::lets(l.library(), &c) }.into_iter().filter(|i| !there.contains(i) && !given.contains(&giving::marked(i))).collect();
            let (all, count) = (ids.len(), by_itself(d, ids)?.len());
            Ok(json!({ "count": count, "edited": all - count }))
        }
        "sharedGivingSet" => {
            let c = if action["on"] == true { chosen(d, &album, action)? } else {
                Choice { album: album.clone(), on: false, at: millis(), ..giving::choice(&b, &album)?.unwrap_or_default() }
            };
            giving::choose(&b, c)?;
            d.behind("photos", |s| round(s.device()));
            now()
        }
        _ => Err("not a Photos request".into()),
    }
}
