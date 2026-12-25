//! FLAC: STREAMINFO, VORBIS_COMMENT and PICTURE blocks.
use super::{flac_picture, vorbis, Budget, Codec, Container, Error, Found, Read, MAX_BLOCK, MAX_FIELDS};

/// STREAMINFO's 34 bytes: rate, channels, depth and samples.
pub(crate) fn streaminfo(r: &mut Read, s: &[u8]) -> Option<()> {
    let s = s.get(..18)?;
    let rate = (u32::from(s[10]) << 12) | (u32::from(s[11]) << 4) | (u32::from(s[12]) >> 4);
    let channels = ((s[12] >> 1) & 0x07) + 1;
    let depth = (((s[12] & 1) << 4) | (s[13] >> 4)) + 1;
    let samples = (u64::from(s[13] & 0x0f) << 32) | u64::from(u32::from_be_bytes([s[14], s[15], s[16], s[17]]));
    if rate == 0 {
        return None;
    }
    r.rate = rate;
    r.channels = channels;
    r.depth = Some(depth);
    r.samples(samples);
    Some(())
}

pub(crate) fn read(b: &Budget, start: u64) -> Result<Read, Error> {
    let mut r = Read::new(Container::Flac, Codec::Flac);
    let mut f = Found::default();
    let mut at = start + 4;
    let mut seen_info = false;
    for _ in 0..MAX_FIELDS {
        let Some(h) = b.exact(at, 4) else { break };
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7f;
        let len = (usize::from(h[1]) << 16) | (usize::from(h[2]) << 8) | usize::from(h[3]);
        at += 4;
        let wanted = matches!(kind, 0 | 4 | 6);
        if wanted && len <= MAX_BLOCK {
            let Some(body) = b.exact(at, len) else { break };
            match kind {
                0 => seen_info = streaminfo(&mut r, &body).is_some(),
                4 => vorbis::comments(&body, &mut f),
                _ => {
                    if let Some(p) = flac_picture(&body) {
                        f.picture(p)
                    }
                }
            }
        }
        at += len as u64;
        if last {
            break;
        }
    }
    if !seen_info {
        return Err(Error::Broken);
    }
    r.rate_from(b.size().saturating_sub(at));
    r.tags = f.tags;
    for p in f.pictures {
        r.picture(p);
    }
    r.lyrics = f.lyrics;
    Ok(r)
}
