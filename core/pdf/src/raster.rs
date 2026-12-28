//! Our own rasteriser: paths to pixels. No outside library: exact-area coverage accumulated per pixel
//! (the signed area each edge leaves in each pixel, summed along the row), folded for the non-zero and the
//! even-odd rule. Bounded: the bitmap's size is checked where it is made, a path's pieces are counted.
use crate::error::{Error, Result};

/// How new paint mixes with what is under it (11.3.5, the separable modes)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
    Exclusion,
    HardLight,
    SoftLight,
    ColorDodge,
    ColorBurn,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl Blend {
    pub fn named(n: &str) -> Blend {
        match n {
            "Multiply" => Blend::Multiply,
            "Screen" => Blend::Screen,
            "Overlay" => Blend::Overlay,
            "Darken" => Blend::Darken,
            "Lighten" => Blend::Lighten,
            "Difference" => Blend::Difference,
            "Exclusion" => Blend::Exclusion,
            "HardLight" => Blend::HardLight,
            "SoftLight" => Blend::SoftLight,
            "ColorDodge" => Blend::ColorDodge,
            "ColorBurn" => Blend::ColorBurn,
            "Hue" => Blend::Hue,
            "Saturation" => Blend::Saturation,
            "Color" => Blend::Color,
            "Luminosity" => Blend::Luminosity,
            _ => Blend::Normal,
        }
    }
    // backdrop b and source s, 0..=1
    fn mix(self, b: f64, s: f64) -> f64 {
        match self {
            Blend::Normal => s,
            Blend::Multiply => b * s,
            Blend::Screen => b + s - b * s,
            Blend::Overlay => if b <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) },
            Blend::Darken => b.min(s),
            Blend::Lighten => b.max(s),
            Blend::Difference => (b - s).abs(),
            Blend::Exclusion => b + s - 2.0 * b * s,
            Blend::HardLight => if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) },
            Blend::SoftLight => {
                if s <= 0.5 {
                    b - (1.0 - 2.0 * s) * b * (1.0 - b)
                } else {
                    let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                    b + (2.0 * s - 1.0) * (d - b)
                }
            }
            Blend::ColorDodge => if b == 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
            Blend::ColorBurn => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
            // the non-separable modes mix all three channels together (`blend_rgb`)
            Blend::Hue | Blend::Saturation | Blend::Color | Blend::Luminosity => s,
        }
    }

    /// Mixes `rgb` (0..=255 each) into one dot of a bitmap with coverage-and-alpha `k`
    pub fn put(self, dot: &mut [u8], rgb: [f64; 3], k: f64) {
        // most paint covers what is there
        if self == Blend::Normal && k == 1.0 {
            for (d, c) in dot.iter_mut().zip(rgb) {
                *d = ((c / 255.0).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
            return;
        }
        let b = [dot[0] as f64 / 255.0, dot[1] as f64 / 255.0, dot[2] as f64 / 255.0];
        let mixed = self.blend_rgb(b, [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0]);
        for i in 0..3 {
            let src = mixed[i].clamp(0.0, 1.0) * 255.0;
            dot[i] = (b[i] * 255.0 * (1.0 - k) + src * k + 0.5) as u8;
        }
    }

    /// The mix of a backdrop and a source colour, each of three channels (0..=1)
    pub fn blend_rgb(self, b: [f64; 3], s: [f64; 3]) -> [f64; 3] {
        match self {
            Blend::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
            Blend::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
            Blend::Color => set_lum(s, lum(b)),
            Blend::Luminosity => set_lum(b, lum(s)),
            _ => [self.mix(b[0], s[0]), self.mix(b[1], s[1]), self.mix(b[2], s[2])],
        }
    }
}

fn lum(c: [f64; 3]) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f64; 3]) -> f64 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn clip_color(c: [f64; 3]) -> [f64; 3] {
    let l = lum(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let mut c = c;
    if n < 0.0 {
        for v in &mut c { *v = l + (*v - l) * l / (l - n) }
    }
    if x > 1.0 {
        for v in &mut c { *v = l + (*v - l) * (1.0 - l) / (x - l) }
    }
    c
}

fn set_lum(c: [f64; 3], l: f64) -> [f64; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn set_sat(c: [f64; 3], s: f64) -> [f64; 3] {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|a, b| c[*b].partial_cmp(&c[*a]).unwrap_or(std::cmp::Ordering::Equal));
    let (hi, mid, lo) = (idx[0], idx[1], idx[2]);
    let mut out = [0.0; 3];
    if c[hi] > c[lo] {
        out[mid] = (c[mid] - c[lo]) * s / (c[hi] - c[lo]);
        out[hi] = s;
    }
    out
}

/// A bitmap of RGBA bytes (not premultiplied), made white and opaque
#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
    /// the mode new paint is mixed in
    pub blend: Blend,
    /// new paint leaves no trace: it belongs to a layer that is not shown
    pub off: bool,
}

