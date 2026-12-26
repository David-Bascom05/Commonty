//! What is under a black box taken off a line and out of a picture. Boxes and
//! places are in the page's own space; a box is `[left, bottom, right, top]`.
use crate::marks::Bounds;
use commonty_pdf::Mat;

pub type Point = (f64, f64);
pub type Quad = [Point; 4];

/// The corners of `[x0, y0, x1, y1]` through a matrix
pub fn quad(m: Mat, [x0, y0, x1, y1]: Bounds) -> Quad {
    [m.apply(x0, y0), m.apply(x1, y0), m.apply(x1, y1), m.apply(x0, y1)]
}

pub fn around(q: &[Point]) -> Bounds {
    q.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}

pub fn inverse(m: Mat) -> Option<Mat> {
    let [a, b, c, d, e, f] = m.0;
    let det = a * d - b * c;
    (det.is_finite() && det.abs() > 1e-12).then_some(Mat([d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det]))
}

/// Whether a parallelogram and a box share more than an edge
pub fn meets(q: &Quad, b: &Bounds) -> bool {
    let a = around(q);
    // a place that is no number is taken to be everywhere
    if !a.iter().all(|v| v.is_finite()) {
        return true;
    }
    if a[2] <= b[0] || a[0] >= b[2] || a[3] <= b[1] || a[1] >= b[3] {
        return false;
    }
    let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])];
    [(q[0], q[1]), (q[1], q[2])].iter().all(|(p, r)| {
        let n = (p.1 - r.1, r.0 - p.0);
        let span = |c: &[Point]| c.iter().map(|c| c.0 * n.0 + c.1 * n.1).fold((f64::MAX, f64::MIN), |s, v| (s.0.min(v), s.1.max(v)));
        let (s, t) = (span(q), span(&corners));
        n == (0.0, 0.0) || (s.1 > t.0 && t.1 > s.0)
    })
}

pub fn covers(b: &Bounds, q: &[Point]) -> bool {
    q.iter().all(|p| p.0 >= b[0] && p.0 <= b[2] && p.1 >= b[1] && p.1 <= b[3])
}

fn inside(b: &Bounds, p: Point) -> bool {
    p.0 > b[0] && p.0 < b[2] && p.1 > b[1] && p.1 < b[3]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(Point),
    Curve(Point, Point, Point),
}

/// One line of a path
#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    pub start: Point,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

impl Sub {
    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        std::iter::once(self.start).chain(self.segs.iter().flat_map(|s| match *s {
            Seg::Line(p) => vec![p],
            Seg::Curve(a, b, p) => vec![a, b, p],
        }))
    }
}

// where the line from `a`, outside the box, to `b`, inside it, enters
fn entry(bx: &Bounds, a: Point, b: Point) -> Point {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let mut t = 0.0f64;
    for (d, from, lo, hi) in [(dx, a.0, bx[0], bx[2]), (dy, a.1, bx[1], bx[3])] {
        if d > 0.0 { t = t.max((lo - from) / d) } else if d < 0.0 { t = t.max((hi - from) / d) }
    }
    // on the edge exactly, or rounding could leave it inside
    let p = (a.0 + dx * t, a.1 + dy * t);
    let near = |v: f64, lo: f64, hi: f64| if (v - lo).abs() < (hi - v).abs() { lo } else { hi };
    if !inside(bx, p) {
        return p;
    }
    let by_x = (p.0 - bx[0]).min(bx[2] - p.0) < (p.1 - bx[1]).min(bx[3] - p.1);
    if by_x { (near(p.0, bx[0], bx[2]), p.1) } else { (p.0, near(p.1, bx[1], bx[3])) }
}

