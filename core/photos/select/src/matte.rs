//! How much of each pixel near a mask's edge belongs to the thing: a strand of
//! hair a little of it, a hard edge all or nothing. Within a few pixels the
//! colours of a thing and of what is behind it lie on one line, which says for
//! every small square how its pixels' parts go together; what all squares say
//! at once is solved for. Closed-form matting (Levin, Lischinski and Weiss,
//! 2008), written here from the paper.
use crate::edge::mean;

/// A part of a picture: its colours as the eye has them, and how much of each
/// pixel is thought to be the thing, 0 to 1.
pub(crate) struct Part<'a> { pub w: usize, pub h: usize, pub eye: &'a [[f32; 3]], pub cover: &'a [f32] }

// more than this is not looked at pixel by pixel: it would take seconds
const MOST: usize = 260_000;
const STEPS: usize = 80;
// how much a pixel holds to what was thought of it, where its colour says little
const HOLDS: f32 = 0.001;
// and where the thing is so thin that nothing of it is settled near by
const THIN: f32 = 0.1;
// noise a square's colours may have
const NOISE: f32 = 3e-5;
// an edge is looked for so many times further where at least this part of what is round it is in doubt: hair, leaves
const WIDER: usize = 5;
const RAGGED: f32 = 0.25;
// the squares are 3 by 3, so a pixel shares one with those up to two away
const REACH: usize = 5;

/// `cover` with the pixels settled that are within `r` of its edge, and further
/// from it where the edge is ragged. None where that would take too long.
pub(crate) fn settled(p: &Part, r: usize) -> Option<Vec<f32>> {
    let (w, h) = (p.w, p.h);
    if w < 3 || h < 3 { return None; }
    let inside: Vec<f32> = p.cover.iter().map(|&c| if c >= 0.5 { 1.0 } else { 0.0 }).collect();
    let unsure = |c: f32| c > 0.02 && c < 0.98;
    let doubt: Vec<f32> = p.cover.iter().map(|&c| if unsure(c) { 1.0 } else { 0.0 }).collect();
    let round = |v: &[f32], r: usize| mean(v, w, h, r);
    let (near, wide, doubt, far) = (round(&inside, r), round(&inside, r * WIDER), round(&doubt, r * WIDER), round(&inside, r * (WIDER + 1)));
    let edge = |v: f32| v > 1e-5 && v < 1.0 - 1e-5;
    let open: Vec<usize> = (0..w * h).filter(|&i| edge(near[i]) || (edge(wide[i]) && doubt[i] > RAGGED) || (unsure(p.cover[i]) && edge(far[i]))).collect();
    if open.len() > MOST { return None; }
    let sure: Vec<f32> = near.iter().map(|&v| if v > 1.0 - 1e-5 { 1.0 } else { 0.0 }).collect();
    let sure = round(&sure, r * (WIDER + 1));
    let holds: Vec<f32> = open.iter().map(|&i| if sure[i] > 1e-6 { HOLDS } else { THIN }).collect();
    const NONE: u32 = u32::MAX;
    let mut which = vec![NONE; w * h];
    for (n, &i) in open.iter().enumerate() { which[i] = n as u32; }
    // `sums`: for each open pixel, its share in each pixel round it
    let mut sums = vec![[0f32; REACH * REACH]; open.len()];
    for y in 1..h - 1 { for x in 1..w - 1 {
        let of = |k: usize| (y + k / 3 - 1) * w + x + k % 3 - 1;
        if (0..9).all(|k| which[of(k)] == NONE) { continue; }
        let c: [[f32; 3]; 9] = std::array::from_fn(|k| p.eye[of(k)]);
        let mid: [f32; 3] = std::array::from_fn(|j| c.iter().map(|v| v[j]).sum::<f32>() / 9.0);
        let c = c.map(|v| [v[0] - mid[0], v[1] - mid[1], v[2] - mid[2]]);
        // (in f64: the numbers of a square of almost one colour are too small for less)
        let s = |i: usize, j: usize| c.iter().map(|v| f64::from(v[i] * v[j])).sum::<f64>() / 9.0 + if i == j { f64::from(NOISE) } else { 0.0 };
        let (a, b, d, e, f, g) = (s(0, 0), s(0, 1), s(0, 2), s(1, 1), s(1, 2), s(2, 2));
        // the other way round of a symmetric 3 by 3
        let (ia, ib, id) = (e * g - f * f, d * f - b * g, b * f - d * e);
        let over = 1.0 / (a * ia + b * ib + d * id);
        let (ie, i_f, ig) = (a * g - d * d, b * d - a * f, a * e - b * b);
        let [ia, ib, id, ie, i_f, ig] = [ia, ib, id, ie, i_f, ig].map(|v| (v * over) as f32);
        let turned = c.map(|v| [ia * v[0] + ib * v[1] + id * v[2], ib * v[0] + ie * v[1] + i_f * v[2], id * v[0] + i_f * v[1] + ig * v[2]]);
        for i in 0..9 {
            let n = which[of(i)];
            if n == NONE { continue; }
            let row = &mut sums[n as usize];
            for (j, v) in c.iter().enumerate() {
                let t = turned[i];
                let at = (j / 3 + 2 - i / 3) * REACH + j % 3 + 2 - i % 3;
                row[at] -= (1.0 + t[0] * v[0] + t[1] * v[1] + t[2] * v[2]) / 9.0;
                if i == j { row[at] += 1.0; }
            }
        }
    } }
    // what is asked of the open ones by those that are settled already
    let mut want: Vec<f32> = open.iter().zip(&holds).map(|(&i, h)| h * p.cover[i]).collect();
    let mut to = vec![[NONE; REACH * REACH]; open.len()];
    const SELF: usize = REACH * REACH / 2;
    for (n, &i) in open.iter().enumerate() {
        sums[n][SELF] += holds[n];
        for k in 0..REACH * REACH {
            let (x, y) = ((i % w + k % REACH) as i64 - 2, (i / w + k / REACH) as i64 - 2);
            if sums[n][k] == 0.0 || x < 0 || y < 0 || x >= w as i64 || y >= h as i64 { continue; }
            let j = y as usize * w + x as usize;
            if which[j] == NONE { want[n] -= sums[n][k] * inside[j]; } else { to[n][k] = which[j]; }
        }
    }
    let mut x: Vec<f32> = open.iter().map(|&i| p.cover[i]).collect();
    solve(&sums, &to, &want, &mut x);
    let mut out = inside;
    for (&i, v) in open.iter().zip(x) { out[i] = v; }
    Some(out)
}

