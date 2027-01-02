//! Portrait's hair on made-up people: a flaw and its twin without it, as in
//! portrait.rs, on each of Monk's ten skin tones and on dark and fair hair.
use commonty_photos_core::{found::Found, recipe::Recipe, tools::Tool};
use commonty_photos_render::{Photo, RgbImage};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};

const DARK: [u8; 3] = [46, 32, 24];
const FAIR: [u8; 3] = [168, 130, 84];

struct Drawn { img: RgbImage, found: Found }
fn drawn(l: &Look) -> Drawn { let m = make(l); Drawn { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), found: m.found } }
fn with(d: &Drawn, set: &Value) -> RgbImage {
    let mut one = set.clone();
    one["person"] = json!(1);
    one["found"] = serde_json::to_value(&d.found.people[0]).unwrap();
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": [one] }))));
    r.check().unwrap();
    Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap()
}
fn log(v: u8) -> f32 { let v = f32::from(v) / 255.0; (if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } + 0.004).ln() }
fn far(a: [u8; 3], b: [u8; 3]) -> f32 { (0..3).map(|c| (log(a[c]) - log(b[c])).abs()).sum::<f32>() / 3.0 }
fn look(tone: usize, hair: [u8; 3]) -> Look { Look { tone, hair, width: 540, height: 660, scale: 18.0, shine: 0.0, ..Look::default() } }

// the part of a flaw that goes, and how much changes where it is not
fn taken(name: &str, hair: [u8; 3], flaw: &dyn Fn(&mut Look), set: Value, least: f32, tones: std::ops::RangeInclusive<usize>) {
    let mut out = Vec::new();
    for tone in tones {
        let clean = look(tone, hair);
        let mut flawed = clean.clone();
        flaw(&mut flawed);
        let (a, b) = (drawn(&flawed), drawn(&clean));
        let after = with(&a, &set);
        let (mut was, mut is) = (0.0, 0.0);
        for ((p, q), r) in a.img.pixels().zip(b.img.pixels()).zip(after.pixels()) { if (0..3).any(|c| p[c].abs_diff(q[c]) > 2) { was += far(p.0, q.0); is += far(r.0, q.0); } }
        out.push(1.0 - is / was);
    }
    println!("{name:<14} {}", out.iter().map(|v| format!("{:4.0}", v * 100.0)).collect::<String>());
    assert!(out.iter().all(|v| *v > least), "{name}: {out:?}");
}

#[test]
fn stray_hairs_go() {
    for (name, hair) in [("strays, dark", DARK), ("strays, fair", FAIR)] { taken(name, hair, &|l| l.strays = 1.0, json!({ "hair": { "strays": 100 } }), 0.4, 1..=10); }
}
#[test]
fn grown_out_roots_go() { taken("roots", FAIR, &|l| l.roots = 1.0, json!({ "hair": { "roots": 100 } }), 0.4, 1..=10); }
// (on the darkest skin a parting is as dark as the hair, and there is nothing to fill)
#[test]
fn a_wide_parting_is_filled() { taken("parting", DARK, &|l| l.parting = 1.0, json!({ "hair": { "fill": 100 } }), 0.4, 1..=7); }
#[test]
fn hairs_on_the_skin_go() { taken("neck's hairs", DARK, &|l| l.hairy = 1.0, json!({ "skin": { "hairs": 100 } }), 0.4, 1..=10); }

