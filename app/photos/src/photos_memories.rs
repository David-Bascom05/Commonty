//! Memories (photos.md, Memories: the spec), on this device: each photo is
//! looked at once, in its tile, behind the window and with nothing asked of
//! anyone (`look`); which memories there are is worked out when they are
//! asked for, from the library as it is then (`row`), so one hidden, deleted
//! or put away is in none from that moment. Nothing of them leaves the
//! account, and nothing is ever told outside Photos.
use crate::map::near;
use crate::photos::Store;
use crate::photos_switches::on;
use commonty_app_device::device::{now, Device};
use commonty_photos_core::dates;
use commonty_photos_core::exif::days_from_civil;
use commonty_photos_core::index::{civil, Media};
use commonty_photos_core::memories::{self, Away, Kind, Memory, Photo, Seen};
use commonty_photos_core::{library::Item, pack};
use commonty_photos_store::{memories as kept, Photos, Shared};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

// what was seen of each photo, sealed on this device alone
const SEEN: &str = "memories-seen";
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

type Looks = BTreeMap<String, Option<Seen>>;
// one that does not read is made again
fn looks(lib: &Photos) -> Looks { lib.local(SEEN).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn keep(lib: &Photos, all: &Looks) -> Result<(), String> { lib.put_local(SEEN, &serde_json::to_vec(all).map_err(|e| e.to_string())?) }

// a photo that may be in a memory: no screenshot, no film; Hidden and Trash
// are not in the timeline, and others' photos are not in the library. Nor
// is a collage in one: it may have photos of a day put away
fn may(i: &Item) -> bool { commonty_photos_store::library::collages::of(i).is_none() && !i.hidden && i.trashed.is_none() && !i.archived() && !i.screenshot && i.media != Media::Video as u8 }

/// Looks at the photos that were not yet, from the packs of tiles this device
/// holds. `go` says whether to go on.
pub fn look(shared: &Shared, go: impl Fn() -> bool) -> Result<(), String> {
    let mut all = looks(&shared.read());
    let had = all.len();
    let mut new = 0;
    let packs = shared.read().grid_packs();
    for (name, (_, ids)) in packs.iter().rev() {
        if !go() { return Ok(()); }
        let missing: Vec<[u8; 32]> = { let lib = shared.read(); ids.iter().filter(|i| !all.contains_key(&hex::encode(i)) && lib.get(i, false).is_some_and(may)).copied().collect() };
        if missing.is_empty() { continue; }
        let Some(bytes) = shared.read().pack_held(name) else { continue };
        let Ok(table) = pack::table(&bytes) else { continue };
        // one that does not read is not tried at every pass
        for (id, at) in table.into_iter().filter(|(id, _)| missing.contains(id)) {
            all.insert(hex::encode(id), commonty_photos_render::seen(&bytes[at]));
            new += 1;
        }
    }
    if !go() { return Ok(()); }
    // nothing stays of one hidden or gone since
    let lib = shared.read();
    all.retain(|id, _| commonty_photos_core::fingerprint::parse(id).is_some_and(|i| lib.get(&i, false).is_some_and(may)));
    if new > 0 || all.len() < had { keep(&lib, &all)?; }
    Ok(())
}

/// Some were hidden: what was seen of them goes at once.
pub fn tidy(lib: &Photos) -> Result<(), String> {
    let mut all = looks(lib);
    let had = all.len();
    all.retain(|id, _| lib.library().items.get(id).is_some_and(may));
    if all.len() == had { Ok(()) } else { keep(lib, &all) }
}

/// What follows a change to photos.
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> { tidy(&a.lib.read()) }

/// Whether a pass is under way, of the open library: one at a time.
#[derive(Default)]
pub struct Looking(AtomicBool);
struct Done<'a>(&'a Looking);
impl Drop for Done<'_> { fn drop(&mut self) { self.0.0.store(false, Ordering::SeqCst); } }

/// The pass behind the window, for this sitting.
pub fn pass(device: &Device, lib: &Shared, one: &Looking) {
    let Some(s) = device.this_sitting() else { return };
    if one.0.swap(true, Ordering::SeqCst) { return; }
    let _done = Done(one);
    if !on(device, "memories") { return; }
    if let Err(e) = look(lib, || s.now()) { eprintln!("photos: not all looked at for memories: {e}"); }
    // turned off meanwhile: nothing of it stays
    if !on(device, "memories") { if let Err(e) = forget(device) { eprintln!("photos: {e}"); } }
}

/// Memories are off: all that was worked out for them goes.
pub fn forget(device: &Device) -> Result<(), String> {
    let lib = crate::photos::library_of(device)?;
    if lib.read().local(SEEN)?.is_some_and(|b| b != b"{}") { keep(&lib.read(), &Looks::new())?; }
    kept::forget(&Store(device))
}

