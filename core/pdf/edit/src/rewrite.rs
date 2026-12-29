//! The file written anew, with what its remaining pages use and no more: what
//! an update cannot do, as the bytes before it stay. Objects are copied as
//! they are and numbered from 1; streams keep their bytes.
use crate::append::{alike, may_append, Clean, MOST_NUMBER, OF_ITS_SECTION};
use crate::arrange::{turned, whole_tree, Placed};
use crate::{write, Refused};
use commonty_pdf::crypt::{md5, Sealer};
use commonty_pdf::lexer::{is_delim, is_space};
use commonty_pdf::{Cancel, Dict, Document, Name, ObjId, Object, Page, PdfString, RevisionKind, Stream, StreamData};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;

// bookmarks, tags and form fields inside one another
const DEEP: usize = 200;
const TOO_DEEP: Refused = Refused::Damaged("its bookmarks, tags or fields are nested too deep");
// what a page's content asks for by name (7.8.3). Not ColorSpace: some of its names are used unasked
const BY_NAME: [&str; 6] = ["XObject", "Font", "Pattern", "Shading", "ExtGState", "Properties"];
// objects in one object stream
const TOGETHER: usize = 200;

fn key(s: &str) -> Name {
    Name::new(s)
}

/// Where a resource dictionary is written: the object that holds it, and the keys to it from there
type Place = (u32, Vec<&'static str>);

/// The objects of the new file: number `i + 1` is `objects[i]`
pub struct Plan {
    // each with the number it had
    pub objects: Vec<(u32, Object)>,
    pub trailer: Dict,
    pub pages: Vec<u32>,
    /// small objects packed together, whatever the old file does
    pub tight: bool,
}

pub struct Rewrite<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    // objects that are to be other than the file has them
    pub over: HashMap<u32, Object>,
    // the pages taken out, and what goes with them
    pages: HashSet<u32>,
    dead: HashSet<u32>,
    names: HashMap<Vec<u8>, Object>,
    seen: HashSet<u32>,
    /// what could not be read whole is taken as it was read, and not refused
    pub damaged: bool,
}

/// Whether a page can be taken out of this file, and whether the file is
/// signed: a file written anew no longer matches its signatures
pub fn may_delete(doc: &Document, cancel: &Cancel) -> Result<bool, Refused> {
    may_append(doc)?;
    let (root, pages) = whole_tree(doc, cancel)?;
    let all: Vec<Placed> = (0..pages.len()).map(|page| Placed { page, quarters: 0 }).collect();
    let plan = plan(doc, root, &pages, &all, HashSet::new(), cancel)?;
    // it can stand in the field itself; how deep is bounded by the parser
    fn signed(o: &Object) -> bool {
        match o {
            Object::Array(a) => a.iter().any(signed),
            o => o.as_dict().is_some_and(|d| d.contains_key(&key("ByteRange")) || d.values().any(signed)),
        }
    }
    Ok(plan.objects.iter().any(|(_, o)| signed(o)))
}

/// `doc` with `to` alone of its pages and without the objects in `dead`, read back and compared
pub fn rewrite(doc: &Document, root: ObjId, pages: &[Page], to: &[Placed], dead: HashSet<u32>, cancel: &Cancel) -> Result<Document, Refused> {
    let plan = plan(doc, root, pages, to, dead, cancel)?;
    let new = doc.changed(file(doc, &plan, Lock::Same, cancel)?, cancel)?;
    let wrong = Refused::ReadBack("an object is not as it should be");
    may_append(&new).map_err(|_| Refused::ReadBack("its cross-reference data"))?;
    for (i, (was, o)) in plan.objects.iter().enumerate() {
        let got = new.get(ObjId::new(i as u32 + 1, 0)).map_err(|_| wrong.clone())?;
        let same = match (&*got, o) {
            (Object::Stream(a), Object::Stream(b)) => alike(&new, &a.dict, &b.dict) && new.stream_opened(&got) == doc.stream_opened(&*doc.get(id(*was))?),
            (a, b) => a == b,
        };
        if !same {
            return Err(wrong);
        }
    }
    let got = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?.1;
    let same = got.len() == to.len()
        && got.iter().zip(to).zip(&plan.pages).all(|((g, p), num)| {
            let was = &pages[p.page];
            g.id.num == *num && g.rotate == turned(was, p.quarters) && g.media_box == was.media_box && g.crop_box == was.crop_box
        });
    if same { Ok(new) } else { Err(Refused::ReadBack("its pages")) }
}

// the generation is nothing to `Document::get`
fn id(num: u32) -> ObjId {
    ObjId::new(num, 0)
}

