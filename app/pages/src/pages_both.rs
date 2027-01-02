// Columns that link two tables both ways (docs/design/pages.md, Databases). Each of the
// two is a relation as every version knows it, and names the other as `back`. A link is
// there while either side has it, and is written on both: so two devices that link at
// once lose none of them, and a version that knows one side only keeps the other
use super::*;
use commonty_pages_core::formula::{self, Value as Cell};
use std::collections::BTreeSet;

pub(super) const BACK: &str = "back";
/// Links in one cell
pub(super) const MOST: usize = 1_000;

/// The other table and its column that leads back, of a relation both of them have
pub(super) struct Pair { pub table: String, pub col: String }
/// Which rows of the other table have a row of this one, and what stands in their cells
pub(super) struct There { pair: Pair, cells: BTreeMap<String, Vec<String>>, by: BTreeMap<String, BTreeSet<String>> }

pub(super) fn ids(c: Option<&Cell>) -> Vec<String> {
    match c { Some(Cell::List(l)) => l.iter().filter_map(|v| if let Cell::Text(t) = v { Some(t.clone()) } else { None }).collect(), _ => vec![] }
}
pub(super) fn cell(l: &[String]) -> Cell { Cell::List(l.iter().cloned().map(Cell::Text).collect()) }

impl There {
    /// The rows linked with one of this table, `own`: as its own cell has them
    pub(super) fn of(&self, row: &str, own: Option<&Cell>) -> Vec<String> {
        let mut l = ids(own);
        for id in self.by.get(row).into_iter().flatten() { if !l.contains(id) { l.push(id.clone()); } }
        l
    }
}

/// The rows a cell is to link
pub(super) fn asked(v: &Value) -> Result<Vec<String>, String> {
    let l = v.as_array().and_then(|l| l.iter().map(|x| x.as_str().filter(|t| t.len() <= 64).map(str::to_string)).collect::<Option<Vec<_>>>()).ok_or("a relation holds row ids")?;
    if l.len() > MOST { return Err(format!("a cell links up to {MOST} rows")); }
    Ok(l)
}

/// `rows`: those of the other table, `back` its column: every row it links gets those that link it
pub(super) fn joined(values: &mut BTreeMap<String, BTreeMap<String, Cell>>, col: &str, rows: &BTreeMap<String, BTreeMap<String, Cell>>, order: &[String], back: &str) {
    let mut more: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in order { for r in ids(rows.get(id).and_then(|c| c.get(back))) { more.entry(r).or_default().push(id.clone()); } }
    for (row, l) in more {
        let Some(cells) = values.get_mut(&row) else { continue };
        let mut all = ids(cells.get(col));
        let had: BTreeSet<String> = all.iter().cloned().collect();
        all.extend(l.into_iter().filter(|x| !had.contains(x)));
        cells.insert(col.into(), cell(&all));
    }
}

impl Pages {
    /// The other half of a relation, where both name each other
    pub(super) fn pair(&mut self, table: &str, col: &str, def: &Value) -> Option<Pair> {
        if def["type"] != "relation" { return None; }
        let (to, back) = (def["target"].as_str()?.to_string(), def[BACK].as_str()?.to_string());
        if self.find(&to)?.1.kind != "database" || (to == table && back == col) { return None; }
        let there = self.page_doc(&to).ok()?.schema().remove(&back)?;
        (there["type"] == "relation" && there["target"] == table && there[BACK] == col).then_some(Pair { table: to, col: back })
    }

    pub(super) fn there(&mut self, table: &str, col: &str, def: &Value) -> Result<Option<There>, String> {
        let Some(pair) = self.pair(table, col, def) else { return Ok(None) };
        let cells: BTreeMap<String, Vec<String>> = self.page_doc(&pair.table)?.rows().into_iter().map(|(id, c)| (id, ids(c.get(&pair.col)))).collect();
        let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (id, l) in &cells { for r in l { by.entry(r.clone()).or_default().insert(id.clone()); } }
        Ok(Some(There { pair, cells, by }))
    }