fn photos(lib: &Photos) -> Vec<Photo> {
    let looks = looks(lib);
    lib.timeline().into_iter().filter(|i| may(i)).map(|i| {
        let place = i.place.as_ref().filter(|p| p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0).map(|p| (p.lat, p.lon));
        // as the person corrected it, and as sure as they were
        Photo::of(i.id, &dates::date(i), place, i.favourite, looks.get(&hex::encode(i.id)).copied().flatten())
    }).collect()
}
fn put_away(device: &Device) -> Result<Vec<Away>, String> { Ok(kept::away(&Store(device))?.into_values().map(|p| p.away).collect()) }

/// The memories of a day, the ones not seen yet first.
pub fn row(device: &Device, today: i64) -> Result<Vec<Memory>, String> { row_of(device, today, |_| true) }

/// As `row`, of the photos one who asks may see: the others are in none, and
/// nothing tells of them.
pub fn row_of(device: &Device, today: i64, may_see: impl Fn(&[u8; 32]) -> bool) -> Result<Vec<Memory>, String> {
    let b = Store(device);
    let s = commonty_photos_store::switches::read(&b)?;
    if !s.on("memories") { return Ok(vec![]); }
    let (lib, away) = (crate::photos::library_of(device)?, put_away(device)?);
    let mut all = photos(&lib.read());
    all.retain(|p| may_see(&p.id));
    let mut out = memories::of(all, &away, |k| s.on(k.key()), today);
    kept::unseen_first(&mut out, &kept::seen(&b, today));
    Ok(out)
}

/// The best photos of some days, of those one who asks may see, without what was put away.
pub fn between(device: &Device, from: i64, to: i64, may_see: impl Fn(&[u8; 32]) -> bool) -> Result<Vec<[u8; 32]>, String> {
    let (lib, away) = (crate::photos::library_of(device)?, put_away(device)?);
    let mut all = photos(&lib.read());
    all.retain(|p| may_see(&p.id));
    Ok(memories::between(all, &away, from, to, memories::MOST))
}

/// The photos that may be in a memory now: none hidden, deleted or put away.
pub fn may_show(device: &Device) -> Result<std::collections::BTreeSet<[u8; 32]>, String> {
    let (lib, away) = (crate::photos::library_of(device)?, put_away(device)?);
    let all = photos(&lib.read());
    Ok(memories::without(all, &away).iter().map(|p| p.id).collect())
}

/// A day as "2026-08-09", counted from 1970.
pub fn day(text: &str) -> Result<i64, String> {
    let wrong = || format!("not a day: {text}");
    let n: Vec<i64> = text.split('-').map(|p| if p.bytes().all(|c| c.is_ascii_digit()) { p.parse().ok() } else { None }).collect::<Option<_>>().ok_or_else(wrong)?;
    let &[y, m, d] = &n[..] else { return Err(wrong()) };
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) { return Err(wrong()); }
    let day = days_from_civil(y, m, d);
    if civil(day) == (y, m, d) { Ok(day) } else { Err(wrong()) }
}
pub fn day_text(day: i64) -> String { let (y, m, d) = civil(day); format!("{y:04}-{m:02}-{d:02}") }

/// Some days as a person writes them: "9 to 16 August 2025".
pub fn days_named(from: i64, to: i64) -> String {
    let ((y, m, d), (y2, m2, d2)) = (civil(from), civil(to));
    let month = |m: i64| MONTHS[(m - 1) as usize];
    let end = format!("{d2} {} {y2}", month(m2));
    if from == to { end } else if (y, m) == (y2, m2) { format!("{d} to {end}") } else if y == y2 { format!("{d} {} to {end}", month(m)) } else { format!("{d} {} {y} to {end}", month(m)) }
}

/// What it is called, and the line under that.
pub fn named(m: &Memory, today: i64) -> (String, String) {
    let town = m.place.and_then(|(lat, lon, _)| near(lat, lon));
    let ((y, month, _), days) = (civil(m.from), days_named(m.from, m.to));
    match m.kind {
        Kind::OnThisDay => { let n = civil(today).0 - y; (if n == 1 { "1 year ago".into() } else { format!("{n} years ago") }, days) }
        Kind::Trips => (town.unwrap_or("A trip").into(), days),
        Kind::Events => match town { Some(t) => (days, t.into()), None => (days, String::new()) },
        Kind::BestOf => (if m.to - m.from > 31 { format!("Best of {y}") } else { format!("Best of {}", MONTHS[(month - 1) as usize]) }, if m.to - m.from > 31 { String::new() } else { y.to_string() }),
        Kind::ThenAndNow => ("Then and now".into(), town.map_or(String::new(), |t| format!("{t}, ")) + &format!("{y} and {}", civil(m.to).0)),
    }
}

