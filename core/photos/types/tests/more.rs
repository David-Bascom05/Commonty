//! TIFF and JPEG XL. The files in `files/` are six patches of colour, 48 by
//! 32, written by libtiff 4.7.2 and libjxl 0.13.0.
mod common;
use common::*;
use commonty_photos_types::{open, write, Format, Light, Said, Space};
use image::{Rgb, RgbImage};

const PATCHES: [[u8; 3]; 6] = [[255, 255, 255], [200, 40, 30], [30, 160, 60], [40, 60, 200], [0, 0, 0], [230, 200, 40]];
fn patch(i: u32) -> [u8; 3] { PATCHES[i as usize] }
fn at(l: &Light, x: u32, y: u32) -> [f32; 3] { let p = (y * l.width + x) as usize * 3; [l.pixels[p], l.pixels[p + 1], l.pixels[p + 2]] }
fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool { (0..3).all(|i| (a[i] - b[i]).abs() <= by) }
// the same colours as a PNG of this crate's own tests says they are
fn as_png(space: Option<Space>) -> Light {
    open(&png(RgbImage::from_fn(48, 32, |x, y| Rgb(patch(x / 16 + y / 16 * 3))), space.map(|s| s.icc().unwrap()))).unwrap().light()
}
fn same(name: &str, l: &Light, want: &Light, by: f32) {
    assert_eq!((l.width, l.height), (want.width, want.height), "{name}");
    for i in 0..6 { let (x, y) = (i % 3 * 16 + 8, i / 3 * 16 + 8); assert!(near(at(l, x, y), at(want, x, y), by), "{name}, patch {i}: {:?} and not {:?}", at(l, x, y), at(want, x, y)); }
}

#[test]
fn tiffs_of_another_program_are_read() {
    for (name, file, by) in [
        ("tiles of 16 bits, deflated", &include_bytes!("files/zip16-tiles.tif")[..], 1e-4),
        ("a plane for each colour, packed bits", include_bytes!("files/planes.tif"), 1e-4),
        ("JPEG inside", include_bytes!("files/jpeg.tif"), 0.02),
        ("the newer kind, for large files", include_bytes!("files/big.tif"), 1e-4),
    ] {
        same(name, &open(file).unwrap().light(), &as_png(None), by);
    }
    // LZW, and a tag that says to turn it
    let turned = open(include_bytes!("files/lzw.tif")).unwrap();
    assert_eq!(turned.size(), (32, 48));
    assert!(near(at(&turned.light(), 24, 8), [1.0; 3], 1e-4));
}

#[test]
fn a_tiff_of_few_bits_or_a_palette_is_read() {
    // black and white, ten pixels in two bytes, and where 1 is black
    for (photometric, first) in [(1, 1.0), (0, 0.0)] {
        let l = open(&tiff(&sized(10, 2, 1, photometric, 1), &[0x80, 0x40, 0x80, 0x40])).unwrap().light();
        for (x, v) in [(0, first), (1, 1.0 - first), (8, 1.0 - first), (9, first)] { assert!(near(at(&l, x, 1), [v; 3], 1e-4), "{photometric} {x}"); }
    }
    // four bits, each a place among 16 colours: the third is half red
    let mut map = vec![0; 48];
    map[2] = 0x8080;
    map[16 + 5] = 0xffff;
    let mut tags = sized(3, 1, 4, 3, 1);
    tags.push((320, 3, map));
    let l = open(&tiff(&tags, &[0x25, 0x20])).unwrap().light();
    let red = open(&png(RgbImage::from_pixel(1, 1, Rgb([128, 0, 0])), None)).unwrap().light();
    let green = open(&png(RgbImage::from_pixel(1, 1, Rgb([0, 255, 0])), None)).unwrap().light();
    for (x, want) in [(0, &red), (1, &green), (2, &red)] { assert!(near(at(&l, x, 0), at(want, 0, 0), 1e-4), "{x}"); }
}

