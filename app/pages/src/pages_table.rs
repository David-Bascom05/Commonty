//! Plain tables in a page. A table is a block that holds `col` and `row`
//! blocks, and a row holds `cell` blocks, each naming its column: so a cell is
//! typed in, marked, undone and joined with what others wrote like any line.
//! A version that knows no tables shows the table's own words, which say so
//! (`NOTE`), and keeps what is in it; what is typed behind them there stands
//! under the table here
use super::*;

/// The table's own words, for a version that cannot show it
pub const NOTE: &str = "Table (update Commonty to see it) ";
/// The most cells a table grows to
pub const MAX_CELLS: usize = 5_000;

/// Whatever an older version made of its line: what holds rows is a table
pub(super) fn is(b: &Block) -> bool {
    b.kind == "table" || b.children.iter().any(|c| c.kind == "row")
}

/// Where a block's words begin, in UTF-16 units: behind the note
pub(super) fn lead(b: &Block) -> usize {
    if is(b) && plain(b).starts_with(NOTE) { utf16(NOTE) } else { 0 }
}

/// The words of a block and of every cell in it
pub(super) fn words(b: &Block) -> Vec<String> {
    if !is(b) { return vec![plain(b)]; }
    let mut out = vec![plain(b).strip_prefix(NOTE).map(str::to_string).unwrap_or_else(|| plain(b))];
    out.extend(rows(b).1.iter().flat_map(|r| r.cells.iter().flatten().map(|c| plain(c))));
    out.retain(|t| !t.is_empty());
    out
}

pub(super) fn find<'a>(blocks: &'a [Block], id: &str) -> Option<&'a Block> {
    blocks.iter().find_map(|b| if b.id == id { Some(b) } else { find(&b.children, id) })
}

struct Row<'a> { id: &'a str, real: bool, cells: Vec<Option<&'a Block>> }

fn column(cell: &Block) -> &str { cell.props.get("col").and_then(|c| c.as_str()).unwrap_or_default() }

// The columns and rows as they are shown. A cell with words that has no place
// (two devices filled the same one, or its row or column went as someone wrote
// in it) stands in a row of its own, so nothing written is out of sight
fn rows(b: &Block) -> (Vec<&str>, Vec<Row<'_>>) {
    let mut cols: Vec<&str> = b.children.iter().filter(|c| c.kind == "col").map(|c| c.id.as_str()).collect();
    if cols.is_empty() { cols.push(""); }
    let place = |c: &Block| cols.iter().position(|x| *x == column(c));
    let mut out = vec![];
    for r in b.children.iter().filter(|c| c.kind != "col") {
        let real = r.kind == "row";
        let mut cells: Vec<Option<&Block>> = vec![None; cols.len()];
        let mut left = vec![];
        for mut c in if real { r.children.iter().collect() } else { vec![r] } {
            if let (true, Some(i)) = (real, place(c)) {
                let has = |b: &Block| !b.text.is_empty();
                match cells[i] {
                    None => { cells[i] = Some(c); continue; }
                    Some(there) if !has(there) && has(c) => { cells[i] = Some(c); c = there; }
                    _ => {}
                }
            }
            if !c.text.is_empty() { left.push(c); }
        }
        if real { out.push(Row { id: &r.id, real, cells }); }
        for c in left {
            let mut cells = vec![None; cols.len()];
            cells[place(c).unwrap_or(0)] = Some(c);
            out.push(Row { id: &c.id, real: false, cells });
        }
    }
    (cols, out)
}

/// The table as the window draws it. A cell not made yet is named by its row
/// and column, and made when it is typed in
pub(super) fn json(b: &Block) -> Value {
    let (cols, rows) = rows(b);
    let on = |k: &str| b.props.get(k) == Some(&json!(true));
    json!({ "header": on("header"), "side": on("side"), "cols": cols, "rows": rows.iter().map(|r| json!({ "id": r.id, "cells":
        cols.iter().zip(&r.cells).map(|(col, c)| match c {
            Some(c) => { let mut v = block_json(c); v["type"] = json!("cell"); v }
            None if r.real && !col.is_empty() => json!({ "id": format!("{}/{col}", r.id), "type": "cell", "text": "" }),
            None => json!({ "id": null, "type": "cell", "text": "" }),
        }).collect::<Vec<_>>() })).collect::<Vec<_>>() })
}

fn add_cell(d: &mut Doc, row: &str, col: &str) -> Result<String, String> {
    d.add_block_with(Some(row), usize::MAX, "cell", "col", &json!(col)).map_err(err)
}

