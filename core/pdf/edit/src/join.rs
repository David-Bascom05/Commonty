//! Pages of other PDFs put after a file's own: an update, so every byte of
//! the file stays. They come with what they use and no more, under new
//! numbers, and with what a reader needs of their file besides: their form
//! fields, layers and bookmarks.
use crate::append::{append, check, MOST_NUMBER};
use crate::arrange::{may_save, whole_tree, Placed};
use crate::rewrite::{rewrite, Rewrite};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Name, ObjId, Object, Page, PdfString, Stream, StreamData};
use std::collections::{BTreeMap, HashMap, HashSet};

fn key(s: &str) -> Name {
    Name::new(s)
}
fn at(num: u32) -> Object {
    Object::Ref(ObjId::new(num, 0))
}
fn list(o: Option<&Object>) -> Vec<Object> {
    o.and_then(Object::as_array).unwrap_or_default().to_vec()
}

/// `doc` with pages of others after its own, in this order, read back: each is
/// a PDF and which of its pages (from 0);
/// with `doc` itself, they are copies. What the caller then arranges is this
pub fn join(doc: &Document, others: &[(&Document, Vec<usize>)], cancel: &Cancel) -> Result<Document, Refused> {
    may_save(doc, cancel)?;
    let (root, pages) = whole_tree(doc, cancel)?;
    let mut own = Rewrite::new(doc, cancel);
    let mut to = Joined { next: doc.size(), new: BTreeMap::new(), fonts: 0, groups: vec![] };
    let mut kids: Vec<Object> = pages.iter().map(|p| Object::Ref(p.id)).collect();
    // the root gives its own pages nothing by the way once strangers hang in it
    let mut top = own.get(root.num).as_dict().cloned().unwrap_or_default();
    let given = ["Resources", "MediaBox", "CropBox", "Rotate"].iter().any(|k| top.remove(&key(k)).is_some());
    let flat = list(own.value(&top, "Kids").as_deref()) == kids;
    if given || !flat {
        for p in &pages {
            let mut d = p.dict.clone();
            d.insert(key("Parent"), Object::Ref(root));
            own.over.insert(p.id.num, Object::Dict(d));
        }
    }
    let mut came: Vec<Page> = vec![];
    for (i, (other, which)) in others.iter().enumerate() {
        cancel.check()?;
        // its pages would leave its lock behind
        if other.has_lock() && !std::ptr::eq(*other, doc) {
            return Err(Refused::Encrypted);
        }
        may_save(other, cancel)?;
        let (r, all) = whole_tree(other, cancel)?;
        if which.is_empty() || which.iter().any(|p| *p >= all.len()) || which.iter().collect::<HashSet<_>>().len() != which.len() {
            return Err(Refused::OtherFile);
        }
        // first as a file of these pages alone: nothing of the rest can come along
        let placed: Vec<Placed> = which.iter().map(|&page| Placed { page, quarters: 0 }).collect();
        let part = rewrite(other, r, &all, &placed, HashSet::new(), cancel)?;
        let mut g = Guest::new(&part, root, cancel, i)?;
        g.clashes(&own, &mut to);
        for num in g.pages.iter().map(|p| p.id.num).collect::<Vec<_>>() {
            kids.push(at(g.number(num, &mut to)?));
        }
        g.fields(&mut own, &mut to)?;
        g.layers(&mut own, &mut to)?;
        // pages of the file itself, once more: its list goes to them as it is
        if !std::ptr::eq(*other, doc) {
            g.bookmarks(&mut own, &mut to)?;
        }
        g.copy(&mut to)?;
        came.append(&mut g.pages);
    }
    top.insert(key("Count"), Object::Int(kids.len() as i64));
    top.insert(key("Kids"), Object::Array(kids));
    own.over.insert(root.num, Object::Dict(top));
    let mut changed = to.new;
    changed.extend(own.over);
    if changed.keys().next_back().is_some_and(|n| *n >= MOST_NUMBER) {
        return Err(Refused::Damaged("its object numbers are too high"));
    }
    cancel.check()?;
    let new = doc.changed(append(doc, &changed)?, cancel)?;
    check(doc, &new, &changed)?;
    let got = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?.1;
    let same = |g: &Page, p: &Page| g.rotate == p.rotate && g.media_box == p.media_box && g.crop_box == p.crop_box;
    if got.len() != pages.len() + came.len() || !got.iter().zip(pages.iter().chain(&came)).all(|(g, p)| same(g, p)) {
        return Err(Refused::ReadBack("its pages"));
    }
    Ok(new)
}

