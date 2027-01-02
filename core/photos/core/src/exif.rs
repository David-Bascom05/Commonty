//! A photo's own details from its EXIF (photos.md, Search version one): when
//! and where it was taken, the camera, its size. A small reader of the TIFF
//! structure EXIF is, for JPEG files and TIFF-based camera raw; anything it
//! cannot read is simply absent, never an error.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    // seconds since 1970 UTC, and the offset where it was taken (if said)
    pub taken: Option<i64>,
    pub offset_minutes: Option<i16>,
    pub camera: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    // EXIF orientation, 1 to 8 (1: as stored)
    pub orientation: Option<u16>,
}

/// How a photo was taken, as its viewer's details say it: read from the
/// original when they are looked at, kept nowhere.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Shot {
    pub lens: Option<String>,
    // seconds
    pub exposure: Option<f64>,
    // the f-number
    pub aperture: Option<f64>,
    pub iso: Option<u32>,
    // millimetres, and what they would be on 35 mm film
    pub focal: Option<f64>,
    pub focal35: Option<u32>,
}

/// How a JPEG, HEIC or camera raw file says it was taken; what a raw does
/// not say, its preview may.
pub fn shot(file: &[u8]) -> Shot {
    let own = shot_own(file).unwrap_or_default();
    if own != Shot::default() || crate::raw::form(file).is_none() { return own; }
    crate::raw::preview(file).and_then(shot_own).unwrap_or_default()
}

fn shot_own(file: &[u8]) -> Option<Shot> {
    // a CR3's Exif IFD is a TIFF of its own, whose first IFD it is
    if crate::raw::form(file) == Some(crate::raw::Form::Cr3) {
        let t = T::of(cr3_part(file, b"CMT2")?)?;
        return Some(shot_tags(&t, t.u32(4)? as usize));
    }
    let t = T::of(tiff_of(file)?)?;
    let exif = t.ifd(t.u32(4)? as usize).into_iter().find(|e| e.0 == 0x8769).and_then(|(_, kind, _, place)| t.number(kind, place))?;
    Some(shot_tags(&t, exif as usize))
}

fn shot_tags(t: &T, at: usize) -> Shot {
    let mut s = Shot::default();
    for (tag, kind, count, place) in t.ifd(at) {
        // a camera that does not know writes nought
        let size = || (kind == 5).then(|| t.rational(place)).flatten().filter(|n| *n > 0.0);
        let whole = || t.number(kind, place).filter(|n| *n > 0);
        match tag {
            0x829a => s.exposure = size(),
            0x829d => s.aperture = size(),
            0x8827 => s.iso = whole(),
            0x920a => s.focal = size(),
            0xa405 => s.focal35 = whole(),
            0xa434 => s.lens = t.text(place, count),
            _ => {}
        }
    }
    s
}

/// The details of a JPEG, HEIC or camera raw file; a raw's preview fills
/// in what the raw itself does not say (`raw::details`).
pub fn read(file: &[u8]) -> Details {
    match crate::raw::form(file) {
        Some(_) => crate::raw::details(file, crate::raw::preview(file)),
        None => read_own(file),
    }
}

/// The details a file itself keeps, its raw's preview left out.
pub fn read_own(file: &[u8]) -> Details {
    if crate::raw::form(file) == Some(crate::raw::Form::Cr3) { return cr3(file).unwrap_or_default(); }
    match tiff_of(file) { Some(t) => tiff(t).unwrap_or_default(), None => Details::default() }
}

// the EXIF TIFF block: a JPEG's APP1 "Exif", a HEIC's Exif item, or the
// file itself if a TIFF (or a raw file built as one: ORF, RW2)
pub(crate) fn tiff_of(b: &[u8]) -> Option<&[u8]> {
    if matches!(crate::raw::form(b), Some(crate::raw::Form::Tiff { .. })) { return Some(b); }
    if b.get(4..8) == Some(b"ftyp") { return heic_exif(b); }
    if !b.starts_with(&[0xff, 0xd8]) { return None; }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xff { return None; }
        let marker = b[i + 1];
        if marker == 0xda || marker == 0xd9 { return None; }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        let seg = b.get(i + 4..i + 2 + len)?;
        if marker == 0xe1 && seg.starts_with(b"Exif\0\0") { return Some(&seg[6..]); }
        i += 2 + len;
    }
    None
}

