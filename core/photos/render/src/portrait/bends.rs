//! What each of Portrait's shapes of a face bends (shape.rs bends it): said in
//! the face's own measures, from between its eyes, across and down, in eyes'
//! distances. Each is soft at its edge and ends within the head, so that no
//! tool tears a face from its neck.
use super::places::*;
use super::shape::Field;
use super::sheet::{far, rise};
use commonty_photos_core::portrait::One;

/// From the one to the other and back: nothing up to `a`, whole from `b` to `c`, nothing from `d`.
fn span(v: f32, a: f32, b: f32, c: f32, d: f32) -> f32 { rise(a, b, v) * (1.0 - rise(c, d, v)) }
fn bell(t: f32) -> f32 { let t = 1.0 - (t * t).min(1.0); t * t }

/// A face's own measures.
#[derive(Clone)]
struct Frame { mid: (f32, f32), down: (f32, f32), e: f32, at: Vec<(f32, f32)>, line: Vec<(f32, f32)>, wide: [f32; 2] }
impl Frame {
    fn of(h: &Head) -> Frame {
        let mut f = Frame { mid: h.at[168], down: h.down(), e: h.eyes, at: Vec::new(), line: Vec::new(), wide: [1.0; 2] };
        f.at = h.at.iter().map(|p| f.to(p.0, p.1)).collect();
        // the line down its middle, which a turned face has not in its middle
        f.line = [10, 151, 9, 168, 197, 5, 1, 2, 0, 17, 152].iter().map(|&i| f.at[i]).collect();
        f.line.sort_by(|a, b| a.1.total_cmp(&b.1));
        f.wide = [234, 454].map(|i| (f.at[i].0 - f.middle(f.at[i].1)).abs().max(0.35));
        f
    }
    fn to(&self, x: f32, y: f32) -> (f32, f32) { let (a, b) = ((x - self.mid.0) / self.e, (y - self.mid.1) / self.e); (a * self.down.1 - b * self.down.0, a * self.down.0 + b * self.down.1) }
    fn back(&self, d: (f32, f32)) -> (f32, f32) { ((d.0 * self.down.1 + d.1 * self.down.0) * self.e, (d.1 * self.down.1 - d.0 * self.down.0) * self.e) }
    fn middle(&self, y: f32) -> f32 {
        let l = &self.line;
        if y <= l[0].1 { return l[0].0; }
        for w in l.windows(2) { if y < w[1].1 { let t = (y - w[0].1) / (w[1].1 - w[0].1).max(1e-4); return w[0].0 + (w[1].0 - w[0].0) * t; } }
        l[l.len() - 1].0
    }
    fn y(&self, ids: &[usize]) -> f32 { ids.iter().map(|&i| self.at[i].1).sum::<f32>() / ids.len() as f32 }
    fn mean(&self, ids: &[usize]) -> (f32, f32) { let n = ids.len() as f32; (ids.iter().map(|&i| self.at[i].0).sum::<f32>() / n, self.y(ids)) }
    /// How far from its middle a place is, and that as a part of the face's width there.
    fn beside(&self, x: f32, y: f32) -> (f32, f32) { let d = x - self.middle(y); (d, d.abs() / self.wide[usize::from(d > 0.0)]) }
}

