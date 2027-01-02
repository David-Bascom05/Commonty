//! Portrait on made-up films: the tools go along with a face, and do not
//! flicker on one that is still.
use commonty_photos_core::found::{At, Found, Person};
use commonty_photos_render::{ask::Seen, portrait::film::Film, RgbImage};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};

struct Nothing;
impl Seen for Nothing { fn picture(&self) -> Result<&RgbImage, String> { Err("not looked at".into()) } }
fn shot(l: &Look) -> (RgbImage, Found) { let m = make(l); (RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), m.found) }
fn face(tone: usize) -> Look { Look { tone, width: 480, height: 600, scale: 14.0, ..Look::default() } }
fn film(set: &Value, first: &(RgbImage, Found)) -> Film { Film::of(set, &first.0, &first.1.people, &Nothing).unwrap().0 }
fn chance(n: u32) -> f32 { let mut h = n.wrapping_mul(0x9e37_79b1) ^ 0x5bd1_e995; h ^= h >> 15; h = h.wrapping_mul(0x85eb_ca6b); h ^= h >> 13; (h & 0xffff) as f32 / 32767.5 - 1.0 }
// the shake that is left once people are followed: measured with the real
// models, 0.05 to 0.09 in a hundred of a face's size from picture to picture
fn shaken(p: &Person, n: u32) -> Person {
    let mut p = p.clone();
    let all = At { x: chance(n * 7) * 0.0001, y: chance(n * 11 + 3) * 0.0001 };
    for (i, a) in p.face.as_mut().unwrap().at.iter_mut().enumerate() { a.x += all.x + chance(n * 977 + i as u32 * 2) * 0.00015; a.y += all.y + chance(n * 977 + i as u32 * 2 + 1) * 0.00015; }
    p
}
// a camera's own noise
fn noisy(img: &RgbImage, n: u32) -> RgbImage { let mut o = img.clone(); let mut h = 99u32 + n * 7919; for v in o.iter_mut() { h ^= h << 13; h ^= h >> 17; h ^= h << 5; *v = (i32::from(*v) + (h % 7) as i32 - 3).clamp(0, 255) as u8; } o }

// how much a picture changes from one to the next, in the mean of 3 by 3
// pixels, where it changes most: the worst hundredth of those that were edited
fn flicker(all: &[RgbImage], on: &[bool]) -> f32 {
    let (w, h) = all[0].dimensions();
    let mut out = Vec::new();
    for pair in all.windows(2) { for y in (1..h - 1).step_by(3) { for x in (1..w - 1).step_by(3) {
        if !on[(y * w + x) as usize] { continue; }
        let mean = |i: &RgbImage| { let mut s = 0.0; for b in 0..3 { for a in 0..3 { let p = i.get_pixel(x + a - 1, y + b - 1); s += f32::from(p[0]) * 0.3 + f32::from(p[1]) * 0.6 + f32::from(p[2]) * 0.1; } } s / 9.0 };
        out.push((mean(&pair[0]) - mean(&pair[1])).abs());
    } } }
    out.sort_by(f32::total_cmp);
    out[out.len() * 99 / 100]
}

#[test]
fn a_still_face_does_not_flicker() {
    let sets = [("auto", json!({ "auto": 100 })), ("makeup", json!({ "look": "evening" })), ("hair", json!({ "hair": { "colour": { "much": 80, "colour": "#7a3b2a" } } })), ("eyes", json!({ "eyes": { "size": 60, "iris": 80, "whites": 80 } })), ("face", json!({ "face": { "width": -60, "v": 60 } })), ("head", json!({ "face": { "head": -60 } }))];
    for (name, set) in sets {
        let mut line = format!("{name:<8}");
        for tone in [2, 6, 10] {
            let first = shot(&Look { spots: 1.0, ..face(tone) });
            let mut set = set.clone();
            set["person"] = json!("all");
            let mut f = film(&json!([set]), &first);
            let was: Vec<RgbImage> = (0..6).map(|n| noisy(&first.0, n)).collect();
            let now: Vec<RgbImage> = was.iter().enumerate().map(|(n, i)| f.draw(i, &[(1, shaken(&first.1.people[0], n as u32), 1.0)])).collect();
            let on: Vec<bool> = was[0].pixels().zip(now[0].pixels()).map(|(a, b)| a != b).collect();
            let (a, b) = (flicker(&was, &on), flicker(&now, &on));
            line += &format!("  {a:.1} > {b:.1}");
            assert!(b < a * 2.5, "{name} {tone}: {a} {b}");
        }
        println!("{line}");
    }
}

