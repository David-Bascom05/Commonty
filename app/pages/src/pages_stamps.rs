// When a row was made and changed last, and who did (docs/design/pages.md, Databases): four
// kinds of column of which only the kind is stored. The table's own history says the rest,
// and for a row with a page of its own that page's too. To a version before them each is a
// column of text without a word in it
use super::*;
use commonty_pages_core::formula::Value as Cell;
use commonty_pages_engine::Stamp;

pub(super) const KINDS: &[&str] = &["madeat", "madeby", "changedat", "changedby"];
pub(super) fn is(def: &Value) -> bool { def["type"] == "text" && def["as"].as_str().is_some_and(|a| KINDS.contains(&a)) }

/// Behind the day of a time, the moment itself: what rows are put in order by
pub(super) fn moment(col: &str) -> String { format!("{col}\u{1}") }
pub(super) fn is_moment(key: &str) -> bool { key.ends_with('\u{1}') }

pub(super) type Rows = BTreeMap<String, (Stamp, Stamp)>;
/// What was read of a table's history: at which version, without which columns
pub(super) struct Read { version: Vec<u8>, given: Vec<String>, rows: Rows }

const DAY: i64 = 86_400;

impl Pages {
    fn stamps(&mut self, page: &str) -> Result<Rows, String> {
        let id = unhex(page).ok_or("not a page")?;
        let d = self.page_doc(page)?;
        let now = d.version();
        // (a number the app gives a row is nobody's change)
        let given: Vec<String> = d.schema().into_iter().filter(|(_, c)| c["type"] == "number" && c["as"] == kinds::ID).map(|(k, _)| k).collect();
        if let Some(r) = self.stamped.get(&id).filter(|r| r.version == now && r.given == given) { return Ok(r.rows.clone()); }
        let all = self.page_doc(page)?.stamps(&given).map_err(err)?;
        self.stamped.insert(id, Read { version: now, given, rows: all.clone() });
        Ok(all)
    }

