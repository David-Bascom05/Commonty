// An export with words matches the editor (photos.md, Editing): the
// reference is the editor's own canvas as the app's walk drew it in the
// window engine (PhotoEditText, WALK_TEXT_REFERENCE), over white, with the
// recipe it saved; the export of that recipe onto a white picture of the
// same size is held to it (measured 2026-12-10: mean difference 21 of 255
// over the inked pixels, 6% of them far apart, from antialiasing and the
// JPEG); words a hundredth of the width to the side are far outside it.
use commonty_photos_core::recipe::Recipe;
use image::RgbImage;

const REFERENCE: &[u8] = include_bytes!("text-reference.png");
const RECIPE: &[u8] = include_bytes!("text-reference.json");

// pixels either one inked, how many each inked, the mean of the largest
// channel difference over them, and the share that differ a lot
fn compare(a: &RgbImage, b: &RgbImage) -> (u32, u32, u32, f64, f64) {
    let inked = |p: &image::Rgb<u8>| p.0.iter().any(|c| 255 - *c > 16);
    let (mut ink, mut ink_a, mut ink_b, mut sum, mut far) = (0, 0, 0, 0u64, 0);
    for (p, q) in a.pixels().zip(b.pixels()) {
        let (da, db) = (inked(p), inked(q));
        if !da && !db {
            continue;
        }
        let d = (0..3).map(|i| (p.0[i] as i32 - q.0[i] as i32).unsigned_abs()).max().unwrap_or(0);
        ink += 1;
        ink_a += u32::from(da);
        ink_b += u32::from(db);
        sum += u64::from(d);
        far += u32::from(d > 96);
    }
    (ink, ink_a, ink_b, sum as f64 / ink.max(1) as f64, far as f64 / ink.max(1) as f64)
}

#[test]
fn an_export_with_words_matches_the_editor() {
    let reference = image::load_from_memory(REFERENCE).unwrap().into_rgb8();
    let recipe: Recipe = serde_json::from_slice(RECIPE).unwrap();
    let (w, h) = reference.dimensions();
    let mut white = Vec::new();
    RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut white), image::ImageFormat::Png)
        .unwrap();
    let exported = image::load_from_memory(&commonty_photos_render::edited(&white, &recipe).unwrap()).unwrap().into_rgb8();
    assert_eq!(exported.dimensions(), (w, h));
    let (_, ink_a, ink_b, mean, far) = compare(&reference, &exported);
    assert!(ink_a > 2000, "the reference has words: {ink_a}");
    assert!((ink_b as f64 / ink_a as f64 - 1.0).abs() < 0.1, "as much ink: {ink_b} against {ink_a}");
    assert!(mean < 30.0 && far < 0.1, "drawn alike: mean {mean:.1}, {:.1}% far apart", far * 100.0);
    // and the comparison sees words out of place
    let mut moved = recipe.clone();
    if let Some(commonty_photos_core::recipe::Mark::Text { at, .. }) = moved.markup.first_mut() {
        at.x += 0.01;
    }
    let off = image::load_from_memory(&commonty_photos_render::edited(&white, &moved).unwrap()).unwrap().into_rgb8();
    let (_, _, _, mean, far) = compare(&reference, &off);
    assert!(mean >= 30.0 || far >= 0.1, "words 1% to the side are told apart: mean {mean:.1}, far {far:.3}");
}

// The editor lays the words over its canvas from `layer`, the export paints
// them with the same glyphs: over the same picture the two match to within
// a step of rounding (each glyph's own versus the layer's one)
#[test]
fn the_editors_layer_is_the_exports_words() {
    let recipe: Recipe = serde_json::from_slice(RECIPE).unwrap();
    let (w, h) = (916u32, 610u32);
    let mut white = Vec::new();
    RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut white), image::ImageFormat::Png)
        .unwrap();
    let Some(commonty_photos_core::recipe::Mark::Text { at, text, color, size, .. }) = recipe.markup.first().cloned() else { panic!("a text mark") };
    let col: Vec<f32> = (0..3).map(|i| u8::from_str_radix(&color[1 + 2 * i..3 + 2 * i], 16).unwrap() as f32).collect();
    let l = commonty_photos_render::layer(&text, at.x * w as f32, at.y * h as f32, size * w as f32).unwrap();
    assert!(l.width > 200 && l.height > 20, "{}x{}", l.width, l.height);
    let mut laid = RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    for y in 0..l.height {
        for x in 0..l.width {
            let a = l.cover[(y * l.width + x) as usize] as f32 / 255.0;
            let p = laid.get_pixel_mut((l.left + x as i64) as u32, (l.top + y as i64) as u32);
            for (v, k) in p.0.iter_mut().zip(&col) {
                *v = (*v as f32 * (1.0 - a) + k * a).round() as u8;
            }
        }
    }
    // the export without its JPEG: the recipe's words painted on white
    let mut painted = RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    commonty_photos_render::paint_words(&mut painted, &text, at.x * w as f32, at.y * h as f32, size * w as f32, [col[0], col[1], col[2]]).unwrap();
    let worst = laid.pixels().zip(painted.pixels()).map(|(p, q)| (0..3).map(|i| (p.0[i] as i32 - q.0[i] as i32).abs()).max().unwrap()).max().unwrap();
    assert!(worst <= 2, "the layer and the export's words differ by {worst}");
    // drawn again for each key typed: quick enough for a frame when built for release
    let t = std::time::Instant::now();
    for _ in 0..10 {
        commonty_photos_render::layer(&text, at.x * w as f32, at.y * h as f32, size * w as f32).unwrap();
    }
    let each = t.elapsed() / 10;
    if !cfg!(debug_assertions) {
        assert!(each < std::time::Duration::from_millis(16), "{each:?} a layer");
    }
    eprintln!("a layer of {:?} in {each:?}", text);
}
