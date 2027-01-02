//! `photos.edit { date, place }`: when and where photos were taken, corrected
//! by a program or Monty (docs/design/photos-dates.md). What is asked is put as
//! the page asks it, and photos_dates.rs does it.
use crate::photos_agent::{id_of, reached};
use crate::photos_dates as it;
use crate::towns::fold;
use commonty_agent::proto::{Grant, PhotosEdit};
use commonty_app_device::device::Device;
use commonty_photos_core::dates::{self, Date, Sure};
use commonty_photos_store::Shared;
use serde_json::{json, Map, Value};

/// Whether an edit is one of these, and not of how the photo looks
pub fn its(e: &PhotosEdit) -> bool { e.tools.contains_key("date") || e.tools.contains_key("place") }

/// The edit done, or with `preview` what it would change. `may` is asked once
/// for so many photos before any is changed.
pub fn edit(device: &Device, p: &Shared, e: &PhotosEdit, program: &str, grant: &Grant, may: &mut dyn FnMut(usize) -> Result<(), String>) -> Result<Value, String> {
    if e.was.is_some() || e.to.is_some() || e.another || e.tools.keys().any(|k| k != "date" && k != "place") { return Err("date and place are asked for by themselves, without other tools".into()); }
    if let Some(n) = undo(&e.tools)? {
        if e.preview { return Err("there is no preview of an undo".into()); }
        return it::undo(device, p, n, program, &|lib, id| reached(lib, grant, id).is_some());
    }
    let ids = if e.id.is_empty() { &e.ids[..] } else { std::slice::from_ref(&e.id) }.iter().map(|i| id_of(i)).collect::<Result<Vec<_>, _>>()?;
    let asked = asked(device, &e.tools)?;
    let plan = || {
        let lib = p.read();
        if ids.iter().any(|i| reached(&lib, grant, i).is_none()) { return Err("no such photo".to_string()); }
        it::plan(device, &lib, &ids, &asked, false)
    };
    let to = plan()?;
    let (count, same) = (to["count"].as_u64().unwrap_or(0), &to["same"]);
    let row = |r: &Value| json!({ "id": r["id"], "was": r["was"]["words"], "to": r["to"]["words"], "wasPlace": r["wasPlace"], "toPlace": r["toPlace"] });
    let mut said = json!({ "count": count, "same": same, "first": row(&to["first"]), "last": row(&to["last"]) });
    if e.preview || count == 0 { return Ok(said); }
    may(count as usize)?;
    // the question may have stood long: still all of them, and as they are now
    plan()?;
    let done = it::set(device, p, &ids, &asked, false, program)?;
    for k in ["done", "undo", "failed"] { said[k] = done[k].clone(); }
    Ok(said)
}

fn undo(tools: &Map<String, Value>) -> Result<Option<u64>, String> {
    let Some(n) = tools.get("date").map(|d| &d["undo"]).filter(|n| !n.is_null()) else { return Ok(None) };
    if tools.len() > 1 || tools["date"].as_object().is_some_and(|d| d.len() > 1) { return Err("an undo is asked for by itself".into()); }
    n.as_u64().map(Some).ok_or_else(|| "undo takes the number the change gave".into())
}

// as the page asks it (photos_dates::changes)
fn asked(device: &Device, tools: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if let Some(date) = tools.get("date") {
        const TAKES: &str = "date takes at, sure, first, shift, zone, file, right or undo";
        let date = date.as_object().ok_or(TAKES)?;
        for (k, v) in date {
            let (k, v) = match k.as_str() {
                "at" => ("date", json!(surely(v.as_str().ok_or("say at in words, like June 1974")?, &date.get("sure").cloned().unwrap_or_default())?)),
                "sure" if date.contains_key("at") => continue,
                "sure" => return Err("sure goes with at".into()),
                "first" => ("first", v.clone()),
                "shift" => ("shift", json!(match v { Value::String(s) => seconds(s)?, v => v.as_i64().ok_or("shift takes seconds, or words like +1d 2h")? })),
                "zone" => ("zone", v.clone()),
                "file" => ("fileDate", v.clone()),
                "right" => ("right", v.clone()),
                _ => return Err(TAKES.into()),
            };
            out.insert(k.into(), v);
        }
    }
    match tools.get("place") {
        None => {}
        Some(Value::String(t)) => { out.insert("place".into(), town(device, t)?); }
        Some(p) if p["file"] == true => { out.insert("filePlace".into(), json!(true)); }
        Some(p) => { out.insert("place".into(), p.clone()); }
    }
    Ok(out.into())
}

