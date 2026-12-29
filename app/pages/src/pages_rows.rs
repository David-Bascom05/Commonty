// A row of a database as a page (docs/design/pages.md, Rows as pages): it is
// made when the row is first opened, stands under its database in the sidebar
// document with the kind "row", and its name is worked out from the database and
// the row, so two devices that open one row at once write in the same page.
use super::*;
use commonty_pages_core::formula::{self, Value as Cell};

pub(super) const ROW: &str = "row";
const LONGEST: usize = 500;

/// The page of a row
pub(super) fn page_of(db: &str, row: &str) -> String {
    let h = Sha256::digest(format!("commonty pages row 1\0{db}\0{row}"));
    hex(&h[..16].try_into().unwrap_or([0u8; 16]))
}

/// One row opened on two devices at once stands there twice: what is in
/// either is in the one
pub(super) fn once(nodes: Vec<PageNode>) -> Vec<PageNode> {
    let mut out: Vec<PageNode> = vec![];
    for mut n in nodes {
        n.children = once(n.children);
        match (n.kind == ROW).then(|| out.iter_mut().find(|o| o.page == n.page)).flatten() {
            Some(o) => o.children.extend(n.children),
            None => out.push(n),
        }
    }
    out
}

impl Pages {
    /// The database and the row a page belongs to, while it stands under it
    /// and the row is there
    pub(super) fn row_of(&mut self, page: &str) -> Option<(String, String)> {
        let (_, n, parent) = self.all_nodes().into_iter().find(|(_, n, _)| n.page == page)?;
        let db = parent.filter(|_| n.kind == ROW)?;
        if self.find(&db)?.1.kind != "database" { return None; }
        let row = self.page_doc(&db).ok()?.order().into_iter().find(|r| page_of(&db, r) == page)?;
        Some((db, row))
    }

    fn cell_name(&mut self, db: &str, row: &str) -> Result<String, String> {
        Ok(self.page_doc(db)?.rows().into_iter().find(|(id, _)| id == row)
            .and_then(|(_, c)| c.get("name").map(formula::text_of)).unwrap_or_default().chars().take(LONGEST).collect())
    }

    // the name a row's page has kept, where the table does not know it any more
    pub(super) fn title_of_row(&self, db: &str, row: &str) -> String {
        let page = page_of(db, row);
        self.all_nodes().into_iter().find(|(_, n, _)| n.page == page).map(|(_, n, _)| n.title)
            .or_else(|| self.sidebars.values().flat_map(|d| d.deleted_pages()).find(|g| g.page == page).map(|g| g.title)).unwrap_or_default()
    }

    /// For the page list: the pages of rows that are there, with the row's name
    pub(super) fn row_names(&mut self) -> HashMap<String, String> {
        let nodes = self.all_nodes();
        let mut dbs: HashMap<&str, std::collections::HashSet<&str>> = HashMap::new();
        for (_, n, p) in &nodes { if let (ROW, Some(p)) = (n.kind.as_str(), p) { dbs.entry(p).or_default().insert(&n.page); } }
        let mut out = HashMap::new();
        for (_, db, _) in nodes.iter().filter(|(_, n, _)| n.kind == "database") {
            let Some(of) = dbs.get(db.page.as_str()) else { continue };
            let Ok(d) = self.page_doc(&db.page) else { continue };
            let on: std::collections::HashSet<String> = d.order().into_iter().collect();
            for (row, cells) in d.rows() {
                if !on.contains(&row) { continue; }
                let page = page_of(&db.page, &row);
                if of.contains(page.as_str()) { out.insert(page, cells.get("name").map(formula::text_of).unwrap_or_default().chars().take(LONGEST).collect()); }
            }
        }
        out
    }

