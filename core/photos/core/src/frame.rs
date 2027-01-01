//! Where a photo's pixels go when it is turned, mirrored, corrected for
//! perspective, straightened and cropped (photos.md, Crop: the spec): one
//! projective map, and its inverse, that the export, the preview and the marks
//! all go by. Every set of numbers within its limits can be drawn, without
//! empty corners: nothing here fails once `Perspective::check` and the
//! recipe's own have passed.
//!
//! Places are fractions: of the photo as taken and upright (the source), or of
//! what the edit leaves. The sums are made about the middle of the turned
//! photo, in halves of its longer side:
//!
//! - perspective: p -> (p + m (l.p) l) / (1 + l.p), which is a camera turned
//!   about its own place, the middle kept where it was. `l` are the two
//!   sliders and `m` comes from the lens;
//! - straighten: a turn; then `skew`, [1 k; k 1];
//! - then drawn larger, just enough that the frame is full.
use crate::guides::Guide;
use crate::recipe::{Mark, Point, Rect, Recipe};
use crate::tools::Tool;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A projective map, row by row.
type M = [[f64; 3]; 3];

/// A slider at 100: how much nearer one side of a square photo comes.
pub(crate) const REACH: f64 = 0.4;
/// The lens where nothing tells it: 26 mm on a 35 mm camera, as most phones'.
pub const LENS: f64 = 1.44;
/// The widest and the longest lens: 11 mm and 360 mm.
pub const LENSES: (f64, f64) = (0.6, 20.0);
/// The most `skew` may be, either way.
pub const MOST_SKEW: f64 = 0.5;

/// The numbers a photo's perspective is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Perspective {
    /// -100 to 100. Above 0 the top comes nearer: a building that leans back stands up
    #[serde(default)]
    pub vertical: f64,
    /// -100 to 100. Above 0 the right side comes nearer
    #[serde(default)]
    pub horizontal: f64,
    /// What no turn of the camera explains, set by guide lines alone
    #[serde(default)]
    pub skew: f64,
    /// The focal length in halves of the photo's longer side: it sets the proportions
    #[serde(default = "lens")]
    pub lens: f64,
}

fn lens() -> f64 { LENS }

impl Default for Perspective {
    fn default() -> Self { Self { vertical: 0.0, horizontal: 0.0, skew: 0.0, lens: LENS } }
}

impl Perspective {
    /// Whether it changes nothing: the lens alone does not.
    pub fn is_none(&self) -> bool { self.vertical == 0.0 && self.horizontal == 0.0 && self.skew == 0.0 }

    pub fn check(&self) -> Result<(), String> {
        let within = |v: f64, most: f64| v.is_finite() && v.abs() <= most;
        if !within(self.vertical, 100.0) || !within(self.horizontal, 100.0) || !within(self.skew, MOST_SKEW)
            || !self.lens.is_finite() || self.lens < LENSES.0 || self.lens > LENSES.1 {
            return Err("an edit with a bad perspective".into());
        }
        Ok(())
    }

    /// The same correction once the photo is turned a quarter, clockwise.
    pub fn turned(self) -> Self { Self { vertical: -self.horizontal, horizontal: self.vertical, skew: -self.skew, ..self } }
    /// And once it is mirrored, left to right.
    pub fn mirrored(self) -> Self { Self { horizontal: -self.horizontal, skew: -self.skew, ..self } }
}

/// All of an edit that moves pixels, in the order it is done.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub flip: bool,
    // quarter turns clockwise, after the flip
    pub turns: u8,
    pub perspective: Perspective,
    // degrees clockwise, -45 to 45
    pub straighten: f64,
    pub crop: Option<Rect>,
}

impl Geometry {
    /// What an edit does to a photo's places.
    pub fn of(r: &Recipe) -> Self {
        Self { flip: r.flip, turns: r.turns, perspective: perspective(r).0, straighten: f64::from(r.straighten), crop: r.crop }
    }
}

/// The tool an edit keeps it under: its numbers, and the guide lines they were
/// worked out from, if they were.
pub const TOOL: &str = "perspective";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    numbers: Perspective,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    guides: Vec<Guide>,
}

fn kept(t: &Tool) -> Option<Kept> { serde_json::from_value(Value::Object(t.set.clone())).ok() }

/// An edit's perspective and its guide lines; nothing where there is none.
pub fn perspective(r: &Recipe) -> (Perspective, Vec<Guide>) {
    r.tool(TOOL).and_then(kept).map_or_else(Default::default, |k| (k.numbers, k.guides))
}

/// Set, or taken out where it changes nothing and no line is kept.
pub fn set_perspective(r: &mut Recipe, numbers: Perspective, guides: &[Guide]) {
    let tool = serde_json::to_value(Kept { numbers, guides: guides.to_vec() }).map(|v| Tool::new(1, v)).ok();
    r.set(TOOL, tool.filter(|_| !numbers.is_none() || !guides.is_empty()));
}

