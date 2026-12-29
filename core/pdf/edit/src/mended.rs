//! A damaged PDF written anew from what could be read of it: with cross-reference data that is right, a page tree
//! without holes and streams that end. The file itself is not touched, and what is lost is told, never guessed at.
use crate::append::{may_read, Clean, MOST_NUMBER};
use crate::arrange::whole_tree;
use crate::lock::same;
use crate::marks::{key, name};
use crate::rewrite::{deflated, file, Lock, Rewrite};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Error, Lexer, ObjId, Object, Stream, StreamData, TokenKind};
use std::collections::{HashMap, HashSet};

/// What of a damaged PDF is not in its mended copy
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    /// pages the file had, by its own count, and that were not found
    pub pages: usize,
    /// its list of pages is gone: whether these were all is not known
    pub perhaps_more: bool,
    /// pages (from 0, of the copy) of which a part could not be read
    pub partly: Vec<usize>,
    /// pages whose place among the others was not sure
    pub placed: usize,
    /// whether some of its contents list, its form and its attached files is lost
    pub contents: bool,
    pub form: bool,
    pub files: bool,
    /// what leads to these three is gone: whether it had any is not known
    pub perhaps_these: bool,
    /// the same of its title and author
    pub perhaps_details: bool,
}

// more than any PDF has: a count above it is damage too
const MOST_PAGES: usize = 100_000;

/// Whether anything in the file was not as it should be
pub fn is_damaged(doc: &Document, cancel: &Cancel) -> Result<bool, Refused> {
    if may_read(doc).is_err() || !doc.warnings().is_empty() {
        return Ok(true);
    }
    match whole_tree(doc, cancel) {
        Err(Refused::Pdf(e @ (Error::Cancelled | Error::Limit(_)))) => Err(e.into()),
        tree => Ok(tree.is_err()),
    }
}

