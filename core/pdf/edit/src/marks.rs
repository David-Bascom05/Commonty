//! What a person puts on a page: marks, each a standard annotation (ISO
//! 32000-1, 12.5) with its own look, so other programs show it as well.
//! Places are those of the page as shown: points from its top left.
use crate::append::{append, check, may_append, Clean, MOST_NUMBER};
use crate::arrange::{dict_of, whole_tree, Placed};
use crate::lines::{code, lines, width, PAD, PITCH, RISE};
use crate::photo::{is_ours, sized, Photo};
use crate::rewrite::{may_delete, rewrite};
use crate::Refused;
use commonty_pdf::layers::Layers;
use commonty_pdf::{text_string, Cancel, Dict, Document, Name, ObjId, Object, Page, PageText, PdfString, Stream, StreamData};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

/// The most marks one save takes and one page is read for, and the most boxes in one
pub const MOST: usize = 10_000;
/// The most letters in one note
pub const MOST_TEXT: usize = 20_000;
/// The most points in one drawing
pub const MOST_POINTS: usize = 50_000;
// what dresses a text box beyond its letters' size and colour
const DRESS: [&str; 12] = ["C", "RC", "DS", "BS", "BE", "Border", "CL", "LE", "IT", "RD", "Q", "Rotate"];
/// How wide and high a note's sign is on the page
pub const SIGN: f64 = 20.0;
// what a reader neither shows nor prints: hidden, and not to be viewed (12.5.3)
const HIDDEN: i64 = 2 | 32;
// what its author let nobody change: read only, locked, and its words locked
const LOCKED: i64 = 64 | 128 | 512;
// the marks among the annotations (table 171), as their kinds are named
const KEPT: [&str; 15] = ["FreeText", "Line", "Square", "Circle", "Polygon", "PolyLine", "Highlight", "Underline", "Squiggly", "StrikeOut", "Stamp", "Caret", "FileAttachment", "Sound", "Redact"];
// where else an annotation says its place, beside `Rect`: lists of places, and lists of such lists
const PLACES: [&str; 4] = ["L", "Vertices", "QuadPoints", "CL"];
const LISTS: [&str; 2] = ["InkList", "Path"];

/// `[left, top, right, bottom]`
pub type Bounds = [f64; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub color: [u8; 3],
    pub shape: Shape,
    /// what the person says with it, or nothing
    pub text: String,
}

/// A mark a page has
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// its place among the page's annotations
    pub at: usize,
    pub mark: Mark,
    /// who made it, as the file says
    pub by: String,
    pub answers: Vec<Answer>,
    /// why it can only be read and answered: `mark` changes nothing else of it
    pub stays: Option<Stays>,
}

/// Why a mark stays as it is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    /// its author locked it (12.5.3)
    Locked,
    /// it and another are one, as a word struck out and the one to put there (12.5.6.2)
    Grouped,
    /// it holds a file or a sound
    File,
    /// it says what another program is to black out
    Redaction,
}

/// What was answered to a mark
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// its place among the page's annotations
    pub at: usize,
    /// who wrote it, as the file says
    pub by: String,
    pub text: String,
}

/// What is to become of a page's marks
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// the mark, or the answer to one, at this place among the page's annotations taken off
    Off(usize),
    On(Mark),
    /// the mark at this place made like this one: what else it holds (who made it, a comment, answers) stays
    To(usize, Mark),
    /// these words answered to the mark at this place
    Answer(usize, String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// text marked over, a box to a line
    Highlight(Vec<Bounds>),
    /// a line under text or, with `through`, through it, a box of the text to a line
    Line { boxes: Vec<Bounds>, through: bool },
    /// a sign on the page that holds words: its left and top
    Note([f64; 2]),
    /// lines drawn by hand, each through its points, and how wide
    Draw { lines: Vec<Vec<[f64; 2]>>, width: f64 },
    /// a line, or a figure between two corners, and how wide its line is
    Figure { figure: Figure, from: [f64; 2], to: [f64; 2], width: f64 },
    /// the mark's words on the page itself: the left and top of their box, how
    /// large the letters are, and how wide the box is
    Text { at: [f64; 2], size: f64, wide: f64 },
    /// the mark's words in a frame: its left and top, and how large the letters of the first line are
    Stamp { at: [f64; 2], size: f64 },
    /// a picture, its left top and its right bottom. One the file has comes without its `photo` (`pictured` shows it),
    /// and keeps it where `Change::To` has none
    Picture { from: [f64; 2], to: [f64; 2], photo: Option<Arc<Photo>> },
    /// one this program would not draw alike: it keeps its look, wherever it goes, and is never made here
    Kept(Kept),
}

/// A mark known by its look alone
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    /// the annotation's kind, as the file names it
    pub kind: &'static str,
    /// its left top and its right bottom
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// the lines it is taken by, where there is nothing between them
    pub lines: Vec<Vec<[f64; 2]>>,
    /// whether it can be made larger with nothing about it untrue
    pub grows: bool,
    /// whether what it says stands on the page, and is no comment
    pub worded: bool,
    /// whether its look is mixed with what is under it
    pub mixed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
    Line,
    /// its head is at the second place
    Arrow,
    Rect,
    Ellipse,
}

/// How long each side of an arrow's head is, for a line this wide, and how far it leans from the line, as (along, aside)
pub fn head(width: f64) -> f64 {
    3.0 * width + 4.0
}
const LEAN: (f64, f64) = (0.88, 0.475);

// how wide a figure's line may be
const WIDTHS: std::ops::RangeInclusive<f64> = 0.1..=100.0;
// the name our stamps go by, among those of other programs, which are left to the page's picture
const STAMP: &str = "CommontyWords";
const PICTURE: &str = "CommontyPicture";
// how small a picture's side may be
const LEAST: f64 = 4.0;
const STAMP_LINES: usize = 3;
const STAMP_LETTERS: usize = 60;
/// Of a stamp, for letters of size 1: the frame's line, and what makes the letters bold
pub const FRAME: f64 = 0.08;
pub const BOLD: f64 = 0.035;
/// Of a line under or through text, for a box of height 1: where its middle is from the top, and how thick it is
pub const UNDER: f64 = 0.95;
pub const THROUGH: f64 = 0.6;
pub const THICK: f64 = 0.06;
// from the frame's edge to the words, how high a capital is, and from one line to the next
const EDGE: f64 = 0.45;
const CAPITAL: f64 = 0.72;
const STEP: f64 = 0.7;

/// A stamp's words, laid out from its left and top
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped {
    pub wide: f64,
    pub tall: f64,
    /// each line, its size, where it begins, where its letters stand, and how wide it is
    pub rows: Vec<(String, f64, f64, f64, f64)>,
}

fn stamp_tall(lines: usize) -> f64 {
    2.0 * EDGE + CAPITAL + lines.saturating_sub(1) as f64 * STEP
}

/// The first line large and those after it half as large, each in the middle
pub fn stamped(text: &str, size: f64) -> Result<Stamped, Refused> {
    let lines: Vec<&str> = text.split('\n').collect();
    if !(1.0..=1000.0).contains(&size) || text.trim().is_empty() || lines.len() > STAMP_LINES || lines.iter().any(|l| l.chars().count() > STAMP_LETTERS) {
        return Err(Refused::TooMuch);
    }
    if let Some(c) = text.chars().find(|c| *c != '\n' && code(*c).is_none()) {
        return Err(Refused::Letter(c));
    }
    let of = |i: usize| if i == 0 { size } else { size / 2.0 };
    let wide = lines.iter().enumerate().map(|(i, l)| width(l, of(i))).fold(0.0, f64::max) + 2.0 * EDGE * size;
    let rows = lines.iter().enumerate().map(|(i, l)| {
        let w = width(l, of(i));
        (l.to_string(), of(i), (wide - w) / 2.0, size * (EDGE + CAPITAL + i as f64 * STEP), w)
    }).collect();
    Ok(Stamped { wide, tall: size * stamp_tall(lines.len()), rows })
}

