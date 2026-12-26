// A button in a page (docs/design/pages.md, Buttons): a line of text whose words are what
// it says, with the property `button`: the lines it adds, as Markdown. An app without
// buttons shows the words and keeps the property
use super::*;

pub(super) const BUTTON: &str = "button";

pub(super) fn may(lines: &str) -> bool { lines.len() <= 20_000 && !lines.chars().any(|c| c.is_control() && c != '\n' && c != '\t') }

/// What it adds, if the line is one
pub(super) fn of(b: &Block) -> Option<&str> {
    if b.kind != "text" || table::is(b) { return None; }
    b.props.get(BUTTON)?.as_str().filter(|x| may(x))
}

/// The marks, links and tick of a line just put in, as the window read them (`l`)
pub(super) fn look(d: &mut Doc, new: &str, l: &Value) -> Result<(), String> {
    let mut at = 0;
    let whole = l["text"].as_str().unwrap_or_default();
    let runs = l["spans"].as_array().map_or(&[][..], Vec::as_slice);
    if runs.iter().filter_map(|r| r["text"].as_str()).collect::<String>() == whole {
        for r in runs {
            let end = at + utf16(r["text"].as_str().unwrap_or_default());
            if end > at {
                for m in r["marks"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|m| MARKS.contains(m)) { d.mark(new, at, end, m, &json!(true)).map_err(err)?; }
                if let Some(x) = r["link"].as_str().filter(|x| web_address(x)) { d.mark(new, at, end, "link", &json!(x)).map_err(err)?; }
            }
            at = end;
        }
    }
    if let Some(c) = l["checked"].as_bool() { d.set_block_prop(new, "checked", &json!(c)).map_err(err)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages};

    fn read(p: &mut Pages, page: &str) -> Vec<Value> { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone() }

    #[test]
    fn a_button_is_a_line_with_what_it_adds() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "New week" }, { "do": "set_prop", "block": b, "key": "button", "value": "- [ ] Shop" }]));
        assert_eq!(read(&mut p, &page)[0], json!({ "id": b, "type": "button", "text": "New week", "button": "- [ ] Shop" }));
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(read(&mut p, &copy)[0]["button"], "- [ ] Shop");
        for v in [json!(5), json!("a\u{0}b"), json!("x".repeat(20_001))] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": b, "key": "button", "value": v }] })).is_err());
        }
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": b, "key": "button", "value": null }]));
        assert_eq!(read(&mut p, &page)[0]["type"], "text");
    }

    #[test]
    fn a_press_puts_its_lines_under_it_and_undo_takes_them_back() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        // (one that says nothing stays too)
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": b, "key": "button", "value": "" }, { "do": "add_block", "after": b, "new": "z", "type": "text" }, { "do": "set_text", "block": "z", "text": "end" }]));
        let lines = json!([{ "type": "todo", "text": "Buy oat milk", "checked": false, "spans": [{ "text": "Buy ", "marks": [] }, { "text": "oat", "marks": ["bold", "nope"] }, { "text": " milk", "marks": [], "link": "https://example.org/" }] },
            { "type": "bullet", "text": "two", "depth": 1 }]);
        p.handle(&json!({ "do": "put_template", "page": page, "after": b, "lines": lines })).unwrap();
        let r = read(&mut p, &page);
        assert_eq!(r.iter().map(|x| x["type"].as_str().unwrap()).collect::<Vec<_>>(), ["button", "todo", "bullet", "text"]);
        assert_eq!(r[1]["spans"], json!([{ "text": "Buy ", "marks": [] }, { "text": "oat", "marks": ["bold"] }, { "text": " milk", "marks": [], "link": "https://example.org/" }]));
        assert_eq!((&r[2]["depth"], &r[3]["text"]), (&json!(1), &json!("end")));
        p.handle(&json!({ "do": "undo", "page": page })).unwrap();
        assert_eq!(read(&mut p, &page).len(), 2);
    }
}
