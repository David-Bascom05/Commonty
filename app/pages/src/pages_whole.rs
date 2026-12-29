// A page with all that is in it, taken from one set of pages into another: when it is
// shared with people of its own it goes into shared content, whole, under the ids it has.
// So links to it, comments on it and its history stay
use super::*;
use commonty_pages_core::update::DeviceKey;
use super::sync_::parse_path;
use std::collections::{HashMap, HashSet};

/// A page and what stands in it, as `whole` read them
pub struct Whole {
    // parents before what is in them, each with the place of its parent
    nodes: Vec<(PageNode, Option<usize>)>,
    docs: Vec<Late>,
}

/// A document's changes, and the devices that wrote in it
pub struct Late {
    id: DocId,
    bytes: Vec<u8>,
    by: HashSet<DeviceKey>,
}

/// What this device has not read yet of a page and the pages in it
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ToCome {
    /// the first such page's title
    pub title: String,
    pub pages: usize,
    /// the objects to read
    pub names: Vec<String>,
}

impl Pages {
    /// Of the objects storage `lists`, those of the page and what stands in it that are not
    /// here; None: all of it is. One that was refused holds nothing up where the page has
    /// words, and does where it would be blank
    pub(crate) fn to_come(&self, page: &str, lists: &[String]) -> Option<ToCome> {
        let (_, top) = self.find(page)?;
        let side = sidebar_id(PRIVATE);
        let here = |p: &String, id: &DocId| self.sync.seen.contains(p) || self.sync.foreign.contains(p) || self.sync.refused_at.contains_key(p) && (*id == side || self.pages.contains_key(id));
        let mut of: HashMap<DocId, Vec<&String>> = HashMap::new();
        for (p, f) in lists.iter().filter_map(|p| Some((p, parse_path(p)?))) {
            if !here(p, &f.0) { of.entry(f.0).or_default().push(p); }
        }
        let mut out = ToCome::default();
        let mut all = vec![&top];
        let mut i = 0;
        while let Some(n) = all.get(i).copied() { all.extend(&n.children); i += 1; }
        // the list of pages itself: a page may stand in it that is not known here
        let list = of.remove(&side).unwrap_or_default();
        for (i, n) in all.into_iter().enumerate() {
            let Some(id) = unhex(&n.page) else { continue };
            let mut names: Vec<&String> = if i == 0 { list.clone() } else { vec![] };
            let mut waits = false;
            for id in [id, comments::comments_id(&id)] {
                names.extend(of.remove(&id).unwrap_or_default());
                waits |= self.pages.get(&id).is_some_and(|d| d.waiting());
            }
            if names.is_empty() && !waits { continue; }
            if out.pages == 0 { out.title = n.title.clone(); }
            out.pages += 1;
            out.names.extend(names.into_iter().cloned());
        }
        (out.pages > 0).then_some(out)
    }

    /// As on a device that knows of the page and has not read it
    #[cfg(all(test, unix))]
    pub(crate) fn not_read(&mut self, page: &str) {
        let id = unhex(page).unwrap();
        self.pages.remove(&id);
        self.sync.seen.retain(|p| parse_path(p).is_none_or(|f| f.0 != id));
    }

    fn wrote_in(&self, id: &DocId) -> HashSet<DeviceKey> {
        self.sync.writers.get(id).into_iter().chain(self.sync.snap_writers.get(id)).flatten().copied().chain([self.device]).collect()
    }

    /// The page, the pages and tables in it, and the comments on them
    pub fn whole(&self, page: &str) -> Result<Whole, String> {
        let (_, node) = self.find(page).ok_or("no such page")?;
        if node.kind == rows::ROW { return Err("Share the table this row is in".into()); }
        let mut nodes = vec![(node, None)];
        let mut i = 0;
        while i < nodes.len() {
            let inside: Vec<_> = nodes[i].0.children.iter().map(|c| (c.clone(), Some(i))).collect();
            nodes.extend(inside);
            i += 1;
        }
        let mut docs: Vec<Late> = vec![];
        for (n, _) in &nodes {
            let id = unhex(&n.page).ok_or("not a page")?;
            for id in [id, comments::comments_id(&id)] {
                if docs.iter().any(|d| d.id == id) { continue; }
                let Some(d) = self.pages.get(&id) else { continue };
                // the rest of it is on its way: half a page is not shared
                if d.waiting() { return Err("This page is still being read. Try again in a moment".into()); }
                docs.push(Late { id, bytes: d.snapshot().map_err(err)?, by: self.wrote_in(&id) });
            }
        }
        Ok(Whole { nodes, docs })
    }

