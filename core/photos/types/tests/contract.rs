//! What reading and writing photos promises the editor and the render,
//! whichever libraries do it: light in one space whatever the file's profile,
//! nothing cut off before the end, the right profile in what is written, and a
//! hostile file refused.
mod common;
use common::*;
use commonty_photos_types::{open, write, Format, Light, Said, Space, MOST_PIXELS};
use image::{Rgb, RgbImage, Rgba, RgbaImage};

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool { (0..3).all(|i| (a[i] - b[i]).abs() <= by) }
fn first(l: &Light) -> [f32; 3] { [l.pixels[0], l.pixels[1], l.pixels[2]] }
fn one(c: [u8; 3]) -> RgbImage { RgbImage::from_pixel(8, 8, Rgb(c)) }
// colours of every kind, among them each level of grey
fn colours() -> RgbImage {
    let mut r = Random(7);
    RgbImage::from_fn(256, 40, |x, y| if y == 0 { Rgb([x as u8; 3]) } else { Rgb([r.below(256) as u8, r.below(256) as u8, r.below(256) as u8]) })
}

#[test]
fn a_photo_without_a_profile_is_srgb_and_keeps_its_numbers() {
    let src = colours();
    let p = open(&png(src.clone(), None)).unwrap();
    assert_eq!((p.said(), p.space(), p.size()), (Said::Nothing, Space::Srgb, (256, 40)));
    assert_eq!(p.srgb(), *src.as_raw());
    // as light and back: the same numbers, every one
    let back = image::load_from_memory(&write(&p.light(), Space::Srgb, Format::Png).unwrap()).unwrap().into_rgb8();
    assert_eq!(back, src);
    assert!(near(first(&open(&png(one([255; 3]), None)).unwrap().light()), [1.0; 3], 1e-5));
    // half the numbers is a fifth of the light
    assert!(near(first(&open(&png(one([128; 3]), None)).unwrap().light()), [0.215_86; 3], 1e-4));
}

#[test]
fn each_space_is_written_with_a_profile_that_reads_back_as_it() {
    // colours every one of the spaces holds
    let src = open(&png(colours(), None)).unwrap().light();
    for space in Space::ALL {
        for (format, by) in [(Format::Png16, 0.0005), (Format::Png, 0.012), (Format::Jpeg(100), 1.0)] {
            let file = write(&src, space, format).unwrap();
            let p = open(&file).unwrap();
            assert_eq!((p.said(), p.space()), (Said::Profile, space), "{format:?}");
            let most = p.light().pixels.iter().zip(&src.pixels).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(most < by, "{space:?} {format:?}: off by {most}");
        }
    }
}

// what Little CMS 2.19 makes of the same numbers under the same profiles, in
// sRGB (relative colorimetric); 10,000 colours each were compared once, by hand
#[test]
fn the_colours_are_those_another_library_makes() {
    let table = table(9, |c| [100.0 * (0.3 * c[0] + 0.6 * c[1] + 0.1 * c[2]), 40.0 * (c[0] - c[1]), 40.0 * (c[1] - c[2])]);
    let from = [[200u8, 80, 60], [40, 160, 90], [30, 60, 200], [128, 128, 128], [240, 220, 180]];
    for (profile, want) in [
        (Space::DisplayP3.icc().unwrap(), [[216u8, 69, 50], [0, 163, 82], [17, 61, 208], [128, 128, 128], [244, 219, 175]]),
        (Space::AdobeRgb.icc().unwrap(), [[230, 79, 56], [0, 161, 85], [0, 57, 205], [129, 129, 129], [248, 221, 180]]),
        (Space::Rec2020.icc().unwrap(), [[249, 64, 68], [0, 178, 95], [0, 76, 215], [140, 140, 140], [255, 222, 182]]),
        (table, [[137, 94, 101], [79, 117, 89], [29, 64, 94], [119, 119, 119], [228, 216, 206]]),
    ] {
        let got = open(&png(RgbImage::from_fn(5, 1, |x, _| Rgb(from[x as usize])), Some(profile))).unwrap().srgb();
        assert!(got.iter().zip(want.as_flattened()).all(|(a, b)| a.abs_diff(*b) <= 1), "{got:?} for {want:?}");
    }
}

