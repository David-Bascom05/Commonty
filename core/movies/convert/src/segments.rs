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
}

impl<R: Read> Segments<R> {
    pub fn new(r: R) -> Self { Segments { r, init: Vec::new(), sent_init: false, held: Vec::new() } }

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
                    self.held.extend_from_slice(&bytes);
                    return Ok(Some(Piece::Media(std::mem::take(&mut self.held))));
                }
                // free space, the index at the end: nothing to play
                _ => {}
            }
        }
    }
}
