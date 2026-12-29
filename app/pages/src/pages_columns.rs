// Which column a line stands in is a property of the line (pages.rs, `column`), beside
// what an app that knows none reads: it shows the lines one below the other
use crate::pages::tests::{edit, first, pages, two};
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::collections::BTreeMap;

fn read(p: &mut Pages, page: &str) -> Vec<Value> { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone() }
fn shown(p: &mut Pages, page: &str) -> Vec<(String, u64)> { read(p, page).iter().map(|b| (b["text"].as_str().unwrap_or("").to_string(), b["column"].as_u64().unwrap_or(0))).collect() }
fn are(l: &[(&str, u64)]) -> Vec<(String, u64)> { l.iter().map(|(t, n)| (t.to_string(), *n)).collect() }

// a line above, two columns, and one below; in the first a toggle with a line in it
fn house(b: &str) -> Value {
    let mut out = vec![json!({ "do": "set_text", "block": b, "text": "House" })];
    let mut after = b.to_string();
    for (id, kind, text, column, depth) in [("k", "h2", "Kitchen", 1, 0), ("t", "toggle", "Tiles", 1, 0), ("w", "text", "white", 0, 1), ("g", "h2", "Garden", 2, 0), ("h", "todo", "Hedge", 2, 0), ("e", "text", "End", 0, 0)] {
        out.push(json!({ "do": "add_block", "after": after, "new": id, "type": kind }));
        out.push(json!({ "do": "set_text", "block": id, "text": text }));
        if column > 0 { out.push(json!({ "do": "set_prop", "block": id, "key": "column", "value": column })); }
        if depth > 0 { out.push(json!({ "do": "set_prop", "block": id, "key": "depth", "value": depth })); }
        after = id.to_string();
    }
    json!(out)
}

#[test]
fn a_line_keeps_its_column_and_a_copy_has_it_too() {
    let mut p = pages();
    let (page, b) = first(&mut p);
    edit(&mut p, &page, house(&b));
    let is = are(&[("House", 0), ("Kitchen", 1), ("Tiles", 1), ("white", 0), ("Garden", 2), ("Hedge", 2), ("End", 0)]);
    assert_eq!(shown(&mut p, &page), is);
    let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(shown(&mut p, &copy), is);
    edit(&mut p, &page, json!([{ "do": "set_prop", "block": "h", "key": "column", "value": null }]));
    assert_eq!(shown(&mut p, &page)[5], ("Hedge".to_string(), 0));
    for n in [json!(0), json!(5), json!("2"), json!(1.5)] {
        assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": "h", "key": "column", "value": n }] })).is_err());
    }
}

#[test]
fn a_column_keeps_its_width() {
    let mut p = pages();
    let (page, b) = first(&mut p);
    edit(&mut p, &page, house(&b));
    edit(&mut p, &page, json!([{ "do": "set_prop", "block": "k", "key": "colwidth", "value": 70 }, { "do": "set_prop", "block": "g", "key": "colwidth", "value": 30 }]));
    let wide = |p: &mut Pages, page: &str| read(p, page).iter().map(|b| b["colwidth"].as_u64().unwrap_or(0)).collect::<Vec<_>>();
    assert_eq!(wide(&mut p, &page), [0, 70, 0, 0, 30, 0, 0]);
    let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(wide(&mut p, &copy), [0, 70, 0, 0, 30, 0, 0]);
    edit(&mut p, &page, json!([{ "do": "set_prop", "block": "k", "key": "colwidth", "value": null }]));
    assert_eq!(wide(&mut p, &page)[1], 0);
    for n in [json!(4), json!(96), json!("50"), json!(33.3)] {
        assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": "k", "key": "colwidth", "value": n }] })).is_err(), "{n}");
    }
}

#[test]
fn a_page_inside_stands_in_a_column_too() {
    let mut p = pages();
    let (page, _) = first(&mut p);
    let sub = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    let line = format!("page:{sub}");
    edit(&mut p, &page, json!([{ "do": "set_prop", "block": line, "key": "column", "value": 2 }]));
    assert_eq!(read(&mut p, &page).iter().find(|b| b["id"] == json!(line)).unwrap()["column"], 2);
}

// The released 0.14 opened such a page as another device of the account, wrote in it and
// saved it. The files are what stood in the account then: made by its code (app-v0.14)
// from `write_for_an_older_app`. It typed on in "Kitchen", parted "Garden", ticked
// "Hedge", put a line under "Tiles" and one at the end, and took "House" out
#[test]
fn an_older_app_keeps_words_and_columns() {
    let (_, mb, files) = two();
    let kept: BTreeMap<String, String> = serde_json::from_slice(include_bytes!("../tests/columns-0.14.json")).unwrap();
    for (name, b) in &kept { files.borrow_mut().insert(name.clone(), STANDARD.decode(b).unwrap()); }
    let mut p = Pages::new(mb.device());
    p.pull(&mb).unwrap();
    let page = p.all_nodes()[0].1.page.clone();
    assert_eq!(shown(&mut p, &page), are(&[("Kitchen and hall", 1), ("Tiles", 1), ("put in", 0), ("white", 0), ("Gar", 2), ("den", 0), ("Hedge", 2), ("End", 0), ("last", 0)]));
    let r = read(&mut p, &page);
    assert_eq!((&r[6]["checked"], &r[3]["depth"], &r[1]["type"]), (&json!(true), &json!(1), &json!("toggle")));
}

#[test]
#[ignore = "writes the files an older app is given"]
fn write_for_an_older_app() {
    let (mut ma, _, files) = two();
    let mut p = Pages::new(ma.device());
    let (page, b) = first(&mut p);
    edit(&mut p, &page, house(&b));
    p.push(&mut ma).unwrap();
    let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
    std::fs::write(std::env::var("COLUMNS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
}
