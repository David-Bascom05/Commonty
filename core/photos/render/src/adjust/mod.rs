//! Adjust's light and colour (photos.md, Adjust: the spec), one pixel at a
//! time and in one pass: haze, temperature, tint and exposure as light; then
//! the surroundings' light by Highlights and Shadows, and what stands out of
//! it by Clarity; then the whole photo's by Contrast, Whites, Blacks and the
//! curve of light; then colour, in Ottosson's OKLab: the mixer, Vibrance,
//! Saturation; and last the curves of red, green and blue.
//! Nothing is cut off. What is asked of a place's surroundings or of the
//! photo as a whole is measured on the whole photo at one size (`See::small`).
pub mod around;
pub mod auto;
pub mod detail;
pub mod fast;
pub mod graph;
pub mod tone;

use crate::light::{luminance, rows, through, Matrix, Picture, NARROW, WIDE};
use around::{between, Around};
use commonty_photos_core::{adjust::{self, Curves, Mixer}, recipe::Recipe, tools::Tool};
use std::sync::{Arc, Mutex};
use tone::{level, light, Table};

/// The tools drawn here, in one pass.
pub const TOOLS: &[&str] = &["exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation", "clarity", "dehaze", "curves", "mixer"];

/// How they are set: sliders from -1 to 1, Exposure in stops.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub temperature: f32,
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    pub clarity: f32,
    pub dehaze: f32,
    pub curves: Option<Curves>,
    pub mixer: Option<Mixer>,
}

impl Set {
    pub fn of<'a>(tool: impl Fn(&str) -> Option<&'a Tool>) -> Self {
        let a = |n: &str| tool(n).map_or(0.0, |t| t.amount() / 100.0);
        Self {
            exposure: tool("exposure").map_or(0.0, |t| t.amount()),
            contrast: a("contrast"), highlights: a("highlights"), shadows: a("shadows"), whites: a("whites"), blacks: a("blacks"),
            temperature: a("temperature"), tint: a("tint"), vibrance: a("vibrance"), saturation: a("saturation"), clarity: a("clarity"), dehaze: a("dehaze"),
            curves: tool("curves").and_then(|t| adjust::curves(t).ok()), mixer: tool("mixer").and_then(|t| adjust::mixer(t).ok()),
        }
    }
    pub fn recipe(r: &Recipe) -> Self { Self::of(|n| r.tool(n)) }
}

type M3 = [[f32; 3]; 3];
fn times(a: &Matrix, b: &Matrix) -> Matrix { [0, 1, 2].map(|i| [0, 1, 2].map(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum())) }
fn single(m: &Matrix) -> M3 { m.map(|r| r.map(|v| v as f32)) }

// Rec. 2020's colours as XYZ, and CAT16's as the eye's three
const XYZ: Matrix = [[0.636_958_05, 0.144_616_9, 0.168_880_98], [0.262_700_21, 0.677_998_07, 0.059_301_72], [0.0, 0.028_072_69, 1.060_985_06]];
const CAT16: Matrix = [[0.401_288, 0.650_173, -0.051_461], [-0.250_268, 1.204_414, 0.045_854], [-0.002_079, 0.048_952, 0.953_127]];
const D65: [f64; 2] = [0.312_7, 0.329_0];

// daylight and glowing things of so many kelvin, on the colour chart: Kang and
// others' (2002) cubic
fn glow(kelvin: f64) -> [f64; 2] {
    let t = 1000.0 / kelvin;
    let x = if kelvin <= 4000.0 { ((-0.266_123_9 * t - 0.234_358_9) * t + 0.877_695_6) * t + 0.179_910 } else { ((-3.025_846_9 * t + 2.107_037_9) * t + 0.222_634_7) * t + 0.240_390 };
    let y = if kelvin <= 2222.0 { ((-1.106_381_4 * x - 1.348_110_2) * x + 2.185_558_32) * x - 0.202_196_83 }
        else if kelvin <= 4000.0 { ((-0.954_947_6 * x - 1.374_185_93) * x + 2.091_370_15) * x - 0.167_488_67 }
        else { ((3.081_758 * x - 5.873_386_7) * x + 3.751_129_97) * x - 0.370_014_83 };
    [x, y]
}

