//! A picture and the film of its moment (docs/design/photos-live.md): the mark
//! Apple puts in both files, the film a Pixel or a Samsung keeps inside the
//! picture, and which film belongs to which picture. What can't be read is no
//! mark and no film: the picture stays as it was.
use crate::dates::file_date;
use crate::exif::{bmff, tiff_of, T};
use crate::facts::{As, With};
use crate::library::{Item, Library};
use std::collections::BTreeSet;
use std::ops::Range;

/// What a file says of the moment it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moment { pub mark: Option<String>, pub inside: Option<(u64, u64)> }

pub fn moment(file: &[u8], film: bool) -> Moment {
    if film { return Moment { mark: film_mark(file), inside: None }; }
    Moment { mark: picture_mark(file), inside: film_in(file).map(|r| (r.start as u64, r.len() as u64)) }
}

/// The mark an iPhone's picture (JPEG or HEIC) shares with its film.
pub fn picture_mark(file: &[u8]) -> Option<String> {
    let t = T::of(tiff_of(file)?)?;
    let (_, kind, _, at) = t.ifd(t.u32(4)? as usize).into_iter().find(|e| e.0 == 0x8769)?;
    let (_, _, count, at) = t.ifd(t.number(kind, at)? as usize).into_iter().find(|e| e.0 == 0x927c)?;
    // Apple's notes: a list whose places count from the notes' own beginning
    let note = t.b.get(at..at.checked_add(count as usize)?)?;
    if !note.starts_with(b"Apple iOS\0") { return None; }
    let n = T { b: note, le: note.get(12..14)? == b"II" };
    let (_, _, count, at) = n.ifd(14).into_iter().find(|e| e.0 == 0x11 && e.1 == 2)?;
    good(&n.text(at, count)?)
}

/// The mark of a film (MOV or MP4), from what its moov says of it.
pub fn film_mark(file: &[u8]) -> Option<String> {
    let moov = bmff(file).into_iter().find(|(k, _)| k == b"moov")?.1;
    let meta = bmff(moov).into_iter().find(|(k, _)| k == b"meta")?.1;
    // QuickTime's has its boxes at once, MP4's after a version
    let kids = if meta.get(4..8) == Some(b"hdlr") { bmff(meta) } else { bmff(meta.get(4..)?) };
    let keys = kids.iter().find(|(k, _)| k == b"keys")?.1;
    let (mut at, mut n, mut which) = (8, 1u32, None);
    while let Some(len) = keys.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) {
        if len < 8 { return None; }
        if keys.get(at + 8..at.checked_add(len)?)? == b"com.apple.quicktime.content.identifier" { which = Some(n); }
        (at, n) = (at + len, n + 1);
    }
    let value = bmff(kids.iter().find(|(k, _)| k == b"ilst")?.1).into_iter().find(|(k, _)| u32::from_be_bytes(*k) == which.unwrap_or(0))?.1;
    let data = bmff(value).into_iter().find(|(k, _)| k == b"data")?.1;
    good(std::str::from_utf8(data.get(8..)?).ok()?)
}

