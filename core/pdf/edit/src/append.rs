//! The update itself (ISO 32000-1, 7.5.6): changed objects, their
//! cross-reference section and a trailer, after every byte of the file.
use crate::{write, Refused};
use commonty_pdf::crypt::md5;
use commonty_pdf::{Cancel, Dict, Document, Lexer, Location, Name, ObjId, Object, Parser, PdfString, RevisionKind, Stream, StreamData, Token, TokenKind};
use std::collections::{BTreeMap, HashMap};

/// The highest object number readers take (ISO 32000-1, Annex C)
pub const MOST_NUMBER: u32 = 8_388_607;
// what a trailer or a cross-reference stream says of its own section alone
pub const OF_ITS_SECTION: [&str; 14] = [
    "Size", "Prev", "XRefStm", "Type", "W", "Index", "Length", "Filter", "DecodeParms", "F", "FFilter", "FDecodeParms", "DL", "DP",
];

/// Whether adding to this file is safe: everything in it was found where the
/// file said, back to its first revision
pub fn may_append(doc: &Document) -> Result<(), Refused> {
    // what is written gets the file's own lock
    if !doc.may_seal() {
        return Err(Refused::Encrypted);
    }
    may_read(doc)
}

/// The same of what is written anew: whether the file reads without guessing
pub fn may_read(doc: &Document) -> Result<(), Refused> {
    let revs = doc.revisions();
    let Some(first) = revs.first() else { return Err(Refused::Damaged("no cross-reference data")) };
    if revs.iter().any(|r| r.kind == RevisionKind::Repaired) {
        return Err(Refused::Damaged("its cross-reference data could not be read"));
    }
    if first.prev.is_some() {
        return Err(Refused::Damaged("its revisions lead back to themselves"));
    }
    // its offsets could count from the file's start or the header's
    if doc.header().at != 0 {
        return Err(Refused::Damaged("something stands before its header"));
    }
    // before `Document::size`, which adds one to the highest
    let highest = revs.iter().filter_map(|r| r.entries.keys().next_back()).max().copied().unwrap_or(0);
    if highest >= MOST_NUMBER || doc.size() > MOST_NUMBER {
        return Err(Refused::Damaged("its object numbers are too high"));
    }
    Ok(())
}

const LENGTH: &str = "a stream's /Length does not lead to `endstream`";

// an object stream's bytes, and where each object starts in them
type Opened = (Vec<u8>, HashMap<u32, usize>);

/// Whether objects about to be written anew were read without guessing
pub struct Clean<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    // each object stream decoded once; none for one that cannot be read whole
    streams: HashMap<u32, Option<Opened>>,
}

impl<'a> Clean<'a> {
    pub fn new(doc: &'a Document, cancel: &'a Cancel) -> Clean<'a> {
        Clean { doc, cancel, streams: HashMap::new() }
    }

    pub fn is(&mut self, num: u32) -> bool {
        self.read(num, &[])
    }

    /// Whether all of it was read, though the file said wrong how long it is
    pub fn whole(&mut self, num: u32) -> bool {
        // one that no `endobj` ends is whole where the next begins after it, and not where the file breaks off
        let doc = self.doc;
        let after = match doc.locate(num).map(|l| &l.location) { Some(Location::File { span }) => doc.data().get(span.end..).unwrap_or_default(), _ => &[] };
        let next = after.iter().find(|b| !commonty_pdf::lexer::is_space(**b)).is_some_and(u8::is_ascii_digit);
        self.read(num, if next { &[LENGTH, "`endobj` is missing"] } else { &[LENGTH] })
    }

    fn read(&mut self, num: u32, let_pass: &[&str]) -> bool {
        let (doc, cancel) = (self.doc, self.cancel);
        match doc.locate(num).map(|l| &l.location) {
            Some(Location::File { .. }) => doc.raw(num).is_some_and(|raw| {
                let mut p = Parser::new(raw, 0, doc.limits().nesting);
                p.indirect(&mut |length| doc.get(length).ok()?.as_i64()).is_ok() && p.warnings.iter().all(|(_, w)| let_pass.contains(w))
            }),
            // the document keeps no warnings of these, so they are read once more
            Some(Location::InStream { stream, .. }) => {
                let Some((data, starts)) = self.streams.entry(*stream).or_insert_with(|| open_stream(doc, *stream, cancel)) else { return false };
                let Some(at) = starts.get(&num) else { return false };
                let mut p = Parser::new(data, *at, doc.limits().nesting);
                p.object().is_ok() && p.warnings.is_empty()
            }
            None => false,
        }
    }
}

