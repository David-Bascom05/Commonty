//! Match a photo (photos.md, Filters: the spec): one photo takes on the light,
//! the contrast and the colour of another's dark, middle and bright parts. By
//! numbers alone: how each colour's light is spread in the two is measured, and
//! what takes one to the other is set as Adjust's own tools, a step of exposure
//! and a curve for each colour. Nothing else of the other photo is in it.
use crate::light::Picture;
use crate::RgbImage;
use commonty_photos_core::looks::{Look, Tools, CURVES};
use commonty_photos_core::tools::Tool;
use serde_json::json;

// where the light is measured: so much of the photo is darker
const PARTS: [f32; 9] = [0.01, 0.05, 0.15, 0.3, 0.5, 0.7, 0.85, 0.95, 0.99];
// a curve is no steeper and no flatter than this, so no steps and no mud
const STEEP: (f32, f32) = (0.45, 2.2);
// where the curves have their points
const STEPS: usize = 16;
// a side of the picture measured on
const SIDE: u32 = 256;

type Levels = Vec<[f32; 3]>;
fn linear(v: f32) -> f32 { if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }
fn level(v: f32) -> f32 { let v = v.max(0.0); if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }
fn light(p: [f32; 3]) -> f32 { 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]) }

// its levels as a screen has them, each from 0 to 1
fn levels(img: &RgbImage) -> Levels { Picture::of(img).small(SIDE).shown().pixels().map(|p| p.0.map(|v| f32::from(v) / 255.0)).collect() }

fn spread(mut v: Vec<f32>) -> [f32; 9] {
    v.sort_by(f32::total_cmp);
    PARTS.map(|p| v[((v.len() - 1) as f32 * p).round() as usize])
}

// Oklab's two colours of a pixel, by Björn Ottosson's numbers (public domain)
fn colour(p: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = p.map(linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s)
}
// Every tone of skin has nearly one hue, whatever its light: between red and
// yellow, neither grey nor bright paint
fn hue(p: [f32; 3]) -> (f32, f32) { let (_, a, b) = colour(p); (b.atan2(a).to_degrees(), a.hypot(b)) }
const SKIN: (f32, f32) = (22.0, 82.0);
fn skin(p: [f32; 3]) -> bool { let (h, c) = hue(p); (30.0..=75.0).contains(&h) && (0.03..=0.16).contains(&c) && colour(p).0 > 0.2 }
// how far its hue may be taken, in degrees, and how much stronger or weaker its
// colour may get
const TURNED: f32 = 9.0;
const STRONGER: (f32, f32) = (0.6, 1.5);

// a line through what was measured, kept from being too steep or too flat, as
// points at even steps
fn curve(from: [f32; 9], to: [f32; 9]) -> [f32; STEPS + 1] {
    let mut at: Vec<(f32, f32)> = vec![];
    for (x, y) in from.into_iter().zip(to) { if at.last().is_none_or(|l| x - l.0 > 0.01) { at.push((x, y)); } }
    // past what was measured it goes on to black and to white
    let (a, b) = (at[0], at[at.len() - 1]);
    if a.0 > 0.0 { at.insert(0, (0.0, (a.1 - a.0 * (a.1 / a.0.max(0.01)).clamp(STEEP.0, STEEP.1)).max(0.0))); }
    if b.0 < 1.0 { at.push((1.0, (b.1 + (1.0 - b.0) * ((1.0 - b.1) / (1.0 - b.0).max(0.01)).clamp(STEEP.0, STEEP.1)).min(1.0))); }
    let on = |x: f32| {
        let i = at.partition_point(|p| p.0 <= x).clamp(1, at.len() - 1);
        let (p, q) = (at[i - 1], at[i]);
        p.1 + (q.1 - p.1) * ((x - p.0) / (q.0 - p.0)).clamp(0.0, 1.0)
    };
    let raw: [f32; STEPS + 1] = std::array::from_fn(|i| on(i as f32 / STEPS as f32));
    // each point with its neighbours, so no corner shows
    let soft: [f32; STEPS + 1] = std::array::from_fn(|i| if i == 0 || i == STEPS { raw[i] } else { (raw[i - 1] + 2.0 * raw[i] + raw[i + 1]) / 4.0 });
    held(soft)
}
// from its middle outwards, no step too steep or too flat
fn held(mut c: [f32; STEPS + 1]) -> [f32; STEPS + 1] {
    let (mid, one) = (STEPS / 2, 1.0 / STEPS as f32);
    for i in mid..STEPS { c[i + 1] = (c[i] + (c[i + 1] - c[i]).clamp(STEEP.0 * one, STEEP.1 * one)).min(1.0); }
    for i in (0..mid).rev() { c[i] = (c[i + 1] - (c[i + 1] - c[i]).clamp(STEEP.0 * one, STEEP.1 * one)).max(0.0); }
    c
}
fn along(c: &[f32; STEPS + 1], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) * STEPS as f32;
    let i = (x as usize).min(STEPS - 1);
    c[i] + (c[i + 1] - c[i]) * (x - i as f32)
}