/// What makes white the light of another: `temperature` steps of 100 mired to
/// the warm side, `tint` to magenta. How light a grey is stays.
pub fn white(temperature: f32, tint: f32) -> Matrix {
    const MIRED: f64 = 1_000_000.0 / 6504.0;
    let (was, to) = (glow(6504.0), glow(1_000_000.0 / (MIRED + f64::from(temperature) * 100.0)));
    let (x, y) = (D65[0] + to[0] - was[0], D65[1] + to[1] - was[1]);
    // the tint across it, on the chart where distances are more alike (CIE 1960)
    let n = -2.0 * x + 12.0 * y + 3.0;
    let (u, v) = (4.0 * x / n, 6.0 * y / n - 0.03 * f64::from(tint));
    let n = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / n, 2.0 * v / n);
    let eye = |x: f64, y: f64| CAT16.map(|r| r[0] * x / y + r[1] + r[2] * (1.0 - x - y) / y);
    let (from, to) = (eye(D65[0], D65[1]), eye(x, y));
    let there = times(&CAT16, &XYZ);
    let mut mid = there;
    for i in 0..3 { for v in &mut mid[i] { *v *= to[i] / from[i]; } }
    times(&crate::light::inverse(there), &mid)
}

// OKLab, from the wide colours
const LMS: Matrix = [[0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9], [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6], [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5]];
const LAB: Matrix = [[0.210_454_255_3, 0.793_617_785_0, -0.004_072_046_8], [1.977_998_495_1, -2.428_592_205_0, 0.450_593_709_9], [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766_0]];

/// A colour as OKLab has it: how light, and two of its colour.
pub struct Ok { to: M3, lab: M3, from_lab: M3, from: M3 }
impl Default for Ok {
    fn default() -> Self {
        let lms = times(&LMS, &NARROW);
        Self { to: single(&lms), lab: single(&LAB), from_lab: single(&crate::light::inverse(LAB)), from: single(&times(&WIDE, &crate::light::inverse(LMS))) }
    }
}
impl Ok {
    #[inline(always)]
    pub fn of(&self, p: [f32; 3]) -> [f32; 3] { through(&self.lab, through(&self.to, p).map(fast::cbrt)) }
    #[inline(always)]
    pub fn back(&self, p: [f32; 3]) -> [f32; 3] { through(&self.from, through(&self.from_lab, p).map(|v| v * v * v)) }
}

// where a hue stands round the circle, from 0 to 4, by a and b alone
#[inline(always)]
fn round(a: f32, b: f32) -> f32 {
    let p = b / (a.abs() + b.abs() + 1e-12);
    if a >= 0.0 { if b >= 0.0 { p } else { 4.0 + p } } else { 2.0 - p }
}
const HUES: usize = 1024;
// the mixer's eight, in degrees of OKLab's circle (sRGB's own of each)
const EIGHT: [f64; 8] = [29.0, 56.0, 105.0, 142.0, 195.0, 260.0, 300.0, 340.0];

// for every hue what the mixer makes of it: turned (cosine and sine, times how
// much more colour) and how much lighter. Each of the eight fades into the next
fn mixed(m: &Mixer) -> Vec<[f32; 3]> {
    (0..=HUES).map(|i| {
        let q = (i % HUES) as f64 * 4.0 / HUES as f64;
        // the angle at that place of `round`
        let (k, p) = (q as u32, q.fract());
        let (a, b) = match k { 0 => (1.0 - p, p), 1 => (-p, 1.0 - p), 2 => (p - 1.0, -p), _ => (p, p - 1.0) };
        let deg = f64::atan2(b, a).to_degrees().rem_euclid(360.0);
        let n = EIGHT.iter().rposition(|h| *h <= deg).unwrap_or(7);
        let (h0, h1) = (EIGHT[n], EIGHT[(n + 1) % 8]);
        let span = (h1 - h0).rem_euclid(360.0);
        let t = (deg - h0).rem_euclid(360.0) / span;
        let t = t * t * (3.0 - 2.0 * t);
        let [hue, sat, lig] = [0, 1, 2].map(|j| f64::from(m.0[n][j]) * (1.0 - t) + f64::from(m.0[(n + 1) % 8][j]) * t);
        let (turn, much) = ((hue * 30.0).to_radians(), 1.0 + sat);
        [(turn.cos() * much) as f32, (turn.sin() * much) as f32, (lig * 0.3) as f32]
    }).collect()
}

