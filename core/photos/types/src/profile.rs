//! Colour profiles: what a file's numbers mean as light. A profile comes from
//! a file nobody vouches for: its size and its tables are bounded, and one that
//! cannot be read, or that would make white anything but near white, is not
//! used (`Said::Unreadable`): the photo is then read as sRGB, as a browser
//! reads one without a profile.
use moxcms::{ColorProfile, DataColorSpace, Layout, ParsingOptions, RenderingIntent, ToneReprCurve, TransformF32Executor, TransformOptions, Xyzd};
use std::sync::Arc;

pub(crate) type Matrix = [[f64; 3]; 3];

const D65: [f64; 2] = [0.3127, 0.3290];
// the profile connection space's white, as ICC writes it
const D50: [f64; 3] = [0.9642, 1.0, 0.8249];
const REC2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];

// a printer's profile is 3 MB at most; larger is no photo's
const MOST_BYTES: usize = 8 << 20;
const MOST_TABLE: usize = 4_000_000;
const MOST_CURVE: usize = 65_536;

/// A colour space photos are written in, the narrowest first
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space { Srgb, DisplayP3, AdobeRgb, Rec2020 }

/// What a file says of its colours
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Nothing: read as sRGB
    Nothing,
    /// Something that was read and kept to
    Profile,
    /// Something that cannot be used: read as sRGB
    Unreadable,
}

impl Space {
    pub const ALL: [Space; 4] = [Space::Srgb, Space::DisplayP3, Space::AdobeRgb, Space::Rec2020];

    fn primaries(self) -> [[f64; 2]; 3] {
        match self {
            Space::Srgb => [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
            Space::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
            Space::AdobeRgb => [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]],
            Space::Rec2020 => REC2020,
        }
    }

    // a value in the file as light: ICC's parametric curve, (a x + b)^g from
    // d up, c x below
    fn curve(self) -> [f64; 5] {
        match self {
            Space::Srgb | Space::DisplayP3 => [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045],
            Space::AdobeRgb => [563.0 / 256.0, 1.0, 0.0, 0.0, 0.0],
            Space::Rec2020 => BT709,
        }
    }

    /// Light as this space's number, 0 to 1
    pub(crate) fn encode(self, light: f32) -> f32 {
        let [g, a, b, c, d] = self.curve().map(|v| v as f32);
        let light = light.clamp(0.0, 1.0);
        if c > 0.0 && light < c * d { light / c } else { ((light.powf(1.0 / g) - b) / a).clamp(0.0, 1.0) }
    }

    /// From linear Rec. 2020 to this space's own linear light
    pub(crate) fn light_to_own(self) -> [[f32; 3]; 3] {
        single(times(&inverse(&to_xyz(self.primaries(), D65)), &to_xyz(REC2020, D65)))
    }

    /// The profile that says a file's numbers are this space's
    pub fn icc(self) -> Result<Vec<u8>, String> {
        let m = to_xyz(self.primaries(), D65);
        let of = |i: usize| Xyzd { x: m[0][i], y: m[1][i], z: m[2][i] };
        let mut p = ColorProfile::new_srgb();
        (p.red_colorant, p.green_colorant, p.blue_colorant) = (of(0), of(1), of(2));
        let curve = match self {
            Space::AdobeRgb => ToneReprCurve::Lut(vec![563]),
            _ => ToneReprCurve::Parametric(self.curve().map(|v| v as f32).to_vec()),
        };
        (p.red_trc, p.green_trc, p.blue_trc) = (Some(curve.clone()), Some(curve.clone()), Some(curve));
        // a display's white is the connection space's in a version 4 profile,
        // and no second word (CICP) beside the profile that could disagree
        p.media_white_point = Some(Xyzd { x: D50[0], y: D50[1], z: D50[2] });
        p.chromatic_adaptation = Some(moxcms::Matrix3d { v: adapted(D65) });
        p.cicp = None;
        // the same bytes every time
        p.creation_date_time = moxcms::ColorDateTime { year: 2027, month: 1, day_of_the_month: 1, ..Default::default() };
        let name = match self { Space::Srgb => "sRGB", Space::DisplayP3 => "Display P3", Space::AdobeRgb => "Compatible with Adobe RGB (1998)", Space::Rec2020 => "Rec. 2020" };
        let text = |s: &str| Some(moxcms::ProfileText::Localizable(vec![moxcms::LocalizableString::new("en".into(), "US".into(), s.into())]));
        p.description = text(name);
        p.copyright = text("CC0");
        Ok(in_fours(&p.encode().map_err(|e| e.to_string())?))
    }
}

