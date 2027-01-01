use commonty_photos_render::{fit, make};

fn jpeg(w: u32, h: u32, orientation: Option<u16>) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90]));
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90).encode(img.as_raw(), w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    if let Some(o) = orientation {
        // an APP1 EXIF block with IFD0's orientation, after the SOI
        let mut tiff = b"II*\0\x08\0\0\0\x01\0".to_vec();
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&u32::from(o).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let mut app1 = vec![0xff, 0xe1];
        app1.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        app1.extend_from_slice(b"Exif\0\0");
        app1.extend_from_slice(&tiff);
        out.splice(2..2, app1);
    }
    out
}

fn size(j: &[u8]) -> (u32, u32) {
    let i = image::load_from_memory(j).unwrap();
    (i.width(), i.height())
}

#[test]
fn the_grid_is_square_and_the_screen_is_the_long_edge() {
    let r = make(&jpeg(4000, 3000, None)).unwrap();
    assert_eq!((r.width, r.height), (4000, 3000));
    assert_eq!(size(&r.screen), (2560, 1920));
    assert_eq!(size(&r.half), (1280, 960));
    assert_eq!(size(&r.grid2x), (512, 512));
    assert_eq!(size(&r.grid), (256, 256));
    // smaller than the screen: never made larger
    let r = make(&jpeg(800, 600, None)).unwrap();
    assert_eq!(size(&r.screen), (800, 600));
    assert_eq!(size(&r.half), (800, 600));
}

#[test]
fn upright_by_its_orientation() {
    // stored landscape, shot portrait (orientation 6: turn clockwise)
    let r = make(&jpeg(3000, 2000, Some(6))).unwrap();
    assert_eq!((r.width, r.height), (2000, 3000));
    assert_eq!(size(&r.screen), (1706, 2560));
    assert_eq!(size(&r.half), (853, 1280));
}

#[test]
fn not_a_picture_is_an_error_not_a_crash() {
    assert!(make(b"\0\0\0\x18ftypmp42 a video").is_err());
    let j = jpeg(100, 100, None);
    // cut short: drawn as far as it goes, or refused; never a crash
    let _ = make(&j[..j.len() / 3]);
    assert!(make(b"\xff\xd8\xff garbage").is_err());
}

// a fitted picture's size and its pixel at (x, y)
fn at(j: &[u8], x: u32, y: u32) -> ((u32, u32), [u8; 3]) {
    let i = image::load_from_memory(j).unwrap().into_rgb8();
    ((i.width(), i.height()), i.get_pixel(x, y).0)
}

#[test]
fn a_fitted_picture_fills_its_box_without_growing() {
    let screen = make(&jpeg(4000, 3000, None)).unwrap().screen;
    assert_eq!(at(&fit(&screen, 900, 600).unwrap(), 0, 0).0, (800, 600));
    assert_eq!(at(&fit(&screen, 1001, 4000).unwrap(), 0, 0).0, (1001, 751));
    // never larger than the picture
    assert_eq!(at(&fit(&jpeg(640, 480, None), 3000, 3000).unwrap(), 0, 0).0, (640, 480));
    // the colours where they were: red grows left to right, green top to bottom
    let b = fit(&screen, 800, 600).unwrap();
    let (_, tl) = at(&b, 2, 2);
    let (_, br) = at(&b, 797, 597);
    assert!(tl[0] < 20 && tl[1] < 20 && br[0] > 230 && br[1] > 230 && (80..=100).contains(&tl[2]), "{tl:?} {br:?}");
}

#[test]
fn a_fit_with_no_size_or_too_large_is_refused() {
    let screen = make(&jpeg(400, 300, None)).unwrap().screen;
    assert!(fit(&screen, 0, 100).is_err());
    assert!(fit(&screen, 100, 0).is_err());
    assert!(fit(&screen, 9000, 100).is_err());
    assert!(fit(b"not a picture", 100, 100).is_err());
}

// a phone's photo in Display P3: every rendition, and a zoomed piece, has its
// colours in sRGB, where a reader that passes the profile over shows them dull
#[test]
fn a_photos_own_colour_profile_is_kept_to() {
    let img = image::RgbImage::from_pixel(1200, 900, image::Rgb([200, 80, 60]));
    let mut p3 = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut p3, 95);
    e.add_icc_profile(&commonty_photos_types::Space::DisplayP3.icc().unwrap()).unwrap();
    e.encode(img.as_raw(), 1200, 900, jpeg_encoder::ColorType::Rgb).unwrap();
    let r = make(&p3).unwrap();
    for (what, j) in [("grid", &r.grid), ("2x", &r.grid2x), ("screen", &r.screen), ("half", &r.half), ("piece", &commonty_photos_render::Deep::open(&p3).unwrap().piece(0, 0, 0).unwrap())] {
        let (_, c) = at(j, 100, 100);
        assert!(c.iter().zip([216, 69, 50]).all(|(a, b)| a.abs_diff(b) <= 4), "{what}: {c:?}");
    }
}

#[test]
fn other_types_are_drawn_upright() {
    for (name, file, size) in [
        ("a TIFF turned by its tag", &include_bytes!("../../types/tests/files/lzw.tif")[..], (32, 48)),
        ("a large-file TIFF", include_bytes!("../../types/tests/files/big.tif"), (48, 32)),
        ("JPEG XL", include_bytes!("../../types/tests/files/lossless.jxl"), (48, 32)),
        ("an AVIF turned by its box", include_bytes!("../../types/tests/files/alpha.avif"), (32, 48)),
        ("an AVIF of tiles", include_bytes!("../../types/tests/files/grid.avif"), (256, 128)),
    ] {
        let r = make(file).unwrap();
        assert_eq!((r.width, r.height), size, "{name}");
    }
    // the white patch, top left in the file, is top right once turned, and the blue one top left
    let r = make(include_bytes!("../../types/tests/files/lzw.tif")).unwrap();
    assert!(at(&r.screen, 24, 8).1.iter().all(|v| *v > 245) && at(&r.screen, 8, 8).1[0] < 90);
}
