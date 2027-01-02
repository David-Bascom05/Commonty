//! What Adjust promises (photos.md, Adjust: the spec), measured: the fast way
//! is the exact sums, the preview is the export, no light edge round a dark
//! shape, no steps in a grey ramp, what one slider takes past white another
//! brings back, and every slider does something to both sides of 0.
use commonty_photos_core::{recipe::Recipe, tools::Tool};
use commonty_photos_render::light::{luminance, Picture};
use commonty_photos_render::stages::Photo;
use image::{Rgb, RgbImage};
use serde_json::{json, Value};

const SLIDERS: [&str; 11] = ["contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation", "clarity", "dehaze"];

fn with(set: &[(&str, f32)]) -> Recipe { let mut r = Recipe::default(); for (n, v) in set { r.set(n, Some(Tool::new(1, json!({ "amount": v })))); } r }
fn and(mut r: Recipe, n: &str, v: Value) -> Recipe { r.set(n, Some(Tool::new(1, v))); r.check().unwrap(); r }
fn curves() -> Value { json!({ "light": [[0, 0.02], [0.25, 0.15], [0.75, 0.88], [1, 1]], "red": [[0, 0], [0.5, 0.6], [1, 1]], "blue": [[0, 0.1], [1, 0.9]] }) }
fn mixer() -> Value { json!({ "red": [40, 50, -20], "blue": [-60, 100, -50], "green": [0, -100, 40], "orange": [10, 20, 30] }) }
fn strong() -> Vec<Recipe> {
    vec![
        with(&[("exposure", 1.5), ("highlights", -100.0), ("shadows", 100.0), ("whites", -40.0), ("blacks", 30.0), ("contrast", 60.0), ("temperature", 100.0), ("tint", -50.0), ("vibrance", 100.0), ("clarity", 100.0)]),
        with(&[("exposure", -2.0), ("highlights", 100.0), ("shadows", -100.0), ("whites", 100.0), ("blacks", -100.0), ("contrast", -100.0), ("temperature", -100.0), ("saturation", 100.0), ("clarity", -100.0), ("dehaze", 100.0)]),
        and(and(with(&[("vibrance", -60.0), ("dehaze", -100.0)]), "curves", curves()), "mixer", mixer()),
        with(&[("exposure", 5.0), ("highlights", -100.0)]),
        with(&[("noise", 60.0), ("sharpen", 60.0), ("contrast", 30.0)]),
    ]
}

// a made-up place: a bright sky with a sun, dark trees before it, a wall with
// a pattern, colours of every hue, and grain
fn scene(w: u32, h: u32) -> RgbImage {
    let (fw, fh) = (w as f32, h as f32);
    RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / fw, y as f32 / fh);
        let grain = ((x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177) >> 28) as f32 / 15.0 - 0.5;
        let c = if (u - 0.8).hypot((v - 0.15) * fh / fw) < 0.05 { [255.0; 3] }
            else if v < 0.5 + 0.1 * (u * 20.0).sin() * (u * 7.0).cos() { [150.0 + 90.0 * v, 185.0 + 80.0 * v, 235.0 + 20.0 * v] }
            else if u < 0.4 { let t = ((u * 90.0).sin() * (v * 70.0).cos() + 1.0) * 18.0; [12.0 + t, 20.0 + t * 1.2, 8.0 + t * 0.5] }
            else if u < 0.7 { let t = if ((u * 60.0) as i32 + (v * 60.0) as i32) % 2 == 0 { 40.0 } else { 0.0 }; [150.0 + t, 110.0 + t, 90.0 + t] }
            else { let a = (u - 0.7) * 20.94; [128.0 + 120.0 * a.cos(), 128.0 + 120.0 * (a - 2.094).cos(), 128.0 + 120.0 * (a + 2.094).cos()] };
        Rgb(c.map(|c| (c + grain * 4.0).round().clamp(0.0, 255.0) as u8))
    })
}