// Apple's are UUIDs: nothing shorter tells two photos apart
fn good(mark: &str) -> Option<String> {
    let m = mark.trim_matches('\0').trim();
    ((16..=64).contains(&m.len()) && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then(|| m.to_ascii_uppercase())
}

/// Where the film of a motion photo lies in the picture's own file.
pub fn film_in(file: &[u8]) -> Option<Range<usize>> {
    let film = |r: Range<usize>| file.get(r.clone()).is_some_and(is_film).then_some(r);
    if file.get(4..8) == Some(b"ftyp") {
        let (_, body) = bmff(file).into_iter().find(|(k, _)| k == b"mpvd")?;
        let at = body.as_ptr() as usize - file.as_ptr() as usize;
        return film(at..at + body.len());
    }
    if !file.starts_with(&[0xff, 0xd8]) { return None; }
    samsung(file).or_else(|| google(file)).and_then(film)
}

/// Whether the file's words say it has a film, whether or not one is found.
pub(crate) fn says_film(file: &[u8]) -> bool {
    samsung(file).is_some() || google(file).is_some() || file.get(4..8) == Some(b"ftyp") && bmff(file).iter().any(|(k, _)| k == b"mpvd")
}

// a film begins with its kind and has what its player needs
fn is_film(b: &[u8]) -> bool { b.get(4..8) == Some(b"ftyp") && bmff(b).iter().any(|(k, _)| k == b"moov") }

// Google's form, which Xiaomi, OnePlus and others write too: XMP says how long
// the film is, and it is the file's end
fn google(file: &[u8]) -> Option<Range<usize>> {
    const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
    let mut at = 2;
    let xmp = loop {
        let [0xff, kind, a, b, ..] = *file.get(at..)? else { return None };
        if kind == 0xda { return None; }
        let n = usize::from(u16::from_be_bytes([a, b]));
        let body = file.get(at + 4..at + 2 + n)?;
        if kind == 0xe1 && body.starts_with(XMP) { break String::from_utf8_lossy(&body[XMP.len()..]); }
        at += 2 + n;
    };
    let said = |s: &str, name: &str| -> Option<usize> {
        s.split_once(name)?.1.trim_start().strip_prefix('=')?.trim_start().strip_prefix(['"', '\''])?.split(['"', '\'']).next()?.parse().ok()
    };
    // the list of what is in the file, each with its length; the film is one
    let item = xmp.match_indices("Semantic").find_map(|(i, _)| {
        let of = xmp[i..].split_once('=')?.1.trim_start();
        if !of.strip_prefix(['"', '\''])?.starts_with("MotionPhoto") { return None; }
        // the rest of this one item, from its tag's beginning to its end
        let from = xmp[..i].rfind('<')?;
        said(&xmp[from..i + xmp[i..].find('>')?], "Item:Length")
    });
    let len = item.or_else(|| said(&xmp, "MicroVideoOffset"))?;
    Some(file.len().checked_sub(len).filter(|_| len > 0)?..file.len())
}

// Samsung's: parts behind the picture, listed at the file's end
fn samsung(file: &[u8]) -> Option<Range<usize>> {
    let end = file.len().checked_sub(8).filter(|e| file[e + 4..] == *b"SEFT")?;
    let word = |at: usize| file.get(at..at.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let list = end.checked_sub(word(end)?)?;
    if file.get(list..list + 4)? != b"SEFH" { return None; }
    (0..word(list + 8)?.min(64)).find_map(|n| {
        let e = list + 12 + 12 * n;
        if file.get(e + 2..e + 4)? != [0x30, 0x0a] { return None; }
        let (from, len) = (list.checked_sub(word(e + 4)?)?, word(e + 8)?);
        // its kind again, and its name
        let head = 8 + word(from + 4)?;
        (head < len && from + len <= list).then(|| from + head..from + len)
    })
}

/// One of the files of a moment, as the join looks at it
#[derive(Clone, Copy, Debug)]
pub struct One<'a> { pub id: [u8; 32], pub name: &'a str, /** as the file says it */ pub taken: i64, pub edited: bool }

// seconds: the film begins a little before the picture
const MOMENT: i64 = 30;
fn stem(n: &str) -> String { let n = n.rsplit(['/', '\\']).next().unwrap_or(n); n.rsplit_once('.').map_or(n, |(s, _)| s).to_lowercase() }

/// The picture a film belongs to, of those with its mark: taken in the same
/// moment, of its name before others, and as it was taken before one that was
/// edited. None for a mark that was only copied into another photo.
pub fn belongs(film: &One, pictures: &[One]) -> Option<[u8; 32]> {
    let name = stem(film.name);
    // a clock that said no zone: whole quarters of an hour apart, by less than a day
    let near = |p: &&One| { let d = p.taken.saturating_sub(film.taken).saturating_abs(); d <= MOMENT || d <= 15 * 3600 && (d % 900 <= MOMENT || d % 900 >= 900 - MOMENT) && stem(p.name) == name };
    pictures.iter().filter(near).min_by_key(|p| (stem(p.name) != name, p.edited, p.taken.abs_diff(film.taken), p.id)).map(|p| p.id)
}

fn one(i: &Item) -> One<'_> {
    let n = i.name.rsplit(['/', '\\']).next().unwrap_or(&i.name).as_bytes();
    // Apple's name for a picture as it was edited: IMG_E0001
    let edited = n.len() > 5 && n[..5].eq_ignore_ascii_case(b"IMG_E") && n[5].is_ascii_digit();
    One { id: i.id, name: &i.name, taken: file_date(i).taken, edited }
}

