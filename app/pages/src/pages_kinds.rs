// Kinds of column that came after the first ones (docs/design/pages.md, Databases).
// Every version before them knows a column of text: one of these is that, with
// `as` beside it, and its cell is plain words, which those versions show, search
// and keep. What the words stand for (a person's account, a file) is in a cell of
// its own behind them, `<column>*`, with the words it was put beside: where those
// were typed over by an older version, the words hold
use super::*;
use commonty_pages_core::formula::Value as Cell;

pub(super) const CHOICES: &str = "choices";
const AS: &[&str] = &[CHOICES, "people", "url", "files", "email", "phone", BUTTON];
/// A row's own number, given by the table: a column of numbers to a version before it
pub(super) const ID: &str = "id";
/// Pressed, it sets other cells of its row (`sets`: `[{ prop, value }]`); its own cells are empty
pub(super) const BUTTON: &str = "button";
const MOST: usize = 50;

/// Whether this version knows what the column is: it writes nothing into one it does not
pub(super) fn known(def: &Value) -> bool {
    let kind = def["type"].as_str().unwrap_or_default();
    db::TYPES.contains(&kind) && (def["as"].is_null() || (kind == "number" && def["as"] == ID) || (kind == "text" && (stamps::is(def) || def["as"].as_str().is_some_and(|a| AS.contains(&a)))))
}

/// Whether a person writes its cells
pub(super) fn typed(def: &Value) -> bool { !matches!(def["type"].as_str(), Some("formula" | "rollup")) && def["as"] != ID && def["as"] != BUTTON && !stamps::is(def) }

/// What an ID begins with, and what a button sets
pub(super) fn own_ok(def: &Value) -> Result<(), String> {
    if !(def["prefix"].is_null() || def["prefix"].as_str().is_some_and(|p| p.chars().count() <= 10 && !p.chars().any(char::is_control))) { return Err("what an ID begins with has up to 10 characters".into()); }
    if !(def["sets"].is_null() || def["sets"].as_array().is_some_and(|l| l.len() <= 10 && l.iter().all(|x| x["prop"].as_str().is_some_and(|p| db::id_ok(p).is_ok())) && def["sets"].to_string().len() <= 20_000)) { return Err("a button sets up to 10 cells".into()); }
    Ok(())
}

/// Each row its number: the next one for a row without, and where two devices gave the same
/// one, the row with the first id keeps it. A deleted row's is not given again
pub(super) fn number(d: &mut Doc) -> Result<(), String> {
    let cols: Vec<String> = d.schema().into_iter().filter(|(_, s)| s["type"] == "number" && s["as"] == ID).map(|(k, _)| k).collect();
    if cols.is_empty() { return Ok(()); }
    let (order, rows, gone) = (d.order(), d.rows(), d.gone_rows());
    for col in cols {
        let of = |c: &BTreeMap<String, Cell>| match c.get(&col) { Some(Cell::Num(n)) if *n >= 1.0 && *n < 1e15 && n.fract() == 0.0 => Some(*n as u64), _ => None };
        let mut next = rows.values().chain(gone.values()).filter_map(&of).max().unwrap_or(0);
        let mut had = std::collections::BTreeSet::new();
        // (`rows` is in the order of the ids)
        let twice: Vec<&String> = rows.iter().filter(|(_, c)| of(c).is_some_and(|n| !had.insert(n))).map(|(r, _)| r).collect();
        for row in twice.into_iter().chain(order.iter().filter(|r| rows.get(*r).is_some_and(|c| of(c).is_none()))) {
            next += 1;
            d.set_cell(row, &col, &Cell::Num(next as f64)).map_err(err)?;
        }
    }
    Ok(())
}

/// What a column says of itself besides its kind: how its numbers are shown (numbers.js has the
/// ways; one of a later version is kept, and shown as the number) and what it is for
pub(super) fn shown_ok(def: &Value) -> Result<(), String> {
    let word = |k: &str| def[k].is_null() || def[k].as_str().is_some_and(|s| s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase()));
    if !word("format") || !word("show") || !(def["whole"].is_null() || def["whole"].as_f64().is_some_and(|n| n > 0.0 && n.is_finite())) {
        return Err("not a way to show numbers".into());
    }
    if !(def["about"].is_null() || def["about"].as_str().is_some_and(|a| a.chars().count() <= 500)) { return Err("a column's description has up to 500 characters".into()); }
    Ok(())
}

