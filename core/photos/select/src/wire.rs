//! A wire, a rope, a mast or another thin line at a tap: seen by being unlike
//! what is on both of its sides, and followed each way for as long as it goes
//! on. No model is needed, and the ones there are do not see things this thin.
use crate::{Mask, Picture, Why};
use commonty_photos_core::recipe::Point;
use std::f32::consts::PI;

/// How far from a line a tap may be, of the photo's width.
const NEAR: f32 = 0.005;
/// As wide as this it is no line but a thing.
const WIDE: f32 = 0.01;
/// As short as this it is a scratch or a blade of grass.
const LEAST: f32 = 0.12;
// how unlike both its sides it is, as the eye has it, for it to be seen
const SEEN: f32 = 0.05;
// in pixels: a step along it, how far ahead is looked, and how far it may be lost from sight (behind a leaf)
const STEP: f32 = 3.0;
const AHEAD: usize = 7;
const LOST: usize = 9;

type Eye = [f32; 3];
fn less(a: Eye, b: Eye) -> Eye { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn dot(a: Eye, b: Eye) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn long(a: Eye) -> f32 { dot(a, a).sqrt() }

struct Look<'a> { p: &'a Picture, wide: f32 }
impl Look<'_> {
    fn inside(&self, x: f32, y: f32) -> bool { x >= 0.0 && y >= 0.0 && x <= self.p.w as f32 - 1.0 && y <= self.p.h as f32 - 1.0 }
    fn at(&self, x: f32, y: f32) -> Eye {
        let (w, h) = (self.p.w as usize, self.p.h as usize);
        let (x, y) = (x.clamp(0.0, w as f32 - 1.0), y.clamp(0.0, h as f32 - 1.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1, fx, fy) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1), x.fract(), y.fract());
        let of = |x: usize, y: usize| self.p.rgb[y * w + x];
        let (a, b, c, d) = (of(x0, y0), of(x1, y0), of(x0, y1), of(x1, y1));
        std::array::from_fn(|k| ((a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy).max(0.0).cbrt())
    }
    // how much like a line it is here, going `way`; its colour; 0 where one side is like it
    fn line(&self, x: f32, y: f32, way: f32) -> (f32, Eye) {
        let (c, s) = (-way.sin(), way.cos());
        let mid = self.at(x, y);
        let off = self.wide / 2.0 + 1.5;
        let (a, b) = (less(mid, self.at(x + c * off, y + s * off)), less(mid, self.at(x - c * off, y - s * off)));
        (if dot(a, b) > 0.0 { long(a).min(long(b)) } else { 0.0 }, mid)
    }
    // the same for a stretch from here on, each place of another colour than `like` counting less
    fn stretch(&self, (x, y): (f32, f32), way: f32, n: usize, like: Option<Eye>) -> f32 {
        let (c, s) = (way.cos(), way.sin());
        (0..n).map(|i| {
            let d = i as f32 * 2.0;
            if !self.inside(x + c * d, y + s * d) { return SEEN; }
            let (v, mid) = self.line(x + c * d, y + s * d, way);
            // (one very clear place does not make a line)
            v.min(SEEN * 4.0) - like.map_or(0.0, |l| (long(less(mid, l)) - 0.06).max(0.0))
        }).sum::<f32>() / n as f32
    }
    // from a place on it, one way, until it ends
    fn follow(&self, from: (f32, f32), way: f32, mut like: Eye) -> Vec<(f32, f32)> {
        let (mut at, mut way, mut lost, mut turn) = (from, way, 0, 0f32);
        let (mut out, mut seen) = (vec![], 0);
        let most = (self.p.w + self.p.h) as usize;
        while out.len() < most {
            let best = |tries: &[f32], shifts: &[f32]| tries.iter().flat_map(|t| shifts.iter().map(move |s| (*t, *s))).map(|(t, s)| {
                let w = way + t;
                let next = (at.0 + w.cos() * STEP - w.sin() * s, at.1 + w.sin() * STEP + w.cos() * s);
                // (of two as good, the one straight on)
                (self.stretch(next, w, AHEAD, Some(like)) - 0.05 * t.abs() - 0.004 * s.abs(), w, next, s)
            }).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, way, at, 0.0));
            let (good, w, next, s) = best(&[0.0, 0.05, -0.05, 0.1, -0.1, 0.18, -0.18], &[0.0, 0.7, -0.7]);
            if good < SEEN {
                // on as it went, in case it comes again
                lost += 1;
                if lost > LOST { break; }
                way += turn;
                at = (at.0 + way.cos() * STEP, at.1 + way.sin() * STEP);
            } else {
                lost = 0;
                // a shift to the side is a turn too, and a line bends slowly
                turn = turn * 0.9 + 0.1 * (w - way + s / STEP * 0.3).clamp(-0.03, 0.03);
                (way, at) = (w + s / STEP * 0.3, next);
                let (_, mid) = self.line(at.0, at.1, way);
                for (l, m) in like.iter_mut().zip(mid) { *l = *l * 0.97 + m * 0.03; }
            }
            if !self.inside(at.0, at.1) { out.push(at); return out; }
            out.push(at);
            if lost == 0 { seen = out.len(); }
        }
        out.truncate(seen);
        out
    }
}

/// The thin line at a place, all of it. None where there is none: a tap on a
/// thing, or on its edge, finds nothing here.
pub fn wire(p: &Picture, at: Point) -> Result<Option<Mask>, Why> {
    if !(0.0..=1.0).contains(&at.x) || !(0.0..=1.0).contains(&at.y) { return Err(Why::Bad("place")); }
    let (x, y) = (at.x * p.w as f32 - 0.5, at.y * p.h as f32 - 0.5);
    let near = (NEAR * p.w as f32).max(2.0) as i32;
    let most = (WIDE * p.w as f32).max(4.0);
    // the clearest line at the tap, seen to both sides of it
    let mut best: Option<(f32, f32, f32, (f32, f32))> = None;
    let mut wide = 1.5f32;
    while wide <= most {
        let look = Look { p, wide };
        for dy in -near..=near { for dx in -near..=near {
            if dx * dx + dy * dy > near * near { continue; }
            let from = (x + dx as f32, y + dy as f32);
            if !look.inside(from.0, from.1) { continue; }
            for k in 0..24 {
                let way = k as f32 / 24.0 * PI;
                // (most places fail at once)
                if look.line(from.0, from.1, way).0 < SEEN { continue; }
                let good = look.stretch(from, way, AHEAD, None).min(look.stretch(from, way + PI, AHEAD, None)) - 0.002 * (dx as f32).hypot(dy as f32);
                if best.is_none_or(|b| good > b.0) { best = Some((good, wide, way, from)); }
            }
        } }
        wide *= 1.5;
    }
    let Some((good, wide, way, from)) = best else { return Ok(None) };
    if good < SEEN { return Ok(None); }
    let look = Look { p, wide };
    let like = look.at(from.0, from.1);
    let mut all = look.follow(from, way + PI, like);
    all.reverse();
    all.push(from);
    all.extend(look.follow(from, way, like));
    let ends = all.first().zip(all.last()).map_or(0.0, |(a, b)| (a.0 - b.0).hypot(a.1 - b.1));
    if ends < LEAST * p.w as f32 || ends < wide * 12.0 { return Ok(None); }
    let line: Vec<Point> = all.iter().map(|(x, y)| Point { x: ((x + 0.5) / p.w as f32).clamp(0.0, 1.0), y: ((y + 0.5) / p.h as f32).clamp(0.0, 1.0) }).collect();
    Mask::stroke(p.w, p.h, &line, (wide + 1.5) / p.w as f32).map(Some)
}
