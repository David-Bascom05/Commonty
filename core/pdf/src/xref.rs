//! The cross-reference data of a file (7.5.4, 7.5.8), kept revision by
//! revision as it was read: what each revision said, where, and what it
//! pointed back to, so the editor can add a revision after the last or write
//! the file anew without losing what it was.
use crate::object::{Dict, Span};
use std::collections::BTreeMap;

/// What a cross-reference entry says of one object number
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// on the free list: the next free number (0 ends it) and the generation
    /// the next object of this number takes
    Free { next: u32, gen: u16 },
    /// a plain object at a byte offset in the file
    InUse { offset: usize, gen: u16 },
    /// compressed in an object stream (7.5.7): that stream's number and the
    /// object's index in it (its generation is 0)
    InStream { stream: u32, index: u32 },
}

/// How a revision's cross-reference data was written
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionKind {
    /// a `xref` table and a `trailer`
    Table,
    /// a cross-reference stream
    Stream,
    /// a table whose trailer also names a cross-reference stream (`/XRefStm`)
    Hybrid,
    /// there was none that could be read: made by scanning the file for
    /// `n g obj` (so nothing here can be written back as an update)
    Repaired,
}

/// One cross-reference section with its trailer and what ends it: a file is
/// a first revision and one more for each incremental update (7.5.6)
#[derive(Clone, Debug)]
pub struct Revision {
    pub kind: RevisionKind,
    /// the offset `startxref` gave
    pub startxref: usize,
    /// `startxref`, the offset and `%%EOF`, as written
    pub startxref_span: Span,
    /// the table (from `xref` to the end of its subsections), or the
    /// cross-reference stream's indirect object
    pub xref_span: Span,
    /// the `trailer` dictionary, or the cross-reference stream's dictionary
    pub trailer: Dict,
    /// `trailer << ... >>` as written; for a stream, the same as `xref_span`
    pub trailer_span: Span,
    /// the `/Prev` before this one
    pub prev: Option<usize>,
    /// what this revision says of the object numbers it names (not the older
    /// ones it leaves as they were)
    pub entries: BTreeMap<u32, Entry>,
    /// where the file's bytes for this revision end: after its `%%EOF`
    pub end: usize,
}
