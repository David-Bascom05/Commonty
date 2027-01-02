//! Shape (photos.md, Portrait: the spec): a person bent, and what is behind
//! them not. The person is a layer of their own, as far as their outline goes;
//! that layer is moved by a field of small ways, and the photo behind it never:
//! a pixel the person neither was on nor comes to is the same to the bit. Where
//! they were and are no more the background goes on (behind.rs).
use super::before::{Before, Known};
use super::behind::behind;
use super::places::*;
use super::sheet::{rise, Grid, Plane};
use crate::light::{rows, Picture};
use commonty_photos_core::found::Part;
use commonty_photos_core::portrait::One;

/// A way each place goes, from where it is in the photo, in pixels.
pub type Way = Box<dyn Fn(f32, f32) -> (f32, f32) + Sync + Send>;

/// Everything of a person's that bends, added up; the same way for all of them
/// at once, so nothing is drawn twice and grows soft.
#[derive(Default)]
pub struct Field { ways: Vec<Way>, after: Vec<Way> }
impl Field {
    pub fn add(&mut self, w: impl Fn(f32, f32) -> (f32, f32) + Sync + Send + 'static) { self.ways.push(Box::new(w)); }
    /// One that goes by where the others have brought a place.
    pub fn then(&mut self, w: impl Fn(f32, f32) -> (f32, f32) + Sync + Send + 'static) { self.after.push(Box::new(w)); }
    pub fn is_empty(&self) -> bool { self.ways.is_empty() && self.after.is_empty() }
    fn at(&self, x: f32, y: f32) -> (f32, f32) { 
        let all = self.ways.iter().fold((0.0, 0.0), |s, w| { let d = w(x, y); (s.0 + d.0, s.1 + d.1) });
        self.after.iter().fold(all, |s, w| { let d = w(x + s.0, y + s.1); (s.0 + d.0, s.1 + d.1) })
    }
}

/// The field over a grid of its own, turned round: for a place of the new
/// picture, how far from it lies what comes there.
struct Bent { grid: Grid, x: Plane, y: Plane }
impl Bent {
    fn of(field: &Field, grid: Grid, keep: &(impl Fn(f32, f32) -> f32 + Sync), on: &(impl Fn(f32, f32) -> f32 + Sync)) -> Bent {
        let (w, h) = (grid.w, grid.h);
        let place = |i: usize| (grid.x + (i % w) as f32 * grid.step, grid.y + (i / w) as f32 * grid.step);
        // where it goes, each place that is kept or not theirs less
        let mut to = vec![[0f32; 2]; w * h];
        rows(&mut to, w, |y0, part| for (i, o) in part.iter_mut().enumerate() { let (x, y) = place(y0 * w + i); let k = on(x, y) * keep(x, y); if k > 0.0 { let d = field.at(x, y); *o = [d.0 * k, d.1 * k]; } });
        // never folded over: where two places would change their order, all of it is less
        let mut least = 1f32;
        for y in 0..h - 1 { for x in 0..w - 1 {
            let (a, b, c) = (to[y * w + x], to[y * w + x + 1], to[(y + 1) * w + x]);
            let (xx, yx, xy, yy) = ((b[0] - a[0]) / grid.step, (b[1] - a[1]) / grid.step, (c[0] - a[0]) / grid.step, (c[1] - a[1]) / grid.step);
            // the largest part of it that leaves a quarter of the place's size
            let mut t = least;
            while t > 0.05 && (1.0 + t * xx) * (1.0 + t * yy) - t * t * xy * yx < 0.25 { t *= 0.92; }
            least = t;
        } }
        let plane = |k: usize| Plane { w, h, v: to.iter().map(|d| d[k] * least / grid.step).collect() };
        let (dx, dy) = (plane(0), plane(1));
        let mut back = vec![[0f32; 2]; w * h];
        rows(&mut back, w, |y0, part| for (i, o) in part.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32, (y0 + i / w) as f32);
            let mut u = [0f32; 2];
            for _ in 0..14 { let (a, b) = (x + u[0], y + u[1]); u = [-dx.at(a, b), -dy.at(a, b)]; }
            *o = u;
        });
        let plane = |k: usize| Plane { w, h, v: back.iter().map(|d| d[k] * grid.step).collect() };
        Bent { grid, x: plane(0), y: plane(1) }
    }
    #[inline(always)]
    fn from(&self, x: f32, y: f32) -> (f32, f32) { let (a, b) = self.grid.cell(x, y); (self.x.at(a, b), self.y.at(a, b)) }
}

