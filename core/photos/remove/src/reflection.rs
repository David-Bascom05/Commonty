//! A thing's reflection in water or on a wet floor: below its foot, the thing
//! again upside down. A rule and no model. Two things are asked: that what is
//! there is light and dark where the thing is, and that the thing's outline is
//! seen there too, against its ground. Where it is not sure it finds none.
use crate::gone::fits;
use commonty_photos_select::{Mask, Picture, Why};

/// The longer side it is looked for on.
const LONG: u32 = 240;
/// How alike the two are at least, one by the other (each from -1 to 1).
const ALIKE: f32 = 0.36;
/// And neither of them less than this.
const EACH: f32 = 0.3;
/// How long the reflection may be beside the thing: seen from above it is shorter.
const LENGTHS: [f32; 3] = [0.75, 1.0, 1.25];
/// So much of the thing at least is mirrored inside the photo.
const SEEN: f32 = 0.25;
const MOST_POINTS: usize = 1500;

struct Small { w: i32, h: i32, k: u32, light: Vec<[f32; 3]>, thing: Vec<bool> }

impl Small {
    fn of(p: &Picture, m: &Mask) -> Small {
        let k = p.w.max(p.h).div_ceil(LONG).max(1);
        let (w, h) = (p.w.div_ceil(k), p.h.div_ceil(k));
        let (mut light, mut thing) = (Vec::with_capacity((w * h) as usize), Vec::with_capacity((w * h) as usize));
        for y in 0..h { for x in 0..w {
            let (mut c, mut on, mut n) = ([0f32; 3], 0f32, 0f32);
            for sy in y * k..((y + 1) * k).min(p.h) { for sx in x * k..((x + 1) * k).min(p.w) {
                let i = (sy * p.w + sx) as usize;
                on += f32::from(m.cover()[i]);
                for (c, v) in c.iter_mut().zip(p.rgb[i]) { *c += v.max(0.0); }
                n += 1.0;
            } }
            light.push(c.map(|v| (v / n + 0.01).ln()));
            thing.push(on / n > 100.0);
        } }
        Small { w: w as i32, h: h as i32, k, light, thing }
    }
    fn at(&self, x: i32, y: i32) -> Option<usize> { ((0..self.w).contains(&x) && (0..self.h).contains(&y)).then(|| (y * self.w + x) as usize) }
}

// how alike two rows of colours are, each colour about its own mean
fn alike(pairs: &[([f32; 3], [f32; 3])]) -> f32 {
    let n = pairs.len() as f32;
    (0..3).map(|c| {
        let (ma, mb) = pairs.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0[c] / n, s.1 + p.1[c] / n));
        let (ab, aa, bb) = pairs.iter().fold((0f32, 0f32, 0f32), |s, p| { let (a, b) = (p.0[c] - ma, p.1[c] - mb); (s.0 + a * b, s.1 + a * a, s.2 + b * b) });
        if aa * bb > 1e-9 { ab / (aa * bb).sqrt() } else { 0.0 }
    }).sum::<f32>() / 3.0
}

/// Where the mirror lies: its height, how long the reflection is, how far it
/// is moved to the side.
#[derive(Clone, Copy)]
struct Lies { line: f32, long: f32, aside: i32 }

impl Lies {
    fn below(self, y: i32) -> i32 { (self.line + self.long * (self.line - y as f32)).round() as i32 }
    fn above(self, y: f32) -> f32 { self.line - (y - self.line) / self.long }
}

/// The reflection of what is selected, without the thing itself; None where
/// none is seen.
pub fn reflection(p: &Picture, mask: &Mask) -> Result<Option<Mask>, Why> {
    fits(p, mask)?;
    let s = Small::of(p, mask);
    let all: Vec<(i32, i32)> = (0..s.w * s.h).filter(|&i| s.thing[i as usize]).map(|i| (i % s.w, i / s.w)).collect();
    let (Some(top), Some(foot)) = (all.iter().map(|q| q.1).min(), all.iter().map(|q| q.1).max()) else { return Ok(None) };
    if all.len() < 60 { return Ok(None); }
    let tall = (foot - top + 1) as f32;
    let some: Vec<(i32, i32)> = all.iter().copied().step_by(all.len().div_ceil(MOST_POINTS)).collect();
    let (mut best, mut lies) = (EACH, None);
    for twice in 2 * foot - (0.3 * tall) as i32..2 * foot + (0.35 * tall) as i32 + 3 {
        for long in LENGTHS { for aside in [-2, 0, 2] {
            let l = Lies { line: twice as f32 / 2.0, long, aside };
            let pairs: Vec<_> = some.iter().filter_map(|&(x, y)| s.at(x + aside, l.below(y)).filter(|&q| !s.thing[q]).map(|q| (s.light[(y * s.w + x) as usize], s.light[q]))).collect();
            if (pairs.len() as f32) < (SEEN * some.len() as f32).max(40.0) { continue; }
            let how = alike(&pairs);
            if how > best { (best, lies) = (how, Some(l)); }
        } }
    }
    let Some(l) = lies else { return Ok(None) };
    let edge = outline(&s, l);
    if edge < EACH || best * edge < ALIKE { return Ok(None); }
    // the thing's own mask, mirrored, a little wider as water is never still
    let k = s.k as f32;
    let cover = (0..p.rgb.len() as u32).map(|i| {
        let (x, y) = ((i % p.w) as f32 + 0.5, ((i / p.w) as f32 + 0.5) / k - 0.5);
        let (from, up) = ((x / k - l.aside as f32) * k / p.w as f32, (l.above(y) + 0.5) * k / p.h as f32);
        if y <= l.line || !(0.0..1.0).contains(&from) || !(0.0..1.0).contains(&up) { return 0; }
        (mask.at(from, up) * 255.0) as u8
    }).collect();
    let mut found = Mask::new(p.w, p.h, cover)?;
    found.grow(1.5 * k / p.w as f32);
    found.take(mask)?;
    Ok((!found.is_empty()).then_some(found))
}