/// What `tools.rs` holds it to.
pub(crate) fn check(t: &Tool) -> Result<(), String> {
    const NAMES: [&str; 5] = ["vertical", "horizontal", "skew", "lens", "guides"];
    let k = kept(t).filter(|_| t.set.keys().all(|n| NAMES.contains(&n.as_str()))).ok_or("numbers and guide lines")?;
    k.numbers.check()?;
    let on = |v: f64| (0.0..=1.0).contains(&v);
    if k.guides.len() > crate::guides::MOST || !k.guides.iter().all(|g| on(g.from.0) && on(g.from.1) && on(g.to.0) && on(g.to.1)) { return Err("one to four guide lines on the photo".into()); }
    Ok(())
}

/// An edit with another angle or perspective: its crop keeps its size, and its
/// middle what it was on; its marks stay on what they mark. `size` is the
/// upright photo's.
pub fn corrected(r: &Recipe, size: (f64, f64), straighten: f64, numbers: Perspective, guides: &[Guide]) -> Recipe {
    let mut to = Recipe { straighten: straighten as f32, ..r.clone() };
    set_perspective(&mut to, numbers, guides);
    if let Some(c) = r.crop {
        let was = Frame::new(size.0, size.1, &Geometry::of(r)).to_source(0.5, 0.5);
        let (x, y) = Frame::new(size.0, size.1, &Geometry { crop: None, ..Geometry::of(&to) }).from_source(was.0, was.1);
        to.crop = Some(about(x, y, f64::from(c.w), f64::from(c.h)));
    }
    with_marks(r, to, size)
}

/// A quarter turn, clockwise, of all there is.
pub fn turned(r: &Recipe, size: (f64, f64)) -> Recipe {
    let mut to = Recipe { turns: (r.turns + 1) % 4, crop: r.crop.map(|c| Rect { x: (1.0 - c.y - c.h).max(0.0), y: c.x, w: c.h, h: c.w }), ..r.clone() };
    let (p, lines) = perspective(r);
    // what was upright is level now
    let lines: Vec<Guide> = lines.into_iter().map(|g| Guide { kind: g.kind.other(), ..g }).collect();
    set_perspective(&mut to, p.turned(), &lines);
    with_marks(r, to, size)
}

/// Mirrored as it is seen, left to right.
pub fn mirrored(r: &Recipe, size: (f64, f64)) -> Recipe {
    let crop = r.crop.map(|c| Rect { x: (1.0 - c.x - c.w).max(0.0), ..c });
    let mut to = Recipe { flip: !r.flip, turns: (4 - r.turns % 4) % 4, straighten: 0.0 - r.straighten, crop, ..r.clone() };
    let (p, lines) = perspective(r);
    set_perspective(&mut to, p.mirrored(), &lines);
    with_marks(r, to, size)
}

/// The same photo cropped otherwise; None is all of it.
pub fn cropped(r: &Recipe, crop: Option<Rect>, size: (f64, f64)) -> Recipe { with_marks(r, Recipe { crop, ..r.clone() }, size) }

fn with_marks(r: &Recipe, mut to: Recipe, size: (f64, f64)) -> Recipe {
    to.markup = carried(&r.markup, size, &Geometry::of(r), &Geometry::of(&to));
    to
}

/// A part `w` by `h` about a place, kept on the photo.
pub fn about(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x: (x - w / 2.0).min(1.0 - w).max(0.0) as f32, y: (y - h / 2.0).min(1.0 - h).max(0.0) as f32, w: w as f32, h: h as f32 }
}

/// The lens of a photo `w` by `h` whose file says its focal length as on a
/// 35 mm camera, which is measured along the diagonal.
pub fn lens_of(focal35: f64, w: f64, h: f64) -> Option<f64> {
    let lens = focal35 / (43.266_6 / 2.0) * w.hypot(h) / w.max(h);
    (lens.is_finite() && (LENSES.0..=LENSES.1).contains(&lens)).then_some(lens)
}

/// A photo of one size under one `Geometry`.
#[derive(Clone, Debug)]
pub struct Frame {
    // what is left to the source, and back; fractions both
    out: M,
    back: M,
    // the turned photo's size in pixels, and what the crop leaves of it
    turned: (f64, f64),
    left: (f64, f64),
    source: (f64, f64),
}

