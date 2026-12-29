//! Filling in a form (12.7): what its fields are, and values put in, each with
//! how it looks. No script of the form is run, so what other programs would
//! work out or check is not.
use crate::append::{may_append, Clean};
use crate::arrange::whole_tree;
use crate::lines::{code, lines_in, Face, PITCH, RISE};
use crate::retype::standard;
use crate::marks::{annotations, dressed, finish, form, key, numbers, reals, said, text, to_view, Bounds, Out, MOST, MOST_TEXT, UPRIGHT};
use crate::totals::{digits, total, worked, Digits, Total};
use crate::Refused;
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Dict, Document, Name, Object, Page, Stream};
use std::collections::{BTreeMap, BTreeSet, HashSet};

// Ff, the bits counted from 0 (tables 221, 226, 228, 230)
pub(crate) const LOCKED: i64 = 1;
pub(crate) const NEEDED: i64 = 1 << 1;
pub(crate) const LINES: i64 = 1 << 12;
const PASSWORD: i64 = 1 << 13;
pub(crate) const RADIO: i64 = 1 << 15;
pub(crate) const PUSH: i64 = 1 << 16;
pub(crate) const COMBO: i64 = 1 << 17;
const TYPED: i64 = 1 << 18;
const FILE: i64 = 1 << 20;
const COMB: i64 = 1 << 24;

/// One place on a page where a field is filled in
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// the field's object: the same for every place of one field
    pub of: u32,
    /// what it is called, for the person
    pub name: String,
    /// on the page as shown
    pub bounds: Bounds,
    pub kind: Kind,
    /// the words, the option's value, or the state that is on; "" for none
    pub value: String,
    /// whether the file says how it looks; without, no picture of the page has its value
    pub drawn: bool,
    pub locked: bool,
    pub required: bool,
    /// how large the letters are; 0 for as large as fits
    pub size: f64,
    pub color: [u8; 3],
    pub face: Face,
    /// 0 left, 1 middle, 2 right
    pub align: u8,
    /// what it works out by itself from others
    pub total: Option<Total>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// `most` letters, each in a box of its own with `comb`
    Text { lines: bool, most: Option<usize>, comb: bool },
    /// on when the field's value is `state`; with `one`, one of several
    Tick { state: String, one: bool },
    /// options as (value, what is shown); with `typed`, or words of the
    /// person's own; with `list`, all are to be seen
    Choice { options: Vec<(String, String)>, typed: bool, list: bool },
}

// a widget and the fields above it, nearest first
pub(crate) struct Chain(pub(crate) Vec<(u32, Dict)>);

impl Chain {
    pub(crate) fn of(doc: &Document, widget: &Object) -> Option<Chain> {
        let mut out = vec![];
        let mut next = widget.as_ref();
        while let Some(id) = next {
            // deeper than any form is, or in a ring
            if out.len() == 32 {
                return None;
            }
            let d = doc.get(id).ok()?.as_dict()?.clone();
            next = d.get(&key("Parent")).and_then(Object::as_ref);
            out.push((id.num, d));
        }
        (!out.is_empty()).then_some(Chain(out))
    }
    pub(crate) fn get(&self, doc: &Document, k: &str) -> Option<Object> {
        self.0.iter().find_map(|(_, d)| doc.dict_get(d, k)).map(|o| (*o).clone())
    }
    /// its whole name (12.7.3.2), by which a script calls it
    pub(crate) fn full(&self, doc: &Document) -> String {
        let parts: Vec<String> = self.0.iter().rev().map(|(_, d)| text(doc, d, "T")).filter(|t| !t.is_empty()).collect();
        parts.join(".")
    }
    // the script for `k`: "C" what it works out, "F" how it is written
    fn script(&self, doc: &Document, k: &str) -> Option<String> {
        let aa = self.get(doc, "AA")?;
        let action = doc.dict_get(aa.as_dict()?, k)?;
        let js = doc.dict_get(action.as_dict()?, "JS")?;
        match &*js {
            Object::Stream(_) => doc.stream_data(&js, &Cancel::new()).ok().filter(|d| d.len() <= MOST_TEXT * 4).map(|d| commonty_pdf::text_string(&d)),
            _ => Some(text(doc, action.as_dict()?, "JS")),
        }
    }
    pub(crate) fn int(&self, doc: &Document, k: &str) -> i64 {
        self.get(doc, k).and_then(|o| o.as_i64()).unwrap_or(0)
    }
    // how its letters are written
    fn dress(&self, doc: &Document, form: &Dict) -> String {
        Some(self.text(doc, "DA")).filter(|s| !s.is_empty()).unwrap_or_else(|| text(doc, form, "DA"))
    }
    fn text(&self, doc: &Document, k: &str) -> String {
        self.0.iter().find(|(_, d)| doc.dict_get(d, k).is_some()).map(|(_, d)| text(doc, d, k)).unwrap_or_default()
    }
}

