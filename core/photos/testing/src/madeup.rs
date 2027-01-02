//! Made-up people for the tests: a face drawn from a measured average head
//! (face.txt), in every skin tone, where the true place of each point is known,
//! and the same face without its blemish, its dark circles or its shine is one
//! switch away. Nobody's photo, and nobody in particular.
use commonty_photos_core::found::{step, Area, At, Body, Face, Found, Person, JOINTS, PARTS, POINTS};

/// The ten tones of the Monk scale, as its authors print them (sRGB).
pub const MONK: [[u8; 3]; 10] = [[0xf6, 0xed, 0xe4], [0xf3, 0xe7, 0xdb], [0xf7, 0xea, 0xd0], [0xea, 0xda, 0xba], [0xd7, 0xbd, 0x96],
    [0xa0, 0x7e, 0x56], [0x82, 0x5c, 0x43], [0x60, 0x41, 0x34], [0x3a, 0x31, 0x2a], [0x29, 0x24, 0x20]];

pub const OVAL: [usize; 36] = [10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109];
pub const EYES: [[usize; 16]; 2] = [[33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246], [263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466]];
pub const LIPS: [usize; 20] = [61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185];
pub const MOUTH: [usize; 20] = [78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191];
pub const BROWS: [[usize; 10]; 2] = [[70, 63, 105, 66, 107, 55, 65, 52, 53, 46], [300, 293, 334, 296, 336, 285, 295, 282, 283, 276]];

/// How one is drawn.
#[derive(Clone, Debug)]
pub struct Look {
    /// 1 to 10, of the Monk scale
    pub tone: usize,
    pub width: usize,
    pub height: usize,
    /// pixels to a centimetre of the head
    pub scale: f32,
    /// the head's middle, in fractions of the picture
    pub at: At,
    /// degrees: turned to a side, leaned
    pub turn: f32,
    pub lean: f32,
    /// red spots, moles, lines of age, dark circles, shine: each 0 to 1
    pub spots: f32,
    pub moles: f32,
    pub lines: f32,
    pub circles: f32,
    pub shine: f32,
    /// pores, and unevenness a few millimetres wide
    pub pores: f32,
    pub uneven: f32,
    /// the mouth open with its teeth seen, in centimetres
    pub open: f32,
    /// how yellow the teeth are, how red the whites of the eyes
    pub yellow: f32,
    pub veins: f32,
    /// the pupils lit red by a flash
    pub red: bool,
    /// light shades, a beard
    pub glasses: bool,
    pub beard: bool,
    /// its hair's colour, in sRGB
    pub hair: [u8; 3],
    /// hair: single ones beside the head, darker roots, a wide parting; and
    /// fine hairs on the neck: each 0 to 1
    pub strays: f32,
    pub roots: f32,
    pub parting: f32,
    pub hairy: f32,
    /// straight lines behind: a door's frame, tiles, a horizon
    pub lined: bool,
    /// all of somebody standing, in a shirt and trousers, and not the head and
    /// shoulders alone; and how far apart their knees are, in centimetres
    pub body: bool,
    pub knees: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { tone: 5, width: 640, height: 800, scale: 20.0, at: At { x: 0.5, y: 0.45 }, turn: 0.0, lean: 0.0, spots: 0.0, moles: 0.0, lines: 0.0, circles: 0.0, shine: 0.3, pores: 1.0, uneven: 0.0, open: 0.0, yellow: 0.0, veins: 0.0,
            red: false, glasses: false, beard: false, hair: [46, 32, 24], strays: 0.0, roots: 0.0, parting: 0.0, hairy: 0.0, lined: true, body: false, knees: 0.0 }
    }
}