// --- the difference of two colours as people see it: CIEDE2000 (Sharma and
// others' formulation), of sRGB levels
fn lab(c: [f64; 3]) -> [f64; 3] {
    let l = c.map(|v| { let v = v / 255.0; if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } });
    let x = (0.412_456_4 * l[0] + 0.357_576_1 * l[1] + 0.180_437_5 * l[2]) / 0.950_47;
    let y = 0.212_672_9 * l[0] + 0.715_152_2 * l[1] + 0.072_175 * l[2];
    let z = (0.019_333_9 * l[0] + 0.119_192 * l[1] + 0.950_304_1 * l[2]) / 1.088_83;
    let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
    [116.0 * f(y) - 16.0, 500.0 * (f(x) - f(y)), 200.0 * (f(y) - f(z))]
}
fn de2000([l1, a1, b1]: [f64; 3], [l2, a2, b2]: [f64; 3]) -> f64 {
    let p7 = |c: f64| (c.powi(7) / (c.powi(7) + 25f64.powi(7))).sqrt();
    let g = 1.5 - 0.5 * p7((a1.hypot(b1) + a2.hypot(b2)) / 2.0);
    let (a1, a2) = (a1 * g, a2 * g);
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |a: f64, b: f64| if a == 0.0 && b == 0.0 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) };
    let (h1, h2) = (hue(a1, b1), hue(a2, b2));
    let dh = if c1 * c2 == 0.0 { 0.0 } else { let d = h2 - h1; if d > 180.0 { d - 360.0 } else if d < -180.0 { d + 360.0 } else { d } };
    let (dl, dc, dh2) = (l2 - l1, c2 - c1, 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin());
    let (l, c) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
    let h = if c1 * c2 == 0.0 { h1 + h2 } else if (h1 - h2).abs() <= 180.0 { (h1 + h2) / 2.0 } else if h1 + h2 < 360.0 { (h1 + h2 + 360.0) / 2.0 } else { (h1 + h2 - 360.0) / 2.0 };
    let cos = |d: f64| d.to_radians().cos();
    let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0) - 0.2 * cos(4.0 * h - 63.0);
    let rt = -2.0 * p7(c) * (60.0 * (-((h - 275.0) / 25.0).powi(2)).exp()).to_radians().sin();
    let sl = 1.0 + 0.015 * (l - 50.0).powi(2) / (20.0 + (l - 50.0).powi(2)).sqrt();
    let (x, y, z) = (dl / sl, dc / (1.0 + 0.045 * c), dh2 / (1.0 + 0.015 * c * t));
    (x * x + y * y + z * z + rt * y * z).sqrt()
}
// a photo with no haze keeps what is in its shadows: a grey of 24 was black
// from Dehaze 10 on
#[test]
fn dehaze_takes_no_shadow_to_black_where_there_is_no_haze() {
    // black to white from left to right, and no haze over it
    let img = RgbImage::from_fn(256, 64, |x, _| Rgb([x as u8; 3]));
    let p = Photo::of(&img, (256, 64));
    for much in [10.0, 50.0, 100.0] {
        let out = p.draw(&with(&[("dehaze", much)])).unwrap();
        let at = |x: u32| out.get_pixel(x, 30)[0];
        assert!(at(24) >= 12 && at(24) < 24, "{much}: {}", at(24));
        for x in 1..256 { assert!(at(x) >= at(x - 1) && at(x) - at(x - 1) <= 4, "{much}: a step at {x}"); }
    }
}

// as Lightroom's toned black and white presets are made
#[test]
fn a_photo_in_grey_is_toned_by_the_curves_of_its_colours() {
    let p = Photo::of(&scene(160, 120), (160, 120));
    let r = and(with(&[("saturation", -100.0)]), "curves", json!({ "red": [[0, 0], [0.5, 0.6], [1, 1]], "blue": [[0, 0], [0.5, 0.4], [1, 1]] }));
    let out = p.draw(&r).unwrap();
    let warm = out.pixels().filter(|p| i32::from(p[0]) > i32::from(p[2]) + 10).count();
    assert!(warm * 2 > out.pixels().len(), "{warm}");
}

#[test]
fn the_measure_itself_is_right() {
    // three of Sharma, Wu and Dalal's published pairs
    for (a, b, d) in [([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425), ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492), ([90.8027, -2.0831, 1.441], [91.1528, -1.6435, 0.0447], 1.4441)] {
        assert!((de2000(a, b) - d).abs() < 1e-4, "{}", de2000(a, b));
    }
}

