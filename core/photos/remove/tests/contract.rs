//! What taking something out promises (photos.md, Remove), on made-up photos
//! whose true background is known.
use commonty_photos_core::recipe::{Point, Rect};
use commonty_photos_remove::{clear, fill as made, Gone};
use commonty_photos_select::{spot, Mask, Picture, Why};

// a wall with grain and shade, darker boards below a straight edge
fn wall(w: u32, h: u32) -> Picture {
    let rgb = (0..w * h).map(|i| {
        let (x, y) = (i % w, i / w);
        let grain = ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0 * 0.03;
        let shade = 0.1 * x as f32 / w as f32;
        if y < h * 3 / 5 { [0.5 + shade + grain, 0.45 + shade + grain, 0.4 + grain] } else { let board = if (x / 12) % 2 == 0 { 0.0 } else { 0.05 }; [0.15 + board + grain, 0.1 + board + grain, 0.06 + grain] }
    }).collect();
    Picture::new(w, h, rgb).unwrap()
}
fn with(p: &Picture, on: impl Fn(f32, f32) -> bool, c: [f32; 3]) -> Picture {
    let mut p = p.clone();
    for i in 0..p.rgb.len() { if on((i as u32 % p.w) as f32, (i as u32 / p.w) as f32) { p.rgb[i] = c; } }
    p
}
// the mean difference where `on`
fn off(a: &Picture, b: &Picture, on: impl Fn(f32, f32) -> bool) -> f32 {
    let all: Vec<f32> = (0..a.rgb.len()).filter(|&i| on((i as u32 % a.w) as f32, (i as u32 / a.w) as f32)).map(|i| (0..3).map(|k| (a.rgb[i][k] - b.rgb[i][k]).abs()).sum::<f32>() / 3.0).collect();
    all.iter().sum::<f32>() / all.len() as f32
}

// the picture with it taken out
fn fill(p: &Picture, m: &Mask) -> Result<Picture, Why> { Ok(made(p, m, 0)?.map_or_else(|| p.clone(), |g| g.drawn(p))) }

#[test]
fn a_tap_on_dust_takes_the_dust_and_it_is_gone() {
    let clean = wall(900, 600);
    let dust = |x: f32, y: f32| (x - 300.0).hypot(y - 200.0) <= 5.0;
    let p = with(&clean, dust, [0.12, 0.1, 0.1]);
    // not quite on it
    let m = spot(&p, Point { x: 305.0 / 900.0, y: 204.0 / 600.0 }).unwrap().expect("the dust");
    let (x, y, w, h) = m.bounds().unwrap();
    assert!(x <= 295 && y <= 195 && x + w > 305 && y + h > 205, "all of it: {x} {y} {w} {h}");
    assert!(w <= 20 && h <= 20, "and little more: {w} {h}");
    let t = std::time::Instant::now();
    let out = fill(&p, &m).unwrap();
    println!("a spot filled in {:?}", t.elapsed());
    assert!(off(&out, &clean, dust) < 0.025, "{}", off(&out, &clean, dust));
}

#[test]
fn a_tap_on_a_wire_takes_all_of_the_wire() {
    let clean = wall(900, 600);
    let wire = |x: f32, y: f32| (y - 80.0 - x * 0.2).abs() <= 1.5;
    let p = with(&clean, wire, [0.05, 0.05, 0.06]);
    let m = spot(&p, Point { x: 0.5, y: 170.0 / 600.0 }).unwrap().expect("the wire");
    let covered = (0..p.rgb.len()).filter(|&i| wire((i % 900) as f32, (i / 900) as f32)).filter(|&i| m.cover()[i] > 0).count() as f32;
    let all = (0..p.rgb.len()).filter(|&i| wire((i % 900) as f32, (i / 900) as f32)).count() as f32;
    assert!(covered / all > 0.97, "{}", covered / all);
    assert!(m.part() < 0.03, "{}", m.part());
    let out = fill(&p, &m).unwrap();
    assert!(off(&out, &clean, wire) < 0.03, "{}", off(&out, &clean, wire));
}

