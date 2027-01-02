//! Correcting when and where photos were taken, one or many at a time
//! (photos.md, Dates and places: the spec): what would change, the change, and
//! its undo. The page, programs and Monty ask the same three things. What a
//! correction is, is in photos-core's dates.rs.
use crate::photos::Store;
use crate::towns::Towns;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::dates::{self, Change, Date, Dates, Said};
use commonty_photos_core::doubts::{self, By, Doubt, Why};
use commonty_photos_core::library::{Item, Place};
use commonty_photos_store::{Photos, Shared};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The corrections that can still be undone, newest last, each with who made
/// it ("" is the person): of this sitting
#[derive(Default)]
struct Undos(Vec<(u64, String, Vec<Undo>)>, u64);
impl OfSitting for Undos {
    const APP: &'static str = "photos";
}
type Undo = ([u8; 32], Dates, Dates);
const MOST_UNDOS: usize = 20;
// so many at once: another change waits for no more than these
const AT_ONCE: usize = 100;

/// What is asked, as the changes it makes: `date` (as a person writes it),
/// `first` (the earliest of them was taken then, the others move with it),
/// `shift` (seconds), `zone`, `fileDate`, `right`, `place` (none takes it
/// away) and `filePlace`.
pub fn changes(asked: &Value, items: &[&Item]) -> Result<Vec<Change>, String> {
    let on = |k: &str| asked[k].as_bool() == Some(true);
    let text = |k: &str| match &asked[k] { Value::Null => Ok(None), Value::String(t) => Ok(Some(t.as_str())), _ => Err(format!("say {k} in words")) };
    let zone = match &asked["zone"] {
        Value::Null => None,
        Value::String(z) => Some(dates::zone(z).ok_or("Write the time zone like +02:00")?),
        z => Some(z.as_i64().and_then(|z| i16::try_from(z).ok()).filter(|z| dates::ZONES.contains(z)).ok_or("There is no such time zone")?),
    };
    let mut out = Vec::new();
    if let Some(t) = text("date")? { out.push(Change::At(dates::read(t)?)); }
    if let Some(t) = text("first")? {
        let to = dates::read(t)?;
        // the first of those that can be moved
        let first = items.iter().map(|i| dates::date(i)).filter(|d| d.sure <= dates::Sure::Day).min_by_key(|d| d.taken).ok_or("None of these has a day to move")?;
        let by = match to.sure {
            dates::Sure::Minute => to.date(first.offset).taken - first.taken,
            // to another day at the same hour
            dates::Sure::Day => to.local - first.local().div_euclid(86_400) * 86_400,
            _ => return Err("Say the day the first was taken".into()),
        };
        out.push(Change::Shift(by));
    }
    match &asked["shift"] {
        Value::Null => {}
        s => out.push(Change::Shift(s.as_i64().ok_or("say how many seconds")?)),
    }
    if let Some(z) = zone { out.push(Change::Zone(z)); }
    if on("fileDate") { out.push(Change::FileDate); }
    if out.len() > 1 && !(out.len() == 2 && matches!(out[..], [Change::At(_), Change::Zone(_)])) { return Err("Ask for one change of the date at a time".into()); }
    // given a date and a zone, the clock said is that zone's
    if let [Change::At(said), Change::Zone(z)] = out[..] { out = vec![Change::At(dates::Said { offset: said.offset.or(Some(z)), ..said })]; }
    if on("right") { out.push(Change::Right); }
    match asked.get("place") {
        None => {}
        Some(Value::Null) => out.push(Change::NoPlace),
        Some(p) => match (p["lat"].as_f64(), p["lon"].as_f64()) {
            (Some(lat), Some(lon)) => out.push(Change::Place(Place { lat, lon })),
            _ => return Err("say the place by its lat and lon".into()),
        },
    }
    if on("filePlace") { out.push(Change::FilePlace); }
    if out.is_empty() { return Err("say what to correct".into()); }
    Ok(out)
}

