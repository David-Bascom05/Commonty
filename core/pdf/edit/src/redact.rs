//! Redaction: a new file without what is under the boxes. It is not the old
//! file with things taken out, but one made from nothing with what its pages
//! draw: so nothing that is not seen comes along by oversight (notes, form
//! values, bookmarks, tags, titles, attached files, earlier versions).
use crate::anew::{int, op, real, six, Anew, Used};
use crate::append::may_append;
use crate::arrange::whole_tree;
use crate::cut::{around, covers, cut, inverse, meets, quad, Point, Quad, Seg, Sub};
use crate::forms::{fields, fill, Kind};
use crate::marks::{annotations, from_view, key, name, numbers, reals, Bounds, MOST};
use crate::rewrite::file;
use crate::Refused;
use commonty_pdf::cmap::CMap;
use commonty_pdf::content::{operations, Op};
use commonty_pdf::font::{Font, Glyph};
use commonty_pdf::glyph::{outline, Cmd};
use commonty_pdf::{Cancel, Dict, Document, Mat, Name, Object, Page, PdfString, Stream, StreamData};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// The new file, and which of the words taken out it still says somewhere: the
/// words, and the pages (from 0)
pub struct Redacted {
    pub doc: Document,
    pub left: Vec<(String, Vec<usize>)>,
}

// the most words told of that are left
const MOST_LEFT: usize = 20;
// "q" inside one another
const DEEP: usize = 10_000;
const MEASURE: &str = "some of its text is set in a way that cannot be measured yet";
const PATTERN: &str = "a box is on a pattern with words or pictures in it";
const FULL: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

/// A font as the new file has it, and how its letters lie
struct Face {
    // the same for the same font
    id: usize,
    font: Font,
    lens: Option<CMap>,
    // whether its letters are where the reader says
    sure: bool,
    // a Type 3 font's letters, each in its box
    boxes: HashMap<u32, Bounds>,
    bounds: Bounds,
    // where each letter's ink is, in units of the size, as it is asked for
    ink: RefCell<HashMap<u32, Option<Bounds>>>,
}

impl Face {
    fn ink(&self, g: &Glyph) -> Option<Bounds> {
        *self.ink.borrow_mut().entry(g.code).or_insert_with(|| {
            let mut all = vec![];
            for c in outline(&self.font, g)? {
                match c {
                    Cmd::Move(x, y) | Cmd::Line(x, y) => all.push((x, y)),
                    Cmd::Quad(a, b, x, y) => all.extend([(a, b), (x, y)]),
                    Cmd::Cubic(a, b, c, d, x, y) => all.extend([(a, b), (c, d), (x, y)]),
                    Cmd::Close => {}
                }
            }
            (!all.is_empty()).then(|| around(&all))
        })
    }
}

/// What was said under one box, and where the last letter of it ended
#[derive(Clone, Default)]
struct Said {
    text: String,
    end: Option<Point>,
}

impl Said {
    // a letter from `at` to `to`, as large as `size`
    fn add(&mut self, letter: &str, at: Point, to: Point, size: f64) {
        if let Some(e) = self.end {
            let far = (e.0 - at.0).hypot(e.1 - at.1);
            if far > size * 1.5 {
                self.text.push('\n');
            } else if far > size * 0.25 {
                self.text.push(' ');
            }
        }
        self.text.push_str(letter);
        self.end = Some(to);
    }
}

#[derive(Clone)]
struct Txt {
    font: Option<(Name, Rc<Face>)>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    mode: i64,
}

impl Txt {
    fn start() -> Txt {
        Txt { font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 100.0, tl: 0.0, rise: 0.0, mode: 0 }
    }
    // the operations that make `was` this
    fn from(&self, was: &Txt) -> Vec<u8> {
        let mut out = vec![];
        if let Some((n, f)) = &self.font {
            if was.font.as_ref().is_none_or(|(_, w)| w.id != f.id) || was.size != self.size {
                out.extend(op(&[Object::Name(n.clone()), real(self.size)], b"Tf"));
            }
        }
        for (now, had, o) in [(self.tc, was.tc, "Tc"), (self.tw, was.tw, "Tw"), (self.th, was.th, "Tz"), (self.tl, was.tl, "TL"), (self.rise, was.rise, "Ts"), (self.mode as f64, was.mode as f64, "Tr")] {
            if now != had {
                out.extend(op(&[real(now)], o.as_bytes()));
            }
        }
        out
    }
}

#[derive(Clone)]
struct Gs {
    ctm: Mat,
    txt: Txt,
    // what the stream written so far says of the text: with the text objects
    // as they were, and with the one being read written anew
    said: Txt,
    said_anew: Txt,
    // painted with a pattern that holds words or pictures: filling, stroking
    rich: [bool; 2],
}

/// What a content stream became
struct Drawn {
    data: Vec<u8>,
    used: Dict,
    // whether anything under a box, or off the page, was in it
    touched: bool,
    // whether it shows words or pictures
    rich: bool,
    // whether it has words nobody sees
    unseen: bool,
}

/// What of the page is to go
#[derive(Clone, Default)]
struct Where {
    boxes: Vec<Bounds>,
    // the page itself: words off it are seen by nobody
    page: Option<Bounds>,
    // the pictures, once known: words nobody sees stay on them, as a scan's do
    scans: Option<Vec<Quad>>,
}

struct Redact<'a> {
    new: Anew<'a>,
    on: Where,
    ops_left: u64,
    fonts: HashMap<u32, (Rc<Face>, Object)>,
    faces: usize,
    // forms and patterns that are the same wherever they are drawn
    plain: HashMap<u32, (Object, bool)>,
    states: HashMap<u32, Object>,
    off: HashSet<u32>,
    scans: Vec<Quad>,
    // what was said under each box, and where a letter went
    words: Vec<Said>,
    holes: Vec<Bounds>,
    layers_went: bool,
}

/// `doc` without what the boxes cover, on pages counted from 0 and in places
/// as on the page as shown. `doc` stays as it is
pub fn redact(doc: &Document, boxes: &[(usize, Vec<Bounds>)], cancel: &Cancel) -> Result<Redacted, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    let mut on: BTreeMap<usize, Vec<Bounds>> = BTreeMap::new();
    for (at, list) in boxes {
        let page = pages.get(*at).ok_or(Refused::OtherFile)?;
        for b in list {
            if b.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
                return Err(Refused::TooMuch);
            }
            let q = [from_view(page, b[0], b[1]), from_view(page, b[2], b[3])];
            let b = around(&q);
            let c = page.crop_box;
            if b[2] - b[0] < 0.1 || b[3] - b[1] < 0.1 || b[2] <= c[0] || b[0] >= c[2] || b[3] <= c[1] || b[1] >= c[3] {
                return Err(Refused::OffPage);
            }
            on.entry(*at).or_default().push(b);
        }
    }
    match on.values().map(Vec::len).sum::<usize>() {
        0 => return Err(Refused::Unchanged),
        n if n > MOST => return Err(Refused::TooMuch),
        _ => {}
    }
    // an answer in a form that has no look would be lost
    let bare: BTreeMap<u32, String> = pages.iter().flat_map(|p| fields(doc, p)).filter(|f| !f.drawn && !matches!(f.kind, Kind::Tick { .. })).map(|f| (f.of, f.value)).collect();
    if !bare.is_empty() {
        let values: Vec<(u32, String)> = bare.into_iter().collect();
        return redact(&fill(doc, &values, cancel)?, boxes, cancel);
    }

    let mut r = Redact::of(doc, cancel);
    let tree = r.new.add(Object::Null);
    let (mut kids, mut went, mut looks) = (vec![], vec![], vec![]);
    let mut links = vec![];
    for (i, page) in pages.iter().enumerate() {
        cancel.check()?;
        let boxes = on.remove(&i).unwrap_or_default();
        r.on = Where { boxes, page: Some(page.crop_box), scans: None };
        let here = |e: Refused| match e {
            Refused::Cannot(why) => Refused::CannotOn(i, why),
            e => e,
        };
        let (d, own_links) = r.page(page, &tree).map_err(here)?;
        links.push(own_links);
        kids.push(d);
        went.append(&mut r.words);
        looks.push((i, r.on.boxes.clone(), std::mem::take(&mut r.holes), std::mem::take(&mut r.layers_went)));
        // what this page leads to, so that it can be named if that cannot be taken over
        r.rest().map_err(here)?;
        (r.words, r.holes, r.layers_went) = (vec![], vec![], false);
    }
    r.rest()?;
    let gone = phrases(&went);
    // an address can say what was under a box
    for (d, links) in kids.iter_mut().zip(links) {
        let links: Vec<Object> = links.into_iter().filter(|(uri, _)| !gone.iter().any(|g| squeezed(uri).contains(&squeezed(g)))).map(|(_, l)| r.new.add(l)).collect();
        if !links.is_empty() {
            d.insert(key("Annots"), Object::Array(links));
        }
    }
    let kids: Vec<Object> = kids.into_iter().map(|d| r.new.add(Object::Dict(d))).collect();
    let Some(at) = tree.as_ref() else { return Err(Refused::OtherFile) };
    r.new.put(at.num, Object::Dict(Dict::from([(key("Type"), name("Pages")), (key("Count"), int(kids.len())), (key("Kids"), Object::Array(kids.clone()))])));
    let root = r.new.add(Object::Dict(Dict::from([(key("Type"), name("Catalog")), (key("Pages"), tree)])));
    let plan = r.new.plan(&root, &kids);

    let new = Document::open(file(doc, &plan, cancel)?, doc.limits().clone(), cancel)?;
    check(doc, &pages, &new, &looks, cancel)?;
    let left = left(&new, &gone, cancel)?;
    Ok(Redacted { doc: new, left })
}

