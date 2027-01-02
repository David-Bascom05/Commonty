//! A cut-out (photos.md, Markup: the spec): what is selected and nothing
//! else, as the editor shows it.
use commonty_photos_core::recipe::{Mark, Rect, Recipe};
use commonty_photos_pieces::Bare;
use commonty_photos_render::{sticker, MOST_STICKER};
use commonty_photos_select::Mask;
use image::{Rgb, RgbImage, RgbaImage};

const W: u32 = 400;
const H: u32 = 300;
// a red thing at 100,60, 120 by 80, its upper half orange, on blue
fn photo() -> Vec<u8> {
    let img = RgbImage::from_fn(W, H, |x, y| if (100..220).contains(&x) && (60..140).contains(&y) { Rgb(if y < 100 { [240, 140, 20] } else { [220, 20, 20] }) } else { Rgb([10, 30, 220]) });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
// half the photo's size, its edge soft over four pixels and a little too wide
fn mask() -> Mask {
    let far = |v: i32, a: i32, b: i32| (a - v).max(v - b + 1).max(0);
    Mask::new(W / 2, H / 2, (0..H as i32 / 2).flat_map(|y| (0..W as i32 / 2).map(move |x| (255 - 64 * far(x, 50, 110).max(far(y, 30, 70))).max(0) as u8)).collect()).unwrap()
}
fn cut(r: &Recipe, line: Option<&str>) -> RgbaImage { image::load_from_memory(&sticker(&photo(), r, None, &mask(), line, &Bare).unwrap()).unwrap().into_rgba8() }
fn blue(img: &RgbaImage) -> usize { img.pixels().filter(|p| p.0[3] > 8 && p.0[2] > 120 && p.0[0] < 150).count() }

#[test]
fn it_is_the_thing_alone_without_what_is_behind_it() {
    let img = cut(&Recipe::default(), None);
    let (w, h) = img.dimensions();
    assert!((120..140).contains(&w) && (80..100).contains(&h), "{w} {h}");
    assert_eq!(img.get_pixel(0, 0).0[3], 0);
    assert!(img.get_pixel(w / 2, h / 4).0[1] > 100 && img.get_pixel(w / 2, 3 * h / 4).0[1] < 60);
    assert!(img.pixels().any(|p| (30..220).contains(&p.0[3])), "a soft edge is kept");
    assert_eq!(blue(&img), 0, "at its edge, too");
}

#[test]
fn an_outline_goes_round_it_evenly() {
    let (bare, img) = (cut(&Recipe::default(), None), cut(&Recipe::default(), Some("#00FF00")));
    assert!(img.width() > bare.width() && img.height() > bare.height());
    let green = |x: u32, y: u32| { let p = img.get_pixel(x, y).0; p[3] > 200 && p[1] > 200 && p[0] < 90 };
    let (w, h) = img.dimensions();
    let wide = |n: u32, at: &dyn Fn(u32) -> bool| (0..n).filter(|&i| at(i)).count();
    let all = [wide(w / 2, &|i| green(i, h / 2)), wide(w / 2, &|i| green(w - 1 - i, h / 2)), wide(h / 2, &|i| green(w / 2, i)), wide(h / 2, &|i| green(w / 2, h - 1 - i))];
    assert!(all.iter().all(|n| (2..=7).contains(n)) && all.iter().max().unwrap() - all.iter().min().unwrap() <= 2, "{all:?}");
    assert!(sticker(&photo(), &Recipe::default(), None, &mask(), Some("green"), &Bare).is_err());
}

#[test]
fn it_is_cut_as_the_editor_shows_the_photo() {
    // turned: what was above is at the right
    let r = Recipe { turns: 1, ..Recipe::default() };
    let img = cut(&r, None);
    let (w, h) = img.dimensions();
    assert!(h > w && img.get_pixel(3 * w / 4, h / 2).0[1] > 100 && img.get_pixel(w / 4, h / 2).0[1] < 60);
    // turned, mirrored, straightened and cropped, the mask goes with the photo
    let all = Recipe { turns: 3, flip: true, straighten: 8.0, crop: Some(Rect { x: 0.1, y: 0.1, w: 0.8, h: 0.7 }), ..Recipe::default() };
    let img = cut(&all, None);
    assert!(blue(&img) * 50 < img.pixels().filter(|p| p.0[3] > 8).count(), "{}", blue(&img));
    // cropped away
    let none = Recipe { crop: Some(Rect { x: 0.7, y: 0.6, w: 0.3, h: 0.4 }), ..Recipe::default() };
    assert_eq!(sticker(&photo(), &none, None, &mask(), None, &Bare).unwrap_err(), "nothing is selected there");
}

#[test]
fn what_is_hidden_in_the_photo_is_hidden_in_it_and_what_is_drawn_on_it_is_not_in_it() {
    let hidden = |m: serde_json::Value| cut(&Recipe { markup: vec![serde_json::from_value(m).unwrap()], ..Recipe::default() }, None);
    let (x, y) = (0.25, 0.2);
    let img = hidden(serde_json::json!({ "kind": "cover", "rect": { "x": x, "y": y, "w": 0.3, "h": 0.14 }, "color": "#FFFFFF" }));
    assert!(img.get_pixel(img.width() / 2, img.height() / 4).0[..3].iter().all(|&v| v > 240));
    let blurred = hidden(serde_json::json!({ "kind": "blur", "rect": { "x": x, "y": y, "w": 0.3, "h": 0.27 }, "size": 0.4 }));
    let (w, h) = blurred.dimensions();
    assert!(i32::from(blurred.get_pixel(w / 2, h / 4).0[1]).abs_diff(blurred.get_pixel(w / 2, 3 * h / 4).0[1].into()) < 60);
    let line = Mark::Rect { rect: Rect { x: 0.3, y: 0.25, w: 0.2, h: 0.2 }, color: "#00ff00".into(), width: 0.05, opacity: None };
    assert_eq!(cut(&Recipe { markup: vec![line], ..Recipe::default() }, None), cut(&Recipe::default(), None));
    // hidden in a way only a later version draws: nothing is cut
    let later = Recipe { markup: vec![serde_json::from_value(serde_json::json!({ "kind": "veil", "hides": true })).unwrap()], ..Recipe::default() };
    if later.uncovers() { assert!(sticker(&photo(), &later, None, &mask(), None, &Bare).is_err()); } else { panic!("the example hides nothing"); }
}

#[test]
fn a_large_one_is_kept_smaller() {
    let big = RgbImage::from_pixel(3000, 2000, Rgb([200, 20, 20]));
    let mut out = std::io::Cursor::new(Vec::new());
    big.write_to(&mut out, image::ImageFormat::Png).unwrap();
    let all = Mask::new(30, 20, vec![255; 600]).unwrap();
    let img = image::load_from_memory(&sticker(out.get_ref(), &Recipe::default(), None, &all, None, &Bare).unwrap()).unwrap();
    assert_eq!((img.width(), img.height()), (MOST_STICKER, 933));
}
