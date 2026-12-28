//! What was written into a page's title and a table's cells, for History: also a text
//! that did not stay because another device wrote there at the same time. Each can be
//! put back.

use super::*;
use commonty_pages_core::formula::{self, Value as Cell};
use commonty_pages_engine::Write;

const MOST: usize = 200;
const PAUSE: i64 = 300; // seconds: what one device typed in less is one

impl Pages {
    // the document that has what was written, whose it is there, and for a row the page is of
    fn place_of(&mut self, page: &str) -> Result<(DocId, Option<String>), String> {
        if let Some((db, row)) = self.row_of(page) { return Ok((unhex(&db).ok_or("not a page")?, Some(row))); }
        let (_, node) = self.find(page).ok_or("no such page")?;
        // (a table's rows are all shown with it)
        if node.kind == "database" { return Ok((unhex(page).ok_or("not a page")?, None)); }
        Ok((self.sidebar_of(page)?, Some(node.id)))
    }
    fn sidebar_of(&mut self, page: &str) -> Result<DocId, String> {
        let (section, _) = self.find(page).ok_or("no such page")?;
        Ok(self.sidebar(&section)?.id())
    }
    fn doc_at(&mut self, page: &str, id: DocId) -> Result<&mut Doc, String> {
        let (section, _) = self.find(page).ok_or("no such page")?;
        if self.sidebar(&section)?.id() == id { return self.sidebar(&section); }
        self.page_doc(&hex(&id))
    }

    /// The titles and cells of a page's history, the newest first
    pub(super) fn written(&mut self, page: &str) -> Result<Vec<Value>, String> {
        let (id, of) = self.place_of(page)?;
        let mut all: Vec<(DocId, Write)> = self.doc_at(page, id)?.writes(of.as_deref()).map_err(err)?.into_iter().map(|w| (id, w)).collect();
        if of.is_none() {
            // a table has a title too
            let (side, node) = (self.sidebar_of(page)?, self.find(page).ok_or("no such page")?.1.id);
            all.extend(self.doc_at(page, side)?.writes(Some(&node)).map_err(err)?.into_iter().map(|w| (side, w)));
            all.sort_by_key(|(_, w)| std::cmp::Reverse(w.at));
        }
        let table = of.is_none() || self.row_of(page).is_some();
        let (schema, rows, mine) = { let d = self.doc_at(page, id)?; (if table { d.schema() } else { Default::default() }, if table { d.rows() } else { Default::default() }, d.peer()) };
        let title = self.find(page).map(|(_, n)| n.title).unwrap_or_default();
        let mut later: HashMap<(String, String), Write> = HashMap::new();
        let mut out = vec![];
        for (at, w) in all {
            let is_title = !table || at != id;
            let Some(def) = (if is_title { Some(json!({ "name": "Title", "type": "text" })) } else { schema.get(&w.key).cloned() }) else { continue };
            let next = later.insert((w.of.clone(), w.key.clone()), w.clone());
            // one way of typing it, or the same put there again when two devices met
            if next.is_some_and(|n| (n.peer == w.peer && n.at - w.at <= PAUSE && n.lost == w.lost) || n.value == w.value) { continue; }
            let cell: Cell = if is_title { Cell::Text(w.value.as_str().unwrap_or_default().to_string()) } else { as_cell(&w.value) };
            let now = if is_title { cell == Cell::Text(title.clone()) } else {
                let Some(row) = rows.get(&w.of) else { continue };
                row.get(&w.key).unwrap_or(&Cell::Empty) == &cell
            };
            let words = match (&cell, def["type"].as_str()) {
                (Cell::List(l), Some("relation")) => format!("{} linked {}", l.len(), if l.len() == 1 { "row" } else { "rows" }),
                _ => db::said(&db::from_cell(&cell), &Value::Null).unwrap_or_default(),
            };
            let row = if is_title || of.is_some() { None } else { rows[&w.of].get("name").map(formula::text_of) };
            out.push(json!({ "peer": w.peer, "counter": w.counter, "at": w.at, "mine": w.peer == mine, "title": is_title, "of": w.of, "row": row, "column": def["name"], "text": words, "lost": w.lost, "now": now }));
            if out.len() == MOST { break; }
        }
        Ok(out)
    }

