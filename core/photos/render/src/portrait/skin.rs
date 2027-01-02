//! The skin's tools on a sheet, each from 0 to 1. What they measure is this
//! face's own: nothing is drawn towards anybody else's skin.
use super::places::*;
use super::sheet::{apart, bright, rise, three, together, two, Plane, Sheet};
use commonty_photos_core::portrait::One;

/// The larger unevenness out, pores and edges kept.
pub fn smooth(s: &mut Sheet, e: f32, skin: &Plane, k: f32) {
    let soft = three(|c| s.now[c].blur(0.011 * e)); // pores are finer, and no part of it
    let beside = beside_moles(s, e, skin);
    let even = three(|c| soft[c].calm(&beside, 0.10 * e, [0.11, 0.22, 0.14][c]).with(&soft[c], |a, b| a - b));
    for i in 0..skin.v.len() { let w = beside.v[i] * k; for (now, d) in s.now.iter_mut().zip(&even) { now.v[i] += d.v[i] * w; } }
}

// The skin without its moles and what is right beside them. A mole is small,
// deep and dark: it is theirs, and stays as it is.
fn beside_moles(s: &Sheet, e: f32, skin: &Plane) -> Plane {
    let apart = three(|c| if c == 2 { Plane::new(0, 0) } else { s.now[c].blur(0.013 * e).with(&s.now[c].blur_in(skin, 0.045 * e), |a, b| b - a) });
    // (the rim of a brow is dark too, but has no skin all round it)
    let within = skin.blur(0.03 * e);
    let deep = Plane { w: skin.w, h: skin.h, v: (0..skin.v.len()).map(|i| rise(0.19, 0.32, apart[0].v[i] - 0.6 * apart[1].v[i]) * rise(0.75, 0.95, within.v[i])).collect() };
    skin.with(&deep.blur(0.018 * e), |skin, deep| skin * rise(0.16, 0.03, deep))
}

/// Blotches of red and brown drawn to the face's own middle; light and shade stay.
pub fn even(s: &mut Sheet, e: f32, skin: &Skin, k: f32) {
    let face = beside_moles(s, e, &skin.face);
    let (soft, wide) = two(|| three(|c| s.now[c].blur_in(&face, 0.03 * e)), || s.now[0].blur_in(&skin.face, 0.16 * e));
    for i in 0..wide.v.len() {
        let w = face.v[i] * k * 0.75;
        if w == 0.0 { continue; }
        // hair is darker than any blotch, and a light on the skin has less
        // colour by right: colour is not put into either
        let up = soft[0].v[i] - wide.v[i];
        let (w, more) = (w * rise(-0.7, -0.3, up), rise(0.30, 0.04, up));
        for c in 1..3 { let d = skin.tone[c].0 - soft[c].v[i]; s.now[c].v[i] += d * w * if d > 0.0 { more } else { 1.0 }; }
    }
}