#[test]
fn a_tiff_of_floats_is_light_and_keeps_what_is_brighter_than_white() {
    let mut tags = sized(3, 1, 32, 2, 3);
    tags.push((339, 3, vec![3; 3]));
    let data: Vec<u8> = [0.18f32, 0.18, 0.18, 1.0, 1.0, 1.0, 6.5, 6.5, 6.5].iter().flat_map(|v| v.to_le_bytes()).collect();
    let l = open(&tiff(&tags, &data)).unwrap().light();
    for (x, v) in [(0, 0.18), (1, 1.0), (2, 6.5)] { assert!(near(at(&l, x, 0), [v; 3], 2e-3), "{:?}", at(&l, x, 0)); }
}

#[test]
fn a_see_through_tiff_lies_on_white() {
    // half red and half there: weakened already (1), or not (2)
    for (extra, v) in [(2, 0.75), (1, 1.0)] {
        let mut tags = sized(1, 1, 16, 2, 4);
        tags.push((338, 3, vec![extra]));
        let l = open(&tiff(&tags, &[0, 0x80, 0, 0, 0, 0, 0, 0x80])).unwrap();
        let back = l.srgb();
        assert!((f32::from(back[0]) / 255.0 - v).abs() < 0.01, "{extra}: {back:?}");
    }
}

// Threat: a file of a hundred bytes that names a picture of gigabytes
#[test]
fn a_size_past_the_limit_is_refused_before_it_is_read() {
    let large = tiff(&sized(20_001, 10_001, 8, 2, 3), &[0; 16]);
    assert_eq!(open(&large).err().as_deref(), Some("a picture too large to show"));
    // JPEG XL's header, its lowest bits first: 16,000 by 13,000
    let (mut bits, mut n, mut file) = (0u64, 0, vec![0xff, 0x0a]);
    for (value, len) in [(0u64, 1), (2, 2), (12_999, 18), (0, 3), (2, 2), (15_999, 18), (1, 1)] {
        bits |= value << n;
        n += len;
        while n >= 8 { file.push(bits as u8); bits >>= 8; n -= 8; }
    }
    file.push(bits as u8);
    file.extend([0; 64]);
    assert_eq!(open(&file).err().as_deref(), Some("a picture too large to show"));
    // AVIF's box of its size
    let mut file = include_bytes!("files/p444.avif").to_vec();
    let at = file.windows(4).position(|w| w == b"ispe").unwrap() + 8;
    file[at..at + 4].copy_from_slice(&20_001u32.to_be_bytes());
    file[at + 4..at + 8].copy_from_slice(&10_001u32.to_be_bytes());
    assert_eq!(open(&file).err().as_deref(), Some("a picture too large to show"));
}

#[test]
fn a_tiff_written_keeps_sixteen_bits_and_its_profile() {
    let light = Light { width: 1000, height: 2, pixels: (0..2000).flat_map(|i| [i as f32 / 2000.0, 0.5, 0.1]).collect() };
    for space in Space::ALL {
        let file = write(&light, space, Format::Tiff).unwrap();
        let back = open(&file).unwrap();
        assert_eq!((back.said(), back.space()), (Said::Profile, space));
        // what the space holds comes back closer than 8 bits could say
        for (a, b) in light.pixels.chunks(3).zip(back.light().pixels.chunks(3)).filter(|_| space == Space::Rec2020) {
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 2e-4), "{a:?} {b:?}");
        }
    }
}

#[test]
fn jpeg_xl_is_read_in_its_own_colours() {
    let lossless = open(include_bytes!("files/lossless.jxl")).unwrap();
    assert_eq!((lossless.size(), lossless.space()), ((48, 32), Space::Srgb));
    same("lossless", &lossless.light(), &as_png(None), 1e-4);
    let wide = open(include_bytes!("files/p3-lossy.jxl")).unwrap();
    assert_eq!((wide.said(), wide.space()), (Said::Profile, Space::DisplayP3));
    same("Display P3, lossy", &wide.light(), &as_png(Some(Space::DisplayP3)), 0.02);
}

#[test]
fn a_see_through_jpeg_xl_lies_on_white() {
    let l = open(include_bytes!("files/alpha.jxl")).unwrap().light();
    assert!(near(at(&l, 24, 8), at(&as_png(None), 24, 8), 1e-4));
    for x in [8, 24, 40] { assert!(near(at(&l, x, 24), [1.0; 3], 1e-4)); }
}