impl Frame {
    /// `w` by `h` is the upright photo's size, in pixels of any size.
    pub fn new(w: f64, h: f64, g: &Geometry) -> Frame {
        let (w, h) = (w.max(1e-6), h.max(1e-6));
        let (tw, th) = if g.turns % 2 == 1 { (h, w) } else { (w, h) };
        let half = tw.max(th) / 2.0;
        let (hw, hh) = (tw / 2.0 / half, th / 2.0 / half);
        let f = correction(&g.perspective, g.straighten);
        let f1 = inverse(&f);
        let zoom = cover(&f, &f1, hw, hh);
        let c = g.crop.map_or((0.0, 0.0, 1.0, 1.0), |c| (f64::from(c.x), f64::from(c.y), f64::from(c.w), f64::from(c.h)));
        // fractions of what is left -> halves of the longer side about the middle
        let from_left: M = [[c.2 * 2.0 * hw / zoom, 0.0, (2.0 * c.0 - 1.0) * hw / zoom], [0.0, c.3 * 2.0 * hh / zoom, (2.0 * c.1 - 1.0) * hh / zoom], [0.0, 0.0, 1.0]];
        // and those -> fractions of the turned photo -> of the source
        let mut to: M = [[0.5 / hw, 0.0, 0.5], [0.0, 0.5 / hh, 0.5], [0.0, 0.0, 1.0]];
        for _ in 0..g.turns % 4 { to = times(&[[0.0, 1.0, 0.0], [-1.0, 0.0, 1.0], [0.0, 0.0, 1.0]], &to); }
        if g.flip { to = times(&[[-1.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], &to); }
        let out = times(&to, &times(&f1, &from_left));
        Frame { back: inverse(&out), out, turned: (tw, th), left: (tw * c.2, th * c.3), source: (w, h) }
    }

    /// A place in what is left, to its place in the photo as taken.
    pub fn to_source(&self, x: f64, y: f64) -> (f64, f64) { apply(&self.out, x, y) }
    /// And back.
    pub fn from_source(&self, x: f64, y: f64) -> (f64, f64) { apply(&self.back, x, y) }
    /// The turned photo's size, before the crop.
    pub fn turned(&self) -> (f64, f64) { self.turned }
    /// The map to the source, row by row, for whoever draws it.
    pub fn matrix(&self) -> [[f64; 3]; 3] { self.out }

    /// How many times larger than in the photo as taken a place in what is left
    /// is drawn: the most in any direction, and overall.
    pub fn scale(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.out;
        let w = m[2][0] * x + m[2][1] * y + m[2][2];
        let at = apply(m, x, y);
        // pixels of the source to one of what is left, across and down
        let d = |row: usize, col: usize, v: f64, from: f64, to: f64| (m[row][col] - v * m[2][col]) / w * from / to;
        let (a, b) = (d(0, 0, at.0, self.source.0, self.left.0), d(0, 1, at.0, self.source.0, self.left.1));
        let (c, e) = (d(1, 0, at.1, self.source.1, self.left.0), d(1, 1, at.1, self.source.1, self.left.1));
        let (sum, det) = (a * a + b * b + c * c + e * e, (a * e - b * c).abs());
        let most = ((sum + (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt();
        // the smallest step in the photo is the largest stretch of it
        (most / det, 1.0 / det.sqrt())
    }

    /// The most any part of what is left is stretched, in any direction.
    pub fn stretch(&self) -> f64 {
        // it is at an edge: along every line it only rises or only falls, or dips
        (0..=8).flat_map(|i| { let t = f64::from(i) / 8.0; [(t, 0.0), (t, 1.0), (0.0, t), (1.0, t)] })
            .map(|(x, y)| self.scale(x, y).0).fold(0.0, f64::max)
    }
}

/// Perspective, straighten and skew about the middle, not yet drawn larger.
pub(crate) fn correction(p: &Perspective, straighten: f64) -> M {
    let l = [-p.horizontal / 100.0 * REACH, p.vertical / 100.0 * REACH];
    let m = p.lens * p.lens / ((1.0 + p.lens * p.lens * (l[0] * l[0] + l[1] * l[1])).sqrt() + 1.0);
    let (s, c) = straighten.to_radians().sin_cos();
    let turn = [[c - p.skew * -s, -s + p.skew * c], [s + p.skew * c, c + p.skew * -s]];
    let tilt = [[1.0 + m * l[0] * l[0], m * l[0] * l[1]], [m * l[0] * l[1], 1.0 + m * l[1] * l[1]]];
    let of = |r: usize, k: usize| turn[r][0] * tilt[0][k] + turn[r][1] * tilt[1][k];
    [[of(0, 0), of(0, 1), 0.0], [of(1, 0), of(1, 1), 0.0], [l[0], l[1], 1.0]]
}

// how much larger it is drawn so that the frame, `hw` by `hh` either side of
// the middle, is full: each corner of it taken back to the photo's edge
fn cover(f: &M, f1: &M, hw: f64, hh: f64) -> f64 {
    let l = f[2];
    // the map back's own rows, without the perspective
    let k = f1[2][2];
    [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].iter().map(|(x, y)| {
        let (x, y) = (x * hw, y * hh);
        let e = ((f1[0][0] * x + f1[0][1] * y) / k, (f1[1][0] * x + f1[1][1] * y) / k);
        (e.0.abs() / hw).max(e.1.abs() / hh) + l[0] * e.0 + l[1] * e.1
    }).fold(0.0, f64::max)
}

pub(crate) fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    let w = m[2][0] * x + m[2][1] * y + m[2][2];
    ((m[0][0] * x + m[0][1] * y + m[0][2]) / w, (m[1][0] * x + m[1][1] * y + m[1][2]) / w)
}

fn times(a: &M, b: &M) -> M {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| a[r][i] * b[i][c]).sum()))
}

