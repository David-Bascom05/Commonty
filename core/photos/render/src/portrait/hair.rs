//! Hair on a sheet of its own, each tool from 0 to 1. Where hair is comes
//! from the model, and its edge from its own colour; what its colour is meant
//! to be is measured on the lengths of the same head.
use super::makeup::{chosen, ink, lay, Pigment};
use super::places::*;
use super::sheet::{bright, rise, three, Grid, Plane, Sheet};
use commonty_photos_core::found::{Face, Part};
use commonty_photos_core::portrait::One;

/// The hair of a head.
pub struct Hair {
    /// 0 to 1, soft at its edge
    on: Plane,
    /// where the model is sure of it
    sure: Plane,
    /// the middle of its shading, melanin and blood
    tone: [f32; 3],
    /// how far down each place is, in eyes' distances from the brows
    down: Plane,
}

impl Hair {
    pub fn of(s: &Sheet, p: &Places, face: &Face, size: (u32, u32)) -> Option<Hair> {
        let model = part(&face.round, &[Part::Hair], s.grid, size);
        let sure: Vec<usize> = (0..model.v.len()).filter(|&i| model.v[i] > 0.9).collect();
        // a shaved head, or a covered one
        if (sure.len() as f32) < 0.15 * p.e * p.e { return None; }
        let of = |c: usize| middle(sure.iter().map(|&i| s.was[c].v[i]).collect());
        let (tone, vary) = ([of(0).0, of(1).0, of(2).0], [of(0).1, of(1).1, of(2).1]);
        let soft = three(|c| s.was[c].blur(0.012 * p.e));
        // near its edge a place is hair as far as it has the hair's colour
        let on = Plane { w: p.w, h: p.h, v: (0..model.v.len()).map(|i| {
            let m = model.v[i];
            if m <= 0.02 || m >= 0.98 { return m.round(); }
            let far = (0..3).map(|c| (soft[c].v[i] - tone[c]).abs() / ([0.9, 0.5, 0.5][c] + 3.0 * vary[c])).fold(0.0, f32::max);
            rise(0.25, 0.75, m + 0.5 * (rise(1.4, 0.7, far) - 0.5))
        }).collect() }.blur(0.6);
        let brow = between(p.at[105], p.at[334]);
        let down = Plane { w: p.w, h: p.h, v: (0..p.w * p.h).map(|i| (((i % p.w) as f32 - brow.0) * p.down.0 + ((i / p.w) as f32 - brow.1) * p.down.1) / p.e).collect() };
        Some(Hair { on, sure: model, tone, down })
    }
}
fn between(a: (f32, f32), b: (f32, f32)) -> (f32, f32) { ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0) }

/// `skin`: this person's, as shading, melanin and blood.
pub fn draw(s: &mut Sheet, p: &Places, hair: &Hair, skin: Option<[f32; 3]>, one: &One, size: (u32, u32)) {
    let k = |n: &str| one.at("hair", n);
    if k("strays") > 0.0 { strays(s, p, hair, k("strays")); }
    if let Some(t) = skin.filter(|_| k("fill") > 0.0) { fill(s, p, hair, t, k("fill")); }
    if k("roots") > 0.0 { roots(s, p, hair, k("roots")); }
    if k("grease") > 0.0 { grease(s, p, hair, k("grease")); }
    if k("colour") > 0.0 { colour(s, p, hair, one); }
    dye(s, p, hair, one, size);
    if k("silky") > 0.0 { silky(s, p, hair, k("silky")); }
    if k("gloss") > 0.0 { gloss(s, p, hair, k("gloss")); }
}

