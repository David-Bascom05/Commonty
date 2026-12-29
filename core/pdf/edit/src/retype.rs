//! The page's own text changed, a line at a time. Only the letters that are
//! other than before are taken out of the page's instructions and set anew,
//! in the line's own font where the file has them there, else in one every
//! program has that looks like it. What follows on the line moves along;
//! nothing else on the page does, and that is looked at before the caller
//! gets the file. The lines of one paragraph are changed together, and broken anew (`rewrap.rs`).
use crate::anew::op;
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::marks::{finish, key, name, Bounds, Out};
use crate::redact::alike;
use crate::rewrap::{self, pieces, said};
use crate::rewrite::{deflated, may_delete};
use crate::Refused;
use commonty_pdf::content::{operations, Op};
use commonty_pdf::font::{Face, Font, Glyph};
use commonty_pdf::glyph::outline;
use commonty_pdf::layers::{self, Layers, Marked};
use commonty_pdf::{Cancel, Dict, Document, Mat, Name, Object, Page, PdfString, Stream, StreamData};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// The most letters of a line
const MOST_LETTERS: usize = 2000;
/// and typed for a paragraph
const MOST_TYPED: usize = 10_000;
// letters read of one page, and "q" inside one another
const MOST_READ: usize = 200_000;
const DEEP: usize = 10_000;
/// Text this large has no use but to be hidden
const SMALLEST: f64 = 1.0;

/// A line of a page's own text that can be changed
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    /// where it is on the page as shown. One that runs aslant: as it would be were it turned level about its middle
    pub bounds: Bounds,
    /// how far it is turned from there, in degrees with the clock: 0 along an edge of the page
    pub turn: f64,
    /// the corner above its first letter, which stays where it is when its words change
    pub at: (f64, f64),
    pub text: String,
    /// how many lines it has: more than one are a paragraph, whose lines are broken anew
    pub lines: usize,
}

pub(crate) struct Lettered {
    pub font: Font,
    // the bytes of each letter this font is sure to have, and how far they go
    pub codes: HashMap<String, (Vec<u8>, f64)>,
}

#[derive(Clone)]
struct State {
    ctm: Mat,
    font: Option<(Name, Rc<Lettered>)>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    mode: i64,
}

// an operation that shows text
pub(crate) struct Show {
    op: usize,
    pub font: (Name, Rc<Lettered>),
    size: f64,
    // letter and word space, in thousandths of the size
    tc: f64,
    tw: f64,
    // where it begins and ends along its line, and how long a thousandth of the size is there
    from: f64,
    to: f64,
    pub unit: f64,
    // across it, and how far a rise of one goes there and along
    down: f64,
    rise: f64,
    lift: f64,
    lean: f64,
    // the marked content around it that says other words for it
    says: Vec<usize>,
}

impl Show {
    pub fn goes(&self, width: f64, space: bool) -> f64 {
        width + self.tc + if space { self.tw } else { 0.0 }
    }
}

#[derive(Clone)]
pub(crate) struct Letter {
    pub text: String,
    pub bytes: Vec<u8>,
    // none for a space the page leaves without writing one
    pub show: Option<usize>,
    pub from: f64,
    // where its ink may end, and how far it goes with its spacing, in thousandths
    pub to: f64,
    pub goes: f64,
    // across the line, and how large
    pub down: f64,
    pub size: f64,
    pub way: (f64, f64),
}

pub(crate) struct Lines {
    data: Vec<u8>,
    ops: Vec<Op>,
    pub shows: Vec<Show>,
    pub letters: Vec<Letter>,
    // the letters of each line that can be changed
    pub lines: Vec<std::ops::Range<usize>>,
}

impl Lines {
    fn text(&self, line: &std::ops::Range<usize>) -> String {
        self.letters[line.clone()].iter().map(|l| l.text.as_str()).collect()
    }
}

fn place(way: (f64, f64), along: f64, down: f64) -> (f64, f64) {
    (way.0 * along - way.1 * down, way.1 * along + way.0 * down)
}

// how far a letter reaches below its line and above it, of its size
const LOW: f64 = -0.22;
const HIGH: f64 = 0.85;

// whether a line runs along an edge of the page
pub(crate) fn straight(way: (f64, f64)) -> bool {
    way.0.abs() > 0.9999 || way.1.abs() > 0.9999
}

fn about(way: (f64, f64), (from, to): (f64, f64), (low, high): (f64, f64)) -> Bounds {
    [(from, low), (to, low), (from, high), (to, high)].map(|(a, d)| place(way, a, d)).map(|(x, y)| [x, y, x, y]).into_iter().reduce(both).unwrap_or_default()
}

