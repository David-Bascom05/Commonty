//! The shadow a thing throws: ground beside its foot that is darker than the
//! ground further off, by about as much in every colour, and hangs together.
//! A rule and no model; where it is not sure it finds none, as a shadow left
//! is less bad than a piece of something else taken.
use crate::gone::fits;
use commonty_photos_select::{Mask, Picture, Why};

/// The longer side it is looked for on: grain is gone there, a shadow is not.
const LONG: u32 = 240;
/// How dark a shadow is beside the ground round it, in light: the least and
/// the most of it that is left.
const LEFT: (f32, f32) = (0.12, 0.8);
/// How much a colour may change beside the others, as a logarithm. A shadow
/// outside is a little bluer than the ground in the sun.
const TINT: f32 = 0.22;
/// It is at most this many times as large as its thing, and at least this part.
const SIZE: (f32, f32) = (0.02, 1.2);
/// How much of it must be no nearer to the top of its thing than to its foot.
const LOW: f32 = 0.75;
/// How much its darkness may vary, as a logarithm.
const EVEN: f32 = 0.42;
/// How much lighter half of its border must get going out, the same.
const LIGHTER: f32 = 0.1;

struct Cells { w: usize, h: usize, light: Vec<[f32; 3]>, thing: Vec<bool> }

// means over squares; one is the thing's if a fifth of it is
fn cells(p: &Picture, m: &Mask) -> Cells {
    let k = p.w.max(p.h).div_ceil(LONG).max(1) as usize;
    let (pw, ph) = (p.w as usize, p.h as usize);
    let (w, h) = (pw.div_ceil(k), ph.div_ceil(k));
    let (mut light, mut thing) = (Vec::with_capacity(w * h), Vec::with_capacity(w * h));
    for y in 0..h { for x in 0..w {
        let (mut c, mut on, mut n) = ([0f32; 3], 0f32, 0f32);
        for sy in y * k..((y + 1) * k).min(ph) { for sx in x * k..((x + 1) * k).min(pw) {
            let i = sy * pw + sx;
            on += f32::from(m.cover()[i]) / 255.0;
            for (c, v) in c.iter_mut().zip(p.rgb[i]) { *c += v.max(0.0); }
            n += 1.0;
        } }
        light.push(c.map(|v| v / n + 1e-4));
        thing.push(on / n > 0.2);
    } }
    Cells { w, h, light, thing }
}

fn grey(c: [f32; 3]) -> f32 { 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] }

