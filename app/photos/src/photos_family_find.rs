//! A family library in the one search (docs/design/photos-search.md, The
//! family library): found by day, by who added a photo and by what it shows.
//! Every member's own device looks at it, after the person's own photos, and
//! keeps what it learned for itself alone: nothing of it goes to the others.
use crate::photos_albums::{family, named, PhotosAlbumsExt};
use crate::photos_find::CHIPS;
use crate::photos_by_look::{breathe, calm, Dear, Heat, PEOPLE};
use crate::photos_search::{days_apart, Query, MONTHS};
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::find::{says, Ask, Chip, Found, Hit, How, narrowing};
use commonty_app_device::shelf::{self, Shelved};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_app_looks::{self as looks, kept};
use commonty_app_org::prelude::*;
use commonty_photos_core::index::civil;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const APP: &str = "photos";
/// How often the boxes are asked what is in them; a change the feed tells of is read at once
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 * 60 });
/// Kept together
const TOGETHER: usize = 64;
/// Pictures in a row that could not be read: the rest waits
const AWAY: usize = 3;
/// The spaces whose library is this person's too, by their records
const FAMILIES: &str = "families";

/// What they show
pub(crate) struct Pictures;
impl Shelved for Pictures {
    const APP: &'static str = APP;
    const FOLDER: &'static str = "photos-family";
    const SEALED: &'static str = "commonty photos family 1";
}

/// One photo of a library, as its page has it
struct One { id: String, tile: Option<String>, taken: i64, offset: i16, video: bool, by: String, looks: Arc<str> }

