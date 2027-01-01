//! Camera raw files' own pictures (photos.md, Browsing): the largest JPEG a
//! raw file carries, which is what its grid tile and screen picture are
//! made from, as the camera shows it. Found from the file's first bytes
//! alone (`HEAD`), so a raw already in storage is read in two small parts,
//! never whole. TIFF-based raw (NEF, CR2, ARW, DNG, PEF, ORF, RW2, and
//! the IFDs and SubIFDs, Exif and maker notes they keep previews in), Canon
//! CR3 (its PRVW box) and Fujifilm RAF (its header's JPEG). Every place a
//! file names is checked against the file's length; every walk is bounded.

use crate::exif;

/// What of a raw file is read to find its previews: every camera here keeps
/// its IFDs and preview headers well inside it.
pub const HEAD: usize = 1 << 20;
// IFDs read in one file (all chains, SubIFDs and maker notes together),
// entries in one, and how deep SubIFDs go
const MOST_IFDS: usize = 64;
const MOST_ENTRIES: usize = 512;
const MOST_DEPTH: u8 = 4;
const MOST_BOXES: usize = 256;
// smaller than this is no picture; larger is not read
const LEAST: u64 = 64;
pub const MOST: u64 = 64 << 20;

/// A preview's place in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span { pub at: u64, pub len: u64 }

/// The kinds of raw file read here, from their first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form { Tiff { le: bool }, Cr3, Raf }

pub fn form(b: &[u8]) -> Option<Form> {
    match b.get(..4)? {
        // TIFF, Olympus' ORF ("RO", "RS") and Panasonic's RW2 ("U")
        b"II*\0" | b"IIRO" | b"IIRS" | b"IIU\0" => Some(Form::Tiff { le: true }),
        b"MM\0*" | b"MMOR" => Some(Form::Tiff { le: false }),
        _ if b.get(4..12) == Some(b"ftypcrx ") => Some(Form::Cr3),
        _ if b.starts_with(b"FUJIFILMCCD-RAW") => Some(Form::Raf),
        _ => None,
    }
}

/// Whether a file that begins as a TIFF is a picture and no camera's raw
/// file, which are TIFFs too: by its first directory, where a raw file names
/// its sensor's packing or a small preview, and a TIFF the picture itself.
/// Of one whose directory is past the bytes given (programs write it last,
/// cameras first), those bytes are enough where there are `ENOUGH`.
pub fn plain_tiff(b: &[u8]) -> bool {
    const ENOUGH: usize = 4096;
    let t = match b.get(..4) {
        // the newer kind, for files past 4 GB, which no camera writes
        Some(b"II+\0" | b"MM\0+") => return true,
        Some(b"II*\0") if b.get(8..10) != Some(b"CR") => R { b, le: true, base: 0 },
        Some(b"MM\0*") => R { b, le: false, base: 0 },
        _ => return false,
    };
    let Some(first) = t.u32(4) else { return false };
    if first as usize >= b.len() { return b.len() >= ENOUGH; }
    let (entries, _) = t.ifd(first as usize);
    let get = |tag: u16| entries.iter().find(|e| e.0 == tag).map(|e| e.3);
    // its colours (inks and CIELab too, not a sensor's), its packing by the
    // TIFF's own names, whole and not a preview, and no DNG
    matches!(get(0x0106), Some(0..=3 | 5 | 6 | 8)) && matches!(get(0x0103), None | Some(1..=5 | 7 | 8 | 32773 | 32946 | 50000 | 50001))
        && get(0x00fe).is_none_or(|k| k & 1 == 0) && get(0xc612).is_none() && get(0x0100).is_some()
}

