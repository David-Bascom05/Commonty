// The compact binary form collaboration records are written in (git.md,
// Size): unsigned numbers as LEB128 varints, so a small number is one byte,
// and byte strings as a varint length then the bytes. Decoding refuses
// anything but the one shortest form, so a record has one encoding and one id.

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub buf: Vec<u8>,
}

impl Out {
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn var(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.buf.push((v as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
    }

    pub fn raw(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.var(v.len() as u64);
        self.raw(v);
    }
}

pub struct In<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> In<'a> {
    pub fn new(buf: &'a [u8]) -> In<'a> {
        In { buf, at: 0 }
    }

    pub fn done(&self) -> bool {
        self.at == self.buf.len()
    }

    pub fn left(&self) -> usize {
        self.buf.len() - self.at
    }

    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    // at most 10 bytes, the shortest form only, nothing past u64
    pub fn var(&mut self) -> Option<u64> {
        let mut v: u64 = 0;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            let part = (b & 0x7f) as u64;
            if shift == 63 && part > 1 {
                return None;
            }
            v |= part << shift;
            if b & 0x80 == 0 {
                // a last byte of 0 after the first is a longer form of a shorter number
                if b == 0 && shift > 0 {
                    return None;
                }
                return Some(v);
            }
            shift += 7;
            if shift > 63 {
                return None;
            }
        }
    }

    pub fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.left() < n {
            return None;
        }
        let s = &self.buf[self.at..self.at + n];
        self.at += n;
        Some(s)
    }

    pub fn arr<const N: usize>(&mut self) -> Option<[u8; N]> {
        let s = self.raw(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Some(a)
    }

    // a length-prefixed byte string of at most `most` bytes
    pub fn bytes(&mut self, most: usize) -> Option<&'a [u8]> {
        let n = self.var()?;
        if n > most as u64 {
            return None;
        }
        self.raw(n as usize)
    }

    pub fn small(&mut self, most: u64) -> Option<u64> {
        let v = self.var()?;
        if v > most {
            return None;
        }
        Some(v)
    }
}

// whether bytes are UTF-8 text with no control characters but newline and tab
pub fn text_ok(s: &[u8]) -> bool {
    match core::str::from_utf8(s) {
        Ok(t) => t.chars().all(|c| !c.is_control() || c == '\n' || c == '\t'),
        Err(_) => false,
    }
}

// one line of text: no newline either
pub fn line_ok(s: &[u8]) -> bool {
    text_ok(s) && !s.contains(&b'\n') && !s.contains(&b'\t')
}