    /// A row links these and no others: said in the other table as well
    pub(super) fn link_rows(&mut self, t: &mut There, row: &str, new: &[String]) -> Result<(), String> {
        let had = t.by.get(row).cloned().unwrap_or_default();
        let new: BTreeSet<String> = new.iter().cloned().collect();
        let d = self.page_doc(&t.pair.table)?;
        for id in had.symmetric_difference(&new) {
            // (a row deleted there keeps what it had)
            let Some(l) = t.cells.get_mut(id) else { continue };
            // (a full one is linked from this side alone)
            if new.contains(id) { if l.len() >= MOST { continue; } l.push(row.into()); } else { l.retain(|x| x != row); }
            d.set_cell(id, &t.pair.col, &cell(l)).map_err(err)?;
        }
        t.by.insert(row.into(), new.into_iter().filter(|id| t.cells.get(id).is_some_and(|l| l.iter().any(|x| x == row))).collect());
        self.touched.push(unhex(&t.pair.table).ok_or("not a page")?);
        Ok(())
    }

    /// A relation as it is to be kept. `e.there`: the name its column in the other table
    /// gets, with `e.back` its id, or false where the other table is to have none
    pub(super) fn both_ways(&mut self, table: &str, col: &str, e: &Value, was: Option<&Value>) -> Result<Value, String> {
        let mut def = e["def"].clone();
        if def["type"] != "relation" { return Ok(def); }
        let old = was.and_then(|w| self.pair(table, col, w));
        let stays = old.as_ref().is_some_and(|p| def["target"] == p.table.as_str()) && e["there"] != false;
        if stays { def[BACK] = json!(old.unwrap().col); return Ok(def); }
        if let Some(p) = old { self.unlist(&p)?; }
        if def[BACK].is_string() && e.get("there").is_some() { def.as_object_mut().unwrap().remove(BACK); }
        let Some(name) = e["there"].as_str() else { return Ok(def) };
        let (to, back) = (def["target"].as_str().unwrap_or_default().to_string(), e[BACK].as_str().ok_or("no column")?.to_string());
        db::id_ok(&back)?;
        let there = json!({ "name": name, "type": "relation", "target": table, "back": col });
        db::column_ok(&there)?;
        let d = self.page_doc(&to)?;
        let has = d.schema();
        if has.len() + usize::from(to == table) >= db::MAX_COLUMNS { return Err("too many columns in the other table".into()); }
        if back == col || has.contains_key(&back) { return Err("that column exists".into()); }
        d.set_schema(&back, &there).map_err(err)?;
        self.touched.push(unhex(&to).ok_or("not a page")?);
        def[BACK] = json!(back);
        Ok(def)
    }

    /// The other half is deleted with a column, and comes back with it
    pub(super) fn unlist(&mut self, p: &Pair) -> Result<(), String> {
        self.page_doc(&p.table)?.remove_schema(&p.col).map_err(err)?;
        self.touched.push(unhex(&p.table).ok_or("not a page")?);
        Ok(())
    }
    pub(super) fn relist(&mut self, table: &str, col: &str, def: &Value) -> Result<(), String> {
        let (Some(to), Some(back)) = (def["target"].as_str(), def[BACK].as_str()) else { return Ok(()) };
        if def["type"] != "relation" || !self.find(to).is_some_and(|(_, n)| n.kind == "database") { return Ok(()); }
        let d = self.page_doc(to)?;
        if !d.gone_schema().get(back).is_some_and(|g| g["type"] == "relation" && g["target"] == table && g[BACK] == col) || d.schema().len() >= db::MAX_COLUMNS { return Ok(()); }
        d.put_back_schema(back).map_err(err)?;
        self.touched.push(unhex(to).ok_or("not a page")?);
        Ok(())
    }
}

