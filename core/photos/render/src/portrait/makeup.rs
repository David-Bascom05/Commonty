//! Makeup, brows and lenses on a sheet, each from 0 to 1. A colour is laid on
//! as a pigment is: it takes the place of the skin's own colour, and the light
//! that falls on the face, the pores and the lines stay as they are. How
//! bright it comes out goes by the skin under it, so that the same blush is
//! seen on dark skin and is not chalk there.
use super::places::*;
use super::sheet::{apart, bright, far, rise, three, Plane, Sheet};
use commonty_photos_core::portrait::{colour, slider, How, One};

// the eye's lids, from the outer corner inwards, and the brow's two edges
const LID: [[usize; 9]; 2] = [[33, 246, 161, 160, 159, 158, 157, 173, 133], [263, 466, 388, 387, 386, 385, 384, 398, 362]];
const FOLD: [[usize; 9]; 2] = [[130, 247, 30, 29, 27, 28, 56, 190, 243], [359, 467, 260, 259, 257, 258, 286, 414, 463]];
const BONE: [[usize; 7]; 2] = [[113, 225, 224, 223, 222, 221, 189], [342, 445, 444, 443, 442, 441, 413]];
const LOWER: [[usize; 9]; 2] = [[33, 7, 163, 144, 145, 153, 154, 155, 133], [263, 249, 390, 373, 374, 380, 381, 382, 362]];

/// A screen's colour as shading, melanin and blood.
pub fn ink(c: [u8; 3]) -> [f32; 3] { apart(crate::light::Picture::of(&image::RgbImage::from_pixel(1, 1, image::Rgb(c))).px[0]) }
// the colour set, or the slider's first
pub fn chosen(group: &str, name: &str, h: &How) -> [f32; 3] { ink(h.colour.or_else(|| slider(group, name)?.colours.first().and_then(|c| colour(c))).unwrap_or_default()) }

// a smooth line through places, so many of them
fn curve(p: &[(f32, f32)], n: usize) -> Vec<(f32, f32)> {
    let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    (0..n).map(|i| {
        let t = i as f32 / (n - 1) as f32 * (p.len() - 1) as f32;
        let (k, t) = ((t as isize).min(p.len() as isize - 2), t - (t.floor()).min(p.len() as f32 - 2.0));
        let (a, b, c, d) = (at(k - 1), at(k), at(k + 1), at(k + 2));
        let f = |a: f32, b: f32, c: f32, d: f32| b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        (f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1))
    }).collect()
}
fn between(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) { (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) }
// always the same numbers, 0 to 1, for the same place of the same thing
pub fn chance(n: u32, k: u32) -> f32 { let mut h = n.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca6b); h ^= h >> 15; h = h.wrapping_mul(0xc2b2_ae35); h ^= h >> 13; (h & 0xffff) as f32 / 65535.0 }

// The pigment `to` where `on` says. `soft` is what its colour is measured on,
// `mid` how bright the part is that it covers. One darker than the skin
// darkens it as much as it colours it; a lighter one only by its `body`, or it
// is chalk.
pub struct Pigment { pub to: [f32; 3], pub mid: f32, pub body: f32 }
pub fn lay(s: &mut Sheet, soft: &[Plane; 3], on: &Plane, k: f32, p: &Pigment) {
    let up = bright(p.to) - p.mid;
    let up = if up > 0.0 { up * p.body } else { up };
    for i in 0..on.v.len() {
        let w = on.v[i] * k;
        if w < 1e-4 { continue; }
        let d = [0.0, (p.to[1] - soft[1].v[i]) * w, (p.to[2] - soft[2].v[i]) * w];
        s.now[0].v[i] += up * w - bright(d);
        for (now, d) in s.now.iter_mut().zip(d).skip(1) { now.v[i] += d; }
    }
}
// how much more of it darker skin needs for the same to be seen, 0 to 1:
// what is made for it has more pigment too
pub fn rich(mid: f32) -> f32 { rise(-0.5, -2.4, mid) }
// and one nothing shows through: a pencil, a lash
fn cover(s: &mut Sheet, on: &Plane, k: f32, to: [f32; 3]) {
    for i in 0..on.v.len() { let w = on.v[i] * k; if w > 1e-4 { for (now, to) in s.now.iter_mut().zip(to) { now.v[i] += (to - now.v[i]) * w; } } }
}
fn middle_of(s: &Sheet, on: &Plane) -> f32 { let b = s.brightness(); middle((0..on.v.len()).filter(|&i| on.v[i] > 0.5).map(|i| b.v[i]).collect()).0 }
// what is brighter in it than in the skin under it, and no more
fn shade(s: &mut Sheet, on: &Plane, k: f32) { for (v, on) in s.now[0].v.iter_mut().zip(&on.v) { *v += on * k; } }

// how far an eye is turned to us: 0 where the head hides it
fn seen(p: &Places, side: usize) -> f32 {
    let wide = |s: usize| { let (a, b) = (p.at[EYES[s][0]], p.at[EYES[s][8]]); (a.0 - b.0).hypot(a.1 - b.1) };
    rise(0.25, 0.5, wide(side) / wide(1 - side).max(1e-3))
}

pub fn draw(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    // what was there before first
    if one.at("makeup", "clear") > 0.0 { clear(s, p, skin, one.at("makeup", "clear")); }
    for (n, f) in [("contour", contour as fn(&mut Sheet, &Places, &Skin, &One)), ("nose", nose), ("blush", blush), ("highlight", highlight), ("aegyo", aegyo), ("freckles", freckles), ("dimples", dimples), ("mark", mark),
        ("crease", crease), ("shadow", shadow), ("glitter", glitter), ("liner", liner), ("lashes", lashes), ("lips", lips), ("lipline", lipline)] {
        if one.much("makeup", n).any() { f(s, p, skin, one); }
    }
}