#[test]
fn a_grey_jpeg_xl_is_read() {
    let l = open(include_bytes!("files/grey.jxl")).unwrap().light();
    for (x, v) in [(8, 1.0), (24, 0.2159), (40, 0.0)] { assert!(near(at(&l, x, 8), [v; 3], 0.01), "{:?}", at(&l, x, 8)); }
}

// PQ's numbers are brightness: all of it is 10,000 candela, and white is 203
#[test]
fn a_jpeg_xl_brighter_than_white_keeps_it() {
    let l = open(include_bytes!("files/pq.jxl")).unwrap().light();
    assert!(near(at(&l, 8, 8), [10_000.0 / 203.0; 3], 0.3), "{:?}", at(&l, 8, 8));
    assert!(near(at(&l, 24, 24), [0.0; 3], 1e-4));
    // packed: its darker patches as the other's
    let packed = open(include_bytes!("files/pq-lossy.jxl")).unwrap().light();
    for (x, y) in [(8, 8), (24, 8), (40, 8), (8, 24), (40, 24)] {
        let (a, b) = (at(&packed, x, y), at(&l, x, y));
        assert!((0..3).all(|i| (a[i] - b[i]).abs() <= 0.02 + b.iter().fold(0.0, |m: f32, v| m.max(*v)) * 0.05), "{x} {y}: {a:?} and not {b:?}");
    }
}

// written by libavif 1.4.2
#[test]
fn avif_is_read_in_its_own_colours() {
    for (name, file, space, by) in [
        ("lossless, as red, green and blue", &include_bytes!("files/lossless.avif")[..], Space::Srgb, 1e-4),
        ("a colour for each pixel", include_bytes!("files/p444.avif"), Space::Srgb, 0.02),
        ("Display P3, a colour for every four", include_bytes!("files/p3-420.avif"), Space::DisplayP3, 0.04),
    ] {
        let p = open(file).unwrap();
        assert_eq!(p.space(), space, "{name}");
        same(name, &p.light(), &as_png(Some(space)), by);
    }
    // tiles: two beside each other
    let l = open(include_bytes!("files/grid.avif")).unwrap().light();
    assert_eq!((l.width, l.height), (256, 128));
    let want = as_png(None);
    for i in 0..6 { assert!(near(at(&l, i % 3 * 85 + 42, i / 3 * 64 + 32), at(&want, i % 3 * 16 + 8, i / 3 * 16 + 8), 0.02), "patch {i}"); }
}

#[test]
fn an_avif_brighter_than_white_and_a_grey_one_are_read() {
    let l = open(include_bytes!("files/pq422.avif")).unwrap().light();
    let want = open(include_bytes!("files/pq.jxl")).unwrap().light();
    assert!(near(at(&l, 8, 8), [10_000.0 / 203.0; 3], 0.5), "{:?}", at(&l, 8, 8));
    for (x, y) in [(24, 8), (40, 8), (8, 24)] {
        let (a, b) = (at(&l, x, y), at(&want, x, y));
        assert!((0..3).all(|i| (a[i] - b[i]).abs() <= 0.02 + b.iter().fold(0.0, |m: f32, v| m.max(*v)) * 0.1), "{x} {y}: {a:?} and not {b:?}");
    }
    let l = open(include_bytes!("files/grey.avif")).unwrap().light();
    let p = at(&l, 24, 8);
    assert!(near(p, [p[0]; 3], 1e-5) && (0.05..0.3).contains(&p[0]), "{p:?}");
}

// its turn, its mirror and the part of it that is shown are in its boxes
#[test]
fn an_avif_lies_as_its_boxes_say() {
    // see-through below its middle; a quarter against the clock, then mirrored
    // left to right: the top of the file is at the right
    let p = open(include_bytes!("files/alpha.avif")).unwrap();
    assert_eq!(p.size(), (32, 48));
    let (l, want) = (p.light(), as_png(None));
    for (y, from) in [(8, 40), (24, 24), (40, 8)] {
        assert!(near(at(&l, 24, y), at(&want, from, 8), 0.02), "{y}: {:?}", at(&l, 24, y));
        assert!(near(at(&l, 8, y), [1.0; 3], 0.02), "white where nothing is");
    }
    // the right two of the upper three, of a file with black at 16 and white at 235
    let l = open(include_bytes!("files/clip.avif")).unwrap().light();
    assert_eq!((l.width, l.height), (32, 16));
    for (x, i) in [(8, 24), (24, 40)] { assert!(near(at(&l, x, 8), at(&want, i, 8), 0.02), "{x}: {:?}", at(&l, x, 8)); }
}

