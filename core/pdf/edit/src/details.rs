//! What a file says of itself (14.3): its title and author, changed; and a copy without what it carries unseen: who made
//! it and with what, files attached to it, and scripts.
use crate::append::may_append;
use crate::arrange::{dict_of, whole_tree};
use crate::lock::{same, whole};
use crate::marks::{finish, key, said, Out};
use crate::rewrite::{file, may_delete, Plan};
use crate::Refused;
use commonty_pdf::{text_string, Cancel, Dict, Document, ObjId, Object};
use std::collections::{BTreeMap, HashSet};

/// The letters of one of the four that a person types
pub const MOST_SAID: usize = 1_000;
const SAID: [&str; 4] = ["Title", "Author", "Subject", "Keywords"];
// what an action does that is more than going to a place or an address
const ACTS: [&str; 9] = ["JavaScript", "Launch", "SubmitForm", "ImportData", "ResetForm", "Rendition", "RichMediaExecute", "GoToE", "GoToR"];
const DEPTH: usize = 100;

/// `[title, author, subject, keywords]`, and what is told beside them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub said: [String; 4],
    /// the program it was written in, and the one that made the PDF
    pub by: [String; 2],
    /// files attached to it or to a page
    pub files: usize,
    pub scripts: usize,
}

fn plain(doc: &Document, info: &Dict, k: &str) -> String {
    match doc.dict_get(info, k).as_deref() {
        Some(Object::String(s)) => text_string(&s.bytes).chars().map(|c| if c.is_control() { ' ' } else { c }).take(MOST_SAID).collect::<String>().trim().into(),
        _ => String::new(),
    }
}

pub fn details(doc: &Document, cancel: &Cancel) -> Result<Details, Refused> {
    let plan = whole(doc, cancel)?;
    let held = doc.trailer().get(&key("Info")).map(|i| doc.resolve(i));
    let info = held.as_deref().and_then(Object::as_dict).cloned().unwrap_or_default();
    let hidden = Hidden::of(&plan);
    Ok(Details { said: SAID.map(|k| plain(doc, &info, k)), by: ["Creator", "Producer"].map(|k| plain(doc, &info, k)), files: hidden.files, scripts: hidden.acts.len() + hidden.inline })
}

/// `doc` with another title, author, subject and keywords, read back. Nothing said of one takes it out. The
/// file's other account of itself (XMP) would go on saying the old ones, and goes
pub fn tell(doc: &Document, to: &[String; 4], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let to = to.clone().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "));
    if to.iter().any(|s| s.chars().count() > MOST_SAID || s.chars().any(char::is_control)) {
        return Err(Refused::TooMuch);
    }
    let (_, pages) = whole_tree(doc, cancel)?;
    let root = doc.root().ok_or(Refused::OtherFile)?;
    // the name of the object it is in cannot be changed by an update that leaves the trailer as it is
    let Some(at) = doc.trailer().get(&key("Info")).and_then(Object::as_ref).filter(|r| doc.locate(r.num).is_some()) else {
        return anew(doc, &to, cancel);
    };
    let mut info = dict_of(doc, at)?;
    if SAID.iter().zip(&to).all(|(k, s)| plain(doc, &info, k) == *s) {
        return Err(Refused::Unchanged);
    }
    put(&mut info, &to);
    let mut out = Out { changed: BTreeMap::from([(at.num, Object::Dict(info))]), next: doc.size() };
    let mut catalog = dict_of(doc, root)?;
    if catalog.remove(&key("Metadata")).is_some() {
        out.changed.insert(root.num, Object::Dict(catalog));
    }
    let new = finish(doc, &pages, out, true, HashSet::new(), cancel)?;
    right(new, &to)
}

fn put(info: &mut Dict, to: &[String; 4]) {
    for (k, s) in SAID.iter().zip(to) {
        if s.is_empty() { info.remove(&key(k)); } else { info.insert(key(k), said(s)); }
    }
}

fn right(new: Document, to: &[String; 4]) -> Result<Document, Refused> {
    let held = new.trailer().get(&key("Info")).map(|i| new.resolve(i));
    let info = held.as_deref().and_then(Object::as_dict).cloned().unwrap_or_default();
    if SAID.iter().zip(to).all(|(k, s)| plain(&new, &info, k) == *s) { Ok(new) } else { Err(Refused::ReadBack("its title")) }
}

