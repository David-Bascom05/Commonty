//! A form made part of its pages: each answer drawn as it looks, and no field left to change. For a copy that is
//! handed on, or for a printer that leaves forms out.
use crate::append::Clean;
use crate::arrange::{dict_of, whole_tree};
use crate::forms::{acro, has_form, look, read, ticked, Chain, Kind, PUSH};
use crate::lines::code;
use crate::lock::{same, whole};
use crate::marks::{annotations, finish, key, name, Out};
use crate::rewrite::file;
use crate::running::{left_open, own, packed, plain, resources};
use crate::retype::content;
use crate::Refused;
use commonty_pdf::content::operations;
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Dict, Document, Object, Page, Stream};
use std::collections::{BTreeMap, HashSet};

const MOST: usize = 5000;
const NONE_SEEN: i64 = 2 | 32;
const PRINTED: i64 = 4;

fn numbers<const N: usize>(doc: &Document, d: &Dict, k: &str) -> Option<[f64; N]> {
    let o = doc.dict_get(d, k)?;
    let v: Vec<f64> = o.as_array()?.iter().take(N).filter_map(|x| doc.resolve(x).as_f64()).filter(|v| v.is_finite()).collect();
    v.try_into().ok()
}

fn is_widget(doc: &Document, d: &Dict) -> bool {
    doc.dict_get(d, "Subtype").is_some_and(|s| s.as_name().is_some_and(|s| *s == *"Widget"))
}

// where a look goes on the page (12.5.5): its box, through its own matrix, fitted into the field's
fn placed(doc: &Document, form: &Dict, rect: [f64; 4]) -> [f64; 6] {
    let b = numbers::<4>(doc, form, "BBox").unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let m = numbers::<6>(doc, form, "Matrix").unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
    let span = |v: [f64; 4]| (v.iter().copied().fold(f64::MAX, f64::min), v.iter().copied().fold(f64::MIN, f64::max));
    let ((x0, x1), (y0, y1)) = (span(corners.map(|c| c.0)), span(corners.map(|c| c.1)));
    let (l, r, b, t) = (rect[0].min(rect[2]), rect[0].max(rect[2]), rect[1].min(rect[3]), rect[1].max(rect[3]));
    let scale = |from: f64, to: f64| if from > 1e-9 { to / from } else { 1.0 };
    let (sx, sy) = (scale(x1 - x0, r - l), scale(y1 - y0, t - b));
    [sx, 0.0, 0.0, sy, l - x0 * sx, b - y0 * sy]
}

pub(crate) struct Flat<'a> {
    pub(crate) doc: &'a Document,
    form: Dict,
    layers: Layers,
    pub(crate) out: Out,
}

impl<'a> Flat<'a> {
    pub(crate) fn of(doc: &'a Document) -> Flat<'a> {
        Flat { doc, form: acro(doc).unwrap_or_default(), layers: Layers::of(doc), out: Out { changed: BTreeMap::new(), next: doc.size() } }
    }

    // what a field or a mark shows: its look, as an object of the file, and where; none for one that shows nothing
    pub(crate) fn shown(&mut self, page: &Page, at: &Object, d: &Dict) -> Result<Option<(Object, [f64; 6])>, Refused> {
        let doc = self.doc;
        let flags = doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0);
        if flags & NONE_SEEN != 0 || self.layers.hides(doc, d.get(&key("OC"))) {
            return Ok(None);
        }
        let Some(rect) = numbers::<4>(doc, d, "Rect") else { return Ok(None) };
        let chain = Chain::of(doc, at).unwrap_or_else(|| Chain(vec![(0, d.clone())]));
        let of = |t: &str| chain.get(doc, "FT").is_some_and(|f| f.as_name().is_some_and(|n| *n == *t));
        let button = of("Btn") && chain.int(doc, "Ff") & PUSH != 0;
        // a button to press is only for the screen, if the form says so
        if button && flags & PRINTED == 0 {
            return Ok(None);
        }
        let mut n = doc.dict_get(d, "AP").and_then(|ap| ap.as_dict().and_then(|ap| ap.get(&key("N")).cloned()));
        if let Some(Object::Dict(states)) = n.as_ref().map(|n| (*doc.resolve(n)).clone()) {
            n = doc.dict_get(d, "AS").and_then(|s| states.get(s.as_name()?).cloned());
            if n.is_none() {
                return Ok(None);
            }
        }
        if let Some(n) = n {
            let Object::Stream(s) = &*doc.resolve(&n) else { return Ok(None) };
            let m = placed(doc, &s.dict, rect);
            if s.dict.get(&key("Subtype")).and_then(Object::as_name).is_some_and(|k| *k == *"Form") && n.as_ref().is_some() {
                return Ok(Some((n, m)));
            }
            // drawn as an object of the page it has to say what it is
            let data = doc.stream_decoded(&doc.resolve(&n), &Cancel::new())?;
            if data.damaged || data.image.is_some() {
                return Err(Refused::Damaged("a field's look was not read whole"));
            }
            let mut dict = s.dict.clone();
            for k in ["Filter", "DecodeParms", "Length"] {
                dict.remove(&key(k));
            }
            dict.insert(key("Type"), name("XObject"));
            dict.insert(key("Subtype"), name("Form"));
            let mut new = plain(&data.data);
            new.dict.extend(dict);
            return Ok(Some((self.out.add(Object::Stream(new))?, m)));
        }
        // an answer whose file does not say how it looks: as Commonty shows it
        let Some((chain, f)) = read(doc, &self.layers, &self.form, page, at) else {
            let lost = !button && !of("Sig") && chain.get(doc, "V").is_some_and(|v| match v { Object::String(s) => !s.bytes.is_empty(), Object::Name(n) => n != *"Off", Object::Array(a) => !a.is_empty(), _ => true });
            return if lost { Err(Refused::Cannot("an answer in its form does not say how it looks")) } else { Ok(None) };
        };
        if f.value.is_empty() {
            return Ok(None);
        }
        let new: Stream = if let Kind::Tick { state, .. } = &f.kind {
            ticked(doc, d, *state == f.value)
        } else {
            if let Some(c) = f.value.chars().find(|c| *c != '\n' && code(*c).is_none()) {
                return Err(Refused::Letter(c));
            }
            look(doc, &self.form, &chain, &f.kind, f.size, f.align, &f.value)
        };
        let m = placed(doc, &new.dict, rect);
        Ok(Some((self.out.add(Object::Stream(new))?, m)))
    }
}

