//! Vorbis comments, as FLAC, Ogg Vorbis and Opus keep them.
use super::{field, flac_picture, le32, Found, MAX_FIELDS};
use crate::text;

/// A comment block (vendor, then `KEY=value` items), little-endian lengths.
pub(crate) fn comments(b: &[u8], f: &mut Found) {
    let Some(vl) = le32(b, 0) else { return };
    let mut at = 4usize.saturating_add(vl as usize);
    let Some(n) = le32(b, at) else { return };
    at += 4;
    for _ in 0..(n as usize).min(MAX_FIELDS) {
        let Some(len) = le32(b, at) else { return };
        at += 4;
        let Some(item) = at.checked_add(len as usize).and_then(|end| b.get(at..end)) else { return };
        at += len as usize;
        let Some(eq) = item.iter().position(|&c| c == b'=') else { continue };
        let key = text::latin1(&item[..eq]);
        if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE") {
            if let Some(p) = std::str::from_utf8(&item[eq + 1..]).ok().and_then(text::base64).and_then(|d| flac_picture(&d)) {
                f.picture(p);
            }
            continue;
        }
        field(f, &key, &text::utf8(&item[eq + 1..]));
    }
}
