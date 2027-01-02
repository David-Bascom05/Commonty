//! The values a PDF is made of (ISO 32000-1, 7.3), as they were read.
use std::collections::BTreeMap;
use std::ops::Range;

/// Where bytes are in the file the document was read from: `start..end`
/// (end not included). What an object was written as is kept as a span, so
/// an object nobody changed can be written back by copying it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end: end.max(start) }
    }
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
    /// The bytes it names in `data`, or none when it reaches past them
    pub fn of<'a>(&self, data: &'a [u8]) -> Option<&'a [u8]> {
        data.get(self.start..self.end)
    }
}

/// An indirect object's name: its number and its generation (7.3.10). The
/// numbering of a file is these, from 1; the generation is nearly always 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjId {
    pub num: u32,
    pub gen: u16,
}

impl ObjId {
    pub fn new(num: u32, gen: u16) -> ObjId {
        ObjId { num, gen }
    }
}

/// A name object, `/Like#20This`, with the `#xx` escapes undone. The bytes
/// are what the name says (not necessarily UTF-8).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(pub Vec<u8>);

impl Name {
    pub fn new(s: &str) -> Name {
        Name(s.as_bytes().to_vec())
    }
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.0 == other.as_bytes()
    }
}

/// A string object: its bytes, and whether it was written in hexadecimal
/// (`<48656C6C6F>`) or literally (`(Hello)`), so it is written back as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfString {
    pub bytes: Vec<u8>,
    pub hex: bool,
}

/// A dictionary: names to objects, in the order the keys sort (the order a
/// file wrote them in is the span's business, not the value's).
pub type Dict = BTreeMap<Name, Object>;

/// Where a stream's bytes are
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamData {
    /// In the file, as written (filters not undone): the bytes between
    /// `stream` and `endstream`
    InFile(Span),
    /// Held here: bytes the file does not carry (a stream made or changed by
    /// the editor, or read out of an object stream's neighbour)
    Owned(Vec<u8>),
}

/// A stream object (7.3.8): its dictionary and its bytes, encoded as written.
/// `/Length` in the dictionary is what the file said; the data's own length is
/// what was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub dict: Dict,
    pub data: StreamData,
}

/// Any object (7.3). Numbers keep integer and real apart, as a file does.
#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    String(PdfString),
    Name(Name),
    Array(Vec<Object>),
    Dict(Dict),
    Stream(Stream),
    Ref(ObjId),
}

impl Object {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Object::Int(i) => Some(*i),
            Object::Real(r) if r.fract() == 0.0 && r.abs() < 9e15 => Some(*r as i64),
            _ => None,
        }
    }
    /// An integer or a real, as a real
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Object::Int(i) => Some(*i as f64),
            Object::Real(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_name(&self) -> Option<&Name> {
        if let Object::Name(n) = self { Some(n) } else { None }
    }
    pub fn as_array(&self) -> Option<&[Object]> {
        if let Object::Array(a) = self { Some(a) } else { None }
    }
    /// A dictionary, or a stream's dictionary
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Object::Dict(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }
    pub fn as_ref(&self) -> Option<ObjId> {
        if let Object::Ref(r) = self { Some(*r) } else { None }
    }
}
