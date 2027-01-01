//! Threat: a photo is a hostile file. Files and profiles damaged at random,
//! the same way on every run: whatever comes, opening one ends soon, and what
//! it gives is a picture of its size in numbers that are numbers.
//!
//! `TYPES_FUZZ_SEED` and `TYPES_FUZZ_ROUNDS` for another run or a longer one
mod common;
use common::*;
use commonty_photos_types::{gain, open, Format, Space};
use image::{Rgb, RgbImage};

fn from_env(name: &str, or: u64) -> u64 { std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or) }

// a few bytes changed, as programs that break decoders do
fn damage(r: &mut Random, file: &[u8]) -> Vec<u8> {
    let mut f = file.to_vec();
    for _ in 0..=r.below(4) {
        let at = r.below(f.len());
        match r.below(6) {
            0 => f[at] ^= 1 << r.below(8),
            1 => f[at] = [0, 1, 0x7f, 0x80, 0xff][r.below(5)],
            2 => { let big = [[0xff; 4], [0x7f, 0xff, 0xff, 0xff], [0; 4], [0, 1, 0, 0]][r.below(4)]; for (b, n) in f[at..].iter_mut().zip(big) { *b = n; } }
            3 => f.truncate(at.max(1)),
            4 => { let n = r.below(64).min(f.len() - at); let part = f[at..at + n].to_vec(); let to = r.below(f.len()); f.splice(to..to, part); }
            _ => { let n = r.below(64).min(f.len() - at); if f.len() > n { f.drain(at..at + n); } }
        }
    }
    f
}

fn run(name: &str, files: &[Vec<u8>], rounds: u64) {
    let seed = from_env("TYPES_FUZZ_SEED", 1);
    let mut r = Random(seed);
    let (mut read, mut longest) = (0, std::time::Duration::ZERO);
    for round in 0..rounds {
        let which = r.below(files.len());
        let file = damage(&mut r, &files[which]);
        let began = std::time::Instant::now();
        if let Ok(p) = open(&file) {
            read += 1;
            let ((w, h), l) = (p.size(), p.fitted(64));
            assert!(w > 0 && h > 0 && l.width <= 64 && l.height <= 64, "{name}, seed {seed}, round {round}");
            assert!(l.pixels.iter().all(|v| v.is_finite()), "{name}, seed {seed}, round {round}: no number");
            p.space();
        }
        longest = longest.max(began.elapsed());
    }
    println!("{name}: {read} of {rounds} still read, the longest took {longest:?}");
    assert!(longest.as_secs() < 20, "{name}, seed {seed}: one took {longest:?}");
}

fn picture() -> RgbImage { RgbImage::from_fn(48, 32, |x, y| Rgb([(x * 5) as u8, (y * 7) as u8, (x * y) as u8])) }

#[test]
fn damaged_files() {
    let img = image::DynamicImage::ImageRgb8(picture());
    let as_format = |f| { let mut b = std::io::Cursor::new(Vec::new()); img.write_to(&mut b, f).unwrap(); b.into_inner() };
    let p3 = Space::DisplayP3.icc().unwrap();
    let light = open(&png(picture(), None)).unwrap().light();
    let files = [
        turned(&jpeg(&picture(), Some(&p3)), 6), png(picture(), Some(p3)),
        with_chunk(&png(picture(), None), b"cICP", &[9, 16, 0, 1]), with_chunk(&png(picture(), None), b"gAMA", &[0, 0, 0xb1, 0x8f]),
        as_format(image::ImageFormat::WebP), as_format(image::ImageFormat::Gif),
        commonty_photos_types::write(&light, Space::Rec2020, Format::Png16).unwrap(),
    ];
    run("files", &files, from_env("TYPES_FUZZ_ROUNDS", 4000));
}

#[test]
fn damaged_tiffs() {
    let light = open(&png(picture(), None)).unwrap().light();
    let mut files = vec![
        commonty_photos_types::write(&light, Space::DisplayP3, Format::Tiff).unwrap(),
        tiff(&sized(48, 32, 1, 0, 1), &[0x5a; 6 * 32]), tiff(&sized(48, 32, 16, 5, 4), &[0x5a; 48 * 32 * 8]),
    ];
    files.extend([&include_bytes!("files/zip16-tiles.tif")[..], include_bytes!("files/planes.tif"), include_bytes!("files/jpeg.tif"),
        include_bytes!("files/big.tif"), include_bytes!("files/lzw.tif")].map(<[u8]>::to_vec));
    let mut float = sized(48, 32, 32, 2, 3);
    float.push((339, 3, vec![3; 3]));
    files.push(tiff(&float, &[0x3e; 48 * 32 * 12]));
    run("TIFFs", &files, from_env("TYPES_FUZZ_ROUNDS", 4000));
}