const RIM: f32 = 0.3;

// a place between pixels, sharp (Catmull and Rom)
pub fn between(px: &[[f32; 3]], (w, h): (usize, usize), x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (x - 0.5, y - 0.5);
    let (i, j) = (x.floor(), y.floor());
    let ws = |t: f32| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
    let (a, b) = (ws(x - i), ws(y - j));
    let (mut out, mut lo, mut hi) = ([0f32; 3], [f32::MAX; 3], [f32::MIN; 3]);
    for (k, wy) in b.iter().enumerate() { for (l, wx) in a.iter().enumerate() {
        let p = px[(j as isize + k as isize - 1).clamp(0, h as isize - 1) as usize * w + (i as isize + l as isize - 1).clamp(0, w as isize - 1) as usize];
        for c in 0..3 { out[c] += p[c] * wx * wy; if (1..3).contains(&k) && (1..3).contains(&l) { lo[c] = lo[c].min(p[c]); hi[c] = hi[c].max(p[c]); } }
    } }
    // no rings at an edge
    [0, 1, 2].map(|c| out[c].clamp(lo[c], hi[c]))
}

/// A person's: how much of each cell, the photo for comparing, their colours
/// near each place, and how wide the model's own cells are on this grid.
struct Outline { on: Plane, look: Vec<[f32; 3]>, them: [Plane; 3], cell: f32 }

/// How much of each cell is this person, its edge by the photo's own colours:
/// the model's outline is some pixels wide.
fn outline(p: &Picture, one: &One, grid: Grid, size: (u32, u32)) -> Outline {
    let parts = [Part::Hair, Part::Body, Part::Face, Part::Clothes];
    let mut m = Plane::new(grid.w, grid.h);
    for a in one.found.body.iter().map(|b| &b.round).chain(one.found.face.iter().map(|f| &f.round)) { m = m.with(&part(a, &parts, grid, size), f32::max); }
    // the photo as even steps to the eye
    let s = super::sheet::Sheet::of(p, grid);
    let look: Vec<[f32; 3]> = (0..m.v.len()).map(|i| super::sheet::together(s.now_at(i)).map(|v| (v * 0.5).exp())).collect();
    // how wide the model's own cells are on this grid
    let cell = one.found.face.iter().map(|f| &f.round).chain(one.found.body.iter().map(|b| &b.round)).map(|a| a.half * 2.0 * size.0 as f32 / a.side as f32 / grid.step).fold(0.0, f32::max).clamp(1.0, 12.0);
    // (a cell of the model's has a part of them that its number leaves out)
    let m = m.blur(0.45 * cell);
    let (them, rest) = (m.each(|v| if v > 0.97 { 1.0 } else { 1e-5 }), m.each(|v| if v < 0.03 { 1.0 } else { 1e-5 }));
    let of = |w: &Plane| [0, 1, 2].map(|c| Plane { w: m.w, h: m.h, v: look.iter().map(|l| l[c]).collect() }.blur_in(w, 1.6 * cell));
    let (them, rest) = (of(&them), of(&rest));
    // the photo behind them as it would go on at their edge, so that a line that
    // ends at their hair is not taken for hair
    let band: Vec<bool> = m.v.iter().map(|v| *v > 0.004 && *v < 0.995).collect();
    let free: Vec<bool> = m.v.iter().map(|v| *v <= 0.004).collect();
    let mut wall = look.clone();
    behind(&mut wall, (m.w, m.h), &band, &free, &[]);
    let v = (0..m.v.len()).map(|i| {
        if m.v[i] <= 0.01 || m.v[i] >= 0.99 { return m.v[i].round(); }
        // that, unless the place is like neither: then what is usual round it
        let gone_on = (0..3).map(|c| (wall[i][c] - look[i][c]).powi(2)).sum::<f32>();
        let back = if gone_on < 0.004 { wall[i] } else { [0, 1, 2].map(|c| (wall[i][c] + rest[c].v[i]) / 2.0) };
        let d = [0, 1, 2].map(|c| them[c].v[i] - back[c]);
        let l = d.iter().map(|v| v * v).sum::<f32>();
        let t = ((0..3).map(|c| (look[i][c] - back[c]) * d[c]).sum::<f32>() / l.max(1e-6)).clamp(0.0, 1.0);
        // alike on both sides, or like neither (a door's frame beside a neck):
        // the model's word
        let off = (0..3).map(|c| (look[i][c] - back[c] - t * d[c]).powi(2)).sum::<f32>();
        let sure = rise(0.004, 0.03, l) * rise(0.20, 0.04, off / l.max(1e-6));
        rise(0.08, 0.92, m.v[i] + (t - m.v[i]).clamp(-0.9, 0.9) * sure)
    }).collect();
    // (`look` is half the eye's steps: twice for light)
    Outline { on: Plane { w: m.w, h: m.h, v }, look, them: them.map(|t| t.each(|v| v * v)), cell }
}

