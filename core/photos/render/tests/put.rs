//! Words, stickers and covers on a photo (photos.md, Markup: the spec)
use commonty_photos_core::recipe::Recipe;
use commonty_photos_pieces::{Bare, Kept};
use commonty_photos_render::{drawn, drawn_with, RgbImage};
use image::{codecs::png::PngEncoder, ImageEncoder, Rgb, Rgba, RgbaImage};
use serde_json::{json, Value};
use std::sync::Arc;

fn png(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out).write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8).unwrap();
    out
}
fn recipe(v: Value) -> Recipe { serde_json::from_value(v).unwrap() }
fn on(img: &RgbImage, marks: Value) -> Result<RgbImage, String> { drawn(&png(img), &recipe(json!({ "markup": marks })), None) }
// a wall with something to hide in the middle of it
fn wall(secret: [u8; 3]) -> RgbImage {
    RgbImage::from_fn(200, 150, |x, y| if (60..140).contains(&x) && (50..100).contains(&y) { Rgb(if (x + y) % 2 == 0 { secret } else { [0, 0, 0] }) } else { Rgb([120, (100 + y / 3) as u8, 90]) })
}
const OVER: fn(Value) -> Value = |more| { let mut m = json!({ "kind": "cover", "rect": { "x": 0.3, "y": 0.3333, "w": 0.4, "h": 0.3334 } }); m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); m };

// the picture says nothing of what was under it: whatever that was, it is the same
#[test]
fn nothing_of_what_is_covered_is_in_the_picture() {
    let (a, b) = (wall([255, 0, 0]), wall([10, 250, 255]));
    for marks in [json!([OVER(json!({}))]), json!([OVER(json!({ "color": "#204060" }))]),
        // beside a blur, which reads what is round it, and beside another cover
        json!([OVER(json!({})), { "kind": "blur", "rect": { "x": 0.65, "y": 0.3, "w": 0.3, "h": 0.4 }, "size": 0.05 }]),
        json!([{ "kind": "cover", "rect": { "x": 0.1, "y": 0.3, "w": 0.19, "h": 0.4 } }, OVER(json!({}))])] {
        assert_eq!(on(&a, marks.clone()).unwrap(), on(&b, marks.clone()).unwrap(), "{marks}");
    }
}

// nor of what a blur beside it hides
#[test]
fn a_cover_does_not_show_what_a_blur_beside_it_hides() {
    let marks = json!([{ "kind": "blur", "locked": true, "rect": { "x": 0.3, "y": 0.3333, "w": 0.4, "h": 0.3334 }, "size": 0.05 }, { "kind": "cover", "rect": { "x": 0.72, "y": 0.34, "w": 0.2, "h": 0.3 } }]);
    let (a, b) = (on(&wall([255, 0, 0]), marks.clone()).unwrap(), on(&wall([10, 250, 255]), marks).unwrap());
    for y in 55..90 { for x in 146..180 { assert_eq!(a.get_pixel(x, y), b.get_pixel(x, y)); } }
    // and the blur that is only held where it is, is drawn
    assert_ne!(a.get_pixel(100, 75).0, [255, 0, 0]);
    assert_ne!(a.get_pixel(101, 75).0, [0, 0, 0]);
}

#[test]
fn a_cover_looks_like_what_is_round_it_or_has_its_colour() {
    let like = on(&wall([255, 0, 0]), json!([OVER(json!({}))])).unwrap();
    for (x, y) in [(60, 50), (100, 75), (139, 99), (70, 90)] {
        let p = like.get_pixel(x, y).0;
        assert!(p[0].abs_diff(120) < 3 && p[1].abs_diff((100 + y / 3) as u8) < 12 && p[2].abs_diff(90) < 3, "{x} {y} {p:?}");
    }
    assert_eq!(on(&wall([255, 0, 0]), json!([OVER(json!({ "color": "#204060" }))])).unwrap().get_pixel(100, 75).0, [0x20, 0x40, 0x60]);
    // the whole picture: nothing is round it
    let all = on(&wall([255, 0, 0]), json!([{ "kind": "cover", "rect": { "x": 0, "y": 0, "w": 1, "h": 1 } }])).unwrap();
    assert!(all.pixels().all(|p| p.0 == [128; 3]));
}

struct Mine;
impl commonty_fonts::Shelf for Mine { fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { None } }
impl Kept for Mine {
    fn sticker(&self, _: &str) -> Option<Arc<[u8]>> {
        let (img, mut out) = (RgbaImage::from_pixel(40, 20, Rgba([0, 0, 255, 255])), Vec::new());
        PngEncoder::new(&mut out).write_image(img.as_raw(), 40, 20, image::ExtendedColorType::Rgba8).unwrap();
        Some(out.into())
    }
}

#[test]
fn words_and_stickers_are_the_collages_own() {
    let img = RgbImage::from_pixel(300, 200, Rgb([200; 3]));
    let words = json!({ "id": "a", "kind": "words", "at": { "x": 0.5, "y": 0.5 }, "text": "Hey", "font": "anton", "size": 0.2, "color": "#102030" });
    let got = on(&img, json!([words])).unwrap();
    // the same pixels a collage puts there
    let piece: commonty_photos_pieces::Piece = serde_json::from_value(words).unwrap();
    let mut want = img.clone();
    commonty_photos_pieces::put(&mut want, &piece.draw(300.0, &Bare).unwrap(), 150.0, 100.0);
    assert!(got == want && got != img);
    // in the order of the marks, whatever they are: a line drawn later lies over it
    let heart = json!({ "id": "b", "kind": "sticker", "at": { "x": 0.5, "y": 0.5, "w": 0.5 }, "of": "set:heart" });
    let line = json!({ "kind": "pen", "points": [{ "x": 0.2, "y": 0.5 }, { "x": 0.8, "y": 0.5 }], "color": "#00ff00", "width": 0.05 });
    assert_eq!(on(&img, json!([heart, line])).unwrap().get_pixel(150, 100).0, [0, 255, 0]);
    assert_ne!(on(&img, json!([line, heart])).unwrap().get_pixel(150, 100).0, [0, 255, 0]);
}

// a sticker whose picture is not here is said, not left out
#[test]
fn a_sticker_that_is_not_here_is_an_error() {
    let img = RgbImage::from_pixel(300, 200, Rgb([200; 3]));
    let r = recipe(json!({ "markup": [{ "id": "b", "kind": "sticker", "at": { "x": 0.5, "y": 0.5, "w": 0.5 }, "of": "pic:0123456789abcdef", "tall": 0.5 }] }));
    assert!(drawn(&png(&img), &r, None).is_err());
    assert_eq!(drawn_with(&png(&img), &r, None, &Mine).unwrap().get_pixel(150, 100).0, [0, 0, 255]);
    let own = recipe(json!({ "markup": [{ "id": "b", "kind": "sticker", "at": { "x": 0.5, "y": 0.5, "w": 0.5 }, "of": "own:0123456789abcdef" }] }));
    assert!(drawn_with(&png(&img), &own, None, &Mine).is_err());
}
