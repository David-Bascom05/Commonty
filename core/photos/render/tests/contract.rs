//! What rendering promises the store and the app: renditions of a photo or
//! a raw's preview, upright and at their sizes, made the same every time;
//! exports as the recipe says, bad recipes refused; the editor's text layer
//! covers exactly what an export paints.
use commonty_photos_core::raw;
use commonty_photos_core::recipe::{Rect, Recipe};
use commonty_photos_render::{edited, layer, make, paint_words, picture, sample, sheet, SHEET_ACROSS, SHEET_CELL, SHEET_MOST};

fn size(j: &[u8]) -> (u32, u32) {
    let i = image::load_from_memory(j).unwrap();
    (i.width(), i.height())
}

#[test]
fn a_sample_is_a_jpeg_of_the_size_asked() {
    assert_eq!(size(&sample(320, 200, 40)), (320, 200));
    assert_eq!(sample(320, 200, 40), sample(320, 200, 40));
}

#[test]
fn renditions_are_the_same_bytes_every_time() {
    let p = sample(900, 600, 10);
    let (a, b) = (make(&p).unwrap(), make(&p).unwrap());
    assert_eq!((a.grid, a.grid2x, a.screen, a.half), (b.grid, b.grid2x, b.screen, b.half));
    // make on a plain photo is picture at its own orientation
    let c = picture(&p, 1).unwrap();
    assert_eq!((c.width, c.height), (900, 600));
    assert_eq!(size(&c.grid), (256, 256));
}

#[test]
fn a_raw_is_drawn_from_its_preview_turned_upright() {
    // orientation 6: stored landscape, shot portrait
    let nef = raw::sample(&sample(800, 600, 200), 6, "2025:12:01 10:00:00");
    let r = make(&nef).unwrap();
    assert_eq!((r.width, r.height), (600, 800));
    assert_eq!(size(&r.screen), (600, 800));
}

#[test]
fn an_export_turns_and_crops_as_the_recipe_says() {
    let p = sample(400, 300, 60);
    assert_eq!(size(&edited(&p, &Recipe::default()).unwrap()), (400, 300));
    assert_eq!(size(&edited(&p, &Recipe { turns: 1, ..Default::default() }).unwrap()), (300, 400));
    let half = Recipe { crop: Some(Rect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }), ..Default::default() };
    assert_eq!(size(&edited(&p, &half).unwrap()), (200, 300));
}

#[test]
fn an_export_refuses_a_bad_recipe_and_a_file_it_cannot_draw() {
    let p = sample(64, 64, 0);
    assert!(edited(&p, &Recipe { turns: 9, ..Default::default() }).is_err());
    assert!(edited(&p, &Recipe { contrast: f32::INFINITY, ..Default::default() }).is_err());
    assert!(edited(b"\0\0\0\x18ftypmp42 a video", &Recipe::default()).is_err());
    assert!(edited(b"\xff\xd8\xff junk", &Recipe::default()).is_err());
}

#[test]
fn the_editors_layer_covers_what_an_export_paints() {
    let l = layer("Hi", 10.0, 60.0, 40.0).unwrap();
    assert!(l.width > 0 && l.height > 0 && l.cover.len() == (l.width * l.height) as usize);
    let mut img = image::RgbImage::from_pixel(200, 100, image::Rgb([255, 255, 255]));
    paint_words(&mut img, "Hi", 10.0, 60.0, 40.0, [0.0, 0.0, 0.0]).unwrap();
    let inside = |x: u32, y: u32| {
        let (x, y) = (i64::from(x), i64::from(y));
        x >= l.left && y >= l.top && x < l.left + i64::from(l.width) && y < l.top + i64::from(l.height)
    };
    let mut painted = 0;
    for (x, y, p) in img.enumerate_pixels() {
        if p.0 != [255, 255, 255] {
            painted += 1;
            assert!(inside(x, y), "paint at {x},{y} outside the layer");
        }
    }
    assert!(painted > 0);
    // no words, no layer
    assert_eq!(layer("", 0.0, 0.0, 20.0).unwrap().width, 0);
}

#[test]
fn a_sheet_holds_each_tile_in_its_place_and_leaves_a_missing_one_grey() {
    let flat = |c: [u8; 3]| {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(256, 256, image::Rgb(c)).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    };
    let mut tiles: Vec<Option<Vec<u8>>> = (0..SHEET_ACROSS as u8 + 2).map(|k| Some(flat([k * 25, 0, 200]))).collect();
    tiles[3] = None;
    tiles[4] = Some(b"not a picture".to_vec());
    let s = image::load_from_memory(&sheet(&tiles).unwrap()).unwrap().into_rgb8();
    assert_eq!((s.width(), s.height()), (SHEET_ACROSS * SHEET_CELL, 2 * SHEET_CELL));
    for i in 0..tiles.len() as u32 {
        let p = s.get_pixel(i % SHEET_ACROSS * SHEET_CELL + SHEET_CELL / 2, i / SHEET_ACROSS * SHEET_CELL + SHEET_CELL / 2).0;
        let want = if i == 3 || i == 4 { [225, 228, 226] } else { [i as u8 * 25, 0, 200] };
        assert!(p.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 8), "{i}: {p:?}, not {want:?}");
    }
    // never more than its most, whatever is asked
    assert!(sheet(&[]).is_err());
    assert!(sheet(&vec![None; SHEET_MOST + 1]).is_err());
}

// The editor's preview and the export are the same sums (photos.md, Adjust)
#[test]
fn the_preview_and_the_export_are_drawn_alike() {
    use commonty_photos_core::{recipe::{Rect, Recipe}, tools::Tool};
    use image::{Rgb, RgbImage};
    let img = RgbImage::from_fn(300, 200, |x, y| Rgb([(x * 255 / 299) as u8, (y * 255 / 199) as u8, ((x + y) % 256) as u8]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut r = Recipe::default();
    r.set("exposure", Some(Tool::new(1, serde_json::json!({ "amount": 0.8 }))));
    let seen = commonty_photos_render::Photo::of(&img, (300, 200)).draw(&r).unwrap();
    // `Deep` is the export before its JPEG
    let all = |r: &Recipe| commonty_photos_render::Deep::edited(png.get_ref(), r).unwrap().pixels(0, 0, &Recipe::default()).unwrap().2;
    let square = |img: &RgbImage, x0: u32, y0: u32| (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).flat_map(|(x, y)| img.get_pixel(x0 + x, y0 + y).0).collect::<Vec<u8>>();
    assert_eq!(all(&r), square(&seen, 0, 0));
    assert_ne!(seen, img);
    // cropped, every pixel left is the one seen there before
    r.crop = Some(Rect { x: 0.5, y: 0.25, w: 0.5, h: 0.5 });
    assert_eq!(all(&r), square(&seen, 150, 50));
    // and the eyedropper reads what is seen
    r.crop = None;
    assert_eq!(commonty_photos_render::Deep::open(png.get_ref()).unwrap().pixels(1, 1, &r).unwrap().2, square(&seen, 64, 64));
}

#[test]
fn a_photo_is_not_shown_where_what_it_hides_cannot_be_drawn() {
    let r: commonty_photos_core::recipe::Recipe = serde_json::from_str(r#"{"tools":{"cover":{"v":1,"hides":true}}}"#).unwrap();
    assert!(commonty_photos_render::edited(&commonty_photos_render::sample(64, 64, 9), &r).unwrap_err().contains("newer version"));
}
