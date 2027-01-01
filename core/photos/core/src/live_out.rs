//! What goes out of a Live Photo or motion photo (docs/design/photos-live.md):
//! the picture with no film in it, the film with no sound in it. Written here,
//! no byte encoded anew. What is left out is written over or not there at all,
//! never only unlisted; where that can't be made sure, there is nothing.
use crate::live;
use std::ops::Range;

/// The picture alone. None where its file may still hold a film.
pub fn still(file: &[u8]) -> Option<Vec<u8>> {
    let Some(film) = live::film_in(file) else { return (!film_like(file)).then(|| file.to_vec()) };
    let out = if file.get(4..8) == Some(b"ftyp") {
        // HEIC: its box is made an empty one of the same size, as the places
        // of all else count from the file's beginning
        let mut out = file.to_vec();
        let head = (film.start.checked_sub(16)?..film.start).rev().find(|&i| file.get(i + 4..i + 8) == Some(b"mpvd"))?;
        out[head + 4..head + 8].copy_from_slice(b"free");
        out[film].fill(0);
        out
    } else {
        // JPEG: what is behind the picture goes, and the words that say a film
        // is there. Google keeps the picture's brighter parts before the film
        let end = jpeg_end(file)?;
        if film.start < end { return None; }
        let mut out = file[..if live::samsung(file).is_some() { end } else { film.start }].to_vec();
        for word in ["MotionPhoto", "MicroVideo", "MotionPhoto_Data"] { blank(&mut out, word.as_bytes()); }
        out
    };
    // looked at again as anyone else would
    (live::film_in(&out).is_none() && !film_like(&out)).then_some(out)
}

// what every film has, wherever in the file it may lie: 108 bytes are the least of it
fn film_like(b: &[u8]) -> bool { b.windows(8).any(|w| w[4..] == *b"moov" && u32::from_be_bytes([w[0], w[1], w[2], w[3]]) >= 108) }

// in XMP alone, which is words: the same length, and no name anyone knows
fn blank(b: &mut [u8], word: &[u8]) {
    let Some(xmp) = b.windows(28).position(|w| w == b"http://ns.adobe.com/xap/1.0/") else { return };
    let end = b[xmp..].windows(2).position(|w| w == [0xff, 0xda]).map_or(b.len(), |n| xmp + n);
    let mut at = xmp;
    while let Some(n) = b[at..end].windows(word.len()).position(|w| w == word) {
        b[at + n..at + n + word.len()].fill(b'x');
        at += n + word.len();
    }
}

// just behind a JPEG's end mark, found by its parts and not by the last one in the file
fn jpeg_end(b: &[u8]) -> Option<usize> {
    let mut at = 2;
    loop {
        if *b.get(at)? != 0xff { return None; }
        match *b.get(at + 1)? {
            0xff => at += 1,
            0xd9 => return Some(at + 2),
            0x01 | 0xd0..=0xd7 => at += 2,
            kind => {
                at += 2 + usize::from(u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]));
                // the picture's own data, where a mark is never 0 nor a restart
                if kind == 0xda { at += b.get(at..)?.windows(2).position(|w| w[0] == 0xff && !matches!(w[1], 0 | 0xff | 0xd0..=0xd7))?; }
            }
        }
    }
}

// one of an MP4's boxes: its kind, all of it, its body
type Part = ([u8; 4], Range<usize>, Range<usize>);
// those inside `of`
fn boxes(b: &[u8], of: Range<usize>) -> Option<Vec<Part>> {
    let (mut at, mut out) = (of.start, Vec::new());
    while at < of.end {
        let h = b.get(at..at + 8).filter(|_| at + 8 <= of.end)?;
        let small = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        let (head, n) = match small { 0 => (8, of.end - at), 1 => (16, usize::try_from(u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?)).ok()?), n => (8, n) };
        let end = at.checked_add(n).filter(|e| n >= head && *e <= of.end)?;
        out.push(([h[4], h[5], h[6], h[7]], at..end, at + head..end));
        if out.len() > 4096 { return None; }
        at = end;
    }
    Some(out)
}

