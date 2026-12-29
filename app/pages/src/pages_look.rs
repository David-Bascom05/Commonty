// How a page looks (docs/design/pages.md, The top of a page): its cover, its font, small
// text, full width, and whether it is locked. Each is a value of its own beside the page's
// title, for everybody who has the page
use super::*;

const FONTS: [&str; 2] = ["serif", "mono"];

// { pick: one of the app's own, or file: a picture of the page; y: which part of it is
// seen, in hundredths from the top }
fn cover(v: &str) -> Option<Value> {
    let c: Value = serde_json::from_str(v).ok()?;
    let y = c["y"].as_u64().filter(|y| *y <= 100)?;
    let pick = c["pick"].as_str().filter(|p| !p.is_empty() && p.len() <= 20 && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    let file = c["file"].as_str().filter(|f| files::file_parts(f).is_some() && crate::attach::is_picture(f));
    match (pick, file) { (Some(p), None) => Some(json!({ "pick": p, "y": y })), (None, Some(f)) => Some(json!({ "file": f, "y": y })), _ => None }
}

/// Whether this is a value of that kind; nothing is always one: as usual
pub(super) fn fits(key: &str, v: &str) -> bool {
    match key {
        "cover" => v.is_empty() || cover(v).is_some(),
        "font" => v.is_empty() || FONTS.contains(&v),
        "small" | "wide" | "lock" => ["", "1"].contains(&v),
        _ => false,
    }
}

/// What the window is told: only what it can draw, whatever wrote it
pub(super) fn shown(look: &BTreeMap<String, String>) -> Value {
    look.iter().filter(|(k, v)| !v.is_empty() && fits(k, v)).map(|(k, v)| (k.clone(), match k.as_str() { "cover" => cover(v).unwrap_or_default(), "font" => json!(v), _ => json!(true) })).collect::<serde_json::Map<_, _>>().into()
}

/// The page's own picture its cover shows
pub(super) fn file(look: &BTreeMap<String, String>) -> Option<String> { cover(look.get("cover")?)?["file"].as_str().map(String::from) }

#[cfg(test)]
mod tests {
    use crate::pages::tests::{edit, first, public, two};
    use crate::pages::{file_path, Pages};
    use crate::pages::sync_::Objects as _;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use serde_json::{json, Value};
    use std::collections::BTreeMap;

    fn set(p: &mut Pages, page: &str, key: &str, value: &str) { edit(p, page, json!([{ "do": "set_look", "key": key, "value": value }])); }
    fn look(p: &mut Pages, page: &str) -> Value { p.handle(&json!({ "do": "read", "page": page })).unwrap()["look"].clone() }
    fn stars(p: &mut Pages) -> Value { p.handle(&json!({ "do": "open" })).unwrap()["stars"].clone() }

    #[test]
    fn a_page_has_its_look() {
        let mut p = Pages::new(public(1));
        let (page, _) = first(&mut p);
        assert_eq!(look(&mut p, &page), json!({}));
        let pic = file_path(&page, "sea.jpg").unwrap();
        for (k, v) in [("font", "serif"), ("small", "1"), ("wide", "1"), ("lock", "1")] { set(&mut p, &page, k, v); }
        set(&mut p, &page, "cover", &json!({ "file": pic, "y": 30 }).to_string());
        let all = json!({ "font": "serif", "small": true, "wide": true, "lock": true, "cover": { "file": pic, "y": 30 } });
        assert_eq!(look(&mut p, &page), all);
        assert_eq!(p.files_all(), std::slice::from_ref(&pic), "it goes along when the page is shared");
        // taken back one after the other, the lock not
        assert_eq!(p.handle(&json!({ "do": "undo", "page": page })).unwrap()["did"], true);
        assert_eq!(look(&mut p, &page)["cover"], Value::Null);
        p.handle(&json!({ "do": "redo", "page": page })).unwrap();
        assert_eq!(look(&mut p, &page), all);
        // a copy looks the same, and can be written in
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(look(&mut p, &copy), json!({ "font": "serif", "small": true, "wide": true, "cover": { "file": pic, "y": 30 } }));
        set(&mut p, &page, "font", "");
        assert_eq!(look(&mut p, &page)["font"], Value::Null);
        for (k, v) in [("font", "comic"), ("small", "yes"), ("colour", "red"), ("cover", "{}"), ("cover", r#"{"pick":"a b","y":1}"#), ("cover", r#"{"pick":"sea","y":101}"#), ("cover", r#"{"file":"Taxes/x.png","y":1}"#)] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_look", "key": k, "value": v }] })).is_err(), "{k} {v}");
        }
    }

    #[test]
    fn two_devices_change_two_things_of_it() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, _) = first(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        set(&mut a, &page, "font", "mono");
        set(&mut b, &page, "wide", "1");
        a.handle(&json!({ "do": "star", "page": page })).unwrap();
        a.push(&mut ma).unwrap();
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        b.pull(&mb).unwrap();
        for p in [&mut a, &mut b] { assert_eq!((look(p, &page), stars(p)), (json!({ "font": "mono", "wide": true }), json!([page]))); }
    }

    #[test]
    fn stars_keep_their_order() {
        let mut p = Pages::new(public(1));
        let ids: Vec<String> = (0..3).map(|i| format!("{i}a").repeat(16)).collect();
        for x in &ids { p.handle(&json!({ "do": "star", "page": x })).unwrap(); }
        assert_eq!(stars(&mut p), json!(ids));
        p.handle(&json!({ "do": "star", "page": ids[2], "before": ids[1] })).unwrap();
        assert_eq!(stars(&mut p), json!([ids[0], ids[2], ids[1]]));
        p.handle(&json!({ "do": "star", "page": ids[1], "before": ids[0] })).unwrap();
        p.handle(&json!({ "do": "star", "page": ids[0], "on": false })).unwrap();
        assert_eq!(stars(&mut p), json!([ids[1], ids[2]]));
        assert!(p.handle(&json!({ "do": "star", "page": "../x" })).is_err());
    }

    // An app that knows neither looks nor stars gave the page another name and a page inside
    // it. The files are what stood in the account then, from `write_looks`: by the code of
    // the released 0.14, and of main
    #[test]
    fn an_older_app_keeps_looks_and_stars() {
        for saved in [&include_bytes!("../tests/look-0.14.json")[..], include_bytes!("../tests/look-main.json")] {
            let (_, m, files) = two();
            let kept: BTreeMap<String, String> = serde_json::from_slice(saved).unwrap();
            for (n, b) in &kept { files.borrow_mut().insert(n.clone(), STANDARD.decode(b).unwrap()); }
            let mut p = Pages::new(m.device());
            p.pull(&m).unwrap();
            let t = p.handle(&json!({ "do": "open" })).unwrap();
            let home = t["tree"].as_array().unwrap().iter().find(|n| n["title"] == "Our home").unwrap_or_else(|| panic!("{t}")).clone();
            assert!(t["tree"].as_array().unwrap().iter().any(|n| n["parent"] == home["id"]), "the page made there: {t}");
            assert_eq!(t["stars"][0], home["id"]);
            let l = look(&mut p, home["id"].as_str().unwrap());
            assert!(l["cover"]["file"].is_string(), "{l}");
            // and its first line, a picture, stands as it did
            let lines = p.handle(&json!({ "do": "read", "page": home["id"] })).unwrap()["blocks"].clone();
            // (the older app typed in the code and wrote a line above it; the page made there has one too)
            assert_eq!((lines.as_array().unwrap().len(), &lines[1]["text"]), (5, &json!("theirs")));
            // a template still, with its breadcrumb where it was
            assert_eq!((&home["template"], &lines[3]["type"]), (&json!(true), &json!("path")));
            assert_eq!((&lines[2]["type"], &lines[2]["text"], &lines[2]["language"]), (&json!("code"), &json!("let x = 1; // old"), &json!("rust")));
            let b = &lines[0];
            assert_eq!((&b["type"], &b["width"], &b["align"], &b["caption"], &b["alt"]), (&json!("file"), &json!(40), &json!("center"), &json!("The sea"), &json!("Waves")));
            assert_eq!((&l["cover"]["y"], &l["font"], &l["small"], &l["wide"], &l["lock"]), (&json!(30), &json!("serif"), &json!(true), &json!(true), &json!(true)));
            // synced still, with what was written there before the words; the comment answered there is on its words
            let page = |t: &Value, title: &str| t["tree"].as_array().unwrap().iter().find(|n| n["title"] == title).unwrap()["id"].clone();
            let (rules, shows) = (page(&t, "Rules"), page(&t, "Shows"));
            let lines = |p: &mut Pages, page: &Value| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone();
            let (of, at) = (lines(&mut p, &rules), lines(&mut p, &shows));
            assert_eq!((&of[0]["type"], &of[1]["text"], &of[1]["depth"]), (&json!("synced"), &json!("So: Be kind always"), &json!(1)));
            assert_eq!((&at[0]["type"], &at[0]["synced"]), (&json!("synced"), &json!(format!("{}/{}", rules.as_str().unwrap(), of[0]["id"].as_str().unwrap()))));
            assert!(at.iter().any(|b| b["text"] == "theirs too"), "{at:?}");
            let c = p.handle(&json!({ "do": "comment_list", "page": rules })).unwrap()["threads"][0].clone();
            assert_eq!((&c["words"], &c["at"], &c["block"], c["replies"].as_array().unwrap().len()), (&json!("kind"), &json!([7, 11]), &of[1]["id"], 3), "{c}");
            // one changed says so, though the older app wrote the thread anew; what was deleted is gone
            let said: Vec<(&Value, bool)> = c["replies"].as_array().unwrap().iter().map(|r| (&r["text"], r["edited"].is_u64())).collect();
            assert_eq!(said, [(&json!("Or calm?"), true), (&json!("Hm"), false), (&json!("Both"), false)], "{c}");
            let kept = p.comments_doc(rules.as_str().unwrap()).unwrap();
            assert!(!json!([kept.entries("threads"), kept.entries("entries")]).to_string().contains("Quiet"));
            // two columns as wide as they were, and a link to one line, after words written before it
            let two = lines(&mut p, &page(&t, "Wide"));
            assert_eq!((&two[0]["text"], &two[0]["column"], &two[0]["colwidth"]), (&json!("Left, theirs"), &json!(1), &json!(70)), "{two:?}");
            assert_eq!((&two[1]["column"], &two[1]["colwidth"]), (&json!(2), &json!(30)));
            let to = two[1]["spans"].as_array().unwrap().iter().find(|s| s["page"].is_string()).unwrap();
            assert_eq!((&two[1]["text"], &to["text"], &to["page"], &to["line"]), (&json!("So: see Rules "), &json!("Rules"), &rules, &of[1]["id"]));
        }
    }

    fn first_named(p: &mut Pages, title: &str) -> (String, String) {
        let (page, b) = first(p);
        edit(p, &page, json!([{ "do": "set_title", "title": title }]));
        (page, b)
    }

    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_looks() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let (home, b) = first(&mut p);
        edit(&mut p, &home, json!([{ "do": "set_title", "title": "Home" }, { "do": "set_type", "block": b, "type": "file" }, { "do": "set_prop", "block": b, "key": "name", "value": file_path(&home, "sea.jpg").unwrap() },
            { "do": "set_prop", "block": b, "key": "width", "value": 40 }, { "do": "set_prop", "block": b, "key": "align", "value": "center" }, { "do": "set_prop", "block": b, "key": "caption", "value": "The sea" }, { "do": "set_prop", "block": b, "key": "alt", "value": "Waves" },
            { "do": "add_block", "after": b, "new": "code", "type": "code" }, { "do": "set_text", "block": "code", "text": "let x = 1;" }, { "do": "set_prop", "block": "code", "key": "language", "value": "rust" },
            { "do": "add_block", "after": "code", "new": "path", "type": "path" }]));
        p.handle(&json!({ "do": "own_form", "page": home })).unwrap();
        for (k, v) in [("font", "serif"), ("small", "1"), ("wide", "1"), ("lock", "1")] { set(&mut p, &home, k, v); }
        set(&mut p, &home, "cover", &json!({ "file": file_path(&home, "sea.jpg").unwrap(), "y": 30 }).to_string());
        p.handle(&json!({ "do": "star", "page": home })).unwrap();
        // lines that stand in two pages, and a comment on words of one
        let (rules, b) = first(&mut p);
        edit(&mut p, &rules, json!([{ "do": "set_title", "title": "Rules" }, { "do": "set_prop", "block": b, "key": "synced", "value": "" }, { "do": "add_block", "after": b, "new": "r", "type": "text" },
            { "do": "set_text", "block": "r", "text": "Be kind always" }, { "do": "set_prop", "block": "r", "key": "depth", "value": 1 }]));
        p.handle(&json!({ "do": "comment_add", "page": rules, "block": "r", "from": 3, "to": 7, "text": "Quiet?" })).unwrap();
        let said = |p: &mut Pages, i: usize| { let t = p.handle(&json!({ "do": "comment_list", "page": rules })).unwrap()["threads"][0].clone(); (t["id"].clone(), t["replies"][i]["name"].clone()) };
        let (t, one) = said(&mut p, 0);
        p.handle(&json!({ "do": "comment_edit", "page": rules, "thread": t, "reply": one, "text": "Or calm?" })).unwrap();
        for x in ["Quiet too", "Hm"] { p.handle(&json!({ "do": "comment_reply", "page": rules, "thread": t, "text": x })).unwrap(); }
        let gone = said(&mut p, 1).1;
        p.handle(&json!({ "do": "comment_delete", "page": rules, "thread": t, "reply": gone })).unwrap();
        let line = p.handle(&json!({ "do": "line_name", "page": rules, "block": "r" })).unwrap()["line"].clone();
        let (wide, c) = first_named(&mut p, "Wide");
        edit(&mut p, &wide, json!([{ "do": "set_text", "block": c, "text": "Left" }, { "do": "set_prop", "block": c, "key": "column", "value": 1 }, { "do": "set_prop", "block": c, "key": "colwidth", "value": 70 },
            { "do": "add_block", "after": c, "new": "right", "type": "text" }, { "do": "set_text", "block": "right", "text": "see " }, { "do": "link", "block": "right", "start": 4, "end": 4, "page": rules, "line": line },
            { "do": "set_prop", "block": "right", "key": "column", "value": 2 }, { "do": "set_prop", "block": "right", "key": "colwidth", "value": 30 }]));
        let (shows, l) = first(&mut p);
        edit(&mut p, &shows, json!([{ "do": "set_title", "title": "Shows" }, { "do": "set_prop", "block": l, "key": "synced", "value": format!("{rules}/{b}") }]));
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("LOOKS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }
}