/// One as the page and a program are told it.
pub fn told(m: &Memory, today: i64) -> Value {
    let (title, under) = named(m, today);
    json!({ "key": m.key, "kind": m.kind, "title": title, "under": under, "days": days_named(m.from, m.to), "from": day_text(m.from), "to": day_text(m.to),
        "place": m.place.map(|(lat, lon, km)| json!({ "lat": lat, "lon": lon, "km": km, "name": near(lat, lon) })),
        "ids": m.ids.iter().map(hex::encode).collect::<Vec<_>>() })
}

/// A program's: the memories of a day (this one, unless it says), or the best
/// photos of the days it names. `reach` is what it was given, None all of it.
pub fn program(device: &Device, on_day: Option<&str>, from: Option<&str>, to: Option<&str>, reach: Option<&std::collections::BTreeSet<[u8; 32]>>) -> Result<Value, String> {
    if !on(device, "memories") { return Err("memories are off in Photos' settings".into()); }
    let may_see = |id: &[u8; 32]| reach.is_none_or(|r| r.contains(id));
    if let (Some(from), Some(to)) = (from, to) {
        let (from, to) = (day(from)?, day(to)?);
        let ids = between(device, from, to, may_see)?;
        return Ok(json!({ "days": days_named(from, to), "ids": ids.iter().map(hex::encode).collect::<Vec<_>>() }));
    }
    let today = match on_day { Some(d) => day(d)?, None => commonty_app_device::second::today().map_or(Ok(now() as i64 / 86_400), |d| day(&d))? };
    Ok(json!({ "memories": row_of(device, today, may_see)?.iter().map(|m| told(m, today)).collect::<Vec<_>>() }))
}

fn away_named(a: &Away) -> String {
    match a {
        Away::Days { from, to } => days_named(*from, *to),
        Away::Place { lat, lon, .. } => near(*lat, *lon).map_or_else(|| format!("{lat:.3}, {lon:.3}"), String::from),
    }
}

/// The window's: the row of a day, one seen, one never again, and the list of
/// those in Settings, to take back.
pub fn ask(device: &Device, action: &Value) -> Result<Value, String> {
    let b = Store(device);
    let text = |k: &str| action[k].as_str().ok_or(format!("say its {k}"));
    match action["do"].as_str() {
        Some(d) if d.starts_with("memoryVideo") => crate::photos_film::ask(device, action),
        Some("memories") => {
            let today = day(text("day")?)?;
            let seen = kept::seen(&b, today);
            let (all, lib) = (row(device, today)?, crate::photos::library_of(device)?);
            let lib = lib.read();
            Ok(json!(all.iter().map(|m| {
                let mut t = told(m, today);
                t["seen"] = json!(seen.contains_key(&m.key));
                // as the grid is told of them: with which edits each shows
                t["photos"] = json!(m.ids.iter().map(|i| json!({ "id": hex::encode(i), "edit": lib.get(i, false).and_then(crate::photos::shown_as) })).collect::<Vec<_>>());
                t
            }).collect::<Vec<_>>()))
        }
        Some("memorySeen") => { kept::saw(&b, text("key")?, day(text("day")?)?)?; Ok(json!({ "ok": true })) }
        Some("memoryAway") => {
            let what = if action["place"].is_object() {
                let n = |k: &str| action["place"][k].as_f64().ok_or("say which place");
                Away::Place { lat: n("lat")?, lon: n("lon")?, km: n("km")? }
            } else { Away::Days { from: day(text("from")?)?, to: day(text("to")?)? } };
            kept::put_away(&b, &what, now() as i64)?;
            Ok(json!({ "key": kept::key(&what) }))
        }
        Some("memoryBack") => { kept::take_back(&b, text("key")?)?; list(device) }
        _ => list(device),
    }
}
fn list(device: &Device) -> Result<Value, String> {
    let mut all: Vec<_> = kept::away(&Store(device))?.into_iter().collect();
    // the last one put away first
    all.sort_by(|a, b| b.1.at.cmp(&a.1.at).then(a.0.cmp(&b.0)));
    Ok(json!(all.iter().map(|(key, p)| json!({ "key": key, "name": away_named(&p.away) })).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_read_as_it_is_written_and_nothing_else_is() {
        for d in ["2024-02-29", "1999-12-31"] { assert_eq!(day_text(day(d).unwrap()), d); }
        for bad in ["2025-02-29", "2025-13-01", "2025-00-10", "2025-1", "", "-5-1-1", "2025-01-01-01", "+2025-01-01", "99999999999999999999-01-01"] { assert!(day(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn days_are_named_as_a_person_writes_them() {
        let n = |a, b| days_named(day(a).unwrap(), day(b).unwrap());
        assert_eq!(n("2025-08-09", "2025-08-09"), "9 August 2025");
        assert_eq!(n("2025-08-09", "2025-08-16"), "9 to 16 August 2025");
        assert_eq!(n("2025-07-30", "2025-08-02"), "30 July to 2 August 2025");
        assert_eq!(n("2025-12-30", "2026-01-02"), "30 December 2025 to 2 January 2026");
    }
}
