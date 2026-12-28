// How a picture stands in a page (docs/design/pages.md, Pictures): properties of its line,
// each optional. A version without them shows the picture as it did and keeps them. And the
// language of a line of code
use super::*;

/// In percent of the page's width
pub(super) const WIDTH: &str = "width";
/// "center" or "right"; the left without it
pub(super) const ALIGN: &str = "align";
/// The words under it
pub(super) const CAPTION: &str = "caption";
/// What is on it, for who does not see it
pub(super) const ALT: &str = "alt";
pub(super) const LOOKS: &[&str] = &[WIDTH, ALIGN, CAPTION, ALT];

/// A language of code by its short name; one that is not known here is kept
pub(crate) fn a_language(l: &str) -> bool { !l.is_empty() && l.len() <= 40 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b"+#-_.".contains(&b)) }

/// Whether a value is one of that property; any is, of another one
pub(super) fn fits(key: &str, v: &Value) -> bool {
    v.is_null() || match key {
        WIDTH => v.as_u64().is_some_and(|n| (10..=100).contains(&n)),
        ALIGN => matches!(v.as_str(), Some("center" | "right")),
        CAPTION | ALT => v.as_str().is_some_and(|t| !t.is_empty() && t.chars().count() <= 1_000 && !t.chars().any(char::is_control)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages};

    #[test]
    fn a_picture_has_a_width_a_side_and_words() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let set = |key: &str, value: Value| json!([{ "do": "set_prop", "block": b, "key": key, "value": value }]);
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "file" }, { "do": "set_prop", "block": b, "key": "name", "value": "sea.jpg" }]));
        let all = [("width", json!(40)), ("align", json!("center")), ("caption", json!("The sea <at> noon")), ("alt", json!("Waves"))];
        for (k, v) in &all { edit(&mut p, &page, set(k, v.clone())); }
        let read = |p: &mut Pages, page: &str| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0].clone();
        for (k, v) in &all { assert_eq!(&read(&mut p, &page)[*k], v); }
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        for (k, v) in &all { assert_eq!(&read(&mut p, &copy)[*k], v); }
        for (k, v) in [("width", json!(9)), ("width", json!(101)), ("width", json!("40")), ("align", json!("top")), ("caption", json!("")), ("caption", json!("a\nb")), ("alt", json!("x".repeat(1_001)))] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": set(k, v.clone()) })).is_err(), "{k} {v}");
        }
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "code" }, { "do": "set_prop", "block": b, "key": "language", "value": "rust" }]));
        assert_eq!(read(&mut p, &page)["language"], "rust");
        for l in ["a b", "", "x\n"] { assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": set("language", json!(l)) })).is_err(), "{l}"); }
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "file" }]));
        edit(&mut p, &page, set("width", Value::Null));
        assert_eq!(read(&mut p, &page).get("width"), None);
    }
}
