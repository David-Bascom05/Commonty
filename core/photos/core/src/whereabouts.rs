//! Where a photo or a video was taken, made unreadable in a copy that is given
//! to strangers (links.md, Photos). In place: no byte moves and no picture is
//! made anew, so what is left is as the camera wrote it, its date too.
//!
//! What carries it: the GPS part of an EXIF block, wherever the file has one
//! (JPEG, HEIC, AVIF, PNG, WebP and raw files alike, also of a preview inside);
//! the same said again in XMP; and an ISO 6709 text or a `loci` box in a
//! video's index. Not covered: the track an action camera writes along with
//! the film, and what a person typed into a title.

/// A TIFF's directories hold at most so many entries a camera writes.
const MOST_ENTRIES: usize = 512;
const GPS: u16 = 0x8825;

struct Tiff {
    at: usize,
    le: bool,
}

impl Tiff {
    fn n(&self, b: &[u8], at: usize, len: usize) -> Option<usize> {
        let x = b.get(self.at.checked_add(at)?..)?.get(..len)?;
        let add = |a: usize, v: &u8| (a << 8) | usize::from(*v);
        Some(if self.le { x.iter().rev().fold(0, add) } else { x.iter().fold(0, add) })
    }

    /// Each entry's place, tag, and where its value is and how long.
    fn ifd(&self, b: &[u8], at: usize) -> Option<Vec<(usize, u16, usize, usize)>> {
        let n = self.n(b, at, 2)?;
        if n == 0 || n > MOST_ENTRIES {
            return None;
        }
        (0..n)
            .map(|k| {
                let e = at.checked_add(2 + k * 12)?;
                let (tag, kind, count) = (self.n(b, e, 2)?, self.n(b, e + 2, 2)?, self.n(b, e + 4, 4)?);
                let width = match kind { 1 | 2 | 6 | 7 => 1, 3 | 8 => 2, 4 | 9 | 11 | 13 => 4, 5 | 10 | 12 => 8, _ => 0 };
                let len = count.saturating_mul(width);
                Some((e, tag as u16, if len <= 4 { e + 8 } else { self.n(b, e + 8, 4)? }, len))
            })
            .collect()
    }
}

fn zero(b: &mut [u8], from: usize, len: usize) {
    if let Some(x) = from.checked_add(len).and_then(|to| b.get_mut(from..to)) {
        x.fill(0);
    }
}

/// The GPS part of the EXIF block that begins at `at`, if one does.
fn exif(b: &mut [u8], at: usize) {
    let t = Tiff { at, le: b[at] == b'I' };
    let Some(first) = t.n(b, 4, 4).and_then(|i| t.ifd(b, i)) else { return };
    let gps = |e: &[(usize, u16, usize, usize)]| e.iter().find(|e| e.1 == GPS).copied();
    // a CR3's is a block of its own, whose first tags are the GPS ones
    let own = first.first().is_some_and(|e| e.1 == 0) && first.iter().all(|e| e.1 <= 0x1f);
    let entries = if own { Some(first) } else { gps(&first).and_then(|e| t.ifd(b, t.n(b, e.2, 4)?)) };
    for (entry, _, value, len) in entries.into_iter().flatten() {
        zero(b, at.saturating_add(value), len);
        // the entry goes too: a tag of 0 and no value is read as no place
        zero(b, at + entry, 12);
    }
}

/// `45,30.5N`, wherever XMP says GPS something: its digits.
fn xmp(b: &mut [u8], at: usize) {
    let end = b.len().min(at + 200);
    let Some(from) = b[at..end].iter().position(|c| matches!(c, b'=' | b'>')) else { return };
    let mut n = at + from + 1;
    if matches!(b.get(n), Some(b'"' | b'\'')) {
        n += 1;
    }
    while n < end && !matches!(b[n], b'"' | b'\'' | b'<') {
        if b[n].is_ascii_digit() {
            b[n] = b'0';
        }
        n += 1;
    }
}

