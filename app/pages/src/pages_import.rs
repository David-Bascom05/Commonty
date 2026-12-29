//! A folder made into pages, one file at a time (docs/design/pages.md, Export and
//! import): the window asks for a plan, then for each page of it, so that one file
//! that cannot come in stops nothing after it. A page's id is worked out from the
//! folder's page and the file's place, so the same folder brought in again makes
//! none twice.

use super::*;
use commonty_pages_core::formula::Value as Cell;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const MAX_FILE: usize = 20_000_000;

#[derive(Clone, Copy, PartialEq)]
enum What { Page, Table }

struct File {
    raw: String,
    folder: Vec<String>,
    // its name without what comes after the dot, as it is and as it is shown
    stem: String,
    name: String,
    what: What,
}

fn id_of(top: &str, place: &str) -> String {
    let h = Sha256::digest(format!("commonty pages import 1\0{top}\0{place}"));
    hex(&h[..16].try_into().unwrap_or([0u8; 16]))
}

fn what_is(name: &str) -> Option<(What, &str)> {
    let (stem, end) = name.rsplit_once('.')?;
    match end.to_lowercase().as_str() {
        "md" | "markdown" | "txt" | "html" | "htm" => Some((What::Page, stem)),
        // Notion writes a table twice: the view it was in, and all of it
        "csv" => Some((What::Table, stem.strip_suffix("_all").unwrap_or(stem))),
        _ => None,
    }
}

struct Plan<'a> { top: &'a str, files: &'a [File], done: HashSet<String>, steps: Vec<Value> }

impl Plan<'_> {
    // the page a folder is: that of the file of its name beside it, or one of its own
    fn folder(&mut self, at: &[String]) -> (String, bool) {
        let Some((name, above)) = at.split_last() else { return (self.top.to_string(), false) };
        let same = self.files.iter().filter(|f| f.folder == above && f.name == *name).min_by_key(|f| f.what == What::Table);
        if let Some(f) = same { return (self.file(f), f.what == What::Table); }
        let place = format!("{}/", at.join("/"));
        let page = id_of(self.top, &place);
        if self.done.insert(page.clone()) {
            let (parent, _) = self.folder(above);
            self.steps.push(json!({ "page": page, "parent": parent, "kind": "folder", "title": name }));
        }
        (page, false)
    }

    fn file(&mut self, f: &File) -> String {
        let page = id_of(self.top, &format!("{}/{}{}", f.folder.join("/"), f.stem, if f.what == What::Table { "\0table" } else { "" }));
        if self.done.insert(page.clone()) {
            let (parent, in_table) = self.folder(&f.folder);
            let kind = match f.what { What::Table => "table", What::Page if in_table => "row", What::Page => "page" };
            self.steps.push(json!({ "path": f.raw, "page": page, "parent": parent, "kind": kind, "title": f.name }));
        }
        page
    }
}