// what is new in the file, by number
struct Joined {
    next: u32,
    new: BTreeMap<u32, Object>,
    fonts: usize,
    // the names of the fields theirs hang in
    groups: Vec<Vec<u8>>,
}

struct Guest<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    // which of the others it is
    nth: usize,
    pages: Vec<Page>,
    catalog: Dict,
    // its page tree's root and its catalog, which stay behind; and the root of the file it goes to
    behind: HashSet<u32>,
    root: ObjId,
    names: HashMap<Vec<u8>, Object>,
    // its numbers, and theirs in the file; those not copied yet
    of: HashMap<u32, u32>,
    todo: Vec<u32>,
    // the form's fonts that the file has another of by that name
    called: HashMap<Name, Name>,
}

impl<'a> Guest<'a> {
    fn new(doc: &'a Document, root: ObjId, cancel: &'a Cancel, nth: usize) -> Result<Guest<'a>, Refused> {
        let (own, pages) = whole_tree(doc, cancel)?;
        let r = Rewrite::new(doc, cancel);
        let mut names: HashMap<Vec<u8>, Object> = r.part("Names").map(|n| r.name_tree(&n, "Dests")).unwrap_or_default().into_iter().collect();
        names.extend(r.part("Dests").into_iter().flatten().map(|(k, v)| (k.0, v)));
        let (cat, catalog) = r.catalog();
        Ok(Guest { doc, cancel, nth, pages, catalog, behind: HashSet::from([own.num, cat]), root, names, of: HashMap::new(), todo: vec![], called: HashMap::new() })
    }

    fn number(&mut self, num: u32, to: &mut Joined) -> Result<u32, Refused> {
        if let Some(n) = self.of.get(&num) {
            return Ok(*n);
        }
        let n = to.next;
        to.next = n.checked_add(1).filter(|n| *n < MOST_NUMBER).ok_or(Refused::Damaged("its object numbers are too high"))?;
        self.of.insert(num, n);
        self.todo.push(num);
        Ok(n)
    }

    fn part(&self, d: &Dict, k: &str) -> Option<Dict> {
        self.doc.dict_get(d, k)?.as_dict().cloned()
    }

    /// Everything asked for so far, and what that leads to
    fn copy(&mut self, to: &mut Joined) -> Result<(), Refused> {
        while let Some(num) = self.todo.pop() {
            self.cancel.check()?;
            let o = self.doc.get(ObjId::new(num, 0))?;
            let mut new = self.moved(&o, to)?;
            if let Object::Stream(s) = &mut new {
                let raw = self.doc.stream_opened(&o).ok_or(Refused::Damaged("a stream was not read whole"))?;
                s.dict.insert(key("Length"), Object::Int(raw.len() as i64));
                s.data = StreamData::Owned(raw.to_vec());
            }
            if self.pages.iter().any(|p| p.id.num == num) {
                if let Object::Dict(d) = &mut new {
                    d.insert(key("Parent"), Object::Ref(self.root));
                }
            }
            to.new.insert(self.of[&num], new);
        }
        Ok(())
    }

    fn moved(&mut self, o: &Object, to: &mut Joined) -> Result<Object, Refused> {
        Ok(match o {
            Object::Ref(r) if self.behind.contains(&r.num) || self.doc.locate(r.num).is_none() => Object::Null,
            Object::Ref(r) => {
                // what was signed is no longer what this is in
                let signature = matches!(&*self.doc.get(*r)?, Object::Dict(d) if d.contains_key(&key("ByteRange")));
                if signature { Object::Null } else { at(self.number(r.num, to)?) }
            }
            Object::Array(a) => Object::Array(a.iter().map(|x| self.moved(x, to)).collect::<Result<_, _>>()?),
            Object::Dict(d) if d.contains_key(&key("ByteRange")) => Object::Null,
            Object::Dict(d) => Object::Dict(self.dict(d, to)?),
            Object::Stream(s) => Object::Stream(Stream { dict: self.dict(&s.dict, to)?, data: s.data.clone() }),
            o => o.clone(),
        })
    }

    fn dict(&mut self, d: &Dict, to: &mut Joined) -> Result<Dict, Refused> {
        let goes = d.get(&key("S")).and_then(Object::as_name).is_some_and(|n| n == "GoTo");
        let mut out = Dict::new();
        for (k, v) in d {
            // the tags they count in stay behind; the same count would be another's in the file
            if *k == *"StructParent" || *k == *"StructParents" {
                continue;
            }
            let v = match v {
                // a place by a name: the file may have another of that name
                v if *k == *"Dest" || (goes && *k == *"D") => self.place(v),
                Object::String(s) if *k == *"DA" => Object::String(PdfString { bytes: self.called_anew(&s.bytes), hex: s.hex }),
                v => v.clone(),
            };
            let v = self.moved(&v, to)?;
            if v != Object::Null {
                out.insert(k.clone(), v);
            }
        }
        Ok(out)
    }

    fn place(&self, o: &Object) -> Object {
        let mut o = self.doc.resolve(o);
        for _ in 0..4 {
            let next = match &*o {
                Object::Name(Name(n)) | Object::String(PdfString { bytes: n, .. }) => self.names.get(n).map(|o| self.doc.resolve(o)),
                Object::Dict(d) => self.doc.dict_get(d, "D"),
                Object::Array(_) => return (*o).clone(),
                _ => None,
            };
            let Some(next) = next else { return Object::Null };
            o = next;
        }
        Object::Null
    }

    /// Fonts for typing that the file has under the same name: the same
    /// letters could look otherwise there, or be others
    fn clashes(&mut self, own: &Rewrite, to: &mut Joined) {
        let ours = own.part("AcroForm").and_then(|f| own.value(&f, "DR")).and_then(|d| own.value(d.as_dict()?, "Font")).and_then(|f| f.as_dict().cloned()).unwrap_or_default();
        let theirs = self.part(&self.catalog, "AcroForm").and_then(|f| self.part(&f, "DR")).and_then(|d| self.part(&d, "Font")).unwrap_or_default();
        for (name, _) in theirs.iter().filter(|(n, _)| ours.contains_key(*n)) {
            to.fonts += 1;
            self.called.insert(name.clone(), Name([&name.0[..], format!("-{}", to.fonts).as_bytes()].concat()));
        }
    }

    // a field's "/Helv 12 Tf 0 g" with its font's new name
    fn called_anew(&self, look: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        let mut rest = look;
        while let Some(i) = rest.iter().position(|b| *b == b'/') {
            let end = rest[i + 1..].iter().position(|b| commonty_pdf::lexer::is_space(*b) || commonty_pdf::lexer::is_delim(*b)).map_or(rest.len(), |n| i + 1 + n);
            let name = &rest[i + 1..end];
            out.extend_from_slice(&rest[..=i]);
            out.extend_from_slice(self.called.get(&Name(name.to_vec())).map_or(name, |n| &n.0));
            rest = &rest[end..];
        }
        out.extend_from_slice(rest);
        out
    }

    /// Its form's fields, under one of their own: a field of the same name in
    /// both would be one field, and typing in one would fill the other
    fn fields(&mut self, own: &mut Rewrite, to: &mut Joined) -> Result<(), Refused> {
        let mut form = own.part("AcroForm");
        // the whole form a second time, which does not know these pages
        let second = form.as_mut().is_some_and(|f| f.remove(&key("XFA")).is_some());
        let theirs = self.part(&self.catalog, "AcroForm").unwrap_or_default();
        let fields = list(self.doc.dict_get(&theirs, "Fields").as_deref());
        let fields: Vec<ObjId> = fields.iter().filter_map(Object::as_ref).filter(|r| self.doc.get(*r).is_ok_and(|f| f.as_dict().is_some())).collect();
        if fields.is_empty() {
            if let Some(form) = form.filter(|_| second) {
                own.put_part("AcroForm", form);
            }
            return Ok(());
        }
        let mut form = form.unwrap_or_default();
        let mut all = list(own.value(&form, "Fields").as_deref());
        let taken: HashSet<Vec<u8>> = all.iter().filter_map(|f| match &*own.value(own.follow(f).1.as_dict()?, "T")? { Object::String(s) => Some(s.bytes.clone()), _ => None }).collect();
        let name = (self.nth + 2..).map(|n| format!("pdf{n}").into_bytes()).find(|n| !taken.contains(n) && !to.groups.contains(n)).unwrap_or_default();
        to.groups.push(name.clone());
        let over = to.next;
        to.next += 1;
        let mut group = Dict::from([(key("T"), Object::String(PdfString { bytes: name, hex: false }))]);
        for k in ["DA", "Q"] {
            if let Some(v) = theirs.get(&key(k)) {
                let one = self.dict(&Dict::from([(key(k), (*self.doc.resolve(v)).clone())]), to)?;
                group.extend(one);
            }
        }
        let mut kids = vec![];
        for f in fields {
            kids.push(at(self.number(f.num, to)?));
        }
        // each is copied here, as it hangs elsewhere now
        self.copy(to)?;
        for k in &kids {
            if let Some(Object::Dict(d)) = k.as_ref().and_then(|r| to.new.get_mut(&r.num)) {
                d.insert(key("Parent"), at(over));
            }
        }
        group.insert(key("Kids"), Object::Array(kids));
        to.new.insert(over, Object::Dict(group));
        all.push(at(over));
        form.insert(key("Fields"), Object::Array(all));
        if self.doc.dict_get(&theirs, "NeedAppearances").is_some_and(|b| *b == Object::Bool(true)) {
            form.insert(key("NeedAppearances"), Object::Bool(true));
        }
        // what they are typed with
        let mut with = own.value(&form, "DR").and_then(|d| d.as_dict().cloned()).unwrap_or_default();
        for (kind, theirs) in self.part(&theirs, "DR").unwrap_or_default() {
            let theirs = self.doc.resolve(&theirs);
            let Some(theirs) = theirs.as_dict() else { continue };
            let mut ours = own.value(&with, &String::from_utf8_lossy(&kind.0)).and_then(|d| d.as_dict().cloned()).unwrap_or_default();
            for (n, v) in theirs {
                let n = if kind == *"Font" { self.called.get(n).unwrap_or(n).clone() } else { n.clone() };
                if let std::collections::btree_map::Entry::Vacant(e) = ours.entry(n) {
                    e.insert(self.moved(v, to)?);
                }
            }
            with.insert(kind, Object::Dict(ours));
        }
        form.insert(key("DR"), Object::Dict(with));
        own.put_part("AcroForm", form);
        Ok(())
    }

    /// Its layers: one that was hidden stays so
    fn layers(&mut self, own: &mut Rewrite, to: &mut Joined) -> Result<(), Refused> {
        let Some(theirs) = self.part(&self.catalog, "OCProperties") else { return Ok(()) };
        let of = |d: &Dict, k: &str| -> Vec<ObjId> { list(self.doc.dict_get(d, k).as_deref()).iter().filter_map(Object::as_ref).collect() };
        let first = self.part(&theirs, "D").unwrap_or_default();
        let (layers, on, off) = (of(&theirs, "OCGs"), of(&first, "ON"), of(&first, "OFF"));
        let none = self.doc.dict_get(&first, "BaseState").is_some_and(|b| b.as_name().is_some_and(|n| n == "OFF"));
        let mut ours = own.part("OCProperties").unwrap_or_default();
        let mut now = own.value(&ours, "D").and_then(|d| d.as_dict().cloned()).unwrap_or_default();
        let mut all = list(own.value(&ours, "OCGs").as_deref());
        let (mut shown, mut hidden) = (list(own.value(&now, "ON").as_deref()), list(own.value(&now, "OFF").as_deref()));
        for l in layers {
            let new = at(self.number(l.num, to)?);
            all.push(new.clone());
            if off.contains(&l) || (none && !on.contains(&l)) { hidden.push(new) } else { shown.push(new) }
        }
        if let Some(o) = self.doc.dict_get(&first, "Order") {
            let more = self.moved(&o, to)?;
            let mut order = list(own.value(&now, "Order").as_deref());
            order.extend(list(Some(&more)));
            now.insert(key("Order"), Object::Array(order));
        }
        now.insert(key("ON"), Object::Array(shown));
        now.insert(key("OFF"), Object::Array(hidden));
        ours.insert(key("OCGs"), Object::Array(all));
        ours.insert(key("D"), Object::Dict(now));
        own.put_part("OCProperties", ours);
        Ok(())
    }

    /// Its bookmarks after the file's own
    fn bookmarks(&mut self, own: &mut Rewrite, to: &mut Joined) -> Result<(), Refused> {
        let Some(theirs) = self.part(&self.catalog, "Outlines") else { return Ok(()) };
        let (mut tops, mut seen) = (vec![], HashSet::new());
        let mut next = theirs.get(&key("First")).and_then(Object::as_ref);
        while let Some(r) = next.filter(|r| seen.insert(r.num)) {
            self.cancel.check()?;
            let o = self.doc.get(r)?;
            let Some(d) = o.as_dict() else { break };
            tops.push(r);
            next = d.get(&key("Next")).and_then(Object::as_ref);
        }
        if tops.is_empty() {
            return Ok(());
        }
        self.behind.extend(self.catalog.get(&key("Outlines")).and_then(Object::as_ref).map(|r| r.num));
        let mut nums = vec![];
        for r in &tops {
            nums.push(self.number(r.num, to)?);
        }
        self.copy(to)?;
        // where the file's own hang: an object, as each names it
        let (cat, mut catalog) = own.catalog();
        let (held, was) = catalog.get(&key("Outlines")).map_or((None, None), |o| { let (n, o) = own.follow(o); (n, o.as_dict().cloned()) });
        let mut ours = was.unwrap_or_else(|| Dict::from([(key("Type"), Object::Name(key("Outlines")))]));
        let last = ours.get(&key("Last")).and_then(Object::as_ref).filter(|r| to.new.contains_key(&r.num) || own.get(r.num).as_dict().is_some());
        let top = held.unwrap_or(to.next);
        if held.is_none() {
            to.next += 1;
            catalog.insert(key("Outlines"), at(top));
            own.over.insert(cat, Object::Dict(catalog));
            ours.remove(&key("First"));
        }
        let mut before = last.filter(|_| held.is_some());
        if let Some(l) = before {
            if let Some(Object::Dict(d)) = to.new.get_mut(&l.num) {
                d.insert(key("Next"), at(nums[0]));
            } else {
                let mut d = own.get(l.num).as_dict().cloned().unwrap_or_default();
                d.insert(key("Next"), at(nums[0]));
                own.over.insert(l.num, Object::Dict(d));
            }
        } else {
            ours.insert(key("First"), at(nums[0]));
        }
        for (i, n) in nums.iter().enumerate() {
            let Some(Object::Dict(d)) = to.new.get_mut(n) else { return Err(Refused::Damaged("a bookmark is none")) };
            d.insert(key("Parent"), at(top));
            for (k, v) in [("Prev", before), ("Next", nums.get(i + 1).map(|n| ObjId::new(*n, 0)))] {
                match v { Some(v) => d.insert(key(k), Object::Ref(v)), None => d.remove(&key(k)) };
            }
            before = Some(ObjId::new(*n, 0));
        }
        ours.insert(key("Last"), at(nums[nums.len() - 1]));
        let count = |d: &Dict| d.get(&key("Count")).and_then(Object::as_i64).unwrap_or(0).max(0);
        let shown = count(&ours).saturating_add(count(&theirs).max(nums.len() as i64));
        ours.insert(key("Count"), Object::Int(shown));
        own.over.insert(top, Object::Dict(ours));
        Ok(())
    }
}
