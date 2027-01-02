//! Eyes and teeth on a sheet.
use super::places::*;
use super::sheet::{bright, rise, three, Plane, Sheet};
use commonty_photos_core::portrait::One;

// the seen part of one eye: its white, its iris, its pupil
struct Eye { white: Plane, iris: Plane, pupil: Plane, mid: (f32, f32), r: f32 }
fn eye(p: &Places, side: usize) -> Eye {
    let open = p.filled(&EYES[side]);
    let inner = open.blur(0.012 * p.e).with(&open, |s, o| rise(0.45, 0.95, s) * o);
    let (mid, r) = p.iris(side);
    let round = |r0: f32, r1: f32| Plane { w: p.w, h: p.h, v: (0..p.w * p.h).map(|i| { if open.v[i] == 0.0 { return 0.0; } rise(r1, r0, ((i % p.w) as f32 - mid.0).hypot((i / p.w) as f32 - mid.1)) }).collect() };
    Eye { white: inner.with(&round(r * 1.02, r * 1.16), |a, b| a * (1.0 - b)), iris: open.with(&round(r * 0.94, r * 1.04), |a, b| a * b), pupil: open.with(&round(r * 0.34, r * 0.46), |a, b| a * b), mid, r }
}

pub fn draw(s: &mut Sheet, p: &Places, one: &One) {
    for side in 0..2 {
        let k = |n| one.much("eyes", n).side(side == 1);
        let (whites, iris, light, red) = (k("whites"), k("iris"), k("light"), k("red"));
        if whites <= 0.0 && iris <= 0.0 && light <= 0.0 && red <= 0.0 { continue; }
        let eye = eye(p, side);
        // closed, or hardly seen
        if eye.r < 1.0 || eye.iris.v.iter().sum::<f32>() < 0.25 * eye.r * eye.r { continue; }
        if red > 0.0 { flash(s, &eye, red); }
        if whites > 0.0 { white(s, p.e, &eye.white, whites); }
        if iris > 0.0 {
            let shade = s.brightness();
            let on: Vec<f32> = (0..shade.v.len()).filter(|&i| eye.iris.v[i] > 0.6 && eye.pupil.v[i] < 0.2).map(|i| shade.v[i]).collect();
            let m = middle(on).0;
            for i in 0..shade.v.len() {
                let w = eye.iris.v[i] * iris;
                // its pattern stronger and its lower half lighter; the pupil
                // and the light in it stay
                if w > 0.0 { let d = shade.v[i] - m; let y = ((i / p.w) as f32 - eye.mid.1) / eye.r; s.now[0].v[i] += w * (1.0 - eye.pupil.v[i]) * rise(1.6, 0.9, d) * (d.clamp(-0.6, 0.8) * 0.38 + 0.16 + 0.24 * rise(-0.2, 0.8, y)); }
            }
        }
        if light > 0.0 { catch(s, p, &eye, light); }
    }
}

// red from a flash: the pupil as dark as it is without it
fn flash(s: &mut Sheet, eye: &Eye, k: f32) {
    for i in 0..eye.iris.v.len() {
        if eye.iris.v[i] <= 0.0 { continue; }
        let l = super::sheet::together(s.now_at(i));
        let rest = (l[1] + l[2]) / 2.0;
        let w = rise(0.7, 1.4, l[0] - rest) * eye.iris.v[i] * k;
        if w <= 0.0 { continue; }
        let to = [(rest - 1.2).min(-4.6), 0.0, 0.0];
        for c in 0..3 { s.now[c].v[i] += (to[c] - s.now[c].v[i]) * w; }
    }
}

// veins and yellow out of the white, and a little lighter; never a flat white
fn white(s: &mut Sheet, e: f32, on: &Plane, k: f32) {
    let sure: Vec<usize> = (0..on.v.len()).filter(|&i| on.v[i] > 0.7).collect();
    if sure.len() < 12 { return; }
    // the cleanest third of it is what the whole is drawn to
    let clean = [1, 2].map(|c| share(sure.iter().map(|&i| s.now[c].v[i]).collect(), 0.3));
    let soft = three(|c| s.now[c].blur_in(on, 0.03 * e));
    for i in 0..on.v.len() {
        let w = on.v[i] * k;
        if w == 0.0 { continue; }
        for c in 1..3 { let v = s.now[c].v[i]; s.now[c].v[i] += ((clean[c - 1] * 0.7).min(v) - v) * w * 0.8; }
        // a vein is darker too
        let d = (soft[0].v[i] - s.now[0].v[i]).max(0.0);
        s.now[0].v[i] += w * (d * 0.7 + 0.16 * rise(-0.1, -0.8, bright(s.now_at(i))));
    }
}