impl Bitmap {
    pub fn new(width: usize, height: usize, max_pixels: u64) -> Result<Bitmap> {
        if width == 0 || height == 0 || (width as u64).saturating_mul(height as u64) > max_pixels {
            return Err(Error::Limit("the bitmap of a page"));
        }
        Ok(Bitmap { width, height, data: vec![255; width * height * 4], blend: Blend::Normal, off: false })
    }
    /// The bitmap as a PNG, packed quickly: it goes to the window beside it, and packing it small took longer
    /// than drawing the page. A page without colours, as most are, is one value a dot instead of four
    pub fn to_png(&self) -> Result<Vec<u8>> {
        // up to a few million bytes the window takes them sooner as they are than it unpacks them
        self.png(|bytes| if bytes < 4 << 20 { png::Compression::NoCompression } else { png::Compression::Fast })
    }

    /// The same in as few bytes as it goes, for a file that is kept
    pub fn to_small_png(&self) -> Result<Vec<u8>> {
        self.png(|_| png::Compression::Balanced)
    }

    fn png(&self, how: impl Fn(usize) -> png::Compression) -> Result<Vec<u8>> {
        let dots = self.data.chunks_exact(4);
        let clear = dots.clone().any(|p| p[3] != 255);
        let (kind, dots): (_, std::borrow::Cow<[u8]>) = if clear {
            (png::ColorType::Rgba, self.data.as_slice().into())
        } else if dots.clone().all(|p| p[0] == p[1] && p[1] == p[2]) {
            (png::ColorType::Grayscale, dots.map(|p| p[0]).collect())
        } else {
            (png::ColorType::Rgb, dots.flat_map(|p| [p[0], p[1], p[2]]).collect())
        };
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
            e.set_color(kind);
            e.set_depth(png::BitDepth::Eight);
            e.set_compression(how(dots.len()));
            let mut w = e.write_header().map_err(|_| Error::Limit("the picture could not be written"))?;
            w.write_image_data(&dots).map_err(|_| Error::Limit("the picture could not be written"))?;
        }
        Ok(out)
    }
    /// Mixes `rgb` (0..=255 each) into pixel byte offset `o` with coverage-and-alpha `k`, in the current mode
    pub fn put(&mut self, o: usize, rgb: [f64; 3], k: f64) {
        if self.off {
            return;
        }
        self.blend.put(&mut self.data[o..o + 4], rgb, k);
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    NonZero,
    EvenOdd,
}

pub type Point = (f64, f64);
/// A closed or open polyline
pub type Poly = Vec<Point>;

/// A clip: how much of each pixel is let through
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn all(width: usize, height: usize) -> Mask {
        Mask { width, height, data: vec![255; width * height] }
    }
    /// What a fill covers
    pub fn from_fill(width: usize, height: usize, polys: &[Poly], rule: Rule) -> Mask {
        Mask { width, height, data: coverage(width, height, polys, rule) }
    }
    /// Both: what both let through
    pub fn intersect(&mut self, o: &Mask) {
        for (a, b) in self.data.iter_mut().zip(&o.data) {
            *a = ((*a as u16 * *b as u16 + 127) / 255) as u8;
        }
    }
}

