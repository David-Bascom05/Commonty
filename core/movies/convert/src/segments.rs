//! Fragmented MP4 cut into what a MediaSource takes: the init segment
//! (ftyp and moov) once, then each moof with its mdat, as bytes arrive.
use std::io::Read;

#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Init(Vec<u8>),
    Media(Vec<u8>),
}

/// The most one box may be: a segment of a few seconds is far smaller.
pub const MOST_BOX: u64 = 256 << 20;

pub struct Segments<R> {
    r: R,
    init: Vec<u8>,
    sent_init: bool,
    held: Vec<u8>,
    // per track: what each fragment's decode time is moved back by (retimed)
    retime: Option<Vec<(u32, u64)>>,
}

impl<R: Read> Segments<R> {
    pub fn new(r: R) -> Self { Segments { r, init: Vec::new(), sent_init: false, held: Vec::new(), retime: None } }

    /// For a rewrap from a seek (ffmpeg's `frag_discont`): ffmpeg starts
    /// each track's fragments at its first picture's time, not its first
    /// decoding's, so every picture is labelled late by the first sample's
    /// composition offset (one or two frames, the B-frames' delay; read by
    /// qtdemux, the demuxer a window's MediaSource uses, which no edit list
    /// corrects). Each fragment's decode time is moved back by that offset,
    /// so each picture has its own time in the film.
    pub fn retimed(r: R) -> Self { Segments { retime: Some(Vec::new()), ..Segments::new(r) } }

    // one whole top-level box: its type and bytes, or None at the end
    fn next_box(&mut self) -> std::io::Result<Option<([u8; 4], Vec<u8>)>> {
        let mut head = [0u8; 8];
        let mut got = 0;
        while got < 8 {
            let n = self.r.read(&mut head[got..])?;
            if n == 0 {
                return if got == 0 { Ok(None) } else { Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "a box cut short")) };
            }
            got += n;
        }
        let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let kind = [head[4], head[5], head[6], head[7]];
        let mut out = head.to_vec();
        if size == 1 {
            let mut big = [0u8; 8];
            self.r.read_exact(&mut big)?;
            size = u64::from_be_bytes(big);
            out.extend_from_slice(&big);
        }
        if size < out.len() as u64 || size > MOST_BOX {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not fragmented MP4"));
        }
        let rest = size - out.len() as u64;
        let at = out.len();
        out.resize(size as usize, 0);
        self.r.read_exact(&mut out[at..at + rest as usize])?;
        Ok(Some((kind, out)))
    }

    /// The next piece, or None when the stream has ended.
    pub fn next_piece(&mut self) -> std::io::Result<Option<Piece>> {
        loop {
            let Some((kind, bytes)) = self.next_box()? else { return Ok(None) };
            match &kind {
                b"ftyp" | b"moov" if !self.sent_init => {
                    let done = &kind == b"moov";
                    self.init.extend_from_slice(&bytes);
                    if done { self.sent_init = true; return Ok(Some(Piece::Init(std::mem::take(&mut self.init)))); }
                }
                b"moof" | b"styp" | b"sidx" | b"prft" => self.held.extend_from_slice(&bytes),
                b"mdat" => {
                    if let Some(shifts) = &mut self.retime { retime(&mut self.held, shifts); }
                    self.held.extend_from_slice(&bytes);
                    return Ok(Some(Piece::Media(std::mem::take(&mut self.held))));
                }
                // free space, the index at the end: nothing to play
                _ => {}
            }
        }
    }
}

// the boxes directly inside `b[at..end]`: (type, start of the body, end)
fn children(b: &[u8], mut at: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    while at + 8 <= end {
        let size = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        let kind = [b[at + 4], b[at + 5], b[at + 6], b[at + 7]];
        if size < 8 || at + size > end { break; }
        out.push((kind, at + 8, at + size));
        at += size;
    }
    out
}

// each traf of the moofs in `held`: its tfdt moved back by its track's
// first sample's composition offset (learned from the first fragment)
fn retime(held: &mut [u8], shifts: &mut Vec<(u32, u64)>) {
    for (kind, body, end) in children(held, 0, held.len()) {
        if &kind != b"moof" { continue; }
        for (kind, tb, te) in children(held, body, end) {
            if &kind != b"traf" { continue; }
            let parts = children(held, tb, te);
            let Some(&(_, hb, he)) = parts.iter().find(|p| &p.0 == b"tfhd") else { continue };
            if he < hb + 8 { continue; }
            let track = u32::from_be_bytes([held[hb + 4], held[hb + 5], held[hb + 6], held[hb + 7]]);
            if !shifts.iter().any(|(t, _)| *t == track) {
                shifts.push((track, first_offset(held, &parts).unwrap_or(0)));
            }
            let shift = shifts.iter().find(|(t, _)| *t == track).map_or(0, |s| s.1);
            let Some(&(_, db, de)) = parts.iter().find(|p| &p.0 == b"tfdt") else { continue };
            if shift == 0 || de < db + 8 { continue; }
            if held[db] == 1 && de >= db + 12 {
                let t = u64::from_be_bytes(held[db + 4..db + 12].try_into().unwrap_or_default());
                if t >= shift { held[db + 4..db + 12].copy_from_slice(&(t - shift).to_be_bytes()); }
            } else {
                let t = u64::from(u32::from_be_bytes(held[db + 4..db + 8].try_into().unwrap_or_default()));
                if t >= shift { held[db + 4..db + 8].copy_from_slice(&((t - shift) as u32).to_be_bytes()); }
            }
        }
    }
}

// the first sample's composition offset in a traf's first trun, if positive
fn first_offset(b: &[u8], parts: &[([u8; 4], usize, usize)]) -> Option<u64> {
    let &(_, rb, re) = parts.iter().find(|p| &p.0 == b"trun")?;
    if re < rb + 8 { return None; }
    let version = b[rb];
    let flags = u32::from_be_bytes([0, b[rb + 1], b[rb + 2], b[rb + 3]]);
    if flags & 0x800 == 0 || u32::from_be_bytes(b.get(rb + 4..rb + 8).filter(|_| rb + 8 <= re)?.try_into().ok()?) == 0 { return None; }
    let mut at = rb + 8;
    if flags & 0x1 != 0 { at += 4; }
    if flags & 0x4 != 0 { at += 4; }
    for bit in [0x100, 0x200, 0x400] { if flags & bit != 0 { at += 4; } }
    let raw = b.get(at..at + 4).filter(|_| at + 4 <= re)?;
    let raw = u32::from_be_bytes(raw.try_into().ok()?);
    let off = if version == 1 { i64::from(raw as i32) } else { i64::from(raw) };
    u64::try_from(off).ok().filter(|&o| o > 0)
}
