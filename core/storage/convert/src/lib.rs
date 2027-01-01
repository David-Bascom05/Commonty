//! Converting on a box (movies.md, Playing): the device's order, and the
//! frames that carry a conversion. The device dials one of its owner's
//! boxes on ALPN, opens a stream, writes its signed order and finishes its
//! half; the box answers with frames (Piece, then End or Fail). On the box,
//! the piece server (which holds the keys and reads the stripes) speaks the
//! same frames on a unix socket to the converter service, which holds no
//! key, runs ffmpeg under systemd's sandboxing and asks for the video's
//! bytes by range (Start, Range, Bytes, RangeFailed).
//!
//! A frame: its kind (one byte), its length (four bytes, big-endian), then
//! that many bytes.
#![forbid(unsafe_code)]
use std::io::{Read, Write};

pub const ALPN: &[u8] = b"commonty/movies-convert/1";
const MAGIC: &[u8] = b"commonty movies convert order v1\0";
// an order whose file is a shared space's; a box from before knows only v1
const MAGIC_SPACE: &[u8] = b"commonty movies convert order v2\0";
/// An order at most: a film's chunk list (each chunk its key, place and
/// stripe) is a few MB for the longest.
pub const MOST_ORDER: usize = 32 << 20;
/// An order is good this many seconds either side of the box's clock.
pub const FRESH: u64 = 300;
/// A frame's bytes at most: a piece of a few seconds, or a range asked.
pub const MOST_FRAME: usize = 32 << 20;
/// A range asked of the box at once, at most.
pub const MOST_RANGE: u64 = 4 << 20;
/// No subtitle burned in.
pub const NO_BURN: u8 = 0xff;

/// The burn byte as plan::args takes it.
pub fn burn_of(b: u8) -> Option<u32> { (b != NO_BURN).then_some(u32::from(b.min(31))) }

/// The height and the kbit/s asked for, held to what a player wants.
pub fn asked(height: u32, kbps: u32) -> (u32, u32) { (height.clamp(240, 1080), kbps.clamp(300, 20_000)) }

/// The order's fixed head: what a box checks before it reads the rest.
pub const HEAD: usize = MAGIC.len() + 96;

/// The box, the owner and the device an order's head names.
pub type Head = ([u8; 32], [u8; 32], [u8; 32]);

pub fn head(b: &[u8]) -> Result<Head, String> {
    let mut r = Cursor { b, at: 0 };
    let magic = r.take(MAGIC.len())?;
    if magic != MAGIC && magic != MAGIC_SPACE {
        return Err("not an order".into());
    }
    Ok((r.key()?, r.key()?, r.key()?))
}

/// ffmpeg's demuxer for a container recorded at import ("mkv", "mp4"), from
/// real video demuxers only; anything else is not converted.
pub fn demuxer(container: &str) -> Option<&'static str> {
    Some(match container.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => "mov",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "ts" | "m2ts" => "mpegts",
        "mpg" | "mpeg" => "mpeg",
        "wmv" => "asf",
        "flv" => "flv",
        "ogv" => "ogg",
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// the box asked
    pub to: [u8; 32],
    /// the storage owner whose file it is, or (`space`) who asks
    pub owner: [u8; 32],
    /// the device that asks and signs, one the owner's account lists
    pub device: [u8; 32],
    pub at: u64,
    pub nonce: [u8; 16],
    /// the container recorded at import (plan::demuxer)
    pub container: String,
    pub from_ms: u64,
    pub height: u32,
    pub kbps: u32,
    /// what is copied rather than encoded (plan::Copy::byte)
    pub copy: u8,
    /// a picture subtitle track to burn in, NO_BURN for none
    pub burn: u8,
    /// bytes of the stored object before the video (Photos' kept header)
    pub skip: u64,
    /// the video's length
    pub total: u64,
    /// `file` is a shared space's (a family library's), not the owner's own
    pub space: bool,
    /// the stored object's chunks, keyed (commonty_storage::shared::encode
    /// of Client::keyed_file), or with `space` a shared space's file
    /// (commonty_storage::space_file)
    pub file: Vec<u8>,
}