// a limb: from where to where, how wide at each end, whether it is in cloth; in
// centimetres from the head's middle, x for the one on the picture's right
type Limb = ([f32; 2], [f32; 2], f32, f32, bool);
fn limbs(l: &Look) -> [Limb; 6] {
    let j = joints(l);
    let at = |i: usize| j[i];
    [(at(11), at(13), 5.2, 4.3, true), (at(13), at(15), 4.0, 2.8, false), (at(15), [at(15)[0] + 0.6, at(15)[1] - 9.0], 3.0, 2.6, false),
        (at(23), at(25), 8.6, 6.0, true), (at(25), at(27), 5.8, 3.8, true), (at(27), [at(27)[0] + 2.0, at(27)[1] - 6.0], 3.6, 3.8, false)]
}
// where the joints of the side on the picture's right are, by their number
fn joints(l: &Look) -> [[f32; 2]; JOINTS] {
    let mut j = [[0.0; 2]; JOINTS];
    for (i, x, y) in [(11, 16.5, -20.5), (13, 24.5, -48.0), (15, 28.0, -73.0), (23, 8.5, -74.0), (25, 9.5 + l.knees / 2.0, -115.0), (27, 10.0, -154.0), (29, 9.5, -158.0), (31, 12.0, -160.0)] { j[i] = [x, y]; }
    j
}
// half the trunk's width at a height
fn trunk(v: f32) -> f32 {
    let w = [(-15.0f32, 4.0f32), (-18.5, 15.0), (-24.0, 17.0), (-34.0, 15.8), (-54.0, 12.6), (-70.0, 16.6), (-80.0, 17.0), (-82.0, 16.0)];
    for p in w.windows(2) { if v <= p[0].0 && v > p[1].0 { let t = (p[0].0 - v) / (p[0].0 - p[1].0); let t = t * t * (3.0 - 2.0 * t); return p[0].1 + (p[1].1 - p[0].1) * t; } }
    0.0
}

/// One drawn: its pixels in sRGB, and what is truly where.
pub struct Made { pub width: usize, pub height: usize, pub rgb: Vec<u8>, pub found: Found }

// each row of two lists of one length, on a few threads
fn rows_of<A: Send, B: Send>(a: &mut [A], b: &mut [B], wide: usize, f: impl Fn(usize, &mut [A], &mut [B]) + Sync) {
    let high = a.len() / wide;
    let part = high.div_ceil(std::thread::available_parallelism().map_or(1, usize::from)).max(1);
    std::thread::scope(|s| { for (n, (a, b)) in a.chunks_mut(part * wide).zip(b.chunks_mut(part * wide)).enumerate() { let f = &f; s.spawn(move || a.chunks_exact_mut(wide).zip(b.chunks_exact_mut(wide)).enumerate().for_each(|(y, (a, b))| f(n * part + y, a, b))); } });
}

fn linear(v: u8) -> f32 { let v = f32::from(v) / 255.0; if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }
fn shown(v: f32) -> u8 { let v = v.clamp(0.0, 1.0); ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8 }

fn hash(x: i32, y: i32, n: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ n.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}
// smooth noise, -1 to 1
fn noise(x: f32, y: f32, n: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(x - i), s(y - j));
    let v = |a: i32, b: i32| hash(i as i32 + a, j as i32 + b, n);
    ((v(0, 0) * (1.0 - fx) + v(1, 0) * fx) * (1.0 - fy) + (v(0, 1) * (1.0 - fx) + v(1, 1) * fx) * fy) * 2.0 - 1.0
}
fn bump(d: f32, r: f32) -> f32 { (-(d / r).powi(2)).exp() }
fn rise(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

fn mesh() -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
    let (mut v, mut f) = (vec![], vec![]);
    for l in include_str!("face.txt").lines() {
        let n: Vec<f32> = l.split(' ').skip(1).filter_map(|n| n.parse().ok()).collect();
        if l.starts_with('v') { v.push([n[0], n[1], n[2]]); } else if l.starts_with('f') { f.push([n[0] as usize, n[1] as usize, n[2] as usize]); }
    }
    (v, f)
}

// how far inside a closed line a place is, negative outside
fn inside(p: [f32; 2], line: &[[f32; 2]]) -> f32 {
    let (mut near, mut odd) = (f32::MAX, false);
    for (i, a) in line.iter().enumerate() {
        let b = line[(i + 1) % line.len()];
        let (dx, dy, px, py) = (b[0] - a[0], b[1] - a[1], p[0] - a[0], p[1] - a[1]);
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
        near = near.min((px - dx * t).hypot(py - dy * t));
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < dx * py / (b[1] - a[1]) + a[0] { odd = !odd; }
    }
    if odd { near } else { -near }
}