/// The cell a window means by `row/col`: the one there by now, or a new one
pub(super) fn cell(d: &mut Doc, name: &str) -> Result<String, String> {
    let gone = || "no such cell".to_string();
    let (row, col) = name.split_once('/').ok_or_else(gone)?;
    let blocks = d.blocks();
    let t = blocks.iter().find(|b| b.children.iter().any(|c| c.kind == "row" && c.id == row)).ok_or_else(gone)?;
    if !t.children.iter().any(|c| c.kind == "col" && c.id == col) { return Err(gone()); }
    let (cols, rows) = rows(t);
    let i = cols.iter().position(|c| *c == col).ok_or_else(gone)?;
    match rows.iter().find(|r| r.id == row).and_then(|r| r.cells[i]) {
        Some(c) => Ok(c.id.clone()),
        None => add_cell(d, row, col),
    }
}

/// Makes a table, as `json` says it, of a block: its words stay, under the
/// table. `to`: where a link to a page leads here (pages_copy.rs)
pub(super) fn make(d: &mut Doc, block: &str, t: &Value, to: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let none = vec![];
    let rows: Vec<&Vec<Value>> = t["rows"].as_array().unwrap_or(&none).iter().map(|r| r["cells"].as_array().unwrap_or(&none)).collect();
    let n = t["cols"].as_array().map_or(0, Vec::len).max(1);
    d.set_block_type(block, "table").map_err(err)?;
    d.splice(block, 0, 0, NOTE).map_err(err)?;
    // (what is written at a mark's start is in it for some)
    for k in MARKS.iter().chain(VALUED).chain(&[links::LINK, links::LINE]) { d.mark(block, 0, utf16(NOTE), k, &Value::Null).map_err(err)?; }
    for k in ["header", "side"] { if t[k] == true { d.set_block_prop(block, k, &json!(true)).map_err(err)?; } }
    let cols = (0..n).map(|_| d.add_block(Some(block), usize::MAX, "col").map_err(err)).collect::<Result<Vec<_>, _>>()?;
    for r in rows {
        let row = d.add_block(Some(block), usize::MAX, "row").map_err(err)?;
        for (i, col) in cols.iter().enumerate() {
            let c = add_cell(d, &row, col)?;
            let Some(from) = r.get(i) else { continue };
            write(d, &c, from, to)?;
        }
    }
    Ok(())
}

// what `block_json` says of a text, into an empty one
fn write(d: &mut Doc, id: &str, from: &Value, to: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let text = from["text"].as_str().unwrap_or_default();
    if text.is_empty() { return Ok(()); }
    d.splice(id, 0, 0, text).map_err(err)?;
    let mut at = 0;
    for s in from["spans"].as_array().into_iter().flatten() {
        let end = at + utf16(s["text"].as_str().unwrap_or_default());
        for m in s["marks"].as_array().into_iter().flatten().filter_map(|m| m.as_str()) { d.mark(id, at, end, m, &json!(true)).map_err(err)?; }
        for k in VALUED { if !s[*k].is_null() { d.mark(id, at, end, k, &s[*k]).map_err(err)?; } }
        if let Some(p) = s["page"].as_str() {
            let there = to(p);
            // (the lines of a page's copy have names of their own)
            if let (None, Some(l)) = (&there, s["line"].as_str().filter(|l| links::a_line(l))) { d.mark(id, at, end, links::LINE, &json!(l)).map_err(err)?; }
            d.mark(id, at, end, links::LINK, &json!(there.unwrap_or_else(|| p.to_string()))).map_err(err)?;
        }
        at = end;
    }
    Ok(())
}

