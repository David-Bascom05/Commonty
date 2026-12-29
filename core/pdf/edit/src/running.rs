//! What runs over many pages: their numbers, words at the top or the bottom, and a watermark. Each is drawn after the page's own content, as an
//! artifact (14.8.2.2) that says it is ours, so it can be changed and taken off again, and so that who has a page
//! read aloud does not hear it.
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::lines::{code, width};
use crate::marks::{finish, from_view, key, name, Out};
use crate::retype::{content, standard};
use crate::rewrite::{deflated, may_delete};
use crate::photo::Photo;
use crate::{write, Refused};
use commonty_pdf::content::{operations, Op};
use commonty_pdf::{Cancel, Dict, Document, Object, Page, PdfString, Stream, StreamData};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// The letters of a page's line, or of a watermark, at most
pub const MOST_RUNNING: usize = 200;
const SIZES: std::ops::RangeInclusive<f64> = 4.0..=72.0;
// from the page's edge to the line, in points
const EDGE: f64 = 28.0;
const NUMBERS: &str = "CommontyNumbers";
const WORDS: &str = "CommontyWords";
const WATERMARK: &str = "CommontyWatermark";
// how much of the page a watermark goes across, how tall it is at most and how much of it is seen
const ACROSS: f64 = 0.75;
const TALLEST: f64 = 0.2;
const SEEN: f64 = 0.2;
// how much of the page a picture takes, either way, and what stands for it where words are read
const PICTURE: f64 = 0.6;
const PICTURED: &str = "\u{fffc}";

#[derive(Clone, Debug, PartialEq)]
pub enum Running {
    /// a line at the top or the bottom of each page
    Numbers {
        /// what it says: `{n}` is the page's number, `{n:6}` the same with six digits, `{of}` the last page's
        text: String,
        top: bool,
        /// 0 left, 1 in the middle, 2 right
        side: u8,
        size: f64,
        /// the first page to have one, from 0, and its number
        from: usize,
        first: u32,
    },
    /// the same words at the top or the bottom of each page, placed as numbers are
    Words { text: String, top: bool, side: u8, size: f64, from: usize },
    /// large pale words from corner to corner
    Watermark { text: String },
    /// a pale picture in the middle, as a watermark
    Picture { photo: Arc<Photo> },
}

/// Which of them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    Numbers,
    Words,
    Watermark,
}

impl Runs {
    fn tag(self) -> &'static str {
        match self {
            Runs::Numbers => NUMBERS,
            Runs::Words => WORDS,
            Runs::Watermark => WATERMARK,
        }
    }
}

impl Running {
    fn kind(&self) -> Runs {
        match self {
            Running::Numbers { .. } => Runs::Numbers,
            Running::Words { .. } => Runs::Words,
            Running::Watermark { .. } | Running::Picture { .. } => Runs::Watermark,
        }
    }
}

/// Whether a page of the file has numbers, or a watermark, of ours
pub fn running(doc: &Document, pages: &[Page], which: Runs) -> bool {
    pages.iter().any(|p| named(doc, p, which))
}

// told by the font or the picture of ours the page has: without reading what is on it
fn named(doc: &Document, page: &Page, which: Runs) -> bool {
    ["Font", "XObject"].iter().any(|kind| held(doc, page, kind).contains_key(&key(which.tag())))
}
pub(crate) fn resources(doc: &Document, page: &Page) -> Dict {
    doc.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default()
}
fn held(doc: &Document, page: &Page, kind: &str) -> Dict {
    doc.dict_get(&resources(doc, page), kind).and_then(|f| f.as_dict().cloned()).unwrap_or_default()
}

