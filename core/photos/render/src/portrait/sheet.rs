//! A part of the photo on a grid of its own, so many cells to the distance
//! between the eyes whatever size the photo is drawn at: the preview and the
//! export are worked out alike, and a face of 3,000 pixels costs no more than
//! one of 300. What the tools change is brought back onto the photo's pixels
//! as a difference, so its finest texture is never touched by them.
//!
//! Skin is worked on as the light it takes away: a pixel is the logarithm of
//! its light, split into shading, melanin and blood (the idea is Tsumura's,
//! "Image-based skin color and texture analysis", 2003; the sums are ours).
//! The same step there looks alike on every skin tone.
use crate::light::{rows, Picture};

/// One number for each cell, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plane { pub w: usize, pub h: usize, pub v: Vec<f32> }

// what is added before the logarithm: black has one too
pub const EPS: f32 = 0.0008;
// how much light each takes of red, green and blue
const SHADE: [f32; 3] = [1.0, 1.0, 1.0];
const BROWN: [f32; 3] = [-0.34, -0.55, -0.80];
const BLOOD: [f32; 3] = [-0.12, -0.78, -0.58];

// from the three's logarithms to shading, melanin and blood
fn split() -> [[f32; 3]; 3] {
    let ([a, d, g], [b, e, h], [c, f, i]) = (SHADE, BROWN, BLOOD);
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [[(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
     [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
     [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det]]
}
/// Light as shading, melanin and blood.
pub fn apart(px: [f32; 3]) -> [f32; 3] {
    let m = split();
    let l = px.map(|v| (v.max(0.0) + EPS).ln());
    [0, 1, 2].map(|i| m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2])
}
/// And how the three's logarithms change with them.
#[inline(always)]
pub fn together(t: [f32; 3]) -> [f32; 3] { [0, 1, 2].map(|i| t[0] * SHADE[i] + t[1] * BROWN[i] + t[2] * BLOOD[i]) }
/// How bright it looks, as a logarithm.
#[inline(always)]
pub fn bright(t: [f32; 3]) -> f32 { let l = together(t); 0.263 * l[0] + 0.678 * l[1] + 0.059 * l[2] }

pub fn rise(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

// a running mean over r cells to each side, along each row, the edge's value
// going on past it
fn along(v: &mut [f32], w: usize, r: usize) {
    rows(v, w, |_, part| {
        let mut line = vec![0.0; w];
        for row in part.chunks_exact_mut(w) {
            line.copy_from_slice(row);
            let at = |i: isize| line[i.clamp(0, w as isize - 1) as usize];
            let (n, r) = ((2 * r + 1) as f32, r as isize);
            let mut sum: f32 = (-r..=r).map(at).sum();
            for (i, o) in row.iter_mut().enumerate() { *o = sum / n; sum += at(i as isize + r + 1) - at(i as isize - r); }
        }
    });
}
fn turned(v: &[f32], w: usize) -> Vec<f32> {
    let h = v.len() / w;
    let mut out = vec![0.0; v.len()];
    rows(&mut out, h, |x0, part| {
        // (in squares: a whole column would leave the cache at each step)
        for y0 in (0..h).step_by(32) { for (x, row) in part.chunks_exact_mut(h).enumerate() { for y in y0..(y0 + 32).min(h) { row[y] = v[y * w + x0 + x]; } } }
    });
    out
}

impl Plane {
    pub fn new(w: usize, h: usize) -> Self { Self { w, h, v: vec![0.0; w * h] } }
    pub fn with(&self, other: &Plane, f: impl Fn(f32, f32) -> f32) -> Plane { Plane { w: self.w, h: self.h, v: self.v.iter().zip(&other.v).map(|(a, b)| f(*a, *b)).collect() } }
    pub fn each(&self, f: impl Fn(f32) -> f32) -> Plane { Plane { w: self.w, h: self.h, v: self.v.iter().map(|a| f(*a)).collect() } }
    /// Its square root: a blur of nothing can be a hair under it, as numbers are rounded.
    pub fn root(&self) -> Plane { self.each(|v| v.max(0.0).sqrt()) }
    /// Blurred as by a bell of that width (its deviation, in cells).
    pub fn blur(&self, cells: f32) -> Plane {
        // a wide one needs no fine cells
        let less = (cells / 2.0) as usize;
        if less > 1 && self.w > 4 * less && self.h > 4 * less {
            // going to fewer cells and back blurs a little by itself
            let (n, by_itself) = (less as f32, (3.0 * (less * less) as f32 - 1.0) / 12.0);
            return self.fewer(less).blur((cells * cells - by_itself).sqrt() / n).more(less, self.w, self.h);
        }
        // three running means make a bell, some one wider than the others so
        // that together they are as wide as asked: each adds r (r + 1) / 3
        let wanted = 3.0 * cells * cells;
        let low = ((((4.0 * cells * cells + 1.0).sqrt() - 1.0) / 2.0).max(0.0)) as usize;
        let adds = |r: usize| (r * (r + 1)) as f32;
        let wider = ((wanted - 3.0 * adds(low)) / (adds(low + 1) - adds(low))).round().clamp(0.0, 3.0) as usize;
        let reach = [0, 1, 2].map(|i| low + usize::from(i < wider));
        if reach[0] == 0 || self.v.is_empty() { return self.clone(); }
        let mut v = self.v.clone();
        for r in reach { if r > 0 { along(&mut v, self.w, r); } }
        let mut t = turned(&v, self.w);
        for r in reach { if r > 0 { along(&mut t, self.h, r); } }
        Plane { w: self.w, h: self.h, v: turned(&t, self.h) }
    }
    // the mean of each square of `n` cells, and back between them
    fn fewer(&self, n: usize) -> Plane {
        let (w, h) = (self.w.div_ceil(n), self.h.div_ceil(n));
        let mut out = Plane::new(w, h);
        rows(&mut out.v, w, |y0, part| for (j, row) in part.chunks_exact_mut(w).enumerate() {
            let lines = (y0 + j) * n..((y0 + j + 1) * n).min(self.h);
            let high = lines.len() as f32;
            for y in lines { for (o, c) in row.iter_mut().zip(self.v[y * self.w..][..self.w].chunks(n)) { *o += c.iter().sum::<f32>() / (c.len() as f32 * high); } }
        });
        out
    }
    fn more(&self, n: usize, w: usize, h: usize) -> Plane {
        let mut out = Plane::new(w, h);
        let mid = (n as f32 - 1.0) / 2.0;
        let of = |i: usize, most: usize| { let v = ((i as f32 - mid) / n as f32).clamp(0.0, most as f32 - 1.0); let a = (v as usize).min(most.saturating_sub(2)); (a, v - a as f32) };
        let xs: Vec<(usize, f32)> = (0..w).map(|x| of(x, self.w)).collect();
        rows(&mut out.v, w, |y0, part| {
            let mut line = vec![0.0; self.w];
            for (j, row) in part.chunks_exact_mut(w).enumerate() {
                let (b, f) = of(y0 + j, self.h);
                for ((l, a), c) in line.iter_mut().zip(&self.v[b * self.w..]).zip(&self.v[(b + 1).min(self.h - 1) * self.w..]) { *l = a + (c - a) * f; }
                for (o, (a, f)) in row.iter_mut().zip(&xs) { *o = line[*a] + (line[(a + 1).min(self.w - 1)] - line[*a]) * f; }
            }
        });
        out
    }
    /// The same, of what `weight` says counts and nothing beside it.
    pub fn blur_in(&self, weight: &Plane, cells: f32) -> Plane {
        let (a, b) = two(|| self.with(weight, |v, w| v * w).blur(cells), || weight.blur(cells));
        Plane { w: self.w, h: self.h, v: a.v.iter().zip(&b.v).zip(&self.v).map(|((a, b), v)| if *b > 1e-3 { a / b } else { *v }).collect() }
    }
    /// Smoothed over that many cells but for its edges: where it varies by
    /// more than `edge` it stays (He's guided filter, by itself).
    pub fn calm(&self, weight: &Plane, cells: f32, edge: f32) -> Plane {
        let (mean, square) = two(|| self.blur_in(weight, cells), || self.each(|v| v * v).blur_in(weight, cells));
        let a = square.with(&mean, |s, m| { let var = (s - m * m).max(0.0); var / (var + edge * edge) });
        let b = mean.with(&a, |m, a| m * (1.0 - a));
        let (a, b) = two(|| a.blur_in(weight, cells), || b.blur_in(weight, cells));
        Plane { w: self.w, h: self.h, v: a.v.iter().zip(&b.v).zip(&self.v).map(|((a, b), v)| a * v + b).collect() }
    }
    /// Between its cells.
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.0), y.clamp(0.0, self.h as f32 - 1.0));
        let (i, j) = ((x as usize).min(self.w.saturating_sub(2)), (y as usize).min(self.h.saturating_sub(2)));
        let (fx, fy) = (x - i as f32, y - j as f32);
        let (a, b) = (j * self.w + i, (j + 1).min(self.h - 1) * self.w + i);
        let n = usize::from(self.w > 1);
        (self.v[a] * (1.0 - fx) + self.v[a + n] * fx) * (1.0 - fy) + (self.v[b] * (1.0 - fx) + self.v[b + n] * fx) * fy
    }
    /// Filled inside a closed line, its edge soft over about a cell.
    pub fn filled(w: usize, h: usize, line: &[(f32, f32)]) -> Plane {
        let mut out = Plane::new(w, h);
        if line.len() < 3 { return out; }
        const SUB: usize = 4;
        for y in 0..h {
            let row = &mut out.v[y * w..][..w];
            for s in 0..SUB {
                let yy = y as f32 - 0.5 + (s as f32 + 0.5) / SUB as f32;
                let mut cuts: Vec<f32> = line.iter().enumerate().filter_map(|(i, a)| { let b = line[(i + 1) % line.len()]; if (a.1 > yy) != (b.1 > yy) { Some(a.0 + (yy - a.1) * (b.0 - a.0) / (b.1 - a.1)) } else { None } }).collect();
                cuts.sort_by(f32::total_cmp);
                for c in cuts.chunks_exact(2) {
                    let (from, to) = ((c[0] + 0.5).max(0.0), (c[1] + 0.5).min(w as f32));
                    let mut x = from;
                    while x < to { let i = x as usize; let end = ((i + 1) as f32).min(to); row[i.min(w - 1)] += (end - x) / SUB as f32; x = (i + 1) as f32; }
                }
            }
        }
        out
    }
    /// 1 near a line of places, falling to 0 over `r` cells, as a bell.
    pub fn near(w: usize, h: usize, line: &[(f32, f32)], r: f32) -> Plane {
        let mut out = Plane::new(w, h);
        if line.is_empty() || r <= 0.0 { return out; }
        let (lo, hi) = line.iter().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(l, g), p| ((l.0.min(p.0), l.1.min(p.1)), (g.0.max(p.0), g.1.max(p.1))));
        let span = |a: f32, b: f32, n: usize| ((a - 2.5 * r).max(0.0) as usize).min(n)..((b + 2.5 * r + 1.0).max(0.0) as usize).min(n);
        for y in span(lo.1, hi.1, h) { for x in span(lo.0, hi.0, w) { let d = far(line, x as f32, y as f32) / r; out.v[y * w + x] = (-d * d).exp(); } }
        out
    }
}