/// The options of a column that has them, and the colours chosen for some
pub(super) fn options_ok(def: &Value) -> Result<(), String> {
    if def["type"] != "select" && def["as"] != CHOICES { return Ok(()); }
    if def["options"].as_array().is_some_and(|o| o.len() > 100 || o.iter().any(|x| x.as_str().is_none_or(|s| s.len() > 80 || (def["as"] == CHOICES && (s.contains(',') || s.trim() != s || s.is_empty()))))) {
        return Err("a select has up to 100 short options".into());
    }
    let colours = &def["colours"];
    if !colours.is_null() && !colours.as_object().is_some_and(|m| m.len() <= 100 && m.iter().all(|(k, v)| k.len() <= 80 && v.as_str().is_some_and(|t| TONES.contains(&t)))) {
        return Err("not the colours of options".into());
    }
    // which options of a status are under way or done (one of a later version is kept)
    let groups = &def["groups"];
    if !groups.is_null() && !groups.as_object().is_some_and(|m| m.len() <= 100 && m.iter().all(|(k, v)| k.len() <= 80 && v.as_str().is_some_and(|g| g.len() <= 16 && g.bytes().all(|b| b.is_ascii_lowercase())))) {
        return Err("not the groups of a status".into());
    }
    Ok(())
}

pub(super) fn beside(col: &str) -> String { format!("{col}*") }

/// What is written for a cell of such a column: its words, and what they stand for
pub(super) fn cells(col: &str, def: &Value, v: &Value) -> Result<Option<Vec<(String, Cell)>>, String> {
    if def["type"] == "date" { return dated(col, v).map(Some); }
    let Some(kind) = def["as"].as_str() else { return Ok(None) };
    let words = |t: String| if t.is_empty() { Cell::Empty } else { Cell::Text(t) };
    if v.is_string() || v.is_null() {
        let t = db::to_cell(v)?;
        // (nothing stays behind words that are gone)
        return Ok(Some(if matches!(kind, "people" | "files") { vec![(col.into(), t), (beside(col), Cell::Empty)] } else { vec![(col.into(), t)] }));
    }
    let l = v.as_array().filter(|l| l.len() <= MOST).ok_or("not a cell of that column")?;
    if kind == CHOICES {
        let t: Vec<&str> = l.iter().map(|x| x.as_str().filter(|t| !t.is_empty() && t.len() <= 80 && !t.contains(',') && t.trim() == *t)).collect::<Option<_>>().ok_or("not choices")?;
        return Ok(Some(vec![(col.into(), words(t.join(", ")))]));
    }
    let ok = |id: &str| match kind { "people" => dates::a_person(id), "files" => file_parts(id).is_some(), _ => false };
    let mut all = vec![];
    for x in l {
        let (id, name) = (x["id"].as_str().filter(|i| i.len() <= 1_000 && ok(i)).ok_or("not one of those")?, x["name"].as_str().filter(|n| !n.is_empty() && n.len() <= 400 && !n.chars().any(char::is_control)).ok_or("one without a name")?);
        all.push((id, name));
    }
    let t = all.iter().map(|x| x.1).collect::<Vec<_>>().join(", ");
    if t.len() > db::MAX_CELL { return Err("that cell is too long".into()); }
    let behind = if all.is_empty() { Cell::Empty } else {
        Cell::List([t.as_str()].into_iter().chain(all.iter().flat_map(|x| [x.0, x.1])).map(|s| Cell::Text(s.into())).collect())
    };
    Ok(Some(vec![(col.into(), words(t)), (beside(col), behind)]))
}