// the font a field names last, by what the form's own list says it is
fn face_of(doc: &Document, form: &Dict, da: &str) -> Face {
    let words: Vec<&str> = da.split_ascii_whitespace().take(1000).collect();
    let named = words.iter().rposition(|w| *w == "Tf").and_then(|i| words.get(i.checked_sub(2)?)?.strip_prefix('/'));
    let base = named.and_then(|n| {
        let fonts = doc.dict_get(doc.dict_get(form, "DR")?.as_dict()?, "Font")?;
        let font = doc.dict_get(fonts.as_dict()?, n)?;
        Some(called(doc.dict_get(font.as_dict()?, "BaseFont")?.as_name()?))
    });
    base.map_or(Face::Sans, |b| Face::of(&b))
}

pub(crate) fn acro(doc: &Document) -> Option<Dict> {
    doc.dict_get(doc.get(doc.root()?).ok()?.as_dict()?, "AcroForm")?.as_dict().cloned()
}

pub(crate) fn read(doc: &Document, layers: &Layers, form: &Dict, page: &Page, widget: &Object) -> Option<(Chain, Field)> {
    let chain = Chain::of(doc, widget)?;
    let own = &chain.0[0].1;
    let is = |d: &Dict, k: &str, v: &str| doc.dict_get(d, k).is_some_and(|s| s.as_name().is_some_and(|s| s == v));
    // hidden, or not for the screen
    if !is(own, "Subtype", "Widget") || doc.dict_get(own, "F").and_then(|f| f.as_i64()).unwrap_or(0) & (2 | 32) != 0 || layers.hides(doc, own.get(&key("OC"))) {
        return None;
    }
    let (of, node) = chain.0.iter().find(|(_, d)| d.contains_key(&key("T")))?;
    let ff = chain.int(doc, "Ff");
    let value = || chain.text(doc, "V");
    let (kind, value) = match chain.get(doc, "FT")?.as_name()?.as_str()? {
        // a password is not to be kept in the file, and a file's name is not one here
        "Tx" if ff & (PASSWORD | FILE) == 0 => {
            let most = usize::try_from(chain.int(doc, "MaxLen")).ok().filter(|m| *m > 0);
            let lines = ff & LINES != 0;
            (Kind::Text { lines, most, comb: ff & COMB != 0 && !lines && most.is_some_and(|m| m <= 1000) }, value())
        }
        "Btn" if ff & PUSH == 0 => {
            let one = ff & RADIO != 0;
            let state = match on_state(doc, own) {
                Some(s) => called(&s),
                // which of several it is cannot be told
                None if one => return None,
                None => "Yes".into(),
            };
            let named = |o: Option<Object>| o.and_then(|o| o.as_name().map(called)).filter(|n| n != "Off");
            let value = named(chain.get(doc, "V")).or_else(|| named(own.get(&key("AS")).cloned())).unwrap_or_default();
            (Kind::Tick { state, one }, value)
        }
        "Ch" => {
            let opt = chain.get(doc, "Opt");
            let one = |o: &Object| {
                let o = doc.resolve(o);
                matches!(&*o, Object::String(_)).then(|| text(doc, &Dict::from([(key("V"), (*o).clone())]), "V"))
            };
            let options = opt.as_ref().and_then(Object::as_array).unwrap_or_default().iter().take(MOST).filter_map(|o| {
                let o = doc.resolve(o);
                match o.as_array() {
                    Some([value, shown, ..]) => Some((one(value)?, one(shown)?)),
                    _ => one(&o).map(|s| (s.clone(), s)),
                }
            }).collect();
            // several picked at once: the first
            let value = match chain.get(doc, "V") {
                Some(Object::Array(a)) => a.first().and_then(one).unwrap_or_default(),
                _ => value(),
            };
            let combo = ff & COMBO != 0;
            (Kind::Choice { options, typed: combo && ff & TYPED != 0, list: !combo }, value)
        }
        _ => return None,
    };
    let [l, b, r, t] = numbers(doc, own, "Rect")[..] else { return None };
    let bounds = to_view(page, [l, b, r, t]);
    if bounds[2] - bounds[0] < 1.0 || bounds[3] - bounds[1] < 1.0 {
        return None;
    }
    let said = ["TU", "T"].map(|k| text(doc, node, k)).into_iter().find(|s| !s.trim().is_empty()).unwrap_or_default();
    let da = chain.dress(doc, form);
    let (size, color) = dressed(&da);
    let align = chain.get(doc, "Q").or_else(|| form.get(&key("Q")).cloned()).and_then(|q| q.as_i64()).unwrap_or(0);
    let total = matches!(kind, Kind::Text { .. }).then(|| chain.script(doc, "C")).flatten().and_then(|s| total(&s));
    let field = Field { total, of: *of, name: said, bounds, kind, drawn: doc.dict_get(own, "AP").is_some() || value.is_empty(), value, locked: ff & LOCKED != 0, required: ff & NEEDED != 0, size, color, face: face_of(doc, form, &da), align: align.clamp(0, 2) as u8 };
    Some((chain, field))
}

