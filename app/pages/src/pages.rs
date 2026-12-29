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
use commonty_pages_engine::{Block, Doc, PageNode, Span, Tracked};
use commonty_pages_core::update::{DeviceKey, DocId, DocKind};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The sections' own names: Private, and one per space by its id
pub const PRIVATE: &str = "private";
/// Longest title or block text the window may send
pub const MAX_TEXT: usize = 100_000;
const MAX_EDITS: usize = 2_000;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Prefs {
    pub resume: Option<bool>,
    pub shortcuts: Option<bool>,
    /// The icons chosen last, the newest first
    pub icons: Vec<String>,
}

pub struct Pages {
    device: DeviceKey,
    // every device the account ever had, as storage's last read knew them: whose a comment is
    own: HashSet<DeviceKey>,
    // the devices of the people here, each with its account, and the comments that count by that
    whose: whose::People,
    judged: HashMap<DocId, whose::Kept>,
    sidebars: BTreeMap<String, Doc>,
    pages: HashMap<DocId, Doc>,
    alias: HashMap<(DocId, String), String>,
    spaces: Vec<(String, String)>,
    // what the window has drawn, by page, the oldest it may still edit first
    views: HashMap<DocId, Vec<View>>,
    // whether a page was looked over for words a deletion had not seen since
    // changes last joined in it; none said of one not read since the start
    pub(crate) looked: HashMap<DocId, bool>,
    // the window's blocks whose text went into a block of its own, until it reads the page
    placed: HashMap<(DocId, String), String>,
    pub prefs: Prefs,
    // each page's dates that remind, as of that version of it
    reminds: HashMap<DocId, (Vec<u8>, Vec<dates::Reminds>)>,
    // when each table's rows were made and changed, as of that version of it
    stamped: HashMap<DocId, stamps::Read>,
    last: Option<String>,
    // the lines copied last in the window, for one paste after another
    kept: Option<moving::Kept>,
    // documents changed since they were last journaled
    touched: Vec<DocId>,
    // shared with this person to read only: nothing is written there of itself
    pub(crate) reads_only: bool,
    // the pages here are another person's, or a space's
    pub(crate) others: bool,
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

// Its number is used once while the app runs: one from before a lock is of no page after it
static DRAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

// Steps to undo, for edits that name none: above every number the window gives
static STEP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 63);

// A page as a window has drawn it. `doc`: the document as it was then, once
// something from another device has come in since
struct View {
    n: u64,
    doc: Option<Doc>,
}

impl Pages {
    pub fn new(device: DeviceKey) -> Pages {
        Pages { device, reads_only: false, others: false, own: HashSet::new(), sidebars: BTreeMap::new(), pages: HashMap::new(), alias: HashMap::new(), spaces: vec![], views: HashMap::new(), looked: HashMap::new(), placed: HashMap::new(),
            prefs: Prefs::default(), reminds: HashMap::new(), stamped: HashMap::new(), whose: Default::default(), judged: HashMap::new(), last: None, kept: None, touched: vec![], sync: Syncing::default() }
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
        // (a deleted page is still what it was: it can be put back)
        match self.find(&hex(id)).map(|(_, n)| n.kind).or_else(|| self.every_page().into_iter().find(|(p, _)| *p == hex(id)).map(|(_, k)| k)) {
            Some(k) if k == "database" => DocKind::Database,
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
            walk(section, &rows::once(d.pages()), None, &mut out);
        }
        out
    }

    fn find(&self, page: &str) -> Option<(String, PageNode)> {
        self.all_nodes().into_iter().find(|(_, n, _)| n.page == page).map(|(s, n, _)| (s, n))
    }

    /// Whether a page is one of these, deleted ones too
    pub fn holds(&self, page: &str) -> bool {
        unhex(page).is_some_and(|id| self.pages.contains_key(&id)) || self.find(page).is_some()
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
            Some("open") => { self.free_pages()?; Ok(self.open(action["times"] == true)) }
            Some("titles") => Ok(self.titles()),
            Some("behind") => Ok(json!({ "behind": self.held() })),
            Some("read") => self.read_for(action),
            Some("add_page") => self.add_page(action),
            Some("edit") => self.edit(action),
            Some("line_name") => self.line_name(action),
            Some("undo") => self.back(action, true),
            Some("redo") => self.back(action, false),
            Some("export") => self.export(action),
            Some("export_signs") => self.export_signs(action),
            // what the file is called: asked before it is made
            Some("export_place") => {
                let title = self.find(action["page"].as_str().ok_or("no page")?).ok_or("no such page")?.1.title;
                Ok(json!({ "name": export_name(&title, action["format"].as_str())? }))
            }
            Some("import") => self.import(action),
            Some("history") => self.history(action),
            Some("history_view") => self.history_view(action, false),
            Some("history_restore") => self.history_view(action, true),
            Some("history_put_back") => self.written_back(action),
            Some("import_plan") => self.import_plan(action),
            Some("import_page") => self.import_page(action),
            Some("import_enex") => self.import_enex(action),
            Some("duplicate") => self.duplicate(action),
            Some("comment_add" | "comment_reply" | "comment_resolve" | "comment_edit" | "comment_delete" | "comment_react") => self.comment(action),
            Some("comment_list") => self.comment_list(action),
            Some("open_row") => self.open_row(action),
            Some("form_add") => self.form_add(action),
            Some("form_set") => self.form_set(action),
            Some("unsync") => self.unsync(action),
            Some("own_form") => self.own_form(action),
            Some("from_form") => self.filled_from(action),
            Some("db_read") => self.db_read(action),
            Some("db_deleted") => self.db_deleted(action),
            Some("db_edit") => self.db_edit(action),
            Some("search") => self.search(action),
            Some("edited") => self.edited(action["page"].as_str().ok_or("no page")?),
            Some("reminders") => Ok(self.reminders()),
            Some("links_to") => Ok(self.links_to(action["page"].as_str().ok_or("no page")?)),
            Some("move_page") => self.move_page(action),
            Some("move_lines") => self.move_lines(action),
            Some("put_template") => self.put_template(action),
            Some("deleted") => Ok(json!({ "pages": self.deleted(action["section"].as_str().unwrap_or(PRIVATE)) })),
            Some("put_back") => self.put_back(action["page"].as_str().ok_or("no page")?),
            Some("delete_page") => self.delete_page(action["page"].as_str().ok_or("no page")?),
            Some("prefs_read") => Ok(json!({ "resume": self.prefs.resume.unwrap_or(true), "shortcuts": self.prefs.shortcuts.unwrap_or(true) })),
            Some("star") => {
                let sb = self.sidebar(PRIVATE)?;
                sb.star(action["page"].as_str().filter(|p| unhex(p).is_some()).ok_or("no page")?, action["on"] != false, action["before"].as_str()).map_err(err)?;
                let sid = sb.id();
                self.touched.push(sid);
                Ok(json!({ "stars": self.sidebar(PRIVATE)?.starred() }))
            }
            Some("prefs") => {
                if let Some(b) = action["resume"].as_bool() { self.prefs.resume = Some(b); }
                if let Some(b) = action["shortcuts"].as_bool() { self.prefs.shortcuts = Some(b); }
                if let Some(i) = action["icon"].as_str().filter(|i| !i.is_empty() && i.len() <= 64) {
                    self.prefs.icons.retain(|x| x != i);
                    self.prefs.icons.insert(0, i.to_string());
                    self.prefs.icons.truncate(18);
                }
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }

    // why no edit is taken now, or null
    fn held(&self) -> Value {
        if self.behind() { json!(self.why_behind()) } else { Value::Null }
    }

    /// Every page there is by its title, for another app that links to them
    fn titles(&mut self) -> Value {
        let rows = self.row_names();
        json!({ "pages": self.all_nodes().into_iter().map(|(_, n, _)| json!({ "id": n.page, "title": rows.get(&n.page).unwrap_or(&n.title) })).collect::<Vec<_>>() })
    }

    // `times`: when each was changed last too, for a list in that order
    fn open(&mut self, times: bool) -> Value {
        let rows = self.row_names();
        let tree: Vec<Value> = self.all_nodes().into_iter()
            .map(|(section, n, parent)| json!({ "id": n.page, "at": unhex(&n.page).filter(|_| times).and_then(|id| self.pages.get(&id)).and_then(|d| d.ends()).map(|(v, _)| v.at), "row": rows.contains_key(&n.page), "title": rows.get(&n.page).unwrap_or(&n.title), "icon": n.icon, "own": own_icon(&n.own), "kind": n.kind, "form": form::of_rows(&n), "template": form::is_own(&n), "parent": parent, "section": section }))
            .collect();
        let stars = self.sidebars.get(PRIVATE).map(|d| d.starred()).unwrap_or_default();
        let last = if self.prefs.resume.unwrap_or(true) { self.last.clone().filter(|l| tree.iter().any(|n| n["id"] == *l)) } else { None };
        json!({ "tree": tree, "stars": stars, "last": last, "said": self.sync.said.take(), "behind": self.held(),
            "spaces": self.spaces.iter().map(|(id, title)| json!({ "id": id, "title": title })).collect::<Vec<_>>(),
            "deleted": self.sidebars.keys().map(|s| (s.clone(), json!(self.deleted(s).len()))).collect::<serde_json::Map<_, _>>(),
            "problems": self.problems(),
            "prefs": { "resume": self.prefs.resume.unwrap_or(true), "shortcuts": self.prefs.shortcuts.unwrap_or(true), "icons": self.prefs.icons } })
    }

    // `window`: the answer says as what it was `drawn`, and the window's edits
    // name that (`on`). Kept besides: the one it still shows, and the pages in
    // `keep`, whose edits have not gone yet
    fn read_for(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        if a["window"] != true { return self.read(page); }
        // (one whose lines are shown in another is not the one looked at)
        let last = self.last.clone();
        let id = unhex(page).ok_or("not a page")?;
        let keep: Vec<DocId> = a["keep"].as_array().into_iter().flatten().filter_map(|k| unhex(k.as_str()?)).collect();
        self.views.retain(|k, _| *k == id || keep.contains(k));
        let on = a["on"].as_u64();
        if let Some(v) = self.views.get_mut(&id) { v.retain(|v| on == Some(v.n)); }
        // the window may still edit the older drawing: what comes back is for its next read
        self.placed.retain(|(p, _), _| *p != id);
        let more = self.looked.get(&id) != Some(&true) && !self.at_newest(&id);
        if !more { self.give_back(&id)?; }
        let mut out = self.read(page)?;
        if more { out["more"] = json!(true); }
        let n = DRAWN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // where the person's cursor or selection is now, in the block it is in
        let at = &a["at"];
        if let (Some(b), Some(start), Some(end)) = (at["block"].as_str(), at["start"].as_u64(), at["end"].as_u64()) {
            let b = self.real(id, b);
            let lead = self.pages.get(&id).map_or(0, |d| d.blocks().iter().find(|x| x.id == b).map_or(0, table::lead));
            let was = self.views.get(&id).and_then(|v| v.iter().find(|v| Some(v.n) == on)?.doc.as_ref());
            if let (Some(was), Some(doc)) = (was, self.pages.get(&id)) {
                let to = |p: u64, ahead| doc.place(was, &b, p as usize + lead, ahead).map(|p| p.saturating_sub(lead));
                if let (Some(start), Some(end)) = (to(start, start != end), to(end, false)) { out["at"] = json!({ "start": start.min(end), "end": end }); }
            }
        }
        let views = self.views.entry(id).or_default();
        views.push(View { n, doc: None });
        out["drawn"] = json!(n);
        if a["part"] == true { self.last = last; }
        Ok(out)
    }

    // What was written in a block while another device deleted it comes back
    fn give_back(&mut self, id: &DocId) -> Result<(), String> {
        // (no change of its own before its own objects are read: `read_own_first`)
        if self.behind() { return Ok(()); }
        let Some(doc) = self.pages.get_mut(id).filter(|_| self.looked.get(id) != Some(&true)) else { return Ok(()) };
        if doc.give_back().map_err(err)? { self.touched.push(*id); }
        self.looked.insert(*id, true);
        Ok(())
    }

    // no window still edits a drawing older than the page
    fn at_newest(&self, id: &DocId) -> bool { self.views.get(id).is_none_or(|v| v.iter().all(|v| v.doc.is_none())) }

    /// Pages another device put in a page while it was deleted here stand at the
    /// top level of their section
    pub(crate) fn free_pages(&mut self) -> Result<(), String> {
        if self.behind() { return Ok(()); }
        for d in self.sidebars.values_mut() {
            let id = d.id();
            if self.looked.get(&id) == Some(&true) { continue; }
            if d.free_pages().map_err(err)? { self.touched.push(id); }
            self.looked.insert(id, true);
        }
        Ok(())
    }

    /// The same for every page the window edits as it is, or not at all
    pub(crate) fn give_all_back(&mut self) -> Result<(), String> {
        let ids: Vec<DocId> = self.looked.iter().filter(|(id, l)| !**l && self.at_newest(id)).map(|(id, _)| id).copied().collect();
        ids.iter().try_for_each(|id| self.give_back(id))
    }

    /// Before another device's change goes into a page: what the window has
    /// drawn of it stays as it is
    pub(crate) fn part(&mut self, id: &DocId) -> Result<(), String> {
        let (Some(views), Some(doc)) = (self.views.get_mut(id), self.pages.get(id)) else { return Ok(()) };
        for v in views.iter_mut().filter(|v| v.doc.is_none()) { v.doc = Some(doc.branch().map_err(err)?); }
        Ok(())
    }

    /// The page edited on the device with key `device`, and its changes come in
    /// here as from a sync: for the window's walk, which has no second device
    pub fn edited_elsewhere(&mut self, page: &str, device: DeviceKey, edits: &Value) -> Result<(), String> {
        let id = unhex(page).ok_or("not a page")?;
        let mut other = Pages::new(device);
        other.pages.insert(id, Doc::load(id, &device, &self.page_doc(page)?.snapshot().map_err(err)?).map_err(err)?);
        // it knows the same list, and the window's names for the blocks
        let same = |a: &mut Pages, b: &mut Pages| { std::mem::swap(&mut a.sidebars, &mut b.sidebars); std::mem::swap(&mut a.alias, &mut b.alias) };
        same(&mut other, self);
        let done = other.edit(&json!({ "page": page, "edits": edits }));
        same(&mut other, self);
        done?;
        let came = other.pages[&id].missing_since(&self.pages[&id].version()).map_err(err)?;
        self.part(&id)?;
        self.looked.insert(id, false);
        self.page_doc(page)?.import(&came).map_err(err)
    }

    // The window's edits are made on the page as it was drawn, and the document
    // joins them with what came since. `step`: that of an edit which names none
    fn edit_on(&mut self, page: &str, id: DocId, edits: &[Value], on: Option<u64>, step: u64) -> Result<(usize, Option<String>), String> {
        let mut view = None;
        if let Some(n) = on {
            const OLD: &str = "the page was read again since";
            let views = self.views.get_mut(&id).ok_or(OLD)?;
            views.retain(|v| v.n >= n);
            view = views.first_mut().filter(|v| v.n == n).ok_or(OLD)?.doc.take();
            if let Some(v) = &mut view {
                if !v.follow(self.pages.get(&id).ok_or(OLD)?).map_err(err)? { self.views.remove(&id); return Err(OLD.into()); }
            }
        }
        let Some(view) = view else {
            for (done, e) in edits.iter().enumerate() {
                let (did, r) = self.tracked(page, |p| p.one(page, id, e))?;
                self.page_doc(page)?.keep_step(did, Some(e["step"].as_u64().unwrap_or(step)));
                if let Err(why) = r { return Ok((done, Some(why))); }
            }
            return Ok((edits.len(), None));
        };
        let doc = self.pages.insert(id, view).ok_or("no such page")?;
        let (mut out, mut steps) = ((edits.len(), None), vec![]);
        for (done, e) in edits.iter().enumerate() {
            let r = self.tracked(page, |p| p.one(page, id, e)).and_then(|(did, r)| {
                steps.push((did, e["step"].as_u64().unwrap_or(step)));
                r
            });
            if let Err(why) = r { out = (done, Some(why)); break; }
        }
        let view = self.pages.insert(id, doc).ok_or("no such page")?;
        let main = self.pages.get_mut(&id).ok_or("no such page")?;
        // the person may have deleted what came since, or written where another device deleted
        self.looked.insert(id, false);
        let mut same = main.follow(&view).map_err(err)?;
        for (did, step) in steps { main.keep_step(did, Some(step)); }
        let views = self.views.entry(id).or_default();
        for v in views.iter_mut().skip(1) { if let Some(d) = &mut v.doc { same &= d.follow(&view).map_err(err)?; } }
        if let Some(v) = views.first_mut() { v.doc = Some(view); }
        if !same { return Err("the page could not take the change".into()); }
        Ok(out)
    }

    // What `f` changes in a page, and what takes that back
    fn tracked<T>(&mut self, page: &str, f: impl FnOnce(&mut Pages) -> T) -> Result<(Tracked, T), String> {
        self.page_doc(page)?.track_undo();
        let r = f(self);
        Ok((self.page_doc(page)?.tracked(), r))
    }

    /// Takes back the last step this device made in the page (or, with `undo`
    /// false, makes it again); what others wrote stays. `at`: where to show it
    fn back(&mut self, a: &Value, undo: bool) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        let id = unhex(page).ok_or("not a page")?;
        // whether a page came back or went, for the window's list
        let mut pages = false;
        let u = loop {
            let d = self.page_doc(page)?;
            let done = if undo { d.undo() } else { d.redo() };
            // (one that failed may have changed something all the same)
            self.touched.push(id);
            let Some(u) = done.map_err(err)? else { return Ok(json!({ "did": false })) };
            let mut did = u.at.is_some() || u.other.is_empty();
            for (what, was, now) in &u.other {
                // a page inside this one, deleted by its line: from Deleted, or there again
                if let Some(sub) = what.strip_prefix(lines::GONE) {
                    let here = self.find(sub).is_some();
                    if here == was.is_empty() { continue; }
                    if here { self.delete_page(sub)?; } else { self.put_back(sub)?; }
                    (did, pages) = (true, true);
                    continue;
                }
                let (section, node) = self.find(page).ok_or("no such page")?;
                // changed by another device since: theirs stays
                let none = String::new();
                if (match what.as_str() { "title" => &node.title, "own" => &node.own, "icon" => &node.icon, look => node.look.get(look).unwrap_or(&none) }) != now { continue; }
                let sb = self.sidebar(&section)?;
                sb.set_page(&node.id, what, was).map_err(err)?;
                let sid = sb.id();
                self.touched.push(sid);
                if what == "title" { self.name_row(page, was)?; }
                did = true;
            }
            // nothing left of that one: the one before it
            if did { break u; }
        };
        let blocks = self.page_doc(page)?.blocks();
        let at = u.at.map(|(b, at)| {
            let at = at.saturating_sub(blocks.iter().find(|x| x.id == b).map_or(0, table::lead));
            // by the name the window knows it by
            let line = self.pages.get(&id).and_then(|d| d.blocks().iter().find(|x| x.id == b).and_then(lines::target).map(|p| format!("{}{p}", lines::ID)));
            let b = line.unwrap_or_else(|| self.known_as(&id, &b));
            json!({ "block": b, "start": at, "end": at })
        });
        Ok(json!({ "did": true, "at": at, "pages": pages }))
    }

    // a line by the name the window knows it by: one it made keeps the name it gave it
    pub(crate) fn known_as(&self, page: &DocId, block: &str) -> String {
        self.alias.iter().find(|((p, _), real)| p == page && *real == block).map_or(block, |((_, k), _)| k).to_string()
    }

    fn read(&mut self, page: &str) -> Result<Value, String> {
        let (_, node) = self.find(page).ok_or("no such page")?;
        let id = unhex(page).ok_or("not a page")?;
        let blocks = self.shown(page)?;
        // the window's own ids stay what it knows them by
        let back: HashMap<&String, &String> = self.alias.iter().filter(|((p, _), _)| *p == id).map(|((_, k), v)| (v, k)).collect();
        let named = |b: &mut Value| if let Some(k) = b["id"].as_str().and_then(|i| back.get(&i.to_string())) { b["id"] = json!(k); };
        let blocks = blocks.into_iter().map(|mut b| {
            named(&mut b);
            if let Some(rows) = b.pointer_mut("/table/rows").and_then(Value::as_array_mut) {
                for c in rows.iter_mut().filter_map(|r| r["cells"].as_array_mut()).flatten() { named(c); }
            }
            b
        }).collect::<Vec<_>>();
        let mut blocks = blocks;
        for b in blocks.iter_mut() { self.synced_shown(b); }
        self.last = Some(page.to_string());
        let mut out = json!({ "title": node.title, "icon": node.icon, "own": own_icon(&node.own), "look": look::shown(&node.look), "blocks": blocks });
        if let Some(db) = self.form_of(page) { out["form"] = json!({ "db": db }); }
        if let Some((db, row)) = self.row_of(page) {
            out["title"] = json!(self.row_names().get(page));
            out["row"] = json!({ "db": db, "id": row });
        }
        Ok(out)
    }

    fn add_page(&mut self, a: &Value) -> Result<Value, String> {
        let mut id = [0u8; 16];
        getrandom::getrandom(&mut id).map_err(err)?;
        self.add_page_as(id, a)
    }

    fn add_page_as(&mut self, id: DocId, a: &Value) -> Result<Value, String> {
        let section = a["section"].as_str().unwrap_or(PRIVATE).to_string();
        let parent = a["parent"].as_str().map(str::to_string);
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

    // the page's title and lines as a file has them
    fn exports(&mut self, a: &Value) -> Result<(String, Vec<Value>), String> {
        let page = a["page"].as_str().ok_or("no page")?;
        // a database is its table, all of it
        let (_, node) = self.find(page).ok_or("no such page")?;
        if node.kind == "database" { return Ok((node.title, self.rows_as_table(page)?.split_off(1))); }
        let read = self.read(page)?;
        let title = read["title"].as_str().unwrap_or_default().to_string();
        let mut blocks = read["blocks"].as_array().cloned().unwrap_or_default();
        if a["comments"] == true { self.with_comments(page, &mut blocks)?; }
        // the pages inside it, each below its own title, in the sidebar's order
        if a["inside"] == true {
            let (_, node) = self.find(page).ok_or("no such page")?;
            self.inside(&node, a["comments"] == true, &mut blocks)?;
            // reading those is not looking at them
            self.last = Some(page.to_string());
        }
        blocks = self.synced_whole(blocks, &mut vec![])?;
        // a table that stands in the page is one there too
        let mut at = 0;
        while at < blocks.len() {
            let Some(p) = blocks[at]["page"].as_str().filter(|_| blocks[at]["inline"] == true).map(str::to_string) else { at += 1; continue };
            let shown = self.rows_as_table(&p)?;
            at += shown.len();
            blocks.splice(at - shown.len()..at - shown.len() + 1, shown);
        }
        self.last = Some(page.to_string());
        // a page inside it goes by its name
        for b in blocks.iter_mut().filter(|b| b["type"] == LINE) {
            let title = b["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled");
            let name = format!("{} {title}", b["icon"].as_str().unwrap_or_default());
            let mut line = json!({ "type": "text", "text": name.trim(), "said": b["said"] });
            // (among all pages in one file it leads to that page's own: whole.rs)
            if let (Some(mark), Some(to)) = (a["mark"].as_str(), b["page"].as_str()) { line["spans"] = json!([{ "text": name.trim(), "marks": [], "href": format!("{mark}p{to}") }]); }
            *b = line;
        }
        for b in blocks.iter_mut() {
            if let Some(key) = crate::pages_pictures::of(b) { b["picture"] = json!(key); }
        }
        // a file put into it by its own
        for b in blocks.iter_mut() {
            if a["mark"].is_string() && b["name"].as_str().is_some_and(|n| file_parts(n).is_some()) { b["stored"] = b["name"].clone(); }
            if let Some(name) = b["name"].as_str().filter(|n| file_parts(n).is_some()).map(|n| file_name(n).to_string()) { b["name"] = json!(name); }
        }
        Ok((title, blocks))
    }

    // what a PDF of the page needs drawn, for the window to draw (pages_pdf.rs), and
    // the pictures in the page, which it gives along (pages_pictures.rs)
    fn export_signs(&mut self, a: &Value) -> Result<Value, String> {
        let (title, mut blocks) = self.exports(a)?;
        let web = a["format"] == "html";
        let pictures = crate::pages_pictures::wanted(&blocks, web);
        if web { return Ok(json!({ "signs": [], "pictures": pictures, "devices": comments::devices(&blocks) })); }
        let own = own_emoji(&mut blocks);
        let signs = crate::pages_pdf::signs(&title, &blocks, &own).into_iter();
        Ok(json!({ "signs": signs.map(|(s, bold)| if own.iter().any(|o| o.0 == s) { json!({ "file": s, "bold": bold }) } else { json!({ "text": s, "bold": bold }) }).collect::<Vec<_>>(), "pictures": pictures }))
    }

    fn export(&mut self, a: &Value) -> Result<Value, String> {
        if a["format"] == "csv" {
            let page = a["page"].as_str().ok_or("no page")?;
            let (_, node) = self.find(page).ok_or("no such page")?;
            if node.kind != "database" { return Err("only a table is exported as csv".into()); }
            return Ok(json!({ "name": export_name(&node.title, Some("csv"))?, "text": import::written(&self.rows_as_table(page)?[1]) }));
        }
        let (title, mut blocks) = self.exports(a)?;
        let name = export_name(&title, a["format"].as_str())?;
        let pictures = crate::pages_pictures::given(&a["pictures"])?;
        if let Some(mark) = a["mark"].as_str().filter(|m| unhex(m).is_some()) {
            let web = a["format"] == "html";
            let (files, photos) = crate::pages_pictures::beside(&mut blocks, mark, web);
            let text = if web { crate::pages_md::export_html(&title, &blocks) } else { crate::pages_md::export_markdown(&title, &blocks) };
            return Ok(json!({ "name": name, "text": text, "files": files, "photos": photos }));
        }
        comments::named(&mut blocks, &a["names"]);
        Ok(match a["format"].as_str() {
            // a PDF is bytes: it goes as base64, the name saying so
            Some("pdf") => {
                use base64::Engine;
                use base64::engine::general_purpose::STANDARD;
                let own = own_emoji(&mut blocks);
                let mut signs = crate::pages_pdf::Signs::default();
                for s in a["signs"].as_array().into_iter().flatten() {
                    let (Some(what), Some(jpeg)) = (s["file"].as_str().or(s["text"].as_str()), s["jpeg"].as_str()) else { continue };
                    signs.put(what, s["bold"] == true, STANDARD.decode(jpeg).map_err(|e| format!("a drawn sign: {e}"))?);
                }
                for (key, bytes) in pictures { signs.picture(&key, bytes); }
                json!({ "name": name, "base64": STANDARD.encode(crate::pages_pdf::export_pdf(&title, &blocks, &crate::pages_pdf::With { own: &own, signs: &signs })) })
            }
            Some("html") => {
                crate::pages_pictures::put(&mut blocks, &pictures);
                json!({ "name": name, "text": crate::pages_md::export_html(&title, &blocks) })
            }
            _ => json!({ "name": name, "text": crate::pages_md::export_markdown(&title, &blocks) }),
        })
    }

    fn inside(&mut self, node: &PageNode, comments: bool, out: &mut Vec<Value>) -> Result<(), String> {
        for n in &node.children {
            // a table that stands in its page is there already
            if out.iter().any(|b| b["inline"] == true && b["page"] == n.page) { self.inside(n, comments, out)?; continue; }
            let title = if n.title.is_empty() { "Untitled" } else { &n.title };
            out.push(json!({ "type": "divider", "text": "" }));
            out.push(json!({ "type": "h1", "text": title }));
            if n.kind == "database" { self.rows_as_lines(&n.page, out)?; } else {
                let mut lines = self.read(&n.page)?["blocks"].as_array().cloned().unwrap_or_default();
                if comments { self.with_comments(&n.page, &mut lines)?; }
                out.extend(lines);
            }
            self.inside(n, comments, out)?;
        }
        Ok(())
    }

    // a table in a document that has none: a line for each row, what is in it named
    // a database as a table of words, below its title
    fn rows_as_table(&mut self, page: &str) -> Result<Vec<Value>, String> {
        let t = self.handle(&json!({ "do": "db_read", "page": page }))?;
        // (as the person ordered them in the first view)
        let mut columns = t["columns"].as_array().cloned().unwrap_or_default();
        let order: Vec<&Value> = t["views"][0]["order"].as_array().into_iter().flatten().collect();
        columns.sort_by_key(|c| if c["id"] == "name" { 0 } else { order.iter().position(|o| **o == c["id"]).map_or(usize::MAX, |i| i + 1) });
        let row = |of: &dyn Fn(&Value) -> String| json!({ "cells": columns.iter().map(|c| json!({ "text": of(c) })).collect::<Vec<_>>() });
        let mut rows = vec![row(&|c| c["name"].as_str().unwrap_or_default().to_string())];
        rows.extend(t["rows"].as_array().into_iter().flatten().map(|r| row(&|c| {
            let id = c["id"].as_str().unwrap_or_default();
            db::said(&r["cells"][id], &t["options"][id]).unwrap_or_default()
        })));
        let cols: Vec<&Value> = columns.iter().map(|c| &c["id"]).collect();
        let title = t["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled");
        Ok(vec![json!({ "type": "h3", "text": title }), json!({ "type": "table", "text": "", "table": { "header": true, "side": false, "cols": cols, "rows": rows } })])
    }

    fn rows_as_lines(&mut self, page: &str, out: &mut Vec<Value>) -> Result<(), String> {
        let t = self.handle(&json!({ "do": "db_read", "page": page }))?;
        let columns = t["columns"].as_array().cloned().unwrap_or_default();
        for row in t["rows"].as_array().into_iter().flatten() {
            let said: Vec<String> = columns.iter().filter_map(|c| {
                let id = c["id"].as_str()?;
                let v = db::said(&row["cells"][id], &t["options"][id])?;
                Some(if c["id"] == "name" { v } else { format!("{}: {v}", c["name"].as_str().unwrap_or_default()) })
            }).collect();
            out.push(json!({ "type": "bullet", "text": if said.is_empty() { "Untitled".to_string() } else { said.join(", ") } }));
        }
        Ok(())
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
            for k in ["name", "size", "language"] { if !b[k].is_null() { d.set_block_prop(&bid, k, &b[k]).map_err(err)?; } }
        }
        self.touched.push(id);
        Ok(())
    }