// red spots and moles: where on the face (centimetres), how large
const SPOTS: [[f32; 3]; 9] = [[-4.2, -1.8, 0.20], [-3.4, -3.0, 0.14], [4.4, -2.4, 0.18], [3.3, -1.2, 0.12], [-1.2, 6.0, 0.17], [1.9, 5.6, 0.13], [0.4, -6.9, 0.18], [-2.4, -5.4, 0.12], [5.0, -0.4, 0.13]];
const MOLES: [[f32; 3]; 3] = [[3.9, -3.9, 0.15], [-4.9, -0.2, 0.12], [-3.0, 5.4, 0.13]];

/// Where the true spots (`moles`: the moles) of a face are, in the picture's
/// fractions, with their size in its widths.
pub fn marks(l: &Look, moles: bool) -> Vec<(At, f32)> {
    let d = Drawn::new(l);
    (if moles { &MOLES[..] } else { &SPOTS[..] }).iter().map(|s| { let p = d.on(s[0], s[1]); (At { x: p.0 / l.width as f32, y: p.1 / l.height as f32 }, s[2] * l.scale / l.width as f32) }).collect()
}

struct Drawn { flat: Vec<[f32; 3]>, seen: Vec<[f32; 3]>, tris: Vec<[usize; 3]>, size: (f32, f32) }

impl Drawn {
    fn new(l: &Look) -> Self {
        let (mut flat, tris) = mesh();
        // an open mouth: what is under the line of the lips goes down, its corners least
        let line = flat[13][1];
        for (i, v) in flat.iter_mut().enumerate() {
            let under = v[1] < line - 0.02 || [14, 87, 178, 88, 95, 317, 402, 318, 324].contains(&i);
            if under { v[1] -= l.open * (1.0 - rise(0.6, 2.6, v[0].abs()) * rise(-7.5, -3.5, v[1])); }
        }
        let (ts, tc) = l.turn.to_radians().sin_cos();
        let (ls, lc) = l.lean.to_radians().sin_cos();
        let (cx, cy) = (l.at.x * l.width as f32, l.at.y * l.height as f32);
        let seen = flat.iter().map(|v| {
            let (x, z) = (v[0] * tc + (v[2] + 2.0) * ts, (v[2] + 2.0) * tc - v[0] * ts);
            let (x, y) = (x * l.scale, -v[1] * l.scale);
            [cx + x * lc - y * ls, cy + x * ls + y * lc, z]
        }).collect();
        Drawn { flat, seen, tris, size: (l.width as f32, l.height as f32) }
    }
    // a place on the flat face (centimetres) as the picture's pixel
    fn on(&self, x: f32, y: f32) -> (f32, f32) {
        for t in &self.tris {
            let [a, b, c] = t.map(|i| self.flat[i]);
            let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if d.abs() < 1e-9 { continue; }
            let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
            let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                let [p, q, r] = t.map(|i| self.seen[i]);
                return (p[0] * u + q[0] * v + r[0] * (1.0 - u - v), p[1] * u + q[1] * v + r[1] * (1.0 - u - v));
            }
        }
        (-1.0, -1.0)
    }
    fn eye(&self, e: usize) -> [f32; 2] {
        let (a, b) = (self.flat[EYES[e][0]], self.flat[EYES[e][8]]);
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0 + 0.08]
    }
}

const IRIS: f32 = 0.59;

// how far a place is from a short hair: where it begins, its way, its length
fn off(x: f32, y: f32, at: (f32, f32), way: f32, long: f32) -> f32 {
    let (c, s) = (way.cos(), way.sin());
    let t = ((x - at.0) * c + (y - at.1) * s).clamp(0.0, long);
    // a little bent
    let bend = 0.10 * (t / long * 3.0).sin() * long;
    (x - at.0 - t * c + bend * s).hypot(y - at.1 - t * s - bend * c)
}

