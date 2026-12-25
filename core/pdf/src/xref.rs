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

// ---- reading ----

use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::filters;
use crate::lexer::{Lexer, Token, TokenKind};
use crate::limits::Limits;
use crate::object::{Name, Object, StreamData};
use crate::parse::{find, Parser};

fn int_of(t: Option<Token>) -> Option<i64> {
    match t?.kind {
        TokenKind::Int(i) => Some(i),
        _ => None,
    }
}

/// The offset `startxref` names, searched from the end of the file, with the
/// span of `startxref`, the number and `%%EOF`
pub fn find_startxref(data: &[u8]) -> Option<(usize, Span)> {
    let at = crate::parse::rfind(data, data.len(), b"startxref")?;
    let mut lx = Lexer::new(data, at + 9);
    let n = int_of(lx.next_token())?;
    let after = lx.pos;
    let eof = find(data, after, b"%%EOF").map(|p| p + 5).filter(|p| p - after < 64).unwrap_or(after);
    Some((usize::try_from(n).ok()?, Span::new(at, eof)))
}

/// One cross-reference section at `at`: a table with its trailer, or a
/// cross-reference stream. For a hybrid file the stream the trailer names
/// (`/XRefStm`) is folded in.
pub fn read_section(data: &[u8], at: usize, limits: &Limits, cancel: &Cancel) -> Result<Revision> {
    let mut lx = Lexer::new(data, at);
    lx.skip_space();
    let start = lx.pos;
    let first = lx.next_token().ok_or(Error::Syntax { at, what: "no cross-reference section here" })?;
    let mut rev = match first.kind {
        TokenKind::Keyword(ref k) if k == b"xref" => read_table(data, start, lx.pos, limits, cancel)?,
        TokenKind::Int(_) => read_stream_section(data, start, limits, cancel)?,
        _ => return Err(Error::Syntax { at, what: "no cross-reference section here" }),
    };
    rev.startxref = at;
    // a hybrid file: the stream the table's trailer names holds the entries a table-only reader skips
    if let Some(off) = rev.trailer.get(&Name::new("XRefStm")).and_then(Object::as_i64).and_then(|o| usize::try_from(o).ok()) {
        if let Ok(h) = read_stream_section(data, off, limits, cancel) {
            for (n, e) in h.entries {
                if matches!(rev.entries.get(&n), None | Some(Entry::Free { .. })) {
                    rev.entries.insert(n, e);
                }
            }
            rev.kind = RevisionKind::Hybrid;
        }
    }
    // the `startxref` and `%%EOF` that end this revision
    let tail = rev.trailer_span.end;
    if let Some(p) = find(data, tail, b"startxref") {
        let mut l = Lexer::new(data, p + 9);
        let _ = l.next_token();
        let after = l.pos;
        let eof = find(data, after, b"%%EOF").map(|e| e + 5).filter(|e| e - after < 64).unwrap_or(after);
        rev.startxref_span = Span::new(p, eof);
        rev.end = eof;
    } else {
        rev.end = tail;
    }
    Ok(rev)
}

fn read_table(data: &[u8], start: usize, after_keyword: usize, limits: &Limits, cancel: &Cancel) -> Result<Revision> {
    let mut lx = Lexer::new(data, after_keyword);
    let mut entries = BTreeMap::new();
    let mut count = 0usize;
    let trailer_at;
    loop {
        cancel.check()?;
        let save = lx.pos;
        let Some(t) = lx.next_token() else { return Err(Error::Syntax { at: save, what: "the cross-reference table ends before its trailer" }) };
        match t.kind {
            TokenKind::Keyword(ref k) if k == b"trailer" => {
                trailer_at = t.span.start;
                break;
            }
            TokenKind::Int(first) => {
                let n = int_of(lx.next_token()).ok_or(Error::Syntax { at: save, what: "a cross-reference subsection has no count" })?;
                if !(0..=u32::MAX as i64).contains(&first) || n < 0 {
                    return Err(Error::Syntax { at: save, what: "a cross-reference subsection is not a range" });
                }
                for i in 0..n {
                    count += 1;
                    if count > limits.objects {
                        return Err(Error::Limit("objects"));
                    }
                    if count % 4096 == 0 {
                        cancel.check()?;
                    }
                    let (Some(a), Some(b), Some(Token { kind: TokenKind::Keyword(k), .. })) = (int_of(lx.next_token()), int_of(lx.next_token()), lx.next_token()) else {
                        return Err(Error::Syntax { at: lx.pos, what: "a cross-reference entry is cut short" });
                    };
                    let num = first.saturating_add(i).min(u32::MAX as i64) as u32;
                    let gen = b.clamp(0, u16::MAX as i64) as u16;
                    let e = match k.as_slice() {
                        b"n" => Entry::InUse { offset: usize::try_from(a).unwrap_or(usize::MAX), gen },
                        b"f" => Entry::Free { next: a.clamp(0, u32::MAX as i64) as u32, gen },
                        _ => return Err(Error::Syntax { at: lx.pos, what: "a cross-reference entry is neither n nor f" }),
                    };
                    entries.insert(num, e);
                }
            }
            _ => return Err(Error::Syntax { at: save, what: "something that is no subsection in a cross-reference table" }),
        }
    }
    let mut p = Parser::new(data, trailer_at + 7, limits.nesting);
    let trailer = match p.object()? {
        Object::Dict(d) => d,
        _ => return Err(Error::Syntax { at: trailer_at, what: "the trailer is no dictionary" }),
    };
    let tend = p.lex.pos;
    let prev = trailer.get(&Name::new("Prev")).and_then(Object::as_i64).and_then(|v| usize::try_from(v).ok());
    Ok(Revision {
        kind: RevisionKind::Table,
        startxref: start,
        startxref_span: Span::default(),
        xref_span: Span::new(start, trailer_at),
        trailer,
        trailer_span: Span::new(trailer_at, tend),
        prev,
        entries,
        end: tend,
    })
}

