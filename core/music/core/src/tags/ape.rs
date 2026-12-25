//! APEv2 at the end of a file (before an ID3v1 tag if there is one).
use super::{field, le32, Budget, Found, Picture, PictureKind, MAX_BLOCK, MAX_FIELDS};
use crate::text;

pub(crate) fn read(b: &Budget) -> Option<Found> {
    let size = b.size();
    // the footer is the last 32 bytes, or the 32 before ID3v1's 128
    let mut end = size;
    if size >= 128 && b.exact(size - 128, 3).as_deref() == Some(b"TAG") {
        end = size - 128;
    }
    let foot = b.exact(end.checked_sub(32)?, 32)?;
    if &foot[0..8] != b"APETAGEX" {
        return None;
    }
    let len = le32(&foot, 12)? as usize; // items and footer, not the header
    let count = le32(&foot, 16)? as usize;
    if !(32..=MAX_BLOCK).contains(&len) || end < len as u64 {
        return None;
    }
    let items = b.exact(end - len as u64, len - 32)?;
    let mut f = Found::default();
    let mut at = 0usize;
    for _ in 0..count.min(MAX_FIELDS) {
        let vlen = le32(&items, at)? as usize;
        let flags = le32(&items, at + 4)?;
        at += 8;
        let kend = at + items.get(at..)?.iter().position(|&c| c == 0)?;
        let key = text::latin1(&items[at..kend]);
        at = kend + 1;
        let v = items.get(at..at.checked_add(vlen)?)?;
        at += vlen;
        let binary = (flags >> 1) & 3 == 1;
        if binary {
            if key.eq_ignore_ascii_case("Cover Art (Front)") || key.eq_ignore_ascii_case("Cover Art (Back)") {
                // a file name, a NUL, then the picture
                if let Some(nul) = v.iter().position(|&c| c == 0) {
                    let data = v[nul + 1..].to_vec();
                    let mime = if data.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
                    let kind = if key.to_ascii_lowercase().contains("front") { PictureKind::Front } else { PictureKind::Back };
                    f.picture(Picture { kind, mime: mime.into(), data });
                }
            }
            continue;
        }
        let key = if key.eq_ignore_ascii_case("YEAR") { "DATE".to_string() } else { key };
        field(&mut f, &key, &text::utf8(v));
    }
    Some(f)
}