#[test]
fn damaged_jpeg_xls() {
    let files = [&include_bytes!("files/lossless.jxl")[..], include_bytes!("files/p3-lossy.jxl"), include_bytes!("files/pq-lossy.jxl"),
        include_bytes!("files/alpha.jxl"), include_bytes!("files/layers.jxl")].map(<[u8]>::to_vec);
    run("JPEG XLs", &files, from_env("TYPES_FUZZ_ROUNDS", 4000));
}

// the boxes are damaged as often as the pictures in them, as both are small
#[test]
fn damaged_avifs() {
    let files = [&include_bytes!("files/p444.avif")[..], include_bytes!("files/p3-420.avif"), include_bytes!("files/pq422.avif"), include_bytes!("files/grid.avif"),
        include_bytes!("files/alpha.avif"), include_bytes!("files/clip.avif"), include_bytes!("files/lossless.avif")].map(<[u8]>::to_vec);
    run("AVIFs", &files, from_env("TYPES_FUZZ_ROUNDS", 4000));
}

// a raw file's own data is large and its head small: the head is what is
// damaged, mostly
#[test]
fn damaged_raw_files() {
    let inside = jpeg(&picture(), None);
    let of = |x: u32, y: u32| [f64::from(x) / 48.0, f64::from(y) / 32.0, 0.3];
    let files = [
        Dng { width: 48, height: 32, orientation: 6, ..Default::default() }.file(32, of),
        Dng { width: 48, height: 32, inside: Some(inside.clone()), exposure: Some(0.5), ..Default::default() }.file(32, of),
        // read as these makers' files are
        Dng { width: 48, height: 32, make: "SONY", ..Default::default() }.file(32, of), Dng { width: 48, height: 32, make: "NIKON CORPORATION", ..Default::default() }.file(32, of),
        commonty_photos_core::raw::sample(&inside, 1, "2024:09:29 21:41:45"),
    ];
    run("raw files", &files, from_env("TYPES_FUZZ_ROUNDS", 4000));
}

#[test]
fn damaged_profiles() {
    let [r, g, b] = SRGB;
    let mut profiles: Vec<Vec<u8>> = Space::ALL.iter().map(|s| s.icc().unwrap()).collect();
    profiles.push(shaper(r, g, b, &(0..256).map(|i| (i * i) as u16).collect::<Vec<u16>>()));
    profiles.push(table(5, |c| [100.0 * c[1], 60.0 * (c[0] - c[1]), 60.0 * (c[1] - c[2])]));
    let (seed, rounds) = (from_env("TYPES_FUZZ_SEED", 1), from_env("TYPES_FUZZ_ROUNDS", 4000));
    let mut random = Random(seed);
    let small = RgbImage::from_fn(6, 4, |x, y| Rgb([(x * 50) as u8, (y * 80) as u8, 255 - (x * 40) as u8]));
    let mut used = 0;
    for round in 0..rounds {
        let which = random.below(profiles.len());
        let icc = damage(&mut random, &profiles[which]);
        let p = open(&png(small.clone(), Some(icc))).unwrap();
        let l = p.light();
        used += usize::from(p.said() == commonty_photos_types::Said::Profile);
        assert!(l.pixels.iter().all(|v| v.is_finite() && v.abs() < 20.0), "seed {seed}, round {round}");
        p.space();
    }
    println!("profiles: {used} of {rounds} still used");
}

// the brighter part of a photo: a file in the file, with numbers of its own
#[test]
fn damaged_gains() {
    let (plain, grey) = (open(ULTRA[0]).unwrap().light(), gain(ULTRA[0]).unwrap());
    let ours = grey.between(&plain, &grey.lit(&plain), Space::Srgb).beside(&jpeg(&picture(), None)).unwrap();
    let files = [ULTRA[0].to_vec(), ULTRA[1].to_vec(), ours];
    let seed = from_env("TYPES_FUZZ_SEED", 1);
    let (mut r, mut read, mut longest) = (Random(seed), 0, std::time::Duration::ZERO);
    let rounds = from_env("TYPES_FUZZ_ROUNDS", 1500);
    for round in 0..rounds {
        let which = r.below(files.len());
        let file = damage(&mut r, &files[which]);
        let began = std::time::Instant::now();
        if let Some(g) = gain(&file) {
            read += 1;
            assert!(g.stops.iter().flatten().all(|v| v.is_finite() && v.abs() <= 10.0), "seed {seed}, round {round}");
            assert!(g.lit(&plain).pixels.iter().all(|v| v.is_finite()), "seed {seed}, round {round}: no number");
        }
        longest = longest.max(began.elapsed());
    }
    println!("gains: {read} of {rounds} still read, the longest took {longest:?}");
    assert!(read > 0 && longest.as_secs() < 20, "seed {seed}: one took {longest:?}");
}

const ULTRA: [&[u8]; 2] = [include_bytes!("files/ultra.jpg"), include_bytes!("files/ultra-colours.jpg")];