/// How far a place is from a line of places.
pub fn far(line: &[(f32, f32)], x: f32, y: f32) -> f32 {
    if let [p] = line { return (x - p.0).hypot(y - p.1); }
    line.windows(2).map(|s| {
        let (dx, dy, px, py) = (s[1].0 - s[0].0, s[1].1 - s[0].1, x - s[0].0, y - s[0].1);
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
        (px - dx * t).hypot(py - dy * t)
    }).fold(f32::MAX, f32::min)
}

/// Two things worked out at once.
pub fn two<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B) {
    std::thread::scope(|s| {
        let b = s.spawn(b);
        let a = a();
        (a, b.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    })
}
/// The same for the three planes of a sheet.
pub fn three(f: impl Fn(usize) -> Plane + Sync) -> [Plane; 3] {
    let (a, (b, c)) = two(|| f(0), || two(|| f(1), || f(2)));
    [a, b, c]
}

/// The grid: where its first cell's middle is in the picture, in the
/// picture's pixels, and how many of them a cell is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid { pub x: f32, pub y: f32, pub step: f32, pub w: usize, pub h: usize }

// cells, at most: a crafted face as wide as the photo, and its room
const MOST: f32 = 1_500_000.0;

impl Grid {
    /// Over that part of a picture of that size; nothing where it is not in it.
    pub fn over(size: (u32, u32), lo: (f32, f32), hi: (f32, f32), mut step: f32) -> Option<Grid> {
        let (x0, y0, x1, y1) = (lo.0.max(0.0), lo.1.max(0.0), hi.0.min(size.0 as f32), hi.1.min(size.1 as f32));
        if !(x1 - x0 > 1.0 && y1 - y0 > 1.0 && step > 0.0 && step.is_finite()) { return None; }
        step = step.max(((x1 - x0) * (y1 - y0) / MOST).sqrt());
        Some(Grid { x: x0 + step / 2.0, y: y0 + step / 2.0, step, w: ((x1 - x0) / step).ceil().max(2.0) as usize, h: ((y1 - y0) / step).ceil().max(2.0) as usize })
    }
    /// A place of the picture, in cells.
    #[inline(always)]
    pub fn cell(&self, x: f32, y: f32) -> (f32, f32) { ((x - self.x) / self.step, (y - self.y) / self.step) }
    /// The picture's rows and columns under it.
    pub fn under(&self, p: &Picture) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let r = |from: f32, n: usize, most: u32| { let a = (from - self.step / 2.0).round().max(0.0) as usize; (a.min(most as usize))..(((from + (n as f32 - 0.5) * self.step).round().max(0.0) as usize).min(most as usize)) };
        (r(self.x, self.w, p.width), r(self.y, self.h, p.height))
    }
}