// Single hairs beside the head; on the face are brows, lashes and lines. A line that goes on away from the hair is the
// picture's own, a tile's or a wire, and stays.
fn strays(s: &mut Sheet, p: &Places, hair: &Hair, k: f32) {
    let e = p.e;
    let near = hair.on.blur(0.22 * e);
    let face = p.grown(&OVAL, 0.02);
    let b = s.brightness();
    let wide = b.blur(0.05 * e);
    let to = bright(hair.tone);
    // thin, and towards the hair's own brightness from what is behind it
    let thin = Plane { w: p.w, h: p.h, v: (0..b.v.len()).map(|i| {
        let d = b.v[i] - wide.v[i];
        if hair.on.v[i] > 0.5 || d * (to - wide.v[i]) <= 0.0 { 0.0 } else { rise(0.015, 0.05, d.abs()) * (1.0 - hair.on.v[i]) * (1.0 - face.v[i]) }
    }).collect() };
    let mut seen = vec![false; thin.v.len()];
    let mut out = Plane::new(p.w, p.h);
    for start in 0..thin.v.len() {
        if seen[start] || thin.v[start] < 0.3 { continue; }
        let (mut all, mut next, mut away) = (Vec::new(), vec![start], false);
        seen[start] = true;
        while let Some(i) = next.pop() {
            all.push(i);
            away |= near.v[i] < 0.004;
            let (x, y) = (i % p.w, i / p.w);
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] { if nx < p.w && ny < p.h { let j = ny * p.w + nx; if !seen[j] && thin.v[j] > 0.15 { seen[j] = true; next.push(j); } } }
        }
        if away || all.len() < 4 { continue; }
        for i in all { out.v[i] = 1.0; }
    }
    let on = out.blur(1.1).each(|v| (v * 3.5).min(1.0)).with(&hair.on, |a, b| a * (1.0 - b));
    // what is behind them, from beside them
    let clear = on.with(&hair.on, |a, h| (1.0 - a).powi(4) * (1.0 - h).powi(4) + 1e-5);
    let to = three(|c| s.now[c].blur_in(&clear, 0.03 * e));
    for i in 0..on.v.len() { let w = on.v[i] * k; if w > 1e-4 { for (now, to) in s.now.iter_mut().zip(&to) { now.v[i] += (to.v[i] - now.v[i]) * w; } } }
}

// Skin seen through the hair: a wide parting, a thin place. It has hair on
// two sides that face each other, and the colour of this person's skin: what
// is beside the head has not.
fn fill(s: &mut Sheet, p: &Places, hair: &Hair, tone: [f32; 3], k: f32) {
    let e = p.e;
    let (near, face) = (hair.on.blur(0.25 * e), p.grown(&OVAL, 0.02));
    let (soft, own) = (three(|c| s.now[c].blur(0.015 * e)), three(|c| s.now[c].blur_in(&hair.on, 0.25 * e)));
    let steps = 14;
    let between = |i: usize| {
        let (x, y) = ((i % p.w) as f32, (i / p.w) as f32);
        let side = |dx: f32, dy: f32| (1..=steps).any(|n| { let r = 0.34 * e * n as f32 / steps as f32; let (a, b) = (x + dx * r, y + dy * r); a >= 0.0 && b >= 0.0 && a < p.w as f32 && b < p.h as f32 && hair.sure.v[b as usize * p.w + a as usize] > 0.4 });
        [(1.0, 0.0), (0.0, 1.0), (0.7, 0.7), (0.7, -0.7)].iter().any(|(a, b)| side(*a, *b) && side(-a, -b))
    };
    let on = Plane { w: p.w, h: p.h, v: (0..near.v.len()).map(|i| {
        let w = (1.0 - face.v[i]) * rise(0.0, -0.4, hair.down.v[i]);
        if w <= 0.0 || near.v[i] < 0.2 { return 0.0; }
        // nearer to the skin than to the hair
        let to = |t: [f32; 3]| (0..3).map(|c| (soft[c].v[i] - t[c]).powi(2) * [0.5, 1.0, 1.0][c]).sum::<f32>().sqrt();
        let w = w * rise(0.35, 0.6, to(hair.tone) / (to(hair.tone) + to(tone)).max(1e-4)) * rise(0.9, 0.5, (soft[1].v[i] - tone[1]).abs().max((soft[2].v[i] - tone[2]).abs()));
        if w > 0.0 && between(i) { w } else { 0.0 }
    }).collect() }.blur(0.8);
    // the strands that are there stay over it
    for i in 0..on.v.len() { let w = on.v[i] * k * 0.95; if w > 1e-4 { for c in 0..3 { s.now[c].v[i] += (own[c].v[i] - soft[c].v[i]) * w; } } }
}