fn open_stream(doc: &Document, num: u32, cancel: &Cancel) -> Option<Opened> {
    let os = doc.get(doc.locate(num)?.id).ok()?;
    let data = doc.stream_data(&os, cancel).ok()?;
    let int = |k: &str| usize::try_from(doc.dict_get(os.as_dict()?, k)?.as_i64()?).ok();
    let (n, first) = (int("N")?.min(doc.limits().objects), int("First")?);
    let mut head = Lexer::new(&data, 0);
    let mut starts = HashMap::new();
    for _ in 0..n {
        let (Some(Token { kind: TokenKind::Int(num), .. }), Some(Token { kind: TokenKind::Int(off), .. })) = (head.next_token(), head.next_token()) else { return None };
        // the same number twice: which one was read is a guess
        if starts.insert(u32::try_from(num).ok()?, first.checked_add(usize::try_from(off).ok()?)?).is_some() {
            return None;
        }
    }
    Some((data, starts))
}

/// The file with `changed` laid over it: its own bytes, then the update.
/// Numbers from `Document::size` on are new objects; their streams are `Owned`
pub fn append(doc: &Document, changed: &BTreeMap<u32, Object>) -> Result<Vec<u8>, Refused> {
    let original = doc.data();
    let mut out = Vec::with_capacity(original.len() + 1024 + changed.len() * 512);
    out.extend_from_slice(original);
    if !matches!(original.last(), Some(b'\n' | b'\r')) {
        out.push(b'\n');
    }
    // number -> (offset, generation)
    let mut at: BTreeMap<u32, (usize, u16)> = BTreeMap::new();
    for (num, o) in changed {
        let gen = doc.locate(*num).map_or(0, |l| l.id.gen);
        at.insert(*num, (out.len(), gen));
        let o = &*doc.sealed(ObjId::new(*num, gen), o).ok_or(Refused::ReadBack("its lock"))?;
        out.extend_from_slice(format!("{num} {gen} obj\n").as_bytes());
        write::object(&mut out, o);
        if let Object::Stream(Stream { data: StreamData::Owned(data), .. }) = o {
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
        }
        out.extend_from_slice(b"\nendobj\n");
    }
    // one past the highest number
    let own = doc.size().max(changed.keys().next_back().map_or(0, |n| n + 1));

    let last = doc.revisions().last();
    let mut trailer: Dict = doc.trailer().iter().filter(|(k, _)| !OF_ITS_SECTION.iter().any(|s| **k == **s)).map(|(k, v)| (k.clone(), v.clone())).collect();
    trailer.insert(Name::new("Prev"), Object::Int(last.map_or(0, |r| r.startxref) as i64));
    // the file's own identifier stays, that of this version is new (14.4)
    if let Some(Object::Array(ids)) = trailer.get_mut(&Name::new("ID")) {
        if let [Object::String(first), Object::String(second)] = &mut ids[..] {
            let mut seed = first.bytes.clone();
            seed.extend_from_slice(&second.bytes);
            seed.extend_from_slice(&out[original.len()..]);
            *second = PdfString { bytes: md5(&seed).to_vec(), hex: true };
        }
    }
    let xref = out.len();
    // a file is updated in the kind of cross-reference it has: a reader that knows only tables must go on reading one
    if last.is_some_and(|r| r.kind == RevisionKind::Stream) {
        at.insert(own, (xref, 0));
        let mut rows = Vec::with_capacity(at.len() * 11);
        for (offset, gen) in at.values() {
            rows.push(1);
            rows.extend_from_slice(&(*offset as u64).to_be_bytes());
            rows.extend_from_slice(&gen.to_be_bytes());
        }
        let index = runs(&at).iter().flat_map(|r| [Object::Int(r.0 as i64), Object::Int(r.1.len() as i64)]).collect();
        trailer.insert(Name::new("Type"), Object::Name(Name::new("XRef")));
        trailer.insert(Name::new("Size"), Object::Int(own as i64 + 1));
        trailer.insert(Name::new("W"), Object::Array(vec![Object::Int(1), Object::Int(8), Object::Int(2)]));
        trailer.insert(Name::new("Index"), Object::Array(index));
        trailer.insert(Name::new("Length"), Object::Int(rows.len() as i64));
        out.extend_from_slice(format!("{own} 0 obj\n").as_bytes());
        write::dict(&mut out, &trailer);
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(&rows);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    } else {
        trailer.insert(Name::new("Size"), Object::Int(own as i64));
        out.extend_from_slice(b"xref\n");
        for (first, entries) in runs(&at) {
            out.extend_from_slice(format!("{first} {}\n", entries.len()).as_bytes());
            for (offset, gen) in entries {
                out.extend_from_slice(format!("{offset:010} {gen:05} n \n").as_bytes());
            }
        }
        out.extend_from_slice(b"trailer\n");
        write::dict(&mut out, &trailer);
        out.push(b'\n');
    }
    out.extend_from_slice(format!("startxref\n{xref}\n%%EOF\n").as_bytes());
    Ok(out)
}

