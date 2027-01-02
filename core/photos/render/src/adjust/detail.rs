//! Sharpen and Reduce noise (photos.md, Adjust: the spec): what is fine in a
//! photo, made clearer or quieter. Both look at a place's near pixels, and say
//! how near in the original's, so a smaller preview shows what the export gets.
use super::{fast, Ok};
use crate::light::{luminance, rows, Picture};

// a plane smoothed along its rows, then down its columns, by a kernel given
// from its middle on, its steps `step` pixels apart; the edge's pixel goes on.
// (Whole lines added to each other, which the processor does several at once)
fn smooth<const N: usize>(v: &[[f32; N]], w: usize, kernel: &[f32], step: usize) -> Vec<[f32; N]> {
    let h = v.len() / w.max(1);
    let add = |out: &mut [f32], a: &[f32], b: &[f32], k: f32| for ((o, a), b) in out.iter_mut().zip(a).zip(b) { *o += k * (a + b); };
    let first = |out: &mut [f32], a: &[f32]| for (o, a) in out.iter_mut().zip(a) { *o = a * kernel[0]; };
    let reach = (kernel.len() - 1) * step;
    let mut across = vec![[0f32; N]; v.len()];
    rows(&mut across, w, |y, part| {
        let mut wide = vec![[0f32; N]; w + 2 * reach];
        for (row, out) in part.chunks_exact_mut(w).enumerate() {
            let line = &v[(y + row) * w..][..w];
            wide[..reach].fill(line[0]);
            wide[reach..reach + w].copy_from_slice(line);
            wide[reach + w..].fill(line[w - 1]);
            first(out.as_flattened_mut(), line.as_flattened());
            for (i, k) in kernel.iter().enumerate().skip(1) { add(out.as_flattened_mut(), wide[reach - i * step..][..w].as_flattened(), wide[reach + i * step..][..w].as_flattened(), *k); }
        }
    });
    let mut out = vec![[0f32; N]; v.len()];
    rows(&mut out, w, |y, part| for (row, out) in part.chunks_exact_mut(w).enumerate() {
        let y = y + row;
        let line = |y: usize| across[y * w..][..w].as_flattened();
        first(out.as_flattened_mut(), line(y));
        for (i, k) in kernel.iter().enumerate().skip(1) { add(out.as_flattened_mut(), line(y.saturating_sub(i * step)), line((y + i * step).min(h - 1)), *k); }
    });
    out
}

fn bell(sigma: f32) -> Vec<f32> {
    let n = (sigma * 3.0).ceil().max(1.0) as usize;
    let k: Vec<f32> = (0..=n).map(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp()).collect();
    let all = k[0] + 2.0 * k[1..].iter().sum::<f32>();
    k.into_iter().map(|v| v / all).collect()
}

/// `much` from 0 to 1. The light's fine differences made larger (an unsharp
/// mask), by how light the eye sees them, and no lighter or darker than what
/// is beside them but for a hair: so no edge gets a light line. What stands out
/// to both sides, a texture's ridges or a thin line, may stand out more.
pub fn sharpen(p: &mut Picture, much: f32, whole: (u32, u32), scale: f32) {
    // as fine as an eye sees in the whole photo, whatever its size
    let sigma = (whole.0.max(whole.1) as f32 / 3000.0).max(0.8) / scale;
    // (finer than this picture has)
    if much <= 0.0 || sigma < 0.3 { return; }
    let (w, h) = (p.width as usize, p.height as usize);
    let mut l = vec![[0f32; 1]; p.px.len()];
    rows(&mut l, w, |y, part| { let n = part.len(); for (l, p) in part.iter_mut().zip(&p.px[y * w..][..n]) { *l = [fast::cbrt(luminance(*p).max(0.0))]; } });
    let soft = smooth(&l, w, &bell(sigma), 1);
    const HAIR: f32 = 0.004; // about a level in the middle lights
    rows(&mut p.px, w, |y, part| {
        // five lines round this one, each two pixels longer at both ends
        let mut near = [(); 5].map(|()| vec![0f32; w + 4]);
        let mut times = vec![0f32; w];
        for (row, line) in part.chunks_exact_mut(w).enumerate() {
            let y = y + row;
            for (i, n) in near.iter_mut().enumerate() {
                let of = l[(y + i).saturating_sub(2).min(h - 1) * w..][..w].as_flattened();
                n[2..w + 2].copy_from_slice(of);
                let (a, z) = (of[0], of[w - 1]);
                (n[0], n[1], n[w + 2], n[w + 3]) = (a, a, z, z);
            }
            let at = |dy: usize, dx: usize| &near[dy][dx..][..w];
            let (up2, down2) = (at(0, 2), at(4, 2));
            let (ul, u, ur) = (at(1, 1), at(1, 2), at(1, 3));
            let (cl2, cl, c, cr, cr2) = (at(2, 0), at(2, 1), at(2, 2), at(2, 3), at(2, 4));
            let (dl, d, dr) = (at(3, 1), at(3, 2), at(3, 3));
            let soft = &soft[y * w..][..w];
            for (x, t) in times.iter_mut().enumerate() {
                let was = c[x];
                let least = ul[x].min(u[x]).min(ur[x]).min(cl[x]).min(was).min(cr[x]).min(dl[x]).min(d[x]).min(dr[x]);
                let most = ul[x].max(u[x]).max(ur[x]).max(cl[x]).max(was).max(cr[x]).max(dl[x]).max(d[x]).max(dr[x]);
                // how far it stands out to both sides of it, and lies below both
                let over = was - cl[x].max(cr[x]).min(cl2[x].max(cr2[x])).min(u[x].max(d[x])).min(up2[x].max(down2[x])).min(ul[x].max(dr[x])).min(ur[x].max(dl[x]));
                let under = cl[x].min(cr[x]).max(cl2[x].min(cr2[x])).max(u[x].min(d[x])).max(up2[x].min(down2[x])).max(ul[x].min(dr[x])).max(ur[x].min(dl[x])) - was;
                let (least, most) = (least - HAIR - 1.5 * under.max(0.0), most + HAIR + 1.5 * over.max(0.0));
                let diff = was - soft[x][0];
                // what is no more than noise is left as it is
                let diff = diff * (diff * diff / (diff * diff + 0.000_016));
                let to = (was + 2.5 * much * diff).max(least).min(most).max(0.0);
                let k = ((to + 1e-3) / (was + 1e-3)).min(4.0);
                *t = k * k * k;
            }
            for (p, k) in line.iter_mut().zip(&times) { *p = p.map(|v| v * k); }
        }
    });
}