// a date said to be no surer than `sure`: "14 June 1974", sure to the month,
// is June 1974
fn surely(at: &str, sure: &Value) -> Result<String, String> {
    if sure.is_null() { return Ok(at.into()); }
    let sure = sure.as_str().and_then(Sure::named).ok_or("sure is minute, day, month, season, year, about or decade")?;
    let said = dates::read(at)?;
    if said.sure > sure { return Err(format!("{at} is not sure to the {}", sure.name())); }
    if said.sure == sure { return Ok(at.into()); }
    // where that time begins: January 1975 is of the winter of 1974
    let from = dates::span(&Date { taken: said.local, offset: 0, sure }).0;
    Ok(dates::words(&Date { taken: from * 86_400, offset: 0, sure }))
}

/// "+1d 2h 30m" or "-45s", in seconds
pub fn seconds(said: &str) -> Result<i64, String> {
    const HOW: &str = "Write it like +1h, -7d or +1d 2h 30m";
    let t = said.trim();
    let (sign, t) = match t.as_bytes().first() { Some(b'-') => (-1, &t[1..]), Some(b'+') => (1, &t[1..]), _ => (1, t) };
    let (mut all, mut n) = (0i64, String::new());
    for c in t.chars().filter(|c| !c.is_whitespace()) {
        if c.is_ascii_digit() { n.push(c); continue; }
        let unit = match c { 'd' => 86_400, 'h' => 3600, 'm' => 60, 's' => 1, _ => return Err(HOW.into()) };
        let many: i64 = n.parse().map_err(|_| HOW)?;
        all = many.checked_mul(unit).and_then(|x| all.checked_add(x)).ok_or(HOW)?;
        n.clear();
    }
    if !n.is_empty() || all == 0 { return Err(HOW.into()); }
    Ok(sign * all)
}