// a mole on the neck, as wide as two or three hairs, is not one of them
#[test]
fn a_mole_among_the_hairs_stays() {
    for tone in [1, 4, 7, 10] {
        let mut d = drawn(&Look { hairy: 1.0, ..look(tone, DARK) });
        let (x0, y0) = (255.0, 520.0);
        for (x, y, p) in d.img.enumerate_pixels_mut() { if (x as f32 - x0).hypot(y as f32 - y0) < 4.5 { p.0 = p.0.map(|v| (f32::from(v) * 0.55) as u8); } }
        let after = with(&d, &json!({ "skin": { "hairs": 100 } }));
        let (was, is) = (d.img.get_pixel(255, 520).0, after.get_pixel(255, 520).0);
        assert!(far(was, is) < 0.1, "tone {tone}: {was:?} {is:?}");
    }
}
// the face has no stray hairs, and no hairs on arms and legs: its brows stay
#[test]
fn brows_and_lashes_stay() {
    for tone in [2, 6, 10] {
        let d = drawn(&look(tone, DARK));
        let after = with(&d, &json!({ "hair": { "strays": 100 }, "skin": { "hairs": 100 } }));
        let worst = d.img.enumerate_pixels().filter(|(x, y, _)| (190..350).contains(x) && (215..400).contains(y)).map(|(x, y, p)| far(p.0, after.get_pixel(x, y).0)).fold(0.0, f32::max);
        assert!(worst < 0.03, "tone {tone}: {worst}");
    }
}

// tiles, a door's frame and a horizon right beside the head stay as they are
#[test]
fn what_is_behind_the_hair_stays() {
    for tone in [2, 9] { for hair in [DARK, FAIR] {
        let d = drawn(&look(tone, hair));
        for set in [json!({ "strays": 100 }), json!({ "colour": { "much": 100, "colour": "#d0a968" } }), json!({ "gloss": 100, "silky": 100, "grease": 100, "fill": 100 })] {
            let after = with(&d, &json!({ "hair": set }));
            // beside the head's outline, by a hand's width
            let (cx, cy) = (0.5 * 540.0, 0.45 * 660.0);
            let worst = d.img.enumerate_pixels().filter(|(x, y, _)| { let (u, v) = ((*x as f32 - cx) / 18.0, (cy - *y as f32) / 18.0); (u / 8.6).powi(2) + ((v - 2.2) / 10.6).powi(2) > 1.12 && v > -2.0 })
                .map(|(x, y, p)| far(p.0, after.get_pixel(x, y).0)).fold(0.0, f32::max);
            assert!(worst < 0.05, "tone {tone}, {set}: {worst}");
        }
    } }
}

// dyed: the colour named, its light and its strands kept, on any hair
#[test]
fn hair_takes_the_colour_named() {
    for hair in [DARK, FAIR] { for name in ["#8c2f2f", "#d0a968", "#3f5f8c"] {
        let d = drawn(&look(4, hair));
        let after = with(&d, &json!({ "hair": { "colour": { "much": 100, "colour": name } } }));
        // over the forehead
        let place = |img: &RgbImage| (0..40).flat_map(|i| (0..14).map(move |j| (250 + i, 130 + j))).map(|(x, y)| img.get_pixel(x, y).0).collect::<Vec<_>>();
        let (was, now) = (place(&d.img), place(&after));
        let mean = |v: &[[u8; 3]]| [0, 1, 2].map(|c| v.iter().map(|p| (f32::from(p[c]) / 255.0).powf(2.2)).sum::<f32>() / v.len() as f32);
        let want = u32::from_str_radix(&name[1..], 16).unwrap();
        let want = [(want >> 16) as u8, (want >> 8) as u8, want as u8].map(|v| (f32::from(v) / 255.0).powf(2.2));
        let is = mean(&now);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let angle = (dot(is, want) / (dot(is, is) * dot(want, want)).sqrt()).min(1.0).acos().to_degrees();
        let vary = |v: &[[u8; 3]]| { let l: Vec<f32> = v.iter().map(|p| log(p[1])).collect(); let m = l.iter().sum::<f32>() / l.len() as f32; (l.iter().map(|x| (x - m).powi(2)).sum::<f32>() / l.len() as f32).sqrt() };
        println!("{hair:?} {name}: {angle:.1} degrees, strands {:.2}", vary(&now) / vary(&was));
        assert!(angle < 8.0 && vary(&now) > 0.6 * vary(&was));
    } }
}

