// Links to pages (docs/design/pages.md, Links to pages): words in a text that
// carry the page they lead to. The words are the title the page had when the
// link was made, so a page that is renamed writes in no other; what it is called
// now is said beside them each time the text is read
use super::*;

pub(super) const LINK: &str = "pagelink";
// beside it on the same words: the one line of that page, by its lasting name
pub(super) const LINE: &str = "pageline";
pub(super) fn a_line(x: &str) -> bool {
    x.split_once('@').is_some_and(|(n, by)| [n, by].iter().all(|p| (1..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())))
}

// whether words of a block, or in a table's cells, lead to the page
fn leads(b: &Block, page: &str) -> bool {
    b.text.iter().any(|s| s.marks.get(LINK).and_then(|p| p.as_str()) == Some(page)) || b.children.iter().any(|c| leads(c, page))
}

fn spans<'a>(b: &'a mut Value, out: &mut Vec<&'a mut Value>) {
    for (k, v) in b.as_object_mut().into_iter().flatten() {
        match k.as_str() {
            "spans" => out.extend(v.as_array_mut().into_iter().flatten()),
            "table" => for r in v.get_mut("rows").and_then(Value::as_array_mut).into_iter().flatten() {
                for c in r.get_mut("cells").and_then(Value::as_array_mut).into_iter().flatten() { spans(c, out); }
            },
            _ => {}
        }
    }
}

impl Pages {
    /// The words from `start` to `end` ("@" and what was typed behind it) become a
    /// link, with a space behind it to go on typing at
    pub(super) fn link(&mut self, page: &str, block: &str, start: usize, end: usize, to: &str, line: Option<&str>) -> Result<(), String> {
        if line.is_some_and(|l| !a_line(l)) { return Err("not a line".into()); }
        let (_, n) = self.find(to).ok_or("no such page")?;
        let title = if n.title.trim().is_empty() { "Untitled".to_string() } else { n.title };
        let d = self.page_doc(page)?;
        let (text, lead) = table::find(&d.blocks(), block).map(|b| (plain(b), table::lead(b))).ok_or("no such block")?;
        let (start, end) = (start.saturating_add(lead), end.saturating_add(lead));
        let units: Vec<u16> = text.encode_utf16().collect();
        if start > end || end > units.len() { return Err("a range runs forward, inside the text".into()); }
        if text.len() + title.len() > MAX_TEXT { return Err("too long".into()); }
        let space = units.get(end).is_none_or(|u| !char::from_u32(*u as u32).is_some_and(char::is_whitespace));
        d.splice(block, start, end - start, &format!("{title}{}", if space { " " } else { "" })).map_err(err)?;
        d.mark(block, start, start + utf16(&title), LINK, &json!(to)).map_err(err)?;
        // (words written into another link would keep that one's)
        d.mark(block, start, start + utf16(&title), LINE, &line.map_or(Value::Null, |l| json!(l))).map_err(err)
    }

    /// A line's lasting name, for a link to it: the window may know it by another yet
    pub(super) fn line_name(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let line = self.real(unhex(page).ok_or("not a page")?, a["block"].as_str().ok_or("no line")?);
        self.page_doc(page)?.blocks().iter().find(|b| b.id == line).ok_or("no such line")?;
        Ok(json!({ "line": line }))
    }

    /// What the pages linked to in these blocks are called now
    pub(super) fn name_links(&self, blocks: &mut [Value]) {
        let mut all = vec![];
        for b in blocks { spans(b, &mut all); }
        let mut spans: Vec<&mut Value> = all.into_iter().filter(|s| s["page"].is_string()).collect();
        if spans.is_empty() { return; }
        let names: HashMap<String, PageNode> = self.all_nodes().into_iter().map(|(_, n, _)| (n.page.clone(), n)).collect();
        for s in &mut spans {
            // by the name the window knows it by, where it was made just now
            if let (Some(p), Some(l)) = (s["page"].as_str().and_then(unhex), s["line"].as_str()) { s["line"] = json!(self.known_as(&p, l)); }
            match s["page"].as_str().and_then(|p| names.get(p)) {
                Some(n) => { s["title"] = json!(n.title); s["icon"] = json!(n.icon); if let Some(o) = own_icon(&n.own) { s["own"] = json!(o); } }
                None => s["gone"] = json!(true),
            }
        }
    }

    /// The pages that link to this one, each with the first words that do
    pub(super) fn links_to(&self, page: &str) -> Value {
        let hits: Vec<Value> = self.all_nodes().into_iter().filter(|(_, n, _)| n.page != page).filter_map(|(section, n, _)| {
            let b = self.pages.get(&unhex(&n.page)?)?.blocks().into_iter().find(|b| leads(b, page))?;
            let words: String = table::words(&b).join(" ").chars().take(160).collect();
            Some(json!({ "id": n.page, "title": n.title, "icon": n.icon, "own": own_icon(&n.own), "kind": n.kind, "section": section, "block": b.id, "text": words }))
        }).collect();
        json!({ "pages": hits })
    }
}
