//! What each of Portrait's shapes of a body bends (shape.rs bends it): limbs
//! along their bones, the trunk by how wide it is seen to be, height from the
//! feet up. Everything in the body's own measures, from between its shoulders
//! down to between its hips, which are 1 apart. A tool needs the joints it goes
//! by: where they are not seen it does nothing.
use super::places::*;
use super::shape::Field;
use super::sheet::{far, rise, Grid, Plane};
use commonty_photos_core::{found::Part, portrait::{One, Stroke}};

fn bell(t: f32) -> f32 { let t = 1.0 - (t * t).min(1.0); t * t }
fn span(v: f32, a: f32, b: f32, c: f32, d: f32) -> f32 { rise(a, b, v) * (1.0 - rise(c, d, v)) }

const SHOULDERS: [usize; 2] = [12, 11];
const ELBOWS: [usize; 2] = [14, 13];
const WRISTS: [usize; 2] = [16, 15];
const HIPS: [usize; 2] = [24, 23];
const KNEES: [usize; 2] = [26, 25];
const ANKLES: [usize; 2] = [28, 27];

/// A body's own measures.
#[derive(Clone)]
pub struct Frame {
    mid: (f32, f32), down: (f32, f32),
    /// from the shoulders to the hips, in pixels
    pub long: f32,
    at: Vec<(f32, f32)>, seen: Vec<bool>,
    on: Plane, grid: Grid,
    half: f32, chin: f32,
    // half the trunk's width at each twentieth of it
    wide: Vec<f32>,
}
impl Frame {
    pub fn of(one: &One, head: Option<&Head>, size: (u32, u32)) -> Option<Frame> {
        let b = one.found.body.as_ref()?;
        let px: Vec<(f32, f32)> = b.at.iter().map(|p| (p.x * size.0 as f32, p.y * size.1 as f32)).collect();
        let seen: Vec<bool> = b.seen.iter().map(|s| *s > 0.5).collect();
        let pair = |p: [usize; 2]| (seen[p[0]] && seen[p[1]]).then(|| ((px[p[0]].0 + px[p[1]].0) / 2.0, (px[p[0]].1 + px[p[1]].1) / 2.0));
        let mid = pair(SHOULDERS)?;
        let across = (px[SHOULDERS[1]].0 - px[SHOULDERS[0]].0).hypot(px[SHOULDERS[1]].1 - px[SHOULDERS[0]].1);
        // without hips: as long as a trunk usually is beside its shoulders, the way the head has it
        let (long, down) = match pair(HIPS) {
            Some(h) => { let d = (h.0 - mid.0, h.1 - mid.1); let l = d.0.hypot(d.1).max(1.0); (l, (d.0 / l, d.1 / l)) }
            None => (across * 1.5, head.map_or((0.0, 1.0), Head::down)),
        };
        if long < 20.0 { return None; }
        let reach = b.round.half * size.0 as f32;
        let m = (b.round.mid.x * size.0 as f32, b.round.mid.y * size.1 as f32);
        let grid = Grid::over(size, (m.0 - reach, m.1 - reach), (m.0 + reach, m.1 + reach), (long / 60.0).max(1.0))?;
        let on = part(&b.round, &[Part::Hair, Part::Body, Part::Face, Part::Clothes], grid, size);
        let mut f = Frame { mid, down, long, at: Vec::new(), seen, on, grid, half: 0.0, chin: 0.0, wide: Vec::new() };
        f.at = px.iter().map(|p| f.to(p.0, p.1)).collect();
        f.half = ((f.at[SHOULDERS[1]].0 - f.at[SHOULDERS[0]].0) / 2.0).abs().max(0.12);
        f.chin = head.map_or_else(|| f.at[0].1 + 0.12, |h| f.to(h.at[152].0, h.at[152].1).1).min(-0.06);
        // out from the middle until it ends, or an arm begins
        let arms: Vec<Vec<(f32, f32)>> = (0..2).map(|s| f.bones(&[SHOULDERS[s], ELBOWS[s], WRISTS[s]])).collect();
        f.wide = (0..=28).map(|i| {
            let y = i as f32 / 20.0;
            let usual = f.half * (0.95 - 0.25 * bell((y - 0.6) / 0.5)) + 0.03;
            let ends = [-1.0f32, 1.0].map(|way| { let mut d = 0.3 * usual; while d < 1.5 * usual && f.theirs(way * d, y) > 0.5 && arms.iter().all(|a| a.len() < 2 || far(a, way * d, y) > 0.055) { d += 0.01; } d });
            ((ends[0] + ends[1]) / 2.0).clamp(0.55 * usual, 1.5 * usual)
        }).collect();
        // (no step from one height to the next)
        let w = f.wide.clone();
        for i in 1..w.len() - 1 { f.wide[i] = (w[i - 1] + 2.0 * w[i] + w[i + 1]) / 4.0; }
        Some(f)
    }
    fn to(&self, x: f32, y: f32) -> (f32, f32) { let (a, b) = ((x - self.mid.0) / self.long, (y - self.mid.1) / self.long); (a * self.down.1 - b * self.down.0, a * self.down.0 + b * self.down.1) }
    fn back(&self, d: (f32, f32)) -> (f32, f32) { ((d.0 * self.down.1 + d.1 * self.down.0) * self.long, (d.1 * self.down.1 - d.0 * self.down.0) * self.long) }
    fn theirs(&self, x: f32, y: f32) -> f32 { let d = self.back((x, y)); let (a, b) = self.grid.cell(self.mid.0 + d.0, self.mid.1 + d.1); if a < 0.0 || b < 0.0 || a >= self.on.w as f32 || b >= self.on.h as f32 { 0.0 } else { self.on.at(a, b) } }
    fn seen(&self, ids: &[usize]) -> bool { ids.iter().all(|&i| self.seen[i]) }
    fn bones(&self, ids: &[usize]) -> Vec<(f32, f32)> { ids.iter().take_while(|&&i| self.seen[i]).map(|&i| self.at[i]).collect() }
    fn trunk(&self, y: f32) -> f32 { let t = (y * 20.0).clamp(0.0, 27.99); let i = t as usize; self.wide[i] + (self.wide[i + 1] - self.wide[i]) * (t - i as f32) }
    // half a limb's width about its middle: as far as it is seen on its narrower side
    fn thick(&self, a: (f32, f32), b: (f32, f32), usual: f32) -> f32 {
        let (d, l) = ((b.0 - a.0, b.1 - a.1), (b.0 - a.0).hypot(b.1 - a.1).max(0.01));
        let (n, u) = ((d.1 / l, -d.0 / l), usual * l);
        let mut all: Vec<f32> = [0.35, 0.5, 0.65].iter().flat_map(|t| [-1.0f32, 1.0].map(|way| { let mut r = 0.4 * u; while r < 1.7 * u && self.theirs(a.0 + d.0 * t + n.0 * r * way, a.1 + d.1 * t + n.1 * r * way) > 0.5 { r += 0.004; } r })).collect();
        all.sort_by(f32::total_cmp);
        all[1].clamp(0.5 * u, 1.6 * u)
    }
}

