//! A PDF as it was read: its bytes, its header, its revisions and a way to
//! each object by number. The editor starts here.
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::object::{Dict, ObjId, Object, Span};
use crate::xref::Revision;
use std::collections::BTreeMap;
use std::sync::Arc;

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
    data: Arc<[u8]>,
    header: Header,
    revisions: Vec<Revision>,
    // the current view: each number's newest entry that is not free
    index: BTreeMap<u32, Located>,
    trailer: Dict,
    warnings: Vec<Warning>,
    limits: Limits,
    // after the last revision's `%%EOF`: bytes the file carries that are none of it
    trailing: Span,
}

impl Document {
    /// Reads `data` as a PDF, to the limits and stopping when `cancel` says.
    /// A file with a damaged cross-reference is read by scanning it
    /// (`RevisionKind::Repaired`) and says so in `warnings`
    pub fn open(data: Vec<u8>, limits: Limits, cancel: &Cancel) -> Result<Document> {
        cancel.check()?;
        if data.len() > limits.file_bytes {
            return Err(Error::Limit("file size"));
        }
        let _ = (&data, &limits);
        Err(Error::Unsupported("the parser is not written yet"))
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
    /// one past the highest number any revision names. A new object takes this
    pub fn size(&self) -> u32 {
        let named = self.index.keys().next_back().map_or(0, |n| n + 1);
        let all = self.revisions.iter().flat_map(|r| r.entries.keys()).next_back().map_or(0, |n| n + 1);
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