// a profile of ours as the ICC asks, which the library does not see to: each
// part, and the whole, a length of whole fours, or libpng takes none of it;
// and the connection space's white to its last digit
fn in_fours(icc: &[u8]) -> Vec<u8> {
    let n = |at: usize| u32::from_be_bytes([icc[at], icc[at + 1], icc[at + 2], icc[at + 3]]) as usize;
    let tags = n(128);
    let mut out = icc[..132 + tags * 12].to_vec();
    let mut moved = std::collections::BTreeMap::new();
    for t in (0..tags).map(|t| 132 + t * 12) {
        // some tags share their data
        let to = *moved.entry(n(t + 4)).or_insert_with(|| {
            let to = out.len();
            out.extend_from_slice(&icc[n(t + 4)..][..n(t + 8)]);
            out.resize(out.len().next_multiple_of(4), 0);
            to
        });
        out[t + 4..t + 8].copy_from_slice(&(to as u32).to_be_bytes());
    }
    let len = (out.len() as u32).to_be_bytes();
    out[..4].copy_from_slice(&len);
    out[68..80].copy_from_slice(&[0, 0, 0xf6, 0xd6, 0, 1, 0, 0, 0, 0, 0xd3, 0x2d]);
    out
}

const BT709: [f64; 5] = [1.0 / 0.45, 1.0 / 1.099_296_8, 0.099_296_8 / 1.099_296_8, 1.0 / 4.5, 0.081_242_9];

/// From a file's numbers to light
#[derive(Clone)]
pub(crate) enum Reading {
    /// A curve a channel, then a matrix: most profiles
    Curves { curve: Arc<dyn Fn(usize, f32) -> f32 + Send + Sync>, matrix: [[f32; 3]; 3], hlg: bool },
    /// A table of colours
    Table(Arc<TransformF32Executor>),
}

impl Reading {
    pub(crate) fn of_space(space: Space) -> Reading { Self::of_curve(space.curve(), to_xyz(space.primaries(), D65)) }

    fn of_curve([g, a, b, c, d]: [f64; 5], xyz: Matrix) -> Reading {
        let curve = move |_: usize, v: f32| { let v = f64::from(v); (if v >= d { (a * v + b).max(0.0).powf(g) } else { c * v }) as f32 };
        Reading::Curves { curve: Arc::new(curve), matrix: single(times(&inverse(&to_xyz(REC2020, D65)), &xyz)), hlg: false }
    }

