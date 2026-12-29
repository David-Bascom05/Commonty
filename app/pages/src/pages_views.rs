// The views of a database (docs/design/pages.md, Databases): its tabs, each with a
// form, a sort, filters and what it is grouped by. They stand in the document's
// `views`, a map every version has and none before this one wrote or read. Each
// part of a view is an entry of its own, "<view>/<part>": two devices that change
// different views, or different parts of one, both keep what they did. A database
// without any has one view, a table, "first", which is written once it is changed.
// A part or a form that is not known here is left as it is. What a view says of one
// column ("wide/<column>") is a part too: two devices that change two columns both keep it
use super::*;
use std::collections::BTreeMap;

const FIRST: &str = "first";
const MAX_VIEWS: usize = 50;
const MAX_PART: usize = 32 * 1024;

fn part_ok(part: &str, v: &Value) -> Result<(), String> {
    // (nothing: as if it had never been set)
    if v.is_null() { return Ok(()); }
    let short = |n: usize| v.as_str().is_some_and(|t| !t.trim().is_empty() && t.chars().count() <= n);
    // a column's own: its width in the table, whether it is left out, what is worked out under it
    if let Some((of, col)) = part.split_once('/') {
        let ok = match of { "wide" => v.as_f64().is_some_and(|w| (40.0..=2000.0).contains(&w)), "hide" => v.is_boolean(), "sum" => short(20), "wrap" => v.is_boolean(), _ => return Err("a view has no such part".into()) };
        return if ok { db::id_ok(col) } else { Err(format!("not a view's {of}")) };
    }
    let ok = match part {
        "name" => short(80),
        "type" | "group" | "date" => short(64),
        "at" | "week" => v.is_number(),
        "gone" | "noempty" | "beside" => v.is_boolean(),
        // how a view is drawn, by the names the window has for it: how dates are grouped, month or
        // week, a timeline's scale, a column with the last day, where a row opens, a card's picture
        // and size, the column up to which a table stays in sight
        "by" | "span" | "scale" | "until" | "open" | "card" | "size" | "freeze" => short(64),
        // its groups: in which order, and which are left out
        "lanes" | "shut" => v.as_array().is_some_and(|l| l.len() <= 200 && l.iter().all(|k| k.as_str().is_some_and(|k| k.len() <= 200))),
        // the rows' colours: a condition each, as a filter's
        "paint" => v.as_array().is_some_and(|l| l.len() <= 50 && l.iter().all(|f| ["prop", "how", "tone"].iter().all(|k| f[k].is_string()))),
        "order" => v.as_array().is_some_and(|l| l.len() <= db::MAX_COLUMNS && l.iter().all(|c| c.as_str().is_some_and(|c| db::id_ok(c).is_ok()))),
        "sort" => v.as_array().is_some_and(|l| l.len() <= 10 && l.iter().all(|s| s["prop"].is_string())),
        "filter" => v.as_array().is_some_and(|l| l.len() <= 50 && l.iter().all(|f| f["prop"].is_string() && f["how"].is_string())),
        _ => return Err("a view has no such part".into()),
    };
    if !ok || v.to_string().len() > MAX_PART { return Err(format!("not a view's {part}")); }
    Ok(())
}

// each view's parts, those of deleted ones too
fn parts(d: &Doc) -> BTreeMap<String, serde_json::Map<String, Value>> {
    let mut out: BTreeMap<String, serde_json::Map<String, Value>> = BTreeMap::new();
    for (key, v) in d.views() {
        let Some((view, part)) = key.split_once('/') else { continue };
        if !v.is_null() { out.entry(view.into()).or_default().insert(part.into(), v); }
    }
    out
}

