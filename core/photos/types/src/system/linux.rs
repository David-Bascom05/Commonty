//! Linux has no decoder of its own. Where the person has ffmpeg, it decodes
//! the HEVC alone, contained as every conversion is (commonty-storage-ffmpeg):
//! the boxes are read here, so any ffmpeg does, and a photo's tiles are put
//! together here.
use crate::heic::Rgb;
use crate::heif::{self, Heif, Said};
use commonty_storage_ffmpeg::still;
use std::time::Duration;

const MOST_TILES: usize = 4096;
// one tile may be named for every place
const MOST_STREAM: usize = 256 << 20;
const LONGEST: Duration = Duration::from_secs(60);

pub(crate) fn picture(_: &[u8], heif: &Heif, size: (u32, u32)) -> Result<Rgb, String> {
    if !still::available() { return Err("a HEIC photo: this computer needs ffmpeg to show it".into()); }
    by(heif, size, true)
}

fn by(heif: &Heif, (w, h): (u32, u32), contained: bool) -> Result<Rgb, String> {
    let id = heif.primary;
    let (tiles, across, down) = match &heif.kind(id) {
        b"grid" => {
            let (across, down, gw, gh) = heif.data(id).and_then(|d| heif::grid(&d)).ok_or("tiles that cannot be read")?;
            if (gw, gh) != (w, h) { return Err("a picture that is not the size it says".into()); }
            (heif.made_of(id), across, down)
        }
        _ => (&[id][..], 1, 1),
    };
    if tiles.is_empty() || tiles.len() > MOST_TILES || tiles.len() != across as usize * down as usize { return Err("tiles that are not all there".into()); }
    let (tw, th) = heif.size(tiles[0]).ok_or("a tile that does not say its size")?;
    // the part past the picture is less than a tile
    let covers = |tile: u32, n: u32, all: u32| { let (tile, n, all) = (u64::from(tile), u64::from(n), u64::from(all)); (tile * (n - 1) + 1..=tile * n).contains(&all) };
    if !covers(tw, across, w) || !covers(th, down, h) || tiles.iter().any(|t| heif.size(*t) != Some((tw, th))) { return Err("tiles that do not cover their picture".into()); }

    let mut stream = Vec::new();
    for t in tiles {
        coded(heif, *t, &mut stream).ok_or("a picture that is not HEVC")?;
        if stream.len() > MOST_STREAM { return Err("a picture too large to show".into()); }
    }
    let (tw, th, w, h) = (tw as usize, th as usize, w as usize, h as usize);
    let matrix = heif.said(id).iter().chain(heif.said(tiles[0])).find_map(|s| if let Said::Codes(_, _, m, full) = s { Some((*m, *full)) } else { None });
    let bytes = still::hevc(stream, matrix, tw * th * 6 * tiles.len(), contained, LONGEST).ok_or("a HEIC photo ffmpeg cannot read")?;

    let mut numbers = vec![0u16; w * h * 3];
    let row = tw * 6;
    for (i, tile) in bytes.chunks_exact(row * th).enumerate() {
        let (x, y) = (i % across as usize * tw, i / across as usize * th);
        let wide = tw.min(w - x) * 3;
        for (l, line) in tile.chunks_exact(row).enumerate().take(h - y) {
            for (to, from) in numbers[((y + l) * w + x) * 3..][..wide].iter_mut().zip(line.chunks_exact(2)) { *to = u16::from_le_bytes([from[0], from[1]]); }
        }
    }
    Ok(Rgb { numbers, space: None })
}