/// A word of a page, to be marked. Words of one line that follow one another have the same `run`
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub bounds: Bounds,
    pub run: usize,
}

pub(crate) fn key(s: &str) -> Name {
    Name::new(s)
}
pub(crate) fn name(s: &str) -> Object {
    Object::Name(key(s))
}
pub(crate) fn reals(v: &[f64]) -> Object {
    // a hundredth of a point is finer than anyone sees
    Object::Array(v.iter().map(|x| Object::Real((x * 100.0).round() / 100.0)).collect())
}

// `Page::to_view` undone
pub fn from_view(page: &Page, x: f64, y: f64) -> (f64, f64) {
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
pub(crate) fn to_view(page: &Page, b: Bounds) -> Bounds {
    bounds(page.to_view(b[0], b[1]), page.to_view(b[2], b[3]))
}

/// The words in the order the page writes them, which keeps columns apart
pub fn words(text: &PageText, page: &Page) -> Vec<Word> {
    let mut out: Vec<Word> = vec![];
    // the word being read: its box in the page's own space, and its line
    let mut word: Option<(String, Bounds)> = None;
    let mut run = 0;
    // where the letter before ended, on which baseline, how large it was and which way it read
    let mut last: Option<(f64, f64, f64, (f64, f64))> = None;
    for g in &text.glyphs {
        if out.len() >= MOST * 5 {
            break;
        }
        let (from, to, base) = g.level();
        if g.size <= 0.0 || to <= from {
            continue;
        }
        let same_line = last.is_some_and(|(_, y, size, along)| along == g.along && (y - base).abs() <= 0.3 * size.max(g.size));
        let gap = last.map_or(0.0, |(x, ..)| from - x);
        let new_run = !same_line || gap > 2.0 * g.size || gap < -0.5 * g.size;
        let space = g.text.trim().is_empty();
        if new_run || space || gap > 0.25 * g.size {
            out.extend(word.take().map(|(text, b)| Word { text, bounds: to_view(page, b), run }));
        }
        run += usize::from(new_run && last.is_some());
        last = Some((to, base, g.size, g.along));
        if !space {
            let b = g.bounds();
            word = Some(match word {
                None => (g.text.clone(), b),
                Some((text, w)) => (text + &g.text, [w[0].min(b[0]), w[1].min(b[1]), w[2].max(b[2]), w[3].max(b[3])]),
            });
        }
    }
    out.extend(word.map(|(text, b)| Word { text, bounds: to_view(page, b), run }));
    out
}

pub(crate) fn annotations(doc: &Document, page: &Page) -> Vec<Object> {
    doc.dict_get(&page.dict, "Annots").and_then(|a| a.as_array().map(<[Object]>::to_vec)).unwrap_or_default()
}

/// The marks a page has
pub fn marks(doc: &Document, page: &Page) -> Vec<Found> {
    let list: Vec<(Object, Dict)> = annotations(doc, page).into_iter().take(MOST).map(|a| { let d = doc.resolve(&a).as_dict().cloned().unwrap_or_default(); (a, d) }).collect();
    let answers = answers(doc, &list);
    let layers = Layers::of(doc);
    let grouped = grouped(doc, &list);
    list.iter().enumerate().filter(|(at, (_, d))| !answers.contains_key(at) && !layers.hides(doc, d.get(&key("OC")))).filter_map(|(at, (_, d))| {
        let of = answers.iter().filter(|(_, to)| **to == at).map(|(i, _)| Answer { at: *i, by: text(doc, &list[*i].1, "T"), text: text(doc, &list[*i].1, "Contents") });
        let mark = read(doc, page, d)?;
        let flags = doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0);
        let kept = if let Shape::Kept(k) = &mark.shape { Some(k.kind) } else { None };
        let stays = match kept {
            Some("FileAttachment" | "Sound") => Some(Stays::File),
            Some("Redact") => Some(Stays::Redaction),
            _ if flags & LOCKED != 0 => Some(Stays::Locked),
            Some(_) if grouped.contains(&at) => Some(Stays::Grouped),
            _ => None,
        };
        Some(Found { at, mark, by: text(doc, d, "T"), answers: of.collect(), stays })
    }).collect()
}

// those that are one with another: each that says so, and the one it names
fn grouped(doc: &Document, list: &[(Object, Dict)]) -> BTreeSet<usize> {
    let at: BTreeMap<ObjId, usize> = list.iter().enumerate().filter_map(|(i, (o, _))| Some((o.as_ref()?, i))).collect();
    list.iter().enumerate().filter(|(_, (_, d))| doc.dict_get(d, "RT").is_some_and(|r| r.as_name().is_some_and(|r| r == "Group")))
        .filter_map(|(i, (_, d))| Some([i, *at.get(&d.get(&key("IRT"))?.as_ref()?)?])).flatten().collect()
}

// the notes that answer another annotation (12.5.6.2), each with the place of
// the one the talk began with. An answer to nothing here is a note of its own
fn answers(doc: &Document, list: &[(Object, Dict)]) -> BTreeMap<usize, usize> {
    let at: BTreeMap<ObjId, usize> = list.iter().enumerate().filter_map(|(i, (o, _))| Some((o.as_ref()?, i))).collect();
    let to = |i: usize| -> Option<usize> {
        let d = &list[i].1;
        let note = doc.dict_get(d, "Subtype").is_some_and(|s| s.as_name().is_some_and(|s| s == "Text"));
        d.get(&key("IRT")).filter(|_| note).and_then(Object::as_ref).and_then(|r| at.get(&r)).copied()
    };
    (0..list.len()).filter_map(|i| {
        let (mut first, mut steps) = (to(i)?, 0);
        while let Some(up) = to(first) {
            first = up;
            steps += 1;
            // answers in a ring answer nothing
            if steps > 100 {
                return None;
            }
        }
        Some((i, first))
    }).collect()
}

pub(crate) fn text(doc: &Document, d: &Dict, k: &str) -> String {
    match doc.dict_get(d, k).as_deref() {
        Some(Object::String(s)) => text_string(&s.bytes).replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| *c == '\n' || !c.is_control()).take(MOST_TEXT).collect(),
        _ => String::new(),
    }
}

pub(crate) fn numbers(doc: &Document, d: &Dict, k: &str) -> Vec<f64> {
    let list = doc.dict_get(d, k);
    let list = list.as_deref().and_then(Object::as_array).unwrap_or_default();
    list.iter().take(MOST * 8).map_while(|x| doc.resolve(x).as_f64().filter(|x| x.is_finite())).collect()
}

