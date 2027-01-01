//! Adjust's masks (photos.md, Adjust: the spec): the same tools once more, over
//! a part of the photo. How much of a mask is at a place is worked out from
//! the place itself, so a small preview and a large export agree.
use crate::adjust::{all, detail, fast, Adjust, Kept, Ok, Piece, Set, PIECE};
use crate::light::{luminance, rows, Picture};
use crate::stages::See;
use commonty_photos_core::masks::{masks, At, Mask, Shape, Stroke};
use commonty_photos_core::tools::Tool;
use commonty_photos_select::Mask as Selected;
use std::sync::{Arc, Mutex};

// the strokes of a brush are painted on a picture of their own, so long
const PAINTED: f32 = 1024.0;

enum Kind {
    Line { from: At, by: At },
    Round { at: At, size: At, cos: f32, sin: f32, inner: f32 },
    Painted { w: usize, h: usize, much: Vec<f32> },
    Light { from: f32, to: f32, soft: f32 },
    Colour { ok: Ok, of: [f32; 3], wide: f32 },
    Selected(Selected),
}
/// How much of a mask is at each place of a picture so large.
pub struct Cover<'a> { kind: Kind, invert: bool, taken: &'a Picture, side: At }

#[inline(always)]
fn smooth(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
#[inline(always)]
fn ramp(from: f32, to: f32, v: f32) -> f32 { smooth((v - from) / (to - from).max(1e-6)) }

impl<'a> Cover<'a> {
    /// `taken`: the photo as it was taken, of the size that is drawn.
    pub fn of(m: &Mask, taken: &'a Picture) -> Result<Self, String> {
        let most = taken.width.max(taken.height).max(1) as f32;
        // the picture in parts of its longer side
        let side = [taken.width as f32 / most, taken.height as f32 / most];
        let place = |p: &At| [p[0] * side[0], p[1] * side[1]];
        let kind = match &m.shape {
            Shape::Line { from, to } => {
                let (from, to) = (place(from), place(to));
                let d = [to[0] - from[0], to[1] - from[1]];
                let l = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
                Kind::Line { from, by: [d[0] / l, d[1] / l] }
            }
            Shape::Round { at, size, turn, soft } => {
                let (sin, cos) = turn.to_radians().sin_cos();
                Kind::Round { at: place(at), size: *size, cos, sin, inner: 1.0 - soft }
            }
            Shape::Brush { strokes } => {
                let (w, h) = ((side[0] * PAINTED).ceil().max(1.0) as usize, (side[1] * PAINTED).ceil().max(1.0) as usize);
                let mut much = vec![0.0; w * h];
                for s in strokes { paint(&mut much, w, h, s, side); }
                Kind::Painted { w, h, much }
            }
            Shape::Light { from, to, soft } => Kind::Light { from: *from, to: *to, soft: *soft },
            Shape::Colour { of, wide } => {
                let ok = Ok::default();
                let one = image::RgbImage::from_pixel(1, 1, image::Rgb(of.map(|v| v.round() as u8)));
                Kind::Colour { of: ok.of(Picture::of(&one).px[0]), ok, wide: *wide }
            }
            Shape::Selection { mask } => Kind::Selected(serde_json::from_value(mask.clone()).map_err(|_| "a mask that cannot be read")?),
        };
        Ok(Self { kind, invert: m.invert, taken, side })
    }

    /// For the pixels from `from` on, in one row.
    pub fn much(&self, from: usize, out: &mut [f32]) {
        let w = self.taken.width.max(1) as usize;
        let px = 1.0 / self.taken.width.max(self.taken.height).max(1) as f32;
        let (x0, y) = ((from % w) as f32 * px + px * 0.5, (from / w) as f32 * px + px * 0.5);
        if matches!(self.kind, Kind::Light { .. } | Kind::Colour { .. }) { self.like(from, out); return; }
        for (i, o) in out.iter_mut().enumerate() {
            let x = x0 + i as f32 * px;
            *o = match &self.kind {
                Kind::Line { from, by } => 1.0 - smooth((x - from[0]) * by[0] + (y - from[1]) * by[1]),
                Kind::Round { at, size, cos, sin, inner } => {
                    let (dx, dy) = (x - at[0], y - at[1]);
                    let d = (((dx * cos + dy * sin) / size[0]).powi(2) + ((dy * cos - dx * sin) / size[1]).powi(2)).sqrt();
                    // (an edge is a pixel wide at the least)
                    1.0 - ramp(inner.min(1.0 - px / size[0].min(size[1])), 1.0, d)
                }
                Kind::Painted { w, h, much } => between(much, *w, *h, x * PAINTED - 0.5, y * PAINTED - 0.5),
                Kind::Light { .. } | Kind::Colour { .. } => 0.0,
                Kind::Selected(m) => m.at(x / self.side[0], y / self.side[1]),
            };
            if self.invert { *o = 1.0 - *o; }
        }
    }

    // by what the photo has there, several pixels at once
    fn like(&self, from: usize, out: &mut [f32]) {
        let mut px: Piece = [[0.0; PIECE]; 3];
        for (out, seen) in out.chunks_mut(PIECE).zip(self.taken.px[from..].chunks(PIECE)) {
            for (i, p) in seen.iter().enumerate().take(out.len()) { [px[0][i], px[1][i], px[2][i]] = *p; }
            match &self.kind {
                Kind::Light { from, to, soft } => {
                    let s = soft.max(0.01);
                    // (an end at black or white has nothing past it to fade into)
                    let (low, high) = (if *from <= 0.0 { -9.0 } else { *from }, if *to >= 1.0 { 9.0 } else { *to });
                    let (from, to) = (low - s, high + s);
                    all(&mut px, |p| {
                        let v = luminance(p).max(0.0);
                        // sRGB's own curve
                        let l = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * fast::exp2(fast::log2(v.max(1e-6)) / 2.4) - 0.055 };
                        [ramp(from, low, l) * (1.0 - ramp(high, to, l)), 0.0, 0.0]
                    });
                }
                Kind::Colour { ok, of, wide } => {
                    let (of, from, by) = (*of, wide * 0.12, 1.0 / (wide * 0.18));
                    all(&mut px, |p| ok.of(p));
                    let [l, a, b] = &mut px;
                    // its colour counts, and its light a little
                    for ((l, a), b) in l.iter_mut().zip(a).zip(b) {
                        let (dl, da, db) = (0.25 * (*l - of[0]), *a - of[1], *b - of[2]);
                        *l = 1.0 - smooth(((dl * dl + da * da + db * db).sqrt() - from) * by);
                    }
                }
                _ => {}
            }
            for (o, v) in out.iter_mut().zip(&px[0]) { *o = if self.invert { 1.0 - v } else { *v }; }
        }
    }
}