// Grown-out roots, to the colour of the lengths.
fn roots(s: &mut Sheet, p: &Places, hair: &Hair, k: f32) {
    // the lengths: what hangs below the brows, or the outer half of short hair
    let low: Vec<usize> = (0..hair.on.v.len()).filter(|&i| hair.on.v[i] > 0.9 && hair.down.v[i] > 0.1).collect();
    if (low.len() as f32) < 0.05 * p.e * p.e { return; }
    let to = [0, 1, 2].map(|c| middle(low.iter().map(|&i| s.now[c].v[i]).collect()).0);
    let soft = three(|c| s.now[c].blur_in(&hair.on, 0.10 * p.e));
    for i in 0..hair.on.v.len() {
        let w = hair.on.v[i] * rise(0.1, -0.5, hair.down.v[i]) * k * 0.9;
        if w < 1e-4 { continue; }
        for c in 0..3 { s.now[c].v[i] += (to[c] - soft[c].v[i]) * w; }
    }
}

// greasy hair hangs in strands that shine: their light less, and the dark
// between them
fn grease(s: &mut Sheet, p: &Places, hair: &Hair, k: f32) {
    let (fine, wide) = (s.now[0].blur_in(&hair.on, 0.015 * p.e), s.now[0].blur_in(&hair.on, 0.14 * p.e));
    for i in 0..fine.v.len() {
        let w = hair.on.v[i] * k;
        if w > 1e-4 { let d = fine.v[i] - wide.v[i]; s.now[0].v[i] += w * (0.06 - if d > 0.0 { d * 0.65 } else { d * 0.45 }); }
    }
}

// one length beside another, smooth: what varies from hair to hair less
fn silky(s: &mut Sheet, p: &Places, hair: &Hair, k: f32) {
    let soft = three(|c| s.now[c].blur_in(&hair.on, 0.018 * p.e));
    let wide = s.now[0].blur_in(&hair.on, 0.16 * p.e);
    for i in 0..wide.v.len() {
        let w = hair.on.v[i] * k;
        if w < 1e-4 { continue; }
        for c in 0..3 { s.now[c].v[i] += (soft[c].v[i] - s.now[c].v[i]) * w * 0.6; }
        s.now[0].v[i] += (soft[0].v[i] - wide.v[i]) * w * 0.18;
    }
}
// the light that lies on it stronger, never new light
fn gloss(s: &mut Sheet, p: &Places, hair: &Hair, k: f32) {
    let (fine, wide) = (s.now[0].blur_in(&hair.on, 0.012 * p.e), s.now[0].blur_in(&hair.on, 0.30 * p.e));
    for i in 0..fine.v.len() {
        let w = hair.on.v[i] * k;
        if w < 1e-4 { continue; }
        let d = fine.v[i] - wide.v[i];
        let top = rise(0.1, -0.9, bright(s.now_at(i)));
        s.now[0].v[i] += w * if d > 0.0 { d * 0.95 * top } else { d * 0.25 };
    }
}

fn colour(s: &mut Sheet, p: &Places, hair: &Hair, one: &One) {
    let h = one.how("hair", "colour");
    let k = h.much.left;
    let long = { let all: Vec<f32> = (0..hair.on.v.len()).filter(|&i| hair.on.v[i] > 0.9).map(|i| hair.down.v[i]).collect(); (share(all.clone(), 0.03), share(all, 0.97)) };
    let on = match h.style {
        0 => hair.on.clone(),
        // from the middle of its length down, deeper to the tips
        1 => hair.on.with(&hair.down, |a, d| a * rise(long.0 + (long.1 - long.0) * 0.35, long.0 + (long.1 - long.0) * 0.85, d)),
        // in strands beside one another, each as wide as it is by chance
        _ => {
            let e = p.e;
            let at = |x: f32| { let (i, t) = (x.floor(), x - x.floor()); let n = |i: f32| super::makeup::chance(i as i32 as u32, 11); n(i) + (n(i + 1.0) - n(i)) * t };
            Plane { w: p.w, h: p.h, v: (0..p.w * p.h).map(|i| {
                let (x, y) = ((i % p.w) as f32 - p.at[168].0, (i / p.w) as f32 - p.at[168].1);
                let (side, d) = ((x * p.down.1 - y * p.down.0) / e, hair.down.v[i]);
                // they spread from the parting, and wave a little
                let way = side / (1.0 + 0.16 * (d + 2.5).max(0.0)) + 0.03 * (d * 2.1).sin();
                hair.on.v[i] * rise(0.55, 0.74, 0.65 * at(way * 21.0 + 50.0) + 0.35 * at(way * 55.0 + 90.0)) * rise(long.0, long.0 + 0.5, d)
            }).collect() }
        }
    };
    tint(s, p, hair, on, k, chosen("hair", "colour", &h));
}

