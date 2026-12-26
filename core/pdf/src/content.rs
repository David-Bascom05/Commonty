//! A content stream as a list of operations (7.8.2, 8.2): operands, then the operator. Inline images are one
//! operation with their data. Reading is lenient: a stray byte is skipped.
use crate::cancel::Cancel;
use crate::error::Result;
use crate::lexer::{is_space, TokenKind};
use crate::object::{Dict, Name, Object};
use crate::parse::Parser;

#[derive(Clone, Debug)]
pub struct Op {
    pub operator: Vec<u8>,
    pub operands: Vec<Object>,
    /// for `BI`: the image's bytes (its dictionary is the one operand)
    pub inline: Option<Vec<u8>>,
    /// where it is written: from its first operand to the end of its operator
    pub at: std::ops::Range<usize>,
}

impl Op {
    pub fn is(&self, name: &str) -> bool {
        self.operator == name.as_bytes()
    }
    pub fn num(&self, i: usize) -> f64 {
        self.operands.get(i).and_then(Object::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0)
    }
}

/// Every operation of `data`, at most `max` of them (the page's operator limit)
pub fn operations(data: &[u8], max: u64, nesting: usize, cancel: &Cancel) -> Result<Vec<Op>> {
    let mut p = Parser::new(data, 0, nesting);
    let mut ops: Vec<Op> = vec![];
    let mut operands: Vec<Object> = vec![];
    let mut from = None;
    loop {
        if ops.len() as u64 >= max {
            return Err(crate::Error::Limit("operators"));
        }
        if ops.len() % 4096 == 0 {
            cancel.check()?;
        }
        let save = p.lex.pos;
        let Some(t) = p.lex.next_token() else { break };
        match t.kind {
            TokenKind::Keyword(k) if !matches!(k.as_slice(), b"true" | b"false" | b"null") => {
                if k == b"BI" {
                    let (dict, data_bytes) = inline_image(&mut p);
                    ops.push(Op { operator: k, operands: vec![Object::Dict(dict)], inline: Some(data_bytes), at: from.take().unwrap_or(t.span.start)..p.lex.pos });
                } else {
                    ops.push(Op { operator: k, operands: std::mem::take(&mut operands), inline: None, at: from.take().unwrap_or(t.span.start)..p.lex.pos });
                }
                operands.clear();
            }
            _ => {
                p.lex.pos = save;
                from.get_or_insert(t.span.start);
                match p.object() {
                    Ok(o) => {
                        // an operand list longer than any operator takes is junk
                        if operands.len() < 512 {
                            operands.push(o);
                        }
                    }
                    Err(crate::Error::Limit(_)) => { operands.clear(); p.lex.pos = (save + 1).min(data.len()); }
                    Err(_) => { p.lex.pos = (save + 1).min(data.len()); }
                }
            }
        }
    }
    Ok(ops)
}

// `BI` key value ... `ID` bytes `EI`
fn inline_image(p: &mut Parser) -> (Dict, Vec<u8>) {
    let mut d = Dict::new();
    loop {
        let save = p.lex.pos;
        let Some(t) = p.lex.next_token() else { return (d, vec![]) };
        match t.kind {
            TokenKind::Keyword(k) if k == b"ID" => break,
            TokenKind::Name(key) => {
                if let Ok(v) = p.object() {
                    d.insert(Name(key), v);
                }
            }
            _ => { if p.lex.pos == save { p.lex.pos += 1; } }
        }
    }
    let data = p.lex.data;
    // one white-space byte after ID, then the data up to a `EI` that stands alone
    let start = (p.lex.pos + 1).min(data.len());
    let mut i = start;
    while i + 1 < data.len() {
        if data[i] == b'E' && data[i + 1] == b'I' && (i == start || is_space(data[i - 1])) && data.get(i + 2).is_none_or(|b| is_space(*b)) {
            let end = if i > start && is_space(data[i - 1]) { i - 1 } else { i };
            p.lex.pos = i + 2;
            return (d, data[start..end].to_vec());
        }
        i += 1;
    }
    p.lex.pos = data.len();
    (d, data[start..].to_vec())
}