    /// Puts such a page here, at the end. The caller keeps it on the disk (`save`)
    pub fn take_in(&mut self, w: Whole) -> Result<(), String> {
        let mut docs = vec![];
        for l in &w.docs { docs.push((l.id, Doc::load(l.id, &self.device, &l.bytes).map_err(err)?)); }
        let sb = self.sidebar(PRIVATE)?;
        let mut made: Vec<String> = vec![];
        for (n, up) in &w.nodes {
            let new = sb.add_page(up.map(|i| made[i].as_str()), usize::MAX, &n.page, &n.title, &n.kind).map_err(err)?;
            if !n.icon.is_empty() { sb.set_page(&new, "icon", &n.icon).map_err(err)?; }
            if !n.own.is_empty() { sb.set_page(&new, "own", &n.own).map_err(err)?; }
            for (k, v) in n.look.iter().chain(&n.form) { sb.set_page(&new, k, v).map_err(err)?; }
            made.push(new);
        }
        self.pages.extend(docs);
        for l in w.docs { self.sync.arrived.entry(l.id).or_default().extend(l.by); }
        self.sync.base_unkept = true;
        Ok(())
    }

    /// How far each document here is, for `later_than`
    pub fn versions(&self) -> Vec<(DocId, Vec<u8>)> {
        self.pages.iter().map(|(id, d)| (*id, d.version())).collect()
    }

    /// What was written here in documents that stand elsewhere now, and is not there: by a
    /// device that had not heard yet
    pub fn later_than(&self, there: &[(DocId, Vec<u8>)]) -> Vec<Late> {
        there.iter().filter_map(|(id, v)| {
            let bytes = self.pages.get(id)?.missing_since(v).ok()?;
            Some(Late { id: *id, bytes, by: self.wrote_in(id) })
        }).collect()
    }

    /// Takes those in; whether there was anything new
    pub fn take_late(&mut self, late: Vec<Late>) -> Result<bool, String> {
        let mut any = false;
        for l in late {
            let Some(d) = self.pages.get_mut(&l.id) else { continue };
            if d.holds(&l.bytes).map_err(err)? { continue; }
            d.import(&l.bytes).map_err(err)?;
            self.sync.arrived.entry(l.id).or_default().extend(l.by);
            self.sync.base_unkept = true;
            any = true;
        }
        Ok(any)
    }
}

#[cfg(test)]
mod tests {
    use crate::pages::tests::{edit, first, mem, public, two, World};
    use crate::pages::{Objects, Pages};
    use serde_json::{json, Value};

    fn say(p: &mut Pages, page: &str, id: &str, text: &str) {
        edit(p, page, json!([{ "do": "add_block", "after": null, "new": id, "type": "text" }, { "do": "set_text", "block": id, "text": text }]));
    }
    fn words(p: &mut Pages, page: &str) -> Vec<String> {
        p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().iter().map(|b: &Value| b["text"].as_str().unwrap_or_default().to_string()).collect()
    }

    // what both of a person's devices wrote goes along, also in a page too large for one object
    // and after a lock before it was sent; what the other writes late comes after
    #[test]
    fn a_page_goes_whole_with_what_every_device_wrote_and_writes_late() {
        for large in [false, true] {
            let (mut ma, mut mb, _) = two();
            let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
            let (page, _) = first(&mut a);
            say(&mut a, &page, "a1", "from the laptop");
            a.push(&mut ma).unwrap();
            b.pull(&mb).unwrap();
            // (words that do not press together)
            let mut x = 1u64;
            let noise: String = (0..if large { 5 << 20 } else { 10 }).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; char::from(b'!' + (x % 90) as u8) }).collect();
            for (i, part) in noise.as_bytes().chunks(50_000).enumerate() { say(&mut b, &page, &format!("n{i}"), std::str::from_utf8(part).unwrap()); }
            say(&mut b, &page, "b1", "from the phone");
            b.push(&mut mb).unwrap();
            a.pull(&ma).unwrap();

            let w = World::default();
            let mut there = mem(&w, 1, vec![vec![public(1)]]);
            let mut p = Pages::new(there.device());
            p.take_in(a.whole(&page).unwrap()).unwrap();
            p.save(&mut there, true).unwrap();
            let mut p = Pages::new(there.device());
            assert!(p.restore(&there).unwrap() && p.unsent());
            p.pull(&there).unwrap();
            p.push(&mut there).unwrap();
            assert!(!p.unsent());

            // somebody else, who has only what is there
            let (mc, mut c) = (mem(&w, 3, vec![vec![public(1), public(3)]]), Pages::new(public(3)));
            c.pull(&mc).unwrap();
            let all = words(&mut a, &page);
            assert!(all.contains(&"from the phone".to_string()));
            assert!(words(&mut c, &page) == all, "large: {large}");

            a.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
            say(&mut b, &page, "b2", "typed on the train");
            b.push(&mut mb).unwrap();
            a.push(&mut ma).unwrap();
            a.pull(&ma).unwrap();
            assert!(p.take_late(a.later_than(&p.versions())).unwrap());
            assert!(!p.take_late(a.later_than(&p.versions())).unwrap(), "once");
            p.push(&mut there).unwrap();
            c.pull(&mc).unwrap();
            assert!(words(&mut c, &page).contains(&"typed on the train".to_string()), "large: {large}");
        }
    }
}
