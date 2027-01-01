//! Words, stickers and months as Markup and collages both draw them.
use commonty_photos_pieces::{names, put, Bare, Kept, Piece, Place, What, Words};
use commonty_fonts::Shelf;
use image::{Rgb, RgbImage};
use serde_json::{json, Value};
use std::sync::Arc;

fn piece(v: Value) -> Piece { serde_json::from_value(v).unwrap() }
fn sticker(of: &str) -> Value { json!({ "id": "a", "kind": "sticker", "of": of, "at": { "x": 0.5, "y": 0.5, "w": 0.5 } }) }

#[test]
fn every_sticker_of_the_sets_is_drawn_in_its_place() {
    // FONTS_LOOK=<folder>: a sheet of them all, to look at
    let side = 220;
    let all: Vec<&str> = names().collect();
    let mut sheet = RgbImage::from_pixel(8 * side, all.len().div_ceil(8) as u32 * side, Rgb([214, 226, 220]));
    for (i, n) in all.iter().enumerate() {
        let mut p = piece(sticker(&format!("set:{n}")));
        p.at.w = 0.8;
        let d = p.draw(side as f32, &Bare).unwrap();
        let ink = d.rgba.chunks_exact(4).filter(|p| p[3] > 128).count();
        assert!(ink > 300, "{n}: {ink}");
        assert!(d.width <= side + 2 && d.height <= side + 2, "{n}");
        put(&mut sheet, &d, (i as u32 % 8 * side + side / 2) as f32, (i as u32 / 8 * side + side / 2) as f32);
    }
    if let Ok(to) = std::env::var("FONTS_LOOK") { sheet.save(format!("{to}/stickers.png")).unwrap(); }
}

#[test]
fn a_piece_reads_back_as_it_was_and_a_later_kind_is_kept_whole() {
    for v in [sticker("set:heart"), json!({ "id": "b", "kind": "words", "text": "Hi", "size": 0.1, "at": { "x": 0.25, "y": 0.5, "turn": 5.0 }, "opacity": 0.5, "shadow": { "color": "#00000080", "y": 0.0625 } }),
        json!({ "id": "c", "kind": "month", "year": 2027, "month": 3, "font": "inter", "weight": 500, "color": "#101010", "at": { "x": 0.5, "y": 0.5, "w": 0.5 } })] {
        let p = piece(v);
        p.check().unwrap();
        assert_eq!(piece(serde_json::to_value(&p).unwrap()), p);
        assert!(p.draw(400.0, &Bare).unwrap().width > 10);
    }
    // and one it knows, with more to it
    let more = json!({ "id": "e", "at": { "x": 0.5, "y": 0.5 }, "kind": "words", "text": "a", "size": 0.25, "glow": 2 });
    assert_eq!(serde_json::to_value(piece(more)).unwrap()["glow"], 2);
    let later = json!({ "id": "d", "at": { "x": 0.5, "y": 0.5 }, "kind": "hologram", "depth": 3 });
    let p = piece(later.clone());
    assert!(matches!(p.what, What::Newer(_)));
    assert_eq!(serde_json::to_value(&p).unwrap(), later);
    assert_eq!(p.draw(400.0, &Bare).unwrap().width, 0);
}

#[test]
fn what_is_no_piece_is_refused() {
    let words = |k: &str, v: Value| { let mut w = json!({ "kind": "words", "text": "a", "size": 0.1, "at": { "x": 0.5, "y": 0.5 } }); w[k] = v; piece(w) };
    for p in [words("size", json!(9.0)), words("curve", json!(2.0)), words("color", json!("red")), words("font", json!("../../etc")), words("text", json!("a".repeat(3000))),
        piece(sticker("set:nothing")), piece(sticker("http://example.com/a.png")), piece(sticker("own:../secret"))] {
        assert!(p.check().is_err(), "{p:?}");
        assert!(p.draw(100.0, &Bare).is_err());
    }
}

