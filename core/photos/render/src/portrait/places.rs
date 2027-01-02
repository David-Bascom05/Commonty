//! Where the parts of a face are on a sheet, from its points (photos-core,
//! `Face`), and what of it is skin. Sizes are said in the distance between
//! the eyes, so they are the same of a near face and a far one.
//!
//! What is skin is never left to the model alone: it does worse on dark skin
//! (docs/internal/photos-portrait-models.md). The points say where the face
//! is, and the face's own colours what of it is skin.
use super::sheet::{rise, together, Grid, Plane, Sheet};
use commonty_photos_core::found::{Area, At, Face, Part, Person};

// the points of MediaPipe's face mesh: an outline, or a line along something.
// Where there are two, the one on the left of an upright photo is first
pub const OVAL: [usize; 36] = [10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109];
pub const EYES: [[usize; 16]; 2] = [[33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246], [263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466]];
pub const BROWS: [[usize; 10]; 2] = [[70, 63, 105, 66, 107, 55, 65, 52, 53, 46], [300, 293, 334, 296, 336, 285, 295, 282, 283, 276]];
pub const LIPS: [usize; 20] = [61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185];
pub const MOUTH: [usize; 20] = [78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191];
/// The middle of each iris; the four round it follow.
pub const IRIS: [usize; 2] = [468, 473];
pub const FOREHEAD: [usize; 20] = [54, 103, 67, 109, 10, 338, 297, 332, 284, 300, 293, 334, 296, 336, 9, 107, 66, 105, 63, 70];
pub const UNDER: [[usize; 17]; 2] = [[33, 7, 163, 144, 145, 153, 154, 155, 133, 244, 128, 121, 120, 119, 118, 117, 111], [263, 249, 390, 373, 374, 380, 381, 382, 362, 464, 357, 350, 349, 348, 347, 346, 340]];
pub const FOLDS: [[usize; 5]; 2] = [[129, 203, 206, 216, 212], [358, 423, 426, 436, 432]];

/// A face in the picture's pixels.
pub struct Head { pub at: Vec<(f32, f32)>, pub eyes: f32 }

impl Head {
    /// Nothing for one too small to work on.
    pub fn of(f: &Face, size: (u32, u32)) -> Option<Head> {
        let at: Vec<(f32, f32)> = f.at.iter().map(|p| (p.x * size.0 as f32, p.y * size.1 as f32)).collect();
        let far = |a: usize, b: usize| (at[a].0 - at[b].0).hypot(at[a].1 - at[b].1);
        // from the side the eyes come together, and its height does not
        let eyes = far(IRIS[0], IRIS[1]).max(0.33 * far(10, 152));
        (eyes >= 6.0).then_some(Head { at, eyes })
    }
    /// The face with room round it, in eyes' distances: to the sides, up, down.
    pub fn room(&self, side: f32, up: f32, down: f32) -> ((f32, f32), (f32, f32)) {
        let (lo, hi) = self.at.iter().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(l, g), p| ((l.0.min(p.0), l.1.min(p.1)), (g.0.max(p.0), g.1.max(p.1))));
        // whichever way it is turned, the same room round it that way
        let d = self.down();
        let way = |x: f32, y: f32| { let (a, b) = (d.0 * y + d.1 * x, d.1 * y - d.0 * x); (a * self.eyes, b * self.eyes) };
        [(-side, -up), (side, -up), (-side, down), (side, down)].iter().fold((lo, hi), |(l, g), c| { let (x, y) = way(c.0, c.1); ((l.0.min(lo.0 + x), l.1.min(lo.1 + y)), (g.0.max(hi.0 + x), g.1.max(hi.1 + y))) })
    }
    /// The way from the forehead to the chin, of length 1.
    pub fn down(&self) -> (f32, f32) { let (a, b) = (self.at[10], self.at[152]); let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3); ((b.0 - a.0) / l, (b.1 - a.1) / l) }
}

/// A face on a sheet.
pub struct Places { pub at: Vec<(f32, f32)>, /** the eyes' distance, in cells */ pub e: f32, pub w: usize, pub h: usize, pub down: (f32, f32) }

