//! Auto (photos.md, Adjust: the spec): looks at the photo once, small, and
//! says where Adjust's own sliders go. Nothing of it is drawn by itself: a
//! person sees what it did and moves it on.
use super::{tone, white, Ok};
use crate::light::{luminance, through, Picture};

/// The sliders it sets, in the order they are shown.
pub const SETS: [&str; 9] = ["exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance"];

// the level that `part` of all are below
fn at(by: &[f64], part: f64) -> f64 { by.get(((by.len().max(1) - 1) as f64 * part).round() as usize).copied().unwrap_or(0.5) }

/// `small`: the photo as Adjust gets it, at `MEASURED`. `much`: 1 is all of
/// it, 0 nothing. Each of `SETS` as the edit keeps it, whole numbers, Exposure
/// in twentieths of a stop.
pub fn auto(small: &Picture, much: f32) -> [(&'static str, f32); 9] {
    let mut by: Vec<f64> = small.px.iter().map(|p| tone::level(f64::from(luminance(*p).max(0.0)))).collect();
    by.sort_by(f64::total_cmp);
    // the middle of it half way to where a middle is, in stops: a night stays a
    // night, snow stays snow. What is right already is left
    let middle = 0.5 * at(&by, 0.5) + 0.25 * (at(&by, 0.25) + at(&by, 0.75));
    let stops = (tone::light(0.47) / tone::light(middle.max(0.02))).log2();
    let exposure = (stops.signum() * (stops.abs() - 0.35).max(0.0) * 0.5).clamp(-1.0, 1.5);
    let now: Vec<f64> = by.iter().map(|y| tone::level(tone::light(*y) * exposure.exp2())).collect();
    // what got near white, or past it, comes back; what is nearly black comes up
    let high = at(&now, 0.97);
    let highlights = (-(high - 0.88) * 3.5).clamp(-0.7, 0.0);
    let low = at(&now, 0.1);
    let shadows = ((0.14 - low) * 3.5).clamp(0.0, 0.45);
    let top = at(&now, 1.0);
    let now: Vec<f64> = now.iter().map(|y| tone::shadows(tone::highlights(*y, highlights, top), shadows)).collect();
    // the lightest and the darkest of it to the ends, or nearly
    let (w, b) = (at(&now, 0.995).clamp(0.3, 2.0), at(&now, 0.005).clamp(0.0, 0.5));
    let whites = if w < 1.0 { (0.97 - w) / (0.25 * w * w * w) } else { -(w - 0.97) / 0.25 }.clamp(-0.4, 0.5);
    let blacks = ((0.02 - b) / (0.12 * (1.0 - b).powi(6))).clamp(-0.5, 0.0);
    let now: Vec<f64> = now.iter().map(|y| tone::blacks(tone::whites(*y, whites), blacks)).collect();
    // flat, as through a window, a little more apart
    let contrast = ((0.42 - (at(&now, 0.9) - at(&now, 0.1))) * 0.6).clamp(0.0, 0.2);

    // the light's colour by what is nearly grey: half of the way, for an
    // evening is meant to be warm
    let ok = Ok::default();
    let (mut sum, mut all, mut colour) = ([0f64; 3], 0.0, 0.0);
    for p in &small.px {
        let [l, a, b] = ok.of(*p);
        let c = (a * a + b * b).sqrt();
        colour += f64::from(c);
        if !(0.25..0.97).contains(&l) { continue; }
        let much = f64::from((1.0 - c / 0.07).max(0.0) / l.powi(3));
        for k in 0..3 { sum[k] += much * f64::from(p[k]); }
        all += much;
    }
    let n = small.px.len().max(1) as f64;
    // (of too little a judgement is a guess)
    let (mut temperature, mut tint) = (0f64, 0f64);
    if all / n > 0.05 {
        let grey = sum.map(|v| (v / all) as f32);
        let off = |t: f64, g: f64| { let [l, a, b] = ok.of(through(&super::single(&white(t as f32, g as f32)), grey)); [f64::from(a / l), f64::from(b / l)] };
        for _ in 0..6 {
            let (o, h) = (off(temperature, tint), 0.02);
            let (x, y) = (off(temperature + h, tint), off(temperature, tint + h));
            let m = [[(x[0] - o[0]) / h, (y[0] - o[0]) / h], [(x[1] - o[1]) / h, (y[1] - o[1]) / h]];
            let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
            if det.abs() < 1e-9 { break; }
            temperature = (temperature - (o[0] * m[1][1] - m[0][1] * o[1]) / det).clamp(-1.0, 1.0);
            tint = (tint - (m[0][0] * o[1] - m[1][0] * o[0]) / det).clamp(-1.0, 1.0);
        }
    }
    let (temperature, tint) = ((temperature * 0.5).clamp(-0.25, 0.25), (tint * 0.5).clamp(-0.25, 0.25));
    // (one without colour stays one)
    let mean = colour / n;
    let vibrance = if mean < 0.01 { 0.0 } else { ((0.1 - mean) * 3.0).clamp(0.0, 0.25) };

    let m = f64::from(much);
    let whole = |v: f64| (v * m * 100.0).round() as f32;
    let all = [(exposure * m * 20.0).round() as f32 / 20.0, whole(contrast), whole(highlights), whole(shadows), whole(whites), whole(blacks), whole(temperature), whole(tint), whole(vibrance)];
    std::array::from_fn(|i| (SETS[i], all[i] + 0.0))
}