/// What gives `own` the colours of `other`, both as they are seen now.
pub fn matched(own: &RgbImage, other: &RgbImage) -> Look {
    let (own, other) = (levels(own), levels(other));
    if own.is_empty() || other.is_empty() { return look(0.0, None); }
    // the whole of the light first, as far as a middle grey is off
    let middle = |v: &Levels| spread(v.iter().map(|p| light(*p)).collect())[4].max(0.002);
    let stops = ((middle(&other) / middle(&own)).log2().clamp(-1.5, 1.5) * 20.0).round() / 20.0;
    let lit: Levels = own.iter().map(|p| p.map(|v| level(linear(v) * stops.exp2()).min(1.0))).collect();
    let of = |v: &Levels, k: usize| spread(v.iter().map(|p| p[k]).collect());
    let curves = [0, 1, 2].map(|k| curve(of(&lit, k), of(&other, k)));
    // What they have in common is light; what sets them apart is colour. Skin
    // that would leave the colours of skin takes less of the colour, and where
    // the contrast alone does it, less of that
    let common: [f32; STEPS + 1] = std::array::from_fn(|i| (curves[0][i] + curves[1][i] + curves[2][i]) / 3.0);
    let with = |much: f32| curves.map(|c| held(std::array::from_fn(|i| (common[i] + (c[i] - common[i]) * much).clamp(0.0, 1.0))));
    let faces: Vec<(usize, (f32, f32))> = own.iter().enumerate().filter(|(_, p)| skin(**p)).map(|(i, p)| (i, hue(*p))).collect();
    let keeps = |c: &[[f32; STEPS + 1]; 3]| {
        let off = faces.iter().filter(|(i, (h, much))| {
            let (to, now) = hue(std::array::from_fn(|k| along(&c[k], lit[*i][k])));
            (to - h).abs() > TURNED || !(SKIN.0..=SKIN.1).contains(&to) || !(STRONGER.0..=STRONGER.1).contains(&(now / much))
        }).count();
        off * 20 <= faces.len()
    };
    if faces.len() * 200 <= own.len() || keeps(&with(1.0)) { return look(stops, Some(with(1.0))); }
    let plain = |much: f32| [held(std::array::from_fn(|i| { let x = i as f32 / STEPS as f32; x + (common[i] - x) * much })); 3];
    let most = |made: &dyn Fn(f32) -> [[f32; STEPS + 1]; 3]| {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..7 { let m = (lo + hi) / 2.0; if keeps(&made(m)) { lo = m; } else { hi = m; } }
        made(lo)
    };
    look(stops, Some(if keeps(&with(0.0)) { most(&with) } else { most(&plain) }))
}

/// The name a match has in the edit.
pub const NAME: &str = "Match";