/// The layers that are not shown when the file is opened (8.11.4)
fn layers_off(doc: &Document) -> HashSet<u32> {
    let read = || {
        let cat = doc.catalog().ok()?;
        let all = doc.dict_get(cat.as_dict()?, "OCProperties")?;
        let list = |d: &Dict, k: &str| -> Vec<u32> { doc.dict_get(d, k).and_then(|a| Some(a.as_array()?.iter().filter_map(Object::as_ref).map(|r| r.num).collect())).unwrap_or_default() };
        let d = doc.dict_get(all.as_dict()?, "D")?;
        let d = d.as_dict()?;
        let mut off: HashSet<u32> = list(d, "OFF").into_iter().collect();
        if doc.dict_get(d, "BaseState").is_some_and(|b| b.as_name().is_some_and(|n| *n == *"OFF")) {
            off.extend(list(all.as_dict()?, "OCGs"));
            list(d, "ON").iter().for_each(|n| { off.remove(n); });
        }
        Some(off)
    };
    read().unwrap_or_default()
}

impl<'a> Redact<'a> {
    fn of(doc: &'a Document, cancel: &'a Cancel) -> Redact<'a> {
        Redact {
            new: Anew::new(doc, cancel), on: Where::default(), ops_left: 0, fonts: HashMap::new(), faces: 0, plain: HashMap::new(), states: HashMap::new(),
            off: layers_off(doc), scans: vec![], words: vec![], holes: vec![], layers_went: false,
        }
    }

    fn doc(&self) -> &Document {
        self.new.doc
    }

    // a page of the new file, and the links on it: where to, and the link
    #[allow(clippy::type_complexity)]
    fn page(&mut self, page: &Page, tree: &Object) -> Result<(Dict, Vec<(String, Object)>), Refused> {
        self.new.sure(&Object::Ref(page.id))?;
        for part in page.dict.get(&key("Contents")).into_iter() {
            self.new.sure(part)?;
            for o in self.new.doc.resolve(part).as_array().unwrap_or_default() {
                self.new.sure(o)?;
            }
        }
        let (had, words) = (self.holes.len(), self.words.len());
        let mut drawn = self.page_drawn(page)?;
        if drawn.unseen && !self.scans.is_empty() {
            self.on.scans = Some(std::mem::take(&mut self.scans));
            self.holes.truncate(had);
            self.words.truncate(words);
            drawn = self.page_drawn(page)?;
        }
        self.scans.clear();
        let mut d = Dict::from([(key("Type"), name("Page")), (key("Parent"), tree.clone()), (key("MediaBox"), precise(&page.media_box)), (key("Resources"), Object::Dict(drawn.used))]);
        if page.crop_box != page.media_box {
            d.insert(key("CropBox"), precise(&page.crop_box));
        }
        if page.rotate != 0 {
            d.insert(key("Rotate"), Object::Int(page.rotate.into()));
        }
        for k in ["UserUnit", "Group"] {
            if let Some(v) = page.dict.get(&key(k)) {
                let v = self.new.copy(&self.new.doc.resolve(v));
                d.insert(key(k), v);
            }
        }
        d.insert(key("Contents"), self.new.add_stream(Dict::new(), &drawn.data)?);
        Ok((d, self.links(page)))
    }

    fn page_drawn(&mut self, page: &Page) -> Result<Drawn, Refused> {
        self.ops_left = self.doc().limits().operators;
        let data = self.whole_content(page)?;
        let res = self.doc().dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
        let mut used = Used::default();
        self.words.extend(vec![Said::default(); self.on.boxes.len()]);
        let mut drawn = self.content(&data, &res, Mat::ID, Txt::start(), false, 0, &mut used)?;
        drawn.data = [b"q\n", &drawn.data[..], b"Q\n"].concat();
        for a in annotations(self.new.doc, page).iter().take(MOST) {
            self.new.cancel.check()?;
            self.new.sure(a)?;
            let Some((look, m)) = self.look(a) else {
                // a note's sign goes with its words: the page looks other there
                if let Some([x0, y0, x1, y1]) = self.doc().resolve(a).as_dict().map(|d| numbers(self.doc(), d, "Rect")).as_deref() {
                    self.holes.push(around(&[(*x0, *y0), (*x1, *y1)]));
                }
                continue;
            };
            let Some((o, d)) = self.form(&look, Some(&res), m, &Txt::start(), 0)? else { continue };
            drawn.unseen |= d;
            let n = used.put("XObject", &key("Look"), o);
            drawn.data.extend([&b"q\n"[..], &op(&six(m), b"cm"), &op(&[Object::Name(n)], b"Do"), b"Q\n"].concat());
        }
        for b in &self.on.boxes {
            drawn.data.extend([&b"q\n"[..], &op(&[Object::Int(0)], b"g"), &op(&[real(b[0]), real(b[1]), real(b[2] - b[0]), real(b[3] - b[1])], b"re"), b"f\nQ\n"].concat());
        }
        drawn.used = used.dict();
        Ok(drawn)
    }

    // a page's content, all of it or none
    fn whole_content(&self, page: &Page) -> Result<Vec<u8>, Refused> {
        let (doc, mut out) = (self.doc(), vec![]);
        let Some(c) = page.dict.get(&key("Contents")) else { return Ok(out) };
        let c = doc.resolve(c);
        let parts = match &*c {
            Object::Array(a) => a.iter().map(|o| doc.resolve(o)).collect(),
            _ => vec![c.clone()],
        };
        for p in parts {
            if matches!(&*p, Object::Stream(_)) {
                out.extend(self.decoded(&p)?);
                out.push(b'\n');
            }
            if out.len() > doc.limits().page_bytes {
                return Err(commonty_pdf::Error::Limit("page content").into());
            }
        }
        Ok(out)
    }

    fn decoded(&self, o: &Object) -> Result<Vec<u8>, Refused> {
        let d = self.doc().stream_decoded(o, self.new.cancel)?;
        if d.damaged || d.image.is_some() { Err(Refused::Damaged("a page's content could not be read whole")) } else { Ok(d.data) }
    }

    // how an annotation looks and where that goes (12.5.5), as the viewer has it. A
    // note's sign is no part of the page; a link has no look
    fn look(&self, a: &Object) -> Option<(Object, Mat)> {
        let doc = self.doc();
        let a = doc.resolve(a);
        let d = a.as_dict()?;
        let kind = doc.dict_get(d, "Subtype")?;
        let hidden = doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0) & (2 | 32) != 0;
        if hidden || ["Popup", "Link", "Text", "FileAttachment"].iter().any(|k| kind.as_name().is_some_and(|n| *n == **k)) || self.is_off(d.get(&key("OC"))) {
            return None;
        }
        let [x0, y0, x1, y1] = numbers(doc, d, "Rect")[..] else { return None };
        let r = around(&[(x0, y0), (x1, y1)]);
        let ap = doc.dict_get(d, "AP")?;
        let ap = ap.as_dict()?;
        let mut look = ap.get(&key("N"))?.clone();
        if let Object::Dict(states) = &*doc.resolve(&look) {
            look = states.get(doc.dict_get(d, "AS")?.as_name()?)?.clone();
        }
        let form = doc.resolve(&look);
        let Object::Stream(s) = &*form else { return None };
        let b = self.box_of(&s.dict).unwrap_or(FULL);
        let b = around(&quad(self.matrix(&s.dict), b));
        let scale = |a: f64, b: f64, to: f64| if b - a > 1e-9 { to / (b - a) } else { 1.0 };
        let (sx, sy) = (scale(b[0], b[2], r[2] - r[0]), scale(b[1], b[3], r[3] - r[1]));
        Some((look, Mat([sx, 0.0, 0.0, sy, r[0] - b[0] * sx, r[1] - b[1] * sy])))
    }

    fn links(&self, page: &Page) -> Vec<(String, Object)> {
        let doc = self.doc();
        let read = |a: &Object| {
            let a = doc.resolve(a);
            let d = a.as_dict()?;
            if *doc.dict_get(d, "Subtype")?.as_name()? != *"Link" || self.is_off(d.get(&key("OC"))) {
                return None;
            }
            let [x0, y0, x1, y1] = numbers(doc, d, "Rect")[..] else { return None };
            let r = around(&[(x0, y0), (x1, y1)]);
            if self.on.boxes.iter().any(|b| meets(&quad(Mat::ID, r), b)) {
                return None;
            }
            let act = doc.dict_get(d, "A")?;
            let Object::String(uri) = &*doc.dict_get(act.as_dict()?, "URI")? else { return None };
            let act = Dict::from([(key("S"), name("URI")), (key("URI"), Object::String(uri.clone()))]);
            let link = [("Type", name("Annot")), ("Subtype", name("Link")), ("Rect", reals(&r)), ("Border", Object::Array(vec![Object::Int(0); 3])), ("A", Object::Dict(act))];
            Some((String::from_utf8_lossy(&uri.bytes).into_owned(), Object::Dict(link.into_iter().map(|(k, v)| (key(k), v)).collect())))
        };
        annotations(doc, page).iter().take(MOST).filter_map(read).collect()
    }

    fn matrix(&self, d: &Dict) -> Mat {
        <[f64; 6]>::try_from(numbers(self.doc(), d, "Matrix")).map_or(Mat::ID, Mat)
    }
    fn box_of(&self, d: &Dict) -> Option<Bounds> {
        let [a, b, c, e] = numbers(self.doc(), d, "BBox")[..] else { return None };
        Some(around(&[(a, b), (c, e)]))
    }

    // whether a layer, or all of several, is not shown
    fn is_off(&self, o: Option<&Object>) -> bool {
        let Some(o) = o else { return false };
        if let Some(r) = o.as_ref() {
            if self.off.contains(&r.num) {
                return true;
            }
        }
        let list = self.doc().resolve(o);
        let Some(of) = list.as_dict().and_then(|d| d.get(&key("OCGs"))) else { return false };
        if let Some(r) = of.as_ref().filter(|r| self.off.contains(&r.num)) {
            return self.off.contains(&r.num);
        }
        let of = self.doc().resolve(of);
        of.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|g| g.as_ref().is_some_and(|r| self.off.contains(&r.num))))
    }

    fn entry(&self, res: &Dict, kind: &str, n: &Name) -> Option<Object> {
        self.doc().dict_get(res, kind)?.as_dict()?.get(n).cloned()
    }

    fn face(&mut self, o: &Object) -> Result<Option<(Rc<Face>, Object)>, Refused> {
        if let Some(f) = o.as_ref().and_then(|r| self.fonts.get(&r.num)) {
            return Ok(Some(f.clone()));
        }
        self.new.sure(o)?;
        let doc = self.new.doc;
        let got = doc.resolve(o);
        let Some(d) = got.as_dict() else { return Ok(None) };
        let font = Font::load(doc, d, self.new.cancel);
        let (mut sure, mut lens) = (true, None);
        if font.composite {
            match doc.dict_get(d, "Encoding").as_deref() {
                Some(Object::Name(n)) => sure = *n == *"Identity-H",
                Some(e @ Object::Stream(_)) => {
                    lens = Some(CMap::parse(&self.decoded(e)?));
                    sure = false;
                }
                _ => sure = false,
            }
        }
        let mut boxes = HashMap::new();
        let mut bounds = [0.0; 4];
        if let Some(t3) = &font.type3 {
            if let [a, b, c, e] = numbers(doc, d, "FontBBox")[..] {
                bounds = around(&[(a, b), (c, e)]);
            }
            for code in 0..=255u8 {
                let Some(p) = font.glyph_name(code).and_then(|n| doc.dict_get(&t3.procs, &n)) else { continue };
                // a letter says how large it is at its start
                let Ok(data) = doc.stream_data(&p, self.new.cancel) else { continue };
                let head = &data[..data.len().min(300)];
                if let Some(d1) = operations(head, 50, 8, self.new.cancel)?.iter().find(|o| o.is("d1")) {
                    boxes.insert(u32::from(code), around(&[(d1.num(2), d1.num(3)), (d1.num(4), d1.num(5))]));
                }
            }
        }
        self.faces += 1;
        let made = (Rc::new(Face { id: self.faces, font, lens, sure, boxes, bounds, ink: RefCell::default() }), self.new.copy(o));
        if let Some(r) = o.as_ref() {
            self.fonts.insert(r.num, made.clone());
        }
        Ok(Some(made))
    }

    // a form drawn under `outer`, as the new file has it, and whether it has words
    // nobody sees. None: there is none to draw
    fn form(&mut self, o: &Object, res: Option<&Dict>, outer: Mat, txt: &Txt, depth: usize) -> Result<Option<(Object, bool)>, Refused> {
        let got = self.doc().resolve(o);
        let Object::Stream(s) = &*got else { return Ok(None) };
        if depth >= self.doc().limits().form_depth {
            return Err(commonty_pdf::Error::Limit("forms in one another").into());
        }
        self.new.sure(o)?;
        let ctm = self.matrix(&s.dict).then(outer);
        let area = self.box_of(&s.dict).map(|b| quad(ctm, b));
        let apart = area.is_none_or(|q| !self.on.boxes.iter().any(|b| meets(&q, b)) && self.on.page.is_none_or(|p| covers(&p, &q))) && (area.is_some() || self.on.page.is_none());
        let own = self.doc().dict_get(&s.dict, "Resources").and_then(|r| r.as_dict().cloned());
        let num = o.as_ref().map(|r| r.num).filter(|_| own.is_some());
        if let Some((new, _)) = num.filter(|_| apart).and_then(|n| self.plain.get(&n)) {
            return Ok(Some((new.clone(), false)));
        }
        let data = self.decoded(&got)?;
        let none = Dict::new();
        let mut used = Used::default();
        let drawn = self.content(&data, own.as_ref().or(res).unwrap_or(&none), ctm, txt.clone(), false, depth + 1, &mut used)?;
        // the same as drawn elsewhere, where nothing was special to this place
        if let Some((new, _)) = num.filter(|_| !drawn.touched && !drawn.unseen).and_then(|n| self.plain.get(&n)) {
            return Ok(Some((new.clone(), false)));
        }
        let mut d = Dict::from([(key("Type"), name("XObject")), (key("Subtype"), name("Form")), (key("Resources"), Object::Dict(used.dict()))]);
        for k in ["BBox", "Matrix", "Group"] {
            if let Some(v) = s.dict.get(&key(k)) {
                let v = self.new.copy(&self.new.doc.resolve(v));
                d.insert(key(k), v);
            }
        }
        let new = self.new.add_stream(d, &drawn.data)?;
        if let Some(n) = num.filter(|_| !drawn.touched && !drawn.unseen) {
            self.plain.insert(n, (new.clone(), drawn.rich));
        }
        Ok(Some((new, drawn.unseen)))
    }

    // a shading made of many small pieces, which can be a picture (8.7.4.5.5 on)
    fn is_mesh(&self, o: &Object) -> bool {
        let got = self.doc().resolve(o);
        let d = match &*got { Object::Stream(s) => &s.dict, Object::Dict(d) => d, _ => return false };
        self.doc().dict_get(d, "ShadingType").and_then(|t| t.as_i64()).is_none_or(|t| t >= 4)
    }

    // a pattern as the new file has it, and whether it holds words or pictures
    fn pattern(&mut self, o: &Object, res: &Dict, depth: usize) -> Result<Option<(Object, bool)>, Refused> {
        let got = self.doc().resolve(o);
        self.new.sure(o)?;
        let Object::Stream(s) = &*got else {
            let rich = got.as_dict().and_then(|d| d.get(&key("Shading"))).is_some_and(|s| self.is_mesh(s));
            return Ok((*got != Object::Null).then(|| (self.new.copy(o), rich)));
        };
        if let Some(p) = o.as_ref().and_then(|r| self.plain.get(&r.num)) {
            return Ok(Some(p.clone()));
        }
        if depth >= self.doc().limits().form_depth {
            return Err(commonty_pdf::Error::Limit("forms in one another").into());
        }
        let own = self.doc().dict_get(&s.dict, "Resources").and_then(|r| r.as_dict().cloned());
        // it repeats: it is nowhere in particular
        let on = std::mem::take(&mut self.on);
        let (data, mut used) = (self.decoded(&got)?, Used::default());
        let drawn = self.content(&data, own.as_ref().unwrap_or(res), Mat::ID, Txt::start(), false, depth + 1, &mut used);
        self.on = on;
        let drawn = drawn?;
        let mut d = Dict::from([(key("Resources"), Object::Dict(used.dict()))]);
        for k in ["Type", "PatternType", "PaintType", "TilingType", "BBox", "XStep", "YStep", "Matrix"] {
            if let Some(v) = s.dict.get(&key(k)) {
                let v = self.new.copy(&self.new.doc.resolve(v));
                d.insert(key(k), v);
            }
        }
        let made = (self.new.add_stream(d, &drawn.data)?, drawn.rich);
        if let Some(r) = o.as_ref() {
            self.plain.insert(r.num, made.clone());
        }
        Ok(Some(made))
    }

    // the forms among what was taken over whole: in a Type 3 letter, a mask of a shading
    fn rest(&mut self) -> Result<(), Refused> {
        self.on = Where::default();
        while let Some((old, new)) = self.new.next() {
            self.new.cancel.check()?;
            self.ops_left = self.doc().limits().operators;
            let from = Object::Ref(self.doc().locate(old).ok_or(Refused::Damaged("an object was not read whole"))?.id);
            self.new.sure(&from)?;
            let o = self.doc().resolve(&from);
            let is_form = matches!(&*o, Object::Stream(s) if self.doc().dict_get(&s.dict, "Subtype").is_some_and(|t| t.as_name().is_some_and(|n| *n == *"Form")));
            let o = if is_form {
                self.form(&from, None, Mat::ID, &Txt::start(), 1)?.map_or(Object::Null, |f| self.new.taken_out(&f.0))
            } else {
                self.new.copy(&o)
            };
            self.new.put(new, o);
        }
        self.new.refused.take().map_or(Ok(()), |why| Err(Refused::Cannot(why)))
    }

    /// A content stream run and written again: what is under a box is not in it
    #[allow(clippy::too_many_arguments)]
    fn content(&mut self, data: &[u8], res: &Dict, ctm: Mat, txt: Txt, off: bool, depth: usize, used: &mut Used) -> Result<Drawn, Refused> {
        let ops = operations(data, self.ops_left, self.doc().limits().nesting, self.new.cancel)?;
        self.ops_left = self.ops_left.saturating_sub(ops.len() as u64);
        // these are asked for without a name
        for k in ["DefaultGray", "DefaultRGB", "DefaultCMYK"] {
            if let Some(o) = self.entry(res, "ColorSpace", &key(k)) {
                let o = self.new.copy(&o);
                used.put("ColorSpace", &key(k), o);
            }
        }
        let gs = Gs { ctm, said: txt.clone(), said_anew: txt.clone(), txt, rich: [false; 2] };
        let mut c = Content { r: self, res, used, gs, stack: vec![], out: vec![], anew: vec![], began: 0, in_text: false, text_from: 0, tm: Mat::ID, tlm: Mat::ID, lost: false, kept_clip: false, subs: vec![], raw: vec![], clip: None, marked: vec![], off, depth, touched: false, rich: false, unseen: false };
        for (i, o) in ops.iter().enumerate() {
            if i % 1024 == 0 {
                c.r.new.cancel.check()?;
            }
            c.run(o)?;
        }
        if c.in_text {
            c.text_ends();
        }
        for _ in 0..c.stack.len() {
            c.out.extend_from_slice(b"Q\n");
        }
        Ok(Drawn { data: c.out, used: Dict::new(), touched: c.touched, rich: c.rich, unseen: c.unseen })
    }
}

