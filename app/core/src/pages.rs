//! Pages, what the window's `pages` command does (docs/design/pages.md,
//! Editor). The window sends actions; this keeps the documents (one sidebar
//! document per section, one document per page, all in the engine) and
//! answers with plain JSON. Nothing here reads or writes a file: the app
//! takes what `drain` hands out (updates to sign and store, one per document)
//! and gives back snapshots through `load`.
//!
//! The window's blocks have ids of its own until the engine has given them
//! real ones (a block it made while typing is `new-…`); `alias` maps one to
//! the other for the page, so later edits find the block.
use commonty_pages_engine::{Block, Doc, PageNode};
use commonty_pages_core::update::{DeviceKey, DocId, DocKind};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

/// The sections' own names: Private, and one per space by its id
pub const PRIVATE: &str = "private";
/// Longest title or block text the window may send
pub const MAX_TEXT: usize = 100_000;
const MAX_EDITS: usize = 2_000;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Prefs {
    pub resume: Option<bool>,
    pub shortcuts: Option<bool>,
}

pub struct Pages {
    device: DeviceKey,
    sidebars: BTreeMap<String, Doc>,
    pages: HashMap<DocId, Doc>,
    alias: HashMap<(DocId, String), String>,
    spaces: Vec<(String, String)>,
    pub prefs: Prefs,
    last: Option<String>,
    // documents changed since they were last journaled
    touched: Vec<DocId>,
    sync: Syncing,
}

/// Where Pages keeps its documents: update objects, one per update, each
/// device writing under its own name so no two devices write one path
pub const ROOT: &str = ".commonty/pages/";