// Threat: a few tiles said to be a picture of gigabytes, or many that are each
// far larger than their place in it
#[test]
fn tiles_are_as_large_as_their_picture() {
    let file = include_bytes!("files/grid.avif");
    // no larger box, 2 across, 1 down, 256 by 128
    let head = [0u8, 0, 0, 1, 1, 0, 0, 128];
    let at = file.windows(8).position(|w| w == head).unwrap();
    let with = |across: u8, down: u8, w: u16, h: u16| {
        let mut f = file.to_vec();
        (f[at + 2], f[at + 3]) = (down - 1, across - 1);
        f[at + 4..at + 6].copy_from_slice(&w.to_be_bytes());
        f[at + 6..at + 8].copy_from_slice(&h.to_be_bytes());
        open(&f).map(|p| p.size())
    };
    assert_eq!(with(2, 1, 256, 128), Ok((256, 128)));
    assert_eq!(with(2, 1, 200, 128), Ok((200, 128)), "the last tile may be cut");
    assert_eq!(with(2, 1, 60_000, 60_000), Err("a picture too large to show".into()));
    assert_eq!(with(2, 1, 10_000, 10_000), Err("tiles that do not cover their picture".into()));
    assert_eq!(with(2, 1, 100, 128), Err("tiles that do not cover their picture".into()), "the second is not in it");
    assert_eq!(with(2, 2, 256, 256), Err("tiles that are not all there".into()));
}

#[test]
fn an_avif_written_is_read_in_its_space() {
    // soft colours that every space holds, and sides that are not even
    let light = Light { width: 131, height: 67, pixels: (0..67 * 131).flat_map(|i| { let (x, y) = ((i % 131) as f32 / 131.0, (i / 131) as f32 / 67.0); [0.3 + 0.3 * x, 0.4 + 0.2 * y, 0.5 - 0.2 * x] }).collect() };
    for space in Space::ALL {
        let p = open(&write(&light, space, Format::Avif(90)).unwrap()).unwrap();
        assert_eq!((p.said(), p.space(), p.size()), (Said::Profile, space, (131, 67)));
        for (n, (a, b)) in p.light().pixels.iter().zip(&light.pixels).enumerate() { assert!((a - b).abs() < 0.01, "{space:?} {n}: {a} and not {b}"); }
    }
    let size = |q| write(&light, Space::Srgb, Format::Avif(q)).unwrap().len();
    assert!(size(95) > size(50));
    for (w, h) in [(1, 1), (2, 1), (1, 9), (17, 3)] {
        let l = Light { width: w, height: h, pixels: vec![0.5; (w * h * 3) as usize] };
        let p = open(&write(&l, Space::DisplayP3, Format::Avif(80)).unwrap()).unwrap();
        assert!(p.size() == (w, h) && near(at(&p.light(), 0, 0), [0.5; 3], 0.02), "{w} by {h}");
    }
}

// One colour fading into another, in the widest of a Mac's own spaces
#[test]
fn heic_is_written_where_the_system_does_it_and_refused_in_words_elsewhere() {
    let (w, h) = (120u32, 80u32);
    let pixels = (0..w * h).flat_map(|i| { let x = (i % w) as f32 / w as f32; [0.2 + 0.4 * x, 0.3, 0.6 - 0.4 * x] }).collect();
    let light = Light { width: w, height: h, pixels };
    let made = write(&light, Space::DisplayP3, Format::Heic(90));
    if !commonty_photos_types::WRITES_HEIC { assert!(made.unwrap_err().contains("AVIF")); return; }
    let back = open(&made.unwrap()).unwrap();
    assert_eq!((back.size(), back.space()), ((w, h), Space::DisplayP3));
    let far = back.light().pixels.iter().zip(&light.pixels).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(far < 0.05, "{far}");
}