// A day is what every version knows; its time, its reminder and its end are behind it, as
// dates in a text are written: `at` is the same day, `until` a later one or a later time
fn dated(col: &str, v: &Value) -> Result<Vec<(String, Cell)>, String> {
    let (at, until) = (v["at"].as_str(), v["until"].as_str());
    if at.is_none() && until.is_none() { return Ok(vec![(col.into(), db::to_cell(v)?), (beside(col), Cell::Empty)]); }
    let no = "not a date";
    let o = v.as_object().filter(|o| o.keys().all(|k| matches!(k.as_str(), "date" | "at" | "until"))).ok_or(no)?;
    let (at, until) = (at.filter(|t| dates::a_date(t)).ok_or(no)?, match o.get("until") { None => None, Some(u) => Some(u.as_str().filter(|t| dates::a_date(t) && !t.contains('/')).ok_or(no)?) });
    let day = Cell::Date(o.get("date").and_then(Value::as_i64).filter(|ms| dates::day(at) == Some(*ms)).ok_or(no)?);
    // both have a time or neither, and the end is not before the start
    if until.is_some_and(|u| u.contains('T') != at.contains('T') || u < at.split('/').next().unwrap_or_default()) { return Err("a date ends after it begins".into()); }
    Ok(vec![(col.into(), day.clone()), (beside(col), Cell::List([day, Cell::Text(at.into())].into_iter().chain(until.map(|u| Cell::Text(u.into()))).collect()))])
}

/// The time, the reminder and the end behind a day, while it is the day they were put beside
pub(super) fn day_of(cells: &BTreeMap<String, Cell>, col: &str) -> Option<Value> {
    let (Some(Cell::Date(now)), Some(Cell::List(l))) = (cells.get(col), cells.get(&beside(col))) else { return None };
    let [Cell::Date(was), Cell::Text(at), rest @ ..] = &l[..] else { return None };
    if was != now || dates::day(at) != Some(*now) || !dates::a_date(at) { return None; }
    let mut v = json!({ "date": now, "at": at });
    if let [Cell::Text(u), ..] = rest { if dates::a_date(u) { v["until"] = json!(u); } }
    Some(v)
}

/// What a cell's words stand for, `[{ id, name }]`: only while they are the ones it was put beside
pub(super) fn behind(cells: &BTreeMap<String, Cell>, col: &str) -> Option<Vec<Value>> {
    let (Some(Cell::Text(now)), Some(Cell::List(l))) = (cells.get(col), cells.get(&beside(col))) else { return None };
    let l: Vec<&str> = l.iter().map(|c| if let Cell::Text(t) = c { Some(t.as_str()) } else { None }).collect::<Option<_>>()?;
    let (was, rest) = l.split_first()?;
    (was == now).then(|| rest.as_chunks::<2>().0.iter().map(|[id, name]| json!({ "id": id, "name": name })).collect())
}

/// A row's cells as they are read: several choices as a list, and what stands behind
/// words taken out and given apart, by column
pub(super) fn read(cells: &mut BTreeMap<String, Cell>, schema: &BTreeMap<String, Value>) -> serde_json::Map<String, Value> {
    let mut with = serde_json::Map::new();
    for (k, _) in schema.iter().filter(|(_, d)| d["type"] == "date" && known(d)) {
        if let Some(v) = day_of(cells, k) { with.insert(k.clone(), v); }
    }
    for (k, def) in schema.iter().filter(|(_, d)| !d["as"].is_null() && known(d)) {
        if let Some(l) = behind(cells, k) { with.insert(k.clone(), json!(l)); }
        if def["as"] == CHOICES {
            if let Some(Cell::Text(t)) = cells.get(k) {
                let l: Vec<Cell> = t.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| Cell::Text(t.into())).collect();
                cells.insert(k.clone(), if l.is_empty() { Cell::Empty } else { Cell::List(l) });
            }
        }
    }
    cells.retain(|k, _| !k.ends_with('*'));
    with
}

