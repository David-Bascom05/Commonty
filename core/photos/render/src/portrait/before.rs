//! What is behind somebody in a film, kept from one picture to the next. Much
//! of what comes free as a face is made narrower was seen a moment before, and
//! what was not is filled once and stays: filled anew in every picture it would
//! flicker. It is laid on each picture as the camera has moved, by what is
//! seen beside the people (Lucas and Kanade's way, 1981: small steps down the
//! difference between the two).
use super::shape::between;
use crate::light::{rows, Picture};

/// How well a place is known: not at all, filled, or seen.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Known { No, Filled, Seen }

/// The photo without its people, as far as it is known.
#[derive(Default)]
pub struct Before { size: (usize, usize), px: Vec<[f32; 3]>, known: Vec<Known> }

// where a place of this picture was in the last one: a shift, a turn and how much larger, about the middle
#[derive(Clone, Copy)]
struct Way { x: f32, y: f32, c: f32, s: f32 }

// numbers as even as the eye's, dark ones as well
fn eye(p: [f32; 3]) -> f32 { (0.263 * p[0] + 0.678 * p[1] + 0.059 * p[2]).max(0.0).sqrt() }
// wide enough to see where things went, and quick
const LOOKED: usize = 360;
// what is the same in both differs by less than this, and that much of it has to be
const SAME: f32 = 0.05;
const MOST: f32 = 0.8;

impl Before {
    /// Laid on the next picture, of which `free` says where nobody is. Where
    /// it does not fit, as after a cut, nothing is kept.
    pub fn onto(&mut self, p: &Picture, free: &(impl Fn(usize, usize) -> bool + Sync)) {
        let size = (p.width as usize, p.height as usize);
        if self.size == size { if let Some(way) = self.way(p, free) { self.moved(way); return; } }
        *self = Before { size, px: vec![[0.0; 3]; size.0 * size.1], known: vec![Known::No; size.0 * size.1] };
    }

    fn way(&self, p: &Picture, free: &(impl Fn(usize, usize) -> bool + Sync)) -> Option<Way> {
        let (w, h) = self.size;
        let k = (w.max(h) as f32 / LOOKED as f32).max(1.0);
        let (sw, sh) = ((w as f32 / k) as usize, (h as f32 / k) as usize);
        if sw < 8 || sh < 8 { return None; }
        // each of the small one's the mean of what is under it: of what is free, and nothing of the rest
        let small = |px: &[[f32; 3]], on: &(dyn Fn(usize, usize) -> bool + Sync)| {
            let mut out = vec![(0.0f32, false); sw * sh];
            rows(&mut out, sw, |y0, part| for (i, o) in part.iter_mut().enumerate() {
                let (x, y) = (i % sw, y0 + i / sw);
                let of = |v: usize, most: usize| (v as f32 * k) as usize..(((v + 1) as f32 * k) as usize).min(most);
                let (mut sum, mut n, mut all) = (0.0, 0.0f32, true);
                for b in of(y, h) { for a in of(x, w) { if on(a, b) { sum += eye(px[b * w + a]); n += 1.0; } else { all = false; } } }
                *o = (sum / n.max(1.0), all && n > 0.0);
            });
            out
        };
        let now = small(&p.px, &|x, y| free(x, y));
        let was = small(&self.px, &|x, y| self.known[y * w + x] == Known::Seen);
        let soft = |v: &[(f32, bool)]| -> Vec<(f32, bool)> { (0..sw * sh).map(|i| { let (x, y) = (i % sw, i / sw); if x == 0 || y == 0 || x + 1 == sw || y + 1 == sh { return (v[i].0, false); } let mut s = 0.0; let mut all = true; for b in 0..3 { for a in 0..3 { let q = v[(y + b - 1) * sw + x + a - 1]; s += q.0 * [1.0, 2.0, 1.0][a] * [1.0, 2.0, 1.0][b] / 16.0; all &= q.1; } } (s, all) }).collect() };
        let (now, was) = (soft(&now), soft(&was));
        let at = |x: f32, y: f32| -> Option<(f32, f32, f32)> {
            if x < 1.0 || y < 1.0 || x >= sw as f32 - 2.0 || y >= sh as f32 - 2.0 { return None; }
            let (i, j, a, b) = (x as usize, y as usize, x.fract(), y.fract());
            let q = [was[j * sw + i], was[j * sw + i + 1], was[(j + 1) * sw + i], was[(j + 1) * sw + i + 1]];
            if q.iter().any(|q| !q.1) { return None; }
            Some((q[0].0 * (1.0 - a) * (1.0 - b) + q[1].0 * a * (1.0 - b) + q[2].0 * (1.0 - a) * b + q[3].0 * a * b,
                (q[1].0 - q[0].0) * (1.0 - b) + (q[3].0 - q[2].0) * b, (q[2].0 - q[0].0) * (1.0 - a) + (q[3].0 - q[1].0) * a))
        };
        let (mx, my) = (sw as f32 / 2.0, sh as f32 / 2.0);
        let on = |t: &Way, x: f32, y: f32| { let (x, y) = (x - mx, y - my); (mx + t.x + x * t.c - y * t.s, my + t.y + x * t.s + y * t.c) };
        let free: Vec<(f32, f32, f32)> = (0..sw * sh).filter(|i| now[*i].1).map(|i| ((i % sw) as f32, (i / sw) as f32, now[i].0)).collect();
        if free.len() < 200 { return None; }
        // how much of it is the same, of what both have
        let same = |t: &Way| { let (mut n, mut of) = (0, 0); for &(x, y, v) in &free { let q = on(t, x, y); if let Some((u, ..)) = at(q.0, q.1) { of += 1; if (u - v).abs() < SAME { n += 1; } } } if of * 4 < free.len() { 0.0 } else { n as f32 / of as f32 } };
        // from the best of some shifts, or a pattern is laid on its next line
        let mut t = Way { x: 0.0, y: 0.0, c: 1.0, s: 0.0 };
        let off = |t: &Way| { let (mut s, mut n) = (0.0, 0.0f32); for &(x, y, v) in free.iter().step_by(7) { let q = on(t, x, y); if let Some((u, ..)) = at(q.0, q.1) { s += (u - v).abs().min(0.2); n += 1.0; } } if n * 14.0 < free.len() as f32 { f32::MAX } else { s / n } };
        let mut best = off(&t);
        for d in [4.0f32, 2.0, 1.0] { let from = t; for b in -2..=2 { for a in -2..=2 { let to = Way { x: from.x + a as f32 * d, y: from.y + b as f32 * d, ..t }; let o = off(&to); if o < best - 1e-5 { best = o; t = to; } } } }
        for _ in 0..12 {
            let (mut m, mut v) = ([[0.0f64; 4]; 4], [0.0f64; 4]);
            for &(x, y, now) in &free {
                let q = on(&t, x, y);
                let Some((u, gx, gy)) = at(q.0, q.1) else { continue };
                let d = now - u;
                // (what moved by itself has no say)
                let w = f64::from(1.0 / (1.0 + (d / 0.03).powi(2)));
                let (x, y) = (x - mx, y - my);
                let j = [gx, gy, gx * x + gy * y, gy * x - gx * y].map(f64::from);
                for a in 0..4 { for b in 0..4 { m[a][b] += w * j[a] * j[b]; } v[a] += w * j[a] * f64::from(d); }
            }
            for (a, row) in m.iter_mut().enumerate() { row[a] = row[a] * 1.0001 + 1e-6; }
            for i in 0..4 { for j in i + 1..4 { let k = m[j][i] / m[i][i]; for c in i..4 { m[j][c] -= k * m[i][c]; } v[j] -= k * v[i]; } }
            for i in (0..4).rev() { for j in i + 1..4 { v[i] -= m[i][j] * v[j]; } v[i] /= m[i][i]; }
            t = Way { x: t.x + v[0] as f32, y: t.y + v[1] as f32, c: t.c + v[2] as f32, s: t.s + v[3] as f32 };
            if v[0].abs().max(v[1].abs()) < 0.002 && v[2].abs().max(v[3].abs()) < 1e-5 { break; }
        }
        if !(t.x.is_finite() && t.y.is_finite() && (0.8..1.25).contains(&t.c) && t.s.abs() < 0.2) || same(&t) < MOST { return None; }
        // a camera that stands: nothing is drawn again, or it grows soft
        let (x, y) = (t.x * k, t.y * k);
        if x.abs().max(y.abs()) < 0.12 && ((t.c - 1.0).abs().max(t.s.abs())) * (w.max(h) as f32) < 0.25 { return Some(Way { x: 0.0, y: 0.0, c: 1.0, s: 0.0 }); }
        Some(Way { x, y, ..t })
    }