impl Library {
    /// Those of an earlier version whose files are worth asking: each short
    /// film, and of the pictures the ones that a film with a mark may belong
    /// to, and those named as the ones with a film inside are. Never every
    /// picture, as each is read whole, perhaps from a box.
    pub fn unasked(&self) -> Vec<[u8; 32]> {
        let (mut names, mut times, mut out) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
        for i in self.items.values().filter(|i| i.may_move() && i.trashed.is_none() && self.lead(i).is_none()) {
            if !i.looked() { out.push(i.id); }
            if i.mark().is_some() { names.insert(stem(&i.name)); times.insert(file_date(i).taken); }
        }
        let inside = |n: &str| n.starts_with("mvimg_") || n.ends_with(".mp") || n.ends_with(".mv");
        out.extend(self.items.values().filter(|i| !i.looked() && i.trashed.is_none() && matches!(i.kind.as_str(), "jpeg" | "heic")).filter(|i| {
            let (n, t) = (stem(&i.name), file_date(i).taken);
            inside(&n) || names.contains(&n) || times.range(t.saturating_sub(MOMENT)..=t.saturating_add(MOMENT)).next().is_some()
        }).map(|i| i.id));
        out
    }

    /// Of the moments these entries are of, each film not yet with its
    /// picture, and that picture: whichever of the two came last. A film the
    /// person hid or put in Trash by itself stays where it is, and a picture
    /// has one film.
    pub fn moments(&self, of: &[[u8; 32]]) -> Vec<([u8; 32], [u8; 32])> {
        let marks: BTreeSet<&str> = of.iter().filter_map(|id| self.get(id)?.mark()).collect();
        if marks.is_empty() { return Vec::new(); }
        let (mut films, mut pictures, mut taken) = (Vec::new(), Vec::new(), BTreeSet::new());
        for i in self.items.values() {
            if let Some(w) = self.lead(i) { taken.insert(w.id); continue; }
            if !i.mark().is_some_and(|m| marks.contains(m)) { continue; }
            if i.may_move() { if !i.hidden && i.trashed.is_none() { films.push(i); } } else if i.media != 1 { pictures.push(i); }
        }
        films.sort_by_key(|i| (i.taken, i.id));
        films.into_iter().filter_map(|f| {
            let its: Vec<One> = pictures.iter().filter(|p| p.mark() == f.mark() && !taken.contains(&p.id)).map(|p| one(p)).collect();
            let p = belongs(&one(f), &its)?;
            taken.insert(p);
            Some((f.id, p))
        }).collect()
    }

    /// The pictures whose film plays over them: not one shown with edits, as
    /// the film would show what they leave out or cover.
    pub fn moving(&self) -> BTreeSet<[u8; 32]> {
        let plays = |p: &Item| p.media != 1 && p.edits.is_none();
        self.items.values().filter(|i| !i.other.is_empty()).filter_map(|i| match i.inside() { Some(_) => Some(i), None => self.lead(i) }).filter(|p| plays(p)).map(|p| p.id).collect()
    }