// a picture as a stream of its own: what its decoder is set by (`hvcC`), then
// its parts, each after the mark a stream has between them
fn coded(heif: &Heif, id: u32, out: &mut Vec<u8>) -> Option<()> {
    if &heif.kind(id) != b"hvc1" { return None; }
    let set = heif.said(id).iter().find_map(|s| if let Said::Decoder(d) = s { Some(*d) } else { None })?;
    let length = usize::from(set.get(21)? & 3) + 1;
    fn part<'a>(b: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
        let (n, rest) = b.split_at_checked(length)?;
        let n = n.iter().fold(0usize, |a, b| a << 8 | usize::from(*b));
        let (part, rest) = rest.split_at_checked(n)?;
        *b = rest;
        Some(part)
    }
    let mut add = |p: &[u8]| { out.extend([0, 0, 0, 1]); out.extend(p); };
    let mut lists = set.get(23..)?;
    for _ in 0..set[22] {
        let (head, rest) = lists.split_at_checked(3)?;
        lists = rest;
        for _ in 0..u16::from_be_bytes([head[1], head[2]]) { add(part(&mut lists, 2)?); }
    }
    let data = heif.data(id)?;
    let mut data = &data[..];
    while !data.is_empty() { add(part(&mut data, length)?); }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open::Photo;

    fn opened(file: &[u8]) -> Result<Photo, String> { crate::heic::decoded_by(file, None, |_, heif, size| by(heif, size, false)) }

    // the six patches of libheif's files, each a third wide and half high
    const PATCHES: [[f32; 3]; 6] = [[255.0, 255.0, 255.0], [200.0, 40.0, 30.0], [30.0, 160.0, 60.0], [40.0, 60.0, 200.0], [0.0, 0.0, 0.0], [230.0, 200.0, 40.0]];

    #[test]
    fn a_heic_is_read_as_it_was_written() {
        for (name, file, size) in [
            ("one picture, Display P3, 10 bits", &include_bytes!("../../tests/files/p3.heic")[..], (48, 32)),
            ("tiles", include_bytes!("../../tests/files/tiles.heic"), (240, 128)),
        ] {
            let p = opened(file).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(p.size(), size, "{name}");
            let space = if name == "tiles" { crate::Space::Srgb } else { crate::Space::DisplayP3 };
            assert_eq!(p.space(), space, "{name}");
            let own = image_of(&p, space);
            for (i, want) in PATCHES.iter().enumerate() {
                let (x, y) = (size.0 as usize * (i % 3 * 2 + 1) / 6, size.1 as usize * (i / 3 * 2 + 1) / 4);
                let at = &own[(y * size.0 as usize + x) * 3..][..3];
                assert!(at.iter().zip(want).all(|(a, b)| (f32::from(*a) - b).abs() < 6.0), "{name}, patch {i}: {at:?} and not {want:?}");
            }
        }
        // EXIF says it is turned, its boxes do not
        assert_eq!(opened(include_bytes!("../../tests/files/exif.heic")).unwrap().size(), (48, 32));
        // turned by its box
        let p = opened(include_bytes!("../../tests/files/turned.heic")).unwrap();
        assert_eq!(p.size(), (32, 48));
        let own = image_of(&p, crate::Space::Srgb);
        assert!(own[(8 * 32 + 24) * 3..][..3].iter().all(|v| *v > 245), "the white patch, top left in the file, is top right");
    }

    fn image_of(p: &Photo, space: crate::Space) -> Vec<u8> {
        let png = crate::write(&p.light(), space, crate::Format::Png).unwrap();
        image::load_from_memory(&png).unwrap().into_rgb8().into_raw()
    }

    // Threat: what is handed to ffmpeg is made of the file's own lengths
    // (apple.heic is made by hand as an iPhone's is: the top quarter as bright
    // as it says, the next at half of its numbers, the rest no brighter)
    #[test]
    fn an_iphones_brighter_part_is_read_and_turned_with_its_photo() {
        if !still::available() { eprintln!("no ffmpeg here"); return; }
        let file = include_bytes!("../../tests/files/apple.heic");
        let read = |f: &[u8]| crate::apple::heic_by(f, |_, heif, size| by(heif, size, false)).unwrap();
        let g = read(file);
        let near = |g: &crate::Gain, x: usize, y: usize, want: f32| { let s = g.stops[y * 32 + x]; assert!((s[0] - want).abs() < 0.03 && s[0] == s[2], "{x} {y}: {s:?} and not {want}"); };
        assert_eq!((g.width, g.height), (32, 32));
        for (y, want) in [(3, 1.8), (12, 0.72), (24, 0.0)] { near(&g, 10, y, want); }
        // a quarter turn against the clock, said of both and of the photo alone
        let mut turned = file.to_vec();
        let at = turned.windows(4).position(|w| w == b"irot").unwrap() + 4;
        turned[at] = 1;
        let mut alone = turned.clone();
        let at = alone.windows(4).position(|w| w == [0x85, 6, 0x87, 0x84]).unwrap() + 3;
        alone[at] = 0;
        for f in [turned, alone] { let g = read(&f); for (x, want) in [(3, 1.8), (12, 0.72), (24, 0.0)] { near(&g, x, 10, want); } }
    }

    #[test]
    fn a_damaged_heic_makes_no_stream_or_a_bounded_one() {
        let file = include_bytes!("../../tests/files/tiles.heic");
        let mut seed = 7u64;
        for _ in 0..20_000 {
            let mut f = file.to_vec();
            for _ in 0..3 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let at = (seed >> 33) as usize % f.len();
                f[at] = (seed >> 24) as u8;
            }
            let Some(heif) = heif::read(&f) else { continue };
            let mut out = Vec::new();
            for id in heif.made_of(heif.primary) { let _ = coded(&heif, *id, &mut out); }
            assert!(out.len() < 64 << 20);
        }
    }
}