/// `doc` with `what` on its pages in the place of what they have of that kind (`which`); with none, only without
/// that. Read back. A signed file is refused
pub fn run(doc: &Document, which: Runs, what: Option<&Running>, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    if may_delete(doc, cancel)? {
        return Err(Refused::Cannot("it is signed, and a line on its pages would break the signature"));
    }
    if what.is_some_and(|w| w.kind() != which) {
        return Err(Refused::OtherFile);
    }
    let says = what.map(|w| said(w, pages.len())).transpose()?;
    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    // one font, one opening and one paleness for all pages
    let (mut font, mut open, mut pale, mut picture) = (None, None, None, None);
    let mut went = false;
    let mut want = vec![];
    for (n, page) in pages.iter().enumerate() {
        cancel.check()?;
        let line = says.as_ref().map(|s| s[n].as_str()).filter(|s| !s.is_empty());
        want.push(line.map(str::to_string));
        let had = named(doc, page, which);
        if !had && line.is_none() {
            continue;
        }
        if !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let data = content(doc, page, cancel)?;
        let ops = operations(&data, doc.limits().operators, doc.limits().nesting, cancel)?;
        let old = if had { spans(&ops, which) } else { vec![] };
        went |= !old.is_empty();
        let mut d = dict_of(doc, page.id)?;
        // the page's own parts as they are, unless one of ours has to go
        let mut parts = if old.is_empty() { own(doc, page) } else {
            let (mut kept, mut from) = (Vec::with_capacity(data.len()), 0);
            for s in &old {
                // with the space around it, or that would pile up
                kept.extend_from_slice(data[from..s.start].trim_ascii_end());
                kept.push(b'\n');
                from = s.end + data[s.end..].iter().take_while(|b| b.is_ascii_whitespace()).count();
            }
            kept.extend_from_slice(&data[from..]);
            vec![out.add(packed(&kept)?)?]
        };
        let mut res = resources(doc, page);
        let [mut fonts, mut states, mut pictures] = ["Font", "ExtGState", "XObject"].map(|kind| held(doc, page, kind));
        for all in [&mut fonts, &mut states, &mut pictures] {
            all.remove(&key(which.tag()));
        }
        if let (Some(what), Some(line)) = (what, line) {
            let left = left_open(&ops).ok_or(Refused::CannotOn(n, "its content is not in order"))?;
            let mut end = "\nQ".repeat(left);
            // the page's content alone in a state of its own, so that ours begins as a page does
            if !alone(&ops, &[Runs::Numbers, Runs::Words, Runs::Watermark].map(|r| spans(&ops, r)).concat()) {
                let open = match &open {
                    Some(o) => o,
                    None => &*open.insert(out.add(Object::Stream(plain(b"q\n")))?),
                };
                parts.insert(0, Object::clone(open));
                end.push_str("\nQ");
            }
            let mut data = end.into_bytes();
            data.extend(drawn(what, line, page)?);
            parts.push(out.add(packed(&data)?)?);
            if let Running::Picture { photo } = what {
                let picture = match &picture {
                    Some(p) => p,
                    None => {
                        let (mut p, through) = photo.objects();
                        if let Some(t) = through {
                            p.dict.insert(key("SMask"), out.add(Object::Stream(t))?);
                        }
                        &*picture.insert(out.add(Object::Stream(p))?)
                    }
                };
                pictures.insert(key(which.tag()), Object::clone(picture));
            } else {
                let font = match &font {
                    Some(f) => f,
                    None => &*font.insert(out.add(Object::Dict(standard("Helvetica")))?),
                };
                fonts.insert(key(which.tag()), Object::clone(font));
            }
            if which == Runs::Watermark {
                let pale = match &pale {
                    Some(p) => p,
                    None => &*pale.insert(out.add(Object::Dict(Dict::from([(key("Type"), name("ExtGState")), (key("ca"), Object::Real(SEEN))])))?),
                };
                states.insert(key(which.tag()), Object::clone(pale));
            }
        }
        for (k, v) in [("Font", fonts), ("ExtGState", states), ("XObject", pictures)] {
            if v.is_empty() {
                res.remove(&key(k));
            } else {
                res.insert(key(k), Object::Dict(v));
            }
        }
        d.insert(key("Contents"), Object::Array(parts));
        d.insert(key("Resources"), Object::Dict(res));
        out.changed.insert(page.id.num, Object::Dict(d));
    }
    if out.changed.is_empty() {
        return Err(Refused::Unchanged);
    }
    let new = finish(doc, &pages, out, went, HashSet::new(), cancel)?;
    let now = new.pages(cancel)?;
    if now.len() != want.len() {
        return Err(Refused::ReadBack("its pages"));
    }
    for (page, want) in now.iter().zip(want) {
        if reads(&new, page, which, cancel)? != want {
            return Err(Refused::ReadBack("a page's line is not as it should be"));
        }
    }
    Ok(new)
}