/// What could be read of `doc` as a whole file, read back, and what could not. `Refused::Unchanged` for a file that
/// is not damaged, and `Cannot` for one with no page left
pub fn mended(doc: &Document, cancel: &Cancel) -> Result<(Document, Lost), Refused> {
    if !is_damaged(doc, cancel)? {
        return Err(Refused::Unchanged);
    }
    if !doc.may_seal() {
        return Err(Refused::Encrypted);
    }
    let tree = doc.page_tree(cancel)?;
    if tree.pages.is_empty() {
        return Err(Refused::Cannot("no page of it can be read"));
    }
    let mut lost = Lost { perhaps_more: tree.root.is_none(), placed: tree.placed, ..Lost::default() };
    // one of the reader's own making has no bytes
    lost.perhaps_these = doc.root().and_then(|r| doc.raw(r.num)).is_some_and(<[u8]>::is_empty);
    lost.perhaps_details = !doc.trailer().keys().any(|k| *k != *"Root");
    lost.pages = tree.said.filter(|n| *n <= MOST_PAGES).map_or(0, |n| n.saturating_sub(tree.pages.len())).max(tree.holes);

    let mut r = Rewrite::new(doc, cancel);
    r.damaged = true;
    let (at, mut catalog) = r.catalog();
    let root = match tree.root {
        Some(root) => root,
        // a number no object of the file has
        None => ObjId::new((1..MOST_NUMBER).find(|n| *n != at && doc.locate(*n).is_none()).ok_or(Refused::Damaged("its object numbers are too high"))?, 0),
    };
    catalog.insert(key("Type"), name("Catalog"));
    catalog.insert(key("Pages"), Object::Ref(root));
    r.over.insert(at, Object::Dict(catalog.clone()));
    let mut bad = vec![];
    for page in &tree.pages {
        // with what its nodes gave it
        let mut d = page.dict.clone();
        // its content is streams: one cut off before it began is a dictionary
        if let Some(had) = d.remove(&key("Contents")) {
            let stream = |o: &Object| matches!(&*doc.resolve(o), Object::Stream(_));
            let left = match &*doc.resolve(&had) {
                Object::Array(a) => {
                    let left: Vec<Object> = a.iter().filter(|o| stream(o)).cloned().collect();
                    (left.len() == a.len()).then(|| had.clone()).ok_or(Object::Array(left))
                }
                _ => stream(&had).then(|| had.clone()).ok_or(Object::Array(vec![])),
            };
            if left.is_err() {
                bad.push(page.id.num);
            }
            d.insert(key("Contents"), left.unwrap_or_else(|left| left));
        }
        d.remove(&key("Kids"));
        d.insert(key("Type"), name("Page"));
        if doc.dict_get(&d, "MediaBox").is_none() {
            d.insert(key("MediaBox"), Object::Array(page.media_box.iter().map(|x| Object::Real(*x)).collect()));
        }
        d.insert(key("Parent"), Object::Ref(root));
        r.over.insert(page.id.num, Object::Dict(d));
    }
    let mut d = tree.root.and_then(|n| r.get(n.num).as_dict().cloned()).unwrap_or_default();
    for k in ["Resources", "MediaBox", "CropBox", "Rotate", "Parent"] {
        d.remove(&key(k));
    }
    d.insert(key("Type"), name("Pages"));
    d.insert(key("Kids"), Object::Array(tree.pages.iter().map(|p| Object::Ref(p.id)).collect()));
    d.insert(key("Count"), Object::Int(tree.pages.len() as i64));
    r.over.insert(root.num, Object::Dict(d));

    let mut plan = r.collect(tree.pages.iter().map(|p| p.id.num).collect())?;
    let mut torn = Torn { doc, cancel, clean: Clean::new(doc, cancel), known: HashMap::new() };
    let drawn: HashSet<u32> = tree.pages.iter().filter_map(|p| p.dict.get(&key("Contents"))).flat_map(|c| match &*doc.resolve(c) {
        Object::Array(a) => a.iter().filter_map(Object::as_ref).map(|r| r.num).collect(),
        _ => c.as_ref().map(|r| r.num).into_iter().collect::<Vec<_>>(),
    }).collect();
    for (was, o) in &mut plan.objects {
        cancel.check()?;
        let Object::Stream(new) = o else { continue };
        let Ok(held) = doc.get(ObjId::new(*was, 0)) else { continue };
        // one that breaks off is written with what there is of it, so that it ends
        if let Some(there) = torn.rest(&held)? {
            let form = new.dict.get(&key("Subtype")).and_then(Object::as_name).is_some_and(|n| n == "Form");
            let data = deflated(if form || drawn.contains(was) { steps(&there) } else { &there })?;
            for k in ["DecodeParms", "DP", "F"] {
                new.dict.remove(&key(k));
            }
            new.dict.insert(key("Filter"), name("FlateDecode"));
            new.dict.insert(key("Length"), Object::Int(data.len() as i64));
            new.data = StreamData::Owned(data);
            torn.known.insert(*was, true);
        }
    }

    // what its pages draw with
    let ids: HashSet<u32> = tree.pages.iter().map(|p| p.id.num).collect();
    let mut up: HashMap<u32, Vec<u32>> = HashMap::new();
    let (mut todo, mut seen) = (vec![], HashSet::new());
    for p in &tree.pages {
        let mut from: Vec<Object> = ["Contents", "Resources"].iter().filter_map(|k| p.dict.get(&key(k)).cloned()).collect();
        if let Some(a) = p.dict.get(&key("Annots")) {
            from.push(a.clone());
        }
        if !torn.clean.whole(p.id.num) || (p.dict.contains_key(&key("Contents")) && !p.dict.contains_key(&key("Resources"))) {
            bad.push(p.id.num);
        }
        todo.push((p.id.num, from));
    }
    while let Some((num, mut parts)) = todo.pop() {
        cancel.check()?;
        while let Some(o) = parts.pop() {
            match o {
                Object::Ref(r) if ids.contains(&r.num) => {}
                Object::Ref(r) => {
                    up.entry(r.num).or_default().push(num);
                    if seen.insert(r.num) {
                        if torn.is(r.num)? {
                            bad.push(r.num);
                        }
                        if let Ok(o) = doc.get(r) {
                            todo.push((r.num, vec![(*o).clone()]));
                        }
                    }
                }
                Object::Array(a) => parts.extend(a),
                // not the way back, nor to where a link leads
                Object::Dict(d) | Object::Stream(Stream { dict: d, .. }) => parts.extend(d.into_iter().filter(|(k, _)| !["Parent", "P", "Dest", "A", "AA", "Popup", "IRT", "Length", "Metadata", "PieceInfo", "OC", "StructParent"].iter().any(|n| *k == **n)).map(|(_, v)| v)),
                _ => {}
            }
        }
    }
    let mut hurt = HashSet::new();
    while let Some(num) = bad.pop() {
        if hurt.insert(num) && !ids.contains(&num) {
            bad.extend(up.get(&num).into_iter().flatten());
        }
    }
    lost.partly = tree.pages.iter().enumerate().filter(|(_, p)| hurt.contains(&p.id.num)).map(|(i, _)| i).collect();

    lost.contents = torn.within(&catalog, "Outlines", &["First", "Next"])?;
    lost.form = torn.within(&catalog, "AcroForm", &["Fields", "Kids"])?;
    let names = doc.dict_get(&catalog, "Names").and_then(|n| n.as_dict().cloned());
    lost.files = match names {
        Some(n) => torn.within(&n, "EmbeddedFiles", &["Kids", "Names", "EF", "F", "UF"])?,
        None => torn.within(&catalog, "Names", &[])?,
    };

    let bytes = file(doc, &plan, Lock::Same, cancel)?;
    Ok((same(&plan, doc, doc.changed(bytes, cancel)?, cancel)?, lost))
}