    /// As an ICC profile says, for a grey file or one of three colours. One
    /// for inks (CMYK) is not read yet: its file is read as sRGB
    pub(crate) fn of_icc(icc: &[u8], grey: bool) -> Option<Reading> {
        if icc.len() > MOST_BYTES { return None; }
        let options = ParsingOptions { max_profile_size: MOST_BYTES, max_allowed_clut_size: MOST_TABLE, max_allowed_trc_size: MOST_CURVE };
        let p = ColorProfile::new_from_slice_with_options(icc, options).ok()?;
        if p.color_space != (if grey { DataColorSpace::Gray } else { DataColorSpace::Rgb }) { return None; }
        let tables = p.lut_a_to_b_perceptual.is_some() || p.lut_a_to_b_colorimetric.is_some();
        let reading = match (grey, &p.red_trc, &p.green_trc, &p.blue_trc) {
            (true, ..) => {
                let curve = p.gray_trc.clone()?;
                Reading::Curves { curve: Arc::new(move |_, v| toned(&curve, v)), matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], hlg: false }
            }
            (false, Some(r), Some(g), Some(b)) if !tables => {
                let curves = [r.clone(), g.clone(), b.clone()];
                let matrix = single(times(&inverse(&to_xyz(REC2020, D65)), &p.colorant_matrix().v));
                Reading::Curves { curve: Arc::new(move |i, v| toned(&curves[i], v)), matrix, hlg: false }
            }
            _ if tables => {
                let m = to_xyz(REC2020, D65);
                let of = |i: usize| Xyzd { x: m[0][i], y: m[1][i], z: m[2][i] };
                let mut light = ColorProfile::new_srgb();
                (light.red_colorant, light.green_colorant, light.blue_colorant) = (of(0), of(1), of(2));
                let straight = ToneReprCurve::Lut(Vec::new());
                (light.red_trc, light.green_trc, light.blue_trc) = (Some(straight.clone()), Some(straight.clone()), Some(straight));
                light.cicp = None;
                let options = TransformOptions { rendering_intent: RenderingIntent::RelativeColorimetric, allow_use_cicp_transfer: false, prefer_fixed_point: false, ..Default::default() };
                Reading::Table(p.create_transform_f32(Layout::Rgb, &light, Layout::Rgb, options).ok()?)
            }
            _ => return None,
        };
        reading.sane().then_some(reading)
    }

    /// As the numbers of H.273 say (a PNG's cICP, AVIF's nclx)
    pub(crate) fn of_codes(primaries: u8, transfer: u8) -> Option<Reading> {
        let xy = match primaries {
            1 | 2 => Space::Srgb.primaries(),
            5 => [[0.64, 0.33], [0.29, 0.60], [0.15, 0.06]],
            6 | 7 => [[0.630, 0.340], [0.310, 0.595], [0.155, 0.070]],
            9 => REC2020,
            12 => Space::DisplayP3.primaries(),
            _ => return None,
        };
        let xyz = to_xyz(xy, D65);
        let plain = match transfer {
            1 | 6 | 14 | 15 => BT709,
            4 => [2.2, 1.0, 0.0, 0.0, 0.0],
            5 => [2.8, 1.0, 0.0, 0.0, 0.0],
            8 => [1.0, 1.0, 0.0, 0.0, 0.0],
            2 | 13 => Space::Srgb.curve(),
            16 | 18 => {
                let Reading::Curves { matrix, .. } = Self::of_curve(BT709, xyz) else { return None };
                let curve: Arc<dyn Fn(usize, f32) -> f32 + Send + Sync> = if transfer == 16 { Arc::new(|_, v| pq(v)) } else { Arc::new(|_, v| hlg(v)) };
                return Some(Reading::Curves { curve, matrix, hlg: transfer == 18 });
            }
            _ => return None,
        };
        Some(Self::of_curve(plain, xyz))
    }

    /// As a PNG's own gamma and primaries say: white, red, green, blue
    pub(crate) fn of_gamma(power: f64, [white, r, g, b]: [[f64; 2]; 4]) -> Option<Reading> {
        if !(0.2..=5.0).contains(&power) { return None; }
        if [white, r, g, b].iter().flatten().any(|v| !v.is_finite()) || white[1] < 0.05 { return None; }
        let reading = Self::of_curve([power, 1.0, 0.0, 0.0, 0.0], to_xyz([r, g, b], white));
        reading.sane().then_some(reading)
    }

    // white comes out near white, black near black, and no colour far away:
    // a profile that fails shows a photo nobody took
    fn sane(&self) -> bool {
        let of = |c: [f32; 3]| { let mut out = [0f32; 3]; self.row(&c, &mut out); out };
        of([1.0; 3]).iter().all(|v| (0.5..=1.5).contains(v)) && of([0.0; 3]).iter().all(|v| (-0.05..=0.2).contains(v))
            && (0..=64).all(|n| (0..3).all(|i| {
                let mut c = [0f32; 3];
                c[i] = n as f32 / 64.0;
                of(c).iter().all(|v| v.is_finite() && v.abs() <= 4.0)
            }))
    }

    /// The colours a file read so can hold at most, as light: solids of each
    /// channel and of each two
    fn corners(&self) -> Vec<[f32; 3]> {
        (1u8..7).map(|bits| {
            let c = [0, 1, 2].map(|i| f32::from(bits >> i & 1));
            let mut out = [0f32; 3];
            self.row(&c, &mut out);
            out
        }).collect()
    }

    /// The narrowest space that holds every colour of a file read so
    pub(crate) fn space(&self) -> Space {
        let corners = self.corners();
        Space::ALL.into_iter().find(|s| {
            let m = s.light_to_own();
            corners.iter().all(|c| { let most = c.iter().fold(0.01f32, |a, v| a.max(*v)); apply(&m, *c).iter().all(|v| *v >= -0.012 * most) })
        }).unwrap_or(Space::Rec2020)
    }

    /// Whether a file read so already holds sRGB's own numbers
    pub(crate) fn is_srgb(&self) -> bool {
        let (Reading::Curves { curve, matrix, hlg: false }, Reading::Curves { curve: own, matrix: m, .. }) = (self, Self::of_space(Space::Srgb)) else { return false };
        (0..3).all(|i| (0..3).all(|k| (matrix[i][k] - m[i][k]).abs() < 0.002))
            // half a level at most, as the eye sees it
            && (0..=32).all(|n| (0..3).all(|i| { let v = n as f32 / 32.0; (Space::Srgb.encode(curve(i, v)) - Space::Srgb.encode(own(i, v))).abs() < 0.002 }))
    }

    /// One row, or any run of pixels: the file's numbers (0 to 1) as light
    pub(crate) fn row(&self, from: &[f32], out: &mut [f32]) {
        match self {
            Reading::Table(table) => if table.transform(from, out).is_err() { out.fill(0.0) },
            Reading::Curves { curve, matrix, hlg } => for (p, o) in from.chunks_exact(3).zip(out.chunks_exact_mut(3)) {
                o.copy_from_slice(&lit(matrix, *hlg, [curve(0, p[0]), curve(1, p[1]), curve(2, p[2])]));
            },
        }
    }
}