struct Content<'r, 'a> {
    r: &'r mut Redact<'a>,
    res: &'r Dict,
    used: &'r mut Used,
    gs: Gs,
    stack: Vec<Gs>,
    out: Vec<u8>,
    // the text object being read with each run at its own place, for when a letter of it goes:
    // left as they were, the steps between words would say how wide each letter taken out was
    anew: Vec<u8>,
    // where in `out` it began
    began: usize,
    in_text: bool,
    // how many states were kept, and how long `out` was, when the text began
    text_from: usize,
    tm: Mat,
    tlm: Mat,
    lost: bool,
    kept_clip: bool,
    subs: Vec<Sub>,
    raw: Vec<u8>,
    clip: Option<&'static str>,
    // marked content: whether each is a layer that is off
    marked: Vec<bool>,
    off: bool,
    depth: usize,
    touched: bool,
    rich: bool,
    unseen: bool,
}

enum Item<'o> {
    Text(&'o PdfString),
    Step(f64),
}

impl Content<'_, '_> {
    fn hidden(&self) -> bool {
        self.off || self.marked.contains(&true)
    }

    fn put(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
        if self.in_text {
            self.anew.extend_from_slice(b);
        }
    }

    // the text's state said before something that needs it
    fn say(&mut self) {
        let b = self.gs.txt.from(&self.gs.said);
        self.out.extend(b);
        self.gs.said = self.gs.txt.clone();
        self.say_anew();
    }
    fn say_anew(&mut self) {
        if self.in_text {
            let b = self.gs.txt.from(&self.gs.said_anew);
            self.anew.extend(b);
        }
        self.gs.said_anew = self.gs.txt.clone();
    }

