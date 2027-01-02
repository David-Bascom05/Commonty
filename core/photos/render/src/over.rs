//! The vignette and the grain (photos.md, Filters: the spec; photos-core,
//! over.rs): the last stages, over whatever the others made of the photo.
use crate::light::{luminance, rows, Picture};
use crate::stages::See;
use commonty_photos_core::frame::{Frame, Geometry};
use commonty_photos_core::over::{self, GRAIN, VIGNETTE};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_core::tools::{spec, Tool};
use serde_json::Value;

// a corner at the full amount has this many stops more or less light
const STOPS: f32 = 3.0;

// It lies round what is left of the photo, not round what was cropped away:
// each pixel's place is taken to where it stands there. Light is taken or
// given by stops, so colours stay as they are.
pub(crate) fn vignette(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(t) = see.recipe.tool(VIGNETTE) else { return Ok(()) };
    let v = over::vignette(t);
    let frame = Frame::new(f64::from(see.whole.0), f64::from(see.whole.1), &Geometry::of(see.recipe));
    // 0 in the middle and 1 in a corner
    let (size, soft) = (v.size / 100.0, v.soft / 100.0);
    let (from, to) = (size * (1.0 - soft), (size + (1.0 - size) * soft).max(size * (1.0 - soft) + 0.01));
    let much = v.amount / 100.0 * STOPS;
    let (w, h) = (p.width as usize, f64::from(p.height));
    rows(&mut p.px, w, |y0, part| for (y, row) in part.chunks_exact_mut(w).enumerate() {
        for (x, c) in row.iter_mut().enumerate() {
            let (u, v) = frame.from_source((x as f64 + 0.5) / w as f64, ((y0 + y) as f64 + 0.5) / h);
            let r = ((2.0 * u - 1.0).hypot(2.0 * v - 1.0) * std::f64::consts::FRAC_1_SQRT_2) as f32;
            // (a place no edit shows may have none there)
            let t = ((if r.is_finite() { r } else { 1.0 } - from) / (to - from)).clamp(0.0, 1.0);
            let k = (much * t * t * (3.0 - 2.0 * t)).exp2();
            *c = c.map(|v| v * k);
        }
    });
    Ok(())
}

// how much of a level's whole range the full amount moves a middle grey by
const DEEP: f32 = 0.11;
// a grain's side, as a part of the photo's longer one, at size 0 and at 100
const SIDES: (f32, f32) = (1.0 / 3000.0, 1.0 / 600.0);

// a number from about -2 to 2, its mean 0, that is always the same at one place
#[inline(always)]
fn told(x: i32, y: i32) -> f32 {
    // (splitmix64's last steps, by Sebastiano Vigna, in the public domain)
    let mut z = ((x as u32 as u64) << 32 | u64::from(y as u32)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    // four small numbers together are near to a bell
    let sum = (z & 0xffff) + (z >> 16 & 0xffff) + (z >> 32 & 0xffff) + (z >> 48);
    (sum as f32 / 65535.0 - 2.0) * 1.73
}

// between the four grains round a place
#[inline(always)]
fn at(x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v, i, j) = (ease(x - x0), ease(y - y0), x0 as i32, y0 as i32);
    let (a, b) = (told(i, j) * (1.0 - u) + told(i + 1, j) * u, told(i, j + 1) * (1.0 - u) + told(i + 1, j + 1) * u);
    a * (1.0 - v) + b * v
}

// The grains lie on the photo by parts of its size, so they are the same each
// time and at every size: where the picture is smaller than its original, a
// pixel has the mean of those in it. Most is seen in the middle greys, none
// in black, and the colour stays.
pub(crate) fn grain(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(t) = see.recipe.tool(GRAIN) else { return Ok(()) };
    let g = over::grain(t);
    let much = g.amount / 100.0 * DEEP;
    let side = SIDES.0 * (SIDES.1 / SIDES.0).powf(g.size / 100.0);
    // one pixel, in grains
    let step = 1.0 / (p.width.max(p.height).max(1) as f32 * side);
    // (as many looks at the grains whatever the size: fewer pixels, more in each)
    let n = ((step * 1.5).ceil() as usize).clamp(1, 16);
    let w = p.width as usize;
    rows(&mut p.px, w, |y0, part| for (y, row) in part.chunks_exact_mut(w).enumerate() {
        for (x, c) in row.iter_mut().enumerate() {
            let light = luminance(*c);
            if light.is_nan() || light <= 0.0 { continue; }
            let mut sum = 0.0;
            for j in 0..n { for i in 0..n {
                let part = |k: usize| (k as f32 + 0.5) / n as f32;
                sum += at((x as f32 + part(i)) * step, ((y0 + y) as f32 + part(j)) * step);
            } }
            let level = light.powf(1.0 / 2.4);
            let seen = level.min(1.0);
            let moved = level + much * seen * (3.2 * (1.0 - seen) + 0.2) * sum / (n * n) as f32;
            let k = (moved.max(0.0) / level).powf(2.4);
            *c = c.map(|v| v * k);
        }
    });
    Ok(())
}

/// A program's: an amount and what goes with it (photos-core, over.rs). What is
/// not said stays as it is; an amount of 0, or null, takes it off.
pub(crate) fn ask(r: &mut Recipe, name: &str, v: &Value) -> Result<Value, String> {
    let mut set = r.tool(name).map(|t| t.set.clone()).unwrap_or_default();
    match v {
        Value::Null => set.clear(),
        Value::Object(o) => set.extend(o.iter().map(|(k, v)| (k.clone(), v.clone()))),
        _ => return Err("an amount, and its size".into()),
    }
    let tool = (!set.is_empty()).then(|| Tool::new(1, Value::Object(set)));
    if let (Some(t), Some(s)) = (&tool, spec(name)) { (s.check)(t).map_err(|e| format!("takes {e}"))?; }
    r.set(name, tool.filter(|t| t.amount() != 0.0));
    Ok(r.tool(name).map_or(Value::Null, |t| Value::Object(t.set.clone())))
}

