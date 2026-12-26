//! What a person puts on a page: marks, each a standard annotation (ISO
//! 32000-1, 12.5) with its own look, so other programs show it as well.
//! Places are those of the page as shown: points from its top left.
use crate::append::{append, check, may_append, Clean, MOST_NUMBER};
use crate::arrange::{dict_of, whole_tree};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Name, ObjId, Object, Page, PageText, Stream, StreamData};
use std::collections::{BTreeMap, BTreeSet};

/// The most marks one save takes and one page is read for, and the most boxes in one
pub const MOST: usize = 10_000;
// what a reader neither shows nor prints: hidden, and not to be viewed (12.5.3)
const HIDDEN: i64 = 2 | 32;

/// `[left, top, right, bottom]`
pub type Bounds = [f64; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub color: [u8; 3],
    pub shape: Shape,
}

/// What is to become of a page's marks
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// the mark at this place among the page's annotations taken off
    Off(usize),
    On(Mark),
    /// the mark at this place made like this one: what else it holds (who made it, a comment, answers) stays
    To(usize, Mark),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// text marked over, a box to a line
    Highlight(Vec<Bounds>),
}

/// A word of a page, to be marked. Words of one line that follow one another have the same `run`
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub bounds: Bounds,
    pub run: usize,
}

fn key(s: &str) -> Name {
    Name::new(s)
}
fn name(s: &str) -> Object {
    Object::Name(key(s))
}
fn reals(v: &[f64]) -> Object {
    // a hundredth of a point is finer than anyone sees
    Object::Array(v.iter().map(|x| Object::Real((x * 100.0).round() / 100.0)).collect())
}

// `Page::to_view` undone
fn from_view(page: &Page, x: f64, y: f64) -> (f64, f64) {
    let [l, b, r, t] = page.crop_box;
    match page.rotate {
        90 => (l + y, b + x),
        180 => (r - x, b + y),
        270 => (r - y, t - x),
        _ => (l + x, t - y),
    }
}

// a box with its corners in order, whichever two were given
fn bounds(a: (f64, f64), b: (f64, f64)) -> Bounds {
    [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
}
fn to_view(page: &Page, b: Bounds) -> Bounds {
    bounds(page.to_view(b[0], b[1]), page.to_view(b[2], b[3]))
}

/// The words in the order the page writes them, which keeps columns apart
pub fn words(text: &PageText, page: &Page) -> Vec<Word> {
    let mut out: Vec<Word> = vec![];
    // the word being read: its box in the page's own space, and its line
    let mut word: Option<Bounds> = None;
    let mut run = 0;
    let mut last: Option<(f64, f64, f64)> = None;
    for g in &text.glyphs {
        if out.len() >= MOST * 5 {
            break;
        }
        // text that does not run across the page as written has no width here
        if g.size <= 0.0 || g.x1 <= g.x0 {
            continue;
        }
        let same_line = last.is_some_and(|(_, y, size)| (y - g.y).abs() <= 0.3 * size.max(g.size));
        let gap = last.map_or(0.0, |(x, _, _)| g.x0 - x);
        let new_run = !same_line || gap > 2.0 * g.size || gap < -0.5 * g.size;
        let space = g.text.trim().is_empty();
        if new_run || space || gap > 0.25 * g.size {
            out.extend(word.take().map(|b| Word { bounds: to_view(page, b), run }));
        }
        run += usize::from(new_run && last.is_some());
        last = Some((g.x1, g.y, g.size));
        if !space {
            let b = [g.x0, g.y - 0.2 * g.size, g.x1, g.y + 0.8 * g.size];
            word = Some(word.map_or(b, |w| [w[0].min(b[0]), w[1].min(b[1]), w[2].max(b[2]), w[3].max(b[3])]));
        }
    }
    out.extend(word.map(|b| Word { bounds: to_view(page, b), run }));
    out
}

fn annotations(doc: &Document, page: &Page) -> Vec<Object> {
    doc.dict_get(&page.dict, "Annots").and_then(|a| a.as_array().map(<[Object]>::to_vec)).unwrap_or_default()
}

/// The marks a page has, each with its place among the page's annotations
pub fn marks(doc: &Document, page: &Page) -> Vec<(usize, Mark)> {
    let list = annotations(doc, page);
    list.iter().take(MOST).enumerate().filter_map(|(i, a)| Some((i, read(doc, page, doc.resolve(a).as_dict()?)?))).collect()
}

fn numbers(doc: &Document, d: &Dict, k: &str) -> Vec<f64> {
    let list = doc.dict_get(d, k);
    let list = list.as_deref().and_then(Object::as_array).unwrap_or_default();
    list.iter().take(MOST * 8).map_while(|x| doc.resolve(x).as_f64().filter(|x| x.is_finite())).collect()
}

/// The page without the marks `marks` reads: the window draws those itself, so
/// that one can be changed without the page being drawn again
pub fn unmarked(doc: &Document, page: &Page) -> Page {
    let mut page = page.clone();
    let ours: BTreeSet<usize> = marks(doc, &page).into_iter().map(|(at, _)| at).collect();
    if !ours.is_empty() {
        let left = annotations(doc, &page).into_iter().enumerate().filter(|(i, _)| !ours.contains(i)).map(|(_, a)| a).collect();
        page.dict.insert(key("Annots"), Object::Array(left));
    }
    page
}

fn read(doc: &Document, page: &Page, d: &Dict) -> Option<Mark> {
    if doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0) & HIDDEN != 0 {
        return None;
    }
    if doc.dict_get(d, "Subtype")?.as_name()? != "Highlight" {
        return None;
    }
    let mut boxes: Vec<Bounds> = numbers(doc, d, "QuadPoints").chunks_exact(8).map(|q| {
        let (x, y) = ([q[0], q[2], q[4], q[6]], [q[1], q[3], q[5], q[7]]);
        let least = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
        let most = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
        to_view(page, [least(x), least(y), most(x), most(y)])
    }).collect();
    if boxes.is_empty() {
        let r = numbers(doc, d, "Rect");
        boxes.push(to_view(page, [*r.first()?, *r.get(1)?, *r.get(2)?, *r.get(3)?]));
    }
    Some(Mark { color: color(doc, d), shape: Shape::Highlight(boxes) })
}