/// The page without the marks the window draws itself, so that one can be
/// changed without the page being drawn again: all but those that keep their
/// look, of which only the ones at `gone` are left out
pub fn unmarked(doc: &Document, page: &Page, gone: &[usize]) -> Page {
    let mut page = page.clone();
    let ours: BTreeSet<usize> = marks(doc, &page).into_iter().filter(|f| !matches!(f.mark.shape, Shape::Kept(_)) || gone.contains(&f.at)).map(|f| f.at).collect();
    if !ours.is_empty() {
        let list = annotations(doc, &page);
        // answers are read with what they answer
        let all: Vec<(Object, Dict)> = list.iter().map(|a| (a.clone(), doc.resolve(a).as_dict().cloned().unwrap_or_default())).collect();
        let ours: BTreeSet<usize> = answers(doc, &all).into_iter().filter(|(_, to)| ours.contains(to)).map(|(i, _)| i).chain(ours.iter().copied()).collect();
        let left = list.into_iter().enumerate().filter(|(i, _)| !ours.contains(i)).map(|(_, a)| a).collect();
        page.dict.insert(key("Annots"), Object::Array(left));
    }
    page
}

// as this program would draw it, or else by its look
fn read(doc: &Document, page: &Page, d: &Dict) -> Option<Mark> {
    drawn(doc, page, d).or_else(|| {
        let k = kept(doc, page, d)?;
        Some(Mark { color: color(doc, d), shape: Shape::Kept(k), text: text(doc, d, "Contents") })
    })
}

// the look an annotation has, if it is one alone
fn look_of(doc: &Document, d: &Dict) -> Option<Dict> {
    match &*doc.dict_get(doc.dict_get(d, "AP")?.as_dict()?, "N")? {
        Object::Stream(s) => Some(s.dict.clone()),
        _ => None,
    }
}

// a look mixed with what is under it, as a marker's ink is, by itself or by a form in it
fn mixes(doc: &Document, look: &Dict, deep: usize) -> bool {
    let Some(all) = doc.dict_get(look, "Resources") else { return false };
    let Some(all) = all.as_dict() else { return false };
    let each = |k: &str| -> Vec<Arc<Object>> { doc.dict_get(all, k).and_then(|d| Some(d.as_dict()?.values().take(100).map(|o| doc.resolve(o)).collect())).unwrap_or_default() };
    let multiply = |o: &Object| o.as_name().is_some_and(|n| n == "Multiply" || n == "Darken");
    each("ExtGState").iter().any(|g| g.as_dict().and_then(|g| doc.dict_get(g, "BM")).is_some_and(|b| multiply(&b) || b.as_array().and_then(|b| b.first()).is_some_and(|b| multiply(&doc.resolve(b)))))
        || deep > 0 && each("XObject").iter().any(|x| if let Object::Stream(s) = &**x { mixes(doc, &s.dict, deep - 1) } else { false })
}

/// Whether an annotation is one that keeps its look
pub(crate) fn is_kept(doc: &Document, page: &Page, d: &Dict) -> bool {
    read(doc, page, d).is_some_and(|m| matches!(m.shape, Shape::Kept(_)))
}

fn kept(doc: &Document, page: &Page, d: &Dict) -> Option<Kept> {
    if doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0) & HIDDEN != 0 {
        return None;
    }
    let kind = doc.dict_get(d, "Subtype")?;
    let kind = KEPT.into_iter().find(|k| kind.as_name().is_some_and(|n| n == *k))?;
    // without a look there is nothing on the page
    let look = look_of(doc, d)?;
    let [a, b, c, e] = numbers(doc, d, "Rect")[..] else { return None };
    let [l, t, r, b] = to_view(page, [a, b, c, e]).map(|v| (v * 100.0).round() / 100.0);
    if r - l < 0.1 || b - t < 0.1 {
        return None;
    }
    let (from, to) = ([l, t], [r, b]);
    let filled = !numbers(doc, d, "IC").is_empty();
    let seen = |k: &str| -> Vec<[f64; 2]> { numbers(doc, d, k).chunks_exact(2).map(|p| page.to_view(p[0], p[1]).into()).collect() };
    let mut line = match kind {
        "Line" => seen("L"),
        "PolyLine" => seen("Vertices"),
        "Polygon" if !filled => seen("Vertices"),
        "Square" | "Circle" if !filled => vec![from, [r, t], to, [l, b], from],
        _ => vec![],
    };
    if kind == "Polygon" {
        line.extend(line.first().copied());
    }
    let ours = doc.dict_get(d, "Name").is_some_and(|n| n.as_name().is_some_and(|n| n == STAMP));
    Some(Kept { kind, from, to, lines: if line.len() > 1 { vec![line] } else { vec![] }, grows: kind == "Stamp", worded: kind == "FreeText" || ours, mixed: mixes(doc, &look, 2) })
}

fn drawn(doc: &Document, page: &Page, d: &Dict) -> Option<Mark> {
    if doc.dict_get(d, "F").and_then(|f| f.as_i64()).unwrap_or(0) & HIDDEN != 0 {
        return None;
    }
    let made = |shape| Some(Mark { color: color(doc, d), shape, text: text(doc, d, "Contents") });
    let rect = || match numbers(doc, d, "Rect")[..] {
        [a, b, c, e] => Some(to_view(page, [a, b, c, e])),
        _ => None,
    };
    let kind = doc.dict_get(d, "Subtype")?;
    if kind.as_name()? == "Text" {
        let r = numbers(doc, d, "Rect");
        let (x, y) = (r.first()?.min(*r.get(2)?), r.get(1)?.max(*r.get(3)?));
        let [l, t, ..] = to_view(page, [x, y, x, y]);
        return made(Shape::Note([l, t]));
    }
    // a page turned since: the picture shows it as it now lies
    let upright = || {
        let look = doc.dict_get(d, "AP").and_then(|ap| doc.dict_get(ap.as_dict()?, "N"));
        let Some(Object::Stream(look)) = look.as_deref() else { return true };
        let m = numbers(doc, &look.dict, "Matrix");
        let turn = UPRIGHT[page.rotate.rem_euclid(360) as usize / 90];
        if m.is_empty() { page.rotate == 0 } else { m == turn }
    };
    if kind.as_name()? == "Stamp" {
        let words = text(doc, d, "Contents");
        if doc.dict_get(d, "Name")?.as_name()? == PICTURE {
            let dressed = DRESS.iter().any(|k| d.contains_key(&key(k))) || d.contains_key(&key("CA"));
            let [l, t, r, b] = rect().filter(|_| upright() && !dressed && is_ours(doc, d))?.map(|v| (v * 100.0).round() / 100.0);
            return Some(Mark { color: [0; 3], shape: Shape::Picture { from: [l, t], to: [r, b], photo: None }, text: words });
        }
        if doc.dict_get(d, "Name")?.as_name()?.as_str()? != STAMP || !upright() || DRESS.iter().any(|k| *k != "C" && d.contains_key(&key(k))) {
            return None;
        }
        let [l, t, _, b] = rect()?;
        let size = (b - t) / stamp_tall(words.split('\n').count());
        stamped(&words, size).ok()?;
        return Some(Mark { color: color(doc, d), shape: Shape::Stamp { at: [l, t], size: (size * 10.0).round() / 10.0 }, text: words });
    }
    if kind.as_name()? == "FreeText" {
        // dressed by another program: the page's picture shows it as it looks
        if d.contains_key(&key("AP")) && DRESS.iter().any(|k| d.contains_key(&key(k))) || !upright() {
            return None;
        }
        let [l, t, r, _] = rect()?;
        let (size, rgb) = dressed(&text(doc, d, "DA"));
        let size = if size > 0.0 { size } else { 12.0 };
        let shape = Shape::Text { at: [l, t], size, wide: r - l };
        return Some(Mark { color: rgb, shape, text: text(doc, d, "Contents") }).filter(|m| !m.text.trim().is_empty());
    }
    if kind.as_name()? == "Ink" {
        let list = doc.dict_get(d, "InkList")?;
        let mut left = MOST_POINTS;
        let lines: Vec<Vec<[f64; 2]>> = list.as_array()?.iter().take(MOST).map(|line| {
            let line = doc.resolve(line);
            let at: Vec<f64> = line.as_array().unwrap_or_default().iter().take(left * 2).map_while(|x| doc.resolve(x).as_f64().filter(|x| x.is_finite())).collect();
            left -= at.len() / 2;
            at.chunks_exact(2).map(|p| page.to_view(p[0], p[1]).into()).collect()
        }).filter(|l: &Vec<_>| !l.is_empty()).collect();
        let style = doc.dict_get(d, "BS").and_then(|s| doc.dict_get(s.as_dict()?, "W")?.as_f64());
        let width = style.or(numbers(doc, d, "Border").get(2).copied()).filter(|w| w.is_finite()).unwrap_or(1.0).clamp(0.0, 100.0);
        return if lines.is_empty() { None } else { made(Shape::Draw { lines, width }) };
    }
    if ["Line", "Square", "Circle"].iter().any(|k| kind.as_name().is_some_and(|n| n == *k)) {
        let (figure, from, to, width) = figured(doc, d, page, kind.as_name()?.as_str()?)?;
        return made(Shape::Figure { figure, from, to, width });
    }
    let line = match kind.as_name()?.as_str()? {
        "Underline" => Some(false),
        "StrikeOut" => Some(true),
        "Highlight" => None,
        _ => return None,
    };
    if line.is_some() {
        // under text that runs down the page is beside it: the picture shows that
        let quads = numbers(doc, d, "QuadPoints");
        let level = |q: &[f64]| {
            let (a, b) = (page.to_view(q[0], q[1]), page.to_view(q[2], q[3]));
            (a.1 - b.1).abs() < (a.0 - b.0).abs() / 10.0
        };
        if quads.len() < 8 || !quads.chunks_exact(8).all(level) {
            return None;
        }
    }
    let mut boxes: Vec<Bounds> = numbers(doc, d, "QuadPoints").chunks_exact(8).map(|q| {
        let (x, y) = ([q[0], q[2], q[4], q[6]], [q[1], q[3], q[5], q[7]]);
        let least = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
        let most = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
        to_view(page, [least(x), least(y), most(x), most(y)])
    }).collect();
    if boxes.is_empty() {
        boxes.push(rect()?);
    }
    made(match line {
        Some(through) => Shape::Line { boxes, through },
        None => Shape::Highlight(boxes),
    })
}