#[test]
fn a_tap_on_nothing_or_on_something_large_finds_no_spot() {
    let clean = wall(900, 600);
    assert!(spot(&clean, Point { x: 0.4, y: 0.2 }).unwrap().is_none());
    let large = with(&clean, |x, y| (x - 300.0).hypot(y - 200.0) <= 60.0, [0.1, 0.3, 0.1]);
    assert!(spot(&large, Point { x: 300.0 / 900.0, y: 200.0 / 600.0 }).unwrap().is_none());
    for bad in [Point { x: -0.1, y: 0.5 }, Point { x: 0.5, y: f32::NAN }] { assert!(spot(&clean, bad).is_err()); }
}

#[test]
fn an_edge_goes_on_through_the_hole_and_nothing_else_changes() {
    let clean = wall(600, 400);
    let thing = Rect { x: 0.4, y: 0.45, w: 0.15, h: 0.3 };
    let on = |x: f32, y: f32| (240.0..330.0).contains(&x) && (180.0..300.0).contains(&y);
    let p = with(&clean, on, [0.8, 0.1, 0.5]);
    let m = Mask::outline(600, 400, &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point { x: thing.x + x * thing.w, y: thing.y + y * thing.h })).unwrap();
    let t = std::time::Instant::now();
    let out = fill(&p, &m).unwrap();
    println!("90 by 120 filled in {:?}", t.elapsed());
    // wall above the edge, boards under it, none of the thing anywhere
    let (above, under) = (|x: f32, y: f32| on(x, y) && y < 232.0, |x: f32, y: f32| on(x, y) && y > 248.0);
    assert!(off(&out, &clean, above) < 0.03, "{}", off(&out, &clean, above));
    assert!(off(&out, &clean, under) < 0.045, "{}", off(&out, &clean, under));
    for i in 0..p.rgb.len() { if m.cover()[i] == 0 { assert_eq!(out.rgb[i], p.rgb[i]); } }
    assert_eq!(fill(&p, &m).unwrap(), out, "the same every time");
}

#[test]
fn where_nothing_is_left_it_says_so() {
    let p = wall(64, 48);
    let mut all = Mask::none(64, 48).unwrap();
    assert_eq!(fill(&p, &all).unwrap(), p, "nothing selected");
    all.invert();
    assert!(matches!(fill(&p, &all), Err(Why::Bad(_))));
    assert!(fill(&p, &Mask::none(10, 10).unwrap()).is_err());
    let tiny = Picture::new(1, 1, vec![[0.5; 3]]).unwrap();
    assert!(spot(&tiny, Point { x: 0.5, y: 0.5 }).unwrap().is_none());
}

#[test]
fn what_is_kept_is_small_and_draws_the_same_at_any_size() {
    let (small, large) = (wall(600, 400), |p: &Picture| {
        // each pixel four times
        Picture::new(p.w * 2, p.h * 2, (0..p.w * p.h * 4).map(|i| p.rgb[(i / (p.w * 2) / 2 * p.w + i % (p.w * 2) / 2) as usize]).collect()).unwrap()
    });
    let m = Mask::outline(600, 400, &[(0.3, 0.3), (0.7, 0.3), (0.7, 0.8), (0.3, 0.8)].map(|(x, y)| Point { x, y })).unwrap();
    let p = with(&small, |x, y| m.cover()[(y as u32 * 600 + x as u32) as usize] > 0, [0.9, 0.1, 0.1]);
    let gone = made(&p, &m, 0).unwrap().unwrap();
    let kept = serde_json::to_string(&gone).unwrap();
    println!("240 by 200 pixels taken out are kept in {} bytes", kept.len());
    assert!(kept.len() < 64 << 10, "{}", kept.len());
    let read: Gone = serde_json::from_str(&kept).unwrap();
    assert_eq!(read, gone);
    let (one, two) = (read.drawn(&p), read.drawn(&large(&p)));
    assert!(off(&two, &large(&one), |x, y| (380.0..820.0).contains(&x) && (260.0..620.0).contains(&y)) < 0.02);
    // none of the thing is left, at either size
    for q in [&one, &two] { assert!(q.rgb.iter().all(|c| c[0] - c[1] < 0.3)); }
}