    fn moved(&mut self, t: Way) {
        if t.x == 0.0 && t.y == 0.0 && t.c == 1.0 && t.s == 0.0 { return; }
        let (w, h) = self.size;
        let (mx, my) = (w as f32 / 2.0, h as f32 / 2.0);
        let mut next = vec![([0.0f32; 3], Known::No); w * h];
        rows(&mut next, w, |y0, part| for (i, o) in part.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32 + 0.5 - mx, (y0 + i / w) as f32 + 0.5 - my);
            let q = (mx + t.x + x * t.c - y * t.s, my + t.y + x * t.s + y * t.c);
            if q.0 < 0.5 || q.1 < 0.5 || q.0 >= w as f32 - 0.5 || q.1 >= h as f32 - 0.5 { continue; }
            // no surer than the least known of those it lies between
            let (a, b) = ((q.0 - 0.5) as usize, (q.1 - 0.5) as usize);
            let known = [(a, b), (a + 1, b), (a, b + 1), (a + 1, b + 1)].iter().map(|c| self.known[c.1.min(h - 1) * w + c.0.min(w - 1)]).fold(Known::Seen, |m, k| if k < m { k } else { m });
            if known != Known::No { *o = (between(&self.px, self.size, q.0, q.1), known); }
        });
        for (i, (px, known)) in next.into_iter().enumerate() { self.px[i] = px; self.known[i] = known; }
    }

    pub fn known(&self, x: usize, y: usize) -> Known { self.known[y * self.size.0 + x] }
    /// Between its pixels, where all of them are known.
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] { between(&self.px, self.size, x, y) }
    /// A place nobody is at: its own noise, over some pictures, is evened.
    pub fn saw(&mut self, x: usize, y: usize, p: [f32; 3]) {
        let i = y * self.size.0 + x;
        let near = self.known[i] == Known::Seen && (eye(self.px[i]) - eye(p)).abs() < SAME;
        self.px[i] = if near { [0, 1, 2].map(|c| self.px[i][c] + (p[c] - self.px[i][c]) * 0.3) } else { p };
        self.known[i] = Known::Seen;
    }
    pub fn filled(&mut self, x: usize, y: usize, p: [f32; 3]) { let i = y * self.size.0 + x; if self.known[i] == Known::No { self.px[i] = p; self.known[i] = Known::Filled; } }
}
