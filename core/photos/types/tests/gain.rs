//! Ultra HDR: how much brighter each place is, read from files of libultrahdr
//! (ultra.jpg, ultra-colours.jpg: a grey wall, a lamp four times as bright as
//! white in the left upper quarter, a red one of twice in the right lower) and
//! written so that it is read again. libultrahdr reads what is written here:
//! checked by hand, docs/design/photos-types.md.
mod common;
use common::turned;
use commonty_photos_types::{gain, open, write, Format, Light, Space};

const GREY: &[u8] = include_bytes!("files/ultra.jpg");
const COLOURS: &[u8] = include_bytes!("files/ultra-colours.jpg");

fn bright(file: &[u8]) -> Light { gain(file).unwrap().lit(&open(file).unwrap().light()) }
fn at(l: &Light, x: u32, y: u32) -> [f32; 3] { let i = (y * l.width + x) as usize * 3; [l.pixels[i], l.pixels[i + 1], l.pixels[i + 2]] }
fn about(a: [f32; 3], b: [f32; 3], off: f32) -> bool { (0..3).all(|i| (a[i] - b[i]).abs() <= off * b[i].abs().max(0.2)) }

#[test]
fn a_photos_brighter_part_is_read() {
    for file in [GREY, COLOURS] {
        let g = gain(file).unwrap();
        assert_eq!((g.width, g.height), (48, 32));
        let l = bright(file);
        assert!(about(at(&l, 20, 12), [4.0; 3], 0.06), "the lamp: {:?}", at(&l, 20, 12));
        assert!(about(at(&l, 80, 10), [0.2; 3], 0.06), "the wall: {:?}", at(&l, 80, 10));
    }
    // in its own colours the red one is red, and twice as bright as red can be
    let red = at(&bright(COLOURS), 80, 50);
    assert!(red[0] > 1.1 && red[1] < 0.35 && red[2] < 0.25, "{red:?}");
}

#[test]
fn it_is_turned_with_its_photo() {
    let file = turned(GREY, 6);
    let g = gain(&file).unwrap();
    assert_eq!((g.width, g.height), (32, 48));
    // left above goes to the right
    assert!(about(at(&bright(&file), 50, 20), [4.0; 3], 0.06));
}

#[test]
fn what_is_written_is_read_again_by_either_of_its_forms() {
    for file in [GREY, COLOURS] {
        let (plain, light) = (open(file).unwrap().light(), bright(file));
        let jpeg = write(&plain, Space::Srgb, Format::Jpeg(95)).unwrap();
        let again = gain(file).unwrap().between(&plain, &light, Space::Srgb).beside(&jpeg).unwrap();
        // one picture for who knows nothing of it
        assert_eq!(open(&again).unwrap().size(), (96, 64));
        let hidden = |name: &[u8]| {
            let mut f = again.clone();
            while let Some(i) = f.windows(name.len()).position(|w| w == name) { f[i] = b'-'; }
            f
        };
        for f in [again.clone(), hidden(b"hdr-gain-map"), hidden(b"urn:iso:std:iso:ts:21496")] {
            let l = bright(&f);
            for (x, y) in [(20, 12), (80, 10), (80, 50), (20, 50)] { assert!(about(at(&l, x, y), at(&light, x, y), 0.08), "{x} {y}: {:?} for {:?}", at(&l, x, y), at(&light, x, y)); }
        }
        // where the list of its pictures says the second begins, it does
        let list = again.windows(4).position(|w| w == b"MPF\0").unwrap() + 4;
        let n = |i: usize| u32::from_be_bytes(again[list + i..][..4].try_into().unwrap()) as usize;
        let (first, second, begins) = (n(50 + 4), n(66 + 4), list + n(66 + 8));
        assert_eq!((first, first + second), (begins, again.len()));
        assert!(again[begins..].starts_with(&[0xff, 0xd8, 0xff]) && again.ends_with(&[0xff, 0xd9]));
    }
}

#[test]
fn a_photo_no_brighter_anywhere_is_written_without() {
    let plain = open(GREY).unwrap().light();
    let jpeg = write(&plain, Space::Srgb, Format::Jpeg(90)).unwrap();
    assert!(gain(&jpeg).is_none());
    assert_eq!(gain(GREY).unwrap().between(&plain, &plain, Space::Srgb).beside(&jpeg).unwrap(), jpeg);
}

