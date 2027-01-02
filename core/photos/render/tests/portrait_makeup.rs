//! Portrait's makeup on made-up faces of each of Monk's ten skin tones: seen
//! on all of them, in the colour that was named, and nowhere but where it goes.
use commonty_photos_core::{found::Found, portrait::SLIDERS, recipe::Recipe, tools::Tool};
use commonty_photos_render::{Photo, RgbImage};
use commonty_photos_testing::madeup::{make, Look, LIPS, MOUTH};
use serde_json::{json, Value};

struct Drawn { img: RgbImage, found: Found }
fn drawn(l: &Look) -> Drawn { let m = make(l); Drawn { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), found: m.found } }
fn face(tone: usize) -> Look { Look { tone, width: 480, height: 600, scale: 16.0, ..Look::default() } }
fn with(d: &Drawn, set: &Value) -> RgbImage {
    let mut one = set.clone();
    one["person"] = json!(1);
    one["found"] = serde_json::to_value(&d.found.people[0]).unwrap();
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": [one] }))));
    r.check().unwrap();
    Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap()
}
fn at(d: &Drawn, id: usize) -> (f32, f32) { let p = d.found.people[0].face.as_ref().unwrap().at[id]; (p.x * d.img.width() as f32, p.y * d.img.height() as f32) }
fn inside(line: &[(f32, f32)], x: f32, y: f32) -> bool {
    line.iter().enumerate().filter(|(i, a)| { let b = line[(i + 1) % line.len()]; (a.1 > y) != (b.1 > y) && x < (y - a.1) * (b.0 - a.0) / (b.1 - a.1) + a.0 }).count() % 2 == 1
}
// the mean of a round place
fn mean(img: &RgbImage, (x, y): (f32, f32), r: i32) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for j in -r..=r { for i in -r..=r { let p = img.get_pixel((x as i32 + i) as u32, (y as i32 + j) as u32); for c in 0..3 { sum[c] += f32::from(p[c]); } } }
    sum.map(|v| v / ((2 * r + 1) * (2 * r + 1)) as f32)
}
// how far apart two colours look, in Oklab (Ottosson, 2020), whose steps are as
// wide to the eye among dark colours as among light ones: 0.02 is just seen
fn looks(a: [f32; 3], b: [f32; 3]) -> f32 {
    let lab = |v: [f32; 3]| {
        let [r, g, b] = v.map(|v| { let v = v / 255.0; if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } });
        let [l, m, s] = [0.412_221_5 * r + 0.536_332_5 * g + 0.051_446 * b, 0.211_903_5 * r + 0.680_699_5 * g + 0.107_397 * b, 0.088_302_5 * r + 0.281_718_8 * g + 0.629_978_7 * b].map(f32::cbrt);
        [0.210_454_3 * l + 0.793_617_8 * m - 0.004_072 * s, 1.977_998_5 * l - 2.428_592 * m + 0.450_593_7 * s, 0.025_904 * l + 0.782_771_8 * m - 0.808_675_8 * s]
    };
    let (a, b) = (lab(a), lab(b));
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}
// how alike two colours are but for how bright they are: the angle between them
fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    let l = |v: [f32; 3]| v.map(|v| (v / 255.0).powf(2.2));
    let (a, b) = (l(a), l(b));
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    (dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()).min(1.0).acos().to_degrees()
}
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 { (0..3).map(|c| ((a[c] + 6.0).ln() - (b[c] + 6.0).ln()).abs()).sum::<f32>() / 3.0 }

#[test]
fn lips_take_the_colour_named_on_every_tone() {
    for (name, rgb) in [("#b04a52", [176.0, 74.0, 82.0]), ("#6d2436", [109.0, 36.0, 54.0]), ("#c9857a", [201.0, 133.0, 122.0])] {
        let all: Vec<f32> = (1..=10).map(|tone| { let d = drawn(&face(tone));
            // the middle of the lower lip
            let (a, b) = (at(&d, 14), at(&d, 17));
            angle(mean(&with(&d, &json!({ "makeup": { "lips": { "much": 100, "colour": name } } })), ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), 1), rgb)
        }).collect();
        println!("{name}: degrees from it {}", all.iter().map(|v| format!("{v:5.1}")).collect::<String>());
        assert!(all.iter().all(|a| *a < 8.0), "{name}: {all:?}");
    }
}

