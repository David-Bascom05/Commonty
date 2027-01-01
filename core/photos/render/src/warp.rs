//! A photo drawn as its edit's geometry leaves it (photos-core, frame.rs):
//! each pixel of what is left is looked up in the photo once, however many of
//! turning, perspective, straightening and cropping there are, so nothing is
//! softened twice.
use crate::light::rows;
use commonty_photos_core::frame::{Frame, Geometry};
use commonty_photos_core::recipe::Recipe;
use image::{imageops, RgbImage};

/// The photo turned, corrected, straightened and cropped.
pub fn placed(mut img: RgbImage, r: &Recipe) -> RgbImage {
    let g = Geometry::of(r);
    let (x, y, w, h) = r.frame(img.width(), img.height());
    // by quarters alone its pixels stay as they are
    if g.perspective.is_none() && g.straighten == 0.0 {
        if r.flip { imageops::flip_horizontal_in_place(&mut img); }
        for _ in 0..r.turns % 4 { img = imageops::rotate90(&img); }
        return if r.crop.is_some() { imageops::crop_imm(&img, x, y, w, h).to_image() } else { img };
    }
    let f = Frame::new(f64::from(img.width()), f64::from(img.height()), &Geometry { crop: None, ..g });
    let (tw, th) = f.turned();
    // where the photo is drawn smaller, several places go into one pixel
    let least = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(u, v)| f.scale(u, v).1).into_iter().fold(f64::MAX, f64::min);
    let n = if least < 0.8 { 2 } else { 1 };
    let m = f.matrix();
    let (sw, sh) = (f64::from(img.width()), f64::from(img.height()));
    let mut out = vec![[0u8; 3]; w as usize * h as usize];
    rows(&mut out, w as usize, |first, part| {
        for (j, line) in part.chunks_exact_mut(w as usize).enumerate() {
            for (i, px) in line.iter_mut().enumerate() {
                let mut sum = [0f32; 3];
                for s in 0..n * n {
                    let (a, b) = (f64::from(s % n) + 0.5, f64::from(s / n) + 0.5);
                    let u = (f64::from(x) + i as f64 + a / f64::from(n)) / tw;
                    let v = (f64::from(y) + (first + j) as f64 + b / f64::from(n)) / th;
                    let k = m[2][0] * u + m[2][1] * v + m[2][2];
                    let c = cubic(&img, (m[0][0] * u + m[0][1] * v + m[0][2]) / k * sw - 0.5, (m[1][0] * u + m[1][1] * v + m[1][2]) / k * sh - 0.5);
                    for q in 0..3 { sum[q] += c[q]; }
                }
                *px = sum.map(|v| (v / (n * n) as f32).round().clamp(0.0, 255.0) as u8);
            }
        }
    });
    RgbImage::from_raw(w, h, out.into_flattened()).unwrap_or_default()
}

// the colour between pixels, from the sixteen round it (Catmull and Rom's
// curve): sharper than a straight mean, and a flat place stays flat
fn cubic(img: &RgbImage, x: f64, y: f64) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [(-t + 2.0 * t2 - t3) / 2.0, (2.0 - 5.0 * t2 + 3.0 * t3) / 2.0, (t + 4.0 * t2 - 3.0 * t3) / 2.0, (t3 - t2) / 2.0]
    };
    let (wx, wy) = (weights((x - x0) as f32), weights((y - y0) as f32));
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let (x0, y0) = (x0 as i64 - 1, y0 as i64 - 1);
    let raw = img.as_raw();
    let mut out = [0f32; 3];
    for (j, b) in wy.iter().enumerate() {
        let row = (y0 + j as i64).clamp(0, h - 1) * w;
        let mut line = [0f32; 3];
        for (i, a) in wx.iter().enumerate() {
            let at = (row + (x0 + i as i64).clamp(0, w - 1)) as usize * 3;
            for k in 0..3 { line[k] += a * f32::from(raw[at + k]); }
        }
        for k in 0..3 { out[k] += b * line[k]; }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::frame::{self, Perspective};
    use commonty_photos_core::recipe::Rect;
    use image::Rgb;

    fn with(p: Perspective, straighten: f32) -> Recipe {
        let mut r = Recipe { straighten, ..Default::default() };
        frame::set_perspective(&mut r, p, &[]);
        r
    }

    // each place is drawn where the sums say, to a quarter of a pixel
    #[test]
    fn a_dot_is_drawn_where_the_sums_put_it() {
        let (w, h) = (600u32, 400u32);
        for (dx, dy) in [(300.0, 200.0), (220.0, 140.0), (400.0, 260.0)] {
            let img = RgbImage::from_fn(w, h, |x, y| { let d = (f64::from(x) + 0.5 - dx).hypot(f64::from(y) + 0.5 - dy); Rgb([(255.0 * (-d * d / 18.0).exp()) as u8; 3]) });
            for turns in 0..4 { for flip in [false, true] {
                let r = Recipe { turns, flip, crop: Some(Rect { x: 0.1, y: 0.05, w: 0.85, h: 0.9 }), ..with(Perspective { vertical: 35.0, horizontal: -20.0, ..Default::default() }, 3.0) };
                let out = placed(img.clone(), &r);
                let (x, y, cw, ch) = r.frame(w, h);
                assert_eq!(out.dimensions(), (cw, ch));
                let f = Frame::new(f64::from(w), f64::from(h), &Geometry { crop: None, ..Geometry::of(&r) });
                let p = f.from_source(dx / f64::from(w), dy / f64::from(h));
                let want = (p.0 * f.turned().0 - f64::from(x), p.1 * f.turned().1 - f64::from(y));
                let (mut n, mut mx, mut my) = (0.0, 0.0, 0.0);
                for (x, y, p) in out.enumerate_pixels() { let v = f64::from(p.0[0]); n += v; mx += v * (f64::from(x) + 0.5); my += v * (f64::from(y) + 0.5); }
                assert!(n > 1000.0 && (mx / n - want.0).hypot(my / n - want.1) < 0.25, "{turns} {flip}: {} {} for {want:?}", mx / n, my / n);
            } }
        }
    }

    // no corner is empty: a white photo stays white to its edge
    #[test]
    fn no_edge_shows() {
        let img = RgbImage::from_pixel(160, 90, Rgb([255; 3]));
        for (vertical, horizontal, straighten) in [(100.0, 100.0, 45.0), (-100.0, 60.0, -20.0), (0.0, 0.0, 10.0), (80.0, 0.0, 0.0)] {
            let out = placed(img.clone(), &with(Perspective { vertical, horizontal, ..Default::default() }, straighten));
            assert_eq!(out, img);
        }
    }
}