    /// The page of a row, made when it is not there yet
    pub(super) fn open_row(&mut self, a: &Value) -> Result<Value, String> {
        let (db, row) = (a["page"].as_str().ok_or("no page")?.to_string(), a["row"].as_str().ok_or("no row")?);
        let (section, node) = self.find(&db).filter(|(_, n)| n.kind == "database").ok_or("not a database")?;
        if !self.page_doc(&db)?.order().iter().any(|r| r == row) { return Err("no such row".into()); }
        let page = page_of(&db, row);
        if self.find(&page).is_some() { return Ok(json!({ "id": page })); }
        // deleted by an older app, which leaves the row
        if self.every_page().iter().any(|(p, _)| *p == page) { self.put_back(&page)?; return Ok(json!({ "id": page })); }
        let title = self.cell_name(&db, row)?;
        let sb = self.sidebar(&section)?;
        sb.add_page(Some(&node.id), usize::MAX, &page, &title, ROW).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        // (what another device wrote in it may be here before its place is)
        let d = self.page_doc(&page)?;
        if d.blocks().is_empty() { d.add_block(None, 0, "text").map_err(err)?; }
        self.touched.push(unhex(&page).ok_or("not a page")?);
        Ok(json!({ "id": page }))
    }

    /// The page's title was changed: the row's name with it
    pub(super) fn name_row(&mut self, page: &str, title: &str) -> Result<(), String> {
        let Some((db, row)) = self.row_of(page) else { return Ok(()) };
        self.page_doc(&db)?.set_cell(&row, "name", &if title.is_empty() { Cell::Empty } else { Cell::Text(title.to_string()) }).map_err(err)?;
        self.touched.push(unhex(&db).ok_or("not a page")?);
        Ok(())
    }