// the lips, and neither the skin round them nor the teeth between them
#[test]
fn lipstick_stays_on_the_lips() {
    for tone in [1, 4, 7, 10] {
        let d = drawn(&Look { open: 1.2, turn: 15.0, lean: 10.0, ..face(tone) });
        let after = with(&d, &json!({ "makeup": { "lips": { "much": 100, "colour": "#8e2f3a" } } }));
        let line = |ids: &[usize]| ids.iter().map(|i| at(&d, *i)).collect::<Vec<_>>();
        let (lips, mouth) = (line(&LIPS), line(&MOUTH));
        // (a pixel and a half beside the line may have a part of it)
        let clear = |l: &[(f32, f32)], x: f32, y: f32, want: bool| (-3..=3).all(|i| (-3..=3).all(|j| inside(l, x + i as f32 * 0.7, y + j as f32 * 0.7) == want));
        for (x, y, p) in d.img.enumerate_pixels() {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if clear(&lips, fx, fy, false) || clear(&mouth, fx, fy, true) { assert!((0..3).all(|c| p[c].abs_diff(after.get_pixel(x, y)[c]) <= 1), "tone {tone}: at {x}, {y}"); }
        }
    }
}

// (a brown shadow on skin of the same brown is not: the shadow here is violet)
// the same step for each tone: what is seen on one is seen on all
#[test]
fn what_is_put_on_is_seen_on_every_tone() {
    for (name, set, id, least) in [("blush", json!({ "blush": 60 }), 50, 0.03), ("shadow", json!({ "shadow": { "much": 60, "colour": "#7c5a86" } }), 159, 0.03), ("contour", json!({ "contour": 60 }), 147, 0.03), ("highlight", json!({ "highlight": 60 }), 111, 0.03)] {
        let all: Vec<f32> = (1..=10).map(|tone| {
            let d = drawn(&Look { shine: 0.0, ..face(tone) });
            let (mut p, up) = (at(&d, id), at(&d, 10).1);
            if name == "shadow" { p.1 -= (at(&d, 152).1 - up) * 0.025; }
            looks(mean(&with(&d, &json!({ "makeup": set })), p, 2), mean(&d.img, p, 2))
        }).collect();
        println!("{name:<10} {}", all.iter().map(|v| format!("{v:6.3}")).collect::<String>());
        assert!(all.iter().all(|v| *v > least), "{name}: {all:?}");
    }
}

#[test]
fn a_lens_changes_the_iris_and_not_the_pupil() {
    for tone in [1, 5, 10] {
        let d = drawn(&Look { scale: 30.0, width: 900, height: 1000, ..face(tone) });
        let after = with(&d, &json!({ "eyes": { "lens": { "much": 100, "colour": "#4f7fa8" } } }));
        let (m, side) = (at(&d, 468), at(&d, 469));
        let on = (m.0 + (side.0 - m.0) * 0.68, m.1);
        assert!(angle(mean(&after, on, 1), [79.0, 127.0, 168.0]) < 14.0, "tone {tone}: {:?}", mean(&after, on, 1));
        assert!(apart(mean(&after, m, 1), mean(&d.img, m, 1)) < 0.03, "tone {tone}");
        assert_eq!(after.get_pixel(at(&d, 50).0 as u32, at(&d, 50).1 as u32), d.img.get_pixel(at(&d, 50).0 as u32, at(&d, 50).1 as u32));
    }
}

