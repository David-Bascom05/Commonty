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
use commonty_pages_core::update::{DeviceKey, DocId};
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
    // documents changed since `drain`
    touched: Vec<DocId>,
}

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
            prefs: Prefs::default(), last: None, touched: vec![] }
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

    /// A stored document read back: a sidebar by its section, a page by its id
    pub fn load_sidebar(&mut self, section: &str, snapshot: &[u8]) -> Result<(), String> {
        let d = Doc::load(sidebar_id(section), &self.device, snapshot).map_err(err)?;
        self.sidebars.insert(section.to_string(), d);
        Ok(())
    }

    pub fn load_page(&mut self, id: DocId, snapshot: &[u8]) -> Result<(), String> {
        let d = Doc::load(id, &self.device, snapshot).map_err(err)?;
        self.pages.insert(id, d);
        Ok(())
    }

    /// The updates not yet handed out, by document, for the app to sign and keep
    pub fn drain(&mut self) -> Result<Vec<(DocId, Vec<u8>)>, String> {
        let mut out = vec![];
        let mut ids: Vec<DocId> = std::mem::take(&mut self.touched);
        ids.sort();
        ids.dedup();
        for id in ids {
            let d = self.sidebars.values_mut().find(|d| d.id() == id).or_else(|| self.pages.get_mut(&id));
            if let Some(u) = d.and_then(|d| d.take().transpose()) {
                out.push((id, u.map_err(err)?));
            }
        }
        Ok(out)
    }

    /// Every document whole, to keep on this device
    pub fn snapshots(&self) -> Result<Vec<(DocId, Vec<u8>)>, String> {
        self.sidebars.values().map(|d| (d.id(), d)).chain(self.pages.iter().map(|(i, d)| (*i, d)))
            .map(|(i, d)| Ok((i, d.snapshot().map_err(err)?))).collect()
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
            .map(|(section, n, parent)| json!({ "id": n.page, "title": n.title, "parent": parent, "section": section }))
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
        Ok(json!({ "title": node.title, "blocks": blocks }))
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

    #[test]
    fn updates_carry_only_this_devices_peer_and_replay_elsewhere() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "kept" }, { "do": "set_title", "title": "T" }]));
        let out = p.drain().unwrap();
        assert!(!out.is_empty());
        assert!(p.drain().unwrap().is_empty());
        // another device takes them all
        let mut q = Pages::new([9; 32]);
        for (id, bytes) in &out {
            let peers = commonty_pages_engine::inspect(bytes).unwrap().peers;
            assert_eq!(peers.len(), 1);
            if *id == sidebar_id(PRIVATE) {
                q.sidebar(PRIVATE).unwrap().import(bytes).unwrap();
            } else {
                q.pages.insert(*id, Doc::new(*id, &[9; 32]).unwrap());
                q.pages.get_mut(id).unwrap().import(bytes).unwrap();
            }
        }
        let r = q.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["title"], "T");
        assert_eq!(r["blocks"][0]["text"], "kept");
    }

    #[test]
    fn snapshots_come_back() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "saved" }]));
        let snaps = p.snapshots().unwrap();
        let mut q = Pages::new([7; 32]);
        for (id, s) in snaps {
            if id == sidebar_id(PRIVATE) { q.load_sidebar(PRIVATE, &s).unwrap(); } else { q.load_page(id, &s).unwrap(); }
        }
        assert_eq!(q.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "saved");
    }

    #[test]
    fn hex_round_trips_and_refuses_junk() {
        let id = [0xab; 16];
        assert_eq!(unhex(&hex(&id)), Some(id));
        for bad in ["", "ab", "é".repeat(16).as_str(), &"g".repeat(32), &"a".repeat(33)] { assert_eq!(unhex(bad), None); }
    }
}