#[inline(always)]
fn smooth(from: f32, to: f32, v: f32) -> f32 { let t = ((v - from) / (to - from)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

/// The colour part of one pixel.
pub struct Colour { ok: Ok, vibrance: f32, saturation: f32, mixer: Option<Vec<[f32; 3]>> }
impl Colour {
    fn of(s: &Set) -> Option<Self> {
        (s.vibrance != 0.0 || s.saturation != 0.0 || s.mixer.is_some()).then(|| Self { ok: Ok::default(), vibrance: s.vibrance, saturation: s.saturation, mixer: s.mixer.as_ref().map(mixed) })
    }
    #[inline(always)]
    fn row(&self, px: &mut Piece) {
        all(px, |p| self.ok.of(p));
        if let Some(m) = &self.mixer {
            all(px, |[l, a, b]| {
                let x = round(a, b) * (HUES as f32 / 4.0);
                let i = (x as usize).min(HUES - 1);
                let (p, q, t) = (m[i], m[i + 1], x - i as f32);
                let [c, s, lig] = [0, 1, 2].map(|k| p[k] + (q[k] - p[k]) * t);
                // (greys have no hue to speak of: nothing is done to them)
                let much = smooth(0.0, 0.04, (a * a + b * b).sqrt());
                let (c, s) = (1.0 + (c - 1.0) * much, s * much);
                [l * (1.0 + lig * much), a * c - b * s, a * s + b * c]
            });
        }
        let k = 1.0 + self.saturation;
        if self.vibrance == 0.0 { all(px, |[l, a, b]| [l, a * k, b * k]); } else {
            // the pale ones most, and skin half as much
            let (most, skins) = if self.vibrance > 0.0 { (0.9, 0.45) } else { (0.8, 0.0) };
            all(px, |[l, a, b]| {
                let c = (a * a + b * b).sqrt();
                let skin = smooth(0.9, 0.98, (a * 0.642_8 + b * 0.766) / (c + 1e-9)) * smooth(0.0, 0.03, c);
                let k = k * (1.0 + self.vibrance * (1.0 - smooth(0.03, 0.3, c)) * (most - skins * skin));
                [l, a * k, b * k]
            });
        }
        all(px, |p| self.ok.back(p));
    }
}

/// Haze between the camera and what it saw, which adds light of its own
/// colour and takes away of the rest: one amount for the whole photo, as one
/// for each place makes light edges round what is near.
struct Haze { air: [f32; 3], times: f32, more: f32 }
impl Haze {
    fn of(small: &Picture, much: f32) -> Self {
        // the haze's own light: the mean of the twentieth with the most light
        // in its weakest colour
        let weak: Vec<f32> = small.px.iter().map(|p| p[0].min(p[1]).min(p[2]).max(0.0)).collect();
        let few = (weak.len() / 20).clamp(1, weak.len().max(1));
        let mut by: Vec<u32> = (0..weak.len() as u32).collect();
        if weak.len() > few { by.select_nth_unstable_by(few, |a, b| weak[*b as usize].total_cmp(&weak[*a as usize])); }
        let mut air = [0f32; 3];
        for i in by.iter().take(few) { for (a, p) in air.iter_mut().zip(small.px[*i as usize]) { *a += p / few as f32; } }
        let air = air.map(|v| v.max(0.05));
        if much < 0.0 { return Self { air, times: 1.0 + 0.6 * much, more: 0.0 }; }
        // what is darkest in the photo would be black without it
        let mut part: Vec<f32> = small.px.iter().map(|p| (0..3).map(|k| p[k] / air[k]).fold(f32::INFINITY, f32::min).clamp(0.0, 1.0)).collect();
        let at = part.len() / 50;
        let veil = if part.is_empty() { 0.0 } else { *part.select_nth_unstable_by(at, f32::total_cmp).1 };
        // a little where there is none, as it is asked for: `more`, which takes
        // no dark place to black
        const LEAST: f32 = 0.12;
        Self { air, times: 1.0 / (1.0 - much * veil.min(0.8)), more: much * (LEAST - veil).max(0.0) / (1.0 - much * LEAST) }
    }
    #[inline(always)]
    fn row(&self, px: &mut Piece) {
        for (c, air) in px.iter_mut().zip(self.air) { for v in c { *v = (*v - air) * self.times + air; } }
        if self.more <= 0.0 { return; }
        let a = self.more;
        // of what is near black no more than half
        for (c, air) in px.iter_mut().zip(self.air) { for v in c {
            let x = *v / air;
            *v *= 1.0 - a * (1.0 - x) / (x.max(0.0) + 2.0 * a) * if x < 0.0 { 0.0 } else { 1.0 };
        } }
    }
}

/// One edit's light and colour, measured and ready for every pixel.
pub struct Adjust {
    haze: Option<Haze>,
    white: Option<M3>,
    // surroundings' light: for Highlights and Shadows, and for Clarity
    around: Option<Arc<(Around, f64)>>,
    near: Option<Shares>,
    clear: Option<Shares>,
    whole: Option<Table>,
    each: Option<[Table; 3]>,
    colour: Option<Colour>,
}

// A light as a number that is about as far from another as the eye sees them
// apart (its third root): what surroundings are measured in
#[inline(always)]
fn seen(p: [f32; 3]) -> f32 { fast::cbrt(luminance(p).max(0.0)) }

// a function of that number, straight between its entries
struct Shares(Vec<f32>);
const FINE: f32 = 1024.0;
impl Shares {
    fn new(f: impl Fn(f64) -> f64) -> Self { Self((0..=4 * FINE as usize + 1).map(|i| f((i as f64 / f64::from(FINE)).powi(3)) as f32).collect()) }
    // how many times the light: `f` is by levels
    fn gain(f: impl Fn(f64) -> f64) -> Self { Self::new(move |v| { let v = v.max(1e-7); light(f(level(v))) / v }) }
    #[inline(always)]
    fn row(&self, seen: &Row) -> Row {
        let mut x = *seen;
        for v in &mut x { *v = (*v * FINE).clamp(0.0, 4.0 * FINE); }
        tone::between(&self.0, x)
    }
}

/// The surroundings measured last, and of what: most sliders do not change
/// them, so they are not measured again while one of those is moved.
#[derive(Default)]
pub struct Kept(Mutex<Option<Measured>>);
// by which settings, and what it was
type Measured = ([f32; 4], Arc<(Around, f64)>);
impl Kept {
    fn or(&self, of: [f32; 4], measure: impl FnOnce() -> (Around, f64)) -> Arc<(Around, f64)> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, n)) = kept.as_ref().filter(|(was, _)| *was == of) { return n.clone(); }
        let n = Arc::new(measure());
        *kept = Some((of, n.clone()));
        n
    }
}

