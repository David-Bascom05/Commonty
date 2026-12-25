// Links to pages (docs/design/pages.md, Links to pages): words in a text that
// carry the page they lead to. The words are the title the page had when the
// link was made, so a page that is renamed writes in no other; what it is called
// now is said beside them each time the text is read
use super::*;

pub(super) const LINK: &str = "pagelink";

/// The pages a block's words lead to
fn led(b: &Block) -> impl Iterator<Item = &str> { b.text.iter().filter_map(|s| s.marks.get(LINK)?.as_str()) }

impl Pages {
    /// The words from `start` to `end` ("@" and what was typed behind it) become a
    /// link, with a space behind it to go on typing at
    pub(super) fn link(&mut self, page: &str, block: &str, start: usize, end: usize, to: &str) -> Result<(), String> {
        let (_, n) = self.find(to).ok_or("no such page")?;
        let title = if n.title.trim().is_empty() { "Untitled".to_string() } else { n.title };
        let d = self.page_doc(page)?;
        let text = d.blocks().iter().find(|b| b.id == block).map(plain).ok_or("no such block")?;
        let units: Vec<u16> = text.encode_utf16().collect();
        if start > end || end > units.len() { return Err("a range runs forward, inside the text".into()); }
        if text.len() + title.len() > MAX_TEXT { return Err("too long".into()); }
        let space = units.get(end).is_none_or(|u| !char::from_u32(*u as u32).is_some_and(char::is_whitespace));
        d.splice(block, start, end - start, &format!("{title}{}", if space { " " } else { "" })).map_err(err)?;
        d.mark(block, start, start + utf16(&title), LINK, &json!(to)).map_err(err)
    }

    /// What the pages linked to in these blocks are called now
    pub(super) fn name_links(&self, blocks: &mut [Value]) {
        let mut spans: Vec<&mut Value> = blocks.iter_mut().filter_map(|b| b.get_mut("spans")?.as_array_mut()).flatten().filter(|s| s["page"].is_string()).collect();
        if spans.is_empty() { return; }
        let names: HashMap<String, (String, String)> = self.all_nodes().into_iter().map(|(_, n, _)| (n.page, (n.title, n.icon))).collect();
        for s in &mut spans {
            match s["page"].as_str().and_then(|p| names.get(p)) {
                Some((title, icon)) => { s["title"] = json!(title); s["icon"] = json!(icon); }
                None => s["gone"] = json!(true),
            }
        }
    }

    /// The pages that link to this one, each with the first words that do
    pub(super) fn links_to(&self, page: &str) -> Value {
        let hits: Vec<Value> = self.all_nodes().into_iter().filter(|(_, n, _)| n.page != page).filter_map(|(section, n, _)| {
            let b = self.pages.get(&unhex(&n.page)?)?.blocks().into_iter().find(|b| led(b).any(|p| p == page))?;
            let words: String = plain(&b).chars().take(160).collect();
            Some(json!({ "id": n.page, "title": n.title, "icon": n.icon, "kind": n.kind, "section": section, "block": b.id, "text": words }))
        }).collect();
        json!({ "pages": hits })
    }
}