// the state a tick box has when it is on: the one of its looks that is not Off
fn on_state(doc: &Document, widget: &Dict) -> Option<Name> {
    let ap = doc.dict_get(widget, "AP")?;
    let n = doc.dict_get(ap.as_dict()?, "N")?;
    let Object::Dict(states) = &*n else { return None };
    states.keys().find(|k| **k != *"Off").cloned()
}

// a state's name as text, whatever its bytes
fn called(n: &Name) -> String {
    n.as_str().map_or_else(|| n.0.iter().map(|b| char::from(*b)).collect(), str::to_string)
}

/// The places on a page where a form is filled in
pub fn fields(doc: &Document, page: &Page) -> Vec<Field> {
    let Some(form) = acro(doc) else { return vec![] };
    let layers = Layers::of(doc);
    annotations(doc, page).iter().take(MOST).filter_map(|w| read(doc, &layers, &form, page, w)).map(|(_, f)| f).collect()
}

/// Whether there is a form at all, asked before its fields are read
pub fn has_form(doc: &Document) -> bool {
    acro(doc).is_some_and(|f| doc.dict_get(&f, "Fields").is_some_and(|c| c.as_array().is_some_and(|c| !c.is_empty())))
}

/// Whether the form would work something out in a way that is not known here
pub fn has_sums(doc: &Document) -> bool {
    order(doc).iter().any(|w| Chain::of(doc, w).and_then(|c| c.script(doc, "C")).is_none_or(|s| total(&s).is_none()))
}

// the fields that work something out, in the order they do
fn order(doc: &Document) -> Vec<Object> {
    acro(doc).and_then(|f| doc.dict_get(&f, "CO")?.as_array().map(<[Object]>::to_vec)).unwrap_or_default().into_iter().take(MOST).collect()
}

type Places = BTreeMap<u32, Vec<(Chain, Field)>>;

// every field of the form with its places
fn places(doc: &Document, form: &Dict, pages: &[Page], cancel: &Cancel) -> Result<Places, Refused> {
    let layers = Layers::of(doc);
    let mut out = Places::new();
    for page in pages {
        cancel.check()?;
        for w in annotations(doc, page).iter().take(MOST) {
            if let Some((chain, f)) = read(doc, &layers, form, page, w) {
                out.entry(f.of).or_default().push((chain, f));
            }
        }
    }
    Ok(out)
}