/// `much` from 0 to 1. The photo taken apart by how fine things are (Starck
/// and Murtagh's wavelets "with holes"), in light and colour as the eye sees
/// them; where there is no more of one fineness than that much noise would
/// make, it goes, and elsewhere stays by how much more there is (Wiener's).
pub fn noise(p: &mut Picture, much: f32, scale: f32) {
    if much <= 0.0 { return; }
    let w = p.width as usize;
    let ok = Ok::default();
    let mut left = vec![[0f32; 3]; p.px.len()];
    rows(&mut left, w, |y, part| { let n = part.len(); for (l, p) in part.iter_mut().zip(&p.px[y * w..][..n]) { *l = ok.of(*p); } });
    // what noise of 1 makes of each fineness, for this kernel
    const SPLINE: [f32; 3] = [0.375, 0.25, 0.0625];
    const MAKES: [f32; 4] = [0.889, 0.200, 0.086, 0.041];
    // a smaller picture's pixel is the mean of several: so much less noise, and
    // the finest of it gone. Colour's is looked for coarser and taken out more
    let (light, colour) = (0.03 * much / scale, 0.05 * much / scale);
    let levels = (MAKES.len() as i32 - scale.log2().round() as i32).clamp(1, 4) as usize;
    let mut out = vec![[0f32; 3]; left.len()];
    for (j, makes) in MAKES.iter().enumerate().take(levels) {
        let soft = smooth(&left, w, &SPLINE, 1 << j);
        rows(&mut left, w, |y, part| { let n = part.len(); for (l, s) in part.iter_mut().zip(&soft[y * w..][..n]) { for k in 0..3 { l[k] -= s[k]; } } });
        // how strong it is round each place
        let mut power = vec![[0f32; 2]; left.len()];
        rows(&mut power, w, |y, part| { let n = part.len(); for (o, d) in part.iter_mut().zip(&left[y * w..][..n]) { *o = [d[0] * d[0], 0.5 * (d[1] * d[1] + d[2] * d[2])]; } });
        let power = smooth(&power, w, &[0.25, 0.1875, 0.1875], 1 << j);
        let (a, b) = ((light * makes).powi(2), (colour * makes * 1.5).powi(2));
        rows(&mut out, w, |y, part| {
            let n = part.len();
            for ((o, d), v) in part.iter_mut().zip(&left[y * w..][..n]).zip(&power[y * w..][..n]) {
                let (g, c) = ((v[0] - a).max(0.0) / (v[0] + 1e-12), (v[1] - b).max(0.0) / (v[1] + 1e-12));
                *o = [o[0] + g * d[0], o[1] + c * d[1], o[2] + c * d[2]];
            }
        });
        left = soft;
    }
    rows(&mut p.px, w, |y, part| for (i, p) in part.iter_mut().enumerate() { let (o, l) = (out[y * w + i], left[y * w + i]); *p = ok.back([0, 1, 2].map(|k| o[k] + l[k])); });
}