impl Adjust {
    /// `small`: the photo as it comes to this, `MEASURED` on its longer side.
    pub fn new(s: &Set, small: &Picture) -> Self { Self::kept(s, small, &Kept::default()) }
    /// The same, with what was measured before of this very `small`.
    pub fn kept(s: &Set, small: &Picture, kept: &Kept) -> Self {
        let (w, h) = (small.width as usize, small.height as usize);
        let haze = (s.dehaze != 0.0).then(|| Haze::of(small, s.dehaze));
        let white = (s.temperature != 0.0 || s.tint != 0.0 || s.exposure != 0.0).then(|| {
            let (m, k) = (white(s.temperature, s.tint), f64::from(s.exposure).exp2());
            single(&m.map(|r| r.map(|v| v * k)))
        });
        let whole = |v: f64| -> f64 {
            let y = tone::blacks(tone::whites(tone::contrast(level(v), s.contrast.into()), s.whites.into()), s.blacks.into());
            light(s.curves.as_ref().map_or(y, |c| tone::Points::new(&c.light).at(y)))
        };
        let mut out = Self { haze, white, around: None, near: None, clear: None, whole: None, each: None, colour: Colour::of(s) };
        if s.highlights != 0.0 || s.shadows != 0.0 || s.clarity != 0.0 {
            let n = kept.or([s.dehaze, s.temperature, s.tint, s.exposure], || {
                let mut now = small.clone();
                out.draw(&mut now);
                let l: Vec<f32> = now.px.iter().map(|p| seen(*p)).collect();
                // (the brightest thousandth is past it)
                let mut by = l.clone();
                let at = by.len().saturating_sub(1 + by.len() / 1000);
                let top = if by.is_empty() { 1.0 } else { level(f64::from(*by.select_nth_unstable_by(at, f32::total_cmp).1).powi(3)) };
                (Around::calm(&l, w, h, (w.max(h) / 32).max(2)), top)
            });
            let most = n.1;
            out.around = Some(n);
            if s.highlights != 0.0 || s.shadows != 0.0 {
                let (hi, sh) = (f64::from(s.highlights), f64::from(s.shadows));
                out.near = Some(Shares::gain(move |y| tone::shadows(tone::highlights(y, hi, most), sh)));
            }
            if s.clarity != 0.0 {
                let k = s.clarity * if s.clarity > 0.0 { 0.7 } else { 0.5 };
                // the middle lights most, black and white not at all
                let much = Shares::new(move |v| { let y = level(v.max(0.0)).clamp(0.0, 1.0); f64::from(k) * 4.0 * y * (1.0 - y) });
                out.clear = Some(much);
            }
        }
        if s.contrast != 0.0 || s.whites != 0.0 || s.blacks != 0.0 || s.curves.as_ref().is_some_and(|c| !c.light.is_empty()) { out.whole = Some(Table::new(whole)); }
        out.each = s.curves.as_ref().filter(|c| c.each.iter().any(|p| !p.is_empty())).map(|c| c.each.clone().map(|p| { let f = tone::Points::new(&p); Table::new(move |v| light(f.at(level(v)))) }));
        // (colour is not drawn on what `near` was measured of)
        out
    }