/// The views there are, in their order, each with its `id`; at least one
pub(super) fn list(d: &Doc) -> Vec<Value> {
    let mut all = parts(d);
    all.entry(FIRST.into()).or_default();
    let of = |on: &dyn Fn(&str, &serde_json::Map<String, Value>) -> bool| -> Vec<Value> {
        let mut l: Vec<_> = all.iter().filter(|(id, p)| on(id, p)).map(|(id, p)| {
            let mut v = serde_json::Map::new();
            for (part, x) in p {
                match part.split_once('/') {
                    Some((of, col)) => { if let Some(m) = v.entry(of).or_insert(json!({})).as_object_mut() { m.insert(col.into(), x.clone()); } }
                    None => { v.insert(part.clone(), x.clone()); }
                }
            }
            v.insert("id".into(), json!(id));
            v.entry("type").or_insert(json!("table"));
            Value::Object(v)
        }).collect();
        l.sort_by(|a, b| a["at"].as_f64().unwrap_or(0.0).total_cmp(&b["at"].as_f64().unwrap_or(0.0)));
        l
    };
    // (one that has only a sort left, say, as its making was not seen yet, waits for that)
    let there = of(&|id, p| p.get("gone") != Some(&json!(true)) && (id == FIRST || p.contains_key("type")));
    // every one deleted, by two devices at once: the first is there all the same
    if there.is_empty() { of(&|id, _| id == FIRST) } else { there }
}