// the same numbers in a wider space are a stronger colour: a reader that
// passes the profile over shows it dull
#[test]
fn a_wide_photo_is_read_as_wide_and_shown_right_in_srgb() {
    let p = open(&jpeg(&one([200, 80, 60]), Some(&Space::DisplayP3.icc().unwrap()))).unwrap();
    assert_eq!(p.space(), Space::DisplayP3);
    let shown = p.srgb();
    assert!(shown[0] > 208 && shown[1] < 78, "{:?}", &shown[..3]);
    // P3's own green is outside sRGB: cut off there, whole in the light
    let green = open(&png(one([0, 255, 0]), Some(Space::DisplayP3.icc().unwrap()))).unwrap();
    assert_eq!(green.srgb()[..3], [0, 255, 0]);
    let again = open(&write(&green.light(), green.space(), Format::Png).unwrap()).unwrap();
    assert_eq!(image::load_from_memory(&write(&again.light(), Space::DisplayP3, Format::Png).unwrap()).unwrap().into_rgb8().get_pixel(0, 0).0, [0, 255, 0]);
}

#[test]
fn nothing_is_cut_off_before_it_is_written() {
    // brighter than white, and outside the space
    let light = Light { width: 1, height: 1, pixels: vec![4.0, 0.5, -0.1] };
    let darker = Light { pixels: light.pixels.iter().map(|v| v / 8.0).collect(), ..light.clone() };
    let a = image::load_from_memory(&write(&light, Space::Rec2020, Format::Png).unwrap()).unwrap().into_rgb8();
    let b = image::load_from_memory(&write(&darker, Space::Rec2020, Format::Png).unwrap()).unwrap().into_rgb8();
    assert_eq!((a.get_pixel(0, 0).0[0], a.get_pixel(0, 0).0[2], b.get_pixel(0, 0).0[2]), (255, 0, 0));
    assert!((175..190).contains(&b.get_pixel(0, 0).0[0]), "half of white's light: {}", b.get_pixel(0, 0).0[0]);
    // no number is black, never a panic
    assert!(write(&Light { width: 1, height: 1, pixels: vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY] }, Space::Srgb, Format::Png16).is_ok());
    for bad in [Light { width: 0, height: 0, pixels: vec![] }, Light { width: 2, height: 1, pixels: vec![0.0; 3] }] { assert!(write(&bad, Space::Srgb, Format::Png).is_err()); }
}

#[test]
fn sixteen_bits_keep_their_steps() {
    let src = image::ImageBuffer::from_fn(4096, 1, |x, _| Rgb([20000 + x as u16; 3]));
    let p = open(&png(image::DynamicImage::ImageRgb16(src.clone()), None)).unwrap();
    let back = image::load_from_memory(&write(&p.light(), Space::Srgb, Format::Png16).unwrap()).unwrap().into_rgb16();
    assert!(src.iter().zip(back.iter()).all(|(a, b)| a.abs_diff(*b) <= 1));
}

#[test]
fn grey_and_table_profiles_are_read() {
    let grey = image::GrayImage::from_pixel(4, 4, image::Luma([128]));
    let p = open(&png(grey, Some(icc(b"GRAY", b"XYZ ", &[(b"kTRC", curve(&[256 + 205])), (b"wtpt", xyz([0.9642, 1.0, 0.8249]))])))).unwrap();
    let at = (128f32 / 255.0).powf(1.0 + 205.0 / 256.0);
    assert!(p.said() == Said::Profile && near(first(&p.light()), [at; 3], 1e-4), "{:?}", first(&p.light()));
    // a table: the lightness is the average of the three, no colour at all
    let t = table(9, |c| [100.0 * c.iter().sum::<f64>() / 3.0, 0.0, 0.0]);
    let p = open(&png(one([153, 102, 51]), Some(t))).unwrap();
    // L 40 is 11.25 % of white's light
    assert!(p.said() == Said::Profile && near(first(&p.light()), [0.1125; 3], 0.004), "{:?}", first(&p.light()));
}