/// The shadow of what is selected, without the thing itself; None where none
/// is seen.
pub fn shadow(p: &Picture, mask: &Mask) -> Result<Option<Mask>, Why> {
    fits(p, mask)?;
    let c = cells(p, mask);
    let (w, h) = (c.w as i32, c.h as i32);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let all: Vec<(i32, i32)> = (0..w * h).filter(|&i| c.thing[i as usize]).map(|i| (i % w, i / w)).collect();
    let (Some(x0), Some(x1), Some(y0), Some(y1)) = (all.iter().map(|q| q.0).min(), all.iter().map(|q| q.0).max(), all.iter().map(|q| q.1).min(), all.iter().map(|q| q.1).max()) else { return Ok(None) };
    let (tall, wide) = (y1 - y0 + 1, x1 - x0 + 1);
    let reach = tall.max(wide);
    // it begins at the lower part of the thing and is looked for no further than the thing is long
    let foot = y1 - tall / 3;
    let (from, to) = ((x0 - reach).max(0), (x1 + reach).min(w - 1));
    let (top, end) = ((y0 + tall / 3).max(0), (y1 + reach).min(h - 1));
    let near = (reach / 2).clamp(8, 40);
    let dark = |x: i32, y: i32| -> bool {
        // the ground round it, each colour where the lighter half of it lies
        let step = (near / 7).max(1);
        let mut round: Vec<(f32, [f32; 3])> = Vec::with_capacity(260);
        for sy in (-near..=near).step_by(step as usize) { for sx in (-near..=near).step_by(step as usize) {
            // the ground at one's height: what is further up or down is other ground, seen further off
            let (qx, qy) = (x + sx * 2, y + sy / 2);
            if qx < 0 || qy < 0 || qx >= w || qy >= h || c.thing[at(qx, qy)] { continue; }
            let v = c.light[at(qx, qy)];
            round.push((grey(v), v));
        } }
        if round.len() < 40 { return false; }
        round.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (a, b) = (round.len() * 55 / 100, round.len() * 80 / 100);
        let n = (b - a) as f32;
        let ground = round[a..b].iter().fold([0f32; 3], |s, (_, v)| std::array::from_fn(|k| s[k] + v[k] / n));
        let here = c.light[at(x, y)];
        let left = grey(here) / grey(ground);
        if !(LEFT.0..=LEFT.1).contains(&left) { return false; }
        let by: [f32; 3] = std::array::from_fn(|k| (here[k] / ground[k]).ln());
        by.iter().fold(f32::MIN, |a, &b| a.max(b)) - by.iter().fold(f32::MAX, |a, &b| a.min(b)) <= TINT * (1.0 + left.ln().abs())
    };
    // what hangs together with the foot
    let mut known: Vec<Option<bool>> = vec![None; c.light.len()];
    let mut seeds: Vec<(i32, i32)> = Vec::new();
    for &(x, y) in all.iter().filter(|q| q.1 >= foot) {
        // a seam is stepped over: cells half the thing's, a shoe left out of it
        for dy in -2..=2 { for dx in -2..=2 { seeds.push((x + dx, y + dy)); } }
    }
    // each patch by itself: one that is no shadow does not hide one that is
    let mut small = vec![0u8; c.light.len()];
    let mut any = false;
    for seed in seeds {
        let (mut open, mut found) = (vec![seed], Vec::new());
        while let Some((x, y)) = open.pop() {
            if x < from || x > to || y < top || y > end || c.thing[at(x, y)] || known[at(x, y)].is_some() { continue; }
            let is = dark(x, y);
            known[at(x, y)] = Some(is);
            if is {
                found.push((x, y));
                open.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
            }
        }
        let part = found.len() as f32 / all.len() as f32;
        if found.len() < 4 || !(SIZE.0..=SIZE.1).contains(&part) { continue; }
        let n = found.len() as f32;
        let low = found.iter().filter(|q| q.1 >= (y0 + y1) / 2).count() as f32 / n;
        // one that goes on to where it was no longer looked for is no shadow of this
        let cut = found.iter().filter(|q| (q.0 == from && from > 0) || (q.0 == to && to < w - 1) || (q.1 == end && end < h - 1)).count();
        let how: Vec<f32> = found.iter().map(|&(x, y)| grey(c.light[at(x, y)]).ln()).collect();
        let mean = how.iter().sum::<f32>() / n;
        let uneven = (how.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt();
        // how much lighter it gets across its border, all round but to the thing:
        // what is dark for another reason has darker things beside it too
        let mut over: Vec<f32> = found.iter().flat_map(|&(x, y)| [(x + 3, y), (x - 3, y), (x, y + 3), (x, y - 3)].map(|q| ((x, y), q)))
            .filter(|&(_, (x, y))| (0..w).contains(&x) && (0..h).contains(&y) && !c.thing[at(x, y)] && known[at(x, y)] != Some(true))
            .map(|((x, y), q)| (grey(c.light[at(q.0, q.1)]) / grey(c.light[at(x, y)])).ln()).collect();
        over.sort_by(f32::total_cmp);
        let over = |part: f32| over.get((over.len().saturating_sub(1) as f32 * part) as usize).copied().unwrap_or(0.0);
        if low < LOW || cut > 1 || uneven > EVEN || over(0.5) < LIGHTER || over(0.3) < 0.0 { continue; }
        for (x, y) in found { small[at(x, y)] = 255; }
        any = true;
    }
    if !any { return Ok(None); }
    let mut small = Mask::new(c.w as u32, c.h as u32, small)?;
    // its edge is softer than a cell, and the seam to the thing closed
    small.grow(1.5 / c.w as f32);
    // (the last square of a side may hang over the photo's)
    let k = p.w.max(p.h).div_ceil(LONG).max(1) as f32;
    let (sx, sy) = (1.0 / (c.w as f32 * k), 1.0 / (c.h as f32 * k));
    let cover = (0..p.rgb.len() as u32).map(|i| {
        let v = small.at(((i % p.w) as f32 + 0.5) * sx, ((i / p.w) as f32 + 0.5) * sy);
        ((v * 255.0) as u8).min(255 - mask.cover()[i as usize])
    }).collect();
    Mask::new(p.w, p.h, cover).map(Some)
}
