//! Objects out of tokens (7.3): direct objects, and the indirect object with
//! its stream, as a file wrote them. Lenient where readers have to be (a
//! wrong `/Length`, a missing `endobj`), strict about nesting.
use crate::error::{Error, Result};
use crate::lexer::{Lexer, Token, TokenKind};
use crate::object::{Dict, Name, ObjId, Object, PdfString, Span, Stream, StreamData};

/// What `Parser::indirect` found: the object, and the bytes it was written as
#[derive(Clone, Debug, PartialEq)]
pub struct Indirect {
    pub id: ObjId,
    pub object: Object,
    /// `n g obj` to `endobj` (to the end of the last thing read when `endobj` is missing)
    pub span: Span,
}

pub struct Parser<'a> {
    pub lex: Lexer<'a>,
    max_nesting: usize,
    /// things read round, with where
    pub warnings: Vec<(usize, &'static str)>,
}

impl<'a> Parser<'a> {
    pub fn new(data: &'a [u8], pos: usize, max_nesting: usize) -> Parser<'a> {
        Parser { lex: Lexer::new(data, pos), max_nesting, warnings: vec![] }
    }

    fn syntax(&self, what: &'static str) -> Error {
        Error::Syntax { at: self.lex.pos, what }
    }

    /// A direct object: what a dictionary value, an array element or a
    /// trailer holds. `n g R` is a reference.
    pub fn object(&mut self) -> Result<Object> {
        self.object_at(0)
    }

    fn object_at(&mut self, depth: usize) -> Result<Object> {
        if depth > self.max_nesting {
            return Err(Error::Limit("nesting"));
        }
        let Some(t) = self.lex.next_token() else { return Err(self.syntax("an object is missing")) };
        self.object_of(t, depth)
    }

    fn object_of(&mut self, t: Token, depth: usize) -> Result<Object> {
        if depth > self.max_nesting {
            return Err(Error::Limit("nesting"));
        }
        Ok(match t.kind {
            TokenKind::Int(n) => {
                // `n g R`
                let save = self.lex.pos;
                if (0..=u32::MAX as i64).contains(&n) {
                    if let Some(Token { kind: TokenKind::Int(g), .. }) = self.lex.next_token() {
                        if (0..=u16::MAX as i64).contains(&g) {
                            if let Some(Token { kind: TokenKind::Keyword(k), .. }) = self.lex.next_token() {
                                if k == b"R" {
                                    return Ok(Object::Ref(ObjId::new(n as u32, g as u16)));
                                }
                            }
                        }
                    }
                }
                self.lex.pos = save;
                Object::Int(n)
            }
            TokenKind::Real(r) => Object::Real(if r.is_finite() { r } else { 0.0 }),
            TokenKind::String { bytes, hex } => Object::String(PdfString { bytes, hex }),
            TokenKind::Name(n) => Object::Name(Name(n)),
            TokenKind::Keyword(k) => match k.as_slice() {
                b"true" => Object::Bool(true),
                b"false" => Object::Bool(false),
                b"null" => Object::Null,
                _ => {
                    // not an object: left for whoever reads on
                    self.lex.pos = t.span.start;
                    return Err(Error::Syntax { at: t.span.start, what: "a word where an object should be" });
                }
            },
            TokenKind::ArrayOpen => {
                let mut items = vec![];
                loop {
                    let save = self.lex.pos;
                    let Some(t) = self.lex.next_token() else {
                        self.warnings.push((self.lex.pos, "an array is not closed"));
                        break;
                    };
                    match t.kind {
                        TokenKind::ArrayClose => break,
                        // a stray `>>` or word inside an array ends it, as readers do
                        TokenKind::DictClose => { self.lex.pos = save; self.warnings.push((save, "an array is not closed")); break }
                        TokenKind::Keyword(ref k) if !matches!(k.as_slice(), b"true" | b"false" | b"null") => {
                            self.lex.pos = save;
                            self.warnings.push((save, "an array is not closed"));
                            break;
                        }
                        _ => items.push(self.object_of(t, depth + 1)?),
                    }
                }
                Object::Array(items)
            }
            TokenKind::DictOpen => {
                let mut d = Dict::new();
                loop {
                    let save = self.lex.pos;
                    let Some(t) = self.lex.next_token() else {
                        self.warnings.push((self.lex.pos, "a dictionary is not closed"));
                        break;
                    };
                    match t.kind {
                        TokenKind::DictClose => break,
                        TokenKind::Name(key) => {
                            // a key with nothing after it (`/A >>`) is null
                            let save_v = self.lex.pos;
                            match self.lex.next_token() {
                                Some(Token { kind: TokenKind::DictClose, .. }) => {
                                    d.insert(Name(key), Object::Null);
                                    break;
                                }
                                Some(v) => {
                                    if matches!(v.kind, TokenKind::Keyword(ref k) if !matches!(k.as_slice(), b"true" | b"false" | b"null")) {
                                        self.lex.pos = save_v;
                                        d.insert(Name(key), Object::Null);
                                        self.warnings.push((save_v, "a dictionary value is missing"));
                                        continue;
                                    }
                                    let value = self.object_of(v, depth + 1)?;
                                    d.insert(Name(key), value);
                                }
                                None => {
                                    self.warnings.push((self.lex.pos, "a dictionary is not closed"));
                                    break;
                                }
                            }
                        }
                        // `endobj`, `stream` or another word where a key should be: the dictionary ends
                        TokenKind::Keyword(_) => {
                            self.lex.pos = save;
                            self.warnings.push((save, "a dictionary is not closed"));
                            break;
                        }
                        // anything else where a key should be: skipped
                        _ => self.warnings.push((save, "a dictionary key is not a name")),
                    }
                }
                Object::Dict(d)
            }
            TokenKind::ArrayClose | TokenKind::DictClose => {
                return Err(Error::Syntax { at: t.span.start, what: "a closing bracket where an object should be" });
            }
            TokenKind::Comment => unreachable!("next_token skips comments"),
        })
    }

    /// `n g obj ... endobj` at the lexer's place. `length_of`: what a
    /// stream's indirect `/Length` is (the caller reads it, or says it does not know)
    pub fn indirect(&mut self, length_of: &mut dyn FnMut(ObjId) -> Option<i64>) -> Result<Indirect> {
        self.lex.skip_space();
        let start = self.lex.pos;
        let num = match self.lex.next_token() { Some(Token { kind: TokenKind::Int(n), .. }) if (0..=u32::MAX as i64).contains(&n) => n as u32, _ => return Err(Error::Syntax { at: start, what: "an object number is missing" }) };
        let gen = match self.lex.next_token() { Some(Token { kind: TokenKind::Int(g), .. }) if (0..=u16::MAX as i64).contains(&g) => g as u16, _ => return Err(Error::Syntax { at: start, what: "an object generation is missing" }) };
        match self.lex.next_token() {
            Some(Token { kind: TokenKind::Keyword(k), .. }) if k == b"obj" => {}
            _ => return Err(Error::Syntax { at: start, what: "`obj` is missing" }),
        }
        let id = ObjId::new(num, gen);
        let mut object = match self.object() {
            Ok(o) => o,
            // `n g obj endobj`: an empty object is null
            Err(Error::Syntax { .. }) => Object::Null,
            Err(e) => return Err(e),
        };
        let mut end = self.lex.pos;
        // a stream
        let save = self.lex.pos;
        if let Some(Token { kind: TokenKind::Keyword(k), span }) = self.lex.next_token() {
            if k == b"stream" {
                if let Object::Dict(dict) = object {
                    let (stream, stream_end) = self.stream_body(dict, span.end, length_of);
                    object = Object::Stream(stream);
                    self.lex.pos = stream_end;
                    end = stream_end;
                } else {
                    self.lex.pos = save;
                    self.warnings.push((span.start, "`stream` after something that is no dictionary"));
                }
            } else {
                self.lex.pos = save;
            }
        } else {
            self.lex.pos = save;
        }
        // `endobj`
        let save = self.lex.pos;
        match self.lex.next_token() {
            Some(Token { kind: TokenKind::Keyword(k), span }) if k == b"endobj" => end = span.end,
            _ => {
                self.lex.pos = save;
                self.warnings.push((save, "`endobj` is missing"));
            }
        }
        Ok(Indirect { id, object, span: Span::new(start, end) })
    }

    // the bytes after `stream`: by /Length when `endstream` follows it, else up to the `endstream` found
    fn stream_body(&mut self, dict: Dict, after_keyword: usize, length_of: &mut dyn FnMut(ObjId) -> Option<i64>) -> (Stream, usize) {
        let data = self.lex.data;
        // the end of line after `stream`: CRLF or LF (a lone CR is let pass)
        let mut at = after_keyword;
        if data.get(at) == Some(&13) {
            at += 1;
            if data.get(at) == Some(&10) { at += 1; }
        } else if data.get(at) == Some(&10) {
            at += 1;
        }
        let declared = match dict.get(&Name::new("Length")) {
            Some(Object::Int(n)) => Some(*n),
            Some(Object::Ref(r)) => length_of(*r),
            _ => None,
        };
        let follows_endstream = |end: usize| -> Option<usize> {
            let mut p = end;
            while data.get(p).is_some_and(|b| crate::lexer::is_space(*b)) { p += 1; }
            data.get(p..p + 9).filter(|s| *s == b"endstream").map(|_| p + 9)
        };
        if let Some(n) = declared.filter(|n| *n >= 0) {
            let end = at.saturating_add(n as usize);
            if end <= data.len() {
                if let Some(after) = follows_endstream(end) {
                    return (Stream { dict, data: StreamData::InFile(Span::new(at, end)) }, after);
                }
            }
        }
        // no usable /Length: up to the first `endstream`
        self.warnings.push((at, "a stream's /Length does not lead to `endstream`"));
        match find(data, at, b"endstream") {
            Some(p) => {
                // the end of line before `endstream` is not data
                let mut end = p;
                if end > at && data[end - 1] == 10 { end -= 1; }
                if end > at && data[end - 1] == 13 { end -= 1; }
                (Stream { dict, data: StreamData::InFile(Span::new(at, end)) }, p + 9)
            }
            None => {
                self.warnings.push((at, "a stream is not closed"));
                (Stream { dict, data: StreamData::InFile(Span::new(at, data.len())) }, data.len())
            }
        }
    }
}

/// The first place `needle` is in `data` from `from`
pub fn find(data: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || from >= data.len() {
        return None;
    }
    data[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// The last place `needle` is in `data[..to]`
pub fn rfind(data: &[u8], to: usize, needle: &[u8]) -> Option<usize> {
    let to = to.min(data.len());
    if needle.is_empty() || to < needle.len() {
        return None;
    }
    data[..to].windows(needle.len()).rposition(|w| w == needle)
}