// the light in an eye: what is there stronger, or a small one where there is none
fn catch(s: &mut Sheet, p: &Places, eye: &Eye, k: f32) {
    let shade = s.brightness();
    let on: Vec<f32> = (0..shade.v.len()).filter(|&i| eye.iris.v[i] > 0.3).map(|i| shade.v[i]).collect();
    let (m, top) = (middle(on.clone()).0, share(on, 0.985));
    if top - m > 1.3 {
        for i in 0..shade.v.len() { let w = eye.iris.v[i] * k * rise(0.5, 0.9, (shade.v[i] - m) / (top - m)); if w > 0.0 { s.now[0].v[i] += w * 0.9 * (-shade.v[i]).clamp(0.0, 1.0); } }
        return;
    }
    // from the side the face is lit from, over its middle
    let soft = s.now[0].blur(0.12 * p.e);
    let (a, b) = (p.at[50], p.at[280]);
    let right = if soft.at(b.0, b.1) > soft.at(a.0, a.1) { 1.0 } else { -1.0 };
    let (x, y) = (eye.mid.0 + eye.r * (p.down.1 * 0.3 * right - p.down.0 * 0.36), eye.mid.1 - eye.r * (p.down.0 * 0.3 * right + p.down.1 * 0.36));
    let spot = Plane::near(p.w, p.h, &[(x, y)], eye.r * 0.2);
    for i in 0..spot.v.len() {
        let w = rise(0.25, 0.75, spot.v[i]) * eye.iris.v[i] * k * 0.85;
        if w > 0.0 { let to = [-0.12, 0.0, 0.0]; for c in 0..3 { s.now[c].v[i] += (to[c] - s.now[c].v[i]) * w; } }
    }
}

/// Teeth whiter, and their stains out. Gums, tongue and lips are redder than
/// any tooth, and stay.
pub fn teeth(s: &mut Sheet, p: &Places, white: f32, stains: f32) {
    let open = p.filled(&MOUTH);
    if open.v.iter().sum::<f32>() < 0.004 * p.e * p.e { return; }
    let soft = three(|c| s.now[c].blur_in(&open, 0.01 * p.e));
    let light: Vec<f32> = (0..open.v.len()).filter(|&i| open.v[i] > 0.9).map(|i| bright([soft[0].v[i], soft[1].v[i], soft[2].v[i]])).collect();
    if light.is_empty() { return; }
    // the whites of the eyes say what white is in this light
    let mut eyes: Vec<usize> = Vec::new();
    for side in 0..2 { let e = eye(p, side); eyes.extend((0..e.white.v.len()).filter(|&i| e.white.v[i] > 0.8)); }
    let of = |c: usize| if eyes.len() < 20 { 0.0 } else { share(eyes.iter().map(|&i| s.was[c].v[i]).collect(), 0.3) };
    let (yellow, red) = (of(1).clamp(-0.1, 0.25), of(2).clamp(-0.1, 0.25));
    let bound = if eyes.len() < 20 { -0.35 } else { share(eyes.iter().map(|&i| bright([s.was[0].v[i], s.was[1].v[i], s.was[2].v[i]])).collect(), 0.9) + 0.1 };
    let top = share(light, 0.9);
    let on = Plane { w: p.w, h: p.h, v: (0..open.v.len()).map(|i| {
        if open.v[i] == 0.0 { return 0.0; }
        open.v[i] * rise(0.50, 0.24, soft[2].v[i] - red) * rise(1.9, 1.1, top - bright([soft[0].v[i], soft[1].v[i], soft[2].v[i]]))
    }).collect() };
    if on.v.iter().sum::<f32>() < 0.002 * p.e * p.e { return; }
    if stains > 0.0 {
        let round = three(|c| s.now[c].blur_in(&on, 0.07 * p.e));
        for i in 0..on.v.len() { let w = on.v[i] * stains * 0.85; if w > 0.0 {
            let d = round[0].v[i] - soft[0].v[i];
            // the gap between two teeth is no stain: it is far darker
            s.now[0].v[i] += d.max(0.0) * rise(0.55, 0.3, d) * w;
            for c in 1..3 { s.now[c].v[i] += (round[c].v[i] - soft[c].v[i]).min(0.0) * w; }
        } }
    }
    if white > 0.0 {
        for i in 0..on.v.len() { let w = on.v[i] * white; if w > 0.0 {
            // its colour towards this light's white, never all the way, and no
            // lighter than the white of the eyes
            let b = bright(s.now_at(i));
            for (c, to) in [(1, yellow + 0.05), (2, red)] { let d = to - s.now[c].v[i]; s.now[c].v[i] += d * w * 0.75; }
            let up = b + 0.30 * w * rise(bound + 0.15, bound - 0.6, b);
            s.now[0].v[i] += up - bright(s.now_at(i));
        } }
    }
}