// as Adobe's Camera Raw writes them: lists of three, elements, another prefix
#[test]
fn numbers_in_lists_and_elements_are_read() {
    let (plain, light) = (open(GREY).unwrap().light(), bright(GREY));
    let jpeg = write(&plain, Space::Srgb, Format::Jpeg(95)).unwrap();
    let file = gain(GREY).unwrap().between(&plain, &light, Space::Srgb).beside(&jpeg).unwrap();
    let at_xmp = file.windows(13).rposition(|w| w == b"<x:xmpmeta xm").unwrap();
    let len = file[at_xmp..].windows(12).position(|w| w == b"</x:xmpmeta>").unwrap() + 12;
    let other = |max: &str, rest: &str| {
        let text = format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:Description xmlns:g='http://ns.adobe.com/hdr-gain-map/1.0/' g:HDRCapacityMax='2'><g:GainMapMax>{max}</g:GainMapMax>{rest}</rdf:Description></x:xmpmeta>");
        let mut f = file[..at_xmp - 31].to_vec();
        f.extend(((text.len() + 29 + 2) as u16).to_be_bytes());
        f.extend(&file[at_xmp - 29..at_xmp]);
        f.extend(text.as_bytes());
        f.extend(&file[at_xmp + len..]);
        // (ISO's own numbers are not to answer for it)
        while let Some(i) = f.windows(9).position(|w| w == b"ts:21496:") { f[i] = b'-'; }
        gain(&f)
    };
    let list = other("<rdf:Seq><rdf:li>2</rdf:li><rdf:li>1</rdf:li><rdf:li>0</rdf:li></rdf:Seq>", "").unwrap();
    let most = |i: usize| list.stops.iter().map(|s| s[i]).fold(0.0, f32::max);
    assert!((most(0) - 2.0).abs() < 0.1 && (most(1) - 1.0).abs() < 0.1 && most(2) == 0.0);
    assert!(other("2", "").is_some());
    // Threat: numbers that are none, or past any screen
    for bad in ["NaN", "inf", "1e9", "", "<rdf:li>"] { assert!(other(bad, "").is_none(), "{bad}"); }
    assert!(other("2", "<g:Gamma>0</g:Gamma>").is_none());
    assert!(other("2", "<g:GainMapMin>3</g:GainMapMin>").is_none());
    // the first picture is the brighter one: shown as it is
    assert!(other("2", "<g:BaseRenditionIsHDR>True</g:BaseRenditionIsHDR>").is_none());
}

// Threat: a small file whose second picture says it is hundreds of megabytes
#[test]
fn a_second_picture_too_large_is_not_decoded() {
    let second = GREY.windows(3).rposition(|w| w == [0xff, 0xd8, 0xff]).unwrap();
    let frame = second + GREY[second..].windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    let mut f = GREY.to_vec();
    f[frame + 5..frame + 9].copy_from_slice(&[0x3f, 0, 0x3f, 0]);
    let began = std::time::Instant::now();
    assert!(gain(&f).is_none() && began.elapsed().as_millis() < 500);
}

// an iPhone's JPEG: the second picture's own words, and the two numbers in the
// maker's note of its HEIC
#[test]
fn an_iphones_jpeg_is_read_and_written_as_every_other() {
    let heic = include_bytes!("files/apple.heic");
    let note = &heic[heic.windows(6).rposition(|w| w == b"Exif\0\0").unwrap()..];
    let with = |jpeg: &[u8], words: &[u8]| [&jpeg[..2], b"\xff\xe1", &(words.len() as u16 + 2).to_be_bytes(), words, &jpeg[2..]].concat();
    let plain = common::jpeg(&image::RgbImage::from_pixel(64, 64, image::Rgb([128; 3])), None);
    let map = common::jpeg(&image::RgbImage::from_fn(32, 32, |_, y| image::Rgb([if y < 16 { 255 } else { 0 }; 3])), None);
    let says = b"http://ns.adobe.com/xap/1.0/\0<rdf:Description HDRGainMap:HDRGainMapVersion=\"65536\"/>";
    let file = [with(&plain, note), with(&map, says)].concat();
    let grey = at(&open(&plain).unwrap().light(), 30, 8)[0];
    let l = bright(&file);
    assert!(about(at(&l, 30, 8), [grey * 1.8f32.exp2(); 3], 0.03) && about(at(&l, 30, 50), [grey; 3], 0.03), "{:?}", at(&l, 30, 8));
    let again = gain(&file).unwrap().beside(&plain).unwrap();
    assert!(about(at(&bright(&again), 30, 8), at(&l, 30, 8), 0.03));
    // nothing that is not said: no numbers, or a second picture of another kind
    assert!(gain(&[plain.clone(), with(&map, says)].concat()).is_none());
    assert!(gain(&[with(&plain, note), map].concat()).is_none());
}