// a mark's colour on white paper: grey, RGB or CMYK, made lighter by its opacity
fn color(doc: &Document, d: &Dict) -> [u8; 3] {
    let c: Vec<f64> = numbers(doc, d, "C").iter().map(|x| x.clamp(0.0, 1.0)).collect();
    let rgb = match c[..] {
        [g] => [g, g, g],
        [r, g, b] => [r, g, b],
        [c, m, y, k] => [c, m, y].map(|x| (1.0 - x) * (1.0 - k)),
        _ => [1.0, 0.9, 0.4],
    };
    let opacity = doc.dict_get(d, "CA").and_then(|a| a.as_f64()).filter(|a| a.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0);
    rgb.map(|x| ((1.0 - opacity * (1.0 - x)) * 255.0).round() as u8)
}

/// `doc` with its marks changed, each on its page, as an update after its own bytes, read back
pub fn mark(doc: &Document, changes: &[(usize, Change)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    if changes.is_empty() {
        return Err(Refused::Unchanged);
    }
    if changes.len() > MOST {
        return Err(Refused::TooMuch);
    }
    let mut touched: BTreeMap<usize, Vec<&Change>> = BTreeMap::new();
    for (page, change) in changes {
        touched.entry(*page).or_default().push(change);
    }
    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    for (page, changes) in touched {
        cancel.check()?;
        let page = pages.get(page).ok_or(Refused::OtherFile)?;
        let mut d = dict_of(doc, page.id)?;
        let there: BTreeSet<usize> = marks(doc, page).into_iter().map(|(at, _)| at).collect();
        let (mut gone, mut met) = (BTreeSet::new(), BTreeSet::new());
        for c in &changes {
            let (Change::Off(at) | Change::To(at, _)) = c else { continue };
            // marks alone, and each once
            if !there.contains(at) || !met.insert(*at) {
                return Err(Refused::OtherFile);
            }
            if let Change::Off(at) = c {
                gone.insert(*at);
            }
        }
        let held = d.get(&key("Annots"));
        let whole = match held {
            None | Some(Object::Array(_) | Object::Null) => true,
            Some(Object::Ref(r)) => clean.is(r.num) && matches!(&*doc.resolve(&Object::Ref(*r)), Object::Array(_)),
            Some(_) => false,
        };
        if !whole || !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut list = annotations(doc, page);
        let mut new = vec![];
        for c in &changes {
            let (was, m) = match c {
                Change::Off(_) => continue,
                Change::On(m) => (None, m),
                Change::To(at, m) => (Some(*at), m),
            };
            let (made, look) = written(m, page)?;
            let mut d = was.and_then(|at| doc.resolve(&list[at]).as_dict().cloned()).unwrap_or_default();
            // its strength was made part of its colour
            d.remove(&key("CA"));
            d.extend(made);
            d.insert(key("AP"), Object::Dict(Dict::from([(key("N"), out.add(Object::Stream(look))?)])));
            match was.map(|at| (at, list[at].as_ref())) {
                Some((_, Some(r))) if !clean.is(r.num) => return Err(Refused::Damaged("an object to change was not read whole")),
                Some((_, Some(r))) => { out.changed.insert(r.num, Object::Dict(d)); }
                Some((at, None)) => list[at] = out.add(Object::Dict(d))?,
                None => new.push(out.add(Object::Dict(d))?),
            }
        }
        // the window some programs open for a mark goes with it
        let popups: Vec<Object> = gone.iter().filter_map(|g| doc.resolve(&list[*g]).as_dict()?.get(&key("Popup")).cloned()).collect();
        let mut left: Vec<Object> = list.into_iter().enumerate().filter(|(i, o)| !gone.contains(i) && !popups.contains(o)).map(|(_, o)| o).collect();
        left.append(&mut new);
        // the page's own list, even where it was shared with another page
        d.insert(key("Annots"), Object::Array(left));
        out.changed.insert(page.id.num, Object::Dict(d));
    }
    let new = Document::open(append(doc, &out.changed), doc.limits().clone(), cancel)?;
    check(doc, &new, &out.changed)?;
    let same = whole_tree(&new, cancel).is_ok_and(|(_, p)| p.iter().map(|p| p.id).eq(pages.iter().map(|p| p.id)));
    if same { Ok(new) } else { Err(Refused::ReadBack("its pages")) }
}

/// The objects of the update, new ones numbered after the file's own
struct Out {
    changed: BTreeMap<u32, Object>,
    next: u32,
}

impl Out {
    // a reference to what was added
    fn add(&mut self, o: Object) -> Result<Object, Refused> {
        // one is left for the cross-reference stream
        if self.next >= MOST_NUMBER {
            return Err(Refused::Damaged("its object numbers are too high"));
        }
        self.changed.insert(self.next, o);
        self.next += 1;
        Ok(Object::Ref(ObjId::new(self.next - 1, 0)))
    }
}

// the annotation, and its look: a form (8.10) in the page's own space
fn written(m: &Mark, page: &Page) -> Result<(Dict, Stream), Refused> {
    let Shape::Highlight(boxes) = &m.shape;
    let (w, h) = page.size();
    if boxes.len() > MOST || boxes.iter().flatten().any(|x| !x.is_finite()) {
        return Err(Refused::TooMuch);
    }
    // what is off the page is cut
    let on = |b: &Bounds| [b[0].clamp(0.0, w), b[1].clamp(0.0, h), b[2].clamp(0.0, w), b[3].clamp(0.0, h)];
    let boxes: Vec<Bounds> = boxes.iter().map(on).filter(|b| b[2] > b[0] && b[3] > b[1]).map(|b| bounds(from_view(page, b[0], b[1]), from_view(page, b[2], b[3]))).collect();
    let rect = boxes.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).ok_or(Refused::OffPage)?;
    // top left, top right, bottom left, bottom right: the order programs write, whatever 12.5.6.10 says
    let quads: Vec<f64> = boxes.iter().flat_map(|[l, b, r, t]| [*l, *t, *r, *t, *l, *b, *r, *b]).collect();
    let rgb = m.color.map(|c| f64::from(c) / 255.0);
    let mut look = format!("/M gs {:.3} {:.3} {:.3} rg\n", rgb[0], rgb[1], rgb[2]);
    for [l, b, r, t] in &boxes {
        look += &format!("{l:.2} {b:.2} {:.2} {:.2} re\n", r - l, t - b);
    }
    look += "f\n";
    let int = Object::Int;
    let d = Dict::from([
        (key("Type"), name("Annot")),
        (key("Subtype"), name("Highlight")),
        (key("Rect"), reals(&rect)),
        (key("QuadPoints"), reals(&quads)),
        (key("C"), Object::Array(rgb.iter().map(|x| Object::Real((x * 1000.0).round() / 1000.0)).collect())),
        // printed with the page
        (key("F"), int(4)),
        (key("P"), Object::Ref(page.id)),
    ]);
    // laid over the text as ink is, so the letters stay black
    let blend = Dict::from([(key("M"), Object::Dict(Dict::from([(key("BM"), name("Multiply"))])))]);
    let form = Dict::from([
        (key("Type"), name("XObject")),
        (key("Subtype"), name("Form")),
        (key("BBox"), reals(&rect)),
        (key("Resources"), Object::Dict(Dict::from([(key("ExtGState"), Object::Dict(blend))]))),
        (key("Length"), int(look.len() as i64)),
    ]);
    Ok((d, Stream { dict: form, data: StreamData::Owned(look.into_bytes()) }))
}
