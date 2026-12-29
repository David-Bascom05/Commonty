// Databases in Pages (docs/design/pages.md, Databases): a page of kind
// "database" is a document of rows, a schema of columns and saved views. The
// window reads it through `db_read` (the rows as the view orders them, formula
// columns computed here) and changes it through `db_edit`. Values cross as
// plain JSON: text, number, true/false, null, `{"date": ms}` and lists.
use super::*;
use commonty_pages_core::formula::{self, Expr, Value as Cell};
use commonty_pages_core::view::{self, Filter, Sort, View};

/// Where a database stops: rows, columns and the longest text in a cell
// another database's rows and their order, as a relation reads them
type Related = (BTreeMap<String, BTreeMap<String, Cell>>, Vec<String>);

pub const MAX_ROWS: usize = 50_000;
pub const MAX_COLUMNS: usize = 100;
pub const MAX_CELL: usize = 10_000;
pub(super) const TYPES: &[&str] = &["text", "number", "checkbox", "select", "date", "formula", "relation", "rollup"];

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

/// A cell in words, for a document that has no table; nothing for an empty one
pub fn said(v: &Value, options: &Value) -> Option<String> {
    let t = match v {
        Value::Bool(b) => if *b { "yes".into() } else { "no".into() },
        Value::Array(l) => l.iter().filter_map(|x| {
            // a relation holds ids: the name of what each points at
            let named = options.as_array().into_iter().flatten().find(|o| o["id"] == *x);
            named.map_or_else(|| said(x, &Value::Null), |o| o["name"].as_str().map(str::to_string))
        }).collect::<Vec<_>>().join(", "),
        Value::Object(_) => {
            let (y, m, d) = formula::civil_from_days(v["date"].as_i64()?.div_euclid(86_400_000));
            format!("{y:04}-{m:02}-{d:02}")
        }
        v => formula::text_of(&to_cell(v).ok()?),
    };
    (!t.is_empty()).then_some(t)
}

pub(super) fn column_ok(def: &Value) -> Result<(), String> {
    let kind = def["type"].as_str().ok_or("a column has a type")?;
    if def.to_string().len() > crate::pages::MAX_TEXT { return Err("that column's settings are too long".into()); }
    if !TYPES.contains(&kind) { return Err("not a column type".into()); }
    let name = def["name"].as_str().ok_or("a column has a name")?;
    if name.is_empty() || name.chars().count() > 80 { return Err("a column's name is 1 to 80 characters".into()); }
    if kind == "formula" {
        let src = def["formula"].as_str().ok_or("a formula column has a formula")?;
        formula::parse(src).map_err(|e| format!("formula: {e:?}"))?;
    }
    if kind == "relation" && def["target"].as_str().is_none_or(|t| unhex(t).is_none()) {
        return Err("a relation points at a database".into());
    }
    if kind == "relation" && !def[both::BACK].is_null() { id_ok(def[both::BACK].as_str().ok_or("not a column")?)?; }
    if kind == "rollup" {
        if def["relation"].as_str().is_none() || def["prop"].as_str().is_none() { return Err("a rollup names a relation and a column".into()); }
        if !def["fn"].as_str().is_some_and(|f| both::WAYS.contains(&f)) { return Err("not a way to sum linked rows".into()); }
    }
    if !kinds::known(def) { return Err("not a column type".into()); }
    kinds::shown_ok(def)?;
    kinds::own_ok(def)?;
    kinds::options_ok(def)
}

// a rollup reads a relation of this database
fn check_links(def: &Value, schema: &BTreeMap<String, Value>) -> Result<(), String> {
    if def["type"] == "rollup" && !schema.get(def["relation"].as_str().unwrap_or_default()).is_some_and(|d| d["type"] == "relation") {
        return Err("a rollup reads one of this database's relations".into());
    }
    Ok(())
}

// ids the window makes (rows) and columns: short, plain
pub(super) fn id_ok(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("not an id".into());
    }
    Ok(())
}

// no column's id (`id_ok`): marks a row that is shown whatever the filter
const ALSO: &str = "*also";
const LATER: &str = "a newer version of the app made that column: update to change it";
const MAX_FILTERS: usize = 50;
// groups of conditions in groups
const MAX_DEEP: usize = 5;