/// A part of a picture on its grid: as it was, and as the tools leave it.
pub struct Sheet { pub grid: Grid, pub was: [Plane; 3], pub now: [Plane; 3] }

// what part each pixel of a line has in each cell
fn parts(from: f32, step: f32, cells: usize, most: usize) -> Vec<(usize, Vec<f32>)> {
    // the cell's width where it is larger than a pixel, else between the two nearest
    let r = step.max(1.0);
    (0..cells).map(|i| {
        let mid = from + i as f32 * step;
        let (a, b) = (((mid - r).floor().max(0.0) as usize).min(most - 1), ((mid + r).ceil().max(1.0) as usize).min(most));
        let b = b.max(a + 1);
        let mut w: Vec<f32> = (a..b).map(|p| (1.0 - (p as f32 + 0.5 - mid).abs() / r).max(0.0)).collect();
        let sum: f32 = w.iter().sum();
        if sum > 1e-6 { w.iter_mut().for_each(|v| *v /= sum); } else { w.fill(0.0); w[0] = 1.0; }
        (a, w)
    }).collect()
}

impl Sheet {
    pub fn of(p: &Picture, grid: Grid) -> Sheet {
        let pw = p.width as usize;
        let (px, py) = (parts(grid.x, grid.step, grid.w, pw), parts(grid.y, grid.step, grid.h, p.height as usize));
        let mut out = vec![[0f32; 3]; grid.w * grid.h];
        rows(&mut out, grid.w, |y0, part| {
            let mut line = vec![[0f32; 3]; pw];
            let (from, to) = (px[0].0, px[grid.w - 1].0 + px[grid.w - 1].1.len());
            for (j, row) in part.chunks_exact_mut(grid.w).enumerate() {
                let (first, ws) = &py[y0 + j];
                line[from..to].fill([0.0; 3]);
                for (k, w) in ws.iter().enumerate() { for (o, v) in line[from..to].iter_mut().zip(&p.px[(first + k) * pw + from..]) { for c in 0..3 { o[c] += v[c] * w; } } }
                for (o, (first, ws)) in row.iter_mut().zip(&px) { let mut s = [0f32; 3]; for (v, w) in line[*first..].iter().zip(ws) { for c in 0..3 { s[c] += v[c] * w; } } *o = apart(s); }
            }
        });
        let was = three(|c| Plane { w: grid.w, h: grid.h, v: out.iter().map(|o| o[c]).collect() });
        Sheet { grid, now: was.clone(), was }
    }
    pub fn now_at(&self, i: usize) -> [f32; 3] { [self.now[0].v[i], self.now[1].v[i], self.now[2].v[i]] }
    /// How bright each cell looks.
    pub fn brightness(&self) -> Plane { let [a, b, c] = &self.now; Plane { w: a.w, h: a.h, v: (0..a.v.len()).map(|i| bright([a.v[i], b.v[i], c.v[i]])).collect() } }