/// The line without what of it is in the box. A piece inside goes straight
/// from where it enters to where it leaves, all of it under the box: so what
/// the line fills outside stays exactly what it was. None: nothing was inside.
/// Some(None): all of it was
pub fn cut(sub: &Sub, b: &Bounds) -> Option<Option<Sub>> {
    let mut lines = vec![];
    let mut at = sub.start;
    let mut touched = inside(b, at);
    for s in &sub.segs {
        match *s {
            Seg::Line(p) => {
                lines.push(*s);
                touched |= inside(b, p);
                at = p;
            }
            Seg::Curve(c, d, p) => {
                let hull = around(&[at, c, d, p]);
                if hull[2] <= b[0] || hull[0] >= b[2] || hull[3] <= b[1] || hull[1] >= b[3] {
                    lines.push(*s);
                } else {
                    let first = lines.len();
                    const STEPS: usize = 32;
                    for i in 1..=STEPS {
                        let (t, u) = (i as f64 / STEPS as f64, 1.0 - i as f64 / STEPS as f64);
                        let mix = |f: fn(Point) -> f64| u * u * u * f(at) + 3.0 * u * u * t * f(c) + 3.0 * u * t * t * f(d) + t * t * t * f(p);
                        lines.push(Seg::Line(if i == STEPS { p } else { (mix(|p| p.0), mix(|p| p.1)) }));
                    }
                    if lines[first..].iter().any(|s| matches!(s, Seg::Line(p) if inside(b, *p))) || inside(b, at) {
                        touched = true;
                    } else {
                        lines.truncate(first);
                        lines.push(*s);
                    }
                }
                at = p;
            }
        }
    }
    if !touched {
        return None;
    }
    if sub.closed && at != sub.start {
        lines.push(Seg::Line(sub.start));
        at = sub.start;
    }
    let last = at;
    let (mut out, mut from) = (vec![], sub.start);
    for s in lines {
        match s {
            Seg::Curve(.., p) => {
                out.push(s);
                from = p;
            }
            Seg::Line(p) => {
                match (inside(b, from), inside(b, p)) {
                    (false, false) => out.push(s),
                    (false, true) => out.push(Seg::Line(entry(b, from, p))),
                    (true, false) => out.extend([Seg::Line(entry(b, p, from)), s]),
                    (true, true) => {}
                }
                from = p;
            }
        }
    }
    let end = |s: Option<&Seg>| s.map(|s| match *s { Seg::Line(p) | Seg::Curve(.., p) => p });
    let start = match (inside(b, sub.start), inside(b, last)) {
        (false, false) => sub.start,
        // filled, the line closes itself: from where that would leave the box
        (false, true) => {
            out.push(Seg::Line(entry(b, sub.start, last)));
            sub.start
        }
        (true, false) => entry(b, last, sub.start),
        (true, true) if sub.closed => end(out.last()).unwrap_or(sub.start),
        (true, true) => end(out.first()).unwrap_or(sub.start),
    };
    Some((!out.is_empty()).then_some(Sub { start, segs: out, closed: sub.closed }))
}

