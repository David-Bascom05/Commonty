//! Links put on a page, changed and taken off (12.5.6.5). They go to a page of
//! the same file or to an address of the web or of mail, the two the viewer
//! follows (`links.rs`); one that asks for anything else is not touched.
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::marks::{annotations, finish, from_view, key, name, reals, Bounds, Out};
use crate::Refused;
use commonty_pdf::links::{address, LINKS};
use commonty_pdf::{Cancel, Dict, Document, Goal, Link, Object, Page, PdfString};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The least side of a link, in points
pub const LEAST_LINK: f64 = 4.0;

/// One change to a page's links, which are counted as `Document::links` lists them
#[derive(Clone, Debug, PartialEq)]
pub enum Linked {
    /// a new one: where, as the page is shown, and where it goes
    On(Bounds, Goal),
    /// this one moved, or going elsewhere; what is not given stays
    To(usize, Option<Bounds>, Option<Goal>),
    /// this one taken off, and where it went out of the file
    Off(usize),
}

/// `doc` with the links of these pages (from 0) changed, read back
pub fn link(doc: &Document, all: &[(usize, Linked)], cancel: &Cancel) -> Result<Document, Refused> {
    if all.is_empty() {
        return Err(Refused::Unchanged);
    }
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    let places = doc.places(&pages, cancel)?;
    let mut by: BTreeMap<usize, Vec<&Linked>> = BTreeMap::new();
    for (page, what) in all {
        by.entry(*page).or_default().push(what);
    }
    // a link may stand on several pages; it is changed on this one alone
    let mut held: HashMap<u32, usize> = HashMap::new();
    for page in &pages {
        cancel.check()?;
        for r in annotations(doc, page).iter().filter_map(Object::as_ref) {
            *held.entry(r.num).or_default() += 1;
        }
    }
    let (mut clean, mut out) = (Clean::new(doc, cancel), Out { changed: BTreeMap::new(), next: doc.size() });
    let (mut dead, mut went, mut want) = (HashSet::new(), false, vec![]);
    for (n, changes) in by {
        cancel.check()?;
        let page = pages.get(n).ok_or(Refused::OtherFile)?;
        let mut d = dict_of(doc, page.id)?;
        let whole = match d.get(&key("Annots")) {
            None | Some(Object::Array(_) | Object::Null) => true,
            Some(Object::Ref(r)) => clean.is(r.num) && matches!(&*doc.resolve(&Object::Ref(*r)), Object::Array(_)),
            Some(_) => false,
        };
        if !whole || !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut list: Vec<Option<Object>> = annotations(doc, page).into_iter().map(Some).collect();
        let there = doc.links(page, &pages, &places);
        // what the page is to have, as it is read back
        let mut now: Vec<Option<(Bounds, Goal)>> = there.iter().map(|l| Some((l.bounds, l.goal.clone()))).collect();
        let (mut met, mut new) = (HashSet::new(), vec![]);
        for c in changes {
            let (Linked::To(k, ..) | Linked::Off(k)) = c else {
                let Linked::On(place, goal) = c else { continue };
                let place = on_page(page, *place)?;
                let mut l = Dict::from([(key("Type"), name("Annot")), (key("Subtype"), name("Link")), (key("F"), Object::Int(4)), (key("P"), Object::Ref(page.id)),
                    (key("Border"), Object::Array(vec![Object::Int(0); 3])), (key("Rect"), rect(page, place))]);
                go(&mut l, goal, &pages)?;
                new.push(out.add(Object::Dict(l))?);
                now.push(Some((place, goal.clone())));
                continue;
            };
            let l: &Link = there.get(*k).ok_or(Refused::OtherFile)?;
            if !met.insert(*k) {
                return Err(Refused::OtherFile);
            }
            let was = list[l.at].clone().ok_or(Refused::OtherFile)?;
            let own = was.as_ref().filter(|r| held.get(&r.num) == Some(&1));
            let Linked::To(_, place, goal) = c else {
                went |= matches!(l.goal, Goal::Address(_));
                dead.extend(own.map(|r| r.num));
                (list[l.at], now[*k]) = (None, None);
                continue;
            };
            if own.is_some_and(|r| !clean.is(r.num)) {
                return Err(Refused::Damaged("an object to change was not read whole"));
            }
            let mut a = doc.resolve(&was).as_dict().cloned().ok_or(Refused::OtherFile)?;
            let mut is = (l.bounds, l.goal.clone());
            if let Some(place) = place {
                is.0 = on_page(page, *place)?;
                a.insert(key("Rect"), rect(page, is.0));
                // the words it lay on, and its look, were where it was
                for k in ["QuadPoints", "AP", "AS"] {
                    a.remove(&key(k));
                }
            }
            if let Some(goal) = goal {
                went |= matches!(l.goal, Goal::Address(_));
                go(&mut a, goal, &pages)?;
                is.1 = goal.clone();
            }
            match own {
                Some(r) => { out.changed.insert(r.num, Object::Dict(a)); }
                None => list[l.at] = Some(out.add(Object::Dict(a))?),
            }
            now[*k] = Some(is);
        }
        let mut left: Vec<Object> = list.into_iter().flatten().collect();
        left.append(&mut new);
        // more than are read would be links that nobody sees
        if left.len() > LINKS {
            return Err(Refused::TooMuch);
        }
        d.insert(key("Annots"), Object::Array(left));
        out.changed.insert(page.id.num, Object::Dict(d));
        want.push((n, now.into_iter().flatten().collect::<Vec<_>>()));
    }
    let new = finish(doc, &pages, out, went, dead, cancel)?;
    let (_, pages) = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?;
    let places = new.places(&pages, cancel)?;
    for (n, want) in want {
        let got = new.links(&pages[n], &pages, &places);
        if got.len() != want.len() || !got.iter().zip(&want).all(|(g, (place, goal))| near(&g.bounds, place) && same(&g.goal, goal)) {
            return Err(Refused::ReadBack("its links"));
        }
    }
    Ok(new)
}