// dark hair made fair has no bright line where it meets the skin: nothing
// there is brighter than the skin and the new hair beside it
#[test]
fn dyed_hair_has_no_rim() {
    for tone in [3, 6, 9] {
        let d = drawn(&look(tone, DARK));
        let after = with(&d, &json!({ "hair": { "colour": { "much": 100, "colour": "#d0a968" } } }));
        let most = |ys: std::ops::Range<u32>| ys.flat_map(|y| (230..310).map(move |x| (x, y))).map(|(x, y)| log(after.get_pixel(x, y).0[1])).fold(f32::MIN, f32::max);
        let (hair, edge, skin) = (most(120..150), most(160..200), most(200..215));
        println!("rim, tone {tone}: {:.2}", edge - hair.max(skin));
        assert!(edge < hair.max(skin) + 0.12, "tone {tone}: hair {hair}, edge {edge}, skin {skin}");
    }
}

#[test]
fn each_style_and_tool_draws_on_the_hair() {
    let d = drawn(&look(6, DARK));
    let drawn_with = |set: Value| { let after = with(&d, &json!({ "hair": set })); d.img.pixels().zip(after.pixels()).filter(|(p, q)| p != q).count() };
    let all = drawn_with(json!({ "colour": 100 }));
    for style in ["tips", "streaks"] { let n = drawn_with(json!({ "colour": { "much": 100, "style": style } })); assert!(n > all / 50 && n < all, "{style}: {n} of {all}"); }
    for tool in ["silky", "gloss", "grease"] { assert!(drawn_with(json!({ tool: 100 })) > 1000, "{tool}"); }
    assert_eq!(drawn_with(json!({ "beard": 100 })), 0, "a beard where none grows");
    let b = drawn(&Look { beard: true, ..look(6, DARK) });
    let after = with(&b, &json!({ "hair": { "beard": 100 } }));
    assert!(b.img.pixels().zip(after.pixels()).filter(|(p, q)| log(q[1]) < log(p[1]) - 0.05).count() > 1000);
}

// a brush with a colour: the hair under it takes it, and nothing else does,
// though the line goes on over the face and the wall
#[test]
fn a_brush_colours_the_hair_and_nothing_else() {
    let to = [150u8, 40, 60];
    for (name, hair) in [("dark", DARK), ("fair", FAIR)] { for tone in [1, 4, 7, 10] {
        let d = drawn(&look(tone, hair));
        let f = d.found.people[0].face.as_ref().unwrap();
        // across the top of the head, down over the brow and out to the wall
        let (top, side) = (f.at[10], f.at[234]);
        let line = json!([{ "r": 0.05, "at": [[side.x - 0.12, top.y - 0.07], [top.x, top.y - 0.07], [top.x, top.y + 0.12]], "colour": "#96283c", "much": 90 }]);
        let now = with(&d, &json!({ "dye": line }));
        let (mut of_hair, mut closer, mut others, mut wrong) = (0, 0, 0, 0);
        let hue = |p: [u8; 3]| { let p = p.map(log); [p[0] - p[1], p[2] - p[1]] };
        let off = |p: [u8; 3]| { let (a, b) = (hue(p), hue(to)); (a[0] - b[0]).hypot(a[1] - b[1]) };
        for (i, (was, is)) in d.img.pixels().zip(now.pixels()).enumerate() {
            let (x, y) = ((i as u32 % d.img.width()) as f32 / d.img.width() as f32, (i as u32 / d.img.width()) as f32 / d.img.height() as f32);
            let over = (y - (top.y - 0.07)).abs() < 0.02 && x > top.x - 0.08 && x < top.x + 0.03;
            if over { of_hair += 1; if off(is.0) < off(was.0) * 0.6 { closer += 1; } }
            // the face below its hair's edge, and the wall
            let face = (x - top.x).abs() < 0.05 && y > top.y + 0.05 && y < top.y + 0.15;
            if face || x < side.x - 0.10 { others += 1; if far(was.0, is.0) > 0.06 { wrong += 1; } }
        }
        if let Some(t) = std::env::var_os("LOOK") { now.save(std::path::Path::new(&t).join(format!("dye-{name}-{tone}.png"))).unwrap(); }
        println!("{name:<5} tone {tone}: {}% of the hair under it, {wrong} of {others} beside", closer * 100 / of_hair);
        assert!(closer * 100 > of_hair * 85 && wrong * 100 <= others, "{name} {tone}");
    } }
}