/// Where a raw file's JPEG previews are, largest first, from its first
/// bytes (`HEAD` of them, or all) and its whole length. Each is inside the
/// file; whether it is a JPEG this device draws is known once read
/// (`drawable`).
pub fn previews(head: &[u8], total: u64) -> Vec<Span> {
    let mut out = Vec::new();
    match form(head) {
        Some(Form::Tiff { le }) => tiff(head, le, &mut out),
        Some(Form::Cr3) => cr3(head, total, &mut out),
        Some(Form::Raf) => {
            let t = R { b: head, le: false, base: 0 };
            if let (Some(at), Some(len)) = (t.u32(84), t.u32(88)) { out.push(Span { at: at.into(), len: len.into() }); }
        }
        None => {}
    }
    out.retain(|s| s.len >= LEAST && s.len <= MOST && s.at.checked_add(s.len).is_some_and(|end| end <= total));
    out.sort_by(|a, b| b.len.cmp(&a.len).then(a.at.cmp(&b.at)));
    out.dedup_by_key(|s| s.at);
    out
}

/// The largest preview of a raw file held whole that a JPEG decoder draws.
pub fn preview(file: &[u8]) -> Option<&[u8]> {
    previews(file, file.len() as u64).into_iter().find_map(|s| {
        let j = file.get(usize::try_from(s.at).ok()?..usize::try_from(s.at + s.len).ok()?)?;
        drawable(j).then_some(j)
    })
}

/// Whether this kind of file is a camera raw one.
pub fn is_raw(kind: crate::kept::Kind) -> bool {
    use crate::kept::Kind;
    matches!(kind, Kind::RawTiff | Kind::Cr3 | Kind::Raf)
}

/// A raw file shaped as a Nikon NEF keeps its picture, for tests and the UI
/// walk: a 160x120 thumbnail's place in IFD0, then `jpeg` in its first
/// SubIFD and made-up sensor data in its second, the orientation in IFD0
/// and the date the camera took it in its Exif IFD ("2024:09:29 21:41:45").
pub fn sample(jpeg: &[u8], orientation: u16, taken: &str) -> Vec<u8> {
    let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        b.extend_from_slice(&tag.to_le_bytes()); b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes()); b.extend_from_slice(&value.to_le_bytes());
    };
    let (make, model, subs, exif, date, sub0, sub1, pic) : (u32, u32, u32, u32, u32, u32, u32, u32) = (200, 220, 240, 260, 300, 340, 400, 512);
    let sensor = pic + jpeg.len() as u32;
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend_from_slice(&8u16.to_le_bytes());
    entry(&mut b, 0x00fe, 4, 1, 1);
    entry(&mut b, 0x0103, 3, 1, 1);
    entry(&mut b, 0x010f, 2, 18, make);
    entry(&mut b, 0x0110, 2, 11, model);
    entry(&mut b, 0x0111, 4, 1, sensor);
    entry(&mut b, 0x0112, 3, 1, u32::from(orientation));
    entry(&mut b, 0x014a, 4, 2, subs);
    entry(&mut b, 0x8769, 4, 1, exif);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.resize(make as usize, 0);
    b.extend_from_slice(b"NIKON CORPORATION\0");
    b.resize(model as usize, 0);
    b.extend_from_slice(b"NIKON Z 50\0");
    b.resize(subs as usize, 0);
    b.extend_from_slice(&sub0.to_le_bytes());
    b.extend_from_slice(&sub1.to_le_bytes());
    b.resize(exif as usize, 0);
    b.extend_from_slice(&1u16.to_le_bytes());
    entry(&mut b, 0x9003, 2, 20, date);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.resize(date as usize, 0);
    b.extend_from_slice(taken.as_bytes().get(..19).unwrap_or(b"2024:09:29 21:41:45"));
    b.push(0);
    b.resize(sub0 as usize, 0);
    b.extend_from_slice(&3u16.to_le_bytes());
    entry(&mut b, 0x0103, 3, 1, 6);
    entry(&mut b, 0x0201, 4, 1, pic);
    entry(&mut b, 0x0202, 4, 1, jpeg.len() as u32);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.resize(sub1 as usize, 0);
    b.extend_from_slice(&3u16.to_le_bytes());
    entry(&mut b, 0x0103, 3, 1, 34713);
    entry(&mut b, 0x0111, 4, 1, sensor);
    entry(&mut b, 0x0117, 4, 1, 4096);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.resize(pic as usize, 0);
    b.extend_from_slice(jpeg);
    // sensor data: noise, never a picture
    let mut x = 0x2545_f491u32;
    b.extend((0..4096).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }));
    b
}