impl Pages {
    /// What a folder's files become, those above before those in them: `{ top, steps, out }`,
    /// `out` those that are no page, picture or table by themselves
    pub(super) fn import_plan(&mut self, a: &Value) -> Result<Value, String> {
        let section = a["section"].as_str().unwrap_or(PRIVATE).to_string();
        let (mut files, mut out) = (vec![], vec![]);
        let mut all: Vec<(Vec<String>, &str)> = vec![];
        for p in a["paths"].as_array().ok_or("no files")? {
            let raw = p.as_str().ok_or("a file has a path")?;
            let parts: Vec<String> = raw.split(['/', '\\']).filter(|p| !p.is_empty() && *p != "." && *p != "..").map(str::to_string).collect();
            if !parts.is_empty() { all.push((parts, raw)); }
        }
        // a picked folder's own name is on every file, and is its page's
        let name = all.first().map(|(p, _)| p[0].clone()).filter(|r| all.iter().all(|(p, _)| p.len() > 1 && p[0] == *r));
        for (mut parts, raw) in all {
            if name.is_some() { parts.remove(0); }
            let file = parts.pop().unwrap_or_default();
            if file.starts_with('.') || parts.iter().any(|p| p.starts_with('.') || p == "__MACOSX") { out.push(json!({ "path": raw, "hidden": true })); continue; }
            match what_is(&file) {
                Some((what, stem)) => files.push(File { raw: raw.to_string(), folder: parts.iter().map(|p| clean_name(p)).collect(), stem: stem.to_string(), name: clean_name(stem), what }),
                None => out.push(json!({ "path": raw })),
            }
        }
        // (all of a table comes before the one view of it, which is then the same page)
        files.sort_by(|a, b| (&a.folder, &a.stem, std::cmp::Reverse(a.raw.len())).cmp(&(&b.folder, &b.stem, std::cmp::Reverse(b.raw.len()))));
        if files.is_empty() { return Err("There is no Markdown, HTML, text or CSV file in that folder".into()); }
        let name = name.map_or("Import".to_string(), |n| clean_name(&n));
        let plan = |top: &str, files: &[File]| {
            let mut p = Plan { top, files, done: HashSet::new(), steps: vec![] };
            for f in files { p.file(f); }
            p.steps
        };
        // brought in before: the page that the ids of these are worked out from. The first
        // files say it, for every page there is is asked
        let some = &files[..files.len().min(50)];
        let every: Vec<String> = self.every_page().into_iter().map(|(p, _)| p).collect();
        let here: HashSet<&str> = every.iter().map(String::as_str).collect();
        let place = |s: &Value| s["page"].as_str().unwrap_or_default().to_string();
        let was = every.iter().find(|t| plan(t, some).iter().any(|s| here.contains(place(s).as_str()))).cloned();
        // or stopped before the first file of it
        let was = was.or_else(|| {
            let over = a["parent"].as_str().map(str::to_string);
            let l: Vec<String> = self.all_nodes().into_iter().filter(|(s, n, p)| *s == section && *p == over && n.kind == "page" && n.title == name && n.children.is_empty()).map(|(_, n, _)| n.page).collect();
            l.into_iter().find(|p| !self.filled(p))
        });
        let new = was.is_none();
        let had = was.as_ref().map_or(0, |t| plan(t, &files).iter().filter(|s| here.contains(place(s).as_str())).count());
        let top = match was {
            Some(t) => { self.restore_page(&t)?; t }
            None => {
                let t = self.add_page(&json!({ "section": section, "parent": a["parent"] }))?["id"].as_str().ok_or("no page")?.to_string();
                self.set_title_of(&t, &name)?;
                t
            }
        };
        Ok(json!({ "steps": plan(&top, &files), "top": top, "new": new, "had": had, "out": out }))
    }

    // whether a page has more than the one empty line it was made with
    fn filled(&mut self, page: &str) -> bool {
        self.page_doc(page).is_ok_and(|d| {
            let b = d.blocks();
            !d.order().is_empty() || b.len() > 1 || b.iter().any(|b| b.kind != "text" || b.text.iter().any(|s| !s.text.is_empty()))
        })
    }