/// Everything set of a face's shape, as one field.
pub fn face(one: &One, head: &Head, field: &mut Field) {
    let f = Frame::of(head);
    let (top, brow, nose, mouth, chin) = (f.y(&[10]), f.y(&[105, 334]), f.y(&[2]), f.y(&[13, 14]), f.y(&[152]));
    type Bend = Box<dyn Fn(f32, f32) -> (f32, f32) + Sync + Send>;
    let mut all: Vec<Bend> = Vec::new();
    // past its edge: the hair and the ears go with it, and less the further out
    let out = |a: f32| 1.0 - rise(1.05, 2.0, a);

    for m in &one.points { let (c, r, by) = (f.at[m.at], m.reach, m.by); all.push(Box::new(move |x, y| { let w = bell((x - c.0).hypot(y - c.1) / r); (by[0] * w, by[1] * w) })); }

    let of = |n: &str| one.at("face", n);
    // across: each at its own height, with how much of the way to the middle
    for (name, much, h, from) in [
        ("width", 0.13, (top - 0.8, brow, mouth, chin + 0.9), 0.0), ("temples", 0.09, (top - 0.3, top + 0.25, brow, 0.35), 0.5),
        ("cheekbones", 0.11, (-0.1, 0.35, nose, mouth + 0.15), 0.45), ("jaw", 0.17, (nose - 0.1, mouth + 0.1, chin - 0.1, chin + 0.7), 0.25), ("v", 0.24, (0.2, chin - 0.15, chin, chin + 0.8), 0.15),
    ] {
        let k = of(name) * if name == "v" { -1.0 } else { 1.0 };
        if k == 0.0 { continue; }
        let g = f.clone();
        all.push(Box::new(move |x, y| { let (s, a) = g.beside(x, y); (k * much * s * span(y, h.0, h.1, h.2, h.3) * rise(from * 0.4, from + 0.25, a) * out(a), 0.0) }));
    }
    // down: what lies below goes along, and the neck takes it up
    let neck = move |y: f32| 1.0 - rise(chin, chin + 1.1, y);
    for (name, much, a, b) in [("middle", 0.13, 0.05, nose), ("philtrum", 0.07, nose, f.y(&[0])), ("lower", 0.14, nose, chin), ("chin", 0.16, f.y(&[17]), chin)] {
        let k = of(name);
        if k != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| (0.0, k * much * ((y - a) / (b - a)).clamp(0.0, 1.0) * neck(y) * out(g.beside(x, y).1)))); }
    }
    let k = of("short");
    if k > 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| (0.0, -k * 0.20 * ((y - 0.1) / (chin - 0.1)).clamp(0.0, 1.0) * neck(y) * out(g.beside(x, y).1)))); }
    let k = of("forehead");
    if k != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| (0.0, -k * 0.16 * ((brow - 0.05 - y) / (brow - top)).clamp(0.0, 1.0) * rise(top - 1.3, top - 0.1, y) * out(g.beside(x, y).1)))); }
    let k = of("point");
    if k != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| { let (s, a) = g.beside(x, y); (-k * 0.28 * s * span(y, mouth + 0.1, chin - 0.1, chin, chin + 0.35) * (1.0 - rise(0.45, 0.95, a)), k * 0.04 * bell((y - chin) / 0.5) * bell(a / 0.5)) })); }
    // the whole face smaller within its hair, and the whole head
    let k = of("size");
    if k != 0.0 { let (g, c) = (f.clone(), (top + chin) / 2.0 + 0.15); let r = (chin - top) * 0.95; all.push(Box::new(move |x, y| { let (s, _) = g.beside(x, y); let w = 1.0 - rise(0.55, 1.0, s.hypot(y - c) / r); (k * 0.11 * s * w, k * 0.11 * (y - c) * w) })); }
    let k = of("head");
    if k != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| { let w = 1.0 - rise(chin - 0.35, chin + 1.3, y); let (s, _) = g.beside(x, y); (k * 0.16 * s * w, k * 0.16 * (y - chin) * w) })); }
    // under the jaw: what hangs there up, to behind the chin
    let k = of("under");
    if k > 0.0 { let g = f.clone(); let jaw: Vec<(f32, f32)> = [172, 136, 150, 149, 176, 148, 152, 377, 400, 378, 379, 365, 397].iter().map(|&i| f.at[i]).collect(); all.push(Box::new(move |x, y| { let below = far(&jaw, x, y); let w = if y > g.at[150].1 { rise(0.0, 0.08, below) * (1.0 - rise(0.12, 0.75, below)) } else { 0.0 }; (0.0, -k * 0.12 * w * out(g.beside(x, y).1)) })); }
    // points towards where a smooth outline has them, or its other side
    let (smooth, even) = (of("smooth"), of("even"));
    if smooth > 0.0 || even > 0.0 {
        let mut moved: Vec<((f32, f32), (f32, f32))> = Vec::new();
        let edge: Vec<(f32, f32)> = OVAL.iter().map(|&i| f.at[i]).collect();
        let n = edge.len();
        for (i, p) in edge.iter().enumerate() {
            let mean = |far: usize| (1..=far).fold(*p, |s, d| { let (a, b) = (edge[(i + d) % n], edge[(i + n - d) % n]); (s.0 + a.0 + b.0, s.1 + a.1 + b.1) });
            let (m, count) = (mean(3), 7.0);
            // without the shrinking a mean brings: as far out as it was
            let (g, l) = ((m.0 / count, m.1 / count), p.0.hypot(p.1 - 0.4));
            let s = l / g.0.hypot(g.1 - 0.4).max(0.1);
            let s = 1.0 + (s - 1.0) * 0.8;
            let mut to = ((g.0 * s - p.0) * smooth, ((g.1 - 0.4) * s + 0.4 - p.1) * smooth);
            let q = edge[(n - i) % n];
            to.0 -= (p.0 - f.middle(p.1) + q.0 - f.middle(q.1)) * 0.5 * even;
            to.1 += (q.1 - p.1) * 0.5 * even;
            moved.push((*p, to));
        }
        if even > 0.0 {
            // brows, eyes and lips by pairs of points, left and right
            let mut pair = |a: usize, b: usize| {
                let (p, q) = (f.at[a], f.at[b]);
                let (sp, sq) = (p.0 - f.middle(p.1), q.0 - f.middle(q.1));
                let (w, h) = ((sq - sp) / 2.0, (p.1 + q.1) / 2.0);
                moved.push((p, ((-w - sp) * even, (h - p.1) * even)));
                moved.push((q, ((w - sq) * even, (h - q.1) * even)));
            };
            for k in 0..EYES[0].len() { pair(EYES[0][k], EYES[1][k]); }
            for k in 0..BROWS[0].len() { pair(BROWS[0][k], BROWS[1][k]); }
            for (a, b) in [(61, 291), (146, 375), (91, 321), (181, 405), (84, 314), (37, 267), (39, 269), (40, 270), (185, 409), (78, 308), (129, 358), (205, 425), (50, 280)] { pair(a, b); }
        }
        // (the widest difference a turned head has is no flaw of the face)
        let level = if even > 0.0 { 1.0 - rise(0.15, 0.35, (f.wide[0] / f.wide[1]).ln().abs()) } else { 1.0 };
        all.push(Box::new(move |x, y| {
            let (mut s, mut d) = (0.0004, (0.0, 0.0));
            for (p, to) in &moved { let w = (-((x - p.0).powi(2) + (y - p.1).powi(2)) / 0.045).exp(); s += w; d = (d.0 + to.0 * w, d.1 + to.1 * w); }
            (d.0 / s * level, d.1 / s * level)
        }));
    }
    // the head turned a little: what is nearer to us goes further
    let (turn, nod, lean) = (of("turn"), of("nod"), of("lean"));
    if turn != 0.0 || nod != 0.0 || lean != 0.0 {
        let (g, c) = (f.clone(), (top + chin) / 2.0);
        let r = (chin - top) * 0.72;
        all.push(Box::new(move |x, y| {
            let (s, _) = g.beside(x, y);
            let near = (1.0 - (s / 1.6).powi(2) - ((y - c) / r).powi(2)).max(0.0).sqrt();
            let held = 1.0 - rise(chin - 0.1, chin + 1.5, y);
            // round the neck's top
            let (a, px, py) = (lean * 0.12 * held, x, y - chin);
            (turn * 0.13 * near - a * py, nod * 0.11 * near + a * px)
        }));
    }

    let of = |n: &str| one.at("nose", n);
    let wing = |s: usize| f.at[[129, 358][s]];
    let k = of("size");
    if k != 0.0 { let (g, c) = (f.clone(), f.mean(&[1, 2, 4])); all.push(Box::new(move |x, y| { let w = bell((x - c.0).hypot((y - c.1) * 0.8) / 0.62); let s = g.beside(x, y).0; (k * 0.26 * s * w, k * 0.16 * (y - c.1) * w) })); }
    let k = of("up");
    if k != 0.0 { let c = f.mean(&[1, 2, 4]); all.push(Box::new(move |x, y| (0.0, -k * 0.09 * bell((x - c.0).hypot(y - c.1) / 0.55)))); }
    let k = of("wings");
    if k != 0.0 { for s in 0..2 { let (c, m) = (wing(s), f.middle(wing(s).1)); all.push(Box::new(move |x, y| (k * 0.22 * (c.0 - m) * bell((x - c.0).hypot(y - c.1) / 0.30), 0.0))); } }
    for (name, ids, high, much) in [("root", [6, 168], 0.30, 0.30), ("bridge", [197, 195], 0.34, 0.30), ("tip", [4, 1], 0.24, 0.30)] {
        let k = of(name);
        if k != 0.0 { let (g, c) = (f.clone(), f.mean(&ids)); all.push(Box::new(move |x, y| { let s = g.beside(x, y).0; (k * much * s * bell(s / 0.34) * bell((y - c.1) / high), 0.0) })); }
    }
    let k = of("length");
    if k != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| (0.0, k * 0.10 * (y / nose).clamp(0.0, 1.0) * (1.0 - rise(nose, mouth, y)) * bell(g.beside(x, y).0 / 0.55)))); }

    let of = |n: &str| one.at("mouth", n);
    let (c, lip) = (f.mean(&[13, 14, 61, 291]), [f.at[61], f.at[291]]);
    let half = ((lip[1].0 - lip[0].0) / 2.0).abs().max(0.15);
    let near = move |x: f32, y: f32| bell((((x - c.0) / (half * 1.75)).powi(2) + ((y - c.1) / 0.55).powi(2)).sqrt());
    let k = of("size");
    if k != 0.0 { all.push(Box::new(move |x, y| { let w = near(x, y); (k * 0.22 * (x - c.0) * w, k * 0.16 * (y - c.1) * w) })); }
    let k = of("up");
    if k != 0.0 { all.push(Box::new(move |x, y| (0.0, -k * 0.08 * near(x, y)))); }
    let k = of("tilt");
    if k != 0.0 { all.push(Box::new(move |x, y| { let w = near(x, y) * k * 0.16; (-(y - c.1) * w, (x - c.0) * w) })); }
    // each lip from where they meet outwards
    let k = of("full");
    if k != 0.0 {
        let gap: Vec<(f32, f32)> = [61, 78, 81, 13, 311, 308, 291].iter().map(|&i| f.at[i]).collect();
        let gap2: Vec<(f32, f32)> = [61, 78, 178, 14, 402, 308, 291].iter().map(|&i| f.at[i]).collect();
        let (up, low) = ((f.at[13].1 - f.at[0].1).max(0.04), (f.at[17].1 - f.at[14].1).max(0.04));
        let at = |l: Vec<(f32, f32)>| move |x: f32| { for w in l.windows(2) { if x < w[1].0 { let t = ((x - w[0].0) / (w[1].0 - w[0].0).max(1e-4)).clamp(0.0, 1.0); return w[0].1 + (w[1].1 - w[0].1) * t; } } l[l.len() - 1].1 };
        let (a, b) = (at(gap), at(gap2));
        all.push(Box::new(move |x, y| {
            let across = 1.0 - rise(0.55, 1.05, (x - c.0).abs() / half);
            let (u, l) = (a(x) - y, y - b(x));
            let one = |d: f32, thick: f32| if d <= 0.0 { 0.0 } else { (d / thick).min(1.0) * (1.0 - rise(thick, thick + 0.28, d)) };
            (0.0, k * across * (one(l, low) * low * 0.42 - one(u, up) * up * 0.42))
        }));
    }
    let k = of("bow");
    if k > 0.0 { for (id, d) in [(37, -0.035), (267, -0.035), (0, 0.03)] { let p = f.at[id]; all.push(Box::new(move |x, y| (0.0, k * d * bell((x - p.0).hypot(y - p.1) / 0.13)))); } }
    let k = of("smile");
    if k != 0.0 { for (s, p) in lip.into_iter().enumerate() { let out = if s == 0 { -1.0 } else { 1.0 }; all.push(Box::new(move |x, y| { let w = bell((x - p.0).hypot(y - p.1) / 0.58); (k * 0.05 * out * w, -k * 0.075 * w) })); } }

    for s in 0..2 {
        let whole = std::mem::take(&mut all);
        let out = if s == 0 { -1.0 } else { 1.0 };
        let of = |n: &str| one.much("eyes", n).side(s == 1);
        let eye = EYES[s].map(|i| f.at[i]);
        let c = f.mean(&EYES[s]);
        let wide = (eye[0].0 - eye[8].0).abs().max(0.12);
        let near = move |x: f32, y: f32| bell((((x - c.0) / (wide * 1.05)).powi(2) + ((y - c.1) / (wide * 0.95)).powi(2)).sqrt());
        let (size, tall, long, apart, up, tilt) = (of("size"), of("tall"), of("wide"), of("apart"), of("up"), of("tilt"));
        if [size, tall, long, apart, up, tilt].iter().any(|v| *v != 0.0) {
            all.push(Box::new(move |x, y| {
                let (w, dx, dy, a) = (near(x, y), x - c.0, y - c.1, tilt * 0.16 * out);
                (w * (dx * (size * 0.24 + long * 0.22) + apart * 0.06 * out + dy * a), w * (dy * (size * 0.24 + tall * 0.30) - up * 0.07 - dx * a))
            }));
        }
        // the inner corner, and each lid by itself
        let k = of("corner");
        if k > 0.0 { let p = eye[8]; all.push(Box::new(move |x, y| { let w = bell((x - p.0).hypot(y - p.1) / 0.16); (-k * 0.055 * out * w, k * 0.012 * w) })); }
        for (name, ids, way) in [("lower", [145, 374][s], 0.055), ("lid", [159, 386][s], -0.055)] {
            let k = of(name);
            if k != 0.0 { let p = f.at[ids]; all.push(Box::new(move |x, y| (0.0, k * way * bell((((x - p.0) / (wide * 0.62)).powi(2) + ((y - p.1) / 0.16).powi(2)).sqrt())))); }
        }
        let k = of("pupil");
        if k != 0.0 { let p = f.at[IRIS[s]]; let r = [1, 2, 3, 4].map(|i| { let q = f.at[IRIS[s] + i]; (q.0 - p.0).hypot(q.1 - p.1) }).iter().sum::<f32>() / 4.0; all.push(Box::new(move |x, y| { let (dx, dy) = (x - p.0, y - p.1); let w = bell(dx.hypot(dy) / r.max(0.02)); (k * 0.7 * dx * w, k * 0.7 * dy * w) })); }

        let of = |n: &str| one.much("brows", n).side(s == 1);
        let (up, thick, apart, tilt, arch) = (of("up"), of("thick"), of("apart"), of("tilt"), of("arch"));
        if [up, thick, apart, tilt, arch].iter().any(|v| *v != 0.0) {
            // its middle line, from its outer end to its inner one
            let line: Vec<(f32, f32)> = [(70, 46), (63, 53), (105, 52), (66, 65), (107, 55)].iter().map(|&(a, b)| { let m = |i: usize| f.at[if s == 0 { i } else { BROWS[1][BROWS[0].iter().position(|&j| j == i).unwrap_or(0)] }]; let (a, b) = (m(a), m(b)); ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0) }).collect();
            let c = (line.iter().map(|p| p.0).sum::<f32>() / 5.0, line.iter().map(|p| p.1).sum::<f32>() / 5.0);
            let (half, peak) = ((line[0].0 - line[4].0).abs() / 2.0, line[1].0 * 0.5 + line[2].0 * 0.5);
            all.push(Box::new(move |x, y| {
                let d = far(&line, x, y);
                let w = bell(d / 0.27);
                // from its line, for it alone to be thicker
                let on = { let mut v = c.1; for p in line.windows(2) { let (a, b) = if p[0].0 < p[1].0 { (p[0], p[1]) } else { (p[1], p[0]) }; if (a.0..=b.0).contains(&x) { v = a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0).max(1e-4); } } y - v };
                let t = bell(d / 0.20);
                (w * apart * 0.07 * out, w * (-up * 0.09 - tilt * 0.13 * (x - c.0) * out - arch * 0.07 * bell((x - peak) / (half * 0.9))) + t * thick * 0.42 * on)
            }));
        }
        // one side ends at the middle of the face
        let (g, own) = (f.clone(), std::mem::replace(&mut all, whole));
        if !own.is_empty() { all.push(Box::new(move |x, y| { let w = rise(0.0, 0.14, g.beside(x, y).0 * out); if w == 0.0 { return (0.0, 0.0); } let d = own.iter().fold((0.0, 0.0), |s, f| { let d = f(x, y); (s.0 + d.0, s.1 + d.1) }); (d.0 * w, d.1 * w) })); }
    }

    let of = |n: &str| one.at("hair", n);
    let edge: Vec<(f32, f32)> = OVAL.iter().chain([&OVAL[0]]).map(|&i| f.at[i]).collect();
    let inside = { let e = edge.clone(); move |x: f32, y: f32| e.windows(2).filter(|w| (w[0].1 > y) != (w[1].1 > y) && x < (y - w[0].1) * (w[1].0 - w[0].0) / (w[1].1 - w[0].1) + w[0].0).count() % 2 == 1 };
    // how far outside the face, 0 on it
    let off = { let e = edge.clone(); move |x: f32, y: f32| if inside(x, y) { 0.0 } else { far(&e, x, y) } };
    let (volume, crown, frame, line) = (of("volume"), of("crown"), of("frame"), of("line"));
    if volume != 0.0 || crown != 0.0 {
        let (g, off) = (f.clone(), off.clone());
        all.push(Box::new(move |x, y| {
            let (s, d) = (g.beside(x, y).0, off(x, y));
            let w = rise(0.03, 0.55, d) * (1.0 - rise(1.6, 2.8, d)) * (1.0 - rise(mouth, chin + 0.9, y));
            let (l, up) = (s.hypot(y - 0.1).max(0.3), rise(0.1, top - 0.1, y));
            (volume * 0.14 * s / l * w, (volume * 0.14 * (y - 0.1) / l * if y > 0.1 { 0.0 } else { 1.0 } - crown * 0.20 * up * (1.0 - rise(0.5, 1.5, s.abs()))) * w)
        }));
    }
    if frame > 0.0 { let (g, off) = (f.clone(), off.clone()); all.push(Box::new(move |x, y| { let (s, d) = (g.beside(x, y).0, off(x, y)); (-frame * 0.12 * s.signum() * rise(0.0, 0.3, s.abs()) * bell((d - 0.05) / 0.45) * span(y, brow - 0.3, brow + 0.2, mouth, chin), 0.0) })); }
    if line != 0.0 { let g = f.clone(); all.push(Box::new(move |x, y| (0.0, line * 0.13 * bell((y - top + 0.05) / 0.48) * (1.0 - rise(0.7, 1.05, g.beside(x, y).1))))); }

    if all.is_empty() { return; }
    field.add(move |x, y| { let (a, b) = f.to(x, y); f.back(all.iter().fold((0.0, 0.0), |s, w| { let d = w(a, b); (s.0 + d.0, s.1 + d.1) })) });
}