/// Whether two streams' dictionaries say the same; of a locked file but for the length, as a lock makes them longer
pub fn alike(doc: &Document, a: &Dict, b: &Dict) -> bool {
    let but = |d: &Dict| -> Dict { d.iter().filter(|(k, _)| **k != *"Length").map(|(k, v)| (k.clone(), v.clone())).collect() };
    a == b || (doc.has_lock() && but(a) == but(b))
}

// numbers that follow one another, as a cross-reference subsection holds them
fn runs(at: &BTreeMap<u32, (usize, u16)>) -> Vec<(u32, Vec<(usize, u16)>)> {
    let mut out: Vec<(u32, Vec<(usize, u16)>)> = vec![];
    for (num, e) in at {
        match out.last_mut() {
            Some((first, run)) if *first as usize + run.len() == *num as usize => run.push(*e),
            _ => out.push((*num, vec![*e])),
        }
    }
    out
}

/// Whether `new` is `old` with one update after it that changes `changed` alone
pub fn check(old: &Document, new: &Document, changed: &BTreeMap<u32, Object>) -> Result<(), Refused> {
    let as_asked = |id, o: &Object| new.get(id).is_ok_and(|got| match (&*got, o) {
        (Object::Stream(a), Object::Stream(Stream { dict, data: StreamData::Owned(b) })) => alike(new, &a.dict, dict) && new.stream_opened(&got).as_deref() == Some(b),
        (a, b) => a == b,
    });
    let own = old.data();
    if new.data().get(..own.len()) != Some(own) {
        return Err(Refused::ReadBack("the original bytes changed"));
    }
    may_append(new).map_err(|_| Refused::ReadBack("its cross-reference data"))?;
    if new.revisions().len() != old.revisions().len() + 1 || new.root() != old.root() {
        return Err(Refused::ReadBack("not one update"));
    }
    for l in old.located() {
        let is = new.locate(l.id.num);
        let ok = match changed.get(&l.id.num) {
            None => is == Some(l),
            Some(d) => is.is_some_and(|n| n.id == l.id) && as_asked(l.id, d),
        };
        if !ok {
            return Err(Refused::ReadBack("an object is not as it should be"));
        }
    }
    if changed.iter().any(|(num, o)| !new.locate(*num).is_some_and(|l| as_asked(l.id, o))) {
        return Err(Refused::ReadBack("an object is not as it should be"));
    }
    // nothing came with it but the cross-reference stream
    let added = new.located().filter(|l| old.locate(l.id.num).is_none() && !changed.contains_key(&l.id.num));
    for l in added {
        let xref = matches!(&*new.get(l.id)?, Object::Stream(s) if matches!(s.data, StreamData::InFile(_)) && s.dict.get(&Name::new("Type")).and_then(Object::as_name).is_some_and(|n| n == "XRef"));
        if !xref {
            return Err(Refused::ReadBack("an object nobody asked for"));
        }
    }
    Ok(())
}
