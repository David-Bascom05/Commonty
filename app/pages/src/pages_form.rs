// Templates for the rows of a table (docs/design/pages.md, Databases): each is a page that
// stands in the table, marked as one, with what a new row has in its cells beside its title.
// A row made of it has those, its name and what is written in it. A version that does not
// know them has a page in the table, and keeps the mark and the cells
use super::*;
use commonty_pages_core::formula::Value as Cell;
use commonty_pages_engine::{CELL, FORM};

/// The one row a template is read as
pub(super) const ROW: &str = "form";
const MOST: usize = 50;
/// The one a new row is made of when none is chosen
const FIRST: &str = "2";
/// The mark of a page that is a template of its own: new pages are made of it
pub(super) const OWN: &str = "page";

pub(super) fn is_own(n: &PageNode) -> bool { n.form.get(FORM).is_some_and(|m| m == OWN) }
pub(super) fn of_rows(n: &PageNode) -> bool { n.form.contains_key(FORM) && !is_own(n) }

/// The rows made of a template (row, template), and the edits with what those give them
type Made = (Vec<(String, String)>, Option<Vec<Value>>);

impl Pages {
    fn form_node(&self, page: &str) -> Option<(String, PageNode, String)> {
        let (section, n, parent) = self.all_nodes().into_iter().find(|(_, n, _)| n.page == page && of_rows(n))?;
        let db = parent.filter(|p| self.find(p).is_some_and(|(_, d)| d.kind == "database"))?;
        Some((section, n, db))
    }

    /// The table a page is a template of
    pub(super) fn form_of(&self, page: &str) -> Option<String> { self.form_node(page).map(|f| f.2) }

    /// A table's templates. Two devices may each have made one the first: one of them is
    pub(super) fn forms(&self, db: &str) -> Vec<Value> {
        let Some((_, n)) = self.find(db) else { return vec![] };
        let l: Vec<&PageNode> = n.children.iter().filter(|c| of_rows(c)).collect();
        let first = l.iter().find(|c| c.form[FORM] == FIRST).map(|c| &c.page);
        l.iter().map(|c| json!({ "id": c.page, "title": c.title, "icon": c.icon, "own": own_icon(&c.own), "first": Some(&c.page) == first })).collect()
    }

    pub(super) fn form_cells(&mut self, db: &str, page: &str) -> Result<BTreeMap<String, Cell>, String> {
        let (_, n, _) = self.form_node(page).filter(|f| f.2 == db).ok_or("no such template")?;
        let has = self.page_doc(db)?.schema();
        let mut out: BTreeMap<String, Cell> = n.form.iter().filter_map(|(k, v)| {
            let col = k.strip_prefix(CELL)?;
            // (what stands beside a column's value has its name and a mark)
            let of = col.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
            has.keys().any(|h| h == of).then_some((col.to_string(), db::to_cell(&serde_json::from_str(v).ok()?).ok()?))
        }).collect();
        out.insert("name".into(), Cell::Text(n.title));
        Ok(out)
    }

    /// A new one, empty
    pub(super) fn form_add(&mut self, a: &Value) -> Result<Value, String> {
        let db = a["page"].as_str().ok_or("no page")?.to_string();
        let (section, _) = self.find(&db).filter(|(_, n)| n.kind == "database").ok_or("not a database")?;
        if self.forms(&db).len() >= MOST { return Err(format!("a table has up to {MOST} templates")); }
        let id = self.add_page(&json!({ "section": section, "parent": db }))?["id"].as_str().ok_or("no page")?.to_string();
        let (_, n) = self.find(&id).ok_or("no page")?;
        self.sidebar(&section)?.set_page(&n.id, FORM, "1").map_err(err)?;
        Ok(json!({ "id": id }))
    }

