//! A photo written as another type and size keeps what its file holds.
use commonty_photos_core::recipe::{Mark, Rect, Recipe};
use commonty_photos_core::{kept::{sniff, Kind}, raw};
use commonty_photos_render::{copy, edited, format, sample, Copy};
use commonty_photos_types::{gain, open, write, Format, Light, Space};

fn as_a(word: &str) -> Copy { Copy { format: format(word).unwrap().0, side: None, developed: false } }

#[test]
fn each_format_is_what_it_says_and_no_larger_than_asked() {
    let p = sample(400, 300, 60);
    for (word, kind) in [("jpeg", Kind::Jpeg), ("png", Kind::Png), ("tiff", Kind::Tiff), ("avif", Kind::Avif)] {
        let f = copy(&p, None, &Copy { side: Some(200), ..as_a(word) }).unwrap();
        assert_eq!((sniff(&f), open(&f).unwrap().size()), (kind, (200, 150)), "{word}");
        assert_eq!(open(&copy(&p, None, &Copy { side: Some(9000), ..as_a(word) }).unwrap()).unwrap().size(), (400, 300));
    }
    assert!(format("bmp").is_none() && format("").is_none());
    // only where the system writes it, and said in words elsewhere
    let heic = copy(&commonty_photos_render::sample(120, 80, 40), None, &Copy { format: format("heic").unwrap().0, side: None, developed: false });
    assert!(heic.is_ok() || heic.unwrap_err().contains("AVIF"));
}

// a green no screen of sRGB has, and steps finer than 8 bits
#[test]
fn a_tiff_of_an_edited_photo_keeps_its_colours_and_its_depth() {
    let (w, h) = (256u32, 8u32);
    let ramp = Light { width: w, height: h, pixels: (0..w * h).flat_map(|i| { let v = 0.2 + (i % w) as f32 / 256.0 * 0.02; [v * 0.4, v, v * 0.2] }).collect() };
    let file = write(&ramp, Space::DisplayP3, Format::Png16).unwrap();
    let was = open(&file).unwrap();
    for r in [Recipe { turns: 2, ..Default::default() }, serde_json::from_value(serde_json::json!({ "turns": 2, "tools": { "exposure": { "v": 1, "amount": 1.0 } } })).unwrap()] {
        let got = open(&copy(&file, Some(&r), &as_a("tiff")).unwrap()).unwrap();
        assert_eq!(got.space(), Space::DisplayP3);
        let (a, b) = (was.light(), got.light());
        let mut greens: Vec<u32> = b.pixels.iter().skip(1).step_by(3).take(w as usize).map(|v| (v * 1e6) as u32).collect();
        greens.dedup();
        assert!(greens.len() > 200, "{} levels are left of 256", greens.len());
        let more = if r.tools.is_empty() { 1.0 } else { 2.0 };
        // turned by half: the last is the first
        for i in 0..3 { assert!((a.pixels[i] * more - b.pixels[b.pixels.len() - 3 + i]).abs() < 2e-3); }
    }
    // a filter is a screen's: eight bits of sRGB, and it is there
    let grey: Recipe = serde_json::from_value(serde_json::json!({ "saturation": -1.0 })).unwrap();
    let got = open(&copy(&file, Some(&grey), &as_a("tiff")).unwrap()).unwrap();
    let p = got.light().pixels;
    assert!(got.space() == Space::Srgb && (p[0] - p[1]).abs() < 0.01);
}

#[test]
fn a_copy_is_drawn_as_the_edited_file_is() {
    let p = sample(300, 200, 90);
    let r = Recipe { crop: Some(Rect { x: 0.1, y: 0.2, w: 0.5, h: 0.5 }), contrast: 0.3, markup: vec![Mark::Blur { rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 0.5 }, size: 0.1 }], ..Default::default() };
    let (a, b) = (open(&edited(&p, &r).unwrap()).unwrap(), open(&copy(&p, Some(&r), &as_a("png")).unwrap()).unwrap());
    assert_eq!(a.size(), b.size());
    let off = a.srgb().iter().zip(b.srgb()).map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>() as f32 / b.srgb().len() as f32;
    assert!(off < 2.0, "{off}");
}

#[test]
fn a_raw_is_its_cameras_picture_unless_it_is_asked_for_developed() {
    // one this version cannot develop
    let nef = raw::sample(&sample(80, 60, 200), 6, "2025:12:01 10:00:00");
    assert_eq!(open(&copy(&nef, None, &as_a("png")).unwrap()).unwrap().size(), (60, 80));
    let why = copy(&nef, None, &Copy { developed: true, ..as_a("png") }).unwrap_err();
    assert!(why.contains("can't be developed yet"), "{why}");
}

#[test]
fn a_jpeg_keeps_its_brighter_part() {
    let lamp = include_bytes!("../../types/tests/files/ultra.jpg");
    for how in [as_a("jpeg"), Copy { side: Some(48), ..as_a("jpeg") }] {
        let f = copy(lamp, None, &how).unwrap();
        let most = gain(&f).unwrap().stops.iter().map(|s| s[0]).fold(0.0, f32::max);
        assert!((most - 2.0).abs() < 0.1, "{most}");
    }
}

// Threat: an edit that hides something in a way only a later version draws
#[test]
fn what_cannot_be_hidden_is_not_copied() {
    let later: Recipe = serde_json::from_value(serde_json::json!({ "tools": { "later": { "v": 1, "hides": true } } })).unwrap();
    assert!(copy(&sample(64, 64, 0), Some(&later), &as_a("png")).is_err());
}