// one tool, on each side that has it: its strength, its bell along lines
fn sides(one: &One, name: &str, mut f: impl FnMut(usize, f32, &How)) {
    let h = one.how("makeup", name);
    for side in 0..2 { let k = h.much.side(side == 1); if k > 0.0 { f(side, k, &h); } }
}

fn blush(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let soft = three(|c| s.now[c].blur_in(&skin.face, 0.03 * p.e));
    let mid = bright(skin.tone.map(|t| t.0));
    sides(one, "blush", |side, k, h| {
        let pick = |a: &[usize], b: &[usize]| if side == 0 { a.to_vec() } else { b.to_vec() };
        let (ids, r) = match h.style {
            0 => (pick(&[50, 205], &[280, 425]), 0.34),
            1 => (pick(&[205, 50, 123, 116], &[425, 280, 352, 345]), 0.30),
            2 => (pick(&[50, 101, 198, 195], &[280, 330, 420, 195]), 0.26),
            3 => (pick(&[117, 118, 119, 101], &[346, 347, 348, 330]), 0.24),
            _ => (pick(&[116, 143, 156, 71], &[345, 372, 383, 301]), 0.27),
        };
        let on = p.near(&ids, r).with(&skin.face, |a, b| a * b);
        // over its own colour only the redder of the two is seen
        lay(s, &soft, &on, k * (0.42 + 0.20 * rich(mid)), &Pigment { to: chosen("makeup", "blush", h), mid, body: 0.30 + 0.25 * rich(mid) });
    });
}

// shade where a face falls back, in the skin's own colour and a little browner
fn contour(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let mid = bright(skin.tone.map(|t| t.0));
    sides(one, "contour", |side, k, h| {
        let pick = |a: &[usize], b: &[usize]| if side == 0 { a.to_vec() } else { b.to_vec() };
        let (cheek, jaw, temple) = (pick(&[93, 147, 187], &[323, 376, 411]), pick(&[132, 58, 172, 136, 150], &[361, 288, 397, 365, 379]), pick(&[21, 54, 103], &[251, 284, 332]));
        let parts: &[(&[usize], f32, f32)] = match h.style { 0 => &[(&cheek, 0.24, 0.8), (&jaw, 0.20, 0.7), (&temple, 0.24, 0.6)], 1 => &[(&cheek, 0.15, 1.3), (&temple, 0.18, 0.8)], _ => &[(&jaw, 0.20, 1.2)] };
        for (ids, r, more) in parts {
            let on = p.near(ids, *r).with(&skin.all, |a, b| a * b);
            shade(s, &on, -(0.30 + 0.45 * rich(mid)) * k * more);
            for (v, on) in s.now[1].v.iter_mut().zip(&on.v) { *v += on * 0.10 * k * more; }
        }
    });
}
fn nose(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let k = one.at("makeup", "nose");
    for ids in [[193, 122, 196, 236], [417, 351, 419, 456]] { let on = p.near(&ids, 0.075).with(&skin.face, |a, b| a * b); shade(s, &on, -0.26 * k); }
    let on = p.near(&[168, 197, 195, 5], 0.05).with(&skin.face, |a, b| a * b);
    shade(s, &on, 0.14 * k);
}
fn highlight(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let soft = three(|c| s.now[c].blur_in(&skin.face, 0.03 * p.e));
    let more = 1.0 + 1.1 * rich(bright(skin.tone.map(|t| t.0)));
    sides(one, "highlight", |side, k, h| {
        let m = side;
        let wet = h.style == 1;
        let to = chosen("makeup", "highlight", h);
        let places: [(&[usize], f32); 5] = [(&[[117, 111, 143], [346, 340, 372]][m], 0.12), (&[[225, 224], [445, 444]][m], 0.05), (&[6, 197, 195, 5], 0.045), (&[[37, 0], [267, 0]][m], 0.03), (&[[133, 243], [362, 463]][m], 0.05)];
        for (i, (ids, r)) in places.iter().enumerate() {
            // (what both sides share is half of each)
            let half = if i == 2 { 0.5 } else { 1.0 };
            let on = p.near(ids, r * if wet { 0.75 } else { 1.0 }).with(&skin.face, |a, b| a * b * half);
            let much = k * if wet { 0.46 } else { 0.30 } * more;
            shade(s, &on, much);
            lay(s, &soft, &on, k * 0.35, &Pigment { to, mid: 0.0, body: 0.0 });
        }
    });
}
// the small fullness right under the lashes
fn aegyo(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "aegyo", |side, k, _| {
        let low = curve(&p.line(&LOWER[side][1..8]), 17);
        let down = |by: f32| low.iter().map(|q| (q.0 + p.down.0 * by * p.e, q.1 + p.down.1 * by * p.e)).collect::<Vec<_>>();
        for (by, r, much) in [(0.085, 0.045, 0.20), (0.165, 0.022, -0.15)] { let on = Plane::near(p.w, p.h, &down(by), r * p.e).with(&skin.wash, |a, b| a * b); shade(s, &on, much * k * seen(p, side)); }
    });
}