// a line, a rectangle or an ellipse (12.5.6.7, 12.5.6.8), where it is no more
// than that: one filled, dashed, clouded or measured is left to the page's picture
fn figured(doc: &Document, d: &Dict, page: &Page, kind: &str) -> Option<(Figure, [f64; 2], [f64; 2], f64)> {
    let has = |k: &str| doc.dict_get(d, k).is_some_and(|o| !matches!(&*o, Object::Null) && o.as_array().is_none_or(|a| !a.is_empty()));
    let intent = doc.dict_get(d, "IT").is_none_or(|i| i.as_name().is_some_and(|i| i == "LineArrow"));
    let measured = doc.dict_get(d, "LL").and_then(|l| l.as_f64()).is_some_and(|l| l != 0.0) || matches!(doc.dict_get(d, "Cap").as_deref(), Some(Object::Bool(true)));
    if !has("C") || ["IC", "BE", "RD"].iter().any(|k| has(k)) || !intent || measured {
        return None;
    }
    let style = doc.dict_get(d, "BS").and_then(|s| s.as_dict().cloned());
    if style.as_ref().and_then(|s| doc.dict_get(s, "S")).is_some_and(|s| s.as_name().is_none_or(|s| s != "S")) || doc.dict_get(d, "Border").is_some_and(|b| b.as_array().is_some_and(|b| b.len() > 3)) {
        return None;
    }
    let width = style.and_then(|s| doc.dict_get(&s, "W")?.as_f64()).or(numbers(doc, d, "Border").get(2).copied()).unwrap_or(1.0);
    if !WIDTHS.contains(&width) {
        return None;
    }
    // as finely as it is written
    let seen = |x: f64, y: f64| { let (x, y) = page.to_view(x, y); [x, y].map(|v| (v * 100.0).round() / 100.0) };
    if kind == "Line" {
        let [a, b, c, e] = numbers(doc, d, "L")[..] else { return None };
        let ends = doc.dict_get(d, "LE");
        let ends: Vec<Name> = ends.as_deref().and_then(Object::as_array).unwrap_or_default().iter().filter_map(|n| doc.resolve(n).as_name().cloned()).collect();
        let (from, to) = (seen(a, b), seen(c, e));
        return match ends.iter().map(|n| n.as_str().unwrap_or_default()).collect::<Vec<_>>()[..] {
            [] | ["None", "None"] => Some((Figure::Line, from, to, width)),
            ["None", "OpenArrow"] => Some((Figure::Arrow, from, to, width)),
            ["OpenArrow", "None"] => Some((Figure::Arrow, to, from, width)),
            _ => None,
        };
    }
    let [a, b, c, e] = numbers(doc, d, "Rect")[..] else { return None };
    let ([l, b, r, t], half) = (bounds((a, b), (c, e)), width / 2.0);
    if r - l < width - 0.01 || t - b < width - 0.01 {
        return None;
    }
    let [l, t, r, b] = to_view(page, [l + half, b + half, r - half, t - half]).map(|v| (v * 100.0).round() / 100.0);
    Some((if kind == "Square" { Figure::Rect } else { Figure::Ellipse }, [l, t], [r, b], width))
}

// a mark's colour on white paper: grey, RGB or CMYK, made lighter by its opacity
// how large and in what colour a text box writes (12.7.4.3): operators, of
// which the last of each kind counts; 0 for as large as fits
pub(crate) fn dressed(da: &str) -> (f64, [u8; 3]) {
    let (mut size, mut rgb, mut nums) = (0.0, [0.0; 3], vec![]);
    for word in da.split_ascii_whitespace().take(1000) {
        if let Some(n) = word.parse::<f64>().ok().filter(|n| n.is_finite()) {
            nums.push(n);
            continue;
        }
        match (word, &nums[..]) {
            ("Tf", [.., s]) => size = s.clamp(0.0, 1000.0),
            ("g", [.., g]) => rgb = [*g; 3],
            ("rg", [.., r, g, b]) => rgb = [*r, *g, *b],
            ("k", [.., c, m, y, k]) => rgb = [c, m, y].map(|x| (1.0 - x) * (1.0 - k)),
            _ => {}
        }
        nums.clear();
    }
    (size, rgb.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8))
}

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