#[cfg(test)]
mod tests {
    use crate::{stages::Photo, RgbImage};
    use commonty_photos_core::recipe::{Recipe, Rect};
    use commonty_photos_core::tools::Tool;
    use image::Rgb;
    use serde_json::{json, Value};

    fn with(name: &str, set: Value) -> Recipe { let mut r = Recipe::default(); r.set(name, Some(Tool::new(1, set))); r }
    #[test]
    fn what_is_not_said_stays_as_it_is() {
        let mut r = Recipe::default();
        let mut asked = |name, v: Value| super::ask(&mut r, name, &v);
        assert_eq!(asked("vignette", json!({ "amount": -30, "soft": 80 })).unwrap(), json!({ "amount": -30, "soft": 80 }));
        assert_eq!(asked("vignette", json!({ "size": 20 })).unwrap(), json!({ "amount": -30, "size": 20, "soft": 80 }));
        for bad in [json!(3), json!({ "amount": -101 }), json!({ "turns": 1 }), json!({ "amount": "1" })] { assert!(asked("vignette", bad.clone()).is_err(), "{bad}"); }
        assert!(asked("grain", json!({ "size": 9 })).is_err(), "a size of none");
        assert!(asked("vignette", json!({ "amount": 0 })).unwrap().is_null() && asked("grain", Value::Null).unwrap().is_null());
        assert!(r.is_empty());
    }

    fn grey(w: u32, h: u32) -> Photo { Photo::of(&RgbImage::from_pixel(w, h, Rgb([128; 3])), (w, h)) }

    #[test]
    fn a_vignette_lies_round_what_is_left() {
        let photo = grey(300, 200);
        let r = with("vignette", json!({ "amount": -100 }));
        let (p, flat) = (photo.light(&r).unwrap(), photo.light(&Recipe::default()).unwrap().px[0][0]);
        let at = |p: &crate::light::Picture, x: usize, y: usize| p.px[y * 300 + x][0] / flat;
        assert!((at(&p, 150, 100) - 1.0).abs() < 1e-4 && (at(&p, 0, 0) - 0.125).abs() < 0.01 && at(&p, 0, 100) > at(&p, 0, 0), "{}", at(&p, 0, 0));
        // the crop's own corner is as dark as the photo's was
        let cropped = Recipe { crop: Some(Rect { x: 0.5, y: 0.5, w: 0.5, h: 0.5 }), ..r };
        let p = photo.light(&cropped).unwrap();
        assert!((at(&p, 150, 100) - 0.125).abs() < 0.02 && (at(&p, 225, 150) - 1.0).abs() < 1e-3);
        let lighter = photo.light(&with("vignette", json!({ "amount": 50, "size": 0, "soft": 0 }))).unwrap();
        assert!((at(&lighter, 0, 0) - 1.5f32.exp2()).abs() < 0.01);
    }

    fn spread(v: &[f32]) -> f32 { let m = v.iter().sum::<f32>() / v.len() as f32; (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt() }

    #[test]
    fn grain_is_the_same_each_time_and_of_one_size_at_every_size() {
        for size in [0, 25, 100] {
            let r = with("grain", json!({ "amount": 100, "size": size }));
            let large = grey(2400, 1600).light(&r).unwrap();
            assert_eq!(large, grey(2400, 1600).light(&r).unwrap());
            // made smaller after it, or drawn on the smaller picture: the same grains
            let after = large.small(800);
            let before = Photo::of(&RgbImage::from_pixel(800, 533, Rgb([128; 3])), (2400, 1600)).light(&r).unwrap();
            let (a, b): (Vec<f32>, Vec<f32>) = (after.px.iter().map(|p| p[1]).collect(), before.px.iter().map(|p| p[1]).collect());
            let (sa, sb) = (spread(&a), spread(&b));
            let (ma, mb) = (a.iter().sum::<f32>() / a.len() as f32, b.iter().sum::<f32>() / b.len() as f32);
            let alike = a.iter().zip(&b).map(|(x, y)| (x - ma) * (y - mb)).sum::<f32>() / a.len() as f32 / (sa * sb);
            assert!((sa / sb - 1.0).abs() < 0.15 && alike > 0.9, "{size}: {sa} {sb} {alike}");
        }
    }

    #[test]
    fn grain_keeps_the_light_the_colour_and_black() {
        let r = with("grain", json!({ "amount": 100, "size": 100 }));
        let of = |c: [u8; 3]| Photo::of(&RgbImage::from_pixel(600, 400, Rgb(c)), (600, 400));
        assert!(of([0; 3]).draw(&r).unwrap().pixels().all(|p| p.0 == [0; 3]));
        let (p, was) = (of([180, 120, 90]).light(&r).unwrap(), of([180, 120, 90]).light(&Recipe::default()).unwrap().px[0]);
        let mean = p.px.iter().map(|c| c[1]).sum::<f32>() / p.px.len() as f32;
        assert!((mean / was[1] - 1.0).abs() < 0.03, "{mean} {}", was[1]);
        assert!(p.px.iter().all(|c| (c[0] / c[1] - was[0] / was[1]).abs() < 1e-3));
        assert!(spread(&p.px.iter().map(|c| c[1]).collect::<Vec<_>>()) > 0.02);
    }
}