// its last number is 1, so that what is in the photo is above 0 under both
fn inverse(m: &M) -> M {
    let c = |r: usize, k: usize| m[(r + 1) % 3][(k + 1) % 3] * m[(r + 2) % 3][(k + 2) % 3] - m[(r + 1) % 3][(k + 2) % 3] * m[(r + 2) % 3][(k + 1) % 3];
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    std::array::from_fn(|r| std::array::from_fn(|k| c(k, r) / det))
}

/// Marks drawn on one edit's picture, where they belong on another's of the
/// same photo, `w` by `h` upright: they stay on what they mark. A blur covers
/// at least what it covered.
pub fn carried(marks: &[Mark], (w, h): (f64, f64), from: &Geometry, to: &Geometry) -> Vec<Mark> {
    let (a, b) = (Frame::new(w, h, from), Frame::new(w, h, to));
    // moved by quarters or a crop alone: shapes stay shapes
    let even = |g: &Geometry| g.straighten == 0.0 && g.perspective.is_none();
    let plain = (even(from) && even(to)) || (from.perspective == to.perspective && from.straighten == to.straighten && from.flip == to.flip && from.turns == to.turns);
    let across = (from.turns + to.turns) % 2 == 1;
    let place = |x: f64, y: f64| -> (f64, f64) {
        let (x, y) = near(&a.out, x, y);
        near(&b.back, x, y)
    };
    let point = |p: &Point| { let (x, y) = place(f64::from(p.x), f64::from(p.y)); Point { x: x as f32, y: y as f32 } };
    // how much larger a width is there, as a fraction of the picture's
    let grow = |x: f64, y: f64| {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        let (u, v) = place(x, y);
        b.scale(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)).1 / a.scale(x, y).1
    };
    let wide = |v: f32, k: f64| (f64::from(v) * k * a.left.0 / b.left.0) as f32;
    let middle = |r: &Rect| (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
    let boxed = |r: &Rect, k: f64| {
        let (x, y) = middle(r);
        let (x, y) = place(x, y);
        let (pw, ph) = (f64::from(r.w) * a.left.0 * k, f64::from(r.h) * a.left.1 * k);
        let (w, h) = if across { (ph / b.left.0, pw / b.left.1) } else { (pw / b.left.0, ph / b.left.1) };
        Rect { x: (x - w / 2.0) as f32, y: (y - h / 2.0) as f32, w: w as f32, h: h as f32 }
    };
    marks.iter().map(|m| {
        let mut m = m.clone();
        match &mut m {
            // a later version's: its places are not known here, and it says so
            // where that would uncover something (`Recipe::uncovers`)
            Mark::Newer { .. } => {}
            Mark::Pen { points, width, .. } => {
                let n = points.len().max(1) as f64;
                let (x, y) = points.iter().fold((0.0, 0.0), |s, p| (s.0 + f64::from(p.x) / n, s.1 + f64::from(p.y) / n));
                *width = wide(*width, grow(x, y));
                for p in points.iter_mut() { *p = point(p); }
            }
            Mark::Arrow { from, to, width, .. } => {
                *width = wide(*width, grow(f64::from(from.x + to.x) / 2.0, f64::from(from.y + to.y) / 2.0));
                (*from, *to) = (point(from), point(to));
            }
            Mark::Text { at, size, .. } => {
                *size = wide(*size, grow(f64::from(at.x), f64::from(at.y)));
                *at = point(at);
            }
            Mark::Rect { rect, width, .. } | Mark::Ellipse { rect, width, .. } => {
                let (x, y) = middle(rect);
                let k = grow(x, y);
                *width = wide(*width, k);
                *rect = boxed(rect, k);
            }
            Mark::Blur { rect, size } => {
                let corners = corners(rect);
                // as strong as where it has to be strongest
                let k = corners.iter().map(|&(x, y)| grow(x, y)).fold(0.0, f64::max);
                *size = wide(*size, k);
                *rect = if plain { boxed(rect, k) } else { covering(&a, &b, rect) };
            }
            // a cover as a blur: all it hid is hidden still
            Mark::Put(p) => if let Some(c) = p.cover() {
                let k = corners(&c.rect).iter().map(|&(x, y)| grow(x, y)).fold(0.0, f64::max);
                p.whole.insert("rect".into(), serde_json::json!(if plain { boxed(&c.rect, k) } else { covering(&a, &b, &c.rect) }));
            } else if let Some(at) = p.at() {
                let k = grow(f64::from(at.x), f64::from(at.y));
                p.carried(&point(&at), &|v| wide(v as f32, k).into(), (from.flip, from.straighten + 90.0 * f64::from(from.turns)), (to.flip, to.straighten + 90.0 * f64::from(to.turns)));
            },
        }
        m
    }).collect()
}