type Bend = Box<dyn Fn(f32, f32) -> (f32, f32) + Sync + Send>;

/// Everything set of a body's shape, as one field. `top`: how far up the
/// photo leaves room over them, in pixels.
pub fn body(one: &One, f: &Frame, field: &mut Field) {
    let of = |n: &str| one.at("body", n);
    let mut all: Vec<Bend> = Vec::new();
    let half = f.half;

    // across the trunk: whole to its side, and less beyond, so an arm beside it goes a part of the way
    for (name, much, mid, reach) in [("waist", 0.24, 0.55, 0.42), ("belly", 0.17, 0.78, 0.30), ("hips", 0.17, 1.03, 0.34)] {
        let k = of(name);
        if k == 0.0 || !f.seen(&HIPS) { continue; }
        let g = f.clone();
        all.push(Box::new(move |x, y| { let w = g.trunk(mid); let a = x.abs(); (k * much * x.signum() * if a < w { a } else { w * (1.0 - rise(w, 2.6 * w, a)) } * bell((y - mid) / reach), 0.0) }));
    }
    for (name, y0, r, size, lift) in [("chest", 0.30, 0.26, 0.24, 0.0), ("lift", 0.32, 0.26, 0.0, 0.055), ("seat", 1.06, 0.26, 0.15, 0.04)] {
        let k = of(name);
        if k == 0.0 || name == "seat" && !f.seen(&HIPS) { continue; }
        for s in [-1.0f32, 1.0] { let c = (s * half * if name == "seat" { 0.5 } else { 0.48 }, y0); all.push(Box::new(move |x, y| { let w = bell((x - c.0).hypot(y - c.1) / r) * rise(-0.02, 0.06, x * s); (k * size * (x - c.0) * w, k * (size * (y - c.1) - lift) * w) })); }
    }
    // the shoulders, with the arms that hang from them
    let k = of("shoulders");
    if k != 0.0 { all.push(Box::new(move |x, y| { let a = x.abs() / half; (k * 0.15 * half * x.signum() * a.min(1.0) * (1.0 - rise(2.6, 4.5, a)) * rise(-0.16, -0.02, y) * (1.0 - rise(0.10, 1.05, y)), 0.0) })); }
    let k = of("square");
    if k != 0.0 { for s in [-1.0f32, 1.0] { let c = (s * half * 1.05, 0.0); all.push(Box::new(move |x, y| (0.0, -k * 0.055 * bell((x - c.0).hypot(y - c.1) / 0.28)))); } }
    let k = of("trapezius");
    if k != 0.0 { for s in [-1.0f32, 1.0] { let c = (s * half * 0.5, -0.07); all.push(Box::new(move |x, y| (0.0, -k * 0.055 * bell((x - c.0).hypot(y - c.1) / 0.20)))); } }
    let k = of("slimneck");
    if k != 0.0 { let (chin, w) = (f.chin, half * 0.42); all.push(Box::new(move |x, y| { let a = x.abs(); (-k * 0.22 * x.signum() * if a < w { a } else { w * (1.0 - rise(w, 2.2 * w, a)) } * span(y, chin - 0.06, chin + 0.05, -0.08, 0.06), 0.0) })); }

    // up, all that is above with it, the head as it is; as far as the photo has room
    let (chin, hip) = (f.chin, 1.08);
    let feet = (0..2).filter(|&s| f.seen(&[ANKLES[s]])).map(|s| f.at[ANKLES[s]].1).fold(f32::NAN, f32::max);
    // standing: a leg that goes the trunk's own way
    let stands = (0..2).filter(|&s| f.seen(&[HIPS[s], ANKLES[s]])).map(|s| { let (a, b) = (f.at[HIPS[s]], f.at[ANKLES[s]]); (b.1 - a.1) / (b.0 - a.0).hypot(b.1 - a.1).max(0.01) }).fold(f32::NAN, f32::min);
    let stands = if stands.is_nan() { 0.0 } else { rise(0.6, 0.9, stands) };
    // (cut by the photo's edge, it grows from there)
    let low = if feet.is_nan() { 2.2 } else { feet + 0.10 };
    let (tall, legs, neck) = (of("height") * 0.07, if feet.is_nan() { 0.0 } else { of("legs") * 0.13 * stands }, of("neck") * 0.40);
    if tall != 0.0 || legs != 0.0 || neck != 0.0 {
        let up = move |y: f32| { let y = y.max(chin); tall * (low - y).max(0.0) + legs * (feet - hip) * ((feet - y) / (feet - hip)).clamp(0.0, 1.0) * f32::from(u8::from(legs != 0.0)) + neck * (-0.02 - chin) * ((-0.02 - y) / (-0.02 - chin)).clamp(0.0, 1.0) };
        let up = move |y: f32| { let v = up(y); if v.is_nan() { 0.0 } else { v } };
        // the top of their head, and what is over it
        let most = { let (d, mut y) = (f.down.1.max(0.2), chin); while y > chin - 1.2 && f.theirs(f.at[0].0, y) > 0.3 { y -= 0.01; } let top = f.mid.1 + y * f.long * d; (top * 0.92 / (f.long * d)).max(0.0) };
        let k = if up(chin) > most { most / up(chin) } else { 1.0 };
        all.push(Box::new(move |_, y| (0.0, -up(y) * k)));
    }

    // a back held upright: the trunk turned on the hips, the head over it
    let k = of("back");
    if k > 0.0 && f.seen(&HIPS) {
        // (somebody lying or bending far is not slouching)
        let lean = f.down.0.atan2(f.down.1);
        let a = k * 0.6 * lean * (1.0 - rise(0.45, 0.7, lean.abs()));
        let head = if f.seen(&[7, 8]) { (f.at[7].0 + f.at[8].0) / 2.0 } else { 0.0 }.clamp(-0.25, 0.25) * -0.6 * k;
        all.push(Box::new(move |x, y| { let w = 1.0 - rise(0.75, 1.3, y); (a * (1.0 - y) * w + head * (1.0 - rise(chin, 0.05, y)), a * x * w) }));
    }

    // limbs: nearer to their bone or further, each its own where two are beside each other
    let arms: Vec<Vec<(f32, f32)>> = (0..2).map(|s| f.bones(&[SHOULDERS[s], ELBOWS[s], WRISTS[s]])).collect();
    let limbs: Vec<Vec<(f32, f32)>> = (0..2).map(|s| f.bones(&[HIPS[s], KNEES[s], ANKLES[s]])).collect();
    for s in 0..2 {
        for (k, a, b, ends, usual, arm) in [
            (of("arms") + of("upper"), SHOULDERS[s], ELBOWS[s], (0.08, 0.35, 0.85, 1.10), 0.17, true), (of("arms") + of("forearms"), ELBOWS[s], WRISTS[s], (-0.12, 0.12, 0.70, 1.05), 0.14, true),
            (of("thighs"), HIPS[s], KNEES[s], (0.10, 0.35, 0.80, 1.20), 0.18, false), (of("calves"), KNEES[s], ANKLES[s], (-0.20, 0.20, 0.60, 1.00), 0.13, false),
        ] {
            let k = k.clamp(-1.5, 1.5);
            if k == 0.0 || !f.seen(&[a, b]) { continue; }
            let (p, q) = (f.at[a], f.at[b]);
            let (d, r) = ((q.0 - p.0, q.1 - p.1), f.thick(p, q, usual));
            let l = d.0.hypot(d.1).max(0.01);
            if l < 0.1 { continue; }
            let n = (d.1 / l, -d.0 / l);
            let (own, other) = if arm { (arms[s].clone(), arms[1 - s].clone()) } else { (limbs[s].clone(), limbs[1 - s].clone()) };
            // an arm that hangs beside the trunk leaves that as it is
            let (g, beside) = (f.clone(), arm && { let m = (p.0 + q.0) / 2.0; m.abs() > f.trunk((p.1 + q.1) / 2.0) });
            all.push(Box::new(move |x, y| {
                let (ox, oy) = (x - p.0, y - p.1);
                let (t, s) = ((ox * d.0 + oy * d.1) / (l * l), ox * n.0 + oy * n.1);
                let mut w = span(t, ends.0, ends.1, ends.2, ends.3);
                if w <= 0.0 || s.abs() > 2.4 * r { return (0.0, 0.0); }
                if other.len() > 1 { w *= rise(0.0, 0.8 * r, far(&other, x, y) - far(&own, x, y)); }
                if beside { w *= 1.0 - rise(-0.1 * r, 0.5 * r, g.trunk(y) - x.abs()); }
                let m = k * 0.24 * s.signum() * if s.abs() < r { s.abs() } else { r * (1.0 - rise(r, 2.4 * r, s.abs())) } * w;
                (n.0 * m, n.1 * m)
            }));
        }
        let k = of("straight");
        if k > 0.0 && f.seen(&[HIPS[s], KNEES[s], ANKLES[s]]) {
            let (p, m, q) = (f.at[HIPS[s]], f.at[KNEES[s]], f.at[ANKLES[s]]);
            let d = (q.0 - p.0, q.1 - p.1);
            let l = d.0.hypot(d.1).max(0.01);
            let t = ((m.0 - p.0) * d.0 + (m.1 - p.1) * d.1) / (l * l);
            let by = (p.0 + d.0 * t - m.0, p.1 + d.1 * t - m.1);
            // (a knee bent to sit or to step is no crooked leg)
            let k = k * 0.9 * (1.0 - rise(0.14, 0.24, by.0.hypot(by.1) / l)) * if (0.25..0.75).contains(&t) { 1.0 } else { 0.0 };
            let (own, other, r) = (limbs[s].clone(), limbs[1 - s].clone(), 0.13 * l);
            all.push(Box::new(move |x, y| {
                let at = ((x - p.0) * d.0 + (y - p.1) * d.1) / (l * l);
                let near = far(&own, x, y);
                let mut w = if at < t { rise(0.0, 1.0, at / t) } else { rise(0.0, 1.0, (1.0 - at) / (1.0 - t)) } * (1.0 - rise(0.9 * r, 3.6 * r, near));
                if w > 0.0 && other.len() > 1 { w *= rise(-1.2 * r, 1.0 * r, far(&other, x, y) - near); }
                (by.0 * k * w, by.1 * k * w)
            }));
        }
    }
    if all.is_empty() { return; }
    let f = f.clone();
    field.add(move |x, y| { let (a, b) = f.to(x, y); f.back(all.iter().fold((0.0, 0.0), |s, w| { let d = w(a, b); (s.0 + d.0, s.1 + d.1) })) });
}

