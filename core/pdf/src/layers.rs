//! A PDF's layers (optional content, 8.11): which of them are not shown when it is opened. What is drawn, read
//! as text, listed and taken over by a redaction asks here, so that they all leave out the same.
use crate::document::Document;
use crate::object::{Dict, Object};
use std::collections::HashSet;

/// The layers of one file that are off as it opens
#[derive(Debug, Default)]
pub struct Layers {
    off: HashSet<u32>,
}

// what one question may look at, in a file that nests its answers
const DEPTH: usize = 16;
const PARTS: usize = 4096;

fn list(doc: &Document, d: &Dict, k: &str) -> Vec<u32> {
    doc.dict_get(d, k).and_then(|a| Some(a.as_array()?.iter().filter_map(Object::as_ref).map(|r| r.num).collect())).unwrap_or_default()
}

impl Layers {
    /// What the file's own first setting says (8.11.4.3)
    pub fn of(doc: &Document) -> Layers {
        let read = || {
            let cat = doc.catalog().ok()?;
            let all = doc.dict_get(cat.as_dict()?, "OCProperties")?;
            let all = all.as_dict()?;
            let d = doc.dict_get(all, "D")?;
            let d = d.as_dict()?;
            let mut off = HashSet::new();
            if doc.dict_get(d, "BaseState").is_some_and(|b| b.as_name().is_some_and(|n| *n == *"OFF")) {
                off.extend(list(doc, all, "OCGs"));
                list(doc, d, "ON").iter().for_each(|n| { off.remove(n); });
            }
            off.extend(list(doc, d, "OFF"));
            Some(off)
        };
        Layers { off: read().unwrap_or_default() }
    }

    /// Whether what belongs to `o` is not shown: a layer (`/OC`, or the properties of a `BDC`), or what a
    /// membership says of several (8.11.2.2)
    pub fn hides(&self, doc: &Document, o: Option<&Object>) -> bool {
        let Some(o) = o else { return false };
        if o.as_ref().is_some_and(|r| self.off.contains(&r.num)) {
            return true;
        }
        let it = doc.resolve(o);
        let Some(d) = it.as_dict() else { return false };
        if let Some(ve) = doc.dict_get(d, "VE") {
            if let Some(shown) = self.says(doc, &ve, 0, &mut PARTS.clone()) {
                return !shown;
            }
        }
        let Some(of) = d.get(&crate::Name::new("OCGs")) else { return false };
        let of: Vec<u32> = match (&*doc.resolve(of), of.as_ref()) {
            (Object::Array(a), _) => a.iter().filter_map(Object::as_ref).filter(|r| doc.resolve(&Object::Ref(*r)).as_dict().is_some()).map(|r| r.num).collect(),
            (Object::Dict(_), Some(r)) => vec![r.num],
            _ => vec![],
        };
        if of.is_empty() {
            return false;
        }
        let on = |n: &u32| !self.off.contains(n);
        !match doc.dict_get(d, "P").as_deref().and_then(Object::as_name).and_then(|n| n.as_str()) {
            Some("AllOn") => of.iter().all(on),
            Some("AnyOff") => !of.iter().all(on),
            Some("AllOff") => !of.iter().any(on),
            _ => of.iter().any(on),
        }
    }

    // an expression of layers: `[/And ...]`, `[/Or ...]`, `[/Not ...]`; none when it is not one
    fn says(&self, doc: &Document, o: &Object, depth: usize, left: &mut usize) -> Option<bool> {
        if depth > DEPTH || *left == 0 {
            return None;
        }
        *left -= 1;
        let it = doc.resolve(o);
        let Some(a) = it.as_array() else {
            it.as_dict()?;
            return Some(!self.off.contains(&o.as_ref()?.num));
        };
        let (how, of) = a.split_first()?;
        let mut parts = of.iter().map(|p| self.says(doc, p, depth + 1, left));
        match how.as_name()?.as_str()? {
            "Not" => parts.next()?.map(|b| !b),
            "And" => parts.try_fold(true, |all, b| Some(all & b?)),
            "Or" => parts.try_fold(false, |any, b| Some(any | b?)),
            _ => None,
        }
    }
}

/// Within a content stream, the marked content that is open, and whether any of it is not shown
#[derive(Debug, Default)]
pub struct Marked {
    open: Vec<bool>,
    hidden: usize,
}

impl Marked {
    /// `BMC` and `BDC` (14.6), with whether it hides what it holds
    pub fn begin(&mut self, hides: bool) {
        self.open.push(hides);
        self.hidden += usize::from(hides);
    }
    /// `EMC`
    pub fn end(&mut self) {
        self.hidden -= usize::from(self.open.pop() == Some(true));
    }
    pub fn hides(&self) -> bool {
        self.hidden > 0
    }
}

/// The layer a `BDC` names: `/OC` and its properties, in the resources `res` or written there
pub fn named(doc: &Document, res: &Dict, operands: &[Object]) -> Option<Object> {
    match (operands.first()?.as_name()?.as_str()?, operands.get(1)?) {
        ("OC", Object::Name(n)) => doc.dict_get(res, "Properties")?.as_dict()?.get(n).cloned(),
        ("OC", o) => Some(o.clone()),
        _ => None,
    }
}