// the slow way and the fast one: through the picture of floats, and straight
// to the screen's
#[test]
fn one_way_to_draw_is_the_other() {
    let img = scene(640, 427);
    let photo = Photo::of(&img, (640, 427));
    for r in strong() { assert!(photo.draw(&r).unwrap() == photo.light(&r).unwrap().shown()); }
}

// what one sees is what one gets: a small preview against the export of the
// whole photo made as small, surroundings and all
#[test]
fn the_preview_is_the_export() {
    let big = scene(2400, 1600);
    let whole = Picture::of(&big);
    let export = Photo::of(&big, (2400, 1600));
    let preview = Photo::taken(whole.small(800), (2400, 1600));
    for (n, r) in strong().iter().enumerate() {
        // (exports are compared as light, made smaller the same way)
        let (a, b) = (export.light(r).unwrap().small(800).shown(), preview.light(r).unwrap().shown());
        let mut d: Vec<f64> = a.pixels().zip(b.pixels()).map(|(a, b)| de2000(lab(a.0.map(f64::from)), lab(b.0.map(f64::from)))).collect();
        d.sort_by(f64::total_cmp);
        let (mean, most) = (d.iter().sum::<f64>() / d.len() as f64, d[d.len() * 99 / 100]);
        eprintln!("edit {n}: preview against export, mean {mean:.3}, 99 of 100 within {most:.2}");
        assert!(mean < 1.0, "{n}: {mean}");
    }
}

// a dark shape before a bright place, for edges of every height: neither side
// gets lighter or darker towards the other
#[test]
fn no_light_edge_round_a_dark_shape() {
    let mut worst = [("", 0i32, 0u8, 0u8, 0usize); 5];
    for (d, b) in [(8u8, 250u8), (20, 230), (40, 200), (60, 120), (90, 130), (100, 125), (110, 160), (118, 130), (180, 210), (200, 245), (30, 45)] {
        let img = RgbImage::from_fn(600, 400, |x, y| Rgb([if (200..400).contains(&x) && y > 120 { d } else { b }; 3]));
        let photo = Photo::of(&img, (2400, 1600));
        for (i, (n, v)) in [("highlights", -100.0), ("shadows", 100.0), ("clarity", 100.0), ("clarity", -100.0), ("dehaze", 100.0)].into_iter().enumerate() {
            let out = photo.draw(&with(&[(n, v)])).unwrap();
            // along a row through the shape, and down a column into it
            let row: Vec<(u8, i32)> = (0..600).map(|x| (img.get_pixel(x, 300)[0], i32::from(out.get_pixel(x, 300)[0]))).collect();
            let far = |v: u8| row.iter().enumerate().filter(|(x, p)| p.0 == v && (*x == 0 || *x == 300)).map(|(_, p)| p.1).next().unwrap();
            for (x, (was, now)) in row.iter().enumerate() {
                let off = (now - far(*was)).abs();
                if off > worst[i].1 { worst[i] = (n, off, d, b, x); }
            }
        }
    }
    eprintln!("edges, in levels: {worst:?}");
    for w in worst { assert!(w.1 <= 2, "{w:?}"); }
}

// a grey ramp in linear light, finer than a screen's levels: every level
// follows the one before, none is skipped where the edit's own slope allows
#[test]
fn a_grey_ramp_has_no_steps_and_stays_grey() {
    let n = 4096;
    let photo = Photo::taken(Picture { width: n, height: 8, px: (0..n * 8).map(|i| { let y = (i % n) as f32 / (n - 1) as f32; [if y <= 0.040_45 { y / 12.92 } else { ((y + 0.055) / 1.055).powf(2.4) }; 3] }).collect() }, (n, 8));
    for name in SLIDERS.into_iter().chain(["exposure"]).filter(|n| !["temperature", "tint"].contains(n)) {
        for v in [-100.0, 100.0] {
            let out = photo.draw(&with(&[(name, if name == "exposure" { v / 50.0 } else { v })])).unwrap();
            let row: Vec<[u8; 3]> = (0..n).map(|x| out.get_pixel(x, 4).0).collect();
            for (x, w) in row.windows(2).enumerate() {
                assert!(w[1][0] >= w[0][0] && w[1][0] - w[0][0] <= 1, "{name} {v}: {} to {} at {x}", w[0][0], w[1][0]);
                assert!(w[0].iter().all(|c| c.abs_diff(w[0][0]) <= 1), "{name} {v}: {:?}", w[0]);
            }
        }
    }
}