// what the totals come to with `to` filled in; one's total may count in the next
fn work_out(doc: &Document, places: &Places, to: &mut BTreeMap<u32, String>) {
    let co: Vec<u32> = order(doc).iter().filter_map(Object::as_ref).map(|r| r.num).collect();
    let mut all: Vec<(u32, &Total, Option<Digits>)> = places.iter().filter_map(|(of, p)| Some((*of, p[0].1.total.as_ref()?, p[0].0.script(doc, "F").and_then(|s| digits(&s))))).collect();
    if all.is_empty() {
        return;
    }
    all.sort_by_key(|(of, ..)| co.iter().position(|c| c == of).unwrap_or(usize::MAX));
    let names: Vec<(u32, String)> = places.iter().map(|(of, p)| (*of, p[0].0.full(doc))).collect();
    for (of, t, digits) in all {
        let counts = |name: &str| t.of.iter().any(|n| name.strip_prefix(n.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')));
        let values: Vec<String> = names.iter().filter(|(n, name)| *n != of && counts(name)).map(|(n, _)| to.get(n).cloned().unwrap_or_else(|| places[n][0].1.value.clone())).collect();
        let is = worked(t, &values, digits);
        let first = &places[&of][0].1;
        // one longer than its box takes stays as it was
        let fits = !matches!(first.kind, Kind::Text { most: Some(most), .. } if is.chars().count() > most);
        if is != first.value && fits { to.insert(of, is); } else { to.remove(&of); }
    }
}

/// What the form's totals come to once `values` are filled in, where that is not what they say: (`Field::of`, value)
pub fn totals(doc: &Document, values: &[(u32, String)], cancel: &Cancel) -> Result<Vec<(u32, String)>, Refused> {
    let Some(form) = acro(doc) else { return Ok(vec![]) };
    let places = places(doc, &form, &doc.pages(cancel)?, cancel)?;
    let mut to: BTreeMap<u32, String> = values.iter().cloned().collect();
    work_out(doc, &places, &mut to);
    Ok(to.into_iter().filter(|(of, _)| places.get(of).is_some_and(|p| p[0].1.total.is_some())).collect())
}

/// `doc` with values put into fields, by their object (`Field::of`), read back.
/// As with marks: after the file's own bytes, or anew where words were taken out
pub fn fill(doc: &Document, values: &[(u32, String)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    if values.is_empty() {
        return Err(Refused::Unchanged);
    }
    if values.len() > MOST {
        return Err(Refused::TooMuch);
    }
    let form = acro(doc).ok_or(Refused::OtherFile)?;
    let places = places(doc, &form, &pages, cancel)?;
    let mut to: BTreeMap<u32, String> = values.iter().cloned().collect();
    work_out(doc, &places, &mut to);
    let mut words_went = false;
    let mut edits: BTreeMap<u32, Dict> = BTreeMap::new();
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    for (of, value) in &to {
        let places = places.get(of).ok_or(Refused::OtherFile)?;
        may_be(places, value)?;
        let first = &places[0].1;
        let tick = matches!(first.kind, Kind::Tick { .. });
        words_went |= !tick && !first.value.is_empty() && first.value != *value;
        let mut v = if tick { Object::Name(key("Off")) } else { said(value) };
        for (chain, f) in places {
            let (num, own) = &chain.0[0];
            let own = edits.entry(*num).or_insert_with(|| own.clone());
            if let Kind::Tick { state, .. } = &f.kind {
                let named = on_state(doc, own).unwrap_or_else(|| Name::new(state));
                if on_state(doc, own).is_none() {
                    let (on, off) = (out.add(Object::Stream(ticked(doc, own, true)))?, out.add(Object::Stream(ticked(doc, own, false)))?);
                    let states = Dict::from([(named.clone(), on), (key("Off"), off)]);
                    own.insert(key("AP"), Object::Dict(Dict::from([(key("N"), Object::Dict(states))])));
                }
                if state == value {
                    v = Object::Name(named.clone());
                }
                own.insert(key("AS"), Object::Name(if state == value { named } else { key("Off") }));
            } else {
                let look = look(doc, &form, chain, &f.kind, f.size, f.align, value);
                own.insert(key("AP"), Object::Dict(Dict::from([(key("N"), out.add(Object::Stream(look))?)])));
            }
        }
        let node = places[0].0 .0.iter().find(|(n, _)| n == of).map(|(_, d)| d.clone()).ok_or(Refused::OtherFile)?;
        let node = edits.entry(*of).or_insert(node);
        node.insert(key("V"), v);
        // the same said in another way
        for k in ["RV", "I"] {
            node.remove(&key(k));
        }
    }
    // the form once more in XML, which would still say what it said
    if form.contains_key(&key("XFA")) {
        let root = doc.root().ok_or(Refused::OtherFile)?;
        let mut catalog = doc.get(root)?.as_dict().cloned().ok_or(Refused::OtherFile)?;
        let mut form = form.clone();
        form.remove(&key("XFA"));
        match catalog.get(&key("AcroForm")).and_then(Object::as_ref) {
            Some(r) => { edits.insert(r.num, form); }
            None => {
                catalog.insert(key("AcroForm"), Object::Dict(form));
                edits.insert(root.num, catalog);
            }
        }
    }
    let mut clean = Clean::new(doc, cancel);
    for (num, d) in edits {
        if !clean.is(num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        out.changed.insert(num, Object::Dict(d));
    }
    finish(doc, &pages, out, words_went, HashSet::new(), cancel)
}

fn may_be(places: &[(Chain, Field)], value: &str) -> Result<(), Refused> {
    // a total is locked for the person alone
    if places.iter().any(|(_, f)| f.locked && f.total.is_none()) {
        return Err(Refused::OtherFile);
    }
    let written = |lines: bool| match value.chars().find(|c| code(*c).is_none() && !(lines && *c == '\n')) {
        Some(c) => Err(Refused::Letter(c)),
        None => Ok(()),
    };
    match &places[0].1.kind {
        Kind::Text { lines, most, .. } => {
            if value.chars().count() > most.unwrap_or(MOST_TEXT).min(MOST_TEXT) {
                return Err(Refused::TooMuch);
            }
            written(*lines)
        }
        Kind::Tick { .. } => {
            let states: BTreeSet<&str> = places.iter().filter_map(|(_, f)| match &f.kind { Kind::Tick { state, .. } => Some(state.as_str()), _ => None }).collect();
            if value.is_empty() || states.contains(value) { Ok(()) } else { Err(Refused::OtherFile) }
        }
        Kind::Choice { options, typed, .. } => match options.iter().find(|o| o.0 == value) {
            _ if value.is_empty() => Ok(()),
            Some((_, shown)) => shown.chars().find(|c| code(*c).is_none()).map_or(Ok(()), |c| Err(Refused::Letter(c))),
            None if *typed && value.chars().count() <= MOST_TEXT => written(false),
            None => Err(Refused::OtherFile),
        },
    }
}

// whether its answer can be written anew: every letter of it, as it is shown
pub(crate) fn writable(f: &Field) -> Result<(), Refused> {
    let shown = |v: &str| v.chars().find(|c| code(*c).is_none() && *c != '\n').map_or(Ok(()), |c| Err(Refused::Letter(c)));
    match &f.kind {
        Kind::Choice { options, list: true, .. } => options.iter().try_for_each(|(_, o)| shown(o)),
        Kind::Choice { options, .. } => shown(options.iter().find(|o| o.0 == f.value).map_or(&f.value, |o| &o.1)),
        _ => shown(&f.value),
    }
}

// the box a widget is drawn in: its size upright, its turn, how thick its
// border is, and what is drawn behind the value
fn boxed(doc: &Document, widget: &Dict) -> (f64, f64, [f64; 6], f64, String) {
    let r = numbers(doc, widget, "Rect");
    let (w, h) = ((r[2] - r[0]).abs(), (r[3] - r[1]).abs());
    let mk = doc.dict_get(widget, "MK").and_then(|m| m.as_dict().cloned()).unwrap_or_default();
    let turn = doc.dict_get(&mk, "R").and_then(|r| r.as_i64()).unwrap_or(0).rem_euclid(360) / 90;
    let (w, h) = if turn % 2 == 1 { (h, w) } else { (w, h) };
    let paint = |k: &str| match numbers(doc, &mk, k).iter().map(|x| x.clamp(0.0, 1.0)).collect::<Vec<_>>()[..] {
        [g] => Some([g; 3]),
        [r, g, b] => Some([r, g, b]),
        [c, m, y, k] => Some([c, m, y].map(|x| (1.0 - x) * (1.0 - k))),
        _ => None,
    };
    let mut behind = String::new();
    if let Some([r, g, b]) = paint("BG") {
        behind += &format!("{r:.3} {g:.3} {b:.3} rg 0 0 {w:.2} {h:.2} re f\n");
    }
    let mut edge = 0.0;
    if let Some([r, g, b]) = paint("BC") {
        let style = doc.dict_get(widget, "BS").and_then(|s| s.as_dict().cloned()).unwrap_or_default();
        edge = doc.dict_get(&style, "W").and_then(|w| w.as_f64()).filter(|w| w.is_finite()).unwrap_or(1.0).clamp(0.0, w.min(h) / 4.0);
        if edge > 0.0 {
            behind += &format!("{r:.3} {g:.3} {b:.3} RG {edge:.2} w ");
            behind += &if doc.dict_get(&style, "S").is_some_and(|s| s.as_name().is_some_and(|s| s == "U")) {
                format!("0 {:.2} m {w:.2} {0:.2} l S\n", edge / 2.0)
            } else {
                format!("{0:.2} {0:.2} {1:.2} {2:.2} re S\n", edge / 2.0, w - edge, h - edge)
            };
        }
    }
    (w, h, UPRIGHT[turn as usize], edge, behind)
}

// a tick box whose file does not say how it looks: a cross, or nothing
pub(crate) fn ticked(doc: &Document, widget: &Dict, on: bool) -> Stream {
    let (w, h, turn, edge, mut look) = boxed(doc, widget);
    if on {
        let (x, y) = (edge + w * 0.2, edge + h * 0.2);
        look += &format!("0 0 0 RG {:.2} w 1 J {x:.2} {y:.2} m {:.2} {:.2} l {x:.2} {:.2} m {:.2} {y:.2} l S\n", (w.min(h) * 0.1).max(0.5), w - x, h - y, h - y, w - x);
    }
    form(look, &[0.0, 0.0, w, h], Dict::from([(key("Matrix"), reals(&turn))]))
}

// a round button, of which one of several is on: with a dot, or without
pub(crate) fn rounded(doc: &Document, widget: &Dict, on: bool) -> Stream {
    let (w, h, turn, ..) = boxed(doc, widget);
    let circle = |r: f64| {
        let (x, y, k) = (w / 2.0, h / 2.0, r * 0.5523);
        let part = |[a, b, c, d, e, f]: [f64; 6]| format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", x + a, y + b, x + c, y + d, x + e, y + f);
        format!("{:.2} {y:.2} m ", x + r) + &[[r, k, k, r, 0.0, r], [-k, r, -r, k, -r, 0.0], [-r, -k, -k, -r, 0.0, -r], [k, -r, r, -k, r, 0.0]].map(part).concat()
    };
    let r = w.min(h) / 2.0;
    let mut look = format!("0.55 G 1 w {}h S\n", circle(r - 0.5));
    if on {
        look += &format!("0 g {}h f\n", circle(r * 0.5));
    }
    form(look, &[0.0, 0.0, w, h], Dict::from([(key("Matrix"), reals(&turn))]))
}

// how a field looks with this value
pub(crate) fn look(doc: &Document, acro: &Dict, chain: &Chain, kind: &Kind, given: f64, align: u8, value: &str) -> Stream {
    let (w, h, turn, edge, mut look) = boxed(doc, &chain.0[0].1);
    let da = chain.dress(doc, acro);
    let face = face_of(doc, acro, &da);
    let rgb = dressed(&da).1.map(|c| f64::from(c) / 255.0);
    let pad = edge + 2.0;
    let room = (w - 2.0 * pad).max(1.0);
    let (many, list) = (matches!(kind, Kind::Text { lines: true, .. }), matches!(kind, Kind::Choice { list: true, .. }));
    let mut size = if given > 0.0 { given } else if many || list { 12.0 } else { ((h - 2.0 * edge) / 1.35).clamp(4.0, 24.0) };
    // the lines, each with whether it is the one picked
    let mut rows: Vec<(String, bool)> = match kind {
        Kind::Choice { options, list: true, .. } => {
            let fit = ((h - 2.0 * edge) / (size * PITCH)).max(1.0) as usize;
            let at = options.iter().position(|o| !value.is_empty() && o.0 == value);
            let first = usize::try_from(chain.int(doc, "TI")).unwrap_or(0).min(options.len().saturating_sub(1));
            let first = at.filter(|at| *at < first || *at >= first + fit).unwrap_or(first);
            options.iter().enumerate().skip(first).take(fit + 1).map(|(i, o)| (o.1.clone(), Some(i) == at)).collect()
        }
        Kind::Choice { options, .. } => vec![(options.iter().find(|o| o.0 == value).map_or(value, |o| &o.1).to_string(), false)],
        Kind::Text { lines: true, .. } => lines_in(face, value, size, room).into_iter().map(|l| (l, false)).collect(),
        _ => vec![(value.to_string(), false)],
    };
    let comb = match kind { Kind::Text { comb: true, most: Some(most), .. } => Some(w / *most as f64), _ => None };
    if given <= 0.0 && !list {
        // as large as fits, down to 4
        while size > 4.0 && if many { rows.len() as f64 * size * PITCH > h - 2.0 * pad } else { comb.map_or(face.width(value, size) > room, |c| size > c * 1.3) } {
            size = (size - 0.5).max(4.0);
            if many {
                rows = lines_in(face, value, size, room).into_iter().map(|l| (l, false)).collect();
            }
        }
    }
    let top = if many || list { h - pad } else { (h + size * PITCH) / 2.0 };
    let foot = |i: usize| top - size * (RISE + i as f64 * PITCH);
    for (i, _) in rows.iter().enumerate().filter(|(_, r)| r.1) {
        look += &format!("0.6 0.75 0.85 rg {edge:.2} {:.2} {:.2} {:.2} re f\n", top - size * PITCH * (i + 1) as f64, w - 2.0 * edge, size * PITCH);
    }
    look += &format!("/Tx BMC q {edge:.2} {edge:.2} {:.2} {:.2} re W n BT {:.3} {:.3} {:.3} rg /{} {size:.2} Tf\n", w - 2.0 * edge, h - 2.0 * edge, rgb[0], rgb[1], rgb[2], face.key());
    let mut put = |x: f64, y: f64, s: &str| {
        let hex: String = s.chars().filter_map(code).map(|b| format!("{b:02x}")).collect();
        look += &format!("1 0 0 1 {x:.2} {y:.2} Tm <{hex}> Tj\n");
    };
    for (i, (row, _)) in rows.iter().enumerate().filter(|(_, r)| !r.0.is_empty()) {
        if let Some(cell) = comb {
            for (k, c) in row.chars().enumerate() {
                let c = c.to_string();
                put(cell * (k as f64 + 0.5) - face.width(&c, size) / 2.0, foot(i), &c);
            }
            continue;
        }
        let left = room - face.width(row, size);
        put(pad + [0.0, left / 2.0, left][usize::from(align)], foot(i), row);
    }
    look += "ET Q EMC\n";
    let fonts = Dict::from([(key("Font"), Object::Dict(Dict::from([(key(face.key()), Object::Dict(standard(face.base())))])))]);
    form(look, &[0.0, 0.0, w, h], Dict::from([(key("Matrix"), reals(&turn)), (key("Resources"), Object::Dict(fonts))]))
}