/// The edits of a table's shape; None when it is another edit
pub(super) fn edit(d: &mut Doc, e: &Value, block: &str) -> Result<(), String> {
    let gone = || "no such table".to_string();
    let blocks = d.blocks();
    let i = blocks.iter().position(|b| b.id == block).ok_or_else(gone)?;
    if e["do"] == "add_table" {
        // pasted cells: a table that holds them
        let given = !e["words"].is_null();
        let words = if given { pasted(e)? } else { vec![] };
        let n = |k: &str| e[k].as_u64().filter(|n| (1..=20).contains(n)).map(|n| n as usize).ok_or("a table has rows and columns");
        let row = json!({ "cells": [] });
        if is(&blocks[i]) { return Err("that is a table already".into()); }
        let t = if given {
            json!({ "cols": vec![0; words.iter().map(Vec::len).max().unwrap_or(1)], "rows": words.iter().map(|r| json!({ "cells": r.iter().map(|w| json!({ "text": w })).collect::<Vec<_>>() })).collect::<Vec<_>>() })
        } else {
            json!({ "cols": vec![0; n("cols")?], "rows": vec![row; n("rows")?] })
        };
        make(d, block, &t, &|_| None)?;
        // a line to go on in
        if i + 1 == blocks.len() { d.add_block(None, usize::MAX, "text").map_err(err)?; }
        return Ok(());
    }
    let t = &blocks[i];
    if !is(t) { return Err(gone()); }
    let of = |kind: &'static str| t.children.iter().filter(move |c| c.kind == kind);
    let (cols, rows) = (of("col").count(), of("row").count());
    // the child of the table that is, or holds, what is named; and the place before or behind it
    let named = e["of"].as_str();
    let holds = |c: &&Block| Some(c.id.as_str()) == named || c.children.iter().any(|x| Some(x.id.as_str()) == named);
    let at = t.children.iter().position(|c| holds(&c)).map(|i| if e["before"] == true { i } else { i + 1 }).unwrap_or(usize::MAX);
    match e["do"].as_str() {
        Some("add_row") => {
            if (rows + 1) * cols > MAX_CELLS { return Err("the table is full".into()); }
            let row = d.add_block(Some(block), at, "row").map_err(err)?;
            for c in of("col") { add_cell(d, &row, &c.id)?; }
        }
        Some("add_col") => {
            if rows * (cols + 1) > MAX_CELLS || cols + 1 > MAX_COLUMNS { return Err("the table is full".into()); }
            let col = d.add_block(Some(block), at, "col").map_err(err)?;
            for r in of("row") { add_cell(d, &r.id, &col)?; }
        }
        // a row, or a cell that stands in one of its own
        Some("delete_row") => {
            let row = find(&t.children, named.ok_or("no row")?).filter(|c| c.kind != "col").ok_or("no such row")?;
            d.delete_block(&row.id).map_err(err)?;
        }
        Some("delete_col") => {
            let col = of("col").find(|c| Some(c.id.as_str()) == named).ok_or("no such column")?;
            if cols == 1 { return Err("a table has a column".into()); }
            for c in of("row").flat_map(|r| &r.children).filter(|c| column(c) == col.id) { d.delete_block(&c.id).map_err(err)?; }
            d.delete_block(&col.id).map_err(err)?;
        }
        // a row or a column, before or behind another (`by`); its cells name their column, so they go along
        Some(what @ ("move_row" | "move_col")) => {
            let kind = if what == "move_row" { "row" } else { "col" };
            let place = |k: &str| {
                let name = e[k].as_str()?;
                t.children.iter().position(|c| c.kind != "col" && kind == "row" && (c.id == name || c.children.iter().any(|x| x.id == name)) || c.kind == kind && c.id == name)
            };
            let (from, by) = (place("of").ok_or("no such place")?, place("by").ok_or("no such place")?);
            let to = if e["before"] == true { by } else { by + 1 };
            let to = if from < to { to - 1 } else { to };
            if to != from { d.move_block(&t.children[from].id, Some(block), to).map_err(err)?; }
        }
        Some("fill") => fill(d, block, e)?,
        _ => return Err("unknown edit".into()),
    }
    Ok(())
}

const MAX_COLUMNS: usize = 100;

// the words of pasted cells, row by row
fn pasted(e: &Value) -> Result<Vec<Vec<&str>>, String> {
    let words: Vec<Vec<&str>> = e["words"].as_array().into_iter().flatten()
        .map(|r| r.as_array().into_iter().flatten().map(|w| w.as_str().unwrap_or_default()).collect()).collect();
    let wide = words.iter().map(Vec::len).max().unwrap_or(0);
    if wide == 0 { return Err("nothing to put in the table".into()); }
    if wide > MAX_COLUMNS || words.len() * wide > MAX_CELLS { return Err(format!("That is too much for one table, which holds {MAX_COLUMNS} columns and {MAX_CELLS} cells")); }
    Ok(words)
}

