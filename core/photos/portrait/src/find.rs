//! Finding people in a photo: their faces' points, hair, skin and clothes, and
//! their bodies' points. On the device, by small models (models.rs). What they
//! give are places (photos-core, found.rs); nothing tells one person from another, and
//! nothing stays here after.
use commonty_photos_core::found::{step, Area, At, Body, Face, Found, Person, JOINTS, MOST_PEOPLE, PARTS, POINTS};
use crate::run::Model;

/// The way of finding, kept with what it found.
pub const VERSION: u32 = 1;
/// The longest side of the picture that is looked at; a larger one is made
/// smaller first, so that a preview and the original are given the same.
pub const LOOK: u32 = 2048;

/// A picture as people see it: red, green and blue, 8 bits each.
pub struct Seen<'a> { pub w: usize, pub h: usize, pub rgb: &'a [u8] }

/// Whatever finds people. The tools know only this, so that another way can
/// take the models' place.
pub trait Finder: Send + Sync {
    fn find(&self, picture: &Seen) -> Result<Found, String>;
}

/// The models, read.
pub struct Models { pub faces: Model, pub near: Model, pub points: Model, pub parts: Model, pub bodies: Model, pub joints: Model }

// a square of the picture, in pixels, perhaps turned
#[derive(Clone, Copy, Debug)]
struct Square { x: f32, y: f32, half: f32, turn: f32 }

impl Square {
    // a place in it, 0 to 1, as the picture's pixel
    fn out(&self, u: f32, v: f32) -> (f32, f32) {
        let (s, c) = self.turn.sin_cos();
        let (a, b) = ((u * 2.0 - 1.0) * self.half, (v * 2.0 - 1.0) * self.half);
        (self.x + a * c - b * s, self.y + a * s + b * c)
    }
}

// the picture, and each half the one before, so that a large square is cut
// from about as many pixels as a small one
struct Halves<'a> { pics: Vec<(usize, usize, std::borrow::Cow<'a, [u8]>)>, w: usize, h: usize }

impl<'a> Halves<'a> {
    fn of(s: &'a Seen<'a>) -> Self {
        let mut pics = vec![(s.w, s.h, std::borrow::Cow::Borrowed(s.rgb))];
        while let Some((w, h, px)) = pics.last().filter(|p| p.0.min(p.1) > 64) {
            let (w2, h2, w) = (w / 2, h / 2, *w);
            let mut out = vec![0u8; w2 * h2 * 3];
            for (y, row) in out.chunks_exact_mut(w2 * 3).enumerate() { for (i, o) in row.iter_mut().enumerate() {
                let at = (2 * y * w + 2 * (i / 3)) * 3 + i % 3;
                *o = ((u16::from(px[at]) + u16::from(px[at + 3]) + u16::from(px[at + w * 3]) + u16::from(px[at + w * 3 + 3]) + 2) / 4) as u8;
            } }
            pics.push((w2, h2, out.into()));
        }
        Halves { pics, w: s.w, h: s.h }
    }
    // the square `n` by `n`, black outside the picture; each pixel the mean of those it covers
    fn cut(&self, q: Square, n: usize, low: f32) -> Vec<f32> {
        let px = q.half * 2.0 / n as f32;
        let level = (px.max(1.0).log2() as usize).min(self.pics.len() - 1);
        let (w, h, rgb) = &self.pics[level];
        let less = 1.0 / (1 << level) as f32;
        Seen { w: *w, h: *h, rgb }.cut(Square { x: q.x * less, y: q.y * less, half: q.half * less, turn: q.turn }, n, low)
    }
}