    fn run(&mut self, o: &Op) -> Result<(), Refused> {
        let n = |i: usize| o.num(i);
        let step = |x: f64, y: f64| Mat([1.0, 0.0, 0.0, 1.0, x, y]);
        let first = o.operands.first().and_then(Object::as_name);
        match o.operator.as_slice() {
            b"q" => {
                if self.stack.len() >= DEEP {
                    return Err(commonty_pdf::Error::Limit("states in one another").into());
                }
                self.put(b"q\n");
                self.stack.push(self.gs.clone());
            }
            b"Q" => if let Some(g) = self.stack.pop() {
                self.put(b"Q\n");
                self.gs = g;
                // begun inside: what was kept before the text is the same in both
                self.text_from = self.text_from.min(self.stack.len());
            },
            b"cm" => {
                if !self.subs.is_empty() {
                    return Err(Refused::Damaged("a page's content could not be read whole"));
                }
                let m = Mat([n(0), n(1), n(2), n(3), n(4), n(5)]);
                self.put(&op(&m.0.map(num), b"cm"));
                self.gs.ctm = m.then(self.gs.ctm);
            }
            b"w" | b"J" | b"j" | b"M" | b"d" | b"ri" | b"i" => self.put(&op(&o.operands, &o.operator)),
            b"g" | b"rg" | b"k" | b"G" | b"RG" | b"K" | b"sc" | b"SC" => {
                let stroke = o.operator[0].is_ascii_uppercase();
                self.gs.rich[usize::from(stroke)] = false;
                self.put(&op(&o.operands, &o.operator));
            }
            b"cs" | b"CS" => {
                let Some(n) = first else { return Ok(()) };
                let n = match self.r.entry(self.res, "ColorSpace", n) {
                    Some(c) => {
                        self.r.new.sure(&c)?;
                        let c = self.r.new.copy(&c);
                        self.used.put("ColorSpace", n, c)
                    }
                    None => n.clone(),
                };
                self.gs.rich[usize::from(o.is("CS"))] = false;
                self.put(&op(&[Object::Name(n)], &o.operator));
            }
            b"scn" | b"SCN" => {
                let mut list = o.operands.clone();
                let stroke = usize::from(o.is("SCN"));
                self.gs.rich[stroke] = false;
                if let Some(Object::Name(n)) = o.operands.last() {
                    let Some(p) = self.r.entry(self.res, "Pattern", n) else { return Ok(()) };
                    let Some((p, rich)) = self.r.pattern(&p, self.res, self.depth)? else { return Ok(()) };
                    self.gs.rich[stroke] = rich;
                    list.pop();
                    list.push(Object::Name(self.used.put("Pattern", n, p)));
                }
                self.put(&op(&list, &o.operator));
            }
            b"gs" => if let Some(n) = first { self.state(n)? },
            b"sh" => if let Some((n, s)) = first.and_then(|n| Some((n, self.r.entry(self.res, "Shading", n)?))) {
                if !self.hidden() {
                    if !self.r.on.boxes.is_empty() && self.r.is_mesh(&s) {
                        return Err(Refused::Cannot(PATTERN));
                    }
                    self.r.new.sure(&s)?;
                    let s = self.r.new.copy(&s);
                    let n = self.used.put("Shading", n, s);
                    self.put(&op(&[Object::Name(n)], b"sh"));
                }
            },

            b"BT" => {
                if self.in_text {
                    self.text_ends();
                }
                self.say();
                self.in_text = true;
                self.text_from = self.stack.len();
                self.began = self.out.len();
                self.anew.clear();
                self.lost = false;
                self.kept_clip = false;
                (self.tm, self.tlm) = (Mat::ID, Mat::ID);
                self.put(b"BT\n");
            }
            b"ET" => if self.in_text { self.text_ends() },
            b"Tf" => {
                let Some((name, f)) = first.and_then(|n| Some((n, self.r.entry(self.res, "Font", n)?))) else { return Err(Refused::Cannot(MEASURE)) };
                let Some((face, new)) = self.r.face(&f)? else { return Err(Refused::Cannot(MEASURE)) };
                let name = self.used.put("Font", name, new);
                self.gs.txt.font = Some((name.clone(), face));
                self.gs.txt.size = n(1);
                self.as_it_was(&op(&[Object::Name(name), num(n(1))], b"Tf"));
            }
            b"Tc" => { self.gs.txt.tc = n(0); self.as_it_was(&op(&[num(n(0))], b"Tc")) }
            b"Tw" => { self.gs.txt.tw = n(0); self.as_it_was(&op(&[num(n(0))], b"Tw")) }
            b"Tz" => { self.gs.txt.th = n(0); self.as_it_was(&op(&[num(n(0))], b"Tz")) }
            b"TL" => { self.gs.txt.tl = n(0); self.as_it_was(&op(&[num(n(0))], b"TL")) }
            b"Ts" => { self.gs.txt.rise = n(0); self.as_it_was(&op(&[num(n(0))], b"Ts")) }
            b"Tr" => { self.gs.txt.mode = n(0) as i64; self.as_it_was(&op(&[Object::Int(n(0) as i64)], b"Tr")) }
            // where text goes means nothing outside a text object
            b"Td" | b"TD" | b"Tm" | b"T*" | b"Tj" | b"TJ" | b"'" | b"\"" if !self.in_text => {}
            b"Td" | b"TD" => {
                if o.is("TD") {
                    self.gs.txt.tl = -n(1);
                }
                self.tlm = step(n(0), n(1)).then(self.tlm);
                self.tm = self.tlm;
                self.as_it_was(&op(&[num(n(0)), num(n(1))], &o.operator));
            }
            b"Tm" => {
                self.tlm = Mat([n(0), n(1), n(2), n(3), n(4), n(5)]);
                self.tm = self.tlm;
                self.as_it_was(&op(&self.tm.0.map(num), b"Tm"));
            }
            b"T*" => {
                self.next_line();
                self.as_it_was(b"T*\n");
            }
            b"Tj" => if let Some(Object::String(s)) = o.operands.first() { self.show(&[Item::Text(s)], o)? },
            b"'" => {
                self.next_line();
                if let Some(Object::String(s)) = o.operands.first() { self.show(&[Item::Text(s)], o)? }
            }
            b"\"" => {
                self.gs.txt.tw = n(0);
                self.gs.txt.tc = n(1);
                self.next_line();
                if let Some(Object::String(s)) = o.operands.get(2) { self.show(&[Item::Text(s)], o)? }
            }
            b"TJ" => if let Some(Object::Array(a)) = o.operands.first() {
                let items: Vec<Item> = a.iter().filter_map(|x| match x { Object::String(s) => Some(Item::Text(s)), x => x.as_f64().map(Item::Step) }).collect();
                self.show(&items, o)?;
            },

            b"m" | b"l" | b"c" | b"v" | b"y" | b"re" | b"h" => self.path(o),
            b"W" => self.clip = Some("W"),
            b"W*" => self.clip = Some("W*"),
            b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => self.paint(o)?,

            b"BI" => self.inline(o)?,
            b"Do" => if let Some(n) = first { self.draw(n)? },

            b"BMC" => self.marked.push(false),
            b"BDC" => {
                let layer = first.is_some_and(|t| *t == *"OC").then(|| o.operands.get(1)).flatten();
                let layer = match layer {
                    Some(Object::Name(n)) => self.r.entry(self.res, "Properties", n),
                    l => l.cloned(),
                };
                let off = self.r.is_off(layer.as_ref());
                self.r.layers_went |= off;
                self.marked.push(off);
            }
            b"EMC" => { self.marked.pop(); }
            // the rest draws nothing. What is written there (MP, DP) could say what a box covers
            _ => {}
        }
        Ok(())
    }