// small round things: places in cells, how wide and how strong
fn dots(p: &Places, all: impl Iterator<Item = ((f32, f32), f32, f32)>) -> Plane {
    let mut out = Plane::new(p.w, p.h);
    for ((x, y), r, k) in all {
        let (x0, x1, y0, y1) = ((x - r - 1.0).max(0.0) as usize, ((x + r + 2.0).max(0.0) as usize).min(p.w), (y - r - 1.0).max(0.0) as usize, ((y + r + 2.0).max(0.0) as usize).min(p.h));
        for j in y0..y1 { for i in x0..x1 { let v = &mut out.v[j * p.w + i]; *v = v.max(k * rise(r, r * 0.35, (i as f32 - x).hypot(j as f32 - y))); } }
    }
    out
}
// a place among three points of a face, the same one on every picture of it
fn among(p: &Places, of: &[usize], n: u32) -> (f32, f32) {
    let id = |k: u32| p.at[of[(chance(n, k) * of.len() as f32) as usize % of.len()]];
    between(between(id(1), id(2), chance(n, 4)), id(3), chance(n, 5) * 0.66)
}
fn freckles(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("makeup", "freckles");
    let parts: &[(&[usize], u32)] = match h.style {
        0 => &[(&[51, 195, 281, 5, 101, 330, 198, 420], 46)],
        1 => &[(&[50, 101, 36, 118, 117], 34), (&[280, 330, 266, 347, 346], 34)],
        _ => &[(&[51, 195, 281, 5, 101, 330], 36), (&[50, 101, 205, 118, 117, 123], 44), (&[280, 330, 425, 347, 346, 352], 44), (&[109, 151, 338, 107, 336], 20)],
    };
    let all = parts.iter().enumerate().flat_map(|(a, (of, n))| (0..*n).map(move |i| { let n = a as u32 * 1000 + i; (among(p, of, n), p.e * (0.011 + 0.013 * chance(n, 6)), 0.45 + 0.55 * chance(n, 7)) }));
    let on = dots(p, all).with(&skin.face, |a, b| a * b);
    for i in 0..on.v.len() { let w = on.v[i] * h.much.left; if w > 0.0 { s.now[1].v[i] += w * 0.62; s.now[0].v[i] -= w * 0.08; } }
}
fn mark(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "mark", |side, k, h| {
        // from a point, outwards and down
        let (id, out, down) = [([39, 269], 0.10, -0.16), ([111, 340], 0.02, 0.10), ([205, 425], 0.0, 0.0), ([182, 406], 0.05, 0.14)][h.style];
        let at = p.from(id[side], if side == 0 { -out } else { out }, down);
        cover(s, &dots(p, [(at, 0.026 * p.e, 1.0)].into_iter()).with(&skin.wash, |a, b| a * b), k * 0.9, { let t = skin.tone; [t[0].0 - 0.75, t[1].0 + 1.1, t[2].0] });
    });
}
fn dimples(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "dimples", |side, k, _| {
        let o = if side == 0 { -1.0 } else { 1.0 };
        let line = |out: f32| [(0.01, -0.08), (0.03, -0.01), (0.01, 0.06)].map(|(x, y)| p.from([61, 291][side], o * (out + x), y));
        for (out, r, much) in [(0.22, 0.035, -0.30), (0.165, 0.04, 0.10)] { let on = Plane::near(p.w, p.h, &line(out), r * p.e).with(&skin.face, |a, b| a * b); shade(s, &on, much * k); }
    });
}

// the lid and up to the brow's bone, without the eye and the brow
fn lid(p: &Places, skin: &Skin, side: usize) -> Plane { lid_of(p, side).with(&skin.wash, |a, b| a * b) }
fn lid_of(p: &Places, side: usize) -> Plane {
    let mut line = curve(&p.line(&LID[side]), 25);
    let mut top: Vec<(f32, f32)> = BONE[side].iter().map(|&i| p.at[i]).collect();
    top[0] = between(top[0], p.at[LID[side][8]], -0.10);
    line.extend(curve(&top, 21).into_iter().rev());
    let brow = p.grown(&BROWS[side], 0.02);
    Plane::filled(p.w, p.h, &line).blur(0.035 * p.e).with(&brow, |a, b| a * (1.0 - b))
}
fn shadow(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let soft = three(|c| s.now[c].blur_in(&skin.wash, 0.03 * p.e));
    sides(one, "shadow", |side, k, h| {
        let (k, e) = (k * seen(p, side), p.e);
        let (rim, under) = (curve(&p.line(&LID[side]), 25), curve(&p.line(&LOWER[side]), 25));
        let near = |l: &[(f32, f32)], r: f32| Plane::near(p.w, p.h, l, r * e);
        let lid = lid(p, skin, side);
        let low = |r: f32| near(&under, r).with(&skin.wash, |a, b| a * b);
        let on = match h.style {
            0 => lid.with(&near(&rim, 0.30), |a, b| a * b),
            1 => lid.with(&near(&rim, 0.36), |a, b| a * b.sqrt()).with(&low(0.09), |a, b| a.max(b * 0.8)),
            2 => lid.with(&near(&curve(&p.line(&FOLD[side]), 25), 0.085), |a, b| (a * 1.2).min(1.0) * b),
            3 => { let (a, b) = (near(&rim[..8], 0.24), near(&rim[17..], 0.20)); lid.with(&a.with(&b, f32::max), |x, y| x * y) }
            _ => low(0.10),
        };
        let mid = middle_of(s, &lid);
        let p0 = Pigment { to: chosen("makeup", "shadow", h), mid, body: 0.5 + 0.25 * rich(mid) };
        lay(s, &soft, &on, k * if h.style == 1 { 0.85 } else { 0.62 + 0.13 * rich(mid) }, &p0);
        // the lid's middle lighter between the two
        if h.style == 3 { let on = near(&rim[9..16], 0.10).with(&lid, |a, b| a * b); shade(s, &on, 0.22 * k); }
    });
}
fn glitter(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "glitter", |side, k, h| {
        let (rim, top) = (curve(&p.line(&LID[side]), 33), curve(&p.line(&BONE[side]), 33));
        let all = (0..230).map(|i| { let n = side as u32 * 1000 + i; ({ let i = 2 + (chance(n, 1) * 28.0) as usize; between(rim[i], top[i], 0.62 * chance(n, 2).powf(1.4)) }, p.e * (0.007 + 0.008 * chance(n, 6)), 0.25 + 0.75 * chance(n, 7).powi(2)) });
        let on = dots(p, all).with(&lid(p, skin, side), |a, b| a * (b * 1.5).min(1.0));
        let to = chosen("makeup", "glitter", h);
        // as light as what shines on the skin there, not as paper
        for i in 0..on.v.len() { let w = on.v[i] * k * seen(p, side); if w > 0.0 { let was = s.now_at(i); let b = bright(was); let up = (b + 1.5).min(bright(to) + 0.1).max(b); for c in 1..3 { s.now[c].v[i] += (to[c] - was[c]) * w * 0.8; } let now = bright(s.now_at(i)); s.now[0].v[i] += (b + (up - b) * w) - now; } }
    });
}