// what each page is to say; nothing on those that have none
fn said(what: &Running, count: usize) -> Result<Vec<String>, Refused> {
    let all: Vec<String> = match what {
        Running::Picture { .. } => return Ok(vec![PICTURED.to_string(); count]),
        Running::Watermark { text } => vec![text.trim().to_string(); count],
        Running::Words { text, side, size, from, .. } => {
            if *side > 2 || !SIZES.contains(size) || *from >= count {
                return Err(Refused::TooMuch);
            }
            (0..count).map(|n| if n < *from { String::new() } else { text.trim().to_string() }).collect()
        }
        Running::Numbers { text, side, size, from, first, .. } => {
            if *side > 2 || !SIZES.contains(size) || *from >= count {
                return Err(Refused::TooMuch);
            }
            let last = u64::from(*first) + (count - from - 1) as u64;
            (0..count).map(|n| if n < *from { String::new() } else { filled(text.trim(), u64::from(*first) + (n - from) as u64, last) }).collect()
        }
    };
    if matches!(what, Running::Numbers { text, .. } | Running::Words { text, .. } | Running::Watermark { text } if text.trim().is_empty()) || all.iter().any(|t| t.chars().count() > MOST_RUNNING) {
        return Err(Refused::TooMuch);
    }
    match all.iter().flat_map(|t| t.chars()).find(|c| code(*c).is_none()) {
        Some(c) => Err(Refused::Letter(c)),
        None => Ok(all),
    }
}

fn filled(text: &str, n: u64, last: u64) -> String {
    text.replace("{n:6}", &format!("{n:06}")).replace("{n}", &n.to_string()).replace("{of}", &last.to_string())
}

// the page's content as it names it
pub(crate) fn own(doc: &Document, page: &Page) -> Vec<Object> {
    let Some(c) = page.dict.get(&key("Contents")) else { return vec![] };
    match &*doc.resolve(c) {
        Object::Array(a) => a.clone(),
        Object::Null => vec![],
        _ => vec![c.clone()],
    }
}

pub(crate) fn plain(data: &[u8]) -> Stream {
    Stream { dict: Dict::from([(key("Length"), Object::Int(data.len() as i64))]), data: StreamData::Owned(data.to_vec()) }
}
pub(crate) fn packed(data: &[u8]) -> Result<Object, Refused> {
    let mut s = plain(&deflated(data)?);
    s.dict.insert(key("Filter"), name("FlateDecode"));
    Ok(Object::Stream(s))
}

// how many states the content leaves open; none where it closes one it did not open
pub(crate) fn left_open(ops: &[Op]) -> Option<usize> {
    ops.iter().try_fold(0usize, |n, o| match o.operator.as_slice() {
        b"q" => Some(n + 1),
        b"Q" => n.checked_sub(1),
        _ => Some(n),
    })
}
// whether all of it but `ours`, which leave the state as it was, is within one state already: put on and taken
// off again, they do not wrap a page once more each time
fn alone(ops: &[Op], ours: &[std::ops::Range<usize>]) -> bool {
    let mut deep = 0usize;
    ops.iter().filter(|o| !ours.iter().any(|s| s.contains(&o.at.start))).enumerate().all(|(i, o)| {
        let within = deep > 0;
        match o.operator.as_slice() {
            b"q" => deep += 1,
            b"Q" => deep = deep.saturating_sub(1),
            _ => {}
        }
        within || i == 0 && deep == 1
    })
}

// where ours are in the content, from its beginning to its end
fn spans(ops: &[Op], which: Runs) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let mut open: Option<(usize, usize)> = None;
    for o in ops {
        let begins = matches!(o.operator.as_slice(), b"BDC" | b"BMC");
        match &mut open {
            Some((_, deep)) if begins => *deep += 1,
            Some((from, deep)) if o.is("EMC") => {
                *deep -= 1;
                if *deep == 0 {
                    out.push(*from..o.at.end);
                    open = None;
                }
            }
            None if o.is("BDC") && ours(o, which) => open = Some((o.at.start, 1)),
            _ => {}
        }
    }
    out
}
pub(crate) fn ours(o: &Op, which: Runs) -> bool {
    o.operands.first().and_then(Object::as_name).is_some_and(|n| n == "Artifact")
        && o.operands.get(1).and_then(Object::as_dict).is_some_and(|d| d.contains_key(&key(which.tag())))
}