#[test]
fn mirrored_and_see_through() {
    let whole = piece(sticker("set:arrow")).draw(400.0, &Bare).unwrap();
    let mut p = piece(sticker("set:arrow"));
    p.mirror = true;
    p.opacity = 0.5;
    let d = p.draw(400.0, &Bare).unwrap();
    let w = d.width as usize;
    for (i, (a, b)) in whole.rgba.chunks_exact(4).zip(d.rgba.chunks_exact(4)).enumerate() {
        let other = &d.rgba[(i / w * w + w - 1 - i % w) * 4..][..4];
        assert_eq!((f32::from(a[3]) * 0.5).round() as u8, other[3]);
        let _ = b;
    }
}

struct Mine(Vec<u8>);
impl Shelf for Mine { fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { None } }
impl Kept for Mine { fn sticker(&self, of: &str) -> Option<Arc<[u8]>> { of.starts_with("pic:").then(|| self.0.clone().into()) } }

// a cut-out: a red disc on nothing, with a white edge round it
#[test]
fn a_cut_out_has_an_outline_of_its_shape() {
    let img = image::RgbaImage::from_fn(200, 200, |x, y| { let d = (x as f32 - 100.0).hypot(y as f32 - 100.0); image::Rgba([220, 30, 30, if d < 80.0 { 255 } else { 0 }]) });
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let kept = Mine(png.into_inner());
    let of = format!("pic:{}", "ab".repeat(32));
    let mut v = sticker(&of);
    v["outline"] = json!({ "color": "#FFFFFF", "width": 0.05 });
    let d = piece(v).draw(400.0, &kept).unwrap();
    let at = |x: i32, y: i32| { let i = ((y - d.top) as u32 * d.width + (x - d.left) as u32) as usize * 4; [d.rgba[i], d.rgba[i + 1], d.rgba[i + 2], d.rgba[i + 3]] };
    // 200 pixels wide: the disc reaches 80, its edge 90
    assert_eq!(at(0, 0), [220, 30, 30, 255]);
    assert_eq!(at(85, 0), [255, 255, 255, 255]);
    assert_eq!(at(0, -85), [255, 255, 255, 255]);
    assert_eq!(at(95, 0)[3], 0);
    // not on this device: nothing is drawn, and nothing fails
    assert_eq!(piece(sticker(&of)).draw(400.0, &Bare).unwrap().width, 0);
}

// a file that says it is enormous, and one that is no picture
#[test]
fn a_hostile_picture_is_no_sticker() {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend_from_slice(&60_000u32.to_be_bytes());
    png.extend_from_slice(&60_000u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    for bad in [png, b"<svg onload=alert(1)>".to_vec(), Vec::new()] { assert!(commonty_photos_pieces::check_picture(&bad).is_err()); }
}

#[test]
fn words_sizes_are_of_the_page() {
    let w = Words { text: "Summer".into(), size: 0.1, ..Words::default() };
    let (a, b) = (w.box_of(&Bare).unwrap(), Words { size: 0.2, ..w.clone() }.box_of(&Bare).unwrap());
    assert!((b.0 / a.0 - 2.0).abs() < 0.02 && (b.1 / a.1 - 2.0).abs() < 0.02);
    let p = Piece { id: "a".into(), at: Place { x: 0.5, y: 0.5, ..Place::default() }, z: 0.0, opacity: 1.0, mirror: false, locked: false, by: None, what: What::Words(w) };
    let (one, two) = (p.draw(500.0, &Bare).unwrap(), p.draw(1000.0, &Bare).unwrap());
    assert!((two.width as f32 / one.width as f32 - 2.0).abs() < 0.1);
    // longer ones get smaller letters, and stay in their width
    let long = Words { text: "A very long title for a small page".into(), size: 0.1, fit: 0.5, ..Words::default() };
    assert!((long.box_of(&Bare).unwrap().0 - 0.5).abs() < 0.01);
    assert!(Words { text: "Hi".into(), ..long }.box_of(&Bare).unwrap().0 < 0.2);
}
