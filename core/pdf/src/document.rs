//! A PDF as it was read: its bytes, its header, its revisions and a way to
//! each object by number. The editor starts here.
use crate::layers::Layers;
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::object::{Dict, ObjId, Object, Span};
use crate::filters;
use crate::font::Font;
use crate::lexer::{Lexer, Token, TokenKind};
use crate::object::{Name, StreamData};
use crate::parse::{find, Parser};
use crate::xref::{self, Entry, Revision, RevisionKind};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// `%PDF-1.7` and what follows it on the lines after (usually a comment of
/// bytes above 127, which tells a transfer program the file is binary)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// where `%PDF-` starts (a file may have bytes before it)
    pub at: usize,
    pub major: u8,
    pub minor: u8,
    /// the header line and the binary comment, as written
    pub span: Span,
}

/// Where an object's bytes are
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// `n g obj` ... `endobj` in the file: that whole span, as written
    File { span: Span },
    /// in an object stream (7.5.7): its number, the object's index, and where
    /// the object's tokens lie in the stream's decoded bytes
    InStream { stream: u32, index: u32 },
}

/// An object as the current view of the file has it: its name, where it is,
/// and which revision (counted from 0, oldest first) said so
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub id: ObjId,
    pub location: Location,
    pub revision: usize,
}

/// Something about the file that was not as it should be and was read round:
/// what, and where (a byte offset, 0 when there is none)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub at: usize,
    pub what: String,
}

pub struct Document {
    data: Arc<Vec<u8>>,
    // what opens the strings and streams of an encrypted file, and whose stream is where
    crypt: Option<crate::crypt::Crypt>,
    owners: HashMap<usize, ObjId>,
    header: Header,
    revisions: Vec<Revision>,
    // the current view: each number's newest entry that is not free
    index: BTreeMap<u32, Located>,
    // the objects of the file, read once, as `Parser::indirect` gave them
    parsed: HashMap<u32, Arc<Object>>,
    trailer: Dict,
    warnings: Vec<Warning>,
    limits: Limits,
    // after the last revision's `%%EOF`: bytes the file carries that are none of it
    trailing: Span,
    // object streams, opened when an object in one is asked for
    objstms: Mutex<HashMap<u32, Arc<ObjStm>>>,
    // objects of object streams, parsed when asked for
    compressed: Mutex<HashMap<u32, Arc<Object>>>,
    // fonts, read once for all pages, and how many bytes of font programs they hold
    fonts: Mutex<(HashMap<ObjId, Arc<Font>>, usize)>,
    // the layers that are off since the person switched some; none: as the file says
    switched: Mutex<Option<Layers>>,
}

// what the kept fonts may hold together; past either, they are let go and read again as pages ask for them
const FONTS: usize = 256;
const FONT_BYTES: usize = 32 << 20;

// an object stream's decoded bytes and where each object starts in them
struct ObjStm {
    data: Vec<u8>,
    // (object number, offset from /First)
    items: Vec<(u32, usize)>,
    first: usize,
}

fn header_of(data: &[u8]) -> Result<Header> {
    let window = &data[..data.len().min(1024)];
    let at = find(window, 0, b"%PDF-").ok_or(Error::NotPdf)?;
    let digit = |i: usize| data.get(at + i).filter(|b| b.is_ascii_digit()).map(|b| b - b'0');
    let (major, minor) = (digit(5).unwrap_or(1), if data.get(at + 6) == Some(&b'.') { digit(7).unwrap_or(0) } else { 0 });
    // the header line, and a comment line of high bytes after it
    let mut lx = Lexer::new(data, at);
    let _ = lx.next_raw();
    let mut end = lx.pos;
    lx.skip_space();
    if data.get(lx.pos) == Some(&b'%') {
        if let Some(t) = lx.next_raw() {
            end = t.span.end;
        }
    }
    Ok(Header { at, major, minor, span: Span::new(at, end) })
}