// what a page's line of ours says
fn reads(doc: &Document, page: &Page, which: Runs, cancel: &Cancel) -> Result<Option<String>, Refused> {
    if !named(doc, page, which) {
        return Ok(None);
    }
    let ops = operations(&content(doc, page, cancel)?, doc.limits().operators, doc.limits().nesting, cancel)?;
    let all: Vec<String> = spans(&ops, which).iter().flat_map(|s| ops.iter().filter(|o| (o.is("Tj") || o.is("Do")) && s.contains(&o.at.start))).filter_map(|o| match o.operands.first() {
        Some(Object::Name(n)) if *n == *which.tag() => Some(PICTURED.to_string()),
        Some(Object::String(s)) => Some(s.bytes.iter().filter_map(|b| commonty_pdf::encoding::decode(commonty_pdf::encoding::Base::WinAnsi, *b)).collect()),
        _ => None,
    }).collect();
    match &all[..] {
        [one] => Ok(Some(one.clone())),
        _ => Err(Refused::ReadBack("a page's line is not as it should be")),
    }
}

fn drawn(what: &Running, line: &str, page: &Page) -> Result<Vec<u8>, Refused> {
    let (w, h) = page.size();
    let tag = what.kind().tag();
    if let Running::Picture { photo } = what {
        let (wide, high) = photo.size();
        let (wide, high) = (wide.max(1) as f64, high.max(1) as f64);
        let by = (w * PICTURE / wide).min(h * PICTURE / high);
        let (wide, high) = (wide * by, high * by);
        // its square's corner at the bottom left, and where its two sides lead, in the page's own space
        let (x, y) = ((w - wide) / 2.0, (h + high) / 2.0);
        let at = from_view(page, x, y);
        let to = |dx: f64, dy: f64| { let p = from_view(page, x + dx, y + dy); (p.0 - at.0, p.1 - at.1) };
        let (along, up) = (to(wide, 0.0), to(0.0, -high));
        if ![at.0, at.1, along.0, along.1, up.0, up.1].iter().all(|v| v.is_finite()) || by <= 0.0 {
            return Err(Refused::TooMuch);
        }
        let look = photo.look(1.0, 1.0).replace("/Im", &format!("/{tag}"));
        return Ok(format!("\n/Artifact <</Type /Background /Subtype /Watermark /{tag} true>> BDC\nq /{tag} gs {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} cm {look}Q\nEMC\n",
            along.0, along.1, up.0, up.1, at.0, at.1).into_bytes());
    }
    // where the line begins as the page is shown, how large it is, and which way it goes (down is more)
    let (x, y, size, (cos, sin), kind) = match what {
        Running::Numbers { top, side, size, .. } | Running::Words { top, side, size, .. } => {
            let wide = width(line, *size);
            let edge = EDGE.min(w / 4.0);
            let x = match side { 0 => edge, 1 => (w - wide) / 2.0, _ => w - edge - wide };
            (x, if *top { EDGE.min(h / 4.0) + size * 0.72 } else { h - EDGE.min(h / 4.0) }, *size, (1.0, 0.0), if *top { "Header" } else { "Footer" })
        }
        Running::Watermark { .. } | Running::Picture { .. } => {
            let long = w.hypot(h);
            let size = (long * ACROSS / width(line, 1.0).max(0.1)).min(w.min(h) * TALLEST);
            let wide = width(line, size);
            // upwards from the bottom left, its middle on the page's
            let (cos, sin) = (w / long, -h / long);
            let low = size * 0.36;
            (w / 2.0 - cos * wide / 2.0 - sin * low, h / 2.0 - sin * wide / 2.0 + cos * low, size, (cos, sin), "Watermark")
        }
    };
    if ![x, y, size].iter().all(|v| v.is_finite()) || size <= 0.0 {
        return Err(Refused::TooMuch);
    }
    // the same in the page's own space, however it is turned
    let at = from_view(page, x, y);
    let to = |dx: f64, dy: f64| { let p = from_view(page, x + dx, y + dy); (p.0 - at.0, p.1 - at.1) };
    let (along, up) = (to(cos, sin), to(sin, -cos));
    let mut out = format!("\n/Artifact <</Type /{} /Subtype /{kind} /{tag} true>> BDC\nq ", if kind == "Watermark" { "Background" } else { "Pagination" });
    out.push_str(&if kind == "Watermark" { format!("/{tag} gs 0.4 g ") } else { "0 g ".to_string() });
    out.push_str(&format!("BT /{tag} {size:.3} Tf {:.5} {:.5} {:.5} {:.5} {:.3} {:.3} Tm ", along.0, along.1, up.0, up.1, at.0, at.1));
    let mut out = out.into_bytes();
    write::object(&mut out, &Object::String(PdfString { bytes: line.chars().filter_map(code).collect(), hex: false }));
    out.extend_from_slice(b" Tj ET Q\nEMC\n");
    Ok(out)
}