#[test]
fn a_pngs_own_words_on_colour_are_kept_to() {
    let red = png(one([255, 0, 0]), None);
    let light = |f: &[u8]| { let p = open(f).unwrap(); (p.said(), first(&p.light())) };
    // Rec. 2020's red is the space's own; linear at half is half
    let (said, v) = light(&with_chunk(&red, b"cICP", &[9, 8, 0, 1]));
    assert!(said == Said::Profile && near(v, [1.0, 0.0, 0.0], 1e-4), "{v:?}");
    let grey = png(one([148, 148, 148]), None);
    // PQ at 58 % is 203 candela: white. HLG at 75 % is too
    assert!(near(light(&with_chunk(&grey, b"cICP", &[9, 16, 0, 1])).1, [1.0; 3], 0.03));
    assert!(near(light(&with_chunk(&png(one([191; 3]), None), b"cICP", &[9, 18, 0, 1])).1, [1.0; 3], 0.03));
    // one nobody knows is not guessed at
    assert_eq!(light(&with_chunk(&red, b"cICP", &[77, 8, 0, 1])).0, Said::Unreadable);
    // a gamma of 1.0 is light itself; the one that means sRGB is sRGB
    assert!(near(light(&with_chunk(&grey, b"gAMA", &100_000u32.to_be_bytes())).1, [148.0 / 255.0; 3], 1e-3));
    assert_eq!(light(&with_chunk(&grey, b"gAMA", &45_455u32.to_be_bytes())).0, Said::Nothing);
}

#[test]
fn turned_upright_as_the_camera_was_held() {
    let src = RgbImage::from_fn(24, 16, |x, y| Rgb([(x * 10) as u8, (y * 15) as u8, 90]));
    for o in 1..=8u8 {
        let file = turned(&jpeg(&src, None), o);
        let i = image::load_from_memory(&file).unwrap();
        let want = match o { 2 => i.fliph(), 3 => i.rotate180(), 4 => i.flipv(), 5 => i.rotate90().fliph(), 6 => i.rotate90(), 7 => i.rotate270().fliph(), 8 => i.rotate270(), _ => i }.into_rgb8();
        let p = open(&file).unwrap();
        assert_eq!((p.size(), p.srgb()), (want.dimensions(), want.as_raw().clone()), "{o}");
        // a part is the same pixels as the whole
        let (whole, part) = (p.light(), p.part(3, 5, 7, 4));
        for y in 0..4 { for x in 0..7 { for i in 0..3 {
            assert_eq!(part.pixels[(y * 7 + x) * 3 + i], whole.pixels[((y + 5) * p.size().0 as usize + x + 3) * 3 + i]);
        } } }
        let past = p.part(u32::MAX, 2, u32::MAX, u32::MAX);
        assert_eq!((past.width, past.pixels.len()), (0, 0));
    }
}

#[test]
fn made_smaller_in_light_so_fine_detail_keeps_its_brightness() {
    let src = RgbImage::from_fn(400, 300, |x, y| Rgb([if (x + y) % 2 == 0 { 255 } else { 0 }; 3]));
    let small = open(&png(src, None)).unwrap().fitted(100);
    assert_eq!((small.width, small.height), (100, 75));
    assert!(small.pixels.iter().all(|v| (v - 0.5).abs() < 1e-3));
    // a size that does not divide: the whole's average stays
    let p = open(&png(colours(), None)).unwrap();
    let of = |l: &Light| l.pixels.iter().map(|v| f64::from(*v)).sum::<f64>() / l.pixels.len() as f64;
    let part = p.fitted(97);
    assert!((part.width, part.height) == (97, 15) && (of(&p.light()) - of(&part)).abs() < 1e-3);
    assert_eq!(p.fitted(5000), p.light(), "never made larger");
}