// what is asked of each: the same of all, or what Check dates proposes for it
enum Asked { All(Vec<Change>), Proposed(HashMap<[u8; 32], [Change; 1]>) }
impl Asked {
    fn of(lib: &Photos, asked: &Value, items: &[&Item], now: i64) -> Result<Asked, String> {
        if asked["proposed"].as_bool() != Some(true) { return Ok(Asked::All(changes(asked, items)?)); }
        if asked.as_object().is_some_and(|a| a.len() > 1) { return Err("Ask for what is proposed by itself".into()); }
        Ok(Asked::Proposed(doubts::doubts(&lib.timeline(), now).into_iter().filter_map(|d| {
            let (to, _) = d.says?;
            Some((d.id, [Change::At(Said { local: to.local(), sure: to.sure, offset: Some(to.offset) })]))
        }).collect()))
    }
    // none for a photo nothing is proposed for: it stays as it is
    fn of_one(&self, i: &Item) -> &[Change] {
        match self { Asked::All(c) => c, Asked::Proposed(all) => all.get(&i.id).map_or(&[], |c| c.as_slice()) }
    }
}

// so many of one kind are shown at a time
const ROWS: usize = 60;

/// Check dates: how many photos have a date that is not to be believed, and
/// with `rows` the photos themselves by why, each with what is proposed.
/// `from`: the first row shown of each. None while the person has it off: then
/// nothing is looked for, and as nothing found is ever kept, nothing is left.
pub fn doubted(device: &Device, lib: &Photos, rows: bool, from: usize) -> Value {
    if !crate::photos_switches::on(device, "dates") { return if rows { json!({ "count": 0, "kinds": [] }) } else { json!({ "count": 0 }) }; }
    let all = doubts::doubts(&lib.timeline(), now());
    if !rows { return json!({ "count": all.len() }); }
    let kinds = [("future", Why::Future), ("firstDay", Why::FirstDay), ("scan", Why::Scan), ("file", Why::FileOnly)].into_iter().filter_map(|(name, why)| {
        let mut of: Vec<(&Item, &Doubt)> = all.iter().filter(|d| d.why == why).filter_map(|d| Some((lib.get(&d.id, false)?, d))).collect();
        if of.is_empty() { return None; }
        // newest first, as in the grid
        of.sort_by_key(|(i, _)| std::cmp::Reverse((i.taken, i.id)));
        let row = |(i, d): &(&Item, &Doubt)| json!({ "id": hex::encode(i.id), "name": i.name, "tile": lib.has_tile(&i.id), "was": shown(&dates::date(i)),
            "to": d.says.map(|(to, _)| shown(&to)), "by": d.says.map(|(_, by)| match by { By::Name => "name", By::Beside => "beside" }) });
        Some(json!({ "why": name, "ids": of.iter().map(|(i, _)| hex::encode(i.id)).collect::<Vec<_>>(), "proposed": of.iter().filter(|(_, d)| d.says.is_some()).map(|(i, _)| hex::encode(i.id)).collect::<Vec<_>>(),
            "rows": of.iter().skip(from).take(ROWS).map(row).collect::<Vec<_>>() }))
    }).collect::<Vec<_>>();
    json!({ "count": all.len(), "kinds": kinds })
}

/// A date for the page: seconds, the clock's offset, and how sure it is.
pub fn shown(d: &Date) -> Value { json!({ "taken": d.taken, "offset": d.offset, "sure": d.sure as u8, "words": dates::words(d) }) }

fn near(towns: &Towns, p: &Option<Place>) -> Value {
    p.as_ref().map_or(Value::Null, |p| json!({ "lat": p.lat, "lon": p.lon, "near": named(towns, p.lat, p.lon) }))
}

/// What a place is called: the town it is in or beside, however small, else
/// the nearest large one.
pub fn named(towns: &Towns, lat: f64, lon: f64) -> Option<&str> { towns.nearest(lat, lon).map(|t| &*t.name).or_else(|| crate::map::near(lat, lon)) }

/// The towns that begin with what was typed, for choosing one; where none
/// does, the address it may be ("12 Main Street, Springfield").
pub fn towns(device: &Device, typed: &str) -> Value {
    const MOST: usize = 6;
    let all = crate::towns::towns(device);
    let found = all.find(typed, MOST);
    if found.is_empty() {
        return crate::streets::address(device, &all, typed, MOST).into_iter().map(|(f, of)| {
            json!({ "name": f.number.map_or(f.name.clone(), |n| format!("{} {n}", f.name)), "of": of, "lat": f.place.lat, "lon": f.place.lon })
        }).collect();
    }
    found.into_iter().map(|t| {
        let of: Vec<&str> = [&*t.region, &*t.country].into_iter().filter(|x| !x.is_empty()).collect();
        json!({ "name": t.name, "of": of.join(", "), "lat": t.place.lat, "lon": t.place.lon })
    }).collect()
}