#[test]
fn what_does_not_read_is_refused_and_never_fills_the_memory() {
    let p = wall(200, 150);
    let m = Mask::outline(200, 150, &[(0.4, 0.4), (0.5, 0.4), (0.5, 0.5)].map(|(x, y)| Point { x, y })).unwrap();
    let kept = serde_json::to_value(made(&p, &m, 0).unwrap().unwrap()).unwrap();
    for (name, bad) in [
        ("of", serde_json::json!([100, 100_000])), ("of", serde_json::json!([20, 20])), ("at", serde_json::json!([199, 0, 10, 10])), ("at", serde_json::json!([4_294_967_295u32, 0, 10, 10])),
        ("at", serde_json::json!([0, 0, 0, 0])), ("step", 0.into()), ("step", 4_294_967_295u32.into()), ("cover", "".into()), ("from", "AAAA".into()),
        ("from", kept["cover"].clone()), ("cover", kept["from"].clone()),
    ] {
        let mut v = kept.clone();
        v[name] = bad.clone();
        assert!(serde_json::from_value::<Gone>(v).is_err(), "{name} {bad}");
    }
    // a picture of no size
    let gone: Gone = serde_json::from_value(kept).unwrap();
    gone.draw(&mut [], 0);
    gone.draw(&mut [[0.5; 3]], 1);
}

#[test]
fn what_is_rough_is_not_filled_with_what_is_flat() {
    // grass beside a lawn just as green, and flat
    let rough = |x: u32, y: u32| ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0;
    let clean = Picture::new(600, 300, (0..600 * 300).map(|i| { let (x, y) = (i % 600, i / 600); if x < 340 { [0.1, 0.15 + 0.3 * rough(x, y), 0.03] } else { [0.1, 0.29, 0.03] } }).collect()).unwrap();
    let on = |x: f32, y: f32| (180.0..260.0).contains(&x) && (100.0..200.0).contains(&y);
    let p = with(&clean, on, [0.7, 0.1, 0.5]);
    let m = Mask::new(600, 300, (0..600 * 300).map(|i| if on((i % 600) as f32, (i / 600) as f32) { 255 } else { 0 }).collect()).unwrap();
    for which in 0..3 {
        let out = made(&p, &m, which).unwrap().unwrap().drawn(&p);
        let differ: f32 = (0..p.rgb.len()).filter(|&i| on((i % 600) as f32, (i / 600) as f32)).map(|i| (out.rgb[i][1] - out.rgb[i + 1][1]).abs()).sum::<f32>() / 8000.0;
        println!("result {which}: a change of {differ} from pixel to pixel, the grass 0.1");
        assert!(differ > 0.07, "{differ}");
    }
    assert_ne!(made(&p, &m, 0).unwrap(), made(&p, &m, 1).unwrap(), "another one to choose");
}

// grass with grain, a red ball on it, and light kept from a place beside its foot
fn ball(dim: impl Fn(f32, f32) -> [f32; 3]) -> (Picture, Mask) {
    let on = |x: f32, y: f32| (x - 300.0).hypot(y - 250.0) <= 60.0;
    let rgb = (0..600 * 450).map(|i| {
        let (x, y) = (i % 600, i / 600);
        let grain = ((x as u32).wrapping_mul(7919) ^ (y as u32).wrapping_mul(104_729)).wrapping_mul(2_654_435_761) as f32 / u32::MAX as f32;
        let d = dim(x as f32, y as f32);
        if on(x as f32, y as f32) { [0.6, 0.05, 0.05] } else { std::array::from_fn(|k| [0.12, 0.3, 0.05][k] * (0.6 + 0.8 * grain) * d[k]) }
    }).collect();
    let m = Mask::new(600, 450, (0..600 * 450).map(|i| if on((i % 600) as f32, (i / 600) as f32) { 255 } else { 0 }).collect()).unwrap();
    (Picture::new(600, 450, rgb).unwrap(), m)
}