/// What a column says of the rows it links
pub(super) const WAYS: &[&str] = &["count", "sum", "min", "max", "list", "average", "median", "range", "filled", "empty", "unique", "ticked", "share", "kinds", "full", "bare"];
pub(super) fn rolled(how: &str, found: &[&BTreeMap<String, Cell>], prop: &str) -> Cell {
    let bare = |c: &Cell| matches!(c, Cell::Empty) || matches!(c, Cell::Text(t) if t.is_empty()) || matches!(c, Cell::List(l) if l.is_empty());
    let vals: Vec<&Cell> = found.iter().filter_map(|r| r.get(prop)).filter(|c| !bare(c)).collect();
    let mut nums: Vec<f64> = vals.iter().filter_map(|v| if let Cell::Num(n) = v { Some(*n) } else { None }).collect();
    nums.sort_by(f64::total_cmp);
    let days: BTreeSet<i64> = vals.iter().filter_map(|v| if let Cell::Date(d) = v { Some(*d) } else { None }).collect();
    let num = |n: usize| Cell::Num(n as f64);
    let some = |n: Option<f64>| n.map_or(Cell::Empty, Cell::Num);
    let ticked = vals.iter().filter(|c| matches!(c, Cell::Bool(true))).count();
    let n = nums.len();
    let of = |k: usize| some((!found.is_empty()).then(|| (k as f64 * 1000.0 / found.len() as f64).round() / 10.0));
    let unique = || { let mut all: Vec<String> = vec![]; for v in &vals { let t = formula::text_of(v); if !all.contains(&t) { all.push(t); } } all };
    match how {
        "count" => num(found.len()),
        "sum" => Cell::Num(nums.iter().sum()),
        "min" => nums.first().map(|n| Cell::Num(*n)).or(days.first().map(|d| Cell::Date(*d))).unwrap_or(Cell::Empty),
        "max" => nums.last().map(|n| Cell::Num(*n)).or(days.last().map(|d| Cell::Date(*d))).unwrap_or(Cell::Empty),
        "average" => some((n > 0).then(|| nums.iter().sum::<f64>() / n as f64)),
        "median" => some((n > 0).then(|| (nums[(n - 1) / 2] + nums[n / 2]) / 2.0)),
        // between days: how many there are
        "range" => some((n > 0).then(|| nums[n - 1] - nums[0]).or(days.first().zip(days.last()).map(|(a, b)| (b - a) as f64 / 86_400_000.0))),
        "filled" => num(vals.len()),
        "empty" => num(found.len() - vals.len()),
        "unique" => Cell::List(unique().into_iter().map(Cell::Text).collect()),
        "kinds" => num(unique().len()),
        "ticked" => num(ticked),
        // of a hundred
        "share" => of(ticked),
        "full" => of(vals.len()),
        "bare" => of(found.len() - vals.len()),
        _ => Cell::List(vals.iter().map(|v| Cell::Text(formula::text_of(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::two;
    use super::*;

    fn table(p: &mut Pages, rows: &[&str]) -> String {
        let id = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(p, &id, json!(rows.iter().flat_map(|r| [json!({ "do": "add_row", "row": r }), json!({ "do": "set_cell", "row": r, "prop": "name", "value": r })]).collect::<Vec<_>>())).unwrap();
        id
    }
    fn edit(p: &mut Pages, page: &str, edits: Value) -> Result<Value, String> { p.handle(&json!({ "do": "db_edit", "page": page, "edits": edits })) }
    fn cells(p: &mut Pages, page: &str, col: &str) -> Value {
        let r = p.handle(&json!({ "do": "db_read", "page": page })).unwrap();
        json!(r["rows"].as_array().unwrap().iter().filter(|r| !r["cells"][col].as_array().is_none_or(Vec::is_empty)).map(|r| (r["id"].as_str().unwrap().to_string(), r["cells"][col].clone())).collect::<serde_json::Map<_, _>>())
    }
    fn column(p: &mut Pages, page: &str, col: &str) -> Value {
        p.handle(&json!({ "do": "db_read", "page": page })).unwrap()["columns"].as_array().unwrap().iter().find(|c| c["id"] == col).cloned().unwrap_or(Value::Null)
    }
    fn set(row: &str, col: &str, v: Value) -> Value { json!({ "do": "set_cell", "row": row, "prop": col, "value": v }) }
    fn linked(p: &mut Pages) -> (String, String) {
        let (projects, tasks) = (table(p, &["p1", "p2"]), table(p, &["t1", "t2", "t3"]));
        edit(p, &projects, json!([{ "do": "add_column", "column": "tk", "def": { "name": "Tasks", "type": "relation", "target": tasks }, "there": "Project", "back": "pr" }])).unwrap();
        (projects, tasks)
    }

    #[test]
    fn a_link_is_seen_and_changed_from_both_tables() {
        let mut p = Pages::new([7; 32]);
        let (projects, tasks) = linked(&mut p);
        assert_eq!(column(&mut p, &tasks, "pr"), json!({ "id": "pr", "name": "Project", "type": "relation", "target": projects, "back": "tk" }));
        edit(&mut p, &projects, json!([set("p1", "tk", json!(["t1", "t2"])), set("p2", "tk", json!(["t2"]))])).unwrap();
        assert_eq!(cells(&mut p, &tasks, "pr"), json!({ "t1": ["p1"], "t2": ["p1", "p2"] }));
        // taken off from the other side, and one put there
        edit(&mut p, &tasks, json!([set("t2", "pr", json!(["p2"])), set("t3", "pr", json!(["p1"]))])).unwrap();
        assert_eq!(cells(&mut p, &projects, "tk"), json!({ "p1": ["t1", "t3"], "p2": ["t2"] }));
        // a new name and a new kind of nothing else: they still know each other
        edit(&mut p, &tasks, json!([{ "do": "set_column", "column": "pr", "def": { "name": "Part of", "type": "relation", "target": projects } }])).unwrap();
        edit(&mut p, &tasks, json!([set("t1", "pr", json!([]))])).unwrap();
        assert_eq!(cells(&mut p, &projects, "tk"), json!({ "p1": ["t3"], "p2": ["t2"] }));
        // a deleted row leaves nothing, and comes back with its links
        edit(&mut p, &tasks, json!([{ "do": "delete_row", "row": "t3" }])).unwrap();
        edit(&mut p, &tasks, json!([{ "do": "put_back_row", "row": "t3" }])).unwrap();
        assert_eq!(cells(&mut p, &tasks, "pr")["t3"], json!(["p1"]));
        // a copied row is linked on both sides too
        let copy = p.handle(&json!({ "do": "duplicate", "page": tasks, "row": "t3" })).unwrap()["id"].clone();
        assert_eq!(cells(&mut p, &projects, "tk")["p1"], json!(["t3", copy]));
        // too many for one cell
        assert!(edit(&mut p, &projects, json!([set("p1", "tk", json!(vec!["x"; MOST + 1]))])).is_err());
    }

    #[test]
    fn the_other_column_comes_and_goes_with_this_one() {
        let mut p = Pages::new([7; 32]);
        let (projects, tasks) = linked(&mut p);
        edit(&mut p, &projects, json!([set("p1", "tk", json!(["t1"]))])).unwrap();
        edit(&mut p, &projects, json!([{ "do": "remove_column", "column": "tk" }])).unwrap();
        assert_eq!(column(&mut p, &tasks, "pr"), Value::Null);
        edit(&mut p, &projects, json!([{ "do": "put_back_column", "column": "tk" }])).unwrap();
        assert_eq!(cells(&mut p, &tasks, "pr"), json!({ "t1": ["p1"] }));
        // one way only, and both ways again: what was linked is seen there at once
        let def = json!({ "name": "Tasks", "type": "relation", "target": tasks });
        edit(&mut p, &projects, json!([{ "do": "set_column", "column": "tk", "def": def, "there": false }])).unwrap();
        assert_eq!((column(&mut p, &tasks, "pr"), column(&mut p, &projects, "tk")["back"].clone()), (Value::Null, Value::Null));
        edit(&mut p, &projects, json!([set("p2", "tk", json!(["t3"]))])).unwrap();
        edit(&mut p, &projects, json!([{ "do": "set_column", "column": "tk", "def": def, "there": "In", "back": "in" }])).unwrap();
        assert_eq!(cells(&mut p, &tasks, "in"), json!({ "t1": ["p1"], "t3": ["p2"] }));
        // to another table: the column there goes, and one comes in the new one
        let other = table(&mut p, &["o1"]);
        edit(&mut p, &projects, json!([{ "do": "set_column", "column": "tk", "def": { "name": "Tasks", "type": "relation", "target": other }, "there": "In", "back": "in" }])).unwrap();
        assert_eq!((column(&mut p, &tasks, "in"), column(&mut p, &other, "in")["target"].clone()), (Value::Null, json!(projects)));
        // a table linked with itself has both columns
        edit(&mut p, &other, json!([{ "do": "add_row", "row": "o2" }, { "do": "add_column", "column": "up", "def": { "name": "Parent", "type": "relation", "target": other }, "there": "Children", "back": "down" }, set("o2", "up", json!(["o1"]))])).unwrap();
        assert_eq!(cells(&mut p, &other, "down"), json!({ "o1": ["o2"] }));
    }

    // Two devices link the same project to a task each: a cell has one writer in the end, and no link is lost
    #[test]
    fn two_devices_linking_at_once_lose_no_link() {
        let (mut ma, mut mb, _files) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let mut meet = |a: &mut Pages, b: &mut Pages| { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        let (projects, tasks) = linked(&mut a);
        meet(&mut a, &mut b);
        edit(&mut a, &projects, json!([set("p1", "tk", json!(["t1"]))])).unwrap();
        edit(&mut b, &projects, json!([set("p1", "tk", json!(["t2"]))])).unwrap();
        meet(&mut a, &mut b);
        for p in [&mut a, &mut b] {
            let mut l: Vec<String> = serde_json::from_value(cells(p, &projects, "tk")["p1"].clone()).unwrap();
            l.sort();
            assert_eq!((l, cells(p, &tasks, "pr")), (vec!["t1".to_string(), "t2".into()], json!({ "t1": ["p1"], "t2": ["p1"] })));
        }
    }

    #[test]
    fn linked_rows_are_summed_in_more_ways() {
        let row = |n: Option<f64>, day: i64, done: bool, who: &str| [("n", n.map_or(Cell::Empty, Cell::Num)), ("d", Cell::Date(day * 86_400_000)), ("t", Cell::Bool(done)), ("w", Cell::Text(who.into()))].into_iter().map(|(k, v)| (k.to_string(), v)).collect::<BTreeMap<_, _>>();
        let rows = [row(Some(4.0), 3, true, "Ann"), row(Some(1.0), 1, false, "Bo"), row(None, 9, true, "Ann")];
        let all: Vec<_> = rows.iter().collect();
        let of = |how: &str, prop: &str| db::from_cell(&rolled(how, &all, prop));
        assert_eq!([of("average", "n"), of("median", "n"), of("range", "n"), of("filled", "n"), of("empty", "n")], [json!(2.5), json!(2.5), json!(3.0), json!(2.0), json!(1.0)]);
        assert_eq!([of("min", "d"), of("max", "d"), of("range", "d")], [json!({ "date": 86_400_000 }), json!({ "date": 9 * 86_400_000 }), json!(8.0)]);
        assert_eq!([of("ticked", "t"), of("share", "t"), of("unique", "w")], [json!(2.0), json!(66.7), json!(["Ann", "Bo"])]);
        assert_eq!([of("kinds", "w"), of("full", "n"), of("bare", "n")], [json!(2.0), json!(66.7), json!(33.3)]);
        for how in WAYS { rolled(how, &[], "n"); }
    }
}