fn liner(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "liner", |side, k, h| {
        let rim = curve(&p.line(&LID[side]), 33);
        let up = (-p.down.0 * p.e, -p.down.1 * p.e);
        let wide = [0.030, 0.036, 0.062, 0.050][h.style];
        // widest over the outer half, and to nothing at the inner corner
        let mut line = rim.clone();
        line.extend((0..33).rev().map(|i| { let t = i as f32 / 32.0; let w = wide * (1.0 - 0.75 * t) * rise(1.0, 0.8, t); (rim[i].0 + up.0 * w, rim[i].1 + up.1 * w) }));
        let mut on = Plane::filled(p.w, p.h, &line);
        if h.style == 1 || h.style == 2 {
            // on from the lower lid's own line, up towards the end of the brow
            let (a, inner) = (rim[0], rim[32]);
            let out = ((a.0 - inner.0) / p.e, (a.1 - inner.1) / p.e);
            let l = out.0.hypot(out.1).max(1e-3);
            let tip = (a.0 + (out.0 / l * 0.17) * p.e + up.0 * 0.11, a.1 + (out.1 / l * 0.17) * p.e + up.1 * 0.11);
            let top = (rim[5].0 + up.0 * wide, rim[5].1 + up.1 * wide);
            let mid = between(between(a, tip, 0.45), top, 0.18);
            on = on.with(&Plane::filled(p.w, p.h, &[between(a, rim[2], 0.3), tip, mid, top, rim[5]]), f32::max);
        }
        let on = if h.style == 3 { let a = on.blur(0.022 * p.e).each(|v| (v * 1.3).min(1.0)); let b = Plane::near(p.w, p.h, &curve(&p.line(&LOWER[side][..6]), 17), 0.03 * p.e).each(|v| v * 0.6); a.with(&b, f32::max) } else { on.blur(0.5) };
        cover(s, &on.with(&skin.over, |a, b| a * b), k * seen(p, side) * 0.92, chosen("makeup", "liner", h));
    });
}

// Each lash a line from the lid, bent and to a point. Nobody's lashes are
// alike: their length and way vary, always in the same way.
fn lashes(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    sides(one, "lashes", |side, k, h| {
        let e = p.e;
        let mut on = Plane::new(p.w, p.h);
        let mut row = |ids: &[usize; 9], way: f32, n: u32, long: &dyn Fn(f32) -> f32| {
            let rim = curve(&p.line(ids), 65);
            let (a, b) = (rim[0], rim[64]);
            let out = ((a.0 - b.0) / (a.0 - b.0).hypot(a.1 - b.1).max(1e-3), (a.1 - b.1) / (a.0 - b.0).hypot(a.1 - b.1).max(1e-3));
            let up = (-p.down.0 * way, -p.down.1 * way);
            for i in 0..n {
                let c = |k: u32| chance(side as u32 * 977 + i + if way > 0.0 { 0 } else { 500 }, k) - 0.5;
                let t = 0.03 + 0.90 * (i as f32 + 0.5 + c(1) * 0.7) / n as f32;
                let root = rim[((t * 64.0) as usize).min(64)];
                let len = long(t) * e * (1.0 + 0.7 * c(2));
                // outwards at the outer corner, straight up over the middle,
                // and bent up from where it begins
                let side = (1.25 - 2.1 * t) + 0.30 * c(3);
                let tip = (root.0 + (up.0 + out.0 * side) * len, root.1 + (up.1 + out.1 * side) * len);
                let bend = (root.0 + (up.0 * 0.12 + out.0 * side * 0.62) * len, root.1 + (up.1 * 0.12 + out.1 * side * 0.62) * len);
                let line: Vec<(f32, f32)> = (0..=6).map(|j| { let u = j as f32 / 6.0; between(between(root, bend, u), between(bend, tip, u), u) }).collect();
                hair(&mut on, &line, 0.0062 * e);
            }
        };
        let outer = |t: f32| rise(1.0, 0.55, t);
        match h.style {
            0 => row(&LID[side], 1.0, 40, &|t| 0.055 + 0.035 * outer(t)),
            1 => row(&LID[side], 1.0, 46, &|t| 0.085 + 0.065 * outer(t)),
            2 => row(&LID[side], 1.0, 44, &|t| 0.08 + 0.06 * (1.0 - ((t - 0.5) * 2.0).powi(2))),
            3 => row(&LID[side], 1.0, 44, &|t| 0.045 + 0.10 * rise(0.6, 0.0, t)),
            _ => { row(&LID[side], 1.0, 44, &|t| 0.075 + 0.045 * outer(t)); row(&LOWER[side], -1.0, 24, &|t| 0.03 + 0.02 * outer(t)); }
        }
        cover(s, &on.with(&skin.over, |a, b| a * b), k * seen(p, side) * 0.95, chosen("makeup", "lashes", h));
    });
}
// a hair along a line, `r` cells half wide at its root and a third at its tip
fn hair(on: &mut Plane, line: &[(f32, f32)], r: f32) {
    let n = (line.len() - 1) as f32;
    for (i, s) in line.windows(2).enumerate() {
        let r = (r * (1.0 - 0.67 * (i as f32 + 0.5) / n)).max(0.12);
        let (x0, x1, y0, y1) = (s[0].0.min(s[1].0) - r - 1.0, s[0].0.max(s[1].0) + r + 2.0, s[0].1.min(s[1].1) - r - 1.0, s[0].1.max(s[1].1) + r + 2.0);
        for y in y0.max(0.0) as usize..(y1.max(0.0) as usize).min(on.h) { for x in x0.max(0.0) as usize..(x1.max(0.0) as usize).min(on.w) {
            // one thinner than a cell covers a part of it
            let v = (r + 0.5 - far(s, x as f32, y as f32)).clamp(0.0, (2.0 * r).min(1.0));
            let o = &mut on.v[y * on.w + x];
            *o = o.max(v);
        } }
    }
}