    /// A Markdown text made into a new page
    fn import(&mut self, a: &Value) -> Result<Value, String> {
        let text = a["markdown"].as_str().ok_or("no text")?;
        // a file by its name: a table, a web page or Markdown
        let name = a["name"].as_str().unwrap_or_default();
        let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, e.to_lowercase()));
        if end == "csv" {
            let mut id = [0u8; 16];
            getrandom::getrandom(&mut id).map_err(err)?;
            return self.import_table(&hex(&id), a["section"].as_str().unwrap_or(PRIVATE), a["parent"].as_str(), &clean_name(stem), text, false);
        }
        let web = matches!(end.as_str(), "html" | "htm");
        let (mut title, blocks) = if web { crate::pages_md::import_html(text) } else { crate::pages_md::import_markdown(text)? };
        if title.is_empty() { title = clean_name(stem); }
        // its pictures are kept for the page before it is there: the window asks again with both
        let mut id = [0u8; 16];
        match a["page"].as_str() { Some(p) => id = unhex(p).ok_or("not a page")?, None => getrandom::getrandom(&mut id).map_err(err)? }
        let page = hex(&id);
        let found = crate::pages_md::found(text, if web { ".html" } else { "" });
        if !found.is_empty() && !a["files"].is_object() { return Ok(json!({ "id": page, "wants": found })); }
        if self.every_page().iter().any(|(p, _)| *p == page) { return Err("that page is there already".into()); }
        self.add_page_as(id, &json!({ "section": a["section"], "parent": a["parent"] }))?;
        self.set_title_of(&page, &title)?;
        self.fill(&page, &crate::pages_md::placed(blocks, &found, &a["files"]))?;
        Ok(json!({ "id": page }))
    }

    /// A page's past: where it can be looked at, newest first, edits made
    /// within five minutes of each other by one device counted as one. The page
    /// before a version was put back is always a time of its own
    fn history(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let d = self.page_doc(&page)?;
        let (all, mine) = (d.history().map_err(err)?, d.peer());
        let apart = d.rewritten(&all);
        let mut out: Vec<Value> = vec![];
        let mut last: Option<(u64, i64)> = None;
        for v in all.iter() {
            let same = last.is_some_and(|(peer, at)| peer == v.peer && (at - v.at).abs() <= 300) && !apart.contains(&(v.peer, v.counter));
            if same {
                if let Some(g) = out.last_mut() { g["count"] = json!(g["count"].as_u64().unwrap_or(1) + 1); }
            } else {
                out.push(json!({ "peer": v.peer, "counter": v.counter, "at": v.at, "count": 1, "mine": v.peer == mine }));
            }
            last = Some((v.peer, v.at));
        }
        let written = self.written(&page)?;
        Ok(json!({ "versions": out.into_iter().take(200).collect::<Vec<_>>(), "written": written }))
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
        let old = d.blocks_at(&v).map_err(err)?;
        if !restore { return Ok(json!({ "blocks": self.named(&old) })); }
        // made on the page as it is here: the window reads it again
        self.views.remove(&unhex(&page).ok_or("not a page")?);
        let d = self.page_doc(&page)?;
        d.track_undo();
        for b in d.blocks() { d.delete_block(&b.id).map_err(err)?; }
        copy::write(d, &old, None, |p| Some(p.to_string()))?;
        let did = d.tracked();
        d.keep_step(did, None);
        self.touched.push(unhex(&page).ok_or("not a page")?);
        // the window's block ids no longer mean anything here
        self.alias.retain(|(p, _), _| *p != unhex(&page).unwrap_or_default());
        Ok(json!({ "ok": true }))
    }

    // the pages of the person's own section, by id, with their titles
    pub(crate) fn own(&self) -> Vec<(String, String)> {
        self.all_nodes().into_iter().filter(|(s, ..)| s == PRIVATE).map(|(_, n, _)| (n.page, n.title)).collect()
    }

    // a page's words, a block to a line
    pub(crate) fn words_of(&self, page: &str) -> Option<String> {
        Some(self.pages.get(&unhex(page)?)?.blocks().iter().flat_map(table::words).collect::<Vec<_>>().join("\n"))
    }

    /// Pages whose title or text holds every word of the query, titles first,
    /// each with a short piece of the text around the first hit
    /// Words in quotes stand together, in one line. `titles`: only in those. `since`:
    /// changed at or after it. `sort`: "changed" or "made", the newest first
    fn search(&mut self, a: &Value) -> Result<Value, String> {
        let query = a["query"].as_str().ok_or("no query")?;
        if query.chars().count() > 200 { return Err("that search is too long".into()); }
        let terms = terms(query);
        if terms.is_empty() { return Ok(json!({ "hits": [] })); }
        let (titles, since, sort) = (a["titles"] == true, a["since"].as_i64(), a["sort"].as_str());
        let mut hits: Vec<((bool, i64), Value)> = vec![];
        for (section, n, _) in self.all_nodes() {
            let title = n.title.to_lowercase();
            let in_title = terms.iter().all(|t| title.contains(t.as_str()));
            if titles && !in_title { continue; }
            let d = unhex(&n.page).and_then(|id| self.pages.get(&id));
            let body: Vec<String> = d.map(|d| d.blocks().iter().flat_map(table::words).collect()).unwrap_or_default();
            let low: Vec<String> = body.iter().map(|t| t.to_lowercase()).collect();
            if !terms.iter().all(|t| title.contains(t.as_str()) || low.iter().any(|l| l.contains(t.as_str()))) { continue; }
            let ends = d.and_then(|d| d.ends());
            let (at, made) = ends.map_or((0, 0), |(v, made)| (v.at, made));
            if since.is_some_and(|s| at < s) { continue; }
            let snippet = low.iter().position(|t| t.contains(terms[0].as_str())).map(|i| snippet(&body[i], &terms[0])).unwrap_or_default();
            let by = match sort { Some("changed") => at, Some("made") => made, _ => 0 };
            hits.push(((sort.is_none() && in_title, by), json!({ "id": n.page, "title": n.title, "section": section, "snippet": snippet, "at": at, "made": made })));
        }
        hits.sort_by_key(|(k, _)| std::cmp::Reverse(*k));
        Ok(json!({ "hits": hits.into_iter().take(50).map(|(_, h)| h).collect::<Vec<_>>() }))
    }

    /// When a page was changed last, and on which device
    fn edited(&mut self, page: &str) -> Result<Value, String> {
        if self.find(page).is_none() { return Err("no such page".into()); }
        let d = self.page_doc(page)?;
        Ok(d.ends().map_or(Value::Null, |(v, made)| json!({ "peer": v.peer, "at": v.at, "made": made, "mine": v.peer == d.peer() })))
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

    // every page of every section, deleted ones too, and its kind
    fn every_page(&self) -> Vec<(String, String)> {
        self.sidebars.values().flat_map(|d| d.every_page()).collect()
    }

    // the pages deleted in a section, the last one first
    fn deleted(&self, section: &str) -> Vec<Value> {
        let mut gone = self.sidebars.get(section).map(|d| d.deleted_pages()).unwrap_or_default();
        gone.sort_by_key(|g| std::cmp::Reverse(g.at));
        // (a row's page may stand there twice, and one of the two be deleted)
        let on: std::collections::HashSet<String> = if gone.iter().any(|g| g.kind == rows::ROW) { self.all_nodes().into_iter().map(|(_, n, _)| n.page).collect() } else { Default::default() };
        let mut seen = std::collections::HashSet::new();
        gone.retain(|g| g.kind != rows::ROW || (!on.contains(&g.page) && seen.insert(g.page.clone())));
        gone.iter().map(|g| json!({ "id": g.page, "title": g.title, "icon": g.icon, "own": own_icon(&g.own), "kind": g.kind, "at": g.at, "inside": g.inside })).collect()
    }

    fn put_back(&mut self, page: &str) -> Result<Value, String> {
        self.restore_page(page)?;
        let lost = self.row_back(page)?;
        Ok(json!({ "ok": true, "lost": lost }))
    }

    fn restore_page(&mut self, page: &str) -> Result<(), String> {
        // back already, and pressed again as the disk had refused it: kept now
        if self.find(page).is_some() { return Ok(()); }
        let sb = self.sidebars.values_mut().find(|d| d.deleted_pages().iter().any(|g| g.page == page)).ok_or("no such page")?;
        sb.put_back(page).map_err(err)?;
        let sid = sb.id();
        self.touched.push(sid);
        Ok(())
    }

    fn delete_page(&mut self, page: &str) -> Result<Value, String> {
        // a row's page goes with its row
        if let Some((db, row)) = self.row_of(page) {
            return self.db_edit(&json!({ "page": db, "edits": [{ "do": "delete_row", "row": row }] }));
        }
        if self.find(page).is_none() { return Err("no such page".into()); }
        self.remove_page(page)?;
        Ok(json!({ "ok": true }))
    }

    // (a row's page may stand there twice)
    fn remove_page(&mut self, page: &str) -> Result<(), String> {
        while let Some((section, node)) = self.find(page) {
            let sb = self.sidebar(&section)?;
            sb.delete_page(&node.id).map_err(err)?;
            let sid = sb.id();
            self.touched.push(sid);
        }
        Ok(())
    }

    // Text the app has no place for goes into a block of its own, where its
    // block is or was, else at the end: what the page has not yet. The keys that
    // follow, until the window reads the page, go on in that block
    fn put_down(&mut self, page: &str, id: DocId, e: &Value) -> Result<(), String> {
        let (block, text) = (e["block"].as_str().ok_or("no block")?, e["text"].as_str().ok_or("no text")?);
        let key = (id, block.to_string());
        let (real, placed) = (self.real(id, block), self.placed.get(&key).cloned());
        let d = self.page_doc(page)?;
        // deleted since: another
        let placed = placed.filter(|p| table::find(&d.blocks(), p).is_some());
        let (parent, i, text) = match d.behind(&real) {
            Some((parent, i, has)) => (parent, i, diff(&has, text).2),
            None => (None, usize::MAX, text.to_string()),
        };
        let into = match placed {
            Some(b) => b,
            None if text.is_empty() => return Ok(()),
            None => d.add_block(parent.as_deref(), i, "text").map_err(err)?,
        };
        let has = table::find(&d.blocks(), &into).map(plain).unwrap_or_default();
        let (at, del, ins) = diff(&has, &text);
        d.splice(&into, at, del, &ins).map_err(err)?;
        self.placed.insert(key, into);
        Ok(())
    }

    fn edit(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let edits = a["edits"].as_array().ok_or("no edits")?;
        if edits.len() > MAX_EDITS { return Err("too many edits".into()); }
        let id = unhex(&page).ok_or("not a page")?;
        let each = a["each"] == true;
        let mut out = json!({ "ok": true });
        let mut done = 0;
        // the edits of one command are one step, but for those that say of which they are
        let step = STEP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        while done < edits.len() {
            let (n, why) = match self.edit_on(&page, id, &edits[done..], a["on"].as_u64(), step) {
                Err(why) if each => (0, Some(why)),
                r => r?,
            };
            done += n;
            let Some(why) = why else { break };
            if !each { return Err(why); }
            if edits[done]["do"] == "set_text" && {
                let (did, r) = self.tracked(&page, |p| p.put_down(&page, id, &edits[done]))?;
                self.page_doc(&page)?.keep_step(did, Some(edits[done]["step"].as_u64().unwrap_or(step)));
                r.is_ok()
            } {
                done += 1;
                out["put"] = json!(true);
                continue;
            }
            // `each`: the window hears which one was refused; those before it are in
            out = json!({ "why": why });
            break;
        }
        self.touched.push(id);
        out["done"] = json!(done);
        Ok(out)
    }

    fn one(&mut self, page: &str, id: DocId, e: &Value) -> Result<(), String> {
        let s = |k: &str| e[k].as_str().ok_or_else(|| format!("no {k}"));
        let text_ok = |t: &str| if t.len() > MAX_TEXT { Err("too long".to_string()) } else { Ok(()) };
        let text_of = |p: &mut Pages, b: &str| if Self::line_of(b).is_some() { Err("a page's line has no words of its own".to_string()) } else if b.contains('/') { p.text_of(page, id, b) } else { p.block(page, id, b) };
        match e["do"].as_str() {
            Some("set_title") => {
                let t = s("title")?;
                text_ok(t)?;
                let (section, node) = self.find(page).ok_or("no such page")?;
                let sb = self.sidebar(&section)?;
                sb.set_page(&node.id, "title", t).map_err(err)?;
                let sid = sb.id();
                self.touched.push(sid);
                self.page_doc(page)?.track_other("title", &node.title, t);
                self.name_row(page, t)?;
            }
            Some("set_icon") => {
                // one emoji or a few characters, never markup-sized; or `own`, the page's copy
                // of one of the person's own emoji, beside the icon it has, which stays
                let own = e["own"].as_str();
                let (section, node) = self.find(page).ok_or("no such page")?;
                let i = if own.is_some() { &node.icon } else { s("icon")? };
                if !an_icon(i) || own.is_some_and(|o| !files::a_picture(o)) { return Err("not an icon".into()); }
                let own = own.unwrap_or_default();
                let sb = self.sidebar(&section)?;
                if *i != node.icon { sb.set_page(&node.id, "icon", i).map_err(err)?; }
                if own != node.own { sb.set_page(&node.id, "own", own).map_err(err)?; }
                let sid = sb.id();
                self.touched.push(sid);
                let d = self.page_doc(page)?;
                d.track_other("own", &node.own, own);
                d.track_other("icon", &node.icon, i);
            }
            Some("set_look") => {
                let (key, v) = (s("key")?, s("value")?);
                if !look::fits(key, v) { return Err("not a look of a page".into()); }
                let (section, node) = self.find(page).ok_or("no such page")?;
                let was = node.look.get(key).cloned().unwrap_or_default();
                let sb = self.sidebar(&section)?;
                if was != v { sb.set_page(&node.id, key, v).map_err(err)?; }
                let sid = sb.id();
                self.touched.push(sid);
                // (a lock is no step to take back: nothing else can be done until it is off)
                if key != "lock" { self.page_doc(page)?.track_other(key, &was, v); }
            }
            Some("set_text") => {
                let t = s("text")?;
                text_ok(t)?;
                let b = text_of(self, s("block")?)?;
                let d = self.page_doc(page)?;
                let (old, lead) = table::find(&d.blocks(), &b).map(|b| (plain(b), table::lead(b))).ok_or("no such block")?;
                let (at, del, ins) = diff(if lead > 0 { &old[table::NOTE.len()..] } else { &old }, t);
                d.splice(&b, at + lead, del, &ins).map_err(err)?;
            }
            Some("mark") => {
                let key = s("key")?;
                let on = e["on"].as_bool().unwrap_or(true);
                let value = match e["value"].as_str() {
                    None if MARKS.contains(&key) => json!(on),
                    None if !on && VALUED.contains(&key) => Value::Null,
                    Some(v) if on && fits(key, v) => json!(v),
                    _ => return Err("not a mark".into()),
                };
                let (start, end) = (e["start"].as_u64().ok_or("no start")? as usize, e["end"].as_u64().ok_or("no end")? as usize);
                if start > end { return Err("a range runs forward".into()); }
                let b = text_of(self, s("block")?)?;
                let d = self.page_doc(page)?;
                let lead = d.blocks().iter().find(|x| x.id == b).map_or(0, table::lead);
                d.mark(&b, start + lead, end + lead, key, &value).map_err(err)?;
                if let (own::EMOJI, Some(path)) = (key, value.as_str()) {
                    let text = table::find(&d.blocks(), &b).map(plain).unwrap_or_default();
                    let words: Vec<u16> = text.encode_utf16().skip(start + lead).take(end - start).collect();
                    own::named(d, &String::from_utf16_lossy(&words), path)?;
                }
            }
            Some("link") => {
                let (start, end) = (e["start"].as_u64().ok_or("no start")? as usize, e["end"].as_u64().ok_or("no end")? as usize);
                let b = text_of(self, s("block")?)?;
                self.link(page, &b, start, end, s("page")?, e["line"].as_str())?;
            }
            Some("set_type") => {
                let b = text_of(self, s("block")?)?;
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                self.page_doc(page)?.set_block_type(&b, kind).map_err(err)?;
            }
            Some("set_prop") => {
                let key = s("key")?;
                // (a page's line can stand deeper too)
                if key == "inline" && (!e["value"].is_boolean() || Self::line_of(s("block")?).is_none()) { return Err("only a page's line stands open".into()); }
                let b = if matches!(key, "depth" | "column" | "inline" | COLWIDTH) { self.block(page, id, s("block")?)? } else { text_of(self, s("block")?)? };
                if key == "depth" && e["value"].as_u64().is_none_or(|d| d > DEEPEST) { return Err("not a depth".into()); }
                if key == "column" && !e["value"].is_null() && !e["value"].as_u64().is_some_and(|n| (1..=COLUMNS).contains(&n)) { return Err("not a column".into()); }
                if key == COLWIDTH && !e["value"].is_null() && !e["value"].as_u64().is_some_and(|n| WIDTHS.contains(&n)) { return Err("not a column's width".into()); }
                if matches!(key, "header" | "side") && !e["value"].is_boolean() { return Err("on or off".into()); }
                if !["checked", "language", "name", "namespace", "photo", "size", "header", "side", "icon", "tone", "depth", "column", COLWIDTH, "inline", pictures::WIDTH, pictures::ALIGN, pictures::CAPTION, pictures::ALT, button::BUTTON, web::PREVIEW, shown::SHOWN, synced::SYNCED].contains(&key) { return Err("unknown property".into()); }
                let of = |ok: fn(&str) -> bool| e["value"].is_null() || e["value"].as_str().is_some_and(ok);
                if (key == "icon" && !of(an_icon)) || (key == "tone" && !of(|t| TONES.contains(&t))) { return Err("not an icon or a colour".into()); }
                if key == "language" && !of(pictures::a_language) { return Err("not a language".into()); }
                if !pictures::fits(key, &e["value"]) { return Err("not how a picture stands".into()); }
                if key == button::BUTTON && !of(button::may) { return Err("not a button's lines".into()); }
                if key == web::PREVIEW && !of(web::may) { return Err("not what a page says".into()); }
                if key == shown::SHOWN && !of(shown::may) { return Err("not a view".into()); }
                if key == synced::SYNCED && !of(synced::may) { return Err("not a synced block".into()); }
                let value = if key == synced::SYNCED { self.synced_as(page, &e["value"])? } else { e["value"].clone() };
                // one value goes in one object
                if e["value"].to_string().len() > MAX_TEXT { return Err("too long".into()); }
                // a file's name and where it is: short text, nothing else
                if matches!(key, "name" | "namespace" | "photo") && e["value"].as_str().is_none_or(|v| v.len() > 1_000) && !e["value"].is_null() {
                    return Err("a name is text".into());
                }
                if key == "size" && !e["value"].is_u64() { return Err("a size is a number".into()); }
                self.page_doc(page)?.set_block_prop(&b, key, &value).map_err(err)?;
            }
            Some("add_block") => {
                let after = e["after"].as_str().map(|x| self.block(page, id, x)).transpose()?;
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let d = self.page_doc(page)?;
                let at = after.and_then(|a| d.blocks().iter().position(|x| x.id == a)).map_or(0, |i| i + 1);
                let new = d.add_block(None, at, kind).map_err(err)?;
                self.alias.insert((id, s("new")?.to_string()), new);
            }
            Some("split") => {
                let b = text_of(self, s("block")?)?;
                let kind = s("type")?;
                if !KINDS.contains(&kind) { return Err("unknown block type".into()); }
                let at = e["at"].as_u64().ok_or("no at")? as usize;
                let d = self.page_doc(page)?;
                let blocks = d.blocks();
                let i = blocks.iter().position(|x| x.id == b).ok_or("no such block")?;
                let len = utf16(&plain(&blocks[i]));
                let at = (at + table::lead(&blocks[i])).min(len);
                let tail = words::part(&blocks[i].text, at, len);
                let new = d.add_block(None, i + 1, kind).map_err(err)?;
                words::put(d, &new, 0, &tail)?;
                d.splice(&b, at, len - at, "").map_err(err)?;
                self.alias.insert((id, s("new")?.to_string()), new);
            }
            Some("merge") => {
                let b = text_of(self, s("block")?)?;
                let into = text_of(self, s("into")?)?;
                let d = self.page_doc(page)?;
                let blocks = d.blocks();
                let text = blocks.iter().find(|x| x.id == b).map(|x| x.text.clone()).ok_or("no such block")?;
                let end = blocks.iter().find(|x| x.id == into).map(|x| utf16(&plain(x))).ok_or("no such block")?;
                words::put(d, &into, end, &text)?;
                d.delete_block(&b).map_err(err)?;
            }
            Some("move_block") => self.move_block(page, id, s("block")?, e["after"].as_str())?,
            // lines as they are, once more, behind `after`: a page inside is not among them
            Some("copy_blocks") => {
                let names = |k: &str| e[k].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()).ok_or_else(|| format!("no {k}"));
                let (from, new) = (names("blocks")?, names("new")?);
                if from.is_empty() || from.len() != new.len() { return Err("a new name for each line".into()); }
                let mut after = self.block(page, id, s("after")?)?;
                for (b, new) in from.iter().zip(new) {
                    if Self::line_of(b).is_some() { continue; }
                    let b = self.block(page, id, b)?;
                    let d = self.page_doc(page)?;
                    let blocks = d.blocks();
                    let one = blocks.iter().find(|x| x.id == b).ok_or("no such block")?.clone();
                    copy::write(d, &[one], None, |p| Some(p.to_string()))?;
                    let made = d.blocks().last().ok_or("no such block")?.id.clone();
                    let at = d.blocks().iter().position(|x| x.id == after).ok_or("no such block")? + 1;
                    if at < d.blocks().len() - 1 { d.move_block(&made, None, at).map_err(err)?; }
                    self.alias.insert((id, new), made.clone());
                    after = made;
                }
            }
            Some("keep_lines") => self.keep_lines(page, id, e)?,
            Some("delete_block") if Self::line_of(s("block")?).is_some() => self.delete_line(page, Self::line_of(s("block")?).unwrap_or_default())?,
            Some("delete_block") => {
                let b = text_of(self, s("block")?)?;
                self.page_doc(page)?.delete_block(&b).map_err(err)?;
            }
            Some("add_table" | "add_row" | "add_col" | "delete_row" | "delete_col" | "move_row" | "move_col" | "fill") => {
                let (b, mut e) = (text_of(self, s("block")?)?, e.clone());
                for k in ["of", "by"] { if let Some(x) = e[k].as_str() { e[k] = json!(self.real(id, x)); } }
                // (a cell pasted into may not be made yet)
                if e["do"] == "fill" { e["of"] = json!(self.text_of(page, id, s("of")?)?); }
                table::edit(self.page_doc(page)?, &e, &b)?;
            }
            _ => return Err("unknown edit".into()),
        }
        Ok(())
    }

    // the block a window writes in; a table's cell may not be made yet
    fn text_of(&mut self, page: &str, id: DocId, block: &str) -> Result<String, String> {
        let real = self.real(id, block);
        if !block.contains('/') { return Ok(real); }
        let d = self.page_doc(page)?;
        // (one made and since undone is made again)
        if real != block && table::find(&d.blocks(), &real).is_some() { return Ok(real); }
        let new = table::cell(d, block)?;
        self.alias.insert((id, block.to_string()), new.clone());
        Ok(new)
    }
}