// the town of that name; where there are several, the one most people live
// in, so the answer names it with its region
fn town(device: &Device, typed: &str) -> Result<Value, String> {
    let all = crate::towns::towns(device);
    let found = all.find(typed, 5);
    let name = fold(typed.split(',').next().unwrap_or_default());
    let full = |t: &crate::towns::Town| [&*t.name, &*t.region, &*t.country].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
    match found.iter().find(|t| fold(&t.name) == name) {
        Some(t) => Ok(json!({ "lat": t.place.lat, "lon": t.place.lon })),
        None if found.is_empty() => Err(format!("There is no town {typed} here. Say its latitude and longitude")),
        None => Err(format!("There is no town {typed} here. Is it one of these? {}", found.iter().map(|t| full(t)).collect::<Vec<_>>().join("; "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shift_is_read_as_it_is_written() {
        for (said, is) in [("+1h", 3600), ("-7d", -604_800), ("+1d 2h 30m", 95_400), ("45s", 45), ("- 1h", -3600)] { assert_eq!(seconds(said), Ok(is), "{said}"); }
        for bad in ["", "1", "+", "h", "1w", "1h 5", "0h", "99999999999999999999h", "9223372036854775807d", "--1h"] { assert!(seconds(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn a_date_is_as_sure_as_it_is_said_to_be() {
        let to = |at: &str, sure: &str| surely(at, &json!(sure));
        for (at, sure, is) in [("14 June 1974", "day", "14 June 1974"), ("14 June 1974", "month", "June 1974"), ("14 June 1974", "season", "summer 1974"),
            ("January 1975", "season", "winter 1974"), ("1974", "about", "about 1974"), ("1974-06-14", "decade", "1970s")] {
            let got = to(at, sure).unwrap();
            assert_eq!(dates::read(&got), dates::read(is), "{at} {sure}: {got}");
        }
        assert!(to("1974", "day").is_err() && to("June 1974", "perhaps").is_err());
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn a_program_corrects_what_it_reaches_and_takes_back_only_its_own() {
        use crate::photos::PhotosExt;
        use crate::photos_agent::PhotosAgentExt;
        use commonty_agent::proto::Request;
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = crate::photos_undo::tests::device(tmp.path(), 4);
        let hex: Vec<String> = ids.iter().map(|i| i.as_str().unwrap().to_string()).collect();
        let grant = |edit: bool, albums: Option<Vec<String>>| Grant { write: false, edit, people: false, albums };
        let whole = grant(true, None);
        let mut asked = 0;
        let mut ask = |who: &str, g: &Grant, v: Value| {
            let mut req = v; req["do"] = json!("photos.edit");
            let req: Request = serde_json::from_value(req).unwrap();
            req.check()?;
            match d.photos_agent(req, who, g, None, &mut |_| { asked += 1; Ok(true) }) { Ok(commonty_agent::server::Reply::Json(v)) => Ok(v), Ok(_) => panic!(), Err(e) => Err(e) }
        };
        let words = |n: usize| d.photos(&json!({ "do": "datesPlan", "ids": [hex[n]], "change": { "right": true } })).unwrap()["first"]["was"]["words"].as_str().unwrap().to_string();
        let was: Vec<String> = (0..4).map(words).collect();
        let wedding = json!({ "ids": hex[..3], "date": { "at": "June 1968" }, "place": "Obertraun" });
        // shown first, and nothing is changed by that
        let mut first = wedding.clone(); first["preview"] = json!(true);
        let plan = ask("a", &whole, first).unwrap();
        assert_eq!((&plan["count"], &plan["first"]["to"], &plan["first"]["toPlace"]["near"]), (&json!(3), &json!("June 1968"), &json!("Obertraun")));
        assert_eq!((0..4).map(words).collect::<Vec<_>>(), was);
        // not without the permission to edit, nor what is not in its albums, nor with a tool beside it
        assert!(ask("a", &grant(false, None), wedding.clone()).is_err());
        assert!(ask("a", &grant(true, Some(vec!["a".repeat(32)])), wedding.clone()).is_err());
        let mut both = wedding.clone(); both["adjust"] = json!({ "exposure": 1 });
        assert!(ask("a", &whole, both).is_err());
        // (many photos may have one look since #2558, but never with a date)
        let mut like = wedding.clone(); like["like"] = json!(hex[3]);
        assert!(ask("a", &whole, like).is_err());
        assert!(ask("a", &whole, json!({ "id": hex[0], "ids": hex[1..2], "date": { "at": "1968" } })).is_err());
        assert!(ask("a", &whole, json!({ "id": hex[0], "date": { "at": "1968", "when": 1 } })).is_err());
        assert!(ask("a", &whole, json!({ "id": hex[0], "place": "Obertr" })).unwrap_err().contains("Obertraun"));
        assert_eq!((0..4).map(words).collect::<Vec<_>>(), was, "nothing was changed");
        let done = ask("a", &whole, wedding.clone()).unwrap();
        assert_eq!((&done["done"], words(0).as_str(), words(3)), (&json!(3), "June 1968", was[3].clone()));
        // a hidden photo is none to it, all or nothing
        d.photos(&json!({ "do": "hide", "id": hex[3], "on": true })).unwrap();
        assert!(ask("a", &whole, json!({ "ids": hex, "date": { "at": "1999" } })).is_err());
        assert_eq!(words(0), "June 1968");
        // and its undo is its own: not another program's, and not of what it no longer reaches
        let undo = json!({ "date": { "undo": done["undo"] } });
        assert!(ask("b", &whole, undo.clone()).is_err());
        assert_eq!(words(0), "June 1968");
        d.photos(&json!({ "do": "hide", "id": hex[2], "on": true })).unwrap();
        let back = ask("a", &whole, undo).unwrap();
        assert_eq!((&back["back"], &back["kept"]), (&json!(2), &json!(1)));
        assert_eq!((words(0), words(1)), (was[0].clone(), was[1].clone()));
        // what the person did is theirs to take back
        let mine = d.photos(&json!({ "do": "datesSet", "ids": [hex[0]], "change": { "date": "1950" } })).unwrap();
        assert!(ask("a", &whole, json!({ "date": { "undo": mine["undo"] } })).is_err());
        assert_eq!((words(0).as_str(), asked), ("1950", 0));
    }
}