// the fold of a double lid: how far up it stands between the lid's rim and
// the bone, at the outer corner, the middle and the inner one
fn crease(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    const WAYS: [[f32; 3]; 7] = [[0.62, 0.70, 0.60], [0.75, 0.66, 0.12], [0.30, 0.74, 0.20], [0.40, 0.44, 0.34], [0.95, 1.05, 0.85], [0.95, 0.66, 0.30], [0.45, 0.66, 0.80]];
    sides(one, "crease", |side, k, h| {
        let (rim, fold) = (curve(&p.line(&LID[side]), 33), curve(&p.line(&FOLD[side]), 33));
        let [a, b, c] = WAYS[h.style];
        let line: Vec<(f32, f32)> = (1..32).map(|i| { let t = i as f32 / 32.0; let f = a * (1.0 - t) * (1.0 - 2.0 * t) + 4.0 * b * t * (1.0 - t) + c * t * (2.0 * t - 1.0); between(rim[i], fold[i], f) }).collect();
        let k = k * seen(p, side);
        let (e, over) = (p.e, &skin.over);
        let on = Plane::near(p.w, p.h, &line, 0.014 * e).with(over, |a, b| a * b);
        shade(s, &on, -0.75 * k);
        for (v, on) in s.now[1].v.iter_mut().zip(&on.v) { *v += on * 0.15 * k; }
        // and the lid under it a little lighter, as it comes forward
        let mut under = rim.clone();
        under.extend(line.iter().rev());
        let on = Plane::filled(p.w, p.h, &under).blur(0.02 * e).with(&skin.wash, |a, b| a * b);
        shade(s, &on, 0.08 * k);
    });
}

// The gap between the lips. Of lips that touch, the points still say there is
// a narrow one: what looks there as the lips do is lips.
fn gap(s: &Sheet, p: &Places) -> Plane {
    let mouth = p.filled(&MOUTH);
    let high = { let (a, b) = (p.at[13], p.at[14]); (a.0 - b.0).hypot(a.1 - b.1) / p.e };
    let shut = rise(0.18, 0.10, high);
    if shut == 0.0 { return mouth; }
    let lips = p.filled(&LIPS).with(&mouth, |a, b| a * (1.0 - b));
    let soft = three(|c| s.now[c].blur(0.008 * p.e));
    let mid = [0, 1, 2].map(|c| middle((0..lips.v.len()).filter(|&i| lips.v[i] > 0.9).map(|i| soft[c].v[i]).collect()).0);
    Plane { w: p.w, h: p.h, v: (0..mouth.v.len()).map(|i| {
        if mouth.v[i] == 0.0 { return 0.0; }
        let far = [0, 1, 2].map(|c| (soft[c].v[i] - mid[c]).abs());
        mouth.v[i] * (1.0 - shut * rise(0.9, 0.5, far[0]) * rise(0.45, 0.25, far[1].max(far[2])))
    }).collect() }
}

/// Where worn.rs measures what is put on: the lips without what shows between them,
pub fn lips_of(s: &Sheet, p: &Places, skin: &Skin) -> Plane { p.filled(&LIPS).with(&gap(s, p), |a, b| a * (1.0 - b)).with(&skin.over, |a, b| a * b) }
/// both lids over the lashes, as a shadow lies,
pub fn lids_of(p: &Places, skin: &Skin) -> Plane {
    let one = |side: usize| lid(p, skin, side).with(&Plane::near(p.w, p.h, &curve(&p.line(&LID[side]), 25), 0.30 * p.e), |a, b| a * rise(0.15, 0.3, b) * rise(0.92, 0.8, b) * rise(0.3, 0.6, seen(p, side)));
    one(0).with(&one(1), f32::max)
}
/// and the lids' rims, as a line does.
pub fn rims_of(p: &Places) -> Plane {
    let one = |side: usize| { let rim = curve(&p.line(&LID[side]), 33); let up = (-p.down.0 * p.e * 0.016, -p.down.1 * p.e * 0.016); Plane::near(p.w, p.h, &rim[4..24].iter().map(|q| (q.0 + up.0, q.1 + up.1)).collect::<Vec<_>>(), 0.02 * p.e).each(|v| v * seen(p, side)) };
    one(0).with(&one(1), f32::max)
}

