//! Pages in the one search (docs/design/search.md): what Pages' own search
//! finds, by title and then by what a page says. Its pages are in memory
//! already; a page that was deleted is not in it.
use crate::PagesExt;
use commonty_app_device::find::{says, Ask, Finder, Found, Hit, How, Line};
use serde_json::json;

/// what Pages' own search gives
const MOST: usize = 50;

pub(crate) struct Finds;

impl Finder for Finds {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        // pages that were never opened on this device are not made for a search
        if ask.ended() || !ask.space.is_empty() || ask.words.is_empty() || !ask.chips.is_empty() || !ask.device().dir.join("pages").exists() {
            return Ok(Found::default());
        }
        let out = ask.device().pages(&json!({ "do": "search", "query": ask.words }))?;
        let all = out["hits"].as_array().cloned().unwrap_or_default();
        let hits = all.iter().map(|h| {
            let text = |k: &str| h[k].as_str().unwrap_or_default().to_string();
            let (id, title, said) = (text("id"), text("title"), text("snippet"));
            let how = if says(&ask.words, &title) { How::Named } else { How::Said };
            Hit {
                open: ("pages".into(), json!({ "page": id })), id, title: if title.is_empty() { "Untitled".into() } else { title },
                under: String::new(), at: None, how, line: (!said.is_empty()).then(|| Line { line: said, ..Line::default() }), picture: None,
            }
        }).collect();
        // Pages gives the first 50 and does not count the rest
        Ok(Found { more: all.len() >= MOST, hits, ..Found::default() })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_device::device::Device;
    use commonty_app_device::find::{find, held_to, Asked};
    use commonty_app_device::testing::{alone, PIN};

    fn page(d: &Device, title: &str, text: &str) -> String {
        let id = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }, { "do": "add_block", "after": null, "new": "b", "type": "text" }, { "do": "set_text", "block": "b", "text": text }] })).unwrap();
        id
    }

    /// The threat: a deleted page is found
    #[test]
    fn pages_are_found_by_title_then_text_and_a_deleted_one_by_nothing() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let ask = |w: &str| find(&d, Asked { app: "pages".into(), words: w.into(), by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
        assert!(ask("kitchen").hits.is_empty() && !d.dir.join("pages").exists(), "a search makes no Pages");
        let (a, b, gone) = (page(&d, "Groceries", "paint for the kitchen"), page(&d, "Kitchen", "tiles"), page(&d, "Old kitchen", "sink"));
        d.pages(&json!({ "do": "delete_page", "page": gone })).unwrap();
        held_to(&d, "pages", "kitchen", &[&gone, "Old kitchen"]);
        let f = ask("kitchen");
        assert_eq!(f.hits.iter().map(|h| (h.id.clone(), h.how)).collect::<Vec<_>>(), [(b, How::Named), (a.clone(), How::Said)]);
        assert_eq!(f.hits[1].line.as_ref().unwrap().line, "paint for the kitchen");
        assert_eq!(f.hits[1].open, ("pages".into(), json!({ "page": a })));
    }
}
