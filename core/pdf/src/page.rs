//! The page tree (7.7.3) and what a page inherits from it, and the
//! document's information dictionary. Nothing in a file is trusted to be a
//! tree: a node is visited once, the depth and the page count are bounded.
use crate::cancel::Cancel;
use crate::document::{Document, Location};
use crate::error::{Error, Result};
use crate::object::{Dict, Name, ObjId, Object};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// A page as drawing needs it: its dictionary with what the tree above it gives
/// (`/Resources`, `/MediaBox`, `/CropBox`, `/Rotate`) filled in
#[derive(Clone, Debug)]
pub struct Page {
    pub id: ObjId,
    pub dict: Dict,
    /// `[llx, lly, urx, ury]`, normalised so that the first is the lower left
    pub media_box: [f64; 4],
    /// the visible area: `/CropBox` inside the media box, else the media box
    pub crop_box: [f64; 4],
    /// 0, 90, 180 or 270
    pub rotate: i32,
}

/// The pages, and what was wrong with the tree they hang in
#[derive(Clone, Debug)]
pub struct PageTree {
    pub pages: Vec<Page>,
    /// the node all hang in, if it could be read
    pub root: Option<ObjId>,
    /// how many pages that node says there are
    pub said: Option<usize>,
    /// parts that could not be read, and for which no pages were found
    pub holes: usize,
    /// pages whose node could not be read, put where that stood
    pub placed: usize,
}

// what the tree has at a place: a page, or a part (by its number, 0: none) that cannot be read
enum Hung {
    Page(Box<Page>),
    Hole(u32),
}

impl Page {
    /// A place in user space turned into where it is on the page as shown: points from the top left,
    /// y down, the crop box cut and `/Rotate` (clockwise) applied
    pub fn to_view(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.crop_box[0], y - self.crop_box[1]);
        let (w, h) = (self.crop_box[2] - self.crop_box[0], self.crop_box[3] - self.crop_box[1]);
        match self.rotate {
            90 => (v, u),
            180 => (w - u, v),
            270 => (h - v, w - u),
            _ => (u, h - v),
        }
    }

    /// Width and height of the page as shown (turned by `/Rotate`), in points (1/72 inch)
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = (self.crop_box[2] - self.crop_box[0], self.crop_box[3] - self.crop_box[1]);
        if self.rotate % 180 == 0 { (w, h) } else { (h, w) }
    }
}

const INHERITED: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];

