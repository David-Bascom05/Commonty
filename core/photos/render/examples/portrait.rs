//! Draws a photo with Portrait's settings: to look at, and to time.
//! portrait <picture> <found.json> <settings.json> <out.png>, or
//! portrait madeup:<tone>[:name=value,...] - <settings.json> <out.png>
//! The settings are one person's, as `photos.edit` takes them; each person gets them.
use commonty_photos_core::{found::Found, recipe::Recipe, tools::Tool};
use commonty_photos_render::{light::Picture, portrait::marks, Photo, RgbImage};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};

fn look(s: &str) -> Look {
    let mut parts = s.splitn(2, ':');
    let mut l = Look { tone: parts.next().and_then(|t| t.parse().ok()).unwrap_or(5), ..Look::default() };
    for (k, v) in parts.next().unwrap_or("").split(',').filter_map(|p| p.split_once('=')) {
        let n: f32 = v.parse().unwrap_or(1.0);
        match k { "spots" => l.spots = n, "moles" => l.moles = n, "lines" => l.lines = n, "circles" => l.circles = n, "shine" => l.shine = n, "pores" => l.pores = n, "open" => l.open = n, "yellow" => l.yellow = n, "veins" => l.veins = n,
            "red" => l.red = true, "glasses" => l.glasses = true, "beard" => l.beard = true, "turn" => l.turn = n, "lean" => l.lean = n, "scale" => l.scale = n, "width" => l.width = n as usize, "height" => l.height = n as usize, _ => {} }
    }
    l
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (img, found): (RgbImage, Found) = match a[0].strip_prefix("madeup:") {
        Some(s) => { let m = make(&look(s)); (RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), m.found) }
        None => (image::open(&a[0]).unwrap().to_rgb8(), serde_json::from_slice(&std::fs::read(&a[1]).unwrap()).unwrap()),
    };
    let set: Value = serde_json::from_str(&a[2]).unwrap();
    let p = Picture::of(&img);
    let t = std::time::Instant::now();
    let people: Vec<Value> = found.people.iter().enumerate().map(|(i, who)| { let mut one = set.clone(); one["person"] = json!(i + 1); one["found"] = serde_json::to_value(who).unwrap(); one["marks"] = json!(marks(&p, who)); one }).collect();
    let took = t.elapsed();
    println!("marks {:?} in {took:?}", people.iter().map(|p| p["marks"].as_array().unwrap().len()).collect::<Vec<_>>());
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": people }))));
    r.check().unwrap();
    let photo = Photo::of(&img, img.dimensions());
    let t = std::time::Instant::now();
    let out = photo.draw(&r).unwrap();
    println!("drawn {}x{} in {:?}", img.width(), img.height(), t.elapsed());
    let mut both = RgbImage::new(img.width() * 2, img.height());
    image::imageops::replace(&mut both, &img, 0, 0);
    image::imageops::replace(&mut both, &out, i64::from(img.width()), 0);
    both.save(&a[3]).unwrap();
}
