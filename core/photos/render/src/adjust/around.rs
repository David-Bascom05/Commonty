//! A place's surroundings (photos.md, Adjust: the spec): its light smoothed,
//! but for the edges of what is in the photo, so that changing it makes no
//! light edge round a dark shape. As in He, Sun and Tang's guided filter the
//! surroundings are, near a place, a straight line of the light there; its
//! two numbers are measured on the whole photo at one fixed size. So neither a
//! crop nor a small preview changes them.
use crate::light::rows;

/// For each place the two numbers: surroundings = `a` · value + `b`.
pub struct Around { pub width: usize, pub height: usize, pub ab: Vec<[f32; 2]> }

// the mean round each place, `r` to each side, fewer at the photo's edge
fn mean<const N: usize>(v: &[[f32; N]], w: usize, h: usize, r: usize) -> Vec<[f32; N]> {
    let mut across = vec![[0f32; N]; w * h];
    rows(&mut across, w, |y, part| for (row, out) in part.chunks_exact_mut(w).enumerate() {
        let line = &v[(y + row) * w..][..w];
        let mut sum = [0f64; N];
        for p in &line[..r.min(w)] { for k in 0..N { sum[k] += f64::from(p[k]); } }
        for x in 0..w {
            if x + r < w { for k in 0..N { sum[k] += f64::from(line[x + r][k]); } }
            if x > r { for k in 0..N { sum[k] -= f64::from(line[x - r - 1][k]); } }
            let n = ((x + r + 1).min(w) - x.saturating_sub(r)) as f64;
            out[x] = sum.map(|s| (s / n) as f32);
        }
    });
    let mut out = vec![[0f32; N]; w * h];
    rows(&mut out, w, |y, part| {
        let mut sum = vec![[0f64; N]; w];
        let add = |sum: &mut [[f64; N]], y: usize, by: f64| for (s, p) in sum.iter_mut().zip(&across[y * w..][..w]) { for k in 0..N { s[k] += by * f64::from(p[k]); } };
        for i in y.saturating_sub(r)..(y + r).min(h) { add(&mut sum, i, 1.0); }
        for (row, o) in part.chunks_exact_mut(w).enumerate() {
            let y1 = y + row;
            if y1 + r < h { add(&mut sum, y1 + r, 1.0); }
            if row > 0 && y1 > r { add(&mut sum, y1 - r - 1, -1.0); }
            let n = ((y1 + r + 1).min(h) - y1.saturating_sub(r)) as f64;
            for (o, s) in o.iter_mut().zip(&sum) { *o = s.map(|s| (s / n) as f32); }
        }
    });
    out
}

impl Around {
    /// The surroundings of each of `v`, all that is fine on them taken out
    /// however strong it is: the mean of the nine windows that hold a place,
    /// the calm ones counting most. Beside an edge only those on this side of
    /// it do (the idea of Yin and others' side window filter, 2019), and where
    /// the light changes evenly they even each other out.
    pub fn calm(v: &[f32], w: usize, h: usize, r: usize) -> Self {
        let half = (r / 2).max(1);
        let m = mean(&v.iter().map(|v| [*v, v * v]).collect::<Vec<_>>(), w, h, half);
        // (a screen's level or two: so much differs in a calm place)
        const STILL: f32 = 0.004 * 0.004;
        // each window's own share: how calm it is, much more than the rest to count
        let mut share = vec![[0f32; 3]; w * h];
        rows(&mut share, w, |y, part| { let n = part.len(); for (o, [g, gg]) in part.iter_mut().zip(&m[y * w..][..n]) {
            let calm = 1.0 / ((gg - g * g).max(0.0) / STILL + 1.0);
            let much = (calm * calm) * (calm * calm);
            *o = [much * g, much, calm];
        } });
        let mut out = vec![[0f32; 2]; w * h]; // the surroundings, and how calm the calmest is
        rows(&mut out, w, |y, part| for (row, line) in part.chunks_exact_mut(w).enumerate() {
            let y = y + row;
            let ys = [y.saturating_sub(half), y, (y + half).min(h - 1)].map(|y| &share[y * w..][..w]);
            for (x, o) in line.iter_mut().enumerate() {
                let (mut sum, mut all, mut most) = (0.0, 0.0, 0f32);
                for line in ys { for x in [x.saturating_sub(half), x, (x + half).min(w - 1)] {
                    let [g, much, calm] = line[x];
                    sum += g;
                    all += much;
                    most = most.max(calm);
                } }
                // (calm nowhere, as far as these numbers reach: the middle one)
                *o = [if all > 1e-30 { sum / all } else { m[y * w + x][0] }, most];
            }
        });
        // and as a straight line of the light at each place, which a larger
        // picture's own pixels follow up to the edge itself. A place half on
        // this side and half on that is of neither and hardly counts; each line
        // is fitted one pixel further than it is used, so the ones used there
        // have seen both sides
        let (near, eps) = (2, 0.002f32);
        let parts: Vec<[f32; 5]> = v.iter().zip(&out).map(|(g, [s, c])| [*c, c * g, c * s, c * g * g, c * g * s]).collect();
        let line: Vec<[f32; 2]> = mean(&parts, w, h, near + 1).into_iter().map(|[c, rest @ ..]| {
            let [g, s, gg, gs] = rest.map(|v| v / c.max(1e-20));
            // (they never differ more than the light itself does, nor the other way)
            let a = ((gs - g * s) / ((gg - g * g).max(0.0) + eps * eps)).clamp(0.0, 1.0);
            [a, s - a * g]
        }).collect();
        Self { width: w, height: h, ab: mean(&line, w, h, near) }
    }
}