fn rect(doc: &Document, o: Option<Arc<Object>>) -> Option<[f64; 4]> {
    let o = o?;
    let a = o.as_array()?;
    if a.len() < 4 {
        return None;
    }
    let mut v = [0.0; 4];
    for (i, x) in a.iter().take(4).enumerate() {
        v[i] = doc.resolve(x).as_f64().filter(|f| f.is_finite())?;
    }
    Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

impl Document {
    /// The catalog dictionary
    pub fn catalog(&self) -> Result<Arc<Object>> {
        self.get(self.root().ok_or(Error::Syntax { at: 0, what: "no document catalog" })?)
    }

    /// Every page, in order: the page tree walked once, each node once. Pages
    /// of a tree that is cut short, or loops, are those that could be found
    pub fn pages(&self, cancel: &Cancel) -> Result<Vec<Page>> {
        Ok(self.page_tree(cancel)?.pages)
    }

    /// The same, with what was wrong with the tree. Where a part of it cannot be read, the pages that hung in
    /// that part are looked for among all objects, and stand where it stood, in the order of the file
    pub fn page_tree(&self, cancel: &Cancel) -> Result<PageTree> {
        let root = self.catalog().ok().and_then(|c| c.as_dict().and_then(|d| d.get(&Name::new("Pages"))).and_then(Object::as_ref));
        let mut tree = PageTree { pages: vec![], root: None, said: None, holes: 0, placed: 0 };
        if let Some((d, true)) = root.and_then(|r| self.node(r.num)) {
            tree.root = root;
            tree.said = self.dict_get(&d, "Count").and_then(|c| c.as_i64()).and_then(|n| usize::try_from(n).ok());
        }
        let mut seen = HashSet::new();
        let mut found = vec![];
        if let Some(r) = root {
            self.branch(r.num, 0, Dict::new(), &mut seen, &mut found, cancel)?;
        }
        if root.is_some() && found.iter().all(|f| matches!(f, Hung::Page(_))) {
            tree.pages = found.into_iter().filter_map(|f| if let Hung::Page(p) = f { Some(*p) } else { None }).collect();
            return Ok(tree);
        }
        // each hole with the branches that hung there: a page or a node put in is one of the file's, once
        let mut loose = self.loose(&seen, tree.root.is_some(), cancel)?;
        let mut todo: Vec<(Hung, bool)> = found.into_iter().rev().map(|f| (f, false)).collect();
        loop {
            let Some((next, guessed)) = todo.pop() else {
                // what hung in none of them
                let Some(num) = loose.iter().min_by_key(|(_, tops)| tops.first().map(|n| self.stands(*n))).map(|(n, _)| *n) else { break };
                todo.push((Hung::Hole(num), true));
                continue;
            };
            match next {
                Hung::Page(p) => {
                    tree.placed += usize::from(guessed);
                    tree.pages.push(*p);
                }
                Hung::Hole(num) => {
                    let Some(tops) = loose.remove(&num) else {
                        tree.holes += 1;
                        continue;
                    };
                    let mut all = vec![];
                    for top in tops {
                        self.branch(top, 0, Dict::new(), &mut seen, &mut all, cancel)?;
                    }
                    todo.extend(all.into_iter().rev().map(|f| (f, true)));
                }
            }
            if tree.pages.len() > self.limits().objects {
                return Err(Error::Limit("pages"));
            }
        }
        Ok(tree)
    }

    // an object as one of the tree: its dictionary, and whether it is a node and no page. None: neither
    fn node(&self, num: u32) -> Option<(Dict, bool)> {
        let o = self.get(ObjId::new(num, 0)).ok()?;
        let Object::Dict(d) = &*o else { return None };
        let node = self.dict_get(d, "Kids").is_some_and(|k| k.as_array().is_some());
        (node || !self.is(d, "Pages")).then(|| (d.clone(), node))
    }

    fn is(&self, d: &Dict, kind: &str) -> bool {
        self.dict_get(d, "Type").is_some_and(|t| t.as_name().is_some_and(|n| n == kind))
    }

    // the pages under a node, in order, and where one is missing
    fn branch(&self, from: u32, depth: usize, given: Dict, seen: &mut HashSet<u32>, out: &mut Vec<Hung>, cancel: &Cancel) -> Result<()> {
        // (node, depth, what it inherited)
        let mut stack: Vec<(Option<u32>, usize, Dict)> = vec![(Some(from), depth, given)];
        while let Some((num, depth, inherited)) = stack.pop() {
            cancel.check()?;
            let Some(num) = num else {
                out.push(Hung::Hole(0));
                continue;
            };
            if depth > self.limits().page_tree_depth {
                return Err(Error::Limit("page tree depth"));
            }
            let Some((d, node)) = self.node(num) else {
                out.push(Hung::Hole(num));
                continue;
            };
            if !seen.insert(num) {
                continue;
            }
            if !node {
                if out.len() >= self.limits().objects {
                    return Err(Error::Limit("pages"));
                }
                let id = self.locate(num).map_or(ObjId::new(num, 0), |l| l.id);
                out.push(Hung::Page(Box::new(self.make_page(id, &d, &inherited))));
                continue;
            }
            let mut inh = inherited;
            for k in INHERITED {
                if let Some(v) = d.get(&Name::new(k)) {
                    inh.insert(Name::new(k), v.clone());
                }
            }
            if let Some(kids) = self.dict_get(&d, "Kids") {
                // pushed in reverse: the first kid is read first
                for kid in kids.as_array().unwrap_or_default().iter().rev() {
                    stack.push((kid.as_ref().map(|r| r.num), depth + 1, inh.clone()));
                }
            }
        }
        Ok(())
    }

    // where in the file an object is
    fn stands(&self, num: u32) -> (usize, u32) {
        let at = |num: u32| match self.locate(num).map(|l| &l.location) { Some(Location::File { span }) => span.start, _ => usize::MAX };
        match self.locate(num).map(|l| &l.location) {
            Some(Location::InStream { stream, index }) => (at(*stream), *index),
            _ => (at(num), 0),
        }
    }

    // the branches of the tree that nothing read so far leads to, by the node they hung in, each list in the
    // order of the file. Not one that its node, or the tree, no longer has: that was taken out
    fn loose(&self, seen: &HashSet<u32>, rooted: bool, cancel: &Cancel) -> Result<BTreeMap<u32, Vec<u32>>> {
        let mut tops: HashMap<u32, HashSet<u32>> = HashMap::new();
        for l in self.located() {
            cancel.check()?;
            let Ok(o) = self.get(l.id) else { continue };
            let Object::Dict(d) = &*o else { continue };
            if seen.contains(&l.id.num) || !(self.is(d, "Page") || self.is(d, "Pages") && self.node(l.id.num).is_some()) {
                continue;
            }
            let (mut top, mut d) = (l.id.num, d.clone());
            for _ in 0..=self.limits().page_tree_depth {
                let parent = d.get(&Name::new("Parent")).and_then(Object::as_ref).map(|r| r.num);
                match parent.map(|p| (p, self.node(p))) {
                    None if self.is(&d, "Page") || !rooted => {
                        tops.entry(0).or_default().insert(top);
                    }
                    None => {}
                    Some((p, Some((up, true)))) => {
                        let has = self.dict_get(&up, "Kids").is_some_and(|k| k.as_array().is_some_and(|k| k.iter().any(|k| k.as_ref().is_some_and(|r| r.num == top))));
                        if has && !seen.contains(&p) {
                            (top, d) = (p, up);
                            continue;
                        }
                    }
                    Some((p, _)) => {
                        tops.entry(p).or_default().insert(top);
                    }
                }
                break;
            }
        }
        Ok(tops.into_iter().map(|(p, all)| {
            let mut all: Vec<u32> = all.into_iter().collect();
            all.sort_by_key(|n| (self.stands(*n), *n));
            (p, all)
        }).collect())
    }

    fn make_page(&self, id: ObjId, d: &Dict, inherited: &Dict) -> Page {
        let mut dict = d.clone();
        for (k, v) in inherited {
            dict.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let media = rect(self, self.dict_get(&dict, "MediaBox")).filter(|r| r[2] > r[0] && r[3] > r[1]).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        // the crop box inside the media box
        let crop = rect(self, self.dict_get(&dict, "CropBox"))
            .map(|c| [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])])
            .filter(|c| c[2] > c[0] && c[3] > c[1])
            .unwrap_or(media);
        let rot = self.dict_get(&dict, "Rotate").and_then(|r| r.as_i64()).unwrap_or(0).rem_euclid(360);
        let rotate = ((rot + 45) / 90 * 90 % 360) as i32;
        Page { id, dict, media_box: media, crop_box: crop, rotate }
    }

    /// The title the file gives itself (`/Info /Title`), as text
    pub fn title(&self) -> Option<String> {
        let info = self.trailer().get(&Name::new("Info"))?;
        let info = self.resolve(info);
        let t = self.dict_get(info.as_dict()?, "Title")?;
        let Object::String(s) = &*t else { return None };
        let text = text_string(&s.bytes);
        let text = text.trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// A PDF text string (7.9.2.2): UTF-16BE or UTF-8 with a byte order mark,
/// else PDFDocEncoding (here Latin-1 with the punctuation of 0x80 to 0x9f)
pub fn text_string(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    b.iter()
        .map(|&c| match c {
            0x18 => '\u{2d8}', 0x19 => '\u{2c7}', 0x1a => '\u{2c6}', 0x1b => '\u{2d9}', 0x1c => '\u{2dd}', 0x1d => '\u{2db}', 0x1e => '\u{2da}', 0x1f => '\u{2dc}',
            0x80 => '\u{2022}', 0x81 => '\u{2020}', 0x82 => '\u{2021}', 0x83 => '\u{2026}', 0x84 => '\u{2014}', 0x85 => '\u{2013}', 0x86 => '\u{192}', 0x87 => '\u{2044}',
            0x88 => '\u{2039}', 0x89 => '\u{203a}', 0x8a => '\u{2212}', 0x8b => '\u{2030}', 0x8c => '\u{201e}', 0x8d => '\u{201c}', 0x8e => '\u{201d}', 0x8f => '\u{2018}',
            0x90 => '\u{2019}', 0x91 => '\u{201a}', 0x92 => '\u{2122}', 0x93 => '\u{fb01}', 0x94 => '\u{fb02}', 0x95 => '\u{141}', 0x96 => '\u{152}', 0x97 => '\u{160}',
            0x98 => '\u{178}', 0x99 => '\u{17d}', 0x9a => '\u{131}', 0x9b => '\u{142}', 0x9c => '\u{153}', 0x9d => '\u{161}', 0x9e => '\u{17e}', 0xa0 => '\u{20ac}',
            c => c as char,
        })
        .collect()
}