    // a text operation in the stream as it was
    fn as_it_was(&mut self, b: &[u8]) {
        if self.in_text {
            self.out.extend_from_slice(b);
            self.gs.said = self.gs.txt.clone();
        }
    }

    fn next_line(&mut self) {
        self.tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -self.gs.txt.tl]).then(self.tlm);
        self.tm = self.tlm;
    }

    fn text_ends(&mut self) {
        self.put(b"ET\n");
        self.in_text = false;
        if self.lost {
            self.touched = true;
            self.out.truncate(self.began);
            self.out.append(&mut self.anew);
            self.gs.said = self.gs.said_anew.clone();
            for g in self.stack.iter_mut().skip(self.text_from) {
                g.said = g.said_anew.clone();
            }
            // letters taken out were to be a clip, and none is left: nothing shows through
            if self.gs.txt.mode >= 4 && !self.kept_clip {
                self.out.extend_from_slice(b"0 0 0 0 re W n\n");
            }
        }
        self.gs.said_anew = self.gs.said.clone();
        self.anew.clear();
    }

    fn show(&mut self, items: &[Item], o: &Op) -> Result<(), Refused> {
        let Some((_, face)) = self.gs.txt.font.clone() else { return Err(Refused::Cannot(MEASURE)) };
        let placeless = |f: &Face| f.font.type3.is_some() && f.boxes.is_empty() && f.bounds[2] <= f.bounds[0];
        if !self.r.on.boxes.is_empty() && (!face.sure || placeless(&face)) {
            return Err(Refused::Cannot(MEASURE));
        }
        self.rich = true;
        self.as_it_was(&op(&o.operands, &o.operator));
        let t = self.gs.txt.clone();
        let th = t.th / 100.0;
        let mut run: Vec<Object> = vec![];
        let mut at = self.tm;
        for item in items {
            let s = match item {
                Item::Step(n) => {
                    self.tm = Mat([1.0, 0.0, 0.0, 1.0, -n / 1000.0 * t.size * th, 0.0]).then(self.tm);
                    if !run.is_empty() {
                        run.push(num(*n));
                    }
                    continue;
                }
                Item::Text(s) => s,
            };
            let mut i = 0;
            for g in face.font.glyphs(&s.bytes) {
                let long = match (&face.lens, face.font.composite) {
                    (Some(m), _) => m.code_len(&s.bytes[i..]),
                    (None, true) => 2.min(s.bytes.len() - i),
                    _ => 1,
                };
                let code = &s.bytes[i..i + long];
                i += long;
                let w = g.width / 1000.0;
                if self.goes(&face, &t, &g, w) {
                    self.lost = true;
                    self.flush(&mut run, at);
                } else {
                    if run.is_empty() {
                        at = self.tm;
                    }
                    match run.last_mut() {
                        Some(Object::String(p)) => p.bytes.extend_from_slice(code),
                        _ => run.push(Object::String(PdfString { bytes: code.to_vec(), hex: s.hex })),
                    }
                }
                let on = (w * t.size + t.tc + if g.space { t.tw } else { 0.0 }) * th;
                self.tm = Mat([1.0, 0.0, 0.0, 1.0, on, 0.0]).then(self.tm);
            }
        }
        self.flush(&mut run, at);
        Ok(())
    }

    fn flush(&mut self, run: &mut Vec<Object>, at: Mat) {
        if run.is_empty() {
            return;
        }
        self.kept_clip |= self.gs.txt.mode >= 4;
        self.say_anew();
        self.anew.extend(op(&six(at), b"Tm"));
        self.anew.extend(op(&[Object::Array(std::mem::take(run))], b"TJ"));
    }

    // whether a letter goes: it is under a box, or where nobody sees it
    fn goes(&mut self, face: &Face, t: &Txt, g: &Glyph, w: f64) -> bool {
        let m = Mat([t.size * t.th / 100.0, 0.0, 0.0, t.size, 0.0, t.rise]).then(self.tm).then(self.gs.ctm);
        let (area, m) = match &face.font.type3 {
            Some(t3) => {
                let b = face.boxes.get(&g.code).copied().filter(|b| b[2] > b[0] && b[3] > b[1]).unwrap_or(face.bounds);
                let b = if b[2] > b[0] && b[3] > b[1] { b } else { [0.0, 0.0, 1.0, 1.0] };
                (b, Mat(t3.matrix).then(m))
            }
            // a mark over the letter before it takes no room of its own
            None if w == 0.0 => ([-0.3, 0.0, 0.05, 0.7], m),
            None => ([w.min(0.0), 0.0, w.max(0.0), 0.7], m),
        };
        // what is drawn can lie elsewhere than the width says
        let ink = face.ink(g).map(|b| quad(m, inner(b)));
        // its middle: a box drawn over one word touches the edges of the next
        let core = quad(m, inner(area));
        if self.hidden() {
            return true;
        }
        let under: Vec<usize> = self.r.on.boxes.iter().enumerate().filter(|(_, b)| meets(&core, b) || ink.is_some_and(|q| meets(&q, b))).map(|(i, _)| i).collect();
        for i in &under {
            let at = self.r.words.len() - self.r.on.boxes.len() + i;
            if let Some(s) = self.r.words.get_mut(at) {
                s.add(&g.text, m.apply(0.0, 0.0), m.apply(w, 0.0), m.scale());
            }
        }
        if !under.is_empty() {
            let (h, d) = (area[3] - area[1], (area[2] - area[0]) * 0.3);
            self.r.holes.push(around(&quad(m, [area[0] - d, area[1] - h * 0.6, area[2] + d, area[3] + h * 0.6])));
            self.r.holes.extend(face.ink(g).map(|b| around(&quad(m, b))));
            return true;
        }
        if self.r.on.page.is_some_and(|p| !meets(&quad(m, area), &p)) {
            return true;
        }
        if t.mode == 3 {
            self.unseen = true;
            let c = around(&core);
            let c = ((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
            let dot = quad(Mat::ID, [c.0 - 0.01, c.1 - 0.01, c.0 + 0.01, c.1 + 0.01]);
            let b = around(&dot);
            return !self.r.on.scans.iter().flatten().any(|q| meets(q, &b));
        }
        false
    }

    fn path(&mut self, o: &Op) {
        let n = |i: usize| o.num(i);
        let at = |i: usize| self.gs.ctm.apply(n(i), n(i + 1));
        let last = self.subs.last().map(|s| if s.closed { s.start } else { s.segs.last().map_or(s.start, |s| match *s { Seg::Line(p) | Seg::Curve(.., p) => p }) });
        let new = |start: Point, segs: Vec<Seg>, closed: bool| Sub { start, segs, closed };
        match o.operator.as_slice() {
            b"m" => self.subs.push(new(at(0), vec![], false)),
            b"re" => {
                let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                let q = [(x + w, y), (x + w, y + h), (x, y + h)].map(|p| Seg::Line(self.gs.ctm.apply(p.0, p.1)));
                self.subs.push(new(at(0), q.to_vec(), true));
            }
            b"h" => if let Some(s) = self.subs.last_mut() { s.closed = true },
            _ => {
                // a line from nowhere is none
                let Some(from) = last else { return };
                let seg = match o.operator.as_slice() {
                    b"l" => Seg::Line(at(0)),
                    b"c" => Seg::Curve(at(0), at(2), at(4)),
                    b"v" => Seg::Curve(from, at(0), at(2)),
                    _ => Seg::Curve(at(0), at(2), at(2)),
                };
                if self.subs.last().is_some_and(|s| s.closed) {
                    self.subs.push(new(from, vec![], false));
                }
                if let Some(s) = self.subs.last_mut() {
                    s.segs.push(seg);
                }
            }
        }
        let list: Vec<Object> = (0..o.operands.len().min(6)).map(|i| num(n(i))).collect();
        self.raw.extend(op(&list, &o.operator));
    }

    fn paint(&mut self, o: &Op) -> Result<(), Refused> {
        let mut subs = std::mem::take(&mut self.subs);
        let raw = std::mem::take(&mut self.raw);
        let clip = self.clip.take().map(|c| op(&[], c.as_bytes()));
        let how = &o.operator[..];
        let (closes, fills, strokes) = (matches!(how, b"s" | b"b" | b"b*"), matches!(how, b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*"), matches!(how, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*"));
        if subs.is_empty() {
            return Ok(());
        }
        let area = around(&subs.iter().flat_map(Sub::points).collect::<Vec<_>>());
        let over = self.r.on.boxes.iter().any(|b| meets(&quad(Mat::ID, area), b)) && !self.hidden();
        if over && ((fills && self.gs.rich[0]) || (strokes && self.gs.rich[1])) {
            return Err(Refused::Cannot(PATTERN));
        }
        if self.hidden() {
            if let Some(c) = clip {
                self.put(&[&raw[..], &c, b"n\n"].concat());
            }
            return Ok(());
        }
        if closes {
            if let Some(s) = subs.last_mut() {
                s.closed = true;
            }
        }
        let mut cuts = false;
        if over {
            for b in &self.r.on.boxes {
                subs = subs.into_iter().filter_map(|s| match cut(&s, b) {
                    None => Some(s),
                    Some(new) => { cuts = true; new }
                }).collect();
            }
        }
        if !cuts {
            self.put(&[&raw[..], &clip.unwrap_or_default(), &op(&[], how)].concat());
            return Ok(());
        }
        self.touched = true;
        let Some(back) = inverse(self.gs.ctm).filter(|_| !subs.is_empty()) else {
            // a clip with nothing in it lets nothing through
            if clip.is_some() {
                self.put(b"0 0 0 0 re W n\n");
            }
            return Ok(());
        };
        let xy = |p: &[Point]| -> Vec<Object> { p.iter().map(|p| back.apply(p.0, p.1)).flat_map(|p| [real(p.0), real(p.1)]).collect() };
        let mut b = vec![];
        for s in &subs {
            b.extend(op(&xy(&[s.start]), b"m"));
            for g in &s.segs {
                b.extend(match *g { Seg::Line(p) => op(&xy(&[p]), b"l"), Seg::Curve(c, d, p) => op(&xy(&[c, d, p]), b"c") });
            }
            if s.closed {
                b.extend_from_slice(b"h\n");
            }
        }
        b.extend(clip.unwrap_or_default());
        b.extend(op(&[], match how { b"s" => b"S", b"b" => b"B", b"b*" => b"B*", h => h }));
        self.put(&b);
        Ok(())
    }

    fn state(&mut self, n: &Name) -> Result<(), Refused> {
        let Some(o) = self.r.entry(self.res, "ExtGState", n) else { return Ok(()) };
        self.r.new.sure(&o)?;
        let got = self.r.doc().resolve(&o);
        let Some(d) = got.as_dict() else { return Ok(()) };
        if d.contains_key(&key("Font")) {
            return Err(Refused::Cannot(MEASURE));
        }
        let mask = d.get(&key("SMask")).map(|m| self.r.doc().resolve(m));
        let new = match mask.as_deref() {
            Some(Object::Dict(m)) => {
                let mut rest = d.clone();
                rest.remove(&key("SMask"));
                let mut new = match self.r.new.copy(&Object::Dict(rest)) { Object::Dict(d) => d, _ => Dict::new() };
                let Some(g) = m.get(&key("G")) else { return Ok(()) };
                let Some((g, unseen)) = self.r.form(g, Some(self.res), self.gs.ctm, &Txt::start(), self.depth)? else { return Ok(()) };
                self.unseen |= unseen;
                let mut rest = m.clone();
                rest.remove(&key("G"));
                let Object::Dict(mut m) = self.r.new.copy(&Object::Dict(rest)) else { return Ok(()) };
                m.insert(key("G"), g);
                new.insert(key("SMask"), Object::Dict(m));
                // what it masks with is where this is drawn
                self.touched = true;
                self.r.new.add(Object::Dict(new))
            }
            _ => match o.as_ref().and_then(|r| self.r.states.get(&r.num)) {
                Some(s) => s.clone(),
                None => {
                    let s = self.r.new.copy(&got);
                    let s = self.r.new.add(s);
                    if let Some(r) = o.as_ref() {
                        self.r.states.insert(r.num, s.clone());
                    }
                    s
                }
            },
        };
        let n = self.used.put("ExtGState", n, new);
        self.put(&op(&[Object::Name(n)], b"gs"));
        Ok(())
    }

    fn draw(&mut self, n: &Name) -> Result<(), Refused> {
        let Some(o) = self.r.entry(self.res, "XObject", n) else { return Ok(()) };
        let got = self.r.doc().resolve(&o);
        let Object::Stream(s) = &*got else { return Ok(()) };
        if self.hidden() {
            return Ok(());
        }
        if self.r.is_off(s.dict.get(&key("OC"))) {
            self.r.layers_went = true;
            return Ok(());
        }
        let kind = self.r.doc().dict_get(&s.dict, "Subtype");
        let is = |k: &str| kind.as_ref().is_some_and(|n| n.as_name().is_some_and(|n| *n == *k));
        if is("Form") {
            self.say();
            let txt = self.gs.txt.clone();
            let had = (self.r.holes.len(), self.r.scans.len());
            let Some((new, unseen)) = self.r.form(&o, Some(self.res), self.gs.ctm, &txt, self.depth)? else { return Ok(()) };
            self.unseen |= unseen;
            self.rich = true;
            self.touched |= self.r.holes.len() > had.0 || self.near(&s.dict);
            let n = self.used.put("XObject", n, new);
            self.put(&op(&[Object::Name(n)], b"Do"));
        } else if is("Image") {
            self.r.new.sure(&o)?;
            let space = s.dict.get(&key("ColorSpace")).cloned();
            match self.picture(&got, space)? {
                Shown::No => {}
                Shown::Whole => {
                    let new = self.r.new.copy(&o);
                    let n = self.used.put("XObject", n, new);
                    self.put(&op(&[Object::Name(n)], b"Do"));
                }
                Shown::Cut(new) => {
                    let n = self.used.put("XObject", n, new);
                    self.put(&op(&[Object::Name(n)], b"Do"));
                }
            }
        }
        Ok(())
    }

    // whether a form is where a box is, or partly off the page: it is then this place's own
    fn near(&self, d: &Dict) -> bool {
        let Some(b) = self.r.box_of(d) else { return true };
        let q = quad(self.r.matrix(d).then(self.gs.ctm), b);
        self.r.on.boxes.iter().any(|b| meets(&q, b)) || self.r.on.page.is_some_and(|p| !covers(&p, &q))
    }

    fn picture(&mut self, o: &Object, space: Option<Object>) -> Result<Shown, Refused> {
        self.rich = true;
        let q = quad(self.gs.ctm, FULL);
        let on: Vec<Bounds> = self.r.on.boxes.iter().filter(|b| meets(&q, b)).copied().collect();
        if on.iter().any(|b| covers(b, &q)) || self.r.on.page.is_some_and(|p| !meets(&q, &p)) {
            self.touched = true;
            return Ok(Shown::No);
        }
        self.r.scans.push(q);
        if on.is_empty() {
            return Ok(Shown::Whole);
        }
        self.touched = true;
        // a sample goes whole where a box covers a part of it, and a photo's neighbours are a shade off
        if let Object::Stream(s) = o {
            let side = |long, short| self.r.new.get(&s.dict, long, short).and_then(|n| n.as_f64()).unwrap_or(1.0).max(1.0);
            let (dx, dy) = ((q[1].0 - q[0].0).hypot(q[1].1 - q[0].1) / side("Width", "W") * 3.0, (q[3].0 - q[0].0).hypot(q[3].1 - q[0].1) / side("Height", "H") * 3.0);
            let d = dx.max(dy);
            self.r.holes.extend(on.iter().map(|b| [b[0] - d, b[1] - d, b[2] + d, b[3] + d]));
        }
        let space = space.map(|s| self.r.new.copy(&s));
        Ok(Shown::Cut(self.r.new.blacken(o, space, self.gs.ctm, &on, false)?))
    }

    fn inline(&mut self, o: &Op) -> Result<(), Refused> {
        let (Some(Object::Dict(d)), Some(data)) = (o.operands.first(), &o.inline) else { return Ok(()) };
        if self.hidden() {
            return Ok(());
        }
        let mut d = d.clone();
        let space = ["CS", "ColorSpace"].into_iter().find(|k| d.contains_key(&key(k)));
        // by a name of the page's own, or a short name for a common one
        let long = |n: &Name| match n.as_str() { Some("G") => key("DeviceGray"), Some("RGB") => key("DeviceRGB"), Some("CMYK") => key("DeviceCMYK"), Some("I") => key("Indexed"), _ => n.clone() };
        let mut full = None;
        if let Some(k) = space {
            full = match d.get(&key(k)).cloned() {
                Some(Object::Name(n)) => match self.r.entry(self.res, "ColorSpace", &n) {
                    Some(c) => {
                        let new = self.r.new.copy(&c);
                        d.insert(key(k), Object::Name(self.used.put("ColorSpace", &n, new)));
                        Some(c)
                    }
                    None => Some(Object::Name(long(&n))),
                },
                Some(Object::Array(a)) => Some(Object::Array(a.iter().map(|x| x.as_name().map_or_else(|| x.clone(), |n| Object::Name(long(n)))).collect())),
                c => c,
            };
        }
        let mut whole = d.clone();
        if let (Some(k), Some(c)) = (space, &full) {
            whole.insert(key(k), c.clone());
        }
        match self.picture(&Object::Stream(Stream { dict: whole, data: StreamData::Owned(data.clone()) }), full)? {
            Shown::No => {}
            Shown::Cut(new) => {
                let n = self.used.put("XObject", &key("Inline"), new);
                self.put(&op(&[Object::Name(n)], b"Do"));
            }
            Shown::Whole => {
                let mut b = b"BI".to_vec();
                for (k, v) in d {
                    b.push(b' ');
                    crate::write::object(&mut b, &Object::Name(k));
                    b.push(b' ');
                    crate::write::object(&mut b, &v);
                }
                b.extend_from_slice(b"\nID ");
                b.extend_from_slice(data);
                b.extend_from_slice(b"\nEI\n");
                self.put(&b);
            }
        }
        Ok(())
    }
}

enum Shown {
    No,
    Whole,
    Cut(Object),
}

fn num(v: f64) -> Object {
    if v.fract() == 0.0 && v.abs() < 1e15 { Object::Int(v as i64) } else { Object::Real(v) }
}
fn precise(b: &Bounds) -> Object {
    Object::Array(b.iter().map(|v| num(*v)).collect())
}

// the middle of a letter: a box drawn over one word touches the edges of the next
fn inner(b: Bounds) -> Bounds {
    let (dx, dy) = ((b[2] - b[0]) * 0.15, (b[3] - b[1]) * 0.1);
    [b[0] + dx, b[1] + dy, b[2] - dx, b[3] - dy]
}

// its words, of letters and digits alone, all small, with a space around each
fn worded(s: &str) -> String {
    let small: String = s.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).flat_map(char::to_lowercase).collect();
    format!(" {} ", small.split_whitespace().collect::<Vec<_>>().join(" "))
}

