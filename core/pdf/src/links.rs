//! Where a file leads: the links on its pages (12.5.6.5) and its contents
//! list (12.3.3, the outline). Of what a file may ask for here, two things
//! are read: a place in this same file, and an address of the web or of mail.
//! Everything else (scripts, programs, other files, forms sent away) is
//! passed over, and nothing is opened from here.
use crate::cancel::Cancel;
use crate::document::Document;
use crate::error::Result;
use crate::layers::Layers;
use crate::object::{Dict, Name, ObjId, Object};
use crate::page::{text_string, Page};
use std::collections::{HashMap, HashSet};

/// The most links read on one page, lines of a contents list, names of places, and letters of an address
pub const LINKS: usize = 5_000;
const HEADINGS: usize = 10_000;
const NAMES: usize = 200_000;
const ADDRESS: usize = 2_048;
/// How deep a contents list and the tree of names go
const DEPTH: usize = 32;

/// Where a link or a heading goes
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// a page of this file (from 0), and how far down it as it is shown, in points
    Page(usize, Option<f64>),
    /// `http`, `https` or `mailto`, in plain ASCII without spaces
    Address(String),
}

/// A link on a page: where it is as the page is shown (points from the top left), and where it goes
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub bounds: [f64; 4],
    pub goal: Goal,
    /// which of the page's annotations it is
    pub at: usize,
}

/// A line of the contents list
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub title: String,
    pub depth: usize,
    pub goal: Option<Goal>,
    /// the object it is
    pub at: ObjId,
}

/// The places a file has names for, and its pages by their objects: read once for all its links
#[derive(Clone, Debug, Default)]
pub struct Places {
    pages: HashMap<ObjId, usize>,
    names: HashMap<Vec<u8>, Object>,
}

fn get<'a>(d: &'a Dict, key: &str) -> Option<&'a Object> {
    d.get(&Name::new(key))
}

/// An address that may be shown and opened, else nothing
pub fn address(b: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(b).ok()?.trim();
    let low = s.get(..s.len().min(8))?.to_ascii_lowercase();
    // a mail's address alone: not the text or the files a mail program would take from it
    let s = if low.starts_with("mailto:") { s.split('?').next()? } else { s };
    let known = ["https://", "http://", "mailto:"].iter().any(|p| low.starts_with(p) && s.len() > p.len());
    (known && s.len() <= ADDRESS && s.bytes().all(|c| c.is_ascii_graphic())).then(|| s.to_string())
}

impl Document {
    pub fn places(&self, pages: &[Page], cancel: &Cancel) -> Result<Places> {
        let mut out = Places { pages: pages.iter().enumerate().map(|(i, p)| (p.id, i)).collect(), names: HashMap::new() };
        let Ok(cat) = self.catalog() else { return Ok(out) };
        let Some(cat) = cat.as_dict() else { return Ok(out) };
        // the old way: a dictionary of names
        if let Some(old) = self.dict_get(cat, "Dests") {
            for (k, v) in old.as_dict().into_iter().flatten().take(NAMES) {
                out.names.insert(k.0.clone(), v.clone());
            }
        }
        // and the tree of them
        let tree = self.dict_get(cat, "Names").and_then(|n| get(n.as_dict()?, "Dests").cloned());
        let mut seen = HashSet::new();
        let mut stack: Vec<(Object, usize)> = tree.into_iter().map(|t| (t, 0)).collect();
        while let Some((node, depth)) = stack.pop() {
            cancel.check()?;
            if depth > DEPTH || node.as_ref().is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let node = self.resolve(&node);
            let Some(d) = node.as_dict() else { continue };
            if let Some(kids) = self.dict_get(d, "Kids") {
                stack.extend(kids.as_array().into_iter().flatten().take(NAMES.saturating_sub(stack.len())).map(|k| (k.clone(), depth + 1)));
            }
            if let Some(names) = self.dict_get(d, "Names") {
                for two in names.as_array().unwrap_or_default().chunks_exact(2) {
                    if out.names.len() >= NAMES {
                        return Ok(out);
                    }
                    if let Object::String(k) = &*self.resolve(&two[0]) {
                        out.names.insert(k.bytes.clone(), two[1].clone());
                    }
                }
            }
        }
        Ok(out)
    }

