//! The makeup in a photo measured, and put on somebody else, on made-up faces.
use commonty_photos_core::{found::Found, recipe::Recipe, tools::Tool};
use commonty_photos_render::{light::Picture, portrait::worn, Photo, RgbImage};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};

struct Drawn { img: RgbImage, found: Found }
fn face(tone: usize) -> Drawn { let m = make(&Look { tone, width: 480, height: 600, scale: 16.0, ..Look::default() }); Drawn { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), found: m.found } }
fn with(d: &Drawn, set: &Value) -> RgbImage {
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": [{ "person": 1, "found": d.found.people[0], "look": { "name": "x", "set": set } }] }))));
    r.check().unwrap();
    Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap()
}
fn of(d: &Drawn, img: &RgbImage) -> Option<Value> { worn(&Picture::of(img), &d.found.people[0]) }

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
// the mean of the cells about one of the face's points, moved up a little
fn mean(d: &Drawn, img: &RgbImage, id: usize, up: f32) -> [f32; 3] {
    let (p, w, h) = (d.found.people[0].face.as_ref().unwrap(), img.width() as f32, img.height() as f32);
    let (x, y) = (p.at[id].x * w, p.at[id].y * h - (p.at[152].y - p.at[10].y) * h * up);
    let mut sum = [0.0; 3];
    for j in -2..=2 { for i in -2..=2 { let p = img.get_pixel((x as i32 + i) as u32, (y as i32 + j) as u32); for c in 0..3 { sum[c] += f32::from(p[c]) / 25.0; } } }
    sum
}
// a lip, a cheek, a lid
const AT: [(&str, usize, f32); 3] = [("lips", 14, -0.02), ("cheek", 50, 0.0), ("lid", 159, 0.025)];

// a strong look drawn on a face, measured there and drawn on the same face
// bare: nearer to what was worn than nothing is, by far
#[test]
fn a_look_measured_is_the_look_again() {
    let strong = [("lips", json!({ "lips": { "much": 85, "colour": "#a3121f" } }), 0), ("lips", json!({ "lips": { "much": 85, "colour": "#74203c" } }), 0), ("blush", json!({ "blush": { "much": 90, "colour": "#d4667a" } }), 1), ("shadow", json!({ "shadow": { "much": 90, "colour": "#6d3048" } }), 2)];
    for (name, set, at) in strong {
        let all: Vec<(f32, f32)> = [1, 3, 5, 7, 8, 10].map(|tone| {
            let d = face(tone);
            let worn = with(&d, &json!({ "makeup": set }));
            let Some(got) = of(&d, &worn) else { return (1.0, 1.0) };
            let again = with(&d, &got);
            (looks_apart(&d, &worn, &d.img, AT[at].1, AT[at].2), looks_apart(&d, &worn, &again, AT[at].1, AT[at].2))
        }).to_vec();
        println!("{name:<7} {}", all.iter().map(|(was, now)| if *was == 1.0 { "   not seen    ".into() } else { format!("  {was:.3} > {now:.3}") }).collect::<String>());
        // (a shadow as dark as the skin is the one that may go unseen)
        assert!(all.iter().filter(|(was, now)| *now < 0.03 || now < &(was * 0.6)).count() >= if name == "shadow" { 3 } else { 6 }, "{name}: {all:?}");
    }
}

// from any skin to any other: the lips' colour goes along, and not the skin's
#[test]
fn a_look_goes_to_another_skin() {
    for (from, to) in [(2, 9), (9, 2), (5, 7)] {
        let (a, b) = (face(from), face(to));
        let got = of(&a, &with(&a, &json!({ "makeup": { "lips": { "much": 90, "colour": "#a3121f" } } }))).unwrap();
        assert_eq!(got["makeup"].as_object().unwrap().keys().collect::<Vec<_>>(), ["lips"], "{got}");
        let now = with(&b, &got);
        let [r, g, bl] = mean(&b, &now, 14, -0.02);
        println!("{from} to {to}: {r:.0} {g:.0} {bl:.0}");
        assert!(r > 2.0 * g && r > 2.0 * bl);
    }
}

// two eyes too close together in pixels to say what is on them
#[test]
fn a_face_far_away_is_not_guessed_at() {
    let m = make(&Look { width: 300, height: 380, scale: 5.0, ..Look::default() });
    let d = Drawn { img: RgbImage::from_raw(300, 380, m.rgb).unwrap(), found: m.found };
    assert_eq!(of(&d, &with(&d, &json!({ "makeup": { "lips": { "much": 90, "colour": "#a3121f" } } }))), None);
}
fn looks_apart(d: &Drawn, a: &RgbImage, b: &RgbImage, id: usize, up: f32) -> f32 { looks(mean(d, a, id, up), mean(d, b, id, up)) }

#[test]
fn a_bare_face_wears_nothing() { for tone in 1..=10 { let d = face(tone); assert_eq!(of(&d, &d.img), None, "tone {tone}"); } }