/// Where a picture's columns or rows stand among those of a smaller one: the
/// first of two, and how far to the second.
pub fn between(many: usize, small: usize) -> Vec<(u32, f32)> {
    let k = small as f32 / many.max(1) as f32;
    (0..many).map(|i| {
        let x = ((i as f32 + 0.5) * k - 0.5).clamp(0.0, (small.max(1) - 1) as f32);
        let at = (x as usize).min(small.saturating_sub(2));
        (at as u32, x - at as f32)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_places_are_their_own_surroundings_and_a_hard_edge_stays() {
        let (w, h) = (200, 60);
        // a tenth of a screen's level where the eye tells least apart
        let none = 0.1 / 255.0;
        for (dark, bright) in [(0.0, 1.0), (0.3, 0.9), (0.5, 0.56)] {
            let v: Vec<f32> = (0..w * h).map(|i| if i % w < 100 { dark } else { bright }).collect();
            let a = Around::calm(&v, w, h, 16);
            for (i, v) in v.iter().enumerate() { let s = a.ab[i][0] * v + a.ab[i][1]; assert!((s - v).abs() < none, "{}: {s}", i % w); }
        }
        // and what is fine on a surface is no part of them, faint or strong
        for fine in [0.01f32, 0.1] {
            let v: Vec<f32> = (0..w * h).map(|i| 0.5 + if (i % w + i / w) % 2 == 0 { fine } else { -fine }).collect();
            let a = Around::calm(&v, w, h, 16);
            let [k, b] = a.ab[w * 30 + 100];
            assert!((k * v[w * 30 + 100] + b - 0.5).abs() < fine * 0.05, "{fine}");
        }
    }

    // a place of many small lights, where a line fitted freely went up to
    // fifteen times as steep as the light
    #[test]
    fn surroundings_lie_within_the_lights_near_them() {
        let (w, h) = (160, 120);
        let v: Vec<f32> = (0..w * h).map(|i| ((i % w) / 2 * 37 % 64 + (i / w) / 20 * 15) as f32 / 160.0).collect();
        let (least, most) = v.iter().fold((9.0f32, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        for (v, [a, b]) in v.iter().zip(Around::calm(&v, w, h, 16).ab) { let s = a * v + b; assert!((0.0..=1.0).contains(&a) && s > least - 0.05 && s < most + 0.05, "{a} {s}"); }
    }

    #[test]
    fn the_means_are_means_at_the_edges_too() {
        let (w, h, r) = (37, 71, 5);
        let v: Vec<[f32; 4]> = (0..w * h).map(|i| [(i * 7919 % 101) as f32, 1.0, 0.0, 0.0]).collect();
        let m = mean(&v, w, h, r);
        for (x, y) in [(0, 0), (36, 70), (18, 33), (3, 64), (31, 1)] {
            let (mut s, mut n) = (0.0, 0.0);
            for j in y.max(r) - r..(y + r + 1).min(h) { for i in x.max(r) - r..(x + r + 1).min(w) { s += v[j * w + i][0]; n += 1.0; } }
            assert!((m[y * w + x][0] - s / n).abs() < 1e-3 && (m[y * w + x][1] - 1.0).abs() < 1e-5);
        }
    }
}
