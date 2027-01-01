//! HEIC: HEVC pictures in the box file AVIF is as well (heif.rs). HEVC is
//! under patents, so nothing here decodes it: the system does, which has paid
//! for it, or on Linux the ffmpeg the person has (system/). All are asked for
//! one thing, the picture as it lies in the file, in red, green and blue of 16
//! bits. Its turn, mirror, crop and colours are read here, the same everywhere.
use crate::heif::{self, Heif, Said as Word};
use crate::open::{Photo, Samples};
use crate::profile::{Reading, Said, Space};
use crate::{system, MOST_PIXELS};

pub(crate) struct Rgb {
    pub numbers: Vec<u16>,
    /// The space they are in, where the system made them so; else the file's own
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub space: Option<Space>,
}

pub(crate) fn decoded(file: &[u8]) -> Result<Photo, String> { decoded_by(file, None, system::picture) }

/// `turned`: as EXIF would say it, where that is not the file's to say
pub(crate) fn decoded_by(file: &[u8], turned: Option<u16>, by: impl FnOnce(&[u8], &Heif, (u32, u32)) -> Result<Rgb, String>) -> Result<Photo, String> {
    let heif = heif::read(file).ok_or("a file whose boxes cannot be read")?;
    let id = heif.primary;
    let (w, h) = heif.size(id).filter(|(w, h)| *w > 0 && *h > 0).ok_or("a picture that does not say its size")?;
    if u64::from(w) * u64::from(h) > MOST_PIXELS { return Err("a picture too large to show".into()); }
    let made = by(file, &heif, (w, h))?;
    let (row, high) = (w as usize * 3, h as usize);
    if made.numbers.len() != row * high { return Err("a picture that is not the size it says".into()); }

    let said = heif.said(id);
    let codes = said.iter().find_map(|s| if let Word::Codes(p, t, ..) = s { Some((*p, *t)) } else { None });
    let icc = said.iter().find_map(|s| if let Word::Icc(i) = s { Some(*i) } else { None });
    let reading = match (made.space, icc, codes) {
        (Some(space), ..) => Some(Reading::of_space(space)),
        (_, Some(icc), _) => Reading::of_icc(icc, false),
        (_, _, Some((p, t))) => Reading::of_codes(p, t),
        _ => None,
    };
    let word = match &reading { _ if icc.is_none() && codes.is_none() => Said::Nothing, None => Said::Unreadable, Some(_) => Said::Profile };
    let reading = reading.unwrap_or_else(|| Reading::of_space(Space::Srgb));

    let (left, top, width, height) = heif.part(id, w, h).unwrap_or((0, 0, w, h));
    let numbers = if (width, height) == (w, h) { made.numbers } else {
        made.numbers.chunks_exact(row).skip(top as usize).take(height as usize).flat_map(|l| &l[left as usize * 3..][..width as usize * 3]).copied().collect()
    };
    Ok(Photo::new((width, height), turned.unwrap_or_else(|| heif.turned(id)), Samples::Sixteen(numbers), reading, word))
}

/// A copy of the file whose picture is another of those in it: each system is
/// asked for the first one only
pub(crate) fn with_first(file: &[u8], id: u32) -> Option<Vec<u8>> {
    let inside = |from: std::ops::Range<usize>, name: &[u8; 4]| boxes(file, from).into_iter().find(|b| &b.0 == name).map(|b| b.1);
    let meta = inside(0..file.len(), b"meta")?;
    let at = inside((meta.start + 4).min(meta.end)..meta.end, b"pitm")?;
    let (from, id) = (at.start + 4, id.to_be_bytes());
    let id = match file.get(at.start)? { 0 => id.strip_prefix(&[0, 0])?, _ => &id[..] };
    if from + id.len() > at.end { return None; }
    let mut out = file.to_vec();
    out[from..from + id.len()].copy_from_slice(id);
    Some(out)
}

/// A copy of the file that says nothing of turning, mirroring or cropping:
/// systems differ in which of them they do by themselves, and whether EXIF is
/// heard as well, so each is given a picture with nothing to do.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn plain(file: &[u8], size: (u32, u32)) -> Vec<u8> {
    let mut out = file.to_vec();
    let inside = |from: std::ops::Range<usize>, name: &[u8; 4], skip: usize| boxes(file, from).into_iter().find(|b| &b.0 == name).map_or(0..0, |b| (b.1.start + skip).min(b.1.end)..b.1.end);
    let meta = inside(0..file.len(), b"meta", 4);
    for (name, at) in boxes(file, inside(inside(meta.clone(), b"iprp", 0), b"ipco", 0)) {
        match &name {
            // no quarter turn. A mirror has no number for none, but is as long
            b"irot" | b"imir" if at.len() == 1 => {
                out[at.start - 4..at.start].copy_from_slice(b"irot");
                out[at.start] = 0;
            }
            b"clap" if at.len() == 32 => for (i, n) in [size.0, 1, size.1, 1, 0, 1, 0, 1].into_iter().enumerate() {
                out[at.start + i * 4..][..4].copy_from_slice(&n.to_be_bytes());
            },
            _ => {}
        }
    }
    // the kind of each thing in the file, EXIF's renamed
    let list = inside(meta, b"iinf", 0);
    let skip = if file.get(list.start) == Some(&0) { 6 } else { 8 };
    for (name, at) in boxes(file, (list.start + skip).min(list.end)..list.end) {
        let kind = at.start + if file.get(at.start) == Some(&3) { 10 } else { 8 };
        if &name == b"infe" && kind + 4 <= at.end && &out[kind..kind + 4] == b"Exif" { out[kind..kind + 4].copy_from_slice(b"none"); }
    }
    out
}

