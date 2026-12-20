//! Ogg: the first stream's identification and comment packets (Vorbis,
//! Opus, FLAC in Ogg), its length from the last page's granule position.
use super::{flac, le16, le32, le64, vorbis, Budget, Codec, Container, Error, Found, Read, MAX_BLOCK};

/// The packets of the first logical stream, from its first pages, until
/// `want` packets are whole or the size cap is reached.
fn packets(b: &Budget, start: u64, want: usize) -> Option<Vec<Vec<u8>>> {
    let mut at = start;
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut serial = None;
    let mut total = 0usize;
    for _ in 0..512 {
        let h = b.exact(at, 27)?;
        if &h[0..4] != b"OggS" {
            return None;
        }
        let segs = usize::from(h[26]);
        let lacing = b.exact(at + 27, segs)?;
        let body_len: usize = lacing.iter().map(|&l| usize::from(l)).sum();
        let s = le32(&h, 14)?;
        let page_at = at + 27 + segs as u64;
        at = page_at + body_len as u64;
        if *serial.get_or_insert(s) != s {
            continue; // another stream's page
        }
        let body = b.exact(page_at, body_len)?;
        let mut p = 0usize;
        for &l in &lacing {
            let l = usize::from(l);
            cur.extend_from_slice(body.get(p..p + l)?);
            p += l;
            total += l;
            if total > MAX_BLOCK {
                return None;
            }
            if l < 255 {
                out.push(std::mem::take(&mut cur));
                if out.len() == want {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

/// The granule position of the stream's last page, from the file's end.
fn last_granule(b: &Budget) -> Option<u64> {
    let size = b.size();
    let span = 65_307u64.min(size);
    let tail = b.read(size - span, span as usize)?;
    let i = tail.windows(4).rposition(|w| w == b"OggS")?;
    let g = le64(&tail, i + 6)?;
    (g != u64::MAX).then_some(g)
}

pub(crate) fn read(b: &Budget, start: u64) -> Result<Read, Error> {
    let ps = packets(b, start, 2).ok_or(Error::Broken)?;
    let id = ps.first().ok_or(Error::Broken)?;
    let mut f = Found::default();
    let mut r;
    if id.starts_with(b"\x01vorbis") && id.len() >= 30 {
        r = Read::new(Container::Ogg, Codec::Vorbis);
        r.channels = id[11];
        r.rate = le32(id, 12).ok_or(Error::Broken)?;
        let nominal = le32(id, 20).unwrap_or(0) as i32;
        if nominal > 0 {
            r.bitrate = Some(nominal as u32 / 1000);
        }
        if let Some(c) = ps.get(1).filter(|c| c.starts_with(b"\x03vorbis")) {
            vorbis::comments(&c[7..], &mut f);
        }
        if let Some(g) = last_granule(b) {
            r.samples(g);
        }
    } else if id.starts_with(b"OpusHead") && id.len() >= 19 {
        r = Read::new(Container::Ogg, Codec::Opus);
        r.channels = id[9];
        let pre_skip = le16(id, 10).ok_or(Error::Broken)?;
        // Opus always decodes at 48 kHz; the input rate is only informative
        r.rate = 48_000;
        r.delay = u32::from(pre_skip);
        if let Some(c) = ps.get(1).filter(|c| c.starts_with(b"OpusTags")) {
            vorbis::comments(&c[8..], &mut f);
        }
        if let Some(g) = last_granule(b) {
            r.samples(g.saturating_sub(u64::from(pre_skip)));
        }
    } else if id.starts_with(b"\x7fFLAC") && id.len() >= 13 + 4 + 34 {
        r = Read::new(Container::Ogg, Codec::Flac);
        flac::streaminfo(&mut r, &id[13 + 4..]).ok_or(Error::Broken)?;
        if let Some(c) = ps.get(1).filter(|c| c.first().map(|k| k & 0x7f) == Some(4)) {
            vorbis::comments(c.get(4..).unwrap_or(&[]), &mut f);
        }
    } else {
        return Err(Error::Unknown);
    }
    if r.rate == 0 || r.channels == 0 {
        return Err(Error::Broken);
    }
    r.rate_from(b.size());
    r.tags = f.tags;
    for p in f.pictures {
        r.picture(p);
    }
    r.lyrics = f.lyrics;
    Ok(r)
}