    /// One step of the plan: `{ id, had, notes }`. With pictures or files in its text it
    /// first says which (`wants`), and is asked again with where each of them is kept
    pub(super) fn import_page(&mut self, a: &Value) -> Result<Value, String> {
        let (page, parent) = (a["page"].as_str().ok_or("no page")?.to_string(), a["parent"].as_str().ok_or("no parent")?.to_string());
        let title = a["title"].as_str().unwrap_or_default();
        let text = a["text"].as_str().unwrap_or_default();
        if text.len() > MAX_FILE { return Err("larger than 20 MB".into()); }
        let kind = a["kind"].as_str().unwrap_or("page");
        let there = self.every_page().iter().any(|(p, _)| *p == page);
        if there { self.restore_page(&page)?; }
        if there && (kind == "folder" || self.filled(&page)) { return Ok(json!({ "id": page, "had": true })); }
        let (section, over) = self.find(&parent).ok_or("the page it stands in is not here")?;
        if kind == "table" { return self.import_table(&page, &section, Some(&parent), title, text, there); }
        let lower = a["path"].as_str().unwrap_or_default().to_lowercase();
        let mut parsed = if kind == "folder" { Default::default() } else if lower.ends_with(".html") || lower.ends_with(".htm") { crate::pages_md::import_html(text) } else { crate::pages_md::import_markdown(text)? };
        if parsed.0.is_empty() { parsed.0 = title.to_string(); }
        // (a row's page is the row's: the table has it already)
        let mut own = None;
        if kind == "row" && over.kind == "database" {
            let rows: Vec<String> = { let d = self.page_doc(&parent)?; let r = d.rows(); d.order().into_iter().filter(|id| r[id].get("name") == Some(&Cell::Text(parsed.0.clone()))).collect() };
            for row in &rows {
                let id = rows::page_of(&parent, row);
                if self.find(&id).is_some() && self.filled(&id) { continue; }
                own = Some((row.clone(), id));
                break;
            }
            if own.is_none() && !rows.is_empty() { return Ok(json!({ "id": rows::page_of(&parent, &rows[0]), "had": true })); }
            // its cells stand over its text in the file
            let names: Vec<String> = self.page_doc(&parent)?.schema().values().filter_map(|c| c["name"].as_str().map(|n| format!("{n}:"))).collect();
            let cells = |b: &Value| b["type"] == "text" && b["text"].as_str().is_some_and(|t| t.lines().all(|l| names.iter().any(|n| l.starts_with(n))));
            if own.is_some() && parsed.1.first().is_some_and(cells) { parsed.1.remove(0); }
        }
        let id = own.as_ref().map_or(page.clone(), |(_, id)| id.clone());
        let found = crate::pages_md::found(text, &lower);
        if !found.is_empty() && !a["files"].is_object() { return Ok(json!({ "id": id, "wants": found })); }
        let blocks = crate::pages_md::placed(parsed.1, &found, &a["files"]);
        match own {
            Some((row, _)) => { self.open_row(&json!({ "page": parent, "row": row }))?; }
            None if !there => {
                // (a table has rows only: a page that is none stands beside it)
                let parent = if over.kind == "database" { self.all_nodes().into_iter().find(|(_, n, _)| n.page == parent).and_then(|(_, _, p)| p) } else { Some(parent) };
                self.add_page_as(unhex(&page).ok_or("not a page")?, &json!({ "section": section, "parent": parent }))?;
                self.set_title_of(&page, &parsed.0)?;
            }
            None => {}
        }
        self.fill(&id, &blocks)?;
        Ok(json!({ "id": id, "had": false }))
    }

    pub(super) fn import_table(&mut self, page: &str, section: &str, parent: Option<&str>, title: &str, text: &str, there: bool) -> Result<Value, String> {
        let mut lines = csv(text).into_iter();
        let head = lines.next().ok_or("it is empty")?;
        if head.len() > db::MAX_COLUMNS { return Err(format!("it has more than {} columns", db::MAX_COLUMNS)); }
        let head: Vec<String> = head.into_iter().map(unkept).collect();
        let mut rows: Vec<Vec<String>> = lines.map(|r| r.into_iter().map(unkept).collect()).collect();
        let mut notes = vec![];
        if rows.len() > db::MAX_ROWS {
            notes.push(format!("{} rows after the first {} did not come in", rows.len() - db::MAX_ROWS, db::MAX_ROWS));
            rows.truncate(db::MAX_ROWS);
        }
        if rows.iter().any(|r| r.len() > head.len() && r[head.len()..].iter().any(|c| !c.is_empty())) { notes.push("cells beside the last column did not come in".into()); }
        let mut cut = 0;
        for c in rows.iter_mut().flatten().filter(|c| c.len() > db::MAX_CELL) {
            let mut n = db::MAX_CELL;
            while !c.is_char_boundary(n) { n -= 1; }
            c.truncate(n);
            cut += 1;
        }
        if cut > 0 { notes.push(format!("{cut} {} cut to {} bytes", if cut == 1 { "cell was" } else { "cells were" }, db::MAX_CELL)); }
        if !there { self.add_page_as(unhex(page).ok_or("not a page")?, &json!({ "section": section, "parent": parent, "kind": "database" }))?; }
        self.set_title_of(page, title)?;
        let d = self.page_doc(page)?;
        let kinds: Vec<&str> = (0..head.len()).map(|i| if i == 0 { "text" } else { kind_of(rows.iter().filter_map(|r| r.get(i))) }).collect();
        let ids: Vec<String> = (0..head.len()).map(|i| if i == 0 { "name".into() } else { format!("c{i:03}") }).collect();
        for (i, h) in head.iter().enumerate() {
            let name: String = h.trim().chars().take(80).collect();
            d.set_schema(&ids[i], &json!({ "name": if name.is_empty() { format!("Column {}", i + 1) } else { name }, "type": kinds[i] })).map_err(err)?;
        }
        for (n, r) in rows.iter().enumerate() {
            let row = format!("i{n}");
            d.add_row(&row, usize::MAX).map_err(err)?;
            for (i, c) in r.iter().enumerate().take(head.len()).filter(|(_, c)| !c.trim().is_empty()) {
                let v = match kinds[i] {
                    "number" => Cell::Num(c.trim().parse().map_err(|_| "not a number")?),
                    "checkbox" => Cell::Bool(c.trim().eq_ignore_ascii_case("yes")),
                    _ => Cell::Text(c.clone()),
                };
                d.set_cell(&row, &ids[i], &v).map_err(err)?;
            }
        }
        self.touched.push(unhex(page).ok_or("not a page")?);
        Ok(json!({ "id": page, "had": false, "notes": notes }))
    }
}