// (the warmth slider this replaces did nothing below 0)
#[test]
fn every_slider_does_something_on_both_sides_and_nothing_at_0() {
    let img = scene(320, 213);
    let photo = Photo::of(&img, (320, 213));
    let mean = |i: &RgbImage| { let mut s = [0f64; 3]; for p in i.pixels() { for k in 0..3 { s[k] += f64::from(p[k]); } } s.map(|v| v / f64::from(i.width() * i.height())) };
    for n in SLIDERS {
        let (lo, hi) = (photo.draw(&with(&[(n, -60.0)])).unwrap(), photo.draw(&with(&[(n, 60.0)])).unwrap());
        for i in [&lo, &hi] { let d = i.as_raw().iter().zip(img.as_raw()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / img.as_raw().len() as f64; assert!(d > 0.4, "{n}: {d}"); }
        assert!(lo != hi);
        assert_eq!(photo.draw(&with(&[(n, 0.0)])).unwrap(), img, "{n}");
    }
    let (cold, warm) = (mean(&photo.draw(&with(&[("temperature", -50.0)])).unwrap()), mean(&photo.draw(&with(&[("temperature", 50.0)])).unwrap()));
    let was = mean(&img);
    assert!(cold[2] > was[2] + 3.0 && cold[0] < was[0] - 3.0 && warm[0] > was[0] + 3.0 && warm[2] < was[2] - 3.0, "{cold:?} {was:?} {warm:?}");
    let grey = Photo::of(&RgbImage::from_pixel(8, 8, Rgb([128; 3])), (8, 8));
    for (n, v) in [("temperature", -100.0), ("temperature", 100.0), ("tint", 100.0), ("tint", -100.0)] {
        let l = luminance(grey.light(&with(&[(n, v)])).unwrap().px[0]);
        assert!((l - luminance(grey.light(&Recipe::default()).unwrap().px[0])).abs() < 1e-4, "a grey is as light as before");
    }
}

#[test]
fn a_sky_made_too_bright_comes_back() {
    let sky = RgbImage::from_fn(600, 400, |x, _| Rgb([(170 + x / 10) as u8, (190 + x / 12) as u8, (220 + x / 24) as u8]));
    let photo = Photo::of(&sky, (600, 400));
    let lost = |i: &RgbImage| i.pixels().filter(|p| p.0.iter().all(|v| *v == 255)).count();
    let up = photo.draw(&with(&[("exposure", 1.0)])).unwrap();
    let back = photo.draw(&with(&[("exposure", 1.0), ("highlights", -100.0)])).unwrap();
    assert!(lost(&up) > 150_000 && lost(&back) == 0, "{} {}", lost(&up), lost(&back));
}

// --- what is fine
// grey noise of so many levels about 0, the same every time: sums of made-up
// numbers, near enough a bell
fn noise(i: u32) -> f32 {
    let mut s = i.wrapping_mul(2_654_435_761) ^ 0x9e37_79b9;
    (0..6).map(|_| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s as f32 / u32::MAX as f32 - 0.5 }).sum::<f32>() * 1.414
}
fn noisy(img: &RgbImage, levels: f32) -> RgbImage {
    let w = img.width();
    RgbImage::from_fn(w, img.height(), |x, y| { let p = img.get_pixel(x, y); Rgb([0, 1, 2].map(|k| (f32::from(p[k]) + levels * noise((y * w + x) * 3 + k as u32 + 1)).round().clamp(0.0, 255.0) as u8)) })
}
fn off(a: &RgbImage, b: &RgbImage) -> f64 { (a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum::<f64>() / a.as_raw().len() as f64).sqrt() }
// each pixel a mean of itself and its four, `k` of them: the simplest way to
// less noise, which what we do is held against
fn blurred(img: &RgbImage, k: f32) -> RgbImage {
    let (w, h) = img.dimensions();
    RgbImage::from_fn(w, h, |x, y| {
        let at = |x: u32, y: u32, c: usize| f32::from(img.get_pixel(x.min(w - 1), y.min(h - 1))[c]);
        Rgb([0, 1, 2].map(|c| ((1.0 - k) * at(x, y, c) + k / 4.0 * (at(x.saturating_sub(1), y, c) + at(x + 1, y, c) + at(x, y.saturating_sub(1), c) + at(x, y + 1, c))).round() as u8))
    })
}
// what there is to lose: fine stripes and squares, faint and strong, and flat places
fn chart() -> RgbImage {
    RgbImage::from_fn(512, 512, |x, y| {
        let (n, strong) = ([2, 3, 4, 6][(x / 128) as usize], [6.0, 14.0, 30.0, 60.0][(y / 128) as usize]);
        let (i, j) = (x % 128, y % 128);
        let v = if !(16..112).contains(&i) || !(16..112).contains(&j) { 0.0 } else if j < 64 { if i / n % 2 == 0 { strong } else { -strong } } else if (i / n + j / n) % 2 == 0 { strong } else { -strong };
        Rgb([118.0 + v, 124.0 + v, 110.0 + v].map(|v: f32| v as u8))
    })
}