/// `+27.5916+086.5640+8850/`: how long it is, if one begins here.
fn iso6709(b: &[u8]) -> Option<usize> {
    let mut at = 0;
    for part in 0..3 {
        if !matches!(b.get(at), Some(b'+' | b'-')) {
            return (part == 2).then_some(at);
        }
        let digits = b[at + 1..].iter().take(16).take_while(|c| c.is_ascii_digit() || **c == b'.').count();
        // a place has decimals: a date, `-12-07`, has none
        let whole = !b[at + 1..at + 1 + digits].contains(&b'.');
        if digits < 2 || part < 2 && whole {
            return (part == 2).then_some(at);
        }
        at += 1 + digits;
    }
    Some(at)
}

/// A photo, whole.
pub fn blank(b: &mut [u8]) {
    let mut at = 0;
    while at + 8 <= b.len() {
        match &b[at..at + 4] {
            b"II*\0" | b"MM\0*" => exif(b, at),
            // `exif:GPSLatitude`, by whatever name the space has
            [b':', b'G', b'P', b'S'] => xmp(b, at),
            _ => {}
        }
        at += 1;
    }
    // what a phone wrote beside it: a moving picture is a video after the photo
    if let Some(at) = find(b, b"moov") {
        index(&mut b[at..]);
    }
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}

/// A video's index (`moov`), or more of the file.
pub fn index(b: &mut [u8]) {
    let mut at = 0;
    while at + 8 <= b.len() {
        if let Some(len) = iso6709(&b[at..]) {
            b[at..at + len].iter_mut().filter(|c| c.is_ascii_digit()).for_each(|c| *c = b'0');
            at += len;
            continue;
        }
        if &b[at..at + 4] == b"loci" && at >= 4 {
            let len = u32::from_be_bytes([b[at - 4], b[at - 3], b[at - 2], b[at - 1]]) as usize;
            if (8..4096).contains(&len) {
                // its version, flags and language stay
                zero(b, at + 10, len.saturating_sub(14).min(b.len().saturating_sub(at + 10)));
            }
        }
        at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exif::{read, tests::{sample_jpeg, sample_tiff}};

    #[test]
    fn a_photo_says_no_more_where_it_was_taken_and_all_else_as_before() {
        for file in [sample_jpeg(), sample_tiff()] {
            let was = read(&file);
            assert!(was.lat.is_some());
            let mut copy = file.clone();
            blank(&mut copy);
            let now = read(&copy);
            assert_eq!((now.lat, now.lon), (None, None));
            assert_eq!((now.taken, &now.camera, now.orientation, copy.len()), (was.taken, &was.camera, was.orientation, file.len()));
            // not one number of it is left anywhere
            let mut again = copy.clone();
            blank(&mut again);
            assert!(again == copy);
        }
    }

    #[test]
    fn nor_in_the_words_beside_it() {
        let mut b = br#"<x exif:GPSLatitude="45,30.512N" exif:GPSLongitude='9,11.2E' exif:Date="2026"/><exif:GPSAltitude>120/1</exif:GPSAltitude>"#.to_vec();
        blank(&mut b);
        assert_eq!(String::from_utf8(b).unwrap(), r#"<x exif:GPSLatitude="00,00.000N" exif:GPSLongitude='0,00.0E' exif:Date="2026"/><exif:GPSAltitude>000/0</exif:GPSAltitude>"#);
    }

    #[test]
    fn a_video_says_no_more_where_it_was_taken() {
        let mut b = b"....\xa9xyz\0\x12\x15\xc7+27.5916+086.5640/ and +46.5-009.25+350.000/ at 2026-12-07T10:00:00+0100".to_vec();
        index(&mut b);
        assert_eq!(b, b"....\xa9xyz\0\x12\x15\xc7+00.0000+000.0000/ and +00.0-000.00+000.000/ at 2026-12-07T10:00:00+0100");
        let mut b = [&31u32.to_be_bytes()[..], b"loci\0\0\0\0\x15\xc7home\0\x01", &[9; 11], b"free"].concat();
        index(&mut b);
        assert!(!b.contains(&9) && !b.windows(4).any(|w| w == b"home") && b.ends_with(b"free"));
    }

    #[test]
    fn what_is_cut_or_made_up_is_no_harm() {
        let file = sample_jpeg();
        for cut in 0..file.len() {
            blank(&mut file[..cut].to_vec());
        }
        for n in 0..file.len() {
            let mut b = file.clone();
            b[n] ^= 0xff;
            blank(&mut b);
        }
    }
}
