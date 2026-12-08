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

/// The details of a JPEG, or of a TIFF-based raw file.
pub fn read(file: &[u8]) -> Details {
    match tiff_of(file) { Some(t) => tiff(t).unwrap_or_default(), None => Details::default() }
}

// the EXIF TIFF block: a JPEG's APP1 "Exif", or the file itself if a TIFF
fn tiff_of(b: &[u8]) -> Option<&[u8]> {
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") { return Some(b); }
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

struct T<'a> { b: &'a [u8], le: bool }
impl T<'_> {
    fn u16(&self, i: usize) -> Option<u16> {
        let x: [u8; 2] = self.b.get(i..i + 2)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    }
    fn u32(&self, i: usize) -> Option<u32> {
        let x: [u8; 4] = self.b.get(i..i + 4)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    }
    // an IFD's entries: (tag, type, count, value offset or inline value's place)
    fn ifd(&self, at: usize) -> Vec<(u16, u16, u32, usize)> {
        let Some(n) = self.u16(at) else { return Vec::new() };
        (0..usize::from(n).min(512)).filter_map(|k| {
            let e = at + 2 + k * 12;
            let (tag, kind, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
            let width: usize = match kind { 1 | 2 | 7 => 1, 3 => 2, 4 | 9 => 4, 5 | 10 => 8, _ => return None };
            let place = if width.checked_mul(count as usize)? <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
            Some((tag, kind, count, place))
        }).collect()
    }
    fn text(&self, place: usize, count: u32) -> Option<String> {
        let raw = self.b.get(place..place + count as usize)?;
        let s = String::from_utf8_lossy(raw.split(|c| *c == 0).next()?).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
    fn number(&self, kind: u16, place: usize) -> Option<u32> {
        match kind { 3 => self.u16(place).map(u32::from), 4 => self.u32(place), _ => None }
    }
    fn rational(&self, place: usize) -> Option<f64> {
        let (n, d) = (self.u32(place)?, self.u32(place + 4)?);
        (d != 0).then(|| f64::from(n) / f64::from(d))
    }
}

fn tiff(b: &[u8]) -> Option<Details> {
    let le = match b.get(..2)? { b"II" => true, b"MM" => false, _ => return None };
    let t = T { b, le };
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
    if let Some(at) = exif {
        for (tag, kind, count, place) in t.ifd(at as usize) {
            match tag {
                0x9003 => when = t.text(place, count),
                0x9011 => offset = t.text(place, count),
                0xa002 => d.width = t.number(kind, place),
                0xa003 => d.height = t.number(kind, place),
                _ => {}
            }
        }
    }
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
    d.offset_minutes = offset.as_deref().and_then(parse_offset);
    if let Some(local) = when.as_deref().and_then(parse_local) {
        d.taken = Some(local - i64::from(d.offset_minutes.unwrap_or(0)) * 60);
    }
    Some(d)
}

/// The largest JPEG preview a TIFF-based raw file carries (IFD0, its next
/// IFDs and SubIFDs): what its thumbnail is made from, as cameras show it.
pub fn raw_preview(file: &[u8]) -> Option<&[u8]> {
    let le = match file.get(..4)? { b"II*\0" => true, b"MM\0*" => false, _ => return None };
    let t = T { b: file, le };
    let mut todo = vec![t.u32(4)? as usize];
    let mut seen = std::collections::BTreeSet::new();
    let mut best: Option<&[u8]> = None;
    while let Some(at) = todo.pop() {
        if at == 0 || !seen.insert(at) || seen.len() > 64 { continue; }
        let entries = t.ifd(at);
        let (mut off, mut len) = (None, None);
        for (tag, kind, count, place) in &entries {
            match tag {
                0x0201 => off = t.number(*kind, *place),
                0x0202 => len = t.number(*kind, *place),
                0x014a => for k in 0..(*count).min(16) as usize {
                    if let Some(sub) = t.u32(place + 4 * k) { todo.push(sub as usize); }
                },
                _ => {}
            }
        }
        if let (Some(o), Some(l)) = (off, len) {
            if let Some(j) = file.get(o as usize..(o as usize).saturating_add(l as usize)) {
                if j.starts_with(&[0xff, 0xd8]) && best.is_none_or(|b| j.len() > b.len()) { best = Some(j); }
            }
        }
        if let Some(next) = t.u16(at).and_then(|n| t.u32(at + 2 + usize::from(n) * 12)) { todo.push(next as usize); }
    }
    best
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

    #[test]
    fn a_raw_files_largest_preview() {
        // IFD0 with a small preview and a SubIFD with a larger one
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            b.extend_from_slice(&tag.to_le_bytes()); b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes()); b.extend_from_slice(&value.to_le_bytes());
        };
        b.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut b, 0x0201, 4, 1, 100);
        entry(&mut b, 0x0202, 4, 1, 4);
        entry(&mut b, 0x014a, 4, 1, 60);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(60, 0);
        b.extend_from_slice(&2u16.to_le_bytes());
        entry(&mut b, 0x0201, 4, 1, 120);
        entry(&mut b, 0x0202, 4, 1, 8);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(100, 0);
        b.extend_from_slice(&[0xff, 0xd8, 0xff, 0xd9]);
        b.resize(120, 0);
        b.extend_from_slice(&[0xff, 0xd8, 0xff, 0xe0, 1, 2, 0xff, 0xd9]);
        assert_eq!(raw_preview(&b), Some(&b[120..128]));
        assert_eq!(raw_preview(&b[..110]), Some(&b[100..104]));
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