fn between(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (i, j) = (x as usize, y as usize);
    let (i1, j1, fx, fy) = ((i + 1).min(w - 1), (j + 1).min(h - 1), x - i as f32, y - j as f32);
    let row = |j: usize| v[j * w + i] * (1.0 - fx) + v[j * w + i1] * fx;
    row(j) * (1.0 - fy) + row(j1) * fy
}

// one stroke: as far as it is from the line through its places. Where it goes
// over itself it is no stronger
fn paint(out: &mut [f32], w: usize, h: usize, s: &Stroke, side: At) {
    let r = (s.size * 0.5 * PAINTED).max(0.75);
    let inner = (r * (1.0 - s.soft)).min(r - 1.0);
    let at: Vec<At> = s.at.iter().map(|p| [p[0] * side[0] * PAINTED - 0.5, p[1] * side[1] * PAINTED - 0.5]).collect();
    // the nearest the line comes to each place, squared
    let mut far = vec![f32::MAX; w * h];
    let one = [at[0], at[0]];
    let pairs: Vec<&[At]> = if at.len() == 1 { vec![&one] } else { at.windows(2).collect() };
    for p in pairs {
        let ([ax, ay], [bx, by]) = (p[0], p[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let l = dx * dx + dy * dy;
        let range = |a: f32, b: f32, n: usize| ((a.min(b) - r).floor().clamp(0.0, n as f32) as usize, (a.max(b) + r + 1.0).ceil().clamp(0.0, n as f32) as usize);
        let ((x0, x1), (y0, y1)) = (range(ax, bx, w), range(ay, by, h));
        for y in y0..y1 {
            for (x, f) in (x0..x1).zip(&mut far[y * w + x0..y * w + x1.max(x0)]) {
                let (px, py) = (x as f32 - ax, y as f32 - ay);
                let t = if l > 0.0 { ((px * dx + py * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
                *f = f.min((px - t * dx).powi(2) + (py - t * dy).powi(2));
            }
        }
    }
    for (o, f) in out.iter_mut().zip(&far).filter(|(_, f)| **f < (r + 1.0) * (r + 1.0)) {
        let much = 1.0 - ramp(inner, r, f.sqrt());
        *o = if s.erase { *o * (1.0 - much) } else { o.max(much) };
    }
}

/// What was measured for each mask last, and of what: while one of its sliders
/// moves the photo under it is the same.
#[derive(Default)]
pub struct Memo(Mutex<Vec<(Picture, Arc<Kept>)>>, Mutex<Vec<(Shape, Arc<Vec<u16>>)>>);
// how much of a mask is at each place is kept for pictures up to so many pixels
const KEPT: usize = 5_000_000;
impl Memo {
    // how much of it is where, in parts of 65,535: not worked out again while
    // its sliders move
    fn cover(&self, i: usize, m: &Mask, taken: &Picture) -> Result<Option<Arc<Vec<u16>>>, String> {
        if taken.px.len() > KEPT { return Result::Ok(None); }
        let mut all = self.1.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, c)) = all.get(i).filter(|(s, _)| *s == m.shape) { return Result::Ok(Some(c.clone())); }
        let cover = Cover::of(&Mask { invert: false, ..m.clone() }, taken)?;
        let mut out = vec![0u16; taken.px.len()];
        let w = taken.width as usize;
        rows(&mut out, w, |y, part| {
            let mut k = vec![0.0; w];
            for (i, row) in part.chunks_exact_mut(w).enumerate() {
                cover.much((y + i) * w, &mut k);
                for (o, k) in row.iter_mut().zip(&k) { *o = (k * 65_535.0).round() as u16; }
            }
        });
        let c = Arc::new(out);
        if i < all.len() { all[i] = (m.shape.clone(), c.clone()); } else if i == all.len() { all.push((m.shape.clone(), c.clone())); }
        Result::Ok(Some(c))
    }
    fn of(&self, i: usize, small: &Picture) -> Arc<Kept> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, kept)) = all.get(i).filter(|(was, _)| was == small) { return kept.clone(); }
        all.truncate(i);
        let kept = Arc::<Kept>::default();
        if all.len() == i { all.push((small.clone(), kept.clone())); }
        kept
    }
}

