//! WAV (RIFF) and AIFF: the format chunk, the audio's size, and the tags in
//! an `id3 ` chunk or RIFF's LIST INFO.
use super::{be16, be32, id3, le16, le32, Budget, Codec, Container, Error, Found, Read, MAX_BLOCK, MAX_FIELDS};
use crate::text;

/// The chunks after the 12-byte header: (id, offset of the body, length).
fn chunks(b: &Budget, big: bool) -> Vec<([u8; 4], u64, u64)> {
    let mut out = Vec::new();
    let mut at = 12u64;
    while out.len() < MAX_FIELDS {
        let Some(h) = b.exact(at, 8) else { break };
        let id: [u8; 4] = h[0..4].try_into().unwrap_or([0; 4]);
        let len = u64::from(if big { be32(&h, 4) } else { le32(&h, 4) }.unwrap_or(0));
        out.push((id, at + 8, len));
        at = at + 8 + len + (len & 1);
        if at >= b.size() {
            break;
        }
    }
    out
}

fn body(b: &Budget, at: u64, len: u64) -> Option<Vec<u8>> {
    let n = usize::try_from(len).ok().filter(|&n| n <= MAX_BLOCK)?;
    b.exact(at, n)
}

fn tags_from_id3(b: &Budget, at: u64, r: &mut Read) {
    if let (Some(found), _) = id3::read_v2_at(b, at) {
        take(found, r);
    }
}

fn take(found: Found, r: &mut Read) {
    r.tags.fill(&found.tags);
    for p in found.pictures {
        r.picture(p);
    }
    if r.lyrics.plain.is_none() {
        r.lyrics = found.lyrics;
    }
}

pub(crate) fn read_wav(b: &Budget) -> Result<Read, Error> {
    let mut r = Read::new(Container::Wav, Codec::Pcm);
    let mut data_len = None;
    let mut fmt_ok = false;
    for (id, at, len) in chunks(b, false) {
        match &id {
            b"fmt " => {
                let f = body(b, at, len.min(64)).ok_or(Error::Broken)?;
                let tag = le16(&f, 0).ok_or(Error::Broken)?;
                // PCM, IEEE float, or the extensible form
                if !matches!(tag, 1 | 3 | 0xfffe) {
                    r.codec = Codec::Unknown;
                }
                r.channels = le16(&f, 2).unwrap_or(0).min(255) as u8;
                r.rate = le32(&f, 4).unwrap_or(0);
                r.depth = le16(&f, 14).and_then(|d| u8::try_from(d).ok());
                fmt_ok = r.rate > 0 && r.channels > 0;
            }
            b"data" => data_len = Some(len.min(b.size().saturating_sub(at))),
            b"id3 " | b"ID3 " => tags_from_id3(b, at, &mut r),
            b"LIST" => {
                if let Some(l) = body(b, at, len) {
                    if l.starts_with(b"INFO") {
                        info(&l[4..], &mut r);
                    }
                }
            }
            _ => {}
        }
    }
    if !fmt_ok {
        return Err(Error::Broken);
    }
    if let (Some(n), Some(d)) = (data_len, r.depth) {
        let frame = u64::from(r.channels) * u64::from(d).div_ceil(8);
        if let Some(samples) = n.checked_div(frame) {
            r.samples(samples);
        }
        r.rate_from(n);
    }
    Ok(r)
}

/// RIFF INFO: INAM, IART, IPRD, ICRD, IGNR, ITRK.
fn info(b: &[u8], r: &mut Read) {
    let mut f = Found::default();
    let mut at = 0usize;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = le32(b, at + 4).unwrap_or(0) as usize;
        let Some(v) = (at + 8).checked_add(len).and_then(|e| b.get(at + 8..e)) else { break };
        let v = text::latin1(v.split(|&c| c == 0).next().unwrap_or(&[]));
        let key = match id {
            b"INAM" => "TITLE",
            b"IART" => "ARTIST",
            b"IPRD" => "ALBUM",
            b"ICRD" => "DATE",
            b"IGNR" => "GENRE",
            b"ITRK" | b"IPRT" => "TRACKNUMBER",
            _ => "",
        };
        if !key.is_empty() {
            super::field(&mut f, key, &v);
        }
        at += 8 + len + (len & 1);
    }
    take(f, r);
}

/// The 80-bit extended float AIFF gives its rate in.
fn extended(b: &[u8]) -> Option<u32> {
    let exp = i32::from(be16(b, 0)? & 0x7fff) - 16383 - 63;
    let mant = u64::from_be_bytes(b.get(2..10)?.try_into().ok()?);
    let v = if exp >= 0 { mant.checked_shl(exp as u32)? } else { mant.checked_shr((-exp) as u32).unwrap_or(0) };
    u32::try_from(v).ok()
}

pub(crate) fn read_aiff(b: &Budget) -> Result<Read, Error> {
    let mut r = Read::new(Container::Aiff, Codec::Pcm);
    let mut frames = None;
    let mut ssnd = None;
    for (id, at, len) in chunks(b, true) {
        match &id {
            b"COMM" => {
                let c = body(b, at, len.min(64)).ok_or(Error::Broken)?;
                r.channels = be16(&c, 0).unwrap_or(0).min(255) as u8;
                frames = be32(&c, 2).map(u64::from);
                r.depth = be16(&c, 6).and_then(|d| u8::try_from(d).ok());
                r.rate = c.get(8..18).and_then(extended).unwrap_or(0);
                // AIFC: anything but uncompressed big- or little-endian PCM
                if let Some(kind) = c.get(18..22) {
                    if !matches!(kind, b"NONE" | b"sowt" | b"twos" | b"fl32" | b"fl64") {
                        r.codec = Codec::Unknown;
                    }
                }
            }
            b"SSND" => ssnd = Some(len),
            b"ID3 " | b"id3 " => tags_from_id3(b, at, &mut r),
            _ => {}
        }
    }
    if r.rate == 0 || r.channels == 0 {
        return Err(Error::Broken);
    }
    if let Some(n) = frames {
        r.samples(n);
    }
    if let Some(n) = ssnd {
        r.rate_from(n);
    }
    Ok(r)
}
