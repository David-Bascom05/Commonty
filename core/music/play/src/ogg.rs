//! Ogg framing, read and written by us (RFC 3533): libopus only ever sees
//! packets whose pages passed these checks (music.md, Threats T11).
use crate::source::{read_full, RangeSource};
use std::io::{self, Write};
use std::sync::Arc;

/// The largest packet kept whole; bigger ones (cover art in OpusTags) are
/// skipped, never held.
pub const MAX_PACKET: usize = 256 << 10;
const HEADER: usize = 27;

const CRC: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut j = 0;
        while j < 8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04c1_1db7 } else { r << 1 };
            j += 1;
        }
        t[i] = r;
        i += 1;
    }
    t
};

pub fn crc(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |c, &b| (c << 8) ^ CRC[((c >> 24) as u8 ^ b) as usize])
}

#[derive(Clone, Debug)]
pub struct Page {
    pub at: u64,
    pub len: u64,
    pub flags: u8,
    /// -1 when no packet ends on the page
    pub granule: i64,
    pub serial: u32,
    pub lacing: Vec<u8>,
    pub data: Vec<u8>,
}

pub const CONTINUED: u8 = 1;
pub const FIRST: u8 = 2;
pub const LAST: u8 = 4;

impl Page {
    pub fn end(&self) -> u64 {
        self.at + self.len
    }
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// not a page, or a page that fails its checks
    Broken(&'static str),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// The page at `at`, checked: capture pattern, version, lengths, CRC.
/// `Ok(None)` at the end of the file.
pub fn page_at(src: &dyn RangeSource, at: u64) -> Result<Option<Page>, Error> {
    let mut h = [0u8; HEADER];
    let n = read_full(src, at, &mut h)?;
    if n == 0 {
        return Ok(None);
    }
    if n < HEADER || &h[..4] != b"OggS" {
        return Err(Error::Broken("not an Ogg page"));
    }
    if h[4] != 0 {
        return Err(Error::Broken("Ogg version"));
    }
    let nseg = usize::from(h[26]);
    let mut lacing = vec![0u8; nseg];
    if read_full(src, at + HEADER as u64, &mut lacing)? < nseg {
        return Err(Error::Broken("page cut short"));
    }
    let body: usize = lacing.iter().map(|&l| usize::from(l)).sum();
    let mut data = vec![0u8; body];
    if read_full(src, at + (HEADER + nseg) as u64, &mut data)? < body {
        return Err(Error::Broken("page cut short"));
    }
    let want = u32::from_le_bytes([h[22], h[23], h[24], h[25]]);
    h[22..26].fill(0);
    let mut c = crc(&h);
    c = lacing.iter().fold(c, |c, &b| (c << 8) ^ CRC[((c >> 24) as u8 ^ b) as usize]);
    c = data.iter().fold(c, |c, &b| (c << 8) ^ CRC[((c >> 24) as u8 ^ b) as usize]);
    if c != want {
        return Err(Error::Broken("page checksum"));
    }
    Ok(Some(Page {
        at,
        len: (HEADER + nseg + body) as u64,
        flags: h[5],
        granule: i64::from_le_bytes(h[6..14].try_into().unwrap_or_default()),
        serial: u32::from_le_bytes([h[14], h[15], h[16], h[17]]),
        lacing,
        data,
    }))
}

/// The most a search for a page looks at: a page is at most 65307 bytes,
/// so a real stream has one starting in every stretch this long.
pub const MAX_SCAN: u64 = 256 << 10;
/// Capture patterns that fail their checks before a search gives up: a
/// crafted file full of "OggS" costs a bounded amount of reading.
pub const MAX_CANDIDATES: usize = 16;

/// The first page that passes its checks at or after `from`, looking at most
/// `window` bytes ahead (and never more than `MAX_SCAN`).
pub fn find_page(src: &dyn RangeSource, from: u64, window: u64) -> Result<Option<Page>, Error> {
    let end = src.size().min(from.saturating_add(window.min(MAX_SCAN)));
    let mut at = from;
    let mut buf = vec![0u8; 16 << 10];
    let mut tried = 0;
    while at < end {
        let n = read_full(src, at, &mut buf)?;
        if n < 4 {
            return Ok(None);
        }
        for i in 0..n - 3 {
            if at + i as u64 >= end {
                return Ok(None);
            }
            // the cheap checks first: the capture pattern, version 0, known flags
            if &buf[i..i + 4] != b"OggS" || buf.get(i + 4).is_some_and(|&v| v != 0) || buf.get(i + 5).is_some_and(|&f| f > 7) {
                continue;
            }
            if let Ok(Some(p)) = page_at(src, at + i as u64) {
                return Ok(Some(p));
            }
            tried += 1;
            if tried >= MAX_CANDIDATES {
                return Ok(None);
            }
        }
        at += (n - 3) as u64;
    }
    Ok(None)
}

/// One packet, with the granule of its page when it is the last packet
/// ending there.
pub struct Packet {
    pub data: Vec<u8>,
    pub granule: Option<i64>,
    /// larger than `MAX_PACKET`: its bytes were skipped
    pub skipped: bool,
}

/// The packets of one logical stream, page after page from `at`.
pub struct Packets {
    src: Arc<dyn RangeSource>,
    next_at: u64,
    serial: Option<u32>,
    page: Option<Page>,
    seg: usize,
    off: usize,
    partial: Vec<u8>,
    partial_len: usize,
    /// drop a packet continued from before the first page read (after a seek)
    drop_continued: bool,
    pub ended: bool,
}

impl Packets {
    pub fn new(src: Arc<dyn RangeSource>, at: u64, serial: Option<u32>) -> Self {
        Packets { src, next_at: at, serial, page: None, seg: 0, off: 0, partial: Vec::new(), partial_len: 0, drop_continued: false, ended: false }
    }

    /// Start at a page boundary found by seeking: a packet begun on an
    /// earlier page is dropped.
    pub fn resume(src: Arc<dyn RangeSource>, at: u64, serial: u32) -> Self {
        let mut p = Packets::new(src, at, Some(serial));
        p.drop_continued = true;
        p
    }

    pub fn serial(&self) -> Option<u32> {
        self.serial
    }

    pub fn position(&self) -> u64 {
        self.next_at
    }

    fn next_page(&mut self) -> Result<bool, Error> {
        loop {
            let Some(p) = page_at(&*self.src, self.next_at)? else { return Ok(false) };
            self.next_at = p.end();
            match self.serial {
                None => self.serial = Some(p.serial),
                // another logical stream (a chained file): its pages are not ours
                Some(s) if s != p.serial => {
                    if p.flags & FIRST != 0 {
                        return Ok(false);
                    }
                    continue;
                }
                _ => {}
            }
            let cont = p.flags & CONTINUED != 0;
            if !cont && self.partial_len > 0 {
                return Err(Error::Broken("packet not continued"));
            }
            if cont && self.partial_len == 0 && !self.drop_continued {
                return Err(Error::Broken("continued page without a packet"));
            }
            if !cont {
                self.drop_continued = false;
            }
            self.seg = 0;
            self.off = 0;
            self.page = Some(p);
            return Ok(true);
        }
    }

    pub fn packet(&mut self) -> Result<Option<Packet>, Error> {
        loop {
            let need_page = match &self.page {
                None => true,
                Some(p) => self.seg >= p.lacing.len(),
            };
            if need_page {
                let last = self.page.as_ref().is_some_and(|p| p.flags & LAST != 0);
                if last || !self.next_page()? {
                    self.ended = true;
                    if self.partial_len > 0 {
                        return Err(Error::Broken("stream ends inside a packet"));
                    }
                    return Ok(None);
                }
                continue;
            }
            let Some(p) = &self.page else { continue };
            let l = usize::from(p.lacing[self.seg]);
            let piece = &p.data[self.off..self.off + l];
            if self.partial_len + l <= MAX_PACKET {
                self.partial.extend_from_slice(piece);
            }
            self.partial_len += l;
            self.off += l;
            self.seg += 1;
            if l < 255 {
                let ends_page = !p.lacing[self.seg..].iter().any(|&l| l < 255);
                let granule = (ends_page && p.granule != -1).then_some(p.granule);
                let skipped = self.partial_len > MAX_PACKET;
                let data = std::mem::take(&mut self.partial);
                self.partial_len = 0;
                if self.drop_continued {
                    // the tail of a packet begun before the seek point
                    self.drop_continued = false;
                    continue;
                }
                return Ok(Some(Packet { data: if skipped { Vec::new() } else { data }, granule, skipped }));
            }
        }
    }
}

/// Writes one logical stream as pages.
pub struct Writer<W: Write> {
    w: W,
    serial: u32,
    seq: u32,
    lacing: Vec<u8>,
    data: Vec<u8>,
    granule: i64,
    first: bool,
    /// the last page ended inside a packet
    cont: bool,
    pub written: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(w: W, serial: u32) -> Self {
        Writer { w, serial, seq: 0, lacing: Vec::new(), data: Vec::new(), granule: -1, first: true, cont: false, written: 0 }
    }

    /// Add a packet whose last sample is at `granule`.
    pub fn packet(&mut self, p: &[u8], granule: i64) -> io::Result<()> {
        let mut rest = p;
        loop {
            if self.lacing.len() == 255 {
                self.page(false)?;
            }
            let l = rest.len().min(255);
            self.lacing.push(l as u8);
            self.data.extend_from_slice(&rest[..l]);
            rest = &rest[l..];
            if l < 255 {
                self.granule = granule;
                return Ok(());
            }
        }
    }

    /// End the page now (the headers each sit on their own page).
    pub fn flush(&mut self) -> io::Result<()> {
        if !self.lacing.is_empty() {
            self.page(false)?;
        }
        Ok(())
    }

    /// End the page if it holds enough: about a second of the small copy,
    /// so a seek reads little.
    pub fn maybe_flush(&mut self) -> io::Result<()> {
        if self.lacing.len() >= 100 || self.data.len() >= 16 << 10 {
            self.page(false)?;
        }
        Ok(())
    }

    /// The last page, marked as the end of the stream.
    pub fn finish(mut self) -> io::Result<(W, u64)> {
        self.page(true)?;
        self.w.flush()?;
        Ok((self.w, self.written))
    }

    fn page(&mut self, last: bool) -> io::Result<()> {
        let mut h = Vec::with_capacity(HEADER + self.lacing.len() + self.data.len());
        h.extend_from_slice(b"OggS");
        h.push(0);
        h.push((u8::from(self.cont) * CONTINUED) | (u8::from(self.first) * FIRST) | (u8::from(last) * LAST));
        // a page on which no packet ends carries -1
        let g = if self.lacing.last().is_some_and(|&l| l < 255) { self.granule } else { -1 };
        h.extend_from_slice(&g.to_le_bytes());
        h.extend_from_slice(&self.serial.to_le_bytes());
        h.extend_from_slice(&self.seq.to_le_bytes());
        h.extend_from_slice(&[0; 4]);
        h.push(self.lacing.len() as u8);
        h.extend_from_slice(&self.lacing);
        h.extend_from_slice(&self.data);
        let c = crc(&h);
        h[22..26].copy_from_slice(&c.to_le_bytes());
        self.w.write_all(&h)?;
        self.written += h.len() as u64;
        self.seq += 1;
        self.first = false;
        self.cont = self.lacing.last().is_some_and(|&l| l == 255);
        self.lacing.clear();
        self.data.clear();
        Ok(())
    }
}
