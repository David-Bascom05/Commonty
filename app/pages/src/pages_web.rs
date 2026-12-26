// A web link shown as a card (docs/design/pages.md, Web links): a line of text whose
// words are the page's title and lead there, with the property `preview`: what the page
// says of itself, "" when nothing. Its picture is a file of the page (`name`). An app
// without previews shows the title as a link and keeps the rest
use super::*;

pub(super) const PREVIEW: &str = "preview";

pub(super) fn may(about: &str) -> bool { about.len() <= 2_000 && !about.chars().any(char::is_control) }

/// What it says, if the line is one: its words still lead somewhere
pub(super) fn of(b: &Block) -> Option<&str> {
    if b.kind != "text" || table::is(b) || button::of(b).is_some() { return None; }
    let to = |s: &Span| s.marks.get("link").and_then(|x| x.as_str()).filter(|x| web_address(x)).map(String::from);
    let first = to(b.text.first()?)?;
    if !b.text.iter().all(|s| to(s).as_ref() == Some(&first)) { return None; }
    b.props.get(PREVIEW)?.as_str().filter(|x| may(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages};

    #[test]
    fn a_card_is_a_link_with_what_it_says() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let line = |p: &mut Pages, page: &str| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0].clone();
        let pic = format!(".commonty/pages/{page}/f/0123456789abcdef/preview.jpg");
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "Tiles" }, { "do": "mark", "block": b, "start": 0, "end": 5, "key": "link", "on": true, "value": "https://example.com/" },
            { "do": "set_prop", "block": b, "key": "preview", "value": "All about tiles" }, { "do": "set_prop", "block": b, "key": "name", "value": pic }]));
        let want = json!({ "id": b, "type": "preview", "text": "Tiles", "spans": [{ "text": "Tiles", "marks": [], "link": "https://example.com/" }], "preview": "All about tiles", "name": pic });
        assert_eq!(line(&mut p, &page), want);
        // its picture is the page's, and is kept with it
        assert_eq!(p.files_of(&page).unwrap(), std::slice::from_ref(&pic));
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!((&line(&mut p, &copy)["type"], &line(&mut p, &copy)["preview"]), (&json!("preview"), &json!("All about tiles")));
        assert!(p.handle(&json!({ "do": "markdown", "page": page })).map_or(true, |m| m.to_string().contains("https://example.com/")));
        for v in [json!(5), json!("a\nb"), json!("x".repeat(2_001))] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": b, "key": "preview", "value": v }] })).is_err());
        }
        // words of it lead elsewhere, or nowhere: a line again
        edit(&mut p, &page, json!([{ "do": "mark", "block": b, "start": 0, "end": 2, "key": "link", "on": false }]));
        assert_eq!(line(&mut p, &page)["type"], "text");
    }
}
