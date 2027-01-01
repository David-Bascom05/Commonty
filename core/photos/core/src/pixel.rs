//! What a phone's camera says by a file's name and after its picture
//! (photos.md, Pixel phones): when it was taken, the short film in a motion
//! photo, and which files are of one shot.
use crate::exif::days_from_civil;
use crate::facts::{As, With};
use crate::library::{Item, Library};
use crate::{kept::{sniff, Kind}, mp4};
use std::collections::{BTreeMap, BTreeSet};

/// When a Pixel took it, by its name, `PXL_20240518_143012123...`: in UTC, as
/// Google's camera writes it. For a file that does not say so itself.
pub fn taken(name: &str) -> Option<i64> {
    let (day, time) = (name.strip_prefix("PXL_")?.get(..8)?, name.get(13..22)?);
    if name.as_bytes()[12] != b'_' || !day.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit()) { return None; }
    let n = |s: &str| s.parse::<i64>().unwrap_or(0);
    let (y, m, d) = (n(&day[..4]), n(&day[4..6]), n(&day[6..]));
    let (h, min, s) = (n(&time[..2]), n(&time[2..4]), n(&time[4..6]));
    let days = days_from_civil(y, m, d);
    let real = crate::index::civil(days) == (y, m, d) && y >= 2016 && h < 24 && min < 60 && s < 61;
    real.then_some(days * 86_400 + h * 3600 + min * 60 + s)
}

