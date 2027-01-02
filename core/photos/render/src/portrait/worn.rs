//! The makeup a face in a photo wears, measured by place as Portrait's own
//! sliders would paint it: what a look is made of that is copied from a photo.
//! Only colours and strengths come of it: nothing says whose face it was, and
//! nothing of how it is shaped.
//!
//! What a face has of its own cannot be told from makeup near to it, so what
//! may be its own is left out: a light makeup is not seen here. Lashes, contour,
//! brows, and whatever has the skin's own colour are not measured.
use super::{makeup, places::{middle, Head, Places, Skin}, sheet::{bright, together, Grid, Plane, Sheet}, CELLS};
use crate::light::Picture;
use commonty_photos_core::{found::Person, portrait::How};
use serde_json::{json, Map, Value};

/// The sliders, by their groups, of what `who` wears in `p`; None where no
/// face is seen or nothing is seen on it.
pub fn worn(p: &Picture, who: &Person) -> Option<Value> {
    let size = (p.width, p.height);
    let head = who.face.as_ref().and_then(|f| Head::of(f, size)).filter(|h| h.eyes >= LEAST)?;
    let (lo, hi) = head.room(0.30, 0.55, 0.5);
    let grid = Grid::over(size, lo, hi, head.eyes / CELLS)?;
    let s = Sheet::of(p, grid);
    let at = Places::of(&head, grid);
    let skin = Skin::of(&s, &at, who, size)?;
    let mut set = Map::new();
    for (name, f) in [("blush", blush as fn(&Sheet, &Places, &Skin) -> _), ("shadow", shadow)] {
        if let Some((k, c)) = f(&s, &at, &skin) { set.insert(name.into(), json!({ "much": tidy(k), "colour": c })); }
    }
    if let Some(k) = liner(&s, &at, &skin) { set.insert("liner".into(), tidy(k).into()); }
    // lips near to bare belong to the look where the rest of the face has one
    if let Some((d, seen)) = lips(&s, &at, &skin) {
        if painted_lips(d) || !set.is_empty() { set.insert("lips".into(), json!({ "much": if painted_lips(d) { 90 } else { 60 }, "colour": hex(seen) })); }
    }
    (!set.is_empty()).then(|| json!({ "makeup": set }))
}

// pixels between the eyes: smaller, and a lid is only its shade
const LEAST: f32 = 40.0;

fn tidy(k: f32) -> i64 { k.round() as i64 }

// the middle colour of a part, of those cells it is surely in
fn colour(s: &Sheet, on: &Plane, least: f32) -> Option<[f32; 3]> {
    let all: Vec<usize> = (0..on.v.len()).filter(|&i| on.v[i] > least).collect();
    (all.len() > 20).then(|| [0, 1, 2].map(|c| middle(all.iter().map(|&i| s.was[c].v[i]).collect()).0))
}
// a colour as it is written down
fn hex(t: [f32; 3]) -> String { let [r, g, b] = crate::light::Picture { width: 1, height: 1, px: vec![together(t).map(f32::exp)] }.shown().get_pixel(0, 0).0; format!("#{r:02x}{g:02x}{b:02x}") }

/// The pigment that laid on `own` comes out as `seen` at a weight of `w`
/// (makeup's `lay`, backwards): how much of it, the pigment itself no further
/// from the skin than one is, and the rest as strength.
fn pigment(own: [f32; 3], seen: [f32; 3], w: f32, body: f32) -> (f32, [f32; 3]) {
    let d = [1, 2].map(|c| seen[c] - own[c]);
    let light = bright(seen) - bright(own);
    let light = if light > 0.0 { light / body } else { light };
    // as strong as most are worn, unless it would take more than a pigment has
    let k = (d[0].hypot(d[1]).max(light.abs()) / (w * FULL)).clamp(0.5, 1.0);
    let (a, b) = (own[1] + d[0] / (w * k), own[2] + d[1] / (w * k));
    (k * 100.0, [bright(own) + light / (w * k) - bright([0.0, a, b]), a, b])
}
// how far a strong pigment lies from skin
const FULL: f32 = 2.2;

// How far a part of a face is from its skin: browner, redder, lighter.
type Off = [f32; 3];
fn off(seen: [f32; 3], own: [f32; 3]) -> Off { [seen[1] - own[1], seen[2] - own[2], bright(seen) - bright(own)] }

// What is past these was put on. They are the widest that bare faces were seen
// to have, in photos by many lights: a lid lies in shade, a cheek is flushed.
fn painted_lips(d: Off) -> bool { d[1] > 0.55 || d[0] > 0.9 || d[2] < -1.1 }
fn flushed(d: Off) -> bool { d[1] > 0.16 }
fn shaded(d: Off) -> bool { d[1] > 0.22 || d[1] > 0.06 && (-1.3..-0.4).contains(&d[2]) || d[0] < -0.8 }

// it covers all of them, so its colour is what is seen
fn lips(s: &Sheet, p: &Places, skin: &Skin) -> Option<(Off, [f32; 3])> {
    let (seen, own) = (colour(s, &makeup::lips_of(s, p, skin), 0.9)?, skin.tone.map(|t| t.0));
    Some((off(seen, own), seen))
}

// the cheeks beside the forehead and the chin
fn blush(s: &Sheet, p: &Places, skin: &Skin) -> Option<(f32, String)> {
    let on = p.near(&[50, 205, 280, 425], 0.26).with(&skin.face, |a, b| a * b);
    let round = p.near(&[151, 108, 337, 152, 148, 377, 172, 397], 0.20).with(&skin.face, |a, b| a * b);
    let (seen, own) = (colour(s, &on, 0.6)?, colour(s, &round, 0.6)?);
    let rich = makeup::rich(bright(own));
    let (k, to) = pigment(own, seen, 0.75 * (0.42 + 0.20 * rich), 0.30 + 0.25 * rich);
    flushed(off(seen, own)).then(|| (k, hex(to)))
}

fn shadow(s: &Sheet, p: &Places, skin: &Skin) -> Option<(f32, String)> {
    let (mut seen, own) = (colour(s, &makeup::lids_of(p, skin), 0.3)?, skin.tone.map(|t| t.0));
    let d = off(seen, own);
    // (a lid in the light is no white shadow)
    seen[0] += 0.10 - (d[2] + 0.10).max(0.0);
    let rich = makeup::rich(bright(own));
    let (k, to) = pigment(own, seen, 0.45 * (0.62 + 0.13 * rich), 0.5 + 0.25 * rich);
    shaded(d).then(|| (k, hex(to)))
}

// how far from the lid's own light to the line's the lid's rim is: the lashes'
// own shade is about half of that way
fn liner(s: &Sheet, p: &Places, skin: &Skin) -> Option<f32> {
    let (seen, lid) = (colour(s, &makeup::rims_of(p), 0.5)?, colour(s, &makeup::lids_of(p, skin), 0.3)?);
    let ink = bright(makeup::chosen("makeup", "liner", &How::default()));
    let way = (bright(lid) - bright(seen)) / (bright(lid) - ink).max(0.3);
    (way > 0.55).then(|| (way * 100.0).min(90.0))
}