/// The libraries as last read, and when the boxes were asked
#[derive(Default)]
struct Read { of: HashMap<String, Arc<Vec<One>>>, asked: Option<Instant> }
impl OfSitting for Read { const APP: &'static str = APP; }

/// What this device keeps of the shared albums is another: read again at the next search
pub(crate) fn changed(d: &Device) {
    if let Some(s) = d.this_sitting() { s.memory(|r: &mut Read| r.of.clear()); }
}

fn families(d: &Device) -> Option<Vec<String>> {
    Some(d.shared_cache_get(FAMILIES)?.as_array()?.iter().filter_map(|r| r.as_str().map(String::from)).collect())
}

/// A space's library as it was last seen here; one that is not this person's has nothing
fn library(s: &Sitting, record: &str) -> Result<Arc<Vec<One>>, String> {
    if let Some(l) = s.memory(|r: &mut Read| r.of.get(record).cloned()).ok_or("locked")? { return Ok(l); }
    let d = s.device();
    let album = named(&family(record)?);
    let view = if families(d).is_none_or(|f| f.iter().any(|r| r == record)) { d.shared_cache_get(&format!("a/{album}")) } else { None };
    let one = |e: &Value| {
        let (id, tile) = (e["id"].as_str()?.to_string(), e["tile"].as_str().map(String::from));
        // (a tile changed is another picture)
        let looks = kept::id_of(&format!("{album}/{id}-{}", tile.as_deref().unwrap_or_default()));
        Some(One { tile, taken: e["taken"].as_i64()?, offset: e["offset"].as_i64().and_then(|o| o.try_into().ok()).unwrap_or(0), video: e["media"] == 1, by: e["by"].as_str().unwrap_or_default().into(), looks, id })
    };
    let mut all: Vec<One> = view.iter().filter_map(|v| v["entries"].as_array()).flatten().filter_map(one).collect();
    all.sort_by(|a, b| b.taken.cmp(&a.taken).then_with(|| a.id.cmp(&b.id)));
    let all = Arc::new(all);
    s.memory(|r: &mut Read| r.of.insert(record.into(), all.clone())).ok_or("locked")?;
    Ok(all)
}

fn day(o: &One) -> (i64, i64, i64) { civil((o.taken + i64::from(o.offset) * 60).div_euclid(86_400)) }
fn chips_of(o: &One) -> Vec<(&'static str, String)> {
    let mut all = vec![("person", o.by.clone()), ("year", day(o).0.to_string())];
    if o.video { all.push(("kind", "Videos".into())); }
    all
}

/// What is found in one: by day and by who added it, then by what it shows
pub(crate) fn find(ask: &Ask) -> Result<Found, String> {
    let s = ask.sitting();
    let all = library(s, &ask.space)?;
    let allowed = |o: &One| ask.chips.is_empty() || { let is = chips_of(o); ask.chips.iter().all(|c| is.iter().any(|(k, v)| *k == c.kind && *v == c.value)) };
    // (days in words are measured as in the person's own library)
    let now = crate::photos::search_now(&crate::photos::library_of(s.device())?.read(), None);
    let query = Query::of(&ask.words, now);
    let of = |q: &Query, o: &One| q.holds(o.taken, o.offset, |w| says(w, &o.by) || (w.len() >= 3 && o.video && "videos".starts_with(w)));
    let mut found: Vec<&One> = all.iter().filter(|o| allowed(o) && (ask.words.is_empty() || of(&query, o))).collect();
    let names = found.len();
    if !ask.words.is_empty() && !ask.ended() {
        let (show, days) = days_apart(&ask.words, now);
        let by: HashMap<&Arc<str>, &One> = all.iter().map(|o| (&o.looks, o)).collect();
        let named: HashSet<&str> = found.iter().map(|o| o.id.as_str()).collect();
        // (what is kept is of every library: this one's alone are in `by`)
        let like = kept::like::<Pictures>(s, &show);
        found.extend(like.iter().filter_map(|i| by.get(i).copied()).filter(|o| !named.contains(o.id.as_str()) && allowed(o) && days.as_ref().is_none_or(|q| of(q, o))));
    }
    let chips: Vec<Chip> = narrowing(found.len(), found.iter().flat_map(|o| chips_of(o)), &["person", "year", "kind"], CHIPS, &ask.chips);
    let album = named(&family(&ask.space)?);
    let hits = found.iter().take(ask.most).enumerate().map(|(n, o)| {
        let (y, m, d) = day(o);
        Hit {
            id: o.id.clone(), title: format!("{d} {} {y}", MONTHS[(m - 1) as usize]), under: format!("Added by {}", o.by), at: Some(o.taken),
            how: if n < names { How::Named } else { How::Looks }, line: None,
            picture: Some(o.tile.as_ref().map_or_else(|| format!("{album}/s/{}", o.id), |t| format!("{album}/t/{}-{t}", o.id))),
            open: ("photos".into(), json!({ "shared": o.id })),
        }
    }).collect();
    Ok(Found { n: Some(found.len()), more: found.len() > ask.most, hits, chips, ..Found::default() })
}

/// What is in the libraries now, and looked at. Off: nothing is, and what was learned goes
pub(crate) fn pass(s: &Sitting, on: bool) -> Result<(), String> {
    let d = s.device();
    if !on {
        forget(d);
        return Ok(());
    }
    let mut dear = Dear::default();
    // (without a network, what was last seen)
    let asked = ask_boxes(s, &mut dear);
    let mut all = Vec::new();
    for f in families(d).unwrap_or_default() { all.push((named(&family(&f)?), library(s, &f)?)); }
    let there: HashSet<&str> = all.iter().flat_map(|(_, l)| l.iter().map(|o| &*o.looks)).collect();
    kept::tidy::<Pictures>(d, &|id| !there.contains(id));
    // (anybody of the family may have added them)
    if !looks::APART || !Heat::default().plugged() { return asked; }
    let Some(shelf) = shelf::of::<Pictures>(d) else { return asked };
    let mut due: Vec<(&String, &One)> = all.iter().flat_map(|(a, l)| l.iter().map(move |o| (a, o))).filter(|(_, o)| !shelf.has(&o.looks)).collect();
    if due.is_empty() { return asked; }
    if !looks::here(d) { return looks::get(d, crate::photos_by_look::on, crate::photos_by_look::watch); }
    due.sort_by_key(|(_, o)| std::cmp::Reverse(o.taken));
    let Some(eyes) = looks::eyes(s)? else { return asked };
    let mut held = Vec::new();
    let (mut heat, mut away, began) = (Heat::default(), 0, Instant::now());
    let mut told = asked;
    for (album, o) in due {
        // the person's own new photos come before the rest of these
        if began.elapsed() > PEOPLE { break; }
        if let Err(e) = calm(s, &mut heat) { told = Err(e); break; }
        let at = Instant::now();
        let picture = match o.tile.as_ref().and_then(|t| d.shared_tile_local(s, album, &format!("{}-{t}", o.id))) {
            Some(p) => p,
            None if dear.now() => continue,
            None => match d.photo_shared_bytes(&format!("{album}/s/{}", o.id)) {
                Ok(p) => { away = 0; p }
                Err(e) => { away += 1; if away == AWAY { told = Err(e); break; } continue; }
            },
        };
        match kept::look(&eyes, o.looks.clone(), &picture) {
            Ok(k) => held.push(k),
            Err(e) => { told = Err(e); break; }
        }
        if held.len() >= TOGETHER { shelf::add::<Pictures>(d, std::mem::take(&mut held)); }
        breathe(s, at.elapsed());
    }
    if s.now() { shelf::add::<Pictures>(d, held); }
    told
}

/// Switched off: nothing that was learned stays
pub(crate) fn forget(d: &Device) { kept::tidy::<Pictures>(d, &|_| true); }
/// This device is no longer the account's
pub(crate) fn remove(d: &Device) { shelf::remove::<Pictures>(d); }

/// Which libraries there are and what is in each, so that one nobody opened here is searched too
fn ask_boxes(s: &Sitting, dear: &mut Dear) -> Result<(), String> {
    let d = s.device();
    // (a device that stands alone has no family)
    if d.account_key().is_err() || d.users().is_err() || dear.now() { return Ok(()); }
    // said before it is done: without a network it is not tried at every turn
    if s.memory(|r: &mut Read| { let soon = r.asked.is_some_and(|t| t.elapsed() < AGAIN); if !soon { r.asked = Some(Instant::now()); } soon }).ok_or("locked")? { return Ok(()); }
    let orgs = d.org(&Org::List)?;
    let before = families(d).unwrap_or_default();
    let now: Vec<String> = orgs.as_array().into_iter().flatten().filter_map(|o| {
        let id = o["id"].as_str()?;
        // one whose record could not be read now stays as it was
        if !o["error"].is_null() { return before.iter().any(|b| b == id).then(|| id.to_string()); }
        o["sections"].as_array()?.iter().any(|x| x == "photos").then(|| id.to_string())
    }).collect();
    if now != before || families(d).is_none() { d.shared_cache_put(FAMILIES, &json!(now))?; }
    let mut told = Ok(());
    for f in &now { if let Err(e) = d.shared_family(f) { told = Err(e); } }
    told
}
