//! A copy of a JPEG with the corrected date and place written in it
//! (docs/design/photos-dates.md): the picture itself and all else the file says
//! stay byte for byte. Where that can't be done safely there is no copy, never
//! one that still says what was corrected.
use crate::dates::{Date, Sure};
use crate::index::civil;
use crate::library::Place;

/// What is corrected: none of a thing leaves what the file says of it, and a
/// place of `None` takes it out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told<'a> { pub date: Option<Date>, pub place: Option<Option<&'a Place>> }

const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_MORE: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";

pub fn jpeg(file: &[u8], told: &Told) -> Option<Vec<u8>> {
    if !file.starts_with(&[0xff, 0xd8]) || told.date.is_some_and(|d| !(1..=9999).contains(&civil(d.local().div_euclid(86_400)).0)) { return None; }
    let (mut out, mut at) = (vec![0xff, 0xd8], 2);
    // where the Exif goes that the file has none of: after JFIF's own segment
    let (mut exif, mut xmp, mut put) = (false, false, 2);
    // pictures that lie behind this one are found by how far they are from
    // the list of them: nothing after it may change its length
    let mut list = false;
    loop {
        let [0xff, kind, rest @ ..] = file.get(at..)? else { return None };
        if *kind == 0xff { at += 1; continue; }
        if *kind == 0xda { break; }
        let n = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
        let (whole, body) = (file.get(at..at + 2 + n)?, file.get(at + 4..at + 2 + n)?);
        at += 2 + n;
        let new = match kind {
            0xe1 if body.starts_with(EXIF) && !exif => { exif = true; Some([EXIF, &tiff(&body[6..], told)?].concat()) }
            // a second one would say the old
            0xe1 if body.starts_with(EXIF) => Some(Vec::new()),
            0xe1 if body.starts_with(XMP) => { xmp = true; Some([XMP, words(std::str::from_utf8(&body[XMP.len()..]).ok()?, told)?.as_bytes()].concat()) }
            0xe1 if body.starts_with(XMP_MORE) && says(body, b"GPS") && told.place.is_some() => return None,
            0xed if body.starts_with(PHOTOSHOP) => Some([PHOTOSHOP, &resources(&body[PHOTOSHOP.len()..], told)?].concat()),
            0xe2 if body.starts_with(b"MPF\0") => { list = true; None }
            _ => None,
        };
        match new {
            Some(new) if new != body => {
                if list && new.len() != body.len() { return None; }
                if !new.is_empty() { segment(&mut out, *kind, &new)?; }
            }
            _ => out.extend(whole),
        }
        if *kind == 0xe0 && put == out.len() - whole.len() { put = out.len(); }
    }
    let mut first = Vec::new();
    if !exif { segment(&mut first, 0xe1, &[EXIF, &tiff(b"MM\0\x2a\0\0\0\x08\0\0\0\0\0\0", told)?].concat())?; }
    // a date less sure than a day has no form in Exif: XMP says it whole
    if !xmp && told.date.is_some_and(|d| d.sure > Sure::Day) {
        let bare = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"></rdf:RDF></x:xmpmeta>";
        segment(&mut first, 0xe1, &[XMP, words(bare, told)?.as_bytes()].concat())?;
    }
    out.splice(put..put, first);
    let rest = &file[at..];
    // a film behind the picture says where it was taken by itself
    if told.place.is_some() && (says(rest, b"\xa9xyz") || says(rest, b"location.ISO6709") || says(rest, b"Exif\0\0") || says(rest, b":GPS")) { return None; }
    out.extend(rest);
    Some(out)
}

fn says(b: &[u8], what: &[u8]) -> bool { b.windows(what.len()).any(|w| w == what) }

fn segment(out: &mut Vec<u8>, kind: u8, body: &[u8]) -> Option<()> {
    out.extend([0xff, kind]);
    out.extend(u16::try_from(body.len() + 2).ok()?.to_be_bytes());
    out.extend(body);
    Some(())
}

