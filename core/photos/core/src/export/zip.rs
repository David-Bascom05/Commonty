//! A zip written as it grows: nothing pressed (a photo gains nothing by it),
//! names in UTF-8, zip64 where a file or the zip is past 4 GB. One that was
//! stopped is gone on with: whatever of it is whole stays, what is not is cut
//! off (`go_on`). APPNOTE.TXT 6.3.10 is the format's description.
use std::io::{Error, Read, Result, Seek, SeekFrom, Write};

const FULL: u64 = u32::MAX as u64;
const LOCAL: [u8; 4] = *b"PK\x03\x04";
const CENTRAL: [u8; 4] = *b"PK\x01\x02";
const UTF8: u16 = 1 << 11;
// what every zip ends with, zip64's parts too
const TAIL: u64 = 22 + 20 + 56;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub bytes: u64,
    pub crc: u32,
    /// where its header begins
    pub at: u64,
    // as DOS has it, and the seconds since 1970 where they fit
    date: (u16, u16),
    time: Option<i32>,
}

pub struct Zip<F> {
    f: F,
    at: u64,
    entries: Vec<Entry>,
}

/// What a file of this name and length takes of a zip, its line in the list
/// at the end too.
pub fn cost(name: &str, bytes: u64) -> u64 { 30 + 46 + 2 * name.len() as u64 + 2 * 9 + 20 + 28 + bytes }

impl<F: Read + Write + Seek> Zip<F> {
    pub fn begin(f: F) -> Zip<F> { Zip { f, at: 0, entries: Vec::new() } }

    /// One begun before and not finished: `f` is cut after its last whole
    /// file (`cut` does it), each read and checked on the way; `see` is given
    /// their bytes.
    pub fn go_on(mut f: F, cut: &mut dyn FnMut(&mut F, u64) -> Result<()>, see: &mut dyn FnMut(&Entry, &[u8])) -> Result<Zip<F>> {
        let (entries, at) = walk(&mut f, see)?;
        cut(&mut f, at)?;
        Ok(Zip { f, at, entries })
    }

    pub fn entries(&self) -> &[Entry] { &self.entries }
    /// Where the next file goes.
    pub fn at(&self) -> u64 { self.at }
    /// As long as it would be, finished now.
    pub fn len(&self) -> u64 { self.at + self.entries.iter().map(|e| 46 + e.name.len() as u64 + 9 + 28).sum::<u64>() + TAIL }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    /// Everything from this file on is left out again.
    pub fn back_to(&mut self, count: usize) {
        if let Some(e) = self.entries.get(count) { self.at = e.at; self.entries.truncate(count); }
    }

    /// One file, `seconds` being the time it shows, on the clock of where it
    /// was (`offset`, minutes). Its source must have as many bytes as said:
    /// else, or when it fails, the zip is as it was.
    pub fn add(&mut self, name: &str, seconds: i64, offset: i16, bytes: u64, from: &mut dyn Read) -> Result<()> {
        if name.len() > usize::from(u16::MAX) || !plain(name) { return Err(Error::other(format!("not a name for a zip: {name:?}"))); }
        let mut e = Entry { name: name.into(), bytes, crc: 0, at: self.at, date: dos(seconds.saturating_add(i64::from(offset) * 60)), time: i32::try_from(seconds).ok() };
        self.f.seek(SeekFrom::Start(e.at))?;
        let head = e.local();
        self.f.write_all(&head)?;
        let (mut crc, mut left, mut buf) = (Crc::default(), bytes, vec![0; 1 << 18]);
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 { break; }
            left = left.checked_sub(n as u64).ok_or_else(|| Error::other("longer than was said"))?;
            crc.update(&buf[..n]);
            self.f.write_all(&buf[..n])?;
        }
        if left > 0 { return Err(Error::other("shorter than was said")); }
        // said last: until it is, a file stopped half way does not check
        e.crc = crc.sum();
        self.f.seek(SeekFrom::Start(e.at))?;
        self.f.write_all(&e.local())?;
        self.at = e.at + head.len() as u64 + bytes;
        self.entries.push(e);
        Ok(())
    }

    /// The list at its end, without which no program opens it. What `f` had
    /// past it, from a file that failed, is the caller's to cut: its length.
    pub fn finish(mut self) -> Result<(F, u64)> {
        self.f.seek(SeekFrom::Start(self.at))?;
        let mut out = Vec::new();
        for e in &self.entries { e.central(&mut out); }
        let (count, size, at) = (self.entries.len() as u64, out.len() as u64, self.at);
        if count >= 0xffff || size >= FULL || at >= FULL {
            let end = at + size;
            out.extend(b"PK\x06\x06");
            out.extend(44u64.to_le_bytes());
            out.extend([45, 3, 45, 0]);
            out.extend([0; 8]);
            for v in [count, count, size, at] { out.extend(v.to_le_bytes()); }
            out.extend(b"PK\x06\x07");
            out.extend([0; 4]);
            out.extend(end.to_le_bytes());
            out.extend(1u32.to_le_bytes());
        }
        out.extend(b"PK\x05\x06");
        out.extend([0; 4]);
        for _ in 0..2 { out.extend((count.min(0xffff) as u16).to_le_bytes()); }
        for v in [size, at] { out.extend((v.min(FULL) as u32).to_le_bytes()); }
        out.extend([0; 2]);
        self.f.write_all(&out)?;
        self.f.flush()?;
        Ok((self.f, at + out.len() as u64))
    }
}