/// The film without its sound: each track that is not its picture is made an
/// empty box and its bytes are written over. The file stays as long as it was,
/// so nothing else moves. None where a part of it is not understood.
pub fn silent(film: &[u8]) -> Option<Vec<u8>> {
    let top = boxes(film, 0..film.len())?;
    // pieces of their own (a fragmented film) would have to be read each
    if top.iter().any(|(k, ..)| k == b"moof") { return None; }
    let moov = top.iter().find(|(k, ..)| k == b"moov")?.2.clone();
    let mut out = film.to_vec();
    let (mut kept, mut gone, mut pictures) = (Vec::new(), Vec::new(), 0);
    for (kind, whole, body) in boxes(film, moov)? {
        if &kind != b"trak" { continue; }
        let mdia = child(film, body, b"mdia")?;
        let what = film.get(child(film, mdia.clone(), b"hdlr")?).and_then(|h| h.get(8..12))?;
        let stbl = child(film, child(film, mdia, b"minf")?, b"stbl")?;
        let runs = samples(film, stbl)?;
        if what == b"vide" { pictures += 1; kept.extend(runs); } else { gone.push(whole); for r in &runs { out.get_mut(r.clone())?.fill(0); } }
    }
    if pictures == 0 { return None; }
    // never a byte of the picture written over, should the lists overlap
    for r in kept { if out.get(r.clone())? != film.get(r)? { return None; } }
    for g in gone {
        let wide = film.get(g.start..g.start + 4)? == [0, 0, 0, 1];
        out[g.start + 4..g.start + 8].copy_from_slice(b"free");
        out[g.start + if wide { 16 } else { 8 }..g.end].fill(0);
    }
    Some(out)
}

fn child(b: &[u8], of: Range<usize>, kind: &[u8; 4]) -> Option<Range<usize>> { boxes(b, of)?.into_iter().find(|(k, ..)| k == kind).map(|(.., body)| body) }