// what all the cells of a column are: a number only where it is written back the same
fn kind_of<'a>(cells: impl Iterator<Item = &'a String>) -> &'static str {
    let all: Vec<&str> = cells.map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
    if all.is_empty() { return "text"; }
    let plain = |c: &&str| c.len() < 16 && c.parse::<f64>().is_ok_and(|n| n.is_finite()) && {
        let whole = c.trim_start_matches('-').split('.').next().unwrap_or_default();
        !whole.is_empty() && whole.bytes().all(|b| b.is_ascii_digit()) && (whole == "0" || !whole.starts_with('0'))
    };
    if all.iter().all(plain) { return "number"; }
    if all.iter().all(|c| c.eq_ignore_ascii_case("yes") || c.eq_ignore_ascii_case("no")) { return "checkbox"; }
    "text"
}

// Words a spreadsheet would work out as a formula of its own, whoever wrote them, maybe
// behind marks that already keep others from it. A number is no formula
fn works_out(t: &str) -> bool { t.trim_start_matches('\'').starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) && t.trim().parse::<f64>().is_err() }
// a mark before them keeps them words there, and is taken off when they come back
fn kept(t: &str) -> String { if works_out(t) { format!("'{t}") } else { t.to_string() } }
fn unkept(t: String) -> String { match t.strip_prefix('\'') { Some(rest) if works_out(rest) => rest.to_string(), _ => t } }