    /// What was changed, onto the picture's pixels. `fine` says, for a place
    /// in cells, how much of its own finest texture a pixel keeps or gains
    /// (1: as it is), and where else it is taken from, in cells, and how much.
    pub fn onto(&self, p: &mut Picture, keep: impl Fn(f32, f32) -> f32 + Sync, fine: Option<&Fine>) {
        let (w, g) = (p.width as usize, self.grid);
        let (cols, lines) = g.under(p);
        if cols.is_empty() || lines.is_empty() { return; }
        // the change itself, as the three colours' logarithms
        let mut change = vec![[0f32; 3]; g.w * g.h];
        for (i, c) in change.iter_mut().enumerate() { *c = together([0, 1, 2].map(|k| self.now[k].v[i] - self.was[k].v[i])); }
        let still: Vec<bool> = change.iter().map(|c| c.iter().all(|v| v.abs() < 1e-5)).collect();
        let copy = fine.filter(|f| !f.moved.is_empty()).map(|_| p.px[lines.start * w..lines.end * w].to_vec());
        let top = lines.start;
        let was_at = |x: f32, y: f32| together([self.was[0].at(x, y), self.was[1].at(x, y), self.was[2].at(x, y)]);
        rows(&mut p.px[lines.start * w..lines.end * w], w, |y0, part| for (j, row) in part.chunks_exact_mut(w).enumerate() {
            let y = top + y0 + j;
            for x in cols.clone() {
                let (cx, cy) = g.cell(x as f32 + 0.5, y as f32 + 0.5);
                let (fx, fy) = (cx.clamp(0.0, (g.w - 1) as f32), cy.clamp(0.0, (g.h - 1) as f32));
                let (i, k) = ((fx as usize).min(g.w - 2), (fy as usize).min(g.h - 2));
                let (fx, fy) = (fx - i as f32, fy - k as f32);
                let at = k * g.w + i;
                let four = [at, at + 1, at + g.w, at + g.w + 1];
                let gain = fine.and_then(|f| f.gain.as_ref()).map_or(0.0, |p| p.at(cx, cy));
                let moved = fine.map_or((0.0, (0.0, 0.0)), |f| f.at(cx, cy));
                if four.iter().all(|&i| still[i]) && gain == 0.0 && moved.0 == 0.0 { continue; }
                let ws = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
                let mut d = [0f32; 3];
                for (i, w) in four.iter().zip(ws) { for c in 0..3 { d[c] += change[*i][c] * w; } }
                let px = &mut row[x];
                if gain != 0.0 || moved.0 > 0.0 {
                    let was = was_at(cx, cy);
                    let own = [0, 1, 2].map(|c| (px[c].max(0.0) + EPS).ln() - was[c]);
                    if moved.0 > 0.0 {
                        let (ox, oy) = ((x as f32 + moved.1 .0 * g.step).round(), (y as f32 + moved.1 .1 * g.step).round());
                        let other = copy.as_ref().filter(|_| ox >= 0.0 && ox < w as f32 && oy >= top as f32 && oy < lines.end as f32).map(|c| {
                            let q = c[(oy as usize - top) * w + ox as usize];
                            let (qx, qy) = g.cell(ox + 0.5, oy + 0.5);
                            let was = was_at(qx, qy);
                            [0, 1, 2].map(|c| (q[c].max(0.0) + EPS).ln() - was[c])
                        }).unwrap_or([0.0; 3]);
                        for c in 0..3 { d[c] += (other[c] - own[c]) * moved.0; }
                    }
                    // the texture's brightness, not its colour: no coloured grain
                    let much = (own[0] * 0.263 + own[1] * 0.678 + own[2] * 0.059).clamp(-0.25, 0.25);
                    for v in &mut d { *v += much * gain; }
                }
                let k = keep(x as f32 + 0.5, y as f32 + 0.5);
                for c in 0..3 { px[c] = (px[c] + EPS) * (d[c] * k).exp() - EPS; }
            }
        });
    }
}