/// Whether these bytes are a JPEG of the kind a decoder draws: baseline,
/// extended or progressive, not the lossless kind some raw files keep
/// their sensor data in.
pub fn drawable(j: &[u8]) -> bool {
    if !j.starts_with(&[0xff, 0xd8]) { return false; }
    let mut i = 2usize;
    for _ in 0..1024 {
        let Some(&[ff, m]) = j.get(i..i + 2) else { return false };
        if ff != 0xff { return false; }
        match m {
            0xff => { i += 1; continue; }
            0xc0..=0xc2 => return true,
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf | 0xd9 | 0xda => return false,
            0x01 | 0xd0..=0xd7 => { i += 2; continue; }
            _ => {}
        }
        let Some(len) = j.get(i + 2..i + 4).map(|l| usize::from(u16::from_be_bytes([l[0], l[1]]))) else { return false };
        if len < 2 { return false; }
        i += 2 + len;
    }
    false
}

/// A raw file's details: its own (exif::read), with what its preview's
/// EXIF says filling what the raw does not (RW2 keeps its date there).
pub fn details(head: &[u8], preview: Option<&[u8]>) -> exif::Details {
    let mut d = exif::read_own(head);
    if let Some(p) = preview {
        if d.taken.is_none() || d.orientation.is_none() || d.camera.is_none() {
            let p = exif::read_own(p);
            if d.taken.is_none() { d.taken = p.taken; d.offset_minutes = p.offset_minutes; }
            d.orientation = d.orientation.or(p.orientation);
            d.camera = d.camera.or(p.camera);
            if d.lat.is_none() { d.lat = p.lat; d.lon = p.lon; }
        }
    }
    d
}

// a TIFF block read in place; `base` is where its offsets count from
struct R<'a> { b: &'a [u8], le: bool, base: usize }
impl R<'_> {
    fn u16(&self, i: usize) -> Option<u16> {
        let x: [u8; 2] = self.b.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    }
    fn u32(&self, i: usize) -> Option<u32> {
        let x: [u8; 4] = self.b.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    }
    // an offset the block names, as a place in the file
    fn at(&self, rel: u32) -> Option<usize> { self.base.checked_add(usize::try_from(rel).ok()?) }
    // the IFD at `at` (a place in the file): each entry's tag, type, count
    // and value (a short or long held in the entry, else the offset of its
    // data), then the next IFD's offset
    fn ifd(&self, at: usize) -> (Vec<(u16, u16, u32, u32)>, u32) {
        let Some(n) = self.u16(at) else { return (Vec::new(), 0) };
        let n = usize::from(n).min(MOST_ENTRIES);
        let entries = (0..n).filter_map(|k| {
            let e = at.checked_add(2 + k * 12)?;
            let (tag, kind, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
            let value = if kind == 3 && count == 1 { u32::from(self.u16(e + 8)?) } else { self.u32(e + 8)? };
            Some((tag, kind, count, value))
        }).collect();
        let next = at.checked_add(2 + n * 12).and_then(|e| self.u32(e)).unwrap_or(0);
        (entries, next)
    }
    // the `k`th of a list of longs (SubIFDs): in the entry when there is one
    fn nth(&self, count: u32, value: u32, k: usize) -> Option<u32> {
        if count == 1 { return (k == 0).then_some(value); }
        self.u32(self.at(value)?.checked_add(k.checked_mul(4)?)?)
    }
}