/// Shine is light thrown back before it enters the skin: white, over the
/// skin's own colour (Shafer's two parts of a reflection, 1985). How much of
/// it each place has is worked out from both, and taken off.
pub fn shine(s: &mut Sheet, e: f32, skin: &Skin, k: f32) {
    let (w, h, on) = (s.grid.w, s.grid.h, &skin.wash);
    let light: Vec<[f32; 3]> = (0..w * h).map(|i| together(s.now_at(i)).map(f32::exp)).collect();
    let lum = |p: [f32; 3]| 0.263 * p[0] + 0.678 * p[1] + 0.059 * p[2];
    // the skin's own colour, of brightness 1, and how far from white it is
    let own = together(skin.tone.map(|t| t.0)).map(f32::exp);
    let own = own.map(|v| v / lum(own).max(1e-4));
    let way = own.map(|v| v - 1.0);
    let far = way.iter().map(|v| v * v).sum::<f32>();
    let sure = rise(0.02, 0.25, far.sqrt());
    let all = Plane { w, h, v: light.iter().map(|p| lum(*p)).collect() }.blur(0.01 * e);
    let soft = three(|c| Plane { w, h, v: light.iter().map(|p| p[c]).collect() }.blur(0.01 * e));
    // how much white is in it by its colour: none where it is the skin's own
    let pale = |i: usize| { let l = all.v[i].max(1e-4); let part = (0..3).map(|c| (soft[c].v[i] / l - 1.0) * way[c]).sum::<f32>() / far.max(1e-6); (1.0 - part).clamp(0.0, 1.0) * l };
    // and by its brightness: no more than it stands out of the skin round it.
    // Measured twice, the second time without what the first found
    let white = |count: &Plane| {
        let round = all.blur_in(count, 0.25 * e);
        Plane { w, h, v: (0..w * h).map(|i| {
            if on.v[i] == 0.0 { return 0.0; }
            let up = (all.v[i] - round.v[i] * 1.03).max(0.0);
            ((up - round.v[i] * 0.07).max(0.0) * (1.0 - sure) * 0.9 + up.min(pale(i) * 1.1) * sure) * on.v[i]
        }).collect() }
    };
    let first = white(on);
    let less = white(&Plane { w, h, v: (0..w * h).map(|i| on.v[i] * (1.0 - rise(0.02, 0.15, first.v[i] / all.v[i].max(1e-4))) + 1e-4).collect() });
    for i in 0..w * h {
        let much = less.v[i] * k * 0.92;
        if much < 1e-5 { continue; }
        // from the soft colour there, and the same step for the texture on it
        let p = [0, 1, 2].map(|c| soft[c].v[i].max(1e-4));
        let to = (lum(p) - much).max(0.05 * lum(p));
        // where the photo itself is white no colour is left: the skin's own
        let lost = rise(0.85, 0.98, p[0].max(p[1]).max(p[2]));
        // a tint that is neither the skin's nor the light's was there under the
        // whole light: it gets less with it, or it would stand out alone
        let taken = lum(p) - to;
        let px = [0, 1, 2].map(|c| (own[c] * to + (p[c] - taken - own[c] * to) * to / lum(p) * (1.0 - lost)).max(0.02 * p[c]));
        let (was, to) = (apart(p), apart(px));
        for c in 0..3 { s.now[c].v[i] += to[c] - was[c]; }
    }
}

/// Soft light where it falls on a face: cheekbones, nose, brow, lip.
pub fn glow(s: &mut Sheet, p: &Places, skin: &Plane, k: f32) {
    let mut on = Plane::new(p.w, p.h);
    for (ids, r, much) in [(&[116, 117, 50][..], 0.20, 1.0), (&[345, 346, 280][..], 0.20, 1.0), (&[6, 197, 195, 5][..], 0.07, 0.8), (&[151, 9][..], 0.24, 0.55), (&[0][..], 0.07, 0.6), (&[199][..], 0.14, 0.4)] { on = on.with(&p.near(ids, r), |a, b| a.max(b * much)); }
    for i in 0..on.v.len() { let t = on.v[i] * skin.v[i] * k; s.now[0].v[i] += t * 0.26; s.now[1].v[i] -= t * 0.05; }
}

// lines: what is darker than the skin round it at the width a line has, lifted,
// and the small ridge beside it let down
fn lines(s: &mut Sheet, e: f32, skin: &Plane, on: &Plane, wide: f32, k: f32) {
    if k <= 0.0 { return; }
    let soft = three(|c| s.now[c].blur(0.008 * e));
    let round = three(|c| {
        // twice, the second time without the line itself
        let first = soft[c].blur_in(skin, wide * e);
        if c > 0 { return first; }
        let clear = Plane { w: first.w, h: first.h, v: (0..first.v.len()).map(|i| skin.v[i] * rise(-0.10, -0.01, soft[0].v[i] - first.v[i]) + 1e-3).collect() };
        soft[0].blur_in(&clear, wide * e)
    });
    for i in 0..on.v.len() {
        let w = on.v[i] * skin.v[i] * k;
        if w == 0.0 { continue; }
        // no deeper than a pore it is one, and stays
        let d = round[0].v[i] - s.now[0].v[i];
        s.now[0].v[i] += if d > 0.0 { d * rise(0.03, 0.10, d) } else { (round[0].v[i] - soft[0].v[i]).min(0.0) * 0.35 } * w;
        for c in 1..3 { let d = round[c].v[i] - soft[c].v[i]; s.now[c].v[i] += d.min(0.0) * w * 0.7; }
    }
}