    /// A piece of a row, one thing at a time over all of it, so that each loop
    /// is a small one the processor does several pixels at once in. `around`:
    /// the two numbers of its surroundings at each place.
    #[inline(always)]
    fn line(&self, around: &[Row; 2], px: &mut Piece) {
        if let Some(h) = &self.haze { h.row(px); }
        if let Some(m) = &self.white { all(px, |p| through(m, p)); }
        if self.around.is_some() {
            let mut l = light_of(px);
            for v in &mut l { *v = fast::cbrt(v.max(0.0)); }
            let mut s = [0.0; PIECE];
            for i in 0..PIECE { s[i] = around[0][i] * l[i] + around[1][i]; }
            let mut k = self.near.as_ref().map_or([1.0; PIECE], |t| t.row(&s));
            if let Some(t) = &self.clear {
                let much = t.row(&s);
                for i in 0..PIECE {
                    let more = 1.0 + (much[i] * (l[i] - s[i]) / (l[i] + 1e-3)).clamp(-0.7, 3.0);
                    k[i] *= more * more * more;
                }
            }
            for c in px.iter_mut() { for (v, k) in c.iter_mut().zip(&k) { *v *= k; } }
        }
        if let Some(t) = &self.whole {
            let was = light_of(px);
            let to = t.row(&was);
            // (where there is next to no light there is no colour to keep)
            let (mut k, mut rest) = ([0.0; PIECE], [0.0; PIECE]);
            for i in 0..PIECE {
                k[i] = (to[i] / was[i].max(1e-5)).clamp(-16.0, 16.0);
                rest[i] = to[i] - was[i].max(0.0) * k[i];
            }
            for c in px.iter_mut() { for ((v, k), rest) in c.iter_mut().zip(&k).zip(&rest) { *v = *v * k + rest; } }
        }
        if let Some(c) = &self.colour { c.row(px); }
        // (after the colour, so that a photo in grey can be toned)
        if let Some(t) = &self.each {
            for (c, t) in px.iter_mut().zip(t) { let to = t.row(c); for (v, to) in c.iter_mut().zip(&to) { *v = to + v.min(0.0); } }
        }
    }

    fn places(&self, w: usize, h: usize) -> Places {
        self.around.as_ref().map_or_else(Places::default, |n| Places { across: between(w, n.0.width), down: between(h, n.0.height) })
    }

    // every piece of the picture `w` wide whose rows from `y` are `out`: taken
    // from where `from` says, and put back by `to`
    #[inline(always)]
    fn pieces<T>(&self, at: &Places, w: usize, y: usize, out: &mut [T], from: impl Fn(usize, &[T]) -> Option<[f32; 3]>, to: impl Fn(&mut Piece, &mut [T])) {
        let (mut px, mut around) = ([[0.0; PIECE]; 3], [[0.0; PIECE]; 2]);
        let mut row = Vec::new();
        for (i, line) in out.chunks_exact_mut(w).enumerate() {
            if let Some(n) = &self.around { at.row(&n.0, y + i, &mut row); }
            for (j, part) in line.chunks_mut(PIECE).enumerate() {
                for x in 0..part.len() { if let Some(p) = from((y + i) * w + j * PIECE + x, &part[x..]) { [px[0][x], px[1][x], px[2][x]] = p; } }
                if self.around.is_some() { at.piece(&row, j * PIECE, &mut around); }
                self.line(&around, &mut px);
                to(&mut px, part);
            }
        }
    }

    pub fn draw(&self, p: &mut Picture) {
        let (w, h) = (p.width as usize, p.height as usize);
        let at = self.places(w, h);
        rows(&mut p.px, w, |y, part| self.pieces(&at, w, y, part, |_, px| px.first().copied(), |px, out| for (i, o) in out.iter_mut().enumerate() { *o = [px[0][i], px[1][i], px[2][i]]; }));
    }

    /// The same where a mask is, by how much it is there: `much` has it for
    /// so many pixels from one on.
    pub fn over(&self, p: &mut Picture, much: impl Fn(usize, &mut [f32]) + Sync) {
        let (w, h) = (p.width as usize, p.height as usize);
        let at = self.places(w, h);
        rows(&mut p.px, w, |y, part| {
            let (mut px, mut around, mut k, mut row) = ([[0.0; PIECE]; 3], [[0.0; PIECE]; 2], [0.0; PIECE], Vec::new());
            for (i, line) in part.chunks_exact_mut(w).enumerate() {
                row.clear();
                for (j, out) in line.chunks_mut(PIECE).enumerate() {
                    let k = &mut k[..out.len()];
                    much((y + i) * w + j * PIECE, k);
                    // (most of a photo is outside most masks)
                    if k.iter().all(|k| *k <= 0.0) { continue; }
                    for (x, p) in out.iter().enumerate() { [px[0][x], px[1][x], px[2][x]] = *p; }
                    if let Some(n) = &self.around {
                        if row.is_empty() { at.row(&n.0, y + i, &mut row); }
                        at.piece(&row, j * PIECE, &mut around);
                    }
                    self.line(&around, &mut px);
                    for (i, (o, k)) in out.iter_mut().zip(&*k).enumerate() { for c in 0..3 { o[c] += (px[c][i] - o[c]) * k; } }
                }
            }
        });
    }