    /// One of them there again; gives the one that stood there, to go back to
    pub(super) fn written_back(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let (of, peer) = (a["of"].as_str().ok_or("no place")?, a["peer"].as_u64().ok_or("no peer")?);
        let counter = a["counter"].as_i64().and_then(|c| i32::try_from(c).ok()).ok_or("no place")?;
        let table = self.row_of(&page).map(|(db, _)| db).or_else(|| self.find(&page).filter(|(_, n)| n.kind == "database").map(|_| page.clone()));
        let is_title = a["title"] == true;
        let id = match &table { Some(db) if !is_title => unhex(db).ok_or("not a page")?, _ => self.sidebar_of(&page)? };
        let d = self.doc_at(&page, id)?;
        let stood = d.writes(Some(of)).map_err(err)?;
        let w = d.put_written(of, peer, counter).map_err(err)?;
        // whom or what its words stood for comes back with them
        let behind = stood.iter().filter(|x| x.key == kinds::beside(&w.key)).find(|x| matches!((as_cell(&x.value), as_cell(&w.value)), (Cell::List(l), t) if l.first() == Some(&t)));
        if let Some(b) = behind { d.put_written(of, b.peer, b.counter).map_err(err)?; }
        self.touched.push(id);
        let linking = table.clone().filter(|_| !is_title).and_then(|db| { let def = self.page_doc(&db).ok()?.schema().remove(&w.key)?; (def["type"] == "relation").then_some((db, def)) });
        if let Some(db) = table.filter(|_| !is_title) { self.rows_changed(&db, &[json!({ "do": "set_cell", "row": of, "prop": w.key })])?; }
        let was = stood.into_iter().find(|x| x.key == w.key && !x.lost);
        // (links stand in both tables)
        if let Some((db, def)) = linking {
            if let Some(mut t) = self.there(&db, &w.key, &def)? { let l = both::ids(Some(&as_cell(&w.value))); self.link_rows(&mut t, of, &l)?; }
        }
        Ok(json!({ "ok": true, "was": was.map(|x| json!({ "peer": x.peer, "counter": x.counter })) }))
    }

    /// A cell written here and on the device with key `device` at once, and then met: for
    /// the window's walk, which has no second device
    pub fn written_at_once(&mut self, db: &str, row: &str, column: &str, here: &Value, device: DeviceKey, there: &Value) -> Result<(), String> {
        let id = unhex(db).ok_or("not a page")?;
        let mut other = Doc::load(id, &device, &self.page_doc(db)?.snapshot().map_err(err)?).map_err(err)?;
        other.set_cell(row, column, &db::to_cell(there)?).map_err(err)?;
        let d = self.page_doc(db)?;
        for v in [&Value::Null, here] { d.set_cell(row, column, &db::to_cell(v)?).map_err(err)?; }
        d.import(&other.missing_since(&d.version()).map_err(err)?).map_err(err)?;
        d.settle().map_err(err)?;
        self.touched.push(id);
        Ok(())
    }
}

fn as_cell(v: &Value) -> Cell { serde_json::from_value(v.clone()).unwrap_or(Cell::Empty) }

#[cfg(test)]
mod tests {
    use super::super::tests::two;
    use super::*;