// relative, and with no step that leads out of the folder or that a system
// reads as another folder
fn plain(name: &str) -> bool {
    !name.contains(['\\', '\0', ':']) && name.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

impl Entry {
    fn big(&self) -> bool { self.bytes >= FULL }
    fn common(&self, out: &mut Vec<u8>, extra: usize) {
        out.extend((if self.big() { 45u16 } else { 20 }).to_le_bytes());
        out.extend(UTF8.to_le_bytes());
        out.extend([0; 2]);
        out.extend(self.date.1.to_le_bytes());
        out.extend(self.date.0.to_le_bytes());
        out.extend(self.crc.to_le_bytes());
        for _ in 0..2 { out.extend((self.bytes.min(FULL) as u32).to_le_bytes()); }
        out.extend((self.name.len() as u16).to_le_bytes());
        out.extend((extra as u16).to_le_bytes());
    }
    fn local(&self) -> Vec<u8> {
        let mut extra = Vec::new();
        if self.big() {
            extra.extend([1, 0, 16, 0]);
            for _ in 0..2 { extra.extend(self.bytes.to_le_bytes()); }
        }
        self.extended(&mut extra);
        let mut out = LOCAL.to_vec();
        self.common(&mut out, extra.len());
        out.extend(self.name.as_bytes());
        out.extend(extra);
        out
    }
    fn central(&self, out: &mut Vec<u8>) {
        let mut extra = Vec::new();
        if self.big() || self.at >= FULL {
            let mut long = Vec::new();
            if self.big() { for _ in 0..2 { long.extend(self.bytes.to_le_bytes()); } }
            if self.at >= FULL { long.extend(self.at.to_le_bytes()); }
            extra.extend([1, 0, long.len() as u8, 0]);
            extra.extend(long);
        }
        self.extended(&mut extra);
        out.extend(CENTRAL);
        // made on Unix, so its rights below are read
        out.extend([45, 3]);
        self.common(out, extra.len());
        out.extend([0; 6]);
        out.extend((0o100_644u32 << 16).to_le_bytes());
        out.extend((self.at.min(FULL) as u32).to_le_bytes());
        out.extend(self.name.as_bytes());
        out.extend(extra);
    }
    // "UT": when it was made, in seconds UTC
    fn extended(&self, extra: &mut Vec<u8>) {
        if let Some(t) = self.time { extra.extend(b"UT\x05\x00\x01"); extra.extend(t.to_le_bytes()); }
    }
}

/// The files of a zip this module wrote, in their order, each checked against
/// its sum and given to `see` in parts; up to where one is not whole, or the
/// list at the end begins: where that is.
pub fn walk<F: Read + Seek>(f: &mut F, see: &mut dyn FnMut(&Entry, &[u8])) -> Result<(Vec<Entry>, u64)> {
    let end = f.seek(SeekFrom::End(0))?;
    let (mut out, mut at, mut buf) = (Vec::new(), 0u64, vec![0; 1 << 18]);
    loop {
        let Some((mut e, head)) = header(f, at, end)? else { return Ok((out, at)) };
        let (said, mut crc, mut left) = (e.crc, Crc::default(), e.bytes);
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..n])?;
            crc.update(&buf[..n]);
            see(&e, &buf[..n]);
            left -= n as u64;
        }
        if crc.sum() != said { return Ok((out, at)); }
        e.at = at;
        at += head + e.bytes;
        out.push(e);
    }
}