// what a locked file is opened with: a password, or the key a file with this very lock was opened with
enum Key<'a> {
    Password(&'a str),
    Held(&'a crate::crypt::Crypt, Dict),
}

impl Document {
    /// Reads `data` as a PDF, to the limits and stopping when `cancel` says.
    /// A file with a damaged cross-reference is read by scanning it
    /// (`RevisionKind::Repaired`) and says so in `warnings`
    pub fn open(data: impl Into<Arc<Vec<u8>>>, limits: Limits, cancel: &Cancel) -> Result<Document> {
        Self::open_with(data, "", limits, cancel)
    }

    /// The same of a file that wants a password (`Error::Encrypted`), the user's or the owner's. It is not kept
    pub fn open_with(data: impl Into<Arc<Vec<u8>>>, password: &str, limits: Limits, cancel: &Cancel) -> Result<Document> {
        Self::open_by(data.into(), Key::Password(password), limits, cancel)
    }

    /// This file as it was changed: opened with the key this one was opened with, if it has the same lock
    pub fn changed(&self, data: impl Into<Arc<Vec<u8>>>, cancel: &Cancel) -> Result<Document> {
        let key = match &self.crypt {
            Some(c) => Key::Held(c, self.lock_dict().ok_or(Error::Cipher)?),
            None => Key::Password(""),
        };
        let new = Self::open_by(data.into(), key, self.limits.clone(), cancel)?;
        // after an update its layers have the numbers they had, and stay as the person has them
        if let Some(l) = self.switched().filter(|_| new.data.starts_with(&self.data)) {
            new.switch(Some(l));
        }
        Ok(new)
    }

    pub(crate) fn switched(&self) -> Option<Layers> {
        self.switched.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub(crate) fn switch(&self, to: Option<Layers>) {
        *self.switched.lock().unwrap_or_else(|e| e.into_inner()) = to;
    }

    // `data` as it came: a copy of a large file takes as long as reading it
    fn open_by(data: Arc<Vec<u8>>, key: Key, limits: Limits, cancel: &Cancel) -> Result<Document> {
        cancel.check()?;
        if data.len() > limits.file_bytes {
            return Err(Error::Limit("file size"));
        }
        let header = header_of(&data)?;
        let mut warnings = vec![];
        let mut doc = match Self::by_xref(&data, &header, &limits, cancel, &mut warnings) {
            Ok(d) => d,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e @ Error::Limit(_)) => return Err(e),
            Err(e) => {
                warnings.push(Warning { at: 0, what: format!("the cross-reference data could not be read ({e}): the file was scanned") });
                Self::by_scan(&data, &header, &limits, cancel, &mut warnings)?
            }
        };
        doc.warnings = warnings;
        if let Some(enc) = doc.trailer.get(&Name::new("Encrypt")).cloned() {
            doc.unlock(&enc, key)?;
        }
        if doc.revisions.iter().any(|r| r.kind == RevisionKind::Repaired) {
            doc.gather(cancel)?;
        }
        doc.crown();
        if doc.root().is_none() {
            return Err(Error::Syntax { at: 0, what: "the file has no document catalog" });
        }
        Ok(doc)
    }

    fn empty(data: Arc<Vec<u8>>, header: Header, limits: Limits) -> Document {
        Document {
            data, header, revisions: vec![], index: BTreeMap::new(), parsed: HashMap::new(), trailer: Dict::new(),
            warnings: vec![], limits, crypt: None, owners: HashMap::new(), trailing: Span::default(), objstms: Mutex::new(HashMap::new()), compressed: Mutex::new(HashMap::new()), fonts: Mutex::default(), switched: Mutex::default(),
        }
    }

    // the cross-reference data as the file's end points to it, revision by revision
    fn by_xref(data: &Arc<Vec<u8>>, header: &Header, limits: &Limits, cancel: &Cancel, warnings: &mut Vec<Warning>) -> Result<Document> {
        let (mut at, _) = xref::find_startxref(data).ok_or(Error::Syntax { at: data.len(), what: "no startxref" })?;
        let mut newest_first: Vec<Revision> = vec![];
        let mut seen = HashSet::new();
        loop {
            cancel.check()?;
            if !seen.insert(at) {
                warnings.push(Warning { at, what: "the /Prev chain leads back to itself".into() });
                break;
            }
            if newest_first.len() >= limits.revisions {
                return Err(Error::Limit("revisions"));
            }
            // offsets count from the header when bytes come before it
            let rev = xref::read_section(data, at, limits, cancel).or_else(|e| if header.at > 0 { xref::read_section(data, at + header.at, limits, cancel) } else { Err(e) })?;
            let prev = rev.prev;
            newest_first.push(rev);
            match prev {
                Some(p) => at = p,
                None => break,
            }
        }
        let mut doc = Document::empty(data.clone(), header.clone(), limits.clone());
        newest_first.reverse();
        doc.revisions = newest_first;
        // the current view: the newest entry of each number
        let mut decided: HashSet<u32> = HashSet::new();
        let mut view: BTreeMap<u32, (usize, Entry)> = BTreeMap::new();
        for (i, rev) in doc.revisions.iter().enumerate().rev() {
            for (n, e) in &rev.entries {
                if decided.insert(*n) && !matches!(e, Entry::Free { .. }) {
                    view.insert(*n, (i, *e));
                }
            }
        }
        doc.trailer = {
            let mut t = Dict::new();
            for rev in &doc.revisions {
                for (k, v) in &rev.trailer {
                    t.insert(k.clone(), v.clone());
                }
            }
            t
        };
        doc.locate_all(view, cancel, warnings, true)?;
        doc.trailing = Span::new(doc.revisions.last().map_or(0, |r| r.end).min(data.len()), data.len());
        Ok(doc)
    }

    // each entry's object read where it should be, to know its bytes; an entry that leads to something
    // else is a damaged cross-reference (the caller then scans the file)
    fn locate_all(&mut self, view: BTreeMap<u32, (usize, Entry)>, cancel: &Cancel, warnings: &mut Vec<Warning>, strict: bool) -> Result<()> {
        let data = self.data.clone();
        let base = self.header.at;
        let mut count = 0usize;
        for (num, (rev, entry)) in view {
            count += 1;
            if count > self.limits.objects {
                return Err(Error::Limit("objects"));
            }
            if count % 1024 == 0 {
                cancel.check()?;
            }
            match entry {
                Entry::InUse { offset, gen } => {
                    let mut got = None;
                    for off in [offset, offset.saturating_add(base)] {
                        if off >= data.len() {
                            continue;
                        }
                        let mut p = Parser::new(&data, off, self.limits.nesting);
                        match p.indirect(&mut |_| None) {
                            Ok(ind) if ind.id.num == num => {
                                got = Some((ind, p.warnings));
                                break;
                            }
                            Err(e @ Error::Limit(_)) => return Err(e),
                            _ => {}
                        }
                    }
                    let Some((ind, w)) = got else {
                        if strict {
                            return Err(Error::Syntax { at: offset, what: "a cross-reference entry leads to no such object" });
                        }
                        continue;
                    };
                    for (at, what) in w {
                        if warnings.len() < 200 {
                            warnings.push(Warning { at, what: format!("object {num}: {what}") });
                        }
                    }
                    let id = ObjId::new(num, gen);
                    self.index.insert(num, Located { id, location: Location::File { span: ind.span }, revision: rev });
                    self.parsed.insert(num, Arc::new(ind.object));
                }
                Entry::InStream { stream, index } => {
                    self.index.insert(num, Located { id: ObjId::new(num, 0), location: Location::InStream { stream, index }, revision: rev });
                }
                Entry::Free { .. } => {}
            }
        }
        Ok(())
    }

    // a file with no cross-reference that can be read: every `n g obj` found by scanning, the last of each number standing
    fn by_scan(data: &Arc<Vec<u8>>, header: &Header, limits: &Limits, cancel: &Cancel, warnings: &mut Vec<Warning>) -> Result<Document> {
        let mut doc = Document::empty(data.clone(), header.clone(), limits.clone());
        let mut entries: BTreeMap<u32, Entry> = BTreeMap::new();
        let mut trailers: Vec<Dict> = vec![];
        let mut pos = header.at;
        let mut count = 0usize;
        while let Some(p) = find(data, pos, b"obj") {
            count += 1;
            if count % 1024 == 0 {
                cancel.check()?;
            }
            pos = p + 3;
            // `endobj` and words that merely contain `obj`
            if p >= 3 && &data[p - 3..p] == b"end" || data.get(p + 3).is_some_and(|b| !crate::lexer::is_space(*b) && !crate::lexer::is_delim(*b)) {
                continue;
            }
            // the two numbers before it
            let mut s = p;
            let back_num = |s: &mut usize| -> bool {
                while *s > 0 && crate::lexer::is_space(data[*s - 1]) { *s -= 1; }
                let e = *s;
                while *s > 0 && data[*s - 1].is_ascii_digit() { *s -= 1; }
                *s < e
            };
            if !back_num(&mut s) || !back_num(&mut s) {
                continue;
            }
            let mut p2 = Parser::new(data, s, limits.nesting);
            let Ok(ind) = p2.indirect(&mut |_| None) else { continue };
            // go on after the object, not into its stream
            pos = ind.span.end.max(pos);
            if entries.len() >= limits.objects {
                return Err(Error::Limit("objects"));
            }
            entries.insert(ind.id.num, Entry::InUse { offset: s, gen: ind.id.gen });
            if let Object::Stream(st) = &ind.object {
                if st.dict.get(&Name::new("Type")).and_then(Object::as_name).is_some_and(|n| n == "XRef") {
                    trailers.push(st.dict.clone());
                }
            }
        }
        // `trailer` dictionaries
        let mut at = header.at;
        while let Some(t) = find(data, at, b"trailer") {
            at = t + 7;
            if let Ok(Object::Dict(d)) = Parser::new(data, at, limits.nesting).object() {
                trailers.push(d);
            }
        }
        let mut trailer = Dict::new();
        for t in &trailers {
            for (k, v) in t {
                trailer.insert(k.clone(), v.clone());
            }
        }
        let view = entries.iter().map(|(n, e)| (*n, (0usize, *e))).collect();
        doc.revisions = vec![Revision {
            kind: RevisionKind::Repaired, startxref: 0, startxref_span: Span::default(), xref_span: Span::default(),
            trailer: trailer.clone(), trailer_span: Span::default(), prev: None, entries, end: data.len(),
        }];
        doc.locate_all(view, cancel, warnings, false)?;
        doc.trailer = trailer;
        doc.trailing = Span::new(data.len(), data.len());
        Ok(doc)
    }

    // after a scan, and with the lock open: the objects in object streams, each of which says what it holds. Of two of a number the one further on in the file is the newer
    fn gather(&mut self, cancel: &Cancel) -> Result<()> {
        let is = |o: &Object, kind: &str| o.as_dict().and_then(|d| d.get(&Name::new("Type"))).and_then(Object::as_name).is_some_and(|t| t == kind);
        let start = |l: &Located| match l.location { Location::File { span } => span.start, Location::InStream { .. } => 0 };
        let mut streams: Vec<(usize, u32)> = self.index.iter().filter(|(n, _)| self.parsed.get(n).is_some_and(|o| is(o, "ObjStm"))).map(|(n, l)| (start(l), *n)).collect();
        streams.sort_unstable();
        for (at, sn) in streams {
            cancel.check()?;
            let Ok(os) = self.open_objstm(sn) else { continue };
            for (i, (n, _)) in os.items.iter().enumerate() {
                if self.index.get(n).is_some_and(|l| start(l) >= at && !matches!(l.location, Location::InStream { .. })) {
                    continue;
                }
                if self.index.len() >= self.limits.objects {
                    return Err(Error::Limit("objects"));
                }
                self.revisions[0].entries.insert(*n, Entry::InStream { stream: sn, index: i as u32 });
                self.index.insert(*n, Located { id: ObjId::new(*n, 0), location: Location::InStream { stream: sn, index: i as u32 }, revision: 0 });
            }
        }
        Ok(())
    }

    // a catalog where the one the file names is not to be read: another of it, or one of our own
    fn crown(&mut self) {
        if self.catalog().is_ok_and(|c| matches!(&*c, Object::Dict(_))) {
            return;
        }
        let is = |o: &Object, kind: &str| o.as_dict().and_then(|d| d.get(&Name::new("Type"))).and_then(Object::as_name).is_some_and(|t| t == kind);
        // the catalog is the object that says so
        let of_kind = |kind: &str| self.index.keys().copied().find(|n| self.get(ObjId::new(*n, 0)).is_ok_and(|o| is(&o, kind)));
        let root = match of_kind("Catalog") {
            Some(n) => n,
            None => {
                let new = self.index.keys().next_back().and_then(|n| n.checked_add(1)).filter(|_| of_kind("Page").is_some());
                let Some(new) = new else { return };
                let mut catalog = Dict::from([(Name::new("Type"), Object::Name(Name::new("Catalog")))]);
                // the node over all pages, where it is plain which that is
                let mut tops = self.index.values().filter(|l| self.get(l.id).is_ok_and(|o| is(&o, "Pages") && o.as_dict().is_some_and(|d| d.contains_key(&Name::new("Kids")) && !d.contains_key(&Name::new("Parent")))));
                if let (Some(top), None) = (tops.next(), tops.next()) {
                    catalog.insert(Name::new("Pages"), Object::Ref(top.id));
                }
                self.parsed.insert(new, Arc::new(Object::Dict(catalog)));
                self.index.insert(new, Located { id: ObjId::new(new, 0), location: Location::File { span: Span::default() }, revision: 0 });
                self.warnings.push(Warning { at: 0, what: "the document catalog is missing".into() });
                new
            }
        };
        self.trailer.insert(Name::new("Root"), Object::Ref(ObjId::new(root, 0)));
    }

    // an encrypted file: the key from the password, every string opened where it lies, and each stream's
    // owner noted for when its bytes are asked for. A file that wants another password stays `Encrypted`
    fn unlock(&mut self, enc: &Object, key: Key) -> Result<()> {
        let enc_id = enc.as_ref();
        let dict = match &*self.resolve(enc) {
            Object::Dict(d) => d.clone(),
            _ => return Err(Error::Cipher),
        };
        let id0 = match self.trailer.get(&Name::new("ID")).map(|o| self.resolve(o)).as_deref() {
            Some(Object::Array(a)) => match a.first() {
                Some(Object::String(s)) => s.bytes.clone(),
                _ => vec![],
            },
            _ => vec![],
        };
        let c = match key {
            Key::Password(password) => crate::crypt::Crypt::open(&dict, &id0, enc_id, password).map_err(|e| match e {
                crate::crypt::Locked::Password => Error::Encrypted,
                crate::crypt::Locked::Unknown => Error::Cipher,
            })?,
            Key::Held(c, of) if of == dict => c.clone().of(enc_id),
            Key::Held(..) => return Err(Error::Encrypted),
        };
        let mut parsed = HashMap::with_capacity(self.parsed.len());
        for (num, obj) in &self.parsed {
            let id = self.index.get(num).map_or(ObjId::new(*num, 0), |l| l.id);
            if enc_id.is_some_and(|e| e.num == *num) {
                parsed.insert(*num, obj.clone());
                continue;
            }
            if let Object::Stream(s) = &**obj {
                if let StreamData::InFile(span) = &s.data {
                    self.owners.insert(span.start, id);
                }
            }
            parsed.insert(*num, Arc::new(c.strings(id, obj)));
        }
        self.parsed = parsed;
        self.crypt = Some(c);
        Ok(())
    }

    // whether a stream's bytes are encrypted: not a cross-reference stream, not a metadata stream the file leaves
    // clear, and not one that names the Crypt filter (this reads only the identity one)
    fn stream_is_encrypted(&self, d: &Dict) -> bool {
        let ty = d.get(&Name::new("Type")).and_then(Object::as_name).and_then(Name::as_str);
        if ty == Some("XRef") || (ty == Some("Metadata") && self.crypt.as_ref().is_some_and(|c| !c.encrypt_metadata)) {
            return false;
        }
        let has_crypt = match d.get(&Name::new("Filter")) {
            Some(Object::Name(n)) => n.as_str() == Some("Crypt"),
            Some(Object::Array(a)) => a.iter().any(|f| f.as_name().and_then(Name::as_str) == Some("Crypt")),
            _ => false,
        };
        !has_crypt
    }

    /// Whether the file has a lock, one that any password opens or none
    pub fn has_lock(&self) -> bool {
        self.crypt.is_some()
    }

    /// Whether what is added to the file can be locked as the rest is
    pub fn may_seal(&self) -> bool {
        self.crypt.as_ref().is_none_or(|c| c.may_seal())
    }

    /// The dictionary that says how the file is locked
    pub fn lock_dict(&self) -> Option<Dict> {
        self.resolve(self.trailer.get(&Name::new("Encrypt"))?).as_dict().cloned()
    }

    /// `o` as it is written into this file as object `id`: locked, if the file is. A stream's bytes are given open
    /// in it (`Owned`), and its length is set. None: it cannot be
    pub fn sealed<'a>(&self, id: ObjId, o: &'a Object) -> Option<Cow<'a, Object>> {
        let Some(c) = &self.crypt else { return Some(Cow::Borrowed(o)) };
        let mut new = c.seal_strings(id, o)?;
        if let (Object::Stream(new), Object::Stream(was)) = (&mut new, o) {
            let StreamData::Owned(data) = &was.data else { return None };
            if self.stream_is_encrypted(&was.dict) {
                let data = c.seal_stream(id, data)?;
                new.dict.insert(Name::new("Length"), Object::Int(data.len() as i64));
                new.data = StreamData::Owned(data);
            }
        }
        Some(Cow::Owned(new))
    }

    fn open_objstm(&self, num: u32) -> Result<Arc<ObjStm>> {
        if let Some(o) = self.objstms.lock().unwrap_or_else(|e| e.into_inner()).get(&num) {
            return Ok(o.clone());
        }
        let obj = self.parsed.get(&num).ok_or(Error::Missing(ObjId::new(num, 0)))?.clone();
        let Object::Stream(s) = &*obj else { return Err(Error::Syntax { at: 0, what: "an object stream is no stream" }) };
        let n = self.resolve_i64(s.dict.get(&Name::new("N"))).unwrap_or(0).clamp(0, self.limits.objects as i64) as usize;
        let first = self.resolve_i64(s.dict.get(&Name::new("First"))).unwrap_or(0).max(0) as usize;
        let bytes = self.stream_data(&obj, &Cancel::new())?;
        let mut lx = Lexer::new(&bytes, 0);
        let mut items = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            let (Some(Token { kind: TokenKind::Int(num), .. }), Some(Token { kind: TokenKind::Int(off), .. })) = (lx.next_token(), lx.next_token()) else { break };
            items.push((num.clamp(0, u32::MAX as i64) as u32, off.max(0) as usize));
        }
        let os = Arc::new(ObjStm { data: bytes, items, first });
        self.objstms.lock().unwrap_or_else(|e| e.into_inner()).insert(num, os.clone());
        Ok(os)
    }

    fn resolve_i64(&self, o: Option<&Object>) -> Option<i64> {
        match o? {
            Object::Ref(r) => self.get(*r).ok().and_then(|o| o.as_i64()),
            o => o.as_i64(),
        }
    }

    /// The catalog's reference, from the trailer
    pub fn root(&self) -> Option<ObjId> {
        self.trailer.get(&Name::new("Root"))?.as_ref()
    }

    /// An object by name. A reference to an object the file does not have
    /// is an error here (`resolve` reads it as null, as the specification says)
    pub fn get(&self, id: ObjId) -> Result<Arc<Object>> {
        let loc = self.index.get(&id.num).ok_or(Error::Missing(id))?;
        match &loc.location {
            Location::File { .. } => self.parsed.get(&id.num).cloned().ok_or(Error::Missing(id)),
            Location::InStream { stream, index } => {
                if let Some(o) = self.compressed.lock().unwrap_or_else(|e| e.into_inner()).get(&id.num) {
                    return Ok(o.clone());
                }
                let os = self.open_objstm(*stream)?;
                // the entry's index, or the number where the index is wrong
                let at = os.items.get(*index as usize).filter(|(n, _)| *n == id.num).or_else(|| os.items.iter().find(|(n, _)| *n == id.num)).ok_or(Error::Missing(id))?;
                let mut p = Parser::new(&os.data, os.first.saturating_add(at.1), self.limits.nesting);
                let o = Arc::new(p.object()?);
                self.compressed.lock().unwrap_or_else(|e| e.into_inner()).insert(id.num, o.clone());
                Ok(o)
            }
        }
    }

    /// The font that an entry of a page's `/Font` names
    pub(crate) fn font(&self, entry: &Object, cancel: &Cancel) -> Option<Arc<Font>> {
        let id = if let Object::Ref(r) = entry { Some(*r) } else { None };
        let kept = || self.fonts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = id.and_then(|id| kept().0.get(&id).cloned()) {
            return Some(f);
        }
        let f = Arc::new(Font::load(self, self.resolve(entry).as_dict()?, cancel));
        // one read while the work was stopped may lack its letters
        if let (Some(id), false) = (id, cancel.stopped()) {
            let size = f.held();
            let mut k = kept();
            if k.0.len() >= FONTS || k.1 + size > FONT_BYTES {
                *k = Default::default();
            }
            if size <= FONT_BYTES && k.0.insert(id, f.clone()).is_none() {
                k.1 += size;
            }
        }
        Some(f)
    }

    /// An object, or what a reference leads to (a chain of them, bounded), or null
    pub fn resolve(&self, o: &Object) -> Arc<Object> {
        let mut cur = Arc::new(o.clone());
        for _ in 0..32 {
            let Object::Ref(r) = &*cur else { return cur };
            cur = match self.get(*r) {
                Ok(n) => n,
                Err(_) => return Arc::new(Object::Null),
            };
        }
        Arc::new(Object::Null)
    }

    /// The value of a key of a dictionary, with a reference followed
    pub fn dict_get(&self, d: &Dict, key: &str) -> Option<Arc<Object>> {
        d.get(&Name::new(key)).map(|o| self.resolve(o)).filter(|o| !matches!(**o, Object::Null))
    }

    /// The bytes a stream object carries, as written (filters not undone)
    pub fn stream_raw(&self, o: &Object) -> Option<&[u8]> {
        let Object::Stream(s) = o else { return None };
        match &s.data {
            StreamData::InFile(span) => span.of(&self.data),
            StreamData::Owned(_) => None,
        }
    }

    /// The same as the file has them behind its lock, if it has one
    pub fn stream_opened<'a>(&'a self, o: &'a Object) -> Option<Cow<'a, [u8]>> {
        let Object::Stream(s) = o else { return None };
        let span = match &s.data {
            StreamData::Owned(v) => return Some(Cow::Borrowed(v)),
            StreamData::InFile(span) => span,
        };
        let raw = span.of(&self.data)?;
        Some(match (&self.crypt, self.owners.get(&span.start)) {
            (Some(c), Some(id)) if self.stream_is_encrypted(&s.dict) => Cow::Owned(c.stream(*id, raw)),
            _ => Cow::Borrowed(raw),
        })
    }

    /// The data of a stream, its filters undone (up to a picture filter: see `filters::decode`)
    pub fn stream_data(&self, o: &Object, cancel: &Cancel) -> Result<Vec<u8>> {
        Ok(self.stream_decoded(o, cancel)?.data)
    }

    pub fn stream_decoded(&self, o: &Object, cancel: &Cancel) -> Result<filters::Decoded> {
        let Object::Stream(s) = o else { return Err(Error::Syntax { at: 0, what: "not a stream" }) };
        let raw = self.stream_opened(o).ok_or(Error::Syntax { at: 0, what: "a stream past the end of the file" })?;
        // the entries of /Filter and /DecodeParms may be references
        let mut dict = Dict::new();
        for k in ["Filter", "F", "DecodeParms", "DP"] {
            if let Some(v) = s.dict.get(&Name::new(k)) {
                let v = self.resolve(v);
                let v = match &*v {
                    Object::Array(a) => Object::Array(a.iter().map(|x| (*self.resolve(x)).clone()).collect()),
                    other => other.clone(),
                };
                dict.insert(Name::new(k), v);
            }
        }
        filters::decode(&raw, &filters::chain(&dict), &self.limits, cancel)
    }

    /// The file's bytes, as they were read: every `Span` here is an offset into them
    pub fn data(&self) -> &[u8] {
        &self.data
    }
    pub fn header(&self) -> &Header {
        &self.header
    }
    /// Oldest first: the file as first written, then each update
    pub fn revisions(&self) -> &[Revision] {
        &self.revisions
    }
    /// The trailer of the newest revision, with what an older one gave that it did not repeat (`/Root`, `/Info`, `/ID`, `/Encrypt`)
    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
    pub fn limits(&self) -> &Limits {
        &self.limits
    }
    /// What follows the last `%%EOF`
    pub fn trailing(&self) -> Span {
        self.trailing
    }
    /// The next object number never used: the trailer's `/Size`, raised to
    /// one past the highest number any revision names (at the very top, 4294967295,
    /// there is none past it and this stays there). A new object takes this
    pub fn size(&self) -> u32 {
        let named = self.index.keys().next_back().map_or(0, |n| n.saturating_add(1));
        let all = self.revisions.iter().flat_map(|r| r.entries.keys()).next_back().map_or(0, |n| n.saturating_add(1));
        let declared = self.trailer.get(&crate::Name::new("Size")).and_then(Object::as_i64).unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
        named.max(all).max(declared)
    }
    /// Every object in the current view, by number
    pub fn located(&self) -> impl Iterator<Item = &Located> {
        self.index.values()
    }
    pub fn locate(&self, num: u32) -> Option<&Located> {
        self.index.get(&num)
    }
    /// The bytes an object was written as (`n g obj` to `endobj`), when it is
    /// a plain object of the file
    pub fn raw(&self, num: u32) -> Option<&[u8]> {
        match &self.index.get(&num)?.location {
            Location::File { span } => span.of(&self.data),
            Location::InStream { .. } => None,
        }
    }
}