// by how much the thing differs from its ground across its outline, and
// whether its reflection differs from the ground beside it the same way
fn outline(s: &Small, l: Lies) -> f32 {
    let own = |x: i32, y: i32| s.at(x - l.aside, l.above(y as f32).round() as i32);
    let (mut ab, mut aa, mut bb, mut n) = (0f32, 0f32, 0f32, 0);
    for y in (l.line.floor() as i32 + 1).max(0)..s.h { for x in 0..s.w {
        let (Some(here), Some(up)) = (s.at(x, y), own(x, y)) else { continue };
        if !s.thing[up] || s.thing[here] { continue; }
        for d in [-3, 3] {
            let (Some(beside), Some(ground)) = (s.at(x + d, y), own(x + d, y)) else { continue };
            if s.thing[beside] || s.thing[ground] { continue; }
            n += 1;
            for c in 0..3 {
                let (a, b) = (s.light[here][c] - s.light[beside][c], s.light[up][c] - s.light[ground][c]);
                ab += a * b; aa += a * a; bb += b * b;
            }
        }
    } }
    if n < 16 || aa * bb < 1e-9 { 0.0 } else { ab / (aa * bb).sqrt() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 200;
    // a thing on a bank, 40 wide and 50 tall, its foot at 90; below it water, or sand
    fn scene(water: bool) -> (Picture, Mask) {
        let thing = |x: u32, y: u32| (80..120).contains(&x) && (40..90).contains(&y);
        // pale above, red, and dark at its foot, with a stripe on one side
        let bands = |x: u32, y: u32| if x < 88 { [0.6, 0.5, 0.05] } else if y < 52 { [0.8, 0.75, 0.7] } else if y < 72 { [0.6, 0.08, 0.06] } else { [0.03, 0.04, 0.1] };
        let rgb = (0..W * W).map(|i| {
            let (x, y) = (i % W, i / W);
            let grain = (((i * 7919) % 101) as f32 / 101.0 - 0.5) * 0.02;
            let c = if thing(x, y) { bands(x, y) } else if water && y >= 90 && thing(x, 179 - y.min(179)) { bands(x, 179 - y).map(|v| v * 0.5 + 0.05) } else if y < 90 { [0.3, 0.4, 0.3] } else { [0.15, 0.2, 0.25] };
            c.map(|v| v + grain)
        }).collect();
        (Picture::new(W, W, rgb).unwrap(), Mask::new(W, W, (0..W * W).map(|i| if thing(i % W, i / W) { 255 } else { 0 }).collect()).unwrap())
    }

    #[test]
    fn what_water_shows_of_it_is_found() {
        let (p, m) = scene(true);
        let found = reflection(&p, &m).unwrap().expect("seen");
        let real = Mask::new(W, W, (0..W * W).map(|i| if (80..120).contains(&(i % W)) && (90..140).contains(&(i / W)) { 255 } else { 0 }).collect()).unwrap();
        assert!(found.overlap(&real).unwrap() > 0.8, "{}", found.overlap(&real).unwrap());
        assert!(found.cover().iter().zip(m.cover()).all(|(f, m)| *m == 0 || *f == 0), "the thing is not its reflection");
    }

    #[test]
    fn plain_ground_shows_nothing() {
        let (p, m) = scene(false);
        assert!(reflection(&p, &m).unwrap().is_none());
        // the same thing again the right way up stands there by itself
        let (q, _) = scene(true);
        let twice = Picture::new(W, W, (0..W * W).map(|i| { let (x, y) = (i % W, i / W); p.rgb[(if (90..140).contains(&y) && (80..120).contains(&x) { (y - 50) * W + x } else { i }) as usize] }).collect()).unwrap();
        assert!(reflection(&twice, &m).unwrap().is_none());
        assert!(reflection(&q, &Mask::none(W, W).unwrap()).unwrap().is_none());
        assert!(reflection(&p, &Mask::none(3, 3).unwrap()).is_err());
    }
}