fn lips(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("makeup", "lips");
    let (k, e) = (h.much.left, p.e);
    let mouth = gap(s, p);
    let whole = p.filled(&LIPS).with(&mouth, |a, b| a * (1.0 - b)).with(&skin.over, |a, b| a * b);
    if whole.v.iter().sum::<f32>() < 30.0 { return; }
    let soft = three(|c| s.now[c].blur_in(&whole, 0.02 * e));
    let mid = middle_of(s, &whole);
    let light = s.brightness().blur_in(&whole, 0.012 * e);
    // its edge a little soft, as on skin; worn from the middle out for blurred
    let on = if h.style == 3 {
        let inner = Plane::near(p.w, p.h, &curve(&p.line(&[78, 191, 80, 81, 82, 13, 312, 311, 310, 415, 308]), 33), 0.19 * e);
        p.filled(&LIPS).blur(0.03 * e).with(&mouth, |a, b| a * (1.0 - b)).with(&skin.over, |a, b| a * b).with(&inner, |a, b| a * (0.25 + 0.75 * b)).with(&whole, |a, b| a * (0.45 + 0.55 * b))
    } else { whole.blur(0.008 * e).with(&whole, |a, b| (a * b).max(0.0).sqrt()) };
    // (past the lips' edge its colour is measured on the lips beside it)
    lay(s, &soft, &on, k * 0.92, &Pigment { to: chosen("makeup", "lips", &h), mid, body: 0.8 });
    match h.style {
        // no light on it, and its dry lines a little less
        1 => for i in 0..on.v.len() { let w = on.v[i] * k; if w > 0.0 { s.now[0].v[i] -= w * 0.75 * (light.v[i] - mid).max(0.0); } },
        // wet: the light that is there stronger, and a line of it on each lip
        2 => {
            let line = |ids: &[(usize, usize)], t: f32| curve(&ids.iter().map(|(a, b)| between(p.at[*a], p.at[*b], t)).collect::<Vec<_>>(), 17);
            let (low, top) = (Plane::near(p.w, p.h, &line(&[(178, 181), (87, 84), (14, 17), (317, 314), (402, 405)], 0.42), 0.035 * e), Plane::near(p.w, p.h, &line(&[(81, 39), (82, 37)], 0.5), 0.02 * e).with(&Plane::near(p.w, p.h, &line(&[(312, 267), (311, 269)], 0.5), 0.02 * e), f32::max));
            for i in 0..on.v.len() {
                let w = on.v[i] * k;
                if w <= 0.0 { continue; }
                let d = (light.v[i] - mid).max(0.0);
                // the lips' own lines break it
                let broken = rise(-0.16, 0.10, s.now[0].v[i] - soft[0].v[i] + 0.04);
                let up = w * (d * 0.8 + (low.v[i] * 0.85 + top.v[i] * 0.55) * broken);
                let b = bright(s.now_at(i));
                let to = (b + up).min(0.0f32.max(b));
                // light thrown back is white
                let white = (up * 0.35).min(0.45);
                let l = s.now_at(i);
                for c in 1..3 { s.now[c].v[i] -= l[c] * white; }
                let now = bright(s.now_at(i));
                s.now[0].v[i] += to - now;
            }
        }
        _ => {}
    }
}
fn lipline(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("makeup", "lipline");
    let mut ring = curve(&{ let mut l = p.line(&LIPS); l.push(l[0]); l }, 97);
    ring.push(ring[0]);
    let on = Plane::near(p.w, p.h, &ring, 0.017 * p.e).with(&skin.over, |a, b| a * b).with(&p.filled(&MOUTH), |a, b| a * (1.0 - b));
    let soft = three(|c| s.now[c].blur(0.012 * p.e));
    let mid = middle_of(s, &p.filled(&LIPS));
    lay(s, &soft, &on, h.much.left * 0.85, &Pigment { to: chosen("makeup", "lipline", &h), mid, body: 0.7 });
}

/// Brows filled in: hairs where there is little, in their own colour or another.
pub fn brows(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("brows", "fill");
    for (side, points) in BROWS.iter().enumerate() {
        let k = h.much.side(side == 1) * seen(p, side);
        if k <= 0.0 { continue; }
        let e = p.e;
        let shape = p.filled(points);
        let on = shape.blur(0.012 * e).with(&skin.over, |a, b| a * b);
        let b = s.brightness();
        let inside: Vec<usize> = (0..shape.v.len()).filter(|&i| shape.v[i] > 0.9).collect();
        if inside.len() < 20 { continue; }
        // its own hairs: the darkest third of what is there
        let dark = share(inside.iter().map(|&i| b.v[i]).collect(), 0.25);
        let hairs: Vec<usize> = inside.iter().copied().filter(|&i| b.v[i] <= dark).collect();
        let own = [0, 1, 2].map(|c| middle(hairs.iter().map(|&i| s.now[c].v[i]).collect()).0);
        let to = h.colour.map_or(own, ink);
        // another colour first over the hairs that are there
        let soft = three(|c| s.now[c].blur_in(&on, 0.02 * e));
        if h.colour.is_some() { let hairs = Plane { w: p.w, h: p.h, v: (0..on.v.len()).map(|i| on.v[i] * rise(1.0, 0.25, b.v[i] - dark)).collect() }; lay(s, &soft, &hairs, k * 0.9, &Pigment { to, mid: dark, body: 0.85 }); }
        // then drawn ones, the way they grow: up at the inner end, outwards after
        let (top, low) = (curve(&p.line(&points[..5]), 33), curve(&p.line(&points[5..]).into_iter().rev().collect::<Vec<_>>(), 33));
        let mut drawn = Plane::new(p.w, p.h);
        for i in 0..110u32 {
            let c = |k: u32| chance(side as u32 * 4001 + i, k);
            let t = (i as f32 + c(1)) / 110.0; // from the outer end inwards
            let j = ((t * 32.0) as usize).min(32);
            let (a, b) = (low[j], top[j]);
            let root = between(a, b, c(2) * 0.75);
            let (from, out) = (top[(j + 1).min(32)], top[j.saturating_sub(1)]);
            let (dx, dy) = (out.0 - from.0, out.1 - from.1);
            let l = dx.hypot(dy).max(1e-3);
            let (ux, uy) = (-p.down.0, -p.down.1);
            let lift = 0.25 + 0.75 * rise(0.55, 0.95, t);
            let long = (0.055 + 0.035 * c(3)) * e;
            let to = |u: f32| (root.0 + (dx / l * (1.1 - lift + 0.3 * u) + ux * lift) * long * u, root.1 + (dy / l * (1.1 - lift + 0.3 * u) + uy * lift) * long * u);
            hair(&mut drawn, &[to(0.0), to(0.5), to(1.0)], 0.0065 * e);
        }
        let fill = on.with(&drawn, |a, d| a * (0.28 + 0.72 * d));
        // only what is lighter than a hair is filled
        let b = s.brightness();
        let goal = bright(to).min(dark);
        let need = Plane { w: p.w, h: p.h, v: (0..fill.v.len()).map(|i| fill.v[i] * rise(0.0, 0.5, b.v[i] - goal)).collect() };
        cover(s, &need, k * 0.75, to);
    }
}