// Pasted cells, from the cell `of` on to the right and down: the table grows
// to hold them, and what stood in a cell they reach is written over
fn fill(d: &mut Doc, block: &str, e: &Value) -> Result<(), String> {
    let gone = || "no such cell".to_string();
    let words = pasted(e)?;
    let blocks = d.blocks();
    let t = blocks.iter().find(|b| b.id == block).ok_or_else(gone)?;
    let (cols, all) = rows(t);
    let of = e["of"].as_str().ok_or_else(gone)?;
    let (at, c) = all.iter().enumerate().find_map(|(r, x)| x.cells.iter().position(|c| c.is_some_and(|c| c.id == of)).map(|c| (r, c))).ok_or_else(gone)?;
    let wide = words.iter().map(Vec::len).max().unwrap_or(0);
    // (a row that only holds a cell without a place is none to fill)
    let real: Vec<&Row> = all.iter().filter(|r| r.real).collect();
    let r = all[..at].iter().filter(|r| r.real).count();
    let (w, h) = (cols.len().max(c + wide), real.len().max(r + words.len()));
    if w > MAX_COLUMNS || w * h > MAX_CELLS { return Err(format!("That is too much for one table, which holds {MAX_COLUMNS} columns and {MAX_CELLS} cells")); }
    let mut names: Vec<String> = cols.iter().map(|c| c.to_string()).collect();
    let mut ids: Vec<Vec<Option<(String, usize)>>> = real.iter().map(|r| r.cells.iter().map(|c| c.map(|c| (c.id.clone(), utf16(&plain(c))))).collect()).collect();
    let mut lines: Vec<String> = real.iter().map(|r| r.id.to_string()).collect();
    // (two devices deleted all columns between them: what is left has no place, and stays)
    if names == [""] { names.clear(); ids.iter_mut().for_each(Vec::clear); }
    while names.len() < w { names.push(d.add_block(Some(block), usize::MAX, "col").map_err(err)?); }
    while lines.len() < h {
        lines.push(d.add_block(Some(block), usize::MAX, "row").map_err(err)?);
        ids.push(vec![]);
    }
    for (i, row) in words.iter().enumerate() {
        for (j, word) in row.iter().enumerate() {
            match ids[r + i].get(c + j).cloned().flatten() {
                Some((id, long)) => d.splice(&id, 0, long, word).map_err(err)?,
                None if word.is_empty() => {}
                None => { let id = add_cell(d, &lines[r + i], &names[c + j])?; d.splice(&id, 0, 0, word).map_err(err)?; }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{edit, first, pages};

    fn read(p: &mut Pages, page: &str) -> Value { p.handle(&json!({ "do": "read", "page": page })).unwrap() }
    fn shown(t: &Value) -> Vec<Vec<String>> { crate::pages_md::cells(t, |c| c["text"].as_str().unwrap().to_string()) }
    // a page with a table of `r` rows and `c` columns: its line, and the table
    fn table(p: &mut Pages, r: usize, c: usize) -> (String, String, Value) {
        let (page, b) = first(p);
        edit(p, &page, json!([{ "do": "add_table", "block": b, "rows": r, "cols": c }]));
        let t = read(p, &page)["blocks"][0].clone();
        (page, b, t)
    }
    fn cell(t: &Value, r: usize, c: usize) -> Value { t["table"]["rows"][r]["cells"][c]["id"].clone() }

    #[test]
    fn a_table_is_made_typed_in_and_taken_back_step_by_step() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 2, 2);
        assert_eq!((t["type"].as_str(), t["text"].as_str(), t["id"].as_str()), (Some("table"), Some(""), Some(b.as_str())));
        assert_eq!(read(&mut p, &page)["blocks"][1]["type"], "text", "a line to go on in");
        edit(&mut p, &page, json!([{ "do": "set_text", "block": cell(&t, 0, 1), "text": "Köln" }, { "do": "mark", "block": cell(&t, 0, 1), "start": 0, "end": 2, "key": "bold" }]));
        edit(&mut p, &page, json!([{ "do": "add_row", "block": b, "of": t["table"]["rows"][0]["id"] }]));
        edit(&mut p, &page, json!([{ "do": "add_col", "block": b, "of": t["table"]["cols"][1], "before": true }]));
        let now = read(&mut p, &page)["blocks"][0].clone();
        assert_eq!(shown(&now), [["", "", "Köln"], ["", "", ""], ["", "", ""]]);
        assert_eq!(now["table"]["rows"][0]["cells"][2]["spans"][0], json!({ "text": "Kö", "marks": ["bold"] }));
        assert_eq!(now["table"]["rows"][2]["id"], t["table"]["rows"][1]["id"], "the new row is behind the first");
        edit(&mut p, &page, json!([{ "do": "delete_col", "block": b, "of": t["table"]["cols"][1] }]));
        edit(&mut p, &page, json!([{ "do": "delete_row", "block": b, "of": t["table"]["rows"][0]["id"] }]));
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]), [["", ""], ["", ""]]);
        // each back, then all of it, then all of it again
        let undo = |p: &mut Pages, what: &str| { assert_eq!(p.handle(&json!({ "do": what, "page": page })).unwrap()["did"], true); read(p, &page)["blocks"][0].clone() };
        undo(&mut p, "undo");
        assert_eq!(undo(&mut p, "undo"), now);
        for _ in 0..2 { undo(&mut p, "undo"); }
        assert_eq!(shown(&undo(&mut p, "undo")), [["", ""], ["", ""]]);
        assert_eq!(undo(&mut p, "undo"), json!({ "id": b, "type": "text", "text": "" }));
        for _ in 0..3 { undo(&mut p, "redo"); }
        assert_eq!(undo(&mut p, "redo"), now);
        for _ in 0..2 { undo(&mut p, "redo"); }
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]), [["", ""], ["", ""]]);
    }

    #[test]
    fn rows_and_columns_move_with_what_is_in_them() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 3, 3);
        let names = [["a1", "b1", "c1"], ["a2", "b2", "c2"], ["a3", "b3", "c3"]];
        for (r, row) in names.iter().enumerate() { for (c, w) in row.iter().enumerate() { edit(&mut p, &page, json!([{ "do": "set_text", "block": cell(&t, r, c), "text": w }])); } }
        let (r, c) = (|i: usize| t["table"]["rows"][i]["id"].clone(), |i: usize| t["table"]["cols"][i].clone());
        let mut go = |e: Value| { edit(&mut p, &page, json!([e])); shown(&read(&mut p, &page)["blocks"][0]) };
        assert_eq!(go(json!({ "do": "move_row", "block": b, "of": r(0), "by": r(2) })), [["a2", "b2", "c2"], ["a3", "b3", "c3"], ["a1", "b1", "c1"]]);
        assert_eq!(go(json!({ "do": "move_row", "block": b, "of": r(0), "by": r(3 - 1), "before": true })), [["a2", "b2", "c2"], ["a1", "b1", "c1"], ["a3", "b3", "c3"]]);
        assert_eq!(go(json!({ "do": "move_col", "block": b, "of": c(2), "by": c(0), "before": true })), [["c2", "a2", "b2"], ["c1", "a1", "b1"], ["c3", "a3", "b3"]]);
        assert_eq!(go(json!({ "do": "move_col", "block": b, "of": c(2), "by": c(1) })), [["a2", "b2", "c2"], ["a1", "b1", "c1"], ["a3", "b3", "c3"]]);
        for _ in 0..4 { p.handle(&json!({ "do": "undo", "page": page })).unwrap(); }
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]), names);
        // a column is no place for a row, nor a line of the page
        for e in [json!({ "do": "move_row", "block": b, "of": r(0), "by": c(0) }), json!({ "do": "move_col", "block": b, "of": r(0), "by": c(0) }), json!({ "do": "move_row", "block": b, "of": r(0), "by": b })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [e] })).is_err(), "{e}");
        }
    }

    #[test]
    fn pasted_cells_fill_the_table_and_make_it_grow() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 2, 2);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": cell(&t, 1, 1), "text": "old" }, { "do": "mark", "block": cell(&t, 1, 1), "start": 0, "end": 3, "key": "bold" }, { "do": "set_text", "block": cell(&t, 0, 0), "text": "stays" }]));
        let was = read(&mut p, &page)["blocks"][0].clone();
        edit(&mut p, &page, json!([{ "do": "fill", "block": b, "of": cell(&was, 1, 1), "words": [["Item", "Cost"], ["Tiles", "300\n(net)"], ["Köln 🧱"]] }]));
        let now = read(&mut p, &page)["blocks"][0].clone();
        assert_eq!(shown(&now), [["stays", "", ""], ["", "Item", "Cost"], ["", "Tiles", "300\n(net)"], ["", "Köln 🧱", ""]]);
        // one step, there and back
        p.handle(&json!({ "do": "undo", "page": page })).unwrap();
        assert_eq!(read(&mut p, &page)["blocks"][0], was);
        p.handle(&json!({ "do": "redo", "page": page })).unwrap();
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]), shown(&now));
        // too much is refused whole; pasted where no table is, they are one
        let row = vec!["x"; 60];
        assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "fill", "block": b, "of": cell(&was, 0, 0), "words": vec![row; 90] }] })).unwrap_err().contains("too much"));
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]), shown(&now));
        let line = read(&mut p, &page)["blocks"][1]["id"].clone();
        edit(&mut p, &page, json!([{ "do": "add_table", "block": line, "words": [["a", "b"], ["c"]] }]));
        assert_eq!(shown(&read(&mut p, &page)["blocks"][1]), [["a", "b"], ["c", ""]]);
    }

    // a sheet of a thousand cells is there before a person wonders
    #[test]
    fn a_large_paste_does_not_wait() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 3, 3);
        let from = std::time::Instant::now();
        edit(&mut p, &page, json!([{ "do": "fill", "block": b, "of": cell(&t, 0, 0), "words": vec![vec!["some words"; 10]; 100] }]));
        let took = from.elapsed();
        assert_eq!(shown(&read(&mut p, &page)["blocks"][0]).len(), 100);
        println!("1000 cells pasted in {took:?}");
        assert!(took.as_millis() < 1000, "{took:?}");
    }

    #[test]
    fn a_table_goes_with_a_copy_a_search_and_an_export() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 2, 2);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": cell(&t, 0, 0), "text": "Who|what" }, { "do": "set_text", "block": cell(&t, 1, 1), "text": "<b>12\nx" },
            { "do": "mark", "block": cell(&t, 1, 1), "start": 3, "end": 5, "key": "bold" }, { "do": "set_prop", "block": b, "key": "header", "value": true }, { "do": "set_text", "block": b, "text": "under it" }]));
        let strip = |mut t: Value| { for r in t["table"]["rows"].as_array_mut().unwrap() { r["id"] = json!(0); for c in r["cells"].as_array_mut().unwrap() { c["id"] = json!(0); } } t["table"]["cols"] = json!(0); t["id"] = json!(0); t };
        let was = strip(read(&mut p, &page)["blocks"][0].clone());
        assert_eq!((was["text"].as_str(), was["table"]["header"].as_bool()), (Some("under it"), Some(true)));
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(strip(read(&mut p, &copy)["blocks"][0].clone()), was);
        assert_eq!(p.handle(&json!({ "do": "search", "query": "what" })).unwrap()["hits"].as_array().unwrap().len(), 2);
        assert!(p.handle(&json!({ "do": "search", "query": "update" })).unwrap()["hits"].as_array().unwrap().is_empty(), "the note is not the person's word");
        let mut out = |f: &str| p.handle(&json!({ "do": "export", "page": page, "format": f })).unwrap();
        assert!(out("markdown")["text"].as_str().unwrap().contains("| Who\\|what |  |\n| --- | --- |\n|  | <b>**12**<br>x |\n\nunder it\n"), "{}", out("markdown"));
        assert!(out("html")["text"].as_str().unwrap().contains("<tr><th>Who|what</th><th></th></tr>\n<tr><td></td><td>&lt;b&gt;<b>12</b><br>x</td></tr>\n</table>\n<p>under it</p>"), "{}", out("html"));
        let (_, pdf) = exported(&out("pdf")).unwrap();
        for t in ["Who|what", "<b>12", "under it"] { assert!(pdf.windows(t.len()).any(|w| w == t.as_bytes()), "{t}"); }
        // an earlier state, put back
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": b }]));
        let d = p.pages.get(&unhex(&page).unwrap()).unwrap();
        let old = d.history().unwrap().into_iter().find(|v| d.blocks_at(v).unwrap().iter().any(|b| is(b) && lead(b) < utf16(&plain(b)))).unwrap();
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": old.peer, "counter": old.counter })).unwrap();
        assert_eq!(strip(read(&mut p, &page)["blocks"][0].clone()), was);
    }

    #[test]
    fn what_is_no_edit_of_a_table_is_refused() {
        let mut p = pages();
        let (page, b, t) = table(&mut p, 1, 1);
        let row = t["table"]["rows"][0]["id"].as_str().unwrap().to_string();
        let line = read(&mut p, &page)["blocks"][1]["id"].clone();
        for e in [json!({ "do": "delete_col", "block": b, "of": t["table"]["cols"][0] }), json!({ "do": "add_table", "block": b, "rows": 1, "cols": 1 }), json!({ "do": "add_table", "block": line, "rows": 21, "cols": 1 }),
            json!({ "do": "add_row", "block": line }), json!({ "do": "delete_row", "block": b, "of": line }), json!({ "do": "delete_row", "block": b, "of": t["table"]["cols"][0] }),
            json!({ "do": "set_text", "block": format!("{row}/{row}"), "text": "x" }), json!({ "do": "set_text", "block": "a/b", "text": "x" }), json!({ "do": "set_prop", "block": b, "key": "header", "value": "x" })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [e] })).is_err(), "{e}");
        }
        assert_eq!(read(&mut p, &page)["blocks"][0], t);
    }

    fn doc(rows: usize, cols: usize) -> (Doc, String) {
        let mut d = Doc::new([5; 16], &[1; 32]).unwrap();
        let b = d.add_block(None, 0, "text").unwrap();
        edit_(&mut d, &b, json!({ "do": "add_table", "rows": rows, "cols": cols }));
        (d, b)
    }
    fn edit_(d: &mut Doc, b: &str, e: Value) { super::edit(d, &e, b).unwrap(); }
    fn other(a: &mut Doc) -> Doc { Doc::load([5; 16], &[9; 32], &a.snapshot().unwrap()).unwrap() }
    fn join(a: &mut Doc, b: &mut Doc) {
        for _ in 0..2 {
            let (x, y) = (a.missing_since(&b.version()).unwrap(), b.missing_since(&a.version()).unwrap());
            a.import(&y).unwrap(); b.import(&x).unwrap();
            a.give_back().unwrap(); b.give_back().unwrap();
        }
        assert_eq!(seen(a), seen(b));
    }
    fn seen(d: &Doc) -> Value { json!(d.blocks().iter().map(block_json).collect::<Vec<_>>()) }
    fn says(d: &Doc) -> Vec<Vec<String>> { shown(&block_json(&d.blocks()[0])) }
    fn id(d: &Doc, r: usize, c: usize) -> String { json(&d.blocks()[0])["rows"][r]["cells"][c]["id"].as_str().unwrap().to_string() }
    fn put(d: &mut Doc, r: usize, c: usize, t: &str) {
        let mut x = id(d, r, c);
        if x.contains('/') { x = super::cell(d, &x).unwrap(); }
        d.splice(&x, 0, 0, t).unwrap();
    }

    #[test]
    fn a_row_here_and_a_column_there_meet_in_a_cell() {
        let (mut a, b) = doc(1, 2);
        let mut c = other(&mut a);
        for (i, t) in ["one", "two"].iter().enumerate() { put(&mut a, 0, i, t); }
        edit_(&mut a, &b, json!({ "do": "add_row" }));
        put(&mut a, 1, 1, "under two");
        let col = json(&c.blocks()[0])["cols"][0].clone();
        edit_(&mut c, &b, json!({ "do": "add_col", "of": col }));
        put(&mut c, 0, 1, "between");
        join(&mut a, &mut c);
        assert_eq!(says(&a), [["one", "between", "two"], ["", "", "under two"]]);
        // no one has made the cell where they cross: both do now, and both are read
        assert!(id(&a, 1, 1).contains('/'));
        put(&mut a, 1, 1, "x"); put(&mut c, 1, 1, "y");
        join(&mut a, &mut c);
        let mut both: Vec<String> = says(&a)[1..].iter().map(|r| r[1].clone()).collect();
        both.sort();
        assert_eq!(both, ["x", "y"]);
        // the second stands in a row of its own, which can be deleted
        let row = json(&a.blocks()[0])["rows"][2]["id"].clone();
        edit_(&mut a, &b, json!({ "do": "delete_row", "of": row }));
        assert_eq!(says(&a).len(), 2);
    }

    #[test]
    fn words_written_in_what_another_device_deleted_are_still_read() {
        for e in ["delete_row", "delete_col", "table"] {
            let (mut a, b) = doc(2, 2);
            put(&mut a, 0, 0, "old");
            let mut c = other(&mut a);
            let t = json(&a.blocks()[0]);
            let of = if e == "delete_row" { t["rows"][0]["id"].clone() } else { t["cols"][0].clone() };
            if e == "table" { a.delete_block(&b).unwrap(); } else { edit_(&mut a, &b, json!({ "do": e, "of": of })); }
            put(&mut c, 0, 0, "new ");
            join(&mut a, &mut c);
            let all = seen(&a).to_string();
            assert!(all.contains("new ") && !all.contains("old"), "{e}: {all}");
            if e == "table" { assert_eq!(seen(&a)[0]["type"], "text"); }
        }
    }

    #[test]
    fn undo_of_a_row_leaves_what_someone_else_wrote_in_it() {
        let (mut a, b) = doc(1, 2);
        a.track_undo();
        edit_(&mut a, &b, json!({ "do": "add_row" }));
        put(&mut a, 1, 0, "mine");
        let t = a.tracked();
        a.keep_step(t, None);
        let mut c = other(&mut a);
        put(&mut c, 1, 1, "theirs");
        join(&mut a, &mut c);
        a.undo().unwrap().unwrap();
        assert_eq!(says(&a), [["", ""], ["", "theirs"]]);
        join(&mut a, &mut c);
    }

    #[test]
    fn a_version_without_tables_shows_a_note_and_loses_nothing() {
        let (mut a, b) = doc(1, 1);
        put(&mut a, 0, 0, "kept");
        // it draws the words of the top lines, and edits them
        assert_eq!(plain(&a.blocks()[0]), NOTE);
        let mut old = other(&mut a);
        old.splice(&b, utf16(NOTE), 0, "typed there").unwrap();
        old.set_block_type(&b, "todo").unwrap();
        join(&mut a, &mut old);
        let t = block_json(&a.blocks()[0]);
        assert_eq!((t["type"].as_str(), t["text"].as_str(), shown(&t)), (Some("table"), Some("typed there"), vec![vec!["kept".to_string()]]));
        // half of the note deleted there
        old.splice(&b, 0, 5, "").unwrap();
        join(&mut a, &mut old);
        assert_eq!(says(&a), [["kept"]]);
    }

    // whatever two devices do to a table, both show the same, and every word
    // written since they last met is on the page unless its writer took it away
    #[test]
    fn two_devices_make_the_same_table() {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut any = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 33) as usize % n };
        for run in 0..300 {
            let (mut a, b) = doc(2, 2);
            let mut c = other(&mut a);
            let mut words: Vec<(bool, String)> = vec![];
            for n in 0..1 + any(24) {
                let (who, op, r, i) = (any(2) == 0, any(9), any(9), any(9));
                if op == 5 { join(&mut a, &mut c); words.clear(); continue; }
                let d = if who { &mut a } else { &mut c };
                let t = json(&d.blocks()[0]);
                let (rows, cols) = (t["rows"].as_array().unwrap(), t["cols"].as_array().unwrap());
                let by_row = [1, 3, 6].contains(&op);
                if (by_row || op == 0 || op == 8) && rows.is_empty() { continue; }
                let of = if by_row { rows[r % rows.len()]["id"].clone() } else { cols[i % cols.len()].clone() };
                match op {
                    0 => {
                        let (r, i) = (r % rows.len(), i % cols.len());
                        if rows[r]["cells"][i]["id"].is_null() { continue; }
                        put(d, r, i, &format!("w{n};"));
                        words.push((who, format!("w{n};")));
                    }
                    1 => edit_(d, &b, json!({ "do": "add_row", "of": of })),
                    2 => edit_(d, &b, json!({ "do": "add_col", "of": of, "before": true })),
                    4 if cols.len() == 1 => {}
                    6 => edit_(d, &b, json!({ "do": "move_row", "of": of, "by": rows[i % rows.len()]["id"], "before": n % 2 == 0 })),
                    7 if cols.len() == 1 => {}
                    7 => edit_(d, &b, json!({ "do": "move_col", "of": of, "by": cols[r % cols.len()], "before": n % 2 == 0 })),
                    // pasted over what stands there, which this device has seen
                    8 => {
                        let of = &rows[r % rows.len()]["cells"][i % cols.len()]["id"];
                        if of.as_str().is_none_or(|x| x.contains('/')) { continue; }
                        edit_(d, &b, json!({ "do": "fill", "of": of, "words": [[format!("p{n};"), format!("q{n};")], [format!("r{n};")]] }));
                        let left = seen(d).to_string();
                        words.retain(|(w, t)| *w != who || left.contains(t.as_str()));
                        words.extend(["p", "q", "r"].map(|x| (who, format!("{x}{n};"))));
                    }
                    _ => {
                        edit_(d, &b, json!({ "do": if op == 3 { "delete_row" } else { "delete_col" }, "of": of }));
                        let left = seen(d).to_string();
                        words.retain(|(w, t)| *w != who || left.contains(t.as_str()));
                    }
                }
            }
            join(&mut a, &mut c);
            let all = seen(&a).to_string();
            for (_, w) in words { assert!(all.contains(&w), "run {run}: {w} is gone: {all}"); }
        }
    }

    #[test]
    fn typing_in_a_large_table_does_not_wait() {
        let mut p = pages();
        let (page, b, _) = table(&mut p, 20, 10);
        for _ in 0..80 { edit(&mut p, &page, json!([{ "do": "add_row", "block": b }])); }
        let t = read(&mut p, &page)["blocks"][0].clone();
        let from = std::time::Instant::now();
        for i in 0..20 { edit(&mut p, &page, json!([{ "do": "set_text", "block": cell(&t, i, 3), "text": "word" }])); }
        let each = from.elapsed() / 20;
        println!("a key in 100 rows of 10: {each:?}; to read it: {:?}", { let f = std::time::Instant::now(); read(&mut p, &page); f.elapsed() });
        assert!(each < std::time::Duration::from_millis(50), "{each:?}");
    }

    #[test]
    fn a_link_to_a_page_in_a_cell_is_one_like_any_other() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let to = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &to, json!([{ "do": "set_title", "title": "Tiles" }]));
        edit(&mut p, &page, json!([{ "do": "add_table", "block": b, "rows": 1, "cols": 2 }, { "do": "set_text", "block": b, "text": "under it @t" }, { "do": "link", "block": b, "start": 9, "end": 11, "page": to }]));
        let cell = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["table"]["rows"][0]["cells"][1]["id"].clone();
        edit(&mut p, &page, json!([{ "do": "set_text", "block": cell, "text": "see @til" }, { "do": "link", "block": cell, "start": 4, "end": 8, "page": to }]));
        edit(&mut p, &to, json!([{ "do": "set_title", "title": "Slates" }]));
        let says = |p: &mut Pages, page: &str| {
            let r = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0].clone();
            let c = &r["table"]["rows"][0]["cells"][1];
            assert_eq!((&c["text"], &r["text"]), (&json!("see Tiles "), &json!("under it Tiles ")));
            assert_eq!((&c["spans"][1]["title"], &r["spans"][1]["title"]), (&json!("Slates"), &json!("Slates")));
            (c["spans"][1]["page"].as_str().unwrap().to_string(), r["spans"][1]["page"].as_str().unwrap().to_string())
        };
        assert_eq!(says(&mut p, &page), (to.clone(), to.clone()));
        let l = p.handle(&json!({ "do": "links_to", "page": to })).unwrap();
        assert_eq!((&l["pages"][0]["id"], &l["pages"][0]["text"]), (&json!(page), &json!("under it Tiles  see Tiles ")));
        // a copy leads to the copy of the page inside
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        let (a, b) = says(&mut p, &copy);
        assert!(a == b && a != to, "{a} {b}");
    }
}
