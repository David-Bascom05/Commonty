//! Files attached to a PDF (7.11.4, 12.5.6.15): listed, read, put in and taken out.
use crate::append::may_append;
use crate::arrange::{dict_of, whole_tree};
use crate::lock::whole;
use crate::marks::{finish, key, said, Out};
use crate::rewrite::{deflated, may_delete, Rewrite};
use crate::Refused;
use commonty_pdf::{text_string, Cancel, Dict, Document, ObjId, Object, Page, PdfString, Stream, StreamData};
use std::collections::{BTreeMap, HashSet};

/// One file to be attached, in bytes, at most
pub const MOST_ATTACHED: usize = 50 << 20;
// of the list; more are not shown
const MOST_LISTED: usize = 1_000;
const LETTERS: usize = 200;

/// A file attached to a PDF, as the PDF tells of it: a name to be shown, never one to write to as it is
#[derive(Clone, Debug, PartialEq)]
pub struct Attached {
    pub name: String,
    pub about: String,
    /// as the PDF says; what is in it may be longer or shorter
    pub size: Option<u64>,
    /// the page (from 0) it is pinned to, when it is no more than that
    pub page: Option<usize>,
}

// where one is: its name in the tree, the notes that pin it, and the object that has its bytes
struct Held {
    told: Attached,
    keys: Vec<Vec<u8>>,
    pins: Vec<(usize, u32)>,
    spec: Option<u32>,
    bytes: u32,
}

fn letters(o: Option<&Object>) -> String {
    let Some(Object::String(s)) = o else { return String::new() };
    text_string(&s.bytes).chars().map(|c| if c.is_control() { ' ' } else { c }).take(LETTERS).collect::<String>().trim().into()
}

