//! The contents list of a file (its outline, 12.3.3) as the person has it: lines renamed, moved, taken out and put in.
//! A line that was there keeps where it goes and how it looks.
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::marks::{finish, from_view, key, name, said, Out};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Goal, Heading, ObjId, Object};
use std::collections::{BTreeMap, HashSet};

/// The most lines a list has, how deep they go, and the letters of one
pub const MOST_LINES: usize = 5_000;
pub const DEEPEST: usize = 16;
pub const MOST_TITLE: usize = 500;
// how a line hangs in the list: all this is written anew
const LINKS: [&str; 6] = ["Parent", "Prev", "Next", "First", "Last", "Count"];

/// A line of the list as it is to be. The first stands at depth 0, and none more than one deeper than the one before
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub depth: usize,
    pub to: To,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    /// this line of `Document::outline`, and where it goes
    There(usize),
    /// a page (from 0), so far down it as it is shown
    Page(usize, f64),
}

fn list(doc: &Document, pages: &[commonty_pdf::Page], cancel: &Cancel) -> Result<Vec<Heading>, Refused> {
    Ok(doc.outline(pages, &doc.places(pages, cancel)?, cancel)?)
}

/// `doc` with `to` as its contents list, read back. What a line said that is no longer in it leaves the file
/// with it, unless the file is signed
pub fn contents(doc: &Document, to: &[Entry], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    let had = list(doc, &pages, cancel)?;
    // one that is longer or deeper was not read whole, and would lose the rest
    if had.len() > MOST_LINES || had.iter().any(|h| h.depth >= DEEPEST) {
        return Err(Refused::Cannot("its contents list is too long to be changed"));
    }
    let to: Vec<Entry> = to.iter().map(|e| Entry { title: e.title.split_whitespace().collect::<Vec<_>>().join(" "), ..e.clone() }).collect();
    let mut used = HashSet::new();
    let mut deep = 0;
    for e in &to {
        let there = match e.to {
            To::There(n) => n < had.len() && used.insert(n),
            To::Page(n, down) => n < pages.len() && down.is_finite() && !e.title.is_empty(),
        };
        if !there {
            return Err(Refused::OtherFile);
        }
        if to.len() > MOST_LINES || e.depth > deep || e.depth >= DEEPEST || e.title.chars().count() > MOST_TITLE || e.title.chars().any(char::is_control) {
            return Err(Refused::TooMuch);
        }
        deep = e.depth + 1;
    }
    let same = |e: &Entry, n: usize| e.title == had[n].title;
    if to.len() == had.len() && to.iter().enumerate().all(|(i, e)| e.to == To::There(i) && same(e, i) && e.depth == had[i].depth) {
        return Err(Refused::Unchanged);
    }
    let words_went = used.len() < had.len() || to.iter().any(|e| matches!(e.to, To::There(n) if !same(e, n)));

    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    let root = doc.root().ok_or(Refused::Damaged("no catalog"))?;
    let mut catalog = dict_of(doc, root)?;
    // what is under the old list's name, and whether it is an object of its own
    let held = catalog.get(&key("Outlines")).and_then(Object::as_ref);
    let mut top = match catalog.get(&key("Outlines")).map(|o| doc.resolve(o)).as_deref() {
        Some(Object::Dict(d)) => d.clone(),
        _ => Dict::from([(key("Type"), name("Outlines"))]),
    };
    let mut change = |out: &mut Out, id: ObjId, d: Dict| {
        if !clean.is(id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        out.changed.insert(id.num, Object::Dict(d));
        Ok(())
    };
    if to.is_empty() {
        catalog.remove(&key("Outlines"));
        change(&mut out, root, catalog)?;
    } else {
        let at = match held {
            Some(id) => id,
            None => {
                let Object::Ref(id) = out.add(Object::Null)? else { return Err(Refused::ReadBack("its contents list")) };
                catalog.insert(key("Outlines"), Object::Ref(id));
                change(&mut out, root, catalog)?;
                id
            }
        };
        // each line's object: its own, or a new one
        let mut lines: Vec<(ObjId, Dict, bool)> = vec![];
        for e in &to {
            lines.push(match e.to {
                To::There(n) => {
                    let mut d = dict_of(doc, had[n].at)?;
                    let open = doc.dict_get(&d, "Count").and_then(|c| c.as_i64()).is_none_or(|c| c >= 0);
                    if !same(e, n) {
                        d.insert(key("Title"), said(&e.title));
                    }
                    (had[n].at, d, open)
                }
                To::Page(n, down) => {
                    let page = &pages[n];
                    let (x, y) = from_view(page, 0.0, down.clamp(0.0, page.size().1));
                    let goes = vec![Object::Ref(page.id), name("XYZ"), Object::Real((x * 100.0).round() / 100.0), Object::Real((y * 100.0).round() / 100.0), Object::Null];
                    let Object::Ref(id) = out.add(Object::Null)? else { return Err(Refused::ReadBack("its contents list")) };
                    (id, Dict::from([(key("Title"), said(&e.title)), (key("Dest"), Object::Array(goes))]), true)
                }
            });
        }
        // under which line each hangs, and what hangs under each: the last is the list itself
        let mut kids: Vec<Vec<usize>> = vec![vec![]; to.len() + 1];
        let mut parents = vec![];
        let mut above: Vec<usize> = vec![];
        for (i, e) in to.iter().enumerate() {
            above.truncate(e.depth);
            let p = above.last().copied().unwrap_or(to.len());
            parents.push(p);
            kids[p].push(i);
            above.push(i);
        }
        let id = |i: usize| Object::Ref(if i == to.len() { at } else { lines[i].0 });
        // how many lines are seen under each when it is open, those below first
        let mut seen = vec![0i64; to.len() + 1];
        for i in (0..to.len()).rev() {
            seen[parents[i]] += 1 + if lines[i].2 { seen[i] } else { 0 };
        }
        let hang = |d: &mut Dict, i: usize, open: bool| {
            for k in LINKS {
                d.remove(&key(k));
            }
            if let (Some(a), Some(z)) = (kids[i].first(), kids[i].last()) {
                d.extend([(key("First"), id(*a)), (key("Last"), id(*z)), (key("Count"), Object::Int(if open { seen[i] } else { -seen[i] }))]);
            }
        };
        hang(&mut top, to.len(), true);
        let mut made = vec![];
        for (i, (at, d, open)) in lines.iter().enumerate() {
            let mut d = d.clone();
            hang(&mut d, i, *open);
            d.insert(key("Parent"), id(parents[i]));
            let of = &kids[parents[i]];
            let place = of.binary_search(&i).map_err(|_| Refused::ReadBack("its contents list"))?;
            if let Some(p) = place.checked_sub(1) {
                d.insert(key("Prev"), id(of[p]));
            }
            if let Some(n) = of.get(place + 1) {
                d.insert(key("Next"), id(*n));
            }
            made.push((*at, d));
        }
        made.push((at, top));
        for (id, d) in made {
            if id.num >= doc.size() {
                out.changed.insert(id.num, Object::Dict(d));
            } else {
                change(&mut out, id, d)?;
            }
        }
    }
    let new = finish(doc, &pages, out, words_went, HashSet::new(), cancel)?;
    let now = new.pages(cancel)?;
    let got = list(&new, &now, cancel)?;
    let right = got.len() == to.len() && got.iter().zip(&to).all(|(g, e)| {
        g.title == e.title && g.depth == e.depth && match e.to {
            To::There(n) => match (&g.goal, &had[n].goal) {
                (Some(Goal::Page(a, x)), Some(Goal::Page(b, y))) => a == b && x.unwrap_or(0.0).total_cmp(&y.unwrap_or(0.0)).is_eq(),
                (a, b) => a == b,
            },
            To::Page(n, _) => matches!(g.goal, Some(Goal::Page(m, _)) if m == n),
        }
    });
    if right { Ok(new) } else { Err(Refused::ReadBack("its contents list")) }
}