/// What becomes of the finest texture: more or less of it, and places whose
/// own is put in its stead by that of a place beside them.
#[derive(Default)]
pub struct Fine { pub gain: Option<Plane>, pub moved: Vec<Moved> }
/// A round place in cells, how wholly, and how far away what it takes is.
#[derive(Clone, Copy, Debug)]
pub struct Moved { pub x: f32, pub y: f32, pub r: f32, pub much: f32, pub by: (f32, f32) }
impl Fine {
    #[inline]
    fn at(&self, x: f32, y: f32) -> (f32, (f32, f32)) {
        for m in &self.moved {
            let (dx, dy) = (x - m.x, y - m.y);
            if dx.abs() < m.r && dy.abs() < m.r { let d = dx.hypot(dy) / m.r; if d < 1.0 { return (m.much * rise(1.0, 0.7, d), m.by); } }
        }
        (0.0, (0.0, 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apart_and_together_are_one_another_s_opposite() {
        for p in [[0.8, 0.5, 0.3], [0.05, 0.03, 0.02], [0.0, 1.0, 0.2]] {
            let l = together(apart(p));
            for c in 0..3 { assert!((l[c].exp() - EPS - p[c]).abs() < 1e-4, "{p:?} {l:?}"); }
        }
    }

    #[test]
    fn the_root_of_a_blur_is_a_number_everywhere() {
        // some lines of it, and nothing in the rest
        let p = Plane { w: 200, h: 9, v: (0..1800).map(|i| if i % 200 < 40 { (i as f32 * 0.37).sin().powi(2) } else { 0.0 }).collect() };
        let soft = p.blur(1.5);
        assert!(soft.v.iter().any(|v| *v < 0.0), "the way it blurs leaves nothing under 0: is the guard still needed?");
        assert!(soft.root().v.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_blur_keeps_the_mean_and_counts_only_what_it_is_told() {
        let mut p = Plane::new(61, 47);
        p.v[20 * 61 + 30] = 100.0;
        let b = p.blur(4.0);
        assert!((b.v.iter().sum::<f32>() - 100.0).abs() < 0.5);
        for cells in [1.5, 2.0, 3.0, 5.0f32] {
            let b = p.blur(cells);
            let dev = (b.v.iter().enumerate().map(|(i, v)| { let d = (i % 61) as f32 - 30.0; v * d * d }).sum::<f32>() / 100.0).sqrt();
            assert!((dev / cells - 1.0).abs() < 0.12, "{cells}: {dev}");
        }
        let dev = (b.v.iter().enumerate().map(|(i, v)| { let d = (i % 61) as f32 - 30.0; v * d * d }).sum::<f32>() / 100.0).sqrt();
        assert!((dev - 4.0).abs() < 0.5, "{dev}");
        let weight = Plane { w: 61, h: 47, v: (0..61 * 47).map(|i| if i % 61 < 29 { 1.0 } else { 0.0 }).collect() };
        assert!(p.blur_in(&weight, 4.0).v[20 * 61 + 28].abs() < 1e-3, "what lies beside comes in");
    }

    // nothing changed: every pixel as it was, to the last bit
    #[test]
    fn a_sheet_laid_back_unchanged_changes_nothing() {
        let p = Picture { width: 90, height: 70, px: (0..6300).map(|i| [(i % 7) as f32 / 7.0, (i % 11) as f32 / 9.0, -0.01]).collect() };
        for step in [0.4, 1.0, 3.7] {
            let s = Sheet::of(&p, Grid::over((90, 70), (10.0, 10.0), (80.0, 60.0), step).unwrap());
            let mut q = p.clone();
            s.onto(&mut q, |_, _| 1.0, None);
            assert_eq!(p, q);
        }
        assert!(Grid::over((90, 70), (100.0, 0.0), (200.0, 50.0), 1.0).is_none() && Grid::over((90, 70), (0.0, 0.0), (50.0, 50.0), f32::NAN).is_none());
    }
}