// a number of 16 bits with a point in it (IEEE 754), as one of 32
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn half(v: u16) -> f32 {
    let (sign, power, rest) = (if v >> 15 == 1 { -1.0 } else { 1.0 }, i32::from(v >> 10 & 31), f32::from(v & 0x3ff));
    sign * match power {
        0 => rest * 2f32.powi(-24),
        // none, or without end: nothing a picture has
        31 => 0.0,
        _ => (1.0 + rest / 1024.0) * 2f32.powi(power - 15),
    }
}

// the boxes side by side in a part of the file: each one's name and its inside
fn boxes(file: &[u8], within: std::ops::Range<usize>) -> Vec<([u8; 4], std::ops::Range<usize>)> {
    let (mut at, mut out) = (within.start, Vec::new());
    while at + 8 <= within.end && out.len() < 65_536 {
        let n = |a: usize, len: usize| file[a..a + len].iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
        let (head, size) = match n(at, 4) {
            0 => (8, (within.end - at) as u64),
            1 if at + 16 <= within.end => (16, n(at + 8, 8)),
            size => (8, size),
        };
        let Some(end) = usize::try_from(size).ok().filter(|s| *s >= head).and_then(|s| at.checked_add(s)).filter(|e| *e <= within.end) else { break };
        out.push(([file[at + 4], file[at + 5], file[at + 6], file[at + 7]], at + head..end));
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // AVIF is the same boxes, and is decoded here: turned, mirrored, and cut
    #[test]
    fn a_plain_copy_lies_as_its_file_does() {
        for (file, was, plainly) in [(&include_bytes!("../tests/files/alpha.avif")[..], (32, 48), (48, 32)), (include_bytes!("../tests/files/clip.avif"), (32, 16), (48, 32))] {
            assert_eq!(crate::open(file).unwrap().size(), was);
            let copy = plain(file, (48, 32));
            assert_eq!(copy.len(), file.len());
            let p = crate::open(&copy).unwrap();
            assert_eq!(p.size(), plainly);
            let white = p.light().pixels[..3].to_vec();
            assert!(white.iter().all(|v| *v > 0.97), "the white patch is at the top left again: {white:?}");
        }
    }

    #[test]
    fn a_plain_copy_has_no_exif() {
        let heic = include_bytes!("../tests/files/exif.heic");
        let has = |f: &[u8]| f.windows(4).filter(|w| w == b"Exif").count();
        assert_eq!((has(heic), has(&plain(heic, (48, 32)))), (1, 0));
        // and a damaged file is copied, never read past its end
        for end in 0..heic.len() { assert_eq!(plain(&heic[..end], (48, 32)).len(), end); }
    }

    #[test]
    fn a_number_of_sixteen_bits_with_a_point() {
        for (v, want) in [(0, 0.0), (0x3c00, 1.0), (0x3800, 0.5), (0x3555, 0.333_251_95), (0xc000, -2.0), (0x0001, 5.960_464_5e-8), (0x7bff, 65504.0), (0x7e00, 0.0)] { assert_eq!(half(v), want, "{v:x}"); }
    }

    // Threat: a decoder's picture of another size than the file says
    #[test]
    fn a_picture_of_another_size_is_refused() {
        let heic = include_bytes!("../tests/files/p3.heic");
        let by = |more: isize| decoded_by(heic, None, |_, _, (w, h)| Ok(Rgb { numbers: vec![0; ((w * h * 3) as isize + more) as usize], space: None }));
        assert_eq!(by(0).unwrap().size(), (48, 32));
        assert!(by(-3).is_err() && by(3).is_err());
        let mut large = heic.to_vec();
        let at = large.windows(4).position(|w| w == b"ispe").unwrap() + 8;
        large[at..at + 8].copy_from_slice(&[0, 0, 0x4e, 0x21, 0, 0, 0x27, 0x11]);
        assert_eq!(decoded_by(&large, None, |_, _, _| panic!("the system is not asked")).err().as_deref(), Some("a picture too large to show"));
    }
}