/// `doc` with its marks changed, each on its page, read back: an update after
/// its own bytes. Words taken off are not left in those: the file is then
/// written anew, unless it is signed or that cannot be done safely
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
    // whether words went, and the objects that held them
    let (mut words_went, mut dead) = (false, HashSet::new());
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    for (page, changes) in touched {
        cancel.check()?;
        let page = pages.get(page).ok_or(Refused::OtherFile)?;
        let mut d = dict_of(doc, page.id)?;
        let there: BTreeMap<usize, Found> = marks(doc, page).into_iter().map(|f| (f.at, f)).collect();
        let (mut gone, mut met) = (BTreeSet::new(), BTreeSet::new());
        for c in &changes {
            let (Change::Off(at) | Change::To(at, _) | Change::Answer(at, _)) = c else { continue };
            let answer = matches!(c, Change::Off(_)) && there.values().any(|f| f.answers.iter().any(|a| a.at == *at));
            // marks and answers alone, and each once; a mark can be answered often
            if !(there.contains_key(at) || answer) || (!matches!(c, Change::Answer(..)) && !met.insert(*at)) {
                return Err(Refused::OtherFile);
            }
            if !matches!(c, Change::Answer(..)) && there.get(at).is_some_and(|f| f.stays.is_some()) {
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
        // answers go with what they answer
        let all: Vec<(Object, Dict)> = list.iter().map(|a| (a.clone(), doc.resolve(a).as_dict().cloned().unwrap_or_default())).collect();
        let talks = answers(doc, &all);
        let gone: BTreeSet<usize> = gone.iter().copied().chain(talks.iter().filter(|(_, to)| gone.contains(to)).map(|(i, _)| *i)).collect();
        if changes.iter().any(|c| matches!(c, Change::Answer(at, _) if gone.contains(at))) {
            return Err(Refused::OtherFile);
        }
        // so does a picture, and what a look may show
        words_went |= gone.iter().any(|g| !text(doc, &all[*g].1, "Contents").is_empty() || there.get(g).is_some_and(|f| matches!(f.mark.shape, Shape::Picture { .. } | Shape::Kept(_))));
        let mut new = vec![];
        for c in &changes {
            let (was, m) = match c {
                Change::Off(_) | Change::Answer(..) => continue,
                Change::On(m) => (None, m),
                Change::To(at, m) => (Some(*at), m),
            };
            if m.text.chars().count() > MOST_TEXT {
                return Err(Refused::TooMuch);
            }
            let was_picture = was.is_some_and(|at| matches!(there[&at].mark.shape, Shape::Picture { .. }));
            let was_kept = was.and_then(|at| if let Shape::Kept(k) = &there[&at].mark.shape { Some((k, there[&at].mark.text != m.text)) } else { None });
            let (made, look) = if let (Shape::Kept(k), Some((old, said))) = (&m.shape, was_kept) {
                // what stands on the page is said by its look
                if old.worded && said {
                    return Err(Refused::OtherFile);
                }
                (moved(doc, &all[was.unwrap_or_default()].1, old, k, page)?, None)
            } else if was_kept.is_some() {
                return Err(Refused::OtherFile);
            } else if let Shape::Picture { from, to, photo } = &m.shape {
                if photo.is_none() && !was_picture {
                    return Err(Refused::OtherFile);
                }
                pictured_on(*from, *to, photo.as_deref(), page, &mut out)?
            } else {
                let (made, look) = written(m, page)?;
                (made, Some(look))
            };
            let mut d = was.and_then(|at| doc.resolve(&list[at]).as_dict().cloned()).unwrap_or_default();
            // its strength was made part of its colour
            if was_kept.is_none() {
                d.remove(&key("CA"));
            }
            if was.map_or("", |at| there[&at].mark.text.as_str()) != m.text {
                words_went |= was.is_some_and(|at| !there[&at].mark.text.is_empty());
                // the words again, with their looks
                for k in ["Contents", "RC"] {
                    d.remove(&key(k));
                }
                if !m.text.is_empty() {
                    d.insert(key("Contents"), said(&m.text));
                }
            }
            // how another program dressed its text box is not how this one does
            if matches!(m.shape, Shape::Text { .. }) {
                for k in DRESS {
                    d.remove(&key(k));
                }
            }
            d.extend(made);
            // a picture moved or made larger keeps the look it has
            if let Some(look) = look {
                d.insert(key("AP"), Object::Dict(Dict::from([(key("N"), out.add(Object::Stream(look))?)])));
            }
            match was.map(|at| (at, list[at].as_ref())) {
                Some((_, Some(r))) if !clean.is(r.num) => return Err(Refused::Damaged("an object to change was not read whole")),
                Some((_, Some(r))) => { out.changed.insert(r.num, Object::Dict(d)); }
                Some((at, None)) => list[at] = out.add(Object::Dict(d))?,
                None => new.push(out.add(Object::Dict(d))?),
            }
        }
        // what answered an answer now gone answers the mark
        for (i, first) in talks.iter().filter(|(i, _)| !gone.contains(i)) {
            let to = all[*i].1.get(&key("IRT")).and_then(Object::as_ref);
            if gone.iter().any(|g| to.is_some() && all[*g].0.as_ref() == to) {
                let (Some(r), Some(first)) = (list[*i].as_ref().filter(|r| clean.is(r.num)), list[*first].as_ref()) else {
                    return Err(Refused::Damaged("an object to change was not read whole"));
                };
                let mut d = all[*i].1.clone();
                d.insert(key("IRT"), Object::Ref(first));
                out.changed.insert(r.num, Object::Dict(d));
            }
        }
        for c in &changes {
            let Change::Answer(at, words) = c else { continue };
            if words.trim().is_empty() || words.chars().count() > MOST_TEXT {
                return Err(Refused::TooMuch);
            }
            // an answer names what it answers by its number
            if list[*at].as_ref().is_none() {
                list[*at] = out.add(Object::Dict(all[*at].1.clone()))?;
            }
            new.push(out.add(Object::Dict(answer(doc, &all[*at].1, list[*at].clone(), words, page)))?);
        }
        // the window some programs open for a mark goes with it
        let popups: Vec<Object> = gone.iter().filter_map(|g| doc.resolve(&list[*g]).as_dict()?.get(&key("Popup")).cloned()).collect();
        dead.extend(gone.iter().map(|g| &list[*g]).chain(&popups).filter_map(Object::as_ref).map(|r| r.num));
        let mut left: Vec<Object> = list.into_iter().enumerate().filter(|(i, o)| !gone.contains(i) && !popups.contains(o)).map(|(_, o)| o).collect();
        left.append(&mut new);
        // the page's own list, even where it was shared with another page
        d.insert(key("Annots"), Object::Array(left));
        out.changed.insert(page.id.num, Object::Dict(d));
    }
    finish(doc, &pages, out, words_went, dead, cancel)
}

// the update made and read back; where words were taken off, the file then
// written anew without them
pub(crate) fn finish(doc: &Document, pages: &[Page], out: Out, words_went: bool, dead: HashSet<u32>, cancel: &Cancel) -> Result<Document, Refused> {
    let new = doc.changed(append(doc, &out.changed)?, cancel)?;
    check(doc, &new, &out.changed)?;
    let (root, there) = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?;
    if !there.iter().map(|p| p.id).eq(pages.iter().map(|p| p.id)) {
        return Err(Refused::ReadBack("its pages"));
    }
    if words_went && may_delete(&new, cancel) == Ok(false) {
        let all: Vec<Placed> = (0..there.len()).map(|page| Placed { page, quarters: 0 }).collect();
        if let Ok(anew) = rewrite(&new, root, &there, &all, dead, cancel) {
            return Ok(anew);
        }
        cancel.check()?;
    }
    Ok(new)
}

// a text string (7.9.2.2): as it is, or in UTF-16
pub(crate) fn said(s: &str) -> Object {
    let s = s.replace('\n', "\r");
    let plain = s.bytes().all(|b| b == b'\r' || (b' '..=b'~').contains(&b));
    let bytes = if plain { s.into_bytes() } else { [0xfeffu16].into_iter().chain(s.encode_utf16()).flat_map(u16::to_be_bytes).collect() };
    Object::String(PdfString { bytes, hex: !plain })
}

/// The objects of the update, new ones numbered after the file's own
pub(crate) struct Out {
    pub(crate) changed: BTreeMap<u32, Object>,
    pub(crate) next: u32,
}

impl Out {
    // a reference to what was added
    pub(crate) fn add(&mut self, o: Object) -> Result<Object, Refused> {
        // one is left for the cross-reference stream
        if self.next >= MOST_NUMBER {
            return Err(Refused::Damaged("its object numbers are too high"));
        }
        self.changed.insert(self.next, o);
        self.next += 1;
        Ok(Object::Ref(ObjId::new(self.next - 1, 0)))
    }
}

// the places of a mark that keeps its look, made those of `new`: a reader fits the look into `Rect` (12.5.5)
fn moved(doc: &Document, d: &Dict, old: &Kept, new: &Kept, page: &Page) -> Result<Dict, Refused> {
    let same = |a: f64, b: f64| (a - b).abs() < 0.02;
    let size = |k: &Kept| [k.to[0] - k.from[0], k.to[1] - k.from[1]];
    let (was, is) = (size(old), size(new));
    let (w, h) = page.size();
    if ![new.from, new.to].iter().flatten().all(|v| v.is_finite()) || is[0] < 0.1 || is[1] < 0.1 || new.to[0] < 0.0 || new.to[1] < 0.0 || new.from[0] > w || new.from[1] > h {
        return Err(Refused::OtherFile);
    }
    let grown = !same(was[0], is[0]) || !same(was[1], is[1]);
    if grown && !old.grows {
        return Err(Refused::OtherFile);
    }
    if !grown && same(old.from[0], new.from[0]) && same(old.from[1], new.from[1]) {
        return Ok(Dict::new());
    }
    let on = |k: &Kept| bounds(from_view(page, k.from[0], k.from[1]), from_view(page, k.to[0], k.to[1]));
    let (from, to) = (on(old), on(new));
    if grown {
        return Ok(Dict::from([(key("Rect"), reals(&to))]));
    }
    // as finely as the file had them
    let by = [to[0] - from[0], to[1] - from[1]];
    let shifted = |list: &[Object]| -> Result<Object, Refused> {
        list.iter().enumerate().map(|(i, x)| match doc.resolve(x).as_f64() {
            Some(x) if x.is_finite() => Ok(Object::Real(((x + by[i % 2]) * 1e4).round() / 1e4)),
            _ => Err(Refused::Damaged("an object to change was not read whole")),
        }).collect::<Result<_, _>>().map(Object::Array)
    };
    let mut out = Dict::new();
    for k in PLACES.iter().chain(&["Rect"]) {
        if let Some(Object::Array(list)) = doc.dict_get(d, k).as_deref() {
            out.insert(key(k), shifted(list)?);
        }
    }
    for k in LISTS {
        if let Some(Object::Array(lists)) = doc.dict_get(d, k).as_deref() {
            let all = lists.iter().map(|l| shifted(doc.resolve(l).as_array().unwrap_or_default())).collect::<Result<_, _>>()?;
            out.insert(key(k), Object::Array(all));
        }
    }
    Ok(out)
}

// the annotation but for its words, and its look: a form (8.10)
fn written(m: &Mark, page: &Page) -> Result<(Dict, Stream), Refused> {
    match &m.shape {
        Shape::Highlight(boxes) => highlight(m.color, boxes, page),
        Shape::Line { boxes, through } => lined(m.color, boxes, *through, page),
        Shape::Note(at) => note(m.color, *at, page),
        Shape::Draw { lines, width } => drawing(m.color, lines, *width, page),
        Shape::Figure { figure, from, to, width } => figure_on(m.color, *figure, *from, *to, *width, page),
        Shape::Text { at, size, wide } => text_box(m, *at, *size, *wide, page),
        Shape::Stamp { at, size } => stamp(m, *at, *size, page),
        // `mark` has the objects it goes into, and the look that is kept
        Shape::Picture { .. } | Shape::Kept(_) => Err(Refused::OtherFile),
    }
}

fn annotation(kind: &str, rect: &Bounds, rgb: [f64; 3], page: &Page) -> Dict {
    Dict::from([
        (key("Type"), name("Annot")),
        (key("Subtype"), name(kind)),
        (key("Rect"), reals(rect)),
        (key("C"), Object::Array(rgb.iter().map(|x| Object::Real((x * 1000.0).round() / 1000.0)).collect())),
        // printed with the page
        (key("F"), Object::Int(4)),
        (key("P"), Object::Ref(page.id)),
    ])
}

pub(crate) fn form(look: String, rect: &Bounds, more: Dict) -> Stream {
    let mut dict = Dict::from([(key("Type"), name("XObject")), (key("Subtype"), name("Form")), (key("BBox"), reals(rect)), (key("Length"), Object::Int(look.len() as i64))]);
    dict.extend(more);
    Stream { dict, data: StreamData::Owned(look.into_bytes()) }
}

fn rgb(color: [u8; 3]) -> [f64; 3] {
    color.map(|c| f64::from(c) / 255.0)
}

// a sheet with three lines. A note never turns with its page (12.5.6.4): the
// corner that is its top left on the page unturned stays where it is
fn note(color: [u8; 3], [x, y]: [f64; 2], page: &Page) -> Result<(Dict, Stream), Refused> {
    let (w, h) = page.size();
    if !x.is_finite() || !y.is_finite() {
        return Err(Refused::TooMuch);
    }
    // whole on the page, as far as it can be
    let (x, y) = (x.min(w - SIGN).max(0.0), y.min(h - SIGN).max(0.0));
    let (left, top) = from_view(page, x, y);
    let rect = [left, top - SIGN, left + SIGN, top];
    let [r, g, b] = rgb(color);
    let look = format!("{r:.3} {g:.3} {b:.3} rg 0.2 0.2 0.2 RG 1 w 1 1 18 18 re B 5 14 m 15 14 l 5 10 m 15 10 l 5 6 m 11 6 l S\n");
    let mut d = annotation("Text", &rect, [r, g, b], page);
    d.insert(key("Name"), name("Note"));
    // printed, and neither turned nor made larger with the page
    d.insert(key("F"), Object::Int(4 + 8 + 16));
    Ok((d, form(look, &[0.0, 0.0, SIGN, SIGN], Dict::new())))
}

// an answer (12.5.6.2): a note that is not on the page itself, which readers show with what it answers
fn answer(doc: &Document, to: &Dict, of: Object, words: &str, page: &Page) -> Dict {
    let rect = numbers(doc, to, "Rect").try_into().unwrap_or([0.0; 4]);
    let mut d = annotation("Text", &rect, [1.0, 0.9, 0.4], page);
    // hidden, as other programs write theirs, so that none draws a sign for it
    d.extend([(key("F"), Object::Int(2 + 4 + 8 + 16)), (key("IRT"), of), (key("RT"), name("R")), (key("Contents"), said(words))]);
    d
}

/// How high a box is around so many lines
pub fn tall(lines: usize, size: f64) -> f64 {
    lines as f64 * size * PITCH + 2.0 * PAD
}

/// Text for a box that begins at `x` on a page `page_wide` wide: its lines, and how wide the box then is
pub fn laid(text: &str, size: f64, x: f64, page_wide: f64) -> Result<(Vec<String>, f64), Refused> {
    if text.chars().count() > MOST_TEXT || !(1.0..=1000.0).contains(&size) || !x.is_finite() {
        return Err(Refused::TooMuch);
    }
    if let Some(c) = text.chars().find(|c| *c != '\n' && code(*c).is_none()) {
        return Err(Refused::Letter(c));
    }
    let lines = lines(text, size, (page_wide - x - 2.0 * PAD).max(size));
    let wide = lines.iter().map(|l| width(l, size)).fold(0.0, f64::max) + 2.0 * PAD;
    Ok((lines, wide))
}

// what stands upright in a box turned by so many quarters
pub(crate) const UPRIGHT: [[f64; 6]; 4] = [[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [0.0, 1.0, -1.0, 0.0, 0.0, 0.0], [-1.0, 0.0, 0.0, -1.0, 0.0, 0.0], [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]];

// the resources of a look whose words are in /Helv (lines.rs)
pub(crate) fn helvetica() -> Object {
    let font = Dict::from([(key("Type"), name("Font")), (key("Subtype"), name("Type1")), (key("BaseFont"), name("Helvetica")), (key("Encoding"), name("WinAnsiEncoding"))]);
    let fonts = Object::Dict(Dict::from([(key("Helv"), Object::Dict(font))]));
    Object::Dict(Dict::from([(key("Font"), fonts)]))
}

fn text_box(m: &Mark, [x, y]: [f64; 2], size: f64, wide: f64, page: &Page) -> Result<(Dict, Stream), Refused> {
    let (w, h) = page.size();
    if !y.is_finite() || !(0.0..=1e6).contains(&wide) || m.text.trim().is_empty() {
        return Err(Refused::TooMuch);
    }
    // checked as if anew; the box is as wide as it was said to be
    laid(&m.text, size, x, w)?;
    let lines = lines(&m.text, size, (wide - 2.0 * PAD).max(size));
    let high = tall(lines.len(), size);
    if x >= w || y >= h || x + wide <= 0.0 || y + high <= 0.0 {
        return Err(Refused::OffPage);
    }
    let rect = bounds(from_view(page, x, y), from_view(page, x + wide, y + high));
    let rgb = rgb(m.color);
    let paint = format!("{:.3} {:.3} {:.3} rg /Helv {size:.2} Tf", rgb[0], rgb[1], rgb[2]);
    let mut look = format!("BT {paint}\n");
    for (i, l) in lines.iter().enumerate() {
        let hex: String = l.chars().filter_map(code).map(|b| format!("{b:02x}")).collect();
        look += &format!("1 0 0 1 {PAD} {:.2} Tm <{hex}> Tj\n", high - PAD - size * (RISE + i as f64 * PITCH));
    }
    look += "ET\n";
    // upright on the page as it is turned
    let turn = UPRIGHT[page.rotate.rem_euclid(360) as usize / 90];
    let more = Dict::from([(key("Resources"), helvetica()), (key("Matrix"), reals(&turn))]);
    let mut d = annotation("FreeText", &rect, rgb, page);
    // that would be the colour behind the text
    d.remove(&key("C"));
    d.insert(key("DA"), Object::String(PdfString { bytes: paint.into_bytes(), hex: false }));
    Ok((d, form(look, &[0.0, 0.0, wide, high], more)))
}

fn stamp(m: &Mark, [x, y]: [f64; 2], size: f64, page: &Page) -> Result<(Dict, Stream), Refused> {
    let (w, h) = page.size();
    let laid = stamped(&m.text, size)?;
    if !x.is_finite() || !y.is_finite() {
        return Err(Refused::TooMuch);
    }
    if x >= w || y >= h || x + laid.wide <= 0.0 || y + laid.tall <= 0.0 {
        return Err(Refused::OffPage);
    }
    let rect = bounds(from_view(page, x, y), from_view(page, x + laid.wide, y + laid.tall));
    let [r, g, b] = rgb(m.color);
    let line = size * FRAME;
    let mut look = format!("{r:.3} {g:.3} {b:.3} RG {r:.3} {g:.3} {b:.3} rg {line:.2} w 1 j {0:.2} {0:.2} {1:.2} {2:.2} re S\nBT 2 Tr\n", line / 2.0, laid.wide - line, laid.tall - line);
    for (text, size, x, y, _) in &laid.rows {
        let hex: String = text.chars().filter_map(code).map(|b| format!("{b:02x}")).collect();
        look += &format!("{:.3} w /Helv {size:.2} Tf 1 0 0 1 {x:.2} {:.2} Tm <{hex}> Tj\n", size * BOLD, laid.tall - y);
    }
    look += "ET\n";
    let more = Dict::from([(key("Resources"), helvetica()), (key("Matrix"), reals(&UPRIGHT[page.rotate.rem_euclid(360) as usize / 90]))]);
    let mut d = annotation("Stamp", &rect, [r, g, b], page);
    d.insert(key("Name"), name(STAMP));
    Ok((d, form(look, &[0.0, 0.0, laid.wide, laid.tall], more)))
}

fn pictured_on([l, t]: [f64; 2], [r, b]: [f64; 2], photo: Option<&Photo>, page: &Page, out: &mut Out) -> Result<(Dict, Option<Stream>), Refused> {
    let (w, h) = page.size();
    if [l, t, r, b].iter().any(|v| !v.is_finite()) || r - l > 1e6 || b - t > 1e6 {
        return Err(Refused::TooMuch);
    }
    if r - l < LEAST || b - t < LEAST || l >= w || t >= h || r <= 0.0 || b <= 0.0 {
        return Err(Refused::OffPage);
    }
    let mut d = annotation("Stamp", &bounds(from_view(page, l, t), from_view(page, r, b)), [0.0; 3], page);
    d.remove(&key("C"));
    d.insert(key("Name"), name(PICTURE));
    let Some(photo) = photo else { return Ok((d, None)) };
    let (mut picture, through) = photo.objects();
    if let Some(through) = through {
        picture.dict.insert(key("SMask"), out.add(Object::Stream(through))?);
    }
    let im = Dict::from([(key("Im"), out.add(Object::Stream(picture))?)]);
    let all = Dict::from([(key("XObject"), Object::Dict(im))]);
    let (box_, wide, high) = sized(r - l, b - t);
    let more = Dict::from([(key("BBox"), box_), (key("Resources"), Object::Dict(all)), (key("Matrix"), reals(&UPRIGHT[page.rotate.rem_euclid(360) as usize / 90]))]);
    Ok((d, Some(form(photo.look(wide, high), &[0.0; 4], more))))
}

fn drawing(color: [u8; 3], lines: &[Vec<[f64; 2]>], width: f64, page: &Page) -> Result<(Dict, Stream), Refused> {
    let (w, h) = page.size();
    if lines.iter().map(Vec::len).sum::<usize>() > MOST_POINTS || !(0.0..=100.0).contains(&width) || lines.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err(Refused::TooMuch);
    }
    // what is off the page is drawn along its edge
    let lines: Vec<Vec<(f64, f64)>> = lines.iter().filter(|l| !l.is_empty()).map(|l| l.iter().map(|[x, y]| from_view(page, x.clamp(0.0, w), y.clamp(0.0, h))).collect()).collect();
    let around = lines.iter().flatten().map(|(x, y)| [x - width, y - width, x + width, y + width]);
    let rect = around.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).ok_or(Refused::OffPage)?;
    let rgb = rgb(color);
    let mut look = format!("{:.3} {:.3} {:.3} RG {width:.2} w 1 J 1 j\n", rgb[0], rgb[1], rgb[2]);
    for l in &lines {
        look += &format!("{:.2} {:.2} m\n", l[0].0, l[0].1);
        // one point is a dot: a line to itself, with round ends
        for (x, y) in if l.len() > 1 { &l[1..] } else { l } {
            look += &format!("{x:.2} {y:.2} l\n");
        }
        look += "S\n";
    }
    let mut d = annotation("Ink", &rect, rgb, page);
    d.insert(key("InkList"), Object::Array(lines.iter().map(|l| reals(&l.iter().flat_map(|(x, y)| [*x, *y]).collect::<Vec<_>>())).collect()));
    d.insert(key("BS"), Object::Dict(Dict::from([(key("W"), Object::Real(width))])));
    Ok((d, form(look, &rect, Dict::new())))
}