impl Seen<'_> {
    fn sound(&self) -> Result<(), String> {
        if self.w == 0 || self.h == 0 || self.w.max(self.h) > LOOK as usize || self.rgb.len() != self.w * self.h * 3 { return Err("a picture of another size than it says".into()); }
        Ok(())
    }
    fn cut(&self, q: Square, n: usize, low: f32) -> Vec<f32> {
        let px = q.half * 2.0 / n as f32;
        let many = (px.ceil() as usize).clamp(1, 4);
        let mut out = vec![0.0; n * n * 3];
        crate::rows::rows(&mut out, n * 3, n * n * many * many * 12, |j, row| for (i, o) in row.chunks_exact_mut(3).enumerate() {
            let mut sum = [0.0f32; 3];
            for b in 0..many { for a in 0..many {
                let sub = |k: usize| (k as f32 + 0.5) / many as f32;
                let (x, y) = q.out((i as f32 + sub(a)) / n as f32, (j as f32 + sub(b)) / n as f32);
                let (x, y) = (x - 0.5, y - 0.5);
                if x < -0.5 || y < -0.5 || x > self.w as f32 - 0.5 || y > self.h as f32 - 0.5 { continue; }
                let (x0, y0) = (x.max(0.0) as usize, y.max(0.0) as usize);
                let (fx, fy) = ((x - x0 as f32).clamp(0.0, 1.0), (y - y0 as f32).clamp(0.0, 1.0));
                let p = |x: usize, y: usize| &self.rgb[(y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 3..][..3];
                let (q0, q1, q2, q3) = (p(x0, y0), p(x0 + 1, y0), p(x0, y0 + 1), p(x0 + 1, y0 + 1));
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += (f32::from(q0[c]) * (1.0 - fx) + f32::from(q1[c]) * fx) * (1.0 - fy) + (f32::from(q2[c]) * (1.0 - fx) + f32::from(q3[c]) * fx) * fy;
                }
            } }
            let all = (many * many) as f32 * 255.0;
            for (o, s) in o.iter_mut().zip(sum) { *o = low + s / all * (1.0 - low); }
        });
        out
    }
}

// something a detector saw: its box, and points on it, in the picture's pixels
#[derive(Clone, Debug)]
struct Hit { sure: f32, x: f32, y: f32, w: f32, h: f32, points: Vec<(f32, f32)> }

fn sure(x: f32) -> f32 { 1.0 / (1.0 + (-x.clamp(-50.0, 50.0)).exp()) }

