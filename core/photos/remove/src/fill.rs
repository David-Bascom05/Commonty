//! What was behind a thing, made from the rest of the photo: each small patch
//! of the hole made like a patch that is there, from coarse to fine. The
//! search is PatchMatch (Barnes and others, 2009), the filling Wexler, Shechtman
//! and Irani's (2007), and that patches are compared by their roughness too is
//! Newson and others' (2014); all written here from the papers.
use crate::gone::{fits, Gone};
use commonty_photos_select::{Mask, Picture, Why};

const HALF: i32 = 3; // a patch is 7 by 7
/// How far round the hole it looks for what to fill it with, in the hole's own size.
const ROUND: f32 = 1.5;

// a fixed row of numbers, so the same photo is always filled the same
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: i32) -> i32 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        ((self.0 >> 33) % n.max(1) as u64) as i32
    }
}

#[derive(Clone)]
struct Level {
    w: i32,
    h: i32,
    light: Vec<[f32; 3]>,
    // what patches are compared in: the colour as the eye has it, then how
    // rough the photo is there, across and down
    eye: Vec<Look>,
    hole: Vec<bool>,
    // a whole patch round it is there to be copied
    source: Vec<bool>,
}

type Look = [f32; 5];
/// How much roughness counts beside colour. Without it grass is filled with
/// what is flat and as green: a flat patch is never far from any.
const ROUGH: f32 = 3.0;
// over how many pixels round one roughness is taken
const ABOUT: i32 = 8;

fn eye(c: [f32; 3], rough: [f32; 2]) -> Look { let [r, g, b] = c.map(|v| v.max(0.0).sqrt()); [r, g, b, rough[0], rough[1]] }

// how much the photo changes from pixel to pixel about each, across and down, from what is known of it
fn rough(w: i32, h: i32, light: &[[f32; 3]], hole: &[bool]) -> Vec<[f32; 2]> {
    let grey: Vec<f32> = light.iter().map(|c| { let c = c.map(|v| v.max(0.0).sqrt()); (c[0] + c[1] + c[2]) / 3.0 }).collect();
    let (sw, n) = (w as usize + 1, (w as usize + 1) * (h as usize + 1));
    let mut sum = vec![[0f64; 3]; n];
    for y in 0..h { for x in 0..w {
        let i = (y * w + x) as usize;
        let known = x + 1 < w && y + 1 < h && !hole[i] && !hole[i + 1] && !hole[i + w as usize];
        let v = if known { [f64::from((grey[i + 1] - grey[i]).abs()), f64::from((grey[i + w as usize] - grey[i]).abs()), 1.0] } else { [0.0; 3] };
        let j = (y as usize + 1) * sw + x as usize + 1;
        for k in 0..3 { sum[j][k] = sum[j - 1][k] + sum[j - sw][k] - sum[j - sw - 1][k] + v[k]; }
    } }
    (0..w * h).map(|i| {
        let (x, y) = (i % w, i / w);
        let (x0, y0, x1, y1) = ((x - ABOUT).max(0) as usize, (y - ABOUT).max(0) as usize, (x + ABOUT + 1).min(w) as usize, (y + ABOUT + 1).min(h) as usize);
        let all: [f64; 3] = std::array::from_fn(|k| sum[y1 * sw + x1][k] + sum[y0 * sw + x0][k] - sum[y0 * sw + x1][k] - sum[y1 * sw + x0][k]);
        [(all[0] / all[2].max(1.0)) as f32 * ROUGH, (all[1] / all[2].max(1.0)) as f32 * ROUGH]
    }).collect()
}

