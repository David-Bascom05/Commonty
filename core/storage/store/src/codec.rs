use crate::Error;

// A small binary writer and reader: little-endian integers and
// length-prefixed bytes. Plain and fast; every read is bounds-checked.
#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    pub fn raw(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.u64(v.len() as u64);
        self.raw(v);
    }
    pub fn str(&mut self, v: &str) {
        self.bytes(v.as_bytes());
    }
}

pub struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader { buf, at: 0 }
    }
    pub fn raw(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self
            .at
            .checked_add(n)
            .ok_or(Error::Corrupt("length overflow"))?;
        if end > self.buf.len() {
            return Err(Error::Corrupt("truncated"));
        }
        let out = &self.buf[self.at..end];
        self.at = end;
        Ok(out)
    }
    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.raw(1)?[0])
    }
    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.raw(4)?.try_into().unwrap_or_default(),
        ))
    }
    pub fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.raw(8)?.try_into().unwrap_or_default(),
        ))
    }
    pub fn bool(&mut self) -> Result<bool, Error> {
        Ok(self.u8()? != 0)
    }
    pub fn hash(&mut self) -> Result<[u8; 32], Error> {
        Ok(self.raw(32)?.try_into().unwrap_or_default())
    }
    pub fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u64()?;
        self.raw(usize::try_from(n).map_err(|_| Error::Corrupt("length"))?)
    }
    pub fn string(&mut self) -> Result<String, Error> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| Error::Corrupt("text"))
    }
    // a count of items each at least `min` bytes long, checked against what is left
    pub fn count(&mut self, min: usize) -> Result<usize, Error> {
        let n = self.u64()? as usize;
        if n.saturating_mul(min.max(1)) > self.buf.len() - self.at {
            return Err(Error::Corrupt("count beyond the data"));
        }
        Ok(n)
    }
    pub fn done(&self) -> bool {
        self.at == self.buf.len()
    }
    // how many bytes are left, without reading them
    pub fn left(&self) -> usize {
        self.buf.len() - self.at
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let out = &self.buf[self.at..];
        self.at = self.buf.len();
        out
    }
}