fn read_stream_section(data: &[u8], at: usize, limits: &Limits, cancel: &Cancel) -> Result<Revision> {
    let mut p = Parser::new(data, at, limits.nesting);
    let ind = p.indirect(&mut |_| None)?;
    let Object::Stream(s) = &ind.object else { return Err(Error::Syntax { at, what: "a cross-reference stream is no stream" }) };
    if s.dict.get(&Name::new("Type")).and_then(Object::as_name).is_none_or(|n| n != "XRef") {
        return Err(Error::Syntax { at, what: "a stream that is no cross-reference stream" });
    }
    let StreamData::InFile(span) = &s.data else { return Err(Error::Syntax { at, what: "a cross-reference stream without bytes" }) };
    let raw = span.of(data).ok_or(Error::Syntax { at, what: "a cross-reference stream past the end" })?;
    let dec = filters::decode(raw, &filters::chain(&s.dict), limits, cancel)?;
    let w: Vec<usize> = s.dict.get(&Name::new("W")).and_then(Object::as_array).map(|a| a.iter().map(|x| x.as_i64().unwrap_or(0).clamp(0, 8) as usize).collect()).unwrap_or_default();
    if w.len() != 3 {
        return Err(Error::Syntax { at, what: "a cross-reference stream has no /W" });
    }
    let size = s.dict.get(&Name::new("Size")).and_then(Object::as_i64).unwrap_or(0).max(0);
    let index: Vec<i64> = match s.dict.get(&Name::new("Index")).and_then(Object::as_array) {
        Some(a) => a.iter().map(|x| x.as_i64().unwrap_or(0)).collect(),
        None => vec![0, size],
    };
    let row = w[0] + w[1] + w[2];
    if row == 0 {
        return Err(Error::Syntax { at, what: "a cross-reference stream with empty rows" });
    }
    let field = |b: &[u8]| b.iter().fold(0u64, |a, x| (a << 8) | *x as u64);
    let mut entries = BTreeMap::new();
    let mut pos = 0;
    let mut count = 0usize;
    for pair in index.chunks(2) {
        let (first, n) = (pair[0], pair.get(1).copied().unwrap_or(0));
        if first < 0 || n < 0 {
            continue;
        }
        for i in 0..n {
            let Some(r) = dec.data.get(pos..pos + row) else { break };
            pos += row;
            count += 1;
            if count > limits.objects {
                return Err(Error::Limit("objects"));
            }
            if count % 4096 == 0 {
                cancel.check()?;
            }
            // a width of 0 for the type means type 1
            let kind = if w[0] == 0 { 1 } else { field(&r[..w[0]]) };
            let (a, b) = (field(&r[w[0]..w[0] + w[1]]), field(&r[w[0] + w[1]..]));
            let num = first.saturating_add(i).min(u32::MAX as i64) as u32;
            let e = match kind {
                0 => Entry::Free { next: a.min(u32::MAX as u64) as u32, gen: b.min(u16::MAX as u64) as u16 },
                1 => Entry::InUse { offset: usize::try_from(a).unwrap_or(usize::MAX), gen: b.min(u16::MAX as u64) as u16 },
                2 => Entry::InStream { stream: a.min(u32::MAX as u64) as u32, index: b.min(u32::MAX as u64) as u32 },
                _ => continue,
            };
            entries.insert(num, e);
        }
    }
    let prev = s.dict.get(&Name::new("Prev")).and_then(Object::as_i64).and_then(|v| usize::try_from(v).ok());
    Ok(Revision {
        kind: RevisionKind::Stream,
        startxref: at,
        startxref_span: Span::default(),
        xref_span: ind.span,
        trailer: s.dict.clone(),
        trailer_span: ind.span,
        prev,
        entries,
        end: ind.span.end,
    })
}