// a box on the page, in its own space
pub(crate) fn boxed(l: &Letter, from: f64, to: f64) -> Bounds {
    about(l.way, (from, to), (l.down + LOW * l.size, l.down + HIGH * l.size))
}

// the same without what is beside a line that runs aslant: many small boxes along it, each reaching into the next.
// `thin`: how much of its size is left off below and above
pub(crate) fn band(l: &Letter, from: f64, to: f64, thin: f64) -> Vec<Bounds> {
    let high = (l.down + (LOW + thin) * l.size, l.down + (HIGH - thin) * l.size);
    if straight(l.way) {
        return vec![about(l.way, (from, to), high)];
    }
    let n = ((to - from) / (0.25 * l.size)).ceil().clamp(1.0, 4000.0);
    let step = (to - from) / n;
    (0..n as usize).map(|i| about(l.way, (from + i as f64 * step, from + (i + 1) as f64 * step), high)).collect()
}

pub(crate) fn both(a: Bounds, b: Bounds) -> Bounds {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

// letters written from right to left, whose order on the page is not the one they are read in
fn leftward(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn matrix(o: &Op) -> Mat {
    Mat([o.num(0), o.num(1), o.num(2), o.num(3), o.num(4), o.num(5)])
}

fn lettered(font: Font) -> Lettered {
    let mut codes = HashMap::new();
    // a font that is not in the file, or is there whole, has its letters; one in part only those that are used
    let part = font.base_font.as_bytes().get(6) == Some(&b'+');
    if !font.composite && !part {
        for b in 32..=255u8 {
            let Some(g) = font.glyphs(&[b]).pop() else { continue };
            let there = matches!(font.face, Face::Stand(..)) || g.text == " " || outline(&font, &g).is_some_and(|o| !o.is_empty());
            if there && g.width > 0.0 && g.text.chars().count() == 1 {
                codes.entry(g.text.clone()).or_insert((vec![b], g.width));
            }
        }
    }
    Lettered { font, codes }
}

// the page's content whole, or not at all: what cannot be read must not be lost
pub(crate) fn content(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Vec<u8>, Refused> {
    let Some(c) = page.dict.get(&key("Contents")) else { return Ok(vec![]) };
    let held = doc.resolve(c);
    let parts = match &*held {
        Object::Array(a) => a.clone(),
        _ => vec![c.clone()],
    };
    for p in &parts {
        let p = doc.resolve(p);
        if matches!(&*p, Object::Null) {
            continue;
        }
        if !matches!(&*p, Object::Stream(_)) || doc.stream_data(&p, cancel).is_err() {
            cancel.check()?;
            return Err(Refused::Damaged("a page's content could not be read whole"));
        }
    }
    Ok(doc.page_content(page, cancel)?)
}

fn read(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Lines, Refused> {
    let data = content(doc, page, cancel)?;
    let ops = operations(&data, doc.limits().operators, doc.limits().nesting, cancel)?;
    let res = doc.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
    let fonts = doc.dict_get(&res, "Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let layers = Layers::of(doc);
    let mut known: HashMap<Name, Option<Rc<Lettered>>> = HashMap::new();
    let mut gs = State { ctm: Mat::ID, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, mode: 0 };
    let mut stack = vec![];
    let (mut tm, mut tlm) = (Mat::ID, Mat::ID);
    let mut marked = Marked::default();
    let mut said: Vec<Option<usize>> = vec![];
    let (mut shows, mut letters): (Vec<Show>, Vec<Letter>) = (vec![], vec![]);
    // letters used, by the font they are in
    let mut used: HashMap<Name, HashMap<String, (Vec<u8>, f64)>> = HashMap::new();
    // where one line cannot go on into the next letters
    let mut breaks = BTreeSet::new();
    let step = |x: f64, y: f64| Mat([1.0, 0.0, 0.0, 1.0, x, y]);
    for (at, o) in ops.iter().enumerate() {
        if at % 4096 == 0 {
            cancel.check()?;
        }
        let n = |i: usize| o.num(i);
        let mut items: Vec<Object> = vec![];
        match o.operator.as_slice() {
            b"q" => {
                if stack.len() >= DEEP {
                    return Err(commonty_pdf::Error::Limit("states in one another").into());
                }
                stack.push(gs.clone());
            }
            b"Q" => if let Some(g) = stack.pop() { gs = g },
            b"cm" => gs.ctm = matrix(o).then(gs.ctm),
            // a font set there has no name here
            b"gs" => {
                let state = o.operands.first().and_then(Object::as_name).and_then(|n| doc.dict_get(doc.dict_get(&res, "ExtGState")?.as_dict()?, n.as_str()?));
                if state.and_then(|s| Some(s.as_dict()?.contains_key(&key("Font")))) == Some(true) {
                    gs.font = None;
                }
            }
            b"BT" => (tm, tlm) = (Mat::ID, Mat::ID),
            b"Tf" => {
                gs.font = o.operands.first().and_then(Object::as_name).and_then(|n| {
                    let font = known.entry(n.clone()).or_insert_with(|| {
                        let d = doc.resolve(fonts.get(n)?);
                        Some(Rc::new(lettered(Font::load(doc, d.as_dict()?, cancel))))
                    });
                    Some((n.clone(), font.clone()?))
                });
                gs.size = n(1);
            }
            b"Tc" => gs.tc = n(0),
            b"Tw" => gs.tw = n(0),
            b"Tz" => gs.th = n(0) / 100.0,
            b"TL" => gs.tl = n(0),
            b"Ts" => gs.rise = n(0),
            b"Tr" => gs.mode = n(0) as i64,
            b"Td" | b"TD" => {
                if o.is("TD") {
                    gs.tl = -n(1);
                }
                tlm = step(n(0), n(1)).then(tlm);
                tm = tlm;
            }
            b"Tm" => (tm, tlm) = (matrix(o), matrix(o)),
            b"T*" | b"'" | b"\"" => {
                tlm = step(0.0, -gs.tl).then(tlm);
                tm = tlm;
                if o.is("\"") {
                    (gs.tw, gs.tc) = (n(0), n(1));
                }
                if !o.is("T*") {
                    items.extend(o.operands.last().cloned());
                }
            }
            b"Tj" => items.extend(o.operands.first().cloned()),
            b"TJ" => if let Some(Object::Array(a)) = o.operands.first() { items.clone_from(a) },
            b"BMC" => { marked.begin(false); said.push(None) }
            b"BDC" => {
                marked.begin(layers.hides(doc, layers::named(doc, &res, &o.operands).as_ref()));
                let about = match o.operands.get(1) {
                    Some(Object::Name(n)) => doc.dict_get(&res, "Properties").and_then(|p| doc.dict_get(p.as_dict()?, n.as_str()?)),
                    Some(d) => Some(doc.resolve(d)),
                    None => None,
                };
                let other = about.is_some_and(|d| ["ActualText", "Alt", "E"].iter().any(|k| d.as_dict().is_some_and(|d| d.contains_key(&key(k)))));
                said.push(other.then_some(at));
            }
            b"EMC" => { marked.end(); said.pop(); }
            // what is drawn between does not break a line, but another form's text could stand there
            b"Do" | b"BI" => { breaks.insert(letters.len()); }
            _ => {}
        }
        if items.is_empty() {
            continue;
        }
        let Some((font_name, font)) = gs.font.clone() else { breaks.insert(letters.len()); continue };
        let across = Mat([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]);
        let of = |tm: Mat| across.then(tm).then(gs.ctm);
        let (o0, x0, y0) = (of(tm).apply(0.0, 0.0), of(tm).apply(1.0, 0.0), of(tm).apply(0.0, 1.0));
        let (dx, dy) = (x0.0 - o0.0, x0.1 - o0.1);
        let long = dx.hypot(dy);
        let way = (dx / long, dy / long);
        // its height, which leaning does not change
        let size = (y0.1 - o0.1) * way.0 - (y0.0 - o0.0) * way.1;
        // upright letters on a line, painted for the person to see
        let fine = long.is_finite() && long > 1e-6 && gs.size != 0.0 && gs.th > 0.0
            && ((y0.0 - o0.0) * way.0 + (y0.1 - o0.1) * way.1).abs() < 0.4 * size
            && size >= SMALLEST && (0..=2).contains(&gs.mode) && !marked.hides() && font.font.type3.is_none();
        let along = |p: (f64, f64)| p.0 * way.0 + p.1 * way.1;
        let down = |p: (f64, f64)| p.1 * way.0 - p.0 * way.1;
        if !fine {
            breaks.insert(letters.len());
        }
        let mut show = Show { op: at, font: (font_name.clone(), font.clone()), size: gs.size, tc: gs.tc / gs.size * 1000.0, tw: gs.tw / gs.size * 1000.0, from: along(o0), to: 0.0, unit: long / 1000.0, down: down(o0), rise: gs.rise, lift: (down(y0) - down(o0)) / gs.size, lean: (along(y0) - along(o0)) / gs.size, says: said.iter().flatten().copied().collect() };
        for item in &items {
            let moved = match item {
                Object::String(s) => {
                    let mut i = 0;
                    let mut moved = 0.0;
                    for g in font.font.glyphs(&s.bytes) {
                        let bytes = written(&font.font, &s.bytes[i..], &g);
                        i += bytes.len();
                        if letters.len() >= MOST_READ {
                            return Err(Refused::TooMuch);
                        }
                        let goes = show.goes(g.width, g.space);
                        if fine {
                            let p = of(step(moved, 0.0).then(tm)).apply(0.0, 0.0);
                            if !g.text.is_empty() && g.text != "\u{fffd}" {
                                used.entry(font_name.clone()).or_default().entry(g.text.clone()).or_insert((bytes.clone(), g.width));
                            }
                            letters.push(Letter { text: g.text, bytes, show: Some(shows.len()), from: along(p), to: along(p) + g.width * show.unit, goes, down: down(p), size, way });
                        }
                        moved += goes / 1000.0 * gs.size * gs.th;
                    }
                    moved
                }
                o => -o.as_f64().filter(|v| v.is_finite()).unwrap_or(0.0) / 1000.0 * gs.size * gs.th,
            };
            tm = step(moved, 0.0).then(tm);
        }
        show.to = along(of(tm).apply(0.0, 0.0));
        shows.push(show);
    }
    // each font with the letters it was seen with
    let whole: HashMap<Name, Rc<Lettered>> = used.into_iter().filter_map(|(n, more)| {
        let had = known.get(&n)?.clone()?;
        let mut codes = had.codes.clone();
        for (t, c) in more {
            codes.entry(t).or_insert(c);
        }
        Some((n, Rc::new(Lettered { font: had.font.clone(), codes })))
    }).collect();
    for s in &mut shows {
        if let Some(f) = whole.get(&s.font.0) {
            s.font.1 = f.clone();
        }
    }
    let (letters, lines) = parted(letters, &breaks);
    Ok(Lines { data, ops, shows, letters, lines })
}

// the bytes of the string that are this letter
fn written(font: &Font, rest: &[u8], g: &Glyph) -> Vec<u8> {
    if !font.composite {
        return rest[..1].to_vec();
    }
    // as many as make its code: the reader takes one letter of a string that ends there
    (1..=4.min(rest.len())).find(|n| matches!(&font.glyphs(&rest[..*n])[..], [one] if one.code == g.code && (*n == rest.len() || font.glyphs(&rest[..n + 1]).len() > 1 )))
        .map_or(rest[..2.min(rest.len())].to_vec(), |n| rest[..n].to_vec())
}

// letters into lines, with the spaces that are only left out between words
fn parted(from: Vec<Letter>, breaks: &BTreeSet<usize>) -> (Vec<Letter>, Vec<std::ops::Range<usize>>) {
    let (mut out, mut lines): (Vec<Letter>, Vec<std::ops::Range<usize>>) = (vec![], vec![]);
    let mut began = 0;
    for (i, l) in from.into_iter().enumerate() {
        if let Some(b) = out.last().filter(|_| out.len() > began) {
            let gap = l.from - b.to;
            let size = l.size.max(b.size);
            let turned = (l.way.0 - b.way.0).abs() + (l.way.1 - b.way.1).abs() > 1e-3;
            if breaks.contains(&i) || turned || (l.down - b.down).abs() > 0.3 * size || gap > 2.0 * size || gap < -0.5 * size {
                lines.push(began..out.len());
                began = out.len();
            } else if gap > 0.2 * size && !b.text.ends_with(char::is_whitespace) && !l.text.starts_with(char::is_whitespace) {
                let space = Letter { text: " ".into(), bytes: vec![], show: None, from: b.to, to: l.from, goes: 0.0, down: l.down, size: l.size, way: l.way };
                out.push(space);
            }
        }
        out.push(l);
    }
    lines.push(began..out.len());
    // a line of which some letter reads as nothing known cannot be shown to be changed. A letter alone that is aslant
    // is one of a word along a curve
    lines.retain(|r| {
        let all = &out[r.clone()];
        let alone = all.iter().filter(|l| !l.text.trim().is_empty()).count() == 1;
        !(alone && !straight(all[0].way)) && all.len() <= MOST_LETTERS && all.iter().any(|l| !l.text.trim().is_empty()) && !all.iter().flat_map(|l| l.text.chars()).any(|c| c == '\u{fffd}' || c.is_control() || leftward(c))
    });
    (out, lines)
}

fn text_of(r: &Lines, of: &[std::ops::Range<usize>]) -> String {
    if let [line] = of { r.text(line) } else { said(r, of) }
}

/// The lines and paragraphs of a page's own text that can be changed, in the order the page writes them
pub fn typed(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Vec<Typed>, Refused> {
    let r = read(doc, page, cancel)?;
    Ok(pieces(&r).iter().map(|of| {
        let all = || of.iter().flat_map(|l| &r.letters[l.clone()]);
        // along its way and across it, and where its corners are on the page as shown
        let [from, low, to, high] = all().map(|l| [l.from, l.down + LOW * l.size, l.to, l.down + HIGH * l.size]).reduce(both).unwrap_or_default();
        let way = all().next().map_or((1.0, 0.0), |l| l.way);
        let seen = |a: f64, d: f64| { let p = place(way, a, d); page.to_view(p.0, p.1) };
        let (at, end, foot, last) = (seen(from, high), seen(to, high), seen(from, low), seen(to, low));
        let (bounds, turn) = if straight(way) {
            (crate::marks::to_view(page, about(way, (from, to), (low, high))), 0.0)
        } else {
            let (x, y) = ((at.0 + last.0) / 2.0, (at.1 + last.1) / 2.0);
            let (w, h) = ((end.0 - at.0).hypot(end.1 - at.1) / 2.0, (foot.0 - at.0).hypot(foot.1 - at.1) / 2.0);
            ([x - w, y - h, x + w, y + h], (end.1 - at.1).atan2(end.0 - at.0).to_degrees())
        };
        Typed { bounds, turn, at, text: text_of(&r, of), lines: of.len() }
    }).collect())
}

// the font every program has that looks most like this one
fn like(font: &Font, doc: &Document, cancel: &Cancel) -> (&'static str, Lettered) {
    let n = font.base_font.to_ascii_lowercase();
    let has = |all: &[&str]| all.iter().any(|k| n.contains(k));
    let bold = has(&["bold", "black", "heavy", "semibold", "demi"]);
    let slant = has(&["italic", "oblique", "slanted"]);
    let serif = !has(&["sans"]) && has(&["times", "georgia", "garamond", "palatino", "minion", "cambria", "bookman", "century", "serif", "roman", "cmr", "cmb", "cmti", "lmr", "tinos", "caslon", "baskerville"]);
    let name = match (has(&["courier", "mono", "consol", "cmtt", "typewriter"]), serif, bold, slant) {
        (true, _, false, false) => "Courier",
        (true, _, true, false) => "Courier-Bold",
        (true, _, false, true) => "Courier-Oblique",
        (true, _, true, true) => "Courier-BoldOblique",
        (_, true, false, false) => "Times-Roman",
        (_, true, true, false) => "Times-Bold",
        (_, true, false, true) => "Times-Italic",
        (_, true, true, true) => "Times-BoldItalic",
        (_, _, false, false) => "Helvetica",
        (_, _, true, false) => "Helvetica-Bold",
        (_, _, false, true) => "Helvetica-Oblique",
        (_, _, true, true) => "Helvetica-BoldOblique",
    };
    (name, lettered(Font::load(doc, &standard(name), cancel)))
}

pub(crate) fn standard(base: &str) -> Dict {
    Dict::from([(key("Type"), name("Font")), (key("Subtype"), name("Type1")), (key("BaseFont"), name(base)), (key("Encoding"), name("WinAnsiEncoding"))])
}

// what is written for some words: each letter's bytes, none for a space the font
// does not have, and how far it goes. Or the letter that is missing
pub(crate) fn coded(show: &Show, font: &Lettered, words: &str) -> Result<Vec<(Vec<u8>, f64)>, char> {
    words.chars().map(|c| {
        let c = if c == '\u{a0}' { ' ' } else { c };
        match font.codes.get(c.encode_utf8(&mut [0; 4]) as &str) {
            Some((bytes, width)) => Ok((bytes.clone(), show.goes(*width, bytes[..] == [32]))),
            None if c == ' ' => Ok((vec![], 278.0)),
            None => Err(c),
        }
    }).collect()
}

// new words in the operation of `show`, after so many of its letters are passed
pub(crate) struct Put {
    pub before: usize,
    pub at: f64,
    // across the line it is on
    pub down: f64,
    pub words: Vec<(Vec<u8>, f64)>,
    // the resource the font is under, where it is not the operation's own
    pub font: Option<Name>,
}

// what becomes of a page
#[derive(Default)]
pub(crate) struct Plan {
    // letters taken out, and how far others go along and across
    pub gone: HashSet<usize>,
    pub moved: HashMap<usize, (f64, f64)>,
    pub put: HashMap<usize, Vec<Put>>,
    pub touched: BTreeSet<usize>,
    pub fonts: BTreeMap<&'static str, Name>,
    pub places: Vec<Bounds>,
    // where nothing may be yet
    pub free: Vec<Bounds>,
}

fn plan(page: &Page, r: &Lines, line: std::ops::Range<usize>, new: &str, to: &mut Plan, other: &dyn Fn(&Font) -> (&'static str, Name, Lettered)) -> Result<(), Refused> {
    let old = r.text(&line);
    let all = &r.letters[line.clone()];
    // what is the same at either end stays
    let (mut p, mut kept) = (0, 0);
    while p < all.len() && new[kept..].starts_with(all[p].text.as_str()) {
        kept += all[p].text.len();
        p += 1;
    }
    let (mut q, mut left) = (all.len(), new.len());
    while q > p && new[kept..left].ends_with(all[q - 1].text.as_str()) {
        left -= all[q - 1].text.len();
        q -= 1;
    }
    if old == new {
        return Ok(());
    }
    let style = |p: usize, q: usize| (p..q).chain((0..p).rev()).chain(q..all.len()).find_map(|i| all[i].show).ok_or(Refused::OtherFile);
    let mut by = style(p, q)?;
    let mut font = None;
    let words = match coded(&r.shows[by], &r.shows[by].font.1, &new[kept..left]) {
        Ok(w) => w,
        Err(_) => {
            // whole words in the other font, not a letter in the middle of one
            let within = |i: usize| all.get(i).is_some_and(|l| !l.text.chars().all(char::is_whitespace));
            while p > 0 && within(p - 1) && !new[..kept].ends_with(char::is_whitespace) {
                p -= 1;
                kept -= all[p].text.len();
            }
            while q < all.len() && within(q) && !new[left..].starts_with(char::is_whitespace) {
                left += all[q].text.len();
                q += 1;
            }
            by = style(p, q)?;
            let (base, key, letters) = other(&r.shows[by].font.1.font);
            let w = coded(&r.shows[by], &letters, &new[kept..left]).map_err(Refused::Letter)?;
            font = Some(to.fonts.entry(base).or_insert(key).clone());
            w
        }
    };
    let show = &r.shows[by];
    let end = |l: &Letter| l.show.map_or(l.to, |s| l.from + l.goes * r.shows[s].unit);
    let at = if p < all.len() { all[p].from } else { end(&all[p - 1]) };
    let after = at + words.iter().map(|w| w.1).sum::<f64>() * show.unit;
    let shift = if q < all.len() { after - all[q].from } else { 0.0 };
    // the line as it was and as it becomes, and whether it still is on its page
    let was = all.iter().map(|l| boxed(l, l.from, l.to)).reduce(both).ok_or(Refused::OtherFile)?;
    let last = if q < all.len() { all.iter().map(|l| l.to).fold(f64::MIN, f64::max) + shift } else { after };
    let now = boxed(&all[0], all[0].from.min(at), last.max(all[0].from));
    let [l, b, rr, t] = page.crop_box;
    let off = |x: &Bounds| (l - x[0]).max(b - x[1]).max(x[2] - rr).max(x[3] - t);
    if off(&now) > off(&was).max(0.0) + 1.0 {
        return Err(Refused::OffPage);
    }
    let ends = all.iter().map(|l| l.to).fold(f64::MIN, f64::max);
    if straight(all[0].way) {
        to.places.extend([was, now]);
    } else {
        let tall = all.iter().max_by(|a, b| a.size.total_cmp(&b.size)).unwrap_or(&all[0]);
        to.places.extend(band(tall, all[0].from.min(at), last.max(ends), 0.0));
    }
    for (i, l) in all.iter().enumerate().take(q).skip(p) {
        to.gone.insert(line.start + i);
        to.touched.extend(l.show);
    }
    if shift != 0.0 {
        for (i, l) in all.iter().enumerate().skip(q) {
            to.moved.insert(line.start + i, (shift, 0.0));
            to.touched.extend(l.show);
        }
    }
    if !words.is_empty() {
        to.touched.insert(by);
        to.put.entry(by).or_default().push(Put { before: line.start + p, at, down: r.shows[by].down, words, font });
    }
    Ok(())
}

// one show operation anew: what is left of it at its place, moved along, and what is put there
fn anew(r: &Lines, i: usize, own: &[usize], to: &Plan) -> Vec<u8> {
    let s = &r.shows[i];
    let o = &r.ops[s.op];
    let mut out = match o.operator.as_slice() {
        b"'" => b"T*\n".to_vec(),
        b"\"" => [op(&o.operands[..1], b"Tw"), op(&o.operands[1..2], b"Tc"), b"T*\n".to_vec()].concat(),
        _ => vec![],
    };
    let mut list: Vec<Object> = vec![];
    let mut bytes: Vec<u8> = vec![];
    let mut pen = s.from;
    let string = |b: &mut Vec<u8>, list: &mut Vec<Object>| if !b.is_empty() {
        list.push(Object::String(PdfString { bytes: std::mem::take(b), hex: true }));
    };
    let step = |to: f64, pen: &mut f64, bytes: &mut Vec<u8>, list: &mut Vec<Object>| {
        // a thousandth of the size is a hundredth of a point at most
        let n = ((*pen - to) / s.unit * 100.0).round() / 100.0;
        if n.abs() >= 0.05 {
            string(bytes, list);
            list.push(Object::Real(n));
            *pen -= n * s.unit;
        }
    };
    let flush = |bytes: &mut Vec<u8>, list: &mut Vec<Object>, out: &mut Vec<u8>| {
        string(bytes, list);
        if !list.is_empty() {
            out.extend(op(&[Object::Array(std::mem::take(list))], b"TJ"));
        }
    };
    // on another line than it was, by a rise: nothing after it has to know. A letter that leans goes along with it
    let mut up = 0.0;
    let raise = |to: f64, up: &mut f64, pen: &mut f64, bytes: &mut Vec<u8>, list: &mut Vec<Object>, out: &mut Vec<u8>| {
        let new = (to / s.lift * 1000.0).round() / 1000.0;
        if new != *up {
            flush(bytes, list, out);
            out.extend(op(&[Object::Real(s.rise + new)], b"Ts"));
            *pen += (new - *up) * s.lean;
            *up = new;
        }
    };
    let none = vec![];
    let mut puts = to.put.get(&i).unwrap_or(&none).iter().collect::<Vec<_>>();
    puts.sort_by_key(|p| p.before);
    let mut puts = puts.into_iter().peekable();
    for at in own.iter().map(Some).chain([None]) {
        while let Some(p) = puts.next_if(|p| at.is_none_or(|a| p.before <= *a)) {
            raise(p.down - s.down, &mut up, &mut pen, &mut bytes, &mut list, &mut out);
            step(p.at, &mut pen, &mut bytes, &mut list);
            if let Some(f) = &p.font {
                flush(&mut bytes, &mut list, &mut out);
                out.extend(op(&[Object::Name(f.clone()), Object::Real(s.size)], b"Tf"));
            }
            for (b, goes) in &p.words {
                if b.is_empty() {
                    step(pen + goes * s.unit, &mut pen, &mut bytes, &mut list);
                } else {
                    bytes.extend(b);
                    pen += goes * s.unit;
                }
            }
            if p.font.is_some() {
                flush(&mut bytes, &mut list, &mut out);
                out.extend(op(&[Object::Name(s.font.0.clone()), Object::Real(s.size)], b"Tf"));
            }
        }
        let Some(at) = at.filter(|a| !to.gone.contains(a)) else { continue };
        let l = &r.letters[*at];
        let (along, across) = to.moved.get(at).copied().unwrap_or_default();
        raise(across, &mut up, &mut pen, &mut bytes, &mut list, &mut out);
        step(l.from + along, &mut pen, &mut bytes, &mut list);
        bytes.extend(&l.bytes);
        pen += l.goes * s.unit;
    }
    // what comes after stands where it stood
    raise(0.0, &mut up, &mut pen, &mut bytes, &mut list, &mut out);
    step(s.to, &mut pen, &mut bytes, &mut list);
    flush(&mut bytes, &mut list, &mut out);
    out
}

// what a page says, without its spaces, once these of its lines and paragraphs are changed
fn whole(r: &Lines, all: &[Vec<std::ops::Range<usize>>], new: &BTreeMap<usize, &str>) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (of, text) in all.iter().enumerate().filter_map(|(i, of)| Some((of, new.get(&i)?))) {
        let (Some(a), Some(b)) = (of.first(), of.last()) else { continue };
        out.extend(r.letters[at..a.start].iter().map(|l| l.text.as_str()));
        out.push_str(text);
        at = b.end;
    }
    out.extend(r.letters[at..].iter().map(|l| l.text.as_str()));
    out.retain(|c| !c.is_whitespace());
    out
}

// whether nothing is drawn in these places but one ground
fn blank(doc: &Document, page: &Page, places: &[Bounds], cancel: &Cancel) -> Result<bool, Refused> {
    let (w, h) = page.size();
    let scale = (1400.0 / w.max(h).max(1.0)).min(2.0);
    let b = doc.render_page(page, scale, cancel)?;
    Ok(places.iter().all(|p| {
        let v = crate::marks::to_view(page, *p).map(|v| v * scale);
        let to = |v: f64, most: usize| v.clamp(0.0, most as f64 - 1.0) as usize;
        let ground = b.pixel(to(v[0], b.width), to(v[1], b.height));
        (to(v[1], b.height)..=to(v[3], b.height)).all(|y| (to(v[0], b.width)..=to(v[2], b.width)).all(|x| b.pixel(x, y).iter().zip(ground).all(|(a, b)| a.abs_diff(b) < 8)))
    }))
}

/// `doc` with lines of its own text changed: on a page, a line of `typed`, and
/// what it is to say; nothing takes it out. The words before are not left in the file
pub fn retype(doc: &Document, changes: &[(usize, usize, String)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    if may_delete(doc, cancel)? {
        return Err(Refused::Cannot("it is signed, and changing its words would break the signature"));
    }
    let mut on: BTreeMap<usize, BTreeMap<usize, &str>> = BTreeMap::new();
    for (page, line, text) in changes {
        if text.chars().count() > MOST_TYPED || text.chars().any(char::is_control) || on.entry(*page).or_default().insert(*line, text).is_some() {
            return Err(Refused::TooMuch);
        }
    }
    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    let mut looks = vec![];
    for (n, lines) in on {
        let page = pages.get(n).ok_or(Refused::OtherFile)?;
        let r = read(doc, page, cancel)?;
        let mut res = doc.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
        let mut fonts = doc.dict_get(&res, "Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
        let taken = |base: &str| (0..).map(|i| key(&format!("Cm{}{i}", base.replace('-', "")))).find(|k| !fonts.contains_key(k)).unwrap_or_else(|| key(base));
        let other = |f: &Font| {
            let (base, letters) = like(f, doc, cancel);
            (base, taken(base), letters)
        };
        let mut to = Plan::default();
        let all = pieces(&r);
        let says = whole(&r, &all, &lines);
        for (line, text) in lines {
            match &all.get(line).ok_or(Refused::OtherFile)?[..] {
                [_] if text.chars().count() > MOST_LETTERS => return Err(Refused::TooMuch),
                [line] => plan(page, &r, line.clone(), text, &mut to, &other)?,
                of => rewrap::plan(page, &r, &all, of, text, &mut to, &other)?,
            }
        }
        if !to.free.is_empty() && !blank(doc, page, &to.free, cancel)? {
            return Err(Refused::NoRoom);
        }
        if to.touched.is_empty() {
            continue;
        }
        if !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        // the instructions as they are, but for those
        let mut own: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, l) in r.letters.iter().enumerate() {
            if let Some(s) = l.show {
                own.entry(s).or_default().push(i);
            }
        }
        let mut other: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        for i in &to.touched {
            let s = &r.shows[*i];
            other.insert(s.op, anew(&r, *i, own.get(i).map_or(&[][..], |v| v), &to));
            // what the page says instead of these letters was about the words before
            for at in &s.says {
                let o = &r.ops[*at];
                let tag = o.operands.first().cloned().unwrap_or(name("Span"));
                let mut about = match o.operands.get(1) {
                    Some(Object::Dict(d)) => d.clone(),
                    Some(Object::Name(n)) => doc.dict_get(&res, "Properties").and_then(|p| doc.dict_get(p.as_dict()?, n.as_str()?)?.as_dict().cloned()).unwrap_or_default(),
                    _ => Dict::new(),
                };
                for k in ["ActualText", "Alt", "E"] {
                    about.remove(&key(k));
                }
                // only what may be written here
                about.retain(|_, v| matches!(v, Object::Int(_) | Object::Name(_) | Object::Real(_) | Object::String(_)));
                other.insert(*at, op(&[tag, Object::Dict(about)], b"BDC"));
            }
        }
        let mut data = Vec::with_capacity(r.data.len() + 1024);
        let mut from = 0;
        for (at, b) in other {
            let span = &r.ops[at].at;
            data.extend_from_slice(r.data.get(from..span.start).ok_or(Refused::Damaged("a page's content could not be read whole"))?);
            data.push(b'\n');
            data.extend(b);
            from = span.end;
        }
        data.extend_from_slice(&r.data[from..]);
        let data = deflated(&data)?;
        let dict = Dict::from([(key("Filter"), name("FlateDecode")), (key("Length"), Object::Int(data.len() as i64))]);
        let stream = out.add(Object::Stream(Stream { dict, data: StreamData::Owned(data) }))?;
        let mut d = dict_of(doc, page.id)?;
        d.insert(key("Contents"), stream);
        if !to.fonts.is_empty() {
            for (base, k) in &to.fonts {
                fonts.insert(k.clone(), out.add(Object::Dict(standard(base)))?);
            }
            res.insert(key("Font"), Object::Dict(fonts));
            d.insert(key("Resources"), Object::Dict(res));
        }
        out.changed.insert(page.id.num, Object::Dict(d));
        looks.push((n, to.places, says));
    }
    if looks.is_empty() {
        return Err(Refused::Unchanged);
    }
    let new = finish(doc, &pages, out, true, HashSet::new(), cancel)?;
    let now = new.pages(cancel)?;
    for (n, places, says) in looks {
        if !alike(doc, &pages[n], &new, now.get(n).ok_or(Refused::ReadBack("its pages"))?, &places, cancel)? {
            return Err(Refused::ReadBack("a page looks other than it should"));
        }
        let r = read(&new, now.get(n).ok_or(Refused::ReadBack("its pages"))?, cancel)?;
        if whole(&r, &[], &BTreeMap::new()) != says {
            return Err(Refused::ReadBack("a page says other than it should"));
        }
    }
    Ok(new)
}
