//! Where a moment of a FLAC file is, for one read over a network (music.md,
//! Playing). The library's own search halves the file again and again, and each
//! half is a question with its way there and back. Here the place is worked out
//! from the time, as a file is written fairly evenly, and put right by what the
//! frames found there say of themselves: one question most often, two at times.
use crate::source::{read_full, RangeSource};
use std::io;
use std::sync::Arc;

/// Looked through at one place: more than any frame of a usual file.
const WINDOW: u64 = 32 * 1024;
/// How often a place is worked out before the library's own search is left to it.
const TRIES: usize = 5;

/// What the file says of itself before its first frame.
pub(crate) struct Flac {
    /// "fLaC" and the one block a decoder needs, marked the last
    head: Vec<u8>,
    /// samples in a frame, where all have the same
    block: u64,
    rate: u32,
    frames: u64,
    first: u64,
}

impl Flac {
    /// None: not a file whose places can be worked out.
    pub(crate) fn of(src: &dyn RangeSource) -> io::Result<Option<Flac>> {
        let mut b = [0u8; 42];
        if read_full(src, 0, &mut b)? < b.len() || &b[..4] != b"fLaC" || b[4] & 0x7F != 0 || b[5..8] != [0, 0, 34] {
            return Ok(None);
        }
        let info = &b[8..];
        let block = u64::from(u16::from_be_bytes([info[2], info[3]]));
        let rate = u32::from(info[10]) << 12 | u32::from(info[11]) << 4 | u32::from(info[12]) >> 4;
        let frames = u64::from(info[13] & 15) << 32 | u64::from(u32::from_be_bytes([info[14], info[15], info[16], info[17]]));
        let (mut last, mut at) = (b[4] & 0x80 != 0, 42u64);
        // past the tags and the pictures, by their lengths alone
        for _ in 0..256 {
            if last {
                break;
            }
            let mut h = [0u8; 4];
            if read_full(src, at, &mut h)? < 4 {
                return Ok(None);
            }
            last = h[0] & 0x80 != 0;
            at += 4 + u64::from(u32::from_be_bytes([0, h[1], h[2], h[3]]));
        }
        if !last || block == 0 || rate == 0 || frames == 0 || at >= src.size() {
            return Ok(None);
        }
        let mut head = b.to_vec();
        head[4] = 0x80;
        Ok(Some(Flac { head, block, rate, frames, first: at }))
    }

    /// A frame's first sample, if `b` begins with a frame's header.
    fn frame(&self, b: &[u8]) -> Option<u64> {
        if b.len() < 6 || b[0] != 0xFF || b[1] & 0xFE != 0xF8 || b[2] >> 4 == 0 || b[2] & 15 == 15 || b[3] >> 4 > 10 || b[3] & 1 != 0 {
            return None;
        }
        // its number, written as a letter of UTF-8 is
        let more = match b[4].leading_ones() as usize {
            0 => 0,
            n @ 2..=7 => n - 1,
            _ => return None,
        };
        let mut n = u64::from(b[4]) & if more == 0 { 0x7F } else { 0x3F >> more };
        for x in b.get(5..5 + more)? {
            if x & 0xC0 != 0x80 {
                return None;
            }
            n = n << 6 | u64::from(x & 0x3F);
        }
        let size = match b[2] >> 4 { 6 => 1, 7 => 2, _ => 0 };
        let rate = match b[2] & 15 { 12 => 1, 13 | 14 => 2, _ => 0 };
        let end = 5 + more + size + rate;
        let sum = b.get(..end)?.iter().fold(0u8, |c, x| (0..8).fold(c ^ x, |c, _| if c & 0x80 != 0 { c << 1 ^ 7 } else { c << 1 }));
        (sum == *b.get(end)?).then(|| if b[1] & 1 == 0 { n.saturating_mul(self.block) } else { n })
    }

    /// The place of a frame at or a little before the sample `to`, and its first sample.
    pub(crate) fn find(&self, src: &dyn RangeSource, to: u64) -> io::Result<Option<(u64, u64)>> {
        let to = to.min(self.frames - 1);
        let (mut low, mut high) = ((self.first, 0u64), (src.size(), self.frames));
        // decoded and not heard on the way there: too little to wait for
        let near = |ts: u64| to - ts <= u64::from(self.rate) / 2;
        let mut b = vec![0u8; WINDOW as usize];
        for _ in 0..TRIES {
            if near(low.1) {
                return Ok(Some(low));
            }
            let part = (to - low.1) as f64 / (high.1 - low.1).max(1) as f64;
            // a little before it: what follows is played
            let at = (low.0 + ((high.0 - low.0) as f64 * part) as u64).saturating_sub(WINDOW / 2).max(low.0);
            let n = read_full(src, at, &mut b)?;
            let (mut before, mut after) = (None, None);
            for i in 0..n {
                let Some(ts) = self.frame(&b[i..n]).filter(|ts| (low.1..high.1).contains(ts)) else { continue };
                if ts > to {
                    after = Some((at + i as u64, ts));
                    break;
                }
                before = Some((at + i as u64, ts));
            }
            match (before, after) {
                (Some(p), Some(_)) => return Ok(Some(p)),
                (Some(p), None) if p.0 > low.0 => low = p,
                (None, Some(p)) if p.0 < high.0 => high = p,
                _ => return Ok(None),
            }
        }
        Ok(near(low.1).then_some(low))
    }

    /// The file as if it began with the frame at `at`.
    pub(crate) fn from(&self, src: Arc<dyn RangeSource>, at: u64) -> Arc<dyn RangeSource> {
        Arc::new(From { head: self.head.clone(), src, at })
    }
}

struct From {
    head: Vec<u8>,
    src: Arc<dyn RangeSource>,
    at: u64,
}

impl RangeSource for From {
    fn size(&self) -> u64 {
        self.head.len() as u64 + self.src.size().saturating_sub(self.at)
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let h = self.head.len() as u64;
        if at >= h {
            return self.src.read_at(at - h + self.at, buf);
        }
        let left = &self.head[at as usize..];
        let n = left.len().min(buf.len());
        buf[..n].copy_from_slice(&left[..n]);
        Ok(n)
    }
    fn far(&self) -> bool {
        self.src.far()
    }
    fn stop(&self) -> bool {
        self.src.stop()
    }
}
