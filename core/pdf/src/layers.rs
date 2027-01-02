//! A PDF's layers (optional content, 8.11): which of them are not shown when it is opened, and which since the person
//! switched some (`Document::show_layer`). What is drawn, read as text, listed and taken over by a redaction asks
//! here, so that they all leave out the same.
use crate::document::Document;
use crate::object::{Dict, Object};
use std::collections::HashSet;

/// The layers of one file that are off
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layers {
    off: HashSet<u32>,
}

/// The most layers a list has, and the letters of a name
pub const MOST_LAYERS: usize = 1000;
const MOST_NAME: usize = 200;

/// One line of the list of layers: a layer, or a heading over some
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub depth: usize,
    /// the layer's object, and whether it is on; none for a heading
    pub layer: Option<(u32, bool)>,
    /// the file asks that it is not switched
    pub locked: bool,
}

// what one question may look at, in a file that nests its answers
const DEPTH: usize = 16;
const PARTS: usize = 4096;

fn list(doc: &Document, d: &Dict, k: &str) -> Vec<u32> {
    doc.dict_get(d, k).and_then(|a| Some(a.as_array()?.iter().filter_map(Object::as_ref).map(|r| r.num).collect())).unwrap_or_default()
}

impl Layers {
    /// What is off now: what the person switched, or what the file says
    pub fn of(doc: &Document) -> Layers {
        doc.switched().unwrap_or_else(|| Layers::told(doc))
    }

    /// The objects of those that are off
    pub fn off(&self) -> impl Iterator<Item = u32> + '_ {
        self.off.iter().copied()
    }

    /// What the file's own first setting says (8.11.4.3)
    pub fn told(doc: &Document) -> Layers {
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

// the file's layers, and the part of its settings `f` reads
fn settings<R>(doc: &Document, f: impl FnOnce(&[u32], &Dict) -> R) -> Option<R> {
    let cat = doc.catalog().ok()?;
    let all = doc.dict_get(cat.as_dict()?, "OCProperties")?;
    let all = all.as_dict()?;
    let d = doc.dict_get(all, "D");
    Some(f(&list(doc, all, "OCGs"), d.as_deref().and_then(Object::as_dict).unwrap_or(&Dict::new())))
}

impl Document {
    /// The layers of this file as its own list has them (`/Order`), or all of them where it has none
    pub fn layers(&self) -> Vec<Listed> {
        settings(self, |all, d| {
            let (now, locked): (_, HashSet<u32>) = (Layers::of(self), list(self, d, "Locked").into_iter().collect());
            let of = |num: u32, depth: usize| -> Option<Listed> {
                let it = self.get(self.locate(num)?.id).ok()?;
                let name = self.dict_get(it.as_dict()?, "Name").map(|n| if let Object::String(s) = &*n { crate::page::text_string(&s.bytes) } else { String::new() }).unwrap_or_default();
                Some(Listed { name: tidy(&name), depth, layer: Some((num, !now.off.contains(&num))), locked: locked.contains(&num) })
            };
            let (mut out, known): (_, HashSet<u32>) = (vec![], all.iter().copied().collect());
            if let Some(order) = self.dict_get(d, "Order") {
                self.ordered(&order, 0, &known, &of, &mut HashSet::new(), &mut PARTS.clone(), &mut out);
            }
            if !out.iter().any(|l| l.layer.is_some()) {
                out = all.iter().take(MOST_LAYERS).filter_map(|n| of(*n, 0)).collect();
            }
            out
        }).unwrap_or_default()
    }

    // an array of the order: layers, and arrays of what lies under the one before or, with words first, under those
    #[allow(clippy::too_many_arguments)]
    fn ordered(&self, o: &Object, depth: usize, known: &HashSet<u32>, of: &dyn Fn(u32, usize) -> Option<Listed>, had: &mut HashSet<u32>, left: &mut usize, out: &mut Vec<Listed>) {
        let Some(a) = o.as_array() else { return };
        for (i, it) in a.iter().enumerate() {
            if *left == 0 || out.len() >= MOST_LAYERS || depth > DEPTH {
                return;
            }
            *left -= 1;
            if let Some(num) = it.as_ref().map(|r| r.num).filter(|n| known.contains(n)) {
                if had.insert(num) {
                    out.extend(of(num, depth));
                }
                continue;
            }
            match &*self.resolve(it) {
                Object::String(s) if i == 0 && depth > 0 => out.push(Listed { name: tidy(&crate::page::text_string(&s.bytes)), depth: depth - 1, layer: None, locked: false }),
                sub @ Object::Array(_) => self.ordered(sub, depth + 1, known, of, had, left, out),
                _ => {}
            }
        }
    }

    /// Shows a layer from now on or hides it, for this document as it is open and whatever is made of it by an update; the
    /// file is not changed. Of layers of which one is shown at a time (`/RBGroups`) the others go off. False: it has none
    /// such, or it is locked
    pub fn show_layer(&self, num: u32, on: bool) -> bool {
        let new = settings(self, |all, d| {
            if !all.contains(&num) || list(self, d, "Locked").contains(&num) {
                return None;
            }
            let mut now = Layers::of(self);
            if on {
                now.off.remove(&num);
                let groups = self.dict_get(d, "RBGroups");
                for g in groups.as_deref().and_then(Object::as_array).unwrap_or_default().iter().take(PARTS) {
                    let g = self.resolve(g);
                    let g: Vec<u32> = g.as_array().unwrap_or_default().iter().take(PARTS).filter_map(Object::as_ref).map(|r| r.num).collect();
                    if g.contains(&num) {
                        now.off.extend(g.into_iter().filter(|n| *n != num));
                    }
                }
            } else {
                now.off.insert(num);
            }
            Some(now)
        }).flatten();
        let is = new.is_some();
        if is {
            self.switch(new);
        }
        is
    }

    /// Shows the layers as the file says again
    pub fn show_layers_as_told(&self) {
        self.switch(None);
    }
}

fn tidy(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MOST_NAME).collect();
    s.trim().into()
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
