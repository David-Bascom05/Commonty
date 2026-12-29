//! Pictures the page itself draws: found, moved, made another size and taken out. Those within a drawing that the page
//! uses as one thing (a form XObject) are part of it and are not found.
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::cut::{around, inverse, quad};
use crate::marks::{finish, from_view, key, to_view, Bounds, Out};
use crate::redact::alike;
use crate::retype::content;
use crate::rewrite::may_delete;
use crate::running::{ours, packed, Runs};
use crate::Refused;
use commonty_pdf::content::{operations, Op};
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Dict, Document, Mat, Object, Page};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

/// The least side of a picture, in points
pub const LEAST_PICTURE: f64 = 4.0;
const MOST: usize = 500;

// the part of the page that is drawn on, since its operator `from`: a path, and the matrix it is in
#[derive(Clone)]
struct Clip {
    ops: Range<usize>,
    ctm: Mat,
    // when it is a box that stands upright
    upright: Option<Bounds>,
}

// what `q` keeps
#[derive(Clone, Default)]
struct State {
    ctm: Option<Mat>,
    clips: Vec<Clip>,
    // operators that set how a picture is laid on (`gs`), and whether one of them cannot be said again elsewhere
    laid: Vec<usize>,
    fixed: bool,
}

struct Shown {
    op: usize,
    ctm: Mat,
    // what is seen of it, in the page's own space
    seen: Bounds,
    clips: Vec<Clip>,
    laid: Vec<usize>,
    fixed: bool,
    // each `q` it is within, and what was so there
    within: Vec<(usize, State)>,
}

struct Found {
    data: Vec<u8>,
    ops: Vec<Op>,
    all: Vec<Shown>,
}

fn paints(o: &Op) -> bool {
    matches!(o.operator.as_slice(), b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"sh" | b"Do" | b"BI" | b"Tj" | b"TJ" | b"'" | b"\"")
}
fn both(a: Bounds, b: Bounds) -> Bounds {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}
fn holds(a: &Bounds, b: &Bounds) -> bool {
    b[0] >= a[0] - 0.5 && b[1] >= a[1] - 0.5 && b[2] <= a[2] + 0.5 && b[3] <= a[3] + 0.5
}

// a path that is one box, upright on the page
fn upright(path: &[Op], ctm: Mat) -> Option<Bounds> {
    let m = ctm.0;
    if !((m[1].abs() < 1e-6 && m[2].abs() < 1e-6) || (m[0].abs() < 1e-6 && m[3].abs() < 1e-6)) {
        return None;
    }
    let points: Vec<(f64, f64)> = match path {
        [o] if o.is("re") => vec![(o.num(0), o.num(1)), (o.num(0), o.num(1) + o.num(3)), (o.num(0) + o.num(2), o.num(1) + o.num(3)), (o.num(0) + o.num(2), o.num(1))],
        [first, rest @ ..] if first.is("m") => {
            let lines = match rest.split_last() { Some((o, l)) if o.is("h") => l, _ => rest };
            if !lines.iter().all(|o| o.is("l")) {
                return None;
            }
            let mut p: Vec<_> = std::iter::once(first).chain(lines).map(|o| (o.num(0), o.num(1))).collect();
            if p.len() == 5 && p[0] == p[4] {
                p.pop();
            }
            let straight = p.len() == 4 && (0..4).all(|i| { let (a, b) = (p[i], p[(i + 1) % 4]); a.0 == b.0 || a.1 == b.1 }) && p[0].0 != p[2].0 && p[0].1 != p[2].1;
            if !straight {
                return None;
            }
            p
        }
        _ => return None,
    };
    Some(around(&points.into_iter().map(|(x, y)| ctm.apply(x, y)).collect::<Vec<_>>()))
}