/// Lines of age, by where they are.
pub fn wrinkles(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    let at = |n| one.at("skin", n);
    if at("forehead") > 0.0 { let on = p.filled(&FOREHEAD).blur(0.05 * p.e); lines(s, p.e, &skin.face, &on, 0.055, at("forehead")); }
    if at("frown") > 0.0 { let on = p.near(&[9, 8, 168], 0.17); lines(s, p.e, &skin.face, &on, 0.06, at("frown")); }
    for side in 0..2 {
        let k = one.much("skin", "crow").side(side == 1);
        if k > 0.0 {
            let (out, inner) = (p.at[EYES[side][0]], p.at[EYES[side][8]]);
            let (dx, dy) = ((out.0 - inner.0) * 0.5, (out.1 - inner.1) * 0.5);
            let on = Plane::near(p.w, p.h, &[(out.0 + dx * 0.55, out.1 + dy * 0.55), (out.0 + dx, out.1 + dy)], 0.26 * p.e);
            lines(s, p.e, &skin.face, &on, 0.05, k);
        }
        let k = one.much("skin", "folds").side(side == 1);
        if k > 0.0 { let on = p.near(&FOLDS[side], 0.16); lines(s, p.e, &skin.face, &on, 0.10, k); }
    }
    if at("lips") > 0.0 {
        let mut ring = p.line(&LIPS);
        ring.push(ring[0]);
        let on = Plane::near(p.w, p.h, &ring, 0.17 * p.e);
        lines(s, p.e, &skin.face, &on, 0.05, at("lips"));
    }
    if at("neck") > 0.0 {
        // the skin under the chin's line, as far as the sheet goes
        let jaw: Vec<(f32, f32)> = [361, 397, 378, 152, 149, 172, 132].iter().map(|&i| p.from(i, 0.0, 0.10)).collect();
        let below = |i: usize| p.from(i, 0.0, 3.0);
        let line: Vec<(f32, f32)> = jaw.into_iter().chain([below(132), below(361)]).collect();
        let on = Plane::filled(p.w, p.h, &line).blur(0.05 * p.e);
        lines(s, p.e, &skin.all, &on, 0.07, at("neck"));
    }
}

/// Hollow places made fuller: the shade that lies in them lifted, and a
/// little light on them.
pub fn plump(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    const AT: [(&str, [&[usize]; 2], f32); 7] = [
        ("cheeks", [&[50, 205], &[280, 425]], 0.30), ("forehead", [&[109, 151, 338], &[]], 0.34), ("trough", [&[121, 120, 119], &[350, 349, 348]], 0.14),
        ("socket", [&[56, 28, 27, 29], &[286, 258, 257, 259]], 0.12), ("chin", [&[200, 199], &[]], 0.20), ("nose", [&[129, 98], &[358, 327]], 0.13), ("mouth", [&[57, 212], &[287, 432]], 0.14),
    ];
    for (name, ids, r) in AT { for (side, ids) in ids.iter().enumerate() {
        let k = one.much("plump", name).side(side == 1);
        if k <= 0.0 || ids.is_empty() { continue; }
        let on = p.near(ids, r);
        let (soft, round) = two(|| s.now[0].blur_in(&skin.face, 0.05 * p.e), || s.now[0].blur_in(&skin.face, 0.20 * p.e));
        for i in 0..on.v.len() { let w = on.v[i] * skin.face.v[i] * k; s.now[0].v[i] += ((round.v[i] - soft.v[i]).max(0.0) * 0.75 + 0.07) * w; }
    } }
}