impl Order {
    /// What the device signs: everything, the file included.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut b = if self.space { MAGIC_SPACE } else { MAGIC }.to_vec();
        b.extend_from_slice(&self.to);
        b.extend_from_slice(&self.owner);
        b.extend_from_slice(&self.device);
        b.extend_from_slice(&self.at.to_be_bytes());
        b.extend_from_slice(&self.nonce);
        b.push(self.container.len() as u8);
        b.extend_from_slice(self.container.as_bytes());
        b.extend_from_slice(&self.from_ms.to_be_bytes());
        b.extend_from_slice(&self.height.to_be_bytes());
        b.extend_from_slice(&self.kbps.to_be_bytes());
        b.push(self.copy);
        b.push(self.burn);
        b.extend_from_slice(&self.skip.to_be_bytes());
        b.extend_from_slice(&self.total.to_be_bytes());
        b.extend_from_slice(&(self.file.len() as u64).to_be_bytes());
        b.extend_from_slice(&self.file);
        b
    }

    /// The order on the wire: its signed bytes, then the signature.
    pub fn encode(&self, signature: &[u8; 64]) -> Vec<u8> {
        let mut b = self.signed_bytes();
        b.extend_from_slice(signature);
        b
    }

    /// An order and its signature, every length checked; the signature is
    /// the caller's to verify over `signed_bytes`.
    pub fn decode(b: &[u8]) -> Result<(Order, [u8; 64]), String> {
        if b.len() > MOST_ORDER + 1024 {
            return Err("an order too large".into());
        }
        let mut r = Cursor { b, at: 0 };
        let magic = r.take(MAGIC.len())?;
        let space = magic == MAGIC_SPACE;
        if !space && magic != MAGIC {
            return Err("not an order".into());
        }
        let to = r.key()?;
        let owner = r.key()?;
        let device = r.key()?;
        let at = r.u64()?;
        let nonce: [u8; 16] = r.take(16)?.try_into().map_err(|_| "nonce")?;
        let n = r.take(1)?[0] as usize;
        let container = String::from_utf8(r.take(n)?.to_vec()).map_err(|_| "a container name not text")?;
        let from_ms = r.u64()?;
        let height = r.u32()?;
        let kbps = r.u32()?;
        let copy = r.take(1)?[0];
        let burn = r.take(1)?[0];
        let skip = r.u64()?;
        let total = r.u64()?;
        let n = r.u64()?;
        if n > MOST_ORDER as u64 {
            return Err("an order too large".into());
        }
        let file = r.take(n as usize)?.to_vec();
        let signature: [u8; 64] = r.take(64)?.try_into().map_err(|_| "signature")?;
        if r.at != b.len() {
            return Err("bytes after an order".into());
        }
        Ok((Order { to, owner, device, at, nonce, container, from_ms, height, kbps, copy, burn, skip, total, space, file }, signature))
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len()).ok_or("an order cut short")?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn key(&mut self) -> Result<[u8; 32], String> { Ok(self.take(32)?.try_into().map_err(|_| "key")?) }
    fn u64(&mut self) -> Result<u64, String> { Ok(u64::from_be_bytes(self.take(8)?.try_into().map_err(|_| "u64")?)) }
    fn u32(&mut self) -> Result<u32, String> { Ok(u32::from_be_bytes(self.take(4)?.try_into().map_err(|_| "u32")?)) }
}

/// What a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// box to converter: container, from, height, kbps, total
    Start = 1,
    /// converter to box: an id, where, how long
    Range = 2,
    /// box to converter: an id, the bytes
    Bytes = 3,
    /// box to converter: an id, why
    RangeFailed = 4,
    /// a piece the player appends (the init segment first)
    Piece = 5,
    End = 6,
    /// why it stopped
    Fail = 7,
}

impl Kind {
    fn from(v: u8) -> Option<Kind> {
        Some(match v {
            1 => Kind::Start,
            2 => Kind::Range,
            3 => Kind::Bytes,
            4 => Kind::RangeFailed,
            5 => Kind::Piece,
            6 => Kind::End,
            7 => Kind::Fail,
            _ => return None,
        })
    }
}

pub fn write_frame(w: &mut impl Write, kind: Kind, body: &[u8]) -> std::io::Result<()> {
    if body.len() > MOST_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "a frame too large"));
    }
    let mut head = [0u8; 5];
    head[0] = kind as u8;
    head[1..].copy_from_slice(&(body.len() as u32).to_be_bytes());
    w.write_all(&head)?;
    w.write_all(body)?;
    w.flush()
}

/// The next frame, or None at a clean end between frames.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<(Kind, Vec<u8>)>> {
    let mut head = [0u8; 5];
    let mut got = 0;
    while got < head.len() {
        let n = r.read(&mut head[got..])?;
        if n == 0 {
            return if got == 0 { Ok(None) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) };
        }
        got += n;
    }
    let (kind, len) = parse_head(&head)?;
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some((kind, body)))
}

/// A frame's kind and length from its five-byte head.
pub fn parse_head(head: &[u8; 5]) -> std::io::Result<(Kind, usize)> {
    let kind = Kind::from(head[0]).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not a frame"))?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MOST_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a frame too large"));
    }
    Ok((kind, len))
}

/// Start: what the converter runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub container: String,
    pub from_ms: u64,
    pub height: u32,
    pub kbps: u32,
    pub total: u64,
    pub copy: u8,
    pub burn: u8,
}

impl Start {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![self.container.len() as u8];
        b.extend_from_slice(self.container.as_bytes());
        for v in [self.from_ms, u64::from(self.height), u64::from(self.kbps), self.total] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.push(self.copy);
        b.push(self.burn);
        b
    }
    pub fn decode(b: &[u8]) -> Result<Start, String> {
        let mut r = Cursor { b, at: 0 };
        let n = r.take(1)?[0] as usize;
        let container = String::from_utf8(r.take(n)?.to_vec()).map_err(|_| "a container name not text")?;
        let (from_ms, height, kbps, total) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?);
        let copy = r.take(1)?[0];
        let burn = r.take(1)?[0];
        if r.at != b.len() {
            return Err("bytes after a start".into());
        }
        Ok(Start { container, from_ms, height: height.min(u64::from(u32::MAX)) as u32, kbps: kbps.min(u64::from(u32::MAX)) as u32, total, copy, burn })
    }
}

/// Range: an id, where and how long; Bytes and RangeFailed: the id first.
pub fn range_body(id: u32, at: u64, len: u64) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    b.extend_from_slice(&at.to_be_bytes());
    b.extend_from_slice(&len.to_be_bytes());
    b
}

pub fn parse_range(b: &[u8]) -> Result<(u32, u64, u64), String> {
    let mut r = Cursor { b, at: 0 };
    let id = r.u32()?;
    let (at, len) = (r.u64()?, r.u64()?);
    if r.at != b.len() {
        return Err("bytes after a range".into());
    }
    Ok((id, at, len))
}

pub fn with_id(id: u32, rest: &[u8]) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    b.extend_from_slice(rest);
    b
}

pub fn split_id(b: &[u8]) -> Result<(u32, &[u8]), String> {
    if b.len() < 4 {
        return Err("a frame without its id".into());
    }
    Ok((u32::from_be_bytes([b[0], b[1], b[2], b[3]]), &b[4..]))
}