#[test]
fn noise_goes_and_detail_stays_more_than_with_a_blur_that_takes_as_much_detail() {
    let (clean, flat) = (chart(), RgbImage::from_pixel(256, 256, Rgb([120, 126, 112])));
    for levels in [4.0, 8.0] {
        for much in [40.0, 100.0] {
            let r = with(&[("noise", much)]);
            let draw = |i: &RgbImage| Photo::of(i, i.dimensions()).draw(&r).unwrap();
            // detail lost: how far a clean picture is off; noise left: in a flat place
            let (lost, left) = (off(&draw(&clean), &clean), off(&draw(&noisy(&flat, levels)), &flat));
            let (was, all) = (off(&noisy(&flat, levels), &flat), off(&draw(&noisy(&clean, levels)), &clean));
            // the blur that loses as much
            let (mut a, mut b) = (0.0, 0.8);
            for _ in 0..12 { let k = (a + b) / 2.0; if off(&blurred(&clean, k), &clean) < lost { a = k } else { b = k } }
            let (other, other_all) = (off(&blurred(&noisy(&flat, levels), b), &flat), off(&blurred(&noisy(&clean, levels), b), &clean));
            eprintln!("noise of {was:.1} levels, slider {much}: {left:.1} left, {lost:.1} of detail lost; the blur that loses as much leaves {other:.1}; off in all {all:.1}, blur {other_all:.1}");
            assert!(left < other, "{left} {other}");
            assert!(all < off(&noisy(&clean, levels), &clean), "better than it was");
        }
    }
}

#[test]
fn sharpening_makes_fine_things_clearer_without_a_light_line_or_more_noise() {
    let r = with(&[("sharpen", 100.0)]);
    let differ = |i: &RgbImage| { let (w, h) = i.dimensions(); let mut s = 0.0; for y in 0..h { for x in 1..w { s += f64::from(i.get_pixel(x, y)[1].abs_diff(i.get_pixel(x - 1, y)[1])); } } s / f64::from(w * h) };
    // an edge a lens made soft
    let soft = blurred(&blurred(&blurred(&chart(), 0.8), 0.8), 0.8);
    let out = Photo::of(&soft, soft.dimensions()).draw(&r).unwrap();
    let (a, b) = (differ(&soft), differ(&out));
    eprintln!("sharpened: differences of neighbours from {a:.2} to {b:.2} levels");
    assert!(b > a * 1.25);
    for (d, l) in [(8u8, 250u8), (40, 200), (100, 125), (200, 245)] {
        let img = RgbImage::from_fn(300, 200, |x, _| Rgb([if x < 148 { d } else if x > 152 { l } else { (f32::from(d) + f32::from(l - d) * (x - 147) as f32 / 6.0) as u8 }; 3]));
        let out = Photo::of(&img, (300, 200)).draw(&r).unwrap();
        for x in 0..300 { let v = out.get_pixel(x, 100)[0]; assert!(v + 2 >= d && v <= l.saturating_add(2), "{d} {l}: {v} at {x}"); }
    }
    let flat = RgbImage::from_pixel(256, 256, Rgb([120; 3]));
    let n = noisy(&flat, 1.0);
    let (was, now) = (off(&n, &flat), off(&Photo::of(&n, (256, 256)).draw(&r).unwrap(), &flat));
    eprintln!("noise of {was:.2} levels is {now:.2} once sharpened");
    assert!(now < was * 1.6, "{was} {now}");
}