fn figure_on(color: [u8; 3], figure: Figure, from: [f64; 2], to: [f64; 2], width: f64, page: &Page) -> Result<(Dict, Stream), Refused> {
    let (w, h) = page.size();
    if !WIDTHS.contains(&width) || from.iter().chain(&to).any(|x| !x.is_finite()) {
        return Err(Refused::TooMuch);
    }
    // an end off the page is on its edge
    let on = |[x, y]: [f64; 2]| from_view(page, x.clamp(0.0, w), y.clamp(0.0, h));
    let (a, b) = (on(from), on(to));
    let long = (b.0 - a.0).hypot(b.1 - a.1);
    if long < 0.1 {
        return Err(Refused::OffPage);
    }
    let rgb = rgb(color);
    let mut look = format!("{:.3} {:.3} {:.3} RG {width:.2} w 1 J 1 j\n", rgb[0], rgb[1], rgb[2]);
    let (mut most, kind) = (bounds(a, b), match figure { Figure::Line | Figure::Arrow => "Line", Figure::Rect => "Square", Figure::Ellipse => "Circle" });
    let [l, low, r, t] = most;
    match figure {
        Figure::Line | Figure::Arrow => {
            look += &format!("{:.2} {:.2} m {:.2} {:.2} l S\n", a.0, a.1, b.0, b.1);
            if figure == Figure::Arrow {
                let by = head(width).min(long) / long;
                let back = ((a.0 - b.0) * by, (a.1 - b.1) * by);
                let [p, q] = [1.0, -1.0].map(|s| (b.0 + back.0 * LEAN.0 - s * back.1 * LEAN.1, b.1 + back.1 * LEAN.0 + s * back.0 * LEAN.1));
                look += &format!("{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S\n", p.0, p.1, b.0, b.1, q.0, q.1);
                for (x, y) in [p, q] {
                    most = [most[0].min(x), most[1].min(y), most[2].max(x), most[3].max(y)];
                }
            }
        }
        // its corners are sharp
        Figure::Rect => look += &format!("0 j {l:.2} {low:.2} {:.2} {:.2} re S\n", r - l, t - low),
        Figure::Ellipse => {
            let (x, y, rx, ry) = ((l + r) / 2.0, (low + t) / 2.0, (r - l) / 2.0, (t - low) / 2.0);
            // a quarter of a circle as one curve
            const K: f64 = 0.552_284_75;
            look += &format!("{r:.2} {y:.2} m\n");
            for [(ax, ay), (bx, by), (cx, cy)] in [[(1.0, K), (K, 1.0), (0.0, 1.0)], [(-K, 1.0), (-1.0, K), (-1.0, 0.0)], [(-1.0, -K), (-K, -1.0), (0.0, -1.0)], [(K, -1.0), (1.0, -K), (1.0, 0.0)]] {
                look += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n", x + ax * rx, y + ay * ry, x + bx * rx, y + by * ry, x + cx * rx, y + cy * ry);
            }
            look += "s\n";
        }
    }
    let half = width / 2.0;
    let rect = [most[0] - half, most[1] - half, most[2] + half, most[3] + half];
    let mut d = annotation(kind, &rect, rgb, page);
    d.insert(key("BS"), Object::Dict(Dict::from([(key("W"), Object::Real(width))])));
    if kind == "Line" {
        d.insert(key("L"), reals(&[a.0, a.1, b.0, b.1]));
        d.insert(key("LE"), Object::Array(vec![name("None"), name(if figure == Figure::Arrow { "OpenArrow" } else { "None" })]));
    }
    Ok((d, form(look, &rect, Dict::new())))
}

