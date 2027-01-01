//! An original as it came, read in parts from its kept form: one of any size
//! goes into a zip without being held whole.
use crate::{kept, mp4};
use std::io::{Error, Read, Result as Io};

const STEP: u64 = 4 << 20;

/// Part of the kept form: from where, and how long.
pub type Range<'a> = &'a dyn Fn(u64, u64) -> Result<Vec<u8>, String>;

enum Part { Bytes(Vec<u8>), Kept(u64, u64) }

pub struct Original<'a> {
    range: Range<'a>,
    parts: std::collections::VecDeque<Part>,
    buf: Vec<u8>,
    at: usize,
    pub len: u64,
    /// the original's own, as it was when it came (blake3)
    pub hash: [u8; 32],
}

/// None for a form that is only rebuilt whole.
pub fn open(range: Range<'_>) -> Result<Option<Original<'_>>, String> {
    let bad = || "a damaged original".to_string();
    let head = range(0, kept::HEAD as u64)?;
    let (codec, len) = kept::head(&head)?;
    let hash = head.get(13..45).and_then(|h| h.try_into().ok()).ok_or_else(bad)?;
    let from = kept::HEAD as u64;
    let parts = match codec {
        kept::STORED => vec![Part::Kept(from, len)],
        // its index was moved to its front (mp4.rs): back to where it was
        mp4::ID => {
            let was = u64::from_be_bytes(range(from, 8)?.try_into().map_err(|_| bad())?);
            let body = from + 8;
            let (mut at, size) = (0u64, |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            let (at, moov) = loop {
                if at >= len { return Err(bad()); }
                let h = range(body + at, 16.min(len - at))?;
                if h.len() < 8 { return Err(bad()); }
                let n = match size(&h) {
                    1 => u64::from_be_bytes(h.get(8..16).ok_or_else(bad)?.try_into().map_err(|_| bad())?),
                    0 => len - at,
                    n => u64::from(n),
                };
                if n < 8 || at.checked_add(n).is_none_or(|e| e > len) { return Err(bad()); }
                if &h[4..8] == b"moov" { break (at, n); }
                at += n;
            };
            // an index is small; one that says otherwise is not held
            if moov > 256 << 20 || was < at || was > len - moov { return Err(bad()); }
            let mut index = Vec::new();
            while (index.len() as u64) < moov {
                let done = index.len() as u64;
                let b = range(body + at + done, STEP.min(moov - done))?;
                if b.is_empty() { return Err(bad()); }
                index.extend(b);
            }
            if index.len() as u64 != moov || !mp4::unshift(&mut index, moov) { return Err(bad()); }
            vec![Part::Kept(body, at), Part::Kept(body + at + moov, was - at), Part::Bytes(index), Part::Kept(body + was + moov, len - moov - was)]
        }
        _ => return Ok(None),
    };
    Ok(Some(Original { range, parts: parts.into(), buf: Vec::new(), at: 0, len, hash }))
}

impl Read for Original<'_> {
    fn read(&mut self, out: &mut [u8]) -> Io<usize> {
        while self.at == self.buf.len() {
            self.at = 0;
            self.buf = match self.parts.pop_front() {
                None => { self.buf = Vec::new(); return Ok(0); }
                Some(Part::Bytes(b)) => b,
                Some(Part::Kept(_, 0)) => Vec::new(),
                Some(Part::Kept(from, n)) => {
                    let b = (self.range)(from, n.min(STEP)).map_err(Error::other)?;
                    if b.is_empty() || b.len() as u64 > n { return Err(Error::other("a damaged original")); }
                    self.parts.push_front(Part::Kept(from + b.len() as u64, n - b.len() as u64));
                    b
                }
            };
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_original_read_in_parts_is_what_came() {
        let film = mp4::tests::sample();
        for (kept, came) in [(kept::keep_streamable(&film, &mp4::Faststart), &film), (kept::keep(b"a small one", &[]), &b"a small one".to_vec())] {
            // no more than 7 bytes at a time, as a box may answer
            let range = |from: u64, n: u64| { let s = from as usize; Ok(kept[s..(s + n.min(if n <= 46 { 46 } else { 7 }) as usize).min(kept.len())].to_vec()) };
            let mut o = open(&range).unwrap().unwrap();
            let mut back = Vec::new();
            o.read_to_end(&mut back).unwrap();
            assert_eq!((&back, o.len, o.hash), (came, came.len() as u64, *blake3::hash(came).as_bytes()));
        }
        // cut short or changed: an error, never another film
        let kept = kept::keep_streamable(&film, &mp4::Faststart);
        for cut in 0..kept.len() {
            let range = |from: u64, n: u64| { let (s, e) = ((from as usize).min(cut), (from.saturating_add(n) as usize).min(cut)); Ok(kept[s..e].to_vec()) };
            let whole = open(&range).and_then(|o| { let mut b = Vec::new(); o.ok_or("whole")?.read_to_end(&mut b).map(|_| b).map_err(|e| e.to_string()) });
            assert!(whole.is_err(), "{cut}");
        }
    }
}