/// The files the cells of a table name
pub(super) fn files(d: &Doc) -> Vec<String> {
    let schema = d.schema();
    let cols: Vec<&String> = schema.iter().filter(|(_, d)| d["as"] == "files").map(|(k, _)| k).collect();
    if cols.is_empty() { return vec![]; }
    d.rows().values().flat_map(|r| cols.iter().filter_map(|c| behind(r, c)).flatten().collect::<Vec<_>>()).filter_map(|x| x["id"].as_str().filter(|n| file_parts(n).is_some()).map(String::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages, two};
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    const ANN: &str = "ab00000000000000000000000000000000000000000000000000000000000001";
    const BEN: &str = "ab00000000000000000000000000000000000000000000000000000000000002";

    fn table(p: &mut Pages) -> String {
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        act(p, &db, json!([{ "do": "add_column", "column": "c1", "def": { "name": "Tags", "type": "text", "as": "choices", "options": ["red", "blue"], "colours": { "blue": "pink" } } },
            { "do": "add_column", "column": "c2", "def": { "name": "Who", "type": "text", "as": "people" } }, { "do": "add_column", "column": "c3", "def": { "name": "Site", "type": "text", "as": "url" } },
            { "do": "add_column", "column": "c4", "def": { "name": "Papers", "type": "text", "as": "files" } }, { "do": "add_column", "column": "c5", "def": { "name": "Status", "type": "select", "options": ["todo", "done"], "colours": { "done": "green" } } },
            { "do": "add_row", "row": "r1" }, { "do": "add_row", "row": "r2" }])).unwrap();
        db
    }
    fn act(p: &mut Pages, db: &str, edits: Value) -> Result<Value, String> { p.handle(&json!({ "do": "db_edit", "page": db, "edits": edits })) }
    fn set(row: &str, prop: &str, value: Value) -> Value { json!({ "do": "set_cell", "row": row, "prop": prop, "value": value }) }
    fn read(p: &mut Pages, db: &str) -> Value { p.handle(&json!({ "do": "db_read", "page": db })).unwrap() }
    fn paper(db: &str) -> String { format!("{ROOT}{db}/f/{}/plan, one.pdf", "0a".repeat(8)) }
    fn people() -> Value { json!([{ "id": ANN, "name": "annie" }, { "id": BEN, "name": "ben" }]) }
    fn filled(db: &str) -> Value {
        json!([set("r1", "name", json!("Tiles")), set("r1", "c1", json!(["blue", "red"])), set("r1", "c2", people()), set("r1", "c3", json!("https://example.org/a")), set("r1", "c4", json!([{ "id": paper(db), "name": "plan, one.pdf" }])), set("r1", "c5", json!("done")),
            set("r2", "name", json!("Paint")), set("r2", "c1", json!(["red"])), set("r2", "c2", people())])
    }

    // `two`: each device sees what the other wrote only once they met
    #[test]
    fn every_row_has_a_number_of_its_own() {
        let (mut ma, mut mb, _files) = crate::pages::tests::two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let ed = |p: &mut Pages, e: Value| p.handle(&json!({ "do": "db_edit", "page": db, "edits": e }));
        let has = |p: &mut Pages| -> BTreeMap<String, i64> { p.handle(&json!({ "do": "db_read", "page": db })).unwrap()["rows"].as_array().unwrap().iter().map(|r| (r["id"].as_str().unwrap().to_string(), r["cells"]["k"].as_f64().unwrap_or(-1.0) as i64)).collect() };
        let is = |l: &[(&str, i64)]| -> BTreeMap<String, i64> { l.iter().map(|(r, n)| (r.to_string(), *n)).collect() };
        // the rows there are, in their order; then each new one; a deleted one's is not given again
        ed(&mut a, json!([{ "do": "add_row", "row": "z" }, { "do": "add_row", "row": "c" }, { "do": "add_column", "column": "k", "def": { "name": "ID", "type": "number", "as": "id", "prefix": "T" } }])).unwrap();
        assert_eq!(has(&mut a), is(&[("z", 1), ("c", 2)]));
        ed(&mut a, json!([{ "do": "add_row", "row": "d" }])).unwrap();
        ed(&mut a, json!([{ "do": "delete_row", "row": "d" }])).unwrap();
        ed(&mut a, json!([{ "do": "add_row", "row": "e" }])).unwrap();
        assert_eq!(has(&mut a), is(&[("z", 1), ("c", 2), ("e", 4)]));
        assert!(ed(&mut a, json!([{ "do": "set_cell", "row": "e", "prop": "k", "value": 9 }])).is_err());
        let copy = a.handle(&json!({ "do": "duplicate", "page": db, "row": "e" })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(has(&mut a)[&copy], 5);
        ed(&mut a, json!([{ "do": "delete_row", "row": copy }])).unwrap();
        // two devices apart give the same one: once they have met, the next row made mends it, on either
        let mut meet = |a: &mut Pages, b: &mut Pages| for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        meet(&mut a, &mut b);
        ed(&mut a, json!([{ "do": "add_row", "row": "g" }])).unwrap();
        ed(&mut b, json!([{ "do": "add_row", "row": "f" }])).unwrap();
        meet(&mut a, &mut b);
        assert_eq!((has(&mut a)["f"], has(&mut a)["g"]), (6, 6));
        ed(&mut a, json!([{ "do": "add_row", "row": "h" }])).unwrap();
        ed(&mut b, json!([{ "do": "add_row", "row": "i" }])).unwrap();
        meet(&mut a, &mut b);
        for p in [&mut a, &mut b] { ed(p, json!([{ "do": "set_view", "view": "first", "set": { "name": "All" } }])).unwrap(); }
        meet(&mut a, &mut b);
        let (l, r) = (has(&mut a), has(&mut b));
        assert_eq!(l, r);
        assert_eq!((l["f"], l["z"], l["c"], l["e"]), (6, 1, 2, 4));
        assert_eq!(l.values().collect::<std::collections::BTreeSet<_>>().len(), l.len(), "{l:?}");
    }

    #[test]
    fn a_button_keeps_what_it_sets_and_holds_nothing() {
        let mut p = crate::pages::tests::pages();
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let mut ed = |e: Value| p.handle(&json!({ "do": "db_edit", "page": db, "edits": e }));
        let def = |sets: Value| json!([{ "do": "add_column", "column": "b", "def": { "name": "Finish", "type": "text", "as": "button", "sets": sets } }]);
        assert!(ed(def(json!("x"))).is_err());
        assert!(ed(def(json!([{ "prop": "../x" }]))).is_err());
        ed(def(json!([{ "prop": "s", "value": "Done" }, { "prop": "d", "value": { "today": true } }]))).unwrap();
        ed(json!([{ "do": "add_row", "row": "r" }])).unwrap();
        assert!(ed(json!([{ "do": "set_cell", "row": "r", "prop": "b", "value": "x" }])).is_err());
        let r = p.handle(&json!({ "do": "db_read", "page": db })).unwrap();
        assert_eq!((&r["columns"][1]["sets"][1]["value"], r["columns"][1].get("unknown")), (&json!({ "today": true }), None));
    }

    #[test]
    fn a_cell_is_words_with_what_they_stand_for_behind() {
        let mut p = pages();
        let db = table(&mut p);
        act(&mut p, &db, filled(&db)).unwrap();
        let r = read(&mut p, &db);
        assert_eq!(r["rows"][0]["cells"], json!({ "name": "Tiles", "c1": ["blue", "red"], "c2": "annie, ben", "c3": "https://example.org/a", "c4": "plan, one.pdf", "c5": "done" }));
        assert_eq!(r["rows"][0]["with"], json!({ "c2": people(), "c4": [{ "id": paper(&db), "name": "plan, one.pdf" }] }));
        assert_eq!(p.files_of(&db).unwrap(), [paper(&db)]);
        assert_eq!(p.page_doc(&db).unwrap().rows()["r1"]["c1"], Cell::Text("blue, red".into()), "words, as any version shows them");
        // one of several choices is found by itself
        let r = p.handle(&json!({ "do": "db_read", "page": db, "filter": [{ "prop": "c1", "how": "is", "value": "blue" }] })).unwrap();
        assert_eq!(r["rows"].as_array().unwrap().len(), 1);
        // a copy of the table has all of it
        let copy = p.handle(&json!({ "do": "duplicate", "page": db })).unwrap()["id"].as_str().unwrap().to_string();
        let c = read(&mut p, &copy);
        assert_eq!((&c["rows"][0]["with"], &c["rows"][0]["cells"]["c1"]), (&json!({ "c2": people(), "c4": [{ "id": paper(&db), "name": "plan, one.pdf" }] }), &json!(["blue", "red"])));
        // words typed over it stand for nobody, and what goes leaves nothing behind
        act(&mut p, &db, json!([set("r1", "c2", json!("annie")), set("r2", "c2", Value::Null), set("r1", "c4", json!([])), set("r1", "c1", json!([]))])).unwrap();
        let r = read(&mut p, &db);
        assert_eq!((&r["rows"][0]["cells"]["c2"], &r["rows"][0]["with"], &r["rows"][1]["with"], &r["rows"][0]["cells"]["c1"]), (&json!("annie"), &json!({}), &json!({}), &Value::Null));
        assert!(!format!("{:?}", p.page_doc(&db).unwrap().rows()).contains(ANN));
        assert!(p.files_of(&db).unwrap().is_empty());
    }

    #[test]
    fn what_is_none_of_a_kind_is_refused() {
        let mut p = pages();
        let db = table(&mut p);
        for (c, v) in [("c1", json!(["a, b"])), ("c1", json!([""])), ("c1", json!([1])), ("c2", json!([{ "id": "annie", "name": "annie" }])), ("c2", json!([{ "id": ANN, "name": "" }])), ("c2", json!([{ "id": ANN, "name": "a\nb" }])),
            ("c3", json!([{ "id": ANN, "name": "a" }])), ("c4", json!([{ "id": ANN, "name": "a" }])), ("c2", json!(vec![json!({ "id": ANN, "name": "a" }); MOST + 1])), ("c2", json!(3))] {
            assert!(act(&mut p, &db, json!([set("r1", c, v.clone())])).is_err(), "{c} {v}");
        }
        for def in [json!({ "name": "x", "type": "text", "as": "map" }), json!({ "name": "x", "type": "number", "as": "people" }), json!({ "name": "x", "type": "text", "as": "choices", "options": ["a,b"] }),
            json!({ "name": "x", "type": "select", "options": ["a"], "colours": { "a": "mud" } }), json!({ "name": "x", "type": "select", "colours": ["red"] })] {
            assert!(act(&mut p, &db, json!([{ "do": "add_column", "column": "x", "def": def }])).is_err(), "{def}");
        }
    }

    // what a version after this one may make: shown, and written by nobody here
    #[test]
    fn a_kind_that_is_not_known_is_shown_and_never_written() {
        let mut p = pages();
        let db = table(&mut p);
        for (c, def, v) in [("z1", json!({ "name": "Place", "type": "text", "as": "map", "scale": 3 }), Cell::Text("Oslo".into())), ("z2", json!({ "name": "Stars", "type": "stars", "of": 5 }), Cell::Num(4.0))] {
            let d = p.page_doc(&db).unwrap();
            d.set_schema(c, &def).unwrap();
            d.set_cell("r1", c, &v).unwrap();
            let r = read(&mut p, &db);
            let col = r["columns"].as_array().unwrap().iter().find(|x| x["id"] == c).unwrap();
            assert_eq!((&col["unknown"], &r["rows"][0]["cells"][c]), (&json!(true), &db::from_cell(&v)));
            let mut renamed = def.clone();
            renamed["name"] = json!("Mine");
            for e in [set("r1", c, json!("x")), set("r1", c, Value::Null), json!({ "do": "set_column", "column": c, "def": renamed }), json!({ "do": "set_column", "column": c, "def": { "name": "Mine", "type": "text" } })] {
                assert!(act(&mut p, &db, json!([e])).unwrap_err().contains("newer version"));
            }
            assert_eq!((&p.page_doc(&db).unwrap().schema()[c], &p.page_doc(&db).unwrap().rows()["r1"][c]), (&def, &v));
        }
    }

    #[test]
    fn a_view_keeps_what_it_says_of_each_column() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = table(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        // two devices, each another column of one view
        act(&mut a, &db, json!([{ "do": "set_view", "view": "first", "set": { "wide/c1": 300, "hide/c2": true, "order": ["c3", "c1"] } }])).unwrap();
        act(&mut b, &db, json!([{ "do": "set_view", "view": "first", "set": { "wide/c3": 90.5, "sum/c1": "filled" } }])).unwrap();
        for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
        for p in [&mut a, &mut b] {
            assert_eq!(read(p, &db)["views"], json!([{ "id": "first", "type": "table", "wide": { "c1": 300, "c3": 90.5 }, "hide": { "c2": true }, "order": ["c3", "c1"], "sum": { "c1": "filled" } }]));
        }
        act(&mut a, &db, json!([{ "do": "set_view", "view": "first", "set": { "hide/c2": null, "wide/c1": null, "wide/c3": null } }])).unwrap();
        let v = read(&mut a, &db)["views"][0].clone();
        assert_eq!((&v["hide"], &v["wide"]), (&Value::Null, &Value::Null));
        for set in [json!({ "wide/c1": 5 }), json!({ "wide/": 90 }), json!({ "wide/a/b": 90 }), json!({ "hide/c1": 1 }), json!({ "sum/c1": "" }), json!({ "tall/c1": 90 }), json!({ "order": ["a/b"] }), json!({ "order": "c1" })] {
            assert!(act(&mut a, &db, json!([{ "do": "set_view", "view": "first", "set": set }])).is_err(), "{set}");
        }
    }

    // a page whose second line shows the table, and which one is on `is`
    fn showing(p: &mut Pages, db: &str) -> String {
        let (page, b) = first(p);
        edit(p, &page, json!([{ "do": "set_text", "block": b, "text": "Above" }, { "do": "add_block", "after": b, "new": "s", "type": "text" }, { "do": "link", "block": "s", "start": 0, "end": 0, "page": db }, { "do": "set_prop", "block": "s", "key": "shown", "value": "v2" }]));
        page
    }
    fn line(p: &mut Pages, page: &str) -> Value { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][1].clone() }

    #[test]
    fn a_line_shows_a_database_while_it_is_a_link_to_it() {
        let mut p = pages();
        let db = table(&mut p);
        let page = showing(&mut p, &db);
        let l = line(&mut p, &page);
        assert_eq!((&l["type"], &l["page"], &l["shown"]), (&json!("shown"), &json!(db), &json!("v2")));
        let id = l["id"].as_str().unwrap().to_string();
        for v in [json!("a/b"), json!(1), json!("x".repeat(65))] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": id, "key": "shown", "value": v }] })).is_err());
        }
        // words behind it: a line again, with its link
        edit(&mut p, &page, json!([{ "do": "set_text", "block": id, "text": "Costs of the house" }]));
        let l = line(&mut p, &page);
        assert_eq!((&l["type"], &l["page"]), (&json!("text"), &Value::Null));
    }

    fn put(saved: &[u8]) -> Pages {
        let (_, mb, files) = two();
        for (n, b) in serde_json::from_slice::<BTreeMap<String, String>>(saved).unwrap() { files.borrow_mut().insert(n, STANDARD.decode(b).unwrap()); }
        let mut p = Pages::new(mb.device());
        p.pull(&mb).unwrap();
        p
    }

    // A table of every new kind and a page that shows it, opened, written in and saved by
    // the code of the released 0.14 and of main at f1f0b48a4: another name for the first row and a column,
    // words typed over the second one's people and choices, a row more, and in the page
    // another first line. From `write_for_older_apps`
    #[test]
    fn an_older_app_keeps_all_of_it() {
        for saved in [&include_bytes!("../tests/kinds-0.14.json")[..], include_bytes!("../tests/kinds-main.json")] {
            let mut p = put(saved);
            let of = |p: &mut Pages, kind: &str| p.all_nodes().into_iter().find(|(_, n, _)| n.kind == kind).unwrap().1.page;
            let (db, page) = (of(&mut p, "database"), of(&mut p, "page"));
            let r = read(&mut p, &db);
            let def = |c: &str| r["columns"].as_array().unwrap().iter().find(|x| x["id"] == c).unwrap().clone();
            assert_eq!((&def("c1")["as"], &def("c1")["colours"], &def("c2")["as"], &def("c3")["as"], &def("c3")["name"], &def("c4")["as"], &def("c5")["colours"]), (&json!("choices"), &json!({ "blue": "pink" }), &json!("people"), &json!("url"), &json!("Address"), &json!("files"), &json!({ "done": "green" })));
            assert_eq!(r["rows"][0]["cells"], json!({ "name": "Tiles and grout", "c1": ["blue", "red"], "c2": "annie, ben", "c3": "https://example.org/a", "c4": "plan, one.pdf", "c5": "done" }));
            assert_eq!(r["rows"][0]["with"], json!({ "c2": people(), "c4": [{ "id": paper(&db), "name": "plan, one.pdf" }] }));
            assert_eq!((&r["rows"][1]["cells"]["c1"], &r["rows"][1]["cells"]["c2"], &r["rows"][1]["with"]), (&json!(["red", "green"]), &json!("cleo"), &json!({})), "what was typed there holds");
            assert_eq!(r["rows"].as_array().unwrap().len(), 3);
            assert_eq!(r["views"][0], json!({ "id": "first", "type": "table", "wide": { "c1": 300 }, "hide": { "c3": true }, "order": ["c3", "c1"], "sum": { "c1": "filled" } }));
            let l = line(&mut p, &page);
            assert_eq!((&l["type"], &l["page"], &l["shown"]), (&json!("shown"), &json!(db), &json!("v2")));
            assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "Above it");
        }
    }

    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_for_older_apps() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let db = table(&mut p);
        act(&mut p, &db, filled(&db)).unwrap();
        act(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": { "wide/c1": 300, "hide/c3": true, "order": ["c3", "c1"], "sum/c1": "filled" } }])).unwrap();
        showing(&mut p, &db);
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("KINDS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod dated {
    use super::*;
    use crate::pages::tests::pages;

    #[test]
    fn a_date_has_a_time_an_end_and_a_reminder() {
        let mut p = pages();
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let mut go = |edits: Value| p.handle(&json!({ "do": "db_edit", "page": db, "edits": edits }));
        go(json!([{ "do": "add_column", "column": "d", "def": { "name": "When", "type": "date" } }, { "do": "add_row", "row": "r" }, { "do": "set_cell", "row": "r", "prop": "name", "value": "Fair" }])).unwrap();
        let ms = 1_798_416_000_000i64; // 2026-12-28
        let set = |v: &Value| json!([{ "do": "set_cell", "row": "r", "prop": "d", "value": v }]);
        for v in [json!({ "date": ms, "at": "2026-12-28T15:00/60", "until": "2026-12-30T17:00" }), json!({ "date": ms, "at": "2026-12-28", "until": "2026-12-28" }), json!({ "date": ms, "at": "2026-12-28/0" })] {
            go(set(&v)).unwrap();
        }
        for bad in [json!({ "date": ms, "at": "2026-12-29" }), json!({ "date": ms, "at": "2026-12-28", "until": "2026-12-27" }), json!({ "date": ms, "at": "2026-12-28T15:00", "until": "2026-12-28T14:00" }),
            json!({ "date": ms, "at": "2026-12-28T15:00", "until": "2026-12-29" }), json!({ "date": ms, "at": "2026-12-28", "until": "2026-12-29/5" }), json!({ "date": ms, "until": "2026-12-29" }), json!({ "date": ms, "at": "2026-12-28", "x": 1 }), json!({ "at": "2026-12-28" })] {
            assert!(go(set(&bad)).is_err(), "{bad}");
        }
        let read = |p: &mut Pages| p.handle(&json!({ "do": "db_read", "page": db })).unwrap()["rows"][0].clone();
        let r = read(&mut p);
        assert_eq!((&r["cells"]["d"], &r["with"]["d"]), (&json!({ "date": ms }), &json!({ "date": ms, "at": "2026-12-28/0" })));
        let all = p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"].clone();
        assert_eq!((all.as_array().unwrap().len(), &all[0]["text"], &all[0]["date"]), (1, &json!("Fair"), &json!("2026-12-28/0")));
        // an older version writes another day: that holds, and nothing stands behind it
        p.page_doc(&db).unwrap().set_cell("r", "d", &Cell::Date(ms + 86_400_000)).unwrap();
        let r = read(&mut p);
        assert_eq!((&r["cells"]["d"], &r["with"]), (&json!({ "date": ms + 86_400_000 }), &json!({})));
        assert_eq!(p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"], json!([]));
        // a day alone takes the rest away
        edit_cell(&mut p, &db, json!({ "date": ms, "at": "2026-12-28T15:00" }));
        edit_cell(&mut p, &db, json!({ "date": ms }));
        assert_eq!(read(&mut p)["with"], json!({}));
    }
    fn edit_cell(p: &mut Pages, db: &str, v: Value) { p.handle(&json!({ "do": "db_edit", "page": db, "edits": [{ "do": "set_cell", "row": "r", "prop": "d", "value": v }] })).unwrap(); }
}