// where a track's pieces lie in the file
fn samples(b: &[u8], stbl: Range<usize>) -> Option<Vec<Range<usize>>> {
    let list = boxes(b, stbl)?;
    let of = |k: &[u8; 4]| list.iter().find(|(x, ..)| x == k).and_then(|(.., r)| b.get(r.clone()));
    let n32 = |t: &[u8], at: usize| t.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize);
    let (stsc, stsz) = (of(b"stsc")?, of(b"stsz")?);
    let chunks: Vec<usize> = if let Some(t) = of(b"stco") {
        (0..n32(t, 4)?).map(|i| n32(t, 8 + i * 4)).collect::<Option<_>>()?
    } else {
        let t = of(b"co64")?;
        (0..n32(t, 4)?).map(|i| usize::try_from(u64::from_be_bytes(t.get(8 + i * 8..16 + i * 8)?.try_into().ok()?)).ok()).collect::<Option<_>>()?
    };
    let (each, count, runs) = (n32(stsz, 4)?, n32(stsz, 8)?, n32(stsc, 4)?);
    let (mut sample, mut run, mut out) = (0usize, 0usize, Vec::new());
    for (i, from) in chunks.into_iter().enumerate() {
        while run + 1 < runs && n32(stsc, 8 + (run + 1) * 12)? <= i + 1 { run += 1; }
        let (mut len, in_it) = (0usize, n32(stsc, 8 + run * 12 + 4)?);
        for _ in 0..in_it.min(count.checked_sub(sample)?) {
            len = len.checked_add(if each > 0 { each } else { n32(stsz, 12 + sample * 4)? })?;
            sample += 1;
        }
        let end = from.checked_add(len).filter(|e| *e <= b.len())?;
        out.push(from..end);
    }
    (sample == count).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::samples::{atom, film};

    const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
    // a JPEG whose data has an end mark in a thumbnail before its own
    fn jpeg(xmp: &str) -> Vec<u8> {
        let x = [b"http://ns.adobe.com/xap/1.0/\0", xmp.as_bytes()].concat();
        [&[0xff, 0xd8, 0xff, 0xe1][..], &(x.len() as u16 + 2).to_be_bytes(), &x, &[0xff, 0xe2, 0, 6, 0xff, 0xd9, 1, 2], &[0xff, 0xda, 0, 2, 1, 0xff, 0, 2, 0xff, 0xd0, 3, 0xff, 0xd9]].concat()
    }

    #[test]
    fn a_still_that_goes_out_has_no_film_in_it() {
        let f = film(MARK, false);
        let has = |b: &[u8]| b.windows(40).any(|w| w == [7u8; 40]) || b.windows(36).any(|w| w == MARK.as_bytes());
        let said = format!("<x GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/>", f.len());
        let google = [&jpeg(&said)[..], &f].concat();
        let samsung = {
            let part = [&[0, 0, 0x30, 0x0a][..], &16u32.to_le_bytes(), b"MotionPhoto_Data", &f].concat();
            let list = [&b"SEFH"[..], &106u32.to_le_bytes(), &1u32.to_le_bytes(), &[0, 0, 0x30, 0x0a], &(part.len() as u32).to_le_bytes(), &(part.len() as u32).to_le_bytes()].concat();
            [&jpeg("")[..], &part, &list, &(list.len() as u32).to_le_bytes(), b"SEFT"].concat()
        };
        let heic = [atom(b"ftyp", b"heic\0\0\0\0"), atom(b"mpvd", &f), atom(b"mdat", &[1; 9])].concat();
        for (who, file, len) in [("Google", &google, jpeg(&said).len()), ("Samsung", &samsung, jpeg("").len()), ("HEIC", &heic, heic.len())] {
            assert!(has(file) && live::film_in(file).is_some(), "{who}");
            let out = still(file).unwrap_or_else(|| panic!("{who}"));
            assert!(!has(&out) && live::film_in(&out).is_none() && out.len() == len, "{who}");
        }
        assert!(!still(&google).unwrap().windows(10).any(|w| w == b"MicroVideo"));
        // what lies between the picture and its film stays
        let hdr = format!("<x GCamera:MicroVideoOffset=\"{}\"/>", f.len());
        let out = still(&[&jpeg(&hdr)[..], b"brighter", &f].concat()).unwrap();
        assert!(out.ends_with(b"brighter"));
        // a picture with none is itself; one that says it has a film that is not found does not go
        assert_eq!(still(&jpeg("")), Some(jpeg("")));
        assert_eq!(still(&[&jpeg(&said)[..], &f[..f.len() - 5]].concat()), None);
    }

    // a film of a picture and a sound, their pieces by turns
    fn spoken() -> Vec<u8> {
        let head = atom(b"ftyp", b"isom\0\0\0\0");
        let data = [&[1u8; 10][..], &[2; 4], &[2; 6], &[1; 7], &[2; 5]].concat();
        let at = head.len() as u32 + 8;
        let track = |kind: &[u8; 4], sizes: &[u32], runs: &[[u32; 3]], chunks: &[u32]| {
            let words = |w: &[u32]| w.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
            let stbl = atom(b"stbl", &[atom(b"stsc", &[words(&[0, runs.len() as u32]), words(&runs.concat())].concat()), atom(b"stsz", &[words(&[0, 0, sizes.len() as u32]), words(sizes)].concat()), atom(b"stco", &[words(&[0, chunks.len() as u32]), words(chunks)].concat())].concat());
            atom(b"trak", &atom(b"mdia", &[atom(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat()), atom(b"minf", &stbl)].concat()))
        };
        let moov = atom(b"moov", &[track(b"vide", &[10, 7], &[[1, 1, 1]], &[at, at + 20]), track(b"soun", &[4, 6, 5], &[[1, 2, 1], [2, 1, 1]], &[at + 10, at + 27])].concat());
        [head, atom(b"mdat", &data), moov].concat()
    }

    #[test]
    fn a_film_sent_without_sound_has_none_in_it() {
        let f = spoken();
        let out = silent(&f).unwrap();
        let at = 24;
        assert_eq!(&out[at..at + 32], [&[1u8; 10][..], &[0; 10], &[1; 7], &[0; 5]].concat());
        assert!(out.len() == f.len() && !out.windows(4).any(|w| w == b"soun") && out.windows(4).any(|w| w == b"vide"));
        assert_eq!(silent(&out), Some(out.clone()));
        // cut or changed anywhere it gives a film of the same length, or none, and never stops
        for n in 0..f.len() { let _ = silent(&f[..n]); for v in [0, 0x7f, 0xff] { let mut g = f.clone(); g[n] = v; assert!(silent(&g).is_none_or(|o| o.len() == g.len())); } }
        assert_eq!(silent(&[&f[..], &atom(b"moof", &[0; 8])].concat()), None);
        assert_eq!(silent(b"no film"), None);
    }
}