// the places a detector's answers are measured from: the middle of each cell,
// `many` to a cell, for each of its grids
fn anchors(size: usize, grids: &[(usize, usize)]) -> Vec<(f32, f32)> {
    grids.iter().flat_map(|&(stride, many)| {
        let n = size / stride;
        (0..n * n).flat_map(move |i| std::iter::repeat_n((((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32), many))
    }).collect()
}

fn hits(net: &Model, pic: &Halves, q: Square, grids: &[(usize, usize)], least: f32) -> Result<Vec<Hit>, String> {
    let n = net.input()[1];
    let out = net.run(&pic.cut(q, n, -1.0))?;
    let [boxes, scores] = &out[..] else { return Err("a detector of another kind".into()) };
    let at = anchors(n, grids);
    let wide = boxes.len() / at.len().max(1);
    if scores.len() != at.len() || wide < 8 { return Err("a detector of another kind".into()); }
    let size = n as f32;
    Ok(scores.iter().zip(boxes.chunks_exact(wide)).zip(&at).filter(|((s, _), _)| sure(**s) >= least).map(|((s, b), a)| {
        let place = |x: f32, y: f32| q.out(x / size + a.0, y / size + a.1);
        let (x, y) = place(b[0], b[1]);
        Hit { sure: sure(*s), x, y, w: b[2] / size * q.half * 2.0, h: b[3] / size * q.half * 2.0, points: b[4..].chunks_exact(2).map(|p| place(p[0], p[1])).collect() }
    }).filter(|h| h.w > 0.0 && h.h > 0.0 && h.w.is_finite() && h.h.is_finite()).collect())
}

fn share(a: &Hit, b: &Hit) -> f32 {
    let one = |p: f32, w: f32, q: f32, v: f32| ((p + w / 2.0).min(q + v / 2.0) - (p - w / 2.0).max(q - v / 2.0)).max(0.0);
    let both = one(a.x, a.w, b.x, b.w) * one(a.y, a.h, b.y, b.h);
    both / (a.w * a.h).min(b.w * b.h)
}

// of those on the same place the surest; its numbers a mean of theirs, by how sure each is
fn single(mut all: Vec<Hit>, same: f32) -> Vec<Hit> {
    all.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    let mut out = Vec::new();
    while let Some(top) = all.first().cloned() {
        let (on, off): (Vec<Hit>, Vec<Hit>) = all.into_iter().partition(|h| share(&top, h) > same);
        all = off;
        // of about the same size only, as a tile's cut-off face is not
        let on: Vec<Hit> = on.into_iter().filter(|h| (0.6..1.6).contains(&(h.w / top.w))).collect();
        let sum: f32 = on.iter().map(|h| h.sure).sum();
        let mean = |f: &dyn Fn(&Hit) -> f32| on.iter().map(|h| f(h) * h.sure).sum::<f32>() / sum;
        out.push(Hit { sure: top.sure, x: mean(&|h| h.x), y: mean(&|h| h.y), w: mean(&|h| h.w), h: mean(&|h| h.h),
            points: (0..top.points.len()).map(|i| (mean(&|h| h.points[i].0), mean(&|h| h.points[i].1))).collect() });
    }
    out
}

const LEFT_EYE: [usize; 2] = [33, 133];
const RIGHT_EYE: [usize; 2] = [362, 263];

// a turn brought to within half a round
fn level(t: f32) -> f32 { t - std::f32::consts::TAU * (t / std::f32::consts::TAU).round() }

// the square a face is looked at in, from its points: upright by its eyes
fn round_face(p: &[(f32, f32)], much: f32) -> Square {
    let eye = |e: [usize; 2]| ((p[e[0]].0 + p[e[1]].0) / 2.0, (p[e[0]].1 + p[e[1]].1) / 2.0);
    let (l, r) = (eye(LEFT_EYE), eye(RIGHT_EYE));
    round_points(&p[..468], level((r.1 - l.1).atan2(r.0 - l.0)), much)
}
fn round_points(p: &[(f32, f32)], turn: f32, much: f32) -> Square {
    let (s, c) = turn.sin_cos();
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for &(x, y) in p {
        let (u, v) = (x * c + y * s, y * c - x * s);
        lo = (lo.0.min(u), lo.1.min(v));
        hi = (hi.0.max(u), hi.1.max(v));
    }
    let (u, v) = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
    Square { x: u * c - v * s, y: u * s + v * c, half: (hi.0 - lo.0).max(hi.1 - lo.1) / 2.0 * much, turn }
}

// points in the picture's pixels; a body's, and how well each is seen
type Points = Vec<(f32, f32)>;
type Joints = (Points, Vec<f32>);

/// Cells to a side of what is kept of the parts round a face, and of a body.
const CELLS: usize = 128;

impl Models {
    // every face's points, in pixels
    fn faces(&self, pic: &Halves) -> Result<Vec<Points>, String> {
        let (w, h) = (pic.w as f32, pic.h as f32);
        let whole = Square { x: w / 2.0, y: h / 2.0, half: w.max(h) / 2.0, turn: 0.0 };
        let (far, close) = (&[(4, 1)][..], &[(8, 2), (16, 6)][..]);
        let mut all = hits(&self.faces, pic, whole, far, 0.5)?;
        all.extend(hits(&self.near, pic, whole, close, 0.5)?);
        // small faces, as in a group: the same over overlapping parts half its size.
        // Smaller than a fortieth of the photo there is too little of a face to work on
        let side = w.max(h) / 2.0;
        let along = |n: f32| { let k = ((n / side - 1.0) / 0.7).ceil().max(0.0) as usize; (0..=k).map(move |i| if k == 0 { n / 2.0 } else { side / 2.0 + (n - side) * i as f32 / k as f32 }) };
        for y in along(h) { for x in along(w) {
            let q = Square { x, y, half: side / 2.0, turn: 0.0 };
            // one cut by the part's edge is another part's, or the whole's
            let inside = |f: &Hit| {
                let cut = |p: f32, r: f32, q: f32, n: f32| (p - r < q - side / 2.0 + 1.0 && q - side / 2.0 > 1.0) || (p + r > q + side / 2.0 - 1.0 && q + side / 2.0 < n - 1.0);
                !cut(f.x, f.w / 2.0, x, w) && !cut(f.y, f.h / 2.0, y, h)
            };
            all.extend(hits(&self.faces, pic, q, far, 0.6)?.into_iter().filter(inside));
        } }
        let mut out: Vec<Points> = Vec::new();
        for f in single(all, 0.4).into_iter().take(MOST_PEOPLE * 2) {
            let (l, r) = (f.points[0], f.points[1]);
            let mut q = Square { x: f.x, y: f.y, half: f.w.max(f.h) * 0.75, turn: level((r.1 - l.1).atan2(r.0 - l.0)) };
            // looked at again in the square its own points give, which is steadier than the detector's
            let mut points = None;
            for _ in 0..3 {
                let n = self.points.input()[1];
                let made = self.points.run(&pic.cut(q, n, 0.0))?;
                if made.len() < 2 || made[0].len() != POINTS * 3 { return Err("a face model of another kind".into()); }
                if made[1].first().is_none_or(|s| sure(*s) < 0.5) { points = None; break; }
                let p: Vec<(f32, f32)> = made[0].chunks_exact(3).map(|p| q.out(p[0] / n as f32, p[1] / n as f32)).collect();
                if p.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { points = None; break; }
                let was = q;
                q = round_face(&p, 1.5);
                points = Some(p);
                if (q.x - was.x).hypot(q.y - was.y) < 0.03 * q.half && (q.half / was.half - 1.0).abs() < 0.04 && level(q.turn - was.turn).abs() < 0.04 { break; }
            }
            let Some(p) = points else { continue };
            // two hits that ended on one face
            let mid = |p: &[(f32, f32)]| { let q = round_points(&p[..468], 0.0, 1.0); (q.x, q.y, q.half) };
            let a = mid(&p);
            if a.2 < 6.0 || out.iter().any(|o| { let b = mid(o); (a.0 - b.0).hypot(a.1 - b.1) < a.2.max(b.2) * 0.6 }) { continue; }
            out.push(p);
            if out.len() == MOST_PEOPLE { break; }
        }
        Ok(out)
    }

    // what the photo is in a square of it, `f` the face there, if one is
    fn parts(&self, pic: &Halves, q: Square, f: Option<&[(f32, f32)]>) -> Result<Area, String> {
        let n = self.parts.input()[1];
        let cut = pic.cut(q, n, 0.0);
        let made = self.parts.run(&cut)?;
        let all = made.first().filter(|m| m.len() == n * n * (PARTS.len() + 1)).ok_or("a model of parts of another kind")?;
        let (many, mut parts) = (n / CELLS, vec![0u8; CELLS * CELLS * PARTS.len()]);
        for j in 0..CELLS { for i in 0..CELLS {
            let mut sum = [0.0f32; 6];
            for b in 0..many { for a in 0..many {
                let v = &all[((j * many + b) * n + i * many + a) * 6..][..6];
                let top = v.iter().copied().fold(f32::MIN, f32::max);
                let e: Vec<f32> = v.iter().map(|x| (x - top).exp()).collect();
                let t: f32 = e.iter().sum();
                for (s, e) in sum.iter_mut().zip(&e) { *s += e / t; }
            } }
            for p in 0..PARTS.len() { parts[(p * CELLS + j) * CELLS + i] = (sum[p + 1] / (many * many) as f32 * 15.0).round().clamp(0.0, 15.0) as u8; }
        } }
        // The model knows dark skin worse than light (its makers' own numbers say
        // so). Where it does not see most of a face that is there, it is not
        // believed at all, and what is skin and hair goes by the face's points and colours
        if let Some(f) = f {
            let inside = own(f, q);
            let sees = inside.iter().enumerate().filter(|(i, &o)| o && parts[CELLS * CELLS * 2 + i] + parts[CELLS * CELLS + i] >= 8).count();
            if sees * 10 < inside.iter().filter(|&&o| o).count() * 6 { parts = by_colour(&cut, n, &inside); }
        }
        Ok(Area { mid: At { x: q.x / pic.w as f32, y: q.y / pic.h as f32 }, half: q.half / pic.w as f32, turn: q.turn, side: CELLS, parts })
    }

    // every body's points in pixels, and how well each is seen
    fn bodies(&self, pic: &Halves) -> Result<Vec<Joints>, String> {
        let (w, h) = (pic.w as f32, pic.h as f32);
        let whole = Square { x: w / 2.0, y: h / 2.0, half: w.max(h) / 2.0, turn: 0.0 };
        let seen = hits(&self.bodies, pic, whole, &[(8, 2), (16, 2), (32, 6)], 0.5)?;
        let n = self.joints.input()[1];
        let mut out: Vec<Joints> = Vec::new();
        for b in single(seen, 0.6).into_iter().take(MOST_PEOPLE) {
            // its middle, and a point as far off as the whole body reaches
            let ask = |m: (f32, f32), e: (f32, f32)| Square { x: m.0, y: m.1, half: (e.0 - m.0).hypot(e.1 - m.1) * 1.25, turn: level((e.1 - m.1).atan2(e.0 - m.0) + std::f32::consts::FRAC_PI_2) };
            let mut q = ask(b.points[0], b.points[1]);
            let mut last = None;
            for _ in 0..2 {
                if !q.half.is_finite() || q.half < 8.0 { last = None; break; }
                let made = self.joints.run(&pic.cut(q, n, 0.0))?;
                if made.len() < 2 || made[0].len() != 195 { return Err("a body model of another kind".into()); }
                if made[1].first().is_none_or(|s| *s < 0.5) { last = None; break; }
                let p: Vec<(f32, f32)> = made[0].chunks_exact(5).map(|p| q.out(p[0] / n as f32, p[1] / n as f32)).collect();
                let s: Vec<f32> = made[0].chunks_exact(5).take(JOINTS).map(|p| sure(p[3]).min(sure(p[4]))).collect();
                if p.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { last = None; break; }
                q = ask(p[33], p[34]);
                last = Some((p[..JOINTS].to_vec(), s));
            }
            let Some(b) = last else { continue };
            let size = |p: &[(f32, f32)]| (p[11].0 - p[24].0).hypot(p[11].1 - p[24].1).max((p[11].0 - p[12].0).hypot(p[11].1 - p[12].1));
            if out.iter().any(|o| (o.0[0].0 - b.0[0].0).hypot(o.0[0].1 - b.0[0].1) < size(&b.0) * 0.25) { continue; }
            out.push(b);
        }
        Ok(out)
    }
}

/// A face's outline, by its points.
pub const OVAL: [usize; 36] = [10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109];

// which cells of a square are within a face's outline
fn own(f: &[(f32, f32)], q: Square) -> Vec<bool> {
    (0..CELLS * CELLS).map(|i| {
        let p = q.out(((i % CELLS) as f32 + 0.5) / CELLS as f32, ((i / CELLS) as f32 + 0.5) / CELLS as f32);
        let mut odd = false;
        for (k, &a) in OVAL.iter().enumerate() {
            let (a, b) = (f[a], f[OVAL[(k + 1) % OVAL.len()]]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 { odd = !odd; }
        }
        odd
    }).collect()
}

// the parts without the model: the face by its outline; the neck what is of the
// skin's colour and grows from under it; hair what grows from above the
// forehead in one colour and ends before the square does, or none
fn by_colour(cut: &[f32], n: usize, inside: &[bool]) -> Vec<u8> {
    let many = n / CELLS;
    let cell: Vec<[f32; 3]> = (0..CELLS * CELLS).map(|i| {
        let mut c = [0.0; 3];
        for k in 0..many * many { for (ch, c) in c.iter_mut().enumerate() { *c += cut[((i / CELLS * many + k / many) * n + i % CELLS * many + k % many) * 3 + ch]; } }
        c.map(|v| v / (many * many) as f32)
    }).collect();
    let middle = |which: &dyn Fn(usize) -> bool| -> Option<[f32; 3]> {
        let all: Vec<[f32; 3]> = (0..cell.len()).filter(|&i| which(i)).map(|i| cell[i]).collect();
        if all.is_empty() { return None; }
        Some([0, 1, 2].map(|c| { let mut v: Vec<f32> = all.iter().map(|p| p[c]).collect(); v.sort_by(f32::total_cmp); v[v.len() / 2] }))
    };
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f32>().sqrt();
    // where `from` reaches over cells like `colour` that `may` be it
    let grown = |from: Vec<usize>, colour: [f32; 3], like: f32, may: &dyn Fn(usize) -> bool| -> Vec<bool> {
        let mut out = vec![false; cell.len()];
        let mut next = from;
        while let Some(i) = next.pop() {
            if out[i] || !may(i) || far(cell[i], colour) > like { continue; }
            out[i] = true;
            if i % CELLS > 0 { next.push(i - 1); }
            if i % CELLS + 1 < CELLS { next.push(i + 1); }
            if i >= CELLS { next.push(i - CELLS); }
            if i + CELLS < out.len() { next.push(i + CELLS); }
        }
        out
    };
    let mut parts = vec![0u8; cell.len() * PARTS.len()];
    let (top, foot) = match (inside.iter().position(|&o| o), inside.iter().rposition(|&o| o)) { (Some(a), Some(b)) => (a / CELLS, b / CELLS), _ => return parts };
    let high = foot - top + 1;
    for (i, _) in inside.iter().enumerate().filter(|(_, &o)| o) { parts[2 * cell.len() + i] = 15; }
    let column = |y: usize| (0..CELLS).filter(|x| (x.abs_diff(CELLS / 2)) < high / 5).map(move |x| y * CELLS + x).collect::<Vec<_>>();
    let Some(skin) = middle(&|i| inside[i]) else { return parts };
    if foot + 2 < CELLS {
        for (i, _) in grown(column(foot + 2), skin, 0.16, &|i| !inside[i] && i / CELLS > foot - high / 5).iter().enumerate().filter(|(_, &o)| o) { parts[cell.len() + i] = 15; }
    }
    if let Some(above) = top.checked_sub(high / 8).filter(|&y| y > 2) {
        let seeds = column(above);
        if let Some(hair) = middle(&|i| seeds.contains(&i)).filter(|&h| far(h, skin) > 0.05) {
            let all = grown(seeds, hair, 0.11, &|i| !inside[i] && parts[cell.len() + i] == 0);
            // what reaches the square's edge above or beside the face is what is behind it
            let ends = (0..foot * CELLS).all(|i| !all[i] || i >= CELLS && i % CELLS > 0 && i % CELLS + 1 < CELLS);
            if ends { for (i, _) in all.iter().enumerate().filter(|(_, &o)| o) { parts[i] = 15; } }
        }
    }
    parts
}

impl Finder for Models {
    fn find(&self, pic: &Seen) -> Result<Found, String> {
        pic.sound()?;
        let pic = &Halves::of(pic);
        let faces = self.faces(pic)?;
        let mut bodies: Vec<Option<Joints>> = self.bodies(pic)?.into_iter().map(Some).collect();
        let place = |p: &[(f32, f32)]| p.iter().map(|p| At { x: step(p.0 / pic.w as f32), y: step(p.1 / pic.h as f32) }).collect::<Vec<_>>();
        let body = |(p, seen): Joints, face: Option<&[(f32, f32)]>| -> Result<Body, String> {
            let inside: Vec<(f32, f32)> = p.iter().copied().filter(|p| p.0 > 0.0 && p.1 > 0.0 && p.0 < pic.w as f32 && p.1 < pic.h as f32).collect();
            let q = round_points(if inside.len() > 4 { &inside } else { &p }, 0.0, 1.35);
            Ok(Body { at: place(&p), seen: seen.iter().map(|s| (s * 100.0).round() / 100.0).collect(), round: self.parts(pic, q, face)? })
        };
        let mut people = Vec::new();
        for f in faces {
            // the hair's room too, above and beside
            let own = round_points(&f[..468], 0.0, 1.0);
            let round = self.parts(pic, round_face(&f, 2.2), Some(&f))?;
            let far = |b: &Option<Joints>| b.as_ref().map_or(f32::MAX, |b| (b.0[0].0 - f[1].0).hypot(b.0[0].1 - f[1].1));
            let near = (0..bodies.len()).min_by(|&a, &b| far(&bodies[a]).total_cmp(&far(&bodies[b]))).filter(|&i| far(&bodies[i]) < own.half);
            let body = match near.and_then(|i| bodies[i].take()) { Some(b) => Some(body(b, Some(&f))?), None => None };
            people.push(Person { face: Some(Face { at: place(&f), round }), body });
        }
        // somebody seen from behind has a body and no face
        for b in bodies.into_iter().flatten() { people.push(Person { face: None, body: Some(body(b, None)?) }); }
        let left = |p: &Person| p.face.as_ref().map(|f| f.at[1].x).or(p.body.as_ref().map(|b| b.at[0].x)).unwrap_or(0.0);
        people.sort_by(|a, b| left(a).total_cmp(&left(b)));
        people.truncate(MOST_PEOPLE);
        Ok(Found { v: VERSION, people })
    }
}