fn now() -> i64 { commonty_app_device::device::now() as i64 }

// each photo once, in the order they were taken
fn picked<'a>(lib: &'a Photos, ids: &[[u8; 32]], open: bool) -> Result<Vec<&'a Item>, String> {
    if ids.is_empty() { return Err("say which photos".into()); }
    let ids: std::collections::BTreeSet<&[u8; 32]> = ids.iter().collect();
    let mut all = ids.into_iter().map(|i| lib.get(i, open).ok_or_else(|| "no such photo".to_string())).collect::<Result<Vec<_>, _>>()?;
    all.sort_by_key(|i| (i.taken, i.id));
    Ok(all)
}

/// What the change would make of these photos, nothing changed: how many
/// change, how many stay as they are, how many say something else than their
/// files, and the first and the last of them all.
pub fn plan(device: &Device, lib: &Photos, ids: &[[u8; 32]], asked: &Value, open: bool) -> Result<Value, String> {
    let items = picked(lib, ids, open)?;
    let now = now();
    let changes = Asked::of(lib, asked, &items, now)?;
    let (mut rows, mut same) = (Vec::with_capacity(items.len()), 0);
    for i in &items {
        let mut to = (*i).clone();
        for c in changes.of_one(i) { dates::make(&mut to, c, now)?; }
        if dates::date(&to) == dates::date(i) && to.place == i.place && to.dates().right == i.dates().right { same += 1; }
        rows.push((*i, to));
    }
    let towns = crate::towns::towns(device);
    let row = |(i, to): &(&Item, Item)| json!({ "id": hex::encode(i.id), "name": i.name, "tile": lib.has_tile(&i.id),
        "was": shown(&dates::date(i)), "to": shown(&dates::date(to)), "wasPlace": near(&towns, &i.place), "toPlace": near(&towns, &to.place) });
    let corrected = items.iter().filter(|i| i.dates().date.is_some_and(|s| s.to.is_some())).count();
    let placed = items.iter().filter(|i| i.place.is_some()).count();
    Ok(json!({ "count": rows.len() - same, "same": same, "corrected": corrected, "placed": placed, "first": rows.first().map(row), "last": rows.last().map(row) }))
}

/// The change made, by the person or the program `who`. `undo` takes all of it back in one step. Where storage
/// fails part way, what was done is said, and can be undone.
pub fn set(device: &Device, p: &Shared, ids: &[[u8; 32]], asked: &Value, open: bool, who: &str) -> Result<Value, String> {
    let b = Store(device);
    let now = now();
    let (items, changes): (Vec<Item>, Asked) = {
        let lib = p.read();
        let items = picked(&lib, ids, open)?;
        let changes = Asked::of(&lib, asked, &items, now)?;
        // all of it can be done, or none is
        for i in &items { let mut to = (*i).clone(); for c in changes.of_one(i) { dates::make(&mut to, c, now)?; } }
        (items.into_iter().cloned().collect(), changes)
    };
    let (mut undo, mut failed): (Vec<Undo>, Option<String>) = (Vec::new(), None);
    'all: for some in items.chunks(AT_ONCE) {
        let mut lib = p.write();
        for i in some {
            // as it is now: gone, or hidden since, it is left
            let Some(was) = lib.get(&i.id, open).map(Item::dates) else { continue };
            let done = lib.change(&b, &i.id, now, |l| {
                for c in changes.of_one(i) { l.correct(&i.id, c, now)?; }
                Ok(())
            });
            if let Err(e) = done { failed = Some(e); break 'all; }
            if let Some(made) = lib.library().get(&i.id).map(Item::dates).filter(|made| *made != was) { undo.push((i.id, was, made)); }
        }
    }
    let done = undo.len();
    crate::photos_dates_shared::corrected(device, &undo.iter().map(|(id, ..)| *id).collect::<Vec<_>>());
    if let (0, Some(e)) = (done, &failed) { return Err(e.clone()); }
    let token = (done > 0).then(|| device.this_sitting().and_then(|s| s.memory(|u: &mut Undos| {
        u.1 += 1;
        u.0.push((u.1, who.to_string(), undo));
        if u.0.len() > MOST_UNDOS { u.0.remove(0); }
        u.1
    }))).flatten();
    Ok(json!({ "done": done, "undo": token, "failed": failed }))
}