/// A lid that stands out over the eye: laid back to the shade round it.
pub fn puff(s: &mut Sheet, p: &Places, skin: &Skin, one: &One) {
    for (side, ids) in [&[56usize, 28, 27, 29][..], &[286, 258, 257, 259]].into_iter().enumerate() {
        let k = one.much("eyes", "puff").side(side == 1);
        if k <= 0.0 { continue; }
        let on = p.near(ids, 0.13);
        let (soft, round) = two(|| s.now[0].blur_in(&skin.face, 0.03 * p.e), || s.now[0].blur_in(&skin.face, 0.20 * p.e));
        for i in 0..on.v.len() { let w = on.v[i] * skin.face.v[i] * k; s.now[0].v[i] -= ((soft.v[i] - round.v[i]).max(0.0) * 0.75 + 0.09) * w; }
    }
}

/// The dark under the eyes, drawn to the cheek's own shade and colour.
pub fn under(s: &mut Sheet, p: &Places, skin: &Plane, one: &One) {
    for side in 0..2 {
        let k = one.much("eyes", "under").side(side == 1);
        if k <= 0.0 { continue; }
        let on = p.grown(&UNDER[side], 0.05).blur(0.04 * p.e);
        let eye = p.grown(&EYES[side], 0.03);
        let (low, cheek) = two(|| three(|c| s.now[c].blur_in(skin, 0.035 * p.e)), || three(|c| s.now[c].blur_in(skin, 0.10 * p.e)));
        for i in 0..on.v.len() {
            let w = on.v[i] * (1.0 - eye.v[i]) * k;
            if w < 1e-3 { continue; }
            // the cheek under it: the same way down for each place
            let (x, y) = ((i % p.w) as f32 + p.down.0 * 0.36 * p.e, (i / p.w) as f32 + p.down.1 * 0.36 * p.e);
            for c in 0..3 {
                let d = cheek[c].at(x, y) - low[c].v[i];
                s.now[c].v[i] += if c == 0 { d.clamp(0.0, 0.6) } else { d.clamp(-0.9, 0.0) } * w;
            }
        }
    }
}

/// Lighter or darker, warmer or cooler, and the body like the face: on all
/// the skin of theirs that is seen, the same step for each pixel of it.
pub fn tone(s: &mut Sheet, skin: &Skin, one: &One) {
    let (face, all) = (&skin.face, &skin.all);
    let (light, warm, same) = (one.at("skin", "light"), one.at("skin", "warmth"), one.at("skin", "match"));
    // how far the face's middle is from the body's
    let of = |on: &dyn Fn(usize) -> bool, c: usize| middle((0..all.v.len()).filter(|&i| on(i)).map(|i| s.now[c].v[i]).collect()).0;
    let (is_face, is_body) = (|i: usize| face.v[i] > 0.8, |i: usize| all.v[i] > 0.8 && face.v[i] < 0.05);
    let body = (0..all.v.len()).filter(|&i| is_body(i)).count();
    let step = [0, 1, 2].map(|c| if same > 0.0 && body > 30 { (of(&is_face, c) - of(&is_body, c)).clamp(-0.6, 0.6) * same * if c == 0 { 0.6 } else { 0.9 } } else { 0.0 });
    // (the face itself stays, to where it ends)
    let body_only = if step == [0.0; 3] { Plane::new(all.w, all.h) } else { all.with(face, |a, f| a * rise(0.1, 0.0, f)).blur(1.5) };
    // warmer without lighter or darker
    let brown = 0.30 * warm;
    let hold = -bright([0.0, brown, 0.0]);
    for i in 0..all.v.len() {
        let w = skin.wash.v[i];
        if w == 0.0 { continue; }
        // what is nearly white already is not pushed past it
        let room = if light > 0.0 { rise(0.05, -0.9, bright(s.now_at(i))) } else { 1.0 };
        let b = w * body_only.v[i];
        s.now[0].v[i] += w * (0.42 * light * room + hold) + b * step[0];
        s.now[1].v[i] += w * (brown - 0.10 * light) + b * step[1];
        s.now[2].v[i] += b * step[2];
    }
}