fn tiff(b: &[u8], le: bool, out: &mut Vec<Span>) {
    let t = R { b, le, base: 0 };
    let Some(first) = t.u32(4) else { return };
    let mut todo: Vec<(usize, u8)> = vec![(first as usize, 0)];
    let mut seen = std::collections::BTreeSet::new();
    while let Some((at, depth)) = todo.pop() {
        if at == 0 || seen.len() >= MOST_IFDS || !seen.insert(at) { continue; }
        let (entries, next) = t.ifd(at);
        let get = |tag: u16| entries.iter().find(|e| e.0 == tag).copied();
        if let (Some(o), Some(l)) = (get(0x0201), get(0x0202)) { push(out, &t, o.3, l.3); }
        // a single strip compressed as JPEG: CR2's IFD0, DNG's previews
        // (new-style JPEG, or DNG's lossy JPEG). DNG's full picture (sub-file
        // type 0) is lossless sensor data, as is CR2's last IFD (its slices)
        let compression = get(0x0103).map(|e| e.3);
        let reduced = get(0x00fe).is_none_or(|e| e.3 & 1 == 1);
        let cr2_raw = get(0xc640).is_some();
        if let (Some(c), Some(o), Some(l)) = (compression, get(0x0111), get(0x0117)) {
            if (c == 6 || ((c == 7 || c == 34892) && reduced)) && o.2 == 1 && l.2 == 1 && !cr2_raw { push(out, &t, o.3, l.3); }
        }
        // RW2's JpgFromRaw: its bytes inline, the count their length
        if let Some((_, 7, count, value)) = get(0x002e) { push(out, &t, value, count); }
        if depth < MOST_DEPTH {
            if let Some((_, _, count, value)) = get(0x014a) {
                for k in 0..(count as usize).min(16) {
                    if let Some(s) = t.nth(count, value, k) { todo.push((s as usize, depth + 1)); }
                }
            }
            if let Some(e) = get(0x8769) { exif_ifd(&t, e.3 as usize, out, &mut seen); }
        }
        if next != 0 { todo.push((next as usize, depth)); }
    }
}

fn push(out: &mut Vec<Span>, t: &R, at: u32, len: u32) {
    if let Some(at) = t.at(at) { out.push(Span { at: at as u64, len: len.into() }); }
}

// the Exif IFD's maker note, where Nikon, Olympus and Pentax keep previews
fn exif_ifd(t: &R, at: usize, out: &mut Vec<Span>, seen: &mut std::collections::BTreeSet<usize>) {
    if seen.len() >= MOST_IFDS || !seen.insert(at) { return; }
    let (entries, _) = t.ifd(at);
    let Some(&(_, _, count, value)) = entries.iter().find(|e| e.0 == 0x927c) else { return };
    let Some(mn) = t.at(value) else { return };
    let Some(note) = t.b.get(mn..mn.saturating_add(count as usize)) else { return };
    let order = |o: &[u8]| match o { b"II" => Some(true), b"MM" => Some(false), _ => None };
    // (the note's own IFD, where its offsets count from, byte order, the
    // tag of the IFD holding the preview or none, start and length tags)
    let (ifd, base, le, sub, start, len) = if note.starts_with(b"Nikon\0") && note.get(6) == Some(&2) {
        // a TIFF of its own after ten bytes
        let Some(le) = note.get(10..12).and_then(order) else { return };
        let r = R { b: t.b, le, base: mn + 10 };
        let Some(first) = r.u32(mn + 14).and_then(|f| r.at(f)) else { return };
        (first, mn + 10, le, Some(0x0011), 0x0201, 0x0202)
    } else if note.starts_with(b"OLYMPUS\0") {
        let Some(le) = note.get(8..10).and_then(order) else { return };
        (mn + 12, mn, le, Some(0x2020), 0x0101, 0x0102)
    } else if note.starts_with(b"OM SYSTEM\0\0\0") {
        let Some(le) = note.get(12..14).and_then(order) else { return };
        (mn + 16, mn, le, Some(0x2020), 0x0101, 0x0102)
    } else if note.starts_with(b"AOC\0") {
        // Pentax: offsets from the file's own start
        let le = note.get(4..6).and_then(order).unwrap_or(t.le);
        (mn + 6, 0, le, None, 0x0005, 0x0004)
    } else if note.starts_with(b"PENTAX \0") {
        let Some(le) = note.get(8..10).and_then(order) else { return };
        (mn + 10, mn, le, None, 0x0005, 0x0004)
    } else {
        return;
    };
    let r = R { b: t.b, le, base };
    let at = match sub {
        Some(tag) => {
            let (entries, _) = r.ifd(ifd);
            let Some(&(_, _, _, v)) = entries.iter().find(|e| e.0 == tag) else { return };
            let Some(at) = r.at(v) else { return };
            at
        }
        None => ifd,
    };
    if seen.len() >= MOST_IFDS || !seen.insert(at) { return; }
    let (entries, _) = r.ifd(at);
    let get = |tag: u16| entries.iter().find(|e| e.0 == tag).map(|e| e.3);
    if let (Some(s), Some(l)) = (get(start), get(len)) { push(out, &r, s, l); }
}