    /// The film goes with the picture from now on, and is where that is.
    pub fn join(&mut self, film: &[u8; 32], picture: &[u8; 32]) -> Result<(), String> {
        let (hidden, trashed) = self.get(picture).map(|p| (p.hidden, p.trashed)).ok_or("no such photo")?;
        let facts = self.get(film).ok_or("no such photo")?.facts();
        self.set_facts(film, &crate::facts::Facts { with: Some(With { of: *picture, part: As::Motion }), ..facts })?;
        let f = self.items.get_mut(&hex::encode(film)).ok_or("no such photo")?;
        (f.hidden, f.trashed) = (hidden, trashed);
        Ok(())
    }
}

/// Made-up files as an iPhone writes them, for the tests here and above.
pub mod samples {
    pub fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat() }
    // a film as an iPhone writes it: other words before the mark
    pub fn film(mark: &str, quicktime: bool) -> Vec<u8> {
        let key = |n: &str| [&(n.len() as u32 + 8).to_be_bytes()[..], b"mdta", n.as_bytes()].concat();
        let value = |n: u32, v: &str| atom(&n.to_be_bytes(), &atom(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0][..], v.as_bytes()].concat()));
        let kids = [atom(b"hdlr", &[0; 24]), atom(b"keys", &[&[0, 0, 0, 0, 0, 0, 0, 2][..], &key("com.apple.quicktime.make"), &key("com.apple.quicktime.content.identifier")].concat()),
            atom(b"ilst", &[value(1, "Apple"), value(2, mark)].concat())].concat();
        let meta = atom(b"meta", &if quicktime { kids } else { [&[0; 4][..], &kids].concat() });
        [atom(b"ftyp", b"qt  \0\0\0\0qt  "), atom(b"mdat", &[7; 40]), atom(b"moov", &[atom(b"mvhd", &[&[0; 12][..], &1000u32.to_be_bytes(), &2800u32.to_be_bytes(), &[0; 80]].concat()), meta].concat())].concat()
    }
    // a JPEG whose Exif has Apple's notes with the mark in them
    pub fn picture(mark: &str) -> Vec<u8> {
        let mut note = b"Apple iOS\0\0\x01MM\0\x01\0\x11\0\x02".to_vec();
        note.extend((mark.len() as u32 + 1).to_be_bytes());
        note.extend(32u32.to_be_bytes());
        note.extend([0; 4]);
        note.resize(32, 0);
        note.extend(mark.as_bytes());
        note.push(0);
        let mut t = b"MM\0\x2a\0\0\0\x08\0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x1a\0\0\0\0\0\x01\x92\x7c\0\x07".to_vec();
        t.extend((note.len() as u32).to_be_bytes());
        t.extend(44u32.to_be_bytes());
        t.extend([0; 4]);
        assert_eq!(t.len(), 44);
        t.extend(note);
        let e = [b"Exif\0\0", &t[..]].concat();
        [&[0xff, 0xd8, 0xff, 0xe1][..], &(e.len() as u16 + 2).to_be_bytes(), &e, &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::item;

    #[test]
    fn whichever_comes_last_the_two_are_one_and_no_third_joins_them() {
        const T: i64 = 1_700_000_000;
        let put = |l: &mut Library, n: u8, name: &str, taken: i64, film: bool, mark: Option<&str>| {
            let mut i = item(n, taken);
            i.name = name.into();
            i.set_moment(&Moment { mark: mark.map(str::to_string), inside: None });
            if film { i.media = 1; i.duration_ms = 2_800; }
            l.add(i).unwrap();
        };
        let (a, b) = (Some(MARK), Some("11111111-2222-3333-4444-555555555555"));
        for order in [[1u8, 2], [2, 1]] {
            let mut l = Library::default();
            for n in order { if n == 1 { put(&mut l, 1, "IMG_1.HEIC", T, false, a); } else { put(&mut l, 2, "IMG_1.MOV", T - 1, true, a); } }
            put(&mut l, 3, "IMG_2.MOV", T, true, b);
            assert_eq!(l.moments(&[[order[1]; 32]]), [([2; 32], [1; 32])]);
            l.join(&[2; 32], &[1; 32]).unwrap();
            assert_eq!(l.parts(&[1; 32]), [[2; 32]]);
            assert_eq!(l.moving().into_iter().collect::<Vec<_>>(), [[1; 32]]);
            l.items.get_mut(&hex::encode([1; 32])).unwrap().edits = Some(Default::default());
            assert!(l.moving().is_empty(), "what an edit covers is not shown by the film");
            // asked again there is nothing more to join, and a second film of the mark stays one of its own
            assert!(l.moments(&[[1; 32], [2; 32], [3; 32]]).is_empty());
            put(&mut l, 4, "IMG_1.MOV", T, true, a);
            assert!(l.moments(&[[4; 32]]).is_empty());
        }
        // of an earlier version's, each short film is asked, then the pictures
        // one of them may belong to, and what is named as having one inside
        let mut l = Library::default();
        for (n, name, taken, film) in [(1, "IMG_1.HEIC", T, false), (2, "IMG_1.MOV", T, true), (3, "b.jpg", T + 9000, false), (4, "PXL_2.MP.jpg", T + 9000, false)] { put(&mut l, n, name, taken, film, None); }
        for i in l.items.values_mut() { i.other.remove("looked"); i.kind = if i.media == 1 { "video" } else { "jpeg" }.into(); }
        let mut asked = l.unasked();
        asked.sort();
        assert_eq!(asked, [[2; 32], [4; 32]]);
        l.items.get_mut(&hex::encode([2; 32])).unwrap().set_moment(&Moment { mark: a.map(str::to_string), inside: None });
        l.items.get_mut(&hex::encode([4; 32])).unwrap().set_moment(&Moment { mark: None, inside: Some((7, 9)) });
        assert_eq!((l.unasked(), l.get(&[4; 32]).unwrap().inside()), (vec![[1; 32]], Some((7, 9))));
        // a hidden picture takes its film along; a film hidden by itself is left
        let mut l = Library::default();
        put(&mut l, 1, "IMG_1.HEIC", T, false, a);
        put(&mut l, 2, "IMG_1.MOV", T, true, a);
        l.items.get_mut(&hex::encode([1; 32])).unwrap().hidden = true;
        l.join(&[2; 32], &[1; 32]).unwrap();
        assert!(l.get(&[2; 32]).unwrap().hidden);
        let mut l = Library::default();
        put(&mut l, 1, "IMG_1.HEIC", T, false, a);
        put(&mut l, 2, "IMG_1.MOV", T, true, a);
        l.items.get_mut(&hex::encode([2; 32])).unwrap().hidden = true;
        assert!(l.moments(&[[1; 32]]).is_empty());
        // a long video with the mark is a video, and no mark is no moment
        let mut l = Library::default();
        put(&mut l, 1, "IMG_1.HEIC", T, false, a);
        put(&mut l, 2, "IMG_1.MOV", T, true, a);
        l.items.get_mut(&hex::encode([2; 32])).unwrap().duration_ms = 60_000;
        put(&mut l, 5, "IMG_5.HEIC", T, false, None);
        put(&mut l, 6, "IMG_5.MOV", T, true, None);
        assert!(l.moments(&[[1; 32], [2; 32], [5; 32], [6; 32]]).is_empty());
    }

    const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
    use super::samples::{atom, film, picture};

    #[test]
    fn an_iphones_picture_and_film_say_the_same_mark() {
        for quicktime in [true, false] { assert_eq!(film_mark(&film(MARK, quicktime)).as_deref(), Some(MARK)); }
        assert_eq!(picture_mark(&picture(MARK)).as_deref(), Some(MARK));
        for no in ["", "short", "has spaces in it and more"] { assert!(film_mark(&film(no, true)).is_none() && picture_mark(&picture(no)).is_none(), "{no}"); }
        // cut or changed anywhere: no mark perhaps, and never a stop
        for file in [film(MARK, true), picture(MARK)] {
            for n in 0..file.len() { let _ = (film_mark(&file[..n]), picture_mark(&file[..n])); for v in [0, 0x7f, 0xff] { let mut f = file.clone(); f[n] = v; let _ = (film_mark(&f), picture_mark(&f)); } }
        }
    }

    const JPEG: [u8; 11] = [0xff, 0xd8, 0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9];
    fn with_xmp(said: &str) -> Vec<u8> {
        let x = [&b"http://ns.adobe.com/xap/1.0/\0"[..], said.as_bytes()].concat();
        [&JPEG[..2], &[0xff, 0xe1], &(x.len() as u16 + 2).to_be_bytes(), &x, &JPEG[2..]].concat()
    }

    #[test]
    fn a_film_inside_the_picture_is_found_as_each_maker_keeps_it() {
        let f = film(MARK, false);
        let google = |len: usize| with_xmp(&format!("<rdf:Description Camera:MotionPhoto=\"1\"><Container:Item Item:Mime=\"image/jpeg\" Item:Semantic=\"Primary\" Item:Length=\"0\"/><Container:Item Item:Semantic=\"GainMap\" Item:Length=\"77\"/><Container:Item Item:Mime=\"video/mp4\" Item:Length=\"{len}\" Item:Semantic=\"MotionPhoto\"/>"));
        let old = with_xmp(&format!("<rdf:Description GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/>", f.len()));
        let part = [&[0, 0, 0x30, 0x0a][..], &16u32.to_le_bytes(), b"MotionPhoto_Data", &f].concat();
        let other = [&[0, 0, 1, 0x0a][..], &3u32.to_le_bytes(), b"abcdef"].concat();
        let entry = |kind: [u8; 4], back: usize, len: usize| [&kind[..], &(back as u32).to_le_bytes(), &(len as u32).to_le_bytes()].concat();
        let list = [&b"SEFH"[..], &106u32.to_le_bytes(), &2u32.to_le_bytes(), &entry([0, 0, 1, 0x0a], other.len() + part.len(), other.len()), &entry([0, 0, 0x30, 0x0a], part.len(), part.len())].concat();
        let samsung = [&JPEG[..], &other, &part, &list, &(list.len() as u32).to_le_bytes(), b"SEFT"].concat();
        let heic = [atom(b"ftyp", b"heic\0\0\0\0"), atom(b"mdat", &[1; 9]), atom(b"mpvd", &f)].concat();
        for (who, file) in [("Google", [&google(f.len())[..], &f].concat()), ("Google before", [&old[..], &f].concat()), ("Samsung", samsung), ("HEIC", heic)] {
            assert_eq!(film_in(&file).map(|r| &file[r]), Some(&f[..]), "{who}");
            for n in 0..file.len() { let _ = film_in(&file[..n]); let mut b = file.clone(); b[n] = 0xff; let _ = film_in(&b); }
        }
        // what says it has a film and has none is a picture
        assert!(film_in(&google(f.len())).is_none());
        assert!(film_in(&[&google(f.len() - 3)[..], &f].concat()).is_none());
        assert!(film_in(&JPEG).is_none() && film_in(&f).is_none());
    }

    #[test]
    fn a_film_goes_to_its_own_picture_and_to_no_other() {
        let one = |n: u8, name: &'static str, taken: i64, edited: bool| One { id: [n; 32], name, taken, edited };
        let film = one(9, "IMG_0001.MOV", 1000, false);
        let (own, made) = (one(1, "IMG_0001.HEIC", 1001, false), one(2, "IMG_E0001.JPG", 1001, true));
        assert_eq!(belongs(&film, &[made, own]), Some([1; 32]));
        assert_eq!(belongs(&film, &[made]), Some([2; 32]));
        // the same mark in a photo of another day, or of another hour and name
        assert_eq!(belongs(&film, &[one(3, "IMG_0001.HEIC", 1000 + 86_400, false)]), None);
        assert_eq!(belongs(&film, &[one(3, "other.jpg", 1000 + 3600, false)]), None);
        // one of them said no zone: two hours apart to the second, and one name
        assert_eq!(belongs(&film, &[one(3, "a/IMG_0001.heic", 1000 + 7201, false)]), Some([3; 32]));
        assert_eq!(belongs(&film, &[]), None);
    }
}