/// The samples of a picture as large as `w` by `h`, which `m` puts on the page,
/// that a box covers: row by row, from where to where
pub fn covered(m: Mat, w: usize, h: usize, b: &Bounds) -> Vec<(usize, usize, usize)> {
    let Some(back) = inverse(m) else { return vec![] };
    let u = around(&quad(back, *b));
    let to = |v: f64, n: usize| (v * n as f64).clamp(0.0, n as f64);
    let (x0, x1) = (to(u[0], w).floor() as usize, to(u[2], w).ceil() as usize);
    let (y0, y1) = (to(1.0 - u[3], h).floor() as usize, to(1.0 - u[1], h).ceil() as usize);
    let straight = (m.0[1] == 0.0 && m.0[2] == 0.0) || (m.0[0] == 0.0 && m.0[3] == 0.0);
    let (fw, fh) = (w as f64, h as f64);
    (y0..y1).filter_map(|y| {
        if straight {
            return Some((y, x0, x1));
        }
        let hit = |x: &usize| meets(&quad(m, [*x as f64 / fw, 1.0 - (y as f64 + 1.0) / fh, (*x as f64 + 1.0) / fw, 1.0 - y as f64 / fh]), b);
        let first = (x0..x1).find(hit)?;
        Some((y, first, (first..x1).rev().find(hit)? + 1))
    }).filter(|(_, a, b)| b > a).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // how often a closed line goes round a place
    fn winds(s: &Sub, p: Point) -> i32 {
        let mut pts: Vec<Point> = vec![s.start];
        for seg in &s.segs {
            let a = *pts.last().unwrap();
            match *seg {
                Seg::Line(q) => pts.push(q),
                Seg::Curve(c, d, q) => pts.extend((1..=32).map(|i| {
                    let (t, u) = (i as f64 / 32.0, 1.0 - i as f64 / 32.0);
                    let f = |a: f64, c: f64, d: f64, q: f64| u * u * u * a + 3.0 * u * u * t * c + 3.0 * u * t * t * d + t * t * t * q;
                    (f(a.0, c.0, d.0, q.0), f(a.1, c.1, d.1, q.1))
                })),
            }
        }
        pts.push(s.start);
        pts.windows(2).map(|w| {
            let side = (w[1].0 - w[0].0) * (p.1 - w[0].1) - (p.0 - w[0].0) * (w[1].1 - w[0].1);
            i32::from(w[0].1 <= p.1 && w[1].1 > p.1 && side > 0.0) - i32::from(w[0].1 > p.1 && w[1].1 <= p.1 && side < 0.0)
        }).sum()
    }

    #[test]
    fn what_a_cut_line_fills_outside_the_box_stays_as_it_was() {
        let (mut seed, b) = (5u64, [30.0, 30.0, 70.0, 60.0]);
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64 * 100.0
        };
        let (mut cuts, mut gone) = (0, 0);
        for i in 0..4000 {
            let mut p = || (next(), next());
            // some all of them small and in the box
            let shrink = |q: Point| if i % 50 == 0 { (40.0 + q.0 / 10.0, 40.0 + q.1 / 10.0) } else { q };
            let start = shrink(p());
            let segs = (0..2 + i % 6).map(|k| if (i + k) % 3 == 0 { Seg::Curve(shrink(p()), shrink(p()), shrink(p())) } else { Seg::Line(shrink(p())) }).collect();
            let was = Sub { start, segs, closed: i % 2 == 0 };
            let new = match cut(&was, &b) {
                None => continue,
                Some(None) => { gone += 1; continue }
                Some(Some(new)) => new,
            };
            cuts += 1;
            let on = new.segs.iter().map(|s| match *s { Seg::Line(p) | Seg::Curve(.., p) => p }).chain([new.start]);
            assert!(on.into_iter().all(|p| !inside(&b, p)), "{i}: {new:?}");
            for _ in 0..40 {
                let q = (next(), next());
                if q.0 < 29.9 || q.0 > 70.1 || q.1 < 29.9 || q.1 > 60.1 {
                    assert_eq!(winds(&new, q), winds(&was, q), "{i} at {q:?}: {was:?} {new:?}");
                }
            }
        }
        assert!(cuts > 1500 && gone > 50, "{cuts} {gone}");
    }

    #[test]
    fn a_slanted_picture_loses_what_the_box_touches_and_no_more() {
        let (s, c) = 0.5f64.sin_cos();
        let m = Mat([100.0 * c, 100.0 * s, -100.0 * s, 100.0 * c, 60.0, 5.0]);
        let b = [40.0, 40.0, 60.0, 55.0];
        let rows = covered(m, 50, 40, &b);
        for y in 0..40 {
            for x in 0..50 {
                let q = quad(m, [x as f64 / 50.0, 1.0 - (y as f64 + 1.0) / 40.0, (x as f64 + 1.0) / 50.0, 1.0 - y as f64 / 40.0]);
                assert_eq!(meets(&q, &b), rows.iter().any(|r| r.0 == y && r.1 <= x && x < r.2), "{x} {y}");
            }
        }
        assert!(rows.len() > 5 && covered(m, 50, 40, &[500.0, 0.0, 600.0, 10.0]).is_empty());
    }
}