// ISO base media boxes from `at` to `end` in `b`, by their headers alone (a
// box may run past what was read): (type, where its body starts, its length)
pub(crate) fn boxes(b: &[u8], at: usize, end: u64) -> Vec<([u8; 4], usize, u64)> {
    let mut out = Vec::new();
    let mut i = at as u64;
    while out.len() < MOST_BOXES && i.checked_add(8).is_some_and(|h| h <= end) {
        let Some(h) = usize::try_from(i).ok().and_then(|i| b.get(i..i.checked_add(8)?)) else { break };
        let size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
        let (head, len) = match size {
            1 => match usize::try_from(i + 8).ok().and_then(|j| b.get(j..j.checked_add(8)?)) {
                Some(x) => (16, u64::from_be_bytes(x.try_into().unwrap_or_default())),
                None => break,
            },
            0 => (8, end - i),
            n => (8, n),
        };
        let Some(next) = i.checked_add(len).filter(|n| len >= head && *n <= end) else { break };
        let Ok(body) = usize::try_from(i + head) else { break };
        out.push(([h[4], h[5], h[6], h[7]], body, len - head));
        i = next;
    }
    out
}

const CANON_PRVW: [u8; 16] = [0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16];
pub(crate) const CANON_META: [u8; 16] = [0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];