    fn act(p: &mut Pages, a: Value) -> Value { p.handle(&a).unwrap() }
    fn cell(p: &mut Pages, db: &str, col: &str, v: Value) { act(p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "set_cell", "row": "r1", "prop": col, "value": v }] })); }
    fn seen(p: &mut Pages, page: &str) -> Vec<(String, String, bool, bool)> {
        act(p, json!({ "do": "history", "page": page }))["written"].as_array().unwrap().iter()
            .map(|w| (w["column"].as_str().unwrap().into(), w["text"].as_str().unwrap().into(), w["lost"] == true, w["now"] == true)).collect()
    }
    fn wait() { std::thread::sleep(std::time::Duration::from_millis(1100)); }

    #[test]
    fn a_cell_and_a_title_written_on_two_devices_keep_the_later_and_history_has_the_other() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = act(&mut a, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        act(&mut a, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "t", "def": { "name": "Note", "type": "text" } }, { "do": "add_row", "row": "r1" }] }));
        let row = act(&mut a, json!({ "do": "open_row", "page": db, "row": "r1" }))["id"].as_str().unwrap().to_string();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        // many changes here, then one later there
        for t in ["W", "Wi", "With tiles"] { cell(&mut a, &db, "t", json!(t)); cell(&mut a, &db, "name", json!(t)); }
        act(&mut a, json!({ "do": "edit", "page": db, "edits": [{ "do": "set_title", "title": "Cost" }] }));
        act(&mut a, json!({ "do": "edit", "page": db, "edits": [{ "do": "set_title", "title": "Costs" }] }));
        wait();
        cell(&mut b, &db, "t", json!("With paint"));
        cell(&mut b, &db, "name", json!("Hall"));
        act(&mut b, json!({ "do": "edit", "page": db, "edits": [{ "do": "set_title", "title": "Budget" }] }));
        wait();
        for _ in 0..3 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
        // a device that starts now sees the same
        let mut c = Pages::new(mb.device());
        c.pull(&mb).unwrap();
        for p in [&mut a, &mut b, &mut c] {
            let r = act(p, json!({ "do": "db_read", "page": db }));
            assert_eq!((&r["rows"][0]["cells"]["t"], &r["rows"][0]["cells"]["name"]), (&json!("With paint"), &json!("Hall")));
            assert_eq!(p.find(&db).unwrap().1.title, "Budget");
            assert_eq!(p.find(&row).unwrap().1.title, "Hall", "the row's page has the row's name");
            let of = |x: (&str, &str, bool, bool)| (x.0.to_string(), x.1.to_string(), x.2, x.3);
            let h = seen(p, &row);
            assert_eq!(h.len(), 4, "{h:?}");
            for x in [("Note", "With paint", false, true), ("Note", "With tiles", true, false), ("Name", "Hall", false, true), ("Name", "With tiles", true, false)] { assert!(h.contains(&of(x)), "{x:?} in {h:?}"); }
            let h = seen(p, &db);
            for x in [("Title", "Budget", false, true), ("Title", "Costs", true, false), ("Note", "With tiles", true, false)] { assert!(h.contains(&of(x)), "{x:?} in {h:?}"); }
        }
        // the other is put back, and the first again
        let back = |p: &mut Pages, page: &str, column: &str, text: &str| {
            let l = act(p, json!({ "do": "history", "page": page }))["written"].clone();
            let mut w = l.as_array().unwrap().iter().find(|w| w["column"] == column && w["text"] == text).unwrap().clone();
            w["do"] = json!("history_put_back");
            w["page"] = json!(page);
            let was = act(p, w.clone())["was"].clone();
            w["peer"] = was["peer"].clone();
            w["counter"] = was["counter"].clone();
            w
        };
        let undo = back(&mut a, &row, "Name", "With tiles");
        assert_eq!((a.find(&row).unwrap().1.title, &act(&mut a, json!({ "do": "db_read", "page": db }))["rows"][0]["cells"]["name"]), ("With tiles".to_string(), &json!("With tiles")));
        act(&mut a, undo);
        assert_eq!(a.find(&row).unwrap().1.title, "Hall");
        back(&mut a, &db, "Title", "Costs");
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!(b.find(&db).unwrap().1.title, "Costs");
        assert!(a.handle(&json!({ "do": "history_put_back", "page": row, "of": "r1", "peer": 1, "counter": 0 })).is_err());
    }

    #[test]
    fn an_option_added_on_each_of_two_devices_stays() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = act(&mut a, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        let room = |o: &[&str]| json!({ "name": "Room", "type": "select", "options": o });
        act(&mut a, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "s", "def": room(&["Hall"]) }, { "do": "add_row", "row": "r1" }, { "do": "add_row", "row": "r2" }] }));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        act(&mut a, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "set_column", "column": "s", "def": room(&["Hall", "Bath"]) }, { "do": "set_cell", "row": "r1", "prop": "s", "value": "Bath" }] }));
        act(&mut b, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "set_column", "column": "s", "def": room(&["Hall", "Attic"]) }, { "do": "set_cell", "row": "r2", "prop": "s", "value": "Attic" }] }));
        for _ in 0..3 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
        for p in [&mut a, &mut b] {
            let r = act(p, json!({ "do": "db_read", "page": db }));
            let mut o: Vec<String> = serde_json::from_value(r["columns"].as_array().unwrap().iter().find(|c| c["id"] == "s").unwrap()["options"].clone()).unwrap();
            o.sort();
            assert_eq!(o, ["Attic", "Bath", "Hall"]);
            assert_eq!((&r["rows"][0]["cells"]["s"], &r["rows"][1]["cells"]["s"]), (&json!("Bath"), &json!("Attic")));
        }
    }

    #[test]
    fn who_may_only_read_writes_nothing_when_two_texts_meet() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = act(&mut a, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        act(&mut a, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_row", "row": "r1" }] }));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        for t in ["o", "on", "one"] { cell(&mut a, &db, "name", json!(t)); }
        wait();
        cell(&mut b, &db, "name", json!("two"));
        b.push(&mut mb).unwrap();
        a.push(&mut ma).unwrap();
        b.reads_only = true;
        b.pull(&mb).unwrap();
        assert_eq!(b.push(&mut mb).unwrap(), 0);
        // the one who may write settles it for both
        a.pull(&ma).unwrap();
        assert!(a.push(&mut ma).unwrap() > 0);
        b.pull(&mb).unwrap();
        for p in [&mut a, &mut b] { assert_eq!(act(p, json!({ "do": "db_read", "page": db }))["rows"][0]["cells"]["name"], "two"); }
    }

    #[test]
    fn a_person_put_back_is_that_person_again() {
        let (mut ma, mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = act(&mut a, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        act(&mut a, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "who", "def": { "name": "Who", "type": "text", "as": "people" } }, { "do": "add_row", "row": "r1" }] }));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let (ada, bo) = (json!([{ "id": "a1".repeat(32), "name": "ada" }]), json!([{ "id": "b2".repeat(32), "name": "bo" }]));
        cell(&mut a, &db, "who", ada.clone());
        wait();
        cell(&mut b, &db, "who", bo.clone());
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let who = |p: &mut Pages| act(p, json!({ "do": "db_read", "page": db }))["rows"][0]["with"]["who"].clone();
        assert_eq!(who(&mut b), bo, "the later one stands, with its person");
        let l = act(&mut b, json!({ "do": "history", "page": db }))["written"].clone();
        assert!(l.as_array().unwrap().iter().all(|w| w["column"] == "Who" || w["column"] == "Title"), "what stands behind is no line of its own: {l}");
        let w = l.as_array().unwrap().iter().find(|w| w["text"] == "ada").unwrap().clone();
        let r = act(&mut b, json!({ "do": "history_put_back", "page": db, "of": w["of"], "peer": w["peer"], "counter": w["counter"] }));
        assert_eq!(who(&mut b), ada);
        act(&mut b, json!({ "do": "history_put_back", "page": db, "of": w["of"], "peer": r["was"]["peer"], "counter": r["was"]["counter"] }));
        assert_eq!(who(&mut b), bo);
    }
}