fn near(a: &Bounds, b: &Bounds) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
}
fn same(a: &Goal, b: &Goal) -> bool {
    match (a, b) {
        (Goal::Page(a, Some(x)), Goal::Page(b, Some(y))) => a == b && (x - y).abs() < 0.05,
        _ => a == b,
    }
}

// a box as the page is shown, cut at its edges
fn on_page(page: &Page, b: Bounds) -> Result<Bounds, Refused> {
    if b.iter().any(|v| !v.is_finite()) {
        return Err(Refused::TooMuch);
    }
    let (w, h) = page.size();
    let b = [b[0].clamp(0.0, w), b[1].clamp(0.0, h), b[2].clamp(0.0, w), b[3].clamp(0.0, h)];
    if b[2] - b[0] < LEAST_LINK || b[3] - b[1] < LEAST_LINK {
        return Err(Refused::OffPage);
    }
    Ok(b)
}

fn rect(page: &Page, b: Bounds) -> Object {
    let (p, q) = (from_view(page, b[0], b[1]), from_view(page, b[2], b[3]));
    reals(&[p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)])
}

// where it goes, in place of where it went
fn go(d: &mut Dict, goal: &Goal, pages: &[Page]) -> Result<(), Refused> {
    for k in ["A", "Dest", "PA"] {
        d.remove(&key(k));
    }
    match goal {
        Goal::Address(to) => {
            // one that would not be followed is not written
            let to = address(to.as_bytes()).filter(|a| a == to).ok_or(Refused::OtherFile)?;
            let uri = Object::String(PdfString { bytes: to.into_bytes(), hex: false });
            d.insert(key("A"), Object::Dict(Dict::from([(key("S"), name("URI")), (key("URI"), uri)])));
        }
        Goal::Page(n, down) => {
            let page = pages.get(*n).ok_or(Refused::OtherFile)?;
            // the zoom stays as it is
            let (x, y) = match down {
                Some(down) if !down.is_finite() => return Err(Refused::TooMuch),
                Some(down) => { let (x, y) = from_view(page, 0.0, down.clamp(0.0, page.size().1)); (Object::Real((x * 100.0).round() / 100.0), Object::Real((y * 100.0).round() / 100.0)) }
                None => (Object::Null, Object::Null),
            };
            d.insert(key("Dest"), Object::Array(vec![Object::Ref(page.id), name("XYZ"), x, y, Object::Null]));
        }
    }
    Ok(())
}