fn find(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Found, Refused> {
    let data = content(doc, page, cancel)?;
    let ops = operations(&data, doc.limits().operators, doc.limits().nesting, cancel)?;
    let res = doc.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
    let of = |kind: &str| doc.dict_get(&res, kind).and_then(|x| x.as_dict().cloned()).unwrap_or_default();
    let (xs, states, properties) = (of("XObject"), of("ExtGState"), of("Properties"));
    let layers = Layers::of(doc);
    let (mut now, mut kept, mut all) = (State { ctm: Some(Mat::ID), ..State::default() }, Vec::<(usize, State)>::new(), Vec::<Shown>::new());
    // each part of the content begun with a mark, and whether it is a layer that is off
    let mut marked: Vec<bool> = vec![];
    let (mut path, mut cuts) = (None::<usize>, false);
    for (i, o) in ops.iter().enumerate() {
        if i % 4096 == 0 {
            cancel.check()?;
        }
        let ctm = now.ctm.unwrap_or(Mat::ID);
        match o.operator.as_slice() {
            b"q" if kept.len() < 256 => kept.push((i, now.clone())),
            b"q" => return Err(Refused::Damaged("its content is too deep")),
            b"Q" => if let Some((_, s)) = kept.pop() { now = s; },
            b"cm" => now.ctm = Some(Mat([0, 1, 2, 3, 4, 5].map(|n| o.num(n))).then(ctm)),
            b"gs" => {
                let d = o.operands.first().and_then(Object::as_name).and_then(|n| states.get(n)).map(|s| doc.resolve(s));
                now.laid.push(i);
                now.fixed |= d.as_deref().and_then(Object::as_dict).and_then(|d| doc.dict_get(d, "SMask")).is_some_and(|m| m.as_dict().is_some());
                if now.laid.len() > 100 {
                    return Err(Refused::Damaged("its content is too deep"));
                }
            }
            b"BMC" => marked.push(false),
            b"BDC" => {
                let off = o.operands.first().and_then(Object::as_name).is_some_and(|n| *n == *"OC") && layers.hides(doc, o.operands.get(1).and_then(Object::as_name).and_then(|n| properties.get(n)));
                // nor a picture of ours that runs over all pages: it is taken off as it was put on
                marked.push(off || ours(o, Runs::Watermark));
            }
            b"EMC" => { marked.pop(); }
            b"m" | b"re" | b"l" | b"c" | b"v" | b"y" | b"h" => { path.get_or_insert(i); }
            b"W" | b"W*" => cuts = true,
            b"n" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" => {
                if let Some(from) = path.take().filter(|_| cuts) {
                    let own: Vec<Op> = ops[from..i].iter().filter(|o| !o.is("W") && !o.is("W*")).cloned().collect();
                    now.clips.push(Clip { ops: from..i, ctm, upright: upright(&own, ctm) });
                    if now.clips.len() > 100 {
                        return Err(Refused::Damaged("its content is too deep"));
                    }
                }
                cuts = false;
            }
            // letters to draw within
            b"Tr" if o.num(0) >= 4.0 => now.fixed = true,
            b"Do" | b"BI" => {
                let held = o.operands.first().and_then(Object::as_name).and_then(|n| xs.get(n)).map(|x| doc.resolve(x));
                let d: Option<&Dict> = if o.is("BI") { o.operands.first().and_then(Object::as_dict) } else {
                    match held.as_deref() { Some(Object::Stream(s)) if s.dict.get(&key("Subtype")).and_then(Object::as_name).is_some_and(|n| *n == *"Image") => Some(&s.dict), _ => None }
                };
                let Some(d) = d else { continue };
                if marked.contains(&true) || layers.hides(doc, d.get(&key("OC"))) || inverse(ctm).is_none() {
                    continue;
                }
                let seen = now.clips.iter().filter_map(|c| c.upright).fold(both(around(&quad(ctm, [0.0, 0.0, 1.0, 1.0])), page.crop_box), both);
                if !seen.iter().all(|v| v.is_finite()) || seen[2] - seen[0] < LEAST_PICTURE || seen[3] - seen[1] < LEAST_PICTURE {
                    continue;
                }
                // one painted through has the colour that is set where it stands
                let stencil = ["ImageMask", "IM"].iter().any(|k| d.get(&key(k)).is_some_and(|v| *doc.resolve(v) == Object::Bool(true)));
                all.push(Shown { op: i, ctm, seen, clips: now.clips.clone(), laid: now.laid.clone(), fixed: now.fixed || stencil, within: kept.clone() });
                if all.len() == MOST {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(Found { data, ops, all })
}

/// The pictures of a page, each by the box of what is seen of it on the page as shown; the last is on top
pub fn pictures(doc: &Document, page: &Page, cancel: &Cancel) -> Result<Vec<Bounds>, Refused> {
    Ok(find(doc, page, cancel)?.all.iter().map(|s| to_view(page, s.seen)).collect())
}

fn cm(m: Mat) -> String {
    let m = m.0;
    format!("{:.8} {:.8} {:.8} {:.8} {:.5} {:.5} cm\n", m[0], m[1], m[2], m[3], m[4], m[5])
}

impl Found {
    fn painted(&self, r: Range<usize>) -> bool {
        self.ops.get(r).is_some_and(|o| o.iter().any(paints))
    }
    // where the state kept by the `q` at `at` is given back
    fn end(&self, at: usize) -> Option<usize> {
        let mut deep = 0usize;
        for (i, o) in self.ops.iter().enumerate().skip(at) {
            if o.is("q") { deep += 1; }
            if o.is("Q") {
                deep = deep.checked_sub(1)?;
                if deep == 0 { return Some(i); }
            }
        }
        None
    }

    // the picture drawn at another place, and before which byte of the content that is written
    fn moved(&self, s: &Shown, to: Bounds) -> Result<(usize, Vec<u8>), Refused> {
        const STUCK: Refused = Refused::Cannot("this picture is one with what is around it");
        let (a, b) = (s.seen, to);
        let (x, y) = ((b[2] - b[0]) / (a[2] - a[0]), (b[3] - b[1]) / (a[3] - a[1]));
        let step = Mat([x, 0.0, 0.0, y, b[0] - a[0] * x, b[1] - a[1] * y]);
        let whole = around(&quad(s.ctm, [0.0, 0.0, 1.0, 1.0]));
        let own = &self.data[self.ops[s.op].at.clone()];
        let draw = |out: &mut Vec<u8>| { out.extend(own); out.extend(b"\nQ\n"); };
        // what cuts it off goes along with it, and what does not has to leave it room where it is going
        let cuts = |c: &Clip| !c.upright.is_some_and(|u| holds(&u, &whole));
        let first = s.clips.iter().position(|c| cuts(c) || !c.upright.is_some_and(|u| holds(&u, &to)));
        let Some(first) = first else {
            let here = s.ctm.then(step).then(inverse(s.ctm).ok_or(STUCK)?);
            let mut out = format!("\nq {}", cm(here)).into_bytes();
            draw(&mut out);
            return Ok((self.ops[s.op].at.start, out));
        };
        if s.fixed {
            return Err(STUCK);
        }
        // out of the part of the content that is cut off: after it, or before it, with nothing drawn between
        let level = s.within.iter().rposition(|(_, was)| was.clips.len() <= first);
        let (at, was) = match level {
            Some(l) => {
                let (from, was) = &s.within[l];
                let end = self.end(*from).ok_or(STUCK)?;
                let at = if !self.painted(s.op + 1..end) { self.ops[end].at.end } else if !self.painted(*from..s.op) { self.ops[*from].at.start } else { return Err(STUCK) };
                (at, was.clone())
            }
            None => return Err(STUCK),
        };
        let base = was.ctm.unwrap_or(Mat::ID);
        let mut out = b"\nq\n".to_vec();
        for i in &s.laid[was.laid.len().min(s.laid.len())..] {
            out.extend(&self.data[self.ops[*i].at.clone()]);
            out.push(b'\n');
        }
        // the page's own space, moved; then what cuts it off, each in the matrix it was written in
        out.extend(cm(step.then(inverse(base).ok_or(STUCK)?)).bytes());
        for c in s.clips[first..].iter().filter(|c| cuts(c)) {
            out.extend(cm(c.ctm).bytes());
            for o in &self.ops[c.ops.clone()] {
                out.extend(&self.data[o.at.clone()]);
                out.push(b' ');
            }
            out.extend(b"n\n");
            out.extend(cm(inverse(c.ctm).ok_or(STUCK)?).bytes());
        }
        out.extend(cm(s.ctm).bytes());
        draw(&mut out);
        Ok((at, out))
    }
}

/// `doc` with pictures of its pages elsewhere: on a page, the one of `pictures`, and the box it is to have; none takes it
/// out, and if nothing else shows it, its data as well
pub fn shift(doc: &Document, changes: &[(usize, usize, Option<Bounds>)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    if may_delete(doc, cancel)? {
        return Err(Refused::Cannot("it is signed"));
    }
    let mut on: BTreeMap<usize, BTreeMap<usize, Option<Bounds>>> = BTreeMap::new();
    for (page, n, to) in changes {
        if on.entry(*page).or_default().insert(*n, *to).is_some() {
            return Err(Refused::OtherFile);
        }
    }
    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    let mut looks = vec![];
    for (n, changes) in on {
        let page = pages.get(n).ok_or(Refused::OtherFile)?;
        let found = find(doc, page, cancel)?;
        let (w, h) = page.size();
        // what is written at a place of the content, and how much of what is there it takes the place of
        let mut edits: Vec<(Range<usize>, Vec<u8>)> = vec![];
        let (mut places, mut want) = (vec![], found.all.iter().map(|s| Some(to_view(page, s.seen))).collect::<Vec<_>>());
        for (i, to) in changes {
            let s = found.all.get(i).ok_or(Refused::OtherFile)?;
            places.push(s.seen);
            let at = found.ops[s.op].at.clone();
            if let Some(to) = to {
                if !to.iter().all(|v| v.is_finite()) || to[2] - to[0] < LEAST_PICTURE || to[3] - to[1] < LEAST_PICTURE || to[0] < -0.5 || to[1] < -0.5 || to[2] > w + 0.5 || to[3] > h + 0.5 {
                    return Err(Refused::OffPage);
                }
                let own = around(&[from_view(page, to[0], to[1]), from_view(page, to[2], to[3])]);
                let (before, words) = found.moved(s, own)?;
                edits.push((before..before, words));
                places.push(own);
            }
            want[i] = to;
            edits.push((at, b"\n".to_vec()));
        }
        if !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        let (mut data, mut from) = (Vec::with_capacity(found.data.len() + 1024), 0);
        for (r, words) in edits {
            data.extend_from_slice(found.data.get(from..r.start).ok_or(Refused::Damaged("a page's content could not be read whole"))?);
            data.extend(words);
            from = r.end;
        }
        data.extend_from_slice(&found.data[from..]);
        let stream = out.add(packed(&data)?)?;
        let mut d = dict_of(doc, page.id)?;
        d.insert(key("Contents"), stream);
        out.changed.insert(page.id.num, Object::Dict(d));
        looks.push((n, places, want.into_iter().flatten().collect::<Vec<_>>()));
    }
    if looks.is_empty() {
        return Err(Refused::Unchanged);
    }
    let new = finish(doc, &pages, out, true, HashSet::new(), cancel)?;
    let now = new.pages(cancel)?;
    for (n, places, want) in looks {
        let page = now.get(n).ok_or(Refused::ReadBack("its pages"))?;
        // each is where it was to go, in whatever order they are drawn now
        let mut there = pictures(&new, page, cancel)?;
        let same = |a: &Bounds, b: &Bounds| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0);
        let all = want.len() == there.len() && want.iter().all(|w| there.iter().position(|t| same(t, w)).is_some_and(|i| { there.swap_remove(i); true }));
        if !all {
            return Err(Refused::ReadBack("a picture is not where it should be"));
        }
        if !alike(doc, &pages[n], &new, page, &places, cancel)? {
            return Err(Refused::ReadBack("a page looks other than it should"));
        }
    }
    Ok(new)
}
