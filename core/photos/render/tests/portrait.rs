//! Portrait's tools on made-up faces of each of Monk's ten skin tones. Every
//! flaw has a twin: the same face without it. How much nearer to its twin a
//! tool brings a face is what it does, and it must do it on every tone alike.
use commonty_photos_core::{found::Found, recipe::Recipe, tools::Tool};
use commonty_photos_render::{light::Picture, portrait::marks, Photo, RgbImage};
use commonty_photos_testing::madeup::{make, marks as truly, Look};
use serde_json::{json, Value};

struct Drawn { img: RgbImage, found: Found }
fn drawn(l: &Look) -> Drawn { let m = make(l); Drawn { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), found: m.found } }
fn recipe(d: &Drawn, set: &Value) -> Recipe {
    let mut one = set.clone();
    one["person"] = json!(1);
    one["found"] = serde_json::to_value(&d.found.people[0]).unwrap();
    if set["skin"]["blemishes"].is_number() { one["marks"] = json!(marks(&Picture::of(&d.img), &d.found.people[0])); }
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": [one] }))));
    r.check().unwrap();
    r
}
fn with(d: &Drawn, set: &Value) -> RgbImage { Photo::of(&d.img, d.img.dimensions()).draw(&recipe(d, set)).unwrap() }

// how far apart two pictures look: in logarithms, so that dark skin counts as light skin does
fn far(a: &RgbImage, b: &RgbImage, on: &dyn Fn(f32, f32) -> bool) -> f32 {
    let (w, h) = (a.width() as f32, a.height() as f32);
    let log = |v: u8| { let v = f32::from(v) / 255.0; (if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } + 0.004).ln() };
    let (mut sum, mut n) = (0.0, 0);
    for (x, y, p) in a.enumerate_pixels() { if on((x as f32 + 0.5) / w, (y as f32 + 0.5) / h) { let q = b.get_pixel(x, y); sum += (0..3).map(|c| (log(p[c]) - log(q[c])).abs()).sum::<f32>() / 3.0; n += 1; } }
    sum / n.max(1) as f32
}

// the part of a flaw a tool takes away, on all ten tones
fn taken(name: &str, flaw: &dyn Fn(&mut Look), set: Value, least: f32) {
    let mut out = Vec::new();
    for tone in 1..=10 {
        let clean = Look { tone, shine: 0.0, width: 480, height: 600, scale: 15.0, ..Look::default() };
        let mut flawed = clean.clone();
        // (what both of them have)
        if name.contains("teeth") { flawed.open = 1.0; }
        let clean = Look { open: flawed.open, ..clean };
        flaw(&mut flawed);
        let (a, b) = (drawn(&flawed), drawn(&clean));
        let after = with(&a, &set);
        // where the flaw is
        let there: Vec<bool> = a.img.pixels().zip(b.img.pixels()).map(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 2)).collect();
        let w = a.img.width() as f32;
        let on = |x: f32, y: f32| there[(y * a.img.height() as f32) as usize * a.img.width() as usize + (x * w) as usize];
        out.push(1.0 - far(&after, &b.img, &on) / far(&a.img, &b.img, &on));
    }
    println!("{name:<12} {}", out.iter().map(|v| format!("{:4.0}", v * 100.0)).collect::<String>());
    // (on the two lightest tones a shine is mostly past the photo's own white)
    let least = |i: usize| if name == "shine" && i < 2 { 0.15 } else { least };
    assert!(out.iter().enumerate().all(|(i, v)| *v > least(i)), "{name}: {out:?}");
}