// content that breaks off, up to the end of its last whole step: what follows draws nothing, and other programs
// find fault with half a word
fn steps(content: &[u8]) -> &[u8] {
    let (mut lex, mut end) = (Lexer::new(content, 0), 0);
    while let Some(t) = lex.next_token() {
        if matches!(t.kind, TokenKind::Keyword(_)) && t.span.end < content.len() {
            end = t.span.end;
        }
    }
    &content[..end]
}

struct Torn<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    clean: Clean<'a>,
    // objects looked at, and whether a part of them is lost
    known: HashMap<u32, bool>,
}

impl Torn<'_> {
    // what is left of a stream that breaks off; none for one that is whole, or whose data only a picture's reader knows
    fn rest(&self, o: &Object) -> Result<Option<Vec<u8>>, Refused> {
        match self.doc.stream_decoded(o, self.cancel) {
            Ok(d) if d.damaged && d.image.is_none() => Ok(Some(d.data)),
            Err(Error::Cancelled) if self.cancel.stopped() => Err(Error::Cancelled.into()),
            _ => Ok(None),
        }
    }

    // whether an object is not there, or not all of it
    fn is(&mut self, num: u32) -> Result<bool, Refused> {
        if let Some(known) = self.known.get(&num) {
            return Ok(*known);
        }
        let is = match self.doc.get(ObjId::new(num, 0)) {
            Err(_) => true,
            Ok(o) => *o == Object::Null || !self.clean.whole(num) || matches!(&*o, Object::Stream(_)) && match self.doc.stream_decoded(&o, self.cancel) {
                Ok(d) => d.damaged,
                Err(Error::Cancelled) if self.cancel.stopped() => return Err(Error::Cancelled.into()),
                // what this reader does not know, or does not take on, is not damaged by that
                Err(Error::Unsupported(_) | Error::Limit(_)) => false,
                Err(_) => true,
            },
        };
        self.known.insert(num, is);
        Ok(is)
    }

    // whether something is lost of what `d` has under `k`, followed through these keys
    fn within(&mut self, d: &Dict, k: &str, keys: &[&str]) -> Result<bool, Refused> {
        let mut todo: Vec<Object> = d.get(&key(k)).cloned().into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(o) = todo.pop() {
            self.cancel.check()?;
            match o {
                Object::Ref(r) => if seen.insert(r.num) {
                    if self.is(r.num)? {
                        return Ok(true);
                    }
                    todo.push((*self.doc.get(r)?).clone());
                },
                Object::Array(a) => todo.extend(a),
                Object::Dict(d) => todo.extend(d.into_iter().filter(|(k, _)| keys.iter().any(|n| *k == **n)).map(|(_, v)| v)),
                _ => {}
            }
        }
        Ok(false)
    }
}
