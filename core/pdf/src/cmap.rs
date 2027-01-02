//! CMaps, for the one thing text needs of them (9.10.3, 9.7.5): ToUnicode (code to text) and the code
//! space (how many bytes a code is). Bounded: a hostile CMap cannot make a large table.
use crate::lexer::{Lexer, TokenKind};
use std::collections::HashMap;

const MAX_ENTRIES: usize = 200_000;
const MAX_RANGE: u32 = 1 << 16;

#[derive(Clone, Debug, Default)]
pub struct CMap {
    singles: HashMap<u32, String>,
    // (low, high, text of the low one: the last character goes up by one for each code after it)
    ranges: Vec<(u32, u32, String)>,
    // (low, high, bytes) of the code space
    pub codespace: Vec<(u32, u32, usize)>,
}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
    String::from_utf16_lossy(&units)
}

fn code(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0u32, |a, x| (a << 8) | *x as u32)
}

impl CMap {
    pub fn parse(data: &[u8]) -> CMap {
        let mut m = CMap::default();
        let mut lx = Lexer::new(data, 0);
        let mut ops: Vec<TokenKind> = vec![];
        let mut mode = 0u8; // 1 codespace, 2 bfchar, 3 bfrange
        let mut count = 0usize;
        while let Some(t) = lx.next_token() {
            count += 1;
            if count > 2_000_000 {
                break;
            }
            match t.kind {
                TokenKind::Keyword(k) => match k.as_slice() {
                    b"begincodespacerange" => { mode = 1; ops.clear() }
                    b"beginbfchar" => { mode = 2; ops.clear() }
                    b"beginbfrange" => { mode = 3; ops.clear() }
                    b"endcodespacerange" | b"endbfchar" | b"endbfrange" => { mode = 0; ops.clear() }
                    _ => ops.clear(),
                },
                kind => {
                    if mode == 0 {
                        continue;
                    }
                    if kind == TokenKind::ArrayOpen {
                        // a destination array of a range: its strings in order
                        let mut items = vec![];
                        while let Some(t) = lx.next_token() {
                            match t.kind {
                                TokenKind::ArrayClose => break,
                                TokenKind::String { bytes, .. } => items.push(bytes),
                                _ => {}
                            }
                        }
                        if let (Some(TokenKind::String { bytes: lo, .. }), Some(TokenKind::String { bytes: hi, .. })) = (ops.first().cloned(), ops.get(1).cloned()) {
                            let (l, h) = (code(&lo), code(&hi));
                            if h >= l && h - l < MAX_RANGE {
                                for (i, s) in items.iter().enumerate().take((h - l + 1) as usize) {
                                    if m.singles.len() < MAX_ENTRIES {
                                        m.singles.insert(l + i as u32, utf16(s));
                                    }
                                }
                            }
                        }
                        ops.clear();
                        continue;
                    }
                    ops.push(kind);
                    match (mode, ops.as_slice()) {
                        (1, [TokenKind::String { bytes: lo, .. }, TokenKind::String { bytes: hi, .. }]) => {
                            m.codespace.push((code(lo), code(hi), lo.len().clamp(1, 4)));
                            ops.clear();
                        }
                        (2, [TokenKind::String { bytes: src, .. }, dst]) => {
                            let text = match dst {
                                TokenKind::String { bytes, .. } => utf16(bytes),
                                TokenKind::Name(n) => std::str::from_utf8(n).ok().and_then(crate::encoding::glyph_unicode).map(String::from).unwrap_or_default(),
                                _ => String::new(),
                            };
                            if m.singles.len() < MAX_ENTRIES {
                                m.singles.insert(code(src), text);
                            }
                            ops.clear();
                        }
                        (3, [TokenKind::String { bytes: lo, .. }, TokenKind::String { bytes: hi, .. }, TokenKind::String { bytes: dst, .. }]) => {
                            let (l, h) = (code(lo), code(hi));
                            if h >= l && h - l < MAX_RANGE && m.ranges.len() < MAX_ENTRIES {
                                m.ranges.push((l, h, utf16(dst)));
                            }
                            ops.clear();
                        }
                        _ => {}
                    }
                }
            }
        }
        m
    }

    /// The text of a code
    pub fn lookup(&self, c: u32) -> Option<String> {
        if let Some(s) = self.singles.get(&c) {
            return Some(s.clone());
        }
        for (lo, hi, base) in &self.ranges {
            if (*lo..=*hi).contains(&c) {
                let mut chars: Vec<char> = base.chars().collect();
                if let Some(last) = chars.last_mut() {
                    *last = char::from_u32((*last as u32).saturating_add(c - lo)).unwrap_or('\u{fffd}');
                }
                return Some(chars.into_iter().collect());
            }
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.singles.is_empty() && self.ranges.is_empty()
    }

    /// How many bytes the code at the start of `b` is, by the code space (two when there is none, as in the Identity maps)
    pub fn code_len(&self, b: &[u8]) -> usize {
        if self.codespace.is_empty() {
            return 2.min(b.len()).max(1);
        }
        for n in 1..=4usize.min(b.len()) {
            let c = code(&b[..n]);
            if self.codespace.iter().any(|(lo, hi, len)| *len == n && (*lo..=*hi).contains(&c)) {
                return n;
            }
        }
        // none matches: the shortest the code space has
        self.codespace.iter().map(|c| c.2).min().unwrap_or(1).min(b.len()).max(1)
    }
}