#[test]
fn a_things_shadow_is_found_and_nothing_else_dark() {
    use commonty_photos_remove::shadow;
    let lies = |x: f32, y: f32| ((x - 360.0) / 90.0).hypot((y - 312.0) / 16.0) <= 1.0;
    let (p, m) = ball(|x, y| if lies(x, y) { [0.38, 0.4, 0.46] } else { [1.0; 3] });
    let t = std::time::Instant::now();
    let s = shadow(&p, &m).unwrap().expect("its shadow");
    println!("a shadow found in {:?}", t.elapsed());
    let (mut hit, mut all, mut wrong) = (0, 0, 0);
    for i in 0..p.rgb.len() {
        let (x, y) = ((i % 600) as f32, (i / 600) as f32);
        if m.cover()[i] > 0 { assert_eq!(s.cover()[i], 0, "never the thing itself"); continue; }
        if lies(x, y) { all += 1; hit += i32::from(s.cover()[i] >= 128); } else if s.cover()[i] >= 128 && ((x - 360.0) / 102.0).hypot((y - 312.0) / 28.0) > 1.0 { wrong += 1; }
    }
    assert!(hit as f32 / all as f32 > 0.93 && (wrong as f32) < 0.05 * all as f32, "{hit} of {all}, {wrong} wrong");
    // none there; something brown there; one that is not at its foot; a dark road that goes on
    let none = |dim: &dyn Fn(f32, f32) -> [f32; 3]| { let (p, m) = ball(dim); assert!(shadow(&p, &m).unwrap().is_none()); };
    none(&|_, _| [1.0; 3]);
    none(&|x, y| if lies(x, y) { [1.0, 0.25, 0.5] } else { [1.0; 3] });
    none(&|x, y| if lies(x - 60.0, y + 190.0) { [0.4; 3] } else { [1.0; 3] });
    none(&|_, y| if (290.0..330.0).contains(&y) { [0.4; 3] } else { [1.0; 3] });
}

// stripes behind a red square that stands in the middle
fn subject() -> (Vec<[f32; 3]>, Mask) {
    let on = |x: u32, y: u32| (160..240).contains(&x) && (100..220).contains(&y);
    let px = (0..400 * 300).map(|i| { let (x, y) = (i % 400, i / 400); if on(x, y) { [0.8, 0.02, 0.02] } else if (x / 4) % 2 == 0 { [0.1, 0.5, 0.1] } else { [0.1, 0.1, 0.5] } }).collect();
    (px, Mask::new(400, 300, (0..400 * 300).map(|i| if on(i % 400, i / 400) { 255 } else { 0 }).collect()).unwrap())
}

#[test]
fn what_is_behind_is_blurred_more_further_away_and_the_subject_stays() {
    use commonty_photos_remove::{behind, Behind};
    let (was, mask) = subject();
    let mut px = was.clone();
    behind(&mut px, 400, &mask, &Behind::Blur(1.0)).unwrap();
    for y in 100..220 { for x in 160..240 { assert_eq!(px[y * 400 + x], was[y * 400 + x]); } }
    // how much is left of the stripes in a row, away from the subject
    let left = |y: usize| { let g = |x: usize| px[y * 400 + x][1]; (20..120).map(g).fold(0.0, f32::max) - (20..120).map(g).fold(1.0, f32::min) };
    let (feet, middle, top) = (left(219), left(190), left(20));
    assert!(feet > 0.3 && middle < feet && top < middle && top < 0.08, "{feet} {middle} {top}");
    // nothing of the red is smeared round it
    assert!(px.iter().enumerate().filter(|(i, _)| mask.cover()[*i] == 0).all(|(_, p)| p[0] < 0.11));
}

