//! What is behind the subject: blurred as a lens would, or another in its
//! place; and the subject by itself. All in linear light.
//!
//! How far away a place is, is worked out from where the subject stands: on
//! level ground the blur grows evenly from its feet up to the horizon, and is
//! the same above it. Where the feet are not in the photo all of it is far.
use commonty_photos_select::{Mask, Why};

type Px = [f32; 3];

pub enum Behind<'a> {
    /// 0 to 1: how wide the lens is open
    Blur(f32),
    Colour(Px),
    /// another picture, its width and height; it covers the whole photo
    Photo(u32, u32, &'a [Px]),
}

/// The widest a point far away is spread at 1, in parts of the longer side.
const WIDEST: f32 = 0.025;
/// Radii that are worked out, in parts of the widest; those between are mixed.
const STEPS: [f32; 4] = [0.125, 0.25, 0.5, 1.0];
/// A level is worked out so small that its radius is about this many pixels.
const FINE: f32 = 7.0;

// colour times how much it counts, and how much it counts
struct Level { w: usize, h: usize, px: Vec<[f32; 4]> }

fn rows<T: Send>(out: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let h = out.len() / w.max(1);
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let each = h.div_ceil(n).max(1);
    std::thread::scope(|s| for (i, part) in out.chunks_mut(each * w).enumerate() {
        let f = &f;
        s.spawn(move || for (y, row) in part.chunks_mut(w).enumerate() { f(i * each + y, row); });
    });
}

impl Level {
    // what is behind alone, `by` pixels to one: the subject counts for nothing,
    // so none of it is smeared round it. Or the subject alone
    fn of(px: &[Px], stays: &[f32], w: usize, by: usize, behind: bool) -> Level {
        let h = px.len() / w;
        let (lw, lh) = (w.div_ceil(by), h.div_ceil(by));
        let mut out = vec![[0f32; 4]; lw * lh];
        rows(&mut out, lw, |ly, row| {
            for y in ly * by..((ly + 1) * by).min(h) {
                for x in 0..w {
                    // a place of both counts only where no other is near
                    let a = if behind { stays[y * w + x] } else { 1.0 - stays[y * w + x] };
                    let much = if a < 0.01 { 1.0 } else { 0.002 * (1.0 - a).powi(3) };
                    let (o, p) = (&mut row[x / by], px[y * w + x]);
                    for k in 0..3 { o[k] += p[k] * much; }
                    o[3] += much;
                }
            }
            // parts of a cell past the photo's edge count as little as they are
            for o in row { for v in o { *v /= (by * by) as f32; } }
        });
        Level { w: lw, h: lh, px: out }
    }

    // each place the mean of a disc round it, as an open lens draws a point
    fn spread(&self, r: f32) -> Level {
        let (w, h) = (self.w, self.h);
        let mut sums = vec![[0f64; 4]; (w + 1) * h];
        rows(&mut sums, w + 1, |y, row| for x in 0..w { for k in 0..4 { row[x + 1][k] = row[x][k] + f64::from(self.px[y * w + x][k]); } });
        // up to a place between two pixels
        let upto = |y: usize, x: f32| -> [f64; 4] {
            let x = x.clamp(0.0, w as f32);
            let (i, part) = ((x as usize).min(w - 1), f64::from(x - (x as usize).min(w - 1) as f32));
            let (a, b) = (&sums[y * (w + 1) + i], &sums[y * (w + 1) + i + 1]);
            [0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * part)
        };
        let reach = r.floor() as i64;
        let half: Vec<f32> = (-reach..=reach).map(|d| (r * r - (d * d) as f32).max(0.0).sqrt() + 0.5).collect();
        let mut out = vec![[0f32; 4]; w * h];
        rows(&mut out, w, |y, row| for (x, o) in row.iter_mut().enumerate() {
            let mut all = [0f64; 4];
            for (d, half) in (-reach..=reach).zip(&half) {
                let at = y as i64 + d;
                if at < 0 || at >= h as i64 { continue; }
                let (a, b) = (upto(at as usize, x as f32 + 0.5 - half), upto(at as usize, x as f32 + 0.5 + half));
                for k in 0..4 { all[k] += b[k] - a[k]; }
            }
            *o = all.map(|v| v as f32);
        });
        Level { w, h, px: out }
    }