// The person's own emoji in these lines, (file, name), each a character of its
// own in the text from here on (pages_pdf.rs, OWN)
fn own_emoji(blocks: &mut [Value]) -> Vec<(String, String)> {
    fn one(b: &mut Value, own: &mut Vec<(String, String)>) {
        for r in b["table"]["rows"].as_array_mut().into_iter().flatten() { for c in r["cells"].as_array_mut().into_iter().flatten() { one(c, own); } }
        let Some(spans) = b["spans"].as_array().filter(|s| s.iter().any(|s| s["emoji"].is_string())) else { return };
        let mut text = String::new();
        for s in spans {
            let words = s["text"].as_str().unwrap_or_default();
            let Some(file) = s["emoji"].as_str() else { text.push_str(words); continue };
            let i = own.iter().position(|o| o.0 == file).unwrap_or_else(|| { own.push((file.to_string(), words.to_string())); own.len() - 1 });
            match char::from_u32(crate::pages_pdf::OWN + i as u32).filter(|_| i < 0xffff) { Some(c) => text.push(c), None => text.push_str(words) }
        }
        b["text"] = json!(text);
    }
    let mut own = vec![];
    for b in blocks { if b.is_object() { one(b, &mut own); } }
    own
}

fn export_name(title: &str, format: Option<&str>) -> Result<String, String> {
    let ending = match format { Some("pdf") => "pdf", Some("html") => "html", Some("csv") => "csv", Some("markdown") | None => "md", Some(_) => return Err("export as pdf, markdown, html or csv".into()) };
    Ok(format!("{}.{ending}", file_stem(title)))
}

// a file name made of letters, digits, dashes and spaces only
pub(crate) fn file_stem(title: &str) -> String {
    let stem: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).take(60).collect();
    if stem.trim().is_empty() { "Untitled".to_string() } else { stem.trim().to_string() }
}

pub const MAX_IMPORT_BYTES: usize = 20_000_000;

/// A file or folder name as a page title: Notion's trailing 32-digit id gone
pub fn clean_name(name: &str) -> String {
    let n = name.trim();
    if let Some((head, tail)) = n.rsplit_once(' ') {
        if tail.len() == 32 && tail.bytes().all(|b| b.is_ascii_hexdigit()) { return head.trim().to_string(); }
    }
    n.to_string()
}