// one mask's tools over `p`, in the order they come over the whole photo
fn one(m: &Mask, p: &mut Picture, small: &Picture, kept: &Kept, kept_cover: Option<Arc<Vec<u16>>>, taken: &Picture, whole: (u32, u32)) -> Result<(), String> {
    if m.tools.is_empty() { return Result::Ok(()); }
    let cover = if kept_cover.is_none() { Some(Cover::of(m, taken)?) } else { None };
    let place = |from: usize, out: &mut [f32]| {
        if let Some(c) = &cover { c.much(from, out); }
        if let Some(c) = &kept_cover { for (o, c) in out.iter_mut().zip(&c[from..]) { let k = f32::from(*c) / 65_535.0; *o = if m.invert { 1.0 - k } else { k }; } }
    };
    let set = Set::of(|n| m.tools.get(n));
    let much = |n: &str| m.tools.get(n).map_or(0.0, Tool::amount) / 100.0;
    let (noise, sharpen) = (much("noise"), much("sharpen"));
    if noise == 0.0 && sharpen == 0.0 { Adjust::kept(&set, small, kept).over(p, place); return Result::Ok(()); }
    let scale = whole.0.max(whole.1) as f32 / p.width.max(p.height).max(1) as f32;
    let mut q = p.clone();
    if noise != 0.0 { detail::noise(&mut q, noise, scale); }
    Adjust::kept(&set, small, kept).draw(&mut q);
    if sharpen != 0.0 { detail::sharpen(&mut q, sharpen, whole, scale); }
    let w = p.width as usize;
    rows(&mut p.px, w, |y, part| {
        let mut k = vec![0.0; w];
        for (i, row) in part.chunks_exact_mut(w).enumerate() {
            let from = (y + i) * w;
            place(from, &mut k);
            for ((o, q), k) in row.iter_mut().zip(&q.px[from..]).zip(&k) { for c in 0..3 { o[c] += (q[c] - o[c]) * k; } }
        }
    });
    Result::Ok(())
}