/// A matrix to the connection space (D50), on to the one space's light
pub(crate) fn xyz_to_light(m: Matrix) -> [[f32; 3]; 3] { single(times(&inverse(&to_xyz(REC2020, D65)), &m)) }

/// A pixel's own light to the one space's; HLG's brightness is the scene's
/// until its display's gamma of 1.2 is in it
#[inline]
pub(crate) fn lit(m: &[[f32; 3]; 3], hlg: bool, v: [f32; 3]) -> [f32; 3] {
    let v = apply(m, v);
    if !hlg { return v; }
    let y = (0..3).map(|i| crate::LUMINANCE[i] * v[i]).sum::<f32>().max(0.0);
    v.map(|c| c * y.powf(0.2) * 1000.0 / 203.0)
}

pub(crate) const ONE: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

// `b` and then `a`, and the way back of `m`
pub(crate) fn after(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] { single(times(&double(a), &double(b))) }
pub(crate) fn back(m: &[[f32; 3]; 3]) -> [[f32; 3]; 3] { single(inverse(&double(m))) }
fn double(m: &[[f32; 3]; 3]) -> Matrix { m.map(|r| r.map(f64::from)) }

#[inline]
pub(crate) fn apply(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] { m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]) }

// a profile's curve at `v`, 0 to 1: exact, where the library's are quick
fn toned(curve: &ToneReprCurve, v: f32) -> f32 {
    let x = f64::from(v);
    let power = |a: f64, b: f64, g: f64| (a * x + b).max(0.0).powf(g);
    (match curve {
        ToneReprCurve::Lut(t) => match t.as_slice() {
            [] => x,
            [g] => x.powf(f64::from(*g) / 256.0),
            t => {
                let at = x.clamp(0.0, 1.0) * (t.len() - 1) as f64;
                let i = (at as usize).min(t.len() - 2);
                (f64::from(t[i]) + (f64::from(t[i + 1]) - f64::from(t[i])) * (at - i as f64)) / 65535.0
            }
        },
        ToneReprCurve::Parametric(p) => {
            let p: Vec<f64> = p.iter().map(|v| f64::from(*v)).collect();
            match p[..] {
                [g] => x.powf(g),
                [g, a, b] => if x >= -b / a { power(a, b, g) } else { 0.0 },
                [g, a, b, c] => if x >= -b / a { power(a, b, g) + c } else { c },
                [g, a, b, c, d] => if x >= d { power(a, b, g) } else { c * x },
                [g, a, b, c, d, e, f] => if x >= d { power(a, b, g) + e } else { c * x + f },
                _ => f64::NAN,
            }
        }
    }) as f32
}

