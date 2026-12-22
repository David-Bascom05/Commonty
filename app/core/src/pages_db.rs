// Databases in Pages (docs/design/pages.md, Databases): a page of kind
// "database" is a document of rows, a schema of columns and saved views. The
// window reads it through `db_read` (the rows as the view orders them, formula
// columns computed here) and changes it through `db_edit`. Values cross as
// plain JSON: text, number, true/false, null, `{"date": ms}` and lists.
use super::*;
use commonty_pages_core::formula::{self, Expr, Value as Cell};
use commonty_pages_core::view::{self, Sort, View};

/// Where a database stops: rows, columns and the longest text in a cell
pub const MAX_ROWS: usize = 50_000;
pub const MAX_COLUMNS: usize = 100;
pub const MAX_CELL: usize = 10_000;
const TYPES: &[&str] = &["text", "number", "checkbox", "select", "date", "formula"];

pub fn to_cell(v: &Value) -> Result<Cell, String> {
    Ok(match v {
        Value::Null => Cell::Empty,
        Value::Bool(b) => Cell::Bool(*b),
        Value::Number(n) => Cell::Num(n.as_f64().ok_or("not a number")?),
        Value::String(t) => {
            if t.len() > MAX_CELL { return Err("that cell is too long".into()); }
            Cell::Text(t.clone())
        }
        Value::Object(o) => match o.get("date").and_then(Value::as_i64) {
            Some(ms) if o.len() == 1 => Cell::Date(ms),
            _ => return Err("not a cell".into()),
        },
        Value::Array(l) => {
            if l.len() > 100 { return Err("that list is too long".into()); }
            Cell::List(l.iter().map(to_cell).collect::<Result<_, _>>()?)
        }
    })
}

pub fn from_cell(c: &Cell) -> Value {
    match c {
        Cell::Empty => Value::Null,
        Cell::Bool(b) => json!(b),
        Cell::Num(n) if n.is_finite() => json!(n),
        Cell::Num(_) => Value::Null,
        Cell::Text(t) => json!(t),
        Cell::Date(ms) => json!({ "date": ms }),
        Cell::List(l) => Value::Array(l.iter().map(from_cell).collect()),
    }
}

fn column_ok(def: &Value) -> Result<(), String> {
    let kind = def["type"].as_str().ok_or("a column has a type")?;
    if !TYPES.contains(&kind) { return Err("not a column type".into()); }
    let name = def["name"].as_str().ok_or("a column has a name")?;
    if name.is_empty() || name.chars().count() > 80 { return Err("a column's name is 1 to 80 characters".into()); }
    if kind == "formula" {
        let src = def["formula"].as_str().ok_or("a formula column has a formula")?;
        formula::parse(src).map_err(|e| format!("formula: {e:?}"))?;
    }
    if kind == "select" && def["options"].as_array().is_some_and(|o| o.len() > 100 || o.iter().any(|x| x.as_str().is_none_or(|s| s.len() > 80))) {
        return Err("a select has up to 100 short options".into());
    }
    Ok(())
}

// ids the window makes (rows) and columns: short, plain
fn id_ok(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("not an id".into());
    }
    Ok(())
}

impl Pages {
    fn database(&mut self, page: &str) -> Result<&mut Doc, String> {
        match self.find(page) {
            Some((_, n)) if n.kind == "database" => {}
            Some(_) => return Err("not a database".into()),
            None => return Err("no such page".into()),
        }
        self.page_doc(page)
    }