/// Where a brush went over the hair, each line in its colour: what is not hair stays.
fn dye(s: &mut Sheet, p: &Places, hair: &Hair, one: &One, size: (u32, u32)) {
    let g = s.grid;
    // (lines alike are one, or where they meet it is coloured twice)
    let mut left: Vec<_> = one.dye.iter().collect();
    while let Some(first) = left.first().copied() {
        let (now, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|d| (d.colour, d.much) == (first.colour, first.much));
        left = rest;
        let lines: Vec<(Vec<(f32, f32)>, f32)> = now.iter().map(|d| (d.line.at.iter().map(|q| g.cell(q[0] * size.0 as f32, q[1] * size.1 as f32)).collect(), d.line.r * size.0 as f32 / g.step)).collect();
        let on = Plane { w: p.w, h: p.h, v: (0..p.w * p.h).map(|i| if hair.on.v[i] <= 0.0 { 0.0 } else { hair.on.v[i] * lines.iter().map(|(at, r)| rise(*r, r * 0.55, super::sheet::far(at, (i % p.w) as f32, (i / p.w) as f32))).fold(0.0, f32::max) }).collect() };
        tint(s, p, hair, on, first.much, super::makeup::ink(first.colour));
    }
}

fn tint(s: &mut Sheet, p: &Places, hair: &Hair, on: Plane, k: f32, to: [f32; 3]) {
    // at its edge a place is part skin or wall: lighter than the hair already,
    // it would be lightened twice
    let (b, deep) = (s.brightness(), hair.on.blur(0.03 * p.e));
    let on = Plane { w: p.w, h: p.h, v: (0..on.v.len()).map(|i| { let edge = rise(0.98, 0.80, deep.v[i]); on.v[i] * (1.0 - edge * rise(0.25, 0.9, b.v[i] - bright(hair.tone))) }).collect() };
    let soft = three(|c| s.now[c].blur_in(&hair.on, 0.03 * p.e));
    lay(s, &soft, &on, k * 0.95, &Pigment { to, mid: bright(hair.tone), body: 0.8 });
}

/// A beard fuller and darker where it grows, in its own colour or another.
pub fn beard(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let h = one.how("hair", "beard");
    let (k, e) = (h.much.left, p.e);
    // the lower face, without the lips; a lip's hair too
    let line: Vec<(f32, f32)> = [234, 93, 132, 58, 172, 136, 150, 149, 176, 148, 152, 377, 400, 378, 379, 365, 397, 288, 361, 323, 454, 425, 327, 2, 98, 205].iter().map(|&i| p.at[i]).collect();
    // inwards: what is beside the jaw is not the face
    let area = Plane::filled(p.w, p.h, &line).blur(0.03 * e).each(|v| rise(0.5, 0.95, v)).with(&p.grown(&LIPS, 0.02), |a, b| a * (1.0 - b)).with(&skin.over, |a, b| a * b.max(0.5));
    let b = s.brightness();
    let sharp = Plane::filled(p.w, p.h, &line).with(&p.grown(&LIPS, 0.04), |a, b| a * (1.0 - b)).each(|v| v + 1e-4);
    let (soft, tone) = (b.blur_in(&sharp, 0.03 * e), bright(skin.tone.map(|t| t.0)));
    let rough = b.with(&b.blur_in(&sharp, 0.02 * e), |a, b| (a - b).powi(2)).blur_in(&sharp, 0.06 * e).root();
    let usual = middle((0..rough.v.len()).filter(|&i| skin.face.v[i] > 0.9).map(|i| rough.v[i]).collect()).0;
    // where it grows it is darker than the cheeks and much rougher
    let grows = Plane { w: p.w, h: p.h, v: (0..area.v.len()).map(|i| area.v[i] * rise(0.10, 0.45, tone - soft.v[i]) * rise(0.05 + 1.5 * usual, 0.09 + 2.5 * usual, rough.v[i])).collect() }.blur(0.03 * e).with(&area, |a, b| a.min(b));
    let inside: Vec<usize> = (0..grows.v.len()).filter(|&i| grows.v[i] > 0.5).collect();
    if (inside.len() as f32) < 0.10 * e * e { return; }
    let dark = share(inside.iter().map(|&i| b.v[i]).collect(), 0.2);
    let hairs: Vec<usize> = inside.iter().copied().filter(|&i| b.v[i] <= dark).collect();
    let own = [0, 1, 2].map(|c| middle(hairs.iter().map(|&i| s.now[c].v[i]).collect()).0);
    let to = h.colour.map_or(own, ink);
    for i in 0..grows.v.len() {
        let w = grows.v[i] * k;
        if w < 1e-4 { continue; }
        // its gaps closed by half, its hairs kept apart
        let gap = rise(0.0, 0.5, b.v[i] - dark);
        let d = [0, 1, 2].map(|c| to[c] - s.now[c].v[i]);
        for c in 0..3 { s.now[c].v[i] += d[c] * w * if h.colour.is_some() { 0.85 - 0.3 * gap } else { 0.38 * gap }; }
        s.now[0].v[i] += (b.v[i] - soft.v[i]).min(0.0) * 0.35 * w;
    }
}