// the header at `at`, and its length; `f` is left where the file begins. None
// where there is no whole one, or its file is cut short
fn header<F: Read + Seek>(f: &mut F, at: u64, end: u64) -> Result<Option<(Entry, u64)>> {
    if end.saturating_sub(at) < 30 { return Ok(None); }
    f.seek(SeekFrom::Start(at))?;
    let mut h = [0; 30];
    f.read_exact(&mut h)?;
    let (n2, n4) = (|i: usize| u16::from_le_bytes([h[i], h[i + 1]]), |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]));
    // as written here and no other way: nothing pressed, its length said
    if h[..4] != LOCAL || n2(6) != UTF8 || n2(8) != 0 { return Ok(None); }
    let head = 30 + u64::from(n2(26)) + u64::from(n2(28));
    if end - at < head { return Ok(None); }
    let (mut name, mut extra) = (vec![0; n2(26).into()], vec![0; n2(28).into()]);
    f.read_exact(&mut name)?;
    f.read_exact(&mut extra)?;
    let (Ok(name), mut bytes, mut time, mut x) = (String::from_utf8(name), u64::from(n4(22)), None, &extra[..]) else { return Ok(None) };
    while x.len() >= 4 {
        let n = usize::from(u16::from_le_bytes([x[2], x[3]]));
        let Some(v) = x.get(4..4 + n) else { return Ok(None) };
        match x[..2] {
            [1, 0] if bytes == FULL => if let Some(b) = v.first_chunk() { bytes = u64::from_le_bytes(*b); },
            [b'U', b'T'] => time = v.get(1..5).and_then(|b| b.try_into().ok()).map(i32::from_le_bytes),
            _ => {}
        }
        x = &x[4 + n..];
    }
    if end - at - head < bytes || !plain(&name) { return Ok(None); }
    Ok(Some((Entry { name, bytes, crc: n4(14), at, date: (n2(12), n2(10)), time }, head)))
}

// a date and a time in two seconds' steps, 1980 to 2107
fn dos(local: i64) -> (u16, u16) {
    let ((y, m, d), s) = (crate::index::civil(local.div_euclid(86_400)), local.rem_euclid(86_400));
    if y < 1980 { return (1 << 5 | 1, 0); }
    if y > 2107 { return (127 << 9 | 12 << 5 | 31, 0); }
    (((y - 1980) << 9 | m << 5 | d) as u16, ((s / 3600) << 11 | (s / 60 % 60) << 5 | ((s % 60) / 2)) as u16)
}

// CRC-32, eight bytes a step
struct Crc(u32);
impl Default for Crc { fn default() -> Crc { Crc(!0) } }
static STEPS: [[u32; 256]; 8] = steps();
const fn steps() -> [[u32; 256]; 8] {
    let (mut t, mut i) = ([[0; 256]; 8], 0);
    while i < 256 {
        let (mut c, mut k) = (i as u32, 0);
        while k < 8 { c = if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }; k += 1; }
        t[0][i] = c;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 { t[n][i] = t[n - 1][i] >> 8 ^ t[0][(t[n - 1][i] & 0xff) as usize]; i += 1; }
        n += 1;
    }
    t
}
impl Crc {
    fn update(&mut self, bytes: &[u8]) {
        let mut eights = bytes.chunks_exact(8);
        for b in &mut eights {
            let a = self.0 ^ u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            self.0 = STEPS[7][(a & 255) as usize] ^ STEPS[6][(a >> 8 & 255) as usize] ^ STEPS[5][(a >> 16 & 255) as usize] ^ STEPS[4][(a >> 24) as usize]
                ^ STEPS[3][b[4] as usize] ^ STEPS[2][b[5] as usize] ^ STEPS[1][b[6] as usize] ^ STEPS[0][b[7] as usize];
        }
        for b in eights.remainder() { self.0 = self.0 >> 8 ^ STEPS[0][((self.0 ^ u32::from(*b)) & 255) as usize]; }
    }
    fn sum(&self) -> u32 { !self.0 }
}
