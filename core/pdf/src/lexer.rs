//! The lexer (7.2): tokens with their places. Public, so the editor can read
//! the tokens of any `Span` again, exactly as they were written.
use crate::object::Span;

/// One token and where it was
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Int(i64),
    Real(f64),
    /// a literal or hexadecimal string, its bytes decoded
    String { bytes: Vec<u8>, hex: bool },
    /// a name, its `#xx` escapes undone
    Name(Vec<u8>),
    /// a bare word: `obj`, `endobj`, `stream`, `R`, `true`, `null`, an operator
    Keyword(Vec<u8>),
    ArrayOpen,
    ArrayClose,
    DictOpen,
    DictClose,
    /// `%` to the end of the line (kept, for writing back)
    Comment,
}

/// Reads tokens from `data` starting at `pos`, never past `data.len()`
pub struct Lexer<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Lexer<'a> {
        Lexer { data, pos }
    }
}