fn held(doc: &Document, r: &Rewrite, pages: &[Page], cancel: &Cancel) -> Result<Vec<Held>, Refused> {
    let mut all: Vec<Held> = vec![];
    let mut add = |o: &Object, tree: Option<Vec<u8>>, pin: Option<(usize, u32, String)>| {
        let (spec, got) = r.follow(o);
        let Some(d) = got.as_dict() else { return };
        let Some(ef) = r.value(d, "EF") else { return };
        let Some(ef) = ef.as_dict() else { return };
        let Some((num, stream)) = ["UF", "F", "Unix", "DOS", "Mac"].iter().filter_map(|k| ef.get(&key(k))).find_map(|o| match r.follow(o) {
            (Some(n), s) if matches!(*s, Object::Stream(_)) => Some((n, s)),
            _ => None,
        }) else { return };
        // the same file in the list and on a page is one
        let at = all.iter().position(|h| h.bytes == num).unwrap_or_else(|| {
            let of = |k: &str| letters(r.value(d, k).as_deref());
            let name = [of("UF"), of("F"), tree.as_ref().map(|k| letters(Some(&Object::String(PdfString { bytes: k.clone(), hex: false })))).unwrap_or_default()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            let Object::Stream(s) = &*stream else { unreachable!() };
            let size = r.value(&s.dict, "Params").and_then(|p| r.value(p.as_dict()?, "Size")).and_then(|n| u64::try_from(n.as_i64()?).ok());
            let about = [of("Desc"), pin.as_ref().map(|p| p.2.clone()).unwrap_or_default()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            all.push(Held { told: Attached { name, about, size, page: pin.as_ref().map(|p| p.0) }, keys: vec![], pins: vec![], spec, bytes: num });
            all.len() - 1
        });
        all[at].keys.extend(tree);
        all[at].pins.extend(pin.map(|(page, num, _)| (page, num)));
    };
    let mut tree = r.part("Names").map(|n| r.name_tree(&n, "EmbeddedFiles")).unwrap_or_default();
    tree.sort_by(|a, b| a.0.cmp(&b.0));
    for (k, o) in tree {
        cancel.check()?;
        add(&o, Some(k), None);
    }
    for (i, page) in pages.iter().enumerate() {
        cancel.check()?;
        let Some(list) = r.value(&page.dict, "Annots") else { continue };
        for a in list.as_array().unwrap_or_default() {
            let (Some(num), got) = r.follow(a) else { continue };
            let Some(d) = got.as_dict().filter(|d| is_pin(d)) else { continue };
            if let Some(fs) = d.get(&key("FS")) {
                add(fs, None, Some((i, num, letters(doc.dict_get(d, "Contents").as_deref()))));
            }
        }
    }
    Ok(all)
}

fn is_pin(d: &Dict) -> bool {
    d.get(&key("Subtype")).and_then(Object::as_name).is_some_and(|n| *n == *"FileAttachment")
}

/// The files attached to `doc`, those of its list first
pub fn attached(doc: &Document, cancel: &Cancel) -> Result<Vec<Attached>, Refused> {
    let (_, pages) = whole_tree(doc, cancel)?;
    let r = Rewrite::new(doc, cancel);
    Ok(held(doc, &r, &pages, cancel)?.into_iter().take(MOST_LISTED).map(|h| h.told).collect())
}

/// What is in the `n`th of them
pub fn attachment(doc: &Document, n: usize, cancel: &Cancel) -> Result<Vec<u8>, Refused> {
    let (_, pages) = whole_tree(doc, cancel)?;
    let r = Rewrite::new(doc, cancel);
    let all = held(doc, &r, &pages, cancel)?;
    let one = all.get(n).ok_or(Refused::OtherFile)?;
    let was = doc.get(ObjId::new(one.bytes, 0))?;
    let got = doc.stream_decoded(&was, cancel)?;
    // half a file is not that file
    if got.damaged || got.image.is_some() {
        return Err(Refused::Cannot("this attached file is damaged"));
    }
    Ok(got.data)
}

// the names of the catalog with this list of attached files, in the order a reader looks them up
fn listed(doc: &Document, r: &Rewrite, mut tree: Vec<(Vec<u8>, Object)>, out: &mut Out) -> Result<(), Refused> {
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let mut catalog = match out.changed.remove(&root.num) { Some(Object::Dict(d)) => d, _ => dict_of(doc, root)? };
    let mut names = r.part("Names").unwrap_or_default();
    tree.sort_by(|a, b| a.0.cmp(&b.0));
    if tree.is_empty() {
        names.remove(&key("EmbeddedFiles"));
    } else {
        let list = tree.into_iter().flat_map(|(k, o)| [Object::String(PdfString { bytes: k, hex: true }), o]).collect();
        let at = out.add(Object::Dict(Dict::from([(key("Names"), Object::Array(list))])))?;
        names.insert(key("EmbeddedFiles"), at);
    }
    catalog.insert(key("Names"), Object::Dict(names));
    out.changed.insert(root.num, Object::Dict(catalog));
    Ok(())
}

/// `doc` with a file attached to it, read back
pub fn attach(doc: &Document, name: &str, bytes: &[u8], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    if bytes.len() > MOST_ATTACHED || name.is_empty() || name.chars().count() > LETTERS || name.chars().any(char::is_control) {
        return Err(Refused::TooMuch);
    }
    let (_, pages) = whole_tree(doc, cancel)?;
    let r = Rewrite::new(doc, cancel);
    let before = held(doc, &r, &pages, cancel)?.len();
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    let small = deflated(bytes)?;
    let mut d = Dict::from([(key("Type"), Object::Name(key("EmbeddedFile"))), (key("Params"), Object::Dict(Dict::from([(key("Size"), Object::Int(bytes.len() as i64))])))]);
    let data = if small.len() < bytes.len() {
        d.insert(key("Filter"), Object::Name(key("FlateDecode")));
        small
    } else {
        bytes.to_vec()
    };
    d.insert(key("Length"), Object::Int(data.len() as i64));
    let at = out.add(Object::Stream(Stream { dict: d, data: StreamData::Owned(data) }))?;
    let spec = out.add(Object::Dict(Dict::from([
        (key("Type"), Object::Name(key("Filespec"))), (key("F"), said(name)), (key("UF"), said(name)),
        (key("EF"), Object::Dict(Dict::from([(key("F"), at.clone()), (key("UF"), at)]))),
    ])))?;
    let mut tree = r.part("Names").map(|n| r.name_tree(&n, "EmbeddedFiles")).unwrap_or_default();
    let there: HashSet<Vec<u8>> = tree.iter().map(|(k, _)| k.clone()).collect();
    // two may have one name; in the list each has its own
    let own = (1u32..).map(|n| said(&if n == 1 { name.into() } else { format!("{name} ({n})") })).find_map(|o| match o {
        Object::String(s) if !there.contains(&s.bytes) => Some(s.bytes),
        _ => None,
    }).ok_or(Refused::TooMuch)?;
    tree.push((own, spec));
    listed(doc, &r, tree, &mut out)?;
    let new = finish(doc, &pages, out, false, HashSet::new(), cancel)?;
    let all = attached(&new, cancel)?;
    let same = (0..all.len()).filter(|i| all[*i].name == name.trim()).any(|i| attachment(&new, i, cancel).is_ok_and(|b| b == bytes));
    if all.len() != (before + 1).min(MOST_LISTED) {
        return Err(Refused::ReadBack("its attached files"));
    }
    if same || before >= MOST_LISTED { Ok(new) } else { Err(Refused::ReadBack("the attached file")) }
}

/// `doc` written anew without the `n`th of them: its bytes are not in the file any more
pub fn detach(doc: &Document, n: usize, cancel: &Cancel) -> Result<Document, Refused> {
    if may_delete(doc, cancel)? {
        return Err(Refused::Cannot("it is signed"));
    }
    let (_, pages) = whole_tree(doc, cancel)?;
    let r = Rewrite::new(doc, cancel);
    let mut all = held(doc, &r, &pages, cancel)?;
    if n >= all.len() {
        return Err(Refused::OtherFile);
    }
    let (count, one) = (all.len(), all.swap_remove(n));
    let of_it = |o: &Object| matches!(o, Object::Ref(r) if Some(r.num) == one.spec);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let unlinked = |d: &mut Dict| if let Some(list) = r.value(d, "AF") {
        d.insert(key("AF"), Object::Array(list.as_array().unwrap_or_default().iter().filter(|o| !of_it(o)).cloned().collect()));
    };
    let mut catalog = dict_of(doc, root)?;
    unlinked(&mut catalog);
    out.changed.insert(root.num, Object::Dict(catalog));
    let mut tree = r.part("Names").map(|n| r.name_tree(&n, "EmbeddedFiles")).unwrap_or_default();
    tree.retain(|(k, _)| !one.keys.contains(k));
    listed(doc, &r, tree, &mut out)?;
    let pins: HashSet<u32> = one.pins.iter().map(|p| p.1).collect();
    for page in &pages {
        cancel.check()?;
        let mut d = page.dict.clone();
        unlinked(&mut d);
        if let Some(list) = r.value(&d, "Annots") {
            // the note, and the window it opens
            let gone = |o: &Object| {
                let (num, got) = r.follow(o);
                num.is_some_and(|n| pins.contains(&n)) || got.as_dict().and_then(|d| d.get(&key("Parent"))).and_then(Object::as_ref).is_some_and(|p| pins.contains(&p.num))
            };
            let list = list.as_array().unwrap_or_default();
            if list.iter().any(gone) {
                d.insert(key("Annots"), Object::Array(list.iter().filter(|o| !gone(o)).cloned().collect()));
            }
        }
        if d != page.dict {
            out.changed.insert(page.id.num, Object::Dict(d));
        }
    }
    let was = doc.get(ObjId::new(one.bytes, 0))?;
    let bytes = doc.stream_opened(&was).ok_or(Refused::Damaged("a stream was not read whole"))?;
    // another attached file may be the same to the byte
    let twins = |d: &Document| -> Result<usize, Refused> {
        Ok(whole(d, cancel)?.objects.iter().filter(|(_, o)| d.stream_opened(o).as_ref() == Some(&bytes)).count())
    };
    let before = twins(doc)?;
    let new = finish(doc, &pages, out, true, HashSet::new(), cancel)?;
    // an update on top of the old file would still have it
    if new.data().starts_with(doc.data()) || twins(&new)? >= before {
        return Err(Refused::Cannot("something else in it uses this file"));
    }
    if attached(&new, cancel)?.len() != (count - 1).min(MOST_LISTED) {
        return Err(Refused::ReadBack("its attached files"));
    }
    Ok(new)
}
