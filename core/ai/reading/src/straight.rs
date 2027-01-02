//! A picture made as large as the first network wants it, and a line of it laid straight for the second
use crate::Picture;

/// `picture` as `width` by `height` points, each the mean of what it stands for. Red, green, blue from 0 to 255
pub fn sized(picture: Picture, width: usize, height: usize) -> Vec<f32> {
    // across first, then down
    let across = shares(picture.width, width);
    let mut rows = vec![0f32; width * picture.height * 3];
    for (from, to) in picture.rgb.chunks_exact(picture.width * 3).zip(rows.chunks_exact_mut(width * 3)) {
        for (p, (start, parts)) in to.as_chunks_mut::<3>().0.iter_mut().zip(&across) {
            for (k, part) in parts.iter().enumerate() {
                let q = &from[(start + k) * 3..][..3];
                (0..3).for_each(|c| p[c] += f32::from(q[c]) * part);
            }
        }
    }
    let mut out = vec![0f32; width * height * 3];
    for (to, (start, parts)) in out.chunks_exact_mut(width * 3).zip(shares(picture.height, height)) {
        for (k, part) in parts.iter().enumerate() {
            let from = &rows[(start + k) * width * 3..][..width * 3];
            to.iter_mut().zip(from).for_each(|(t, f)| *t += f * part);
        }
    }
    out
}

/// For each of `to` points the first of `from` it takes from, and how much of it and of those after it
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = from as f32 / to as f32;
    // made smaller: all that falls on it. Made larger: the two it lies between
    let reach = scale.max(1.0);
    (0..to)
        .map(|i| {
            let middle = (i as f32 + 0.5) * scale - 0.5;
            let first = (middle - reach).ceil().max(0.0) as usize;
            let last = ((middle + reach).floor().max(0.0) as usize).min(from - 1);
            let parts: Vec<f32> = (first..=last).map(|k| (1.0 - (k as f32 - middle).abs() / reach).max(0.0)).collect();
            let all: f32 = parts.iter().sum();
            if all > 0.0 { (first, parts.iter().map(|p| p / all).collect()) } else { (first.min(from - 1), vec![1.0]) }
        })
        .collect()
}

/// The part of the picture between `corners` (in its points: above the beginning, above the end, below that, below the
/// beginning), `width` by `height`, as `sized`. What is outside of the picture is its edge
pub fn line(picture: Picture, corners: [[f32; 2]; 4], width: usize, height: usize) -> Vec<f32> {
    let [a, b, _, d] = corners;
    let step = |p: [f32; 2], n: usize| [(p[0] - a[0]) / n as f32, (p[1] - a[1]) / n as f32];
    let (across, down) = (step(b, width), step(d, height));
    // a point that stands for many is the mean of as many looks, side by side
    let looks = |s: [f32; 2]| (s[0].hypot(s[1]).ceil().clamp(1.0, 8.0)) as usize;
    let (nx, ny) = (looks(across), looks(down));
    let mut out = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0f32; 3];
            for j in 0..ny {
                for i in 0..nx {
                    let (u, v) = (x as f32 + (i as f32 + 0.5) / nx as f32, y as f32 + (j as f32 + 0.5) / ny as f32);
                    let p = look(picture, a[0] + across[0] * u + down[0] * v, a[1] + across[1] * u + down[1] * v);
                    (0..3).for_each(|c| sum[c] += p[c]);
                }
            }
            out.extend(sum.map(|s| s / (nx * ny) as f32));
        }
    }
    out
}

/// The colour at a place between four points
fn look(p: Picture, x: f32, y: f32) -> [f32; 3] {
    let at = |v: f32, size: usize| {
        let v = (v - 0.5).clamp(0.0, (size - 1) as f32);
        let i = v as usize;
        (i, (i + 1).min(size - 1), v - i as f32)
    };
    let ((x0, x1, fx), (y0, y1, fy)) = (at(x, p.width), at(y, p.height));
    let point = |x: usize, y: usize, c: usize| f32::from(p.rgb[(y * p.width + x) * 3 + c]);
    [0, 1, 2].map(|c| {
        let (above, below) = (point(x0, y0, c) * (1.0 - fx) + point(x1, y0, c) * fx, point(x0, y1, c) * (1.0 - fx) + point(x1, y1, c) * fx);
        above * (1.0 - fy) + below * fy
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_colour_stays_it_at_every_size() {
        let rgb = [10u8, 120, 250].repeat(37 * 23);
        let p = Picture::of(37, 23, &rgb).unwrap();
        for (w, h) in [(37, 23), (8, 5), (100, 64), (1, 1)] {
            let s = sized(p, w, h);
            assert_eq!(s.len(), w * h * 3);
            assert!(s.as_chunks::<3>().0.iter().all(|c| (c[0] - 10.0).abs() < 0.01 && (c[1] - 120.0).abs() < 0.01 && (c[2] - 250.0).abs() < 0.02), "{w} {h}");
            let l = line(p, [[-5.0, -5.0], [50.0, 0.0], [50.0, 30.0], [-5.0, 25.0]], w, h);
            assert!(l.len() == w * h * 3 && l.as_chunks::<3>().0.iter().all(|c| (c[1] - 120.0).abs() < 0.01));
        }
    }

    #[test]
    fn a_line_on_its_side_is_laid_straight() {
        // one row red, and the line runs down: what was above is to its right
        let mut rgb = vec![0u8; 20 * 40 * 3];
        (0..40).for_each(|y| rgb[(y * 20 + 15) * 3] = 200);
        let p = Picture::of(20, 40, &rgb).unwrap();
        let l = line(p, [[20.0, 0.0], [20.0, 40.0], [0.0, 40.0], [0.0, 0.0]], 40, 20);
        assert!((0..40).all(|x| l[(4 * 40 + x) * 3] > 190.0 && l[(10 * 40 + x) * 3] < 1.0));
    }

    #[test]
    fn a_picture_is_only_one_with_all_its_points() {
        assert!(Picture::of(2, 2, &[0; 12]).is_some());
        assert!(Picture::of(2, 2, &[0; 11]).is_none() && Picture::of(0, 2, &[]).is_none() && Picture::of(usize::MAX, 2, &[0; 6]).is_none());
    }
}
