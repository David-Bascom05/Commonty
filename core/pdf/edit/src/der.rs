//! As much of ASN.1's DER (X.690) as a PDF's signature needs. Lengths that are
//! not said beforehand (BER) are not read.

/// One value written: its tag, its length, its content
pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n @ 0..=127 => out.push(n as u8),
        n => {
            let long: Vec<u8> = n.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
            out.push(0x80 | long.len() as u8);
            out.extend(long);
        }
    }
    out.extend_from_slice(content);
    out
}

pub const SEQ: u8 = 0x30;
pub const SET: u8 = 0x31;
pub const OID: u8 = 0x06;
pub const INT: u8 = 0x02;
pub const OCTETS: u8 = 0x04;
pub const BITS: u8 = 0x03;

pub fn all(tag: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(tag, &parts.concat())
}

/// A value read: its tag, its content, and all of it as written
#[derive(Clone, Copy)]
pub struct Value<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    pub whole: &'a [u8],
}

/// Values one after another
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn any(&mut self) -> Option<Value<'a>> {
        let (tag, first) = (*self.0.first()?, *self.0.get(1)?);
        // tags of more than a byte are in nothing read here
        if tag & 0x1f == 0x1f {
            return None;
        }
        let (at, len) = match first {
            0..=127 => (2, usize::from(first)),
            0x81..=0x84 => {
                let n = usize::from(first & 0x7f);
                (2 + n, self.0.get(2..2 + n)?.iter().fold(0usize, |v, b| v << 8 | usize::from(*b)))
            }
            _ => return None,
        };
        let end = at.checked_add(len)?;
        let v = Value { tag, content: self.0.get(at..end)?, whole: &self.0[..end] };
        self.0 = &self.0[end..];
        Some(v)
    }
    /// The next one, which has to have this tag
    pub fn want(&mut self, tag: u8) -> Option<Value<'a>> {
        self.any().filter(|v| v.tag == tag)
    }
    /// The next one if it has this tag
    pub fn maybe(&mut self, tag: u8) -> Option<Value<'a>> {
        if self.0.first() == Some(&tag) { self.any() } else { None }
    }
}

impl<'a> Value<'a> {
    pub fn inside(&self) -> Reader<'a> {
        Reader(self.content)
    }
}