fn apart(p: &image::Rgb<u8>, q: &image::Rgb<u8>) -> i32 { (0..3).map(|i| (i32::from(p[i]) - i32::from(q[i])).abs()).max().unwrap_or(0) }

// a head that sways in front of a door's frame and tiles, made narrow, with a
// camera that stands or is held by hand: what is behind it is the wall, and
// stays what it was from one picture to the next
#[test]
fn what_is_behind_does_not_flicker() {
    for (name, hand) in [("still", 0.0f32), ("by hand", 1.0)] { for tone in [2, 9] {
        let (w, h, more) = (480u32, 600u32, 24u32);
        // (the same before a plain wall says where the wall is seen at the end)
        let all: Vec<(RgbImage, RgbImage, Found, RgbImage, RgbImage)> = (0..14).map(|n| {
            let t = n as f32 / 15.0;
            let l = Look { width: (w + more) as usize, height: (h + more) as usize, at: At { x: 0.5 + 0.05 * (t * 5.0).sin(), y: 0.45 }, lean: 6.0 * (t * 6.0).sin(), ..face(tone) };
            let (img, mut found) = shot(&l);
            let wall = shot(&Look { at: At { x: 9.0, y: 9.0 }, ..l.clone() }).0;
            let (plain, bare) = (shot(&Look { lined: false, ..l.clone() }).0, shot(&Look { lined: false, at: At { x: 9.0, y: 9.0 }, ..l }).0);
            // the camera: a part of the larger picture, between its pixels
            let (sx, sy) = (12.0 + hand * 9.0 * (t * 3.0).sin(), 12.0 + hand * 7.0 * (t * 4.0).cos());
            let cut = |i: &RgbImage| RgbImage::from_fn(w, h, |x, y| { let (fx, fy) = (x as f32 + sx, y as f32 + sy); let (a, b) = (fx.fract(), fy.fract()); let p = |i2: u32, j: u32| i.get_pixel(fx as u32 + i2, fy as u32 + j).0; image::Rgb([0, 1, 2].map(|c| (f32::from(p(0, 0)[c]) * (1.0 - a) * (1.0 - b) + f32::from(p(1, 0)[c]) * a * (1.0 - b) + f32::from(p(0, 1)[c]) * (1.0 - a) * b + f32::from(p(1, 1)[c]) * a * b).round() as u8)) });
            let to = |a: &mut At| { a.x = (a.x * (w + more) as f32 - sx) / w as f32; a.y = (a.y * (h + more) as f32 - sy) / h as f32; };
            for p in &mut found.people { if let Some(f) = &mut p.face { f.at.iter_mut().for_each(to); to(&mut f.round.mid); f.round.half *= (w + more) as f32 / w as f32; }
                if let Some(b) = &mut p.body { b.at.iter_mut().for_each(to); to(&mut b.round.mid); b.round.half *= (w + more) as f32 / w as f32; } }
            (cut(&img), cut(&wall), found, cut(&plain), cut(&bare))
        }).collect();
        let set = json!([{ "person": 1, "face": { "width": -60, "head": -40 } }]);
        let first = (all[0].0.clone(), all[0].2.clone());
        let free: Vec<Vec<bool>> = all.iter().map(|(_, _, found, plain, bare)| {
            let now = film(&set, &(plain.clone(), found.clone())).draw(plain, &[(1, found.people[0].clone(), 1.0)]);
            plain.pixels().zip(bare.pixels()).zip(now.pixels()).map(|((a, b), c)| apart(a, b) > 20 && apart(c, b) < 7).collect()
        }).collect();
        // once as a film, and once each picture as if it were the first
        let run = |kept: bool| {
            let mut f = film(&set, &first);
            let off: Vec<Vec<Option<i32>>> = all.iter().zip(&free).map(|((img, wall, found, ..), free)| {
                if !kept { f = film(&set, &first); }
                let now = f.draw(img, &[(1, found.people[0].clone(), 1.0)]);
                free.iter().zip(wall.pixels().zip(now.pixels())).map(|(f, (b, c))| f.then(|| apart(c, b))).collect()
            }).collect();
            let (mut wrong, mut n, mut jumps, mut m) = (0, 0, 0, 0);
            for (i, o) in off.iter().enumerate().skip(3) { for (a, was) in o.iter().zip(&off[i - 1]) { if let Some(a) = a { n += 1; if *a > 24 { wrong += 1; }
                if let Some(was) = was { m += 1; if (a - was).abs() > 24 { jumps += 1; } } } } }
            (wrong as f32 * 100.0 / n as f32, jumps as f32 * 100.0 / m as f32)
        };
        let (alone, kept) = (run(false), run(true));
        println!("{name:<8} tone {tone}: wrong {:.1}% > {:.1}%, jumps {:.1}% > {:.1}%", alone.0, kept.0, alone.1, kept.1);
        assert!(kept.1 < alone.1 * 0.4 && kept.0 < alone.0 * 0.7);
    } }
}

