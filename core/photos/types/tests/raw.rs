//! What holds for whatever develops a camera's raw file: made-up sensors whose
//! light is known.
mod common;
use common::*;
use commonty_photos_types::{open, open_or_inside, Light, MOST_PIXELS};
use image::{Rgb, RgbImage};

// linear sRGB in the one space, by BT.2087's matrix
fn wide(c: [f64; 3]) -> [f32; 3] {
    let m = [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]];
    m.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2]) as f32)
}
fn at(l: &Light, x: u32, y: u32) -> [f32; 3] { let p = (y * l.width + x) as usize * 3; [l.pixels[p], l.pixels[p + 1], l.pixels[p + 2]] }
fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool { (0..3).all(|i| (a[i] - b[i]).abs() <= by) }

const COLOURS: [[f64; 3]; 6] = [[0.5, 0.5, 0.5], [0.6, 0.1, 0.05], [0.05, 0.4, 0.1], [0.1, 0.1, 0.7], [0.01, 0.01, 0.01], [0.9, 0.8, 0.1]];
fn six(x: u32, y: u32) -> [f64; 3] { COLOURS[((x / 32).min(2) + (y / 32).min(1) * 3) as usize] }

#[test]
fn a_sensors_light_is_the_light_that_was_there() {
    let file = Dng { width: 96, height: 64, ..Default::default() }.file(64, six);
    let photo = open(&file).unwrap();
    assert_eq!(photo.size(), (96, 64));
    let l = photo.light();
    for (i, c) in COLOURS.iter().enumerate() {
        let (x, y) = (i as u32 % 3 * 32 + 16, i as u32 / 3 * 32 + 16);
        assert!(near(at(&l, x, y), wide(*c), 0.006), "{c:?}: {:?} and not {:?}", at(&l, x, y), wide(*c));
    }
}

#[test]
fn it_is_upright_as_the_camera_was_held() {
    let photo = open(&Dng { width: 96, height: 64, orientation: 6, ..Default::default() }.file(64, six)).unwrap();
    assert_eq!(photo.size(), (64, 96));
    // the sensor's first colour is at the top right then
    assert!(near(at(&photo.light(), 47, 16), wide(COLOURS[0]), 0.006));
}

// the file's own word on how bright it is meant
#[test]
fn the_makers_exposure_is_kept_to() {
    let l = open(&Dng { exposure: Some(1.0), ..Default::default() }.file(48, |_, _| [0.2; 3])).unwrap().light();
    assert!(near(at(&l, 32, 24), [0.4; 3], 0.006), "{:?}", at(&l, 32, 24));
}

// a white sky past what green can hold, which red and blue still saw: a
// developer that lets it be makes it pink
#[test]
fn a_sky_too_bright_for_one_colour_is_not_pink() {
    for bright in [1.1, 1.4, 1.9, 3.0] {
        let l = open(&Dng::default().file(48, |_, _| [bright; 3])).unwrap().light();
        let c = at(&l, 32, 24);
        let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        assert!(high - low < 0.02 * high, "{bright}: {c:?}");
        // and what is brighter than white is still there
        assert!(low > 1.05, "{bright}: {c:?}");
    }
}

#[test]
fn it_is_as_bright_as_the_cameras_own_picture() {
    // the camera's picture is of light 0.4, its sensor's of 0.1
    let inside = jpeg(&RgbImage::from_pixel(64, 48, Rgb([170; 3])), None);
    let l = open(&Dng { inside: Some(inside), ..Default::default() }.file(48, |_, _| [0.1; 3])).unwrap().light();
    assert!(near(at(&l, 32, 24), [0.402; 3], 0.01), "{:?}", at(&l, 32, 24));
}

// never shown in colours that are wrong: the picture inside it, and why
#[test]
fn a_camera_not_known_shows_the_picture_inside() {
    let inside = jpeg(&RgbImage::from_pixel(64, 48, Rgb([10, 200, 30])), None);
    let unknown = Dng { matrix: false, orientation: 6, inside: Some(inside.clone()), ..Default::default() }.file(48, |_, _| [0.1; 3]);
    let nikon = commonty_photos_core::raw::sample(&inside, 6, "2024:09:29 21:41:45");
    for file in [unknown, nikon] {
        assert!(open(&file).is_err());
        let (photo, why) = open_or_inside(&file).unwrap();
        assert!(!why.unwrap().is_empty());
        assert_eq!(photo.size(), (48, 64));
    }
    // one that is developed says nothing, nor does a photo of another kind
    assert!(open_or_inside(&Dng::default().file(48, |_, _| [0.1; 3])).unwrap().1.is_none());
    assert!(open_or_inside(&inside).unwrap().1.is_none());
    assert!(open_or_inside(b"no photo").is_err());
}

// threat: a small file that says it is huge. rawler asks for the memory first,
// and memory that is not there ends the program: without the guard this test
// does not fail, it is gone
#[test]
fn a_maker_whose_reader_trusts_the_size_is_refused_as_well() {
    for (width, height) in [(4_000_000, 4_000_000), (64, 400_000_000), (400_000_000, 64)] {
        for make in ["PENTAX", "SONY", "NIKON CORPORATION", "SAMSUNG", "OLYMPUS IMAGING CORP.", "Panasonic", "Canon"] {
            for packing in [1, 7, 32_767, 32_769, 34_713, 65_535] {
                assert!(open(&Dng { width, height, make, packing, ..Default::default() }.file(0, |_, _| [0.0; 3])).is_err());
            }
        }
    }
}

// threat: the same, by what every maker's file says
#[test]
fn a_size_past_the_limit_is_refused_at_once() {
    let began = std::time::Instant::now();
    for (width, height) in [(MOST_PIXELS as u32 / 10_000 + 2, 10_000), (u32::MAX, u32::MAX), (u32::MAX, 1), (65_535, 65_535), (0, 9)] {
        assert!(open(&Dng { width, height, ..Default::default() }.file(0, |_, _| [0.0; 3])).is_err(), "{width}x{height}");
    }
    assert!(began.elapsed().as_secs() < 2, "{:?}", began.elapsed());
}