/// `doc` with its form drawn into the pages as it looks now, and nothing to fill in any more: no fields, no scripts of
/// theirs, no signature. Written anew, so that no answer that is not to be seen stays in it. Read back
pub fn flat(doc: &Document, cancel: &Cancel) -> Result<Document, Refused> {
    if acro(doc).is_none() || !has_form(doc) {
        return Err(Refused::Cannot("it has no form"));
    }
    let (_, pages) = whole_tree(doc, cancel)?;
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let mut clean = Clean::new(doc, cancel);
    let mut f = Flat::of(doc);
    let mut open: Option<Object> = None;
    for (n, page) in pages.iter().enumerate() {
        cancel.check()?;
        let all = annotations(doc, page);
        if all.len() > MOST {
            return Err(Refused::TooMuch);
        }
        let (mut stay, mut went, mut looks) = (vec![], false, vec![]);
        for a in all {
            let held = doc.resolve(&a);
            let Some(d) = held.as_dict().filter(|d| is_widget(doc, d)) else { stay.push(a); continue };
            if let Some(r) = a.as_ref() {
                if !clean.is(r.num) {
                    return Err(Refused::Damaged("a field was not read whole"));
                }
                // whatever else still leads to it finds nothing
                f.out.changed.insert(r.num, Object::Null);
            }
            looks.extend(f.shown(page, &a, d).map_err(|e| match e { Refused::Cannot(why) => Refused::CannotOn(n, why), e => e })?);
            went = true;
        }
        if !went {
            continue;
        }
        if !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut d = dict_of(doc, page.id)?;
        if stay.is_empty() { d.remove(&key("Annots")); } else { d.insert(key("Annots"), Object::Array(stay)); }
        if !looks.is_empty() {
            let ops = operations(&content(doc, page, cancel)?, doc.limits().operators, doc.limits().nesting, cancel)?;
            let left = left_open(&ops).ok_or(Refused::CannotOn(n, "its content is not in order"))?;
            let mut parts = own(doc, page);
            let first = match &open { Some(o) => o.clone(), None => open.insert(f.out.add(Object::Stream(plain(b"q\n")))?).clone() };
            parts.insert(0, first);
            let mut data = "\nQ".repeat(left + 1);
            let mut res = resources(doc, page);
            let mut xs = doc.dict_get(&res, "XObject").and_then(|x| x.as_dict().cloned()).unwrap_or_default();
            let mut next = 0usize;
            for (look, m) in looks {
                while xs.contains_key(&key(&format!("Answer{next}"))) {
                    next += 1;
                }
                let called = format!("Answer{next}");
                data += &format!("\nq {:.5} {:.5} {:.5} {:.5} {:.3} {:.3} cm /{called} Do Q", m[0], m[1], m[2], m[3], m[4], m[5]);
                xs.insert(key(&called), look);
            }
            parts.push(f.out.add(packed(data.as_bytes())?)?);
            res.insert(key("XObject"), Object::Dict(xs));
            d.insert(key("Resources"), Object::Dict(res));
            d.insert(key("Contents"), Object::Array(parts));
        }
        f.out.changed.insert(page.id.num, Object::Dict(d));
    }
    if !clean.is(root.num) {
        return Err(Refused::Damaged("an object to change was not read whole"));
    }
    let mut catalog = dict_of(doc, root)?;
    // with the form go its signatures and what vouches for them
    for k in ["AcroForm", "Perms", "DSS", "NeedsRendering"] {
        catalog.remove(&key(k));
    }
    f.out.changed.insert(root.num, Object::Dict(catalog));
    let first = finish(doc, &pages, f.out, false, HashSet::new(), cancel)?;
    let plan = whole(&first, cancel)?;
    let new = same(&plan, &first, Document::open(file(&first, &plan, None, cancel)?, doc.limits().clone(), cancel)?, cancel)?;
    let now = new.pages(cancel)?;
    let left = now.iter().any(|p| annotations(&new, p).iter().any(|a| new.resolve(a).as_dict().is_some_and(|d| is_widget(&new, d))));
    if left || acro(&new).is_some() || !now.iter().map(|p| (p.crop_box, p.rotate)).eq(pages.iter().map(|p| (p.crop_box, p.rotate))) {
        return Err(Refused::ReadBack("its form"));
    }
    Ok(new)
}