impl Level {
    fn new(w: i32, h: i32, light: Vec<[f32; 3]>, rough: &[[f32; 2]], hole: Vec<bool>) -> Level {
        // how many of the hole lie in a patch, by sums over all above and left
        let (sw, n) = (w as usize + 1, (w as usize + 1) * (h as usize + 1));
        let mut sum = vec![0u32; n];
        for y in 0..h as usize { for x in 0..w as usize { sum[(y + 1) * sw + x + 1] = sum[y * sw + x + 1] + sum[(y + 1) * sw + x] - sum[y * sw + x] + u32::from(hole[y * w as usize + x]); } }
        let source = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            if x < HALF || y < HALF || x >= w - HALF || y >= h - HALF { return false; }
            let at = |x: i32, y: i32| sum[y as usize * sw + x as usize];
            at(x + HALF + 1, y + HALF + 1) + at(x - HALF, y - HALF) == at(x - HALF, y + HALF + 1) + at(x + HALF + 1, y - HALF)
        }).collect();
        let eye = light.iter().zip(rough).map(|(&c, &r)| eye(c, r)).collect();
        Level { w, h, light, eye, hole, source }
    }

    // half as large; a place is in the hole only where nothing of it is known
    fn half(&self) -> Level {
        let (w, h) = ((self.w + 1) / 2, (self.h + 1) / 2);
        let (mut light, mut rough, mut hole) = (Vec::new(), Vec::new(), Vec::new());
        for y in 0..h { for x in 0..w {
            let (mut c, mut r, mut n) = ([0f32; 3], [0f32; 2], 0f32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = (2 * x + dx, 2 * y + dy);
                if sx >= self.w || sy >= self.h { continue; }
                let i = (sy * self.w + sx) as usize;
                if !self.hole[i] { for k in 0..3 { c[k] += self.light[i][k]; } for k in 0..2 { r[k] += self.eye[i][3 + k]; } n += 1.0; }
            }
            light.push(c.map(|v| v / n.max(1.0)));
            rough.push(r.map(|v| v / n.max(1.0)));
            hole.push(n == 0.0);
        } }
        Level::new(w, h, light, &rough, hole)
    }

    // how unlike the patch at `a` is to the one at `b`; gives up past `most`
    fn unlike(&self, a: (i32, i32), b: (i32, i32), most: f32) -> f32 {
        let mut d = 0.0;
        for dy in -HALF..=HALF {
            let ay = a.1 + dy;
            if ay < 0 || ay >= self.h { continue; }
            for dx in -HALF..=HALF {
                let ax = a.0 + dx;
                if ax < 0 || ax >= self.w { continue; }
                let (p, q) = (self.eye[(ay * self.w + ax) as usize], self.eye[((b.1 + dy) * self.w + b.0 + dx) as usize]);
                // what is known counts more than what was made up
                let k = if self.hole[(ay * self.w + ax) as usize] { 1.0 } else { 4.0 };
                for c in 0..5 { d += k * (p[c] - q[c]) * (p[c] - q[c]); }
            }
            if d > most { return d; }
        }
        d
    }

    // from the hole's edge inwards, each place the mean of what is known beside it
    fn begin(&mut self) {
        let mut left: Vec<i32> = (0..self.w * self.h).filter(|&i| self.hole[i as usize]).collect();
        let mut open = self.hole.clone();
        while !left.is_empty() {
            let mut done = Vec::new();
            for &i in &left {
                let (x, y) = (i % self.w, i / self.w);
                let (mut c, mut r, mut n) = ([0f32; 3], [0f32; 2], 0f32);
                for dy in -1..=1 { for dx in -1..=1 {
                    let (sx, sy) = (x + dx, y + dy);
                    if sx < 0 || sy < 0 || sx >= self.w || sy >= self.h || open[(sy * self.w + sx) as usize] { continue; }
                    let (p, e) = (self.light[(sy * self.w + sx) as usize], self.eye[(sy * self.w + sx) as usize]);
                    for k in 0..3 { c[k] += p[k]; }
                    for k in 0..2 { r[k] += e[3 + k]; }
                    n += 1.0;
                } }
                if n > 0.0 { done.push((i, c.map(|v| v / n), r.map(|v| v / n))); }
            }
            if done.is_empty() { return; }
            for &(i, c, r) in &done { self.light[i as usize] = c; self.eye[i as usize] = eye(c, r); open[i as usize] = false; }
            left.retain(|&i| open[i as usize]);
        }
    }

    // the places whose patch has something of the hole in it
    fn places(&self) -> Vec<(i32, i32)> {
        let mut near = vec![false; self.hole.len()];
        for i in (0..self.w * self.h).filter(|&i| self.hole[i as usize]) {
            let (x, y) = (i % self.w, i / self.w);
            for sy in (y - HALF).max(0)..=(y + HALF).min(self.h - 1) { for sx in (x - HALF).max(0)..=(x + HALF).min(self.w - 1) { near[(sy * self.w + sx) as usize] = true; } }
        }
        (0..self.w * self.h).filter(|&i| near[i as usize]).map(|i| (i % self.w, i / self.w)).collect()
    }

    fn can(&self, q: (i32, i32)) -> bool { q.0 >= 0 && q.1 >= 0 && q.0 < self.w && q.1 < self.h && self.source[(q.1 * self.w + q.0) as usize] }

    // one sweep: each place tries what its neighbours found, then a few at random nearer and nearer
    fn search(&self, places: &[(i32, i32)], like: &mut [(i32, i32)], far: &mut [f32], back: bool, dice: &mut Dice) {
        let step = if back { 1 } else { -1 };
        for k in 0..places.len() {
            let p = places[if back { places.len() - 1 - k } else { k }];
            let i = (p.1 * self.w + p.0) as usize;
            let mut best = (far[i], like[i]);
            let attempt = |q: (i32, i32), best: &mut (f32, (i32, i32))| if self.can(q) { let d = self.unlike(p, q, best.0); if d < best.0 { *best = (d, q); } };
            for (dx, dy) in [(step, 0), (0, step)] {
                let n = (p.0 + dx, p.1 + dy);
                if n.0 < 0 || n.1 < 0 || n.0 >= self.w || n.1 >= self.h { continue; }
                let j = (n.1 * self.w + n.0) as usize;
                if far[j].is_finite() { attempt((like[j].0 - dx, like[j].1 - dy), &mut best); }
            }
            let mut r = self.w.max(self.h);
            while r >= 1 {
                attempt((best.1.0 - r + dice.roll(2 * r + 1), best.1.1 - r + dice.roll(2 * r + 1)), &mut best);
                r /= 2;
            }
            (far[i], like[i]) = best;
        }
    }

    // each place of the hole from what all the patches over it say, the most alike most
    fn vote(&mut self, like: &[(i32, i32)], far: &[f32]) {
        let mut seen: Vec<f32> = far.iter().copied().filter(|d| d.is_finite()).collect();
        if seen.is_empty() { return; }
        let at = seen.len() * 3 / 4;
        let soft = *seen.select_nth_unstable_by(at, f32::total_cmp).1 + 1e-6;
        let made: Vec<(usize, [f32; 3], [f32; 2])> = (0..self.w * self.h).filter(|&i| self.hole[i as usize]).map(|i| {
            let (x, y) = (i % self.w, i / self.w);
            let (mut c, mut r, mut n) = ([0f32; 3], [0f32; 2], 0f32);
            for dy in -HALF..=HALF { for dx in -HALF..=HALF {
                let (px, py) = (x + dx, y + dy);
                if px < 0 || py < 0 || px >= self.w || py >= self.h { continue; }
                let j = (py * self.w + px) as usize;
                if !far[j].is_finite() { continue; }
                let from = ((like[j].1 - dy) * self.w + like[j].0 - dx) as usize;
                let (p, e) = (self.light[from], self.eye[from]);
                let k = (-far[j] / soft * 2.0).exp() + 1e-9;
                for q in 0..3 { c[q] += k * p[q]; }
                for q in 0..2 { r[q] += k * e[3 + q]; }
                n += k;
            } }
            let e = self.eye[i as usize];
            if n > 0.0 { (i as usize, c.map(|v| v / n), r.map(|v| v / n)) } else { (i as usize, self.light[i as usize], [e[3], e[4]]) }
        }).collect();
        for (i, c, r) in made { self.light[i] = c; self.eye[i] = eye(c, r); }
    }
}