// a file that says nothing of itself yet: written anew, with a place for it
fn anew(doc: &Document, to: &[String; 4], cancel: &Cancel) -> Result<Document, Refused> {
    if to.iter().all(String::is_empty) {
        return Err(Refused::Unchanged);
    }
    if may_delete(doc, cancel)? {
        return Err(Refused::Cannot("it is signed"));
    }
    let mut plan = whole(doc, cancel)?;
    let mut info = Dict::new();
    put(&mut info, to);
    plan.objects.push((doc.size(), Object::Dict(info)));
    let at = ObjId::new(plan.objects.len() as u32, 0);
    plan.trailer.insert(key("Info"), Object::Ref(at));
    if let Some(c) = catalog(&mut plan) {
        c.remove(&key("Metadata"));
    }
    let bytes = file(doc, &plan, None, cancel)?;
    right(same(&plan, doc, Document::open(bytes, doc.limits().clone(), cancel)?, cancel)?, to)
}

fn catalog(plan: &mut Plan) -> Option<&mut Dict> {
    let root = plan.trailer.get(&key("Root")).and_then(Object::as_ref)?;
    match plan.objects.get_mut((root.num as usize).checked_sub(1)?) {
        Some((_, Object::Dict(d))) => Some(d),
        _ => None,
    }
}