#[test]
fn what_is_see_through_lies_on_white() {
    let p = open(&png(RgbaImage::from_fn(2, 1, |x, _| if x == 0 { Rgba([0, 0, 0, 0]) } else { Rgba([0, 0, 0, 128]) }), None)).unwrap();
    assert_eq!(p.srgb(), [255, 255, 255, 127, 127, 127]);
}

// threat: a profile made to hide a photo, or to show it as it is not
#[test]
fn a_profile_that_lies_is_not_used() {
    let [r, g, b] = SRGB;
    let black = vec![0u16; 64];
    let mut table_of_nothing = table(2, |_| [50.0, 120.0, 120.0]);
    let bad = [
        ("no light", shaper([0.0; 3], [0.0; 3], [0.0; 3], &[563])),
        ("one primary thrice", shaper(r, r, r, &[563])),
        ("a hundred times as bright", shaper(r.map(|v| v * 100.0), g.map(|v| v * 100.0), b.map(|v| v * 100.0), &[563])),
        ("all black", shaper(r, g, b, &black)),
        ("a negative", shaper(r, g, b, &(0..64).map(|i| 65535 - i * 1040).collect::<Vec<u16>>())),
        ("a far colour", shaper([30.0, 0.2, 0.0], [-29.5, 0.7, 0.0], [0.4642, 0.1, 0.8249], &[563])),
        ("a table of one colour", std::mem::take(&mut table_of_nothing)),
        ("another kind of colours", icc(b"GRAY", b"XYZ ", &[(b"kTRC", curve(&[563]))])),
        ("nothing in it", icc(b"RGB ", b"XYZ ", &[])),
        ("words", b"not a profile".to_vec()),
        ("cut short", Space::DisplayP3.icc().unwrap()[..200].to_vec()),
        ("9 MB", { let mut p = Space::DisplayP3.icc().unwrap(); p.resize(9 << 20, 0); p }),
    ];
    let src = colours();
    for (what, profile) in bad {
        let p = open(&png(src.clone(), Some(profile))).unwrap();
        assert_eq!(p.said(), Said::Unreadable, "{what}");
        assert_eq!(p.srgb(), *src.as_raw(), "{what}: shown as sRGB");
    }
    assert_eq!(open(&png(src, Some(shaper(r, g, b, &[563])))).unwrap().said(), Said::Profile, "the same, honest");
}

// threat: a few bytes that ask for gigabytes
#[test]
fn a_picture_too_large_is_refused_before_it_is_read() {
    let mut file = png(one([1; 3]), None);
    file[16..24].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
    let began = std::time::Instant::now();
    assert!(open(&file).is_err() && u64::from(0xffffu32).pow(2) > MOST_PIXELS);
    assert!(began.elapsed().as_millis() < 500);
}

#[test]
fn what_is_no_photo_is_refused() {
    for b in [&b""[..], b"hello", b"\0\0\0\x18ftypmp42 a video", b"\xff\xd8\xff junk", b"\x89PNG\r\n\x1a\n"] { assert!(open(b).is_err()); }
}

// what the ICC asks of a file, which other programs hold one to: libpng
// leaves out a profile whose length is not in whole fours
#[test]
fn a_profile_written_is_as_the_icc_asks() {
    for space in Space::ALL {
        let icc = space.icc().unwrap();
        let n = |at: usize| u32::from_be_bytes(icc[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((icc.len() % 4, n(0)), (0, icc.len()), "{space:?}");
        assert_eq!([n(68), n(72), n(76)], [0xf6d6, 0x10000, 0xd32d], "{space:?}: D50");
        for tag in 0..n(128) { assert!(n(136 + tag * 12) % 4 == 0 && n(136 + tag * 12) + n(140 + tag * 12) <= icc.len(), "{space:?}, tag {tag}"); }
    }
}
