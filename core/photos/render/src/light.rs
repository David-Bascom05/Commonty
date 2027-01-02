//! A picture as the editor's stages see it (photos.md, Adjust: the spec):
//! linear light in Rec. 2020's colours, which are wider than a screen's, each
//! a float. Nothing is cut off at 0 or 1 until it is a screen's picture again.
use image::RgbImage;

/// `px` row by row; 1.0 in each colour is the white of the file it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub px: Vec<[f32; 3]>,
}

pub(crate) type Matrix = [[f64; 3]; 3];
// BT.2087's, from BT.709's primaries (sRGB's) to BT.2020's, both of white D65
pub(crate) const WIDE: Matrix = [[0.627_403_9, 0.329_283_0, 0.043_313_1], [0.069_097_3, 0.919_540_4, 0.011_362_3], [0.016_391_4, 0.088_013_3, 0.895_595_3]];
pub(crate) const NARROW: Matrix = inverse(WIDE);

pub(crate) const fn inverse(m: Matrix) -> Matrix {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [[(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
     [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
     [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det]]
}
const fn single(m: Matrix) -> [[f32; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    let mut i = 0;
    while i < 9 { out[i / 3][i % 3] = m[i / 3][i % 3] as f32; i += 1; }
    out
}
const TO_WIDE: [[f32; 3]; 3] = single(WIDE);
const TO_SCREEN: [[f32; 3]; 3] = single(NARROW);
#[inline(always)]
pub(crate) fn through(m: &[[f32; 3]; 3], p: [f32; 3]) -> [f32; 3] { [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2]) }

fn linear(v: f64) -> f64 { if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }

// sRGB's curve both ways: each level's light, the light from which a level is
// the next one, and where to begin looking for it
struct Curve { light: [f32; 256], next: [f32; 256], from: [u8; BINS + 1] }
// light falls into them by its logarithm, near enough: a float's own bits,
// 256 to a stop, for 13 stops down from white. No two levels begin in one
const BINS: usize = 13 * 256;
const SHIFT: u32 = 15;
const DARK: f32 = 1.0 / 8192.0;
#[inline(always)]
fn bin(v: f32) -> usize { ((v.to_bits() - DARK.to_bits()) >> SHIFT) as usize }
fn curve() -> Curve {
    let light = std::array::from_fn(|i| linear(i as f64 / 255.0) as f32);
    let next: [f32; 256] = std::array::from_fn(|i| if i == 255 { f32::INFINITY } else { linear((i as f64 + 0.5) / 255.0) as f32 });
    let mut l = 0;
    let from = std::array::from_fn(|b| { while next[l] <= f32::from_bits(DARK.to_bits() + ((b as u32) << SHIFT)) { l += 1; } l as u8 });
    Curve { light, next, from }
}
impl Curve {
    // the level nearest to that much light; less than none is none, more than
    // all is all, and what is no number is none
    #[inline(always)]
    fn level(&self, v: f32) -> u8 {
        // (written so that no number, too, is the darkest)
        let v = if v > DARK { v } else { DARK }.min(1.0);
        let l = self.from[bin(v).min(BINS)];
        l + u8::from(v >= self.next[l as usize])
    }
}

/// What a screen shows of light: what is past its white, its black or its
/// colours is cut off.
pub(crate) struct Screen(Curve);
impl Default for Screen { fn default() -> Self { Self(curve()) } }
impl Screen {
    #[inline(always)]
    pub fn row(&self, px: &mut crate::adjust::Piece, out: &mut [[u8; 3]]) {
        crate::adjust::all(px, |p| through(&TO_SCREEN, p));
        for (i, o) in out.iter_mut().enumerate() { *o = [self.0.level(px[0][i]), self.0.level(px[1][i]), self.0.level(px[2][i])]; }
    }
}

/// `f` over the rows of `out` in parts, one a thread: the first row of each
/// part, and its pixels.
pub fn rows<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let height = out.len() / width.max(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(height.div_ceil(64)).clamp(1, 16);
    if threads == 1 { f(0, out); return; }
    let each = height.div_ceil(threads);
    std::thread::scope(|s| for (i, part) in out.chunks_mut(each * width).enumerate() { let f = &f; s.spawn(move || f(i * each, part)); });
}

impl Picture {
    /// Of a screen's picture (sRGB).
    pub fn of(img: &RgbImage) -> Self {
        let (c, w) = (curve(), img.width() as usize);
        let mut px = vec![[0f32; 3]; w * img.height() as usize];
        let raw = img.as_raw();
        rows(&mut px, w, |y, part| {
            for (p, q) in part.iter_mut().zip(raw[y * w * 3..].chunks_exact(3)) { *p = through(&TO_WIDE, [c.light[q[0] as usize], c.light[q[1] as usize], c.light[q[2] as usize]]); }
        });
        Self { width: img.width(), height: img.height(), px }
    }

    /// As a screen shows it: here, and only here, what is past its white,
    /// its black or its colours is cut off.
    pub fn shown(&self) -> RgbImage {
        let (s, w) = (Screen::default(), self.width as usize);
        let mut out = vec![[0u8; 3]; self.px.len()];
        rows(&mut out, w, |y, part| {
            let mut px = [[0.0; crate::adjust::PIECE]; 3];
            for (out, p) in part.chunks_mut(crate::adjust::PIECE).zip(self.px[y * w..].chunks(crate::adjust::PIECE)) {
                for (i, p) in p.iter().enumerate().take(out.len()) { [px[0][i], px[1][i], px[2][i]] = *p; }
                s.row(&mut px, out);
            }
        });
        RgbImage::from_raw(self.width, self.height, out.into_flattened()).unwrap_or_default()
    }

    /// Each pixel through `f`, which is told nothing of its place.
    pub fn each(&mut self, f: impl Fn([f32; 3]) -> [f32; 3] + Sync) {
        rows(&mut self.px, self.width as usize, |_, part| for p in part { *p = f(*p); });
    }

    /// Made smaller, `long` its longer side, each pixel the mean light of what
    /// it stands for. Never larger.
    pub fn small(&self, long: u32) -> Picture {
        let (w, h) = (self.width, self.height);
        let most = w.max(h);
        if most <= long { return self.clone(); }
        let to = |n: u32| ((u64::from(n) * u64::from(long) + u64::from(most) / 2) / u64::from(most)).max(1) as u32;
        let (sw, sh) = (to(w), to(h));
        // what part of each line goes into each smaller one
        let parts = |n: u32, s: u32| -> Vec<(usize, Vec<f32>)> {
            let k = f64::from(n) / f64::from(s);
            (0..s).map(|i| {
                let (a, b) = (f64::from(i) * k, (f64::from(i + 1) * k).min(f64::from(n)));
                let (x0, x1) = (a.floor() as usize, (b.ceil() as usize).min(n as usize));
                (x0, (x0..x1).map(|x| ((b.min(x as f64 + 1.0) - a.max(x as f64)) / (b - a)) as f32).collect())
            }).collect()
        };
        let (across, down) = (parts(w, sw), parts(h, sh));
        let mut px = vec![[0f32; 3]; sw as usize * sh as usize];
        rows(&mut px, sw as usize, |y, part| {
            let mut line = vec![[0f32; 3]; w as usize];
            for (row, out) in part.chunks_exact_mut(sw as usize).enumerate() {
                let (y0, much) = &down[y + row];
                line.fill([0.0; 3]);
                for (i, m) in much.iter().enumerate() {
                    for (l, p) in line.iter_mut().zip(&self.px[(y0 + i) * w as usize..]) { for k in 0..3 { l[k] += m * p[k]; } }
                }
                for (o, (x0, much)) in out.iter_mut().zip(&across) {
                    for (m, l) in much.iter().zip(&line[*x0..]) { for k in 0..3 { o[k] += m * l[k]; } }
                }
            }
        });
        Picture { width: sw, height: sh, px }
    }
}

/// How much light a colour is, to the eye (Rec. 2020's).
#[inline(always)]
pub fn luminance(p: [f32; 3]) -> f32 { 0.262_700_2 * p[0] + 0.677_998_07 * p[1] + 0.059_301_715 * p[2] }

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_screens_picture_goes_there_and_back_as_it_was() {
        // every level of each colour beside many of the others
        let img = RgbImage::from_fn(256, 289, |x, y| Rgb([x as u8, (y % 17 * 15 + 7) as u8, (y / 17 * 15) as u8]));
        assert_eq!(Picture::of(&img).shown(), img);
        let white = Picture::of(&RgbImage::from_pixel(1, 1, Rgb([255; 3]))).px[0];
        assert!(white.iter().all(|v| (v - 1.0).abs() < 1e-5), "{white:?}");
    }

    #[test]
    fn a_level_is_the_nearest_one() {
        let c = curve();
        for i in 0..200_000u32 {
            let v = f64::from(i) / 199_999.0;
            let exact = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } * 255.0;
            assert!((f64::from(c.level(v as f32)) - exact).abs() <= 0.501, "{v}: {exact}");
        }
        assert_eq!([c.level(-3.0), c.level(9.0), c.level(f32::INFINITY), c.level(f32::NAN)], [0, 255, 255, 0]);
    }

    #[test]
    fn a_smaller_one_has_the_light_of_the_whole() {
        let p = Picture { width: 1000, height: 700, px: (0..700_000).map(|i| [(i % 7) as f32, (i % 1000) as f32 / 1000.0, (i / 1000) as f32]).collect() };
        let s = p.small(512);
        assert_eq!((s.width, s.height), (512, 358));
        let mean = |p: &Picture, k: usize| p.px.iter().map(|c| f64::from(c[k])).sum::<f64>() / p.px.len() as f64;
        for k in 0..3 { assert!((mean(&p, k) - mean(&s, k)).abs() < 0.01 * mean(&p, k), "{k}"); }
        assert_eq!(p.small(1000), p);
    }
}