/// The short film after a motion photo's picture, an MP4. Its length is said
/// in the picture's XMP, in the form of 2017 or the one after it; a film is
/// only what is one.
pub fn film(file: &[u8]) -> Option<&[u8]> {
    if sniff(file) != Kind::Jpeg { return None; }
    // XMP is one part at the front, of 64 KB at most
    let head = &file[..file.len().min(256 << 10)];
    let find = |what: &str, from: usize| head.get(from..)?.windows(what.len()).position(|w| w == what.as_bytes()).map(|i| from + i);
    // the number that follows a name, as an attribute or an element
    let number = |name: &str, from: usize, to: usize| {
        let at = find(name, from).filter(|a| *a < to)? + name.len();
        let rest = head.get(at..)?.iter().skip_while(|b| b"=\"'> ".contains(b)).take_while(|b| b.is_ascii_digit()).take(12).map(|b| char::from(*b)).collect::<String>();
        rest.parse::<usize>().ok()
    };
    let last = |n: usize| {
        let f = file.get(file.len().checked_sub(n)?..)?;
        (sniff(f) == Kind::Video && mp4::duration_ms(f).is_some_and(|d| d > 0)).then_some(f)
    };
    let item = find("\"MotionPhoto\"", 0).and_then(|at| {
        // of one item of the list, whichever order it says itself in
        let begins = head[..at].windows(4).rposition(|w| w == b"<rdf").unwrap_or(0);
        number("Item:Length", begins, find("</rdf:li", at).unwrap_or(head.len()))
    });
    item.and_then(last).or_else(|| number("MicroVideoOffset", 0, head.len()).and_then(last))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part { Shown, Raw, Before }

// what every file of one shot has in its name, and what this one is of it
fn shot(i: &Item) -> Option<(&str, Part)> {
    let (stem, rest) = i.name.split_once('.')?;
    let has = |w: &str| rest.split('.').any(|p| p == w);
    let part = if i.media == 2 { Part::Raw } else if matches!(i.media, 0 | 4) { if has("ORIGINAL") { Part::Before } else { Part::Shown } } else { return None };
    (!stem.is_empty()).then_some((stem, part))
}

/// Files of one shot, not yet said to be: a RAW, and what a portrait was made
/// from, each with the photo it goes with. By the same name and the same
/// moment of the same camera, and only where one photo leads. One the person
/// has done something with stays on its own.
pub fn shots(lib: &Library) -> Vec<([u8; 32], With)> { found(lib, None) }

/// Those of this one's name alone
pub fn shots_of(lib: &Library, id: &[u8; 32]) -> Vec<([u8; 32], With)> { lib.get(id).and_then(shot).map_or(Vec::new(), |(stem, _)| found(lib, Some(stem))) }

fn found(lib: &Library, only: Option<&str>) -> Vec<([u8; 32], With)> {
    let mut by: BTreeMap<&str, Vec<(&Item, Part)>> = BTreeMap::new();
    for i in lib.items.values() { if let Some((stem, part)) = shot(i).filter(|(s, _)| only.is_none_or(|o| o == *s)) { by.entry(stem).or_default().push((i, part)); } }
    let mut albums: Option<BTreeSet<[u8; 32]>> = None;
    let mut out = Vec::new();
    for all in by.into_values().filter(|a| a.len() > 1 && a.iter().any(|(_, p)| *p != Part::Shown)) {
        for (i, _) in all.iter().filter(|(_, p)| *p != Part::Shown) {
            let same = |a: &Item| a.taken.abs_diff(i.taken) <= 2 && (a.camera.is_none() || i.camera.is_none() || a.camera == i.camera) && a.hidden == i.hidden;
            let mut leads = all.iter().filter(|(a, p)| *p == Part::Shown && same(a));
            let (Some((lead, _)), None) = (leads.next(), leads.next()) else { continue };
            let own = |a: &Item| a.trashed.is_none() && a.other.get("with").is_none();
            let touched = i.favourite || i.edits.is_some() || i.caption.is_some() || i.facts().archived != lead.facts().archived;
            let mut in_album = || albums.get_or_insert_with(|| lib.albums.values().flat_map(|a| a.items.iter().copied()).collect()).contains(&i.id);
            if own(i) && own(lead) && !touched && !in_album() { out.push((i.id, With { of: lead.id, part: As::Shot })); }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::item;

    #[test]
    fn a_pixels_name_says_when_in_utc() {
        assert_eq!(taken("PXL_20240518_143012123.MP.jpg"), Some(1_716_042_612));
        assert_eq!(taken("PXL_20240229_000000000.RAW-02.ORIGINAL.dng"), Some(1_709_164_800));
        for n in ["PXL_20230229_143012123.jpg", "PXL_20240518_243012123.jpg", "PXL_20240518-143012123.jpg", "PXL_2024051é_143012123.jpg", "PXL_", "IMG_20240518_143012.jpg", "PXL_20240518_14301"] { assert_eq!(taken(n), None, "{n}"); }
    }

    fn named(n: u8, name: &str, media: u8) -> Item { let mut i = item(n, 1000); (i.name, i.media) = (name.into(), media); i }

    #[test]
    fn what_is_of_one_shot_goes_with_the_photo_that_shows_it() {
        let found = |all: &[Item]| { let mut l = Library::default(); for i in all { l.items.insert(hex::encode(i.id), i.clone()); } shots(&l).into_iter().map(|(a, w)| (a[0], w.of[0])).collect::<Vec<_>>() };
        let raw = [named(1, "PXL_20240518_143012123.RAW-01.COVER.jpg", 0), named(2, "PXL_20240518_143012123.RAW-02.ORIGINAL.dng", 2)];
        assert_eq!(found(&raw), [(2, 1)]);
        assert_eq!(found(&[named(1, "PXL_20240518_143012123.PORTRAIT-01.COVER.jpg", 0), named(3, "PXL_20240518_143012123.PORTRAIT-02.ORIGINAL.jpg", 0)]), [(3, 1)]);
        assert_eq!(found(&[named(5, "DSC_1.NEF", 2), named(6, "DSC_1.JPG", 0), named(7, "DSC_2.JPG", 0)]), [(5, 6)]);
        // none that shows it, or two, or another photo of that name
        assert!(found(&raw[1..]).is_empty());
        assert!(found(&[named(5, "DSC_1.NEF", 2), named(6, "DSC_1.JPG", 0), named(7, "DSC_1.HEIC", 0)]).is_empty());
        for change in [|i: &mut Item| i.taken += 60, |i: &mut Item| i.camera = Some("Another".into()), |i: &mut Item| i.hidden = true, |i: &mut Item| i.trashed = Some(5),
            // and what the person did something with
            |i: &mut Item| i.favourite = true, |i: &mut Item| i.caption = Some("Ana".into()), |i: &mut Item| i.edits = Some(Default::default())] {
            let mut two = raw.clone();
            two[0].camera = Some("Pixel 9".into());
            change(&mut two[1]);
            assert!(found(&two).is_empty(), "{:?}", two[1]);
        }
        let mut l = Library::default();
        for i in &raw { l.items.insert(hex::encode(i.id), i.clone()); }
        l.albums.insert("a".into(), crate::library::Album { items: vec![raw[1].id], ..Default::default() });
        assert!(shots(&l).is_empty(), "in an album on its own");
    }

    // a film of one second, as small as one is read
    fn mp4() -> Vec<u8> {
        let b = |k: &[u8], d: &[u8]| [&((d.len() + 8) as u32).to_be_bytes()[..], k, d].concat();
        let mut head = vec![0u8; 100];
        (head[14], head[18]) = (3, 3);
        [b(b"ftyp", b"isom\0\0\0\0"), b(b"moov", &b(b"mvhd", &head)), b(b"mdat", b"film")].concat()
    }

    #[test]
    fn the_film_after_the_picture_is_found_and_nothing_else_is() {
        let m = mp4();
        let photo = |says: String| [b"\xff\xd8\xff\xe1\0\x40http://ns.adobe.com/xap/1.0/\0".to_vec(), says.into_bytes(), b"\xff\xd9".to_vec(), m.clone()].concat();
        let list = |n: usize| format!("<rdf:li><Container:Item Item:Length=\"7\" Item:Semantic=\"GainMap\"/></rdf:li><rdf:li><Container:Item Item:Mime=\"video/mp4\" Item:Semantic=\"MotionPhoto\" Item:Length=\"{n}\"/></rdf:li>");
        for says in [list(m.len()), format!("<rdf:li><Container:Item Item:Length=\"{}\" Item:Semantic=\"MotionPhoto\"/></rdf:li>", m.len()), format!("GCamera:MicroVideoOffset=\"{}\"", m.len())] {
            assert_eq!(film(&photo(says.clone())), Some(&m[..]), "{says}");
        }
        // threat: a length that is no film's, past the file, or none
        for n in [0, 3, m.len() - 1, m.len() + 1, usize::MAX] { assert!(film(&photo(list(n))).is_none(), "{n}"); }
        assert!(film(&photo("Item:Semantic=\"MotionPhoto\" Item:Length=\"99999999999999999999\"".into())).is_none());
        assert!(film(&photo(String::new())).is_none() && film(&m).is_none() && film(b"").is_none());
    }
}
