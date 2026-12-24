//! The lexer (7.2): tokens with their places. Public, so the editor can read
//! the tokens of any `Span` again, exactly as they were written. It never
//! reads past the end of `data` and never fails: bytes that are no token are
//! skipped one at a time.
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
    /// a bare word: `obj`, `endobj`, `stream`, `R`, `true`, `null`, an operator, `{`, `}`
    Keyword(Vec<u8>),
    ArrayOpen,
    ArrayClose,
    DictOpen,
    DictClose,
    /// `%` to the end of the line (kept, for writing back)
    Comment,
}

/// White-space characters (7.2.2)
pub fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

/// Delimiters (7.2.2)
pub fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn is_regular(b: u8) -> bool {
    !is_space(b) && !is_delim(b)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Reads tokens from `data` starting at `pos`, never past `data.len()`
pub struct Lexer<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Lexer<'a> {
        Lexer { data, pos: pos.min(data.len()) }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// Past white space (not comments)
    pub fn skip_space(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    /// The next token that is not a comment, or none at the end
    pub fn next_token(&mut self) -> Option<Token> {
        loop {
            let t = self.next_raw()?;
            if t.kind != TokenKind::Comment {
                return Some(t);
            }
        }
    }

    /// The next token, comments included
    pub fn next_raw(&mut self) -> Option<Token> {
        self.skip_space();
        let start = self.pos;
        let b = self.peek()?;
        let kind = match b {
            b'%' => {
                while self.peek().is_some_and(|c| c != 10 && c != 13) {
                    self.pos += 1;
                }
                TokenKind::Comment
            }
            b'[' => { self.pos += 1; TokenKind::ArrayOpen }
            b']' => { self.pos += 1; TokenKind::ArrayClose }
            b'{' | b'}' => { self.pos += 1; TokenKind::Keyword(vec![b]) }
            b'(' => self.literal_string(),
            b'<' => {
                if self.data.get(self.pos + 1) == Some(&b'<') {
                    self.pos += 2;
                    TokenKind::DictOpen
                } else {
                    self.hex_string()
                }
            }
            b'>' => {
                if self.data.get(self.pos + 1) == Some(&b'>') {
                    self.pos += 2;
                    TokenKind::DictClose
                } else {
                    // a lone `>`: no token; skipped
                    self.pos += 1;
                    return self.next_raw();
                }
            }
            b')' => {
                self.pos += 1;
                return self.next_raw();
            }
            b'/' => self.name(),
            _ => self.word(),
        };
        Some(Token { kind, span: Span::new(start, self.pos) })
    }

    fn name(&mut self) -> TokenKind {
        self.pos += 1;
        let mut out = vec![];
        while let Some(b) = self.peek() {
            if !is_regular(b) {
                break;
            }
            self.pos += 1;
            if b == b'#' {
                let h = self.data.get(self.pos).copied().and_then(hex_val);
                let l = self.data.get(self.pos + 1).copied().and_then(hex_val);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push(h * 16 + l);
                    self.pos += 2;
                    continue;
                }
            }
            out.push(b);
        }
        TokenKind::Name(out)
    }

    fn hex_string(&mut self) -> TokenKind {
        self.pos += 1;
        let mut out = vec![];
        let mut half: Option<u8> = None;
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'>' {
                break;
            }
            if let Some(v) = hex_val(b) {
                match half.take() {
                    Some(h) => out.push(h * 16 + v),
                    None => half = Some(v),
                }
            }
        }
        if let Some(h) = half {
            out.push(h * 16);
        }
        TokenKind::String { bytes: out, hex: true }
    }

    fn literal_string(&mut self) -> TokenKind {
        self.pos += 1;
        let mut out = vec![];
        let mut depth = 1usize;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'(' => { depth += 1; out.push(b); }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(b);
                }
                b'\\' => {
                    let Some(e) = self.peek() else { break };
                    self.pos += 1;
                    match e {
                        b'n' => out.push(10),
                        b'r' => out.push(13),
                        b't' => out.push(9),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(d @ b'0'..=b'7') => { v = v * 8 + (d - b'0') as u32; self.pos += 1; }
                                    _ => break,
                                }
                            }
                            out.push((v & 0xff) as u8);
                        }
                        // a backslash before an end of line: the line goes on
                        13 => { if self.peek() == Some(10) { self.pos += 1; } }
                        10 => {}
                        other => out.push(other),
                    }
                }
                // an end of line inside a string is one line feed (7.3.4.2)
                13 => { if self.peek() == Some(10) { self.pos += 1; } out.push(10); }
                _ => out.push(b),
            }
        }
        TokenKind::String { bytes: out, hex: false }
    }

    // a number or a bare word
    fn word(&mut self) -> TokenKind {
        let start = self.pos;
        while self.peek().is_some_and(is_regular) {
            self.pos += 1;
        }
        let w = &self.data[start..self.pos];
        number(w).unwrap_or_else(|| TokenKind::Keyword(w.to_vec()))
    }
}

/// `[+-]digits[.digits]` (also `.5`, `5.`, `+-5` read as -5 as readers do); none for anything else
fn number(w: &[u8]) -> Option<TokenKind> {
    let mut i = 0;
    let mut neg = false;
    while i < w.len() && (w[i] == b'+' || w[i] == b'-') {
        if w[i] == b'-' {
            neg = true;
        }
        i += 1;
    }
    let body = &w[i..];
    if body.is_empty() || !body.iter().all(|b| b.is_ascii_digit() || *b == b'.') || body.iter().filter(|b| **b == b'.').count() > 1 || body == b"." {
        return None;
    }
    if body.contains(&b'.') {
        let s = std::str::from_utf8(body).ok()?;
        let v: f64 = s.parse().ok().or_else(|| if s.ends_with('.') { s[..s.len() - 1].parse().ok() } else { None })?;
        return Some(TokenKind::Real(if neg { -v } else { v }));
    }
    // an integer too large for 64 bits reads as the largest, not as a word
    let mut v: i64 = 0;
    for d in body {
        v = v.saturating_mul(10).saturating_add((d - b'0') as i64);
    }
    Some(TokenKind::Int(if neg { -v } else { v }))
}