/// A change taken back. What was corrected since, here or on another device,
/// stays: `kept` of them. A program takes back only what it did itself, and
/// only of photos it `may` still reach.
pub fn undo(device: &Device, p: &Shared, token: u64, who: &str, may: &dyn Fn(&Photos, &[u8; 32]) -> bool) -> Result<Value, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let all = sitting.memory(|u: &mut Undos| u.0.iter().find(|(n, by, _)| *n == token && by == who).map(|(_, _, all)| all.clone())).flatten().ok_or("That can't be undone any more")?;
    let b = Store(device);
    let now = now();
    let (mut back, mut kept) = (0, 0);
    for some in all.chunks(AT_ONCE) {
        let mut lib = p.write();
        for (id, was, made) in some {
            // hidden or not: it is this device's own change taken back
            let Some(mut i) = lib.library().get(id).filter(|_| may(&lib, id)).cloned() else { kept += 1; continue };
            if !dates::undo(&mut i, was, made, now) { kept += 1; continue; }
            lib.change(&b, id, now, |l| l.correct_undo(id, was, made, now).map(drop))?;
            back += 1;
        }
    }
    crate::photos_dates_shared::corrected(device, &all.iter().map(|(id, ..)| *id).collect::<Vec<_>>());
    // only once it is back: an undo that failed can be tried again
    sitting.memory(|u: &mut Undos| u.0.retain(|(n, _, _)| *n != token));
    Ok(json!({ "back": back, "kept": kept }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: u8, taken: i64) -> Item {
        serde_json::from_value(json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]),
            "taken": taken, "bytes": 10, "width": 4, "height": 3, "media": 0, "name": "a.jpg", "kind": "jpeg" })).unwrap()
    }
    // 2023-11-14 22:13:20 UTC
    const T: i64 = 1_700_000_000;

    #[test]
    fn what_is_asked_is_one_change_of_the_date_and_one_of_the_place() {
        let (a, b) = (item(1, T), item(2, T + 60));
        let all = [&b, &a];
        let of = |v: Value| changes(&v, &all);
        // the first is said, and the rest move with it
        assert_eq!(of(json!({ "first": "2023-11-14 23:13:20" })).unwrap(), [Change::Shift(3600)]);
        assert_eq!(of(json!({ "first": "13 November 2023" })).unwrap(), [Change::Shift(-86_400)], "another day, the same hour");
        assert!(of(json!({ "first": "1974" })).is_err());
        assert_eq!(of(json!({ "shift": -60 })).unwrap(), [Change::Shift(-60)]);
        assert_eq!(of(json!({ "zone": "+02:00" })).unwrap(), [Change::Zone(120)]);
        let Change::At(said) = of(json!({ "date": "14 June 1974 15:30", "zone": 120 })).unwrap()[0].clone() else { panic!() };
        assert_eq!(said.offset, Some(120));
        assert_eq!(of(json!({ "place": null })).unwrap(), [Change::NoPlace]);
        assert_eq!(of(json!({ "date": "1974", "place": { "lat": 1.0, "lon": 2.0 } })).unwrap().len(), 2);
        for bad in [json!({}), json!({ "shift": 5, "date": "1974" }), json!({ "zone": 5000 }), json!({ "zone": "here" }), json!({ "place": {} }), json!({ "date": 5 }), json!({ "shift": "x" })] {
            assert!(of(bad.clone()).is_err(), "{bad}");
        }
    }

    // Check dates: what is proposed is given to each, and undone in one step
    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn dates_not_to_be_believed_are_found_and_mended_together() {
        crate::register();
        use commonty_app_device::testing::{alone, PIN};
        use crate::photos::PhotosExt;
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        // nothing in them says when they were taken, and two names do
        let names = ["IMG-20180203-WA0001.png", "IMG-20190704-WA0002.png", "plain.png", "secret.png"];
        let ids: Vec<String> = d.photos_add(names.iter().enumerate().map(|(n, name)| (name.to_string(), [b"\x89PNG\r\n\x1a\nIHDR....".as_slice(), &[n as u8; 9]].concat(), T)).collect()).unwrap()
            .as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
        let ask = |v: Value| d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}"));
        let taken = |i: usize| ask(json!({ "do": "details", "id": ids[i] }))["taken"].as_i64().unwrap();
        ask(json!({ "do": "hide", "id": ids[3], "on": true }));
        assert_eq!(ask(json!({ "do": "datesDoubted" })), json!({ "count": 3 }), "a hidden one is not counted");
        let all = ask(json!({ "do": "datesDoubted", "rows": true }));
        let file = &all["kinds"][0];
        assert_eq!((all["kinds"].as_array().unwrap().len(), file["why"].as_str(), file["proposed"].as_array().unwrap().len()), (1, Some("file"), 2));
        assert!(!all.to_string().contains(&ids[3]), "nor named");
        let first = file["rows"].as_array().unwrap().iter().find(|r| r["id"] == ids[0]).unwrap();
        assert_eq!((first["to"]["words"].as_str(), first["by"].as_str()), (Some("3 February 2018"), Some("name")));
        assert!(ask(json!({ "do": "datesDoubted", "rows": true, "from": 3 }))["kinds"][0]["rows"].as_array().unwrap().is_empty());

        // nothing was changed by looking; then each gets its own
        assert_eq!([taken(0), taken(1), taken(2)], [T; 3]);
        let proposed = json!({ "proposed": true });
        assert_eq!(ask(json!({ "do": "datesPlan", "ids": ids[..3], "change": proposed }))["count"], 2);
        let done = ask(json!({ "do": "datesSet", "ids": ids[..3], "change": proposed }));
        assert_eq!(done["done"], 2);
        assert!(taken(0) < taken(1) && taken(1) < T && taken(2) == T);
        assert_eq!(ask(json!({ "do": "datesDoubted" }))["count"], 1);
        ask(json!({ "do": "datesUndo", "undo": done["undo"] }));
        assert_eq!(([taken(0), taken(1)], ask(json!({ "do": "datesDoubted" }))["count"].as_u64()), ([T, T], Some(3)));
        // it is right: asked about no more, and it can be undone
        let right = ask(json!({ "do": "datesSet", "ids": ids[..3], "change": { "right": true } }));
        assert_eq!(ask(json!({ "do": "datesDoubted" }))["count"], 0);
        ask(json!({ "do": "datesUndo", "undo": right["undo"] }));
        assert_eq!(ask(json!({ "do": "datesDoubted" }))["count"], 3);
        assert!(d.photos(&json!({ "do": "datesSet", "ids": ids[..3], "change": { "proposed": true, "right": true } })).is_err());
        // off in Photos' settings there is nothing to check, and on again there is
        assert!(ask(json!({ "do": "switches" })).as_array().unwrap().iter().any(|s| s["key"] == "dates" && s["on"] == true), "its line is in the settings");
        ask(json!({ "do": "switch", "key": "dates", "on": false }));
        assert_eq!(ask(json!({ "do": "datesDoubted", "rows": true })), json!({ "count": 0, "kinds": [] }));
        ask(json!({ "do": "switch", "key": "dates", "on": true }));
        assert_eq!(ask(json!({ "do": "datesDoubted" }))["count"], 3);
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn photos_are_planned_corrected_and_undone_in_one_step() {
        crate::register();
        use crate::photos::PhotosExt;
        use commonty_app_device::testing::{alone, PIN};
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let png = |n: u8| [b"\x89PNG\r\n\x1a\nIHDR....".as_slice(), &[n; 9]].concat();
        let ids: Vec<String> = d.photos_add((1..=3).map(|n| (format!("{n}.png"), png(n), T + i64::from(n) * 60)).collect()).unwrap()
            .as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
        let ask = |v: Value| d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}"));
        let taken = |i: usize| ask(json!({ "do": "details", "id": ids[i] }))["taken"].as_i64().unwrap();
        assert_eq!(ask(json!({ "do": "details", "id": ids[0] }))["dates"]["file_only"], true, "nothing in it says when it was taken");

        // what will change is said, and nothing is changed by that
        let change = json!({ "shift": 3600 });
        let plan = ask(json!({ "do": "datesPlan", "ids": ids, "change": change }));
        assert_eq!((plan["count"].as_u64(), plan["first"]["id"].as_str(), plan["last"]["id"].as_str()), (Some(3), Some(ids[0].as_str()), Some(ids[2].as_str())));
        assert_eq!(plan["first"]["to"]["taken"].as_i64(), Some(T + 60 + 3600));
        assert_eq!(taken(0), T + 60);
        let shifted = ask(json!({ "do": "datesSet", "ids": ids, "change": change }));
        assert_eq!(shifted["done"], 3);
        assert_eq!([taken(0), taken(1), taken(2)], [T + 3660, T + 3720, T + 3780], "their order stays");

        // all one date, with a heading of its own after those of its year
        let one = ask(json!({ "do": "datesSet", "ids": ids[..2], "change": { "date": "about 1974" } }));
        let summary = ask(json!({ "do": "summary", "view": "timeline" }));
        assert_eq!(summary.as_array().unwrap().last().unwrap(), &json!({ "month": 197400, "count": 2, "days": [[0, 2]], "under": 0 }));
        assert_eq!(ask(json!({ "do": "month", "view": "timeline", "month": 197400 }))[0]["sure"], 5);
        // an album's card says it no surer
        let album = "ab".repeat(16);
        ask(json!({ "do": "albumNew", "album": album, "name": "Slides" }));
        ask(json!({ "do": "albumAdd", "album": album, "ids": ids }));
        assert_eq!(ask(json!({ "do": "albums" }))[0]["sure"], json!([5, 0]));

        // one is corrected again: the undo of the two leaves it
        ask(json!({ "do": "datesSet", "ids": [ids[1]], "change": { "date": "June 1968" } }));
        assert_eq!(ask(json!({ "do": "datesUndo", "undo": one["undo"] })), json!({ "back": 1, "kept": 1 }));
        assert_eq!(taken(0), T + 3660);
        assert!(d.photos(&json!({ "do": "datesUndo", "undo": one["undo"] })).is_err(), "undone once");
        assert_eq!(ask(json!({ "do": "datesUndo", "undo": shifted["undo"] })), json!({ "back": 2, "kept": 1 }));
        assert_eq!([taken(0), taken(2)], [T + 60, T + 180]);

        // a place by its town's name, taken away, and back
        let towns = ask(json!({ "do": "towns", "text": "obertraun" }));
        assert_eq!((towns[0]["name"].as_str(), towns[0]["of"].as_str()), (Some("Obertraun"), Some("Upper Austria, Austria")));
        let there = json!({ "place": { "lat": towns[0]["lat"], "lon": towns[0]["lon"] } });
        assert_eq!(ask(json!({ "do": "datesPlan", "ids": ids, "change": there }))["last"]["toPlace"]["near"], "Obertraun");
        ask(json!({ "do": "datesSet", "ids": ids, "change": there }));
        assert_eq!(ask(json!({ "do": "details", "id": ids[0] }))["near"], "Obertraun");
        assert_eq!(ask(json!({ "do": "places" })).as_array().unwrap().len(), 3);
        let found = ask(json!({ "do": "open", "view": "search/obertraun" }));
        assert_eq!(found["summary"].as_array().unwrap_or_else(|| panic!("{found}")).iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>(), 3, "found by its small town");
        let away = ask(json!({ "do": "datesSet", "ids": ids, "change": { "place": null } }));
        assert_eq!(ask(json!({ "do": "places" })), json!([]));
        ask(json!({ "do": "datesUndo", "undo": away["undo"] }));
        assert_eq!(ask(json!({ "do": "places" })).as_array().unwrap().len(), 3);

        // refused whole: nothing of it is done
        assert!(d.photos(&json!({ "do": "datesSet", "ids": ids, "change": { "date": "2150" } })).is_err());
        assert_eq!(taken(0), T + 60);
        // a hidden photo is not corrected, nor planned, while Hidden is closed
        ask(json!({ "do": "hide", "id": ids[0], "on": true }));
        for what in ["datesPlan", "datesSet"] { assert!(d.photos(&json!({ "do": what, "ids": [ids[0]], "change": change })).is_err(), "{what}"); }
        // closed and opened again, it is as it was left
        crate::photos::close_library(&d);
        assert_eq!(ask(json!({ "do": "details", "id": ids[1] }))["sure"], 2);
        d.lock(commonty_app_core::lock::Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        assert!(d.photos(&json!({ "do": "datesUndo", "undo": shifted["undo"] })).is_err());
    }
}