// One entry of an IFD: its tag, its type, how many, and its value or where
// that lies, as the file has it
type Entry = (u16, u16, u32, [u8; 4]);
struct Tiff { b: Vec<u8>, big: bool }
impl Tiff {
    fn u16(&self, at: usize) -> Option<u16> { let b = self.b.get(at..at.checked_add(2)?)?.try_into().ok()?; Some(if self.big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) }) }
    fn u32(&self, at: usize) -> Option<u32> { let b = self.b.get(at..at.checked_add(4)?)?.try_into().ok()?; Some(if self.big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }) }
    fn two(&self, n: u16) -> [u8; 2] { if self.big { n.to_be_bytes() } else { n.to_le_bytes() } }
    fn four(&self, n: u32) -> [u8; 4] { if self.big { n.to_be_bytes() } else { n.to_le_bytes() } }
    fn of(&self, v: [u8; 4]) -> usize { (if self.big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) }) as usize }
    fn entries(&self, at: usize) -> Option<(Vec<Entry>, u32)> {
        let n = usize::from(self.u16(at)?);
        let all = (0..n).map(|k| { let e = at + 2 + 12 * k; Some((self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?, self.b.get(e + 8..e + 12)?.try_into().ok()?)) }).collect::<Option<Vec<_>>>()?;
        Some((all, self.u32(at + 2 + 12 * n).unwrap_or(0)))
    }
    // a value at the end, where nothing of the file's own is moved
    fn add(&mut self, tag: u16, kind: u16, count: u32, v: &[u8]) -> Entry {
        let mut here = [0; 4];
        if v.len() <= 4 { here[..v.len()].copy_from_slice(v); return (tag, kind, count, here); }
        if self.b.len() % 2 == 1 { self.b.push(0); }
        let at = self.b.len() as u32;
        self.b.extend(v);
        (tag, kind, count, self.four(at))
    }
    fn text(&mut self, tag: u16, s: &str) -> Entry { let v = [s.as_bytes(), b"\0"].concat(); self.add(tag, 2, v.len() as u32, &v) }
    fn ifd(&mut self, mut all: Vec<Entry>, next: u32) -> [u8; 4] {
        if self.b.len() % 2 == 1 { self.b.push(0); }
        let at = self.b.len() as u32;
        all.sort_by_key(|e| e.0);
        self.b.extend(self.two(all.len() as u16));
        for (tag, kind, count, v) in all { self.b.extend([&self.two(tag)[..], &self.two(kind), &self.four(count), &v].concat()); }
        self.b.extend(self.four(next));
        self.four(at)
    }
}

