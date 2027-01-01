//! What a link to a page shows to people without Commonty (links.md, Pages):
//! the page as its export has it, and the files put into it. Only what is
//! named here goes out: no id, no comment, no history, and of another page
//! nothing, unless the person chose the pages inside too.
use super::*;
use commonty_pages_core::formula;

/// What is kept of a block, and of a run of its text.
const OF_BLOCK: &[&str] = &["type", "text", "depth", "column", "checked", "icon", "tone"];
const OF_RUN: &[&str] = &["text", "marks", "link", "color", "highlight"];

fn only(v: &Value, keys: &[&str]) -> serde_json::Map<String, Value> {
    keys.iter().filter_map(|k| v.get(*k).filter(|x| !x.is_null()).map(|x| (k.to_string(), x.clone()))).collect()
}

fn words_of(v: &Value, keys: &[&str]) -> Value {
    let mut out = only(v, keys);
    if let Some(runs) = v["spans"].as_array() {
        out.insert("spans".into(), runs.iter().map(|r| Value::Object(only(r, OF_RUN))).collect());
    }
    Value::Object(out)
}

fn block(b: &Value) -> Value {
    let mut out = words_of(b, OF_BLOCK);
    if b["type"] == "table" {
        let cell = |c: &Value| words_of(c, &["text"]);
        let rows: Vec<Vec<Value>> = b["table"]["rows"].as_array().into_iter().flatten().map(|r| r["cells"].as_array().into_iter().flatten().map(cell).collect()).collect();
        out["table"] = json!({ "header": b["table"]["header"] == true, "side": b["table"]["side"] == true, "rows": rows });
    }
    out
}

fn writer(col: &Value) -> bool { col["type"] == "text" && matches!(col["as"].as_str(), Some("madeby" | "changedby")) }