// hair coloured with a brush and a place moved by hand are on the face, not on
// the picture: once the head has gone elsewhere, so have they
#[test]
fn what_was_done_by_hand_goes_along() {
    for tone in [2, 9] {
        let first = shot(&face(tone));
        let second = shot(&Look { at: At { x: face(tone).at.x + 0.1, y: face(tone).at.y }, ..face(tone) });
        let p = &first.1.people[0].face.as_ref().unwrap().at;
        // the hair right over the forehead, and the chin
        let (top, chin) = (p[10], p[152]);
        let mut f = film(&json!([{ "person": 1, "points": { "chin": [0, 0.15] }, "dye": [{ "r": 0.04, "at": [[top.x - 0.03, top.y - 0.06], [top.x + 0.03, top.y - 0.06]], "colour": "#c81e46", "much": 100 }] }]), &first);
        let (w, h) = (first.0.width() as f32, first.0.height() as f32);
        for (shot, by) in [(&first, 0.0), (&second, 0.1)] {
            let now = f.draw(&shot.0, &[(1, shot.1.people[0].clone(), 1.0)]);
            let at = |img: &RgbImage, x: f32, y: f32| img.get_pixel(((x + by) * w) as u32, (y * h) as u32).0;
            let (was, is) = (at(&shot.0, top.x, top.y - 0.06), at(&now, top.x, top.y - 0.06));
            assert!(i32::from(is[0]) - i32::from(is[1]) > i32::from(was[0]) - i32::from(was[1]) + 25, "tone {tone}, {by}: {was:?} {is:?}");
            let changed = |y0: f32, y1: f32| { let mut n = (0.0, 0.0); for (x, y, v) in now.enumerate_pixels() { let fy = y as f32 / h; if fy > y0 && fy < y1 && v != shot.0.get_pixel(x, y) { n = (n.0 + x as f32 / w, n.1 + 1.0); } } (n.0 / n.1, n.1) };
            for (y0, y1) in [(top.y - 0.12, top.y), (chin.y - 0.03, chin.y + 0.05)] { let (mid, n) = changed(y0, y1); assert!(n > 100.0 && (mid - top.x - by).abs() < 0.03, "tone {tone}, {by}: {mid} {n}"); }
        }
    }
}