// ISO base media boxes in `b`: (type, body)
pub(crate) fn bmff(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while out.len() < 4096 {
        let Some(h) = b.get(i..i + 8) else { break };
        let size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        let (head, len) = match size {
            1 => match b.get(i + 8..i + 16).and_then(|x| usize::try_from(u64::from_be_bytes(x.try_into().ok()?)).ok()) { Some(l) => (16, l), None => break },
            0 => (8, b.len() - i),
            n => (8, n),
        };
        let Some(body) = i.checked_add(len).and_then(|end| b.get(i + head..end)) else { break };
        out.push(([h[4], h[5], h[6], h[7]], body));
        i += len;
    }
    out
}
fn be(b: &[u8], at: usize, n: usize) -> Option<u64> {
    if n == 0 { return Some(0); }
    let x = b.get(at..at + n)?;
    Some(x.iter().fold(0u64, |a, v| (a << 8) | u64::from(*v)))
}

// A HEIC (or AVIF) file's Exif item: found through its meta box's item
// info (iinf) and locations (iloc), the TIFF block after its offset word
fn heic_exif(b: &[u8]) -> Option<&[u8]> {
    let meta = bmff(b).into_iter().find(|(k, _)| k == b"meta")?.1;
    let kids = bmff(meta.get(4..)?);
    let iinf = kids.iter().find(|(k, _)| k == b"iinf")?.1;
    let v = *iinf.first()?;
    let first = if v == 0 { 6 } else { 8 };
    let id = bmff(iinf.get(first..)?).into_iter().filter(|(k, _)| k == b"infe").find_map(|(_, e)| {
        let ver = *e.first()?;
        if ver < 2 { return None; }
        let (id, at) = if ver == 2 { (be(e, 4, 2)?, 6) } else { (be(e, 4, 4)?, 8) };
        (e.get(at + 2..at + 6)? == b"Exif").then_some(id)
    })?;
    let iloc = kids.iter().find(|(k, _)| k == b"iloc")?.1;
    let ver = *iloc.first()?;
    let (sizes, sizes2) = (*iloc.get(4)?, *iloc.get(5)?);
    let (off_n, len_n, base_n) = (usize::from(sizes >> 4), usize::from(sizes & 15), usize::from(sizes2 >> 4));
    let idx_n = if ver >= 1 { usize::from(sizes2 & 15) } else { 0 };
    let (count, mut at) = if ver < 2 { (be(iloc, 6, 2)?, 8) } else { (be(iloc, 6, 4)?, 10) };
    for _ in 0..count.min(65_536) {
        let id_n = if ver < 2 { 2 } else { 4 };
        let item = be(iloc, at, id_n)?;
        at += id_n;
        let method = if ver >= 1 { let m = be(iloc, at, 2)? & 15; at += 2; m } else { 0 };
        at += 2; // data reference index
        let base = be(iloc, at, base_n)?;
        at += base_n;
        let extents = be(iloc, at, 2)?;
        at += 2;
        let mut first: Option<(u64, u64)> = None;
        for _ in 0..extents.min(4096) {
            at += idx_n;
            let off = be(iloc, at, off_n)?;
            at += off_n;
            let len = be(iloc, at, len_n)?;
            at += len_n;
            first.get_or_insert((off, len));
        }
        if item != id { continue; }
        if method != 0 { return None; }
        let (off, len) = first?;
        let start = usize::try_from(base.checked_add(off)?).ok()?;
        let data = b.get(start..start.checked_add(usize::try_from(len).ok()?)?)?;
        let skip = usize::try_from(be(data, 0, 4)?).ok()?;
        return data.get(4 + skip..);
    }
    None
}