/// `set`: parts and what they are now, null for one that goes
pub(super) fn set(d: &mut Doc, view: &str, set: &Value) -> Result<(), String> {
    let set = set.as_object().ok_or("no parts")?;
    for (part, v) in set { part_ok(part, v)?; }
    let there = parts(d);
    if !there.contains_key(view) && there.len() >= MAX_VIEWS { return Err("that database has all the views it can hold".into()); }
    for (part, v) in set { d.set_view(&format!("{view}/{part}"), v).map_err(err)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::two;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::collections::BTreeMap;
    use super::*;

    const PAGE: [u8; 16] = [7; 16];
    fn act(p: &mut Pages, a: Value) -> Value { p.handle(&a).unwrap() }
    fn edit(p: &mut Pages, db: &str, edits: Value) -> Result<Value, String> { p.handle(&json!({ "do": "db_edit", "page": db, "edits": edits })) }
    fn view(p: &mut Pages, db: &str, view: Value) -> Value { act(p, json!({ "do": "db_read", "page": db, "view": view })) }
    fn names(r: &Value) -> Vec<&str> { r["rows"].as_array().unwrap().iter().map(|r| r["cells"]["name"].as_str().unwrap_or("")).collect() }
    fn costs(p: &mut Pages) -> String {
        let db = act(p, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        edit(p, &db, table()).unwrap();
        db
    }
    fn table() -> Value {
        json!([{ "do": "add_column", "column": "s", "def": { "name": "Status", "type": "select", "options": ["todo", "done"] } }, { "do": "add_column", "column": "n", "def": { "name": "Cost", "type": "number" } },
            { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" }, { "do": "set_cell", "row": "r1", "prop": "s", "value": "done" }, { "do": "set_cell", "row": "r1", "prop": "n", "value": 9 },
            { "do": "add_row", "row": "r2" }, { "do": "set_cell", "row": "r2", "prop": "name", "value": "Paint" }, { "do": "set_cell", "row": "r2", "prop": "s", "value": "todo" }, { "do": "set_cell", "row": "r2", "prop": "n", "value": 5 }])
    }
    // three views: the first with a sort, a board, and one of a later version
    fn kept() -> Value {
        json!([{ "do": "set_view", "view": "first", "set": { "sort": [{ "prop": "n", "descending": false }] } },
            { "do": "set_view", "view": "v2", "set": { "type": "board", "name": "Work", "at": 1, "group": "s", "filter": [{ "prop": "s", "how": "is", "value": "done" }] } },
            { "do": "set_view", "view": "v3", "set": { "type": "map", "name": "Where", "at": 2 } }])
    }
    fn is_kept(d: &Doc) {
        let l = list(d);
        assert_eq!(l.iter().map(|v| v["type"].as_str().unwrap()).collect::<Vec<_>>(), ["table", "board", "map"]);
        assert_eq!(l[0]["sort"][0]["prop"], "n");
        assert_eq!((&l[1]["name"], &l[1]["group"], &l[1]["filter"][0]["value"]), (&json!("Work"), &json!("s"), &json!("done")));
        assert_eq!((&l[2]["name"], &l[2]["scale"]), (&json!("Where"), &json!([1, 2])));
    }

    #[test]
    fn a_view_keeps_its_form_its_sort_and_what_it_shows() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        // one that has none has a table, and says so without writing anything
        let r = view(&mut p, &db, Value::Null);
        assert_eq!((names(&r), &r["view"], r["views"].as_array().unwrap().len()), (vec!["Tiles", "Paint"], &json!("first"), 1));
        assert!(p.page_doc(&db).unwrap().views().is_empty());
        edit(&mut p, &db, kept()).unwrap();
        assert_eq!(names(&view(&mut p, &db, json!("first"))), ["Paint", "Tiles"]);
        let r = view(&mut p, &db, json!("v2"));
        assert_eq!((names(&r), r["group"].as_str()), (vec!["Tiles"], Some("s")));
        assert_eq!(r["groups"][0]["key"], "done");
        // without a view asked for, a table is read as it always was
        assert_eq!(names(&act(&mut p, json!({ "do": "db_read", "page": db }))), ["Tiles", "Paint"]);
        // what goes: a part, the column it was grouped by, then the view
        edit(&mut p, &db, json!([{ "do": "set_view", "view": "v2", "set": { "filter": null } }, { "do": "remove_column", "column": "s" }])).unwrap();
        let r = view(&mut p, &db, json!("v2"));
        assert_eq!((names(&r).len(), &r["group"]), (2, &Value::Null));
        for v in ["first", "v2", "v3"] { edit(&mut p, &db, json!([{ "do": "set_view", "view": v, "set": { "gone": true } }])).unwrap(); }
        assert_eq!(view(&mut p, &db, json!("v2"))["view"], "first", "a table has one view at least");
        edit(&mut p, &db, json!([{ "do": "set_view", "view": "v2", "set": { "gone": null } }])).unwrap();
        assert_eq!(view(&mut p, &db, json!("v2"))["views"][0]["name"], "Work", "put back with all it had");
        // and a copy of the table has them
        let copy = act(&mut p, json!({ "do": "duplicate", "page": db }))["id"].as_str().unwrap().to_string();
        assert_eq!(view(&mut p, &copy, json!("v2"))["views"][0]["name"], "Work");
    }

    #[test]
    fn a_view_that_is_none_is_refused() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        for (view, set) in [("a/b", json!({ "name": "x" })), ("", json!({ "name": "x" })), ("v", json!({ "name": "" })), ("v", json!({ "name": "x".repeat(81) })), ("v", json!({ "shade": 1 })), ("v", json!({ "sort": "n" })),
            ("v", json!({ "filter": [{ "how": "is" }] })), ("v", json!({ "type": 3 })), ("v", json!({ "filter": [{ "prop": "n", "how": "is", "value": "x".repeat(MAX_PART) }] })), ("v", json!("x"))] {
            assert!(edit(&mut p, &db, json!([{ "do": "set_view", "view": view, "set": set }])).is_err(), "{view} {set}");
        }
        for i in 0..MAX_VIEWS { edit(&mut p, &db, json!([{ "do": "set_view", "view": format!("v{i}"), "set": { "type": "list" } }])).unwrap(); }
        assert!(edit(&mut p, &db, json!([{ "do": "set_view", "view": "more", "set": { "type": "list" } }])).is_err());
    }

    // one of several, all of several, and one in the other; more than one sort; and
    // the rows in their own order in a board too
    #[test]
    fn groups_of_filters_and_several_sorts_choose_the_rows() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        for (r, name, s, n) in [("r3", "Lamp", "todo", 9), ("r4", "Door", "done", 1)] {
            edit(&mut p, &db, json!([{ "do": "add_row", "row": r }, { "do": "set_cell", "row": r, "prop": "name", "value": name }, { "do": "set_cell", "row": r, "prop": "s", "value": s }, { "do": "set_cell", "row": r, "prop": "n", "value": n }])).unwrap();
        }
        let mut of = |set: Value| { edit(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": set }])).unwrap(); let r = view(&mut p, &db, Value::Null); names(&r).join(" ") };
        let (done, cheap) = (json!({ "prop": "s", "how": "is", "value": "done" }), json!({ "prop": "n", "how": "below", "value": 6 }));
        let group = |how: &str, of: Value| json!({ "prop": "name", "how": how, "value": 1, "of": of });
        assert_eq!(of(json!({ "filter": [group("any", json!([done, cheap]))] })), "Tiles Paint Door");
        assert_eq!(of(json!({ "filter": [group("all", json!([done, cheap]))] })), "Door");
        assert_eq!(of(json!({ "filter": [{ "prop": "n", "how": "is", "value": 9 }, group("any", json!([done, group("all", json!([cheap, done]))]))] })), "Tiles");
        // one that asks nothing, one not known, and one too deep hold nothing back
        let mut deep = done.clone();
        for _ in 0..8 { deep = group("any", json!([deep])); }
        for f in [group("any", json!([])), group("some", json!([done])), deep] { assert_eq!(of(json!({ "filter": [f] })), "Tiles Paint Lamp Door", "{f}"); }
        assert_eq!(of(json!({ "filter": null, "sort": [{ "prop": "n", "descending": true }, { "prop": "name" }] })), "Lamp Tiles Paint Door");
        assert_eq!(of(json!({ "sort": null, "type": "board", "group": "s" })), "Tiles Paint Lamp Door");
    }

    // how a view is drawn: every part is optional, kept as it is, and refused where it is none
    #[test]
    fn a_view_keeps_how_it_is_drawn() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        let all = drawn();
        edit(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": all }])).unwrap();
        let got = view(&mut p, &db, Value::Null)["views"][0].clone();
        for (k, v) in all.as_object().unwrap() { assert_eq!(part(&got, k), v, "{k}"); }
        for bad in [json!({ "by": 1 }), json!({ "noempty": "yes" }), json!({ "week": "0" }), json!({ "lanes": "a" }), json!({ "shut": [1] }), json!({ "paint": [{ "prop": "s", "how": "is" }] }), json!({ "card": "x".repeat(65) })] {
            assert!(edit(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": bad }])).is_err(), "{bad}");
        }
    }

    // `wrap/name` is read as the name in `wrap`
    fn part<'a>(view: &'a Value, k: &str) -> &'a Value { k.split('/').fold(view, |v, k| &v[k]) }

    fn drawn() -> Value {
        json!({ "by": "week", "week": 0, "span": "week", "scale": "year", "until": "none", "open": "full", "card": "cover", "size": "large", "noempty": true, "beside": true, "freeze": "s", "wrap/name": true, "lanes": ["done", ""], "shut": ["todo"],
            "paint": [{ "prop": "s", "how": "is", "value": "done", "tone": "green" }], "filter": [{ "prop": "name", "how": "any", "value": 1, "of": [{ "prop": "s", "how": "is", "value": "done" }] }] })
    }

    // A table with all of that, opened by 0.14 and by the main of 2026-12-26, which know
    // none of it: a row more (and a sort, in main's), and the view as it was
    // and all its columns can say of themselves, with two kinds an older app does not know
    fn price() -> Value { json!({ "name": "Cost", "type": "number", "format": "eur", "show": "bar", "whole": 12.5, "about": "With tax" }) }
    fn status() -> Value { json!({ "name": "Step", "type": "select", "options": ["Idea", "Doing", "Done"], "colours": { "Done": "pink" }, "groups": { "Doing": "doing", "Done": "done" } }) }
    // (2026-12-28, with a time, an end and a reminder)
    fn day() -> Value { json!({ "date": 1_798_416_000_000i64, "at": "2026-12-28T15:00/60", "until": "2026-12-30T17:00" }) }
    fn more() -> Value {
        json!([{ "do": "add_column", "column": "zt", "def": { "name": "When", "type": "date" } }, { "do": "set_cell", "row": "r1", "prop": "zt", "value": day() }, { "do": "add_column", "column": "zs", "def": status() }, { "do": "set_cell", "row": "r1", "prop": "zs", "value": "Doing" }, { "do": "set_column", "column": "n", "def": price() }, { "do": "add_column", "column": "ze", "def": { "name": "Mail", "type": "text", "as": "email" } }, { "do": "add_column", "column": "zp", "def": { "name": "Phone", "type": "text", "as": "phone" } },
            { "do": "set_cell", "row": "r1", "prop": "ze", "value": "ann@example.org" }, { "do": "set_cell", "row": "r1", "prop": "zp", "value": "+45 12 34 56 78" }])
    }

    #[test]
    fn a_column_says_how_its_numbers_are_shown() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        edit(&mut p, &db, more()).unwrap();
        // one of a later version is kept
        for ok in [json!({ "format": "cowries" }), json!({ "show": "stars" }), json!({ "about": "é".repeat(500) })] {
            let mut def = price();
            def.as_object_mut().unwrap().extend(ok.as_object().unwrap().clone());
            edit(&mut p, &db, json!([{ "do": "set_column", "column": "n", "def": def }])).unwrap();
            let r = view(&mut p, &db, Value::Null);
            let c = r["columns"].as_array().unwrap().iter().find(|c| c["id"] == "n").unwrap();
            for (k, v) in def.as_object().unwrap() { assert_eq!(&c[k], v); }
        }
        for bad in [json!({ "format": 1 }), json!({ "format": "<b>" }), json!({ "show": "x".repeat(17) }), json!({ "whole": 0 }), json!({ "whole": "9" }), json!({ "about": 3 }), json!({ "about": "x".repeat(501) })] {
            let mut def = price();
            def.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
            assert!(edit(&mut p, &db, json!([{ "do": "set_column", "column": "n", "def": def }])).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_status_says_which_options_are_under_way_or_done() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        edit(&mut p, &db, more()).unwrap();
        for (groups, ok) in [(json!({ "Done": "later" }), true), (json!({}), true), (json!({ "Done": 1 }), false), (json!(["Done"]), false), (json!({ "Done": "<b>" }), false), (json!({ "x".repeat(81): "done" }), false)] {
            let mut def = status();
            def["groups"] = groups.clone();
            assert_eq!(edit(&mut p, &db, json!([{ "do": "set_column", "column": "zs", "def": def }])).is_ok(), ok, "{groups}");
        }
    }

    // each device puts an option of its own into a group
    #[test]
    fn a_status_changed_on_two_devices_has_both_changes() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = costs(&mut a);
        edit(&mut a, &db, more()).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        for (p, o, g) in [(&mut a, "Review", "doing"), (&mut b, "Dropped", "done")] {
            let mut def = status();
            def["options"].as_array_mut().unwrap().push(json!(o));
            def["groups"][o] = json!(g);
            edit(p, &db, json!([{ "do": "set_column", "column": "zs", "def": def }])).unwrap();
        }
        for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
        for p in [&mut a, &mut b] {
            let r = view(p, &db, Value::Null);
            let c = r["columns"].as_array().unwrap().iter().find(|c| c["id"] == "zs").unwrap().clone();
            assert_eq!(c["groups"], json!({ "Doing": "doing", "Done": "done", "Review": "doing", "Dropped": "done" }));
            assert_eq!(c["options"].as_array().unwrap().len(), 5);
        }
    }

    #[test]
    fn an_older_app_keeps_how_a_view_is_drawn() {
        for (saved, sort) in [(&include_bytes!("../tests/drawn-0.14.json")[..], Value::Null), (include_bytes!("../tests/drawn-main.json"), json!([{ "prop": "n" }]))] {
            let (_, m, files) = two();
            let kept: BTreeMap<String, String> = serde_json::from_slice(saved).unwrap();
            for (n, b) in &kept { files.borrow_mut().insert(n.clone(), STANDARD.decode(b).unwrap()); }
            let mut p = Pages::new(m.device());
            p.pull(&m).unwrap();
            let db = p.all_nodes().into_iter().find(|(_, n, _)| n.kind == "database").unwrap().1.page.clone();
            let r = view(&mut p, &db, Value::Null);
            for (k, v) in drawn().as_object().unwrap() { assert_eq!(part(&r["views"][0], k), v, "{k}"); }
            assert_eq!((names(&r), &r["views"][0]["sort"]), (vec!["Tiles"], &sort));
            // (main's code gave the column another name, as its window does; 0.14 has no way to)
            let of = |id: &str| r["columns"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
            let mut s = status();
            if sort != Value::Null { s["name"] = json!("Stage"); }
            for (k, v) in s.as_object().unwrap() { assert_eq!(&of("zs")[k], v, "{k}"); }
            assert_eq!(r["rows"][0]["cells"]["zs"], "Doing");
            assert_eq!((&r["rows"][0]["cells"]["zt"], &r["rows"][0]["with"]["zt"]), (&json!({ "date": day()["date"] }), &day()));
            let mut n = price();
            n["id"] = json!("n");
            if !sort.is_null() { n["name"] = json!("Price"); }
            assert_eq!((of("n"), &of("ze")["as"], &of("zp")["as"]), (n, &json!("email"), &json!("phone")));
            assert_eq!((&r["rows"][0]["cells"]["ze"], &r["rows"][0]["cells"]["zp"]), (&json!("ann@example.org"), &json!("+45 12 34 56 78")));
            assert_eq!((&of("zu")["back"], &of("zv")["back"], &of("zv")["target"]), (&json!("zv"), &json!("zu"), &json!(db)));
            assert_eq!((&of("zi")["as"], &of("zi")["prefix"], &r["rows"][0]["cells"]["zi"], &of("zb")["sets"]), (&json!("id"), &json!("T"), &json!(1.0), &json!([{ "prop": "zs", "value": "Done" }])));
            let form = &r["forms"][0];
            assert_eq!((&form["title"], &form["first"]), (&json!("Bug"), &json!(true)));
            edit(&mut p, &db, json!([{ "do": "add_row", "row": "rf", "form": form["id"] }])).unwrap();
            let l = p.handle(&json!({ "do": "db_read", "page": db })).unwrap()["rows"].as_array().unwrap().clone();
            let cells = |row: &str| l.iter().find(|x| x["id"] == row).unwrap()["cells"].clone();
            assert_eq!((&cells("rf")["name"], &cells("rf")["n"], &cells("r2")["zv"]), (&json!("Bug"), &json!(5.0), &json!(["r1"])));
            edit(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": { "filter": null } }])).unwrap();
            assert!(names(&view(&mut p, &db, Value::Null)).contains(&"Older"), "the row it added");
        }
    }
    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_drawn() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        edit(&mut p, &db, json!([{ "do": "set_view", "view": "first", "set": drawn() }])).unwrap();
        edit(&mut p, &db, more()).unwrap();
        // a number for each row and a button
        edit(&mut p, &db, json!([{ "do": "add_column", "column": "zi", "def": { "name": "No", "type": "number", "as": "id", "prefix": "T" } }, { "do": "add_column", "column": "zb", "def": { "name": "Finish", "type": "text", "as": "button", "sets": [{ "prop": "zs", "value": "Done" }] } }])).unwrap();
        // rows linked both ways, and a template
        edit(&mut p, &db, json!([{ "do": "add_column", "column": "zu", "def": { "name": "Before", "type": "relation", "target": db }, "there": "After", "back": "zv" }, { "do": "set_cell", "row": "r1", "prop": "zu", "value": ["r2"] }])).unwrap();
        let form = p.handle(&json!({ "do": "form_add", "page": db })).unwrap()["id"].clone();
        p.handle(&json!({ "do": "edit", "page": form, "edits": [{ "do": "set_title", "title": "Bug" }] })).unwrap();
        for a in [json!({ "prop": "n", "value": 5 }), json!({ "first": true })] { let mut a = a; a["do"] = json!("form_set"); a["page"] = form.clone(); p.handle(&a).unwrap(); }
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("DRAWN").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }

    // offline both, and the first view too, which neither had written yet
    #[test]
    fn two_devices_that_change_different_views_both_keep_what_they_did() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = costs(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        edit(&mut a, &db, json!([{ "do": "set_view", "view": "va", "set": { "type": "board", "name": "A", "at": 1 } }, { "do": "set_view", "view": "first", "set": { "sort": [{ "prop": "n" }] } }])).unwrap();
        edit(&mut b, &db, json!([{ "do": "set_view", "view": "vb", "set": { "type": "list", "name": "B", "at": 2 } }, { "do": "set_view", "view": "first", "set": { "name": "All" } }])).unwrap();
        let mut round = |a: &mut Pages, b: &mut Pages| for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        round(&mut a, &mut b);
        // then each another view of those there are
        edit(&mut a, &db, json!([{ "do": "set_view", "view": "va", "set": { "group": "s" } }])).unwrap();
        edit(&mut b, &db, json!([{ "do": "set_view", "view": "vb", "set": { "filter": [{ "prop": "s", "how": "is", "value": "todo" }] } }, { "do": "set_view", "view": "va", "set": { "name": "Ours" } }])).unwrap();
        round(&mut a, &mut b);
        for p in [&mut a, &mut b] {
            let l = view(p, &db, Value::Null)["views"].clone();
            assert_eq!(l, json!([{ "id": "first", "type": "table", "name": "All", "sort": [{ "prop": "n" }] }, { "id": "va", "type": "board", "name": "Ours", "at": 1, "group": "s" },
                { "id": "vb", "type": "list", "name": "B", "at": 2, "filter": [{ "prop": "s", "how": "is", "value": "todo" }] }]));
        }
    }

    // What a later version put there: another form, a part and a filter not known here
    #[test]
    fn a_view_that_is_not_known_is_shown_and_kept() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        edit(&mut p, &db, kept()).unwrap();
        let d = p.page_doc(&db).unwrap();
        d.set_view("v3/scale", &json!([1, 2])).unwrap();
        d.set_view("v3/filter", &json!([{ "prop": "n", "how": "near", "value": { "place": 1 } }, { "prop": "n", "how": "above", "value": 6 }])).unwrap();
        let r = view(&mut p, &db, json!("v3"));
        assert_eq!((names(&r), r["groups"].as_array().unwrap().len()), (vec!["Tiles"], 0));
        edit(&mut p, &db, json!([{ "do": "set_view", "view": "v3", "set": { "sort": [{ "prop": "name" }] } }])).unwrap();
        let l = view(&mut p, &db, Value::Null)["views"].clone();
        assert_eq!((&l[2]["type"], &l[2]["scale"], &l[2]["filter"][0]["how"]), (&json!("map"), &json!([1, 2]), &json!("near")));
    }

    // A database with views that older apps opened, wrote in and saved: a row more, and
    // every view as it was. The files are theirs: made by the code of 0.14 and of the
    // main of 2026-12-25 from `write_for_an_older_app`
    #[test]
    fn an_older_app_keeps_the_views() {
        for bytes in [&include_bytes!("../tests/views-0.14.bin")[..], &include_bytes!("../tests/views-main.bin")[..]] {
            let mut d = Doc::new(PAGE, &[9; 32]).unwrap();
            d.import(bytes).unwrap();
            is_kept(&d);
            assert_eq!(d.order().len(), 3, "the row it added");
        }
    }

    #[test]
    #[ignore = "writes the file an older app is given"]
    fn write_for_an_older_app() {
        let (ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        edit(&mut p, &db, kept()).unwrap();
        let d = p.page_doc(&db).unwrap();
        d.set_view("v3/scale", &json!([1, 2])).unwrap();
        is_kept(d);
        std::fs::write(std::env::var("VIEWS").unwrap(), d.snapshot().unwrap()).unwrap();
    }
}