/// The groups a row stands in, by the names a view keeps of those it leaves
/// out: groupsOf in app/web/screens/pages/groups.js
fn groups_of(col: &Value, view: &Value, v: &Value, there: &Value) -> Vec<String> {
    let kind = if col["type"] == "text" || col["type"] == "number" { col["as"].as_str().or(col["type"].as_str()) } else { col["type"].as_str() };
    let word = |x: &Value| match x {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => n.as_f64().map(|n| n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    let each = || v.as_array().map_or_else(|| std::slice::from_ref(v), Vec::as_slice).iter();
    let on: Vec<String> = match kind {
        Some("checkbox") => vec![if *v == true { "1" } else { "" }.into()],
        Some("people") => each().filter_map(|p| word(&p["id"]).or_else(|| word(p))).collect(),
        Some("relation") => each().filter_map(word).filter(|id| there.as_array().into_iter().flatten().any(|o| o["id"] == **id)).collect(),
        Some("select") if col["groups"].is_object() && view["by"] == "stage" => word(v).map(|o| match col["groups"][&o].as_str() {
            Some(s @ ("doing" | "done")) => s.into(),
            _ => "todo".into(),
        }).into_iter().collect(),
        _ => match v["date"].as_f64() {
            Some(ms) => {
                const DAY: i64 = 86_400_000;
                let day = (ms as i64).div_euclid(DAY);
                let (y, m, _) = formula::civil_from_days(day);
                let from = match view["by"].as_str() {
                    Some("day") => day,
                    // (the first day there is was a Thursday)
                    Some("week") => day - (day + 4 - view["week"].as_f64().map_or(1, |w| w as i64)).rem_euclid(7),
                    Some("year") => formula::days_from_civil(y, 1, 1),
                    _ => formula::days_from_civil(y, m, 1),
                };
                vec![(from * DAY).to_string()]
            }
            None => each().filter_map(word).collect(),
        },
    };
    if on.is_empty() { vec![String::new()] } else { on }
}

impl Pages {
    /// A database's table: all of it, or for a link what its first tab shows.
    /// A column hidden there, a row its filter leaves out and a group that is
    /// hidden are not a stranger's to see either, and who wrote a row is told in no link
    pub(super) fn table_for(&mut self, page: &str, outside: bool) -> Result<Value, String> {
        if !outside { return self.handle(&json!({ "do": "db_read", "page": page })); }
        let mut t = self.handle(&json!({ "do": "db_read", "page": page, "view": null, "exact": true }))?;
        let view = t["views"][0].clone();
        let columns = t["columns"].as_array().cloned().unwrap_or_default();
        let shut: Vec<&str> = view["shut"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        // (a calendar has no groups; a board without one takes the first choice there is)
        let by = columns.iter().find(|c| c["id"] == view["group"] && c["id"] != "name").or_else(|| columns.iter().find(|c| view["type"] == "board" && c["type"] == "select"));
        if let (Some(col), false) = (by, shut.is_empty() || view["type"] == "calendar") {
            // (their names are the window's to find)
            if writer(col) { return Err("rows are hidden in it by who wrote them, which a link does not tell".into()); }
            let (id, there) = (col["id"].as_str().unwrap_or_default(), t["options"][col["id"].as_str().unwrap_or_default()].clone());
            if let Some(rows) = t["rows"].as_array_mut() {
                rows.retain(|r| {
                    let v = r["with"].get(id).unwrap_or(&r["cells"][id]);
                    groups_of(col, &view, v, &there).iter().any(|g| !shut.contains(&g.as_str()))
                });
            }
        }
        t["columns"] = columns.into_iter().filter(|c| !writer(c)).filter(|c| c["id"] == "name" || view["hide"][c["id"].as_str().unwrap_or_default()] != true).collect();
        Ok(t)
    }

    /// The pages under a database a link says nothing of, nor of what is below
    /// them: those of rows its table leaves out, and the templates of rows
    pub(super) fn hidden_rows(&mut self, db: &PageNode) -> Result<std::collections::HashSet<String>, String> {
        if db.children.is_empty() { return Ok(Default::default()); }
        let t = self.table_for(&db.page, true)?;
        let shown: std::collections::HashSet<String> = t["rows"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_str()).map(|r| rows::page_of(&db.page, r)).collect();
        Ok(db.children.iter().filter(|n| form::of_rows(n) || (n.kind == rows::ROW && !shown.contains(&n.page))).map(|n| n.page.clone()).collect())
    }

    /// `{title, blocks, files: [{path, name}]}`; a block of the kind `file`
    /// names one of them. Null: the page is deleted.
    pub(super) fn shown_outside(&mut self, page: &str, inside: bool) -> Result<Value, String> {
        // a link reads it on its own: that is not the person looking at it
        let last = self.last.clone();
        let out = self.outside(page, inside);
        self.last = last;
        out
    }

    fn outside(&mut self, page: &str, inside: bool) -> Result<Value, String> {
        if self.behind() { return Err(self.why_behind()); }
        if self.find(page).is_none() {
            let sections: Vec<String> = self.sidebars.keys().cloned().collect();
            let deleted = sections.iter().any(|s| self.deleted(s).iter().any(|d| d["id"] == page));
            return if deleted { Ok(Value::Null) } else { Err("this page is not here yet".into()) };
        }
        let (title, blocks) = self.gathered(page, inside, true)?;
        let mut files: Vec<Value> = Vec::new();
        let mut taken = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for b in &blocks {
            // the line a page inside stands on is that page's title
            if b["type"] == LINE {
                if inside {
                    let title = b["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled");
                    out.push(json!({ "type": "text", "text": format!("{} {title}", b["icon"].as_str().unwrap_or_default()).trim() }));
                }
                continue;
            }
            // a photo or a file of another place: that is another thing to share
            if b["type"] == "photo" { continue; }
            if b["type"] == "file" {
                let Some(path) = b["name"].as_str().filter(|n| file_parts(n).is_some()) else { continue };
                let had = files.iter().find(|f| f["path"] == path).map(|f| f["name"].clone());
                let name = had.unwrap_or_else(|| {
                    let name = file_name(path);
                    let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
                    let free = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem} ({n}){end}"))).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_default();
                    taken.insert(free.to_lowercase());
                    files.push(json!({ "path": path, "name": free }));
                    json!(free)
                });
                out.push(json!({ "type": "file", "text": "", "name": name, "depth": b["depth"], "column": b["column"] }));
                continue;
            }
            out.push(block(b));
        }
        Ok(json!({ "title": title, "blocks": out, "files": files }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages};

    #[test]
    fn a_page_shown_outside_says_nothing_of_a_page_that_was_not_chosen() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Trip" }, { "do": "set_text", "block": b, "text": "Pack the tent" }]));
        let sub = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let sb = p.handle(&json!({ "do": "read", "page": sub })).unwrap()["blocks"][0]["id"].clone();
        edit(&mut p, &sub, json!([{ "do": "set_title", "title": "Money" }, { "do": "set_text", "block": sb, "text": "none left" }]));
        p.handle(&json!({ "do": "comment_add", "page": page, "block": b, "text": "is it dry?" })).ok();
        p.last = Some(sub.clone());
        let one = p.shown_outside(&page, false).unwrap();
        assert_eq!(one["title"], "Trip");
        let said = one.to_string();
        assert!(said.contains("Pack the tent"));
        // not the other page, not the comment, not one id
        for not in ["Money", "none left", "is it dry", page.as_str(), sub.as_str(), b.as_str(), "\"id\""] { assert!(!said.contains(not), "{not}: {said}"); }
        let all = p.shown_outside(&page, true).unwrap().to_string();
        assert!(all.contains("Money") && all.contains("none left") && !all.contains(sub.as_str()));
        assert_eq!(p.last.as_deref(), Some(sub.as_str()), "where Pages opens is as it was");
        // deleted: nothing of it is shown, and one unknown here is not taken for that
        p.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
        assert!(p.shown_outside(&page, false).unwrap().is_null());
        assert!(p.shown_outside(&"0".repeat(page.len()), false).is_err());
    }

    // a page with a database standing in it, and what a table of it says: its head, then its rows
    fn table_in(shown: &Value) -> Vec<String> {
        let t: Vec<&Value> = shown["blocks"].as_array().unwrap().iter().filter(|b| b["type"] == "table").collect();
        assert_eq!(t.len(), 1, "{shown}");
        t[0]["table"]["rows"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap()).collect::<Vec<_>>().join("|")).collect()
    }

    #[test]
    fn a_database_in_a_page_shown_outside_is_its_first_tab_no_more_and_no_less() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Party" }, { "do": "set_text", "block": b, "text": "Who comes" }]));
        let base = |p: &mut Pages, parent: &str| p.handle(&json!({ "do": "add_page", "parent": parent, "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let (other, _) = first(&mut p);
        let (away, guests) = (base(&mut p, &other), base(&mut p, &page));
        let db = |p: &mut Pages, page: &str, e: Value| { p.handle(&json!({ "do": "db_edit", "page": page, "edits": e })).unwrap(); };
        db(&mut p, &away, json!([{ "do": "add_row", "row": "a1" }, { "do": "set_cell", "row": "a1", "prop": "name", "value": "NOT-CHOSEN" }]));
        let col = |id: &str, def: Value| json!({ "do": "add_column", "column": id, "def": def });
        db(&mut p, &guests, json!([
            col("s", json!({ "name": "Answer", "type": "select", "options": ["yes", "no", "maybe"] })), col("n", json!({ "name": "Seats", "type": "number" })),
            col("k", json!({ "name": "GIFT", "type": "text" })), col("d", json!({ "name": "Day", "type": "date" }))]));
        for (i, (name, s, n)) in [("Ann", "yes", 2), ("Ben", "no", 7), ("Cleo", "yes", 1), ("Dan", "maybe", 3)].iter().enumerate() {
            let set = |prop: &str, v: Value| json!({ "do": "set_cell", "row": format!("r{i}"), "prop": prop, "value": v });
            db(&mut p, &guests, json!([{ "do": "add_row", "row": format!("r{i}") }, set("name", json!(name)), set("s", json!(s)), set("n", json!(n)), set("k", json!(format!("SECRET-{i}")))]));
        }
        let line = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().iter().find(|b| b["page"] == guests).unwrap()["id"].clone();
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": line, "key": "inline", "value": true }]));

        // nothing left out by the person: all of it is there
        let shown = |p: &mut Pages| p.shown_outside(&page, false).unwrap();
        assert_eq!(table_in(&shown(&mut p)), ["Name|Day|GIFT|Seats|Answer", "Ann||SECRET-0|2|yes", "Ben||SECRET-1|7|no", "Cleo||SECRET-2|1|yes", "Dan||SECRET-3|3|maybe"]);

        // two columns hidden, a filter, a sort and an order: the link has the same, and
        // another tab that shows everything changes nothing of it
        let view = |p: &mut Pages, view: &str, set: Value| db(p, &guests, json!([{ "do": "set_view", "view": view, "set": set }]));
        view(&mut p, "first", json!({ "hide/k": true, "hide/d": true, "order": ["s", "n"], "filter": [{ "prop": "s", "how": "not", "value": "no" }], "sort": [{ "prop": "n" }] }));
        view(&mut p, "all", json!({ "type": "table", "name": "ALL-OF-IT", "at": 1 }));
        let want = ["Name|Answer|Seats", "Cleo|yes|1", "Ann|yes|2", "Dan|maybe|3"];
        let nothing = |said: &Value| for not in ["SECRET", "GIFT", "Ben", "Day", "ALL-OF-IT", "NOT-CHOSEN", guests.as_str(), "\"r0\""] { assert!(!said.to_string().contains(not), "{not}: {said}"); };
        let one = shown(&mut p);
        assert_eq!(table_in(&one), want);
        assert!(one.to_string().contains("Who comes"));
        nothing(&one);
        // so has the database as a page of its own, and the page around it with those inside
        for (of, inside) in [(&guests, false), (&guests, true), (&page, true)] {
            let one = p.shown_outside(of, inside).unwrap();
            assert_eq!(table_in(&one), want);
            nothing(&one);
        }
        // and where it is a page inside, not opened in there: named as such, or its rows as lines
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": line, "key": "inline", "value": false }]));
        let (one, all) = (shown(&mut p), p.shown_outside(&page, true).unwrap());
        assert!(!one.to_string().contains("Ann"), "a database not chosen: {one}");
        assert!(["Ann", "Cleo", "Dan"].iter().all(|n| all.to_string().contains(n)), "{all}");
        nothing(&all);
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": line, "key": "inline", "value": true }]));

        // a group that is hidden in it is hidden there
        view(&mut p, "first", json!({ "group": "s", "shut": ["maybe"] }));
        assert_eq!(table_in(&shown(&mut p)), ["Name|Answer|Seats", "Cleo|yes|1", "Ann|yes|2"]);

        // when a row was made is told, who made it is not, whatever is hidden by it
        db(&mut p, &guests, json!([col("ma", json!({ "name": "Made", "type": "text", "as": "madeat" })), col("mb", json!({ "name": "MADE-BY", "type": "text", "as": "madeby" }))]));
        let one = shown(&mut p);
        let made = table_in(&one);
        assert_eq!((made[0].as_str(), made.len()), ("Name|Answer|Seats|Made", 3));
        assert!(made[1].starts_with("Cleo|yes|1|20") && !one.to_string().contains("MADE-BY") && !one.to_string().contains("peer"), "{one}");
        view(&mut p, "first", json!({ "group": "mb" }));
        assert!(p.shown_outside(&page, false).unwrap_err().contains("who wrote"));
        view(&mut p, "first", json!({ "group": "s", "hide/ma": true }));

        // a filter of a later version: the person's own window leaves it out, a link then
        // shows nothing new; one on a column that is gone holds nothing back in either
        p.page_doc(&guests).unwrap().set_view("first/filter", &json!([{ "prop": "n", "how": "near", "value": 1 }])).unwrap();
        assert_eq!(p.handle(&json!({ "do": "db_read", "page": guests, "view": null })).unwrap()["rows"].as_array().unwrap().len(), 4);
        assert!(p.shown_outside(&page, false).unwrap_err().contains("newer version"));
        view(&mut p, "first", json!({ "filter": [{ "prop": "gone", "how": "is", "value": 1 }], "shut": null }));
        assert_eq!(table_in(&shown(&mut p)).len(), 5);

        // a file for oneself has everything, as before
        let file = p.handle(&json!({ "do": "export", "page": page, "format": "markdown" })).unwrap()["text"].as_str().unwrap().to_string();
        assert!(["SECRET-1", "Ben", "Dan", "GIFT"].iter().all(|n| file.contains(n)), "{file}");
    }

    #[test]
    fn a_page_of_a_row_the_first_tab_leaves_out_is_in_no_link_nor_is_what_is_below_it() {
        let mut p = pages();
        let (page, _) = first(&mut p);
        let add = |p: &mut Pages, parent: &str, kind: &str| p.handle(&json!({ "do": "add_page", "parent": parent, "section": "private", "kind": kind })).unwrap()["id"].as_str().unwrap().to_string();
        let write = |p: &mut Pages, page: &str, title: Option<&str>, text: &str| {
            let b = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
            edit(p, page, json!([{ "do": "set_text", "block": b, "text": text }]));
            if let Some(t) = title { edit(p, page, json!([{ "do": "set_title", "title": t }])); }
        };
        let db = |p: &mut Pages, page: &str, e: Value| { p.handle(&json!({ "do": "db_edit", "page": page, "edits": e })).unwrap(); };
        let guests = add(&mut p, &page, "database");
        db(&mut p, &guests, json!([{ "do": "add_column", "column": "s", "def": { "name": "Answer", "type": "select", "options": ["yes", "no"] } }]));
        for (row, name, s) in [("r1", "Ann", "yes"), ("r2", "Ben", "no"), ("r3", "Cleo", "yes")] {
            db(&mut p, &guests, json!([{ "do": "add_row", "row": row }, { "do": "set_cell", "row": row, "prop": "name", "value": name }, { "do": "set_cell", "row": row, "prop": "s", "value": s }]));
            let own = p.handle(&json!({ "do": "open_row", "page": guests, "row": row })).unwrap()["id"].as_str().unwrap().to_string();
            write(&mut p, &own, None, &format!("words of {name}"));
            // a page below it, and a database with a row that has a page
            let below = add(&mut p, &own, "page");
            write(&mut p, &below, Some(&format!("below {name}")), &format!("deep in {name}"));
            let more = add(&mut p, &own, "database");
            db(&mut p, &more, json!([{ "do": "add_row", "row": "x" }, { "do": "set_cell", "row": "x", "prop": "name", "value": format!("gift for {name}") }]));
            let x = p.handle(&json!({ "do": "open_row", "page": more, "row": "x" })).unwrap()["id"].as_str().unwrap().to_string();
            write(&mut p, &x, None, &format!("bought for {name}"));
        }
        let form = p.handle(&json!({ "do": "form_add", "page": guests })).unwrap()["id"].as_str().unwrap().to_string();
        write(&mut p, &form, Some("TEMPLATE"), "TO-FILL-IN");
        db(&mut p, &guests, json!([{ "do": "set_view", "view": "first", "set": { "filter": [{ "prop": "s", "how": "is", "value": "yes" }] } }]));

        let line = format!("page:{guests}");
        for inline in [false, true] {
            edit(&mut p, &page, json!([{ "do": "set_prop", "block": line, "key": "inline", "value": inline }]));
            // the page around it, and the database by itself
            for of in [&page, &guests] {
                let said = p.shown_outside(of, true).unwrap().to_string();
                for who in ["Ann", "Cleo"] {
                    for there in ["words of", "below", "deep in", "gift for", "bought for"] { assert!(said.contains(&format!("{there} {who}")), "{there} {who}: {said}"); }
                }
                for not in ["Ben", "TEMPLATE", "TO-FILL-IN"] { assert!(!said.contains(not), "{not}: {said}"); }
                let alone = p.shown_outside(of, false).unwrap().to_string();
                assert!(!alone.contains("words of") && !alone.contains("Ben"), "{alone}");
            }
        }
        // shown again in the first tab: its page is there again. Deleted: it is not
        db(&mut p, &guests, json!([{ "do": "set_view", "view": "first", "set": { "filter": null } }]));
        assert!(p.shown_outside(&page, true).unwrap().to_string().contains("deep in Ben"));
        db(&mut p, &guests, json!([{ "do": "delete_row", "row": "r1" }]));
        assert!(!p.shown_outside(&page, true).unwrap().to_string().contains("Ann"));
        // a file for oneself is as before
        db(&mut p, &guests, json!([{ "do": "set_view", "view": "first", "set": { "filter": [{ "prop": "s", "how": "is", "value": "yes" }] } }]));
        let file = p.handle(&json!({ "do": "export", "page": page, "format": "markdown", "inside": true })).unwrap()["text"].as_str().unwrap().to_string();
        assert!(file.contains("deep in Ben") && file.contains("deep in Cleo"), "{file}");
    }

    // the names of the groups are those the window keeps (groupsOf in groups.js)
    #[test]
    fn a_hidden_group_is_found_by_the_name_the_window_gave_it() {
        let of = |col: Value, view: Value, v: Value| groups_of(&col, &view, &v, &json!([{ "id": "r1" }])).join(",");
        let date = |by: &str, first: Value| of(json!({ "type": "date" }), json!({ "by": by, "week": first }), json!({ "date": 1_798_502_400_000_i64 + 3_600_000 }));
        // Tuesday 2026-12-29
        assert_eq!([date("day", Value::Null), date("week", Value::Null), date("week", json!(0.0)), date("", Value::Null), date("year", Value::Null)],
            ["1798502400000", "1798416000000", "1798329600000", "1796083200000", "1767225600000"]);
        let status = json!({ "type": "select", "groups": { "a": "doing", "b": "done", "c": "later" } });
        for (o, stage) in [("a", "doing"), ("b", "done"), ("c", "todo"), ("d", "todo")] { assert_eq!(of(status.clone(), json!({ "by": "stage" }), json!(o)), stage); }
        assert_eq!(of(status, json!({}), json!("a")), "a");
        assert_eq!([json!(true), json!(false), Value::Null].map(|v| of(json!({ "type": "checkbox" }), json!({}), v)), ["1", "", ""]);
        assert_eq!([json!(9.0), json!(1.5), Value::Null].map(|v| of(json!({ "type": "number" }), json!({}), v)), ["9", "1.5", ""]);
        assert_eq!(of(json!({ "type": "text", "as": "choices" }), json!({}), json!(["x", "y"])), "x,y");
        assert_eq!(of(json!({ "type": "text", "as": "people" }), json!({}), json!([{ "id": "p1", "name": "Ann" }])), "p1");
        assert_eq!([json!(["r1", "gone"]), json!(["gone"])].map(|v| of(json!({ "type": "relation" }), json!({}), v)), ["r1", ""]);
    }
}