/// A lens over the iris: another colour with the eye's own pattern, its light
/// and its pupil; the larger ones reach over the white.
pub fn lens(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("eyes", "lens");
    for (side, points) in EYES.iter().enumerate() {
        let k = h.much.side(side == 1) * seen(p, side);
        let (mid, r) = p.iris(side);
        if k <= 0.0 || r < 1.0 { continue; }
        let wide = [1.0, 1.04, 1.10, 1.17, 1.26][h.style] * r;
        let open = p.filled(points).with(&skin.over, |a, b| a * b);
        let d = |i: usize| ((i % p.w) as f32 - mid.0).hypot((i / p.w) as f32 - mid.1);
        let b = s.brightness();
        let iris: Vec<f32> = (0..open.v.len()).filter(|&i| open.v[i] > 0.6 && (0.45 * r..0.9 * r).contains(&d(i))).map(|i| b.v[i]).collect();
        if iris.len() < 12 { continue; }
        let m = middle(iris).0;
        let to = chosen("eyes", "lens", &h);
        for i in 0..open.v.len() {
            if open.v[i] <= 0.0 { continue; }
            let d = d(i);
            let w = open.v[i] * rise(wide * 1.03, wide * 0.95, d) * rise(r * 0.34, r * 0.46, d) * rise(1.9, 1.1, b.v[i] - m) * k;
            // where it lies on the white there is no light in the eye to keep
            let w = if d > r { open.v[i] * rise(wide * 1.03, wide * 0.95, d) * k } else { w };
            if w < 1e-4 { continue; }
            // its own pattern, a darker rim, and lighter low down as a real one
            let pattern = if d < r * 0.96 { (b.v[i] - m).clamp(-0.5, 0.5) * 0.8 } else { 0.0 };
            let low = ((i % p.w) as f32 - mid.0) * p.down.0 + ((i / p.w) as f32 - mid.1) * p.down.1;
            let goal = bright(to) + pattern - 1.1 * rise(0.72, 1.0, d / wide) + 0.25 * low / r;
            let was = s.now_at(i);
            let now = bright(was);
            for c in 1..3 { s.now[c].v[i] += (to[c] - was[c]) * w * 0.9; }
            let after = bright(s.now_at(i));
            s.now[0].v[i] += now + (goal - now) * w * 0.85 - after;
        }
    }
}

// Makeup that is there taken back: lids and cheeks to the skin's own colour,
// lips to what lips are without any, a line along the lid lighter.
fn clear(s: &mut Sheet, p: &Places, skin: &Skin, k: f32) {
    // all of the face by its places, and not by its colour: painted skin has
    // not the colour of skin, and least of all on a dark face
    let mut on = p.filled(&OVAL).with(&skin.over, |a, b| a * b);
    for (ids, by) in [(&EYES[0][..], 0.01), (&EYES[1][..], 0.01), (&BROWS[0][..], 0.03), (&BROWS[1][..], 0.03), (&LIPS[..], 0.01)] { on = on.with(&p.grown(ids, by), |a, b| a * (1.0 - b)); }
    let soft = three(|c| s.now[c].blur_in(&on, 0.03 * p.e));
    // the forehead and the chin have the least on them: what this face is there
    // it is without makeup, unless they are covered
    let plain = p.near(&[151, 108, 337, 109, 338], 0.22).with(&p.near(&[152, 148, 377, 176, 400], 0.16), f32::max).with(&skin.face, |a, b| a * b);
    let plain: Vec<usize> = (0..plain.v.len()).filter(|&i| plain.v[i] > 0.5).collect();
    let own = if (plain.len() as f32) < 0.05 * p.e * p.e { skin.tone } else { [0, 1, 2].map(|c| if c == 0 { skin.tone[0] } else { middle(plain.iter().map(|&i| s.now[c].v[i]).collect()) }) };
    let tone = own.map(|t| t.0);
    // what this skin varies by itself is no makeup: on dark skin that is more
    let vary = own.map(|t| 0.7 * t.1);
    // pigments are neither very light nor very dark: they darkened light skin,
    // and dark skin they made lighter
    let dark = rise(-1.0, -2.2, bright(tone));
    let mut lids = Plane::new(p.w, p.h);
    for side in 0..2 {
        let lid = lid_of(p, side).with(&on, |a, b| a * b);
        let wide = s.now[0].blur_in(&skin.face, 0.18 * p.e);
        for i in 0..lid.v.len() { let w = lid.v[i] * k; if w > 0.0 { s.now[0].v[i] += (wide.v[i] - soft[0].v[i]).clamp(-0.5, 0.8) * w * 0.7; } }
        lids = lids.with(&lid, f32::max);
    }
    // the skin that has none
    let bare = Plane { w: p.w, h: p.h, v: (0..on.v.len()).map(|i| on.v[i] * rise(0.22, 0.06, (soft[2].v[i] - tone[2]).max((soft[1].v[i] - tone[1]).abs() * 0.5) - vary[2]) + 1e-4).collect() };
    let (light, round) = { let b = s.brightness(); (b.blur_in(&on, 0.03 * p.e), b.blur_in(&bare, 0.30 * p.e)) };
    for i in 0..on.v.len() {
        // (hair at the forehead's edge is darker by far)
        let w = on.v[i] * k * 0.85 * rise(-1.6, -1.0, soft[0].v[i] - tone[0]);
        if w < 1e-4 { continue; }
        let dark = dark * (1.0 - lids.v[i]);
        // a light on the skin is white by right, and dark skin shows it most
        let more = rise(0.45, 0.10, soft[0].v[i] - tone[0]).max(lids.v[i]);
        let d = [0, 1, 2].map(|c| { if c == 0 { return 0.0; } let d = tone[c] - soft[c].v[i]; let d = d - d.clamp(-vary[c], vary[c]); d * w * if d > 0.0 { more } else { 1.0 } });
        // and where there was much of it as bright as the skin round it
        s.now[0].v[i] += (round.v[i] - light.v[i]).clamp(-0.4, 0.4) * w * dark * rise(0.05, 0.35, d[1].abs().max(d[2].abs())) - bright(d) * dark;
        for c in 1..3 { s.now[c].v[i] += d[c]; }
    }
    let lips = p.filled(&LIPS).with(&gap(s, p), |a, b| a * (1.0 - b)).with(&skin.over, |a, b| a * b);
    if lips.v.iter().sum::<f32>() > 30.0 {
        // bare lips: the skin with more blood in it, and no lighter
        let to = [tone[0], tone[1] + 0.18, tone[2] + 0.55];
        let (soft, mid) = (three(|c| s.now[c].blur_in(&lips, 0.02 * p.e)), middle_of(s, &lips));
        lay(s, &soft, &lips, k * 0.9, &Pigment { to, mid, body: 0.9 });
    }
}