/// Coverage of `polys` (each treated as closed) over a `width` x `height` grid, 0 to 255
pub fn coverage(width: usize, height: usize, polys: &[Poly], rule: Rule) -> Vec<u8> {
    // signed area accumulation: one cell more per row for the edge at the far side
    let stride = width + 2;
    let mut acc = vec![0f32; stride * height];
    for p in polys {
        let n = p.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            line(&mut acc, stride, width, height, a, b);
        }
    }
    let mut out = vec![0u8; width * height];
    for y in 0..height {
        let mut sum = 0f32;
        for x in 0..width {
            sum += acc[y * stride + x];
            let c = match rule {
                Rule::NonZero => sum.abs().min(1.0),
                // fold: 0 at even winding, 1 at odd
                Rule::EvenOdd => {
                    let m = sum.abs() % 2.0;
                    if m > 1.0 { 2.0 - m } else { m }
                }
            };
            out[y * width + x] = (c * 255.0 + 0.5) as u8;
        }
    }
    out
}

// One edge's contribution (the exact-area method)
fn line(acc: &mut [f32], stride: usize, w: usize, h: usize, p0: Point, p1: Point) {
    if p0.1 == p1.1 || !p0.0.is_finite() || !p0.1.is_finite() || !p1.0.is_finite() || !p1.1.is_finite() {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0f32, p0, p1) } else { (-1.0f32, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    let y0 = p0.1.max(0.0);
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let y_end = p1.1.min(h as f64);
    if y0 >= y_end {
        return;
    }
    let mut y = y0 as usize;
    while (y as f64) < y_end {
        let dy = ((y + 1) as f64).min(y_end) - (y as f64).max(p0.1);
        let xnext = x + dxdy * dy;
        let d = (dy as f32) * dir;
        let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let row = y * stride;
        // clamp into the grid: what lies left of it still counts for the pixels it covers, right of it for none
        let cl = |v: f64| v.clamp(0.0, w as f64);
        let (x0c, x1c) = (cl(x0), cl(x1));
        let x0floor = x0c.floor();
        let x0i = x0floor as usize;
        let x1ceil = x1c.ceil();
        let x1i = x1ceil as usize;
        if x1i <= x0i + 1 {
            let xmf = (0.5 * (x0c + x1c) - x0floor) as f32;
            acc[row + x0i] += d - d * xmf;
            acc[row + x0i + 1] += d * xmf;
        } else {
            let s = 1.0 / (x1c - x0c);
            let x0f = (x0c - x0floor) as f32;
            let a0 = 0.5 * s as f32 * (1.0 - x0f) * (1.0 - x0f);
            let x1f = (x1c - x1ceil + 1.0) as f32;
            let am = 0.5 * s as f32 * x1f * x1f;
            acc[row + x0i] += d * a0;
            if x1i == x0i + 2 {
                acc[row + x0i + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s as f32 * (1.5 - x0f);
                acc[row + x0i + 1] += d * (a1 - a0);
                for xi in x0i + 2..x1i - 1 {
                    acc[row + xi] += d * s as f32;
                }
                let a2 = a1 + (x1i - x0i - 3) as f32 * s as f32;
                acc[row + x1i - 1] += d * (1.0 - a2 - am);
            }
            acc[row + x1i] += d * am;
        }
        x = xnext;
        y += 1;
    }
}

impl Bitmap {
    /// Paints `rgb` with `alpha` (0 to 1) where `polys` cover, through `clip`. Only the box the shapes lie in is worked on
    pub fn fill(&mut self, polys: &[Poly], rule: Rule, rgb: [u8; 3], alpha: f64, clip: Option<&Mask>) {
        if self.off {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in polys {
            for &(x, y) in p {
                if x.is_finite() && y.is_finite() {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x0 > x1 || y0 > y1 {
            return;
        }
        let bx0 = (x0.floor().max(0.0)) as usize;
        let by0 = (y0.floor().max(0.0)) as usize;
        let bx1 = (x1.ceil().min(self.width as f64)).max(0.0) as usize;
        let by1 = (y1.ceil().min(self.height as f64)).max(0.0) as usize;
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let (w, h) = (bx1 - bx0, by1 - by0);
        let moved: Vec<Poly> = polys.iter().map(|p| p.iter().map(|&(x, y)| (x - bx0 as f64, y - by0 as f64)).collect()).collect();
        let cov = coverage(w, h, &moved, rule);
        let a = alpha.clamp(0.0, 1.0);
        for cy in 0..h {
            for cx in 0..w {
                let c = cov[cy * w + cx];
                if c == 0 {
                    continue;
                }
                let i = (by0 + cy) * self.width + bx0 + cx;
                let mut k = c as f64 / 255.0 * a;
                if let Some(m) = clip {
                    k *= m.data[i] as f64 / 255.0;
                }
                if k <= 0.0 {
                    continue;
                }
                self.put(i * 4, [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64], k);
            }
        }
    }

    /// Paints through a coverage grid of the bitmap's size
    pub fn paint(&mut self, cov: &[u8], rgb: [u8; 3], alpha: f64, clip: Option<&Mask>) {
        if self.off {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        for (i, c) in cov.iter().enumerate() {
            if *c == 0 {
                continue;
            }
            let mut k = *c as f64 / 255.0 * a;
            if let Some(m) = clip {
                k *= m.data[i] as f64 / 255.0;
            }
            if k <= 0.0 {
                continue;
            }
            let o = i * 4;
            for (px, c) in self.data[o..o + 3].iter_mut().zip(rgb) {
                *px = (*px as f64 * (1.0 - k) + c as f64 * k + 0.5) as u8;
            }
        }
    }
}

// ---- paths ----

/// A path as the content stream builds it, in device space once transformed
#[derive(Clone, Debug, Default)]
pub struct Path {
    /// finished subpaths, each with whether it was closed
    pub subs: Vec<(Poly, bool)>,
    cur: Poly,
    start: Point,
}

const MAX_POINTS: usize = 4_000_000;

impl Path {
    pub fn is_empty(&self) -> bool {
        self.subs.is_empty() && self.cur.is_empty()
    }
    pub fn move_to(&mut self, p: Point) {
        self.finish(false);
        self.cur.push(p);
        self.start = p;
    }
    pub fn line_to(&mut self, p: Point) {
        if self.cur.is_empty() {
            self.move_to(p);
        } else if self.total() < MAX_POINTS {
            self.cur.push(p);
        }
    }
    pub fn curve_to(&mut self, c1: Point, c2: Point, p: Point) {
        let Some(&p0) = self.cur.last() else { return self.move_to(p) };
        // subdivided so that the flat pieces stay within a tenth of a pixel of the curve: by the largest second difference
        let dd1 = ((p0.0 - 2.0 * c1.0 + c2.0).powi(2) + (p0.1 - 2.0 * c1.1 + c2.1).powi(2)).sqrt();
        let dd2 = ((c1.0 - 2.0 * c2.0 + p.0).powi(2) + (c1.1 - 2.0 * c2.1 + p.1).powi(2)).sqrt();
        let n = ((0.75 * dd1.max(dd2) / 0.02).sqrt().ceil() as usize).clamp(2, 400);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let x = u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p.0;
            let y = u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p.1;
            self.line_to((x, y));
        }
    }
    pub fn close(&mut self) {
        if !self.cur.is_empty() {
            let s = self.start;
            self.finish(true);
            self.cur.push(s);
            self.start = s;
        }
    }
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.move_to((x, y));
        self.line_to((x + w, y));
        self.line_to((x + w, y + h));
        self.line_to((x, y + h));
        self.close();
    }
    fn finish(&mut self, closed: bool) {
        if !self.cur.is_empty() {
            self.subs.push((std::mem::take(&mut self.cur), closed));
        }
    }
    fn total(&self) -> usize {
        self.subs.iter().map(|s| s.0.len()).sum::<usize>() + self.cur.len()
    }
    /// All the subpaths, the open one included
    pub fn polys(&self) -> Vec<(Poly, bool)> {
        let mut v = self.subs.clone();
        if !self.cur.is_empty() {
            v.push((self.cur.clone(), false));
        }
        v
    }
    /// The last point
    pub fn last(&self) -> Option<Point> {
        self.cur.last().copied()
    }
    pub fn clear(&mut self) {
        *self = Path::default();
    }
}

fn dist(a: Point, b: Point) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

// ---- strokes ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug)]
pub struct Stroke {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f64,
    pub dash: Vec<f64>,
    pub phase: f64,
}

/// The polygons (to be filled non-zero) that a stroke of `subs` covers
pub fn stroke(subs: &[(Poly, bool)], s: &Stroke) -> Vec<Poly> {
    let half = (s.width.max(0.0)) / 2.0;
    // a hairline is drawn about a pixel wide
    let half = if half < 0.35 { 0.35 } else { half };
    let mut out: Vec<Poly> = vec![];
    for (pts, closed) in subs {
        let mut pts: Poly = pts.clone();
        pts.dedup_by(|a, b| dist(*a, *b) < 1e-9);
        if *closed && pts.len() > 1 && dist(pts[0], *pts.last().unwrap_or(&pts[0])) < 1e-9 {
            pts.pop();
        }
        if pts.len() == 1 {
            // a point: a dot for round and square caps
            if s.cap != Cap::Butt {
                dot(&mut out, pts[0], half, s.cap == Cap::Round);
            }
            continue;
        }
        let pieces: Vec<(Poly, bool)> = if s.dash.iter().any(|d| *d > 0.0) && s.dash.iter().all(|d| *d >= 0.0) { dashes(&pts, *closed, &s.dash, s.phase) } else { vec![(pts.clone(), *closed)] };
        for (p, c) in pieces {
            one(&mut out, &p, c, half, s);
        }
    }
    // overlapping pieces must not cancel: all wound the same way
    for poly in out.iter_mut() {
        let area: f64 = poly.iter().zip(poly.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        if area < 0.0 {
            poly.reverse();
        }
    }
    out
}

fn dot(out: &mut Vec<Poly>, c: Point, half: f64, round: bool) {
    if round {
        out.push(circle(c, half));
    } else {
        out.push(vec![(c.0 - half, c.1 - half), (c.0 + half, c.1 - half), (c.0 + half, c.1 + half), (c.0 - half, c.1 + half)]);
    }
}

fn circle(c: Point, r: f64) -> Poly {
    let n = ((r * 8.0).ceil() as usize).clamp(24, 96);
    (0..n).map(|i| { let a = i as f64 / n as f64 * std::f64::consts::TAU; (c.0 + r * a.cos(), c.1 + r * a.sin()) }).collect()
}

fn one(out: &mut Vec<Poly>, p: &[Point], closed: bool, half: f64, s: &Stroke) {
    let n = p.len();
    if n < 2 {
        return;
    }
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let len = dist(a, b);
        if len < 1e-12 {
            continue;
        }
        let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let (nx, ny) = (-dy * half, dx * half);
        let (mut a2, mut b2) = (a, b);
        // caps at the ends of an open subpath
        if !closed && s.cap == Cap::Square {
            if i == 0 { a2 = (a.0 - dx * half, a.1 - dy * half); }
            if i == segs - 1 { b2 = (b.0 + dx * half, b.1 + dy * half); }
        }
        out.push(vec![(a2.0 + nx, a2.1 + ny), (b2.0 + nx, b2.1 + ny), (b2.0 - nx, b2.1 - ny), (a2.0 - nx, a2.1 - ny)]);
        if !closed && s.cap == Cap::Round {
            if i == 0 { out.push(circle(a, half)); }
            if i == segs - 1 { out.push(circle(b, half)); }
        }
        // the join at b, with the next segment
        let has_next = closed || i + 1 < segs;
        if has_next {
            let c = p[(i + 2) % n];
            join(out, a, b, c, half, s);
        }
    }
}

fn join(out: &mut Vec<Poly>, a: Point, b: Point, c: Point, half: f64, s: &Stroke) {
    let (l1, l2) = (dist(a, b), dist(b, c));
    if l1 < 1e-12 || l2 < 1e-12 {
        return;
    }
    let (d1, d2) = (((b.0 - a.0) / l1, (b.1 - a.1) / l1), ((c.0 - b.0) / l2, (c.1 - b.1) / l2));
    let cross = d1.0 * d2.1 - d1.1 * d2.0;
    if cross.abs() < 1e-9 && d1.0 * d2.0 + d1.1 * d2.1 > 0.0 {
        return;
    }
    if s.join == Join::Round {
        out.push(circle(b, half));
        return;
    }
    // the outer side of the turn
    let sign = if cross > 0.0 { -1.0 } else { 1.0 };
    let n1 = (-d1.1 * half * sign, d1.0 * half * sign);
    let n2 = (-d2.1 * half * sign, d2.0 * half * sign);
    let (p1, p2) = ((b.0 + n1.0, b.1 + n1.1), (b.0 + n2.0, b.1 + n2.1));
    let mut poly = vec![b, p1];
    if s.join == Join::Miter {
        // the miter's tip, when its length is within the limit
        let cos_t = d1.0 * d2.0 + d1.1 * d2.1;
        let sin_half = ((1.0 - cos_t) / 2.0).max(0.0).sqrt();
        // length of the miter over the width: 1 / sin(half the angle between the segments)
        let angle_half = (std::f64::consts::PI - (cos_t.clamp(-1.0, 1.0)).acos()) / 2.0;
        let _ = sin_half;
        if angle_half.sin() > 1e-6 && 1.0 / angle_half.sin() <= s.miter_limit {
            let mid = (n1.0 + n2.0, n1.1 + n2.1);
            let m2 = mid.0 * mid.0 + mid.1 * mid.1;
            if m2 > 1e-12 {
                let k = 2.0 * half * half / m2;
                poly.push((b.0 + mid.0 * k, b.1 + mid.1 * k));
            }
        }
    }
    poly.push(p2);
    out.push(poly);
}

fn dashes(p: &[Point], closed: bool, dash: &[f64], phase: f64) -> Vec<(Poly, bool)> {
    let total: f64 = dash.iter().sum();
    if total <= 0.0 {
        return vec![(p.to_vec(), closed)];
    }
    let mut pts = p.to_vec();
    if closed {
        pts.push(p[0]);
    }
    let mut out: Vec<(Poly, bool)> = vec![];
    let mut idx = 0usize;
    let mut left = dash[0];
    let mut on = true;
    // the phase moves the start along the pattern
    let mut ph = phase.rem_euclid(total * if dash.len() % 2 == 1 { 2.0 } else { 1.0 });
    while ph > 0.0 {
        if ph >= left {
            ph -= left;
            idx = (idx + 1) % dash.len();
            left = dash[idx];
            on = !on;
        } else {
            left -= ph;
            ph = 0.0;
        }
    }
    let mut cur: Poly = if on { vec![pts[0]] } else { vec![] };
    let mut pieces = 0usize;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = dist(a, b);
        let mut t = 0.0;
        while len - t > left {
            t += left;
            let q = (a.0 + (b.0 - a.0) * t / len, a.1 + (b.1 - a.1) * t / len);
            if on {
                cur.push(q);
                out.push((std::mem::take(&mut cur), false));
            } else {
                cur = vec![q];
            }
            pieces += 1;
            if pieces > 100_000 {
                return out;
            }
            idx = (idx + 1) % dash.len();
            left = dash[idx].max(1e-6);
            on = !on;
        }
        left -= len - t;
        if on {
            cur.push(b);
        }
    }
    if on && cur.len() > 1 {
        out.push((cur, false));
    }
    out
}
