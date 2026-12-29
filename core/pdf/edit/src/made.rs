//! Fields put on a page, for others to fill in, and taken off again (12.7.4).
use crate::append::{may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::forms::{fields as fields_of, Field, acro, look, read, writable, rounded, ticked, Chain, Kind, COMBO, LINES, LOCKED, NEEDED, RADIO};
use crate::marks::{annotations, finish, from_view, key, name, reals, said, Bounds, Out, MOST, MOST_TEXT};
use crate::lines::Face;
use crate::retype::standard;
use crate::totals::{script, How, Total};
use crate::rewrite::may_delete;
use crate::Refused;
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Dict, Document, Name, Object, ObjId};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// A field to put on a page
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub page: usize,
    /// on the page as shown
    pub bounds: Bounds,
    /// what the person who fills it in is asked
    pub name: String,
    pub required: bool,
    pub kind: Making,
    /// how its answer is written; none: as is usual
    pub letters: Option<Letters>,
}

/// How a field's answer is written
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letters {
    pub face: Face,
    /// 0 for as large as fits
    pub size: f64,
    pub color: [u8; 3],
}

/// The sizes a field's letters can have, but for 0
pub const SIZES: std::ops::RangeInclusive<f64> = 4.0..=72.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Making {
    Text { lines: bool },
    Tick,
    /// a round button with this answer; those with the same name are one field, of which one answer is on
    One(String),
    Choice(Vec<String>),
    /// the sum of these
    Total(Vec<Of>),
}

/// A field the file has, by its object (`Field::of`), or one of those being put on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    There(u32),
    New(usize),
}

/// The sides of a field, in points, at least
pub const LEAST_FIELD: f64 = 6.0;
// the bytes of a name in a PDF, at most (annex C)
const MOST_NAME: usize = 127;