// boxes as the page is seen, cut where they are off it
fn on_page(boxes: &[Bounds], page: &Page) -> Result<Vec<Bounds>, Refused> {
    let (w, h) = page.size();
    if boxes.len() > MOST || boxes.iter().flatten().any(|x| !x.is_finite()) {
        return Err(Refused::TooMuch);
    }
    let on = |b: &Bounds| [b[0].clamp(0.0, w), b[1].clamp(0.0, h), b[2].clamp(0.0, w), b[3].clamp(0.0, h)];
    Ok(boxes.iter().map(on).filter(|b| b[2] > b[0] && b[3] > b[1]).collect())
}

fn lined(color: [u8; 3], boxes: &[Bounds], through: bool, page: &Page) -> Result<(Dict, Stream), Refused> {
    let boxes = on_page(boxes, page)?;
    let rgb = rgb(color);
    let mut look = format!("{:.3} {:.3} {:.3} RG\n", rgb[0], rgb[1], rgb[2]);
    let (mut quads, mut rect) = (vec![], None::<Bounds>);
    for [l, t, r, b] in boxes {
        // the corners as the words are read, however the page is turned
        let corners = [(l, t), (r, t), (l, b), (r, b)].map(|(x, y)| from_view(page, x, y));
        quads.extend(corners.iter().flat_map(|(x, y)| [*x, *y]));
        let at = t + (b - t) * if through { THROUGH } else { UNDER };
        let (from, to) = (from_view(page, l, at), from_view(page, r, at));
        look += &format!("{:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n", (b - t) * THICK, from.0, from.1, to.0, to.1);
        let new = bounds(corners[0], corners[3]);
        rect = Some(rect.map_or(new, |a| [a[0].min(new[0]), a[1].min(new[1]), a[2].max(new[2]), a[3].max(new[3])]));
    }
    let rect = rect.ok_or(Refused::OffPage)?;
    let mut d = annotation(if through { "StrikeOut" } else { "Underline" }, &rect, rgb, page);
    d.insert(key("QuadPoints"), reals(&quads));
    Ok((d, form(look, &rect, Dict::new())))
}