    /// A cell of a template (`prop`, `value`), or whether it is the first (`first`)
    pub(super) fn form_set(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let (section, n, db) = self.form_node(page).ok_or("no such template")?;
        let mut set: Vec<(String, String, String)> = vec![];
        if let Some(on) = a["first"].as_bool() {
            let (_, d) = self.find(&db).ok_or("no such page")?;
            for c in d.children.iter().filter(|c| of_rows(c)) {
                let is = if on && c.page == page { FIRST } else { "1" };
                if c.form[FORM] != is && (on || c.page == page) { set.push((c.id.clone(), FORM.into(), is.into())); }
            }
        } else {
            let prop = a["prop"].as_str().ok_or("no prop")?;
            if prop == "name" { return Err("a template's name is its title".into()); }
            let def = self.page_doc(&db)?.schema().remove(prop).ok_or("no such column")?;
            if !kinds::typed(&def) { return Err("that column is worked out, not typed".into()); }
            if !kinds::known(&def) { return Err("made by a later version of the app".into()); }
            let new = if def["type"] == "relation" { vec![(prop.to_string(), both::cell(&both::asked(&a["value"])?))] }
                else { match kinds::cells(prop, &def, &a["value"])? { Some(l) => l, None => vec![(prop.to_string(), db::to_cell(&a["value"])?)] } };
            for (col, c) in new { set.push((n.id.clone(), format!("{CELL}{col}"), if matches!(c, Cell::Empty) { String::new() } else { db::from_cell(&c).to_string() })); }
        }
        let sb = self.sidebar(&section)?;
        for (id, key, v) in set { sb.set_page(&id, &key, &v).map_err(err)?; }
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    /// Whether new pages are made of this one (`on`)
    pub(super) fn own_form(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let (section, n) = self.find(page).ok_or("no such page")?;
        if n.kind == "database" || n.kind == rows::ROW || of_rows(&n) { return Err("a template is a page of its own".into()); }
        let sb = self.sidebar(&section)?;
        sb.set_page(&n.id, FORM, if a["on"] == false { "" } else { OWN }).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    /// An empty page becomes a copy of a template, with the pages in it. Its own title stays
    pub(super) fn filled_from(&mut self, a: &Value) -> Result<Value, String> {
        let (page, form) = (a["page"].as_str().ok_or("no page")?, a["form"].as_str().ok_or("no form")?);
        let (section, f) = self.find(form).filter(|(_, f)| is_own(f)).ok_or("no such template")?;
        let (at, n) = self.find(page).ok_or("no such page")?;
        if at != section { return Err("that template is in another section".into()); }
        // (nor into itself, nor into a page that stands in it)
        fn has(n: &PageNode, page: &str) -> bool { n.page == page || n.children.iter().any(|c| has(c, page)) }
        if n.kind == "database" || !n.children.is_empty() || has(&f, page) { return Err("that page is not empty".into()); }
        if self.page_doc(page)?.blocks().iter().any(|b| b.kind != "text" || b.text.iter().any(|s| !s.text.trim().is_empty())) { return Err("that page is not empty".into()); }
        self.copy_into(form, page)?;
        Ok(json!({ "ok": true }))
    }

    /// The edits with what a template gives its rows, right behind the row's own: what is
    /// asked for besides holds. And the rows whose pages are to be made of one
    pub(super) fn form_edits(&mut self, db: &str, edits: &[Value]) -> Result<Made, String> {
        if !edits.iter().any(|e| e["do"] == "add_row" && e["form"].is_string()) { return Ok((vec![], None)); }
        let schema = self.page_doc(db)?.schema();
        let (mut made, mut out) = (vec![], vec![]);
        for e in edits {
            out.push(e.clone());
            let (Some("add_row"), Some(form)) = (e["do"].as_str(), e["form"].as_str()) else { continue };
            let row = e["row"].as_str().ok_or("no row")?;
            let mut cells = self.form_cells(db, form)?;
            // as the window writes them
            let with = kinds::read(&mut cells, &schema);
            for (prop, c) in &cells {
                let v = with.get(prop).cloned().unwrap_or_else(|| db::from_cell(c));
                let typed = schema.get(prop).is_some_and(|d| kinds::known(d) && kinds::typed(d));
                if typed && !v.is_null() && v != "" { out.push(json!({ "do": "set_cell", "row": row, "prop": prop, "value": v })); }
            }
            made.push((row.to_string(), form.to_string()));
        }
        Ok((made, Some(out)))
    }

    /// The page of a row made of a template: a copy of what is written in it
    pub(super) fn form_page(&mut self, db: &str, row: &str, form: &str) -> Result<(), String> {
        let page = rows::page_of(db, row);
        if self.every_page().iter().any(|(p, _)| *p == page) { return Ok(()); }
        self.copy_of(form, Some(&page))?;
        let name = self.page_doc(db)?.rows().remove(row).and_then(|c| c.get("name").map(commonty_pages_core::formula::text_of)).unwrap_or_default();
        self.set_title_of(&page, &name)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::two;
    use super::*;

    fn act(p: &mut Pages, a: Value) -> Value { p.handle(&a).unwrap() }
    fn id(v: Value) -> String { v["id"].as_str().unwrap().to_string() }
    fn table(p: &mut Pages) -> String {
        let db = id(act(p, json!({ "do": "add_page", "section": "private", "kind": "database" })));
        act(p, json!({ "do": "db_edit", "page": db, "edits": [
            { "do": "add_column", "column": "n", "def": { "name": "Cost", "type": "number" } },
            { "do": "add_column", "column": "d", "def": { "name": "Due", "type": "date" } },
            { "do": "add_column", "column": "t", "def": { "name": "Tags", "type": "text", "as": "choices", "options": ["red", "blue"] } },
            { "do": "add_column", "column": "f", "def": { "name": "Twice", "type": "formula", "formula": "prop(\"n\") * 2" } }] }));
        db
    }
    fn template(p: &mut Pages, db: &str) -> String {
        let f = id(act(p, json!({ "do": "form_add", "page": db })));
        act(p, json!({ "do": "edit", "page": f, "edits": [{ "do": "set_title", "title": "Bug" }] }));
        let b = act(p, json!({ "do": "read", "page": f }))["blocks"][0]["id"].clone();
        act(p, json!({ "do": "edit", "page": f, "edits": [{ "do": "set_text", "block": b, "text": "Steps to see it" }] }));
        for (prop, value) in [("n", json!(5)), ("d", json!({ "date": 86_400_000 })), ("t", json!(["red", "blue"]))] { act(p, json!({ "do": "form_set", "page": f, "prop": prop, "value": value })); }
        f
    }
    fn row(p: &mut Pages, db: &str, r: &str) -> Value { act(p, json!({ "do": "db_read", "page": db, "row": r }))["rows"][0]["cells"].clone() }

    #[test]
    fn a_row_made_of_a_template_has_its_cells_and_its_words() {
        let mut p = Pages::new([7; 32]);
        let db = table(&mut p);
        let f = template(&mut p, &db);
        // it is no row, and is read as one
        let r = act(&mut p, json!({ "do": "db_read", "page": db }));
        assert_eq!((r["rows"].as_array().unwrap().len(), &r["forms"][0]["title"], &r["forms"][0]["first"]), (0, &json!("Bug"), &json!(false)));
        let own = act(&mut p, json!({ "do": "db_read", "page": db, "form": f }));
        assert_eq!((&own["rows"][0]["cells"]["n"], &own["rows"][0]["cells"]["t"], &own["rows"][0]["cells"]["f"]), (&json!(5.0), &json!(["red", "blue"]), &json!(10.0)));
        assert_eq!(act(&mut p, json!({ "do": "read", "page": f }))["form"], json!({ "db": db }));
        // what is asked for besides holds
        act(&mut p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_row", "row": "r1", "form": f }, { "do": "set_cell", "row": "r1", "prop": "n", "value": 7 }] }));
        let c = row(&mut p, &db, "r1");
        assert_eq!((&c["name"], &c["n"], &c["d"], &c["t"]), (&json!("Bug"), &json!(7.0), &json!({ "date": 86_400_000 }), &json!(["red", "blue"])));
        let page = id(act(&mut p, json!({ "do": "open_row", "page": db, "row": "r1" })));
        let read = act(&mut p, json!({ "do": "read", "page": page }));
        assert_eq!((&read["title"], &read["blocks"][0]["text"], &read["row"]["id"], read.get("form")), (&json!("Bug"), &json!("Steps to see it"), &json!("r1"), None));
        // the row is its own: another name there leaves the template
        act(&mut p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "Crash" }] }));
        assert_eq!((row(&mut p, &db, "r1")["name"].clone(), act(&mut p, json!({ "do": "db_read", "page": db }))["forms"][0]["title"].clone()), (json!("Crash"), json!("Bug")));
        // a copy of the table has its own
        let copy = id(act(&mut p, json!({ "do": "duplicate", "page": db })));
        let theirs = act(&mut p, json!({ "do": "db_read", "page": copy }))["forms"][0]["id"].clone();
        assert_ne!(theirs, json!(f));
        act(&mut p, json!({ "do": "db_edit", "page": copy, "edits": [{ "do": "add_row", "row": "r9", "form": theirs }] }));
        assert_eq!(row(&mut p, &copy, "r9")["n"], json!(5.0));
        // a deleted one is none; a page is none; a worked-out column holds nothing
        assert!(p.handle(&json!({ "do": "form_set", "page": f, "prop": "f", "value": 1 })).is_err());
        assert!(p.handle(&json!({ "do": "form_set", "page": page, "prop": "n", "value": 1 })).is_err());
        act(&mut p, json!({ "do": "delete_page", "page": f }));
        assert_eq!(act(&mut p, json!({ "do": "db_read", "page": db }))["forms"], json!([]));
        assert!(p.handle(&json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_row", "row": "r2", "form": f }] })).is_err());
    }

    #[test]
    fn two_devices_change_two_cells_of_a_template_and_one_is_the_first() {
        let (mut ma, mut mb, _files) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let mut meet = |a: &mut Pages, b: &mut Pages| { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        let db = table(&mut a);
        let (f, g) = (template(&mut a, &db), template(&mut a, &db));
        meet(&mut a, &mut b);
        act(&mut a, json!({ "do": "form_set", "page": f, "prop": "n", "value": 1 }));
        act(&mut b, json!({ "do": "form_set", "page": f, "prop": "t", "value": ["red"] }));
        act(&mut a, json!({ "do": "form_set", "page": f, "first": true }));
        act(&mut b, json!({ "do": "form_set", "page": g, "first": true }));
        meet(&mut a, &mut b);
        for p in [&mut a, &mut b] {
            let c = act(p, json!({ "do": "db_read", "page": db, "form": f }))["rows"][0]["cells"].clone();
            assert_eq!((&c["n"], &c["t"]), (&json!(1.0), &json!(["red"])));
            let l = act(p, json!({ "do": "db_read", "page": db }))["forms"].clone();
            assert_eq!(l.as_array().unwrap().iter().filter(|x| x["first"] == true).count(), 1);
        }
        act(&mut a, json!({ "do": "form_set", "page": g, "first": true }));
        assert_eq!(act(&mut a, json!({ "do": "db_read", "page": db }))["forms"][1]["first"], true);
        act(&mut a, json!({ "do": "form_set", "page": g, "first": false }));
        assert!(act(&mut a, json!({ "do": "db_read", "page": db }))["forms"].as_array().unwrap().iter().all(|x| x["first"] == false));
    }

    #[test]
    fn a_page_is_a_template_of_its_own() {
        let mut p = Pages::new([7; 32]);
        let new = |p: &mut Pages, parent: Value| id(act(p, json!({ "do": "add_page", "section": "private", "parent": parent })));
        let f = new(&mut p, Value::Null);
        let b = act(&mut p, json!({ "do": "read", "page": f }))["blocks"][0]["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": f, "edits": [{ "do": "set_title", "title": "Meeting" }, { "do": "set_type", "block": b, "type": "h1" }, { "do": "set_text", "block": b, "text": "Agenda" }, { "do": "add_block", "after": b, "new": "n", "type": "todo" }, { "do": "set_text", "block": "n", "text": "Notes" }] }));
        new(&mut p, json!(f));
        let empty = new(&mut p, Value::Null);
        assert!(p.handle(&json!({ "do": "from_form", "page": empty, "form": f })).is_err(), "it is no template yet");
        act(&mut p, json!({ "do": "own_form", "page": f }));
        let of = |p: &mut Pages, id: &str| act(p, json!({ "do": "open" }))["tree"].as_array().unwrap().iter().find(|n| n["id"] == *id).unwrap().clone();
        assert_eq!((of(&mut p, &f)["template"].clone(), of(&mut p, &f)["form"].clone()), (json!(true), json!(false)));
        act(&mut p, json!({ "do": "from_form", "page": empty, "form": f }));
        let r = act(&mut p, json!({ "do": "read", "page": empty }));
        assert_eq!((&r["title"], &r["blocks"][0]["type"], &r["blocks"][0]["text"], &r["blocks"][1]["type"]), (&json!("Meeting"), &json!("h1"), &json!("Agenda"), &json!("todo")));
        // a page in it comes along as one of the new page's own, and no copy is a template
        let t = act(&mut p, json!({ "do": "open" }))["tree"].as_array().unwrap().clone();
        let inside: Vec<_> = t.iter().filter(|n| n["parent"] == json!(empty)).collect();
        assert_eq!((inside.len(), of(&mut p, &empty)["template"].clone()), (1, json!(false)));
        let copy = id(act(&mut p, json!({ "do": "duplicate", "page": f })));
        assert_eq!(of(&mut p, &copy)["template"], false);
        // what is written is never written over, and a template does not go into itself
        assert!(p.handle(&json!({ "do": "from_form", "page": empty, "form": f })).is_err());
        let within = new(&mut p, json!(f));
        assert!(p.handle(&json!({ "do": "from_form", "page": within, "form": f })).is_err());
        act(&mut p, json!({ "do": "own_form", "page": f, "on": false }));
        assert_eq!(of(&mut p, &f)["template"], false);
        // a table's templates stay the table's
        let db = table(&mut p);
        let row = template(&mut p, &db);
        assert!(p.handle(&json!({ "do": "own_form", "page": row })).is_err() && p.handle(&json!({ "do": "own_form", "page": db })).is_err());
    }
}