    /// The links of `page` (one of `pages`, which `places` was made of)
    pub fn links(&self, page: &Page, pages: &[Page], places: &Places) -> Vec<Link> {
        let Some(annots) = self.dict_get(&page.dict, "Annots") else { return vec![] };
        let (w, h) = page.size();
        let layers = Layers::of(self);
        annots.as_array().unwrap_or_default().iter().take(LINKS).enumerate().filter_map(|(at, a)| {
            let a = self.resolve(a);
            let d = a.as_dict()?;
            // hidden, or not to be seen on a screen
            let flags = self.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0);
            if self.dict_get(d, "Subtype")?.as_name()?.as_str() != Some("Link") || flags & 0b10_0010 != 0 || layers.hides(self, get(d, "OC")) {
                return None;
            }
            let r = self.dict_get(d, "Rect")?;
            let r: Vec<f64> = r.as_array()?.iter().take(4).filter_map(|n| self.resolve(n).as_f64().filter(|f| f.is_finite())).collect();
            let &[x0, y0, x1, y1] = &r[..] else { return None };
            let (a, b) = (page.to_view(x0, y0), page.to_view(x1, y1));
            let bounds = [a.0.min(b.0).max(0.0), a.1.min(b.1).max(0.0), a.0.max(b.0).min(w), a.1.max(b.1).min(h)];
            if bounds[2] - bounds[0] <= 0.0 || bounds[3] - bounds[1] <= 0.0 {
                return None;
            }
            Some(Link { bounds, goal: self.goal(d, "Dest", pages, places)?, at })
        }).collect()
    }

    /// Whether it has a contents list: asked without reading it
    pub fn has_outline(&self) -> bool {
        self.first_heading().is_some()
    }

    fn first_heading(&self) -> Option<Object> {
        let cat = self.catalog().ok()?;
        let top = self.dict_get(cat.as_dict()?, "Outlines")?;
        get(top.as_dict()?, "First").filter(|f| f.as_ref().is_some()).cloned()
    }

    /// The contents list, in order, each heading once
    pub fn outline(&self, pages: &[Page], places: &Places, cancel: &Cancel) -> Result<Vec<Heading>> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let mut stack: Vec<(Object, usize)> = self.first_heading().into_iter().map(|f| (f, 0)).collect();
        while let Some((at, depth)) = stack.pop() {
            cancel.check()?;
            let Some(id) = at.as_ref() else { continue };
            if out.len() >= HEADINGS || !seen.insert(id) {
                continue;
            }
            let item = self.resolve(&at);
            let Some(d) = item.as_dict() else { continue };
            // the next one waits under this one's own
            stack.extend(get(d, "Next").map(|n| (n.clone(), depth)));
            if depth < DEPTH {
                stack.extend(get(d, "First").map(|n| (n.clone(), depth + 1)));
            }
            let title = match self.dict_get(d, "Title").as_deref() {
                Some(Object::String(s)) => text_string(&s.bytes).split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
                _ => String::new(),
            };
            out.push(Heading { title: title.chars().take(500).collect(), depth, goal: self.goal(d, "Dest", pages, places), at: id });
        }
        Ok(out)
    }

    /// Where `d` goes: its own place, else its action
    fn goal(&self, d: &Dict, key: &str, pages: &[Page], places: &Places) -> Option<Goal> {
        if let Some(to) = get(d, key) {
            return self.place(to, pages, places);
        }
        let a = self.dict_get(d, "A")?;
        let a = a.as_dict()?;
        match self.dict_get(a, "S")?.as_name()?.as_str()? {
            "GoTo" => self.place(get(a, "D")?, pages, places),
            "URI" => match &*self.dict_get(a, "URI")? {
                Object::String(s) => address(&s.bytes).map(Goal::Address),
                _ => None,
            },
            _ => None,
        }
    }

    fn place(&self, to: &Object, pages: &[Page], places: &Places) -> Option<Goal> {
        let mut to = self.resolve(to);
        // a name stands for a place once: a name of a name is nothing
        let named = match &*to {
            Object::Name(n) => Some(places.names.get(&n.0)?),
            Object::String(s) => Some(places.names.get(&s.bytes)?),
            _ => None,
        };
        if let Some(n) = named {
            to = self.resolve(n);
        }
        if let Some(d) = to.as_dict() {
            to = self.dict_get(d, "D")?;
        }
        let a = to.as_array()?;
        let n = match a.first()? {
            Object::Ref(id) => *places.pages.get(id)?,
            // some files count the pages instead
            o => usize::try_from(o.as_i64()?).ok().filter(|n| *n < pages.len())?,
        };
        let num = |i: usize| a.get(i).and_then(|o| self.resolve(o).as_f64()).filter(|f| f.is_finite());
        let (x, y) = match a.get(1).and_then(Object::as_name).and_then(Name::as_str) {
            Some("XYZ") => (num(2), num(3)),
            Some("FitH" | "FitBH") => (None, num(2)),
            Some("FitR") => (num(2), num(5)),
            _ => (None, None),
        };
        let page = pages.get(n)?;
        let down = y.map(|y| page.to_view(x.unwrap_or(page.crop_box[0]), y).1.clamp(0.0, page.size().1));
        Some(Goal::Page(n, down))
    }
}
