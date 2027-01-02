//! How much light becomes how much: the exact sums of Contrast, Highlights,
//! Shadows, Whites, Blacks and the curves, each on a picture's levels (sRGB's
//! curve, 0 black, 1 white, and on past both ends). Every one rises
//! everywhere, so no two lights change places however far the sliders go; and
//! a table of them, which is what is looked up for each pixel.
use super::fast;

/// sRGB's curve, straight on below black; above white it goes on.
pub fn level(v: f64) -> f64 { if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }
pub fn light(y: f64) -> f64 { if y <= 0.040_45 { y / 12.92 } else { ((y + 0.055) / 1.055).powf(2.4) } }

/// Of middle grey, where Contrast turns.
const MIDDLE: f64 = 0.461_356;

/// `k` from -1 to 1.
pub fn contrast(y: f64, k: f64) -> f64 {
    // Barron's bias and gain: through 0, the middle and 1, as steep as `s` there
    let s = 1.8f64.powf(k);
    if y <= 0.0 { y / s }
    else if y < MIDDLE { MIDDLE * y / (y + s * (MIDDLE - y)) }
    else if y < 1.0 { (1.0 - MIDDLE) * (y - 1.0) / (1.0 - y - s * (MIDDLE - y)) + 1.0 }
    else { 1.0 + (y - 1.0) / s }
}
pub fn whites(y: f64, k: f64) -> f64 { if y <= 0.0 { y } else if y < 1.0 { y + 0.25 * k * y * y * y } else { 1.0 + 0.25 * k + (y - 1.0) * (1.0 + 0.75 * k) } }
pub fn blacks(y: f64, k: f64) -> f64 { let b = 0.12 * k; if y <= 0.0 { y * (1.0 - 6.0 * b) + b } else if y < 1.0 { y + b * (1.0 - y).powi(6) } else { y } }

/// On the surroundings' light: the darker half, black and white staying.
pub fn shadows(y: f64, k: f64) -> f64 {
    if !(0.0..1.0).contains(&y) { return y * if y < 0.0 { 1.0 + k * if k > 0.0 { 1.4 } else { 0.8 } } else { 1.0 }; }
    y + k * if k > 0.0 { 1.4 } else { 0.8 } * y * (1.0 - y).powi(4)
}
/// The brighter half. `top`, the photo's brightest level: where that is past
/// white (Exposure), what is past it comes back below it.
pub fn highlights(y: f64, k: f64, top: f64) -> f64 {
    let (from, mut y) = (0.6, y);
    if k < 0.0 && top > 1.0 && y > from {
        let (x, most) = (y - from, top - from);
        let back = x / (1.0 + x * (1.0 / (1.0 - from) - 1.0 / most));
        y += -k * (from + back - y);
    }
    if !(0.0..1.0).contains(&y) { return y; }
    y + k * if k > 0.0 { 0.8 } else { 1.4 } * (1.0 - y) * y.powi(4)
}

/// A curve through its points, rising wherever they rise and never past them
/// between two (Fritsch and Carlson's); straight on outside them.
pub struct Points(Vec<[f64; 3]>); // x, y, slope
impl Points {
    pub fn new(at: &[[f32; 2]]) -> Self {
        let p: Vec<[f64; 2]> = at.iter().map(|p| p.map(f64::from)).collect();
        let n = p.len();
        let d: Vec<f64> = p.windows(2).map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0])).collect();
        let m: Vec<f64> = (0..n).map(|i| {
            if n < 2 { return 1.0; }
            if i == 0 { return d[0]; }
            if i == n - 1 { return d[n - 2]; }
            if d[i - 1] * d[i] <= 0.0 { return 0.0; }
            let (a, b) = (p[i][0] - p[i - 1][0], p[i + 1][0] - p[i][0]);
            3.0 * (a + b) / ((2.0 * b + a) / d[i - 1] + (b + 2.0 * a) / d[i])
        }).collect();
        // an end's slope is no steeper than keeps its piece rising
        Self(p.iter().zip(m).map(|(p, m)| [p[0], p[1], m]).collect())
    }
    pub fn at(&self, x: f64) -> f64 {
        let (Some(a), Some(z)) = (self.0.first(), self.0.last()) else { return x };
        if x <= a[0] { return a[1] + if x < 0.0 { x - a[0].min(0.0) } else { 0.0 }; }
        if x >= z[0] { return z[1] + (x - z[0].max(1.0)).max(0.0); }
        let i = self.0.partition_point(|p| p[0] <= x);
        let ([x0, y0, m0], [x1, y1, m1]) = (self.0[i - 1], self.0[i]);
        let (h, t) = (x1 - x0, (x - x0) / (x1 - x0));
        let (t2, t3) = (t * t, t * t * t);
        y0 * (2.0 * t3 - 3.0 * t2 + 1.0) + h * m0 * (t3 - 2.0 * t2 + t) + y1 * (3.0 * t2 - 2.0 * t3) + h * m1 * (t3 - t2)
    }
}

