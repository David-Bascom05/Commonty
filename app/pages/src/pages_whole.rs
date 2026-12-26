// A page with all that is in it, taken from one set of pages into another: when it is
// shared with people of its own it goes into shared content, whole, under the ids it has.
// So links to it, comments on it and its history stay
use super::*;
use commonty_pages_core::update::DeviceKey;
use std::collections::HashSet;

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

impl Pages {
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