    /// What was done to rows is done to the pages of those that have one
    pub(super) fn rows_changed(&mut self, db: &str, edits: &[Value]) -> Result<(), String> {
        let every: std::collections::HashMap<String, String> = self.every_page().into_iter().filter(|(_, k)| k == ROW).collect();
        if every.is_empty() { return Ok(()); }
        for e in edits {
            let Some(row) = e["row"].as_str() else { continue };
            let page = page_of(db, row);
            if !every.contains_key(&page) { continue; }
            match e["do"].as_str() {
                Some("delete_row") => self.remove_page(&page)?,
                Some("put_back_row") => { self.restore_page(&page)?; }
                Some("set_cell") if e["prop"] == "name" => {
                    let title = self.cell_name(db, row)?;
                    if self.find(&page).is_some_and(|(_, n)| n.title != title) { self.set_title_of(&page, &title)?; }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The row of a page that came back from Deleted comes back too
    pub(super) fn row_back(&mut self, page: &str) -> Result<Vec<String>, String> {
        let Some((_, _, Some(db))) = self.all_nodes().into_iter().find(|(_, n, _)| n.page == page && n.kind == ROW) else { return Ok(vec![]) };
        if !self.find(&db).is_some_and(|(_, n)| n.kind == "database") { return Ok(vec![]); }
        let d = self.page_doc(&db)?;
        let Some(row) = d.gone_rows().keys().find(|r| page_of(&db, r) == page).cloned() else { return Ok(vec![]) };
        let r = self.db_edit(&json!({ "page": db, "edits": [{ "do": "put_back_row", "row": row }] }))?;
        Ok(r["lost"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(p: &mut Pages, a: Value) -> Value { p.handle(&a).unwrap() }
    fn costs(p: &mut Pages) -> String {
        let db = act(p, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        act(p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" }, { "do": "add_row", "row": "r2" }] }));
        db
    }
    fn open(p: &mut Pages, db: &str, row: &str) -> String { act(p, json!({ "do": "open_row", "page": db, "row": row }))["id"].as_str().unwrap().to_string() }
    fn listed(p: &mut Pages, id: &str) -> Value { act(p, json!({ "do": "open" }))["tree"].as_array().unwrap().iter().find(|n| n["id"] == id).cloned().unwrap_or(Value::Null) }
    fn name(p: &mut Pages, db: &str) -> Value { act(p, json!({ "do": "db_read", "page": db, "row": "r1" }))["rows"][0]["cells"]["name"].clone() }

    // The released 0.14 deleted a row that has a page, as another device of the account. The
    // file is what stood in the account then: made by its code (app-v0.14) from
    // `write_for_an_older_app`
    #[test]
    fn a_row_an_older_app_deleted_comes_back_whole() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let kept: BTreeMap<String, String> = serde_json::from_slice(include_bytes!("../tests/rows-0.14.json")).unwrap();
        for by_page in [false, true] {
            let (_, mb, files) = crate::pages::tests::two();
            for (n, b) in &kept { files.borrow_mut().insert(n.clone(), STANDARD.decode(b).unwrap()); }
            let mut p = Pages::new(mb.device());
            p.pull(&mb).unwrap();
            let (db, _) = p.all_nodes().into_iter().map(|(_, n, _)| (n.page, n.kind)).find(|(_, k)| k == "database").unwrap();
            let page = page_of(&db, "r1");
            let table = |p: &mut Pages| act(p, json!({ "do": "db_read", "page": db }));
            let words = |p: &mut Pages| act(p, json!({ "do": "read", "page": page }))["blocks"][0]["text"].clone();
            assert_eq!((table(&mut p)["rows"].as_array().unwrap().len(), &table(&mut p)["deleted"], words(&mut p)), (1, &json!(1), json!("grey ones")));
            assert_eq!(act(&mut p, json!({ "do": "db_deleted", "page": db }))["rows"], json!([{ "id": "r1", "name": "Tiles" }]));
            let r = act(&mut p, if by_page { json!({ "do": "put_back", "page": page }) } else { json!({ "do": "db_edit", "page": db, "edits": [{ "do": "put_back_row", "row": "r1" }] }) });
            assert_eq!(r["lost"], json!([]));
            let t = table(&mut p);
            assert_eq!((&t["rows"][1]["cells"], &t["deleted"], words(&mut p)), (&json!({ "name": "Tiles", "c": 12.0 }), &json!(0), json!("grey ones")));
            assert_eq!(open(&mut p, &db, "r1"), page);
        }
    }

    // Nothing is known of the row but its page: it comes back with that name, and is told
    #[test]
    fn a_row_known_by_its_page_alone_comes_back_and_is_told() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        let page = open(&mut p, &db, "r1");
        *p.page_doc(&db).unwrap() = Doc::new(unhex(&db).unwrap(), &[7; 32]).unwrap();
        let back = json!({ "do": "db_edit", "page": db, "edits": [{ "do": "put_back_row", "row": "r1" }] });
        assert_eq!(act(&mut p, back.clone())["lost"], json!(["r1"]));
        assert_eq!((name(&mut p, &db), listed(&mut p, &page)["id"].clone()), (json!("Tiles"), json!(page)));
        assert_eq!(act(&mut p, back)["lost"], json!([]), "it is there");
        assert!(p.handle(&json!({ "do": "db_edit", "page": db, "edits": [{ "do": "put_back_row", "row": "r9" }] })).is_err());
    }

    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_for_an_older_app() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let (mut ma, _, files) = crate::pages::tests::two();
        let mut p = Pages::new(ma.device());
        let db = costs(&mut p);
        act(&mut p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "c", "def": { "name": "Cost", "type": "number" } }, { "do": "set_cell", "row": "r1", "prop": "c", "value": 12 }] }));
        let page = open(&mut p, &db, "r1");
        let line = act(&mut p, json!({ "do": "read", "page": page }))["blocks"][0]["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": line, "text": "grey ones" }] }));
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("ROWS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }

    #[test]
    fn a_row_has_a_page_with_one_name() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        let page = open(&mut p, &db, "r1");
        assert_eq!(open(&mut p, &db, "r1"), page);
        assert!(p.handle(&json!({ "do": "open_row", "page": db, "row": "nope" })).is_err());
        let r = act(&mut p, json!({ "do": "read", "page": page }));
        assert_eq!((&r["title"], &r["row"], r["blocks"].as_array().unwrap().len()), (&json!("Tiles"), &json!({ "db": db, "id": "r1" }), 1));
        assert_eq!((&listed(&mut p, &page)["row"], &listed(&mut p, &page)["parent"]), (&json!(true), &json!(db)));
        // named in the page, in the table, and taken back
        act(&mut p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "Red tiles" }] }));
        assert_eq!(name(&mut p, &db), "Red tiles");
        assert_eq!(act(&mut p, json!({ "do": "undo", "page": page }))["did"], true);
        assert_eq!(name(&mut p, &db), "Tiles");
        act(&mut p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "set_cell", "row": "r1", "prop": "name", "value": "Blue" }] }));
        assert_eq!((&listed(&mut p, &page)["title"], &act(&mut p, json!({ "do": "read", "page": page }))["title"]), (&json!("Blue"), &json!("Blue")));
        // one row is read alone, and an ordinary page is no row
        assert_eq!(act(&mut p, json!({ "do": "db_read", "page": db, "row": "r1" }))["rows"].as_array().unwrap().len(), 1);
        let other = act(&mut p, json!({ "do": "add_page", "section": "private", "parent": db }))["id"].as_str().unwrap().to_string();
        assert!(listed(&mut p, &other).get("row").is_none_or(|r| *r != true));
        assert!(act(&mut p, json!({ "do": "read", "page": other })).get("row").is_none());
    }

    #[test]
    fn a_row_and_its_page_go_and_come_back_together() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        let page = open(&mut p, &db, "r1");
        let b = act(&mut p, json!({ "do": "read", "page": page }))["blocks"][0]["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": b, "text": "from the shop" }] }));
        for (gone, back) in [
            (json!({ "do": "db_edit", "page": db, "edits": [{ "do": "delete_row", "row": "r1" }] }), json!({ "do": "db_edit", "page": db, "edits": [{ "do": "put_back_row", "row": "r1" }] })),
            (json!({ "do": "delete_page", "page": page }), json!({ "do": "put_back", "page": page })),
        ] {
            act(&mut p, gone);
            assert_eq!(act(&mut p, json!({ "do": "db_read", "page": db }))["rows"].as_array().unwrap().len(), 1);
            assert_eq!(listed(&mut p, &page), Value::Null);
            assert_eq!(act(&mut p, json!({ "do": "deleted" }))["pages"].as_array().unwrap().len(), 1);
            act(&mut p, back);
            assert_eq!(act(&mut p, json!({ "do": "db_read", "page": db }))["rows"].as_array().unwrap().len(), 2);
            assert_eq!(act(&mut p, json!({ "do": "read", "page": page }))["blocks"][0]["text"], "from the shop");
        }
        // a copy of the table has copies of its rows' pages
        let copy = act(&mut p, json!({ "do": "duplicate", "page": db }))["id"].as_str().unwrap().to_string();
        let its = open(&mut p, &copy, "r1");
        assert_ne!(its, page);
        let r = act(&mut p, json!({ "do": "read", "page": its }));
        assert_eq!((&r["title"], &r["blocks"][0]["text"], &r["row"]["db"]), (&json!("Tiles"), &json!("from the shop"), &json!(copy)));
        // an app that knows nothing of this deletes the row alone: the page stands under the table
        p.page_doc(&db).unwrap().delete_row("r1").unwrap();
        let n = listed(&mut p, &page);
        assert_eq!((&n["title"], n.get("row").is_some_and(|r| *r == true)), (&json!("Tiles"), false));
    }

    #[test]
    fn a_row_is_copied_with_its_cells_and_its_page() {
        let mut p = Pages::new([7; 32]);
        let db = costs(&mut p);
        let page = open(&mut p, &db, "r1");
        let b = act(&mut p, json!({ "do": "read", "page": page }))["blocks"][0]["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": b, "text": "from the shop" }] }));
        let inner = act(&mut p, json!({ "do": "add_page", "section": "private", "parent": page }))["id"].as_str().unwrap().to_string();
        let new = act(&mut p, json!({ "do": "duplicate", "page": db, "row": "r1" }))["id"].as_str().unwrap().to_string();
        let rows = act(&mut p, json!({ "do": "db_read", "page": db }))["rows"].as_array().unwrap().clone();
        assert_eq!(rows.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["r1", &new, "r2"]);
        assert_eq!(rows[0]["cells"], rows[1]["cells"]);
        // its page is one of its own, with what is in it
        let its = open(&mut p, &db, &new);
        let r = act(&mut p, json!({ "do": "read", "page": its }));
        assert_eq!((&r["title"], &r["blocks"][0]["text"], &r["row"]["db"]), (&json!("Tiles"), &json!("from the shop"), &json!(db)));
        let tree = act(&mut p, json!({ "do": "open" }))["tree"].as_array().unwrap().clone();
        assert!(tree.iter().any(|n| n["parent"] == its.as_str() && n["id"] != inner.as_str()));
        let b = r["blocks"][0]["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": its, "edits": [{ "do": "set_text", "block": b, "text": "other" }] }));
        assert_eq!(act(&mut p, json!({ "do": "read", "page": page }))["blocks"][0]["text"], "from the shop");
        // one that has no page yet gets none; one that is not there is not copied
        let second = act(&mut p, json!({ "do": "duplicate", "page": db, "row": "r2" }))["id"].as_str().unwrap().to_string();
        assert_eq!(listed(&mut p, &page_of(&db, &second)), Value::Null);
        assert!(p.handle(&json!({ "do": "duplicate", "page": db, "row": "gone" })).is_err());
        assert!(p.handle(&json!({ "do": "duplicate", "page": page, "row": "r1" })).is_err());
    }

    #[test]
    fn one_row_opened_on_two_devices_is_one_page() {
        let mut a = Pages::new([7; 32]);
        let db = costs(&mut a);
        let mut b = Pages::new([8; 32]);
        let carry = |from: &mut Pages, to: &mut Pages| {
            let ids: Vec<DocId> = from.pages.keys().copied().collect();
            for id in ids {
                let all = from.pages[&id].snapshot().unwrap();
                let dev = to.device;
                to.pages.entry(id).or_insert_with(|| Doc::new(id, &dev).unwrap()).import(&all).unwrap();
            }
            let all = from.sidebar(PRIVATE).unwrap().snapshot().unwrap();
            to.sidebar(PRIVATE).unwrap().import(&all).unwrap();
        };
        carry(&mut a, &mut b);
        let page = open(&mut a, &db, "r1");
        assert_eq!(open(&mut b, &db, "r1"), page);
        let inner = act(&mut b, json!({ "do": "add_page", "section": "private", "parent": page }))["id"].as_str().unwrap().to_string();
        for (p, t) in [(&mut a, "from a"), (&mut b, "from b")] {
            let at = act(p, json!({ "do": "read", "page": page }))["blocks"][0]["id"].clone();
            act(p, json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": at, "text": t }] }));
        }
        carry(&mut a, &mut b);
        carry(&mut b, &mut a);
        for p in [&mut a, &mut b] {
            let tree = act(p, json!({ "do": "open" }))["tree"].as_array().unwrap().clone();
            assert_eq!(tree.iter().filter(|n| n["id"] == page).count(), 1);
            assert_eq!(tree.iter().find(|n| n["id"] == inner).unwrap()["parent"], page);
            let said = act(p, json!({ "do": "read", "page": page }))["blocks"].to_string();
            assert!(said.contains("from a") && said.contains("from b"), "{said}");
            act(p, json!({ "do": "delete_page", "page": page }));
            assert_eq!(listed(p, &page), Value::Null, "deleted once is deleted");
            assert_eq!(act(p, json!({ "do": "deleted" }))["pages"].as_array().unwrap().len(), 1);
            act(p, json!({ "do": "put_back", "page": page }));
            assert_eq!(act(p, json!({ "do": "deleted" }))["pages"].as_array().unwrap().len(), 0);
            assert_eq!(act(p, json!({ "do": "db_read", "page": db }))["rows"].as_array().unwrap().len(), 2);
        }
    }
}