// CR3: the preview Canon keeps in a uuid box at the top, a PRVW box after
// eight bytes: its JPEG's length at 12 and the JPEG at 16, else the JPEG
// found in its first bytes and running to the box's end
fn cr3(b: &[u8], total: u64, out: &mut Vec<Span>) {
    for (kind, body, len) in boxes(b, 0, total) {
        if &kind != b"uuid" || b.get(body..body.saturating_add(16)) != Some(&CANON_PRVW[..]) { continue; }
        for (k, at, l) in boxes(b, body.saturating_add(24), body as u64 + len) {
            if &k != b"PRVW" { continue; }
            let size = b.get(at + 12..at + 16).map_or(0, |s| u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]])));
            if b.get(at + 16..at + 18) == Some(&[0xff, 0xd8][..]) && size > 0 && size <= l.saturating_sub(16) {
                out.push(Span { at: at as u64 + 16, len: size });
            } else if let Some(k) = (0..=32usize).find(|k| b.get(at + k..at + k + 3) == Some(&[0xff, 0xd8, 0xff][..])) {
                out.push(Span { at: (at + k) as u64, len: l.saturating_sub(k as u64) });
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn entry(b: &mut Vec<u8>, le: bool, tag: u16, kind: u16, count: u32, value: u32) {
        let (t, k, c, v) = if le { (tag.to_le_bytes(), kind.to_le_bytes(), count.to_le_bytes(), value.to_le_bytes()) } else { (tag.to_be_bytes(), kind.to_be_bytes(), count.to_be_bytes(), value.to_be_bytes()) };
        b.extend_from_slice(&t); b.extend_from_slice(&k); b.extend_from_slice(&c); b.extend_from_slice(&v);
    }
    // a baseline JPEG's markers, `n` bytes of scan
    pub fn jpeg(n: usize) -> Vec<u8> {
        let mut j = vec![0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0];
        j.extend_from_slice(&[0xff, 0xda, 0, 2]);
        j.resize(j.len() + n, 0x55);
        j.extend_from_slice(&[0xff, 0xd9]);
        j
    }

    #[test]
    fn a_nef_shaped_samples_preview_date_and_orientation() {
        let pic = jpeg(300);
        let nef = sample(&pic, 6, "2024:09:29 21:41:45");
        assert_eq!(crate::kept::sniff(&nef), crate::kept::Kind::RawTiff);
        assert_eq!(preview(&nef), Some(&pic[..]));
        let d = crate::exif::read(&nef);
        assert_eq!((d.taken, d.orientation, d.camera.as_deref()), (crate::exif::parse_local("2024:09:29 21:41:45"), Some(6), Some("NIKON Z 50")));
        // found from its first bytes, read where they say
        let s = previews(&nef[..sample(&[], 1, "").len().min(512)], nef.len() as u64);
        assert_eq!(s, vec![Span { at: 512, len: pic.len() as u64 }]);
    }

    #[test]
    fn a_lossless_jpeg_is_never_a_preview() {
        assert!(drawable(&jpeg(10)));
        let mut lossless = jpeg(10);
        lossless[3] = 0xc3;
        assert!(!drawable(&lossless));
        assert!(!drawable(b"\xff\xd8"));
        assert!(!drawable(b"\xff\xd8\xff\xe1\0\x01"));
    }

    // CR2: IFD0's strip is its preview; IFD3, its sensor data, is not
    #[test]
    fn a_cr2s_preview_is_its_first_strip() {
        let big = jpeg(400);
        let mut b = b"II*\0\x10\0\0\0CR\x02\0\0\0\0\0".to_vec();
        b.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut b, true, 0x0103, 3, 1, 6);
        entry(&mut b, true, 0x0111, 4, 1, 200);
        entry(&mut b, true, 0x0117, 4, 1, big.len() as u32);
        b.extend_from_slice(&60u32.to_le_bytes());
        b.resize(60, 0);
        b.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut b, true, 0x0103, 3, 1, 6);
        entry(&mut b, true, 0x0111, 4, 1, 200 + big.len() as u32);
        entry(&mut b, true, 0x0117, 4, 1, 900);
        entry(&mut b, true, 0xc640, 3, 3, 0);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(200, 0);
        b.extend_from_slice(&big);
        b.resize(b.len() + 900, 0xff);
        assert_eq!(preview(&b), Some(&big[..]));
        assert_eq!(previews(&b, b.len() as u64), vec![Span { at: 200, len: big.len() as u64 }]);
    }

    // a Nikon maker note's preview IFD, its offsets from the note's TIFF
    #[test]
    fn a_nikon_maker_notes_preview() {
        let pic = jpeg(300);
        let mut b = b"MM\0*\0\0\0\x08".to_vec();
        b.extend_from_slice(&1u16.to_be_bytes());
        entry(&mut b, false, 0x8769, 4, 1, 40);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.resize(40, 0);
        b.extend_from_slice(&1u16.to_be_bytes());
        entry(&mut b, false, 0x927c, 7, 200, 80);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.resize(80, 0);
        // the note: "Nikon\0" 2.10, then its own TIFF at 90 with IFD0 at 8
        b.extend_from_slice(b"Nikon\0\x02\x10\0\0MM\0*\0\0\0\x08");
        b.extend_from_slice(&1u16.to_be_bytes());
        entry(&mut b, false, 0x0011, 13, 1, 40);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.resize(90 + 40, 0);
        b.extend_from_slice(&2u16.to_be_bytes());
        entry(&mut b, false, 0x0201, 4, 1, 300);
        entry(&mut b, false, 0x0202, 4, 1, pic.len() as u32);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.resize(390, 0);
        b.extend_from_slice(&pic);
        assert_eq!(preview(&b), Some(&pic[..]));
    }

    // RW2: "IIU", the JPEG inline in tag 0x2e; its own EXIF gives the date
    #[test]
    fn a_rw2s_jpeg_and_its_date() {
        let mut pic = vec![0xff, 0xd8];
        let exif = crate::exif::tests::sample_tiff();
        pic.extend_from_slice(&[0xff, 0xe1]);
        pic.extend_from_slice(&((exif.len() + 8) as u16).to_be_bytes());
        pic.extend_from_slice(b"Exif\0\0");
        pic.extend_from_slice(&exif);
        pic.extend_from_slice(&jpeg(50)[2..]);
        let mut b = b"IIU\0\x08\0\0\0".to_vec();
        b.extend_from_slice(&1u16.to_le_bytes());
        entry(&mut b, true, 0x002e, 7, pic.len() as u32, 64);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(64, 0);
        b.extend_from_slice(&pic);
        assert_eq!(preview(&b), Some(&pic[..]));
        let d = crate::exif::read(&b);
        assert_eq!(d.taken, crate::exif::read(&exif).taken);
        assert!(d.taken.is_some());
    }

    #[test]
    fn a_cr3s_prvw_and_a_rafs_header() {
        let pic = jpeg(200);
        let bx = |k: &[u8; 4], body: &[u8]| [&((8 + body.len()) as u32).to_be_bytes()[..], k, body].concat();
        let mut prvw = vec![0u8; 16];
        prvw[12..16].copy_from_slice(&(pic.len() as u32).to_be_bytes());
        prvw.extend_from_slice(&pic);
        let uuid = bx(b"uuid", &[&CANON_PRVW[..], &[0; 8], &bx(b"PRVW", &prvw)].concat());
        let file = [bx(b"ftyp", b"crx \0\0\0\x01crx isom"), bx(b"moov", &[0; 32]), uuid, bx(b"mdat", &[7; 100])].concat();
        assert_eq!(form(&file), Some(Form::Cr3));
        assert_eq!(preview(&file), Some(&pic[..]));
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(84, 0);
        raf.extend_from_slice(&100u32.to_be_bytes());
        raf.extend_from_slice(&(pic.len() as u32).to_be_bytes());
        raf.resize(100, 0);
        raf.extend_from_slice(&pic);
        assert_eq!(preview(&raf), Some(&pic[..]));
    }

    // found from the head alone, then read where it says
    #[test]
    fn previews_found_from_the_first_bytes_only() {
        let pic = jpeg(5000);
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        b.extend_from_slice(&2u16.to_le_bytes());
        entry(&mut b, true, 0x0201, 4, 1, 4096);
        entry(&mut b, true, 0x0202, 4, 1, pic.len() as u32);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(4096, 0);
        b.extend_from_slice(&pic);
        assert_eq!(previews(&b[..64], b.len() as u64), vec![Span { at: 4096, len: pic.len() as u64 }]);
        // a place past the file's end is none
        assert_eq!(previews(&b[..64], 5000), vec![]);
    }

    // IFDs that point at each other, at themselves, or far away: the walk
    // ends, and finds nothing it should not
    #[test]
    fn looping_and_far_ifds_end() {
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        b.extend_from_slice(&2u16.to_le_bytes());
        entry(&mut b, true, 0x014a, 4, 3, 40);
        entry(&mut b, true, 0x8769, 4, 1, 8);
        b.extend_from_slice(&8u32.to_le_bytes());
        b.resize(40, 0);
        for v in [8u32, 0xffff_fff0, 8] { b.extend_from_slice(&v.to_le_bytes()); }
        assert_eq!(previews(&b, b.len() as u64), vec![]);
        assert_eq!(preview(&b), None);
    }
}