fn is(d: &Dict, k: &str, one_of: &[&str]) -> bool {
    d.get(&key(k)).and_then(Object::as_name).is_some_and(|n| one_of.iter().any(|w| *n == **w))
}
fn dict(o: &Object) -> Option<&Dict> {
    match o {
        Object::Dict(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}
fn acts(d: &Dict) -> bool {
    is(d, "S", &ACTS) && !d.contains_key(&key("K"))
}

// the objects of the new file that are unseen: scripts and what else acts by itself, attached files, notes on attached files
struct Hidden {
    acts: HashSet<u32>,
    inline: usize,
    pins: HashSet<u32>,
    files: usize,
}

impl Hidden {
    fn of(plan: &Plan) -> Hidden {
        let mut h = Hidden { acts: HashSet::new(), inline: 0, pins: HashSet::new(), files: 0 };
        for (i, (_, o)) in plan.objects.iter().enumerate() {
            let n = i as u32 + 1;
            if let Some(d) = dict(o) {
                if acts(d) {
                    h.acts.insert(n);
                }
                if is(d, "Subtype", &["FileAttachment"]) {
                    h.pins.insert(n);
                }
                // what is attached is what holds a file's bytes
                h.files += usize::from(d.contains_key(&key("EF")));
            }
            h.within(o, 0, true);
        }
        h
    }

    fn within(&mut self, o: &Object, depth: usize, top: bool) {
        if depth > DEPTH {
            return;
        }
        match o {
            Object::Array(a) => a.iter().for_each(|o| self.within(o, depth + 1, false)),
            _ => if let Some(d) = dict(o) {
                if !top {
                    self.inline += usize::from(acts(d));
                    self.files += usize::from(d.contains_key(&key("EF")));
                }
                d.values().for_each(|o| self.within(o, depth + 1, false));
            }
        }
    }
}

/// `doc` written anew without who made it, with what and when, its attached files, its scripts and what else acts by
/// itself, small pictures of its pages and what other programs keep in it. Its pages, comments and form stay as they look
pub fn bared(doc: &Document, cancel: &Cancel) -> Result<Document, Refused> {
    let mut plan = whole(doc, cancel)?;
    let hidden = Hidden::of(&plan);
    // first what each object is, as they are changed one by one
    let kinds: Vec<Kind> = plan.objects.iter().map(|(_, o)| kind(o)).collect();
    for (_, o) in &mut plan.objects {
        cancel.check()?;
        strip(o, &kinds, &hidden, 0);
    }
    if let Some(names) = catalog(&mut plan).and_then(|c| c.get(&key("Names")).cloned()) {
        let gone = |d: &mut Dict| ["JavaScript", "EmbeddedFiles", "Renditions", "AlternatePresentations"].iter().for_each(|k| { d.remove(&key(k)); });
        match names {
            Object::Ref(r) => if let Some((_, Object::Dict(d))) = plan.objects.get_mut((r.num as usize).wrapping_sub(1)) { gone(d) },
            Object::Dict(mut d) => {
                gone(&mut d);
                if let Some(c) = catalog(&mut plan) { c.insert(key("Names"), Object::Dict(d)); }
            }
            _ => {}
        }
    }
    if let Some(c) = catalog(&mut plan) {
        for k in ["Collection", "PieceInfo", "SpiderInfo", "Legal"] {
            c.remove(&key(k));
        }
    }
    plan.trailer.remove(&key("Info"));
    let first = Document::open(file(doc, &plan, None, cancel)?, doc.limits().clone(), cancel)?;
    let first = same(&plan, doc, first, cancel)?;
    // once more: what nothing leads to any more is not taken along
    let mut last = whole(&first, cancel)?;
    last.trailer.remove(&key("Info"));
    let new = same(&last, &first, Document::open(file(&first, &last, None, cancel)?, doc.limits().clone(), cancel)?, cancel)?;
    let left = details(&new, cancel)?;
    let same_pages = new.pages(cancel)?.iter().map(|p| (p.crop_box, p.rotate)).eq(doc.pages(cancel)?.iter().map(|p| (p.crop_box, p.rotate)));
    if left != Details::default() || new.trailer().contains_key(&key("Info")) || !same_pages {
        return Err(Refused::ReadBack("what it carries unseen"));
    }
    Ok(new)
}

// what an object is, where it matters
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Act,
    // a dictionary of actions, by what sets them off
    Acts,
    Metadata,
    File,
    Files,
    Image,
    Other,
}

fn kind(o: &Object) -> Kind {
    if let Object::Array(a) = o {
        return if !a.is_empty() && a.iter().all(|o| matches!(o, Object::Ref(_)) || kind(o) == Kind::File) { Kind::Files } else { Kind::Other };
    }
    let Some(d) = dict(o) else { return Kind::Other };
    if acts(d) {
        Kind::Act
    } else if is(d, "Type", &["Metadata"]) || is(d, "Subtype", &["XML"]) {
        Kind::Metadata
    } else if d.contains_key(&key("EF")) || is(d, "Type", &["Filespec", "F"]) {
        Kind::File
    } else if is(d, "Subtype", &["Image"]) {
        Kind::Image
    } else if !d.is_empty() && d.keys().all(|k| ["K", "F", "V", "C", "E", "X", "D", "U", "Fo", "Bl", "PO", "PC", "PV", "PI", "O", "WC", "WS", "DS", "WP", "DP"].iter().any(|n| *k == **n)) {
        Kind::Acts
    } else {
        Kind::Other
    }
}

fn strip(o: &mut Object, kinds: &[Kind], hidden: &Hidden, depth: usize) {
    if depth > DEPTH {
        return;
    }
    let of = |o: &Object| match o {
        Object::Ref(r) => (r.num as usize).checked_sub(1).and_then(|i| kinds.get(i)).copied().unwrap_or(Kind::Other),
        o => kind(o),
    };
    let d = match o {
        Object::Array(a) => {
            a.retain(|o| !matches!(o, Object::Ref(r) if hidden.pins.contains(&r.num)) && !dict(o).is_some_and(|d| is(d, "Subtype", &["FileAttachment"])));
            a.iter_mut().for_each(|o| strip(o, kinds, hidden, depth + 1));
            return;
        }
        Object::Dict(d) => d,
        Object::Stream(s) => &mut s.dict,
        _ => return,
    };
    // these names mean this only here: a font may be called so too
    let page = is(d, "Type", &["Page"]);
    let form = is(d, "Subtype", &["Form"]);
    d.retain(|k, v| {
        let what = of(v);
        let named = |n: &str| *k == *n;
        let several = matches!(v, Object::Array(a) if a.iter().any(|o| of(o) == Kind::Act));
        !((["A", "PA", "Next", "OpenAction"].iter().any(|n| named(n)) && (what == Kind::Act || several))
            || (named("AA") && what == Kind::Acts)
            || (named("Metadata") && what == Kind::Metadata)
            || (named("AF") && matches!(what, Kind::File | Kind::Files))
            || (page && named("Thumb") && what == Kind::Image)
            || ((page || form) && (named("PieceInfo") || named("LastModified"))))
    });
    d.values_mut().for_each(|o| strip(o, kinds, hidden, depth + 1));
}