// at the end each place is one patch's own, so the photo's grain stays: where
// that is, as far from the place itself
fn chosen(l: &Level, like: &[(i32, i32)], far: &[f32], x: i32, y: i32) -> Option<(i32, i32)> {
    let mut one: Option<(f32, (i32, i32))> = None;
    for dy in -HALF..=HALF { for dx in -HALF..=HALF {
        let (px, py) = (x + dx, y + dy);
        if px < 0 || py < 0 || px >= l.w || py >= l.h { continue; }
        let j = (py * l.w + px) as usize;
        if !far[j].is_finite() { continue; }
        // nearer the middle of its patch is better, of two about as alike
        let r = (dx * dx + dy * dy) as f32;
        let worse = far[j] * (1.0 + 0.1 * r) + 1e-6 * r;
        if one.is_none_or(|(w, _)| worse < w) { one = Some((worse, (like[j].0 - px, like[j].1 - py))); }
    } }
    one.map(|(_, f)| f)
}

/// What is selected made up from the rest of the photo; None where nothing is
/// selected. Where there is nothing to make it from (all is selected, or
/// nearly), it says so. `which`: the same photo and selection give one result
/// for each number, so a few can be offered; 0 first.
pub fn fill(p: &Picture, mask: &Mask, which: u32) -> Result<Option<Gone>, Why> {
    fits(p, mask)?;
    let hole: Vec<bool> = mask.cover().iter().map(|&v| v > 0).collect();
    let on = |v: bool| hole.iter().enumerate().filter(move |(_, &h)| h == v).map(|(i, _)| (i as u32 % p.w, i as u32 / p.w));
    let Some((x0, y0, x1, y1)) = on(true).fold(None, |b: Option<(u32, u32, u32, u32)>, (x, y)| Some(b.map_or((x, y, x, y), |b| (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y))))) else { return Ok(None) };
    // only what is round it is looked at, more of it for a larger thing
    let round = (((x1 - x0).max(y1 - y0) as f32 * ROUND) as u32).clamp(32, 400);
    let (left, top) = (x0.saturating_sub(round), y0.saturating_sub(round));
    let (w, h) = ((x1 + round + 1).min(p.w) - left, (y1 + round + 1).min(p.h) - top);
    let at = |i: u32| ((top + i / w) * p.w + left + i % w) as usize;
    let (light, gone): (Vec<_>, Vec<_>) = (0..w * h).map(|i| (p.rgb[at(i)], hole[at(i)])).unzip();
    let first = Level::new(w as i32, h as i32, light.clone(), &rough(w as i32, h as i32, &light, &gone), gone);
    if !first.source.contains(&true) { return Err(Why::Bad("selection: nothing is left to fill it from")); }

    let mut levels = vec![first];
    while levels[levels.len() - 1].hole.contains(&true) {
        let next = levels[levels.len() - 1].half();
        if next.w.min(next.h) < 4 * HALF || next.source.iter().filter(|&&s| s).count() < 50 { break; }
        levels.push(next);
    }
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (u64::from(which) * 0x2545_F491_4F6C_DD1D));
    let mut before: Option<(Level, Vec<(i32, i32)>)> = None;
    let mut ends = vec![];
    let many = levels.len();
    for (n, mut l) in levels.into_iter().enumerate().rev() {
        let places = l.places();
        let sources: Vec<(i32, i32)> = (0..l.w * l.h).filter(|&i| l.source[i as usize]).map(|i| (i % l.w, i / l.w)).collect();
        let mut like = vec![(0, 0); l.hole.len()];
        l.begin();
        if let Some((small, was)) = &before {
            // what the smaller one found, twice as far on
            for &(x, y) in &places {
                let q = was[((y / 2) * small.w + x / 2) as usize];
                like[(y * l.w + x) as usize] = (q.0 * 2 + x % 2, q.1 * 2 + y % 2);
            }
            for i in 0..l.hole.len() { if l.hole[i] { let (x, y) = (i as i32 % l.w, i as i32 / l.w); let s = ((y / 2) * small.w + x / 2) as usize; let (c, e) = (small.light[s], small.eye[s]); l.light[i] = c; l.eye[i] = eye(c, [e[3], e[4]]); } }
        }
        let mut far = vec![f32::INFINITY; l.hole.len()];
        let rounds = if n + 1 == many { 12 } else if n == 0 { 3 } else { 5 };
        for turn in 0..rounds {
            for &(x, y) in &places {
                let i = (y * l.w + x) as usize;
                if !l.can(like[i]) { like[i] = sources[dice.roll(sources.len() as i32) as usize]; }
                far[i] = l.unlike((x, y), like[i], f32::INFINITY);
            }
            for s in 0..2 { l.search(&places, &mut like, &mut far, (turn + s) % 2 == 1, &mut dice); }
            if n > 0 || turn + 1 < rounds { l.vote(&like, &far); }
        }
        if n == 0 { ends = far; }
        before = Some((l, like));
    }
    let Some((l, like)) = before else { return Ok(None) };
    Ok(Some(Gone::new(mask, (x0, y0, x1 - x0 + 1, y1 - y0 + 1), |x, y| {
        let (x, y) = ((x - left) as i32, (y - top) as i32);
        if l.hole[(y * l.w + x) as usize] { chosen(&l, &like, &ends, x, y) } else { None }
    })))
}