// each tool, in each of its styles, changes the face, and nothing outside its
// reach; one side alone leaves the other as it was
#[test]
fn every_tool_and_style_draws_and_only_by_the_face() {
    for tone in [3, 9] {
        // smudges and another makeup, for what takes them away
        let d = drawn(&Look { uneven: 1.0, circles: 1.0, ..face(tone) });
        let (w, mid, eyes) = (d.img.width() as f32, at(&d, 1), at(&d, 473).0 - at(&d, 468).0);
        for s in SLIDERS.iter().filter(|s| matches!(s.group, "makeup" | "brows") || s.name == "lens") {
            let (styles, kinds) = (if s.styles.is_empty() { &[""][..] } else { s.styles }, if s.own { &["own", "#a5825a"][..] } else { &[""] });
            for style in styles { for kind in kinds {
                let mut how = json!({ "much": 100 });
                if s.sides { how = json!({ "left": 100, "right": 0 }); }
                if !style.is_empty() { how["style"] = json!(style); }
                if !kind.is_empty() && *kind != "own" { how["colour"] = json!(kind); }
                let after = with(&d, &json!({ s.group: { s.name: how } }));
                let changed: Vec<(f32, f32)> = d.img.enumerate_pixels().filter(|(x, y, p)| after.get_pixel(*x, *y) != *p).map(|(x, y, _)| (x as f32, y as f32)).collect();
                assert!(changed.len() > 8, "tone {tone}: {}.{} {style} {kind} draws nothing", s.group, s.name);
                // (foundation goes on as far as the skin does)
                let far = if s.name == "foundation" { w } else { eyes * 2.2 };
                assert!(changed.iter().all(|(x, y)| (x - mid.0).hypot(y - mid.1) < far), "tone {tone}: {}.{} {style} draws beside the face", s.group, s.name);
                if s.sides && !matches!(*style, "nose") { let over = changed.iter().filter(|(x, _)| *x > mid.0 + eyes * 0.35).count(); assert_eq!(over, 0, "tone {tone}: {}.{} {style} on the other side", s.group, s.name); }
            } }
        }
    }
}

// what is there of makeup goes: the face comes nearer to itself without it
#[test]
fn makeup_is_taken_off_again() {
    let all: Vec<f32> = (1..=10).map(|tone| {
        let d = drawn(&face(tone));
        let painted = Drawn { img: with(&d, &json!({ "makeup": { "lips": { "much": 90, "colour": "#6d2436" }, "shadow": { "much": 80, "colour": "#7c5a86" }, "blush": 80 } })), found: d.found.clone() };
        let bare = with(&painted, &json!({ "makeup": { "clear": 100 } }));
        let far = |img: &RgbImage| img.pixels().zip(d.img.pixels()).zip(painted.img.pixels()).filter(|((_, q), p)| q != p).map(|((a, q), _)| apart(a.0.map(f32::from), q.0.map(f32::from))).sum::<f32>();
        1.0 - far(&bare) / far(&painted.img)
    }).collect();
    println!("cleared    {}", all.iter().map(|v| format!("{:4.0}", v * 100.0)).collect::<String>());
    assert!(all.iter().all(|v| *v > 0.3), "{all:?}");
}

// each of the looks the app comes with, on every tone: it is seen, it is
// weaker at less strength. In the picture's own steps, which are even to the eye
#[test]
fn every_look_is_seen_on_every_tone() {
    for (name, set) in commonty_photos_core::portrait_looks::all() {
        let mut seen = Vec::new();
        for tone in 1..=10 {
            let d = drawn(&Look { tone, width: 420, height: 520, scale: 15.0, ..Look::default() });
            let of = |much: u32| { let after = with(&d, &json!({ "look": { "name": name, "much": much, "set": set } })); d.img.pixels().zip(after.pixels()).map(|(p, q)| (0..3).map(|c| f32::from(p[c].abs_diff(q[c])) / 255.0).sum::<f32>()).sum::<f32>() / 1000.0 };
            let (whole, third) = (of(100), of(33));
            assert!(third > 0.1 * whole && third < 0.7 * whole, "{name}, tone {tone}: {third} of {whole}");
            assert_eq!(of(0), 0.0);
            seen.push(whole);
        }
        println!("{name:<9} {}", seen.iter().map(|v| format!("{v:6.2}")).collect::<String>());
    }
}