// a place far outside the photo may stand behind the camera once the
// perspective is corrected: it is held in front of it, and near
fn near(m: &M, x: f64, y: f64) -> (f64, f64) {
    let w = (m[2][0] * x + m[2][1] * y + m[2][2]).max(0.05);
    (((m[0][0] * x + m[0][1] * y + m[0][2]) / w).clamp(-50.0, 50.0), ((m[1][0] * x + m[1][1] * y + m[1][2]) / w).clamp(-50.0, 50.0))
}

fn corners(r: &Rect) -> [(f64, f64); 4] {
    let (x0, y0) = (f64::from(r.x), f64::from(r.y));
    let (x1, y1) = (x0 + f64::from(r.w), y0 + f64::from(r.h));
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

// the least upright rectangle over every pixel of the photo that `r` covered.
// What of it is off the photo covers nothing, and is left out
fn covering(a: &Frame, b: &Frame, r: &Rect) -> Rect {
    let mut area: Vec<(f64, f64)> = corners(r).to_vec();
    let photo = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| a.from_source(x, y));
    // (a mirrored photo's corners go the other way round)
    let turn = |p: (f64, f64), q: (f64, f64), s: (f64, f64)| (q.0 - p.0) * (s.1 - p.1) - (q.1 - p.1) * (s.0 - p.0);
    let way = turn(photo[0], photo[1], photo[2]).signum();
    for i in 0..4 {
        let (p, q) = (photo[i], photo[(i + 1) % 4]);
        let side = |s: (f64, f64)| turn(p, q, s) * way;
        let was = std::mem::take(&mut area);
        for (j, &s) in was.iter().enumerate() {
            let t = was[(j + 1) % was.len()];
            let (ds, dt) = (side(s), side(t));
            if ds >= 0.0 { area.push(s); }
            if (ds >= 0.0) != (dt >= 0.0) { let k = ds / (ds - dt); area.push((s.0 + (t.0 - s.0) * k, s.1 + (t.1 - s.1) * k)); }
        }
    }
    if area.is_empty() { return *r; }
    let at: Vec<(f64, f64)> = area.iter().map(|&(x, y)| { let (x, y) = a.to_source(x, y); b.from_source(x, y) }).collect();
    let least = |f: fn(&(f64, f64)) -> f64| at.iter().map(f).fold(f64::MAX, f64::min);
    let most = |f: fn(&(f64, f64)) -> f64| at.iter().map(f).fold(f64::MIN, f64::max);
    let (x0, y0, x1, y1) = (least(|p| p.0), least(|p| p.1), most(|p| p.0), most(|p| p.1));
    // rounded outwards: never a hair less than it was
    let hair = 1e-6 * (1.0 + x0.abs().max(y0.abs()).max(x1.abs()).max(y1.abs()));
    Rect { x: (x0 - hair) as f32, y: (y0 - hair) as f32, w: (x1 - x0 + 3.0 * hair) as f32, h: (y1 - y0 + 3.0 * hair) as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn any_geometry() -> impl Strategy<Value = Geometry> {
        let crop = prop_oneof![Just(None), (0.0f32..0.5, 0.0f32..0.5, 0.2f32..0.5, 0.2f32..0.5).prop_map(|(x, y, w, h)| Some(Rect { x, y, w, h }))];
        (any::<bool>(), 0u8..4, -100.0..=100.0f64, -100.0..=100.0f64, -0.5..=0.5f64, LENSES.0..=LENSES.1, -45.0..=45.0f64, crop)
            .prop_map(|(flip, turns, vertical, horizontal, skew, lens, straighten, crop)| Geometry { flip, turns, straighten, crop, perspective: Perspective { vertical, horizontal, skew, lens } })
    }
    fn close(a: (f64, f64), b: (f64, f64), by: f64) -> bool { (a.0 - b.0).abs() <= by && (a.1 - b.1).abs() <= by }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]

        // whatever is asked within the limits is drawn: the frame is on the
        // photo everywhere, touches its edge, and every place comes back
        #[test]
        fn no_numbers_leave_an_empty_corner(g in any_geometry(), w in 1.0..9000.0f64, h in 1.0..9000.0f64) {
            g.perspective.check().unwrap();
            let f = Frame::new(w, h, &Geometry { crop: None, ..g });
            let mut edge = f64::MAX;
            for i in 0..=10 { for j in 0..=10 {
                let (x, y) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                let (u, v) = f.to_source(x, y);
                prop_assert!((-1e-9..=1.0 + 1e-9).contains(&u) && (-1e-9..=1.0 + 1e-9).contains(&v), "{x},{y} is at {u},{v}");
                edge = edge.min(u).min(v).min(1.0 - u).min(1.0 - v);
                prop_assert!(close(f.from_source(u, v), (x, y), 1e-6));
            } }
            prop_assert!(edge.abs() < 1e-9, "drawn larger than it has to be: {edge}");
            prop_assert!(f.stretch().is_finite() && f.stretch() > 0.0);
        }

        // turning and mirroring take the correction along: the same picture, turned
        #[test]
        fn a_turn_and_a_mirror_keep_the_picture(g in any_geometry(), x in 0.0..1.0f64, y in 0.0..1.0f64) {
            let g = Geometry { crop: None, ..g };
            let f = Frame::new(1600.0, 900.0, &g);
            let quarter = Frame::new(1600.0, 900.0, &Geometry { turns: (g.turns + 1) % 4, perspective: g.perspective.turned(), ..g });
            prop_assert!(close(f.to_source(x, y), quarter.to_source(1.0 - y, x), 1e-9));
            let mirror = Frame::new(1600.0, 900.0, &Geometry { flip: !g.flip, turns: (4 - g.turns) % 4, straighten: -g.straighten, perspective: g.perspective.mirrored(), ..g });
            prop_assert!(close(f.to_source(x, y), mirror.to_source(1.0 - x, y), 1e-9));
        }

        // threat: a correction moves a blur off what it hid
        #[test]
        fn a_blur_covers_what_it_covered(from in any_geometry(), to in any_geometry(), x in -0.5f32..1.0, y in -0.5f32..1.0, w in 0.01f32..1.0, h in 0.01f32..1.0) {
            let size = (1200.0, 800.0);
            let m = carried(&[Mark::Blur { rect: Rect { x, y, w, h }, size: 0.02 }], size, &from, &to);
            let Mark::Blur { rect: r, size: s } = m[0] else { panic!() };
            // and a cover lies over no less than a blur
            let cover = serde_json::json!({ "kind": "cover", "rect": { "x": x, "y": y, "w": w, "h": h } });
            let m = carried(&[serde_json::from_value(cover).unwrap()], size, &from, &to);
            let Mark::Put(p) = &m[0] else { panic!() };
            prop_assert_eq!(&p.cover().unwrap().rect, &r);
            let (a, b) = (Frame::new(size.0, size.1, &from), Frame::new(size.0, size.1, &to));
            let inside = |r: &Rect, (px, py): (f64, f64), by: f64| px >= f64::from(r.x) - by && py >= f64::from(r.y) - by && px <= f64::from(r.x + r.w) + by && py <= f64::from(r.y + r.h) + by;
            for i in 0..=20 { for j in 0..=20 {
                let p = (f64::from(i) / 20.0, f64::from(j) / 20.0);
                // a hair inside it before: a hair inside it still
                if !inside(&Rect { x, y, w, h }, a.from_source(p.0, p.1), 0.0) { continue; }
                prop_assert!(inside(&r, b.from_source(p.0, p.1), 1e-5), "{p:?} is uncovered");
                // and it is no weaker there, in the photo's own pixels
                let (q, t) = (a.from_source(p.0, p.1), b.from_source(p.0, p.1));
                if [q.0, q.1, t.0, t.1].iter().all(|v| (0.0..=1.0).contains(v)) && from == to {
                    prop_assert!(f64::from(s) >= 0.02 - 1e-6);
                }
            } }
        }
    }

    #[test]
    fn straightening_alone_is_what_it_was() {
        // the sums of every edit saved before: cos + sin times the sides' ratio
        for (w, h, deg) in [(400.0, 200.0, 10.0), (300.0, 900.0, -33.0), (100.0, 100.0, 45.0f64)] {
            let f = Frame::new(w, h, &Geometry { straighten: deg, ..Default::default() });
            let (s, c) = (deg.to_radians().sin(), deg.to_radians().cos());
            let zoom = c + s.abs() * (w.max(h) / w.min(h));
            let (dx, dy) = ((0.9 - 0.5) * w / zoom, (0.2 - 0.5) * h / zoom);
            assert!(close(f.to_source(0.9, 0.2), ((dx * c + dy * s) / w + 0.5, (-dx * s + dy * c) / h + 0.5), 1e-12));
            assert!((f.scale(0.3, 0.8).0 - zoom).abs() < 1e-9 && (f.scale(0.3, 0.8).1 - zoom).abs() < 1e-9 && (f.stretch() - zoom).abs() < 1e-9);
        }
    }

    // the sums are a camera's: a wall seen from below comes back in its own
    // proportions where the lens is known
    #[test]
    fn a_wall_seen_at_an_angle_gets_its_proportions_back() {
        for (pitch, yaw) in [(18.0f64, 0.0f64), (0.0, -22.0), (-12.0, 15.0)] {
            // the camera turned, as `Perspective` turns it back
            let lens = 1.6;
            let (v, h) = (pitch.to_radians().tan(), yaw.to_radians().tan());
            let p = Perspective { vertical: v / lens / REACH * 100.0, horizontal: h / lens / REACH * 100.0, skew: 0.0, lens };
            let f = correction(&p, 0.0);
            let t = (v * v + h * h).sqrt().atan();
            let g = [-h / t.tan(), v / t.tan()];
            // a place on the wall, one lens away, as the turned camera sees it
            let seen = |x: f64, y: f64| {
                let (along, z) = (g[0] * x + g[1] * y, lens);
                let to = along * t.cos() + z * t.sin() - along;
                let depth = z * t.cos() - along * t.sin();
                ((x + g[0] * to) * lens / depth, (y + g[1] * to) * lens / depth)
            };
            let at = |x: f64, y: f64| { let s = seen(x, y); apply(&f, s.0, s.1) };
            let (o, a, b) = (at(0.0, 0.0), at(0.3, 0.0), at(0.0, 0.3));
            let (a, b) = ((a.0 - o.0, a.1 - o.1), (b.0 - o.0, b.1 - o.1));
            let (la, lb) = (a.0.hypot(a.1), b.0.hypot(b.1));
            assert!((la / lb - 1.0).abs() < 1e-9 && a.1.abs() < 1e-9 && b.0.abs() < 1e-9, "{pitch} {yaw}: {a:?} {b:?}");
        }
    }

    #[test]
    fn marks_stay_on_what_they_mark() {
        let from = Geometry::default();
        let to = Geometry { perspective: Perspective { vertical: 40.0, horizontal: -25.0, ..Default::default() }, straighten: 4.0, crop: Some(Rect { x: 0.1, y: 0.1, w: 0.7, h: 0.7 }), ..Default::default() };
        let size = (1600.0, 1000.0);
        let p = |x, y| Point { x, y };
        let marks = [Mark::Pen { points: vec![p(0.3, 0.3), p(0.6, 0.7)], color: "#ff0000".into(), width: 0.01, highlighter: false, opacity: None },
            Mark::Rect { rect: Rect { x: 0.4, y: 0.4, w: 0.1, h: 0.2 }, color: "#ff0000".into(), width: 0.01, opacity: None }];
        let there = carried(&marks, size, &from, &to);
        let f = Frame::new(size.0, size.1, &to);
        let Mark::Pen { points, width, .. } = &there[0] else { panic!() };
        for (q, was) in points.iter().zip([(0.3, 0.3), (0.6, 0.7)]) { assert!(close(f.to_source(f64::from(q.x), f64::from(q.y)), was, 1e-5)); }
        assert!(*width > 0.01);
        let back = carried(&there, size, &to, &from);
        for (a, b) in back.iter().zip(&marks) {
            match (a, b) {
                (Mark::Pen { points: a, width: wa, .. }, Mark::Pen { points: b, width: wb, .. }) => assert!(a.iter().zip(b).all(|(a, b)| (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5) && (wa - wb).abs() < 2e-4, "{wa} {wb}"),
                (Mark::Rect { rect: a, .. }, Mark::Rect { rect: b, .. }) => assert!([a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() < 1e-4), "{a:?} {b:?}"),
                _ => panic!(),
            }
        }
    }

    // threat: numbers made to break the sums
    #[test]
    fn numbers_out_of_their_limits_are_refused() {
        for bad in [Perspective { vertical: f64::NAN, ..Default::default() }, Perspective { horizontal: 100.1, ..Default::default() }, Perspective { vertical: f64::INFINITY, ..Default::default() },
            Perspective { skew: 0.6, ..Default::default() }, Perspective { lens: 0.0, ..Default::default() }, Perspective { lens: -2.0, ..Default::default() }, Perspective { lens: f64::NAN, ..Default::default() }] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert!(Perspective::default().check().is_ok() && Perspective::default().is_none());
        // what an edit leaves out is what changes nothing
        assert_eq!(serde_json::from_str::<Perspective>("{}").unwrap(), Perspective::default());
    }

    // threat: a later version's perspective is not known here, so neither is
    // where a blur has to lie
    #[test]
    fn a_blur_under_a_perspective_not_known_is_not_shown() {
        let of = |v: u32, markup: &str| serde_json::from_str::<Recipe>(&format!(r#"{{"tools":{{"perspective":{{"v":{v},"vertical":30}}}},"markup":[{markup}]}}"#)).unwrap();
        let blur = r#"{"kind":"blur","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.3},"size":0.02}"#;
        assert!(of(2, blur).uncovers() && !of(1, blur).uncovers() && !of(2, "").uncovers());
        assert_eq!((perspective(&of(1, "")).0.vertical, perspective(&of(2, "")).0.vertical), (30.0, 0.0));
        for bad in [r#"{"v":1,"vertical":101}"#, r#"{"v":1,"vertical":"a"}"#, r#"{"v":1,"more":1}"#, r#"{"v":1,"guides":[{"kind":"level","from":[0,0],"to":[1,2]}]}"#] {
            assert!(serde_json::from_str::<Recipe>(&format!(r#"{{"tools":{{"perspective":{bad}}}}}"#)).unwrap().check().is_err(), "{bad}");
        }
    }

    // The page does the same sums under the hand (app/web, frame.js): these
    // are what both are held to (tests/web/photos_frame.test.mjs).
    // Made anew with COMMONTY_WRITE=1
    #[test]
    fn the_page_is_held_to_these_sums() {
        let crop = Some(Rect { x: 0.25, y: 0.125, w: 0.5, h: 0.75 });
        let all = [(0.0, 0.0, 0.0, 0.0, LENS), (40.0, 0.0, 0.0, 0.0, LENS), (0.0, -65.0, 0.0, 0.0, 2.5), (-30.0, 20.0, 7.5, 0.0, LENS), (100.0, 100.0, -45.0, 0.0, LENS), (12.0, -8.0, 1.25, 0.125, 0.75)];
        let marks = [Mark::Pen { points: vec![Point { x: 0.25, y: 0.5 }, Point { x: 0.75, y: 0.625 }], color: "#ff0000".into(), width: 0.0625, highlighter: false, opacity: None },
            Mark::Arrow { from: Point { x: 0.125, y: 0.25 }, to: Point { x: 0.5, y: 0.5 }, color: "#ff0000".into(), width: 0.0625, opacity: None },
            Mark::Text { at: Point { x: 0.5, y: 0.75 }, text: "a".into(), color: "#ff0000".into(), size: 0.125, opacity: None },
            Mark::Rect { rect: Rect { x: 0.25, y: 0.25, w: 0.25, h: 0.5 }, color: "#ff0000".into(), width: 0.0625, opacity: None },
            Mark::Blur { rect: Rect { x: 0.25, y: 0.25, w: 0.25, h: 0.5 }, size: 0.0625 }, Mark::Blur { rect: Rect { x: -0.25, y: 0.5, w: 0.5, h: 1.0 }, size: 0.0625 }];
        let mut cases = Vec::new();
        let mut was = Recipe { markup: marks.to_vec(), ..Default::default() };
        for (i, (vertical, horizontal, straighten, skew, lens)) in all.into_iter().enumerate() {
            for (k, size) in [(0, (1600.0, 1000.0)), (1, (900.0, 1200.0))] {
                let mut r = Recipe { turns: ((i + k) % 4) as u8, flip: i % 2 == 1, straighten, crop: if k == 1 { crop } else { None }, ..Default::default() };
                set_perspective(&mut r, Perspective { vertical, horizontal, skew, lens }, &[]);
                let f = Frame::new(size.0, size.1, &Geometry::of(&r));
                let places: Vec<_> = [(0.0, 0.0), (1.0, 0.25), (0.375, 0.875)].map(|(x, y)| { let (s, k) = (f.to_source(x, y), f.scale(x, y)); [x, y, s.0, s.1, k.1] }).to_vec();
                let after = carried(&marks, size, &Geometry::of(&was), &Geometry::of(&r));
                let bare = Recipe { markup: Vec::new(), ..was.clone() };
                cases.push(serde_json::json!({ "size": { "w": size.0, "h": size.1 }, "from": bare, "to": r, "places": places, "marks": after }));
                was = r;
            }
        }
        let now = serde_json::json!({ "marks": marks, "cases": cases });
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/frame.json");
        if std::env::var_os("COMMONTY_WRITE").is_some() { std::fs::write(path, serde_json::to_string(&now).unwrap() + "\n").unwrap(); }
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        fn alike(a: &Value, b: &Value) -> bool {
            match (a, b) {
                (Value::Number(a), Value::Number(b)) => { let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap()); (a - b).abs() <= 1e-6 * (1.0 + a.abs()) }
                (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b)),
                (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| alike(v, w))),
                (a, b) => a == b,
            }
        }
        assert!(alike(&now, &kept), "the sums changed: the page's have to as well");
    }
}