/// A table as a CSV text, its first row the columns' names. (The mark at its start says to a
/// spreadsheet that it is UTF-8)
pub(super) fn written(table: &Value) -> String {
    let mut out = String::from("\u{feff}");
    for r in table["table"]["rows"].as_array().into_iter().flatten() {
        let cells: Vec<String> = r["cells"].as_array().into_iter().flatten().map(|c| {
            let t = &kept(c["text"].as_str().unwrap_or_default());
            if t.contains([',', ';', '\t', '"', '\n', '\r']) || t.trim() != t { format!("\"{}\"", t.replace('"', "\"\"")) } else { t.to_string() }
        }).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The rows of a CSV text: commas, semicolons or tabs, by its first line
fn csv(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let mut quoted = false;
    let first: String = text.chars().take_while(|c| { if *c == '"' { quoted = !quoted; } quoted || *c != '\n' }).collect();
    let mut inside = false;
    let mut count = [(',', 0), (';', 0), ('\t', 0)];
    for c in first.chars() {
        if c == '"' { inside = !inside; }
        if !inside { if let Some(x) = count.iter_mut().find(|x| x.0 == c) { x.1 += 1; } }
    }
    let by = count.iter().rev().max_by_key(|x| x.1).map_or(',', |x| x.0);
    let (mut rows, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => { cell.push('"'); it.next(); }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            '\r' if !quoted && it.peek() == Some(&'\n') => {}
            '\n' if !quoted => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)); }
            c if c == by && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() { row.push(cell); rows.push(row); }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn act(p: &mut Pages, a: Value) -> Value { p.handle(&a).unwrap() }
    fn tree(p: &mut Pages) -> Vec<(String, String)> {
        let t = act(p, json!({ "do": "open" }))["tree"].clone();
        let t = t.as_array().unwrap();
        let name = |id: &Value| t.iter().find(|n| n["id"] == *id).map_or(String::new(), |n| n["title"].as_str().unwrap().to_string());
        t.iter().map(|n| (n["title"].as_str().unwrap().to_string(), name(&n["parent"]))).collect()
    }
    #[test]
    fn a_file_alone_is_a_page_or_a_table_by_its_name() {
        let mut p = Pages::new([7; 32]);
        let mut take = |name: &str, text: &str| act(&mut p, json!({ "do": "import", "section": "private", "name": name, "markdown": text }));
        let table = take("Costs of it.CSV", "Name,Cost\nTiles,350\nPaint,40\n")["id"].as_str().unwrap().to_string();
        let web = take("trip.html", "<body><p>Pack the <b>tent</b></p></body>")["id"].as_str().unwrap().to_string();
        let text = take("Notes.txt", "one line")["id"].as_str().unwrap().to_string();
        let tree = act(&mut p, json!({ "do": "open" }))["tree"].clone();
        let of = |id: &str| tree.as_array().unwrap().iter().find(|n| n["id"] == id).map(|n| (n["title"].clone(), n["kind"].clone(), n["parent"].clone())).unwrap();
        assert_eq!(of(&table), (json!("Costs of it"), json!("database"), json!(null)));
        assert_eq!(of(&web).0, "trip");
        assert_eq!(of(&text).0, "Notes");
        let rows = act(&mut p, json!({ "do": "export", "page": table, "format": "csv" }))["text"].as_str().unwrap().to_string();
        assert_eq!(csv(&rows), [["Name", "Cost"], ["Tiles", "350"], ["Paint", "40"]]);
        assert!(p.handle(&json!({ "do": "import", "section": "private", "name": "none.csv", "markdown": "" })).is_err());
    }

    #[test]
    fn words_go_out_as_words_and_never_as_a_formula() {
        let mut p = Pages::new([7; 32]);
        let db = act(&mut p, json!({ "do": "add_page", "section": "private", "kind": "database" }))["id"].as_str().unwrap().to_string();
        let words = ["=1+1", "=HYPERLINK(\"https://example.org\";\"x\")", "+49 30 1234", "-", "- milk", "@ravi", "\t=1", "'=1", "''@x", "'tis", "a=b", "-5", "it's"];
        let mut edits = vec![json!({ "do": "add_column", "column": "n", "def": { "name": "=Cost", "type": "number" } })];
        for (i, w) in words.iter().enumerate() {
            edits.push(json!({ "do": "add_row", "row": format!("r{i:02}") }));
            edits.push(json!({ "do": "set_cell", "row": format!("r{i:02}"), "prop": "name", "value": w }));
            edits.push(json!({ "do": "set_cell", "row": format!("r{i:02}"), "prop": "n", "value": -2.5 }));
        }
        act(&mut p, json!({ "do": "db_edit", "page": db, "edits": edits }));
        let out = act(&mut p, json!({ "do": "export", "page": db, "format": "csv" }))["text"].as_str().unwrap().to_string();
        let got = csv(&out);
        assert_eq!(got[0], ["Name", "'=Cost"]);
        assert!(got.iter().flatten().all(|c| c.parse::<f64>().is_ok() || !c.starts_with(['=', '+', '-', '@', '\t', '\r'])), "{out}");
        assert!(got[1..].iter().all(|r| r[1] == "-2.5"), "a number stays one");
        // and back they are what was written
        let id = act(&mut p, json!({ "do": "import", "section": "private", "name": "Costs.csv", "markdown": out }))["id"].clone();
        let t = act(&mut p, json!({ "do": "db_read", "page": id }));
        assert_eq!(t["rows"].as_array().unwrap().iter().map(|r| r["cells"]["name"].as_str().unwrap()).collect::<Vec<_>>(), words);
        assert_eq!((&t["columns"][1]["name"], &t["columns"][1]["type"]), (&json!("=Cost"), &json!("number")));
    }

    #[test]
    fn a_database_goes_out_as_csv_and_comes_in_again() {
        let mut p = Pages::new([7; 32]);
        let db = act(&mut p, json!({ "do": "add_page", "section": "private", "kind": "database", "title": "Costs" }))["id"].clone();
        act(&mut p, json!({ "do": "edit", "page": db, "edits": [{ "do": "set_title", "title": "Costs" }] }));
        act(&mut p, json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "n", "def": { "name": "How much", "type": "number" } }, { "do": "add_column", "column": "k", "def": { "name": "Paid", "type": "checkbox" } },
            { "do": "add_column", "column": "s", "def": { "name": "Room", "type": "select", "options": ["Bath, small"] } },
            { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles \"white\", 20\ntwo boxes" }, { "do": "set_cell", "row": "r1", "prop": "n", "value": 12.5 }, { "do": "set_cell", "row": "r1", "prop": "k", "value": true }, { "do": "set_cell", "row": "r1", "prop": "s", "value": "Bath, small" },
            { "do": "add_row", "row": "r2" }, { "do": "set_cell", "row": "r2", "prop": "name", "value": " Grün" }, { "do": "set_view", "view": "first", "set": { "order": ["name", "n", "k", "s"] } }] }));
        assert_eq!(act(&mut p, json!({ "do": "export_place", "page": db, "format": "csv" }))["name"], "Costs.csv");
        let out = act(&mut p, json!({ "do": "export", "page": db, "format": "csv" }))["text"].as_str().unwrap().to_string();
        assert_eq!(csv(&out), [["Name", "How much", "Paid", "Room"], ["Tiles \"white\", 20\ntwo boxes", "12.5", "yes", "Bath, small"], [" Grün", "", "", ""]], "{out}");
        let again = act(&mut p, json!({ "do": "import_plan", "paths": ["Costs.csv"] }))["steps"][0].clone();
        let r = act(&mut p, json!({ "do": "import_page", "page": again["page"], "parent": again["parent"], "title": again["title"], "kind": again["kind"], "text": out }));
        let t = act(&mut p, json!({ "do": "db_read", "page": r["id"] }));
        assert_eq!(t["columns"].as_array().unwrap().iter().map(|c| c["type"].as_str().unwrap()).collect::<Vec<_>>(), ["text", "number", "checkbox", "text"], "{t}");
        for f in ["html", "markdown"] {
            let t = act(&mut p, json!({ "do": "export", "page": db, "format": f }))["text"].as_str().unwrap().to_string();
            assert!(["Costs", "How much", "Bath, small"].iter().all(|w| t.contains(w)), "{t}");
        }
        assert!(act(&mut p, json!({ "do": "export", "page": db, "format": "pdf" }))["base64"].as_str().unwrap().len() > 100);
        // a page is no table
        let page = act(&mut p, json!({ "do": "add_page", "section": "private" }))["id"].clone();
        assert!(p.handle(&json!({ "do": "export", "page": page, "format": "csv" })).is_err());
    }

    fn page(p: &mut Pages, title: &str) -> Value {
        let id = act(p, json!({ "do": "open" }))["tree"].as_array().unwrap().iter().find(|n| n["title"] == title).unwrap_or_else(|| panic!("no {title}"))["id"].clone();
        let mut r = act(p, json!({ "do": "read", "page": id }));
        r["id"] = id;
        r
    }

    /// As the window does it: each step, its pictures from the folder, and what went wrong
    pub fn bring(p: &mut Pages, files: &[(&str, &str)]) -> (Value, Vec<String>) {
        let plan = act(p, json!({ "do": "import_plan", "section": "private", "paths": files.iter().map(|f| f.0).collect::<Vec<_>>() }));
        let (mut real, mut said) = (HashMap::new(), vec![]);
        for s in plan["steps"].as_array().unwrap() {
            let mut s = s.clone();
            let planned = s["page"].as_str().unwrap().to_string();
            if let Some(r) = real.get(s["parent"].as_str().unwrap()) { s["parent"] = json!(r); }
            s["do"] = json!("import_page");
            if let Some(f) = s["path"].as_str() { s["text"] = json!(files.iter().find(|x| x.0 == f).unwrap().1); }
            let mut r = p.handle(&s);
            if let Ok(w) = r.as_ref().map(|r| r["wants"].clone()) { if w.is_array() {
                s["files"] = w.as_array().unwrap().iter().map(|w| (w["at"].to_string(), if w["base64"].is_string() || files.iter().any(|f| f.0.ends_with(w["path"].as_str().unwrap())) { json!({ "name": format!("kept/{}", w["name"].as_str().unwrap()), "size": 3 }) } else { Value::Null })).collect::<serde_json::Map<_, _>>().into();
                r = p.handle(&s);
            } }
            match r {
                Ok(r) => { real.insert(planned, r["id"].as_str().unwrap().to_string()); if r["had"] == true { said.push(format!("had {}", s["title"].as_str().unwrap())); } for n in r["notes"].as_array().into_iter().flatten() { said.push(n.as_str().unwrap().into()); } }
                Err(e) => said.push(format!("{}: {e}", s["path"].as_str().unwrap_or("?"))),
            }
        }
        (plan, said)
    }

    #[test]
    fn one_file_that_fails_stops_nothing_and_a_second_time_doubles_none() {
        let mut p = Pages::new([7; 32]);
        let long = format!("before\n\n![A cat](data:image/png;base64,{})\n\nafter", "A".repeat(30_000));
        let (words, many) = ("word ".repeat(30_000), "a\n".repeat(crate::pages_md::MAX_LINES + 1));
        let files = [("V/A.md", "one"), ("V/B.md", long.as_str()), ("V/C.md", many.as_str()), ("V/D.md", words.as_str()), ("V/In/E.txt", "five"), ("V/x.bin", "")];
        let (plan, said) = bring(&mut p, &files);
        assert_eq!((said, &plan["out"]), (vec!["V/C.md: that file is too large for a page".to_string()], &json!([{ "path": "V/x.bin" }])));
        let there = [("V", ""), ("A", "V"), ("B", "V"), ("D", "V"), ("In", "V"), ("E", "In")].map(|(a, b)| (a.to_string(), b.to_string()));
        assert_eq!(tree(&mut p), there);
        let b = page(&mut p, "B");
        assert_eq!(b["blocks"].as_array().unwrap().iter().map(|b| (b["type"].as_str().unwrap(), b["text"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default())).collect::<Vec<_>>(),
            [("text", "before", ""), ("file", "", "kept/A cat.png"), ("text", "after", "")]);
        // a long line is there whole, in lines a page takes
        let d: Vec<String> = page(&mut p, "D")["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap().to_string()).collect();
        assert!(d.len() > 1 && d.iter().all(|t| t.len() <= MAX_TEXT) && d.concat() == words);
        // again: nothing twice, what the person wrote and renamed since stays, one deleted comes back
        let (a, e) = (page(&mut p, "A"), page(&mut p, "E"));
        act(&mut p, json!({ "do": "edit", "page": a["id"], "edits": [{ "do": "set_title", "title": "Mine" }, { "do": "set_text", "block": a["blocks"][0]["id"], "text": "one, and more" }] }));
        act(&mut p, json!({ "do": "delete_page", "page": e["id"] }));
        let (_, said) = bring(&mut p, &files);
        assert_eq!(said.iter().filter(|s| s.starts_with("had ")).count(), 5);
        assert_eq!((tree(&mut p).len(), page(&mut p, "Mine")["blocks"][0]["text"].as_str(), page(&mut p, "E")["blocks"][0]["text"].as_str()), (6, Some("one, and more"), Some("five")));
    }

    #[test]
    fn more_than_two_thousand_files_all_come_in() {
        let mut p = Pages::new([7; 32]);
        let names: Vec<String> = (0..2_300).map(|i| format!("V/{i}.md")).collect();
        let plan = act(&mut p, json!({ "do": "import_plan", "section": "private", "paths": names }));
        assert_eq!(plan["steps"].as_array().unwrap().len(), 2_300);
        // and with pages there, the same folder is known again
        let files: Vec<(&str, &str)> = names.iter().take(200).map(|n| (n.as_str(), "")).collect();
        bring(&mut p, &files);
        assert_eq!(tree(&mut p).len(), 201, "the page of the plan above is this folder's");
        let again = act(&mut p, json!({ "do": "import_plan", "section": "private", "paths": names }));
        assert_eq!((&again["top"], again["steps"][0]["page"].as_str()), (&plan["top"], plan["steps"][0]["page"].as_str()));
    }

    #[test]
    fn a_notion_export_is_its_pages_tables_and_pictures() {
        let mut p = Pages::new([7; 32]);
        let id = "0123456789abcdef0123456789abcdef";
        let own = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let files = [
            (own(format!("Export/Home {id}.md")), "# Home\n\nSee ![plan](Home/floor%20plan.png) and [the lease](Home/lease.pdf)\n\n![gone](Home/no.png)"),
            ("Export/Home/floor plan.png", ""), ("Export/Home/lease.pdf", ""),
            (own(format!("Export/Home/Tasks {id}.csv")), "Name,Done\nTiles,Yes\n"),
            (own(format!("Export/Home/Tasks {id}_all.csv")), "\u{feff}Name,Cost,Done,Code,Note\r\nTiles,12.5,Yes,007,\"two, \"\"big\"\"\nboxes\"\r\nPaint,40,No,8,\r\n"),
            (own(format!("Export/Home/Tasks/Tiles {id}.md")), "# Tiles\n\nCost: 12.5\nDone: Yes\n\nFrom the shop"),
            (own(format!("Export/Home/Tasks/Lost {id}.md")), "# Lost\n\nno row"),
        ];
        let (_, said) = bring(&mut p, &files);
        assert_eq!(said, Vec::<String>::new());
        let pairs = [("Export", ""), ("Home", "Export"), ("Tasks", "Home"), ("Tiles", "Tasks"), ("Lost", "Home")];
        let mut t = tree(&mut p);
        let mut want: Vec<(String, String)> = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        t.sort(); want.sort();
        assert_eq!(t, want);
        let home = page(&mut p, "Home");
        assert_eq!(home["blocks"].as_array().unwrap().iter().filter(|b| b["type"] != "page").map(|b| (b["type"].as_str().unwrap(), b["text"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default())).collect::<Vec<_>>(),
            [("text", "See", ""), ("file", "", "kept/floor plan.png"), ("text", "and", ""), ("file", "", "kept/lease.pdf"), ("text", "gone", "")]);
        let db = page(&mut p, "Tasks")["id"].clone();
        let r = act(&mut p, json!({ "do": "db_read", "page": db }));
        let kinds: HashMap<&str, &str> = r["columns"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap(), c["type"].as_str().unwrap())).collect();
        assert_eq!(kinds, HashMap::from([("Name", "text"), ("Cost", "number"), ("Done", "checkbox"), ("Code", "text"), ("Note", "text")]));
        let c = &r["rows"][0]["cells"];
        assert_eq!((r["rows"].as_array().unwrap().len(), &c["c001"], &c["c002"], &c["c003"], &c["c004"]), (2, &json!(12.5), &json!(true), &json!("007"), &json!("two, \"big\"\nboxes")));
        assert_eq!(page(&mut p, "Tiles")["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap()).collect::<Vec<_>>(), ["From the shop"], "its cells are the table's");
        bring(&mut p, &files);
        assert_eq!(tree(&mut p).len(), 5);
    }

    #[test]
    fn a_table_of_any_program_and_what_did_not_fit_is_said() {
        assert_eq!(csv("a;b\n1,5;\"x;y\"\n"), [["a", "b"], ["1,5", "x;y"]]);
        assert_eq!(csv("a\tb\n\n1\t2"), [["a", "b"], ["1", "2"]]);
        assert!(csv("").is_empty());
        let mut p = Pages::new([7; 32]);
        let (long, wide) = (format!("Name,B\nx,{}\ny,1,2\n", "é".repeat(6_000)), "a,".repeat(101));
        let (_, said) = bring(&mut p, &[("V/t.csv", &long), ("V/wide.csv", &wide), ("V/none.csv", "")]);
        assert_eq!(said, ["V/none.csv: it is empty", "cells beside the last column did not come in", "1 cell was cut to 10000 bytes", "V/wide.csv: it has more than 100 columns"]);
    }
}