    /// `p` drawn straight to what a screen shows, without a copy of it between.
    pub fn shown(&self, p: &Picture) -> image::RgbImage {
        let (w, h) = (p.width as usize, p.height as usize);
        let (at, screen) = (self.places(w, h), crate::light::Screen::default());
        let mut out = vec![[0u8; 3]; p.px.len()];
        rows(&mut out, w, |y, part| self.pieces(&at, w, y, part, |i, _| p.px.get(i).copied(), |px, out| screen.row(px, out)));
        image::RgbImage::from_raw(p.width, p.height, out.into_flattened()).unwrap_or_default()
    }
}

/// So many pixels of a row at once, each colour by itself.
pub const PIECE: usize = 256;
pub type Row = [f32; PIECE];
pub type Piece = [Row; 3];
#[inline(always)]
pub fn all(px: &mut Piece, f: impl Fn([f32; 3]) -> [f32; 3]) {
    let [r, g, b] = px;
    for ((r, g), b) in r.iter_mut().zip(g).zip(b) { [*r, *g, *b] = f([*r, *g, *b]); }
}
#[inline(always)]
fn light_of([r, g, b]: &Piece) -> Row { let mut l = [0.0; PIECE]; for i in 0..PIECE { l[i] = luminance([r[i], g[i], b[i]]); } l }