    pub(super) fn db_read(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let (title, icon) = { let (_, n) = self.find(&page).ok_or("no such page")?; (n.title, n.icon) };
        self.last = Some(page.clone());
        let d = self.database(&page)?;
        let schema = d.schema();
        let order = d.order();
        let rows = d.rows();
        let mut values: BTreeMap<String, BTreeMap<String, Cell>> = rows.into_iter().collect();
        // formula columns, computed here from each row's other cells
        let formulas: BTreeMap<String, Expr> = schema.iter()
            .filter(|(_, def)| def["type"] == "formula")
            .filter_map(|(k, def)| formula::parse(def["formula"].as_str()?).ok().map(|e| (k.clone(), e)))
            .collect();
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64);
        for cells in values.values_mut() {
            let mut out = vec![];
            for k in formulas.keys() {
                let v = formula::evaluate_property(k, &formula::Row { values: cells, formulas: &formulas, now_ms }).unwrap_or(Cell::Empty);
                out.push((k.clone(), v));
            }
            cells.extend(out);
        }
        // the view asked for: a sort, and text every row must contain
        let mut v = View::default();
        if let Some(prop) = a["sort"]["prop"].as_str() {
            v.sorts.push(Sort { prop: prop.to_string(), descending: a["sort"]["descending"].as_bool().unwrap_or(false) });
        }
        if let Some(text) = a["find"].as_str().filter(|t| !t.is_empty()) {
            if text.chars().count() > 200 { return Err("that search is too long".into()); }
            v.filter = Some(view::Filter::Any { of: schema.keys().map(|k| view::Filter::Contains { prop: k.clone(), text: text.to_string() }).collect() });
        }
        if let Some(g) = a["group"].as_str() {
            if !schema.contains_key(g) { return Err("no such column".into()); }
            v.group_by = Some(g.to_string());
        }
        let groups = view::compute(&values, &order, &v);
        let grouped: Vec<Value> = if v.group_by.is_some() {
            groups.iter().map(|g| json!({ "key": from_cell(&g.key), "rows": g.rows })).collect()
        } else { vec![] };
        let ids: Vec<&String> = groups.iter().flat_map(|g| g.rows.iter()).collect();
        let rows: Vec<Value> = ids.iter().map(|id| json!({
            "id": id,
            "cells": values[*id].iter().map(|(k, c)| (k.clone(), from_cell(c))).collect::<serde_json::Map<_, _>>(),
        })).collect();
        let mut columns: Vec<Value> = schema.iter().map(|(k, def)| {
            let mut c = def.clone();
            c["id"] = json!(k);
            c
        }).collect();
        // the Name column first, the rest in the order they were made (ids sort by time)
        columns.sort_by_key(|c| (c["id"] != "name", c["id"].as_str().unwrap_or_default().to_string()));
        Ok(json!({ "title": title, "icon": icon, "columns": columns, "rows": rows, "groups": grouped }))
    }

    pub(super) fn db_edit(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let edits = a["edits"].as_array().ok_or("no edits")?;
        if edits.len() > MAX_EDITS { return Err("too many edits".into()); }
        let id = unhex(&page).ok_or("not a page")?;
        for e in edits {
            let s = |k: &str| e[k].as_str().ok_or_else(|| format!("no {k}"));
            let d = self.database(&page)?;
            match e["do"].as_str() {
                Some("add_row") => {
                    let row = s("row")?;
                    id_ok(row)?;
                    if d.order().len() >= MAX_ROWS { return Err("that database is full".into()); }
                    d.add_row(row, usize::MAX).map_err(err)?;
                }
                Some("delete_row") => d.delete_row(s("row")?).map_err(err)?,
                Some("set_cell") => {
                    let prop = s("prop")?;
                    let def = d.schema().get(prop).cloned().ok_or("no such column")?;
                    if def["type"] == "formula" { return Err("a formula column is worked out, not typed".into()); }
                    let cell = to_cell(&e["value"])?;
                    d.set_cell(s("row")?, prop, &cell).map_err(err)?;
                }
                Some("add_column") => {
                    let col = s("column")?;
                    id_ok(col)?;
                    column_ok(&e["def"])?;
                    if d.schema().len() >= MAX_COLUMNS { return Err("too many columns".into()); }
                    if d.schema().contains_key(col) { return Err("that column exists".into()); }
                    d.set_schema(col, &e["def"]).map_err(err)?;
                }
                Some("set_column") => {
                    let col = s("column")?;
                    if !d.schema().contains_key(col) { return Err("no such column".into()); }
                    column_ok(&e["def"])?;
                    d.set_schema(col, &e["def"]).map_err(err)?;
                }
                Some("remove_column") => {
                    let col = s("column")?;
                    // the first column stays: a row is known by its name
                    if col == "name" { return Err("the Name column stays".into()); }
                    d.remove_schema(col).map_err(err)?;
                }
                _ => return Err("unknown edit".into()),
            }
        }
        self.touched.push(id);
        Ok(json!({ "ok": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (Pages, String) {
        let mut p = Pages::new([7; 32]);
        let page = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        (p, page)
    }
    fn edit(p: &mut Pages, page: &str, edits: Value) -> Result<Value, String> {
        p.handle(&json!({ "do": "db_edit", "page": page, "edits": edits }))
    }
    fn names(p: &mut Pages, page: &str, extra: Value) -> Vec<String> {
        let mut a = json!({ "do": "db_read", "page": page });
        for (k, v) in extra.as_object().unwrap() { a[k] = v.clone(); }
        p.handle(&a).unwrap()["rows"].as_array().unwrap().iter().map(|r| r["cells"]["name"].as_str().unwrap_or("").to_string()).collect()
    }

    #[test]
    fn rows_cells_and_a_table_that_sorts_and_finds() {
        let (mut p, page) = db();
        edit(&mut p, &page, json!([
            { "do": "add_column", "column": "c1", "def": { "name": "Cost", "type": "number" } },
            { "do": "add_row", "row": "r1" }, { "do": "add_row", "row": "r2" }, { "do": "add_row", "row": "r3" },
            { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" }, { "do": "set_cell", "row": "r1", "prop": "c1", "value": 300 },
            { "do": "set_cell", "row": "r2", "prop": "name", "value": "Paint" }, { "do": "set_cell", "row": "r2", "prop": "c1", "value": 40 },
            { "do": "set_cell", "row": "r3", "prop": "name", "value": "Sink" },
        ])).unwrap();
        assert_eq!(names(&mut p, &page, json!({})), ["Tiles", "Paint", "Sink"]);
        assert_eq!(names(&mut p, &page, json!({ "sort": { "prop": "c1" } })), ["Paint", "Tiles", "Sink"]);
        assert_eq!(names(&mut p, &page, json!({ "sort": { "prop": "c1", "descending": true } })), ["Tiles", "Paint", "Sink"]);
        assert_eq!(names(&mut p, &page, json!({ "find": "pai" })), ["Paint"]);
        let r = p.handle(&json!({ "do": "db_read", "page": page })).unwrap();
        assert_eq!(r["columns"][0]["id"], "name");
        edit(&mut p, &page, json!([{ "do": "delete_row", "row": "r2" }])).unwrap();
        assert_eq!(names(&mut p, &page, json!({})), ["Tiles", "Sink"]);
    }

    #[test]
    fn a_board_groups_by_a_column() {
        let (mut p, page) = db();
        edit(&mut p, &page, json!([
            { "do": "add_column", "column": "s", "def": { "name": "Status", "type": "select", "options": ["todo", "done"] } },
            { "do": "add_row", "row": "r1" }, { "do": "add_row", "row": "r2" }, { "do": "add_row", "row": "r3" },
            { "do": "set_cell", "row": "r1", "prop": "s", "value": "todo" }, { "do": "set_cell", "row": "r2", "prop": "s", "value": "done" },
            { "do": "set_cell", "row": "r3", "prop": "s", "value": "todo" },
        ])).unwrap();
        let r = p.handle(&json!({ "do": "db_read", "page": page, "group": "s" })).unwrap();
        let g = r["groups"].as_array().unwrap();
        let rows = |k: &str| g.iter().find(|x| x["key"] == k).unwrap()["rows"].clone();
        assert_eq!(rows("todo"), json!(["r1", "r3"]));
        assert_eq!(rows("done"), json!(["r2"]));
        assert!(p.handle(&json!({ "do": "db_read", "page": page, "group": "nope" })).is_err());
        assert!(p.handle(&json!({ "do": "db_read", "page": page })).unwrap()["groups"].as_array().unwrap().is_empty());
    }

    #[test]
    fn formula_columns_are_worked_out() {
        let (mut p, page) = db();
        edit(&mut p, &page, json!([
            { "do": "add_column", "column": "a", "def": { "name": "A", "type": "number" } },
            { "do": "add_column", "column": "f", "def": { "name": "Double", "type": "formula", "formula": "prop(\"a\") * 2" } },
            { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "a", "value": 21 },
        ])).unwrap();
        let r = p.handle(&json!({ "do": "db_read", "page": page })).unwrap();
        assert_eq!(r["rows"][0]["cells"]["f"], 42.0);
        // a formula's cell is never typed, and a bad formula never saved
        assert!(edit(&mut p, &page, json!([{ "do": "set_cell", "row": "r1", "prop": "f", "value": 1 }])).is_err());
        assert!(edit(&mut p, &page, json!([{ "do": "add_column", "column": "g", "def": { "name": "G", "type": "formula", "formula": "1 +" } }])).is_err());
    }

    #[test]
    fn what_a_database_refuses() {
        let (mut p, page) = db();
        let note = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        assert!(p.handle(&json!({ "do": "db_read", "page": note })).is_err(), "a note is not a database");
        for bad in [
            json!({ "do": "add_row", "row": "../x" }), json!({ "do": "add_row", "row": "" }),
            json!({ "do": "set_cell", "row": "nope", "prop": "name", "value": "x" }),
            json!({ "do": "set_cell", "row": "r", "prop": "nope", "value": "x" }),
            json!({ "do": "add_column", "column": "x", "def": { "name": "X", "type": "script" } }),
            json!({ "do": "add_column", "column": "x", "def": { "name": "", "type": "text" } }),
            json!({ "do": "add_column", "column": "name", "def": { "name": "N", "type": "text" } }),
            json!({ "do": "remove_column", "column": "name" }),
        ] {
            assert!(edit(&mut p, &page, json!([bad.clone()])).is_err(), "{bad}");
        }
        edit(&mut p, &page, json!([{ "do": "add_row", "row": "r" }])).unwrap();
        assert!(edit(&mut p, &page, json!([{ "do": "add_row", "row": "r" }])).is_err(), "a row id once");
        assert!(edit(&mut p, &page, json!([{ "do": "set_cell", "row": "r", "prop": "name", "value": "x".repeat(MAX_CELL + 1) }])).is_err());
        assert!(edit(&mut p, &page, json!([{ "do": "set_cell", "row": "r", "prop": "name", "value": { "date": 1, "x": 2 } }])).is_err());
        assert!(p.handle(&json!({ "do": "db_read", "page": page, "find": "x".repeat(201) })).is_err());
    }

    #[test]
    fn cells_round_trip() {
        for v in [json!(null), json!(true), json!(2.5), json!("t"), json!({ "date": 1_700_000_000_000i64 }), json!(["a", 1.0])] {
            assert_eq!(from_cell(&to_cell(&v).unwrap()), v);
        }
    }

    #[test]
    fn a_database_reaches_another_device_as_a_database() {
        use std::cell::RefCell;
        use std::rc::Rc;
        struct Mem(Rc<RefCell<BTreeMap<String, Vec<u8>>>>, ed25519_dalek::SigningKey);
        impl Objects for Mem {
            fn list(&self, prefix: &str) -> Vec<String> { self.0.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect() }
            fn get(&self, path: &str) -> Result<Vec<u8>, String> { self.0.borrow().get(path).cloned().ok_or("none".into()) }
            fn put(&mut self, path: &str, b: &[u8]) -> Result<(), String> { self.0.borrow_mut().insert(path.into(), b.to_vec()); Ok(()) }
            fn sign(&self, m: &[u8]) -> [u8; 64] { ed25519_dalek::Signer::sign(&self.1, m).to_bytes() }
            fn device(&self) -> DeviceKey { self.1.verifying_key().to_bytes() }
            fn member(&self, _: &DeviceKey) -> bool { true }
        }
        let files: Rc<RefCell<BTreeMap<String, Vec<u8>>>> = Default::default();
        let (mut ma, mb) = (Mem(files.clone(), ed25519_dalek::SigningKey::from_bytes(&[1; 32])), Mem(files.clone(), ed25519_dalek::SigningKey::from_bytes(&[2; 32])));
        let mut a = Pages::new(ma.device());
        let page = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut a, &page, json!([{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "from a" }])).unwrap();
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(b.refused(), 0, "the database's updates pass the check as a database");
        assert_eq!(names(&mut b, &page, json!({})), ["from a"]);
    }
}
