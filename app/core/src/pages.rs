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
            None if self.comments_of(id).is_some() => DocKind::Comments,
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

    /// The pages in the trash, and every page under one: out of the list, the search and the links
    fn hidden(&self) -> std::collections::HashSet<String> {
        fn walk(nodes: &[PageNode], under: bool, out: &mut std::collections::HashSet<String>) {
            for n in nodes {
                let gone = under || !n.trashed.is_empty();
                if gone { out.insert(n.page.clone()); }
                walk(&n.children, gone, out);
            }
        }
        let mut out = std::collections::HashSet::new();
        for d in self.sidebars.values() { walk(&d.pages(), false, &mut out); }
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
            // a counter only: no document is read, nothing is hashed, no box is asked
            Some("remote") => Ok(json!({ "n": self.remote() })),
            Some("read") => self.read(action["page"].as_str().ok_or("no page")?, action["since"].as_str()),
            Some("add_page") => self.add_page(action),
            Some("edit") => self.edit(action),
            Some("export") => self.export(action),
            Some("import") => self.import(action),
            Some("history") => self.history(action),
            Some("history_view") => self.history_view(action, false),
            Some("history_restore") => self.history_view(action, true),
            Some("import_folder") => self.import_folder(action),
            Some("import_enex") => self.import_enex(action),
            Some("duplicate") => self.duplicate(action),
            Some("comment_add" | "comment_reply" | "comment_resolve") => self.comment(action),
            Some("comment_list") => self.comment_list(action),
            Some("db_read") => self.db_read(action),
            Some("db_edit") => self.db_edit(action),
            Some("search") => self.search(action["query"].as_str().ok_or("no query")?),
            Some("move_page") => self.move_page(action),
            Some("delete_page") => self.delete_page(action["page"].as_str().ok_or("no page")?),
            Some("restore_page") => self.restore_page(action["page"].as_str().ok_or("no page")?),
            Some("purge_page") => self.purge_page(action["page"].as_str().ok_or("no page")?),
            Some("empty_trash") => {
                let tops: Vec<String> = self.open()["trash"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_str().map(str::to_string)).collect();
                for t in tops { self.purge_page(&t)?; }
                Ok(json!({ "ok": true }))
            }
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
        let hidden = self.hidden();
        let tree: Vec<Value> = self.all_nodes().into_iter().filter(|(_, n, _)| !hidden.contains(&n.page))
            .map(|(section, n, parent)| json!({ "id": n.page, "title": n.title, "icon": n.icon, "kind": n.kind, "parent": parent, "section": section }))
            .collect();
        // what was deleted and can come back: the pages put in the trash (each with what is under it)
        let trash: Vec<Value> = self.all_nodes().into_iter().filter(|(_, n, _)| !n.trashed.is_empty() && hidden.contains(&n.page))
            .filter(|(_, _, parent)| parent.as_ref().is_none_or(|p| !hidden.contains(p)))
            .map(|(section, n, _)| json!({ "id": n.page, "title": n.title, "icon": n.icon, "kind": n.kind, "section": section }))
            .collect();
        let last = if self.prefs.resume.unwrap_or(true) { self.last.clone().filter(|l| tree.iter().any(|n| n["id"] == *l)) } else { None };
        json!({ "tree": tree, "last": last, "said": self.sync.said.take(),
            "spaces": self.spaces.iter().map(|(id, title)| json!({ "id": id, "title": title })).collect::<Vec<_>>(),
            "problems": self.problems(),
            "prefs": { "resume": self.prefs.resume.unwrap_or(true), "shortcuts": self.prefs.shortcuts.unwrap_or(true) } })
    }

    fn read(&mut self, page: &str, since: Option<&str>) -> Result<Value, String> {
        let (_, node) = self.find(page).filter(|_| !self.hidden().contains(page)).ok_or("no such page")?;
        let id = unhex(page).ok_or("not a page")?;
        let blocks: Vec<Value> = self.page_doc(page)?.blocks().iter().map(block_json).collect();
        // the window's own ids stay what it knows them by
        let back: HashMap<&String, &String> = self.alias.iter().filter(|((p, _), _)| *p == id).map(|((_, k), v)| (v, k)).collect();
        let mut blocks = blocks.into_iter().map(|mut b| {
            if let Some(k) = back.get(&b["id"].as_str().unwrap_or_default().to_string()) { b["id"] = json!(k); }
            b
        }).collect::<Vec<_>>();
        // a link to a page says that page's title (as text, so an export reads it too), or that it is gone
        let hidden = self.hidden();
        for b in blocks.iter_mut().filter(|b| b["type"] == "pagelink") {
            let title = b["page"].as_str().filter(|p| !hidden.contains(*p)).and_then(|p| self.find(p)).map(|(_, n)| n.title.clone());
            b["gone"] = json!(title.is_none());
            b["text"] = json!(title.unwrap_or_default());
        }
        self.last = Some(page.to_string());
        // what the page holds now, as one short word: a window that has it asks "since" this and is told
        // "same" when nothing of the page changed (another device's typing, once synced, changes it)
        let rev = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&node.title, &node.icon).hash(&mut h);
            serde_json::to_string(&blocks).unwrap_or_default().hash(&mut h);
            format!("{:016x}", h.finish())
        };
        if since.is_some_and(|s| s == rev) { return Ok(json!({ "same": true, "rev": rev })); }
        Ok(json!({ "title": node.title, "icon": node.icon, "blocks": blocks, "rev": rev, "remote": self.remote() }))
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
        let kind = match a["kind"].as_str() { Some("database") => "database", _ => "page" };
        let sb = self.sidebar(&section)?;
        sb.add_page(parent_node.as_deref(), usize::MAX, &page, "", kind).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        // a new page opens with one empty block to type in; a database with a Name column
        let d = self.page_doc(&page)?;
        if kind == "database" {
            d.set_schema("name", &json!({ "name": "Name", "type": "text" })).map_err(err)?;
        } else {
            d.add_block(None, 0, "text").map_err(err)?;
        }
        self.touched.push(id);
        Ok(json!({ "id": page }))
    }

    fn export(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let read = self.read(page, None)?;
        let title = read["title"].as_str().unwrap_or_default().to_string();
        let blocks = read["blocks"].as_array().cloned().unwrap_or_default();
        // a PDF is bytes: it goes as base64, the name saying so
        if a["format"].as_str() == Some("pdf") {
            use base64::Engine;
            let pdf = crate::pages_pdf::export_pdf(&title, &blocks);
            let stem = file_stem(&title);
            return Ok(json!({ "name": format!("{stem}.pdf"), "base64": base64::engine::general_purpose::STANDARD.encode(pdf) }));
        }
        let (ext, text) = match a["format"].as_str() {
            Some("html") => ("html", crate::pages_md::export_html(&title, &blocks)),
            Some("markdown") | None => ("md", crate::pages_md::export_markdown(&title, &blocks)),
            Some(_) => return Err("export as markdown or html".into()),
        };
        // a file name made of letters, digits, dashes and spaces only
        Ok(json!({ "name": format!("{}.{ext}", file_stem(&title)), "text": text }))
    }

    /// A folder of Markdown files (Obsidian, Logseq, an unzipped Notion
    /// export) made into pages: a folder is a page that holds its files'
    /// pages, a file a page named by its heading or its file name
    fn import_folder(&mut self, a: &Value) -> Result<Value, String> {
        let files = a["files"].as_array().ok_or("no files")?;
        if files.len() > MAX_IMPORT_FILES { return Err("that folder has too many files".into()); }
        let mut total = 0usize;
        let mut docs: Vec<(Vec<String>, String)> = vec![];
        for f in files {
            let path = f["path"].as_str().ok_or("a file has a path")?;
            let text = f["text"].as_str().ok_or("a file has text")?;
            total += text.len();
            if total > MAX_IMPORT_BYTES { return Err("that folder is too large".into()); }
            let lower = path.to_lowercase();
            if !(lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".html") || lower.ends_with(".htm")) { continue; }
            let parts: Vec<String> = path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != "." && *p != "..").map(str::to_string).collect();
            if parts.is_empty() || parts.iter().any(|p| p.starts_with('.')) { continue; }
            docs.push((parts, text.to_string()));
        }
        if docs.is_empty() { return Err("no Markdown files in that folder".into()); }
        // a folder's own name is dropped when every file is under it (a picked folder)
        let root = docs[0].0[0].clone();
        if docs.iter().all(|(p, _)| p.len() > 1 && p[0] == root) { for (p, _) in docs.iter_mut() { p.remove(0); } }
        docs.sort();
        let section = a["section"].as_str().unwrap_or(PRIVATE).to_string();
        let mut folders: HashMap<Vec<String>, String> = HashMap::new();
        let mut first = None;
        for (parts, text) in &docs {
            let mut parent: Option<String> = a["parent"].as_str().map(str::to_string);
            for i in 0..parts.len() - 1 {
                // folders are told apart by their cleaned names, so "Projects <id>" and "Projects" are one
                let key: Vec<String> = parts[..=i].iter().map(|x| clean_name(x)).collect();
                let id = match folders.get(&key) {
                    Some(id) => id.clone(),
                    None => {
                        let id = self.add_page(&json!({ "section": section, "parent": parent }))?["id"].as_str().ok_or("no page")?.to_string();
                        self.set_title_of(&id, &clean_name(&parts[i]))?;
                        folders.insert(key, id.clone());
                        id
                    }
                };
                parent = Some(id);
            }
            let name = parts.last().unwrap();
            let stem = clean_name(name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s));
            let is_html = { let l = name.to_lowercase(); l.ends_with(".html") || l.ends_with(".htm") };
            let (title, blocks) = if is_html { crate::pages_md::import_html(text) } else { crate::pages_md::import_markdown(text)? };
            let id = self.add_page(&json!({ "section": section, "parent": parent }))?["id"].as_str().ok_or("no page")?.to_string();
            self.set_title_of(&id, if title.is_empty() { &stem } else { &title })?;
            self.fill(&id, &blocks)?;
            first.get_or_insert(id);
        }
        Ok(json!({ "id": first, "pages": docs.len() }))
    }

    /// An Evernote export: a page of its own holding a page for each note
    fn import_enex(&mut self, a: &Value) -> Result<Value, String> {
        let xml = a["xml"].as_str().ok_or("no export")?;
        if xml.len() > MAX_IMPORT_BYTES { return Err("that export is too large".into()); }
        let notes = crate::pages_md::import_enex(xml)?;
        let section = a["section"].as_str().unwrap_or(PRIVATE).to_string();
        let top = self.add_page(&json!({ "section": section, "parent": a["parent"] }))?["id"].as_str().ok_or("no page")?.to_string();
        self.set_title_of(&top, "Evernote import")?;
        for (title, blocks) in &notes {
            let id = self.add_page(&json!({ "section": section, "parent": top }))?["id"].as_str().ok_or("no page")?.to_string();
            self.set_title_of(&id, title)?;
            self.fill(&id, blocks)?;
        }
        Ok(json!({ "id": top, "pages": notes.len() }))
    }

    fn set_title_of(&mut self, page: &str, title: &str) -> Result<(), String> {
        let (section, node) = self.find(page).ok_or("no such page")?;
        let sb = self.sidebar(&section)?;
        sb.set_page(&node.id, "title", title).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(())
    }

    fn fill(&mut self, page: &str, blocks: &[Value]) -> Result<(), String> {
        let id = unhex(page).ok_or("not a page")?;
        let d = self.page_doc(page)?;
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
        self.touched.push(id);
        Ok(())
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

    /// A page's past: where it can be looked at, newest first, edits made
    /// within five minutes of each other by one device counted as one
    fn history(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let all = self.page_doc(&page)?.history().map_err(err)?;
        let mut out: Vec<Value> = vec![];
        let mut last: Option<(u64, i64)> = None;
        for v in all.iter() {
            let same = last.is_some_and(|(peer, at)| peer == v.peer && (at - v.at).abs() <= 300);
            if same {
                if let Some(g) = out.last_mut() { g["count"] = json!(g["count"].as_u64().unwrap_or(1) + 1); }
            } else {
                out.push(json!({ "peer": v.peer, "counter": v.counter, "at": v.at, "count": 1 }));
            }
            last = Some((v.peer, v.at));
        }
        Ok(json!({ "versions": out.into_iter().take(200).collect::<Vec<_>>() }))
    }

    /// A page as it was at a place in its history; with `restore`, the page
    /// made like that again (as new edits, so what was undone stays in history)
    fn history_view(&mut self, a: &Value, restore: bool) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let v = commonty_pages_engine::Version {
            peer: a["peer"].as_u64().ok_or("no peer")?,
            counter: a["counter"].as_i64().and_then(|c| i32::try_from(c).ok()).ok_or("no place")?,
            at: 0,
        };
        let d = self.page_doc(&page)?;
        if !d.history().map_err(err)?.iter().any(|h| h.peer == v.peer && h.counter == v.counter) { return Err("not a place in this page's history".into()); }
        let old: Vec<Value> = d.blocks_at(&v).map_err(err)?.iter().map(block_json).collect();
        if !restore { return Ok(json!({ "blocks": old })); }
        let now: Vec<String> = d.blocks().iter().map(|b| b.id.clone()).collect();
        for b in now { d.delete_block(&b).map_err(err)?; }
        for b in &old {
            let kind = b["type"].as_str().filter(|k| KINDS.contains(k)).unwrap_or("text");
            let bid = d.add_block(None, usize::MAX, kind).map_err(err)?;
            d.splice(&bid, 0, 0, b["text"].as_str().unwrap_or_default()).map_err(err)?;
            if let Some(c) = b["checked"].as_bool() { d.set_block_prop(&bid, "checked", &json!(c)).map_err(err)?; }
            for k in ["name", "namespace", "photo", "page"] { if let Some(x) = b[k].as_str() { d.set_block_prop(&bid, k, &json!(x)).map_err(err)?; } }
        }
        self.touched.push(unhex(&page).ok_or("not a page")?);
        // the window's block ids no longer mean anything here
        self.alias.retain(|(p, _), _| *p != unhex(&page).unwrap_or_default());
        Ok(json!({ "ok": true }))
    }

    /// A copy of a page beside it (a template is a page that is copied)
    fn duplicate(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let read = self.read(page, None)?;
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
        let hidden = self.hidden();
        for (section, n, _) in self.all_nodes() {
            if hidden.contains(&n.page) { continue; }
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

    /// A page into the trash, with what is under it: out of the list, the search and the links, kept, and back
    /// with `restore_page` until it is deleted for good
    fn delete_page(&mut self, page: &str) -> Result<Value, String> {
        let (section, node) = self.find(page).filter(|_| !self.hidden().contains(page)).ok_or("no such page")?;
        let sb = self.sidebar(&section)?;
        sb.set_page(&node.id, "trashed", "1").map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    /// A page out of the trash, where it was
    fn restore_page(&mut self, page: &str) -> Result<Value, String> {
        let (section, node) = self.find(page).filter(|(_, n)| !n.trashed.is_empty()).ok_or("not in the trash")?;
        let sb = self.sidebar(&section)?;
        sb.set_page(&node.id, "trashed", "").map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    /// A page in the trash deleted for good, with what is under it
    fn purge_page(&mut self, page: &str) -> Result<Value, String> {
        let (section, node) = self.find(page).filter(|(_, n)| !n.trashed.is_empty()).ok_or("not in the trash")?;
        let sb = self.sidebar(&section)?;
        sb.delete_page(&node.id).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(json!({ "ok": true }))
    }

    fn edit(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        if self.hidden().contains(&page) { return Err("no such page".into()); }
        let edits = a["edits"].as_array().ok_or("no edits")?;
        if edits.len() > MAX_EDITS { return Err("too many edits".into()); }
        let id = unhex(&page).ok_or("not a page")?;
        // what was applied before an edit that is refused stays applied: it is kept like the rest
        let mut done = Ok(());
        for e in edits {
            done = self.one(&page, id, e);
            if done.is_err() { break; }
        }
        self.touched.push(id);
        done?;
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
                // the block's own text: not every block of the page made for each key
                let old = d.text_of(&b).map_err(|_| "no such block".to_string())?;
                let (at, del, ins) = diff(&old, t);
                d.splice(&b, at, del, &ins).map_err(err)?;
            }
            Some("mark") => {
                let key = s("key")?;
                if !MARKS.contains(&key) { return Err("not a mark".into()); }
                let (start, end) = (e["start"].as_u64().ok_or("no start")? as usize, e["end"].as_u64().ok_or("no end")? as usize);
                if start > end { return Err("a range runs forward".into()); }
                let b = self.real(id, s("block")?);
                let on = e["on"].as_bool().unwrap_or(true);
                self.page_doc(page)?.mark(&b, start, end, key, &json!(on)).map_err(err)?;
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
                if !["checked", "language", "name", "namespace", "photo"].contains(&key) { return Err("unknown property".into()); }
                // one value goes in one object
                if e["value"].to_string().len() > MAX_TEXT { return Err("too long".into()); }
                // a file's name and where it is: short text, nothing else
                if matches!(key, "name" | "namespace" | "photo") && e["value"].as_str().is_none_or(|v| v.len() > 1_000) && !e["value"].is_null() {
                    return Err("a name is text".into());
                }
                self.page_doc(page)?.set_block_prop(&b, key, &e["value"]).map_err(err)?;
            }
            Some("add_block") => {
                let after = e["after"].as_str().map(|x| self.real(id, x));
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let d = self.page_doc(page)?;
                let at = after.and_then(|a| d.position_of(&a)).map_or(0, |i| i + 1);
                let new = d.add_block(None, at, kind).map_err(err)?;
                self.alias.insert((id, s("new")?.to_string()), new);
            }
            Some("split") => {
                let b = self.real(id, s("block")?);
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let at = e["at"].as_u64().ok_or("no at")? as usize;
                let d = self.page_doc(page)?;
                let i = d.position_of(&b).ok_or("no such block")?;
                let text = d.text_of(&b).map_err(err)?;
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
                let text = d.text_of(&b).map_err(|_| "no such block".to_string())?;
                let end = d.text_of(&into).map(|t| utf16(&t)).map_err(|_| "no such block".to_string())?;
                d.splice(&into, end, 0, &text).map_err(err)?;
                d.delete_block(&b).map_err(err)?;
            }
            Some("move_block") => {
                // the block goes right after `after` (the top when there is none): where the person put it
                let b = self.real(id, s("block")?);
                let after = e["after"].as_str().map(|x| self.real(id, x));
                let d = self.page_doc(page)?;
                let cur = d.position_of(&b).ok_or("no such block")?;
                let to = match after {
                    None => 0,
                    Some(a) => {
                        if a == b { return Ok(()); }
                        let ap = d.position_of(&a).ok_or("no such block")?;
                        // counted without the block itself: moving down passes one place less
                        if cur < ap { ap } else { ap + 1 }
                    }
                };
                d.move_block(&b, None, to).map_err(err)?;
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

// a file name made of letters, digits, dashes and spaces only
fn file_stem(title: &str) -> String {
    let stem: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).take(60).collect();
    if stem.trim().is_empty() { "Untitled".to_string() } else { stem.trim().to_string() }
}

pub const MAX_IMPORT_FILES: usize = 2_000;
pub const MAX_IMPORT_BYTES: usize = 20_000_000;

/// A file or folder name as a page title: Notion's trailing 32-digit id gone
pub fn clean_name(name: &str) -> String {
    let n = name.trim();
    if let Some((head, tail)) = n.rsplit_once(' ') {
        if tail.len() == 32 && tail.bytes().all(|b| b.is_ascii_hexdigit()) { return head.trim().to_string(); }
    }
    n.to_string()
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

#[path = "pages_db.rs"]
mod db;
#[path = "pages_comments.rs"]
mod comments;
#[path = "pages_sync.rs"]
mod sync_;
pub use sync_::{Chain, Objects};
pub(crate) use sync_::{JOURNAL, STATE};
use sync_::Syncing;

/// The block kinds the window draws
pub const KINDS: &[&str] = &["text", "h1", "h2", "h3", "bullet", "number", "todo", "quote", "code", "divider", "file", "photo", "pagelink", "toc", "callout"];

fn plain(b: &Block) -> String {
    b.text.iter().map(|s| s.text.as_str()).collect()
}

/// The marks the editor offers; the engine knows more (links, mentions) for later
pub const MARKS: &[&str] = &["bold", "italic", "underline", "strike", "code"];

fn block_json(b: &Block) -> Value {
    let mut v = json!({ "id": b.id, "type": b.kind, "text": plain(b) });
    // the runs of text with the offered marks on them, when there are any
    let spans: Vec<Value> = b.text.iter().map(|sp| json!({
        "text": sp.text,
        "marks": sp.marks.keys().filter(|k| MARKS.contains(&k.as_str())).collect::<Vec<_>>(),
    })).collect();
    if spans.iter().any(|s| !s["marks"].as_array().unwrap().is_empty()) { v["spans"] = json!(spans); }
    if let Some(c) = b.props.get("checked") { v["checked"] = c.clone(); }
    for k in ["name", "namespace", "photo", "page"] {
        if let Some(c) = b.props.get(k) { v[k] = c.clone(); }
    }
    v
}

#[cfg(test)]
pub(crate) mod tests {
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
    pub(crate) struct World {
        files: Shared,
        times: Rc<RefCell<BTreeMap<String, u64>>>,
        clock: Rc<Cell<u64>>,
    }

    // one device over it: its key, the account's chain as it knows it, and its own disk
    pub(crate) struct Mem {
        w: World,
        key: ed25519_dalek::SigningKey,
        links: Vec<Vec<DeviceKey>>,
        fail_puts: bool,
        disk: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        // the disk as the last put found it
        at_put: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    }
    impl Objects for Mem {
        fn list(&self, prefix: &str) -> Vec<String> {
            self.w.files.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
        }
        fn age_secs(&self, path: &str) -> Option<u64> { self.w.times.borrow().get(path).map(|t| self.w.clock.get().saturating_sub(*t)) }
        fn get(&self, path: &str) -> Result<Vec<u8>, String> { self.w.files.borrow().get(path).cloned().ok_or("none".into()) }
        fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
            if self.fail_puts { return Err("the box is not reachable".into()); }
            *self.at_put.borrow_mut() = self.disk.borrow().clone();
            self.w.files.borrow_mut().insert(path.into(), bytes.to_vec());
            self.w.times.borrow_mut().insert(path.into(), self.w.clock.get());
            Ok(())
        }
        fn delete(&mut self, path: &str) -> Result<(), String> { self.w.files.borrow_mut().remove(path); Ok(()) }
        fn sign(&self, m: &[u8]) -> [u8; 64] { ed25519_dalek::Signer::sign(&self.key, m).to_bytes() }
        fn device(&self) -> DeviceKey { self.key.verifying_key().to_bytes() }
        fn chain(&self) -> Chain { Chain { start: 0, links: self.links.clone() } }
        fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.disk.borrow_mut().insert(name.into(), bytes.to_vec()); Ok(()) }
        fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> { Ok(self.disk.borrow().get(name).cloned()) }
    }

    fn key(n: u8) -> ed25519_dalek::SigningKey { ed25519_dalek::SigningKey::from_bytes(&[n; 32]) }
    pub(crate) fn public(n: u8) -> DeviceKey { key(n).verifying_key().to_bytes() }
    pub(crate) fn mem(w: &World, n: u8, links: Vec<Vec<DeviceKey>>) -> Mem {
        Mem { w: w.clone(), key: key(n), links, fail_puts: false, disk: Default::default(), at_put: Default::default() }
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

    // two people on one page at once: each types in the same block, in different places, while the other's
    // changes arrive; both end with both, and a window asking "since" what it has is told when that is not so
    #[test]
    fn two_people_typing_in_one_block_at_once_both_keep_what_they_typed() {
        let (mut ma, mut mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "Book the train" }]));
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        let read = |p: &mut Pages, since: Option<&str>| {
            let mut act = json!({ "do": "read", "page": page });
            if let Some(s) = since { act["since"] = json!(s); }
            p.handle(&act).unwrap()
        };
        let (ra, rb) = (read(&mut a, None), read(&mut b, None));
        let blk_b = rb["blocks"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(ra["rev"], rb["rev"]);
        // nothing changed: "same", and no page sent again
        assert_eq!(read(&mut a, ra["rev"].as_str())["same"], true);
        // both type at once, before either has the other's: A at the front, B at the end
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "Please book the train" }]));
        edit(&mut b, &page, json!([{ "do": "set_text", "block": blk_b, "text": "Book the train early" }]));
        a.push(&mut ma).unwrap();
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        b.pull(&mb).unwrap();
        let (na, nb) = (read(&mut a, ra["rev"].as_str()), read(&mut b, rb["rev"].as_str()));
        assert!(na.get("same").is_none() && nb.get("same").is_none(), "what the other typed changes the page");
        assert_eq!(na["blocks"][0]["text"], "Please book the train early");
        assert_eq!(nb["blocks"][0]["text"], "Please book the train early");
        assert_eq!(na["rev"], nb["rev"]);
        // and the same afterwards
        assert_eq!(read(&mut a, na["rev"].as_str())["same"], true);
    }

    #[test]
    fn the_window_asks_a_counter_whether_another_device_wrote() {
        let (mut ma, mut mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "x" }]));
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        let n0 = b.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap();
        // typing here is not another device
        b.pull(&mb).unwrap();
        let n1 = b.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap();
        assert!(n1 > n0, "what a pull took in moves the counter");
        assert_eq!(b.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap(), n1, "asking moves nothing");
        b.pull(&mb).unwrap();
        assert_eq!(b.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap(), n1, "a pull that took nothing in moves nothing");
        let blk_b = b.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        edit(&mut b, &page, json!([{ "do": "set_text", "block": blk_b, "text": "y" }]));
        b.push(&mut mb).unwrap();
        assert_eq!(b.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap(), n1, "an edit here is not another device's");
        a.pull(&ma).unwrap();
        assert!(a.handle(&json!({ "do": "remote" })).unwrap()["n"].as_u64().unwrap() > 0);
    }

    // ---- typing in a long page while a sync runs: counts, not times ----

    // this device's disk and nothing else, for the typing: a key's call must never reach for storage, so every
    // storage method is a failure of the test; it counts what is kept on the disk and how much
    #[derive(Default)]
    struct KeyPath { keeps: usize, biggest: usize, full_saves: usize }
    impl Objects for KeyPath {
        fn list(&self, _: &str) -> Vec<String> { panic!("a key asked storage for a list") }
        fn get(&self, _: &str) -> Result<Vec<u8>, String> { panic!("a key read an object from storage") }
        fn put(&mut self, _: &str, _: &[u8]) -> Result<(), String> { panic!("a key wrote an object to storage") }
        fn delete(&mut self, _: &str) -> Result<(), String> { panic!("a key deleted an object in storage") }
        fn sign(&self, _: &[u8]) -> [u8; 64] { [0; 64] }
        fn device(&self) -> DeviceKey { [1; 32] }
        fn chain(&self) -> Chain { Chain::default() }
        fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
            self.keeps += 1;
            self.biggest = self.biggest.max(bytes.len());
            if name == "state" { self.full_saves += 1; }
            Ok(())
        }
        fn kept(&self, _: &str) -> Result<Option<Vec<u8>>, KeptError> { Ok(None) }
    }

    // storage as the sync meets it: every call to it counted, and each one is the moment the window types, as
    // it can while storage answers. The typing takes the pages, so a sync that holds them over a call fails
    struct Slow<'a> {
        inner: &'a mut Mem,
        calls: Rc<Cell<usize>>,
        typing: RefCell<Box<dyn FnMut() + 'a>>,
    }
    impl Slow<'_> {
        fn meet(&self) {
            self.calls.set(self.calls.get() + 1);
            (self.typing.borrow_mut())();
        }
    }
    impl Objects for Slow<'_> {
        fn list(&self, prefix: &str) -> Vec<String> { self.inner.list(prefix) }
        fn age_secs(&self, path: &str) -> Option<u64> { self.inner.age_secs(path) }
        fn get(&self, path: &str) -> Result<Vec<u8>, String> { self.meet(); self.inner.get(path) }
        fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> { self.meet(); self.inner.put(path, bytes) }
        fn delete(&mut self, path: &str) -> Result<(), String> { self.meet(); self.inner.delete(path) }
        fn sign(&self, m: &[u8]) -> [u8; 64] { self.inner.sign(m) }
        fn device(&self) -> DeviceKey { self.inner.device() }
        fn chain(&self) -> Chain { self.inner.chain() }
        fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.inner.keep(name, bytes) }
        fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, KeptError> { self.inner.kept(name) }
    }

    // a page of `n` blocks, made in the document itself (a window cannot add ten thousand blocks in a test's time)
    fn long_page(p: &mut Pages, n: usize) -> (String, Vec<String>) {
        let (page, first_block) = first(p);
        let id = unhex(&page).unwrap();
        let d = p.pages.get_mut(&id).unwrap();
        let mut ids = vec![first_block];
        for i in 1..n {
            let b = d.add_block(None, i, "text").unwrap();
            d.splice(&b, 0, 0, &format!("Block number {i}, with some words in it to make it a line")).unwrap();
            ids.push(b);
        }
        p.touched.push(id);
        (page, ids)
    }

    #[test]
    fn typing_in_a_page_of_ten_thousand_blocks_while_a_sync_runs_waits_for_nothing() {
        let (mut ma, mut mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, ids) = long_page(&mut a, 10_000);
        a.push(&mut ma).unwrap();
        // another device's change is waiting to be taken in, and this one has typed since it last pushed
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        let blk_b = b.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        edit(&mut b, &page, json!([{ "do": "set_text", "block": blk_b, "text": "from the other device" }]));
        b.push(&mut mb).unwrap();
        let before = files.borrow().len();
        let state_size = { let mut m = KeyPath::default(); a.save(&mut m, true).unwrap(); m.biggest };
        let cell = RefCell::new(a);
        let key_disk = RefCell::new(KeyPath::default());
        let typed = Cell::new(0usize);
        let reads_before = cell.borrow().pages[&unhex(&page).unwrap()].block_reads();
        let key = |n: usize| {
            let id = &ids[5_000 + n % 100];
            // the window's call: the edit, then kept on this device. Panics if the pages are held (a sync)
            let mut p = cell.try_borrow_mut().expect("a key had to wait: the sync holds the pages");
            p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": id, "text": format!("typed {n}") }] })).unwrap();
            p.after_edit(&mut *key_disk.borrow_mut(), 1_000 + n as u64).unwrap();
            typed.set(typed.get() + 1);
        };
        // keys before the sync, so the journal holds some
        for n in 0..20 { key(n); }
        let calls = Rc::new(Cell::new(0));
        {
            let mut slow = Slow { inner: &mut ma, calls: calls.clone(), typing: RefCell::new(Box::new(|| key(typed.get()))) };
            sync_unlocked(&|f| f(&mut cell.borrow_mut()), &mut slow).unwrap();
        }
        let mut a = cell.into_inner();
        let kd = key_disk.into_inner();
        // the sync met storage (it took the other device's change in and wrote this one's), and a key was
        // typed at each meeting, with the pages free every time
        assert!(calls.get() >= 3, "storage was met {} times", calls.get());
        assert!(typed.get() >= 20 + calls.get(), "{} keys, {} meetings", typed.get(), calls.get());
        // no key made every block of the page, not one
        assert_eq!(a.pages[&unhex(&page).unwrap()].block_reads() - reads_before, 0, "a key made every block of the page");
        // each key was one write to this device's disk (the journal), and none of them the whole page again
        assert_eq!(kd.keeps, typed.get(), "{} keys, {} writes on the disk", typed.get(), kd.keeps);
        assert_eq!(kd.full_saves, 0);
        assert!(kd.biggest * 20 < state_size, "a key wrote {} bytes of a page of {state_size}", kd.biggest);
        // and nothing was lost: what was typed during the sync is on the page and goes out with the next
        let last = typed.get() - 1;
        let shown = a.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(shown["blocks"][0]["text"], "from the other device");
        assert!(shown["blocks"].as_array().unwrap().iter().any(|b| b["text"] == format!("typed {last}")));
        assert!(files.borrow().len() > before);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let there = b.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert!(there["blocks"].as_array().unwrap().iter().any(|x| x["text"] == format!("typed {last}")));
    }

    // the test above means what it says: reading the page does count, and a sync that holds the pages over
    // storage's answer is caught by a key that cannot take them
    #[test]
    fn the_count_and_the_held_pages_are_seen_by_the_typing_test() {
        let (mut ma, _mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, ids) = long_page(&mut a, 50);
        let id = unhex(&page).unwrap();
        let r = a.pages[&id].block_reads();
        a.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(a.pages[&id].block_reads(), r + 1);
        a.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": ids[3], "text": "x" }] })).unwrap();
        assert_eq!(a.pages[&id].block_reads(), r + 1, "a key reads no page");
        // held over the answer: the key finds the pages taken
        let cell = RefCell::new(a);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let held = cell.borrow_mut();
            let _ = &held;
            let key = || { cell.try_borrow_mut().expect("a key had to wait: the sync holds the pages"); };
            let slow = Slow { inner: &mut ma, calls: Rc::new(Cell::new(0)), typing: RefCell::new(Box::new(key)) };
            let _ = slow.get("anything");
        }));
        assert!(caught.is_err());
    }

    #[test]
    fn a_link_to_a_page_says_that_pages_title_and_when_it_is_gone() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let other = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &other, json!([{ "do": "set_title", "title": "Reno plan" }]));
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "pagelink" }, { "do": "set_prop", "block": b, "key": "page", "value": other }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["type"].as_str(), r["blocks"][0]["page"].as_str(), r["blocks"][0]["text"].as_str(), r["blocks"][0]["gone"].as_bool()), (Some("pagelink"), Some(other.as_str()), Some("Reno plan"), Some(false)));
        // the title follows the page
        edit(&mut p, &other, json!([{ "do": "set_title", "title": "Kitchen" }]));
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "Kitchen");
        // only a page's id is a link; anything else is refused
        for bad in [json!(7), json!("not an id"), json!({ "x": 1 })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": b, "key": "page", "value": bad }] })).is_err());
        }
        // it survives history, and is gone with its page
        let hist = p.handle(&json!({ "do": "history", "page": page })).unwrap();
        let last = hist["versions"].as_array().unwrap().last().unwrap().clone();
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": last["peer"], "counter": last["counter"] })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["page"].as_str(), Some(other.as_str()));
        p.handle(&json!({ "do": "delete_page", "page": other })).unwrap();
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["gone"].as_bool(), r["blocks"][0]["text"].as_str()), (Some(true), Some("")));
    }

    #[test]
    fn what_a_batch_applied_before_an_edit_it_refuses_is_kept() {
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        let r = a.handle(&json!({ "do": "edit", "page": page, "edits": [
            { "do": "set_text", "block": b, "text": "kept" }, { "do": "set_text", "block": "nope", "text": "x" }, { "do": "set_text", "block": b, "text": "never" }] }));
        assert!(r.is_err());
        // the first edit is in the page and goes out with the next push, as one that was not refused
        assert_eq!(a.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "kept");
        a.push(&mut ma).unwrap();
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        assert_eq!(other.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "kept");
    }

    #[test]
    fn a_block_moves_to_right_after_another_or_to_the_top() {
        let mut p = pages();
        let (page, b0) = first(&mut p);
        let mk = |p: &mut Pages, after: &str, new: &str, text: &str| edit(p, &page, json!([{ "do": "add_block", "after": after, "new": new, "type": "text" }, { "do": "set_text", "block": new, "text": text }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b0, "text": "one" }]));
        mk(&mut p, &b0, "b1", "two");
        mk(&mut p, "b1", "b2", "three");
        mk(&mut p, "b2", "b3", "four");
        let order = |p: &mut Pages| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(",");
        assert_eq!(order(&mut p), "one,two,three,four");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": "b1", "after": "b3" }]));
        assert_eq!(order(&mut p), "one,three,four,two");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": "b3", "after": null }]));
        assert_eq!(order(&mut p), "four,one,three,two");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": "b3", "after": b0 }]));
        assert_eq!(order(&mut p), "one,four,three,two");
        // already right after it, or after itself: nothing moves
        edit(&mut p, &page, json!([{ "do": "move_block", "block": "b2", "after": "b3" }, { "do": "move_block", "block": "b2", "after": "b2" }]));
        assert_eq!(order(&mut p), "one,four,three,two");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": b0, "after": "b2" }]));
        assert_eq!(order(&mut p), "four,three,one,two");
        for bad in [json!({ "do": "move_block", "block": "nope" }), json!({ "do": "move_block", "block": b0, "after": "nope" })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad] })).is_err());
        }
    }

    #[test]
    fn a_deleted_page_waits_in_the_trash_and_comes_back_whole() {
        let mut p = pages();
        let (a, ab) = first(&mut p);
        let child = p.handle(&json!({ "do": "add_page", "section": "private", "parent": a })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &a, json!([{ "do": "set_title", "title": "Reno" }, { "do": "set_text", "block": ab, "text": "tiles" }]));
        edit(&mut p, &child, json!([{ "do": "set_title", "title": "Kitchen" }]));
        let ids = |p: &mut Pages, k: &str| p.handle(&json!({ "do": "open" })).unwrap()[k].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        p.handle(&json!({ "do": "delete_page", "page": a })).unwrap();
        // out of the list, the search, the reads and the links; in the trash once, its child under it
        assert!(ids(&mut p, "tree").is_empty());
        assert_eq!(ids(&mut p, "trash"), vec![a.clone()]);
        assert!(p.handle(&json!({ "do": "read", "page": child })).is_err());
        assert!(p.handle(&json!({ "do": "edit", "page": a, "edits": [] })).is_err());
        assert!(p.handle(&json!({ "do": "search", "query": "tiles" })).unwrap()["hits"].as_array().unwrap().is_empty());
        assert!(p.handle(&json!({ "do": "delete_page", "page": a })).is_err(), "not twice");
        // back, with its page and its child
        p.handle(&json!({ "do": "restore_page", "page": a })).unwrap();
        assert_eq!(ids(&mut p, "tree"), vec![a.clone(), child.clone()]);
        assert!(ids(&mut p, "trash").is_empty());
        assert_eq!(p.handle(&json!({ "do": "read", "page": a })).unwrap()["blocks"][0]["text"], "tiles");
        assert!(p.handle(&json!({ "do": "restore_page", "page": a })).is_err(), "not in the trash");
        // for good: gone, and what is under it
        p.handle(&json!({ "do": "delete_page", "page": a })).unwrap();
        p.handle(&json!({ "do": "purge_page", "page": a })).unwrap();
        assert!(ids(&mut p, "tree").is_empty() && ids(&mut p, "trash").is_empty());
        assert!(p.handle(&json!({ "do": "restore_page", "page": a })).is_err());
        // a live page cannot be purged
        let (b, _) = first(&mut p);
        assert!(p.handle(&json!({ "do": "purge_page", "page": b })).is_err());
        // emptying the trash takes only what is in it
        p.handle(&json!({ "do": "delete_page", "page": b })).unwrap();
        let (c, _) = first(&mut p);
        p.handle(&json!({ "do": "empty_trash" })).unwrap();
        assert_eq!(ids(&mut p, "tree"), vec![c]);
        assert!(ids(&mut p, "trash").is_empty());
    }

    #[test]
    fn the_trash_goes_to_the_other_device_and_so_does_the_restore() {
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, _) = first(&mut a);
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        let shown = |p: &mut Pages| p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().len();
        assert_eq!(shown(&mut b), 1);
        a.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!(shown(&mut b), 0);
        a.handle(&json!({ "do": "restore_page", "page": page })).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!(shown(&mut b), 1);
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

    // What a device kept and stored with the first version of these files
    // (pages_kept_fixture.json: one text sent, the next only in the journal)
    // reads the same, and is written on
    #[test]
    fn a_folder_of_the_first_version_reads_and_is_written_on() {
        let f: Value = serde_json::from_str(include_str!("pages_kept_fixture.json")).unwrap();
        let (mut ma, mb, files) = two();
        for (path, bytes) in f["files"].as_object().unwrap() { files.borrow_mut().insert(path.clone(), base64::Engine::decode(&base64::engine::general_purpose::STANDARD, bytes.as_str().unwrap()).unwrap()); }
        for name in ["state", "journal"] { ma.disk.borrow_mut().insert(name.into(), f[name].to_string().into_bytes()); }
        let page = f["page"].as_str().unwrap();
        let shown = |p: &mut Pages| {
            let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
            (r["title"].as_str().unwrap().to_string(), r["blocks"][0]["text"].as_str().unwrap().to_string())
        };
        let mut a = Pages::new(ma.device());
        assert!(a.restore(&ma).unwrap());
        assert_eq!(shown(&mut a), ("Trip".into(), "sent, then typed offline".into()));
        let block = a.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
        edit(&mut a, page, json!([{ "do": "set_text", "block": block, "text": "sent, then typed offline, then here" }]));
        a.after_edit(&mut ma, 0).unwrap();
        a.pull(&ma).unwrap();
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(shown(&mut b), ("Trip".into(), "sent, then typed offline, then here".into()));
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        // and the first version would find all it knew: nothing in the files' shape is new
        let fields = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(&serde_json::from_slice(&ma.kept("state").unwrap().unwrap()).unwrap()), fields(&f["state"]));
    }

    // More than one object may hold, on one page between two flushes: the
    // other device has it all, and so has this one from its own disk
    #[test]
    fn a_page_larger_than_one_object_reaches_the_other_device_and_opens_here() {
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        let mut x = 7u64;
        let mut text = || (0..3_800).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}") }).collect::<String>();
        let mut last = String::new();
        for _ in 0..150 {
            last = text();
            edit(&mut a, &page, json!([{ "do": "set_text", "block": block, "text": "" }, { "do": "set_text", "block": block, "text": last }]));
        }
        a.after_edit(&mut ma, 0).unwrap();
        a.push(&mut ma).unwrap();
        assert!(files.borrow().values().all(|b| b.len() < update::MAX_UPDATE + 1_000));
        assert_eq!(a.push(&mut ma).unwrap(), 0);
        let shown = |p: &mut Pages| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"].as_str().unwrap().to_string();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        assert!(shown(&mut b) == last);
        // a device that starts now, with all there is, and once the objects
        // a snapshot covers are gone
        for covered_gone in [false, true] {
            if covered_gone { files.borrow_mut().retain(|k, _| !k.contains("/u/") || k.starts_with(&format!("{ROOT}{}", hex(&sidebar_id(PRIVATE))))); }
            let mut fresh = Pages::new(mb.device());
            fresh.pull(&mb).unwrap();
            assert!(fresh.problems().is_empty(), "{:?}", fresh.problems());
            assert!(shown(&mut fresh) == last);
        }
        let kept = ma.kept("state").unwrap().unwrap().len();
        let began = std::time::Instant::now();
        let mut back = Pages::new(ma.device());
        assert!(back.restore(&ma).unwrap());
        eprintln!("== {} kB kept, open in {} ms", kept >> 10, began.elapsed().as_millis());
        assert!(shown(&mut back) == last);
    }

    // one file made into a page, all of it one block's text or its title
    #[test]
    fn a_file_imported_as_one_text_or_one_title_reaches_the_other_device() {
        let mut x = 11u64;
        let long: String = (0..44_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{}\n", format!("{x:016x}").repeat(7)) }).collect();
        let one_line = long.replace('\n', "");
        for action in [json!({ "do": "import", "markdown": format!("# Log\n```\n{long}```\n") }),
            json!({ "do": "import_folder", "files": [{ "path": "a.html", "text": format!("<title>{one_line}</title><body>x</body>") }] }),
            json!({ "do": "import_enex", "xml": format!("<note><title>{one_line}</title><content>x</content></note>") })] {
            let (mut ma, mb, _) = two();
            let mut a = Pages::new(ma.device());
            a.handle(&action).unwrap();
            a.after_edit(&mut ma, 0).unwrap();
            a.push(&mut ma).unwrap();
            let mut b = Pages::new(mb.device());
            b.pull(&mb).unwrap();
            assert!(b.problems().is_empty(), "{}: {:?}", action["do"], b.problems());
            let all = |p: &mut Pages| {
                let pages: Vec<String> = p.all_nodes().into_iter().map(|(_, n, _)| n.page).collect();
                pages.iter().map(|i| p.handle(&json!({ "do": "read", "page": i })).unwrap()).map(|r| (r["title"].clone(), r["blocks"].as_array().unwrap().iter().map(|b| b["text"].clone()).collect::<Vec<_>>())).collect::<Vec<_>>()
            };
            let (here, there) = (all(&mut a), all(&mut b));
            assert!(!there.is_empty() && here == there, "{}: not the same there", action["do"]);
            assert!(there.iter().any(|(t, b)| b.iter().chain([t]).any(|x| x.as_str().unwrap().len() > 4_700_000)), "{}: cut short", action["do"]);
        }
    }

    // edits of which one was refused: those before it are kept before they are sent
    #[test]
    fn what_a_refused_batch_did_change_is_kept_before_it_is_sent() {
        let (mut ma, _, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        a.after_edit(&mut ma, 0).unwrap();
        a.push(&mut ma).unwrap();
        assert!(a.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": "done" }, { "do": "nothing" }] })).is_err());
        ma.fail_puts = true;
        assert!(a.push(&mut ma).is_err());
        let mut back = Pages::new(ma.device());
        assert!(back.restore(&ma).unwrap());
        assert_eq!(back.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "done");
    }

    // one listed object that no box gives, and a put that stores and says no
    struct Hide<'a> { m: &'a mut Mem, hidden: Option<String>, lies: bool, no_room: bool }
    impl Objects for Hide<'_> {
        fn list(&self, p: &str) -> Vec<String> { self.m.list(p) }
        fn age_secs(&self, p: &str) -> Option<u64> { self.m.age_secs(p) }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { if self.hidden.as_deref() == Some(p) { Err("no box has it now".into()) } else { self.m.get(p) } }
        fn put(&mut self, p: &str, b: &[u8]) -> Result<(), String> { self.m.put(p, b)?; if self.lies { Err("No space left on device".into()) } else { Ok(()) } }
        fn sign(&self, m: &[u8]) -> [u8; 64] { self.m.sign(m) }
        fn device(&self) -> DeviceKey { self.m.device() }
        fn chain(&self) -> Chain { self.m.chain() }
        fn keep(&mut self, n: &str, b: &[u8]) -> Result<(), String> { if self.no_room && n == "state" { Err("No space left on device".into()) } else { self.m.keep(n, b) } }
        fn kept(&self, n: &str) -> Result<Option<Vec<u8>>, String> { self.m.kept(n) }
    }
    fn texts(p: &mut Pages, page: &str) -> String {
        p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap().to_string()).collect::<Vec<_>>().join("|")
    }
    fn types(p: &mut Pages, o: &mut dyn Objects, page: &str, block: &str, text: &str) -> Result<usize, String> {
        p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": text }] }))?;
        p.after_edit(o, 0)?;
        p.push(o)
    }
    // three objects of one page: "one", "one two", "one two three"; a device
    // joins (`joins`) between the second and the third. The second's name last
    fn written(joins: bool) -> (Mem, Mem, Shared, Pages, String, String, String) {
        let (mut ma, mut mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        for (n, text) in ["one", "one two", "one two three"].into_iter().enumerate() {
            if n == 2 && joins { for m in [&mut ma, &mut mb] { m.links.push(vec![public(1), public(2), public(3)]); } }
            types(&mut a, &mut ma, &page, &block, text).unwrap();
        }
        let second = files.borrow().keys().filter(|k| k.contains(&format!("{page}/u/"))).nth(1).unwrap().clone();
        (ma, mb, files, a, page, block, second)
    }

    // what came before it is not here yet: an object waits, also over a
    // restart, and is taken once the earlier one is read
    #[test]
    fn an_object_waits_for_the_one_before_it() {
        for joins in [false, true] {
            for restarts in [false, true] {
                let (mut ma, mut mb, _, mut a, page, block, second) = written(joins);
                let mut b = Pages::new(mb.device());
                let mut h = Hide { m: &mut mb, hidden: Some(second), lies: false, no_room: false };
                b.pull(&h).unwrap();
                b.push(&mut h).unwrap();
                assert_eq!(texts(&mut b, &page), "one");
                let said = b.problems().join(" ");
                if restarts { b = Pages::new(h.device()); b.restore(&h).unwrap(); b.pull(&h).unwrap(); }
                h.hidden = None;
                for _ in 0..2 { b.pull(&h).unwrap(); }
                assert_eq!(texts(&mut b, &page), "one two three", "joins {joins}, restarts {restarts}: {:?}", b.problems());
                assert!(said.contains("builds on an earlier change") && b.problems().is_empty(), "{said} / {:?}", b.problems());
                types(&mut a, &mut ma, &page, &block, "one two three four").unwrap();
                b.pull(&h).unwrap();
                assert_eq!(texts(&mut b, &page), "one two three four");
            }
        }
    }

    // the earlier one is lost for good: said, and a snapshot that holds it
    // brings all of it
    #[test]
    fn a_snapshot_frees_what_waits_for_an_object_that_is_lost() {
        let (mut ma, mut mb, files, mut a, page, block, second) = written(true);
        files.borrow_mut().remove(&second);
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        b.push(&mut mb).unwrap();
        assert_eq!(texts(&mut b, &page), "one");
        assert!(b.problems().iter().any(|p| p.contains("builds on an earlier change")), "{:?}", b.problems());
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        types(&mut a, &mut ma, &page, &block, "one two three four").unwrap();
        for _ in 0..2 { b.pull(&mb).unwrap(); }
        assert_eq!(texts(&mut b, &page), "one two three four");
        assert!(b.problems().is_empty(), "{:?}", b.problems());
    }

    // kept by the version before: the third counted as taken, the second refused since
    #[test]
    fn a_kept_copy_that_counts_a_waiting_object_as_taken_reads_it_again() {
        let (_, mut mb, files, _, page, _, second) = written(true);
        let mut b = Pages::new(mb.device());
        let mut h = Hide { m: &mut mb, hidden: Some(second.clone()), lies: false, no_room: false };
        b.pull(&h).unwrap();
        b.push(&mut h).unwrap();
        let mut state: Value = serde_json::from_slice(&mb.kept("state").unwrap().unwrap()).unwrap();
        state["repair"] = json!(1);
        state["seen"] = json!(files.borrow().keys().filter(|k| **k != second).collect::<Vec<_>>());
        for l in state["ledgers"].as_array_mut().unwrap() { if l[0] == page.as_str() { l[2] = json!(mb.chain().position()); l[3] = json!(3); } }
        mb.keep("state", state.to_string().as_bytes()).unwrap();
        let mut b = Pages::new(mb.device());
        b.restore(&mb).unwrap();
        for _ in 0..2 { b.pull(&mb).unwrap(); }
        assert_eq!(texts(&mut b, &page), "one two three", "{:?}", b.problems());
    }

    // nothing kept here, and one of this device's own objects not read yet:
    // no edit before it is
    #[test]
    fn edits_wait_until_every_own_object_is_read() {
        for joins in [false, true] {
            let (mut ma, mb, _, _, page, block, second) = written(joins);
            let mut b = Pages::new(mb.device());
            b.pull(&mb).unwrap();
            let mut a = Pages::new(ma.device());
            a.read_own_first(None);
            let mut h = Hide { m: &mut ma, hidden: Some(second), lies: false, no_room: false };
            for _ in 0..2 { a.pull(&h).unwrap(); assert!(!a.caught_up(&h)); }
            // the page is named, and can be read
            assert!(a.why_behind().starts_with("A page without a title: this device wrote something there"), "{}", a.why_behind());
            assert_eq!(texts(&mut a, &page), "one");
            h.hidden = None;
            for _ in 0..2 { a.pull(&h).unwrap(); }
            assert!(a.caught_up(&h), "joins {joins}: {:?}", a.problems());
            types(&mut a, &mut h, &page, &block, "one two three four").unwrap();
            b.pull(&mb).unwrap();
            assert_eq!((texts(&mut a, &page), texts(&mut b, &page)), ("one two three four".into(), "one two three four".into()));
        }
    }

    // an edit on top of another device's, the app killed, and that device's
    // object not to be had at the next start (or its device removed since):
    // the edit is there, with what it builds on, and one more does not take
    // its number. Large: the documents are kept whole, or the edit is not
    #[test]
    fn an_edit_is_kept_with_what_it_builds_on() {
        for (large, no_room, removed) in [(false, false, false), (false, true, false), (false, true, true), (true, false, true), (true, true, false)] {
            let (mut ma, mut mb, files, mut a, page, block, _) = written(false);
            if large {
                let notes: Vec<Value> = (0..60).map(|i| json!({ "path": format!("Note {i}.md"), "text": format!("{i} words {}\n\n", "x".repeat(900)).repeat(30) })).collect();
                a.handle(&json!({ "do": "import_folder", "section": "private", "files": notes })).unwrap();
                a.push(&mut ma).unwrap();
            }
            let mut b = Pages::new(mb.device());
            let mut h = Hide { m: &mut mb, hidden: None, lies: false, no_room };
            b.pull(&h).unwrap();
            b.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": "and mine" }] })).unwrap();
            let kept = b.after_edit(&mut h, 0);
            assert_eq!(kept.is_ok(), !(large && no_room), "{kept:?}");
            if kept.is_err() { continue }
            // killed here
            h.no_room = false;
            h.hidden = files.borrow().keys().rfind(|k| k.contains(&format!("{page}/u/"))).cloned();
            if removed { h.m.links.push(vec![public(2)]); ma.links.push(vec![public(2)]); }
            let mut b = Pages::new(h.device());
            b.restore(&h).unwrap();
            assert_eq!(texts(&mut b, &page), "and mine");
            h.hidden = None;
            for _ in 0..2 { b.pull(&h).unwrap(); b.push(&mut h).unwrap(); }
            types(&mut b, &mut h, &page, &block, "and mine, more").unwrap();
            // a device that starts now
            let mut c = Pages::new(ma.device());
            c.pull(&ma).unwrap();
            assert_eq!(texts(&mut c, &page), "and mine, more", "{:?}", c.problems());
        }
    }

    // a removed device's edit that found its place here only later (what it
    // builds on, a third device's, was not to be had) reaches the others too
    #[test]
    fn a_removed_devices_edit_that_waited_here_reaches_the_others() {
        let (w, all) = (World::default(), vec![public(1), public(2), public(3)]);
        let (mut ma, mut mb, mut mc) = (mem(&w, 1, vec![all.clone()]), mem(&w, 2, vec![all.clone()]), mem(&w, 3, vec![all.clone()]));
        let (mut a, mut b, mut c) = (Pages::new(ma.device()), Pages::new(mb.device()), Pages::new(mc.device()));
        let (page, block) = first(&mut a);
        types(&mut a, &mut ma, &page, &block, "one").unwrap();
        c.pull(&mc).unwrap();
        types(&mut c, &mut mc, &page, &block, "one two").unwrap();
        b.pull(&mb).unwrap();
        types(&mut c, &mut mc, &page, &block, "one two three").unwrap();
        let third = mc.w.files.borrow().keys().rfind(|k| k.contains(&format!("{page}/u/{}", hex_dev(&public(3))))).unwrap().clone();
        a.pull(&ma).unwrap();
        types(&mut a, &mut ma, &page, &block, "one two three four").unwrap();
        let mut h = Hide { m: &mut mb, hidden: Some(third), lies: false, no_room: false };
        b.pull(&h).unwrap();
        // the first one is removed: what it wrote and is shown here goes out
        h.m.links.push(all[1..].to_vec());
        b.pull(&h).unwrap();
        b.push(&mut h).unwrap();
        assert_eq!(texts(&mut b, &page), "one two");
        h.hidden = None;
        b.pull(&h).unwrap();
        b.push(&mut h).unwrap();
        assert_eq!(texts(&mut b, &page), "one two three four");
        mc.links.push(all[1..].to_vec());
        c.pull(&mc).unwrap();
        assert_eq!(texts(&mut c, &page), "one two three four", "{:?}", c.problems());
    }

    // a snapshot of its own holds what the hidden object does, so the ones
    // after it are taken: the hidden one, back, is not in the way of edits
    #[test]
    fn an_own_object_that_a_snapshot_holds_does_not_keep_edits_waiting() {
        let (mut ma, mb, _, mut a, page, block, second) = written(true);
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        types(&mut a, &mut ma, &page, &block, "one two three four").unwrap();
        let mut a = Pages::new(ma.device());
        a.read_own_first(None);
        let mut h = Hide { m: &mut ma, hidden: Some(second), lies: false, no_room: false };
        a.pull(&h).unwrap();
        assert_eq!(texts(&mut a, &page), "one two three four");
        h.hidden = None;
        a.pull(&h).unwrap();
        assert!(a.caught_up(&h) && a.problems().is_empty(), "{:?}", a.problems());
        types(&mut a, &mut h, &page, &block, "five").unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "five");
    }

    // its first objects gone after thirty days under a snapshot, and what
    // was kept here lost: the numbers go on from the last, not from one
    #[test]
    fn numbers_go_on_after_a_snapshot_and_a_loss() {
        let (mut ma, mb, files, mut a, page, block, second) = written(false);
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        a.push(&mut ma).unwrap();
        ma.w.clock.set(31 * 24 * 3600);
        a.push(&mut ma).unwrap();
        assert!(!files.borrow().contains_key(&second));
        let names = files.borrow().clone();
        // the last one listed and not to be read: its number still counts, and edits wait
        let last = names.keys().rfind(|k| k.contains(&format!("{page}/u/"))).cloned();
        for hidden in [None, last] {
            let mut a = Pages::new(ma.device());
            a.read_own_first(None);
            let mut h = Hide { m: &mut ma, hidden, lies: false, no_room: false };
            a.pull(&h).unwrap();
            assert_eq!(a.caught_up(&h), h.hidden.is_none());
            a.push(&mut h).unwrap();
            h.hidden = None;
            a.pull(&h).unwrap();
            let text = format!("{} on", texts(&mut b, &page));
            types(&mut a, &mut h, &page, &block, &text).unwrap();
            b.pull(&mb).unwrap();
            assert_eq!(texts(&mut b, &page), text, "{:?}", b.problems());
        }
        for (k, v) in &names { assert!(files.borrow().get(k) == Some(v), "{k} written twice"); }
    }

    // two snapshots of a device, the account's list changed between them, and
    // the first not to be read before the second: it is taken all the same,
    // here (also after a start) and on the device that wrote it. One that was
    // not listed before the second was taken is not
    #[test]
    fn a_snapshot_read_after_a_later_one_is_taken() {
        let (mut ma, mut mb, files, mut a, page, block, _) = written(false);
        for text in ["four", "five"] {
            a.sync.snapshot_due.insert(unhex(&page).unwrap());
            types(&mut a, &mut ma, &page, &block, text).unwrap();
            for m in [&mut ma, &mut mb] { let mut l = m.links.last().unwrap().clone(); l.push(public(m.links.len() as u8 + 2)); m.links.push(l); }
        }
        let first = files.borrow().keys().find(|k| k.contains(&format!("{page}/s/"))).unwrap().clone();
        let mut own = Pages::new(ma.device());
        own.read_own_first(None);
        let mut h = Hide { m: &mut ma, hidden: Some(first.clone()), lies: false, no_room: false };
        own.pull(&h).unwrap();
        assert!(!own.caught_up(&h));
        h.hidden = None;
        own.pull(&h).unwrap();
        assert!(own.caught_up(&h), "{:?}", own.problems());
        let mut b = Pages::new(mb.device());
        let mut h = Hide { m: &mut mb, hidden: Some(first.clone()), lies: false, no_room: false };
        b.pull(&h).unwrap();
        b.save(&mut h, true).unwrap();
        let mut b = Pages::new(h.device());
        b.restore(&h).unwrap();
        h.hidden = None;
        b.pull(&h).unwrap();
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        // held back until its device was removed: refused, and nothing changes
        let mut c = Pages::new(mb.device());
        let mut h = Hide { m: &mut mb, hidden: Some(first.clone()), lies: false, no_room: false };
        c.pull(&h).unwrap();
        let shown = texts(&mut c, &page);
        h.hidden = None;
        let without: Vec<DeviceKey> = h.m.links.last().unwrap().iter().filter(|d| **d != public(1)).copied().collect();
        h.m.links.push(without);
        c.pull(&h).unwrap();
        assert!(c.problems().iter().any(|p| p.contains("AfterRevoke")), "{:?}", c.problems());
        assert_eq!((texts(&mut c, &page), shown.as_str()), ("five".into(), "five"));
        mb.links.pop();
        // not listed until the second was taken
        let late = files.borrow_mut().remove(&first).unwrap();
        let mut c = Pages::new(mb.device());
        c.pull(&mb).unwrap();
        files.borrow_mut().insert(first, late);
        c.pull(&mb).unwrap();
        assert!(c.problems().iter().any(|p| p.contains("Backdated")), "{:?}", c.problems());
    }

    // names of this device's under which others put something it never signed:
    // not waited for, and the numbers go on after them. One it did sign whose
    // bytes were changed since is waited for
    #[test]
    fn what_this_device_did_not_sign_holds_no_edit_back() {
        let (mut ma, mb, files, _, page, block, second) = written(false);
        let name = |n: u64| second.replace("0000000000000002", &format!("{n:016}"));
        let real = files.borrow()[&name(3)].clone();
        // a right header under another key, and one of its own for another document
        let (_, body) = update::unpack(&real).unwrap();
        let sealed = |doc: DocId, seq: u64, by: u8| {
            let s = update::seal_with(doc, DocKind::Page, seq, 0, body, public(1), &|m| ed25519_dalek::Signer::sign(&key(by), m).to_bytes());
            update::pack(&s, body)
        };
        let planted = [(4, b"no object".to_vec()), (5, real.clone()), (6, sealed(unhex(&page).unwrap(), 6, 2)), (7, sealed([9; 16], 7, 1))];
        for (n, bytes) in planted { files.borrow_mut().insert(name(n), bytes); }
        let mut a = Pages::new(ma.device());
        a.read_own_first(None);
        a.pull(&ma).unwrap();
        assert!(a.caught_up(&ma), "{:?}", a.problems());
        for why in ["BadSignature", "WrongDoc"] { assert!(a.problems().iter().any(|p| p.contains(why)), "{:?}", a.problems()); }
        types(&mut a, &mut ma, &page, &block, "four").unwrap();
        assert!(files.borrow().contains_key(&name(8)));
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "four");
        let mut changed = real;
        *changed.last_mut().unwrap() ^= 1;
        files.borrow_mut().insert(name(3), changed);
        let mut a = Pages::new(ma.device());
        a.read_own_first(None);
        a.pull(&ma).unwrap();
        assert!(!a.caught_up(&ma));
        assert!(a.why_behind().contains("this device wrote something there"));
    }

    // what waits is in the journal once, however often the app starts, and
    // only so much of it: the rest is read again, and an edit on top of it is
    // refused until the whole documents are on the disk
    #[test]
    fn what_waits_does_not_fill_the_journal() {
        let (mut ma, mut mb, files, mut a, page, block, second) = written(false);
        let mut h = Hide { m: &mut mb, hidden: Some(second), lies: false, no_room: false };
        let mut b = Pages::new(h.device());
        b.pull(&h).unwrap();
        b.push(&mut h).unwrap();
        let size = |h: &Hide| h.kept("journal").unwrap().unwrap().len();
        let first = size(&h);
        assert!(first > 10);
        for _ in 0..50 {
            b = Pages::new(h.device());
            b.restore(&h).unwrap();
            b.pull(&h).unwrap();
            b.push(&mut h).unwrap();
        }
        assert_eq!(size(&h), first);
        let (mut long, mut x) = (String::new(), 1u64);
        for _ in 0..50 {
            types(&mut a, &mut ma, &page, &block, "").unwrap();
            long.clear();
            while long.len() < 60_000 { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); long.push_str(&format!("{x:016x}")); }
            types(&mut a, &mut ma, &page, &block, &long).unwrap();
        }
        // a snapshot would hold the one that is missing
        files.borrow_mut().retain(|name, _| !name.contains("/s/"));
        b.pull(&h).unwrap();
        b.push(&mut h).unwrap();
        assert!(size(&h) < 2 << 20, "{}", size(&h));
        h.no_room = true;
        h.hidden = None;
        b.pull(&h).unwrap();
        assert!(texts(&mut b, &page) == long, "{:?}", b.problems());
        let more = format!("{long} more");
        assert!(types(&mut b, &mut h, &page, &block, &more).is_err());
        h.no_room = false;
        b.after_edit(&mut h, 0).unwrap();
        let mut b = Pages::new(h.device());
        b.restore(&h).unwrap();
        assert!(texts(&mut b, &page) == more);
    }

    // the highest names there are, put there by another device: an edit goes
    // out under a name the others read, or not at all, and that is said
    #[test]
    fn the_highest_name_does_not_use_up_the_numbers() {
        for top in [9_999_999_999_999_999u64, 9_999_999_999_999_998] {
            for (start, hidden) in [(true, false), (false, false), (false, true)] {
                let (mut ma, mb, files, mut a, page, block, second) = written(false);
                let name = |n: u64| second.replace("0000000000000002", &format!("{n:016}"));
                files.borrow_mut().insert(name(top), b"no object".to_vec());
                let mut h = Hide { m: &mut ma, hidden: hidden.then(|| name(top)), lies: false, no_room: false };
                if start { a = Pages::new(h.device()); a.read_own_first(None); }
                a.pull(&h).unwrap();
                let read = |text: &str| {
                    let mut b = Pages::new(mb.device());
                    b.pull(&mb).unwrap();
                    assert_eq!(texts(&mut b, &page), text, "{top} {start} {hidden}: {:?}", b.problems());
                };
                types(&mut a, &mut h, &page, &block, "four").unwrap();
                types(&mut a, &mut h, &page, &block, "five").unwrap();
                assert!(files.borrow().keys().all(|k| k.rsplit('/').next().unwrap().len() == 16), "{top} {start} {hidden}");
                if hidden {
                    assert!(a.problems().iter().any(|p| p.contains("is not sent")), "{:?}", a.problems());
                    if top == 9_999_999_999_999_999 {
                        h.hidden = None;
                        a.pull(&h).unwrap();
                        a.push(&mut h).unwrap();
                        read("five");
                    }
                } else {
                    assert!(files.borrow().contains_key(&name(5)));
                    read("five");
                }
            }
        }
    }

    // a put that stored it and said no, or the app killed before it was
    // noted: the next goes out under the next name
    #[test]
    fn a_name_is_never_given_twice() {
        for (lies, killed) in [(false, true), (true, false), (true, true)] {
            let (mut ma, mb, files, mut a, page, block, _) = written(false);
            let mut b = Pages::new(mb.device());
            b.pull(&mb).unwrap();
            let at_put = ma.at_put.clone();
            let mut h = Hide { m: &mut ma, hidden: None, lies, no_room: false };
            assert_eq!(types(&mut a, &mut h, &page, &block, "four").is_err(), lies);
            h.lies = false;
            b.pull(&mb).unwrap();
            let names = files.borrow().clone();
            if killed {
                // on the disk as it was before the object went out
                *h.m.disk.borrow_mut() = at_put.borrow().clone();
                a = Pages::new(h.device());
                a.restore(&h).unwrap();
            }
            types(&mut a, &mut h, &page, &block, "four five").unwrap();
            for (k, v) in &names { assert!(files.borrow().get(k) == Some(v), "{k} written twice"); }
            b.pull(&mb).unwrap();
            assert_eq!(texts(&mut b, &page), "four five", "lies {lies}, killed {killed}: {:?}", b.problems());
            types(&mut a, &mut h, &page, &block, "four five six").unwrap();
            b.pull(&mb).unwrap();
            assert_eq!(texts(&mut b, &page), "four five six");
        }
    }

    // a page made, the device locked before any write went out, then unlocked
    #[test]
    fn a_page_made_just_before_a_lock_reaches_the_other_device() {
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_title", "title": "Trip plan" }, { "do": "set_text", "block": blk, "text": "Book the train" }]));
        a.after_edit(&mut ma, 0).unwrap();
        // the lock: everything kept on this device, nothing sent
        a.save(&mut ma, true).unwrap();
        let mut back = Pages::new(ma.device());
        assert!(back.restore(&ma).unwrap());
        back.pull(&ma).unwrap();
        let sent = back.push(&mut ma).unwrap();
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        let shown = other.all_nodes().len();
        assert!(shown == 1, "sent {sent} objects; the other device lists {shown} pages");
        assert!(other.problems().is_empty(), "{:?}", other.problems());
    }

    #[test]
    fn what_a_device_kept_while_it_wrongly_counted_it_as_sent_is_sent_again() {
        // a state written before the fix: it says the page list was sent when it never left
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_title", "title": "Kept wrongly" }, { "do": "set_text", "block": blk, "text": "text" }]));
        a.after_edit(&mut ma, 0).unwrap();
        a.save(&mut ma, true).unwrap();
        let mut state: Value = serde_json::from_slice(&ma.kept("state").unwrap().unwrap()).unwrap();
        let sent_as: Vec<(String, i64)> = a.all_ids().iter().map(|i| (hex(i), a.doc_ref(i).unwrap().own_counter() as i64)).collect();
        state["pushed"] = json!(sent_as);
        state.as_object_mut().unwrap().remove("repair");
        ma.keep("state", &serde_json::to_vec(&state).unwrap()).unwrap();
        let mut back = Pages::new(ma.device());
        assert!(back.restore(&ma).unwrap());
        back.pull(&ma).unwrap();
        assert!(back.push(&mut ma).unwrap() >= 2, "an old state's claim that all was sent is not believed");
        assert!(!files.borrow().is_empty());
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        assert_eq!(other.handle(&json!({ "do": "read", "page": page })).unwrap()["title"], "Kept wrongly");
    }

    #[test]
    fn a_refused_object_is_tried_again_once_the_list_has_changed() {
        // a database's and a page's comments' objects reach a device before the page list that says what they are
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let db = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        a.handle(&json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" }] })).unwrap();
        a.handle(&json!({ "do": "comment_add", "page": db, "text": "check the cost" })).unwrap();
        a.push(&mut ma).unwrap();
        let side = hex(&sidebar_id(PRIVATE));
        let hidden: Vec<(String, Vec<u8>)> = files.borrow().iter().filter(|(k, _)| k.contains(&side)).map(|(k, v)| (k.clone(), v.clone())).collect();
        assert!(!hidden.is_empty());
        for (k, _) in &hidden { files.borrow_mut().remove(k); }
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert!(b.refused() >= 2 && !b.problems().is_empty(), "the database's and the comments' objects are refused without the list: {:?}", b.problems());
        // the list arrives: what was refused is read again and taken
        for (k, v) in hidden { files.borrow_mut().insert(k, v); }
        b.pull(&mb).unwrap();
        assert_eq!(b.handle(&json!({ "do": "db_read", "page": db })).unwrap()["rows"][0]["cells"]["name"], "Tiles");
        assert_eq!(b.handle(&json!({ "do": "comment_list", "page": db })).unwrap()["threads"][0]["replies"][0]["text"], "check the cost");
        // and a refusal that nothing changes is not tried over and over
        let n = b.refused();
        b.pull(&mb).unwrap();
        assert_eq!(b.refused(), n);
    }

    #[test]
    fn a_lock_in_the_middle_of_an_import_loses_none_of_it() {
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let files: Vec<Value> = (0..30).map(|i| json!({ "path": format!("Vault/Folder {}/Note {i}.md", i % 3), "text": format!("# Note {i}\n\nbody {i}") })).collect();
        a.handle(&json!({ "do": "import_folder", "section": "private", "files": files })).unwrap();
        a.after_edit(&mut ma, 0).unwrap();
        a.save(&mut ma, true).unwrap();
        drop(a);
        let mut back = Pages::new(ma.device());
        back.restore(&ma).unwrap();
        back.pull(&ma).unwrap();
        back.push(&mut ma).unwrap();
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        assert_eq!(other.all_nodes().len(), 33, "30 notes in 3 folders: {:?}", other.problems());
        let titles: Vec<String> = other.all_nodes().into_iter().map(|(_, n, _)| n.title).collect();
        assert!((0..30).all(|i| titles.contains(&format!("Note {i}"))));
        assert!(other.problems().is_empty(), "{:?}", other.problems());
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
    fn a_device_that_kept_unsent_edits_sends_them_after_it_reads_storage() {
        // the unlock's sync: documents read back from the disk, storage pulled, then pushed.
        // The first pull once took the restored sidebar for one read back from storage and
        // marked its unsent edits as sent: a page never left the device
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, b) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_title", "title": "Trip plan" }, { "do": "set_text", "block": b, "text": "tickets" }]));
        a.after_edit(&mut ma, 1_000).unwrap();
        a.save(&mut ma, true).unwrap();
        drop(a);
        let mut again = Pages::new(ma.device());
        assert!(again.restore(&ma).unwrap());
        again.pull(&ma).unwrap();
        assert!(again.push(&mut ma).unwrap() >= 2, "the kept edits go out after the pull");
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        let r = other.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["title"].as_str(), r["blocks"][0]["text"].as_str()), (Some("Trip plan"), Some("tickets")));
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
        assert!(p.handle(&json!({ "do": "export", "page": page, "format": "docx" })).is_err());
        let pdf = p.handle(&json!({ "do": "export", "page": page, "format": "pdf" })).unwrap();
        assert_eq!(pdf["name"], "Reno_ plan_1.pdf");
        {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD.decode(pdf["base64"].as_str().unwrap()).unwrap();
            assert!(bytes.starts_with(b"%PDF-1.4"));
        }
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
    fn marks_go_on_and_off_and_survive_typing() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "hello world" }, { "do": "mark", "block": b, "start": 0, "end": 5, "key": "bold" }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"][0]["spans"], json!([{ "text": "hello", "marks": ["bold"] }, { "text": " world", "marks": [] }]));
        // typing in the middle of the bold word stays bold; text after it does not become bold
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "helXlo world" }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"][0]["spans"][0], json!({ "text": "helXlo", "marks": ["bold"] }));
        edit(&mut p, &page, json!([{ "do": "mark", "block": b, "start": 0, "end": 6, "key": "bold", "on": false }]));
        assert!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0].get("spans").is_none());
        for bad in [json!({ "do": "mark", "block": b, "start": 0, "end": 1, "key": "link" }), json!({ "do": "mark", "block": b, "start": 3, "end": 1, "key": "bold" }),
            json!({ "do": "mark", "block": "nope", "start": 0, "end": 1, "key": "bold" })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad.clone()] })).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_photo_is_embedded_by_its_id() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "photo" }, { "do": "set_prop", "block": b, "key": "photo", "value": "abc123" }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["type"].as_str(), r["blocks"][0]["photo"].as_str()), (Some("photo"), Some("abc123")));
        for bad in [json!({ "do": "set_prop", "block": b, "key": "photo", "value": 7 }), json!({ "do": "set_prop", "block": b, "key": "photo", "value": "x".repeat(1_001) })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad.clone()] })).is_err());
        }
        // it survives being seen as it was and put back, and a copy
        let h = p.handle(&json!({ "do": "history", "page": page })).unwrap();
        let v = &h["versions"][0];
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": v["peer"], "counter": v["counter"] })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["photo"], "abc123");
    }

    #[test]
    fn a_file_is_embedded_by_name() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "file" }, { "do": "set_prop", "block": b, "key": "name", "value": "Trip/plan.pdf" },
            { "do": "set_prop", "block": b, "key": "namespace", "value": null }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["type"].as_str(), r["blocks"][0]["name"].as_str()), (Some("file"), Some("Trip/plan.pdf")));
        for bad in [json!({ "do": "set_prop", "block": b, "key": "name", "value": 5 }), json!({ "do": "set_prop", "block": b, "key": "name", "value": "x".repeat(1_001) })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad.clone()] })).is_err());
        }
    }

    #[test]
    fn a_folder_of_markdown_becomes_pages() {
        let mut p = pages();
        let id = "0123456789abcdef0123456789abcdef";
        let r = p.handle(&json!({ "do": "import_folder", "section": "private", "files": [
            { "path": "Vault/Home.md", "text": "# Home\n\nwelcome" },
            { "path": format!("Vault/Projects {id}/Reno {id}.md"), "text": "- [ ] tiles\n- [x] paint" },
            { "path": "Vault/Projects/notes.markdown", "text": "# Notes\n\nnotes" },
            { "path": "Vault/Apple/Trip.html", "text": "<body><div>from Notes</div></body>" },
            { "path": "Vault/.obsidian/app.json", "text": "{}" },
            { "path": "Vault/Pictures/cat.png", "text": "binary" },
            { "path": "Vault/.hidden/secret.md", "text": "no" },
        ] })).unwrap();
        assert_eq!(r["pages"], 4);
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let tree = o["tree"].as_array().unwrap();
        let titled = |t: &str| tree.iter().find(|n| n["title"] == t).unwrap_or_else(|| panic!("no page {t}: {tree:?}"));
        assert!(titled("Home")["parent"].is_null());
        let projects = titled("Projects");
        assert!(projects["parent"].is_null());
        assert_eq!(titled("Reno")["parent"], projects["id"], "the id Notion adds is gone");
        assert_eq!(titled("Notes")["parent"], projects["id"]);
        assert!(tree.iter().any(|n| n["title"] == "Trip"), "an HTML note is a page named by its file");
        assert_eq!(tree.len(), 6, "the folder's own name, hidden folders and other files make no pages");
        let reno = p.handle(&json!({ "do": "read", "page": titled("Reno")["id"] })).unwrap();
        assert_eq!((reno["blocks"][0]["type"].as_str(), reno["blocks"][1]["checked"].as_bool()), (Some("todo"), Some(true)));
        // what it refuses
        assert!(p.handle(&json!({ "do": "import_folder", "files": [{ "path": "a.txt", "text": "x" }] })).is_err());
        assert!(p.handle(&json!({ "do": "import_folder", "files": (0..=MAX_IMPORT_FILES).map(|i| json!({ "path": format!("{i}.md"), "text": "x" })).collect::<Vec<_>>() })).is_err());
        assert!(p.handle(&json!({ "do": "import_folder", "files": [{ "path": "../../etc/x.md", "text": "# hi" }] })).is_ok(), "dots in a path are dropped, not followed");
    }

    #[test]
    fn an_evernote_export_becomes_pages() {
        let mut p = pages();
        let xml = "<en-export><note><title>One</title><content><![CDATA[<en-note><div>first</div></en-note>]]></content></note><note><title>Two</title><content><![CDATA[<en-note><ul><li>a</li></ul></en-note>]]></content></note></en-export>";
        let r = p.handle(&json!({ "do": "import_enex", "section": "private", "xml": xml })).unwrap();
        assert_eq!(r["pages"], 2);
        let tree = p.handle(&json!({ "do": "open" })).unwrap()["tree"].clone();
        let top = tree.as_array().unwrap().iter().find(|n| n["title"] == "Evernote import").unwrap();
        let kids: Vec<&Value> = tree.as_array().unwrap().iter().filter(|n| n["parent"] == top["id"]).collect();
        assert_eq!(kids.len(), 2);
        let two = kids.iter().find(|n| n["title"] == "Two").unwrap();
        assert_eq!(p.handle(&json!({ "do": "read", "page": two["id"] })).unwrap()["blocks"][0]["type"], "bullet");
        assert!(p.handle(&json!({ "do": "import_enex", "xml": "nothing" })).is_err());
    }

    #[test]
    fn a_page_can_be_seen_as_it_was_and_put_back() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "draft" }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "draft, then final" }, { "do": "add_block", "after": b, "new": "n", "type": "bullet" }, { "do": "set_text", "block": "n", "text": "extra" }]));
        let h = p.handle(&json!({ "do": "history", "page": page })).unwrap();
        let versions = h["versions"].as_array().unwrap();
        assert!(!versions.is_empty() && versions.len() <= 200);
        // everything made within five minutes by this device is one group, whose newest place is now
        assert_eq!(versions.len(), 1);
        assert!(versions[0]["count"].as_u64().unwrap() >= 3);
        let now = p.handle(&json!({ "do": "history_view", "page": page, "peer": versions[0]["peer"], "counter": versions[0]["counter"] })).unwrap();
        assert_eq!(now["blocks"].as_array().unwrap().len(), 2);
        // the very first place: from the raw history, the oldest change
        let doc_old = { let d = p.page_doc(&page).unwrap(); d.history().unwrap().into_iter().last().unwrap() };
        let old = p.handle(&json!({ "do": "history_view", "page": page, "peer": doc_old.peer, "counter": doc_old.counter })).unwrap();
        assert!(old["blocks"].as_array().unwrap().len() <= 1);
        // putting the page back to then, and the page now holds what it held
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": doc_old.peer, "counter": doc_old.counter })).unwrap();
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"].as_array().unwrap().len(), old["blocks"].as_array().unwrap().len());
        // and that was an edit like any other: the later page is still in history
        let h2 = p.handle(&json!({ "do": "history", "page": page })).unwrap();
        assert!(h2["versions"].as_array().unwrap().iter().map(|v| v["count"].as_u64().unwrap()).sum::<u64>() > 3);
        // a place that is not in the history, and one that is not even a place
        assert!(p.handle(&json!({ "do": "history_view", "page": page, "peer": 1, "counter": 1 })).is_err());
        assert!(p.handle(&json!({ "do": "history_view", "page": page, "peer": "x", "counter": 1 })).is_err());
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