// where the picture's columns and rows are on what was measured
#[derive(Default)]
struct Places { across: Vec<(u32, f32)>, down: Vec<(u32, f32)> }
impl Places {
    // what was measured at one row, between the two it stands between
    fn row(&self, n: &Around, y: usize, out: &mut Vec<[f32; 2]>) {
        let (y0, f) = self.down[y];
        let y1 = (y0 as usize + 1).min(n.height - 1);
        out.clear();
        out.extend(n.ab[y0 as usize * n.width..][..n.width].iter().zip(&n.ab[y1 * n.width..][..n.width]).map(|(p, q)| [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f]));
    }
    fn piece(&self, row: &[[f32; 2]], x: usize, [a, b]: &mut [Row; 2]) {
        for (((x, f), a), b) in self.across[x..].iter().zip(a).zip(b) {
            let (p, q) = (row[*x as usize], row[(*x as usize + 1).min(row.len() - 1)]);
            (*a, *b) = (p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::tools::Tool;
    use serde_json::json;

    // the same edit by the sums as they are written down, in doubles, with no
    // table and no short way: what the fast one is held to. (What is measured
    // of the photo is taken from there.)
    fn exact(s: &Set, a: &Adjust, top: f64, p: [f64; 3], near: [f64; 2]) -> [f64; 3] {
        let by = |m: &Matrix, p: [f64; 3]| [0, 1, 2].map(|i| (0..3).map(|k| m[i][k] * p[k]).sum::<f64>());
        let lum = |p: [f64; 3]| 0.262_700_2 * p[0] + 0.677_998_07 * p[1] + 0.059_301_715 * p[2];
        let d = |v: f32| f64::from(v);
        let mut p = p;
        if let Some(h) = &a.haze { 
            p = [0, 1, 2].map(|k| (p[k] - d(h.air[k])) * d(h.times) + d(h.air[k]));
            let a = d(h.more);
            if a > 0.0 { p = [0, 1, 2].map(|k| { let x = p[k] / d(h.air[k]); if x < 0.0 { p[k] } else { p[k] * (1.0 - a * (1.0 - x) / (x + 2.0 * a)) } }); }
        }
        p = by(&white(s.temperature, s.tint), p).map(|v| v * d(s.exposure).exp2());
        if a.around.is_some() {
            let l = lum(p).max(0.0).cbrt();
            let b = (near[0] * l + near[1]).max(0.0);
            let y = level(b.powi(3).max(1e-7));
            let mut k = light(tone::shadows(tone::highlights(y, d(s.highlights), if s.highlights < 0.0 { top } else { 1.0 }), d(s.shadows))) / b.powi(3).max(1e-7);
            if s.highlights == 0.0 && s.shadows == 0.0 { k = 1.0; }
            let y = y.clamp(0.0, 1.0);
            let c = d(s.clarity) * if s.clarity > 0.0 { 0.7 } else { 0.5 } * 4.0 * y * (1.0 - y);
            p = p.map(|v| v * k * (1.0 + (c * (l - (near[0] * l + near[1])) / (l + 1e-3)).clamp(-0.7, 3.0)).powi(3));
        }
        if a.whole.is_some() {
            let was = lum(p);
            let y = tone::blacks(tone::whites(tone::contrast(level(was.max(0.0)), d(s.contrast)), d(s.whites)), d(s.blacks));
            let to = light(s.curves.as_ref().map_or(y, |c| tone::Points::new(&c.light).at(y)));
            let k = (to / was.max(1e-5)).clamp(-16.0, 16.0);
            p = p.map(|v| v * k + to - was.max(0.0) * k);
        }
        let each = |p: [f64; 3]| s.curves.as_ref().filter(|_| a.each.is_some()).map_or(p, |c| [0, 1, 2].map(|k| light(tone::Points::new(&c.each[k]).at(level(p[k].max(0.0)))) + p[k].min(0.0)));
        if a.colour.is_none() { return each(p); }
        let [mut l, mut x, mut y] = by(&LAB, by(&times(&LMS, &NARROW), p).map(f64::cbrt));
        let sm = |a: f64, b: f64, v: f64| { let t = ((v - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
        if let Some(m) = &s.mixer {
            let deg = y.atan2(x).to_degrees().rem_euclid(360.0);
            let n = EIGHT.iter().rposition(|h| *h <= deg).unwrap_or(7);
            let t = sm(0.0, 1.0, (deg - EIGHT[n]).rem_euclid(360.0) / (EIGHT[(n + 1) % 8] - EIGHT[n]).rem_euclid(360.0));
            let [hue, sat, lig] = [0, 1, 2].map(|j| d(m.0[n][j]) * (1.0 - t) + d(m.0[(n + 1) % 8][j]) * t);
            let much = sm(0.0, 0.04, x.hypot(y));
            let (c, s) = ((hue * 30.0).to_radians().cos() * (1.0 + sat), (hue * 30.0).to_radians().sin() * (1.0 + sat));
            let (c, s) = (1.0 + (c - 1.0) * much, s * much);
            (x, y) = (x * c - y * s, x * s + y * c);
            l *= 1.0 + lig * 0.3 * much;
        }
        let c = x.hypot(y);
        let skin = sm(0.9, 0.98, (x * 0.642_8 + y * 0.766) / (c + 1e-9)) * sm(0.0, 0.03, c);
        let k = (1.0 + d(s.saturation)) * (1.0 + d(s.vibrance) * (1.0 - sm(0.03, 0.3, c)) * if s.vibrance > 0.0 { 0.9 - 0.45 * skin } else { 0.8 });
        each(by(&times(&WIDE, &crate::light::inverse(LMS)), by(&crate::light::inverse(LAB), [l, x * k, y * k]).map(|v| v * v * v)))
    }

    // every level of a colour against many of the others', under edits up to
    // the ends of every slider: never a level of 255 off, and nearly always
    // the very same
    #[test]
    fn the_fast_way_is_the_exact_sums() {
        let img = image::RgbImage::from_fn(512, 340, |x, y| image::Rgb([(x / 2) as u8, (y % 20 * 13) as u8, (y / 20 * 15) as u8]));
        let small = Picture::of(&img);
        let curves = json!({ "light": [[0, 0.05], [0.3, 0.1], [0.6, 0.9], [1, 1]], "red": [[0, 0], [0.5, 0.7], [1, 1]], "blue": [[0, 0.2], [1, 0.8]] });
        let mixer = json!({ "red": [100, 100, -100], "yellow": [-100, 40, 100], "blue": [-100, 100, -50], "green": [50, -100, 40] });
        let edits = [
            json!({ "exposure": 2, "highlights": -100, "shadows": 100, "contrast": 100, "whites": 100, "blacks": -100, "temperature": 100, "tint": -100, "vibrance": 100, "clarity": 100 }),
            json!({ "exposure": -3, "highlights": 100, "shadows": -100, "contrast": -100, "whites": -100, "blacks": 100, "temperature": -100, "tint": 100, "saturation": 100, "clarity": -100, "dehaze": 100 }),
            json!({ "curves": curves, "mixer": mixer, "saturation": 100 }),
            json!({ "dehaze": -100, "vibrance": -100, "curves": curves }),
            json!({ "exposure": 5, "highlights": -100, "mixer": mixer }),
            json!({ "exposure": 0.3, "contrast": 15, "shadows": 20, "vibrance": 10 }),
        ];
        for (n, e) in edits.iter().enumerate() {
            let tools: std::collections::BTreeMap<String, Tool> = e.as_object().unwrap().iter().map(|(k, v)| (k.clone(), Tool::new(1, if v.is_object() { v.clone() } else { json!({ "amount": v }) }))).collect();
            let s = Set::of(|n| tools.get(n));
            let a = Adjust::new(&s, &small);
            let fast = a.shown(&small);
            let top = a.around.as_ref().map_or(1.0, |n| n.1);
            let (mut most, mut differ) = (0.0f64, 0u32);
            for (i, (p, f)) in small.px.iter().zip(fast.pixels()).enumerate() {
                let near = a.around.as_ref().map_or([0.0; 2], |n| n.0.ab[i].map(f64::from));
                let e = exact(&s, &a, top, p.map(f64::from), near);
                let e = [0, 1, 2].map(|i| (0..3).map(|k| NARROW[i][k] * e[k]).sum::<f64>()).map(|v| level(v.clamp(0.0, 1.0)) * 255.0);
                let off = (0..3).map(|k| (e[k] - f64::from(f[k])).abs()).fold(0.0, f64::max);
                most = most.max(off);
                differ += u32::from(off > 0.51);
            }
            let part = f64::from(differ) / small.px.len() as f64;
            eprintln!("edit {n}: at worst {most:.2} levels from the exact sums, {:.2} % not the nearest level", part * 100.0);
            assert!(most <= 1.0, "{n}: {most}");
        }
    }

    fn drawn(small: &Picture, much: f32) -> image::RgbImage {
        let tools: std::collections::BTreeMap<&str, Tool> = auto::auto(small, much).into_iter().map(|(n, v)| (n, Tool::new(1, json!({ "amount": v })))).collect();
        Adjust::new(&Set::of(|n| tools.get(n)), small).shown(small)
    }
    // a made-up place: sky, ground and things in it, by how light each is
    fn place(light: f32, cast: [f32; 3]) -> Picture {
        let px = (0..300 * 200).map(|i| {
            let (x, y) = (i % 300, i / 300);
            let v = if y < 70 { 0.75 - y as f32 * 0.003 } else { [0.05, 0.12, 0.22, 0.4, 0.09, 0.3][x / 50] * (1.0 + 0.3 * ((x * 7 + y * 13) % 17) as f32 / 17.0) };
            [0, 1, 2].map(|k| v * light * cast[k])
        }).collect();
        Picture { width: 300, height: 200, px }
    }

    #[test]
    fn auto_moves_the_sliders_towards_a_good_light_and_leaves_a_good_one() {
        let even = [1.0; 3];
        let set = |p: &Picture, n: &str| auto::auto(p, 1.0).iter().find(|(m, _)| *m == n).unwrap().1;
        let mean = |p: &Picture| graph::Graph::of(&drawn(p, 1.0)).said()["average"]["light"].as_f64().unwrap();
        let (dark, good, bright) = (place(0.12, even), place(1.0, even), place(2.5, even));
        assert!(set(&dark, "exposure") > 0.5 && set(&bright, "exposure") < 0.0 && set(&good, "exposure").abs() <= 0.3, "{:?} {:?} {:?}", auto::auto(&dark, 1.0), auto::auto(&good, 1.0), auto::auto(&bright, 1.0));
        assert!(mean(&dark) > graph::Graph::of(&dark.shown()).said()["average"]["light"].as_f64().unwrap() + 20.0);
        assert!(mean(&dark) < mean(&good), "a dark photo stays the darker one");
        // it loses nothing that was there
        for p in [&dark, &good] { let (was, now) = (graph::Graph::of(&p.shown()), graph::Graph::of(&drawn(p, 1.0))); assert!(now.bright <= was.bright + 0.005 && now.dark <= was.dark + 0.01, "{} {}", now.bright, now.dark); }
        // a lamp's colour goes, half of it; the other way for a blue one
        assert!(set(&place(1.0, [1.25, 1.0, 0.7]), "temperature") < -5.0 && set(&place(1.0, [0.8, 1.0, 1.3]), "temperature") > 5.0);
        assert!(set(&good, "temperature").abs() <= 1.0 && set(&good, "tint").abs() <= 1.0 && set(&good, "vibrance") == 0.0, "a grey one stays grey");
        // less of it is less, none is nothing
        assert!(auto::auto(&dark, 0.0).iter().all(|(_, v)| *v == 0.0) && drawn(&dark, 0.0) == dark.shown());
        for ((_, all), (_, half)) in auto::auto(&dark, 1.0).into_iter().zip(auto::auto(&dark, 0.5)) { assert!((all / 2.0 - half).abs() <= 0.5); }
        // and nothing at all is no fault
        for p in [Picture { width: 0, height: 0, px: vec![] }, Picture { width: 1, height: 1, px: vec![[0.0; 3]] }, Picture { width: 1, height: 1, px: vec![[9.0; 3]] }] { assert!(auto::auto(&p, 1.0).iter().all(|(_, v)| v.is_finite())); }
    }

    #[test]
    fn the_graph_counts_every_pixel_and_what_is_lost() {
        let img = image::RgbImage::from_fn(10, 10, |x, _| image::Rgb(match x { 0 => [0; 3], 1 | 2 => [255; 3], 3 => [255, 255, 10], 4 => [255, 0, 0], _ => [100; 3] }));
        let g = graph::Graph::of(&img);
        assert!(g.levels.iter().all(|l| l.iter().sum::<u32>() == 100) && g.levels[0][100] == 50);
        assert_eq!((g.dark, g.bright), (0.1, 0.3), "one colour at its end is a strong colour, two are lost light");
        assert_eq!(g.said()["lost"], json!({ "dark": 10, "bright": 30 }).as_object().map(|o| json!({ "dark": o["dark"].as_f64(), "bright": o["bright"].as_f64() })).unwrap());
    }
}