/// The stage: one mask after another, each on what those before it made.
pub fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    let list = see.recipe.tool("masks").map_or(Result::Ok(Vec::new()), masks)?;
    let mut small = std::borrow::Cow::Borrowed(see.small);
    for (i, m) in list.iter().enumerate() {
        let kept = see.masks.map_or_else(Arc::default, |k| k.of(i, &small));
        let cover = match see.masks { Some(k) if !m.tools.is_empty() => k.cover(i, m, see.taken)?, _ => None };
        one(m, p, &small, &kept, cover, see.taken, see.whole)?;
        if i + 1 < list.len() {
            let mut next = small.as_ref().clone();
            one(m, &mut next, &small, &kept, None, see.taken_small, see.whole)?;
            small = std::borrow::Cow::Owned(next);
        }
    }
    Result::Ok(())
}

/// A picture with one of its masks laid over it in red, as it is made.
pub fn shown(img: &mut image::RgbImage, taken: &Picture, m: &Mask) -> Result<(), String> {
    let cover = Cover::of(m, taken)?;
    let w = img.width() as usize;
    let mut k = vec![0.0; w];
    for (y, row) in img.chunks_exact_mut(w * 3).enumerate() {
        cover.much(y * w, &mut k);
        for (p, k) in row.chunks_exact_mut(3).zip(&k) {
            for (v, to) in p.iter_mut().zip([255.0, 40.0, 40.0]) { *v = (f32::from(*v) + (to - f32::from(*v)) * k * 0.55).round() as u8; }
        }
    }
    Result::Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages::Photo;
    use commonty_photos_core::recipe::Recipe;
    use image::{Rgb, RgbImage};
    use serde_json::{json, Value};

    fn with(list: Value) -> Recipe { let mut r = Recipe::default(); r.set("masks", Some(Tool::new(1, json!({ "list": list })))); r.check().unwrap(); r }
    fn cover(shape: Value, img: &RgbImage) -> Vec<f32> {
        let p = Picture::of(img);
        let m = serde_json::from_value(json!({ "shape": shape })).unwrap();
        let mut out = vec![0.0; p.px.len()];
        let c = Cover::of(&m, &p).unwrap();
        for (y, row) in out.chunks_mut(p.width as usize).enumerate() { c.much(y * p.width as usize, row); }
        out
    }
    fn plain(w: u32, h: u32) -> RgbImage { RgbImage::from_pixel(w, h, Rgb([90, 120, 150])) }

    #[test]
    fn each_shape_is_where_it_is_put() {
        let img = plain(200, 100);
        let at = |v: &[f32], x: usize, y: usize| v[y * 200 + x];
        let line = cover(json!({ "kind": "line", "from": [0, 0.25], "to": [0, 0.75] }), &img);
        assert!(at(&line, 9, 10) == 1.0 && at(&line, 190, 90) == 0.0 && (at(&line, 100, 50) - 0.5).abs() < 0.03, "{}", at(&line, 100, 50));
        // as wide as high on a photo that is not
        let round = cover(json!({ "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.2] }), &img);
        assert!(at(&round, 100 + 38, 50) == 1.0 && at(&round, 100, 50 + 38) == 1.0 && at(&round, 100 + 42, 50) == 0.0 && at(&round, 100, 50 + 42) == 0.0);
        let turned = cover(json!({ "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.05], "turn": 90, "soft": 0.1 }), &img);
        assert!(at(&turned, 100, 50 + 30) == 1.0 && at(&turned, 100 + 30, 50) == 0.0);
        let stroke = json!({ "size": 0.1, "at": [[0.1, 0.5], [0.9, 0.5]] });
        let brush = cover(json!({ "kind": "brush", "strokes": [stroke, { "size": 0.1, "erase": true, "at": [[0.5, 0.5]] }] }), &img);
        assert!(at(&brush, 50, 50) == 1.0 && at(&brush, 50, 58) == 1.0 && at(&brush, 50, 63) == 0.0 && at(&brush, 100, 50) == 0.0 && at(&brush, 150, 50) == 1.0 && at(&brush, 5, 50) == 0.0);
        let sel = Selected::new(2, 1, vec![0, 255]).unwrap();
        let sel = cover(json!({ "kind": "selection", "mask": serde_json::to_value(&sel).unwrap() }), &img);
        assert!(at(&sel, 20, 50) == 0.0 && at(&sel, 180, 50) == 1.0);
    }

    #[test]
    fn a_range_is_what_has_that_light_or_colour_in_the_photo_as_taken() {
        let img = RgbImage::from_fn(4, 1, |x, _| Rgb([[10; 3], [128; 3], [250; 3], [40, 90, 220]][x as usize]));
        assert_eq!(cover(json!({ "kind": "light", "from": 0.8, "to": 1 }), &img), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(cover(json!({ "kind": "light", "from": 0, "to": 0.1 }), &img), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(cover(json!({ "kind": "colour", "of": [44, 96, 214], "wide": 0.3 }), &img), [0.0, 0.0, 0.0, 1.0]);
        // made dark by the slider, it is found where it was
        let mut r = with(json!([{ "shape": { "kind": "light", "from": 0.8, "to": 1 }, "tools": { "exposure": { "v": 1, "amount": 1 } } }]));
        r.set("exposure", Some(Tool::new(1, json!({ "amount": -1 }))));
        let out = Photo::of(&img, (4, 1)).draw(&r).unwrap();
        assert!((i32::from(out.get_pixel(2, 0)[0]) - 250).abs() <= 1 && out.get_pixel(1, 0)[0] < 100, "{out:?}");
    }

    // inside it is what the tools make of the whole photo, outside it is as it was
    #[test]
    fn a_mask_draws_inside_and_nowhere_else() {
        let img = RgbImage::from_fn(300, 200, |x, y| Rgb([(x * 200 / 300) as u8 + 20, (y % 50) as u8 * 3, 90]));
        let photo = Photo::of(&img, (300, 200));
        for tools in [json!({ "exposure": { "v": 1, "amount": 1 }, "saturation": { "v": 1, "amount": -100 } }), json!({ "shadows": { "v": 1, "amount": 60 } }), json!({ "sharpen": { "v": 1, "amount": 80 } }), json!({ "noise": { "v": 1, "amount": 80 }, "contrast": { "v": 1, "amount": 50 } })] {
            let whole: Recipe = serde_json::from_value(json!({ "tools": tools })).unwrap();
            let shape = json!({ "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.2] });
            let (all, part, rest) = (photo.draw(&whole).unwrap(), photo.draw(&with(json!([{ "shape": shape, "tools": tools }]))).unwrap(), photo.draw(&with(json!([{ "shape": shape, "invert": true, "tools": tools }]))).unwrap());
            assert!(all.get_pixel(150, 100) != img.get_pixel(150, 100) || all.get_pixel(151, 100) != img.get_pixel(151, 100), "{tools}");
            for (x, y) in [(150, 100), (151, 100), (150, 101), (120, 90)] { assert_eq!((part.get_pixel(x, y), rest.get_pixel(x, y)), (all.get_pixel(x, y), img.get_pixel(x, y)), "{tools}"); }
            for (x, y) in [(3, 3), (290, 100), (150, 190)] { assert_eq!((part.get_pixel(x, y), rest.get_pixel(x, y)), (img.get_pixel(x, y), all.get_pixel(x, y)), "{tools}"); }
        }
    }

    // the small one the editor shows and the one exported
    #[test]
    fn a_small_picture_and_a_large_one_agree() {
        let big = RgbImage::from_fn(1800, 1200, |x, y| Rgb([(x / 8) as u8, (y / 5) as u8, 120]));
        let small = image::imageops::resize(&big, 600, 400, image::imageops::FilterType::Triangle);
        let brush = json!({ "kind": "brush", "strokes": [{ "size": 0.1, "soft": 0.5, "at": [[0.2, 0.2], [0.6, 0.7], [0.9, 0.3]] }] });
        let r = with(json!([
            { "shape": brush, "tools": { "exposure": { "v": 1, "amount": 1 } } },
            { "shape": { "kind": "line", "from": [0, 0], "to": [0.5, 1] }, "tools": { "shadows": { "v": 1, "amount": 50 }, "temperature": { "v": 1, "amount": 40 } } },
            { "shape": { "kind": "light", "from": 0.3, "to": 0.6, "soft": 0.1 }, "tools": { "exposure": { "v": 1, "amount": -0.5 } } },
        ]));
        let (a, b) = (Photo::of(&small, (1800, 1200)).draw(&r).unwrap(), Photo::of(&big, (1800, 1200)).draw(&r).unwrap());
        let b = image::imageops::resize(&b, 600, 400, image::imageops::FilterType::Triangle);
        let worst = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        let mean = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.as_raw().len() as f64;
        println!("small and large: at worst {worst} of 255, {mean:.3} on average");
        assert!(worst <= 3 && mean < 0.5, "{worst} {mean}");
    }

    // what is kept of one mask is not used for another
    #[test]
    fn a_photo_drawn_again_and_again_is_as_drawn_once() {
        let img = RgbImage::from_fn(120, 80, |x, y| Rgb([x as u8 * 2, y as u8 * 3, 90]));
        let photo = Photo::of(&img, (120, 80));
        let line = json!({ "shape": { "kind": "line", "from": [0, 0], "to": [1, 0] }, "tools": { "shadows": { "v": 1, "amount": 60 } } });
        let round = json!({ "shape": { "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.3], "soft": 0.5 }, "invert": true, "tools": { "clarity": { "v": 1, "amount": 50 } } });
        let mut lit = line.clone();
        lit["tools"]["exposure"] = json!({ "v": 1, "amount": 1 });
        for list in [json!([line]), json!([lit, round]), json!([round, line]), json!([line, round]), json!([line]), json!([round])] {
            let r = with(list.clone());
            assert_eq!(photo.draw(&r).unwrap(), Photo::of(&img, (120, 80)).draw(&r).unwrap(), "{list}");
        }
    }

    #[test]
    fn a_selection_that_cannot_be_read_is_an_error() {
        let r = with(json!([{ "shape": { "kind": "selection", "mask": { "w": 9, "h": 9, "cover": "AAAA" } }, "tools": { "exposure": { "v": 1, "amount": 1 } } }]));
        assert!(Photo::of(&plain(8, 8), (8, 8)).draw(&r).is_err());
    }
}