pub(crate) struct T<'a> { pub b: &'a [u8], pub le: bool }
impl<'a> T<'a> {
    pub fn of(b: &'a [u8]) -> Option<T<'a>> {
        Some(T { b, le: match b.get(..2)? { b"II" => true, b"MM" => false, _ => return None } })
    }
    fn u16(&self, i: usize) -> Option<u16> {
        let x: [u8; 2] = self.b.get(i..i + 2)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    }
    pub fn u32(&self, i: usize) -> Option<u32> {
        let x: [u8; 4] = self.b.get(i..i + 4)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    }
    // an IFD's entries: (tag, type, count, value offset or inline value's place)
    pub fn ifd(&self, at: usize) -> Vec<(u16, u16, u32, usize)> {
        let Some(n) = self.u16(at) else { return Vec::new() };
        (0..usize::from(n).min(512)).filter_map(|k| {
            let e = at + 2 + k * 12;
            let (tag, kind, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
            let width: usize = match kind { 1 | 2 | 7 => 1, 3 => 2, 4 | 9 => 4, 5 | 10 => 8, _ => return None };
            let place = if width.checked_mul(count as usize)? <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
            Some((tag, kind, count, place))
        }).collect()
    }
    pub fn text(&self, place: usize, count: u32) -> Option<String> {
        let raw = self.b.get(place..place + count as usize)?;
        let s = String::from_utf8_lossy(raw.split(|c| *c == 0).next()?).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
    pub fn number(&self, kind: u16, place: usize) -> Option<u32> {
        match kind { 3 => self.u16(place).map(u32::from), 4 => self.u32(place), _ => None }
    }
    fn rational(&self, place: usize) -> Option<f64> {
        let (n, d) = (self.u32(place)?, self.u32(place + 4)?);
        (d != 0).then(|| f64::from(n) / f64::from(d))
    }
}

fn tiff(b: &[u8]) -> Option<Details> {
    let t = T::of(b)?;
    let ifd0 = t.u32(4)? as usize;
    let mut d = Details::default();
    let (mut make, mut model, mut when, mut offset) = (None, None, None, None);
    let (mut exif, mut gps) = (None, None);
    for (tag, kind, count, place) in t.ifd(ifd0) {
        match tag {
            0x010f => make = t.text(place, count),
            0x0110 => model = t.text(place, count),
            0x0132 if when.is_none() => when = t.text(place, count),
            0x0112 => d.orientation = t.u16(place).filter(|o| (1..=8).contains(o)),
            0x8769 => exif = t.number(kind, place),
            0x8825 => gps = t.number(kind, place),
            _ => {}
        }
    }
    if let Some(at) = exif { exif_tags(&t, at as usize, &mut d, &mut when, &mut offset); }
    if let Some(at) = gps {
        let (mut lat, mut lon, mut lat_ref, mut lon_ref) = (None, None, None, None);
        for (tag, kind, count, place) in t.ifd(at as usize) {
            let dms = || (kind == 5 && count == 3).then(|| Some(t.rational(place)? + t.rational(place + 8)? / 60.0 + t.rational(place + 16)? / 3600.0)).flatten();
            match tag {
                1 => lat_ref = t.text(place, count),
                2 => lat = dms(),
                3 => lon_ref = t.text(place, count),
                4 => lon = dms(),
                _ => {}
            }
        }
        if let (Some(a), Some(o)) = (lat, lon) {
            let a = if lat_ref.as_deref() == Some("S") { -a } else { a };
            let o = if lon_ref.as_deref() == Some("W") { -o } else { o };
            if (-90.0..=90.0).contains(&a) && (-180.0..=180.0).contains(&o) && (a != 0.0 || o != 0.0) { d.lat = Some(a); d.lon = Some(o); }
        }
    }
    d.camera = match (make, model) {
        // "NIKON CORPORATION" + "NIKON Z 50" is a "NIKON Z 50"
        (Some(m), Some(n)) if n.to_lowercase().starts_with(&m.split_whitespace().next().unwrap_or(&m).to_lowercase()) => Some(n),
        (Some(m), Some(n)) => Some(format!("{m} {n}")),
        (m, n) => m.or(n),
    };
    dated(&mut d, when, offset);
    Some(d)
}

// the Exif IFD's date, offset and size
fn exif_tags(t: &T, at: usize, d: &mut Details, when: &mut Option<String>, offset: &mut Option<String>) {
    for (tag, kind, count, place) in t.ifd(at) {
        match tag {
            0x9003 => *when = t.text(place, count),
            0x9011 => *offset = t.text(place, count),
            0xa002 => d.width = t.number(kind, place),
            0xa003 => d.height = t.number(kind, place),
            _ => {}
        }
    }
}

fn dated(d: &mut Details, when: Option<String>, offset: Option<String>) {
    d.offset_minutes = offset.as_deref().and_then(parse_offset);
    if let Some(local) = when.as_deref().and_then(parse_local) {
        d.taken = Some(local - i64::from(d.offset_minutes.unwrap_or(0)) * 60);
    }
}

// A CR3's details, from Canon's uuid box in its moov: CMT1 is a TIFF of its
// IFD0 (camera, orientation), CMT2 one whose first IFD is its Exif IFD
fn cr3_part<'a>(b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    use crate::raw::{boxes, CANON_META};
    let total = b.len() as u64;
    let (_, moov, len) = boxes(b, 0, total).into_iter().find(|(k, _, _)| k == b"moov")?;
    let (_, meta, mlen) = boxes(b, moov, moov as u64 + len).into_iter()
        .find(|(k, at, _)| k == b"uuid" && b.get(*at..at.saturating_add(16)) == Some(&CANON_META[..]))?;
    boxes(b, meta.saturating_add(16), meta as u64 + mlen).into_iter()
        .find(|(k, _, _)| k == name).and_then(|(_, at, l)| b.get(at..at.checked_add(usize::try_from(l).ok()?)?))
}
fn cr3(b: &[u8]) -> Option<Details> {
    let mut d = cr3_part(b, b"CMT1").and_then(tiff).unwrap_or_default();
    if let Some(c) = cr3_part(b, b"CMT2") {
        let Some(t) = T::of(c) else { return Some(d) };
        let (mut when, mut offset) = (None, None);
        exif_tags(&t, t.u32(4)? as usize, &mut d, &mut when, &mut offset);
        if when.is_some() { dated(&mut d, when, offset); }
    }
    Some(d)
}

/// The largest JPEG preview a raw file carries (`raw::preview`): what its
/// thumbnail is made from, as cameras show it.
pub fn raw_preview(file: &[u8]) -> Option<&[u8]> { crate::raw::preview(file) }

/// A JPEG made from a photo, saying when that was taken and nothing else of
/// it: what others get. Programs that sort by it put the two side by side.
/// `offset`, the minutes from UTC, 0 where the photo said none.
pub fn with_taken(jpeg: &[u8], taken: i64, offset: i16) -> Vec<u8> {
    with_details(jpeg, &Known { taken, offset_minutes: offset, ..Known::default() })
}

/// What is known of a photo, for a file its owner saves for themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Known<'a> {
    pub taken: i64,
    pub offset_minutes: i16,
    // latitude and longitude, in degrees
    pub place: Option<(f64, f64)>,
    pub camera: Option<&'a str>,
    pub caption: Option<&'a str>,
}

// one tag of an IFD: its number, kind, count and bytes
type Tag = (u16, u16, u32, Vec<u8>);

fn words(tag: u16, text: &str) -> Tag {
    // (no longer than one part of a JPEG takes beside the others)
    let mut end = text.len().min(30_000);
    while !text.is_char_boundary(end) { end -= 1; }
    let b = [&text.as_bytes()[..end], b"\0"].concat();
    (tag, 2, b.len() as u32, b)
}

// an IFD that stands at `at`, what does not fit its entries after them
fn ifd(at: u32, tags: &[Tag]) -> Vec<u8> {
    let (mut out, mut after) = ((tags.len() as u16).to_be_bytes().to_vec(), Vec::new());
    let from = at + 2 + 12 * tags.len() as u32 + 4;
    for (tag, kind, count, bytes) in tags {
        out.extend(tag.to_be_bytes());
        out.extend(kind.to_be_bytes());
        out.extend(count.to_be_bytes());
        if bytes.len() <= 4 {
            out.extend(bytes.iter().copied().chain([0; 4]).take(4));
        } else {
            out.extend((from + after.len() as u32).to_be_bytes());
            after.extend(bytes);
            if after.len() % 2 == 1 { after.push(0); }
        }
    }
    out.extend([0; 4]);
    out.extend(after);
    out
}

/// A JPEG made from a photo, with what is known of that one.
pub fn with_details(jpeg: &[u8], k: &Known) -> Vec<u8> {
    if !jpeg.starts_with(&[0xff, 0xd8]) { return jpeg.to_vec(); }
    let local = k.taken.saturating_add(i64::from(k.offset_minutes) * 60);
    let (y, m, d) = crate::index::civil(local.div_euclid(86_400));
    let mut when = Vec::new();
    // (no year a file can say: its date is left out)
    if (1..=9999).contains(&y) {
        let (s, o) = (local.rem_euclid(86_400), k.offset_minutes);
        when.push(words(0x9003, &format!("{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)));
        if o != 0 { when.push(words(0x9011, &format!("{}{:02}:{:02}", if o < 0 { '-' } else { '+' }, o.unsigned_abs() / 60, o.unsigned_abs() % 60))); }
    }
    let gps: Vec<Tag> = k.place.filter(|(lat, lon)| lat.abs() <= 90.0 && lon.abs() <= 180.0).map(|(lat, lon)| {
        // degrees, minutes, and seconds to a ten-thousandth: 3 mm
        let dms = |v: f64| {
            let n = (v.abs() * 36_000_000.0).round() as u64;
            [(n / 36_000_000, 1u32), (n / 600_000 % 60, 1), (n % 600_000, 10_000)].iter().flat_map(|(a, b)| [(*a as u32).to_be_bytes(), b.to_be_bytes()].concat()).collect::<Vec<u8>>()
        };
        vec![words(1, if lat < 0.0 { "S" } else { "N" }), (2, 5, 3, dms(lat)), words(3, if lon < 0.0 { "W" } else { "E" }), (4, 5, 3, dms(lon))]
    }).unwrap_or_default();
    let mut top: Vec<Tag> = Vec::new();
    let said = |t: Option<&str>| t.map(|t| t.replace('\0', " ")).filter(|t| !t.trim().is_empty());
    if let Some(c) = said(k.caption) { top.push(words(0x010e, &c)); }
    if let Some(c) = said(k.camera) { top.push(words(0x0110, &c)); }
    // the two IFDs this one points at stand after it, at places known once it is laid out
    let point = |tag: u16, at: u32| (tag, 4, 1, at.to_be_bytes().to_vec());
    let after = top.len();
    if !when.is_empty() { top.push(point(0x8769, 0)); }
    if !gps.is_empty() { top.push(point(0x8825, 0)); }
    if top.is_empty() { return jpeg.to_vec(); }
    let mut at = 8 + ifd(8, &top).len() as u32;
    let mut rest = Vec::new();
    for (i, part) in [when, gps].iter().filter(|p| !p.is_empty()).enumerate() {
        top[after + i].3 = at.to_be_bytes().to_vec();
        let part = ifd(at, part);
        at += part.len() as u32;
        rest.extend(part);
    }
    let t = [&b"Exif\0\0MM\0\x2a\0\0\0\x08"[..], &ifd(8, &top), &rest].concat();
    [&jpeg[..2], &[0xff, 0xe1], &(t.len() as u16 + 2).to_be_bytes(), &t, &jpeg[2..]].concat()
}

/// "+05:30" to minutes.
pub fn parse_offset(s: &str) -> Option<i16> {
    let (sign, rest) = match s.as_bytes().first()? { b'+' => (1, &s[1..]), b'-' => (-1, &s[1..]), _ => return None };
    let (h, m) = rest.split_once(':')?;
    let (h, m): (i16, i16) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 14 && m < 60).then_some(sign * (h * 60 + m))
}

/// "2026:12:07 14:03:59" (local time) to seconds as if UTC.
pub fn parse_local(s: &str) -> Option<i64> {
    let s = s.get(..19)?;
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1800..=2200).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 { return None; }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // a little-endian EXIF block: Make, Model, the Exif IFD (date, offset,
    // size) and the GPS IFD (Boston)
    pub fn sample_tiff() -> Vec<u8> {
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            b.extend_from_slice(&tag.to_le_bytes()); b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes()); b.extend_from_slice(&value.to_le_bytes());
        };
        // IFD0 at 8: 4 entries
        let data = 8 + 2 + 4 * 12 + 4; // 62
        b.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut b, 0x010f, 2, 6, data as u32);          // "Apple\0"
        entry(&mut b, 0x0110, 2, 10, data as u32 + 6);      // "iPhone 15\0"
        entry(&mut b, 0x8769, 4, 1, 200);
        entry(&mut b, 0x8825, 4, 1, 400);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(b"Apple\0iPhone 15\0");
        b.resize(200, 0);
        // Exif IFD at 200
        b.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut b, 0x9003, 2, 20, 300);
        entry(&mut b, 0x9011, 2, 7, 320);
        entry(&mut b, 0xa002, 4, 1, 4032);
        entry(&mut b, 0xa003, 3, 1, 3024);
        b.resize(300, 0);
        b.extend_from_slice(b"2026:12:07 14:03:59\0");
        b.extend_from_slice(b"-05:00\0");
        b.resize(400, 0);
        // GPS IFD at 400
        b.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut b, 1, 2, 2, u32::from_le_bytes(*b"N\0\0\0"));
        entry(&mut b, 2, 5, 3, 500);
        entry(&mut b, 3, 2, 2, u32::from_le_bytes(*b"W\0\0\0"));
        entry(&mut b, 4, 5, 3, 524);
        b.resize(500, 0);
        for (n, d) in [(42, 1), (21, 1), (36, 1), (71, 1), (3, 1), (36, 1)] {
            b.extend_from_slice(&(n as u32).to_le_bytes()); b.extend_from_slice(&(d as u32).to_le_bytes());
        }
        b
    }

    pub fn sample_jpeg() -> Vec<u8> {
        let tiff = sample_tiff();
        let mut j = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0];
        let len = (tiff.len() + 8) as u16;
        j.extend_from_slice(&[0xff, 0xe1]);
        j.extend_from_slice(&len.to_be_bytes());
        j.extend_from_slice(b"Exif\0\0");
        j.extend_from_slice(&tiff);
        j.extend_from_slice(&[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]);
        j
    }

    #[test]
    fn a_picture_made_from_a_photo_says_when_that_was_taken_and_no_more() {
        let plain = [&[0xff, 0xd8][..], &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]].concat();
        for (taken, offset) in [(1_796_094_000, -300), (1_700_000_000, 345), (0, 0), (-86_399, 60), (951_782_399, 0)] {
            let made = with_taken(&plain, taken, offset);
            let d = read(&made);
            assert_eq!((d.taken, d.offset_minutes), (Some(taken), (offset != 0).then_some(offset)));
            assert!(d.camera.is_none() && d.lat.is_none() && d.lon.is_none());
            assert!(made.ends_with(&plain[2..]), "the picture itself is not touched");
        }
        assert_eq!(with_taken(&plain, i64::MAX, 0), plain, "no year a file can say");
        assert_eq!(with_taken(b"GIF89a", 0, 0), b"GIF89a");
    }

    #[test]
    fn a_file_saved_for_oneself_says_all_that_is_known() {
        let plain = [&[0xff, 0xd8][..], &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]].concat();
        for (lat, lon) in [(42.360_08, -71.058_9), (-33.856_784, 151.215_297), (0.5, 0.0), (-90.0, 180.0), (89.999_999_9, -179.999_999_9)] {
            let k = Known { taken: 1_796_094_000, offset_minutes: -300, place: Some((lat, lon)), camera: Some("Nikon Z 50"), caption: Some("Am See, \u{2600} früh") };
            let made = with_details(&plain, &k);
            let d = read(&made);
            assert_eq!((d.taken, d.offset_minutes, d.camera.as_deref()), (Some(k.taken), Some(-300), k.camera));
            assert!((d.lat.unwrap() - lat).abs() < 1e-7 && (d.lon.unwrap() - lon).abs() < 1e-7, "{d:?}");
            assert!(made.windows(k.caption.unwrap().len()).any(|w| w == k.caption.unwrap().as_bytes()) && made.ends_with(&plain[2..]));
        }
        // each by itself, and words as long as they come
        let long = "ä".repeat(40_000);
        let d = read(&with_details(&plain, &Known { camera: Some(&long), caption: Some(&long), place: Some((1.0, 2.0)), ..Known::default() }));
        assert!(d.camera.is_some() && d.lat.is_some() && d.taken == Some(0), "{:?}", d.taken);
        assert_eq!(with_details(&plain, &Known { taken: i64::MAX, place: Some((95.0, f64::NAN)), caption: Some(" \0"), ..Known::default() }), plain);
    }

    #[test]
    fn reads_when_where_and_what_from_a_jpeg() {
        let d = read(&sample_jpeg());
        assert_eq!(d.camera.as_deref(), Some("Apple iPhone 15"));
        assert_eq!(d.offset_minutes, Some(-300));
        // 14:03:59 in Boston is 19:03:59 UTC
        assert_eq!(d.taken, Some(parse_local("2026:12:07 19:03:59").unwrap()));
        assert_eq!((d.width, d.height), (Some(4032), Some(3024)));
        let (lat, lon) = (d.lat.unwrap(), d.lon.unwrap());
        assert!((lat - 42.36).abs() < 0.001 && (lon + 71.06).abs() < 0.001, "{lat} {lon}");
        assert_eq!(read(&sample_tiff()), d);
    }

    // the sample with an Exif IFD of how it was taken: 1/120 s, f/1.8, ISO 64,
    // 6.8 mm (26 on film), and its lens
    fn shot_tiff() -> Vec<u8> {
        let mut b = sample_tiff();
        let at = b.len() as u32;
        let data = at + 2 + 6 * 12 + 4;
        b[8 + 2 + 2 * 12 + 8..][..4].copy_from_slice(&at.to_le_bytes());
        b.extend_from_slice(&6u16.to_le_bytes());
        for (tag, kind, count, value) in [(0x829au16, 5u16, 1u32, data), (0x829d, 5, 1, data + 8), (0x8827, 3, 1, 64), (0x920a, 5, 1, data + 16), (0xa405, 3, 1, 26), (0xa434, 2, 9, data + 24)] {
            b.extend_from_slice(&tag.to_le_bytes()); b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes()); b.extend_from_slice(&value.to_le_bytes());
        }
        b.extend_from_slice(&0u32.to_le_bytes());
        for n in [1u32, 120, 18, 10, 68, 10] { b.extend_from_slice(&n.to_le_bytes()); }
        b.extend_from_slice(b"Main 26\0\0");
        b
    }

    #[test]
    fn reads_how_it_was_taken() {
        let s = shot(&shot_tiff());
        assert_eq!((s.lens.as_deref(), s.iso, s.focal35), (Some("Main 26"), Some(64), Some(26)));
        assert_eq!((s.exposure, s.aperture, s.focal), (Some(1.0 / 120.0), Some(1.8), Some(6.8)));
        // one that does not say, cut short anywhere, or no photo: nothing, never a panic
        assert_eq!(shot(&sample_jpeg()), Shot::default());
        assert_eq!(shot(b"not a photo"), Shot::default());
        let whole = shot_tiff();
        for n in 0..whole.len() { let _ = shot(&whole[..n]); }
        // noughts are a camera that does not know
        let mut none = shot_tiff();
        let data = none.len() - 9 - 24;
        none[data..data + 24].fill(0);
        let s = shot(&none);
        assert_eq!((s.exposure, s.aperture, s.focal), (None, None, None));
    }

    #[test]
    fn reads_when_and_where_from_a_heic() {
        let bx = |k: &[u8; 4], body: &[u8]| [&((8 + body.len()) as u32).to_be_bytes()[..], k, body].concat();
        let tiff = sample_tiff();
        let exif = [&0u32.to_be_bytes()[..], &tiff].concat();
        let make = |offset: u32| {
            let infe = bx(b"infe", &[&[2, 0, 0, 0][..], &1u16.to_be_bytes(), &0u16.to_be_bytes(), b"Exif", b"\0"].concat());
            let iinf = bx(b"iinf", &[&[0, 0, 0, 0][..], &1u16.to_be_bytes(), &infe].concat());
            let iloc = bx(b"iloc", &[&[0, 0, 0, 0][..], &[0x44, 0x00], &1u16.to_be_bytes(), &1u16.to_be_bytes(), &0u16.to_be_bytes(),
                &1u16.to_be_bytes(), &offset.to_be_bytes(), &(exif.len() as u32).to_be_bytes()].concat());
            let meta = bx(b"meta", &[&[0, 0, 0, 0][..], &bx(b"hdlr", &[0; 24]), &iinf, &iloc].concat());
            [bx(b"ftyp", b"heic\0\0\0\0mif1heic"), meta].concat()
        };
        let head = make(0);
        // the Exif item's bytes in the mdat after the meta box
        let file = [make(head.len() as u32 + 8), bx(b"mdat", &exif)].concat();
        let d = read(&file);
        assert_eq!(d, read(&tiff));
        assert!(d.taken.is_some() && d.lat.is_some());
        // cut short, or the item pointing past the end: nothing, never a panic
        for n in [10, 40, file.len() - 5] { let _ = read(&file[..n]); }
        assert_eq!(read(&make(9_999_999)), Details::default());
    }

    #[test]
    fn a_raw_files_largest_preview() {
        // IFD0 with a small preview and a SubIFD with a larger one
        let (small, large) = (crate::raw::tests::jpeg(70), crate::raw::tests::jpeg(200));
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| crate::raw::tests::entry(b, true, tag, kind, count, value);
        b.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut b, 0x0201, 4, 1, 100);
        entry(&mut b, 0x0202, 4, 1, small.len() as u32);
        entry(&mut b, 0x014a, 4, 1, 60);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(60, 0);
        b.extend_from_slice(&2u16.to_le_bytes());
        entry(&mut b, 0x0201, 4, 1, 200);
        entry(&mut b, 0x0202, 4, 1, large.len() as u32);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(100, 0);
        b.extend_from_slice(&small);
        b.resize(200, 0);
        b.extend_from_slice(&large);
        assert_eq!(raw_preview(&b), Some(&large[..]));
        assert_eq!(raw_preview(&b[..250]), Some(&small[..]), "the larger one cut short");
        assert_eq!(raw_preview(b"not raw"), None);
    }

    #[test]
    fn nothing_readable_is_no_details_never_a_panic() {
        assert_eq!(read(b"\xff\xd8\xff\xe1\xff\xff"), Details::default());
        assert_eq!(read(b"II*\0\xff\xff\xff\xff"), Details::default());
        let mut j = sample_jpeg();
        for cut in [10, 40, 100, 300] { let _ = read(&j[..cut.min(j.len())]); }
        j.truncate(j.len() / 2);
        let _ = read(&j);
        assert_eq!(parse_local("0000:00:00 00:00:00"), None);
        assert_eq!(parse_offset("+15:00"), None);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(crate::index::civil(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }
}