/// Draws one.
pub fn make(l: &Look) -> Made {
    const FINE: usize = 2;
    let d = Drawn::new(l);
    let (w, h) = (l.width * FINE, l.height * FINE);
    let k = FINE as f32;
    // each vertex's way out, for the light
    let mut out = vec![[0f32; 3]; d.seen.len()];
    for t in &d.tris {
        let [a, b, c] = t.map(|i| { let p = d.seen[i]; [p[0] / l.scale, p[1] / l.scale, p[2]] });
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let mut n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        if n[2] < 0.0 { n = n.map(|x| -x); }
        for i in t { for (o, n) in out[*i].iter_mut().zip(n) { *o += n; } }
    }
    for n in &mut out { let s = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9); *n = n.map(|x| x / s); }
    // the face's own coordinates and the light's way for each pixel it covers
    type On = ([f32; 2], [f32; 3], f32);
    let mut face: Vec<Option<On>> = vec![None; w * h];
    for t in &d.tris {
        let [a, b, c] = t.map(|i| d.seen[i]);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if area.abs() < 1e-6 { continue; }
        let lo = |i: usize| ((a[i].min(b[i]).min(c[i]) * k).floor().max(0.0)) as usize;
        let hi = |i: usize, n: usize| ((a[i].max(b[i]).max(c[i]) * k).ceil().max(0.0) as usize).min(n);
        for y in lo(1)..hi(1, h) { for x in lo(0)..hi(0, w) {
            let p = [(x as f32 + 0.5) / k, (y as f32 + 0.5) / k];
            let u = ((b[0] - p[0]) * (c[1] - p[1]) - (c[0] - p[0]) * (b[1] - p[1])) / area;
            let v = ((c[0] - p[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (c[1] - p[1])) / area;
            let s = 1.0 - u - v;
            if u < -1e-4 || v < -1e-4 || s < -1e-4 { continue; }
            let z = a[2] * u + b[2] * v + c[2] * s;
            if face[y * w + x].is_some_and(|f| f.2 >= z) { continue; }
            let of = |m: &Vec<[f32; 3]>, i: usize| m[t[0]][i] * u + m[t[1]][i] * v + m[t[2]][i] * s;
            face[y * w + x] = Some(([of(&d.flat, 0), of(&d.flat, 1)], [of(&out, 0), of(&out, 1), of(&out, 2)], z));
        } }
    }
    let line = |ids: &[usize]| ids.iter().map(|&i| [d.flat[i][0], d.flat[i][1]]).collect::<Vec<_>>();
    let (eyes, brows, lips, mouth) = (EYES.map(|e| line(&e)), BROWS.map(|b| line(&b)), line(&LIPS), line(&MOUTH));
    let skin = MONK[l.tone.clamp(1, 10) - 1].map(linear);
    let hair = l.hair.map(linear);
    let (ls, lc) = l.lean.to_radians().sin_cos();
    let (cx, cy) = (l.at.x * l.width as f32, l.at.y * l.height as f32);
    // how much light skin takes more of where there is more blood, and more colour
    let (blood, brown) = ([0.10f32, 0.78, 0.62], [0.34f32, 0.55, 0.76]);
    let less = |c: [f32; 3], by: [f32; 3], much: f32| [0, 1, 2].map(|i| c[i] * (-by[i] * much).exp());
    let strand = |x: f32, y: f32| 0.75 + 0.35 * noise(x * 9.0 + noise(x, y * 0.4, 7) * 3.0, y * 0.5, 8) + 0.15 * noise(x * 25.0, y * 1.2, 9);
    // what grew since it was dyed
    let tinted = |v: f32| { let t = l.roots * rise(2.8, 4.2, v); hair.map(|c| c * (1.0 - 0.72 * t)) };
    let mut fine = vec![[0f32; 3]; w * h];
    let mut parts = vec![5u8; w * h];
    rows_of(&mut fine, &mut parts, w, |y, row, part| for (x, (o, which)) in row.iter_mut().zip(part).enumerate() {
        let (px, py) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
        // from the head's middle, upright, in centimetres
        let (dx, dy) = ((px - cx) / l.scale, (py - cy) / l.scale);
        let (u, v) = (dx * lc + dy * ls, dx * ls - dy * lc);
        // behind: a wall, a door's frame, tiles, a skirting board
        let mut c = [0.42, 0.45, 0.47];
        if l.lined {
            let (tx, ty) = (px / l.width as f32, py / l.height as f32);
            if ty > 0.62 { let g = |t: f32, n: f32| { let f = (t * n).fract(); f < 0.06 }; c = if g(tx, 12.0) || g(ty, 15.0) { [0.16, 0.16, 0.17] } else { [0.55, 0.52, 0.46] }; }
            for at in [0.14, 0.34, 0.66, 0.86] { if (tx - at).abs() < 0.008 { c = [0.10, 0.06, 0.04]; } }
            if (ty - 0.30).abs() < 0.006 { c = [0.12, 0.10, 0.09]; }
        }
        let grain = noise(px * 1.3, py * 1.3, 3) * 0.01;
        *which = 5;
        // shoulders, neck, the hair behind
        let chest = ((u / 15.0).powi(4) + ((v + 27.0) / 13.5).powi(4)) < 1.0;
        let neck = u.abs() < 4.3 + rise(-8.0, -14.0, v) * 2.0 && v < -2.0 && v > if l.body { -19.0 } else { -16.5 };
        let lit = |n: [f32; 3]| 0.30 + 0.75 * (n[0] * -0.35 + n[1] * -0.45 + n[2] * 0.82).max(0.0);
        if l.body {
            let cloth = |c: [f32; 3], n: u32| c.map(|v| v * (1.0 + 0.1 * noise(px * 0.9, py * 0.9, n) + 0.10 * noise(u * 0.5, v * 0.16, n + 30)));
            let round = |t: f32| lit([t.clamp(-0.95, 0.95), 0.0, (1.0 - t * t).max(0.08).sqrt()]);
            let (shirt, trousers) = ([0.07, 0.12, 0.22], [0.20, 0.19, 0.17]);
            let side = if u < 0.0 { -1.0 } else { 1.0 };
            let a = [u * side, v];
            for (i, (p, q, r0, r1, covered)) in limbs(l).into_iter().enumerate().rev() {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let t = (((a[0] - p[0]) * dx + (a[1] - p[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let (ox, oy) = (a[0] - p[0] - t * dx, a[1] - p[1] - t * dy);
                let r = r0 + (r1 - r0) * t;
                if ox.hypot(oy) < r { let s = round(ox * side / r); c = if covered { cloth(if i > 2 { trousers } else { shirt }, 4) } else { skin }.map(|v| v * s); *which = if covered { 3 } else { 1 }; }
            }
            let w = trunk(v);
            if a[0] < w { let s = round(u / w); c = cloth(if v < -66.0 { trousers } else { shirt }, 4).map(|v| v * s); *which = 3; }
        }
        let chest = chest && !l.body;
        if chest { c = [0.07, 0.12, 0.22].map(|v| v * (1.0 + 0.1 * noise(px * 0.9, py * 0.9, 4))); *which = 3; }
        if neck { let s = lit([(u / 5.5).clamp(-0.9, 0.9), 0.0, (1.0 - (u / 5.5).powi(2)).max(0.1).sqrt()]) * (0.55 + 0.35 * rise(-8.5, -12.0, v)); c = skin.map(|v| v * s); *which = 1;
            if l.hairy > 0.0 { for i in 0..44 { let n = |k: u32| hash(i, 3, k); let d = off(u, v, (-4.0 + 8.0 * n(1), -9.0 - 6.5 * n(2)), 4.0 + 1.6 * n(3), 0.5 + 0.6 * n(4)); c = c.map(|v| v * (1.0 - 0.6 * l.hairy * rise(0.05, 0.015, d))); } }
        }
        let back = (u / 8.6).powi(2) + ((v - 2.2) / 10.6).powi(2);
        if back < 1.0 && v > -7.0 { let s = strand(u, v) * (1.1 - 0.5 * back); c = tinted(v).map(|v| v * s.max(0.1)); *which = 0;
            // the parting, from the crown to the forehead
            if l.parting > 0.0 && v > 6.0 { let t = l.parting * rise(0.50, 0.30, (u - 0.4).abs()) * rise(6.0, 7.0, v); c = [0, 1, 2].map(|i| c[i] * (1.0 - t) + skin[i] * 0.75 * t); }
        }
        if l.strays > 0.0 && back > 0.9 && v > -5.0 {
            for i in 0..22 {
                let n = |k: u32| hash(i, 9, k);
                let a = -0.25 + 3.64 * (i as f32 + n(1)) / 22.0;
                let (x, y) = (8.45 * a.cos(), 2.2 + 10.4 * a.sin());
                let t = l.strays * rise(0.055, 0.025, off(u, v, (x, y), a + 1.5 * (n(2) - 0.5), 0.7 + 0.8 * n(3)));
                c = [0, 1, 2].map(|i| c[i] * (1.0 - t) + hair[i] * 0.8 * t);
            }
        }
        if let Some((p, n, _)) = face[y * w + x] {
            // the hair's edge over the forehead
            let edge = 7.0 - 0.045 * p[0] * p[0] + 0.25 * noise(p[0] * 2.0, 0.0, 5);
            let [fx, fy] = p;
            let mut a = skin;
            a = less(a, blood, 0.10 * noise(fx * 0.5, fy * 0.5, 11) + 0.10 * (bump((fx.abs() - 4.2).hypot(fy + 2.0), 1.8) + bump(fx.hypot(fy - 0.2), 1.0)));
            a = less(a, [1.0; 3], l.pores * (0.045 * noise(fx * 14.0, fy * 14.0, 12) + 0.03 * noise(fx * 30.0, fy * 30.0, 13)));
            a = less(a, blood, l.uneven * 0.16 * noise(fx * 2.6, fy * 2.6, 22));
            a = less(a, brown, l.uneven * 0.16 * noise(fx * 2.1, fy * 2.1, 23));
            for s in SPOTS { a = less(a, blood, l.spots * 0.75 * rise(s[2], s[2] * 0.45, (fx - s[0]).hypot(fy - s[1]))); }
            for s in MOLES { a = less(a, brown, l.moles * 2.2 * rise(s[2], s[2] * 0.6, (fx - s[0]).hypot(fy - s[1]))); }
            for e in 0..2 {
                let m = d.eye(e);
                let (ex, ey) = (fx - m[0], fy - m[1]);
                a = less(a, [0.55, 0.75, 0.65], l.circles * 0.55 * bump((ex / 1.5).hypot((ey + 1.05 - 0.10 * ex * ex) / 0.5), 1.0));
                // at the corners of the eyes
                let side = if e == 0 { -ex } else { ex };
                for i in 0..3 { let t = (i as f32 - 1.0) * 0.5; if side > 1.9 && side < 3.6 { a = less(a, [1.0; 3], l.lines * 0.35 * bump(ey - t * (side - 1.2) * 0.8, 0.06) * rise(1.9, 2.3, side) * rise(3.6, 2.9, side)); } }
            }
            for i in 0..3 { let at = 4.9 + 0.75 * i as f32; a = less(a, [1.0; 3], l.lines * 0.32 * bump(fy - at - 0.12 * (fx * 0.8 + i as f32).sin() + 0.02 * fx * fx, 0.07) * rise(4.6, 3.4, fx.abs())); }
            // from the nose to the corners of the mouth
            let fold = fx.abs() - (2.0 + 0.45 * (-1.6 - fy)).min(3.6);
            if fy < -1.6 && fy > -5.2 { a = less(a, [1.0; 3], l.lines * 0.40 * bump(fold, 0.10) * rise(-1.6, -2.2, fy) * rise(-5.2, -4.4, fy)); }
            if l.beard && fy < -2.9 + 0.12 * fx.abs() && inside(p, &lips) < -0.15 { let m = (0.55 + 0.45 * noise(fx * 12.0, fy * 5.0, 21)) * rise(0.0, 0.8, -2.9 + 0.12 * fx.abs() - fy); a = [0, 1, 2].map(|i| a[i] * (1.0 - m) + hair[i] * 0.9 * m); }
            let s = lit(n);
            let gloss = (n[0] * -0.20 + n[1] * -0.30 + n[2] * 0.93).max(0.0).powi(40) * l.shine * (0.12 + 0.5 * (bump(fx, 1.2) * rise(2.0, 5.5, fy) + bump(fx.hypot(fy + 0.9), 0.7)));
            c = a.map(|v| v * s + gloss);
            *which = 2;
            let m = inside(p, &lips);
            if m > 0.0 { let t = rise(0.0, 0.12, m); let red = less(skin, blood, 0.75); let red = less(red, brown, 0.25); c = [0, 1, 2].map(|i| c[i] * (1.0 - t) + red[i] * (s * (1.0 + 0.08 * noise(fx * 8.0, fy * 2.0, 15))) * t); }
            if l.open > 0.0 {
                let m = inside(p, &mouth);
                if m > 0.0 {
                    let top = d.flat[13][1];
                    let tooth = fy > top - 0.75;
                    let gap = ((fx / 0.72 + 0.5).fract() - 0.5).abs() > 0.47;
                    let t = if tooth { let y = l.yellow; [0.72, 0.68 * (1.0 - 0.14 * y), 0.60 * (1.0 - 0.45 * y)].map(|v| v * if gap { 0.55 } else { 1.0 } * (1.0 - 0.35 * (fx / 2.4).powi(2).min(1.0))) } else { [0.10, 0.02, 0.02] };
                    let a = rise(0.0, 0.05, m);
                    c = [0, 1, 2].map(|i| c[i] * (1.0 - a) + t[i] * a);
                }
            }
            for (e, eye) in eyes.iter().enumerate() {
                let m = inside(p, eye);
                if m < -0.14 { continue; }
                let c0 = d.eye(e);
                let r = (fx - c0[0]).hypot(fy - c0[1]);
                let mut t = [0.66, 0.64, 0.62].map(|v: f32| v * (1.0 - 0.25 * (r / 1.5).powi(2).min(1.0)));
                t = less(t, [0.05, 0.9, 0.8], l.veins * 0.45 * rise(0.1, 0.9, noise(fx * 6.0, fy * 9.0, 17).abs() + 0.3));
                if r < IRIS { let g = 0.7 + 0.5 * noise((fy - c0[1]).atan2(fx - c0[0]) * 9.0, r * 6.0, 18); t = [0.13, 0.065, 0.03].map(|v| v * g * (1.25 - 0.9 * rise(0.42, IRIS, r))); }
                if r < 0.23 { t = if l.red { [0.55, 0.03, 0.03] } else { [0.006; 3] }; }
                if (fx - c0[0] + 0.17).hypot(fy - c0[1] - 0.2) < 0.09 { t = [0.95; 3]; }
                let a = rise(-0.01, 0.03, m);
                c = [0, 1, 2].map(|i| c[i] * (1.0 - a) + t[i] * a);
                // the lashes' line, over the eye
                let lash = bump(m, 0.06) * rise(c0[1] - 0.05, c0[1] + 0.2, fy) + 0.35 * bump(m, 0.05);
                c = c.map(|v| v * (1.0 - 0.85 * lash.min(1.0)));
            }
            for b in &brows { let m = inside(p, b); if m > -0.1 { let t = rise(-0.1, 0.12, m) * (0.55 + 0.45 * noise(fx * 9.0 + fy * 5.0, fy * 2.0, 19)); c = [0, 1, 2].map(|i| c[i] * (1.0 - t) + hair[i] * s * t); } }
            if l.glasses { for e in 0..2 { let m = d.eye(e); let r = ((fx - m[0]) / 2.3).hypot((fy - m[1] + 0.1) / 1.7); if (r - 1.0).abs() < 0.07 { c = [0.02; 3]; *which = 4; } } if fx.abs() < 1.0 && (fy - 2.9).abs() < 0.12 { c = [0.02; 3]; *which = 4; } }
            if fy > edge { let t = rise(edge, edge + 0.5, fy); let s = strand(fx, fy); c = [0, 1, 2].map(|i| c[i] * (1.0 - t) + tinted(fy)[i] * s.max(0.1) * t); if t > 0.5 { *which = 0; } }
        }
        *o = c.map(|v| (v * (1.0 + grain)).max(0.0));
    });
    let mut rgb = vec![0; l.width * l.height * 3];
    for (i, o) in rgb.chunks_exact_mut(3).enumerate() {
        let (x, y) = (i % l.width, i / l.width);
        for (c, o) in o.iter_mut().enumerate() {
            let sum: f32 = (0..FINE * FINE).map(|j| fine[(y * FINE + j / FINE) * w + x * FINE + j % FINE][c]).sum();
            *o = shown(sum / (FINE * FINE) as f32);
        }
    }
    Made { width: l.width, height: l.height, rgb, found: truth(l, &d, &parts, w) }
}

fn truth(l: &Look, d: &Drawn, parts: &[u8], w: usize) -> Found {
    let (pw, ph) = d.size;
    let at = |p: (f32, f32)| At { x: step(p.0 / pw), y: step(p.1 / ph) };
    let mut points: Vec<At> = d.seen.iter().map(|p| at((p[0], p[1]))).collect();
    for e in 0..2 {
        let m = d.eye(e);
        points.push(at(d.on(m[0], m[1])));
        for (x, y) in [(IRIS, 0.0), (0.0, IRIS), (-IRIS, 0.0), (0.0, -IRIS)] { points.push(at(d.on(m[0] + x, m[1] + y))); }
    }
    debug_assert_eq!(points.len(), POINTS);
    let area = |mid: (f32, f32), half: f32| {
        let side = 128;
        let mut out = vec![0u8; side * side * PARTS.len()];
        for j in 0..side { for i in 0..side {
            let mut n = [0f32; 6];
            for s in 0..16 {
                let p = |v: usize, s: usize| (v as f32 + (s as f32 + 0.5) / 4.0) / side as f32 * 2.0 - 1.0;
                let (x, y) = ((mid.0 + p(i, s % 4) * half) * 2.0, (mid.1 + p(j, s / 4) * half) * 2.0);
                n[if x < 0.0 || y < 0.0 || x >= w as f32 || y as usize >= parts.len() / w { 5 } else { usize::from(parts[y as usize * w + x as usize]) }] += 1.0;
            }
            for (k, n) in n.iter().take(5).enumerate() { out[(k * side + j) * side + i] = (n / 16.0 * 15.0).round() as u8; }
        } }
        Area { mid: At { x: mid.0 / pw, y: mid.1 / ph }, half: half / pw, turn: 0.0, side, parts: out }
    };
    let mid = (l.at.x * pw, l.at.y * ph);
    // a body to its hips, as far as it is drawn
    let (ls, lc) = l.lean.to_radians().sin_cos();
    let whole: Vec<(usize, f32, f32)> = joints(l).iter().enumerate().filter(|(_, p)| p[1] != 0.0).flat_map(|(i, p)| [(i, p[0], p[1]), (i + 1, -p[0], p[1])]).chain([(0, 0.0, 0.0), (7, 7.5, 1.0), (8, -7.5, 1.0)]).collect();
    let mut joints = vec![At::default(); JOINTS];
    let mut seen = vec![0.0; JOINTS];
    for (i, x, y) in if l.body { whole } else { vec![(0, 0.0, 0.0), (11, 9.5, -15.0), (12, -9.5, -15.0), (23, 6.0, -52.0), (24, -6.0, -52.0)] } { let (x, y) = (x * lc + y * ls, y * lc - x * ls); joints[i] = At { x: step((mid.0 + x * l.scale) / pw), y: step((mid.1 - y * l.scale) / ph) }; seen[i] = 0.9; }
    Found { v: 1, people: vec![Person { face: Some(Face { at: points, round: area((mid.0, mid.1 - 1.0 * l.scale), 17.0 * l.scale) }), body: Some(Body { at: joints, seen, round: area((pw / 2.0, ph / 2.0), pw.max(ph) / 2.0) }) }] }
}