// conjugate gradients, each step weighed by the pixel's own share
fn solve(sums: &[[f32; REACH * REACH]], to: &[[u32; REACH * REACH]], want: &[f32], x: &mut [f32]) {
    let times = |v: &[f32], out: &mut [f32]| for ((o, row), to) in out.iter_mut().zip(sums).zip(to) {
        *o = row.iter().zip(to).map(|(s, &t)| v.get(t as usize).map_or(0.0, |v| s * v)).sum();
    };
    let own = |n: usize| sums[n][REACH * REACH / 2].max(1e-6);
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| f64::from(a * b)).sum::<f64>();
    let mut ax = vec![0f32; x.len()];
    times(x, &mut ax);
    let mut left: Vec<f32> = want.iter().zip(&ax).map(|(w, a)| w - a).collect();
    let mut z: Vec<f32> = left.iter().enumerate().map(|(n, v)| v / own(n)).collect();
    let mut way = z.clone();
    let mut much = dot(&left, &z);
    let enough = much * 1e-6;
    for _ in 0..STEPS {
        if much <= enough || much <= 0.0 { break; }
        times(&way, &mut ax);
        let down = dot(&way, &ax);
        if down <= 0.0 { break; }
        let by = (much / down) as f32;
        for ((x, l), (d, a)) in x.iter_mut().zip(&mut left).zip(way.iter().zip(&ax)) { *x += by * d; *l -= by * a; }
        for (n, (z, l)) in z.iter_mut().zip(&left).enumerate() { *z = l / own(n); }
        let now = dot(&left, &z);
        let on = (now / much) as f32;
        for (d, z) in way.iter_mut().zip(&z) { *d = z + on * *d; }
        much = now;
    }
}