#[test]
fn spots_go() { taken("spots", &|l| l.spots = 1.0, json!({ "skin": { "blemishes": 100 } }), 0.6); }
#[test]
fn dark_circles_go() { taken("circles", &|l| l.circles = 1.0, json!({ "eyes": { "under": 100 } }), 0.4); }
#[test]
fn lines_go() { taken("lines", &|l| l.lines = 1.0, json!({ "skin": { "forehead": 100, "crow": 100, "folds": 100 } }), 0.4); }
#[test]
fn shine_goes() { taken("shine", &|l| l.shine = 1.0, json!({ "skin": { "shine": 100 } }), 0.35); }
#[test]
fn red_eyes_go() { taken("red eyes", &|l| l.red = true, json!({ "eyes": { "red": 100 } }), 0.5); }
#[test]
fn veins_go() { taken("veins", &|l| l.veins = 1.0, json!({ "eyes": { "whites": 60 } }), 0.25); }
#[test]
fn teeth_are_whiter() { taken("teeth", &|l| l.yellow = 1.0, json!({ "teeth": { "white": 50 } }), 0.3); }
#[test]
fn a_tap_takes_a_mole_out() {
    for tone in [1, 4, 7, 10] {
        let l = Look { tone, moles: 1.0, shine: 0.0, ..Look::default() };
        let (d, clean) = (drawn(&l), drawn(&Look { moles: 0.0, ..l.clone() }));
        let spots: Vec<[f32; 3]> = truly(&l, true).iter().map(|(at, r)| [at.x, at.y, r * 1.5]).collect();
        let on = |x: f32, y: f32| spots.iter().any(|s| (x - s[0]).hypot((y - s[1]) * 1.25) < s[2] * 0.8);
        let after = with(&d, &json!({ "spots": spots }));
        let gone = 1.0 - far(&after, &clean.img, &on) / far(&d.img, &clean.img, &on);
        assert!(gone > 0.6, "tone {tone}: {gone}");
    }
}

#[test]
fn moles_stay_and_spots_are_found() {
    for tone in 1..=10 {
        let l = Look { tone, spots: 1.0, moles: 1.0, ..Look::default() };
        let d = drawn(&l);
        let found = marks(&Picture::of(&d.img), &d.found.people[0]);
        let near = |x: f32, y: f32| found.iter().any(|m| (m[0] - x).hypot((m[1] - y) * 1.25) < 0.012 && m[3] > 0.3);
        let (spots, moles) = (truly(&l, false), truly(&l, true));
        let n = spots.iter().filter(|(p, _)| near(p.x, p.y)).count();
        println!("tone {tone}: {n} of {} spots, {} marks", spots.len(), found.len());
        assert!(n + 2 >= spots.len(), "tone {tone}: {n} of {}", spots.len());
        assert!(moles.iter().all(|(p, _)| !near(p.x, p.y)), "tone {tone}: a mole was taken for a spot");
        assert!(found.len() <= spots.len() + 2, "tone {tone}: {} where {} are", found.len(), spots.len());
    }
    for tone in [2, 5, 8, 10] { for l in [Look { tone, ..Look::default() }, Look { tone, beard: true, glasses: true, lines: 1.0, ..Look::default() }] {
        let d = drawn(&l);
        let found = marks(&Picture::of(&d.img), &d.found.people[0]);
        assert!(found.iter().filter(|m| m[3] > 0.3).count() <= 2, "tone {tone}: {found:?}");
    } }
}

#[test]
fn unevenness_goes() { taken("uneven", &|l| l.uneven = 1.0, json!({ "skin": { "smooth": 80, "even": 60 } }), 0.3); }

// smoother, and its pores as they were
#[test]
fn smoothing_keeps_the_pores() {
    for tone in [1, 3, 5, 7, 8, 9, 10] {
        let d = drawn(&Look { tone, scale: 40.0, width: 900, height: 1000, uneven: 1.0, ..Look::default() });
        let after = with(&d, &json!({ "skin": { "smooth": 100 } }));
        // on a cheek: how much varies from one pixel to those beside it
        let cheek = d.found.people[0].face.as_ref().unwrap().at[280];
        let vary = |img: &RgbImage| {
            let (cx, cy) = ((cheek.x * 900.0) as u32, (cheek.y * 1000.0) as u32);
            let v = |x: u32, y: u32| f32::from(img.get_pixel(x, y)[1]).max(1.0).ln();
            let all: Vec<f32> = (0..50).flat_map(|i| (0..50).map(move |j| (cx + i, cy + j))).map(|(x, y)| v(x, y) - (v(x - 2, y) + v(x + 2, y) + v(x, y - 2) + v(x, y + 2)) / 4.0).collect();
            (all.iter().map(|v| v * v).sum::<f32>() / all.len() as f32).sqrt()
        };
        let fine = vary(&after) / vary(&d.img);
        println!("tone {tone}: pores {fine:.2}");
        assert!((0.85..1.15).contains(&fine), "tone {tone}: pores {fine}");
    }
}