// SMPTE ST 2084, with white at 203 candela (ITU-R BT.2408)
fn pq(v: f32) -> f32 {
    let (m1, m2, c1, c2, c3) = (2610.0 / 16384.0, 2523.0 / 32.0, 3424.0 / 4096.0, 2413.0 / 128.0, 2392.0 / 128.0);
    let p = f64::from(v.clamp(0.0, 1.0)).powf(1.0 / m2);
    (((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1) * 10_000.0 / 203.0) as f32
}

// ITU-R BT.2100's HLG: the scene's light, 0 to 1
fn hlg(v: f32) -> f32 {
    let (a, b, c) = (0.178_832_77f32, 0.284_668_92f32, 0.559_910_7f32);
    let v = v.clamp(0.0, 1.0);
    if v <= 0.5 { v * v / 3.0 } else { (((v - c) / a).exp() + b) / 12.0 }
}

// light in a space of these primaries to the connection space (D50), the
// white adapted by Bradford's method
fn to_xyz(xy: [[f64; 2]; 3], white: [f64; 2]) -> Matrix {
    let of = |[x, y]: [f64; 2]| { let y = if y.abs() < 1e-6 { 1e-6 } else { y }; [x / y, 1.0, (1.0 - x - y) / y] };
    let c = xy.map(of);
    let m = [[c[0][0], c[1][0], c[2][0]], [c[0][1], c[1][1], c[2][1]], [c[0][2], c[1][2], c[2][2]]];
    let (i, w) = (inverse(&m), of(white));
    let s = i.map(|r| r[0] * w[0] + r[1] * w[1] + r[2] * w[2]);
    times(&adapted(white), &m.map(|r| [r[0] * s[0], r[1] * s[1], r[2] * s[2]]))
}

fn adapted(white: [f64; 2]) -> Matrix {
    const B: Matrix = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let cone = |w: [f64; 3]| B.map(|r| r[0] * w[0] + r[1] * w[1] + r[2] * w[2]);
    let (from, to) = (cone([white[0] / white[1], 1.0, (1.0 - white[0] - white[1]) / white[1]]), cone(D50));
    let k = [to[0] / from[0], to[1] / from[1], to[2] / from[2]];
    times(&inverse(&B), &[B[0].map(|v| v * k[0]), B[1].map(|v| v * k[1]), B[2].map(|v| v * k[2])])
}

fn times(a: &Matrix, b: &Matrix) -> Matrix { a.map(|r| [0, 1, 2].map(|k| r[0] * b[0][k] + r[1] * b[1][k] + r[2] * b[2][k])) }

// of one that has none, numbers that are not finite: `sane` refuses them
fn inverse(m: &Matrix) -> Matrix {
    let c = |a: usize, b: usize, i: usize, k: usize| m[a][i] * m[b][k] - m[a][k] * m[b][i];
    let det = m[0][0] * c(1, 2, 1, 2) - m[0][1] * c(1, 2, 0, 2) + m[0][2] * c(1, 2, 0, 1);
    [[c(1, 2, 1, 2), -c(0, 2, 1, 2), c(0, 1, 1, 2)], [-c(1, 2, 0, 2), c(0, 2, 0, 2), -c(0, 1, 0, 2)], [c(1, 2, 0, 1), -c(0, 2, 0, 1), c(0, 1, 0, 1)]].map(|r| r.map(|v| v / det))
}

fn single(m: Matrix) -> [[f32; 3]; 3] { m.map(|r| r.map(|v| v as f32)) }