fn look(stops: f32, curves: Option<[[f32; STEPS + 1]; 3]>) -> Look {
    let mut tools = Tools::new();
    if stops != 0.0 { tools.insert("exposure".into(), Tool::new(1, json!({ "amount": (f64::from(stops) * 100.0).round() / 100.0 }))); }
    if let Some(c) = curves {
        let line = |c: &[f32; STEPS + 1]| -> Vec<[f64; 2]> { c.iter().enumerate().map(|(i, y)| [i as f64 / STEPS as f64, (f64::from(*y) * 1e4).round() / 1e4]).collect() };
        tools.insert(CURVES.into(), Tool::new(1, json!({ "red": line(&c[0]), "green": line(&c[1]), "blue": line(&c[2]) })));
    }
    Look::new(NAME, tools)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    // a made-up scene: a sky, a ground, a wall and a face of a given tone
    fn scene(face: Option<[f32; 3]>) -> Levels {
        (0..160 * 120).map(|i| {
            let (x, y) = (i % 160, i / 160);
            let (u, v) = (x as f32 / 160.0, y as f32 / 120.0);
            let n = ((x * 7919 + y * 104_729) % 97) as f32 / 97.0 * 0.04;
            if let Some(f) = face.filter(|_| (u - 0.5).hypot((v - 0.5) * 0.75) < 0.16) { return f.map(|c| (c * (0.75 + 0.5 * u) + n).min(1.0)); }
            if v < 0.4 { [0.45 + 0.3 * v + n, 0.62 + 0.2 * v + n, 0.85 + n] } else if u < 0.3 { [0.5 * v + n, 0.42 * v + n, 0.35 * v + n] } else { [0.2 + 0.25 * u + n, 0.35 * v + n, 0.1 + n] }
        }).collect()
    }
    fn picture(v: &Levels) -> RgbImage { RgbImage::from_fn(160, 120, |x, y| Rgb(v[(y * 160 + x) as usize].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))) }
    // what Adjust's exposure and curves make of it
    fn through(v: &Levels, l: &Look) -> Levels {
        let k = l.tools.get("exposure").map_or(0.0, |t| t.amount()).exp2();
        let lines = ["red", "green", "blue"].map(|c| { let p: Vec<(f32, f32)> = serde_json::from_value(l.tools[CURVES].set[c].clone()).unwrap(); let a: [f32; STEPS + 1] = std::array::from_fn(|i| p[i].1); a });
        v.iter().map(|p| std::array::from_fn(|i| along(&lines[i], level(linear(p[i]) * k)))).collect()
    }
    fn lab(p: [f64; 3]) -> [f64; 3] {
        let [r, g, b] = p.map(|v| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
        let (x, y, z) = (f((0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47), f(0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b), f((0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83));
        [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
    }
    // CIEDE2000, by the formulas of Sharma, Wu and Dalal (2005)
    fn apart(p: [f64; 3], q: [f64; 3]) -> f64 {
        let ([l1, a1, b1], [l2, a2, b2]) = (p, q);
        let c = f64::midpoint(a1.hypot(b1), a2.hypot(b2)).powi(7);
        let g = 1.5 - 0.5 * (c / (c + 25f64.powi(7))).sqrt();
        let (a1, a2) = (a1 * g, a2 * g);
        let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
        let angle = |a: f64, b: f64| if a == 0.0 && b == 0.0 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) };
        let (h1, h2) = (angle(a1, b1), angle(a2, b2));
        let none = c1 * c2 == 0.0;
        let dh = if none { 0.0 } else { (h2 - h1 + 540.0).rem_euclid(360.0) - 180.0 };
        let (dl, dc, dhh) = (l2 - l1, c2 - c1, 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin());
        let (l, c) = (f64::midpoint(l1, l2), f64::midpoint(c1, c2));
        let h = if none { h1 + h2 } else if (h1 - h2).abs() <= 180.0 { f64::midpoint(h1, h2) } else if h1 + h2 < 360.0 { (h1 + h2 + 360.0) / 2.0 } else { (h1 + h2 - 360.0) / 2.0 };
        let cos = |d: f64| d.to_radians().cos();
        let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0) - 0.20 * cos(4.0 * h - 63.0);
        let sl = 1.0 + 0.015 * (l - 50.0).powi(2) / (20.0 + (l - 50.0).powi(2)).sqrt();
        let (sc, sh) = (1.0 + 0.045 * c, 1.0 + 0.015 * c * t);
        let rt = -2.0 * (c.powi(7) / (c.powi(7) + 25f64.powi(7))).sqrt() * (60.0 * (-((h - 275.0) / 25.0).powi(2)).exp()).to_radians().sin();
        ((dl / sl).powi(2) + (dc / sc).powi(2) + (dhh / sh).powi(2) + rt * (dc / sc) * (dhh / sh)).sqrt()
    }
    fn mean(v: &[[f32; 3]]) -> [f64; 3] { lab([0, 1, 2].map(|k| v.iter().map(|p| f64::from(p[k])).sum::<f64>() / v.len() as f64)) }

    #[test]
    fn the_measure_is_ciede2000() {
        // two pairs of Sharma's own table
        assert!((apart([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485]) - 2.0425).abs() < 1e-4);
        assert!((apart([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387]) - 1.2644).abs() < 1e-4);
    }

    // the same place in another light, warmer, darker, flatter: its average
    // colours are within 5
    #[test]
    fn a_photo_in_the_same_light_is_met() {
        let own = scene(None);
        for (gain, lift, name) in [([1.2, 1.0, 0.75], 0.0, "warm"), ([0.6, 0.62, 0.7], 0.0, "dark"), ([0.8, 0.8, 0.8], 0.12, "flat"), ([1.0, 1.0, 1.0], 0.0, "itself")] {
            let other: Levels = own.iter().map(|p| std::array::from_fn(|k| (level(linear(p[k]) * gain[k]) * (1.0 - lift) + lift).min(1.0))).collect();
            let l = matched(&picture(&own), &picture(&other));
            commonty_photos_core::looks::check(&l.tool()).unwrap();
            let to = through(&own, &l);
            let off = apart(mean(&to), mean(&other));
            assert!(off < 5.0, "{name}: {off}, {} before", apart(mean(&own), mean(&other)));
            // in its dark, middle and bright parts too
            for part in 0..3 {
                let third = |v: &Levels| { let mut v = v.clone(); v.sort_by(|a, b| light(*a).total_cmp(&light(*b))); let n = v.len() / 3; v[part * n..(part + 1) * n].to_vec() };
                let off = apart(mean(&third(&to)), mean(&third(&other)));
                assert!(off < 5.0, "{name}, part {part}: {off}");
            }
        }
    }

    // skin of any tone, matched to a photo all blue, green or red, is still skin
    #[test]
    fn skin_stays_skin() {
        for tone in [[0.95, 0.8, 0.7], [0.8, 0.6, 0.48], [0.55, 0.37, 0.27], [0.33, 0.21, 0.16]] {
            let own = scene(Some(tone));
            for cast in [[0.3, 0.5, 1.0], [0.4, 1.0, 0.4], [1.0, 0.3, 0.3], [1.0, 0.5, 0.1]] {
                let other: Levels = scene(None).iter().map(|p| std::array::from_fn(|k| p[k] * cast[k])).collect();
                let to = through(&own, &matched(&picture(&own), &picture(&other)));
                let faces: Vec<usize> = (0..own.len()).filter(|i| skin(own[*i])).collect();
                let kept = faces.iter().filter(|i| { let (h, was) = (hue(to[**i]).0, hue(own[**i]).0); (h - was).abs() < TURNED + 3.0 }).count();
                assert!(faces.len() > 500 && kept * 10 >= faces.len() * 9, "{tone:?} {cast:?}: {kept} of {}", faces.len());
            }
        }
    }

    #[test]
    fn nothing_of_the_other_photo_is_kept_and_the_same_two_give_the_same() {
        let (a, b) = (picture(&scene(None)), RgbImage::from_pixel(9, 5, Rgb([10, 200, 90])));
        let l = matched(&a, &b);
        assert_eq!(l, matched(&a, &b));
        assert!(l.name == NAME && l.tools.keys().all(|k| k == "exposure" || k == CURVES));
        // one colour, black or nothing at all: no harm
        for odd in [RgbImage::new(4, 4), RgbImage::from_pixel(1, 1, Rgb([255; 3])), RgbImage::new(0, 0)] {
            for (x, y) in [(&a, &odd), (&odd, &a)] { commonty_photos_core::looks::check(&matched(x, y).tool()).unwrap(); }
        }
    }
}