/// Makeup that flaked, lay down in lines or ran under the eyes.
pub fn mend(s: &mut Sheet, p: &Places, skin: &Skin, k: f32) {
    let e = p.e;
    let fine = s.now[0].blur_in(&skin.face, 0.014 * e);
    // a flake is lighter than a pore's rim, and a line of powder darker than its skin
    for i in 0..fine.v.len() { let w = skin.face.v[i] * k; if w > 0.0 { let d = s.now[0].v[i] - fine.v[i]; s.now[0].v[i] -= w * 0.8 * (d - d.clamp(-0.06, 0.035)); } }
    // smudges: dark and without colour, where lashes and liner run to
    for points in &LOWER {
        let low = curve(&p.line(points), 17);
        let on = Plane { w: p.w, h: p.h, v: (0..p.w * p.h).map(|i| {
            if skin.wash.v[i] == 0.0 { return 0.0; }
            rise(0.40 * e, 0.24 * e, far(&low, (i % p.w) as f32, (i / p.w) as f32)) * skin.wash.v[i]
        }).collect() };
        let (soft, round) = (three(|c| s.now[c].blur_in(&skin.wash, 0.02 * e)), three(|c| s.now[c].blur_in(&skin.face, 0.16 * e)));
        for i in 0..on.v.len() {
            let w = on.v[i] * k;
            if w < 1e-4 { continue; }
            let d = round[0].v[i] - soft[0].v[i];
            let w = w * rise(0.10, 0.35, d);
            for c in 0..3 { s.now[c].v[i] += (round[c].v[i] - soft[c].v[i]) * w; }
        }
    }
}

/// How far a foundation moves the skin: its colour to the one named, and how
/// bright it is part of the way. `None`: to the skin's own, which only evens it.
pub fn foundation(s: &mut Sheet, skin: &Skin, one: &One) {
    let h = one.how("makeup", "foundation");
    let k = h.much.left;
    let tone = [0, 1, 2].map(|c| middle((0..skin.face.v.len()).filter(|&i| skin.face.v[i] > 0.8).map(|i| s.now[c].v[i]).collect()).0);
    let to = h.colour.map_or(tone, ink);
    let e_soft = (s.grid.w.min(s.grid.h) as f32 * 0.012).max(1.0);
    let soft = three(|c| s.now[c].blur_in(&skin.wash, e_soft));
    // no foundation makes another skin: one far from it goes a part of the way
    let far = (bright(to) - bright(tone)).abs().max((to[1] - tone[1]).abs()).max((to[2] - tone[2]).abs());
    let part = (0.6 / far.max(1e-3)).min(1.0);
    let to = [0, 1, 2].map(|c| tone[c] + (to[c] - tone[c]) * part);
    let up = (bright(to) - bright(tone)) * 0.75 * k;
    for i in 0..skin.wash.v.len() {
        let w = skin.wash.v[i];
        if w < 1e-4 { continue; }
        // the same step for all of it, and what stands out of it brought in
        let d = [0.0, ((to[1] - tone[1]) * 0.9 + (tone[1] - soft[1].v[i]) * 0.5) * w * k, ((to[2] - tone[2]) * 0.9 + (tone[2] - soft[2].v[i]) * 0.5) * w * k];
        let b = bright(s.now_at(i));
        s.now[0].v[i] += up * w * if up > 0.0 { rise(0.1, -0.7, b) } else { 1.0 } - bright(d);
        for c in 1..3 { s.now[c].v[i] += d[c]; }
    }
}