impl Places {
    pub fn of(h: &Head, g: Grid) -> Places { Places { at: h.at.iter().map(|p| g.cell(p.0, p.1)).collect(), e: h.eyes / g.step, w: g.w, h: g.h, down: h.down() } }
    pub fn line(&self, ids: &[usize]) -> Vec<(f32, f32)> { ids.iter().map(|&i| self.at[i]).collect() }
    pub fn filled(&self, ids: &[usize]) -> Plane { Plane::filled(self.w, self.h, &self.line(ids)) }
    /// A bell along a line of points, `r` in eyes' distances.
    pub fn near(&self, ids: &[usize], r: f32) -> Plane { Plane::near(self.w, self.h, &self.line(ids), r * self.e) }
    /// An outline filled, and so far past it.
    pub fn grown(&self, ids: &[usize], by: f32) -> Plane {
        let mut line = self.line(ids);
        line.push(line[0]);
        let edge = Plane::near(self.w, self.h, &line, by * self.e);
        self.filled(ids).with(&edge, |a, b| a.max(rise(0.25, 0.6, b)))
    }
    /// A place so far from a point: to the photo's right of an upright face,
    /// and down it.
    pub fn from(&self, id: usize, right: f32, down: f32) -> (f32, f32) {
        let (p, d, e) = (self.at[id], self.down, self.e);
        (p.0 + (d.1 * right + d.0 * down) * e, p.1 + (d.1 * down - d.0 * right) * e)
    }
    /// The circle of an iris: its middle and how wide, in cells.
    pub fn iris(&self, side: usize) -> ((f32, f32), f32) {
        let m = self.at[IRIS[side]];
        let r = (1..5).map(|i| { let p = self.at[IRIS[side] + i]; (p.0 - m.0).hypot(p.1 - m.1) }).fold(0.0, f32::max);
        (m, r)
    }
}

/// What a model said of each place, on a sheet.
pub fn part(area: &Area, parts: &[Part], g: Grid, size: (u32, u32)) -> Plane {
    let n = area.side;
    let mut of = Plane::new(n, n);
    for p in parts { for (o, v) in of.v.iter_mut().zip(area.part(*p)) { *o = (*o + v).min(1.0); } }
    let aspect = size.1 as f32 / size.0 as f32;
    let mut out = Plane::new(g.w, g.h);
    crate::light::rows(&mut out.v, g.w, |y0, rows| for (j, row) in rows.chunks_exact_mut(g.w).enumerate() { for (i, o) in row.iter_mut().enumerate() {
        let p = At { x: (g.x + i as f32 * g.step) / size.0 as f32, y: (g.y + (y0 + j) as f32 * g.step) / size.1 as f32 };
        let q = area.within(p, aspect);
        // outside it nothing is known
        if (0.0..=1.0).contains(&q.x) && (0.0..=1.0).contains(&q.y) { *o = of.at(q.x * n as f32 - 0.5, q.y * n as f32 - 0.5); }
    } });
    out
}

/// The middle one of some numbers, and how far the others lie from it.
pub fn middle(mut v: Vec<f32>) -> (f32, f32) {
    if v.is_empty() { return (0.0, 0.0); }
    let n = v.len() / 2;
    let m = *v.select_nth_unstable_by(n, f32::total_cmp).1;
    v.iter_mut().for_each(|x| *x = (*x - m).abs());
    (m, *v.select_nth_unstable_by(n, f32::total_cmp).1)
}
/// That part of some numbers that lies under one: 0.5 is the middle.
pub fn share(mut v: Vec<f32>, of: f32) -> f32 { if v.is_empty() { return 0.0; } let n = ((v.len() - 1) as f32 * of) as usize; *v.select_nth_unstable_by(n, f32::total_cmp).1 }

/// What of a sheet is this person's skin.
pub struct Skin {
    /// the face, without its eyes, brows, lips, nostrils and beard: 0 to 1
    pub face: Plane,
    /// and the neck and whatever else of them is seen
    pub all: Plane,
    /// the same up to its very edges, for what is laid over all of it alike
    pub wash: Plane,
    /// where no hair, hand or glasses lie over the face
    pub over: Plane,
    /// the middle of its shading, melanin and blood, and how far they vary
    pub tone: [(f32, f32); 3],
}


// a brow, and the rim of an eye or of the lips: the skin under them goes on
fn p_near(parts: &Plane, bare: &Plane, i: usize) -> f32 { if bare.v[i] < 1.0 { parts.v[i] } else { 0.0 } }