/// Hairs on arms, legs and wherever else skin is seen, the face apart: thin
/// and dark on the skin. A mole is round, and stays.
pub fn on_limbs(s: &mut Sheet, p: &Places, skin: &Skin, k: f32) {
    let e = p.e;
    let on = skin.all.with(&p.grown(&OVAL, 0.02), |a, f| a * (1.0 - f));
    // the skin beside the hairs, found without them: twice, as where many are
    // the first look takes them for the skin's own shade
    let mut light = skin.all.each(|v| v + 1e-4);
    let fine = s.now[0].blur(0.006 * e);
    for _ in 0..3 {
        let round = s.now[0].blur_in(&light, 0.06 * e);
        light = Plane { w: on.w, h: on.h, v: (0..on.v.len()).map(|i| skin.all.v[i] * rise(-0.07, -0.02, fine.v[i] - round.v[i]) + 1e-4).collect() };
    }
    let to = three(|c| s.now[c].blur_in(&light, 0.045 * e));
    // a mole is dark to all sides, a hair only along itself
    let dark = |x: isize, y: isize| x >= 0 && y >= 0 && (x as usize) < on.w && (y as usize) < on.h && { let i = y as usize * on.w + x as usize; to[0].v[i] - s.now[0].v[i] > 0.08 };
    let far = (0.022 * e).max(1.5);
    let round = Plane { w: on.w, h: on.h, v: (0..on.v.len()).map(|i| {
        let (x, y) = ((i % on.w) as isize, (i / on.w) as isize);
        if on.v[i] < 1e-4 || !dark(x, y) { return 0.0; }
        let all = [(1.0, 0.0), (0.0, 1.0), (0.71, 0.71), (0.71, -0.71)].iter().filter(|(a, b)| { let (a, b) = ((a * far).round() as isize, (b * far).round() as isize); dark(x + a, y + b) && dark(x - a, y - b) }).count();
        f32::from(all >= 4)
    }).collect() }.blur(1.6 * far);
    for i in 0..on.v.len() {
        let w = on.v[i] * k;
        if w < 1e-4 { continue; }
        let mole = rise(0.01, 0.05, round.v[i]);
        let w = w * rise(0.01, 0.04, to[0].v[i] - s.now[0].v[i]) * (1.0 - mole) * 0.97;
        for (now, to) in s.now.iter_mut().zip(&to) { now.v[i] += (to.v[i] - now.v[i]) * w; }
    }
}

/// The part of the photo a head's hair is in.
pub fn grid(head: &Head, face: &Face, size: (u32, u32)) -> Option<Grid> {
    let a = &face.round;
    let (x, y, r) = (a.mid.x * size.0 as f32, a.mid.y * size.1 as f32, a.half * size.0 as f32 * if a.turn == 0.0 { 1.0 } else { std::f32::consts::SQRT_2 });
    fine(head, size, ((x - r, y - r), (x + r, y + r)))
}
/// A grid as fine as a hair: on the photo's own pixels, unless it is a large
/// one, where a hair is some pixels wide.
pub fn fine(head: &Head, size: (u32, u32), (lo, hi): ((f32, f32), (f32, f32))) -> Option<Grid> {
    Grid::over(size, (lo.0.floor(), lo.1.floor()), hi, (head.eyes / 256.0).max(1.0))
}