// letters and digits alone, all small
fn squeezed(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What was taken out, to look for elsewhere: each line under a box, and of its words those that
/// name something, with a digit or a capital
fn phrases(went: &[Said]) -> Vec<String> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    let lines = || went.iter().flat_map(|w| w.text.lines()).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    let words = lines().flat_map(|l| l.split(' ').map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).collect::<Vec<_>>());
    let telling = words.filter(|w| w.chars().any(|c| c.is_numeric() || c.is_uppercase()));
    for p in lines().chain(telling) {
        let s = squeezed(&p);
        if s.chars().count() >= 3 && seen.insert(s) {
            out.push(p);
        }
    }
    out
}

/// Which of them the new file still says, and on which pages
fn left(new: &Document, gone: &[String], cancel: &Cancel) -> Result<Vec<(String, Vec<usize>)>, Refused> {
    if gone.is_empty() {
        return Ok(vec![]);
    }
    let mut said = vec![];
    for p in new.pages(cancel)? {
        let s = new.page_text(&p, cancel)?.plain();
        said.push((worded(&s), squeezed(&s)));
    }
    let mut out: Vec<(String, Vec<usize>)> = vec![];
    for g in gone {
        cancel.check()?;
        // as a word of its own, or a long one however it is set
        let (w, s) = (worded(g), squeezed(g));
        let long = s.chars().count() >= 8;
        let on: Vec<usize> = said.iter().enumerate().filter(|(_, p)| p.0.contains(&w) || (long && p.1.contains(&s))).map(|(i, _)| i).collect();
        // a word of a line that is told of already says nothing new
        if !on.is_empty() && !out.iter().any(|(had, at)| squeezed(had).contains(&s) && *at == on) {
            out.push((g.clone(), on));
            if out.len() == MOST_LEFT {
                break;
            }
        }
    }
    Ok(out)
}