/// A part of a photo, from one corner to the other.
type Span = ((f32, f32), (f32, f32));

/// Bends one person by `field` within a part of the photo. `others`: whoever
/// else is in it, who are not copied from.
pub fn bend(p: &mut Picture, one: &One, others: &[One], field: &Field, ((lo, hi), eyes): (Span, f32), keep: &(impl Fn(f32, f32) -> f32 + Sync), mut before: Option<&mut Before>) {
    let size = (p.width, p.height);
    // as fine as an outline needs, and no finer than the photo; a patch of
    // behind.rs is then a tenth of the way between the eyes, or all a whole body leaves
    let step = (((hi.0 - lo.0) * (hi.1 - lo.1)).max(1.0) / 900_000.0).sqrt().max(eyes / 130.0).max(1.0);
    let Some(grid) = Grid::over(size, (lo.0.floor(), lo.1.floor()), hi, step) else { return };
    let Some(net) = Grid::over(size, lo, hi, (eyes / 14.0).max(2.0)) else { return };
    let Outline { on, mut look, them, cell } = outline(p, one, grid, size);
    // what was found ends at the edge of its square, and so does the bending
    let squares: Vec<_> = one.found.body.iter().map(|b| b.round.clone()).chain(one.found.face.iter().map(|f| f.round.clone())).collect();
    let aspect = size.1 as f32 / size.0 as f32;
    let inside = move |x: f32, y: f32| squares.iter().map(|a| { let q = a.within(commonty_photos_core::found::At { x: x / size.0 as f32, y: y / size.1 as f32 }, aspect); let d = q.x.min(1.0 - q.x).min(q.y).min(1.0 - q.y); rise(0.0, 0.08, d) }).fold(0.0, f32::max);
    let bent = Bent::of(field, net, keep, &inside);
    let (w, h) = (grid.w, grid.h);
    let place = |i: usize| (grid.x + (i % w) as f32 * grid.step, grid.y + (i / w) as f32 * grid.step);
    // a way too short to be seen is none: at its end the field grows small slowly,
    // and nothing has to be filled for it
    let least = (eyes * 0.008).max(0.05);
    // where the photo behind them is needed: they were there, and are not wholly now
    let mut hole = vec![false; w * h];
    rows(&mut hole, w, |y0, part| for (i, o) in part.iter_mut().enumerate() {
        let i = y0 * w + i;
        let (x, y) = place(i);
        let u = bent.from(x, y);
        if u.0.hypot(u.1) >= least { let (a, b) = grid.cell(x + u.0, y + u.1); *o = on.v[i] > 0.0 && on.at(a, b) < 1.0 || on.v[i] > 0.0 && on.v[i] < 1.0; }
    });
    // (pixels lie between cells; and what is right beside them has a trace of
    // their hair or skin, so nothing is learnt or copied from there)
    let rim = 2.2f32.max(RIM * cell);
    let wide = on.blur(rim);
    let hole = Plane { w, h, v: hole.iter().map(|v| f32::from(u8::from(*v))).collect() }.blur(rim).with(&wide, |a, b| f32::from(u8::from(a > 0.004 && b > 0.0)));
    let mut free: Vec<bool> = wide.v.iter().map(|v| *v < 0.002).collect();
    for o in others { for a in o.found.body.iter().map(|b| &b.round).chain(o.found.face.iter().map(|f| &f.round)) { let m = part(a, &[Part::Hair, Part::Body, Part::Face, Part::Clothes], grid, size); for (f, v) in free.iter_mut().zip(&m.v) { *f &= *v < 0.1; } } }
    let hole: Vec<bool> = hole.v.iter().map(|v| *v > 0.5).collect();
    let was = p.clone();
    let (pw, whole) = (p.width as usize, (p.width as usize, p.height as usize));
    let (cols, lines) = grid.under(p);
    let cell_of = |x: f32, y: f32| { let (a, b) = grid.cell(x, y); (b.round().clamp(0.0, (h - 1) as f32) as usize) * w + a.round().clamp(0.0, (w - 1) as f32) as usize };
    // in a film: what was seen there, or filled, in the pictures before this one
    let in_grid = |x: usize, y: usize| cols.contains(&x) && lines.contains(&y);
    if let Some(b) = &mut before { b.onto(&was, &|x, y| in_grid(x, y) && free[cell_of(x as f32 + 0.5, y as f32 + 0.5)]); }
    let there: Vec<bool> = (0..w * h).map(|i| hole[i] && before.as_ref().is_some_and(|b| {
        let (x, y) = place(i);
        let (x, y) = ((x - 0.5).max(0.0) as usize, (y - 0.5).max(0.0) as usize);
        (y..y + 2).all(|y| (x..x + 2).all(|x| x < whole.0 && y < whole.1 && b.known(x, y) != Known::No))
    })).collect();
    if let Some(b) = &before { for i in (0..w * h).filter(|i| there[*i]) { let (x, y) = place(i); look[i] = b.at(x, y).map(|v| v.max(0.0).sqrt()); } }
    let missing: Vec<bool> = hole.iter().zip(&there).map(|(h, t)| *h && !t).collect();
    let from = behind(&mut look, (w, h), &missing, &free, &there);
    let kept = before.as_deref();
    let back = |x: f32, y: f32| {
        let i = cell_of(x, y);
        if let Some(b) = kept.filter(|_| there[i]) { return b.at(x, y); }
        if !hole[i] { return between(&was.px, whole, x, y); }
        let (dx, dy) = from[i];
        between(&was.px, whole, x + (dx as f32 * grid.step).round(), y + (dy as f32 * grid.step).round())
    };
    // just beside their outline what still has their colour goes with them
    let left = |x: f32, y: f32, at: [f32; 3], (a, b): (f32, f32)| {
        if wide.at(a, b) <= 0.004 { return at; }
        let under = back(x, y);
        let d = [0, 1, 2].map(|c| them[c].at(a, b) - under[c]);
        let t = (0..3).map(|c| (at[c] - under[c]) * d[c]).sum::<f32>() / d.iter().map(|d| d * d).sum::<f32>().max(1e-4);
        let w = rise(0.06, 0.25, t);
        [0, 1, 2].map(|c| at[c] + (under[c] - at[c]) * w)
    };
    rows(&mut p.px[lines.start * pw..lines.end * pw], pw, |y0, part| for (j, row) in part.chunks_exact_mut(pw).enumerate() {
        for x in cols.clone() {
            let (fx, fy) = (x as f32 + 0.5, (lines.start + y0 + j) as f32 + 0.5);
            let u = bent.from(fx, fy);
            if u.0.hypot(u.1) < least { continue; }
            let (qx, qy) = (fx + u.0, fy + u.1);
            let (a, b) = (grid.cell(qx, qy), grid.cell(fx, fy));
            let (there, here) = (on.at(a.0, a.1), on.at(b.0, b.1));
            // the background, where they neither were nor come to
            if there <= 0.0 && here <= 0.0 { continue; }
            let of = between(&was.px, whole, qx, qy);
            if there >= 1.0 { row[x] = of; continue; }
            // what of that place is theirs, over what is behind this one
            let (under, here) = (back(qx, qy), if here <= 0.0 { left(fx, fy, was.px[(lines.start + y0 + j) * pw + x], b) } else { back(fx, fy) });
            // (their own colour there, within what is theirs near it: behind a soft edge
            // the guess can be wrong, and would leave light specks)
            let (old, near) = (was.px[(lines.start + y0 + j) * pw + x], rise(least, 2.5 * least, u.0.hypot(u.1)) * keep(fx, fy));
            let new = [0, 1, 2].map(|c| {
                let own = them[c].at(a.0, a.1);
                let theirs = ((of[c] - (1.0 - there) * under[c]) / there.max(0.02)).clamp(own.min(of[c]) * 0.7, own.max(of[c]) * 1.3);
                there * theirs + (1.0 - there) * here[c]
            });
            row[x] = [0, 1, 2].map(|c| old[c] + (new[c] - old[c]) * near);
        }
    });
    let new: Vec<(usize, usize, [f32; 3], bool)> = if kept.is_none() { Vec::new() } else { lines.clone().flat_map(|y| cols.clone().map(move |x| (x, y))).filter_map(|(x, y)| { let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5); let i = cell_of(fx, fy); if free[i] { Some((x, y, was.px[y * pw + x], true)) } else { missing[i].then(|| (x, y, back(fx, fy), false)) } }).collect() };
    if let Some(b) = before { for (x, y, p, seen) in new { if seen { b.saw(x, y, p); } else { b.filled(x, y, p); } } }
}