#[test]
fn what_is_behind_is_exchanged_and_its_colour_leaves_the_edge() {
    use commonty_photos_remove::{alone, behind, Behind};
    // a red disc on green, its edge mixed of both as a camera has it
    let much = |x: u32, y: u32| (60.5 - (x as f32 - 150.0).hypot(y as f32 - 100.0)).clamp(0.0, 1.0);
    let all = || (0..200u32).flat_map(|y| (0..300u32).map(move |x| (x, y)));
    let px: Vec<[f32; 3]> = all().map(|(x, y)| { let a = much(x, y); [0.7 * a, 0.6 * (1.0 - a), 0.0] }).collect();
    let mask = Mask::new(300, 200, all().map(|(x, y)| (much(x, y) * 255.0).round() as u8).collect()).unwrap();
    let mut blue = px.clone();
    behind(&mut blue, 300, &mask, &Behind::Colour([0.0, 0.0, 1.0])).unwrap();
    for ((x, y), p) in all().zip(&blue) {
        let a = much(x, y);
        assert!((p[0] - 0.7 * a).abs() < 0.03 && p[1] < 0.03 && (p[2] - (1.0 - a)).abs() < 0.03, "{x} {y} {p:?}");
    }
    for ((x, y), (c, a)) in all().zip(alone(&px, 300, &mask).unwrap()) { assert!((a - much(x, y)).abs() < 0.01 && (a < 0.1 || (c[0] > 0.6 && c[1] < 0.08)), "{x} {y} {c:?} {a}"); }
    // another photo, half red and half blue, covers it all
    let other: Vec<[f32; 3]> = (0..100 * 100).map(|i| if i % 100 < 50 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] }).collect();
    let mut with = px.clone();
    behind(&mut with, 300, &mask, &Behind::Photo(100, 100, &other)).unwrap();
    assert!(with[300 * 5 + 5][0] > 0.99 && with[300 * 5 + 295][2] > 0.99);
    assert!(behind(&mut with, 300, &mask, &Behind::Photo(100, 90, &other)).is_err() && behind(&mut with, 300, &mask, &Behind::Blur(2.0)).is_err());
}

// the promise of Sharper: nothing is made up
#[test]
fn what_is_made_clearer_holds_nothing_the_photo_did_not() {
    // a soft pale face with two faint eyes, in noise as strong as they are; and an edge beside it
    let (w, h) = (240usize, 160usize);
    let mut r = 9u32;
    let was: Vec<[f32; 3]> = (0..w * h).map(|i| {
        r ^= r << 13; r ^= r >> 17; r ^= r << 5;
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let dark = |cx: f32, cy: f32| (-((x - cx).powi(2) + (y - cy).powi(2)) / 50.0).exp();
        let face = 0.5 - 0.01 * (dark(50.0, 70.0) + dark(80.0, 70.0)) + ((r % 1000) as f32 / 1000.0 - 0.5) * 0.02;
        let edge = 1.0 / (1.0 + ((180.0 - x) / 2.0).exp());
        [face * (1.0 - 0.8 * edge); 3]
    }).collect();
    let mut now = was.clone();
    clear(&mut now, w as u32, 3.0 / w as f32, 1.0);
    let at = |p: &[[f32; 3]], x: usize, y: usize| p[y * w + x][0];
    for y in 30..130 { for x in 20..140 {
        assert!((at(&now, x, y) - at(&was, x, y)).abs() < 0.004, "the face is as it was: {x} {y} {} {}", at(&was, x, y), at(&now, x, y));
    } }
    // the edge is steeper, and no light or dark line runs beside it
    let step = |p: &[[f32; 3]]| (0..h).map(|y| at(p, 178, y) - at(p, 182, y)).sum::<f32>();
    assert!(step(&now) > 1.3 * step(&was), "{} {}", step(&was), step(&now));
    let (least, most) = was.iter().fold((9.0f32, 0.0f32), |(a, b), p| (a.min(p[0]), b.max(p[0])));
    assert!(now.iter().all(|p| p[0] >= least - 1e-3 && p[0] <= most + 1e-3));
    // what is no blur, no picture or not asked changes nothing
    for (blur, amount) in [(0.0, 1.0), (f32::NAN, 1.0), (0.01, 0.0)] { let mut p = was.clone(); clear(&mut p, w as u32, blur, amount); assert_eq!(p, was); }
    clear(&mut [], 0, 0.01, 1.0);
}