// a page's number, its boxes, where letters went, and whether layers that are off were in it
type Look = (usize, Vec<Bounds>, Vec<Bounds>, bool);

/// The new file as it reads: made of pages alone, each as large as it was, with no letter under
/// a box, and outside the boxes looking as it did
fn check(doc: &Document, was: &[Page], new: &Document, looks: &[Look], cancel: &Cancel) -> Result<(), Refused> {
    let wrong = Refused::ReadBack;
    may_append(new).map_err(|_| wrong("its cross-reference data"))?;
    let (_, now) = whole_tree(new, cancel).map_err(|_| wrong("its pages"))?;
    if now.len() != was.len() || now.iter().zip(was).any(|(a, b)| a.media_box != b.media_box || a.crop_box != b.crop_box || a.rotate != b.rotate) {
        return Err(wrong("its pages"));
    }
    let root = new.catalog().map_err(|_| wrong("its pages"))?;
    if root.as_dict().is_none_or(|d| d.len() != 2) || new.trailer().keys().any(|k| ["Info", "Prev", "Encrypt", "XRefStm"].iter().any(|n| *k == **n)) {
        return Err(wrong("it holds more than its pages"));
    }
    let none = (0, vec![], vec![], false);
    for (i, (a, b)) in was.iter().zip(&now).enumerate() {
        cancel.check()?;
        let (_, boxes, holes, layers) = looks.iter().find(|l| l.0 == i).unwrap_or(&none);
        if !boxes.is_empty() {
            let mut again = Redact::of(new, cancel);
            again.on = Where { boxes: boxes.clone(), page: Some(b.crop_box), scans: Some(vec![]) };
            again.page_drawn(b)?;
            if again.words.iter().any(|w| w.end.is_some()) {
                return Err(wrong("words are left under a box"));
            }
        }
        if !layers && !alike(doc, a, new, b, &[&boxes[..], holes].concat(), cancel)? {
            return Err(Refused::CannotOn(i, "it would not look the same outside the boxes"));
        }
    }
    Ok(())
}