// The Exif with the corrected tags. What is there keeps its place, as a
// camera's own notes point into it; the lists that change are written again at
// the end. The old place is written over, not only left out.
fn tiff(b: &[u8], told: &Told) -> Option<Vec<u8>> {
    let big = match b.get(..4)? { b"MM\0\x2a" => true, b"II\x2a\0" => false, _ => return None };
    let mut t = Tiff { b: b.to_vec(), big };
    let at = t.u32(4)? as usize;
    let (mut first, next) = t.entries(at)?;
    let long = |e: &Entry| (e.0, 4, 1);
    if let Some(d) = told.date {
        let mut exif = match first.iter().find(|e| e.0 == 0x8769) { Some(e) if long(e) == (e.0, e.1, e.2) => t.entries(t.of(e.3))?.0, Some(_) => return None, None => Vec::new() };
        // taken and made digital, their offsets, and their parts of a second
        const WHEN: [u16; 7] = [0x9003, 0x9004, 0x9010, 0x9011, 0x9012, 0x9291, 0x9292];
        exif.retain(|e| !WHEN.contains(&e.0));
        let local = d.local();
        let (y, m, day) = civil(local.div_euclid(86_400));
        let s = local.rem_euclid(86_400);
        exif.push(t.text(0x9003, &format!("{y:04}:{m:02}:{day:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)));
        let o = d.offset.unsigned_abs();
        exif.push(t.text(0x9011, &format!("{}{:02}:{:02}", if d.offset < 0 { '-' } else { '+' }, o / 60, o % 60)));
        let at = t.ifd(exif, 0);
        first.retain(|e| e.0 != 0x8769);
        first.push((0x8769, 4, 1, at));
    }
    if let Some(place) = told.place {
        for e in first.iter().filter(|e| e.0 == 0x8825) {
            let gps = t.of(e.3);
            let (all, _) = t.entries(gps)?;
            for (_, kind, count, v) in &all {
                let n = (*count as usize).checked_mul(match kind { 1 | 2 | 6 | 7 => 1, 3 | 8 => 2, 4 | 9 | 11 => 4, 5 | 10 | 12 => 8, _ => return None })?;
                if n > 4 { let from = t.of(*v); t.b.get_mut(from..from.checked_add(n)?)?.fill(0); }
            }
            t.b.get_mut(gps..gps + 2 + 12 * all.len())?.fill(0);
        }
        first.retain(|e| e.0 != 0x8825);
        if let Some(p) = place {
            let mut gps = vec![(0u16, 1u16, 4u32, [2, 3, 0, 0])];
            for (tag, v, names) in [(1, p.lat, ["N\0", "S\0"]), (3, p.lon, ["E\0", "W\0"])] {
                gps.push(t.add(tag, 2, 2, names[usize::from(v < 0.0)].as_bytes()));
                // in millionths of a degree's second, as degrees, minutes, seconds
                let all = (v.abs() * 3600.0 * 1e4).round() as u64;
                let parts = [((all / 36_000_000) as u32, 1), ((all / 600_000 % 60) as u32, 1), ((all % 600_000) as u32, 10_000)];
                let v: Vec<u8> = parts.iter().flat_map(|(n, d)| [t.four(*n), t.four(*d)].concat()).collect();
                gps.push(t.add(tag + 1, 5, 3, &v));
            }
            let at = t.ifd(gps, 0);
            first.push((0x8825, 4, 1, at));
        }
    }
    let at = t.ifd(first, next);
    t.b[4..8].copy_from_slice(&at);
    Some(t.b)
}

// XMP without the old, and with the date as it was said
fn words(xmp: &str, told: &Told) -> Option<String> {
    let mut s = xmp.to_string();
    if told.date.is_some() { for n in ["exif:DateTimeOriginal", "exif:DateTimeDigitized", "photoshop:DateCreated", "xmp:CreateDate"] { s = without(&s, n)?; } }
    if told.place.is_some() {
        while let Some(at) = s.find("exif:GPS") { let end = s[at + 5..].find(|c: char| !c.is_ascii_alphanumeric())? + at + 5; let name = s[at..end].to_string(); s = without(&s, &name)?; }
        for n in ["photoshop:City", "photoshop:State", "photoshop:Country", "Iptc4xmpCore:Location", "Iptc4xmpCore:CountryCode", "Iptc4xmpExt:LocationCreated", "Iptc4xmpExt:LocationShown"] { s = without(&s, n)?; }
        if s.contains("GPSL") { return None; }
    }
    if let Some(d) = told.date {
        let (y, m, day) = civil(d.local().div_euclid(86_400));
        let t = d.local().rem_euclid(86_400);
        let o = d.offset.unsigned_abs();
        let said = match d.sure {
            Sure::Minute => format!("{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}{}{:02}:{:02}", t / 3600, t / 60 % 60, t % 60, if d.offset < 0 { '-' } else { '+' }, o / 60, o % 60),
            Sure::Day => format!("{y:04}-{m:02}-{day:02}"),
            Sure::Month | Sure::Season => format!("{y:04}-{m:02}"),
            _ => format!("{y:04}"),
        };
        let end = s.rfind("</rdf:RDF>")?;
        s.insert_str(end, &format!("<rdf:Description rdf:about=\"\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" photoshop:DateCreated=\"{said}\"/>"));
    }
    Some(s)
}

// Every property of that name taken out, written as an attribute or as an
// element. None where its end can't be found
fn without(s: &str, name: &str) -> Option<String> {
    let mut s = s.to_string();
    let mut from = 0;
    while let Some(at) = s[from..].find(name).map(|a| a + from) {
        let (before, after) = (s[..at].chars().next_back(), &s[at + name.len()..]);
        // a longer name that only begins so
        if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-') { from = at + name.len(); continue; }
        let (start, end) = if before == Some('<') {
            let close = after.find('>')?;
            if after[..close].ends_with('/') { (at - 1, at + name.len() + close + 1) }
            else { let shut = format!("</{name}>"); (at - 1, at + after.find(&shut)? + name.len() + shut.len()) }
        } else if before.is_some_and(|c| c.is_ascii_whitespace()) {
            let value = after.trim_start().strip_prefix('=')?.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            (at, s.len() - value.len() + 1 + value[1..].find(quote)? + 1)
        } else { return None };
        s.replace_range(start..end, "");
        from = start;
    }
    Some(s)
}

// Photoshop's block: the day and the town that IPTC says there go, and the
// sum over them, which no longer holds
fn resources(b: &[u8], told: &Told) -> Option<Vec<u8>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < b.len() {
        if b.get(at..at + 4)? != b"8BIM" { return None; }
        let name = usize::from(*b.get(at + 6)?);
        let head = at + 6 + (name + 2) / 2 * 2;
        let n = u32::from_be_bytes(b.get(head..head + 4)?.try_into().ok()?) as usize;
        let data = b.get(head + 4..(head + 4).checked_add(n)?)?;
        let end = head + 4 + n + n % 2;
        match b.get(at + 4..at + 6)? {
            [4, 4] => {
                let new = iptc(data, told)?;
                out.extend(&b[at..head]);
                out.extend((new.len() as u32).to_be_bytes());
                out.extend(&new);
                if new.len() % 2 == 1 { out.push(0); }
            }
            [4, 0x25] => {}
            _ => out.extend(b.get(at..end.min(b.len()))?),
        }
        at = end;
    }
    Some(out)
}
fn iptc(b: &[u8], told: &Told) -> Option<Vec<u8>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while b.get(at) == Some(&0x1c) {
        let n = usize::from(u16::from_be_bytes([*b.get(at + 3)?, *b.get(at + 4)?]));
        if n > 0x7fff { return None; }
        let whole = b.get(at..at + 5 + n)?;
        let gone = whole[1] == 2 && (told.date.is_some() && matches!(whole[2], 55 | 60 | 62 | 63) || told.place.is_some() && matches!(whole[2], 26 | 27 | 90 | 92 | 95 | 100 | 101));
        if !gone { out.extend(whole); }
        at += 5 + n;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates;
    use crate::exif;

    const HERE: Place = Place { lat: 47.5514, lon: -13.6867 };
    fn said(s: &str, offset: i16) -> Option<Date> { Some(dates::read(s).unwrap().date(offset)) }
    // a file with its place and date said in Exif, XMP both ways, and IPTC
    fn full() -> Vec<u8> {
        let j = exif::tests::sample_jpeg();
        let xmp = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" exif:GPSLatitude=\"42,21.06N\" exif:DateTimeOriginal='2026-12-07T14:03:59' xmp:Rating=\"5\"><exif:GPSLongitude>71,3.6W</exif:GPSLongitude><photoshop:City>Boston</photoshop:City><photoshop:CityOf>kept</photoshop:CityOf><dc:title>Snow</dc:title></rdf:Description></rdf:RDF></x:xmpmeta>";
        let set = |n: u8, s: &str| [&[0x1c, 2, n, 0, s.len() as u8][..], s.as_bytes()].concat();
        let iptc = [set(55, "20261207"), set(90, "Boston"), set(120, "A caption")].concat();
        let shop = [&b"Photoshop 3.0\x008BIM\x04\x04\0\0"[..], &(iptc.len() as u32).to_be_bytes(), &iptc, if iptc.len() % 2 == 1 { b"\0" } else { b"" }, b"8BIM\x04\x25\0\0\0\0\0\x02ab"].concat();
        let (mut a, sos) = (Vec::new(), j.len() - 9);
        segment(&mut a, 0xe1, &[XMP, xmp.as_bytes()].concat()).unwrap();
        segment(&mut a, 0xed, &shop).unwrap();
        [&j[..sos], &a, &j[sos..]].concat()
    }

    #[test]
    fn a_copy_says_what_was_corrected_and_all_else_as_before() {
        let file = full();
        let made = jpeg(&file, &Told { date: said("14 June 1974 15:30", 120), place: Some(Some(&HERE)) }).unwrap();
        let (d, was) = (exif::read(&made), exif::read(&file));
        assert_eq!((d.taken, d.offset_minutes), (said("14 June 1974 15:30", 120).map(|d| d.taken), Some(120)));
        assert!((d.lat.unwrap() - HERE.lat).abs() < 1e-6 && (d.lon.unwrap() - HERE.lon).abs() < 1e-6, "{d:?}");
        assert_eq!((d.camera, d.width), (was.camera, was.width));
        assert!(made.ends_with(&file[file.len() - 9..]), "the picture itself");
        for old in ["Boston", "42,21", "71,3.6", "DateTimeOriginal='2026", "20261207"] { assert!(says(&file, old.as_bytes()) && !says(&made, old.as_bytes()), "{old}"); }
        for kept in ["A caption", "Snow", "xmp:Rating", "photoshop:CityOf", "1974-06-14T15:30:00+02:00"] { assert!(says(&made, kept.as_bytes()), "{kept}"); }
    }

    #[test]
    fn a_place_taken_away_is_nowhere_in_the_copy() {
        let file = full();
        // where it was, as Exif holds it: 42 degrees, 21 minutes
        let old: Vec<u8> = [42u32, 1, 21, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
        assert!(says(&file, &old) && says(&file, b"Boston") && says(&file, b"GPS"));
        let made = jpeg(&file, &Told { place: Some(None), ..Told::default() }).unwrap();
        assert!(!says(&made, &old) && !says(&made, b"Boston") && !says(&made, b"GPS"));
        let d = exif::read(&made);
        assert!(d.lat.is_none() && d.lon.is_none());
        assert_eq!((d.taken, d.offset_minutes, d.camera), { let w = exif::read(&file); (w.taken, w.offset_minutes, w.camera) });
        // what lies behind the picture says it too: no copy rather than one that tells
        for behind in [&b"....ftypmp42....\xa9xyz+42.35-071.06/"[..], b"\xff\xd8\xff\xe1\0\x10Exif\0\0", b"com.apple.quicktime.location.ISO6709"] {
            assert!(jpeg(&[&file, behind].concat(), &Told { place: Some(None), ..Told::default() }).is_none());
            assert!(jpeg(&[&file, behind].concat(), &Told { date: said("1974", 0), place: None }).is_some());
        }
    }

    #[test]
    fn a_date_less_sure_than_a_day_is_said_as_it_is() {
        let bare = [0xff, 0xd8, 0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9];
        for (at, xmp, first) in [("about 1974", "\"1974\"", "1 January 1974"), ("June 1974", "\"1974-06\"", "1 June 1974"), ("the 90s", "\"1990\"", "1 January 1990")] {
            let made = jpeg(&bare, &Told { date: said(at, 0), place: None }).unwrap();
            assert!(says(&made, format!("photoshop:DateCreated={xmp}").as_bytes()), "{at}");
            assert_eq!(exif::read(&made).taken, said(first, 0).map(|d| d.taken));
            assert!(made.ends_with(&bare[2..]));
        }
        assert!(!says(&jpeg(&bare, &Told { date: said("14 June 1974", 0), place: None }).unwrap(), XMP));
    }

    #[test]
    fn a_file_cut_or_changed_anywhere_never_stops_it() {
        let file = full();
        let told = Told { date: said("about 1974", 0), place: Some(Some(&HERE)) };
        for n in 0..file.len() { let _ = jpeg(&file[..n], &told); }
        for n in 0..file.len() { for v in [0, 0x7f, 0xff] { let mut f = file.clone(); f[n] = v; let _ = jpeg(&f, &told); } }
        assert!(jpeg(b"\x89PNG\r\n\x1a\n", &told).is_none());
    }

    #[test]
    fn pictures_behind_it_are_still_found() {
        let list = [&[0xff, 0xe2, 0, 8][..], b"MPF\0ab"].concat();
        let file = full();
        // the list last: what changes is before it
        let after = [&file[..file.len() - 9], &list, &file[file.len() - 9..]].concat();
        let told = Told { date: said("1974", 0), place: None };
        assert!(jpeg(&after, &told).is_some());
        // and first: lengths after it may not change
        assert!(jpeg(&[&file[..2], &list, &file[2..]].concat(), &told).is_none());
    }
}