pub fn plan(doc: &Document, root: ObjId, pages: &[Page], to: &[Placed], mut dead: HashSet<u32>, cancel: &Cancel) -> Result<Plan, Refused> {
    let kept: HashSet<usize> = to.iter().map(|p| p.page).collect();
    let gone: HashSet<u32> = pages.iter().enumerate().filter(|(i, _)| !kept.contains(i)).map(|(_, p)| p.id.num).collect();
    dead.extend(&gone);
    let mut r = Rewrite { dead, pages: gone, ..Rewrite::new(doc, cancel) };
    // each page has with it what its node gave it, and hangs in the root
    for p in to {
        let page = &pages[p.page];
        let mut d = page.dict.clone();
        d.insert(key("Parent"), Object::Ref(root));
        if p.quarters != 0 {
            d.insert(key("Rotate"), Object::Int(turned(page, p.quarters).into()));
        }
        r.over.insert(page.id.num, Object::Dict(d));
    }
    let mut d = r.get(root.num).as_dict().cloned().unwrap_or_default();
    for k in ["Resources", "MediaBox", "CropBox", "Rotate"] {
        d.remove(&key(k));
    }
    d.insert(key("Kids"), Object::Array(to.iter().map(|p| Object::Ref(pages[p.page].id)).collect()));
    d.insert(key("Count"), Object::Int(to.len() as i64));
    r.over.insert(root.num, Object::Dict(d));

    if !r.dead.is_empty() {
        r.annotations(pages);
        r.fields()?;
        r.tags()?;
        r.bookmarks()?;
        r.destinations();
    }
    r.resources(to.iter().map(|p| pages[p.page].id.num))?;
    r.nothing_drawn_is_gone(to.iter().map(|p| pages[p.page].id.num))?;
    r.collect(to.iter().map(|p| pages[p.page].id.num).collect())
}