/// The push brush: what it is over goes with it, stroke after stroke, on the
/// picture as it stands by then.
pub fn push(lines: &[Stroke], size: (u32, u32), field: &mut Field) {
    for l in lines {
        let (at, r): (Vec<(f32, f32)>, f32) = (l.at.iter().map(|p| (p[0] * size.0 as f32, p[1] * size.1 as f32)).collect(), l.r * size.0 as f32);
        // in steps short beside its width, or it would run ahead of what it pushes
        let steps: Vec<((f32, f32), (f32, f32))> = at.windows(2).flat_map(|w| {
            let d = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let n = (d.0.hypot(d.1) / (0.15 * r)).ceil().clamp(1.0, 200.0);
            (0..n as usize).map(move |i| { let t = i as f32 / n; ((w[0].0 + d.0 * t, w[0].1 + d.1 * t), (d.0 / n, d.1 / n)) })
        }).collect();
        field.then(move |x, y| { let mut q = (x, y); for (a, d) in &steps { let (ox, oy) = (q.0 - a.0, q.1 - a.1); if ox.abs() < r && oy.abs() < r { let w = bell(ox.hypot(oy) / r); q = (q.0 + d.0 * w, q.1 + d.1 * w); } } (q.0 - x, q.1 - y) });
    }
}