    // the colour at a place of the whole picture, each from 0 to 1
    fn at(&self, x: f32, y: f32) -> Option<Px> {
        let (x, y) = ((x * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0), (y * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        let v = [0, 1, 2, 3].map(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy);
        (v[3] > 1e-4).then(|| [v[0] / v[3], v[1] / v[3], v[2] / v[3]])
    }
}

// how far behind (or in front of) the subject a row is, 0 to 1
fn far(subject: &Mask) -> impl Fn(f32) -> f32 {
    let (_, h) = subject.size();
    let (top, foot) = subject.bounds().map_or((0.0, 1.0), |(_, y, _, bh)| (y as f32 / h as f32, (y + bh) as f32 / h as f32));
    let stands = foot < 0.98;
    // the horizon is at the height of the eyes of who took it: near the head of
    // one who stands, and never far below the middle
    let horizon = top.max(0.3).min(foot - 0.12).max(0.0);
    move |y| if stands { ((foot - y.max(horizon)).abs() / (foot - horizon).max(0.05)).min(1.0) } else { 1.0 }
}

fn cover(subject: &Mask, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    rows(&mut out, w, |y, row| for (x, v) in row.iter_mut().enumerate() { *v = subject.at((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32); });
    out
}

/// What is mixed at the subject's edge: what lies close behind it, and its own
/// colour close by. From them the edge's own colour is made, as Forte's blur
/// fusion has it (2021, written here from the paper).
struct Edge { behind: Level, own: Level }
impl Edge {
    fn of(px: &[Px], stays: &[f32], w: usize) -> Edge {
        let r = NEAR * w.max(px.len() / w) as f32;
        let by = ((r / FINE) as usize).max(1);
        let level = |behind| Level::of(px, stays, w, by, behind).spread((r / by as f32).max(0.5));
        Edge { behind: level(true), own: level(false) }
    }
    fn own(&self, p: Px, a: f32, x: f32, y: f32) -> Px {
        if a > 0.995 { return p; }
        let own = self.own.at(x, y).unwrap_or(p);
        let behind = self.behind.at(x, y).unwrap_or(p);
        [0, 1, 2].map(|k| (own[k] + a * (p[k] - a * own[k] - (1.0 - a) * behind[k])).max(p[k].min(0.0)))
    }
}
// further than an edge is softened
const NEAR: f32 = 0.012;

/// Changes what is behind `subject` in a picture `w` wide.
pub fn behind(px: &mut [Px], w: u32, subject: &Mask, with: &Behind) -> Result<(), Why> {
    let w = w as usize;
    if w == 0 || px.is_empty() || px.len() % w != 0 { return Err(Why::Bad("picture")); }
    let h = px.len() / w;
    if let Behind::Blur(b) = with { if !(0.0..=1.0).contains(b) { return Err(Why::Bad("blur")); } }
    if let Behind::Photo(pw, ph, p) = with { if p.is_empty() || p.len() != *pw as usize * *ph as usize { return Err(Why::Bad("picture")); } }
    let stays = cover(subject, w, h);
    let widest = match with { Behind::Blur(b) => b * WIDEST * w.max(h) as f32, _ => 0.0 };
    if matches!(with, Behind::Blur(_)) && widest < 0.5 { return Ok(()); }
    let level = |r: f32| { let by = ((r / FINE) as usize).max(1); Level::of(px, &stays, w, by, true).spread((r / by as f32).max(0.5)) };
    let edge = Edge::of(px, &stays, w);
    let levels: Vec<Level> = if matches!(with, Behind::Blur(_)) { STEPS.iter().map(|s| level(s * widest)).collect() } else { vec![] };
    let far = far(subject);
    let was = px.to_vec();
    rows(px, w, |y, row| {
        let fy = (y as f32 + 0.5) / h as f32;
        // between which two levels this row is
        let k = far(fy);
        for (x, out) in row.iter_mut().enumerate() {
            let (a, p, fx) = (stays[y * w + x], was[y * w + x], (x as f32 + 0.5) / w as f32);
            if a >= 1.0 { continue; }
            let close = edge.behind.at(fx, fy).unwrap_or(p);
            let new = match with {
                Behind::Colour(c) => *c,
                Behind::Photo(pw, ph, other) => {
                    // as large as covers the photo, its middle in the middle
                    let (pw, ph) = (*pw as f32, *ph as f32);
                    let k = (pw / w as f32).min(ph / h as f32);
                    between(other, pw as usize, pw / 2.0 + (x as f32 + 0.5 - w as f32 / 2.0) * k, ph / 2.0 + (y as f32 + 0.5 - h as f32 / 2.0) * k)
                }
                Behind::Blur(_) => {
                    // where the subject is, what is behind it is not known
                    let sharp = if a < 0.02 { p } else { close };
                    let of = |i: usize| levels[i].at(fx, fy).unwrap_or(close);
                    let i = STEPS.iter().position(|s| k <= *s).unwrap_or(STEPS.len() - 1);
                    let (from, to, lo) = if i == 0 { (sharp, of(0), 0.0) } else { (of(i - 1), of(i), STEPS[i - 1]) };
                    mix(from, to, ((k - lo) / (STEPS[i] - lo)).clamp(0.0, 1.0))
                }
            };
            *out = if a <= 0.0 { new } else { mix(new, edge.own(p, a, fx, fy), a) };
        }
    });
    Ok(())
}

fn mix(a: Px, b: Px, k: f32) -> Px { [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k) }
fn between(px: &[Px], w: usize, x: f32, y: f32) -> Px {
    let h = px.len() / w;
    let (x, y) = ((x - 0.5).clamp(0.0, w as f32 - 1.0), (y - 0.5).clamp(0.0, h as f32 - 1.0));
    let (x0, y0) = (x as usize, y as usize);
    let p = |x: usize, y: usize| px[y.min(h - 1) * w + x.min(w - 1)];
    mix(mix(p(x0, y0), p(x0 + 1, y0), x - x0 as f32), mix(p(x0, y0 + 1), p(x0 + 1, y0 + 1), x - x0 as f32), y - y0 as f32)
}

/// The subject by itself: each pixel's own colour, without what was behind it
/// mixed in, and how much of it there is.
pub fn alone(px: &[Px], w: u32, subject: &Mask) -> Result<Vec<(Px, f32)>, Why> {
    let w = w as usize;
    if w == 0 || px.is_empty() || px.len() % w != 0 { return Err(Why::Bad("picture")); }
    let h = px.len() / w;
    let stays = cover(subject, w, h);
    let edge = Edge::of(px, &stays, w);
    let mut out = vec![([0f32; 3], 0f32); px.len()];
    rows(&mut out, w, |y, row| for (x, o) in row.iter_mut().enumerate() {
        let (p, a) = (px[y * w + x], stays[y * w + x]);
        if a > 0.0 { *o = (edge.own(p, a, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32), a); }
    });
    Ok(out)
}