pub fn hex(id: &DocId) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<DocId> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// A section's sidebar document: named from the section, the same on every device
pub fn sidebar_id(section: &str) -> DocId {
    let h = Sha256::digest(format!("commonty pages sidebar v1/{section}"));
    h[..16].try_into().unwrap()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// What changed between two texts, as one splice in UTF-16 units:
/// (position, how many to delete, what to insert)
pub fn diff(old: &str, new: &str) -> (usize, usize, String) {
    let o: Vec<u16> = old.encode_utf16().collect();
    let n: Vec<u16> = new.encode_utf16().collect();
    let mut a = 0;
    while a < o.len() && a < n.len() && o[a] == n[a] {
        a += 1;
    }
    let mut b = 0;
    while b < o.len() - a && b < n.len() - a && o[o.len() - 1 - b] == n[n.len() - 1 - b] {
        b += 1;
    }
    // never split a surrogate pair
    if a > 0 && (0xD800..0xDC00).contains(&o[a - 1]) {
        a -= 1;
    }
    let ins = String::from_utf16_lossy(&n[a..n.len() - b]);
    let ins = if (0xDC00..0xE000).contains(n.get(n.len() - b).unwrap_or(&0)) && b > 0 {
        // the suffix starts inside a pair: take it into the insert
        b -= 1;
        String::from_utf16_lossy(&n[a..n.len() - b])
    } else {
        ins
    };
    (a, o.len() - a - b, ins)
}

impl Pages {
    pub fn new(device: DeviceKey) -> Pages {
        Pages { device, sidebars: BTreeMap::new(), pages: HashMap::new(), alias: HashMap::new(), spaces: vec![],
            prefs: Prefs::default(), last: None, touched: vec![], sync: Syncing::default() }
    }

    /// The spaces the person is in, as (id, title); each has a section
    pub fn set_spaces(&mut self, spaces: Vec<(String, String)>) {
        self.spaces = spaces;
    }

    fn sidebar(&mut self, section: &str) -> Result<&mut Doc, String> {
        if section != PRIVATE && !self.spaces.iter().any(|(id, _)| id == section) {
            return Err(format!("no section {section}"));
        }
        if !self.sidebars.contains_key(section) {
            let d = Doc::new(sidebar_id(section), &self.device).map_err(err)?;
            self.sidebars.insert(section.to_string(), d);
        }
        Ok(self.sidebars.get_mut(section).unwrap())
    }

    fn kind_of(&self, id: &DocId) -> DocKind {
        if *id == sidebar_id(PRIVATE) { return DocKind::Sidebar; }
        // from this device's own copy of the sidebar, never from the update
        match self.find(&hex(id)) {
            Some((_, n)) if n.kind == "database" => DocKind::Database,
            Some(_) => DocKind::Page,
            None => DocKind::Page,
        }
    }

    fn all_nodes(&self) -> Vec<(String, PageNode, Option<String>)> {
        // (section, node, parent's page id), parents before children
        fn walk(section: &str, nodes: &[PageNode], parent: Option<&str>, out: &mut Vec<(String, PageNode, Option<String>)>) {
            for n in nodes {
                out.push((section.to_string(), n.clone(), parent.map(str::to_string)));
                walk(section, &n.children, Some(&n.page), out);
            }
        }
        let mut out = vec![];
        for (section, d) in &self.sidebars {
            walk(section, &d.pages(), None, &mut out);
        }
        out
    }

    fn find(&self, page: &str) -> Option<(String, PageNode)> {
        self.all_nodes().into_iter().find(|(_, n, _)| n.page == page).map(|(s, n, _)| (s, n))
    }

    fn page_doc(&mut self, page: &str) -> Result<&mut Doc, String> {
        let id = unhex(page).ok_or("not a page")?;
        if self.find(page).is_none() {
            return Err("no such page".into());
        }
        if !self.pages.contains_key(&id) {
            let d = Doc::new(id, &self.device).map_err(err)?;
            self.pages.insert(id, d);
        }
        Ok(self.pages.get_mut(&id).unwrap())
    }

    fn real(&self, page: DocId, block: &str) -> String {
        self.alias.get(&(page, block.to_string())).cloned().unwrap_or_else(|| block.to_string())
    }

    pub fn handle(&mut self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("open") => Ok(self.open()),
            Some("read") => self.read(action["page"].as_str().ok_or("no page")?),
            Some("add_page") => self.add_page(action),
            Some("edit") => self.edit(action),
            Some("export") => self.export(action),
            Some("import") => self.import(action),
            Some("duplicate") => self.duplicate(action),
            Some("search") => self.search(action["query"].as_str().ok_or("no query")?),
            Some("move_page") => self.move_page(action),
            Some("delete_page") => self.delete_page(action["page"].as_str().ok_or("no page")?),
            Some("prefs_read") => Ok(json!({ "resume": self.prefs.resume.unwrap_or(true), "shortcuts": self.prefs.shortcuts.unwrap_or(true) })),
            Some("prefs") => {
                if let Some(b) = action["resume"].as_bool() { self.prefs.resume = Some(b); }
                if let Some(b) = action["shortcuts"].as_bool() { self.prefs.shortcuts = Some(b); }
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }

    fn open(&mut self) -> Value {
        let tree: Vec<Value> = self.all_nodes().into_iter()
            .map(|(section, n, parent)| json!({ "id": n.page, "title": n.title, "icon": n.icon, "parent": parent, "section": section }))
            .collect();
        let last = if self.prefs.resume.unwrap_or(true) { self.last.clone().filter(|l| tree.iter().any(|n| n["id"] == *l)) } else { None };
        json!({ "tree": tree, "last": last,
            "spaces": self.spaces.iter().map(|(id, title)| json!({ "id": id, "title": title })).collect::<Vec<_>>(),
            "prefs": { "resume": self.prefs.resume.unwrap_or(true), "shortcuts": self.prefs.shortcuts.unwrap_or(true) } })
    }

    fn read(&mut self, page: &str) -> Result<Value, String> {
        let (_, node) = self.find(page).ok_or("no such page")?;
        let id = unhex(page).ok_or("not a page")?;
        let blocks: Vec<Value> = self.page_doc(page)?.blocks().iter().map(block_json).collect();
        // the window's own ids stay what it knows them by
        let back: HashMap<&String, &String> = self.alias.iter().filter(|((p, _), _)| *p == id).map(|((_, k), v)| (v, k)).collect();
        let blocks = blocks.into_iter().map(|mut b| {
            if let Some(k) = back.get(&b["id"].as_str().unwrap_or_default().to_string()) { b["id"] = json!(k); }
            b
        }).collect::<Vec<_>>();
        self.last = Some(page.to_string());
        Ok(json!({ "title": node.title, "icon": node.icon, "blocks": blocks }))
    }

    fn add_page(&mut self, a: &Value) -> Result<Value, String> {
        let section = a["section"].as_str().unwrap_or(PRIVATE).to_string();
        let parent = a["parent"].as_str().map(str::to_string);
        let mut id = [0u8; 16];
        getrandom::getrandom(&mut id).map_err(err)?;
        let page = hex(&id);
        let parent_node = match &parent {
            Some(p) => {
                let (s, n) = self.find(p).ok_or("no such parent")?;
                if s != section { return Err("a page stays in its section".into()); }
                Some(n.id)
            }
            None => None,
        };
        let sb = self.sidebar(&section)?;
        sb.add_page(parent_node.as_deref(), usize::MAX, &page, "", "page").map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        // a new page opens with one empty block to type in
        let d = self.page_doc(&page)?;
        d.add_block(None, 0, "text").map_err(err)?;
        self.touched.push(id);
        Ok(json!({ "id": page }))
    }

    fn export(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let read = self.read(page)?;
        let title = read["title"].as_str().unwrap_or_default().to_string();
        let blocks = read["blocks"].as_array().cloned().unwrap_or_default();
        let (ext, text) = match a["format"].as_str() {
            Some("html") => ("html", crate::pages_md::export_html(&title, &blocks)),
            Some("markdown") | None => ("md", crate::pages_md::export_markdown(&title, &blocks)),
            Some(_) => return Err("export as markdown or html".into()),
        };
        // a file name made of letters, digits, dashes and spaces only
        let stem: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).take(60).collect();
        let stem = if stem.trim().is_empty() { "Untitled".to_string() } else { stem.trim().to_string() };
        Ok(json!({ "name": format!("{stem}.{ext}"), "text": text }))
    }

    /// A Markdown text made into a new page
    fn import(&mut self, a: &Value) -> Result<Value, String> {
        let (title, blocks) = crate::pages_md::import_markdown(a["markdown"].as_str().ok_or("no text")?)?;
        let made = self.add_page(&json!({ "section": a["section"], "parent": a["parent"] }))?;
        let page = made["id"].as_str().ok_or("no page")?.to_string();
        let id = unhex(&page).ok_or("not a page")?;
        let (section, node) = self.find(&page).ok_or("no such page")?;
        let sb = self.sidebar(&section)?;
        sb.set_page(&node.id, "title", &title).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        let d = self.page_doc(&page)?;
        let first = d.blocks().first().map(|b| b.id.clone());
        for (i, b) in blocks.iter().enumerate() {
            let kind = b["type"].as_str().filter(|k| KINDS.contains(k)).unwrap_or("text");
            let text = b["text"].as_str().unwrap_or_default();
            let bid = match (i, &first) {
                (0, Some(f)) => { d.set_block_type(f, kind).map_err(err)?; f.clone() }
                _ => d.add_block(None, usize::MAX, kind).map_err(err)?,
            };
            d.splice(&bid, 0, 0, text).map_err(err)?;
            if let Some(c) = b["checked"].as_bool() { d.set_block_prop(&bid, "checked", &json!(c)).map_err(err)?; }
        }
        self.touched.push(id);
        Ok(json!({ "id": page }))
    }

    /// A copy of a page beside it (a template is a page that is copied)
    fn duplicate(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let read = self.read(page)?;
        let (section, node) = self.find(page).ok_or("no such page")?;
        let parent = self.all_nodes().into_iter().find(|(_, n, _)| n.page == page).and_then(|(_, _, p)| p);
        let made = self.add_page(&json!({ "section": section, "parent": parent }))?;
        let copy = made["id"].as_str().ok_or("no page")?.to_string();
        let title = format!("{} (copy)", node.title);
        let (_, cn) = self.find(&copy).ok_or("no such page")?;
        let sb = self.sidebar(&section)?;
        sb.set_page(&cn.id, "title", title.trim()).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        let blocks = read["blocks"].as_array().cloned().unwrap_or_default();
        let d = self.page_doc(&copy)?;
        let first = d.blocks().first().map(|b| b.id.clone());
        for (i, b) in blocks.iter().enumerate() {
            let kind = b["type"].as_str().filter(|k| KINDS.contains(k)).unwrap_or("text");
            let bid = match (i, &first) {
                (0, Some(f)) => { d.set_block_type(f, kind).map_err(err)?; f.clone() }
                _ => d.add_block(None, usize::MAX, kind).map_err(err)?,
            };
            d.splice(&bid, 0, 0, b["text"].as_str().unwrap_or_default()).map_err(err)?;
            if let Some(c) = b["checked"].as_bool() { d.set_block_prop(&bid, "checked", &json!(c)).map_err(err)?; }
        }
        let cid = unhex(&copy).ok_or("not a page")?;
        self.touched.push(cid);
        Ok(json!({ "id": copy }))
    }

    /// Pages whose title or text holds every word of the query, titles first,
    /// each with a short piece of the text around the first hit
    fn search(&mut self, query: &str) -> Result<Value, String> {
        if query.chars().count() > 200 { return Err("that search is too long".into()); }
        let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        if words.is_empty() { return Ok(json!({ "hits": [] })); }
        let mut hits: Vec<(bool, Value)> = vec![];
        for (section, n, _) in self.all_nodes() {
            let in_title = { let t = n.title.to_lowercase(); words.iter().all(|w| t.contains(w)) };
            let body: Vec<String> = match unhex(&n.page).and_then(|id| self.pages.get(&id)) {
                Some(d) => d.blocks().iter().map(plain).collect(),
                None => vec![],
            };
            let whole = format!("{} {}", n.title, body.join(" ")).to_lowercase();
            if !words.iter().all(|w| whole.contains(w)) { continue; }
            let snippet = body.iter().find(|t| t.to_lowercase().contains(&words[0])).map(|t| snippet(t, &words[0])).unwrap_or_default();
            hits.push((in_title, json!({ "id": n.page, "title": n.title, "section": section, "snippet": snippet })));
            if hits.len() >= 500 { break; }
        }
        hits.sort_by_key(|(t, _)| !*t);
        Ok(json!({ "hits": hits.into_iter().take(50).map(|(_, h)| h).collect::<Vec<_>>() }))
    }

    /// A page under another (or at the top of its section), at a place among its
    /// siblings. Not into another section (that is a change of who may see it),
    /// and never into itself or what is under it
    fn move_page(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let (section, node) = self.find(page).ok_or("no such page")?;
        let parent = match a["parent"].as_str() {
            Some(p) => {
                let (s, n) = self.find(p).ok_or("no such parent")?;
                if s != section { return Err("a page stays in its section".into()); }
                if p == page || has_page(&node.children, p) { return Err("a page cannot go inside itself".into()); }
                Some(n.id)
            }
            None => None,
        };
        let at = a["index"].as_u64().map_or(usize::MAX, |i| i as usize);
        let sb = self.sidebar(&section)?;
        sb.move_page(&node.id, parent.as_deref(), at).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    fn delete_page(&mut self, page: &str) -> Result<Value, String> {
        let (section, node) = self.find(page).ok_or("no such page")?;
        let sb = self.sidebar(&section)?;
        sb.delete_page(&node.id).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    fn edit(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let edits = a["edits"].as_array().ok_or("no edits")?;
        if edits.len() > MAX_EDITS { return Err("too many edits".into()); }
        let id = unhex(&page).ok_or("not a page")?;
        for e in edits { self.one(&page, id, e)?; }
        self.touched.push(id);
        Ok(json!({ "ok": true }))
    }

    fn one(&mut self, page: &str, id: DocId, e: &Value) -> Result<(), String> {
        let s = |k: &str| e[k].as_str().ok_or_else(|| format!("no {k}"));
        let text_ok = |t: &str| if t.len() > MAX_TEXT { Err("too long".to_string()) } else { Ok(()) };
        match e["do"].as_str() {
            Some("set_title") => {
                let t = s("title")?;
                text_ok(t)?;
                let (section, node) = self.find(page).ok_or("no such page")?;
                let sb = self.sidebar(&section)?;
                sb.set_page(&node.id, "title", t).map_err(err)?;
                let sid = sb.id();
                self.touched.push(sid);
            }
            Some("set_icon") => {
                // one emoji or a few characters, never markup-sized
                let i = s("icon")?;
                if i.chars().count() > 8 || i.chars().any(|c| c.is_control() || c == '<' || c == '>') { return Err("not an icon".into()); }
                let (section, node) = self.find(page).ok_or("no such page")?;
                let sb = self.sidebar(&section)?;
                sb.set_page(&node.id, "icon", i).map_err(err)?;
                let sid = sb.id();
                self.touched.push(sid);
            }
            Some("set_text") => {
                let t = s("text")?;
                text_ok(t)?;
                let b = self.real(id, s("block")?);
                let d = self.page_doc(page)?;
                let old = d.blocks().iter().find(|x| x.id == b).map(plain).ok_or("no such block")?;
                let (at, del, ins) = diff(&old, t);
                d.splice(&b, at, del, &ins).map_err(err)?;
            }
            Some("set_type") => {
                let b = self.real(id, s("block")?);
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                self.page_doc(page)?.set_block_type(&b, kind).map_err(err)?;
            }
            Some("set_prop") => {
                let b = self.real(id, s("block")?);
                let key = s("key")?;
                if !["checked", "language"].contains(&key) { return Err("unknown property".into()); }
                self.page_doc(page)?.set_block_prop(&b, key, &e["value"]).map_err(err)?;
            }
            Some("add_block") => {
                let after = e["after"].as_str().map(|x| self.real(id, x));
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let d = self.page_doc(page)?;
                let at = after.and_then(|a| d.blocks().iter().position(|x| x.id == a)).map_or(0, |i| i + 1);
                let new = d.add_block(None, at, kind).map_err(err)?;
                self.alias.insert((id, s("new")?.to_string()), new);
            }
            Some("split") => {
                let b = self.real(id, s("block")?);
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let at = e["at"].as_u64().ok_or("no at")? as usize;
                let d = self.page_doc(page)?;
                let blocks = d.blocks();
                let i = blocks.iter().position(|x| x.id == b).ok_or("no such block")?;
                let text = plain(&blocks[i]);
                let len = utf16(&text);
                let at = at.min(len);
                let tail: String = String::from_utf16_lossy(&text.encode_utf16().skip(at).collect::<Vec<_>>());
                let new = d.add_block(None, i + 1, kind).map_err(err)?;
                d.splice(&new, 0, 0, &tail).map_err(err)?;
                d.splice(&b, at, len - at, "").map_err(err)?;
                self.alias.insert((id, s("new")?.to_string()), new);
            }
            Some("merge") => {
                let b = self.real(id, s("block")?);
                let into = self.real(id, s("into")?);
                let d = self.page_doc(page)?;
                let blocks = d.blocks();
                let text = blocks.iter().find(|x| x.id == b).map(plain).ok_or("no such block")?;
                let end = blocks.iter().find(|x| x.id == into).map(|x| utf16(&plain(x))).ok_or("no such block")?;
                d.splice(&into, end, 0, &text).map_err(err)?;
                d.delete_block(&b).map_err(err)?;
            }
            Some("delete_block") => {
                let b = self.real(id, s("block")?);
                self.page_doc(page)?.delete_block(&b).map_err(err)?;
            }
            _ => return Err("unknown edit".into()),
        }
        Ok(())
    }
}

// about 80 characters of `text` around the word's first place in it
fn snippet(text: &str, word: &str) -> String {
    let lower = text.to_lowercase();
    let at = lower.find(word).map_or(0, |b| lower[..b].chars().count());
    let from = at.saturating_sub(30);
    let piece: String = text.chars().skip(from).take(80).collect();
    format!("{}{piece}{}", if from > 0 { "…" } else { "" }, if text.chars().count() > from + 80 { "…" } else { "" })
}

fn has_page(nodes: &[PageNode], page: &str) -> bool {
    nodes.iter().any(|n| n.page == page || has_page(&n.children, page))
}

#[path = "pages_sync.rs"]
mod sync_;
pub use sync_::{Chain, Objects};
use sync_::Syncing;

/// The block kinds the window draws
pub const KINDS: &[&str] = &["text", "h1", "h2", "h3", "bullet", "number", "todo", "quote", "code", "divider"];

fn plain(b: &Block) -> String {
    b.text.iter().map(|s| s.text.as_str()).collect()
}

fn block_json(b: &Block) -> Value {
    let mut v = json!({ "id": b.id, "type": b.kind, "text": plain(b) });
    if let Some(c) = b.props.get("checked") { v["checked"] = c.clone(); }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::sync_::{object_path, parse_path, snapshot_path, Put};
    use commonty_pages_core::update;

    fn pages() -> Pages { Pages::new([7; 32]) }

    fn first(p: &mut Pages) -> (String, String) {
        let page = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let b = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        (page, b)
    }

    fn edit(p: &mut Pages, page: &str, edits: Value) {
        p.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
    }

    #[test]
    fn diff_is_one_splice() {
        assert_eq!(diff("hello", "help"), (3, 2, "p".into()));
        assert_eq!(diff("", "abc"), (0, 0, "abc".into()));
        assert_eq!(diff("abc", ""), (0, 3, "".into()));
        assert_eq!(diff("same", "same"), (4, 0, String::new()));
    }

    #[test]
    fn diff_keeps_surrogate_pairs_whole() {
        for (a, b) in [("a😀b", "a😁b"), ("😀", "😁"), ("x😀", "x"), ("é😀😀", "é😀")] {
            let (at, del, ins) = diff(a, b);
            let mut u: Vec<u16> = a.encode_utf16().collect();
            u.splice(at..at + del, ins.encode_utf16());
            assert_eq!(String::from_utf16(&u).unwrap(), b);
        }
    }

    #[test]
    fn a_new_page_has_a_block_and_shows_in_the_tree() {
        let mut p = pages();
        let (page, _) = first(&mut p);
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        assert_eq!(o["tree"][0]["id"], page.as_str());
        assert_eq!(o["tree"][0]["section"], "private");
    }

    #[test]
    fn typing_and_splitting() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "hello world" }]));
        edit(&mut p, &page, json!([{ "do": "split", "block": b, "at": 5, "new": "new-1", "type": "text" }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": "new-1", "text": "!world" }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"][0]["text"], "hello");
        assert_eq!(r["blocks"][1]["text"], "!world");
        assert_eq!(r["blocks"][1]["id"], "new-1");
        edit(&mut p, &page, json!([{ "do": "merge", "block": "new-1", "into": b }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"].as_array().unwrap().len(), 1);
        assert_eq!(r["blocks"][0]["text"], "hello!world");
    }

    #[test]
    fn nesting_and_titles() {
        let mut p = pages();
        let (page, _) = first(&mut p);
        let child = p.handle(&json!({ "do": "add_page", "section": "private", "parent": page })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &child, json!([{ "do": "set_title", "title": "Reno plan" }]));
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let n = o["tree"].as_array().unwrap().iter().find(|n| n["id"] == child.as_str()).unwrap();
        assert_eq!(n["parent"], page.as_str());
        assert_eq!(n["title"], "Reno plan");
    }

    #[test]
    fn refusals() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        // a section nobody is in, a made-up page, a bad kind, a bad property, too much text
        assert!(p.handle(&json!({ "do": "add_page", "section": "elsewhere" })).is_err());
        assert!(p.handle(&json!({ "do": "read", "page": "00000000000000000000000000000000" })).is_err());
        assert!(p.handle(&json!({ "do": "read", "page": "zz" })).is_err());
        for bad in [json!({ "do": "set_type", "block": b, "type": "script" }),
            json!({ "do": "set_prop", "block": b, "key": "__proto__", "value": 1 }),
            json!({ "do": "set_text", "block": b, "text": "x".repeat(MAX_TEXT + 1) }),
            json!({ "do": "set_text", "block": "nope", "text": "x" })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad] })).is_err());
        }
        let many: Vec<Value> = (0..=MAX_EDITS).map(|_| json!({ "do": "set_text", "block": b, "text": "x" })).collect();
        assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": many })).is_err());
    }

    // ---- storage ----

    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    type Shared = Rc<RefCell<BTreeMap<String, Vec<u8>>>>;

    // what the boxes hold, when each object came, and the clock
    #[derive(Clone, Default)]
    struct World {
        files: Shared,
        times: Rc<RefCell<BTreeMap<String, u64>>>,
        clock: Rc<Cell<u64>>,
    }

    // one device over it: its key, the account's chain as it knows it, and its own disk
    struct Mem {
        w: World,
        key: ed25519_dalek::SigningKey,
        links: Vec<Vec<DeviceKey>>,
        fail_puts: bool,
        disk: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    }
    impl Objects for Mem {
        fn list(&self, prefix: &str) -> Vec<String> {
            self.w.files.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
        }
        fn age_secs(&self, path: &str) -> Option<u64> { self.w.times.borrow().get(path).map(|t| self.w.clock.get().saturating_sub(*t)) }
        fn get(&self, path: &str) -> Result<Vec<u8>, String> { self.w.files.borrow().get(path).cloned().ok_or("none".into()) }
        fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
            if self.fail_puts { return Err("the box is not reachable".into()); }
            self.w.files.borrow_mut().insert(path.into(), bytes.to_vec());
            self.w.times.borrow_mut().insert(path.into(), self.w.clock.get());
            Ok(())
        }
        fn delete(&mut self, path: &str) -> Result<(), String> { self.w.files.borrow_mut().remove(path); Ok(()) }
        fn sign(&self, m: &[u8]) -> [u8; 64] { ed25519_dalek::Signer::sign(&self.key, m).to_bytes() }
        fn device(&self) -> DeviceKey { self.key.verifying_key().to_bytes() }
        fn chain(&self) -> Chain { Chain { start: 0, links: self.links.clone() } }
        fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.disk.borrow_mut().insert(name.into(), bytes.to_vec()); Ok(()) }
        fn kept(&self, name: &str) -> Option<Vec<u8>> { self.disk.borrow().get(name).cloned() }
    }

    fn key(n: u8) -> ed25519_dalek::SigningKey { ed25519_dalek::SigningKey::from_bytes(&[n; 32]) }
    fn public(n: u8) -> DeviceKey { key(n).verifying_key().to_bytes() }
    fn mem(w: &World, n: u8, links: Vec<Vec<DeviceKey>>) -> Mem {
        Mem { w: w.clone(), key: key(n), links, fail_puts: false, disk: Default::default() }
    }

    fn two() -> (Mem, Mem, Shared) {
        let w = World::default();
        let links = vec![vec![public(1), public(2)]];
        (mem(&w, 1, links.clone()), mem(&w, 2, links), w.files.clone())
    }

    #[test]
    fn updates_carry_only_this_devices_peer_and_replay_elsewhere() {
        let (mut ma, mb, files) = two();
        let mut p = Pages::new(ma.device());
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "kept" }, { "do": "set_title", "title": "T" }]));
        assert!(p.push(&mut ma).unwrap() >= 2);
        assert_eq!(p.push(&mut ma).unwrap(), 0, "nothing is sent twice");
        for bytes in files.borrow().values() {
            let (_, body) = update::unpack(bytes).unwrap();
            assert_eq!(commonty_pages_engine::inspect(body).unwrap().peers.len(), 1);
        }
        let mut q = Pages::new(mb.device());
        q.pull(&mb).unwrap();
        let r = q.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["title"].as_str(), r["blocks"][0]["text"].as_str()), (Some("T"), Some("kept")));
    }

    #[test]
    fn two_devices_meet_through_objects() {
        let (mut ma, mut mb, files) = two();
        let mut a = Pages::new(ma.device());
        let mut b = Pages::new(mb.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "from a" }, { "do": "set_title", "title": "Shared" }]));
        assert!(a.push(&mut ma).unwrap() >= 2);
        assert_eq!(b.pull(&mb).unwrap(), a.sync.seen.len());
        let r = b.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["title"].as_str(), r["blocks"][0]["text"].as_str()), (Some("Shared"), Some("from a")));
        let bb = r["blocks"][0]["id"].as_str().unwrap().to_string();
        edit(&mut b, &page, json!([{ "do": "set_text", "block": bb, "text": "from a, and b" }]));
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        assert_eq!(a.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "from a, and b");
        assert_eq!(a.push(&mut ma).unwrap(), 0);
        assert!(files.borrow().keys().all(|k| k.starts_with(ROOT)));
    }

    #[test]
    fn a_fresh_start_reads_its_own_objects_and_hands_out_nothing_old() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "kept" }]));
        a.push(&mut ma).unwrap();
        let before = files.borrow().len();
        let mut again = Pages::new(ma.device());
        again.pull(&ma).unwrap();
        assert_eq!(again.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "kept");
        assert_eq!(again.push(&mut ma).unwrap(), 0);
        let b2 = again.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        edit(&mut again, &page, json!([{ "do": "set_text", "block": b2, "text": "kept!" }]));
        assert_eq!(again.push(&mut ma).unwrap(), 1);
        assert_eq!(files.borrow().len(), before + 1);
    }

    #[test]
    fn what_a_stranger_or_a_forger_writes_is_refused() {
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "mine" }]));
        a.push(&mut ma).unwrap();
        let good = files.borrow().clone();
        // a device the account does not list writes an update of its own
        let w = World { files: files.clone(), ..Default::default() };
        let mut stranger = mem(&w, 9, vec![vec![]]);
        let mut s = Pages::new(stranger.device());
        s.pages.insert(unhex(&page).unwrap(), Doc::new(unhex(&page).unwrap(), &stranger.device()).unwrap());
        s.sidebar(PRIVATE).unwrap().add_page(None, 0, &"ab".repeat(16), "evil", "page").unwrap();
        s.touched.push(sidebar_id(PRIVATE));
        s.push(&mut stranger).unwrap();
        // a member's object with a flipped byte in its body, and one under another device's name
        let (path, bytes) = good.iter().next().map(|(k, v)| (k.clone(), v.clone())).unwrap();
        let mut bent = bytes.clone();
        let last = bent.len() - 1;
        bent[last] ^= 1;
        files.borrow_mut().insert(path.replace("/0000000000000001", "/0000000000000009"), bent);
        let other = path.replace(&hex_dev(&ma.device()), &hex_dev(&mb.device()));
        files.borrow_mut().insert(other, bytes);
        let mut r = Pages::new(mb.device());
        r.pull(&mb).unwrap();
        assert!(r.refused() >= 3, "refused {}", r.refused());
        let tree = r.handle(&json!({ "do": "open" })).unwrap();
        assert!(tree["tree"].as_array().unwrap().iter().all(|n| n["title"] != "evil"));
        let n = r.refused();
        r.pull(&mb).unwrap();
        assert_eq!(r.refused(), n);
    }

    // ---- the audit's findings, each a test that failed before its fix ----

    #[test]
    fn a_failed_save_loses_nothing() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": "typed offline" }]));
        ma.fail_puts = true;
        assert!(a.push(&mut ma).is_err());
        assert!(files.borrow().is_empty());
        // the box comes back: the same edits are still waiting, and go out
        ma.fail_puts = false;
        assert!(a.push(&mut ma).unwrap() >= 1, "the edits that failed to save are saved by the next try");
        let mut fresh = Pages::new(ma.device());
        fresh.pull(&ma).unwrap();
        assert_eq!(fresh.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "typed offline");
    }

    #[test]
    fn a_lock_or_a_crash_loses_no_edit() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": "first" }]));
        a.after_edit(&mut ma, 1_000).unwrap();
        ma.fail_puts = true;
        edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": "second, typed offline" }, { "do": "set_title", "title": "Draft" }]));
        a.after_edit(&mut ma, 2_000).unwrap();
        assert!(a.push(&mut ma).is_err());
        // the process dies here: nothing is in memory, nothing reached the boxes; the disk is all there is
        drop(a);
        assert!(files.borrow().is_empty());
        let mut back = Pages::new(ma.device());
        assert!(back.restore(&ma).unwrap());
        let r = back.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["title"].as_str(), r["blocks"][0]["text"].as_str()), (Some("Draft"), Some("second, typed offline")));
        // and when the box is back they go out, once
        ma.fail_puts = false;
        assert!(back.push(&mut ma).unwrap() >= 2);
        let mut other = Pages::new(public(2));
        let mb = mem(&ma.w, 2, vec![vec![public(1), public(2)]]);
        other.pull(&mb).unwrap();
        assert_eq!(other.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "second, typed offline");
        assert_eq!(back.push(&mut ma).unwrap(), 0);
    }

    #[test]
    fn a_removed_devices_pages_stay_readable() {
        let w = World::default();
        let all = vec![public(1), public(2), public(3)];
        let mut ma = mem(&w, 1, vec![all.clone()]);
        let mut mc = mem(&w, 3, vec![all.clone()]);
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "the old laptop wrote this" }, { "do": "set_title", "title": "From A" }]));
        a.push(&mut ma).unwrap();
        let mut c = Pages::new(mc.device());
        c.pull(&mc).unwrap();
        // the old laptop is removed from the account
        let without_a: Vec<DeviceKey> = all[1..].to_vec();
        mc.links.push(without_a.clone());
        c.pull(&mc).unwrap();
        c.push(&mut mc).unwrap();
        // a device that starts after the removal still reads the page
        let mb = mem(&w, 2, vec![all.clone(), without_a]);
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        let r = b.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["title"].as_str(), r["blocks"][0]["text"].as_str()), (Some("From A"), Some("the old laptop wrote this")));
        // and what the old laptop writes after its removal counts for nothing
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "written after removal" }]));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        c.pull(&mc).unwrap();
        for p in [&mut b, &mut c] {
            assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "the old laptop wrote this");
        }
        assert!(b.refused() >= 1);
        // a device that restarts keeps it too
        let mut again = Pages::new(mc.device());
        again.pull(&mc).unwrap();
        assert_eq!(again.handle(&json!({ "do": "read", "page": page })).unwrap()["title"], "From A");
    }

    #[test]
    fn many_small_edits_are_few_objects() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        // typing for five minutes: an edit every 100 ms, the window's call each time, a flush when one is due
        let mut now = 0u64;
        for i in 0..3000 {
            now += 100;
            edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": format!("typing {i}") }]));
            a.after_edit(&mut ma, now).unwrap();
            a.flush_if_due(&mut ma, now, false).unwrap();
        }
        a.flush_if_due(&mut ma, now, true).unwrap();
        let n = files.borrow().len();
        // ten seconds apart while typing: about thirty flushes of the page and of the sidebar's single edit
        assert!(n <= 40, "{n} objects for 3000 edits");
        let mut fresh = Pages::new(ma.device());
        fresh.pull(&ma).unwrap();
        assert_eq!(fresh.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "typing 2999");
    }

    #[test]
    fn a_document_that_grows_is_compacted_and_what_a_snapshot_covers_goes_after_thirty_days() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        for i in 0..260 {
            edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": format!("version {i}") }]));
            a.push(&mut ma).unwrap();
        }
        let snaps = |f: &Shared| f.borrow().keys().filter(|k| k.contains("/s/")).count();
        let updates = |f: &Shared| f.borrow().keys().filter(|k| k.contains("/u/")).count();
        assert!(snaps(&files) >= 1, "past 200 objects a document is snapshotted");
        let before = updates(&files);
        // thirty days later the update objects the snapshot covers are deleted
        ma.w.clock.set(31 * 24 * 3600);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": "last" }]));
        a.push(&mut ma).unwrap();
        assert!(updates(&files) < before / 2, "{} of {before} update objects left", updates(&files));
        // a device that starts now reads the snapshot and what came after
        let mut fresh = Pages::new(ma.device());
        fresh.pull(&ma).unwrap();
        assert_eq!(fresh.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "last");
    }

    #[test]
    fn what_is_kept_comes_back_whole() {
        let (mut ma, _, _) = two();
        let mut p = Pages::new(ma.device());
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "saved" }, { "do": "set_icon", "icon": "🏠" }]));
        p.push(&mut ma).unwrap();
        p.prefs.resume = Some(false);
        p.save(&mut ma, true).unwrap();
        let mut q = Pages::new(ma.device());
        assert!(q.restore(&ma).unwrap());
        let r = q.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["text"].as_str(), r["icon"].as_str()), (Some("saved"), Some("🏠")));
        assert_eq!(q.prefs.resume, Some(false));
        // restored and nothing to send: nothing goes out
        assert_eq!(q.push(&mut ma).unwrap(), 0);
        assert!(!Pages::new(ma.device()).restore(&mem(&ma.w, 5, vec![])).unwrap(), "a device with nothing kept restores nothing");
    }

    fn hex_dev(d: &DeviceKey) -> String { d.iter().map(|b| format!("{b:02x}")).collect() }

    #[test]
    fn paths_that_are_not_ours_are_ignored() {
        for bad in ["", ".commonty/pages/", ".commonty/pages/x/u/y/1", ".commonty/pages/../etc/passwd", ".commonty/other/00",
            &format!(".commonty/pages/{}/x/{}/0000000000000001", "00".repeat(16), "00".repeat(32))] {
            assert!(parse_path(bad).is_none(), "{bad}");
        }
        let (d, v) = ([3u8; 16], [4u8; 32]);
        assert_eq!(parse_path(&object_path(&d, &v, 12)), Some((d, Put::Update, v, 12)));
        assert_eq!(parse_path(&snapshot_path(&d, &v, 3)), Some((d, Put::Snapshot, v, 3)));
    }

    #[test]
    fn the_chain_says_who_was_listed_when() {
        let c = Chain { start: 0, links: vec![vec![public(1), public(2)], vec![public(2)], vec![public(2), public(3)]] };
        assert_eq!(c.position(), 3);
        assert!(c.listed_at(&public(1), 0) && !c.listed_at(&public(1), 1) && !c.listed_at(&public(3), 1) && c.listed_at(&public(3), 2));
        assert_eq!(c.revoked_at(&public(1)), Some(1));
        assert_eq!((c.revoked_at(&public(2)), c.revoked_at(&public(3)), c.revoked_at(&public(9))), (None, None, None));
        // a chain that starts at a checkpoint: positions before it are the checkpoint's
        let d = Chain { start: 10, links: vec![vec![public(2)]] };
        assert!(d.listed_at(&public(2), 3) && d.position() == 11);
    }

    #[test]
    fn a_page_exports_and_an_import_makes_one() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Reno: plan/1" }, { "do": "set_text", "block": b, "text": "hello" }]));
        let e = p.handle(&json!({ "do": "export", "page": page, "format": "markdown" })).unwrap();
        assert_eq!(e["name"], "Reno_ plan_1.md");
        assert!(e["text"].as_str().unwrap().starts_with("# Reno: plan/1\n\nhello"));
        assert!(p.handle(&json!({ "do": "export", "page": page, "format": "pdf" })).is_err());
        let made = p.handle(&json!({ "do": "import", "section": "private", "markdown": e["text"] })).unwrap();
        let r = p.handle(&json!({ "do": "read", "page": made["id"] })).unwrap();
        assert_eq!(r["title"], "Reno: plan/1");
        assert_eq!(r["blocks"][0]["text"], "hello");
        assert_eq!(r["blocks"].as_array().unwrap().len(), 1);
        assert!(p.handle(&json!({ "do": "import", "section": "private", "markdown": "x".repeat(30_000) })).is_err());
    }

    #[test]
    fn pages_move_and_go() {
        let mut p = pages();
        let (a, _) = first(&mut p);
        let (b, _) = first(&mut p);
        let child = p.handle(&json!({ "do": "add_page", "section": "private", "parent": a })).unwrap()["id"].as_str().unwrap().to_string();
        let parent_of = |p: &mut Pages, id: &str| p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().iter()
            .find(|n| n["id"] == id).map(|n| n["parent"].clone());
        p.handle(&json!({ "do": "move_page", "page": child, "parent": b })).unwrap();
        assert_eq!(parent_of(&mut p, &child), Some(json!(b)));
        p.handle(&json!({ "do": "move_page", "page": child })).unwrap();
        assert_eq!(parent_of(&mut p, &child), Some(Value::Null));
        // never into itself or what is under it, never into a page that is not there
        p.handle(&json!({ "do": "move_page", "page": child, "parent": a })).unwrap();
        assert!(p.handle(&json!({ "do": "move_page", "page": a, "parent": a })).is_err());
        assert!(p.handle(&json!({ "do": "move_page", "page": a, "parent": child })).is_err());
        assert!(p.handle(&json!({ "do": "move_page", "page": a, "parent": "0".repeat(32) })).is_err());
        // deleting a page takes what is under it out of the tree
        p.handle(&json!({ "do": "delete_page", "page": a })).unwrap();
        let ids: Vec<String> = p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, vec![b]);
        assert!(p.handle(&json!({ "do": "read", "page": child })).is_err());
    }

    #[test]
    fn search_finds_titles_then_text() {
        let mut p = pages();
        let (a, ab) = first(&mut p);
        let (b, bb) = first(&mut p);
        edit(&mut p, &a, json!([{ "do": "set_title", "title": "Kitchen reno" }, { "do": "set_text", "block": ab, "text": "tiles and Paint" }]));
        edit(&mut p, &b, json!([{ "do": "set_title", "title": "Groceries" }, { "do": "set_text", "block": bb, "text": "buy paint for the kitchen" }]));
        let hit = |p: &mut Pages, q: &str| -> Vec<String> {
            p.handle(&json!({ "do": "search", "query": q })).unwrap()["hits"].as_array().unwrap().iter().map(|h| h["title"].as_str().unwrap().to_string()).collect()
        };
        // both hold "kitchen", the page with it in the title first
        assert_eq!(hit(&mut p, "KITCHEN"), vec!["Kitchen reno", "Groceries"]);
        assert_eq!(hit(&mut p, "paint kitchen"), vec!["Kitchen reno", "Groceries"]);
        assert_eq!(hit(&mut p, "paint tiles"), vec!["Kitchen reno"]);
        assert!(hit(&mut p, "absent").is_empty() && hit(&mut p, "   ").is_empty());
        assert!(p.handle(&json!({ "do": "search", "query": "x".repeat(201) })).is_err());
        let h = p.handle(&json!({ "do": "search", "query": "paint" })).unwrap();
        assert!(h["hits"][0]["snippet"].as_str().unwrap().to_lowercase().contains("paint"));
    }

    #[test]
    fn a_page_is_copied_beside_itself() {
        let mut p = pages();
        let (a, ab) = first(&mut p);
        let child = p.handle(&json!({ "do": "add_page", "section": "private", "parent": a })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &a, json!([{ "do": "set_title", "title": "Trip" }, { "do": "set_text", "block": ab, "text": "pack" },
            { "do": "add_block", "after": ab, "new": "n1", "type": "todo" }, { "do": "set_text", "block": "n1", "text": "passport" }, { "do": "set_prop", "block": "n1", "key": "checked", "value": true }]));
        let c = p.handle(&json!({ "do": "duplicate", "page": a })).unwrap()["id"].as_str().unwrap().to_string();
        let r = p.handle(&json!({ "do": "read", "page": c })).unwrap();
        assert_eq!(r["title"], "Trip (copy)");
        assert_eq!(r["blocks"].as_array().unwrap().len(), 2);
        assert_eq!((r["blocks"][1]["type"].as_str(), r["blocks"][1]["text"].as_str(), r["blocks"][1]["checked"].as_bool()), (Some("todo"), Some("passport"), Some(true)));
        // beside it, and the original is as it was; its sub-pages are not copied
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let tree = o["tree"].as_array().unwrap();
        assert!(tree.iter().find(|n| n["id"] == c.as_str()).unwrap()["parent"].is_null());
        assert!(tree.iter().filter(|n| n["parent"] == c.as_str()).count() == 0);
        assert!(tree.iter().any(|n| n["id"] == child.as_str()));
        assert_eq!(p.handle(&json!({ "do": "read", "page": a })).unwrap()["title"], "Trip");
    }

    #[test]
    fn a_page_has_an_icon() {
        let mut p = pages();
        let (a, _) = first(&mut p);
        edit(&mut p, &a, json!([{ "do": "set_icon", "icon": "🏠" }]));
        assert_eq!(p.handle(&json!({ "do": "read", "page": a })).unwrap()["icon"], "🏠");
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["tree"][0]["icon"], "🏠");
        for bad in ["<img>", "123456789", "a\nb"] {
            assert!(p.handle(&json!({ "do": "edit", "page": a, "edits": [{ "do": "set_icon", "icon": bad }] })).is_err(), "{bad}");
        }
        edit(&mut p, &a, json!([{ "do": "set_icon", "icon": "" }]));
        assert_eq!(p.handle(&json!({ "do": "read", "page": a })).unwrap()["icon"], "");
    }

    #[test]
    fn snippets_stay_inside_the_text() {
        let long = format!("{}needle{}", "é".repeat(100), "ü".repeat(100));
        let s = snippet(&long, "needle");
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("needle"));
        assert_eq!(snippet("short needle", "needle"), "short needle");
    }

    #[test]
    fn hex_round_trips_and_refuses_junk() {
        let id = [0xab; 16];
        assert_eq!(unhex(&hex(&id)), Some(id));
        for bad in ["", "ab", "é".repeat(16).as_str(), &"g".repeat(32), &"a".repeat(33)] { assert_eq!(unhex(bad), None); }
    }
}