fn highlight(color: [u8; 3], boxes: &[Bounds], page: &Page) -> Result<(Dict, Stream), Refused> {
    let boxes: Vec<Bounds> = on_page(boxes, page)?.iter().map(|b| bounds(from_view(page, b[0], b[1]), from_view(page, b[2], b[3]))).collect();
    let rect = boxes.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).ok_or(Refused::OffPage)?;
    // top left, top right, bottom left, bottom right: the order programs write, whatever 12.5.6.10 says
    let quads: Vec<f64> = boxes.iter().flat_map(|[l, b, r, t]| [*l, *t, *r, *t, *l, *b, *r, *b]).collect();
    let rgb = rgb(color);
    let mut look = format!("/M gs {:.3} {:.3} {:.3} rg\n", rgb[0], rgb[1], rgb[2]);
    for [l, b, r, t] in &boxes {
        look += &format!("{l:.2} {b:.2} {:.2} {:.2} re\n", r - l, t - b);
    }
    look += "f\n";
    let mut d = annotation("Highlight", &rect, rgb, page);
    d.insert(key("QuadPoints"), reals(&quads));
    // laid over the text as ink is, so the letters stay black
    let blend = Dict::from([(key("M"), Object::Dict(Dict::from([(key("BM"), name("Multiply"))])))]);
    let blend = Object::Dict(Dict::from([(key("ExtGState"), Object::Dict(blend))]));
    Ok((d, form(look, &rect, Dict::from([(key("Resources"), blend)]))))
}