impl<'a> Rewrite<'a> {
    /// Nothing taken out, nothing changed yet
    pub fn new(doc: &'a Document, cancel: &'a Cancel) -> Rewrite<'a> {
        Rewrite { doc, cancel, over: HashMap::new(), dead: HashSet::new(), pages: HashSet::new(), names: HashMap::new(), seen: HashSet::new(), damaged: false }
    }

    pub fn get(&self, num: u32) -> Arc<Object> {
        match self.over.get(&num) {
            Some(o) => Arc::new(o.clone()),
            None => self.doc.get(id(num)).unwrap_or_else(|_| Arc::new(Object::Null)),
        }
    }

    // an object, or what a reference leads to, with the number of the object it is
    pub fn follow(&self, o: &Object) -> (Option<u32>, Arc<Object>) {
        let (mut num, mut cur) = (None, Arc::new(o.clone()));
        for _ in 0..32 {
            let Object::Ref(r) = &*cur else { return (num, cur) };
            num = Some(r.num);
            cur = self.get(r.num);
        }
        (None, Arc::new(Object::Null))
    }

    pub fn value(&self, d: &Dict, k: &str) -> Option<Arc<Object>> {
        d.get(&key(k)).map(|o| self.follow(o).1).filter(|o| **o != Object::Null)
    }

    pub fn catalog(&self) -> (u32, Dict) {
        let num = self.doc.root().map_or(0, |r| r.num);
        (num, self.get(num).as_dict().cloned().unwrap_or_default())
    }

    // a dictionary the catalog has under `k`, and one put in its place
    pub fn part(&self, k: &str) -> Option<Dict> {
        match &*self.value(&self.catalog().1, k)? { Object::Dict(d) => Some(d.clone()), _ => None }
    }
    pub fn put_part(&mut self, k: &str, d: Dict) {
        let (num, mut cat) = self.catalog();
        match cat.get(&key(k)).map(|o| self.follow(o).0) {
            Some(Some(own)) => self.over.insert(own, Object::Dict(d)),
            _ => {
                cat.insert(key(k), Object::Dict(d));
                self.over.insert(num, Object::Dict(cat))
            }
        };
    }

    fn is_dead(&self, o: &Object) -> bool {
        o.as_ref().is_some_and(|r| self.dead.contains(&r.num))
    }

    /// The annotations no remaining page has
    fn annotations(&mut self, pages: &[Page]) {
        let (mut stay, mut go) = (HashSet::new(), HashSet::new());
        for p in pages {
            let list = self.value(&p.dict, "Annots");
            let refs = list.iter().filter_map(|a| a.as_array()).flatten().filter_map(Object::as_ref).map(|r| r.num);
            if self.pages.contains(&p.id.num) { go.extend(refs) } else { stay.extend(refs) }
        }
        self.dead.extend(go.difference(&stay));
    }

    /// Form fields that were on the pages taken out alone, with what was typed in them
    fn fields(&mut self) -> Result<(), Refused> {
        let Some(mut form) = self.part("AcroForm") else { return Ok(()) };
        let list = |r: &Self, k| r.value(&form, k).and_then(|l| l.as_array().map(<[Object]>::to_vec));
        let (fields, order) = (list(self, "Fields"), list(self, "CO"));
        self.seen.clear();
        if let Some(mut f) = fields {
            self.live_fields(&mut f, 0)?;
            form.insert(key("Fields"), Object::Array(f));
        }
        if let Some(mut o) = order {
            o.retain(|x| !self.is_dead(x));
            form.insert(key("CO"), Object::Array(o));
        }
        // the whole form a second time, which no longer fits these pages
        form.remove(&key("XFA"));
        self.put_part("AcroForm", form);
        Ok(())
    }

    fn live_fields(&mut self, list: &mut Vec<Object>, depth: usize) -> Result<(), Refused> {
        if depth > DEEP {
            return Err(TOO_DEEP);
        }
        let mut out = vec![];
        for o in list.drain(..) {
            self.cancel.check()?;
            let (num, f) = self.follow(&o);
            let (Some(num), Some(d)) = (num, f.as_dict()) else { continue };
            if self.dead.contains(&num) {
                continue;
            }
            if self.seen.insert(num) {
                if d.get(&key("P")).and_then(Object::as_ref).is_some_and(|p| self.pages.contains(&p.num)) {
                    self.dead.insert(num);
                    continue;
                }
                if let Some(mut kids) = self.value(d, "Kids").and_then(|k| k.as_array().map(<[Object]>::to_vec)).filter(|k| !k.is_empty()) {
                    let had = kids.len();
                    self.live_fields(&mut kids, depth + 1)?;
                    if kids.is_empty() {
                        self.dead.insert(num);
                        continue;
                    }
                    if kids.len() != had {
                        let mut d = d.clone();
                        d.insert(key("Kids"), Object::Array(kids));
                        self.over.insert(num, Object::Dict(d));
                    }
                }
            }
            out.push(o);
        }
        *list = out;
        Ok(())
    }

    /// The tags of the pages taken out: they may repeat a page's words
    fn tags(&mut self) -> Result<(), Refused> {
        let Some(mut tree) = self.part("StructTreeRoot") else { return Ok(()) };
        let Some(k) = tree.get(&key("K")).cloned() else { return Ok(()) };
        self.seen.clear();
        match self.live_tags(&k, false, 0)? {
            Some(k) => tree.insert(key("K"), k),
            None => tree.remove(&key("K")),
        };
        self.put_part("StructTreeRoot", tree);
        Ok(())
    }

    // what is left of a tag's `/K`: other tags, and marked content (14.7.4). None: nothing
    fn live_tags(&mut self, k: &Object, page_gone: bool, depth: usize) -> Result<Option<Object>, Refused> {
        if depth > DEEP {
            return Err(TOO_DEEP);
        }
        self.cancel.check()?;
        let (num, o) = self.follow(k);
        if num.is_some_and(|n| self.dead.contains(&n)) {
            return Ok(None);
        }
        let on_gone = |r: &Self, d: &Dict| d.get(&key("Pg")).and_then(Object::as_ref).map(|p| r.pages.contains(&p.num));
        match &*o {
            Object::Array(a) => {
                let mut out = vec![];
                for x in a {
                    out.extend(self.live_tags(x, page_gone, depth + 1)?);
                }
                Ok((!out.is_empty() || a.is_empty()).then_some(Object::Array(out)))
            }
            Object::Int(_) => Ok((!page_gone).then(|| k.clone())),
            Object::Dict(d) if self.value(d, "Type").is_some_and(|t| t.as_name().is_some_and(|n| n == "MCR" || n == "OBJR")) => {
                let gone = on_gone(self, d).unwrap_or(page_gone) || d.get(&key("Obj")).is_some_and(|x| self.is_dead(x));
                Ok((!gone).then(|| k.clone()))
            }
            Object::Dict(d) => {
                if num.is_some_and(|n| !self.seen.insert(n)) {
                    return Ok(Some(k.clone()));
                }
                let gone = on_gone(self, d).unwrap_or(page_gone);
                let mut d = d.clone();
                let left = match d.remove(&key("K")).filter(|k| *self.follow(k).1 != Object::Null) {
                    Some(kids) => self.live_tags(&kids, gone, depth + 1)?.map(|kids| d.insert(key("K"), kids)).is_some(),
                    None => !gone,
                };
                if gone {
                    d.remove(&key("Pg"));
                }
                Ok(match (left, num) {
                    (true, Some(n)) => {
                        self.over.insert(n, Object::Dict(d));
                        Some(k.clone())
                    }
                    (true, None) => Some(Object::Dict(d)),
                    (false, n) => {
                        self.dead.extend(n);
                        None
                    }
                })
            }
            _ => Ok(None),
        }
    }

    // whether a destination (12.3.2) is on a page taken out
    fn leads_nowhere(&self, o: &Object, depth: usize) -> bool {
        match &*self.follow(o).1 {
            Object::Array(a) => a.first().and_then(Object::as_ref).is_some_and(|p| self.pages.contains(&p.num)),
            Object::Dict(d) if depth < 4 => d.get(&key("D")).is_some_and(|o| self.leads_nowhere(o, depth + 1)),
            Object::Name(Name(n)) | Object::String(PdfString { bytes: n, .. }) if depth < 4 => self.names.get(n).is_some_and(|o| self.leads_nowhere(o, depth + 1)),
            _ => false,
        }
    }

    /// The named destinations on the pages taken out, and the page the file opens at
    fn destinations(&mut self) {
        if let Some(mut old) = self.part("Dests") {
            old.retain(|_, o| !self.leads_nowhere(o, 0));
            self.put_part("Dests", old);
        }
        if let Some(mut names) = self.part("Names") {
            if names.contains_key(&key("Dests")) {
                let live: BTreeMap<Vec<u8>, Object> = self.name_tree(&names, "Dests").into_iter().filter(|(_, o)| !self.leads_nowhere(o, 0)).collect();
                let list = live.into_iter().flat_map(|(bytes, o)| [Object::String(PdfString { bytes, hex: false }), o]).collect();
                names.insert(key("Dests"), Object::Dict(Dict::from([(key("Names"), Object::Array(list))])));
                self.put_part("Names", names);
            }
        }
        let (num, mut cat) = self.catalog();
        if cat.get(&key("OpenAction")).is_some_and(|o| self.leads_nowhere(o, 0)) {
            cat.remove(&key("OpenAction"));
            self.over.insert(num, Object::Dict(cat));
        }
    }

    pub fn name_tree(&self, names: &Dict, which: &str) -> Vec<(Vec<u8>, Object)> {
        let (mut out, mut seen) = (vec![], HashSet::new());
        let mut todo: Vec<Object> = names.get(&key(which)).cloned().into_iter().collect();
        while let Some(o) = todo.pop() {
            let (num, node) = self.follow(&o);
            let Some(d) = node.as_dict().filter(|_| num.is_none_or(|n| seen.insert(n))) else { continue };
            if let Some(kids) = self.value(d, "Kids") {
                todo.extend(kids.as_array().unwrap_or_default().iter().filter(|k| k.as_ref().is_some()).cloned());
            }
            if let Some(list) = self.value(d, "Names") {
                for pair in list.as_array().unwrap_or_default().chunks_exact(2) {
                    if let Object::String(s) = &*self.follow(&pair[0]).1 {
                        out.push((s.bytes.clone(), pair[1].clone()));
                    }
                }
            }
        }
        out
    }

    /// Bookmarks to the pages taken out: a title is often a page's heading
    fn bookmarks(&mut self) -> Result<(), Refused> {
        let mut names: HashMap<Vec<u8>, Object> = self.part("Names").map(|n| self.name_tree(&n, "Dests")).unwrap_or_default().into_iter().collect();
        names.extend(self.part("Dests").into_iter().flatten().map(|(k, v)| (k.0, v)));
        self.names = names;
        let Some(mut top) = self.part("Outlines") else { return Ok(()) };
        let Some(at) = self.catalog().1.get(&key("Outlines")).and_then(|o| self.follow(o).0) else { return Ok(()) };
        self.seen.clear();
        let (list, shown, dropped) = self.live_bookmarks(&top, 0)?;
        if !dropped {
            return Ok(());
        }
        let open = self.value(&top, "Count").and_then(|c| c.as_i64()).unwrap_or(0) >= 0;
        self.chain(&mut top, at, list, shown, open);
        self.over.insert(at, Object::Dict(top));
        Ok(())
    }

    // the bookmarks under one that stay, how many they show when open, and whether any went
    #[allow(clippy::type_complexity)]
    fn live_bookmarks(&mut self, under: &Dict, depth: usize) -> Result<(Vec<(u32, Dict)>, i64, bool), Refused> {
        if depth > DEEP {
            return Err(TOO_DEEP);
        }
        let (mut out, mut shown, mut dropped) = (vec![], 0, false);
        let mut next = under.get(&key("First")).cloned();
        while let Some(o) = next {
            self.cancel.check()?;
            let (Some(num), item) = self.follow(&o) else { break };
            let Some(mut d) = item.as_dict().cloned().filter(|_| self.seen.insert(num)) else { break };
            next = d.get(&key("Next")).cloned();
            let goes = |k: &str| d.get(&key(k)).is_some_and(|o| self.leads_nowhere(o, 0));
            let gone = goes("Dest") || goes("A");
            let had = d.contains_key(&key("First"));
            let (kids, inside, some) = self.live_bookmarks(&d, depth + 1)?;
            dropped |= some;
            if kids.is_empty() && (gone || (had && some && !d.contains_key(&key("Dest")) && !d.contains_key(&key("A")))) {
                self.dead.insert(num);
                dropped = true;
                continue;
            }
            if gone {
                d.remove(&key("Dest"));
                d.remove(&key("A"));
            }
            let open = self.value(&d, "Count").and_then(|c| c.as_i64()).is_some_and(|c| c > 0);
            shown += 1 + if open { inside } else { 0 };
            self.chain(&mut d, num, kids, inside, open);
            out.push((num, d));
        }
        Ok((out, shown, dropped))
    }

    // `list` linked one to the next, under `parent`
    fn chain(&mut self, parent: &mut Dict, at: u32, list: Vec<(u32, Dict)>, shown: i64, open: bool) {
        for k in ["First", "Last", "Count"] {
            parent.remove(&key(k));
        }
        let nums: Vec<u32> = list.iter().map(|(n, _)| *n).collect();
        let to = |n: u32| Object::Ref(self.doc.locate(n).map_or(id(n), |l| l.id));
        if let (Some(first), Some(last)) = (nums.first(), nums.last()) {
            parent.insert(key("First"), to(*first));
            parent.insert(key("Last"), to(*last));
            parent.insert(key("Count"), Object::Int(if open { shown } else { -shown }));
        }
        let mut done = vec![];
        for (i, (num, mut d)) in list.into_iter().enumerate() {
            d.insert(key("Parent"), to(at));
            for (k, n) in [("Prev", i.checked_sub(1).map(|i| nums[i])), ("Next", nums.get(i + 1).copied())] {
                match n {
                    Some(n) => d.insert(key(k), to(n)),
                    None => d.remove(&key(k)),
                };
            }
            done.push((num, Object::Dict(d)));
        }
        self.over.extend(done);
    }

    // the dictionary under `k` of the one at `place`, and where that is
    fn within(&self, place: &Place, d: &Dict, k: &'static str) -> Option<(Place, Dict)> {
        let (num, o) = self.follow(d.get(&key(k))?);
        let at = num.map_or_else(|| (place.0, place.1.iter().copied().chain([k]).collect()), |n| (n, vec![]));
        Some((at, o.as_dict()?.clone()))
    }

    /// Resources often are one list for all pages: what no remaining page's
    /// content names is taken off it, or a picture of a page taken out would stay
    fn resources(&mut self, pages: impl Iterator<Item = u32>) -> Result<(), Refused> {
        let mut used: HashMap<Place, HashSet<Name>> = HashMap::new();
        // (a stream, the resources it draws with)
        let mut todo: Vec<(u32, Option<(Place, Dict)>)> = vec![];
        let streams = |r: &Self, o: &Object, out: &mut Vec<u32>| {
            let (num, v) = r.follow(o);
            match (&*v, num) {
                (Object::Stream(_), Some(n)) => out.push(n),
                (Object::Array(a), _) => out.extend(a.iter().map(|x| r.follow(x)).filter(|(_, v)| matches!(**v, Object::Stream(_))).filter_map(|(n, _)| n)),
                _ => {}
            }
        };
        for num in pages {
            let page = self.get(num).as_dict().cloned().unwrap_or_default();
            let own = self.within(&(num, vec![]), &page, "Resources");
            let mut found = vec![];
            if let Some(c) = page.get(&key("Contents")) {
                streams(self, c, &mut found);
            }
            for a in self.value(&page, "Annots").iter().filter_map(|a| a.as_array()).flatten() {
                let a = self.follow(a).1;
                let Some(looks) = a.as_dict().and_then(|a| self.value(a, "AP")) else { continue };
                for o in looks.as_dict().into_iter().flat_map(|d| d.values()) {
                    // one look, or one for each state
                    streams(self, o, &mut found);
                    if let Object::Dict(states) = &*self.follow(o).1 {
                        states.values().for_each(|s| streams(self, s, &mut found));
                    }
                }
            }
            // a page that draws nothing still says so of its list
            for k in BY_NAME {
                if let Some((at, _)) = own.as_ref().and_then(|(p, d)| self.within(p, d, k)) {
                    used.entry(at).or_default();
                }
            }
            todo.extend(found.into_iter().map(|s| (s, own.clone())));
        }
        let mut done: HashSet<(u32, Option<Place>)> = HashSet::new();
        while let Some((num, given)) = todo.pop() {
            self.cancel.check()?;
            let o = self.get(num);
            let Object::Stream(s) = &*o else { continue };
            let list = self.within(&(num, vec![]), &s.dict, "Resources").or(given);
            if !done.insert((num, list.as_ref().map(|(p, _)| p.clone()))) {
                continue;
            }
            let content = self.doc.stream_decoded(&o, self.cancel).ok().filter(|d| !d.damaged && d.image.is_none());
            let named = names_in(&content.ok_or(Refused::Damaged("a page's content could not be read whole"))?.data);
            let Some((place, d)) = &list else { continue };
            for k in BY_NAME {
                let Some((at, entries)) = self.within(place, d, k) else { continue };
                let here = used.entry(at).or_default();
                for (n, v) in entries.iter().filter(|(n, _)| named.contains(*n)) {
                    here.insert(n.clone());
                    self.drawn_by(k, v, &list, &mut todo);
                }
            }
        }
        // what a form's fields are typed with is asked for by none of these
        let form = self.part("AcroForm").and_then(|f| self.within(&(0, vec![]), &f, "DR"));
        for k in BY_NAME {
            if let Some((at, _)) = form.as_ref().and_then(|(p, d)| self.within(p, d, k)) {
                used.remove(&at);
            }
        }
        for ((num, path), names) in used {
            let mut o = (*self.get(num)).clone();
            let mut d = match &mut o {
                Object::Dict(d) => Some(d),
                Object::Stream(s) => Some(&mut s.dict),
                _ => None,
            };
            for k in path {
                d = d.and_then(|d| match d.get_mut(&key(k)) { Some(Object::Dict(d)) => Some(d), _ => None });
            }
            if let Some(d) = d.filter(|d| d.len() != names.len()) {
                d.retain(|n, _| names.contains(n));
                self.over.insert(num, o);
            }
        }
        Ok(())
    }

    // the streams a resource draws with
    fn drawn_by(&self, kind: &str, o: &Object, list: &Option<(Place, Dict)>, todo: &mut Vec<(u32, Option<(Place, Dict)>)>) {
        let (num, v) = self.follow(o);
        let Some(d) = v.as_dict() else { return };
        let is = |k: &str, what: &str| self.value(d, k).is_some_and(|n| n.as_name().is_some_and(|n| n == what));
        match (kind, num) {
            ("XObject", Some(n)) if is("Subtype", "Form") => todo.push((n, list.clone())),
            ("Pattern", Some(n)) if matches!(*v, Object::Stream(_)) => todo.push((n, list.clone())),
            ("Pattern", _) => if let Some(gs) = d.get(&key("ExtGState")) { self.drawn_by("ExtGState", gs, list, todo) },
            ("Font", _) if is("Subtype", "Type3") => {
                let own = num.and_then(|n| self.within(&(n, vec![]), d, "Resources")).or_else(|| list.clone());
                let glyphs = self.value(d, "CharProcs");
                todo.extend(glyphs.iter().filter_map(|g| g.as_dict()).flat_map(|g| g.values()).filter_map(Object::as_ref).map(|r| (r.num, own.clone())));
            }
            ("ExtGState", _) => {
                let mask = self.value(d, "SMask");
                todo.extend(mask.iter().filter_map(|m| m.as_dict()?.get(&key("G"))?.as_ref()).map(|r| (r.num, list.clone())));
            }
            _ => {}
        }
    }

    /// In a damaged file one object can be a deleted page's note and another
    /// page's content: such a file is not written, or that page would lose it
    fn nothing_drawn_is_gone(&self, pages: impl Iterator<Item = u32>) -> Result<(), Refused> {
        let mut todo: Vec<Object> = vec![];
        for num in pages {
            let page = self.get(num);
            let Some(d) = page.as_dict() else { continue };
            todo.extend(["Contents", "Resources"].iter().filter_map(|k| d.get(&key(k)).cloned()));
            for a in self.value(d, "Annots").iter().filter_map(|a| a.as_array()).flatten() {
                todo.extend(self.follow(a).1.as_dict().and_then(|a| a.get(&key("AP")).cloned()));
            }
        }
        let mut seen = HashSet::new();
        while let Some(o) = todo.pop() {
            match o {
                Object::Ref(r) if self.dead.contains(&r.num) => return Err(Refused::Damaged("a page taken out holds a part of another")),
                Object::Ref(r) => if seen.insert(r.num) {
                    self.cancel.check()?;
                    todo.push((*self.get(r.num)).clone());
                },
                Object::Array(a) => todo.extend(a),
                Object::Dict(d) | Object::Stream(Stream { dict: d, .. }) => todo.extend(d.into_values()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Everything the trailer still leads to
    pub fn collect(self, pages: Vec<u32>) -> Result<Plan, Refused> {
        let mut to = Numbers { of: HashMap::new(), order: vec![] };
        let mut trailer = Dict::new();
        for (k, v) in self.doc.trailer().iter().filter(|(k, _)| **k != *"Encrypt" && !OF_ITS_SECTION.iter().any(|s| **k == **s)) {
            trailer.insert(k.clone(), self.moved(v, &mut to));
        }
        let mut clean = Clean::new(self.doc, self.cancel);
        let mut objects = vec![];
        while let Some(&num) = to.order.get(objects.len()) {
            self.cancel.check()?;
            if objects.len() as u32 >= MOST_NUMBER - 1 {
                return Err(Refused::Damaged("its object numbers are too high"));
            }
            if !self.damaged && !clean.is(num) {
                return Err(Refused::Damaged("an object was not read whole"));
            }
            let o = self.get(num);
            let mut new = self.moved(&o, &mut to);
            if let Object::Stream(s) = &mut new {
                match self.doc.stream_opened(&o) {
                    Some(raw) => { s.dict.insert(key("Length"), Object::Int(raw.len() as i64)); }
                    None if self.damaged => new = Object::Null,
                    None => return Err(Refused::Damaged("a stream was not read whole")),
                }
            }
            objects.push((num, new));
        }
        let pages = pages.iter().map(|p| to.of.get(p).copied().ok_or(Refused::Damaged("its page tree has a hole"))).collect::<Result<_, _>>()?;
        Ok(Plan { objects, trailer, pages, tight: false })
    }

    // `o` with its references to the new numbers, and none to what is gone
    fn moved(&self, o: &Object, to: &mut Numbers) -> Object {
        let dict = |d: &Dict, to: &mut Numbers| -> Dict { d.iter().map(|(k, v)| (k.clone(), self.moved(v, to))).filter(|(_, v)| *v != Object::Null).collect() };
        match o {
            Object::Ref(r) if self.dead.contains(&r.num) => Object::Null,
            Object::Ref(r) if !self.over.contains_key(&r.num) && (self.doc.locate(r.num).is_none() || self.doc.get(*r).map_or(self.damaged, |o| *o == Object::Null)) => Object::Null,
            Object::Ref(r) => Object::Ref(id(to.take(r.num))),
            Object::Array(a) => Object::Array(a.iter().map(|x| self.moved(x, to)).collect()),
            Object::Dict(d) => Object::Dict(dict(d, to)),
            Object::Stream(s) => {
                let mut s = s.clone();
                // its own length is written, not a reference to one
                s.dict.remove(&key("Length"));
                s.dict = dict(&s.dict, to);
                Object::Stream(s)
            }
            o => o.clone(),
        }
    }
}

struct Numbers {
    of: HashMap<u32, u32>,
    order: Vec<u32>,
}

impl Numbers {
    fn take(&mut self, num: u32) -> u32 {
        *self.of.entry(num).or_insert_with(|| {
            self.order.push(num);
            self.order.len() as u32
        })
    }
}

// Every name anywhere in a content stream, even where it only looks like one
// (inside a picture's bytes): one too many keeps a resource, one missed would lose it
fn names_in(content: &[u8]) -> HashSet<Name> {
    let mut out = HashSet::new();
    for (i, _) in content.iter().enumerate().filter(|(_, b)| **b == b'/') {
        // the longest a name may be (Annex C) with every byte escaped
        let raw: Vec<u8> = content[i + 1..].iter().copied().take(127 * 3).take_while(|b| !is_space(*b) && !is_delim(*b)).collect();
        if raw.contains(&b'#') {
            let (mut plain, mut at) = (vec![], 0);
            while at < raw.len() {
                let code = (raw[at] == b'#').then(|| std::str::from_utf8(raw.get(at + 1..at + 3)?).ok()).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
                plain.push(code.unwrap_or(raw[at]));
                at += if code.is_some() { 3 } else { 1 };
            }
            out.insert(Name(plain));
        }
        out.insert(Name(raw));
    }
    out
}

pub fn deflated(b: &[u8]) -> Result<Vec<u8>, Refused> {
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(b).and_then(|()| z.finish()).map_err(|_| Refused::ReadBack("a part could not be made smaller"))
}

/// How a file written anew is locked
#[derive(Clone, Copy)]
pub enum Lock<'a> {
    /// as the one it is made of, if that is
    Same,
    /// with a password of its own
    New(&'a Sealer),
    /// not at all
    None,
}

/// The plan as a file, in the kind of cross-reference the old one has
pub fn file(doc: &Document, plan: &Plan, lock: Lock, cancel: &Cancel) -> Result<Vec<u8>, Refused> {
    let seal = match lock { Lock::New(s) => Some(s), _ => None };
    let same = matches!(lock, Lock::Same) && doc.has_lock();
    let packed = plan.tight || doc.revisions().last().is_some_and(|r| r.kind == RevisionKind::Stream);
    let sealed = |b: &[u8]| -> Result<Option<Vec<u8>>, Refused> { seal.map(|s| s.data(b).ok_or(Refused::ReadBack("its lock"))).transpose() };
    let strings = |num: usize, o: &Object| -> Result<Option<Object>, Refused> {
        if same {
            return doc.sealed(id(num as u32), o).map(|o| Some(o.into_owned())).ok_or(Refused::ReadBack("its lock"));
        }
        seal.map(|s| s.strings(o).ok_or(Refused::ReadBack("its lock"))).transpose()
    };
    let (major, minor) = (doc.header().major, doc.header().minor);
    let minor = if major >= 2 { minor } else if seal.is_some() { 7 } else if packed { minor.max(5) } else { minor };
    let mut out = format!("%PDF-{major}.{minor}\n").into_bytes();
    out.extend_from_slice(b"%\xe2\xe3\xcf\xd3\n");
    // by number, from 1: kind, offset or object stream, generation or place in it
    let mut rows = vec![(0u8, 0usize, 65535u16); plan.objects.len() + 1];
    let stream = |out: &mut Vec<u8>, num: usize, d: &Dict, data: &[u8]| {
        out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        write::dict(out, d);
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    };
    let mut small = vec![];
    for (i, (_, o)) in plan.objects.iter().enumerate() {
        cancel.check()?;
        let num = i + 1;
        match o {
            Object::Stream(s) => {
                rows[num] = (1, out.len(), 0);
                let data = match &s.data {
                    StreamData::Owned(b) => Cow::Borrowed(&b[..]),
                    StreamData::InFile(_) => doc.stream_opened(o).ok_or(Refused::Damaged("a stream was not read whole"))?,
                };
                if same {
                    let open = Object::Stream(Stream { dict: s.dict.clone(), data: StreamData::Owned(data.into_owned()) });
                    let Some(Object::Stream(Stream { dict, data: StreamData::Owned(data) })) = strings(num, &open)? else { return Err(Refused::ReadBack("its lock")) };
                    stream(&mut out, num, &dict, &data);
                    continue;
                }
                match (sealed(&data)?, strings(num, &Object::Dict(s.dict.clone()))?) {
                    (Some(data), Some(Object::Dict(mut d))) => {
                        d.insert(key("Length"), Object::Int(data.len() as i64));
                        stream(&mut out, num, &d, &data);
                    }
                    _ => stream(&mut out, num, &s.dict, &data),
                }
            }
            _ if packed => small.push((num, o)),
            o => {
                rows[num] = (1, out.len(), 0);
                out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
                write::object(&mut out, strings(num, o)?.as_ref().unwrap_or(o));
                out.extend_from_slice(b"\nendobj\n");
            }
        }
    }
    let int = |n: usize| Object::Int(n as i64);
    let kind = |n: &str| (key("Type"), Object::Name(key(n)));
    for some in small.chunks(TOGETHER) {
        cancel.check()?;
        let (mut head, mut body) = (String::new(), vec![]);
        for (i, (num, o)) in some.iter().enumerate() {
            rows[*num] = (2, rows.len(), i as u16);
            head += &format!("{num} {} ", body.len());
            write::object(&mut body, o);
            body.push(b'\n');
        }
        let first = head.len();
        // what is in it is locked with it
        let data = deflated(&[head.into_bytes(), body].concat())?;
        let data = sealed(&data)?.unwrap_or(data);
        let mut d = Dict::from([kind("ObjStm"), (key("N"), int(some.len())), (key("First"), int(first)), (key("Filter"), Object::Name(key("FlateDecode"))), (key("Length"), int(data.len()))]);
        let mut data = data;
        if same {
            let open = Object::Stream(Stream { dict: d, data: StreamData::Owned(data) });
            let Some(Object::Stream(Stream { dict, data: StreamData::Owned(shut) })) = strings(rows.len(), &open)? else { return Err(Refused::ReadBack("its lock")) };
            (d, data) = (dict, shut);
        }
        rows.push((1, out.len(), 0));
        stream(&mut out, rows.len() - 1, &d, &data);
    }

    let mut trailer = plan.trailer.clone();
    let own = if same { Some(doc.lock_dict().ok_or(Refused::ReadBack("its lock"))?) } else { None };
    if own.is_some() {
        // the key of the older kinds is made of the file's identifier
        match doc.trailer().get(&key("ID")).map(|o| doc.resolve(o)).as_deref() {
            Some(o) => trailer.insert(key("ID"), o.clone()),
            None => trailer.remove(&key("ID")),
        };
    }
    if let Some(lock) = own.as_ref().or(seal.map(Sealer::dict)) {
        rows.push((1, out.len(), 0));
        out.extend_from_slice(format!("{} 0 obj\n", rows.len() - 1).as_bytes());
        write::dict(&mut out, lock);
        out.extend_from_slice(b"\nendobj\n");
        trailer.insert(key("Encrypt"), Object::Ref(id(rows.len() as u32 - 1)));
        // a locked file has to be told from others
        if own.is_none() {
            trailer.entry(key("ID")).or_insert_with(|| {
                let of = Object::String(PdfString { bytes: md5(&out).to_vec(), hex: true });
                Object::Array(vec![of.clone(), of])
            });
        }
    }
    if let Some(Object::Array(ids)) = trailer.get_mut(&key("ID")) {
        if let [Object::String(_), Object::String(second)] = &mut ids[..] {
            *second = PdfString { bytes: md5(&out).to_vec(), hex: true };
        }
    }
    let xref = out.len();
    if packed {
        rows.push((1, xref, 0));
        let table: Vec<u8> = rows.iter().flat_map(|(k, at, x)| [&[*k][..], &(*at as u64).to_be_bytes(), &x.to_be_bytes()].concat()).collect();
        let data = deflated(&table)?;
        trailer.extend([kind("XRef"), (key("Size"), int(rows.len())), (key("W"), Object::Array(vec![int(1), int(8), int(2)])), (key("Filter"), Object::Name(key("FlateDecode"))), (key("Length"), int(data.len()))]);
        stream(&mut out, rows.len() - 1, &trailer, &data);
    } else {
        trailer.insert(key("Size"), int(rows.len()));
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", rows.len()).as_bytes());
        for (_, at, _) in &rows[1..] {
            out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(b"trailer\n");
        write::dict(&mut out, &trailer);
        out.push(b'\n');
    }
    out.extend_from_slice(format!("startxref\n{xref}\n%%EOF\n").as_bytes());
    Ok(out)
}