/// `doc` with fields put on, others (`off`, by their object) taken off, and the letters of others changed, read back
pub fn make(doc: &Document, on: &[Made], off: &[u32], letters: &[(u32, Letters)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    if may_delete(doc, cancel) == Ok(true) {
        return Err(Refused::Cannot("it is signed"));
    }
    let (_, pages) = whole_tree(doc, cancel)?;
    if on.is_empty() && off.is_empty() && letters.is_empty() {
        return Err(Refused::Unchanged);
    }
    if on.len() + off.len() + letters.len() > MOST || letters.iter().map(|(_, l)| l).chain(on.iter().filter_map(|m| m.letters.as_ref())).any(|l| l.size != 0.0 && !SIZES.contains(&l.size)) {
        return Err(Refused::TooMuch);
    }
    let dress: BTreeMap<u32, Letters> = letters.iter().copied().collect();
    if dress.len() != letters.len() || off.iter().any(|of| dress.contains_key(of)) {
        return Err(Refused::OtherFile);
    }
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let mut form = acro(doc).unwrap_or_default();
    let (mut clean, layers) = (Clean::new(doc, cancel), Layers::of(doc));
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };

    // the fonts the new ones name, beside those of the form; a name it has for another font stays its own
    let sub = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|x| x.as_dict().cloned()).unwrap_or_default();
    let mut dr = sub(&form, "DR");
    let mut fonts = sub(&dr, "Font");
    let mut named: BTreeMap<Face, String> = BTreeMap::new();
    for face in on.iter().filter_map(|m| Some(m.letters?.face)).chain(dress.values().map(|l| l.face)).chain([Face::Sans]) {
        if named.contains_key(&face) {
            continue;
        }
        let is = |f: &Object| doc.resolve(f).as_dict().is_some_and(|d| doc.dict_get(d, "BaseFont").is_some_and(|b| b.as_name().is_some_and(|b| *b == *face.base())));
        let own = (0..).map(|n| if n == 0 { face.key().to_string() } else { format!("{}{n}", face.key()) }).find(|k| fonts.get(&key(k)).is_none_or(is)).ok_or(Refused::TooMuch)?;
        fonts.entry(key(&own)).or_insert_with(|| Object::Dict(standard(face.base())));
        named.insert(face, own);
    }
    dr.insert(key("Font"), Object::Dict(fonts));
    form.insert(key("DR"), Object::Dict(dr));
    let written = |l: &Letters| {
        let font = named.get(&l.face).map_or("Helv", String::as_str);
        let [r, g, b] = l.color.map(|c| f64::from(c) / 255.0);
        said(&if l.color == [0; 3] { format!("/{font} {} Tf 0 g", l.size) } else { format!("/{font} {} Tf {r:.3} {g:.3} {b:.3} rg", l.size) })
    };

    // the names there are, those of the fields to stay, and what goes
    let (mut names, mut called) = (BTreeSet::new(), BTreeMap::new());
    let off: BTreeSet<u32> = off.iter().copied().collect();
    let (mut met, mut dead, mut words_went) = (BTreeSet::new(), HashSet::new(), false);
    let mut lists: BTreeMap<usize, Vec<Object>> = BTreeMap::new();
    let (mut dressed, mut worn) = (BTreeSet::new(), vec![]);
    let mut restyled = vec![];
    for (i, page) in pages.iter().enumerate() {
        cancel.check()?;
        let mut left = vec![];
        let list = annotations(doc, page);
        for w in &list {
            let chain = Chain::of(doc, w);
            if let Some((of, chain)) = chain.as_ref().and_then(|c| Some((c.0.iter().map(|(n, _)| *n).find(|n| off.contains(n))?, c))) {
                met.insert(of);
                words_went |= chain.0.iter().any(|(_, d)| d.contains_key(&key("V")));
                dead.extend(chain.0.iter().take_while(|(n, _)| *n != of).map(|(n, _)| *n).chain([of]));
                continue;
            }
            left.push(w.clone());
            if let Some(chain) = chain {
                let full = chain.full(doc);
                if let Some((_, f)) = read(doc, &layers, &form, page, w) {
                    called.insert(f.of, full.clone());
                    if let Some(l) = dress.get(&f.of) {
                        dressed.insert(f.of);
                        worn.push((i, chain, f, *l));
                    }
                }
                names.insert(full);
            }
        }
        if left.len() != list.len() {
            lists.insert(i, left);
        }
    }
    if met != off || dressed.len() != dress.len() {
        return Err(Refused::OtherFile);
    }
    // each place of a field whose letters change is written anew, with the answer it has
    for (page, mut chain, f, l) in worn {
        if matches!(f.kind, Kind::Tick { .. }) {
            return Err(Refused::OtherFile);
        }
        writable(&f)?;
        for (num, d) in chain.0.iter_mut().take_while(|(n, _)| *n != f.of) {
            if !clean.is(*num) {
                return Err(Refused::Damaged("an object to change was not read whole"));
            }
            d.insert(key("DA"), written(&l));
        }
        // the field itself: for a place that is not seen, and for a program that asks it alone
        let at = chain.0.iter().position(|(n, _)| *n == f.of).ok_or(Refused::OtherFile)?;
        if !clean.is(f.of) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let node = &mut chain.0[at].1;
        node.insert(key("DA"), written(&l));
        // the letters said in another way
        for k in ["DS", "RV"] {
            node.remove(&key(k));
        }
        let drawn = out.add(Object::Stream(look(doc, &form, &chain, &f.kind, l.size, f.align, &f.value)))?;
        chain.0[0].1.insert(key("AP"), Object::Dict(Dict::from([(key("N"), drawn)])));
        for (num, d) in chain.0.drain(..=at) {
            out.changed.insert(num, Object::Dict(d));
        }
        restyled.push((page, f, l));
    }

    // each new one is called what it asks, and no two the same; a dot would make a name two
    let mut full: Vec<String> = vec![];
    // the buttons that are one field: its number among the objects, and their answers
    let mut groups: BTreeMap<String, (u32, Vec<&str>)> = BTreeMap::new();
    for (i, m) in on.iter().enumerate() {
        if let Making::One(_) = m.kind {
            if let Some(first) = on[..i].iter().position(|o| matches!(o.kind, Making::One(_)) && o.name == m.name) {
                full.push(full[first].clone());
                continue;
            }
        }
        let plain: String = m.name.chars().map(|c| if c == '.' || c.is_control() { ' ' } else { c }).collect();
        let plain = Some(plain.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty()).ok_or(Refused::TooMuch)?;
        let own = (1..).map(|n| if n == 1 { plain.clone() } else { format!("{plain} {n}") }).find(|n| !names.contains(n)).ok_or(Refused::TooMuch)?;
        names.insert(own.clone());
        full.push(own);
    }
    let (mut fields, mut sums) = (vec![], vec![]);
    let mut kids: BTreeMap<u32, Vec<Object>> = BTreeMap::new();
    for (m, own) in on.iter().zip(&full) {
        let page = pages.get(m.page).ok_or(Refused::OtherFile)?;
        let [l, t, r, b] = m.bounds;
        let (w, h) = page.size();
        if !m.bounds.iter().all(|v| v.is_finite()) || m.name.chars().count() > MOST_TEXT {
            return Err(Refused::TooMuch);
        }
        if l < -0.01 || t < -0.01 || r > w + 0.01 || b > h + 0.01 || r - l < LEAST_FIELD || b - t < LEAST_FIELD {
            return Err(Refused::OffPage);
        }
        let (a, c) = (from_view(page, l, t), from_view(page, r, b));
        let mut look_of = Dict::from([(key("BC"), reals(&[0.55]))]);
        if page.rotate != 0 {
            look_of.insert(key("R"), Object::Int(i64::from(page.rotate)));
        }
        let mut d = Dict::from([
            (key("Type"), name("Annot")), (key("Subtype"), name("Widget")), (key("F"), Object::Int(4)), (key("P"), Object::Ref(page.id)),
            (key("Rect"), reals(&[a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])),
            (key("MK"), Object::Dict(look_of)), (key("T"), said(own)), (key("TU"), said(&m.name)),
        ]);
        let mut ff = if m.required { NEEDED } else { 0 };
        let letters = |usual: f64| written(&m.letters.unwrap_or(Letters { face: Face::Sans, size: usual, color: [0; 3] }));
        match &m.kind {
            Making::Text { lines } => {
                ff |= if *lines { LINES } else { 0 };
                d.extend([(key("FT"), name("Tx")), (key("DA"), letters(if *lines { 11.0 } else { 0.0 }))]);
            }
            Making::Tick => {
                d.extend([(key("FT"), name("Btn")), (key("AS"), name("Off"))]);
                let (yes, no) = (out.add(Object::Stream(ticked(doc, &d, true)))?, out.add(Object::Stream(ticked(doc, &d, false)))?);
                let states = Dict::from([(key("Yes"), yes), (key("Off"), no)]);
                d.insert(key("AP"), Object::Dict(Dict::from([(key("N"), Object::Dict(states))])));
            }
            Making::One(answer) => {
                let state = answer.trim();
                // "Off" is what none of them is called
                if state.is_empty() || state == "Off" || state.len() > MOST_NAME {
                    return Err(Refused::TooMuch);
                }
                let group = match groups.entry(own.clone()) {
                    std::collections::btree_map::Entry::Occupied(g) => g.into_mut(),
                    std::collections::btree_map::Entry::Vacant(g) => {
                        // its place is taken now, as each button names it, and what it is comes once all are known
                        let of = out.add(Object::Null)?;
                        let num = of.as_ref().ok_or(Refused::OtherFile)?.num;
                        fields.push(of);
                        g.insert((num, vec![]))
                    }
                };
                if group.1.contains(&state) {
                    return Err(Refused::OtherFile);
                }
                group.1.push(state);
                d.remove(&key("T"));
                d.extend([(key("Parent"), Object::Ref(ObjId::new(group.0, 0))), (key("AS"), name("Off"))]);
                let (yes, no) = (out.add(Object::Stream(rounded(doc, &d, true)))?, out.add(Object::Stream(rounded(doc, &d, false)))?);
                let states = Dict::from([(Name::new(state), yes), (key("Off"), no)]);
                d.insert(key("AP"), Object::Dict(Dict::from([(key("N"), Object::Dict(states))])));
                // a dot, for a program that draws them anew
                if let Some(Object::Dict(mk)) = d.get_mut(&key("MK")) {
                    mk.insert(key("CA"), said("l"));
                }
            }
            Making::Choice(options) => {
                if options.is_empty() || options.len() > MOST || options.iter().any(|o| o.trim().is_empty() || o.chars().count() > MOST_TEXT) {
                    return Err(Refused::TooMuch);
                }
                ff |= COMBO;
                d.extend([(key("FT"), name("Ch")), (key("DA"), letters(0.0)), (key("Opt"), Object::Array(options.iter().map(|o| said(o)).collect()))]);
            }
            Making::Total(of) => {
                ff |= LOCKED;
                let of: Option<Vec<String>> = of.iter().map(|o| match o { Of::There(n) => called.get(n).cloned(), Of::New(i) => full.get(*i).cloned() }).collect();
                let of = of.filter(|of| !of.is_empty()).ok_or(Refused::OtherFile)?;
                let js = Dict::from([(key("S"), name("JavaScript")), (key("JS"), said(&script(&Total { how: How::Sum, of })))]);
                d.extend([(key("FT"), name("Tx")), (key("DA"), letters(0.0)), (key("Q"), Object::Int(2)), (key("AA"), Object::Dict(Dict::from([(key("C"), Object::Dict(js))])))]);
            }
        }
        // a button's flags are its field's
        if ff != 0 && !matches!(m.kind, Making::One(_)) {
            d.insert(key("Ff"), Object::Int(ff));
        }
        if !matches!(m.kind, Making::Tick | Making::One(_)) {
            let kind = Kind::Text { lines: false, most: None, comb: false };
            d.insert(key("AP"), Object::Dict(Dict::from([(key("N"), out.add(Object::Stream(look(doc, &form, &Chain(vec![(0, d.clone())]), &kind, 0.0, 0, "")))?)])));
        }
        let made = out.add(Object::Dict(d))?;
        if matches!(m.kind, Making::Total(_)) {
            sums.push(made.clone());
        }
        lists.entry(m.page).or_insert_with(|| annotations(doc, page)).push(made.clone());
        match groups.get(own) {
            Some((num, _)) if matches!(m.kind, Making::One(_)) => kids.entry(*num).or_default().push(made),
            _ => fields.push(made),
        }
    }
    for (own, (num, _)) in &groups {
        let of: Vec<&Made> = on.iter().zip(&full).filter(|(_, n)| *n == own).map(|(m, _)| m).collect();
        let ff = RADIO | if of.iter().any(|m| m.required) { NEEDED } else { 0 };
        out.changed.insert(*num, Object::Dict(Dict::from([
            (key("FT"), name("Btn")), (key("Ff"), Object::Int(ff)), (key("T"), said(own)), (key("TU"), said(&of[0].name)),
            (key("Kids"), Object::Array(kids.remove(num).unwrap_or_default())),
        ])));
    }

    for (i, list) in lists {
        let page = &pages[i];
        let held = page.dict.get(&key("Annots"));
        let whole = match held {
            None | Some(Object::Array(_) | Object::Null) => true,
            Some(Object::Ref(r)) => clean.is(r.num) && matches!(&*doc.resolve(&Object::Ref(*r)), Object::Array(_)),
            Some(_) => false,
        };
        if !whole || !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut d = dict_of(doc, page.id)?;
        d.insert(key("Annots"), Object::Array(list));
        out.changed.insert(page.id.num, Object::Dict(d));
    }

    // a field that has others under it loses those that went
    let gone = |o: &Object| o.as_ref().is_some_and(|r| dead.contains(&r.num));
    let list = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|a| a.as_array().map(<[Object]>::to_vec)).unwrap_or_default();
    for of in &off {
        let up = dict_of(doc, ObjId::new(*of, 0)).ok().and_then(|d| d.get(&key("Parent")).and_then(Object::as_ref));
        let Some(up) = up.filter(|u| !dead.contains(&u.num)) else { continue };
        if !clean.is(up.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut d = match out.changed.get(&up.num) { Some(Object::Dict(d)) => d.clone(), _ => dict_of(doc, up)? };
        let kids = list(&d, "Kids").into_iter().filter(|k| !gone(k)).collect();
        d.insert(key("Kids"), Object::Array(kids));
        out.changed.insert(up.num, Object::Dict(d));
    }
    let mut all: Vec<Object> = list(&form, "Fields").into_iter().filter(|f| !gone(f)).collect();
    all.extend(fields);
    form.insert(key("Fields"), Object::Array(all));
    let mut order: Vec<Object> = list(&form, "CO").into_iter().filter(|f| !gone(f)).collect();
    order.extend(sums);
    if order.is_empty() { form.remove(&key("CO")); } else { form.insert(key("CO"), Object::Array(order)); }
    form.entry(key("DA")).or_insert_with(|| said("/Helv 0 Tf 0 g"));
    // the form once more in XML, which would not have them
    form.remove(&key("XFA"));

    let catalog = dict_of(doc, root)?;
    let (at, d) = match catalog.get(&key("AcroForm")).and_then(Object::as_ref) {
        Some(r) => (r.num, form),
        None => {
            let mut catalog = catalog;
            catalog.insert(key("AcroForm"), Object::Dict(form));
            (root.num, catalog)
        }
    };
    if !clean.is(at) {
        return Err(Refused::Damaged("an object to change was not read whole"));
    }
    out.changed.insert(at, Object::Dict(d));
    let new = finish(doc, &pages, out, words_went, dead, cancel)?;
    if !restyled.is_empty() {
        let (_, pages) = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?;
        // by its place: a file written anew has other numbers
        let mut got: BTreeMap<usize, Vec<Field>> = BTreeMap::new();
        for (page, was, l) in restyled {
            let there = got.entry(page).or_insert_with(|| pages.get(page).map(|p| fields_of(&new, p)).unwrap_or_default());
            let is = there.iter().find(|f| f.bounds == was.bounds && f.name == was.name);
            if !is.is_some_and(|f| f.face == l.face && (f.size - l.size).abs() < 0.01 && f.color == l.color && f.value == was.value && f.kind == was.kind) {
                return Err(Refused::ReadBack("its form"));
            }
        }
    }
    Ok(new)
}
