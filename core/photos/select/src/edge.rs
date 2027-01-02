//! Soft edges: a mask's edge moved onto the photo's own, hair and fur partly
//! selected and not cut (matte.rs). Where too much is in doubt for that, a
//! guided filter (He, Sun and Tang, 2010), written here from the paper.
use crate::{matte, Mask, Picture, Why};

/// The mean of each pixel's square, `r` to each side, in time that does not
/// grow with `r`; at the picture's edge, of what is in it.
pub(crate) fn mean(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut across = vec![0f32; v.len()];
    for (row, out) in v.chunks_exact(w).zip(across.chunks_exact_mut(w)) {
        let mut sum: f64 = row[..r.min(w)].iter().map(|&v| f64::from(v)).sum();
        for x in 0..w {
            if x + r < w { sum += f64::from(row[x + r]); }
            if x > r { sum -= f64::from(row[x - r - 1]); }
            out[x] = (sum / ((x + r).min(w - 1) + 1 - x.saturating_sub(r)) as f64) as f32;
        }
    }
    let mut sums = vec![0f64; w];
    for row in across.chunks_exact(w).take(r) { for (s, &v) in sums.iter_mut().zip(row) { *s += f64::from(v); } }
    let mut out = vec![0f32; v.len()];
    for y in 0..h {
        if y + r < h { for (s, &v) in sums.iter_mut().zip(&across[(y + r) * w..]) { *s += f64::from(v); } }
        if y > r { for (s, &v) in sums.iter_mut().zip(&across[(y - r - 1) * w..]) { *s -= f64::from(v); } }
        let n = ((y + r).min(h - 1) + 1 - y.saturating_sub(r)) as f64;
        for (o, s) in out[y * w..].iter_mut().zip(&sums) { *o = (s / n) as f32; }
    }
    out
}

/// The mask with its edge as the picture has it, looked for `by` of the
/// photo's width to each side. Both are the same size.
pub fn soften_to(mask: &Mask, picture: &Picture, by: f32) -> Result<Mask, Why> {
    if mask.size() != (picture.w, picture.h) { return Err(Why::Bad("mask's size")); }
    let full = picture.w as usize;
    let r = ((by * picture.w as f32).round().max(1.0) as usize).min(full);
    // only where the mask is, and as far round it as it can reach
    let rows: Vec<(usize, usize, usize)> = mask.cover().chunks_exact(full).enumerate()
        .filter_map(|(y, row)| Some((y, row.iter().position(|&v| v > 0)?, row.iter().rposition(|&v| v > 0)?))).collect();
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Ok(mask.clone()) };
    let (left, right) = rows.iter().fold((full, 0), |(a, b), r| (a.min(r.1), b.max(r.2)));
    let (x0, y0) = (left.saturating_sub(3 * r), first.0.saturating_sub(3 * r));
    let (w, h) = ((right + 3 * r + 1).min(full) - x0, (last.0 + 3 * r + 1).min(picture.h as usize) - y0);
    let at = |i: usize| (y0 + i / w) * full + x0 + i % w;
    // as the eye has it: dark hair on dark is an edge too
    let guide: Vec<f32> = (0..w * h).map(|i| { let p = picture.rgb[at(i)]; (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]).max(0.0).cbrt() }).collect();
    let cover: Vec<f32> = (0..w * h).map(|i| f32::from(mask.cover()[at(i)]) / 255.0).collect();
    let eye: Vec<[f32; 3]> = (0..w * h).map(|i| picture.rgb[at(i)].map(|v| v.max(0.0).cbrt())).collect();
    let parts = matte::settled(&matte::Part { w, h, eye: &eye, cover: &cover }, r).unwrap_or_else(|| guided(&guide, &cover, w, h, r));
    let mut out = vec![0u8; mask.cover().len()];
    // what is all but in it, or all but not, is: no haze is left
    for (i, v) in parts.into_iter().enumerate() { out[at(i)] = (((v - 0.05) / 0.9).clamp(0.0, 1.0) * 255.0).round() as u8; }
    Mask::new(picture.w, picture.h, out)
}

fn guided(guide: &[f32], cover: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let of = |f: &dyn Fn(usize) -> f32| mean(&(0..w * h).map(f).collect::<Vec<_>>(), w, h, r);
    let (mg, mc) = (mean(guide, w, h, r), mean(cover, w, h, r));
    let (gg, gc) = (of(&|i| guide[i] * guide[i]), of(&|i| guide[i] * cover[i]));
    const LEAST: f32 = 1e-4; // less than this is noise, not an edge
    let a: Vec<f32> = (0..w * h).map(|i| (gc[i] - mg[i] * mc[i]) / ((gg[i] - mg[i] * mg[i]).max(0.0) + LEAST)).collect();
    let b: Vec<f32> = (0..w * h).map(|i| mc[i] - a[i] * mg[i]).collect();
    let (a, b) = (mean(&a, w, h, r), mean(&b, w, h, r));
    // far from any edge it stays as it was
    (0..w * h).map(|i| if mc[i] <= 0.001 { 0.0 } else if mc[i] >= 0.999 { 1.0 } else { a[i] * guide[i] + b[i] }).collect()
}