// subtle, and never anybody's skin colour or a mole
#[test]
fn auto_leaves_the_skin_s_colour_and_moles() {
    for tone in [1, 3, 5, 7, 8, 10] {
        let l = Look { tone, moles: 1.0, shine: 0.0, ..Look::default() };
        let d = drawn(&l);
        let after = with(&d, &Value::Object(commonty_photos_core::portrait::auto(50.0)));
        let face = d.found.people[0].face.as_ref().unwrap();
        // the middle of the cheeks and the forehead
        let mean = |img: &RgbImage| { let mut s = [0f32; 3]; for i in [50, 280, 151, 205, 425] { for dy in 0..12 { for dx in 0..12 { let p = img.get_pixel((face.at[i].x * 640.0) as u32 + dx, (face.at[i].y * 800.0) as u32 + dy); for c in 0..3 { s[c] += f32::from(p[c]) / 720.0; } } } } s };
        let (a, b) = (mean(&d.img), mean(&after));
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.5), "tone {tone}: {a:?} to {b:?}");
        for (p, r) in truly(&l, true) { assert!(far(&after, &d.img, &|x, y| (x - p.x).hypot((y - p.y) * 1.25) < r * 0.5) < 0.12, "tone {tone}: a mole fades by {}", far(&after, &d.img, &|x, y| (x - p.x).hypot((y - p.y) * 1.25) < r * 0.5)); }
    }
}

// what is behind, the hair and the clothes are the same to the last bit
#[test]
fn nothing_beside_the_person_changes() {
    let all = json!({ "skin": { "smooth": 100, "even": 100, "light": 80, "warmth": 50, "match": 100, "shine": 100, "glow": 100, "detail": 100, "forehead": 100, "neck": 100 }, "plump": { "cheeks": 100 }, "eyes": { "under": 100, "whites": 100, "iris": 100, "light": 100, "red": 100 }, "teeth": { "white": 100, "stains": 100 } });
    for tone in [1, 6, 10] {
        let d = drawn(&Look { tone, open: 1.0, ..Look::default() });
        let after = with(&d, &all);
        // (the tiles, the wall and the coat)
        let away = |x: f32, y: f32| !(0.18..=0.82).contains(&x) || y < 0.1 || y > 0.9 && (x - 0.5).abs() > 0.25;
        assert_eq!(far(&after, &d.img, &away), 0.0, "tone {tone}");
        assert!(far(&after, &d.img, &|x, y| (x - 0.5).abs() < 0.1 && (y - 0.5).abs() < 0.1) > 0.02);
    }
}

// the same photo, drawn small for the screen and large for the export
#[test]
fn the_screen_shows_what_is_exported() {
    let set = json!({ "skin": { "smooth": 60, "blemishes": 70, "even": 40, "shine": 50, "light": 20 }, "eyes": { "under": 60, "whites": 40 } });
    for tone in [3, 9] {
        let l = Look { tone, scale: 50.0, width: 1400, height: 1800, spots: 1.0, circles: 1.0, shine: 0.8, ..Look::default() };
        let large = drawn(&l);
        let r = recipe(&large, &set);
        let less = |img: &RgbImage| Picture::of(img).small(600).shown();
        let small = less(&large.img);
        let screen = Photo::of(&small, large.img.dimensions()).draw(&r).unwrap();
        let export = less(&Photo::of(&large.img, large.img.dimensions()).draw(&r).unwrap());
        let (off, did) = (far(&screen, &export, &|_, _| true), far(&small, &export, &|_, _| true));
        assert!(off < did * 0.12 && did > 0.005, "tone {tone}: {off} of {did}");
    }
}

#[test]
fn a_brush_holds_a_place_and_conceals_another() {
    let d = drawn(&Look { spots: 1.0, ..Look::default() });
    let mut r = recipe(&d, &json!({ "skin": { "light": 80 } }));
    let t = r.tools.get_mut("portrait").unwrap();
    t.set.insert("hold".into(), json!([{ "r": 0.08, "at": [[0.4, 0.5]] }]));
    r.check().unwrap();
    let after = Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap();
    assert_eq!(far(&after, &d.img, &|x, y| (x - 0.4).hypot(y - 0.5) < 0.04), 0.0);
    assert!(far(&after, &d.img, &|x, y| (x - 0.6).hypot(y - 0.5) < 0.04) > 0.1);
    let l = Look { spots: 1.0, ..Look::default() };
    let clean = drawn(&Look::default());
    let (p, size) = truly(&l, false)[0];
    let on = |x: f32, y: f32| (x - p.x).hypot((y - p.y) * 1.25) < size;
    let after = with(&d, &json!({ "conceal": [{ "r": 0.03, "at": [[p.x, p.y], [p.x + 0.001, p.y]] }] }));
    assert!(far(&after, &clean.img, &on) < 0.5 * far(&d.img, &clean.img, &on));
}