// both pages drawn, and compared away from the places given
fn alike(doc: &Document, a: &Page, new: &Document, b: &Page, but: &[Bounds], cancel: &Cancel) -> Result<bool, Refused> {
    let (w, h) = a.size();
    // a page about this many pixels large shows a missing letter
    let scale = (700.0 / w.max(h).max(1.0)).min(1.0);
    let (was, now) = (doc.render_page(a, scale, cancel)?, new.render_page(b, scale, cancel)?);
    if (was.width, was.height) != (now.width, now.height) {
        return Ok(false);
    }
    let mut free = vec![true; was.width * was.height];
    for b in but {
        let v = around(&[a.to_view(b[0], b[1]), a.to_view(b[2], b[3])]).map(|v| v * scale);
        let to = |v: f64, most: usize| v.clamp(0.0, most as f64) as usize;
        for y in to(v[1] - 3.0, was.height)..to(v[3] + 4.0, was.height) {
            free[y * was.width + to(v[0] - 3.0, was.width)..y * was.width + to(v[2] + 4.0, was.width)].fill(false);
        }
    }
    let far = |x: usize, y: usize| was.pixel(x, y).iter().zip(now.pixel(x, y)).any(|(a, b)| a.abs_diff(b) > 60);
    let differ = (0..was.height).flat_map(|y| (0..was.width).map(move |x| (x, y))).filter(|(x, y)| free[y * was.width + x] && far(*x, *y)).count();
    // a photo written again is a shade off here and there
    Ok(differ <= 12 + was.width * was.height / 5000)
}