impl Skin {
    pub fn of(s: &Sheet, p: &Places, who: &Person, size: (u32, u32)) -> Option<Skin> {
        let face = who.face.as_ref()?;
        let (w, h, e) = (p.w, p.h, p.e);
        let mut parts = Plane::new(w, h);
        for (ids, by) in [(&EYES[0][..], 0.06), (&EYES[1][..], 0.06), (&BROWS[0][..], 0.08), (&BROWS[1][..], 0.08), (&LIPS[..], 0.035)] { parts = parts.with(&p.grown(ids, by), f32::max); }
        let oval = p.filled(&OVAL);
        let (hair, other) = (part(&face.round, &[Part::Hair], s.grid, size), part(&face.round, &[Part::Clothes, Part::Other], s.grid, size));
        let (own, mut body) = (part(&face.round, &[Part::Face], s.grid, size), part(&face.round, &[Part::Body], s.grid, size));
        if let Some(b) = &who.body { body = body.with(&part(&b.round, &[Part::Body], s.grid, size), f32::max); }
        // the middle of the face is skin, whatever else is
        let sure: Vec<usize> = (0..w * h).filter(|&i| oval.v[i] > 0.99 && parts.v[i] == 0.0 && hair.v[i] < 0.3 && other.v[i] < 0.3).collect();
        if sure.len() < 50 { return None; }
        let tone = [0, 1, 2].map(|c| middle(sure.iter().map(|&i| s.was[c].v[i]).collect()));
        // what is of another colour over a stretch is not skin: a strand, a
        // frame, a shadow's black. A spot is too small to count
        let soft = super::sheet::three(|c| s.was[c].blur(0.035 * e));
        // the plane its own colour and white lie in
        let own_light = together([tone[0].0, tone[1].0, tone[2].0]).map(f32::exp);
        let plane = { let [r, g, b] = own_light; let n = [g - b, b - r, r - g]; let l = n.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6); n.map(|v| v / l) };
        let soft_at = |s: &[Plane; 3], i: usize| [s[0].v[i], s[1].v[i], s[2].v[i]];
        let close = |i: usize| {
            let d = [0, 1, 2].map(|c| soft[c].v[i] - tone[c].0);
            let far = (d[1].abs() / (0.35 + 4.0 * tone[1].1)).max(d[2].abs() / (0.35 + 4.0 * tone[2].1)).max(d[0].abs() / if d[0] < 0.0 { 1.0 + 3.0 * tone[0].1 } else { 1.4 + 3.0 * tone[0].1 });
            // light thrown back by the skin lies white over its colour, and on
            // dark skin it is far from it: still skin, where the points say so
            let light = together(soft_at(&soft, i)).map(f32::exp);
            let (up, size) = (d[0], (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt());
            let off = (light[0] * plane[0] + light[1] * plane[1] + light[2] * plane[2]).abs() / size.max(1e-6);
            rise(1.5, 0.9, far).max(rise(-0.15, 0.0, up) * rise(0.09, 0.05, off) * rise(0.6, 0.95, oval.v[i]))
        };
        // hairs of a beard: much rougher than the skin elsewhere on it
        let shade = s.brightness();
        let even = shade.blur(0.02 * e);
        let out_of = shade.with(&even, |a, b| a - b);
        let rough = out_of.each(|d| d * d).blur(0.05 * e).each(f32::sqrt);
        // everywhere alike, as hairs are: a line of age is rough in one place
        let full = out_of.each(f32::abs).blur(0.05 * e).with(&rough, |m, r| (m / r.max(1e-4)).powi(2));
        let usual = middle(sure.iter().map(|&i| rough.v[i]).collect()).0;
        let wide = shade.blur(0.12 * e);
        let beard = |i: usize| rise(0.06 + 2.0 * usual, 0.12 + 3.0 * usual, rough.v[i]) * rise(0.25, 0.45, full.v[i]);
        // a shade over the skin goes up to the lips and the eyes, and over the brows
        let mut bare = p.filled(&LIPS);
        for ids in &EYES { bare = bare.with(&p.filled(ids), f32::max); }
        let mut wash = Plane::new(w, h);
        let (mut a, mut b) = (Plane::new(w, h), Plane::new(w, h));
        let over = hair.with(&other, |a, b| (1.0 - rise(0.35, 0.8, a)) * (1.0 - rise(0.4, 0.8, b)));
        for i in 0..w * h {
            let inside = oval.v[i].max(own.v[i]).max(body.v[i]);
            if inside == 0.0 { continue; }
            let whole = 1.0 - rise(0.35, 0.8, hair.v[i]);
            wash.v[i] = inside * whole * (1.0 - rise(0.4, 0.8, other.v[i])) * (1.0 - bare.v[i]) * close(i).max(p_near(&parts, &bare, i));
            let good = close(i) * (1.0 - parts.v[i]) * (1.0 - rise(0.35, 0.8, hair.v[i])) * (1.0 - rise(0.4, 0.8, other.v[i])) * rise(-0.9, -0.5, even.v[i] - wide.v[i]) * (1.0 - beard(i));
            a.v[i] = oval.v[i].max(own.v[i]) * good;
            b.v[i] = inside * good;
        }
        // a soft edge, and inwards: none of it on what lies beside
        let inward = |m: &Plane| m.blur(0.025 * e).with(m, |s, m| rise(0.35, 0.95, s) * m);
        Some(Skin { face: inward(&a), all: inward(&b), wash, over, tone })
    }
}