    /// Puts them into the rows' cells and gives what stands behind them. `ahead`: by how many
    /// seconds the person's clock is ahead of UTC, for the day a moment is on
    pub(super) fn stamp(&mut self, page: &str, schema: &BTreeMap<String, Value>, values: &mut BTreeMap<String, BTreeMap<String, Cell>>, with: &mut BTreeMap<String, serde_json::Map<String, Value>>, ahead: i64) -> Result<(), String> {
        let cols: Vec<(&String, &str)> = schema.iter().filter(|(_, d)| is(d)).filter_map(|(k, d)| Some((k, d["as"].as_str()?))).collect();
        if cols.is_empty() { return Ok(()); }
        let (all, mine) = (self.stamps(page)?, self.page_doc(page)?.peer());
        for (row, cells) in values.iter_mut() {
            // (what an older version typed there is no answer to it)
            for (k, _) in &cols { cells.remove(*k); }
            let Some((made, changed)) = all.get(row) else { continue };
            // words in the row's own page change the row
            let own = rows::page_of(page, row);
            let there = unhex(&own).and_then(|id| self.pages.get(&id)).and_then(|d| Some((d.ends()?.0, d.peer()))).filter(|(v, _)| v.at > changed.at);
            for (k, kind) in &cols {
                let (at, by) = match (*kind, &there) {
                    ("madeat" | "madeby", _) => (made.at, json!({ "peer": made.peer, "page": page, "mine": made.peer == mine })),
                    (_, Some((v, me))) => (v.at, json!({ "peer": v.peer, "page": own, "mine": v.peer == *me })),
                    _ => (changed.at, json!({ "peer": changed.peer, "page": page, "mine": changed.peer == mine })),
                };
                if kind.ends_with("by") { with.entry(row.clone()).or_default().insert((*k).clone(), by); continue; }
                let day = (at + ahead).div_euclid(DAY) * DAY * 1000;
                cells.insert((*k).clone(), Cell::Date(day));
                cells.insert(moment(k), Cell::Date(at * 1000));
                with.entry(row.clone()).or_default().insert((*k).clone(), json!({ "date": day, "moment": at * 1000 }));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{pages, two};
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    fn act(p: &mut Pages, db: &str, edits: Value) -> Result<Value, String> { p.handle(&json!({ "do": "db_edit", "page": db, "edits": edits })) }
    fn read(p: &mut Pages, db: &str) -> Value { p.handle(&json!({ "do": "db_read", "page": db, "ahead": 3600 })).unwrap() }
    fn table(p: &mut Pages) -> String {
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let cols: Vec<Value> = KINDS.iter().map(|k| json!({ "do": "add_column", "column": k, "def": { "name": k, "type": "text", "as": k } })).collect();
        act(p, &db, json!(cols)).unwrap();
        act(p, &db, json!([{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" }, { "do": "add_row", "row": "r2" }])).unwrap();
        db
    }
    fn cell<'a>(r: &'a Value, row: &str, col: &str) -> &'a Value { &r["rows"].as_array().unwrap().iter().find(|x| x["id"] == row).unwrap()["with"][col] }

    #[test]
    fn a_row_says_when_and_by_whom() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let db = table(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let first = read(&mut b, &db);
        let made = cell(&first, "r1", "madeat")["moment"].as_i64().unwrap();
        assert!((crate::now_ms() as i64 - made).abs() < 60_000);
        assert_eq!(cell(&first, "r1", "madeat")["date"], json!((made / 1000 + 3600).div_euclid(DAY) * DAY * 1000), "the day on the person's clock");
        assert!(cell(&first, "r2", "madeat")["moment"].is_i64(), "a row without a word has it too");
        assert_eq!(cell(&first, "r1", "madeby")["mine"], false);
        // the next change is a second later at least
        std::thread::sleep(std::time::Duration::from_millis(1100));
        act(&mut b, &db, json!([{ "do": "set_cell", "row": "r1", "prop": "name", "value": "Paint" }])).unwrap();
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        let r = read(&mut a, &db);
        assert_eq!((&cell(&r, "r1", "madeby")["mine"], &cell(&r, "r1", "changedby")["mine"]), (&json!(true), &json!(false)));
        assert!(cell(&r, "r1", "changedat")["moment"].as_i64() > cell(&r, "r1", "madeat")["moment"].as_i64());
        assert_eq!(cell(&r, "r2", "changedat")["moment"], cell(&r, "r2", "madeat")["moment"], "the other row is as it was");
        // in order by the moment, not the day alone; and nothing of that shows in a cell
        let v = json!({ "do": "db_read", "page": db, "sort": { "prop": "changedat", "descending": true } });
        let r = a.handle(&v).unwrap();
        assert_eq!(r["rows"][0]["id"], "r1");
        assert!(!r.to_string().contains("\\u0001"));
        for k in KINDS { assert!(act(&mut a, &db, json!([{ "do": "set_cell", "row": "r1", "prop": k, "value": "x" }])).is_err(), "nobody writes there"); }
    }

    #[test]
    fn a_number_given_is_no_change_and_words_in_the_rows_page_are() {
        let mut p = pages();
        let db = table(&mut p);
        let was = read(&mut p, &db);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        act(&mut p, &db, json!([{ "do": "add_column", "column": "n", "def": { "name": "Nr", "type": "number", "as": "id" } }])).unwrap();
        let r = read(&mut p, &db);
        assert_eq!(r["rows"][0]["cells"]["n"], 1.0);
        assert_eq!(cell(&r, "r1", "changedat"), cell(&was, "r1", "changedat"));
        let own = p.handle(&json!({ "do": "open_row", "page": db, "row": "r1" })).unwrap();
        let own = own["id"].as_str().or(own["page"].as_str()).unwrap().to_string();
        crate::pages::tests::edit(&mut p, &own, json!([{ "do": "add_block", "after": null, "new": "n", "type": "text" }, { "do": "set_text", "block": "n", "text": "Grey ones" }]));
        let r = read(&mut p, &db);
        assert!(cell(&r, "r1", "changedat")["moment"].as_i64() > cell(&was, "r1", "changedat")["moment"].as_i64());
        assert_eq!(cell(&r, "r1", "changedby")["page"], json!(own));
    }

    // A table with the four, opened by the code of the released 0.14 and of main, which gave
    // the first row another name, wrote into one of the columns where it may, added a row and
    // saved it. From `write_stamps_for_older_apps`
    #[test]
    fn an_older_app_keeps_the_kinds() {
        for saved in [&include_bytes!("../tests/stamps-0.14.json")[..], include_bytes!("../tests/stamps-main.json")] {
            let (_, mb, files) = two();
            for (n, b) in serde_json::from_slice::<BTreeMap<String, String>>(saved).unwrap() { files.borrow_mut().insert(n, STANDARD.decode(b).unwrap()); }
            let mut p = Pages::new(mb.device());
            p.pull(&mb).unwrap();
            let db = p.all_nodes().into_iter().find(|(_, n, _)| n.kind == "database").unwrap().1.page;
            let r = read(&mut p, &db);
            for k in KINDS {
                let c = r["columns"].as_array().unwrap().iter().find(|c| c["id"] == *k).unwrap();
                assert_eq!((&c["type"], &c["as"], &c["unknown"]), (&json!("text"), &json!(k), &Value::Null));
            }
            assert_eq!(r["rows"].as_array().unwrap().len(), 3);
            assert_eq!(r["rows"][0]["cells"]["name"], "Tiles and grout");
            assert!(cell(&r, "r1", "changedat")["moment"].as_i64() > cell(&r, "r1", "madeat")["moment"].as_i64());
            assert!(!r.to_string().contains("typed there"), "a word typed there is no answer");
        }
    }

    #[test]
    #[ignore = "writes the file the older apps are given"]
    fn write_stamps_for_older_apps() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        table(&mut p);
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("STAMPS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }
}