// what the slow stages made is kept while another slider moves, and only then
#[test]
fn what_is_kept_is_never_another_edits() {
    let img = noisy(&scene(320, 213), 6.0);
    let photo = Photo::of(&img, (320, 213));
    let edits = [with(&[("noise", 50.0)]), with(&[("noise", 50.0), ("exposure", 1.0)]), with(&[("exposure", 1.0)]), with(&[("noise", 80.0), ("exposure", 1.0)]), with(&[("noise", 50.0), ("shadows", 60.0), ("sharpen", 50.0)])];
    for i in [0, 1, 2, 3, 4, 1, 0, 4, 2] { assert!(photo.draw(&edits[i]).unwrap() == Photo::of(&img, (320, 213)).draw(&edits[i]).unwrap(), "{i}"); }
}

// numbers, kept in docs/design/photos-editor.md: cargo test --release -p commonty-photos-render --test adjust -- --ignored --nocapture
#[test]
#[ignore = "measures time, in a release build"]
fn how_long_a_drag_takes() {
    let img = scene(2016, 1512);
    let photo = Photo::of(&img, (4032, 3024));
    let time = |name: &str, r: &Recipe| {
        let mut t: Vec<f64> = (0..15).map(|_| { let at = std::time::Instant::now(); std::hint::black_box(photo.draw(r).unwrap()); at.elapsed().as_secs_f64() * 1000.0 }).collect();
        t.sort_by(f64::total_cmp);
        println!("{name}: {:.1} ms, at worst {:.1}", t[7], t[14]);
    };
    time("exposure", &with(&[("exposure", 1.0)]));
    for n in SLIDERS { time(n, &with(&[(n, 50.0)])); }
    time("sharpen", &with(&[("sharpen", 50.0)]));
    time("noise, kept", &with(&[("noise", 50.0), ("exposure", 1.0)]));
    let t: Vec<f64> = (1..6).map(|i| { let at = std::time::Instant::now(); std::hint::black_box(photo.draw(&with(&[("noise", i as f32 * 15.0)])).unwrap()); at.elapsed().as_secs_f64() * 1000.0 }).collect();
    println!("noise itself moved: {t:.0?} ms");
    let auto = |p: &Photo| { let at = std::time::Instant::now(); std::hint::black_box(p.auto(1.0)); at.elapsed().as_secs_f64() * 1000.0 };
    println!("Auto: {:.1} ms, and the photo taken in first: {:.1} ms", auto(&photo), { let at = std::time::Instant::now(); auto(&Photo::of(&img, (4032, 3024))); at.elapsed().as_secs_f64() * 1000.0 });
    time("curves", &and(Recipe::default(), "curves", curves()));
    time("mixer", &and(Recipe::default(), "mixer", mixer()));
    let mask = |shape| and(Recipe::default(), "masks", serde_json::json!({ "list": [{ "shape": shape, "tools": { "exposure": { "v": 1, "amount": 1 }, "shadows": { "v": 1, "amount": 40 } } }] }));
    time("a mask, round", &mask(serde_json::json!({ "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.2], "soft": 0.5 })));
    time("a mask, painted", &mask(serde_json::json!({ "kind": "brush", "strokes": [{ "size": 0.1, "soft": 0.5, "at": (0..200).map(|i| [i as f32 / 200.0, (i % 20) as f32 / 20.0]).collect::<Vec<_>>() }] })));
    time("a mask, by colour", &mask(serde_json::json!({ "kind": "colour", "of": [60, 110, 200], "wide": 0.4 })));
    for (i, r) in strong().iter().enumerate() { time(&format!("strong edit {i}"), r); }
}