// The window's conditions (filter.js), all of which hold. One on a column that is
// not there, as another device just deleted it, holds nothing back
// `stored`: they stand in the document, where another version may have put one that
// is not known here: that one is left out
fn filters(asked: &Value, schema: &BTreeMap<String, Value>, stored: bool) -> Result<Vec<Filter>, String> { filters_in(asked, schema, stored, MAX_DEEP) }
fn filters_in(asked: &Value, schema: &BTreeMap<String, Value>, stored: bool, deep: usize) -> Result<Vec<Filter>, String> {
    let asked = asked.as_array().map_or(&[][..], |l| l);
    if asked.len() > MAX_FILTERS { return Err("too many filters".into()); }
    let mut out = vec![];
    for f in asked {
        let prop = f["prop"].as_str().ok_or("a filter names a column")?.to_string();
        // a group of them: one of those in it is enough, or all hold
        if f["of"].is_array() {
            if deep == 0 { if stored { continue; } return Err("too many groups in groups".into()); }
            let of = filters_in(&f["of"], schema, stored, deep - 1)?;
            if of.is_empty() { continue; }
            match f["how"].as_str() { Some("any") => out.push(Filter::Any { of }), Some("all") => out.push(Filter::All { of }), _ if stored => {} _ => return Err("not a filter".into()) }
            continue;
        }
        if !schema.contains_key(&prop) { continue; }
        let one = || -> Result<Filter, String> { let value = to_cell(&f["value"])?; Ok(match f["how"].as_str() {
            Some("has") => Filter::Contains { prop, text: f["value"].as_str().ok_or("a filter's words")?.to_string() },
            Some("is") => Filter::Is { prop, value },
            Some("not") => Filter::IsNot { prop, value },
            Some("above") => Filter::Above { prop, value },
            Some("below") => Filter::Below { prop, value },
            Some("empty") => Filter::Empty { prop },
            Some("filled") => Filter::NotEmpty { prop },
            Some("on") => Filter::Is { prop, value: Cell::Bool(true) },
            Some("off") => Filter::IsNot { prop, value: Cell::Bool(true) },
            _ => return Err("not a filter".into()),
        }) };
        match one() { Ok(f) => out.push(f), Err(_) if stored => {} Err(e) => return Err(e) }
    }
    Ok(out)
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

    // what was deleted in a table: rows by their name, columns
    pub(super) fn db_deleted(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let gone = self.database(page)?.gone_rows();
        let rows: Vec<Value> = gone.iter().map(|(id, r)| json!({ "id": id, "name": r.get("name").map(formula::text_of).unwrap_or_else(|| self.title_of_row(page, id)) })).collect();
        let d = self.database(page)?;
        let columns: Vec<Value> = d.gone_schema().iter().map(|(id, c)| json!({ "id": id, "name": c["name"], "type": c["type"] })).collect();
        Ok(json!({ "rows": rows, "columns": columns }))
    }

    pub(super) fn db_read(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let PageNode { title, icon, own, look, .. } = self.find(&page).ok_or("no such page")?.1;
        // (one that stands in a page is not the page looked at)
        if a["inside"] != true { self.last = Some(page.clone()); }
        let (schema, order, rows, deleted, views) = { let d = self.database(&page)?; (d.schema(), d.order(), d.rows(), d.gone_rows().len() + d.gone_schema().len(), views::list(d)) };
        // one of its views asked for (null: the first): its sort and the rest are the document's
        let on = a.get("view").map(|id| views.iter().find(|v| v["id"] == *id).unwrap_or(&views[0]).clone());
        let mut values: BTreeMap<String, BTreeMap<String, Cell>> = rows.into_iter().collect();
        // a template is read as if it were a row
        let mut order = order;
        if let Some(f) = a["form"].as_str() { order = vec![form::ROW.into()]; values = BTreeMap::from([(form::ROW.to_string(), self.form_cells(&page, f)?)]); }
        // relations: what each points at, for the cells' choices and the rollups
        let mut targets: BTreeMap<String, Related> = BTreeMap::new();
        let mut options = serde_json::Map::new();
        for (k, def) in schema.iter().filter(|(_, d)| d["type"] == "relation") {
            let t = def["target"].as_str().unwrap_or_default().to_string();
            let Ok(d) = self.database(&t) else { options.insert(k.clone(), json!([])); continue };
            let (rows, order) = (d.rows(), d.order());
            if let Some(p) = self.pair(&page, k, def) { both::joined(&mut values, k, &rows, &order, &p.col); }
            options.insert(k.clone(), json!(order.iter().filter_map(|id| rows.get(id).map(|r| json!({ "id": id, "name": r.get("name").map(formula::text_of).unwrap_or_default() }))).collect::<Vec<_>>()));
            targets.insert(k.clone(), (rows, order));
        }
        let mut with: BTreeMap<String, serde_json::Map<String, Value>> = values.iter_mut().map(|(id, cells)| (id.clone(), kinds::read(cells, &schema))).collect();
        // (a template of a row was never one)
        if a["form"].is_null() { self.stamp(&page, &schema, &mut values, &mut with, a["ahead"].as_i64().unwrap_or(0).clamp(-86_400, 86_400))?; }
        // rollups, from each row's related rows; then formulas, which may read them
        for cells in values.values_mut() {
            for (k, def) in schema.iter().filter(|(_, d)| d["type"] == "rollup") {
                let rel = def["relation"].as_str().unwrap_or_default();
                let ids: Vec<String> = match cells.get(rel) { Some(Cell::List(l)) => l.iter().filter_map(|v| if let Cell::Text(t) = v { Some(t.clone()) } else { None }).collect(), _ => vec![] };
                let there = targets.get(rel).map(|(r, _)| r);
                let found: Vec<&BTreeMap<String, Cell>> = ids.iter().filter_map(|id| there?.get(id)).collect();
                let prop = def["prop"].as_str().unwrap_or("name");
                cells.insert(k.clone(), both::rolled(def["fn"].as_str().unwrap_or_default(), &found, prop));
            }
        }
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
        for s in on.iter().flat_map(|v| v["sort"].as_array().into_iter().flatten()) {
            let prop = s["prop"].as_str().unwrap_or_default().to_string();
            if schema.contains_key(&prop) { v.sorts.push(Sort { prop, descending: s["descending"] == true }); }
        }
        // (a time is put in order by its moment, not its day)
        for s in v.sorts.iter_mut().filter(|s| schema.get(&s.prop).is_some_and(stamps::is)) { s.prop = stamps::moment(&s.prop); }
        let mut all = match &on {
            // (for a stranger, to whom a condition left out would show more)
            Some(v) if a["exact"] == true => filters(&v["filter"], &schema, false).map_err(|_| "a filter in it needs a newer version of Commonty")?,
            Some(v) => filters(&v["filter"], &schema, true)?,
            None => filters(&a["filter"], &schema, false)?,
        };
        if let Some(text) = a["find"].as_str().filter(|t| !t.is_empty()) {
            if text.chars().count() > 200 { return Err("that search is too long".into()); }
            all.push(Filter::Any { of: schema.keys().map(|k| Filter::Contains { prop: k.clone(), text: text.to_string() }).collect() });
        }
        if !all.is_empty() {
            // rows just made here stay in sight, whatever they hold yet
            for id in a["also"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if let Some(cells) = values.get_mut(id) { cells.insert(ALSO.into(), Cell::Bool(true)); }
            }
            v.filter = Some(Filter::Any { of: vec![Filter::All { of: all }, Filter::Is { prop: ALSO.into(), value: Cell::Bool(true) }] });
        }
        // a board's column: its own while it is there and is one, else the first there is
        let select = |k: &&str| schema.get(*k).is_some_and(|d| d["type"] == "select");
        let by = match &on {
            Some(v) if v["type"] == "board" => v["group"].as_str().filter(|k| select(k)).or_else(|| schema.keys().map(String::as_str).find(|k| select(k))),
            Some(_) => None,
            None => a["group"].as_str(),
        };
        if let Some(g) = by {
            if !schema.contains_key(g) { return Err("no such column".into()); }
            v.group_by = Some(g.to_string());
        }
        let groups = view::compute(&values, &order, &v);
        let grouped: Vec<Value> = if v.group_by.is_some() {
            groups.iter().map(|g| json!({ "key": from_cell(&g.key), "rows": g.rows })).collect()
        } else { vec![] };
        // the rows in their own order, whatever they are grouped by
        let of: Vec<_> = if v.group_by.is_some() { view::compute(&values, &order, &View { group_by: None, ..v.clone() }) } else { groups.clone() };
        let ids: Vec<&String> = of.iter().flat_map(|g| g.rows.iter()).collect();
        let rows: Vec<Value> = ids.iter().filter(|id| a["row"].as_str().is_none_or(|r| r == id.as_str())).map(|id| json!({
            "id": id,
            "with": with.remove(id.as_str()).unwrap_or_default(),
            "cells": values[*id].iter().filter(|(k, _)| *k != ALSO && !stamps::is_moment(k)).map(|(k, c)| (k.clone(), from_cell(c))).collect::<serde_json::Map<_, _>>(),
        })).collect();
        // the pictures over the rows' own pages, for their cards
        let covers: serde_json::Map<String, Value> = self.all_nodes().iter().filter_map(|(_, n, _)| Some((n.page.clone(), look::shown(&n.look).get("cover")?.clone()))).collect();
        let covers: serde_json::Map<String, Value> = if covers.is_empty() { covers } else { order.iter().filter_map(|r| Some((r.clone(), covers.get(&rows::page_of(&page, r))?.clone()))).collect() };
        let mut columns: Vec<Value> = schema.iter().map(|(k, def)| {
            let mut c = def.clone();
            c["id"] = json!(k);
            // (made by a later version: it is read here and never written)
            if !kinds::known(def) { c["unknown"] = json!(true); }
            c
        }).collect();
        // the Name column first, the rest in the order they were made (ids sort by time)
        columns.sort_by_key(|c| (c["id"] != "name", c["id"].as_str().unwrap_or_default().to_string()));
        Ok(json!({ "title": title, "icon": icon, "own": own_icon(&own), "look": look::shown(&look), "columns": columns, "rows": rows, "groups": grouped, "options": options, "deleted": deleted,
            "covers": covers, "forms": self.forms(&page), "views": views, "view": on.map(|v| v["id"].clone()), "group": v.group_by }))
    }

    pub(super) fn db_edit(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let edits = a["edits"].as_array().ok_or("no edits")?;
        let (made, with) = self.form_edits(&page, edits)?;
        let edits = with.as_ref().unwrap_or(edits);
        if edits.len() > MAX_EDITS { return Err("too many edits".into()); }
        let id = unhex(&page).ok_or("not a page")?;
        // a relation points at a database that is there
        for e in edits.iter().filter(|e| e["def"]["type"] == "relation") {
            match e["def"]["target"].as_str().and_then(|t| self.find(t)) {
                Some((_, n)) if n.kind == "database" => {}
                _ => return Err("a relation points at a database".into()),
            }
        }
        // the rows there are, read once: a cell of a deleted one is not written unseen
        let mut on: Option<std::collections::HashSet<String>> = None;
        // rows that came back without what was in them
        let mut lost: Vec<String> = vec![];
        // what the other tables have of the links of a column, read once
        let mut there: BTreeMap<String, Option<both::There>> = BTreeMap::new();
        for e in edits {
            let s = |k: &str| e[k].as_str().ok_or_else(|| format!("no {k}"));
            if e["do"] != "set_cell" { there.clear(); }
            let d = self.database(&page)?;
            match e["do"].as_str() {
                Some("add_row") => {
                    let row = s("row")?;
                    id_ok(row)?;
                    let on = on.get_or_insert_with(|| d.order().into_iter().collect());
                    if on.len() >= MAX_ROWS { return Err("that database is full".into()); }
                    d.add_row(row, usize::MAX).map_err(err)?;
                    on.insert(row.to_string());
                }
                Some("move_row") => d.place_row(s("row")?, e["after"].as_str()).map_err(err)?,
                Some("delete_row") => {
                    d.delete_row(s("row")?).map_err(err)?;
                    if let Some(on) = &mut on { on.remove(s("row")?); }
                }
                Some("put_back_row") => {
                    let on = on.get_or_insert_with(|| d.order().into_iter().collect());
                    // back already, and pressed again as the disk had refused it: kept now
                    if on.contains(s("row")?) { continue; }
                    if on.len() >= MAX_ROWS { return Err("that database is full".into()); }
                    // (one an older app deleted may be known by its page alone)
                    let row = s("row")?;
                    let title = self.title_of_row(&page, row);
                    let has_page = self.every_page().iter().any(|(p, _)| *p == rows::page_of(&page, row));
                    let d = self.database(&page)?;
                    let known = match d.put_back_row(row) {
                        Err(_) if has_page => { d.add_row(row, usize::MAX).map_err(err)?; false }
                        r => r.map_err(err)?,
                    };
                    if !known {
                        if !title.is_empty() { d.set_cell(row, "name", &Cell::Text(title)).map_err(err)?; }
                        lost.push(row.to_string());
                    }
                    on.insert(s("row")?.to_string());
                }
                Some("put_back_column") => {
                    if d.schema().contains_key(s("column")?) { continue; }
                    if d.schema().len() >= MAX_COLUMNS { return Err("too many columns".into()); }
                    d.put_back_schema(s("column")?).map_err(err)?;
                    if let Some(def) = d.schema().remove(s("column")?) { self.relist(&page, s("column")?, &def)?; }
                }
                Some("set_cell") => {
                    let prop = s("prop")?;
                    let def = d.schema().get(prop).cloned().ok_or("no such column")?;
                    if !kinds::typed(&def) { return Err("that column is worked out, not typed".into()); }
                    if !kinds::known(&def) { return Err(LATER.into()); }
                    if def["type"] == "relation" {
                        let (row, l) = (s("row")?, both::asked(&e["value"])?);
                        if !on.get_or_insert_with(|| d.order().into_iter().collect()).contains(row) { return Err(err(commonty_pages_engine::Error::Refused("no such row".into()))); }
                        d.set_cell(row, prop, &Cell::List(l.iter().cloned().map(Cell::Text).collect())).map_err(err)?;
                        if !there.contains_key(prop) { let t = self.there(&page, prop, &def)?; there.insert(prop.into(), t); }
                        if let Some(Some(t)) = there.get_mut(prop) { self.link_rows(t, row, &l)?; }
                        continue;
                    }
                    let new = match kinds::cells(prop, &def, &e["value"])? { Some(l) => l, None => vec![(prop.to_string(), to_cell(&e["value"])?)] };
                    if !on.get_or_insert_with(|| d.order().into_iter().collect()).contains(s("row")?) { return Err(err(commonty_pages_engine::Error::Refused("no such row".into()))); }
                    for (prop, cell) in &new { d.set_cell(s("row")?, prop, cell).map_err(err)?; }
                }
                Some("set_view") => { id_ok(s("view")?)?; views::set(d, s("view")?, &e["set"])?; }
                Some("add_column") => {
                    let col = s("column")?;
                    id_ok(col)?;
                    column_ok(&e["def"])?;
                    check_links(&e["def"], &d.schema())?;
                    if d.schema().len() >= MAX_COLUMNS { return Err("too many columns".into()); }
                    if d.schema().contains_key(col) { return Err("that column exists".into()); }
                    let def = self.both_ways(&page, col, e, None)?;
                    self.database(&page)?.set_schema(col, &def).map_err(err)?;
                }
                Some("set_column") => {
                    let col = s("column")?;
                    if !kinds::known(d.schema().get(col).ok_or("no such column")?) { return Err(LATER.into()); }
                    column_ok(&e["def"])?;
                    let was = d.schema();
                    check_links(&e["def"], &was)?;
                    let def = self.both_ways(&page, col, e, was.get(col))?;
                    self.database(&page)?.set_schema(col, &def).map_err(err)?;
                }
                Some("remove_column") => {
                    let col = s("column")?;
                    // the first column stays: a row is known by its name
                    if col == "name" { return Err("the Name column stays".into()); }
                    let was = d.schema().remove(col);
                    d.remove_schema(col).map_err(err)?;
                    if let Some(p) = was.and_then(|w| self.pair(&page, col, &w)) { self.unlist(&p)?; }
                }
                _ => return Err("unknown edit".into()),
            }
        }
        self.touched.push(id);
        if edits.iter().any(|e| e["do"] != "set_cell") { kinds::number(self.database(&page)?)?; }
        for (row, form) in made { self.form_page(&page, &row, &form)?; }
        self.rows_changed(&page, edits)?;
        Ok(json!({ "ok": true, "lost": lost }))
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
    fn a_row_goes_where_it_is_put() {
        let (mut p, page) = db();
        let mut db = |e: Value| { p.handle(&json!({ "do": "db_edit", "page": page, "edits": e })).unwrap(); let r = p.handle(&json!({ "do": "db_read", "page": page })).unwrap(); r["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<String>() };
        assert_eq!(db(Value::from(["a", "b", "c", "d"].map(|r| json!({ "do": "add_row", "row": r })).to_vec())), "abcd");
        for (row, after, is) in [("a", json!("c"), "bcad"), ("d", Value::Null, "dbca"), ("a", json!("d"), "dabc"), ("b", json!("a"), "dabc"), ("b", json!("gone"), "dabc"), ("gone", json!("a"), "dabc")] {
            assert_eq!(db(json!([{ "do": "move_row", "row": row, "after": after }])), is, "{row} behind {after}");
        }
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
    fn relations_and_rollups() {
        let (mut p, tasks) = db();
        let projects = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &tasks, json!([
            { "do": "add_row", "row": "t1" }, { "do": "set_cell", "row": "t1", "prop": "name", "value": "Tiles" },
            { "do": "add_column", "column": "h", "def": { "name": "Hours", "type": "number" } },
            { "do": "set_cell", "row": "t1", "prop": "h", "value": 5 },
            { "do": "add_row", "row": "t2" }, { "do": "set_cell", "row": "t2", "prop": "name", "value": "Paint" }, { "do": "set_cell", "row": "t2", "prop": "h", "value": 3 },
            { "do": "add_row", "row": "t3" }, { "do": "set_cell", "row": "t3", "prop": "name", "value": "Unrelated" },
        ])).unwrap();
        edit(&mut p, &projects, json!([
            { "do": "add_column", "column": "tk", "def": { "name": "Tasks", "type": "relation", "target": tasks } },
            { "do": "add_column", "column": "sum", "def": { "name": "Hours", "type": "rollup", "relation": "tk", "prop": "h", "fn": "sum" } },
            { "do": "add_column", "column": "cnt", "def": { "name": "Tasks", "type": "rollup", "relation": "tk", "prop": "name", "fn": "count" } },
            { "do": "add_column", "column": "lst", "def": { "name": "Names", "type": "rollup", "relation": "tk", "prop": "name", "fn": "list" } },
            { "do": "add_column", "column": "dbl", "def": { "name": "Double", "type": "formula", "formula": "prop(\"sum\") * 2" } },
            { "do": "add_row", "row": "p1" }, { "do": "set_cell", "row": "p1", "prop": "name", "value": "Reno" },
            { "do": "set_cell", "row": "p1", "prop": "tk", "value": ["t1", "t2", "gone"] },
        ])).unwrap();
        let r = p.handle(&json!({ "do": "db_read", "page": projects })).unwrap();
        let c = &r["rows"][0]["cells"];
        assert_eq!((c["sum"].as_f64(), c["cnt"].as_f64(), c["dbl"].as_f64()), (Some(8.0), Some(2.0), Some(16.0)), "a gone row counts for nothing");
        assert_eq!(c["lst"], json!(["Tiles", "Paint"]));
        // the choices a cell offers: every row of the other database, by name
        assert_eq!(r["options"]["tk"].as_array().unwrap().len(), 3);
        // changing a row there changes the rollup here
        edit(&mut p, &tasks, json!([{ "do": "set_cell", "row": "t1", "prop": "h", "value": 10 }])).unwrap();
        assert_eq!(p.handle(&json!({ "do": "db_read", "page": projects })).unwrap()["rows"][0]["cells"]["sum"], 13.0);
        // what they refuse
        let note = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        for bad in [
            json!({ "do": "add_column", "column": "x", "def": { "name": "X", "type": "relation", "target": note } }),
            json!({ "do": "add_column", "column": "x", "def": { "name": "X", "type": "relation", "target": "0".repeat(32) } }),
            json!({ "do": "add_column", "column": "x", "def": { "name": "X", "type": "rollup", "relation": "name", "prop": "h", "fn": "sum" } }),
            json!({ "do": "add_column", "column": "x", "def": { "name": "X", "type": "rollup", "relation": "tk", "prop": "h", "fn": "eval" } }),
            json!({ "do": "set_cell", "row": "p1", "prop": "sum", "value": 1 }),
            json!({ "do": "set_cell", "row": "p1", "prop": "tk", "value": [1] }),
        ] {
            assert!(edit(&mut p, &projects, json!([bad.clone()])).is_err(), "{bad}");
        }
    }

    // A deleted row is in none of what is read of a table: rows, search, sort,
    // board, count, the choices, rollups and formulas of another table; its cells
    // take nothing. Put back, it is in all of them with what it held
    #[test]
    fn a_deleted_row_is_read_nowhere_and_comes_back_whole() {
        let (mut p, tasks) = db();
        let projects = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &tasks, json!([
            { "do": "add_column", "column": "h", "def": { "name": "Hours", "type": "number" } },
            { "do": "add_column", "column": "s", "def": { "name": "Status", "type": "select", "options": ["todo"] } },
            { "do": "add_row", "row": "t1" }, { "do": "set_cell", "row": "t1", "prop": "name", "value": "Tiles" }, { "do": "set_cell", "row": "t1", "prop": "h", "value": 5 },
            { "do": "add_row", "row": "t2" }, { "do": "set_cell", "row": "t2", "prop": "name", "value": "Paint" }, { "do": "set_cell", "row": "t2", "prop": "h", "value": 3 },
            { "do": "set_cell", "row": "t1", "prop": "s", "value": "todo" }, { "do": "set_cell", "row": "t2", "prop": "s", "value": "todo" },
        ])).unwrap();
        let roll = |f: &str| json!({ "name": f, "type": "rollup", "relation": "tk", "prop": if f == "list" { "name" } else { "h" }, "fn": f });
        edit(&mut p, &projects, json!([
            { "do": "add_column", "column": "tk", "def": { "name": "Tasks", "type": "relation", "target": tasks } },
            { "do": "add_column", "column": "count", "def": roll("count") }, { "do": "add_column", "column": "sum", "def": roll("sum") },
            { "do": "add_column", "column": "min", "def": roll("min") }, { "do": "add_column", "column": "max", "def": roll("max") }, { "do": "add_column", "column": "list", "def": roll("list") },
            { "do": "add_column", "column": "dbl", "def": { "name": "Double", "type": "formula", "formula": "prop(\"sum\") * 2" } },
            { "do": "add_row", "row": "p1" }, { "do": "set_cell", "row": "p1", "prop": "tk", "value": ["t1", "t2"] },
        ])).unwrap();
        let reads = |p: &mut Pages| {
            let t = p.handle(&json!({ "do": "db_read", "page": tasks, "group": "s" })).unwrap();
            let r = p.handle(&json!({ "do": "db_read", "page": projects })).unwrap();
            let c = &r["rows"][0]["cells"];
            json!([names(p, &tasks, json!({})), names(p, &tasks, json!({ "find": "ti" })), names(p, &tasks, json!({ "sort": { "prop": "h" } })),
                t["groups"][0]["rows"], t["deleted"], r["options"]["tk"], c["count"], c["sum"], c["min"], c["max"], c["list"], c["dbl"]])
        };
        let tk = |id: &str, name: &str| json!({ "id": id, "name": name });
        let before = json!([["Tiles", "Paint"], ["Tiles"], ["Paint", "Tiles"], ["t1", "t2"], 0, [tk("t1", "Tiles"), tk("t2", "Paint")], 2.0, 8.0, 3.0, 5.0, ["Tiles", "Paint"], 16.0]);
        assert_eq!(reads(&mut p), before);
        edit(&mut p, &tasks, json!([{ "do": "delete_row", "row": "t1" }])).unwrap();
        assert_eq!(reads(&mut p), json!([["Paint"], [], ["Paint"], ["t2"], 1, [tk("t2", "Paint")], 1.0, 3.0, 3.0, 3.0, ["Paint"], 6.0]));
        assert!(edit(&mut p, &tasks, json!([{ "do": "set_cell", "row": "t1", "prop": "h", "value": 9 }])).unwrap_err().contains("no such row"));
        assert_eq!(p.handle(&json!({ "do": "db_deleted", "page": tasks })).unwrap(), json!({ "rows": [tk("t1", "Tiles")], "columns": [] }));
        edit(&mut p, &tasks, json!([{ "do": "put_back_row", "row": "t1" }, { "do": "set_cell", "row": "t1", "prop": "h", "value": 5 }])).unwrap();
        let after = json!([["Paint", "Tiles"], ["Tiles"], ["Paint", "Tiles"], ["t2", "t1"], 0, [tk("t2", "Paint"), tk("t1", "Tiles")], 2.0, 8.0, 3.0, 5.0, ["Tiles", "Paint"], 16.0]);
        assert_eq!(reads(&mut p), after);
        edit(&mut p, &tasks, json!([{ "do": "put_back_row", "row": "t1" }])).unwrap();
        assert_eq!(reads(&mut p), after, "it is there, and stays there once");
        assert!(edit(&mut p, &tasks, json!([{ "do": "put_back_row", "row": "t9" }])).unwrap_err().contains("no such row"));
    }

    // A deleted column is in none of them either, and comes back with its cells
    #[test]
    fn a_deleted_column_comes_back_with_its_cells() {
        let (mut p, page) = db();
        let def = json!({ "name": "Cost", "type": "number" });
        edit(&mut p, &page, json!([{ "do": "add_column", "column": "c1", "def": def }, { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "c1", "value": 300 }])).unwrap();
        let read = |p: &mut Pages| p.handle(&json!({ "do": "db_read", "page": page })).unwrap();
        let was = read(&mut p);
        edit(&mut p, &page, json!([{ "do": "remove_column", "column": "c1" }])).unwrap();
        let r = read(&mut p);
        assert_eq!((r["columns"].as_array().unwrap().len(), r["deleted"].as_u64()), (1, Some(1)));
        assert!(names(&mut p, &page, json!({ "find": "300" })).is_empty());
        assert!(edit(&mut p, &page, json!([{ "do": "set_cell", "row": "r1", "prop": "c1", "value": 1 }])).is_err());
        assert_eq!(p.handle(&json!({ "do": "db_deleted", "page": page })).unwrap()["columns"], json!([{ "id": "c1", "name": "Cost", "type": "number" }]));
        edit(&mut p, &page, json!([{ "do": "put_back_column", "column": "c1" }])).unwrap();
        assert_eq!(read(&mut p), was);
    }

    #[test]
    fn filters_all_hold_and_a_row_just_made_stays() {
        let (mut p, page) = db();
        edit(&mut p, &page, json!([
            { "do": "add_column", "column": "n", "def": { "name": "Cost", "type": "number" } },
            { "do": "add_column", "column": "d", "def": { "name": "Due", "type": "date" } },
            { "do": "add_column", "column": "t", "def": { "name": "Paid", "type": "checkbox" } },
            { "do": "add_column", "column": "x", "def": { "name": "Double", "type": "formula", "formula": "prop(\"n\") * 2" } },
            { "do": "add_row", "row": "a" }, { "do": "add_row", "row": "b" }, { "do": "add_row", "row": "c" },
            { "do": "set_cell", "row": "a", "prop": "name", "value": "Paint" }, { "do": "set_cell", "row": "a", "prop": "n", "value": 10 }, { "do": "set_cell", "row": "a", "prop": "t", "value": true },
            { "do": "set_cell", "row": "b", "prop": "name", "value": "Tiles" }, { "do": "set_cell", "row": "b", "prop": "n", "value": 30 }, { "do": "set_cell", "row": "b", "prop": "d", "value": { "date": 86_400_000 } },
            { "do": "set_cell", "row": "c", "prop": "name", "value": "Sink" }, { "do": "set_cell", "row": "c", "prop": "t", "value": false }])).unwrap();
        let f = |prop: &str, how: &str, value: Value| json!({ "prop": prop, "how": how, "value": value });
        for (filter, there) in [
            (vec![f("name", "has", json!("I"))], vec!["Paint", "Tiles", "Sink"]),
            (vec![f("name", "is", json!("Sink"))], vec!["Sink"]),
            (vec![f("n", "above", json!(10))], vec!["Tiles"]),
            (vec![f("n", "below", json!(30))], vec!["Paint"]),
            (vec![f("n", "not", json!(10))], vec!["Tiles", "Sink"]),
            (vec![f("n", "empty", Value::Null)], vec!["Sink"]),
            (vec![f("d", "filled", Value::Null)], vec!["Tiles"]),
            (vec![f("d", "is", json!({ "date": 86_400_000 }))], vec!["Tiles"]),
            (vec![f("t", "on", Value::Null)], vec!["Paint"]),
            (vec![f("t", "off", Value::Null)], vec!["Tiles", "Sink"]),
            (vec![f("x", "above", json!(20))], vec!["Tiles"]),
            (vec![f("t", "off", Value::Null), f("n", "filled", Value::Null)], vec!["Tiles"]),
            (vec![f("gone", "is", json!("x"))], vec!["Paint", "Tiles", "Sink"]),
        ] {
            assert_eq!(names(&mut p, &page, json!({ "filter": filter })), there, "{filter:?}");
        }
        // with the search too, and a row just made
        let paid = json!([f("t", "on", Value::Null)]);
        assert!(names(&mut p, &page, json!({ "filter": paid, "find": "tiles" })).is_empty());
        let r = p.handle(&json!({ "do": "db_read", "page": page, "filter": paid, "also": ["c", "nope"] })).unwrap();
        assert_eq!(r["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(!r.to_string().contains(ALSO), "{r}");
        for bad in [json!([{ "how": "is" }]), json!([f("n", "like", json!(1))]), json!([f("name", "has", json!(1))]), json!(vec![f("n", "is", json!(1)); 51])] {
            assert!(p.handle(&json!({ "do": "db_read", "page": page, "filter": bad })).is_err(), "{bad}");
        }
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
        use crate::pages::tests::{mem, public, World};
        let w = World::default();
        let links = vec![vec![public(1), public(2)]];
        let (mut ma, mb) = (mem(&w, 1, links.clone()), mem(&w, 2, links));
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