// what is looked for: words, and those between quotes as they stand together
fn terms(query: &str) -> Vec<String> {
    let clean = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    query.replace(['\u{201c}', '\u{201d}', '\u{201e}'], "\"").split('"').enumerate()
        .flat_map(|(i, part)| if i % 2 == 1 { vec![clean(part)] } else { part.split_whitespace().map(clean).collect() })
        .filter(|t| !t.is_empty()).collect()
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
#[path = "pages_kinds.rs"]
mod kinds;
#[path = "pages_stamps.rs"]
mod stamps;
#[path = "pages_whose.rs"]
mod whose;
#[path = "pages_stand.rs"]
mod pictures;
pub(crate) use pictures::a_language;
#[path = "pages_form.rs"]
mod form;
#[path = "pages_both.rs"]
mod both;
#[path = "pages_shown.rs"]
mod shown;
#[path = "pages_synced.rs"]
mod synced;
#[path = "pages_views.rs"]
mod views;
#[path = "pages_comments.rs"]
mod comments;
pub(crate) use comments::Named;
#[path = "pages_lines.rs"]
mod lines;
use lines::LINE;
#[path = "pages_copy.rs"]
mod copy;
#[cfg(test)]
#[path = "pages_columns.rs"]
mod columns;
#[path = "pages_move.rs"]
mod moving;
#[path = "pages_whole.rs"]
mod whole;
pub(crate) use whole::ToCome;
#[path = "pages_look.rs"]
mod look;
#[path = "pages_files.rs"]
mod files;
#[path = "pages_button.rs"]
mod button;
#[path = "pages_web.rs"]
mod web;
#[path = "pages_dates.rs"]
mod dates;
#[path = "pages_links.rs"]
mod links;
#[path = "pages_emoji.rs"]
mod own;
#[path = "pages_words.rs"]
mod words;
#[path = "pages_written.rs"]
mod written;
#[path = "pages_import.rs"]
mod import;
#[path = "pages_rows.rs"]
mod rows;
#[path = "pages_table.rs"]
mod table;
pub use files::{file_name, file_parts, file_path};
#[path = "pages_sync.rs"]
mod sync_;
pub use sync_::{parse_object, Chain, Covered, Objects};
pub(crate) use sync_::{signed_now, JOURNAL, STATE};
use sync_::Syncing;

/// The block kinds the window draws
pub const KINDS: &[&str] = &["text", "h1", "h2", "h3", "bullet", "number", "todo", "quote", "callout", "toggle", "code", "divider", "toc", "path", "file", "photo"];

fn plain(b: &Block) -> String {
    b.text.iter().map(|s| s.text.as_str()).collect()
}

/// The marks the editor offers; the engine knows more (links, mentions) for later
pub const MARKS: &[&str] = &["bold", "italic", "underline", "strike", "code"];

/// Those that say more than that they are there: an address, or a colour's name
/// or, on a name like `:cat:`, the page's own copy of that picture (docs/design/app.md, Emoji)
/// or the day or the person the words mean (pages_dates.rs)
pub const VALUED: &[&str] = &["color", "highlight", "link", "emoji", "date", dates::PERSON];
/// The colours of words and of what is behind them, each its own tone in the window
pub const TONES: &[&str] = &["grey", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red"];

/// An export's file name and its bytes, from the answer to `export`
pub fn exported(out: &Value) -> Result<(String, Vec<u8>), String> {
    use base64::Engine;
    let name = out["name"].as_str().ok_or("no export")?.to_string();
    let bytes = match (out["base64"].as_str(), out["text"].as_str()) {
        (Some(b), _) => base64::engine::general_purpose::STANDARD.decode(b).map_err(err)?,
        (None, Some(t)) => t.as_bytes().to_vec(),
        _ => return Err("no export".into()),
    };
    Ok((name, bytes))
}

/// A web address a link may have: nothing that runs, and nothing on this device
pub fn web_address(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    (l.starts_with("https://") || l.starts_with("http://")) && v.len() <= 2048 && !v.chars().any(|c| c.is_control() || c.is_whitespace())
}

// the picture for a page's icon as the window is told of it: what another device wrote is looked at
fn own_icon(own: &str) -> Option<&str> { Some(own).filter(|o| files::a_picture(o)) }

fn an_icon(i: &str) -> bool {
    i.chars().count() <= 8 && !i.chars().any(|c| c.is_control() || c == '<' || c == '>')
}

fn fits(key: &str, v: &str) -> bool {
    match key { "link" => web_address(v), "color" | "highlight" => TONES.contains(&v), "emoji" => files::a_picture(v), dates::DATE => dates::a_date(v), dates::PERSON => dates::a_person(v), _ => false }
}

/// How deep a line stands at most
pub const DEEPEST: u64 = 8;
// which of the columns side by side a line stands in, from 1 (shared/editor/nest.js)
const COLUMNS: u64 = 4;
fn column(b: &Block) -> Option<u64> { b.props.get("column")?.as_u64().filter(|n| (1..=COLUMNS).contains(n)) }
// how much of the page's width its column takes, beside the others' (docs/design/pages.md, Lines side by side)
const COLWIDTH: &str = "colwidth";
const WIDTHS: std::ops::RangeInclusive<u64> = 5..=95;
fn in_column(b: &Block, v: &mut Value) {
    let Some(n) = column(b) else { return };
    v["column"] = json!(n);
    if let Some(w) = b.props.get(COLWIDTH).and_then(|w| w.as_u64()).filter(|w| WIDTHS.contains(w)) { v[COLWIDTH] = json!(w); }
}

fn depth(b: &Block) -> Option<u64> { b.props.get("depth")?.as_u64().filter(|d| (1..=DEEPEST).contains(d)) }

fn block_json(b: &Block) -> Value {
    let mut v = drawn_json(b);
    if let Some(d) = depth(b) { v["depth"] = json!(d); }
    in_column(b, &mut v);
    v
}

fn drawn_json(b: &Block) -> Value {
    if table::is(b) {
        let text = words::part(&b.text, table::lead(b), usize::MAX);
        let mut v = drawn_json(&Block { id: b.id.clone(), kind: "text".into(), props: Default::default(), text, children: vec![] });
        v["type"] = json!("table");
        v["table"] = table::json(b);
        return v;
    }
    // (a cell that outlived its table is a line)
    let kind = if b.kind == "cell" { "text" } else { &b.kind };
    let mut v = json!({ "id": b.id, "type": kind, "text": plain(b) });
    // the runs of text with the offered marks on them, when there are any
    let mut any = false;
    let spans: Vec<Value> = b.text.iter().map(|sp| {
        let marks: Vec<_> = sp.marks.keys().filter(|k| MARKS.contains(&k.as_str())).collect();
        any |= !marks.is_empty();
        let mut s = json!({ "text": sp.text, "marks": marks });
        // (one another device wrote is looked at too: this one is what opens it)
        for k in VALUED { if let Some(x) = sp.marks.get(*k).and_then(|x| x.as_str()).filter(|x| fits(k, x)) { any = true; s[*k] = json!(x); } }
        if let Some(p) = sp.marks.get(links::LINK).filter(|p| p.is_string()) {
            any = true;
            s["page"] = p.clone();
            if let Some(l) = sp.marks.get(links::LINE).and_then(|l| l.as_str()).filter(|l| links::a_line(l)) { s["line"] = json!(l); }
        }
        s
    }).collect();
    if any { v["spans"] = json!(spans); }
    if let Some(c) = b.props.get("checked") { v["checked"] = c.clone(); }
    for k in ["name", "namespace", "photo", "size"] {
        if let Some(c) = b.props.get(k) { v[k] = c.clone(); }
    }
    // (another device wrote them: looked at here too)
    if matches!(kind, "file" | "photo") {
        for k in pictures::LOOKS { if let Some(x) = b.props.get(*k).filter(|x| !x.is_null() && pictures::fits(k, x)) { v[*k] = x.clone(); } }
    }
    if kind == "code" { if let Some(l) = b.props.get("language").and_then(|x| x.as_str()).filter(|l| pictures::a_language(l)) { v["language"] = json!(l); } }
    if kind == "callout" {
        for (k, ok) in [("icon", an_icon as fn(&str) -> bool), ("tone", |t| TONES.contains(&t))] {
            if let Some(x) = b.props.get(k).and_then(|x| x.as_str()).filter(|x| ok(x)) { v[k] = json!(x); }
        }
    }
    if let Some(x) = button::of(b) { v["type"] = json!(button::BUTTON); v[button::BUTTON] = json!(x); }
    if let Some((db, view)) = shown::of(b) { v["type"] = json!(shown::SHOWN); v["page"] = json!(db); v[shown::SHOWN] = json!(view); }
    if let Some(x) = synced::of(b) { v["type"] = json!(synced::SYNCED); v[synced::SYNCED] = json!(x); }
    if let Some(x) = web::of(b) { v["type"] = json!(web::PREVIEW); v[web::PREVIEW] = json!(x); }
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use super::sync_::{object_path, parse_path, snapshot_path, Put};
    use commonty_pages_core::update;

    pub(crate) fn pages() -> Pages { Pages::new([7; 32]) }

    pub(crate) fn first(p: &mut Pages) -> (String, String) {
        let page = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let b = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        (page, b)
    }

    pub(crate) fn edit(p: &mut Pages, page: &str, edits: Value) {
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
    use std::collections::HashSet;
    use std::rc::Rc;
    use commonty_app_device::saves::{NotSaved, Outcome, Stamp};

    type Shared = Rc<RefCell<BTreeMap<String, Vec<u8>>>>;

    // what the boxes hold, when each object came, and the clock
    #[derive(Clone, Default)]
    pub(crate) struct World {
        files: Shared,
        times: Rc<RefCell<BTreeMap<String, u64>>>,
        clock: Rc<Cell<u64>>,
    }

    // an object's text, when it was begun and when last typed on
    type Saved = (Vec<u8>, u64, u64);

    // a device that left, and those of its objects that count
    type Left = (DeviceKey, HashSet<Vec<u8>>);
    // one device over it: its key, the account's chain as it knows it, and its own disk
    pub(crate) struct Mem {
        w: World,
        key: ed25519_dalek::SigningKey,
        pub(crate) links: Vec<Vec<DeviceKey>>,
        // no box to be had: what is saved waits here
        fail_puts: bool,
        // no room for core's saves, or for anything
        saves_full: bool,
        disk_full: bool,
        locked: bool,
        // core's saves: what storage has not, when each was begun and last typed on (ms)
        saves: Rc<RefCell<BTreeMap<String, Saved>>>,
        now: u64,
        disk: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        // the disk as it was when storage last took something
        at_put: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        // the same when core's saves last took an edit
        at_grow: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        // the lines of devices that left, as this one has them
        left: Rc<RefCell<Vec<Left>>>,
    }
    impl Mem {
        // storage takes what waits, for good: no name twice
        fn give(&self, paths: &[String]) {
            if self.fail_puts { return; }
            for p in paths {
                let Some((bytes, ..)) = self.saves.borrow_mut().remove(p) else { continue };
                *self.at_put.borrow_mut() = self.disk.borrow().clone();
                assert!(self.w.files.borrow_mut().insert(p.clone(), bytes).is_none(), "{p} written twice");
                self.w.times.borrow_mut().insert(p.clone(), self.w.clock.get());
            }
        }
        // what a listed device writes down when another leaves
        fn line_of(&self, d: DeviceKey) -> Left {
            let files = self.w.files.borrow();
            (d, files.iter().filter(|(p, _)| parse_object(p) == Some(d)).map(|(_, b)| b.clone()).collect())
        }
    }
    impl Objects for Mem {
        fn counts(&self, d: &DeviceKey, object: &[u8]) -> bool { self.left.borrow().iter().any(|(k, l)| k == d && l.contains(object)) }
        fn lines(&self) -> u64 { self.left.borrow().len() as u64 }
        fn list(&self, prefix: &str) -> Vec<String> {
            let all: std::collections::BTreeSet<String> = self.w.files.borrow().keys().chain(self.saves.borrow().keys()).filter(|k| k.starts_with(prefix)).cloned().collect();
            all.into_iter().collect()
        }
        fn age_secs(&self, path: &str) -> Option<u64> { self.w.times.borrow().get(path).map(|t| self.w.clock.get().saturating_sub(*t)) }
        fn stamps(&self, _: &str) -> HashMap<String, (u64, u64)> { self.w.times.borrow().iter().map(|(p, t)| (p.clone(), (*t, 0))).collect() }
        fn get(&self, path: &str) -> Result<Vec<u8>, String> { self.saves.borrow().get(path).map(|s| s.0.clone()).or(self.w.files.borrow().get(path).cloned()).ok_or("none".into()) }
        fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
            if self.disk_full || self.saves_full { return Err("this device's disk is full".into()); }
            signed_now(bytes)?;
            self.saves.borrow_mut().insert(path.into(), (bytes.to_vec(), self.now, self.now));
            self.give(&[path.into()]);
            Ok(())
        }
        // as core's: sent two seconds after the last text or ten after the first, then it grows no more
        fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
            if self.disk_full || self.saves_full { return Err(NotSaved::DiskFull); }
            *self.at_grow.borrow_mut() = self.disk.borrow().clone();
            let was = self.saves.borrow().get(path).map(|s| (s.1, s.2));
            if was.is_some_and(|(began, last)| self.now >= last + 2_000 || self.now >= began + 10_000) { self.give(&[path.into()]); }
            if self.w.files.borrow().contains_key(path) { return Err(NotSaved::Sent); }
            if was.is_some() != on.is_some() { return Err(NotSaved::Changed); }
            self.saves.borrow_mut().insert(path.into(), (bytes, was.map_or(self.now, |w| w.0), self.now));
            let (tell, told) = std::sync::mpsc::channel();
            tell.send(Ok(())).unwrap();
            Ok((format!("{:x}", self.now + 1).parse().unwrap(), told))
        }
        // asked at the end of a push: storage has taken all by then, unless there is no box
        fn waiting(&mut self, paths: Vec<String>) -> HashSet<String> {
            let all: Vec<String> = self.saves.borrow().keys().cloned().collect();
            self.give(&all);
            paths.into_iter().filter(|p| self.saves.borrow().contains_key(p)).collect()
        }
        fn delete(&mut self, path: &str) -> Result<(), String> { self.w.files.borrow_mut().remove(path); Ok(()) }
        fn sign(&self, m: &[u8]) -> [u8; 64] { if self.locked { [0; 64] } else { ed25519_dalek::Signer::sign(&self.key, m).to_bytes() } }
        fn device(&self) -> DeviceKey { self.key.verifying_key().to_bytes() }
        fn chain(&self) -> Chain { Chain { start: 0, links: self.links.clone() } }
        fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { if self.disk_full { return Err("No space left on device".into()); } self.disk.borrow_mut().insert(name.into(), bytes.to_vec()); Ok(()) }
        fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> { Ok(self.disk.borrow().get(name).cloned()) }
    }

    fn key(n: u8) -> ed25519_dalek::SigningKey { ed25519_dalek::SigningKey::from_bytes(&[n; 32]) }
    pub(crate) fn public(n: u8) -> DeviceKey { key(n).verifying_key().to_bytes() }
    pub(crate) fn mem(w: &World, n: u8, links: Vec<Vec<DeviceKey>>) -> Mem {
        Mem { w: w.clone(), key: key(n), links, fail_puts: false, saves_full: false, disk_full: false, locked: false, saves: Default::default(), now: 0, disk: Default::default(), at_put: Default::default(), at_grow: Default::default(), left: Default::default() }
    }

    pub(super) fn two() -> (Mem, Mem, Shared) {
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
        ma.saves_full = true;
        assert!(a.push(&mut ma).is_err());
        assert!(files.borrow().is_empty());
        // there is room again: the same edits are still to be saved, and go out
        ma.saves_full = false;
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
        a.after_edit(&mut ma).unwrap();
        ma.fail_puts = true;
        edit(&mut a, &page, json!([{ "do": "set_text", "block": b, "text": "second, typed offline" }, { "do": "set_title", "title": "Draft" }]));
        a.after_edit(&mut ma).unwrap();
        a.push(&mut ma).unwrap();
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
        a.after_edit(&mut ma).unwrap();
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
        a.after_edit(&mut ma).unwrap();
        a.push(&mut ma).unwrap();
        assert!(files.borrow().values().all(|b| b.len() < update::MAX_UPDATE + 1_000));
        assert_eq!(a.push(&mut ma).unwrap(), 0);
        let shown = |p: &mut Pages| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"].as_str().unwrap().to_string();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        assert!(shown(&mut b) == last);
        // a device that starts now, and one that starts once whatever a
        // snapshot covers has gone
        for months in [0, 2] {
            for _ in 0..months {
                ma.w.clock.set(ma.w.clock.get() + 31 * 24 * 3600);
                a.push(&mut ma).unwrap();
            }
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
            json!({ "do": "folder", "text": format!("<title>{one_line}</title><body>x</body>") }),
            json!({ "do": "import_enex", "xml": format!("<note><title>{one_line}</title><content>x</content></note>") })] {
            let (mut ma, mb, _) = two();
            let mut a = Pages::new(ma.device());
            if action["do"] == "folder" { assert!(import::tests::bring(&mut a, &[("a.html", action["text"].as_str().unwrap())]).1.is_empty()); } else { a.handle(&action).unwrap(); }
            a.after_edit(&mut ma).unwrap();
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
        a.after_edit(&mut ma).unwrap();
        a.push(&mut ma).unwrap();
        assert!(a.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": "done" }, { "do": "nothing" }] })).is_err());
        ma.saves_full = true;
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
        fn grow(&mut self, p: &str, b: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> { let done = self.m.grow(p, b, on)?; if self.lies { Err(NotSaved::DiskFull) } else { Ok(done) } }
        fn waiting(&mut self, p: Vec<String>) -> HashSet<String> { self.m.waiting(p) }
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
        p.after_edit(o)?;
        p.push(o)
    }
    // a window: what it shows of a page, and as what that was drawn
    fn drawn(p: &mut Pages, page: &str, on: Option<u64>) -> (Vec<(String, String)>, u64) {
        let r = p.handle(&json!({ "do": "read", "page": page, "window": true, "on": on })).unwrap();
        (r["blocks"].as_array().unwrap().iter().map(|b| (b["id"].as_str().unwrap().into(), b["text"].as_str().unwrap().into())).collect(), r["drawn"].as_u64().unwrap())
    }
    fn on(p: &mut Pages, page: &str, on: u64, edits: Value) -> Value {
        p.handle(&json!({ "do": "edit", "page": page, "on": on, "each": true, "edits": edits })).unwrap()
    }

    // A line the person types on, key by key, while the window does not show
    // yet what another device did to it: both are there, each in its place
    #[test]
    fn what_is_typed_on_a_page_as_it_was_drawn_joins_what_came_since() {
        for (was, theirs, keys, want) in [
            ("milk eggs bread", "2 milk eggs bread!", vec!["milk eggs, bread", "milk eggs, tbread", "milk eggs, tebread", "milk eggs, teabread"], &["2 milk eggs, teabread!"][..]),
            ("milk eggs bread", "2 milk eggs bread!", vec!["milk eggsbread", "milk eggbread", "milk egbread", "milk ebread", "milk bread"], &["2 milk bread!"]),
            // both at the very same place: one after the other, never mixed
            ("start", "start theirs", vec!["start1", "start12"], &["start12 theirs", "start theirs12"]),
            ("one two", "", vec!["one two t", "one two th"], &[" th"]),
            ("a\u{1F600}b", "a\u{1F600}bc", vec!["a\u{1F601}b"], &["a\u{1F601}bc"]),
        ] {
            let (mut ma, mut mb, _) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, block) = first(&mut a);
            types(&mut a, &mut ma, &page, &block, was).unwrap();
            b.pull(&mb).unwrap();
            let (_, n) = drawn(&mut a, &page, None);
            let full = drawn(&mut b, &page, None).0[0].0.clone();
            // in two steps, so that the places are the other device's own
            let cut = theirs.strip_suffix('!').unwrap_or(theirs);
            for t in [cut, theirs] { types(&mut b, &mut mb, &page, &full, t).unwrap(); }
            a.pull(&ma).unwrap();
            for k in &keys { assert_eq!(on(&mut a, &page, n, json!([{ "do": "set_text", "block": block, "text": k }]))["done"], 1); }
            let got = texts(&mut a, &page);
            assert!(want.contains(&got.as_str()), "{was:?}, theirs {theirs:?}: {got:?}");
            a.after_edit(&mut ma).unwrap();
            a.push(&mut ma).unwrap();
            b.pull(&mb).unwrap();
            assert_eq!(texts(&mut b, &page), got);
            assert!(b.problems().is_empty(), "{:?}", b.problems());
        }
    }

    // split, join and a block deleted elsewhere, on a drawing older than what
    // is here; then on the next one, and one the app no longer has
    #[test]
    fn blocks_made_and_joined_on_an_older_drawing() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, one) = first(&mut a);
        types(&mut a, &mut ma, &page, &one, "ab").unwrap();
        edit(&mut a, &page, json!([{ "do": "add_block", "after": one, "new": "w2", "type": "text" }, { "do": "set_text", "block": "w2", "text": "cd" },
            { "do": "add_block", "after": "w2", "new": "w3", "type": "text" }, { "do": "set_text", "block": "w3", "text": "ef" }]));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let (_, n) = drawn(&mut a, &page, None);
        let theirs = drawn(&mut b, &page, None).0;
        edit(&mut b, &page, json!([{ "do": "set_text", "block": theirs[0].0, "text": "Xab" }, { "do": "set_text", "block": theirs[1].0, "text": "cdY" }, { "do": "delete_block", "block": theirs[2].0 }]));
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        assert_eq!(texts(&mut a, &page), "Xab|cdY");
        // parted between a and b, whatever stands before them now
        assert_eq!(on(&mut a, &page, n, json!([{ "do": "split", "block": one, "at": 1, "new": "w4", "type": "text" }]))["done"], 1);
        assert_eq!(texts(&mut a, &page), "Xa|b|cdY");
        // written in a block another device has deleted: that comes back, once no older drawing is edited
        let r = on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w4", "text": "b!" }, { "do": "set_text", "block": "w3", "text": "ef and more" }]));
        assert_eq!(r["done"], 2);
        let (shown, m) = drawn(&mut a, &page, Some(n));
        assert_eq!(shown.iter().map(|b| b.1.as_str()).collect::<Vec<_>>(), ["Xa", "b!", "cdY"]);
        // the read's answer was dropped: still the older drawing, then the newer
        assert_eq!(on(&mut a, &page, n, json!([{ "do": "merge", "block": "w4", "into": one }]))["done"], 1);
        assert_eq!(texts(&mut a, &page), "Xab!|cdY");
        assert_eq!(on(&mut a, &page, m, json!([{ "do": "set_text", "block": "w2", "text": "cdY?" }]))["done"], 1);
        assert_eq!(on(&mut a, &page, n, json!([{ "do": "set_type", "block": "w2", "type": "bullet" }]))["why"], "the page was read again since");
        a.after_edit(&mut ma).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        // the window has moved on from the older drawing: it is there now
        assert_eq!((texts(&mut a, &page), texts(&mut b, &page)), ("Xab!|cdY?| and more".into(), "Xab!|cdY?| and more".into()));
    }

    // What the window did at once is one step, also on a drawing older than what is
    // here; the title too; and what the other device wrote stays
    #[test]
    fn a_page_goes_back_and_again_a_step_at_a_time() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, one) = first(&mut a);
        types(&mut a, &mut ma, &page, &one, "ab").unwrap();
        b.pull(&mb).unwrap();
        let (_, n) = drawn(&mut a, &page, None);
        let theirs = drawn(&mut b, &page, None).0;
        types(&mut b, &mut mb, &page, &theirs[0].0, "Xab").unwrap();
        a.pull(&ma).unwrap();
        on(&mut a, &page, n, json!([{ "do": "split", "block": one, "at": 1, "new": "w2", "type": "text", "step": 5 }, { "do": "set_type", "block": "w2", "type": "h1", "step": 5 }]));
        on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w2", "text": "bc", "step": 6 }, { "do": "set_title", "title": "Nam", "step": 7 }, { "do": "set_icon", "icon": "N", "step": 7 }, { "do": "set_title", "title": "Named", "step": 7 }]));
        on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w2", "text": "bcd", "step": 8 }]));
        on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w2", "text": "bcde", "step": 8 }]));
        assert_eq!(texts(&mut a, &page), "Xa|bcde");
        let turn = |p: &mut Pages, d: &str| { let r = p.handle(&json!({ "do": d, "page": page })).unwrap(); (r["did"] == true, r["at"]["block"].as_str().map(str::to_string), r["at"]["start"].clone()) };
        let w2 = || Some("w2".to_string());
        assert_eq!((turn(&mut a, "undo"), texts(&mut a, &page)), ((true, w2(), json!(2)), "Xa|bc".into()));
        assert_eq!((turn(&mut a, "undo").0, a.find(&page).unwrap().1.title), (true, String::new()));
        assert_eq!(a.find(&page).unwrap().1.icon, "");
        assert_eq!((turn(&mut a, "undo"), texts(&mut a, &page)), ((true, w2(), json!(1)), "Xa|b".into()));
        assert_eq!((turn(&mut a, "undo").1, texts(&mut a, &page)), (Some(one.clone()), "Xab".into()));
        for _ in 0..4 { assert!(turn(&mut a, "redo").0); }
        assert!(!turn(&mut a, "redo").0);
        assert_eq!((texts(&mut a, &page), a.find(&page).unwrap().1.title), ("Xa|bcde".into(), "Named".into()));
        // typed on the old drawing, before the window has read what was undone: not lost
        on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w2", "text": "bcdef", "step": 9 }]));
        assert_eq!(texts(&mut a, &page), "Xa|bcde|f");
        assert!(turn(&mut a, "undo").0);
        // read again, all is as ever
        let (_, n) = drawn(&mut a, &page, None);
        assert_eq!(on(&mut a, &page, n, json!([{ "do": "set_text", "block": "w2", "text": "bcdef" }]))["done"], 1);
        assert_eq!(texts(&mut a, &page), "Xa|bcdef");
        a.after_edit(&mut ma).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "Xa|bcdef");
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        // a command whose edits name no step is one; the other device undoes only its own
        edit(&mut a, &page, json!([{ "do": "delete_block", "block": "w2" }, { "do": "set_text", "block": one, "text": "" }]));
        turn(&mut a, "undo");
        assert_eq!(texts(&mut a, &page), "Xa|bcdef");
        assert!(turn(&mut b, "undo").0);
        assert_eq!(texts(&mut b, &page), "a|bcdef");
        assert!(!turn(&mut b, "undo").0);
        // a title another device changed since stays, and the step before it goes
        edit(&mut a, &page, json!([{ "do": "set_text", "block": one, "text": "Xa!" }]));
        edit(&mut a, &page, json!([{ "do": "set_title", "title": "Ours" }]));
        let (section, node) = a.find(&page).unwrap();
        a.sidebar(&section).unwrap().set_page(&node.id, "title", "Theirs").unwrap();
        assert!(turn(&mut a, "undo").0);
        assert_eq!((texts(&mut a, &page), a.find(&page).unwrap().1.title), ("Xa|bcdef".into(), "Theirs".into()));
        // what is locked away is not to be taken back
        let mut again = Pages::new(ma.device());
        again.pull(&ma).unwrap();
        assert_eq!(again.handle(&json!({ "do": "undo", "page": page })).unwrap(), json!({ "did": false }));
    }

    // A page made as it was at an earlier time is a step like any other
    #[test]
    fn a_version_put_back_can_be_undone() {
        let mut p = pages();
        let (page, one) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": one, "text": "old" }]));
        let v = p.handle(&json!({ "do": "history", "page": page })).unwrap()["versions"][0].clone();
        edit(&mut p, &page, json!([{ "do": "set_text", "block": one, "text": "old and new" }, { "do": "mark", "block": one, "start": 0, "end": 3, "key": "bold" },
            { "do": "add_block", "after": one, "new": "w2", "type": "todo" }, { "do": "set_prop", "block": "w2", "key": "checked", "value": true }]));
        let now = p.read(&page).unwrap()["blocks"].clone();
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": v["peer"], "counter": v["counter"] })).unwrap();
        assert_eq!(texts(&mut p, &page), "old");
        p.handle(&json!({ "do": "undo", "page": page })).unwrap();
        let mut back = p.read(&page).unwrap()["blocks"].clone();
        for (b, n) in back.as_array_mut().unwrap().iter_mut().zip(now.as_array().unwrap()) { b["id"] = n["id"].clone(); }
        assert_eq!(back, now);
    }

    // text came in at several places at once: the cursor stays at its letter
    #[test]
    fn the_cursor_stays_at_its_letter() {
        // `|`: the cursor, or both ends of a selection
        for (was, steps, want) in [
            ("milk eggs| bread", vec!["2 milk eggs bread", "2 milk eggs bread!"], "2 milk eggs| bread!"),
            // the same word written behind it, and before it: the text alone does not say which
            ("eggs| bread", vec!["eggs eggs bread"], "eggs| eggs bread"),
            ("eggs| bread", vec!["* eggs bread", "eggs * eggs bread", "eggs eggs bread"], "eggs eggs| bread"),
            ("First line|, on", vec!["The First line, on", "The First line here, on"], "The First line| here, on"),
            ("|one", vec!["zero one"], "|zero one"),
            ("one |two| three", vec!["one and two three", "one and two or three"], "one and |two| or three"),
            ("one t|wo three", vec!["one three"], "one t|hree"),
            ("a\u{1F600}|b", vec!["\u{1F600}a\u{1F600}b", "\u{1F600}a\u{1F600}cb"], "\u{1F600}a\u{1F600}|cb"),
        ] {
            let (mut ma, mut mb, _) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, block) = first(&mut a);
            let parts: Vec<&str> = was.split('|').collect();
            types(&mut a, &mut ma, &page, &block, &parts.concat()).unwrap();
            b.pull(&mb).unwrap();
            let (_, n) = drawn(&mut a, &page, None);
            let full = drawn(&mut b, &page, None).0[0].0.clone();
            for t in &steps { types(&mut b, &mut mb, &page, &full, t).unwrap(); }
            a.pull(&ma).unwrap();
            let start = utf16(parts[0]);
            let end = if parts.len() == 3 { start + utf16(parts[1]) } else { start };
            let r = a.handle(&json!({ "do": "read", "page": page, "window": true, "on": n, "at": { "block": block, "start": start, "end": end } })).unwrap();
            let (now, at) = (r["blocks"][0]["text"].as_str().unwrap(), &r["at"]);
            assert_eq!(now, *steps.last().unwrap());
            let mut marked: Vec<u16> = now.encode_utf16().collect();
            if end != start { marked.insert(at["end"].as_u64().unwrap() as usize, '|' as u16); }
            marked.insert(at["start"].as_u64().unwrap() as usize, '|' as u16);
            assert_eq!(String::from_utf16(&marked).unwrap(), want, "{was:?}");
        }
    }

    // the walk's second device: its changes come in, and join what is typed on an older drawing
    #[test]
    fn a_page_edited_elsewhere_for_the_walk() {
        let mut p = pages();
        let (page, block) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": block, "text": "First line, on" }]));
        let (_, n) = drawn(&mut p, &page, None);
        for t in ["The First line, on", "The First line here, on"] { p.edited_elsewhere(&page, [9; 32], &json!([{ "do": "set_text", "block": block, "text": t }])).unwrap(); }
        p.edited_elsewhere(&page, [9; 32], &json!([{ "do": "add_block", "after": block, "new": "o1", "type": "text" }, { "do": "set_text", "block": "o1", "text": "more" }])).unwrap();
        let r = p.handle(&json!({ "do": "read", "page": page, "window": true, "on": n, "at": { "block": block, "start": 10, "end": 10 } })).unwrap();
        assert_eq!(r["at"], json!({ "start": 14, "end": 14 }));
        on(&mut p, &page, n, json!([{ "do": "set_text", "block": block, "text": "First lines, on" }]));
        assert_eq!(texts(&mut p, &page).replace("s here", " heres"), "The First line heres, on|more");
        p.edited_elsewhere(&page, [9; 32], &json!([{ "do": "delete_block", "block": "o1" }])).unwrap();
        assert!(!texts(&mut p, &page).contains('|'));
    }

    // three devices with a page of three lines, "one", "two" and "three"
    fn three() -> ([Mem; 3], [Pages; 3], String, Vec<String>) {
        let w = World::default();
        let links = vec![vec![public(1), public(2), public(3)]];
        let mut m = [1, 2, 3].map(|n| mem(&w, n, links.clone()));
        let mut p = [Pages::new(m[0].device()), Pages::new(m[1].device()), Pages::new(m[2].device())];
        let (page, one) = first(&mut p[0]);
        edit(&mut p[0], &page, json!([{ "do": "set_text", "block": one, "text": "one" }, { "do": "add_block", "after": one, "new": "n2", "type": "text" }, { "do": "set_text", "block": "n2", "text": "two" },
            { "do": "add_block", "after": "n2", "new": "n3", "type": "text" }, { "do": "set_text", "block": "n3", "text": "three" }]));
        p[0].push(&mut m[0]).unwrap();
        for i in [1, 2] { p[i].pull(&m[i]).unwrap(); }
        let ids = p[1].pages[&unhex(&page).unwrap()].blocks().into_iter().map(|b| b.id).collect();
        (m, p, page, ids)
    }
    // the first device deletes line two, or joins it to line one
    fn takes_away(p: &mut Pages, page: &str, ids: &[String], join: bool) {
        edit(p, page, if join { json!([{ "do": "merge", "block": ids[1], "into": ids[0] }]) } else { json!([{ "do": "delete_block", "block": ids[1] }]) });
    }
    fn writes(p: &mut Pages, page: &str, block: &str, text: &str) { edit(p, page, json!([{ "do": "set_text", "block": block, "text": text }])); }

    // A block goes on one device while another writes in it, neither having
    // seen the other: what was written comes back where the block was, once,
    // whoever has both, also with the writer off since
    #[test]
    fn what_is_written_in_a_block_while_it_goes_comes_back() {
        for join in [true, false] {
            for third in [true, false] {
                let (mut m, mut p, page, ids) = three();
                for t in ["tXwo", "tXwoY"] { writes(&mut p[1], &page, &ids[1], t); }
                p[1].push(&mut m[1]).unwrap();
                takes_away(&mut p[0], &page, &ids, join);
                p[0].push(&mut m[0]).unwrap();
                let want = if join { "onetwo|XY|three" } else { "one|XY|three" };
                // the third device alone, or both at once, each before it hears of the other
                let who: &[usize] = if third { &[2] } else { &[0, 1] };
                for &i in who { p[i].pull(&m[i]).unwrap(); }
                for &i in who { assert!(p[i].push(&mut m[i]).unwrap() > 0, "it is a change that is sent"); }
                // (twice: one that came before what it builds on is counted at the next)
                for _ in 0..2 { for i in 0..3 { p[i].pull(&m[i]).unwrap(); } }
                for i in 0..3 {
                    assert_eq!(p[i].push(&mut m[i]).unwrap(), 0, "nothing more to do on {i}");
                    assert_eq!(texts(&mut p[i], &page), want, "join {join}, third {third}, on {i}");
                    assert!(p[i].problems().is_empty(), "{:?}", p[i].problems());
                }
            }
        }
    }

    // Both have joined the two sides while a window still edits an older drawing,
    // and then every device locks or ends: the first read after it, with no
    // box in reach, brings the words back all the same, and once
    #[test]
    fn what_was_written_comes_back_after_a_lock_or_a_crash_everywhere() {
        for join in [true, false] {
            for lock in [true, false] {
                let (mut m, mut p, page, ids) = three();
                writes(&mut p[1], &page, &ids[1], "twoXY");
                p[1].push(&mut m[1]).unwrap();
                takes_away(&mut p[0], &page, &ids, join);
                p[0].push(&mut m[0]).unwrap();
                for i in 0..3 {
                    drawn(&mut p[i], &page, None);
                    p[i].pull(&m[i]).unwrap();
                    p[i].save(&mut m[i], lock).unwrap();
                    p[i] = Pages::new(m[i].device());
                    assert!(p[i].restore(&m[i]).unwrap());
                }
                let want = if join { "onetwo|XY|three" } else { "one|XY|three" };
                for (i, p) in p.iter_mut().enumerate() { drawn(p, &page, None); assert_eq!(texts(p, &page), want, "join {join}, lock {lock}, on {i}"); }
                for _ in 0..3 { for i in 0..3 { p[i].push(&mut m[i]).unwrap(); p[i].pull(&m[i]).unwrap(); } }
                for i in 0..3 {
                    drawn(&mut p[i], &page, None);
                    assert_eq!(p[i].push(&mut m[i]).unwrap(), 0, "nothing more to do on {i}");
                    assert_eq!(texts(&mut p[i], &page), want, "once, join {join}, lock {lock}, on {i}");
                }
            }
        }
    }

    // A device that lost its documents reads its own objects back first. Until
    // it has them all it changes nothing, also not for what comes back in a page
    // it shows: a change would take the number of one that is still to be read
    #[test]
    fn nothing_comes_back_before_a_device_has_read_its_own_objects() {
        let (mut m, mut p, page, ids) = three();
        writes(&mut p[1], &page, &ids[1], "twoXY");
        p[1].push(&mut m[1]).unwrap();
        takes_away(&mut p[2], &page, &ids, false);
        p[2].push(&mut m[2]).unwrap();
        let files = m[0].w.files.clone();
        let table = p[0].handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].clone();
        p[0].push(&mut m[0]).unwrap();
        let before: Vec<String> = files.borrow().keys().cloned().collect();
        writes(&mut p[0], &page, &ids[0], "one, mine");
        p[0].push(&mut m[0]).unwrap();
        let last = files.borrow().keys().find(|k| !before.contains(k)).unwrap().clone();
        let real = files.borrow()[&last].clone();
        // the last one cannot be read for now
        files.borrow_mut().insert(last.clone(), { let mut b = real.clone(); *b.last_mut().unwrap() ^= 1; b });
        p[0] = Pages::new(m[0].device());
        p[0].read_own_first(None);
        p[0].pull(&m[0]).unwrap();
        assert!(!p[0].caught_up(&m[0]));
        let own = |p: &Pages| p.all_ids().iter().map(|id| (*id, p.doc_ref(id).unwrap().own_counter())).filter(|(_, n)| *n > 0).collect::<Vec<_>>();
        let n = own(&p[0]);
        let on = drawn(&mut p[0], &page, None).1;
        // every action that is no edit
        for a in [json!({ "do": "open" }), json!({ "do": "behind" }), json!({ "do": "read", "page": page }),
            json!({ "do": "read", "page": page, "window": true, "on": on, "at": { "block": ids[0], "start": 1, "end": 2 } }),
            json!({ "do": "export", "page": page }), json!({ "do": "history", "page": page }), json!({ "do": "comment_list", "page": page }),
            json!({ "do": "db_read", "page": table }), json!({ "do": "search", "query": "one" }), json!({ "do": "prefs_read" })] {
            p[0].handle(&a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
        let v = p[0].handle(&json!({ "do": "history", "page": page })).unwrap()["versions"][0].clone();
        p[0].handle(&json!({ "do": "history_view", "page": page, "peer": v["peer"], "counter": v["counter"] })).unwrap();
        p[0].push(&mut m[0]).unwrap();
        assert_eq!(own(&p[0]), n, "it changed a document");
        // then it can, and something else has come too
        files.borrow_mut().insert(last, real);
        edit(&mut p[1], &page, json!([{ "do": "set_title", "title": "Trip" }]));
        p[1].push(&mut m[1]).unwrap();
        for _ in 0..3 { for i in 0..3 { p[i].pull(&m[i]).unwrap(); drawn(&mut p[i], &page, None); p[i].push(&mut m[i]).unwrap(); } }
        for (i, p) in p.iter_mut().enumerate() { assert_eq!(texts(p, &page), "one, mine|XY|three", "on {i}"); }
    }

    // A page whose whole history does not fit in one object. Written by a device in
    // rounds of about 100 KB that do not compress, each taken out again if `gone`;
    // returns the page and its first block
    fn long_page(a: &mut Pages, ma: &mut Mem, rounds: usize, gone: bool) -> (String, String) {
        let (page, block) = first(a);
        let mut x = 7u64;
        for i in 0..rounds {
            let text: String = (0..33_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; char::from_u32(0x4E00 + (x % 20_000) as u32).unwrap() }).collect();
            let new = format!("n{i}");
            let mut edits = vec![json!({ "do": "add_block", "after": block, "new": new, "type": "text" }), json!({ "do": "set_text", "block": new, "text": text })];
            if gone { edits.push(json!({ "do": "set_text", "block": new, "text": "" })); }
            edit(a, &page, json!(edits));
            a.push(ma).unwrap();
        }
        (page, block)
    }

    // Its snapshot is written in several objects, one under the limit in one:
    // the updates it covers go after thirty days, and a device that joins two
    // months later has every word
    #[test]
    fn a_page_too_large_for_one_object_reaches_a_device_that_joins_late() {
        for large in [true, false] {
            let w = World::default();
            let links = vec![vec![public(1), public(2)], vec![public(1), public(2), public(3)]];
            let (mut ma, mb, mc) = (mem(&w, 1, links.clone()), mem(&w, 2, links.clone()), mem(&w, 3, links));
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, block) = long_page(&mut a, &mut ma, if large { 60 } else { 12 }, false);
            assert_eq!(a.pages[&unhex(&page).unwrap()].snapshot().unwrap().len() > commonty_pages_core::update::MAX_UPDATE, large);
            let count = |what: &str| w.files.borrow().keys().filter(|k| k.contains(&format!("{page}/{what}/"))).count();
            types(&mut a, &mut ma, &page, &block, "newer").unwrap();
            let whole = count("s");
            for _ in 0..3 { b.pull(&mb).unwrap(); }
            assert!(b.problems().is_empty(), "{:?}", b.problems());
            for month in 1..=2 {
                w.clock.set(w.clock.get() + 31 * 24 * 3600);
                types(&mut a, &mut ma, &page, &block, &format!("month {month}")).unwrap();
            }
            assert!(count("u") < 15, "{large}, nothing went: {}", count("u"));
            assert!(whole > 0);
            let mut c = Pages::new(mc.device());
            for _ in 0..3 { b.pull(&mb).unwrap(); c.pull(&mc).unwrap(); }
            let has = texts(&mut a, &page);
            assert!(texts(&mut b, &page) == has && texts(&mut c, &page) == has, "large {large}: {:?} {:?}", b.problems(), c.problems());
            assert!(b.problems().is_empty() && c.problems().is_empty(), "{:?} {:?}", b.problems(), c.problems());
        }
    }

    // A device that wrote in it is removed, whose own objects are refused from
    // then on: another writes its words into snapshot objects, and one that
    // joins two months later has them and all that was written after them.
    // One that had the page before reads on, also when it is the only one that
    // had taken those words
    #[test]
    fn a_removed_devices_words_in_a_large_page_reach_one_that_joins_late() {
        for (rounds, both) in [(2, true), (2, false), (60, true), (60, false)] {
            let w = World::default();
            let all = vec![public(1), public(2), public(3)];
            let [mut ma, mut mb, mut mc] = [1, 2, 3].map(|n| mem(&w, n, vec![all.clone()]));
            let (mut a, mut b, mut c) = (Pages::new(ma.device()), Pages::new(mb.device()), Pages::new(mc.device()));
            let (page, block) = long_page(&mut a, &mut ma, rounds, false);
            b.pull(&mb).unwrap();
            types(&mut b, &mut mb, &page, &block, "theirs").unwrap();
            c.pull(&mc).unwrap();
            if both { a.pull(&ma).unwrap(); }
            for m in [&mut ma, &mut mc] { m.links.push(vec![public(1), public(3)]); }
            c.pull(&mc).unwrap();
            c.push(&mut mc).unwrap();
            for _ in 0..3 { a.pull(&ma).unwrap(); }
            for text in ["theirs, mine", "theirs, mine, more", "theirs, mine, more, most"] {
                types(&mut a, &mut ma, &page, &block, text).unwrap();
                w.clock.set(w.clock.get() + 31 * 24 * 3600);
            }
            let mut links = ma.links.clone();
            links.push(vec![public(1), public(3), public(4)]);
            let md = mem(&w, 4, links);
            let mut d = Pages::new(md.device());
            for _ in 0..3 { c.pull(&mc).unwrap(); d.pull(&md).unwrap(); }
            let has = texts(&mut a, &page);
            assert!(has.starts_with("theirs, mine, more, most"));
            assert!(texts(&mut c, &page) == has, "{rounds} {both}, had it: {:?}", c.problems());
            assert!(texts(&mut d, &page) == has, "{rounds} {both}, joined: {:?}", d.problems());
            assert!(c.problems().is_empty() && d.problems().is_empty(), "{rounds} {both}: {:?} {:?}", c.problems(), d.problems());
            assert!(w.files.borrow().values().all(|b| b.len() < update::MAX_UPDATE + 1_000));
        }
    }

    // A page goes on one device while another makes a page in it, or moves one
    // there: that one stands at the top level on every device with all that is in
    // it, also where all of them end before they show it. What the deletion had
    // seen in the page goes with it
    #[test]
    fn a_page_put_in_a_page_that_goes_stands_at_the_top() {
        for moved in [true, false] {
            for ends in [true, false] {
                let w = World::default();
                let links = vec![vec![public(1), public(2), public(3)]];
                let mut m = [1, 2, 3].map(|n| mem(&w, n, links.clone()));
                let mut p = [Pages::new(m[0].device()), Pages::new(m[1].device()), Pages::new(m[2].device())];
                let add = |p: &mut Pages, parent: Option<&str>, title: &str| {
                    let id = p.handle(&json!({ "do": "add_page", "section": "private", "parent": parent })).unwrap()["id"].as_str().unwrap().to_string();
                    edit(p, &id, json!([{ "do": "set_title", "title": title }]));
                    id
                };
                let tree = |p: &mut Pages| {
                    let t = p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().clone();
                    let name = |id: &Value| t.iter().find(|n| n["id"] == *id).map_or(String::new(), |n| n["title"].as_str().unwrap().to_string());
                    let mut v: Vec<String> = t.iter().map(|n| format!("{}/{}", name(&n["parent"]), n["title"].as_str().unwrap())).collect();
                    v.sort();
                    v.join(" ")
                };
                let a = add(&mut p[0], None, "A");
                add(&mut p[0], Some(&a), "Known");
                let b = add(&mut p[0], None, "B");
                add(&mut p[0], Some(&b), "InB");
                p[0].push(&mut m[0]).unwrap();
                for i in [1, 2] { p[i].pull(&m[i]).unwrap(); }
                assert_eq!(tree(&mut p[1]), "/A /B A/Known B/InB");
                let want = if moved { p[1].handle(&json!({ "do": "move_page", "page": b, "parent": a })).unwrap(); "/B B/InB" }
                    else { let n = add(&mut p[1], Some(&a), "New"); add(&mut p[1], Some(&n), "InNew"); "/B /New B/InB New/InNew" };
                p[0].handle(&json!({ "do": "delete_page", "page": a })).unwrap();
                for i in [0, 1] { p[i].push(&mut m[i]).unwrap(); }
                for i in 0..3 {
                    p[i].pull(&m[i]).unwrap();
                    if ends { p[i].save(&mut m[i], true).unwrap(); p[i] = Pages::new(m[i].device()); assert!(p[i].restore(&m[i]).unwrap()); }
                }
                for (i, p) in p.iter_mut().enumerate() { assert_eq!(tree(p), want, "moved {moved}, ends {ends}, on {i}"); }
                for _ in 0..3 { for i in 0..3 { p[i].push(&mut m[i]).unwrap(); p[i].pull(&m[i]).unwrap(); } }
                for i in 0..3 {
                    assert_eq!(p[i].push(&mut m[i]).unwrap(), 0, "nothing more to do on {i}");
                    assert_eq!(tree(&mut p[i]), want, "once, moved {moved}, ends {ends}, on {i}");
                }
            }
        }
    }

    fn titles(p: &mut Pages) -> String {
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let t = o["tree"].as_array().unwrap();
        t.iter().map(|n| format!("{}{}", if n["parent"].is_null() { "" } else { "-" }, n["title"].as_str().unwrap())).collect::<Vec<_>>().join(" ")
    }

    // A deleted page is listed with how many went with it, the last deleted
    // first, and put back it stands where it stood, with all of them and every
    // word, on every device; at the top when the page it stood in has gone too
    #[test]
    fn a_deleted_page_is_put_back_where_it_stood_with_all_in_it() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let add = |p: &mut Pages, parent: Option<&str>, title: &str| {
            let id = p.handle(&json!({ "do": "add_page", "section": "private", "parent": parent })).unwrap()["id"].as_str().unwrap().to_string();
            edit(p, &id, json!([{ "do": "set_title", "title": title }]));
            id
        };
        let one = add(&mut a, None, "One");
        let two = add(&mut a, None, "Two");
        let three = add(&mut a, Some(&two), "Three");
        let four = add(&mut a, Some(&three), "Four");
        add(&mut a, Some(&two), "Five");
        add(&mut a, None, "Six");
        let block = a.handle(&json!({ "do": "read", "page": four })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        types(&mut a, &mut ma, &four, &block, "deep").unwrap();
        b.pull(&mb).unwrap();
        let all = titles(&mut a);
        assert_eq!(all, "One Two -Three -Four -Five Six");
        let gone = |p: &mut Pages| p.handle(&json!({ "do": "deleted", "section": "private" })).unwrap()["pages"].as_array().unwrap().iter()
            .map(|g| format!("{} {}", g["title"].as_str().unwrap(), g["inside"])).collect::<Vec<_>>();
        for (page, listed, back) in [(&three, "Three 1", all.as_str()), (&two, "Two 3", &all), (&one, "One 0", &all)] {
            a.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
            assert_eq!(gone(&mut a), [listed]);
            assert_eq!(a.handle(&json!({ "do": "open" })).unwrap()["deleted"]["private"], 1);
            a.push(&mut ma).unwrap();
            b.pull(&mb).unwrap();
            assert_eq!(gone(&mut b), [listed]);
            b.handle(&json!({ "do": "put_back", "page": page })).unwrap();
            assert_eq!(titles(&mut b), back);
            b.push(&mut mb).unwrap();
            a.pull(&ma).unwrap();
            assert_eq!(titles(&mut a), back);
            assert!(gone(&mut a).is_empty() && gone(&mut b).is_empty());
            assert_eq!((texts(&mut a, &four), texts(&mut b, &four)), ("deep".into(), "deep".into()));
        }
        // the one it stood in goes after it
        for p in [&three, &two] { a.handle(&json!({ "do": "delete_page", "page": p })).unwrap(); }
        assert_eq!(gone(&mut a).len(), 2);
        a.handle(&json!({ "do": "put_back", "page": three })).unwrap();
        assert!(titles(&mut a).contains("Three -Four"), "{}", titles(&mut a));
        let once = a.all_nodes().len();
        a.handle(&json!({ "do": "put_back", "page": three })).unwrap();
        assert_eq!(a.all_nodes().len(), once, "it is there, and stays there once");
        assert!(a.handle(&json!({ "do": "put_back", "page": "ab".repeat(16) })).is_err());
    }

    fn child(p: &mut Pages, parent: &str, title: &str, kind: &str) -> String {
        let id = p.handle(&json!({ "do": "add_page", "section": "private", "parent": parent, "kind": kind })).unwrap()["id"].as_str().unwrap().to_string();
        edit(p, &id, json!([{ "do": "set_title", "title": title }]));
        id
    }
    // text as it is, a page inside in brackets
    fn drawn_lines(p: &mut Pages, page: &str) -> String {
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        r["blocks"].as_array().unwrap().iter().map(|b| if b["type"] == "page" { format!("[{}]", b["title"].as_str().unwrap()) } else { b["text"].as_str().unwrap().to_string() }).collect::<Vec<_>>().join(" ")
    }
    fn line(page: &str) -> String { format!("page:{page}") }

    // A page's lines: a, b, c as text
    fn abc(p: &mut Pages) -> (String, Vec<String>) {
        let (page, a) = first(p);
        edit(p, &page, json!([{ "do": "set_text", "block": a, "text": "a" }, { "do": "add_block", "after": a, "new": "b", "type": "text" }, { "do": "set_text", "block": "b", "text": "b" },
            { "do": "add_block", "after": "b", "new": "c", "type": "text" }, { "do": "set_text", "block": "c", "text": "c" }]));
        (page, vec![a, "b".into(), "c".into()])
    }

    #[test]
    fn blocks_move() {
        let mut p = pages();
        let (page, b) = abc(&mut p);
        let mut to = |block: &str, after: Option<&str>, want: &str| {
            edit(&mut p, &page, json!([{ "do": "move_block", "block": block, "after": after }]));
            assert_eq!(drawn_lines(&mut p, &page), want, "{block} after {after:?}");
        };
        to(&b[0], Some(&b[2]), "b c a");
        to(&b[0], Some(&b[1]), "b a c");
        to(&b[2], None, "c b a");
        to(&b[2], Some(&b[2]), "c b a");
        to(&b[1], Some(&b[2]), "c b a");
        assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "move_block", "block": "7@7", "after": null }] })).is_err());
    }

    // A page inside another has one line there: at the end until it is put
    // somewhere, gone with the page, and where it was once that is put back
    #[test]
    fn a_page_inside_has_a_line_where_it_was_put() {
        let mut p = pages();
        let (page, b) = abc(&mut p);
        let (x, y) = (child(&mut p, &page, "X", "page"), child(&mut p, &page, "Y", "database"));
        let before = p.pages[&unhex(&page).unwrap()].version();
        assert_eq!(drawn_lines(&mut p, &page), "a b c [X] [Y]");
        assert_eq!(p.pages[&unhex(&page).unwrap()].version(), before, "reading writes nothing");
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((&r["blocks"][4]["id"], &r["blocks"][4]["page"], &r["blocks"][4]["kind"]), (&json!(line(&y)), &json!(y), &json!("database")));
        edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&y), "after": b[0] }]));
        assert_eq!(drawn_lines(&mut p, &page), "a [Y] b c [X]");
        edit(&mut p, &page, json!([{ "do": "add_block", "after": line(&x), "new": "d", "type": "text" }, { "do": "set_text", "block": "d", "text": "d" }, { "do": "move_block", "block": b[2], "after": line(&y) }]));
        assert_eq!(drawn_lines(&mut p, &page), "a [Y] c b [X] d");
        edit(&mut p, &y, json!([{ "do": "set_title", "title": "Why" }]));
        assert_eq!(drawn_lines(&mut p, &page), "a [Why] c b [X] d");
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": line(&y) }]));
        assert_eq!(drawn_lines(&mut p, &page), "a c b [X] d");
        assert_eq!(p.handle(&json!({ "do": "deleted" })).unwrap()["pages"][0]["id"], json!(y));
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": line(&y) }]));
        p.handle(&json!({ "do": "put_back", "page": y })).unwrap();
        assert_eq!(drawn_lines(&mut p, &page), "a [Why] c b [X] d");
        // moved in the sidebar: its line goes along, at the end there
        p.handle(&json!({ "do": "move_page", "page": x, "parent": null })).unwrap();
        assert_eq!(drawn_lines(&mut p, &page), "a [Why] c b d");
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": line(&x) }]));
        assert!(titles(&mut p).contains(" X"), "a page that is elsewhere now is not deleted");
        for e in [json!({ "do": "set_text", "block": line(&y), "text": "t" }), json!({ "do": "merge", "block": b[1], "into": line(&y) }), json!({ "do": "set_type", "block": line(&y), "type": "h1" }),
            json!({ "do": "set_type", "block": b[0], "type": "page" }), json!({ "do": "move_block", "block": line(&"ab".repeat(16)), "after": null })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [e] })).is_err(), "{e}");
        }
        assert_eq!(drawn_lines(&mut p, &page), "a [Why] c b d");
        for (format, has) in [("markdown", "Why"), ("html", "Why")] {
            assert!(p.handle(&json!({ "do": "export", "page": page, "format": format })).unwrap()["text"].as_str().unwrap().contains(has));
        }
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(drawn_lines(&mut p, &copy), "a [Why] c b d");
    }

    #[test]
    fn what_was_done_to_a_pages_line_is_taken_back() {
        let mut p = pages();
        let (page, b) = abc(&mut p);
        let (x, y) = (child(&mut p, &page, "X", "page"), child(&mut p, &page, "Y", "page"));
        edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&y), "after": b[0] }]));
        edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&y), "after": b[2] }]));
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": line(&y) }]));
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": b[1] }]));
        assert_eq!(drawn_lines(&mut p, &page), "a c [X]");
        let mut go = |what: &str, want: &str| {
            let r = p.handle(&json!({ "do": what, "page": page })).unwrap();
            assert_eq!(drawn_lines(&mut p, &page), want);
            (r["pages"].clone(), r["at"]["block"].clone())
        };
        go("undo", "a b c [X]");
        assert_eq!(go("undo", "a b c [Y] [X]").0, true);
        assert_eq!(go("undo", "a [Y] b c [X]"), (json!(false), json!(line(&y))));
        go("redo", "a b c [Y] [X]");
        assert_eq!(go("redo", "a b c [X]").0, true);
        go("undo", "a b c [Y] [X]");
        // put back by hand meanwhile: that step has nothing left to do
        p.handle(&json!({ "do": "redo", "page": page })).unwrap();
        p.handle(&json!({ "do": "put_back", "page": y })).unwrap();
        p.handle(&json!({ "do": "undo", "page": page })).unwrap();
        assert_eq!(drawn_lines(&mut p, &page), "a [Y] b c [X]");
        assert!(titles(&mut p).contains("X"), "{x}");
    }

    // One deletes the line while another writes in the page: it is in Deleted,
    // and put back it stands in its place with every word, on both
    #[test]
    fn a_line_that_goes_while_another_writes_in_its_page_loses_nothing() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, l) = abc(&mut a);
        let x = child(&mut a, &page, "X", "page");
        edit(&mut a, &page, json!([{ "do": "move_block", "block": line(&x), "after": l[0] }]));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let blk = b.handle(&json!({ "do": "read", "page": x })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
        edit(&mut a, &page, json!([{ "do": "delete_block", "block": line(&x) }]));
        writes(&mut b, &x, &blk, "written meanwhile");
        let deep = child(&mut b, &x, "Deep", "page");
        for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); a.free_pages().unwrap(); b.free_pages().unwrap(); }
        for p in [&mut a, &mut b] {
            assert_eq!(drawn_lines(p, &page), "a b c");
            assert_eq!(p.handle(&json!({ "do": "deleted" })).unwrap()["pages"][0]["id"], json!(x));
            assert!(p.find(&deep).is_some(), "a page put in it meanwhile stands at the top");
        }
        b.handle(&json!({ "do": "put_back", "page": x })).unwrap();
        b.push(&mut mb).unwrap();
        a.pull(&ma).unwrap();
        for p in [&mut a, &mut b] {
            assert_eq!(drawn_lines(p, &page), "a [X] b c");
            assert_eq!(texts(p, &x), "written meanwhile");
        }
    }

    // Two devices put the same line somewhere at the same time: it is there
    // once, in one place on both, also after each moves it again
    #[test]
    fn a_line_written_on_two_devices_stands_once() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, _) = abc(&mut a);
        let x = child(&mut a, &page, "X", "page");
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let ids = |p: &mut Pages| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap().to_string()).filter(|i| !i.starts_with("page:")).collect::<Vec<_>>();
        for (i, j) in [(0, 1), (2, 0), (1, 1), (0, 2)] {
            let (ia, ib) = (ids(&mut a), ids(&mut b));
            edit(&mut a, &page, json!([{ "do": "move_block", "block": line(&x), "after": ia[i] }]));
            edit(&mut b, &page, json!([{ "do": "move_block", "block": line(&x), "after": ib[j] }]));
            for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
            let has = drawn_lines(&mut a, &page);
            assert_eq!(has, drawn_lines(&mut b, &page));
            assert_eq!(has.matches("[X]").count(), 1, "{has}");
        }
    }

    // An app from before lines takes one for an empty line of text: typed in,
    // made a heading, joined or deleted there, the words and the page stay
    #[test]
    fn what_an_older_app_does_to_a_line_loses_neither_words_nor_page() {
        for what in ["types", "heading", "deletes"] {
            let mut p = pages();
            let (page, l) = abc(&mut p);
            let x = child(&mut p, &page, "X", "page");
            edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&x), "after": l[0] }]));
            let d = p.pages.get_mut(&unhex(&page).unwrap()).unwrap();
            let b = d.blocks()[1].id.clone();
            match what { "types" => d.splice(&b, 0, 0, "words").unwrap(), "heading" => { d.splice(&b, 0, 0, "words").unwrap(); d.set_block_type(&b, "h1").unwrap() } _ => d.delete_block(&b).unwrap() }
            let want = match what { "types" => "a [X] words b c", "heading" => "a words b c [X]", _ => "a b c [X]" };
            assert_eq!(drawn_lines(&mut p, &page), want, "{what}");
            if what == "deletes" { continue; }
            edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "more words" }, { "do": "move_block", "block": line(&x), "after": null }]));
            assert_eq!(drawn_lines(&mut p, &page), "[X] a more words b c", "{what}");
            edit(&mut p, &page, json!([{ "do": "delete_block", "block": b }]));
            assert_eq!(drawn_lines(&mut p, &page), "[X] a b c", "{what}");
        }
    }

    // A version put back changes where the lines stand, never which pages are inside
    #[test]
    fn a_version_put_back_keeps_the_pages_inside() {
        let mut p = pages();
        let (page, l) = abc(&mut p);
        let x = child(&mut p, &page, "X", "page");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&x), "after": l[0] }]));
        let v = p.page_doc(&page).unwrap().history().unwrap()[0].clone();
        let y = child(&mut p, &page, "Y", "page");
        edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&y), "after": null }, { "do": "move_block", "block": line(&x), "after": null }]));
        let at = |what: &str| json!({ "do": what, "page": page, "peer": v.peer, "counter": v.counter });
        let old = p.handle(&at("history_view")).unwrap();
        assert_eq!((&old["blocks"][1]["type"], &old["blocks"][1]["title"]), (&json!("page"), &json!("X")));
        p.handle(&at("history_restore")).unwrap();
        assert_eq!(drawn_lines(&mut p, &page), "a [X] b c [Y]");
    }

    // cargo test --release cost_of_lines -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_lines() {
        for n in [10, 1_000, 10_000] {
            let mut p = pages();
            let (page, l) = abc(&mut p);
            let mut last = String::new();
            for _ in 0..n { last = p.handle(&json!({ "do": "add_page", "section": "private", "parent": page })).unwrap()["id"].as_str().unwrap().to_string(); }
            let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
            let t = std::time::Instant::now();
            p.handle(&json!({ "do": "read", "page": page })).unwrap();
            let read = ms(t);
            let mut mv = || { let t = std::time::Instant::now(); edit(&mut p, &page, json!([{ "do": "move_block", "block": line(&last), "after": l[0] }])); ms(t) };
            let (one, two) = (mv(), mv());
            println!("{n} pages inside: read {read:.1} ms, the first move of the last one {one:.1} ms, the next {two:.1} ms");
        }
    }

    // What others wrote in a deleted table, or in the comments of a deleted
    // page, is taken all the same, and is there once it is put back
    #[test]
    fn a_deleted_table_takes_what_was_written_in_it() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let table = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let (page, block) = first(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        b.handle(&json!({ "do": "db_edit", "page": table, "edits": [{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "milk" }] })).unwrap();
        b.handle(&json!({ "do": "comment_add", "page": page, "block": block, "text": "why" })).unwrap();
        b.push(&mut mb).unwrap();
        for p in [&table, &page] { a.handle(&json!({ "do": "delete_page", "page": p })).unwrap(); }
        a.push(&mut ma).unwrap();
        a.pull(&ma).unwrap();
        assert!(a.problems().is_empty(), "{:?}", a.problems());
        for p in [&table, &page] { a.handle(&json!({ "do": "put_back", "page": p })).unwrap(); }
        assert_eq!(a.handle(&json!({ "do": "db_read", "page": table })).unwrap()["rows"][0]["cells"]["name"], "milk");
        assert_eq!(a.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"].as_array().unwrap().len(), 1);
    }

    // What the build before wrote of a large page for a removed device was
    // without its history, and noted as written: written again, in pieces, once,
    // by two devices at a time, also when the first try fails and the app ends
    #[test]
    fn a_large_page_noted_as_written_without_its_history_is_written_again_once() {
        let w = World::default();
        let all = vec![public(1), public(2), public(3)];
        let [mut ma, mut mb, mut mc] = [1, 2, 3].map(|n| mem(&w, n, vec![all.clone()]));
        let (mut a, mut b, mut c) = (Pages::new(ma.device()), Pages::new(mb.device()), Pages::new(mc.device()));
        let (page, block) = long_page(&mut a, &mut ma, 60, false);
        b.pull(&mb).unwrap();
        types(&mut b, &mut mb, &page, &block, "theirs").unwrap();
        for (p, m) in [(&mut a, &mut ma), (&mut c, &mut mc)] {
            p.pull(m).unwrap();
            m.links.push(vec![public(1), public(3)]);
            p.pull(m).unwrap();
            p.push(m).unwrap();
        }
        drop((a, c));
        let snaps = || w.files.borrow().keys().filter(|k| k.contains(&format!("{page}/s/"))).count();
        assert!(snaps() > 0);
        // as the build before left it
        w.files.borrow_mut().retain(|k, _| !k.contains("/s/"));
        for m in [&mut ma, &mut mc] {
            let mut s: Value = serde_json::from_slice(&m.kept("state").unwrap().unwrap()).unwrap();
            assert!(!s["snapped_to"].as_array().unwrap().is_empty());
            s["repair"] = json!(2);
            m.keep("state", &serde_json::to_vec(&s).unwrap()).unwrap();
        }
        let start = |m: &mut Mem| { let mut p = Pages::new(m.device()); p.restore(m).unwrap(); p.pull(m).unwrap(); let sent = p.push(m); (p, sent) };
        ma.saves_full = true;
        assert!(start(&mut ma).1.is_err());
        assert_eq!(snaps(), 0);
        ma.saves_full = false;
        let (mut a, _) = start(&mut ma);
        let (mut c, _) = start(&mut mc);
        let n = snaps();
        assert!(n >= 2, "each of the two wrote it");
        for _ in 0..2 { start(&mut ma).1.unwrap(); start(&mut mc).1.unwrap(); }
        assert_eq!(snaps(), n, "written once");
        let mut links = ma.links.clone();
        links.push(vec![public(1), public(3), public(4)]);
        let md = mem(&w, 4, links);
        let mut d = Pages::new(md.device());
        for _ in 0..3 { d.pull(&md).unwrap(); a.pull(&ma).unwrap(); c.pull(&mc).unwrap(); }
        let has = texts(&mut a, &page);
        assert!(has.starts_with("theirs"));
        assert!(texts(&mut c, &page) == has && texts(&mut d, &page) == has, "joined: {:?}", d.problems());
        assert!(d.problems().is_empty(), "{:?}", d.problems());
    }

    // Put back while the disk is full: said, and pressed again it is kept, once
    // and whole, without the box and after a restart. Not pressed again, it is
    // in the list still after a restart
    #[test]
    fn what_a_full_disk_refused_to_put_back_is_put_back_by_the_next_press() {
        for again in [true, false] { for what in ["page", "row", "column"] {
            let (mut ma, _, _) = two();
            let mut a = Pages::new(ma.device());
            let table = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
            let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
            let inner = a.handle(&json!({ "do": "add_page", "section": "private", "parent": page })).unwrap()["id"].as_str().unwrap().to_string();
            let db = |e: Value| json!({ "do": "db_edit", "page": table, "edits": e });
            a.handle(&db(json!([{ "do": "add_column", "column": "c", "def": { "name": "Note", "type": "text" } }, { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "milk" }, { "do": "set_cell", "row": "r1", "prop": "c", "value": "two" }]))).unwrap();
            let state = |p: &mut Pages| {
                let r = p.handle(&json!({ "do": "db_read", "page": table })).unwrap();
                (r["rows"].clone(), r["columns"].clone(), r["deleted"].clone(), p.find(&page).is_some() && p.find(&inner).is_some(), p.deleted(PRIVATE).len())
            };
            let whole = state(&mut a);
            let (go, back) = match what {
                "page" => (json!({ "do": "delete_page", "page": page }), json!({ "do": "put_back", "page": page })),
                "row" => (db(json!([{ "do": "delete_row", "row": "r1" }])), db(json!([{ "do": "put_back_row", "row": "r1" }]))),
                _ => (db(json!([{ "do": "remove_column", "column": "c" }])), db(json!([{ "do": "put_back_column", "column": "c" }]))),
            };
            a.handle(&go).unwrap();
            a.after_edit(&mut ma).unwrap();
            let gone = state(&mut a);
            assert_ne!(gone, whole, "{what}");
            ma.disk_full = true;
            for _ in 0..2 {
                a.handle(&back).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert!(a.after_edit(&mut ma).unwrap_err().contains("its disk does not take it"), "{what}");
            }
            ma.disk_full = false;
            if again {
                a.handle(&back).unwrap_or_else(|e| panic!("{what}: {e}"));
                a.after_edit(&mut ma).unwrap();
            }
            drop(a);
            let mut a = Pages::new(ma.device());
            assert!(a.restore(&ma).unwrap());
            assert!(state(&mut a) == if again { whole } else { gone }, "{what}, pressed again: {again}");
        } }
    }

    // One device deletes a row and puts it back; another, offline all the while
    // or only until the row was deleted, has written in it and moved it
    #[test]
    fn a_row_put_back_has_what_was_written_and_moved_offline() {
        for seen_first in [false, true] {
            let (mut ma, mut mb, _) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let page = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
            let db = |p: &mut Pages, e: Value| p.handle(&json!({ "do": "db_edit", "page": page, "edits": e })).map(|_| ()).unwrap();
            let name = |row: &str, v: &str| json!({ "do": "set_cell", "row": row, "prop": "name", "value": v });
            db(&mut a, json!([{ "do": "add_row", "row": "r1" }, name("r1", "milk"), { "do": "add_row", "row": "r2" }, name("r2", "tea"), { "do": "add_row", "row": "r3" }, name("r3", "salt")]));
            a.push(&mut ma).unwrap();
            b.pull(&mb).unwrap();
            db(&mut a, json!([{ "do": "delete_row", "row": "r1" }]));
            a.push(&mut ma).unwrap();
            db(&mut b, json!([name("r1", "milk, two")]));
            let id = unhex(&page).unwrap();
            b.pages.get_mut(&id).unwrap().move_row(0, 2).unwrap();
            if seen_first { b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); }
            db(&mut a, json!([{ "do": "put_back_row", "row": "r1" }]));
            for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); }
            for p in [&mut a, &mut b] {
                let r = p.handle(&json!({ "do": "db_read", "page": page })).unwrap();
                let names: Vec<&str> = r["rows"].as_array().unwrap().iter().map(|r| r["cells"]["name"].as_str().unwrap()).collect();
                assert_eq!(names, ["tea", "salt", "milk, two"], "seen first: {seen_first}");
                assert_eq!(r["deleted"], 0);
            }
        }
    }

    // A row or a column goes on one device while another writes in it, and two
    // devices put it back: the words are there, and it is there once
    #[test]
    fn a_row_that_goes_while_another_writes_in_it_keeps_what_was_written() {
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let page = a.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let db = |p: &mut Pages, e: Value| p.handle(&json!({ "do": "db_edit", "page": page, "edits": e })).map(|_| ());
        let cell = |row: &str, prop: &str, v: &str| json!({ "do": "set_cell", "row": row, "prop": prop, "value": v });
        db(&mut a, json!([{ "do": "add_column", "column": "c", "def": { "name": "Note", "type": "text" } }, { "do": "add_row", "row": "r1" }, cell("r1", "name", "milk"), { "do": "add_row", "row": "r2" }, cell("r2", "name", "tea")])).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        db(&mut a, json!([{ "do": "delete_row", "row": "r1" }, { "do": "remove_column", "column": "c" }])).unwrap();
        db(&mut b, json!([cell("r1", "name", "milk, two"), cell("r2", "c", "green")])).unwrap();
        let mut round = |a: &mut Pages, b: &mut Pages| for _ in 0..2 { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        round(&mut a, &mut b);
        let shown = |p: &mut Pages| p.handle(&json!({ "do": "db_read", "page": page })).unwrap()["rows"].as_array().unwrap().iter()
            .map(|r| format!("{} {}", r["cells"]["name"].as_str().unwrap(), r["cells"]["c"].as_str().unwrap_or("-"))).collect::<Vec<_>>();
        for p in [&mut a, &mut b] {
            assert_eq!(p.handle(&json!({ "do": "db_deleted", "page": page })).unwrap()["rows"][0]["name"], "milk, two");
            db(p, json!([{ "do": "put_back_row", "row": "r1" }, { "do": "put_back_column", "column": "c" }])).unwrap();
        }
        round(&mut a, &mut b);
        for p in [&mut a, &mut b] { assert_eq!(shown(p), ["tea green", "milk, two -"]); }
        // moved on one while it goes on the other: it is deleted, and is put back once
        let id = unhex(&page).unwrap();
        a.pages.get_mut(&id).unwrap().move_row(0, 1).unwrap();
        db(&mut b, json!([{ "do": "delete_row", "row": "r2" }])).unwrap();
        round(&mut a, &mut b);
        for p in [&mut a, &mut b] { assert_eq!(shown(p), ["milk, two -"]); }
        db(&mut b, json!([{ "do": "put_back_row", "row": "r2" }])).unwrap();
        round(&mut a, &mut b);
        for p in [&mut a, &mut b] { let mut v = shown(p); v.sort(); assert_eq!(v, ["milk, two -", "tea green"]); }
        // put back on both: deleted once, it is gone
        db(&mut a, json!([{ "do": "delete_row", "row": "r1" }])).unwrap();
        round(&mut a, &mut b);
        for p in [&mut a, &mut b] { assert_eq!(shown(p), ["tea green"]); }
    }

    // Names nobody can read, far past this device's numbers or just past them:
    // the numbers go on, and what is typed reaches the others
    #[test]
    fn a_name_far_past_the_last_number_takes_none() {
        for far in [vec![LAST_BUT_ONE], vec![LAST_BUT_ONE, LAST_BUT_ONE + 1], vec![900, 1_800, 2_700, LAST_BUT_ONE], vec![3], vec![5_000, 5_001]] {
            let (mut ma, mb, mut files) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, block) = first(&mut a);
            types(&mut a, &mut ma, &page, &block, "one").unwrap();
            for n in &far { files.borrow_mut().insert(object_path(&unhex(&page).unwrap(), &public(1), *n), vec![]); }
            for text in ["one two", "one two three", "one two three four"] {
                let mut h = NoRead(&mut ma);
                // the app starts again: the names there are looked at
                a = Pages::new(h.device());
                a.restore(&h).unwrap();
                a.pull(&h).unwrap();
                types(&mut a, &mut h, &page, &block, text).unwrap();
                assert!(!a.problems().iter().any(|p| p.contains("is not sent")), "{far:?}: {:?}", a.problems());
            }
            b.pull(&NoRead(&mut mem(&mb.w, 2, mb.links.clone()))).unwrap();
            assert_eq!(texts(&mut b, &page), "one two three four", "{far:?}: {:?}", b.problems());
            let _ = &mut files;
        }
    }
    const LAST_BUT_ONE: u64 = 9_999_999_999_999_998;
    // an empty object cannot be read
    struct NoRead<'a>(&'a mut Mem);
    impl Objects for NoRead<'_> {
        fn list(&self, p: &str) -> Vec<String> { self.0.list(p) }
        fn stamps(&self, p: &str) -> HashMap<String, (u64, u64)> { self.0.stamps(p) }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { self.0.get(p).and_then(|b| if b.is_empty() { Err("not now".into()) } else { Ok(b) }) }
        fn grow(&mut self, p: &str, b: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> { self.0.grow(p, b, on) }
        fn waiting(&mut self, p: Vec<String>) -> HashSet<String> { self.0.waiting(p) }
        fn put(&mut self, p: &str, b: &[u8]) -> Result<(), String> { self.0.put(p, b) }
        fn sign(&self, m: &[u8]) -> [u8; 64] { self.0.sign(m) }
        fn device(&self) -> DeviceKey { self.0.device() }
        fn chain(&self) -> Chain { self.0.chain() }
        fn keep(&mut self, n: &str, b: &[u8]) -> Result<(), String> { self.0.keep(n, b) }
        fn kept(&self, n: &str) -> Result<Option<Vec<u8>>, String> { self.0.kept(n) }
    }

    // Refused under a name, then written anew under it by the device it names:
    // the new one is read, the old one not asked for again before
    #[test]
    fn a_refused_object_written_anew_is_read() {
        let (mut ma, mb, files) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, block) = first(&mut a);
        types(&mut a, &mut ma, &page, &block, "one").unwrap();
        b.pull(&mb).unwrap();
        let last = files.borrow().keys().filter(|k| k.contains(&format!("{page}/u/"))).count() as u64;
        let name = object_path(&unhex(&page).unwrap(), &public(1), last + 1);
        ma.w.clock.set(5);
        ma.put(&name, b"rubbish").unwrap();
        b.pull(&mb).unwrap();
        assert!(!b.problems().is_empty() && b.unread(&mb).is_empty());
        // (the other has not seen it)
        files.borrow_mut().remove(&name);
        ma.w.clock.set(9);
        types(&mut a, &mut ma, &page, &block, "one two").unwrap();
        assert!(files.borrow().contains_key(&name));
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "one two");
        assert!(b.problems().is_empty(), "{:?}", b.problems());
    }

    // Refused, written anew and refused again, this time by the engine: not read
    // at every pull
    #[test]
    fn an_object_refused_twice_is_not_read_again_and_again() {
        let (mut ma, mb, files) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, block) = first(&mut a);
        types(&mut a, &mut ma, &page, &block, "one").unwrap();
        let old = ma.disk.borrow().clone();
        types(&mut a, &mut ma, &page, &block, "one two").unwrap();
        b.pull(&mb).unwrap();
        let last = files.borrow().keys().filter(|k| k.contains(&format!("{page}/u/"))).count() as u64;
        let name = |n: u64| object_path(&unhex(&page).unwrap(), &public(1), n);
        ma.w.clock.set(5);
        ma.put(&name(last + 1), b"rubbish").unwrap();
        b.pull(&mb).unwrap();
        // another writing of the same place, under the next name
        files.borrow_mut().remove(&name(last + 1));
        *ma.disk.borrow_mut() = old;
        ma.w.clock.set(9);
        let mut a = Pages::new(ma.device());
        a.restore(&ma).unwrap();
        types(&mut a, &mut ma, &page, &block, "one other").unwrap();
        assert!(files.borrow().contains_key(&name(last + 1)), "{:?}", files.borrow().keys());
        b.pull(&mb).unwrap();
        assert!(b.problems().iter().any(|p| p.contains("the engine took none")), "{:?}", b.problems());
        assert!(b.unread(&mb).is_empty(), "asked for again: {:?}", b.unread(&mb));
    }

    // Two devices delete it, neither knowing of the other, and it has come back
    // for one before the other's deletion is heard: that one had not seen the words either
    #[test]
    fn a_second_deletion_takes_only_what_it_had_seen() {
        for join in [false, true] {
            for writer in [0, 1] {
                let (mut m, mut p, page, ids) = three();
                writes(&mut p[1], &page, &ids[1], "twoXY");
                p[1].push(&mut m[1]).unwrap();
                for i in [0, 2] { takes_away(&mut p[i], &page, &ids, join); }
                p[0].push(&mut m[0]).unwrap();
                p[writer].pull(&m[writer]).unwrap();
                p[writer].push(&mut m[writer]).unwrap();
                p[2].push(&mut m[2]).unwrap();
                for _ in 0..3 { for i in 0..3 { p[i].pull(&m[i]).unwrap(); p[i].push(&mut m[i]).unwrap(); } }
                for (i, p) in p.iter_mut().enumerate() {
                    // (joined on both, line one has the letters of both)
                    let got = texts(p, &page);
                    assert_eq!(got, if join { "onetwotwo|XY|three" } else { "one|XY|three" }, "join {join}, back on {writer}, on {i}");
                }
            }
        }
    }

    // Deleted once more, it is gone, also where that crosses with its coming
    // back on another device; writing in it meanwhile brings only that back
    #[test]
    fn a_block_that_came_back_can_be_deleted() {
        for (late, again) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut m, mut p, page, ids) = three();
            writes(&mut p[1], &page, &ids[1], "twoXY");
            p[1].push(&mut m[1]).unwrap();
            takes_away(&mut p[0], &page, &ids, false);
            p[0].push(&mut m[0]).unwrap();
            // `late`: the third has both sides, and hears no more for now
            if late { p[2].pull(&m[2]).unwrap(); }
            for i in [0, 1] { p[i].pull(&m[i]).unwrap(); p[i].push(&mut m[i]).unwrap(); }
            for i in [0, 1] { p[i].pull(&m[i]).unwrap(); }
            assert_eq!(texts(&mut p[0], &page), "one|XY|three");
            takes_away(&mut p[0], &page, &ids, false);
            if again { writes(&mut p[1], &page, &ids[1], "XYZ"); }
            for _ in 0..3 { for i in 0..3 { p[i].push(&mut m[i]).unwrap(); p[i].pull(&m[i]).unwrap(); } }
            for i in 0..3 {
                assert_eq!(p[i].push(&mut m[i]).unwrap(), 0, "nothing more to do on {i}");
                assert_eq!(texts(&mut p[i], &page), if again { "one|Z|three" } else { "one|three" }, "late {late}, again {again}, on {i}");
            }
        }
    }

    // Text typed on a drawing the app no longer has (from before a lock), or in
    // a block it does not know, goes into the page as a block of its own: once,
    // only what the page has not, and it is there after a lock or a quit
    #[test]
    fn text_without_a_place_gets_a_block_of_its_own() {
        for (typed, want) in [
            // the block is there: what was added, behind it; keys that follow go on in it
            (vec!["one t", "one to", "one too"], "one| too|two|three"),
            // that edit had arrived, or an older one: nothing twice
            (vec!["one"], "one|two|three"),
            (vec!["on"], "one|two|three"),
        ] {
            for quit in [false, true] {
                let (mut m, mut p, page, ids) = three();
                for t in &typed {
                    let r = on(&mut p[0], &page, 1, json!([{ "do": "set_text", "block": ids[0], "text": t }]));
                    assert!(r["why"].is_null() && r["done"] == 1, "{r}");
                    assert_eq!(r["put"], true, "the window reads the page again");
                }
                p[0].after_edit(&mut m[0]).unwrap();
                // a lock sends first; a quit right after the answer does not
                if !quit { p[0].push(&mut m[0]).unwrap(); }
                let mut again = Pages::new(m[0].device());
                assert!(again.restore(&m[0]).unwrap());
                assert_eq!(texts(&mut again, &page), want, "{typed:?}, quit {quit}");
                again.push(&mut m[0]).unwrap();
                p[1].pull(&m[1]).unwrap();
                assert_eq!(texts(&mut p[1], &page), want);
            }
        }
        let (_, mut p, page, ids) = three();
        // where the block was; a block nobody knows: at the end, also words another line has
        takes_away(&mut p[0], &page, &ids, false);
        for (block, text) in [(ids[1].as_str(), "two and more"), ("new-9", "from before"), ("new-8", "ok"), ("new-6", "ok"), ("new-5", "three")] {
            let r = on(&mut p[0], &page, 1, json!([{ "do": "set_text", "block": block, "text": text }]));
            assert_eq!((&r["done"], &r["why"]), (&json!(1), &Value::Null));
        }
        assert_eq!(texts(&mut p[0], &page), "one| and more|three|from before|ok|ok|three");
        // what carries no words is refused as before, and what follows it goes on
        let r = on(&mut p[0], &page, 1, json!([{ "do": "set_type", "block": "new-7", "type": "bullet" }]));
        assert_eq!((&r["done"], r["why"].is_string()), (&json!(0), true));
        // the drawing it is on now: no block of its own
        let (_, n) = drawn(&mut p[0], &page, None);
        on(&mut p[0], &page, n, json!([{ "do": "set_text", "block": ids[0], "text": "one!" }]));
        assert_eq!(texts(&mut p[0], &page), "one!| and more|three|from before|ok|ok|three");
    }

    // the block made for such a text was deleted since: what follows gets another
    #[test]
    fn text_whose_new_block_was_deleted_gets_another() {
        let (_, mut p, page, ids) = three();
        let types = |p: &mut Pages, text: &str| on(p, &page, 1, json!([{ "do": "set_text", "block": ids[0], "text": text }]));
        types(&mut p[0], "one t");
        let made = p[0].pages[&unhex(&page).unwrap()].blocks()[1].id.clone();
        edit(&mut p[0], &page, json!([{ "do": "delete_block", "block": made }]));
        let r = types(&mut p[0], "one to");
        assert_eq!((&r["done"], &r["why"]), (&json!(1), &Value::Null));
        assert_eq!(texts(&mut p[0], &page), "one| to|two|three");
    }

    // the pages are opened anew after a lock: a drawing from before names none
    #[test]
    fn a_drawing_from_before_a_lock_is_not_taken_for_a_new_one() {
        let mut p = pages();
        let (page, block) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": block, "text": "kept" }]));
        let (_, old) = drawn(&mut p, &page, None);
        let mut p = pages();
        let (page, block) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": block, "text": "newer" }]));
        assert_ne!(drawn(&mut p, &page, None).1, old);
        // not over what is there now
        on(&mut p, &page, old, json!([{ "do": "set_text", "block": block, "text": "kept!" }]));
        assert_eq!(texts(&mut p, &page), "newer|kept!");
    }

    // run by hand: what a drawing costs once something came, and a key on it
    #[test]
    #[ignore]
    fn cost_of_a_key_on_an_older_drawing() {
        for blocks in [10usize, 1_000, 10_000] {
            let (mut ma, mut mb, _) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, one) = first(&mut a);
            for part in (0..blocks).collect::<Vec<_>>().chunks(500) {
                edit(&mut a, &page, part.iter().flat_map(|i| [json!({ "do": "add_block", "after": one, "new": format!("n{i}"), "type": "text" }),
                    json!({ "do": "set_text", "block": format!("n{i}"), "text": "a line of forty letters, more or less so" })]).collect());
                a.push(&mut ma).unwrap();
            }
            b.pull(&mb).unwrap();
            let time = |f: &mut dyn FnMut()| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1_000.0 };
            let (_, n) = drawn(&mut a, &page, None);
            let mut k = 0;
            let plain = time(&mut || for _ in 0..20 { k += 1; on(&mut a, &page, n, json!([{ "do": "set_text", "block": one, "text": format!("{k}") }])); }) / 20.0;
            let theirs = drawn(&mut b, &page, None).0[1].0.clone();
            types(&mut b, &mut mb, &page, &theirs, "theirs").unwrap();
            let id = unhex(&page).unwrap();
            let part = time(&mut || a.part(&id).unwrap());
            a.pull(&ma).unwrap();
            let older = time(&mut || for _ in 0..20 { k += 1; on(&mut a, &page, n, json!([{ "do": "set_text", "block": one, "text": format!("{k}") }])); }) / 20.0;
            println!("== {blocks} blocks: a key {plain:.2} ms; the copy once {part:.1} ms, a key on it {older:.2} ms");
        }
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

    // a new device reads by name: what the second device wrote comes before
    // what it builds on. One pull has all of it and says nothing
    #[test]
    fn a_new_device_takes_in_one_pull_what_was_read_before_what_it_builds_on() {
        let (ma, mut mb, _, _, page, block, _) = written(true);
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        types(&mut b, &mut mb, &page, &block, "one two three four").unwrap();
        let names = ma.list(&format!("{ROOT}{page}/u/"));
        assert_eq!(names[0], object_path(&unhex(&page).unwrap(), &mb.device(), 1));
        let mc = mem(&ma.w, 3, ma.links.clone());
        let mut c = Pages::new(mc.device());
        c.pull(&mc).unwrap();
        assert_eq!(texts(&mut c, &page), "one two three four");
        assert!(c.problems().is_empty() && c.unread(&mc).is_empty(), "{:?} {:?}", c.problems(), c.unread(&mc));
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
            for ask in ["open", "behind"] { assert_eq!(a.handle(&json!({ "do": ask })).unwrap()["behind"], a.why_behind()); }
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
                let notes: Vec<(String, String)> = (0..60).map(|i| (format!("Note {i}.md"), format!("{i} words {}\n\n", "x".repeat(900)).repeat(30))).collect();
                import::tests::bring(&mut a, &notes.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect::<Vec<_>>());
                a.push(&mut ma).unwrap();
            }
            let mut b = Pages::new(mb.device());
            let mut h = Hide { m: &mut mb, hidden: None, lies: false, no_room };
            b.pull(&h).unwrap();
            b.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": "and mine" }] })).unwrap();
            let kept = b.after_edit(&mut h);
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
        b.after_edit(&mut h).unwrap();
        let mut b = Pages::new(h.device());
        b.restore(&h).unwrap();
        assert!(texts(&mut b, &page) == more);
    }

    // the highest names there are, put there by another device: an edit goes
    // out under a name the others read, whether those can be read or not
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
                assert!(!a.problems().iter().any(|p| p.contains("is not sent")), "{top} {start} {hidden}: {:?}", a.problems());
                assert!(files.borrow().contains_key(&name(5)), "{top} {start} {hidden}");
                read("five");
                if hidden {
                    // it can be read after all: the numbers go on from the last one sent
                    h.hidden = None;
                    a.pull(&h).unwrap();
                    types(&mut a, &mut h, &page, &block, "six").unwrap();
                    assert!(files.borrow().contains_key(&name(6)), "{top} {start}");
                    read("six");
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
                // as every start does: core has what the disk here lacks
                a.pull(&h).unwrap();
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

    // The app ends with an edit in core's saves, which can go out from there:
    // the journal had it before, so the next start knows its number is used,
    // with no box to ask
    #[test]
    fn an_edit_is_in_the_journal_before_core_has_it() {
        let (mut ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        types(&mut a, &mut ma, &page, &block, "one").unwrap();
        types(&mut a, &mut ma, &page, &block, "one two").unwrap();
        edit(&mut a, &page, json!([{ "do": "set_text", "block": block, "text": "one two three" }]));
        a.after_edit(&mut ma).unwrap();
        *ma.disk.borrow_mut() = ma.at_grow.borrow().clone();
        ma.saves.borrow_mut().clear();
        files.borrow_mut().clear();
        let mut a = Pages::new(ma.device());
        a.restore(&ma).unwrap();
        assert_eq!(texts(&mut a, &page), "one two three");
    }

    // no box at all, and what this device kept is gone but for core's saves
    // (or for nothing but them: a journal that was not written): the edits
    // are there, and go out once
    #[test]
    fn edits_are_in_cores_saves_too() {
        for lost in [&["journal"][..], &["state"], &["journal", "state"]] {
            let (mut ma, mb, files) = two();
            let mut a = Pages::new(ma.device());
            let (page, block) = first(&mut a);
            types(&mut a, &mut ma, &page, &block, "sent").unwrap();
            ma.fail_puts = true;
            for t in ["sent, typed", "sent, typed offline"] {
                edit(&mut a, &page, json!([{ "do": "set_text", "block": block, "text": t }]));
                a.after_edit(&mut ma).unwrap();
            }
            drop(a);
            let before = files.borrow().len();
            for name in lost { ma.disk.borrow_mut().remove(*name); }
            let mut a = Pages::new(ma.device());
            a.restore(&ma).unwrap();
            a.pull(&ma).unwrap();
            assert_eq!(texts(&mut a, &page), "sent, typed offline", "{lost:?}");
            assert_eq!(a.push(&mut ma).unwrap(), 0, "{lost:?}: saved already");
            types(&mut a, &mut ma, &page, &block, "sent, typed offline, then on").unwrap();
            ma.fail_puts = false;
            a.push(&mut ma).unwrap();
            assert_eq!(files.borrow().len(), before + 2, "{lost:?}");
            let mut b = Pages::new(mb.device());
            b.pull(&mb).unwrap();
            assert!(b.problems().is_empty(), "{:?}", b.problems());
            assert_eq!(texts(&mut b, &page), "sent, typed offline, then on");
        }
    }

    // The other way round: what this device kept, without core's saves. It
    // counts nothing as sent that may still wait there, and sends it itself
    #[test]
    fn the_copy_here_alone_sends_what_core_had_not() {
        for locked in [true, false] {
            let (mut ma, mb, _) = two();
            let mut a = Pages::new(ma.device());
            let (page, block) = first(&mut a);
            types(&mut a, &mut ma, &page, &block, "sent").unwrap();
            ma.fail_puts = true;
            types(&mut a, &mut ma, &page, &block, "sent, then typed").unwrap();
            if locked { a.save(&mut ma, true).unwrap(); }
            ma.saves.borrow_mut().clear();
            ma.fail_puts = false;
            let mut a = Pages::new(ma.device());
            a.restore(&ma).unwrap();
            a.pull(&ma).unwrap();
            a.push(&mut ma).unwrap();
            let mut b = Pages::new(mb.device());
            b.pull(&mb).unwrap();
            assert_eq!(texts(&mut b, &page), "sent, then typed", "locked {locked}: {:?}", b.problems());
        }
    }

    // Locked while an edit or a snapshot is on its way: the key signs no more.
    // Neither is told as saved nor given to core, what was there stays as it
    // was, and the edit goes out after the unlock
    #[test]
    fn nothing_without_a_signature_is_saved() {
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        ma.fail_puts = true;
        types(&mut a, &mut ma, &page, &block, "told").unwrap();
        let saves = ma.saves.borrow().clone();
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        ma.locked = true;
        edit(&mut a, &page, json!([{ "do": "set_text", "block": block, "text": "in the middle" }]));
        assert_eq!(a.after_edit(&mut ma).unwrap_err(), "locked");
        assert_eq!(a.push(&mut ma).unwrap_err(), "locked");
        assert_eq!(*ma.saves.borrow(), saves);
        // the snapshot alone, with no edit to refuse first
        ma.locked = false;
        types(&mut a, &mut ma, &page, &block, "in the middle").unwrap();
        let saves = ma.saves.borrow().clone();
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        ma.locked = true;
        assert_eq!(a.push(&mut ma).unwrap_err(), "locked");
        assert_eq!(*ma.saves.borrow(), saves);
        (ma.locked, ma.fail_puts) = (false, false);
        let mut a = Pages::new(ma.device());
        a.restore(&ma).unwrap();
        a.pull(&ma).unwrap();
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        a.push(&mut ma).unwrap();
        assert!(files.borrow().keys().any(|k| k.contains("/s/")));
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        assert_eq!(texts(&mut b, &page), "in the middle");
    }

    // core's saves are lost with a snapshot that storage had not taken, and
    // the copy here says it was written: it is written again, once
    #[test]
    fn a_snapshot_lost_with_cores_saves_is_written_again() {
        for lost in [true, false] {
            let (mut ma, _, files) = two();
            let mut a = Pages::new(ma.device());
            let (page, block) = first(&mut a);
            types(&mut a, &mut ma, &page, &block, "one").unwrap();
            a.push(&mut ma).unwrap();
            a.sync.snapshot_due.insert(unhex(&page).unwrap());
            ma.fail_puts = true;
            a.push(&mut ma).unwrap();
            assert!(ma.saves.borrow().keys().any(|k| k.contains("/s/")));
            if lost { ma.saves.borrow_mut().clear(); }
            ma.fail_puts = false;
            let mut a = Pages::new(ma.device());
            a.restore(&ma).unwrap();
            for _ in 0..3 { a.pull(&ma).unwrap(); a.push(&mut ma).unwrap(); }
            let snaps: Vec<_> = files.borrow().keys().filter(|k| k.contains("/s/")).cloned().collect();
            assert_eq!(snaps.len(), 1, "lost {lost}: {snaps:?}");
            let bytes = files.borrow()[&snaps[0]].clone();
            let mut whole = Doc::new(unhex(&page).unwrap(), &public(9)).unwrap();
            whole.import(update::unpack(&bytes).unwrap().1).unwrap();
            assert_eq!(plain(&whole.blocks()[0]), "one");
        }
    }

    // The same for a page too large for one object, whichever of them was lost
    #[test]
    fn a_large_snapshot_that_lost_any_of_its_objects_is_written_again() {
        for lost in [0, 1, usize::MAX] {
            let (mut ma, _, files) = two();
            let mut a = Pages::new(ma.device());
            ma.fail_puts = true;
            let (page, _) = long_page(&mut a, &mut ma, 60, false);
            let snaps: Vec<_> = ma.saves.borrow().keys().filter(|k| k.contains(&format!("{page}/s/"))).cloned().collect();
            assert!(snaps.len() > 1, "in several: {snaps:?}");
            match snaps.get(lost) { Some(p) => drop(ma.saves.borrow_mut().remove(p)), None => ma.saves.borrow_mut().retain(|k, _| !snaps.contains(k)) }
            ma.fail_puts = false;
            // a start with no room for it, then one with
            for full in [true, false] {
                ma.saves_full = full;
                a = Pages::new(ma.device());
                a.restore(&ma).unwrap();
                for _ in 0..3 { a.pull(&ma).unwrap(); assert_eq!(a.push(&mut ma).is_err(), full); }
            }
            let mut whole = Doc::new(unhex(&page).unwrap(), &public(9)).unwrap();
            for (_, b) in files.borrow().iter().filter(|(k, _)| k.contains(&format!("{page}/s/"))) { whole.import(update::unpack(b).unwrap().1).unwrap(); }
            let all = |d: &Doc| d.blocks().iter().map(plain).collect::<Vec<_>>();
            assert_eq!(all(&whole), all(&a.pages[&unhex(&page).unwrap()]), "lost {lost}");
        }
    }

    // A snapshot is taken while this device's newest object still grows. What
    // the snapshot covers goes after thirty days, that object never: what it
    // grew by later is in no snapshot, and a device that lost what it kept
    // counts on from it
    #[test]
    fn clean_up_leaves_the_newest_object() {
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        for t in ["one", "one two"] { types(&mut a, &mut ma, &page, &block, t).unwrap(); a.push(&mut ma).unwrap(); }
        ma.fail_puts = true;
        types(&mut a, &mut ma, &page, &block, "one two three").unwrap();
        a.sync.snapshot_due.insert(unhex(&page).unwrap());
        a.push(&mut ma).unwrap();
        // the same object, after the snapshot
        ma.now += 500;
        types(&mut a, &mut ma, &page, &block, "one two three four").unwrap();
        ma.fail_puts = false;
        a.push(&mut ma).unwrap();
        ma.w.clock.set(31 * 24 * 3600);
        a.push(&mut ma).unwrap();
        let left: Vec<String> = files.borrow().keys().filter(|k| k.contains(&format!("{page}/u/"))).cloned().collect();
        assert!(left.len() == 1 && left[0].ends_with("/0000000000000003"), "{left:?}");
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "one two three four", "{:?}", b.problems());
        ma.disk.borrow_mut().clear();
        let mut a = Pages::new(ma.device());
        a.read_own_first(None);
        a.pull(&ma).unwrap();
        assert!(a.caught_up(&ma));
        types(&mut a, &mut ma, &page, &block, "one two three four five").unwrap();
        a.push(&mut ma).unwrap();
        assert!(files.borrow().keys().any(|k| k.contains(&format!("{page}/u/")) && k.ends_with("/0000000000000004")));
        b.pull(&mb).unwrap();
        assert_eq!(texts(&mut b, &page), "one two three four five", "{:?}", b.problems());
    }

    // an object core has sent grows no more: what is typed next goes into the
    // next one, whole, and the one another device has read stays as it was
    #[test]
    fn an_object_that_was_sent_grows_no_more() {
        let (mut ma, mb, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, block) = first(&mut a);
        let mut b = Pages::new(mb.device());
        let mut last = String::new();
        for i in 0..5 {
            for _ in 0..3 {
                last.push_str(&format!(" {i}"));
                edit(&mut a, &page, json!([{ "do": "set_text", "block": block, "text": last }]));
                a.after_edit(&mut ma).unwrap();
                ma.now += 500;
            }
            // a pause: storage takes it with the next edit's save, at the latest
            ma.now += 3_000;
            b.pull(&mb).unwrap();
        }
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert!(b.problems().is_empty(), "{:?}", b.problems());
        assert_eq!(texts(&mut b, &page), last);
        let objects = files.borrow().keys().filter(|k| k.contains(&page)).count();
        assert_eq!(objects, 5, "one for each stretch of typing");
    }

    // a page made, the device locked before any write went out, then unlocked
    #[test]
    fn a_page_made_just_before_a_lock_reaches_the_other_device() {
        let (mut ma, mb, _) = two();
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        edit(&mut a, &page, json!([{ "do": "set_title", "title": "Trip plan" }, { "do": "set_text", "block": blk, "text": "Book the train" }]));
        a.after_edit(&mut ma).unwrap();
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
        // in the journal alone: core's saves had no room for it
        ma.saves_full = true;
        assert!(a.after_edit(&mut ma).is_err());
        ma.saves_full = false;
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
        let files: Vec<(String, String)> = (0..30).map(|i| (format!("Vault/Folder {}/Note {i}.md", i % 3), format!("# Note {i}\n\nbody {i}"))).collect();
        assert!(import::tests::bring(&mut a, &files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect::<Vec<_>>()).1.is_empty());
        a.after_edit(&mut ma).unwrap();
        a.save(&mut ma, true).unwrap();
        drop(a);
        let mut back = Pages::new(ma.device());
        back.restore(&ma).unwrap();
        back.pull(&ma).unwrap();
        back.push(&mut ma).unwrap();
        let mut other = Pages::new(mb.device());
        other.pull(&mb).unwrap();
        assert_eq!(other.all_nodes().len(), 34, "30 notes in 3 folders of one: {:?}", other.problems());
        let titles: Vec<String> = other.all_nodes().into_iter().map(|(_, n, _)| n.title).collect();
        assert!((0..30).all(|i| titles.contains(&format!("Note {i}"))));
        assert!(other.problems().is_empty(), "{:?}", other.problems());
    }

    // no device had opened Pages before the one that wrote was removed
    #[test]
    fn pages_nobody_had_opened_are_read_after_their_device_left() {
        let w = World::default();
        let all = vec![public(1), public(2), public(3)];
        let mut ma = mem(&w, 1, vec![all.clone()]);
        let mut a = Pages::new(ma.device());
        let (page, blk) = first(&mut a);
        // several objects of one document, in several of the account's links
        for (i, t) in ["the", "the old", "the old laptop"].iter().enumerate() {
            edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": t }, { "do": "set_title", "title": format!("Recipe {i}") }]));
            a.push(&mut ma).unwrap();
            ma.links.push(all.clone());
        }
        let links: Vec<Vec<DeviceKey>> = ma.links.iter().cloned().chain([all[1..].to_vec()]).collect();
        let mut mb = mem(&w, 2, links.clone());
        let mut b = Pages::new(mb.device());
        let gone = |p: &mut Pages| !p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().iter().any(|n| n["id"] == *page);
        b.pull(&mb).unwrap();
        assert!(gone(&mut b) && b.refused() > 0, "nothing says yet that they count");
        let n = b.refused();
        b.pull(&mb).unwrap();
        assert_eq!(b.refused(), n, "and they are not tried over and over");
        // the line, then what the removed device still writes: that is in no line
        let line = mb.line_of(public(1));
        edit(&mut a, &page, json!([{ "do": "set_text", "block": blk, "text": "written after it left" }]));
        a.push(&mut ma).unwrap();
        // another device's line of the same says nothing of this one
        mb.left.borrow_mut().push((public(3), line.1.clone()));
        b.pull(&mb).unwrap();
        assert!(gone(&mut b));
        mb.left.borrow_mut().push(line);
        b.pull(&mb).unwrap();
        let seen = |p: &mut Pages| { let r = p.handle(&json!({ "do": "read", "page": page })).unwrap(); (r["title"].as_str().unwrap().to_string(), r["blocks"][0]["text"].as_str().unwrap().to_string()) };
        assert_eq!(seen(&mut b), ("Recipe 2".into(), "the old laptop".into()), "{:?}", b.problems());
        // it writes them down whole, so that one without the line (an older app) reads them too
        b.push(&mut mb).unwrap();
        let mc = mem(&w, 3, links);
        let mut c = Pages::new(mc.device());
        c.pull(&mc).unwrap();
        assert_eq!(seen(&mut c), ("Recipe 2".into(), "the old laptop".into()));
    }

    #[test]
    fn a_line_does_not_make_a_changed_object_count() {
        let w = World::default();
        let (mut ma, mb) = (mem(&w, 1, vec![vec![public(1), public(2)]]), mem(&w, 2, vec![vec![public(1), public(2)], vec![public(2)]]));
        let mut a = Pages::new(ma.device());
        first(&mut a);
        a.push(&mut ma).unwrap();
        for f in w.files.borrow_mut().values_mut() { *f.last_mut().unwrap() ^= 1; }
        // even where the line has what was changed: its device did not sign that
        mb.left.borrow_mut().push(mb.line_of(public(1)));
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert!(b.refused() > 0 && b.all_nodes().is_empty());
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
            ma.now = now;
            a.after_edit(&mut ma).unwrap();
        }
        a.push(&mut ma).unwrap();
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
        // in the journal alone: core's saves had no room for it
        ma.saves_full = true;
        assert!(a.after_edit(&mut ma).is_err());
        ma.saves_full = false;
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
        p.prefs.icons = vec!["🚀".into()];
        p.save(&mut ma, true).unwrap();
        let mut q = Pages::new(ma.device());
        assert!(q.restore(&ma).unwrap());
        let r = q.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!((r["blocks"][0]["text"].as_str(), r["icon"].as_str()), (Some("saved"), Some("🏠")));
        assert_eq!(q.prefs.resume, Some(false));
        assert_eq!(q.prefs.icons, ["🚀"]);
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
        assert!(p.handle(&json!({ "do": "import", "section": "private", "markdown": "x".repeat(30_000) })).is_ok(), "a long line is one like any other");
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
        // for a question asked of them: the person's own, never a shared section's
        p.set_spaces(vec![("ab".repeat(16), "Family".into())]);
        let theirs = p.handle(&json!({ "do": "add_page", "section": "ab".repeat(16) })).unwrap()["id"].as_str().unwrap().to_string();
        let own: Vec<String> = p.own().into_iter().map(|(id, _)| id).collect();
        assert!(own.contains(&a) && own.contains(&b) && !own.contains(&theirs));
        assert!(p.words_of(&a).unwrap().contains("tiles and Paint"));
    }

    #[test]
    fn search_takes_quotes_titles_and_times() {
        assert_eq!(terms("a \"b  C\" d\"e\" \"\" \"open  end"), ["a", "b c", "d", "e", "open end"]);
        let mut p = pages();
        let made: Vec<(String, String)> = (0..3).map(|_| first(&mut p)).collect();
        for (i, (title, text)) in [("Blue door", "red house"), ("House", "the blue old door"), ("Red blue", "door")].iter().enumerate() {
            edit(&mut p, &made[i].0, json!([{ "do": "set_title", "title": title }, { "do": "set_text", "block": made[i].1, "text": text }]));
        }
        let find = |p: &mut Pages, a: Value| -> Vec<String> {
            let mut all = json!({ "do": "search" });
            all.as_object_mut().unwrap().extend(a.as_object().unwrap().clone());
            p.handle(&all).unwrap()["hits"].as_array().unwrap().iter().map(|h| h["title"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(find(&mut p, json!({ "query": "blue door" })).len(), 3);
        assert_eq!(find(&mut p, json!({ "query": "\"blue door\"" })), ["Blue door"], "together, and not from a title into a text");
        assert_eq!(find(&mut p, json!({ "query": "house", "titles": true })), ["House"]);
        // the page changed on another device an hour from now is the newest, wherever its words are
        let now = p.handle(&json!({ "do": "edited", "page": made[0].0 })).unwrap();
        assert_eq!(now["mine"], true);
        let at = now["at"].as_i64().unwrap();
        assert!(at > 0 && now["made"].as_i64().unwrap() <= at);
        assert_eq!(find(&mut p, json!({ "query": "blue", "since": at + 1000 })), Vec::<String>::new());
        assert_eq!(find(&mut p, json!({ "query": "blue", "since": now["made"] })).len(), 3);
        p.edited_elsewhere(&made[2].0, [9; 32], &json!([{ "do": "set_text", "block": made[2].1, "text": "doors" }])).unwrap();
        assert_eq!(p.handle(&json!({ "do": "edited", "page": made[2].0 })).unwrap()["mine"], false);
        let order = p.handle(&json!({ "do": "search", "query": "blue", "sort": "changed" })).unwrap()["hits"].as_array().unwrap().iter().map(|h| h["at"].as_i64().unwrap()).collect::<Vec<_>>();
        assert!(order.windows(2).all(|w| w[0] >= w[1]));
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
        // the third is the line of the page inside
        assert_eq!(r["blocks"].as_array().unwrap().len(), 3);
        assert_eq!((r["blocks"][1]["type"].as_str(), r["blocks"][1]["text"].as_str(), r["blocks"][1]["checked"].as_bool()), (Some("todo"), Some("passport"), Some(true)));
        // right behind it, with its own copy of what is inside, and the original is as it was
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let tree = o["tree"].as_array().unwrap();
        assert!(tree.iter().find(|n| n["id"] == c.as_str()).unwrap()["parent"].is_null());
        let inside: Vec<&Value> = tree.iter().filter(|n| n["parent"] == c.as_str()).collect();
        assert_eq!(inside.len(), 1);
        assert_ne!(inside[0]["id"], child.as_str());
        assert_eq!((&r["blocks"][2]["type"], &r["blocks"][2]["page"]), (&json!("page"), &inside[0]["id"]));
        assert!(tree.iter().any(|n| n["id"] == child.as_str() && n["parent"] == a.as_str()));
        assert_eq!(p.handle(&json!({ "do": "read", "page": a })).unwrap()["title"], "Trip");
    }

    // Marks, props, lines, tables, their relations and what is deep inside: the
    // copy has its own of each, and writing in it leaves the original alone
    #[test]
    fn a_copy_is_whole_and_its_own() {
        let mut p = pages();
        let (page, l) = abc(&mut p);
        let page2 = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let tasks = child(&mut p, &page, "Tasks", "database");
        let x = child(&mut p, &page, "X", "page");
        let people = child(&mut p, &x, "People", "database");
        let far = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &page, json!([{ "do": "set_icon", "icon": "T" }, { "do": "set_text", "block": l[0], "text": "a\u{1f600} bold it" }, { "do": "mark", "block": l[0], "start": 4, "end": 8, "key": "bold" }, { "do": "mark", "block": l[0], "start": 6, "end": 11, "key": "italic" },
            { "do": "set_type", "block": l[1], "type": "photo" }, { "do": "set_prop", "block": l[1], "key": "photo", "value": "ab12" }, { "do": "move_block", "block": line(&x), "after": l[0] }]));
        let db = |p: &mut Pages, page: &str, edits: Value| { p.handle(&json!({ "do": "db_edit", "page": page, "edits": edits })).unwrap(); };
        db(&mut p, &people, json!([{ "do": "add_row", "row": "p1" }, { "do": "set_cell", "row": "p1", "prop": "name", "value": "Ann" }]));
        db(&mut p, &tasks, json!([{ "do": "add_column", "column": "who", "def": { "name": "Who", "type": "relation", "target": people } }, { "do": "add_column", "column": "far", "def": { "name": "Far", "type": "relation", "target": far } },
            { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "tiles" }, { "do": "set_cell", "row": "r1", "prop": "who", "value": ["p1"] }, { "do": "add_row", "row": "r2" }, { "do": "delete_row", "row": "r2" }]));
        let copy = |p: &mut Pages, page: &str| p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        let under = |p: &mut Pages, page: &str, title: &str| p.find(page).unwrap().1.children.iter().find(|n| n.title == title).unwrap().page.clone();
        let c = copy(&mut p, &page);
        let bare = |p: &mut Pages, page: &str| { let r = p.handle(&json!({ "do": "read", "page": page })).unwrap(); let mut b = r["blocks"].clone(); for b in b.as_array_mut().unwrap() { b["id"] = Value::Null; b["page"] = Value::Null; } (b, r["icon"].clone()) };
        assert_eq!(bare(&mut p, &c), bare(&mut p, &page));
        assert_eq!(p.sidebar("private").unwrap().pages().iter().map(|n| n.page.clone()).take(3).collect::<Vec<_>>(), [page.clone(), c.clone(), page2]);
        let (ct, cx) = (under(&mut p, &c, "Tasks"), under(&mut p, &c, "X"));
        let cp = under(&mut p, &cx, "People");
        assert!(![&tasks, &x, &people].contains(&&ct) && ct != cx);
        let r = p.handle(&json!({ "do": "db_read", "page": ct })).unwrap();
        let col = |id: &str| r["columns"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["target"].clone();
        assert_eq!((col("who"), col("far")), (json!(cp), json!(far)));
        assert_eq!((r["rows"].as_array().unwrap().len(), &r["rows"][0]["cells"]["name"], &r["rows"][0]["cells"]["who"]), (1, &json!("tiles"), &json!(["p1"])));
        db(&mut p, &cp, json!([{ "do": "set_cell", "row": "p1", "prop": "name", "value": "Bob" }]));
        assert_eq!(p.handle(&json!({ "do": "db_read", "page": people })).unwrap()["rows"][0]["cells"]["name"], "Ann");
        // one inside a page: its line right behind the first one's
        copy(&mut p, &x);
        assert_eq!(drawn_lines(&mut p, &page), "a\u{1f600} bold it [X] [X (copy)] b c [Tasks]");
        assert_eq!(drawn_lines(&mut p, &c), "a\u{1f600} bold it [X] b c [Tasks]");
    }

    // A copy made here is the same on another device
    #[test]
    fn a_copy_reaches_the_other_device() {
        let (mut ma, mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, _) = abc(&mut a);
        child(&mut a, &page, "X", "database");
        let c = a.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!(drawn_lines(&mut b, &c), "a b c [X]");
        assert!(b.problems().is_empty(), "{:?}", b.problems());
    }

    // A version put back has the marks it had
    #[test]
    fn a_version_put_back_keeps_its_marks() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "some bold" }, { "do": "mark", "block": b, "start": 5, "end": 9, "key": "bold" }]));
        let v = p.page_doc(&page).unwrap().history().unwrap()[0].clone();
        let was = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["spans"].clone();
        assert!(was[1]["marks"][0] == "bold");
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "" }]));
        p.handle(&json!({ "do": "history_restore", "page": page, "peer": v.peer, "counter": v.counter })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["spans"], was);
    }

    // What stood there right before is a time of its own, also when all of it was
    // written in the last minutes: looked at, and put back again
    #[test]
    fn the_page_before_a_version_was_put_back_is_in_its_history() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let shown = |p: &mut Pages, v: &Value, how: &str| p.handle(&json!({ "do": how, "page": page, "peer": v["peer"], "counter": v["counter"] })).unwrap();
        let words = |r: &Value| r["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
        let times = |p: &mut Pages| p.handle(&json!({ "do": "history", "page": page })).unwrap()["versions"].as_array().unwrap().clone();
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "as it was" }]));
        let old = { let v = p.page_doc(&page).unwrap().history().unwrap()[0].clone(); json!({ "peer": v.peer, "counter": v.counter }) };
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "typed just now" }]));
        assert_eq!(times(&mut p).len(), 1);
        shown(&mut p, &old, "history_restore");
        assert_eq!(words(&p.handle(&json!({ "do": "read", "page": page })).unwrap()), ["as it was"]);
        let all = times(&mut p);
        let seen: Vec<_> = all.iter().map(|v| words(&shown(&mut p, v, "history_view"))).collect();
        assert_eq!(seen, [["as it was"], ["typed just now"]]);
        shown(&mut p, &all[1], "history_restore");
        assert_eq!(words(&p.handle(&json!({ "do": "read", "page": page })).unwrap()), ["typed just now"]);
    }

    // Writing on is one time, a line made, joined or taken out too; several lines
    // gone at once are looked at as they were
    #[test]
    fn writing_is_one_time_and_many_lines_gone_begin_another() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let times = |p: &mut Pages| p.handle(&json!({ "do": "history", "page": page })).unwrap()["versions"].as_array().unwrap().clone();
        for i in 1..=20 { edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "a".repeat(i) }])); }
        edit(&mut p, &page, json!([{ "do": "split", "block": b, "at": 3, "new": "n", "type": "text" }, { "do": "split", "block": "n", "at": 3, "new": "m", "type": "text" }]));
        edit(&mut p, &page, json!([{ "do": "merge", "block": "m", "into": "n" }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": "n", "text": "" }]));
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": "n" }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "on" }]));
        assert_eq!(times(&mut p).len(), 1);
        edit(&mut p, &page, json!([{ "do": "add_block", "after": b, "new": "x", "type": "text" }, { "do": "set_text", "block": "x", "text": "two" }, { "do": "add_block", "after": "x", "new": "y", "type": "text" }]));
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": "x" }, { "do": "delete_block", "block": "y" }]));
        let all = times(&mut p);
        assert_eq!(all.len(), 2);
        let was = p.handle(&json!({ "do": "history_view", "page": page, "peer": all[1]["peer"], "counter": all[1]["counter"] })).unwrap();
        assert_eq!(was["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap()).collect::<Vec<_>>(), ["on", "two", ""]);
    }

    // cargo test --release cost_of_times -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_times() {
        for n in [1_000, 20_000] {
            let mut p = pages();
            let (page, b) = first(&mut p);
            for i in 0..n { edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "a".repeat(i % 60) }])); }
            let t = std::time::Instant::now();
            p.page_doc(&page).unwrap().history().unwrap();
            let bare = t.elapsed();
            let t = std::time::Instant::now();
            p.handle(&json!({ "do": "history", "page": page })).unwrap();
            println!("{n} edits: the changes {bare:?}, the times {:?}", t.elapsed());
        }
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
    fn links_and_colours_are_marks_that_say_which() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let mark = |start: u64, end: u64, key: &str, value: Value| json!({ "do": "mark", "block": b, "start": start, "end": end, "key": key, "on": !value.is_null(), "value": value });
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "red site plain" }, mark(0, 3, "color", json!("red")), mark(4, 8, "link", json!("https://a.example/")), mark(4, 8, "highlight", json!("blue"))]));
        let spans = |p: &mut Pages| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["spans"].clone();
        assert_eq!(spans(&mut p), json!([{ "text": "red", "marks": [], "color": "red" }, { "text": " ", "marks": [] },
            { "text": "site", "marks": [], "link": "https://a.example/", "highlight": "blue" }, { "text": " plain", "marks": [] }]));
        // a colour is typed on, a link is not
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "reds site plain" }, { "do": "set_text", "block": b, "text": "reds sites plain" }]));
        let s = spans(&mut p);
        assert_eq!((s[0]["text"].as_str(), s[2]["text"].as_str(), s[2].get("link").is_some()), (Some("reds"), Some("site"), true), "{s}");
        assert_eq!((s[3]["text"].as_str(), s[3].get("link"), s[3]["highlight"].as_str()), (Some("s"), None, Some("blue")), "{s}");
        edit(&mut p, &page, json!([mark(0, 16, "color", Value::Null), mark(0, 16, "link", Value::Null), mark(0, 16, "highlight", Value::Null)]));
        assert_eq!(spans(&mut p), Value::Null);
        for (key, v) in [("link", "javascript:alert(1)"), ("link", "file:///etc/passwd"), ("link", "commonty://x"), ("link", "https://a b"), ("link", ""), ("color", "#fff"), ("highlight", "url(x)"), ("bold", "red"), ("comment", "x")] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [mark(0, 1, key, json!(v))] })).is_err(), "{key} {v}");
        }
        // one that another device's version wrote says nothing here
        let id = unhex(&page).unwrap();
        let real = p.pages.get(&id).unwrap().blocks()[0].id.clone();
        for (key, v) in [("link", "javascript:alert(1)"), ("color", "expression(1)")] { p.pages.get_mut(&id).unwrap().mark(&real, 0, 3, key, &json!(v)).unwrap(); }
        assert_eq!(spans(&mut p), Value::Null);
    }

    #[test]
    fn a_page_is_exported_with_what_is_inside_it() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Trip" }, { "do": "set_text", "block": b, "text": "hello" }]));
        let inside = |p: &mut Pages, parent: &str, title: &str, kind: &str| {
            let id = p.handle(&json!({ "do": "add_page", "parent": parent, "section": "private", "kind": kind })).unwrap()["id"].as_str().unwrap().to_string();
            p.handle(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            id
        };
        let packing = inside(&mut p, &page, "Packing", "page");
        inside(&mut p, &packing, "Shoes", "page");
        let costs = inside(&mut p, &page, "Costs", "database");
        inside(&mut p, &page, "", "page");
        p.handle(&json!({ "do": "db_edit", "page": costs, "edits": [{ "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Hotel" },
            { "do": "add_column", "column": "c1", "def": { "name": "Price", "type": "number" } }, { "do": "set_cell", "row": "r1", "prop": "c1", "value": 120 },
            { "do": "add_column", "column": "c2", "def": { "name": "Day", "type": "date" } }, { "do": "set_cell", "row": "r1", "prop": "c2", "value": { "date": 86_400_000 } }] })).unwrap();
        let export = |p: &mut Pages, inside: bool, format: &str| p.handle(&json!({ "do": "export", "page": page, "format": format, "inside": inside })).unwrap();
        // alone: the pages inside by their names
        let alone = "# Trip\n\nhello\n\nPacking\n\nCosts\n\nUntitled\n";
        assert_eq!(export(&mut p, false, "markdown")["text"], alone);
        let all = export(&mut p, true, "markdown")["text"].as_str().unwrap().to_string();
        let at = |t: &str| all.find(t).unwrap_or_else(|| panic!("no {t} in {all}"));
        assert!(at("hello") < at("# Packing") && at("# Packing") < at("# Shoes") && at("# Shoes") < at("# Costs") && at("# Costs") < at("# Untitled"));
        assert!(all.contains("- Hotel, Price: 120, Day: 1970-01-02\n"), "{all}");
        let (name, bytes) = exported(&export(&mut p, true, "pdf")).unwrap();
        assert!(name == "Trip.pdf" && bytes.starts_with(b"%PDF-1.4"));
        assert_eq!(exported(&export(&mut p, false, "markdown")).unwrap(), ("Trip.md".into(), alone.as_bytes().to_vec()));
        assert!(export(&mut p, true, "html")["text"].as_str().unwrap().contains("<h2>Shoes</h2>"));
        assert!(export(&mut p, true, "pdf")["base64"].as_str().unwrap().len() > export(&mut p, false, "pdf")["base64"].as_str().unwrap().len());
        // the last page looked at stays the one the person exported from, not a table inside it
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["last"], json!(page));
    }

    #[test]
    fn a_line_is_copied_with_what_it_carries() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let child = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &page, json!([{ "do": "set_type", "block": b, "type": "toggle" }, { "do": "set_text", "block": b, "text": "Shop" }, { "do": "mark", "block": b, "start": 0, "end": 4, "key": "bold", "value": true },
            { "do": "add_block", "after": b, "new": "w1", "type": "todo" }, { "do": "set_text", "block": "w1", "text": "milk" }, { "do": "set_prop", "block": "w1", "key": "checked", "value": true }, { "do": "set_prop", "block": "w1", "key": "depth", "value": 1 },
            { "do": "add_block", "after": "w1", "new": "w2", "type": "text" }, { "do": "set_text", "block": "w2", "text": "end" }]));
        let line = format!("page:{child}");
        edit(&mut p, &page, json!([{ "do": "copy_blocks", "block": b, "blocks": [b, "w1", line], "after": "w1", "new": ["c1", "c2", "c3"] }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone();
        assert_eq!(r.iter().map(|x| x["text"].as_str().unwrap_or("-")).collect::<Vec<_>>(), ["Shop", "milk", "Shop", "milk", "end", ""]);
        assert_eq!((&r[2]["id"], &r[2]["type"], &r[2]["spans"]), (&json!("c1"), &json!("toggle"), &r[0]["spans"]));
        assert_eq!((&r[3]["id"], &r[3]["checked"], &r[3]["depth"]), (&json!("c2"), &json!(true), &json!(1)));
        // the copy is its own, and goes in one step
        edit(&mut p, &page, json!([{ "do": "set_text", "block": "c2", "text": "bread" }]));
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][1]["text"], "milk");
        for bad in [json!([]), json!(["c4", "c5"])] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "copy_blocks", "block": b, "blocks": [b], "after": b, "new": bad }] })).is_err());
        }
    }

    #[test]
    fn a_table_that_stands_in_a_page_is_kept_copied_and_exported_there() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Trip" }, { "do": "set_text", "block": b, "text": "hello" }]));
        let mut child = |kind: &str| p.handle(&json!({ "do": "add_page", "parent": page, "section": "private", "kind": kind })).unwrap()["id"].as_str().unwrap().to_string();
        let (costs, plain) = (child("database"), child("page"));
        edit(&mut p, &costs, json!([{ "do": "set_title", "title": "Costs" }]));
        p.handle(&json!({ "do": "db_edit", "page": costs, "edits": [{ "do": "add_column", "column": "c1", "def": { "name": "Price", "type": "number" } }, { "do": "add_row", "row": "r1" },
            { "do": "set_cell", "row": "r1", "prop": "name", "value": "Hotel" }, { "do": "set_cell", "row": "r1", "prop": "c1", "value": 120 }] })).unwrap();
        let inline = |of: &str, v: Value| json!([{ "do": "set_prop", "block": of, "key": "inline", "value": v }]);
        edit(&mut p, &page, inline(&format!("page:{costs}"), json!(true)));
        edit(&mut p, &page, inline(&format!("page:{plain}"), json!(true)));
        for (of, v) in [(b.clone(), json!(true)), (format!("page:{costs}"), json!("x"))] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": inline(&of, v) })).is_err());
        }
        p.handle(&json!({ "do": "open", "page": page })).unwrap();
        p.handle(&json!({ "do": "read", "page": page })).unwrap();
        p.handle(&json!({ "do": "db_read", "page": costs, "inside": true })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["last"], json!(page), "a table in the page is not the page looked at");
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        for id in [&page, &copy] {
            let r = p.handle(&json!({ "do": "read", "page": id })).unwrap()["blocks"].clone();
            assert_eq!(r.as_array().unwrap().iter().map(|b| b["inline"] == true).collect::<Vec<_>>(), [false, true, false], "only a database stands open");
        }
        // and in the page's past
        let v = p.handle(&json!({ "do": "history", "page": page })).unwrap()["versions"][0].clone();
        let was = p.handle(&json!({ "do": "history_view", "page": page, "peer": v["peer"], "counter": v["counter"] })).unwrap()["blocks"].clone();
        assert_eq!(was.as_array().unwrap().iter().filter(|b| b["inline"] == true).map(|b| b["page"].clone()).collect::<Vec<_>>(), [json!(costs)]);
        for inside in [false, true] {
            let md = p.handle(&json!({ "do": "export", "page": page, "format": "markdown", "inside": inside })).unwrap()["text"].as_str().unwrap().to_string();
            assert!(md.contains("### Costs\n\n| Name | Price |\n| --- | --- |\n| Hotel | 120 |\n"), "{md}");
            assert_eq!(md.matches("Hotel").count(), 1, "{md}");
        }
    }

    #[test]
    fn a_line_stands_as_deep_as_it_was_put_in_copies_and_exports_too() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let mut e = vec![json!({ "do": "set_type", "block": b, "type": "number" }), json!({ "do": "set_text", "block": b, "text": "one" })];
        for (i, (kind, text, depth)) in [("number", "in one", 1), ("text", "words", 2), ("number", "in two", 1), ("number", "two", 0), ("toggle", "fold", 0), ("text", "inside", 1), ("text", "too deep", 7)].iter().enumerate() {
            let (id, after) = (format!("n{i}"), if i == 0 { b.clone() } else { format!("n{}", i - 1) });
            e.extend([json!({ "do": "add_block", "after": after, "new": id, "type": kind }), json!({ "do": "set_text", "block": id, "text": text }), json!({ "do": "set_prop", "block": id, "key": "depth", "value": depth })]);
        }
        edit(&mut p, &page, json!(e));
        let sub = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &page, json!([{ "do": "set_prop", "block": format!("page:{sub}"), "key": "depth", "value": 1 }]));
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        for id in [&page, &copy] {
            let r = p.handle(&json!({ "do": "read", "page": id })).unwrap()["blocks"].clone();
            assert_eq!(r.as_array().unwrap().iter().map(|b| b["depth"].as_u64().unwrap_or(0)).collect::<Vec<_>>(), [0, 1, 2, 1, 0, 0, 1, 7, 1]);
        }
        for bad in [json!(9), json!(-1), json!("1"), Value::Null] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": b, "key": "depth", "value": bad }] })).is_err(), "{bad}");
        }
        let mut export = |f: &str| p.handle(&json!({ "do": "export", "page": page, "format": f })).unwrap()["text"].as_str().unwrap().to_string();
        let md = export("markdown");
        assert!(md.contains("1. one\n   1. in one\n\n      words\n\n   2. in two\n2. two\n"), "{md}");
        assert!(md.contains("- fold\n\n  inside\n\n  too deep\n"), "{md}");
        let html = export("html");
        assert!(html.contains("<ol>\n<li>one</li>\n</ol>\n<ol style=\"margin-left:26px\">\n<li>in one</li>\n</ol>\n<div style=\"margin-left:52px\"><p>words</p>\n</div>\n<ol start=\"2\" style=\"margin-left:26px\">"), "{html}");
        p.handle(&json!({ "do": "export", "page": page, "format": "pdf" })).unwrap();
    }

    #[test]
    fn a_callout_and_the_contents_are_kept_copied_and_exported() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let add = |after: &str, new: &str, kind: &str, text: &str| vec![json!({ "do": "add_block", "after": after, "new": new, "type": kind }), json!({ "do": "set_text", "block": new, "text": text })];
        let mut e = vec![json!({ "do": "set_type", "block": b, "type": "toc" })];
        e.extend([add(&b, "h", "h2", "Plan"), add("h", "i", "h3", "Costs"), add("i", "c", "callout", "Mind <the> step")].concat());
        e.extend([json!({ "do": "set_prop", "block": "c", "key": "icon", "value": "💡" }), json!({ "do": "set_prop", "block": "c", "key": "tone", "value": "blue" })]);
        edit(&mut p, &page, json!(e));
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        for id in [&page, &copy] {
            let r = p.handle(&json!({ "do": "read", "page": id })).unwrap()["blocks"].clone();
            assert_eq!((&r[0]["type"], &r[3]["type"], &r[3]["icon"], &r[3]["tone"]), (&json!("toc"), &json!("callout"), &json!("💡"), &json!("blue")));
        }
        for (k, v) in [("tone", "url(x)"), ("tone", ""), ("icon", "<b>"), ("icon", "far too long for one")] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_prop", "block": "c", "key": k, "value": v }] })).is_err(), "{k} {v}");
        }
        let mut export = |f: &str| p.handle(&json!({ "do": "export", "page": page, "format": f })).unwrap()["text"].as_str().unwrap().to_string();
        let (md, html) = (export("markdown"), export("html"));
        assert!(md.contains("- Plan\n  - Costs\n") && md.contains("> 💡 Mind <the> step"), "{md}");
        assert!(html.contains("💡 Mind &lt;the&gt; step</p>") && html.contains(">Costs</li>"), "{html}");
        // what another device wrote is looked at too
        let id = unhex(&page).unwrap();
        let real = p.pages[&id].blocks()[3].id.clone();
        for (k, v) in [("tone", "red;x"), ("icon", "<img src=x>")] { p.pages.get_mut(&id).unwrap().set_block_prop(&real, k, &json!(v)).unwrap(); }
        p.views.clear();
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][3].clone();
        assert!(r.get("tone").is_none() && r.get("icon").is_none(), "{r}");
    }

    #[test]
    fn the_icons_chosen_last_come_first() {
        let mut p = pages();
        for i in ["🏠", "🚀", "🏠", ""] { p.handle(&json!({ "do": "prefs", "icon": i })).unwrap(); }
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["prefs"]["icons"], json!(["🏠", "🚀"]));
        for i in 0..40 { p.handle(&json!({ "do": "prefs", "icon": format!("i{i}") })).unwrap(); }
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["prefs"]["icons"].as_array().unwrap().len(), 18);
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
        let (plan, said) = import::tests::bring(&mut p, &[
            ("Vault/Home.md", "# Home\n\nwelcome"),
            (&format!("Vault/Projects {id}/Reno {id}.md"), "- [ ] tiles\n- [x] paint"),
            ("Vault/Projects/notes.markdown", "# Notes\n\nnotes"),
            ("Vault/Apple/Trip.html", "<body><div>from Notes</div></body>"),
            ("Vault/.obsidian/app.json", "{}"),
            ("Vault/Pictures/cat.png", "binary"),
            ("Vault/.hidden/secret.md", "no"),
        ]);
        assert_eq!((plan["steps"].as_array().unwrap().iter().filter(|s| s["path"].is_string()).count(), said.len()), (4, 0));
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        let tree = o["tree"].as_array().unwrap();
        let titled = |t: &str| tree.iter().find(|n| n["title"] == t).unwrap_or_else(|| panic!("no page {t}: {tree:?}"));
        assert!(titled("Vault")["parent"].is_null());
        assert_eq!(titled("Home")["parent"], titled("Vault")["id"], "all of it is in one page, named as the folder");
        let projects = titled("Projects");
        assert_eq!(projects["parent"], titled("Vault")["id"]);
        assert_eq!(titled("Reno")["parent"], projects["id"], "the id Notion adds is gone");
        assert_eq!(titled("Notes")["parent"], projects["id"]);
        assert!(tree.iter().any(|n| n["title"] == "Trip"), "an HTML note is a page named by its file");
        assert_eq!(tree.len(), 7, "hidden folders and other files make no pages");
        assert_eq!(plan["out"], json!([{ "path": "Vault/.obsidian/app.json", "hidden": true }, { "path": "Vault/Pictures/cat.png" }, { "path": "Vault/.hidden/secret.md", "hidden": true }]), "and each of them is said");
        let reno = p.handle(&json!({ "do": "read", "page": titled("Reno")["id"] })).unwrap();
        assert_eq!((reno["blocks"][0]["type"].as_str(), reno["blocks"][1]["checked"].as_bool()), (Some("todo"), Some(true)));
        // what it refuses
        assert!(p.handle(&json!({ "do": "import_plan", "paths": ["a.zip"] })).is_err());
        let up = p.handle(&json!({ "do": "import_plan", "paths": ["../../etc/x.md"] })).unwrap();
        assert_eq!(up["steps"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect::<Vec<_>>(), ["x"], "dots in a path are dropped, not followed");
        let o = p.handle(&json!({ "do": "open" })).unwrap();
        assert_eq!(o["tree"].as_array().unwrap().iter().find(|n| n["id"] == up["top"]).unwrap()["title"], "etc", "and the folder is a page as any other");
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
        assert!(versions[0]["count"].as_u64().unwrap() >= 3 && versions[0]["mine"] == true);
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
    fn a_pages_icon_can_be_ones_own_emoji() {
        let mut p = pages();
        let (a, _) = first(&mut p);
        let own = file_path(&a, &format!("{}.png", "0a".repeat(16))).unwrap();
        let seen = |p: &mut Pages, page: &str| { let r = p.handle(&json!({ "do": "read", "page": page })).unwrap(); (r["icon"].clone(), r["own"].clone()) };
        edit(&mut p, &a, json!([{ "do": "set_icon", "icon": "🏠", "step": 1 }]));
        edit(&mut p, &a, json!([{ "do": "set_icon", "own": own, "step": 2 }]));
        let (both, plain) = ((json!("🏠"), json!(own)), (json!("🏠"), Value::Null));
        assert_eq!(seen(&mut p, &a), both, "today's icon stays");
        assert_eq!(p.handle(&json!({ "do": "open" })).unwrap()["tree"][0]["own"], json!(own));
        for bad in [json!("x.png"), json!(own.replace(".png", ".svg")), json!("")] {
            assert!(p.handle(&json!({ "do": "edit", "page": a, "edits": [{ "do": "set_icon", "own": bad }] })).is_err(), "{bad}");
        }
        // back and forth; another icon takes its place, and that is taken back too
        p.handle(&json!({ "do": "undo", "page": a })).unwrap();
        assert_eq!(seen(&mut p, &a), plain);
        p.handle(&json!({ "do": "redo", "page": a })).unwrap();
        assert_eq!(seen(&mut p, &a), both);
        edit(&mut p, &a, json!([{ "do": "set_icon", "icon": "🚀", "step": 3 }]));
        assert_eq!(seen(&mut p, &a), (json!("🚀"), Value::Null));
        p.handle(&json!({ "do": "undo", "page": a })).unwrap();
        assert_eq!(seen(&mut p, &a), both);
        // the copy has it, and Deleted shows it
        let copy = p.handle(&json!({ "do": "duplicate", "page": a })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(seen(&mut p, &copy), both);
        let section = p.find(&copy).unwrap().0;
        p.handle(&json!({ "do": "delete_page", "page": copy })).unwrap();
        assert_eq!(p.deleted(&section)[0]["own"], json!(own));
        // an app that does not know it chose another icon: that one holds
        let (section, node_a) = p.find(&a).unwrap();
        p.sidebar(&section).unwrap().set_page(&node_a.id, "icon", "🌱").unwrap();
        assert_eq!(seen(&mut p, &a), (json!("🌱"), Value::Null));
        // and the same icon chosen here again takes the picture away
        edit(&mut p, &a, json!([{ "do": "set_icon", "own": own }, { "do": "set_icon", "icon": "🌱" }]));
        assert_eq!(seen(&mut p, &a), (json!("🌱"), Value::Null));
    }

    // a file put into a page, as the app does it: stored first, then named by a block
    fn put_file(p: &mut Pages, files: &Shared, page: &str, name: &str) -> String {
        let path = file_path(page, name).unwrap();
        files.borrow_mut().insert(path.clone(), name.as_bytes().to_vec());
        let b = format!("new-{path}");
        edit(p, page, json!([{ "do": "add_block", "after": null, "new": b, "type": "file" }, { "do": "set_prop", "block": b, "key": "name", "value": path },
            { "do": "set_prop", "block": b, "key": "size", "value": name.len() }]));
        path
    }
    // kept on this device (pages_here.rs): what its lines and cells name, its icon and its cover
    #[test]
    fn a_kept_page_has_every_file_it_shows() {
        let (ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let (page, _) = first(&mut p);
        let line = put_file(&mut p, &files, &page, "one.pdf");
        let (icon, cover) = (file_path(&page, &format!("{}.png", "ab".repeat(16))).unwrap(), file_path(&page, "sea.jpg").unwrap());
        edit(&mut p, &page, json!([{ "do": "set_icon", "own": icon }, { "do": "set_look", "key": "cover", "value": json!({ "file": cover, "y": 30 }).to_string() }]));
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "parent": page, "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        let cell = file_path(&db, "bill.pdf").unwrap();
        p.handle(&json!({ "do": "db_edit", "page": db, "edits": [{ "do": "add_column", "column": "f", "def": { "name": "Papers", "type": "text", "as": "files" } }, { "do": "add_row", "row": "r" }, { "do": "set_cell", "row": "r", "prop": "f", "value": [{ "id": cell, "name": "bill.pdf" }] }] })).unwrap();
        for id in [&page, "all"] {
            let kept: std::collections::BTreeSet<String> = p.kept_pages(id).unwrap().iter().flat_map(|n| p.all_files_of(n)).collect();
            for f in [&line, &icon, &cover, &cell] { assert!(kept.contains(f), "{id}: {f} of {kept:?}"); }
        }
    }

    #[test]
    fn a_files_name_is_its_pages_alone() {
        let page = "ab".repeat(16);
        let path = file_path(&page, "plan.pdf").unwrap();
        assert_eq!((file_parts(&path).unwrap().0, file_name(&path)), (page.as_str(), "plan.pdf"));
        assert!(parse_path(&path).is_none(), "never read as something typed");
        assert_ne!(path, file_path(&page, "plan.pdf").unwrap(), "two of one name");
        for bad in ["Trip/plan.pdf", ".commonty/pages/x/f/0123456789abcdef/a", &path.replace("/f/", "/u/"), &format!("{path}/b"), &path[..path.len() - 8]] {
            assert!(file_parts(bad).is_none(), "{bad}");
        }
    }

    // Taking the block out, deleting the page and putting it back leave the file
    // where it is, on every device; a copy of the page names the same one
    #[test]
    fn a_file_stays_whatever_happens_to_its_block() {
        let (mut ma, mut mb, files) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, _) = first(&mut a);
        let one = put_file(&mut a, &files, &page, "one.pdf");
        let copy = a.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        let r = a.handle(&json!({ "do": "read", "page": page })).unwrap();
        let block = r["blocks"].as_array().unwrap().iter().find(|x| x["name"] == json!(one)).unwrap();
        assert_eq!(block["size"], 7);
        edit(&mut a, &page, json!([{ "do": "delete_block", "block": block["id"] }]));
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert_eq!((b.files_of(&page).unwrap(), b.files_of(&copy).unwrap()), (vec![], vec![one.clone()]));
        for does in ["delete_page", "put_back"] {
            b.handle(&json!({ "do": does, "page": copy })).unwrap();
            b.push(&mut mb).unwrap();
            a.pull(&ma).unwrap();
        }
        assert_eq!(a.files_of(&copy).unwrap(), std::slice::from_ref(&one));
        assert_eq!(files.borrow()[&one], b"one.pdf");
    }

    #[test]
    fn an_export_names_a_file_by_its_own_name() {
        let (ma, _, files) = two();
        let mut a = Pages::new(ma.device());
        let (page, _) = first(&mut a);
        put_file(&mut a, &files, &page, "plan.pdf");
        for format in ["markdown", "html"] {
            let t = a.handle(&json!({ "do": "export", "page": page, "format": format })).unwrap()["text"].as_str().unwrap().to_string();
            assert!(t.contains("plan.pdf") && !t.contains(".commonty"), "{t}");
        }
    }

    // A person's own emoji: a name under the page's copy of its picture. Where
    // only the name came through, the name is enough
    #[test]
    fn an_emoji_of_ones_own_keeps_its_picture_when_its_mark_is_gone() {
        let mut p = Pages::new([7; 32]);
        let (page, b) = first(&mut p);
        let pic = format!(".commonty/pages/{page}/f/0123456789abcdef/{}.png", "a".repeat(32));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "Hi :cat: there" }, { "do": "mark", "block": b, "start": 3, "end": 8, "key": "emoji", "value": pic }]));
        let runs = |p: &mut Pages, page: &str, i: usize| -> Vec<(String, bool)> {
            p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][i]["spans"].as_array().into_iter().flatten().map(|r| (r["text"].as_str().unwrap().into(), r["emoji"] == json!(pic))).collect()
        };
        let want = |l: &[(&str, bool)]| l.iter().map(|(t, e)| (t.to_string(), *e)).collect::<Vec<_>>();
        assert_eq!(runs(&mut p, &page, 0), want(&[("Hi ", false), (":cat:", true), (" there", false)]));
        // the words alone in another line, twice, and one that is no emoji of this page
        edit(&mut p, &page, json!([{ "do": "add_block", "after": b, "new": "n", "type": "text" }, { "do": "set_text", "block": "n", "text": "a :cat::cat: :dog:" }]));
        assert_eq!(runs(&mut p, &page, 1), want(&[("a ", false), (":cat:", true), (":cat:", true), (" :dog:", false)]));
        // in code it is words
        edit(&mut p, &page, json!([{ "do": "add_block", "after": "n", "new": "c", "type": "text" }, { "do": "set_text", "block": "c", "text": ":cat:" }, { "do": "mark", "block": "c", "start": 0, "end": 5, "key": "code" }]));
        assert_eq!(runs(&mut p, &page, 2), want(&[(":cat:", false)]));
        // a copy of the page knows it too
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(runs(&mut p, &copy, 1)[1], (":cat:".into(), true));
        // only a small picture of a page's files is one
        for bad in ["https://a.example/x.png", ".commonty/pages/../x.png", &pic.replace(".png", ".svg"), &pic.replace("aaaa", "zzzz")] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "mark", "block": b, "start": 0, "end": 2, "key": "emoji", "value": bad }] })).is_err(), "{bad}");
        }
    }

    fn spans(p: &mut Pages, page: &str, i: usize) -> Value { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][i]["spans"].clone() }

    // Marked words are still that when Enter parts them from their line or
    // Backspace joins it to another, and make nothing else bold
    #[test]
    fn a_line_parted_and_joined_keeps_its_marks() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "a😀 bold plain" }, { "do": "mark", "block": b, "start": 4, "end": 8, "key": "bold" }]));
        edit(&mut p, &page, json!([{ "do": "split", "block": b, "at": 6, "new": "n", "type": "text" }]));
        let sp = |t: &str, bold: bool| json!({ "text": t, "marks": if bold { vec!["bold"] } else { vec![] } });
        assert_eq!(spans(&mut p, &page, 0), json!([sp("a😀 ", false), sp("bo", true)]));
        assert_eq!(spans(&mut p, &page, 1), json!([sp("ld", true), sp(" plain", false)]));
        edit(&mut p, &page, json!([{ "do": "merge", "block": "n", "into": b }]));
        assert_eq!(spans(&mut p, &page, 0), json!([sp("a😀 ", false), sp("bold", true), sp(" plain", false)]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "a😀 bold" }, { "do": "add_block", "after": b, "new": "m", "type": "text" }, { "do": "set_text", "block": "m", "text": "no" }, { "do": "merge", "block": "m", "into": b }]));
        assert_eq!(spans(&mut p, &page, 0), json!([sp("a😀 ", false), sp("bold", true), sp("no", false)]));
    }

    #[test]
    fn a_link_leads_to_one_line() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let (to, l) = first(&mut p);
        edit(&mut p, &to, json!([{ "do": "set_title", "title": "Tiles" }, { "do": "add_block", "after": l, "new": "n", "type": "text" }]));
        // the window's own name for a new line becomes its lasting one
        let line = p.handle(&json!({ "do": "line_name", "page": to, "block": "n" })).unwrap()["line"].clone();
        assert!(links::a_line(line.as_str().unwrap()), "{line}");
        edit(&mut p, &page, json!([{ "do": "link", "block": b, "start": 0, "end": 0, "page": to, "line": line }]));
        let s = spans(&mut p, &page, 0)[0].clone();
        assert_eq!((&s["page"], &s["line"], &s["title"]), (&json!(to), &json!("n"), &json!("Tiles")), "by the name the window knows");
        // one put into it leads to the page alone
        edit(&mut p, &page, json!([{ "do": "link", "block": b, "start": 2, "end": 2, "page": to }]));
        let n = spans(&mut p, &page, 0).as_array().unwrap().iter().filter(|s| s["page"].is_string() && s["line"].is_null()).count();
        assert_eq!(n, 1);
        // a copy of the page that has it leads there too
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(spans(&mut p, &copy, 0)[0]["line"], "n");
        assert!(p.handle(&json!({ "do": "line_name", "page": to, "block": "none" })).is_err());
        for bad in ["n", "1", "1@", "@1", "1@2@3", "1@x"] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "link", "block": b, "start": 0, "end": 0, "page": to, "line": bad }] })).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_link_says_what_its_page_is_called_now() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let (to, _) = first(&mut p);
        edit(&mut p, &to, json!([{ "do": "set_title", "title": "Tiles" }, { "do": "set_icon", "icon": "🧱" }]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "see @til" }, { "do": "link", "block": b, "start": 4, "end": 8, "page": to }]));
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert_eq!(r["blocks"][0]["text"], "see Tiles ");
        assert_eq!(r["blocks"][0]["spans"][1], json!({ "text": "Tiles", "marks": [], "page": to, "title": "Tiles", "icon": "🧱" }));
        // typed on behind it: outside the link
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "see Tiles now" }, { "do": "link", "block": b, "start": 0, "end": 0, "page": to }]));
        edit(&mut p, &to, json!([{ "do": "set_title", "title": "Floor" }]));
        let s = spans(&mut p, &page, 0);
        assert_eq!(s.as_array().unwrap().iter().map(|s| (s["text"].as_str().unwrap(), s["title"].as_str())).collect::<Vec<_>>(),
            [("Tiles", Some("Floor")), (" see ", None), ("Tiles", Some("Floor")), (" now", None)]);
        let l = p.handle(&json!({ "do": "links_to", "page": to })).unwrap();
        assert_eq!((l["pages"].as_array().unwrap().len(), &l["pages"][0]["id"], &l["pages"][0]["text"]), (1, &json!(page), &json!("Tiles see Tiles now")));
        // deleted, and back
        p.handle(&json!({ "do": "delete_page", "page": to })).unwrap();
        assert_eq!(spans(&mut p, &page, 0)[0]["gone"], true);
        p.handle(&json!({ "do": "put_back", "page": to })).unwrap();
        assert_eq!(spans(&mut p, &page, 0)[0]["title"], "Floor");
        p.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "links_to", "page": to })).unwrap()["pages"], json!([]), "not from a deleted page");
        p.handle(&json!({ "do": "put_back", "page": page })).unwrap();
        for bad in [json!({ "do": "link", "block": b, "start": 0, "end": 1, "page": "ab".repeat(16) }), json!({ "do": "link", "block": b, "start": 3, "end": 1, "page": to }), json!({ "do": "link", "block": b, "start": 0, "end": 99, "page": to })] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [bad] })).is_err(), "{bad}");
        }
    }

    // Between the pages of a copy the links lead to the copies, others where they
    // led; and another device reads the same
    #[test]
    fn links_are_copied_and_sent() {
        let (mut ma, mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, l) = first(&mut a);
        let (far, _) = first(&mut a);
        let inner = a.handle(&json!({ "do": "add_page", "section": "private", "parent": page })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut a, &page, json!([{ "do": "link", "block": l, "start": 0, "end": 0, "page": far }, { "do": "link", "block": l, "start": 0, "end": 0, "page": inner }]));
        let c = a.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let t = b.handle(&json!({ "do": "open" })).unwrap()["tree"].clone();
        let copied = t.as_array().unwrap().iter().find(|n| n["parent"] == json!(c)).unwrap()["id"].clone();
        let to = |s: Value| s.as_array().unwrap().iter().filter_map(|s| s.get("page").cloned()).collect::<Vec<_>>();
        assert_eq!(to(spans(&mut b, &c, 0)), [copied, json!(far)]);
        assert_eq!(to(spans(&mut b, &page, 0)), [json!(inner), json!(far)]);
    }

    // cargo test --release cost_of_links -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_links() {
        for n in [10, 1_000] {
            let mut p = pages();
            let (to, _) = first(&mut p);
            for _ in 0..n {
                let (page, b) = first(&mut p);
                edit(&mut p, &page, json!([{ "do": "link", "block": b, "start": 0, "end": 0, "page": to }]));
            }
            let t = std::time::Instant::now();
            assert_eq!(p.handle(&json!({ "do": "links_to", "page": to })).unwrap()["pages"].as_array().unwrap().len(), n);
            println!("{n} pages of one line: who links to one, {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        }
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