/// A function of light looked up by the light's logarithm, straight between
/// its entries: `PER` to a stop, from `LEAST` stops on.
pub struct Table(Vec<f32>);
const PER: f32 = 128.0;
const LEAST: f32 = -12.0;
const MANY: usize = 128 * 20;
/// So little light is added before its logarithm is taken that black has one.
pub const FLOOR: f32 = 1.0 / 2048.0;
/// The logarithm every table and every measurement here is by.
#[inline(always)]
pub fn stops(light: f32) -> f32 { fast::log2(light.max(0.0) + FLOOR) }
impl Table {
    pub fn new(f: impl Fn(f64) -> f64) -> Self { Self((0..=MANY + 1).map(|i| f((i as f64 / f64::from(PER) + f64::from(LEAST)).exp2() - f64::from(FLOOR)) as f32).collect()) }
    /// At so much light each; past either end as at it.
    #[inline(always)]
    pub fn row(&self, light: &super::Row) -> super::Row {
        let mut x = *light;
        for v in &mut x { *v = ((stops(*v) - LEAST) * PER).clamp(0.0, MANY as f32); }
        between(&self.0, x)
    }
}

/// `t` at each of `x`, which are places in it from 0 to its last but one,
/// straight between two.
#[inline(always)]
pub(super) fn between(t: &[f32], x: super::Row) -> super::Row {
    let last = t.len() - 2;
    x.map(|x| { let i = (x as usize).min(last); let (a, b) = (t[i], t[i + 1]); a + (b - a) * (x - i as f32) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_lights_change_places_however_far_the_sliders_go() {
        for k in [-1.0, -0.5, 0.0, 0.3, 1.0] {
            for top in [0.8, 1.0, 1.4, 2.0] {
                let all: [Box<dyn Fn(f64) -> f64>; 5] = [Box::new(move |y| contrast(y, k)), Box::new(move |y| whites(y, k)), Box::new(move |y| blacks(y, k)), Box::new(move |y| shadows(y, k)), Box::new(move |y| highlights(y, k, top))];
                for (n, f) in all.iter().enumerate() {
                    let mut was = f(-0.2);
                    for i in -1999..25_000 {
                        let now = f(f64::from(i) / 10_000.0);
                        assert!(now > was && now - was < 4e-4, "{n} {k} {top}: {i} {was} {now}");
                        was = now;
                    }
                }
            }
        }
        for y in [0.0, 0.2, MIDDLE, 0.7, 1.0] { for f in [contrast, whites, blacks, shadows] { assert!((f(y, 0.0) - y).abs() < 1e-12); } }
    }

    #[test]
    fn highlights_keep_white_white_and_bring_back_what_is_past_it() {
        assert_eq!(highlights(1.0, -1.0, 1.0), 1.0);
        assert!(highlights(0.85, -1.0, 1.0) < 0.75);
        assert!((highlights(1.5, -1.0, 1.5) - 1.0).abs() < 1e-9 && highlights(1.3, -1.0, 1.5) < 0.98);
        assert_eq!(highlights(1.5, 0.0, 1.5), 1.5);
    }

    #[test]
    fn a_curve_goes_through_its_points_and_not_past_them() {
        let c = Points::new(&[[0.0, 0.1], [0.3, 0.1], [0.5, 0.9], [1.0, 0.95]]);
        for (x, y) in [(0.0, 0.1), (0.3, 0.1), (0.5, 0.9), (1.0, 0.95)] { assert!((c.at(x) - y).abs() < 1e-7); }
        let mut was = c.at(0.0);
        for i in 1..=1000 { let y = c.at(f64::from(i) / 1000.0); assert!(y >= was - 1e-9 && (0.0999..=0.9501).contains(&y)); was = y; }
        let same = Points::new(&[[0.0, 0.0], [1.0, 1.0]]);
        for x in [-0.1, 0.0, 0.25, 1.0, 1.7] { assert!((same.at(x) - x).abs() < 1e-9, "{x} {}", same.at(x)); }
    }

    #[test]
    fn the_table_is_as_good_as_the_sum() {
        for k in [-1.0, 1.0] {
            let f = |v: f64| light(blacks(whites(contrast(level(v), k), k), k));
            let t = Table::new(f);
            let all: Vec<f32> = (0..100_096).map(|i| i as f32 / 25_000.0).collect();
            for some in all.as_chunks::<{ crate::adjust::PIECE }>().0 {
                for (v, to) in some.iter().zip(t.row(some)) {
                    let (a, b) = (level(f(f64::from(*v))), level(f64::from(to)));
                    assert!((a - b).abs() * 255.0 < 0.05, "{k} {v}: {a} {b}");
                }
            }
        }
    }
}
