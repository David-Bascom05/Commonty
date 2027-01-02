//! What was behind a person where they are made slimmer: thin strips beside
//! the background there is. Patch by patch, each copied from a place that has
//! the same round it, and where a line runs into the strip first, so a door's
//! frame, tiles and a horizon go on. After Criminisi, Perez and Toyama (2004);
//! written here. One function, so that Remove's filling can take its place.

// half a patch, in cells
const HALF: i32 = 6;
// how near the hole a trace of the person may be, in cells
const TRACE: i32 = 1;
// how far a patch is looked for, in cells
const FAR: i32 = 110;

/// For each cell of `hole` how far from it lies the one it is copied from, in
/// cells. `look`: the photo, in numbers as even as the eye's; `free`: what may
/// be copied; `there`: what else of it is known, and not to be copied. The same photo is always filled alike.
pub fn behind(look: &mut [[f32; 3]], (w, h): (usize, usize), hole: &[bool], free: &[bool], there: &[bool]) -> Vec<(i32, i32)> {
    let (wi, hi) = (w as i32, h as i32);
    let mut out = vec![(0, 0); hole.len()];
    let mut known: Vec<bool> = (0..hole.len()).map(|i| free[i] && !hole[i]).collect();
    // how surely each is known: what was copied less than what was there
    let mut sure: Vec<f32> = known.iter().map(|k| f32::from(u8::from(*k))).collect();
    // where a whole patch may be copied from
    let mut sum = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h { for x in 0..w { sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x] + u32::from(known[y * w + x]); } }
    for (i, t) in there.iter().enumerate() { if *t { known[i] = true; sure[i] = 1.0; } }
    let whole = |x: i32, y: i32| {
        if x < HALF || y < HALF || x + HALF >= wi || y + HALF >= hi { return false; }
        let at = |x: i32, y: i32| sum[y as usize * (w + 1) + x as usize];
        at(x + HALF + 1, y + HALF + 1) + at(x - HALF, y - HALF) - at(x - HALF, y + HALF + 1) - at(x + HALF + 1, y - HALF) == ((2 * HALF + 1) * (2 * HALF + 1)) as u32
    };
    let cell = |x: i32, y: i32| (x >= 0 && y >= 0 && x < wi && y < hi).then(|| (y * wi + x) as usize);
    // right beside the hole a trace of the person is left: hardly gone by
    let mut rim = vec![false; hole.len()];
    for (i, _) in hole.iter().enumerate().filter(|h| *h.1) { let (x, y) = (i as i32 % wi, i as i32 / wi); for b in -TRACE..=TRACE { for a in -TRACE..=TRACE { if let Some(j) = cell(x + a, y + b) { rim[j] |= known[j]; } } } }
    let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let edge = |i: usize, known: &[bool]| hole[i] && !known[i] && { let (x, y) = (i as i32 % wi, i as i32 / wi); sides.iter().any(|(a, b)| cell(x + a, y + b).is_some_and(|j| known[j])) };
    // which comes first: where much is known round it, and a line runs in
    let first = |i: usize, known: &[bool], sure: &[f32], look: &[[f32; 3]]| {
        let (x, y) = (i as i32 % wi, i as i32 / wi);
        let (mut c, mut n, mut line) = (0.0, [0.0f32; 2], 0.0f32);
        for b in -HALF..=HALF { for a in -HALF..=HALF { if let Some(j) = cell(x + a, y + b) { c += sure[j]; if !known[j] && hole[j] { n[0] += a as f32; n[1] += b as f32; } } } }
        let l = n[0].hypot(n[1]).max(1e-3);
        for b in -3..=3 { for a in -3..=3 {
            let (Some(j), Some(r), Some(d)) = (cell(x + a, y + b), cell(x + a + 1, y + b), cell(x + a, y + b + 1)) else { continue };
            if !(known[j] && known[r] && known[d]) { continue; }
            for c in 0..3 { let (gx, gy) = (look[r][c] - look[j][c], look[d][c] - look[j][c]); line = line.max((gx * n[1] / l - gy * n[0] / l).abs()); }
        } }
        c / ((2 * HALF + 1) * (2 * HALF + 1)) as f32 * (line + 0.03)
    };
    let mut front: Vec<(usize, f32)> = (0..hole.len()).filter(|&i| edge(i, &known)).map(|i| (i, 0.0)).collect();
    for f in &mut front { f.1 = first(f.0, &known, &sure, look); }
    let mut dice = 0x9E37_79B9_7F4A_7C15u64;
    while let Some(&(i, _)) = front.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
        let (x, y) = (i as i32 % wi, i as i32 / wi);
        let mut best = ((0, 0), f32::MAX);
        let ours: Vec<(i32, i32, [f32; 3], f32)> = (-HALF..=HALF).flat_map(|b| (-HALF..=HALF).map(move |a| (a, b))).filter_map(|(a, b)| cell(x + a, y + b).filter(|&j| known[j]).map(|j| (a, b, look[j], if rim[j] { 0.1 } else { 0.3 + 0.7 * sure[j] }))).collect();
        let n: f32 = ours.iter().map(|o| o.3).sum::<f32>().max(0.1);
        // each that is to be filled, with what is known nearest to it
        let asked: Vec<(i32, i32, [f32; 3])> = (-HALF..=HALF).flat_map(|b| (-HALF..=HALF).map(move |a| (a, b))).filter(|(a, b)| cell(x + a, y + b).is_some_and(|j| hole[j] && !known[j]))
            .filter_map(|(a, b)| ours.iter().min_by_key(|o| (o.0 - a).pow(2) + (o.1 - b).pow(2) + if o.3 < 0.2 { 1000 } else { 0 }).map(|o| (a, b, o.2))).collect();
        let take = |off: (i32, i32), best: &mut ((i32, i32), f32), look: &[[f32; 3]]| {
            if !whole(x + off.0, y + off.1) { return; }
            // of two alike the nearer
            let mut d = n * 1e-6 * f32::from((off.0.abs() + off.1.abs()) as u16);
            for (k, (a, b, p, s)) in ours.iter().enumerate() {
                let q = look[((y + off.1 + b) * wi + x + off.0 + a) as usize];
                d += s * ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2));
                if k % 9 == 8 && d >= best.1 { return; }
            }
            // and none that brings in an edge nothing known asks for
            for (a, b, p) in &asked {
                let q = look[((y + off.1 + b) * wi + x + off.0 + a) as usize];
                d += 0.002 * ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2));
            }
            if d < best.1 { *best = (off, d); }
        };
        // as what lies beside it, then straight across and down, where lines
        // go on, then anywhere round
        for (a, b, ..) in &ours { let j = ((y + b) * wi + x + a) as usize; if hole[j] && (a + b) % 2 == 0 { take(out[j], &mut best, look); } }
        for d in 1..=FAR { for (a, b) in sides { take((a * d, b * d), &mut best, look); } }
        for k in 0..160 {
            dice ^= dice << 13; dice ^= dice >> 7; dice ^= dice << 17;
            let r = [12, 24, 48, FAR][k % 4] as u64;
            take((((dice >> 20) % (2 * r + 1)) as i32 - r as i32, ((dice >> 41) % (2 * r + 1)) as i32 - r as i32), &mut best, look);
        }
        for r in [6, 2, 1] { let (m, _) = best; for b in -2..=2 { for a in -2..=2 { take((m.0 + a * r, m.1 + b * r), &mut best, look); } } }
        if best.1 == f32::MAX {
            // nothing may be copied near it: as what is known beside it
            if let Some((a, b)) = sides.iter().find(|(a, b)| cell(x + a, y + b).is_some_and(|j| known[j])) { let j = ((y + b) * wi + x + a) as usize; out[i] = (out[j].0 + a, out[j].1 + b); look[i] = look[j]; }
            known[i] = true;
        } else {
            let c = sure_of(&ours);
            for b in -HALF..=HALF { for a in -HALF..=HALF {
                let Some(j) = cell(x + a, y + b).filter(|&j| hole[j] && !known[j]) else { continue };
                out[j] = best.0;
                look[j] = look[((y + b + best.0.1) * wi + x + a + best.0.0) as usize];
                known[j] = true;
                sure[j] = c * 0.9;
            } }
        }
        front.retain(|f| !known[f.0]);
        let r = 2 * HALF + 1;
        for f in &mut front { let (a, b) = (f.0 as i32 % wi, f.0 as i32 / wi); if (a - x).abs() <= r && (b - y).abs() <= r { f.1 = first(f.0, &known, &sure, look); } }
        for b in -r..=r { for a in -r..=r { if let Some(j) = cell(x + a, y + b) { if edge(j, &known) && !front.iter().any(|f| f.0 == j) { front.push((j, first(j, &known, &sure, look))); } } } }
    }
    out
}
fn sure_of(ours: &[(i32, i32, [f32; 3], f32)]) -> f32 { ours.iter().map(|o| ((o.3 - 0.3) / 0.7).max(0.0)).sum::<f32>() / ((2 * HALF + 1) * (2 * HALF + 1)) as f32 }

#[cfg(test)]
mod tests {
    use super::*;

    // tiles and a door's frame behind a thing: what is filled in is them, to the cell
    #[test]
    fn lines_go_on_behind() {
        let (w, h) = (160usize, 120usize);
        let real: Vec<[f32; 3]> = (0..w * h).map(|i| { let (x, y) = (i % w, i / w); if (100..106).contains(&x) { [0.3, 0.2, 0.15] } else if y > 60 && (x % 17 == 0 || y % 17 == 0) { [0.4; 3] } else if y > 60 { [0.8, 0.78, 0.72] } else { [0.6, 0.7, 0.8] } }).collect();
        // a strip beside a person, who is right of it
        let hole: Vec<bool> = (0..w * h).map(|i| (90..104).contains(&(i % w)) && (10..115).contains(&(i / w))).collect();
        let free: Vec<bool> = (0..w * h).map(|i| (i % w) < 104 || i / w < 10).collect();
        let mut look: Vec<[f32; 3]> = real.iter().zip(&free).map(|(c, f)| if *f { *c } else { [0.9, 0.1, 0.1] }).collect();
        for (i, is) in hole.iter().enumerate() { if *is { look[i] = [0.9, 0.1, 0.1]; } }
        behind(&mut look, (w, h), &hole, &free, &[]);
        let wrong = (0..w * h).filter(|&i| hole[i] && (i % w) < 100 && (0..3).any(|c| (look[i][c] - real[i][c]).abs() > 0.02)).count();
        let all = (0..w * h).filter(|&i| hole[i] && (i % w) < 100).count();
        assert!(wrong * 15 < all, "{wrong} of {all}");
    }

    // another person beside them is not what is behind them
    #[test]
    fn nothing_is_copied_from_where_it_may_not_be() {
        let (w, h) = (160, 90);
        // stripes that go on in the other person's place alone as they begin here
        let mut look: Vec<[f32; 3]> = (0..w * h).map(|i| [if (i % w) % 20 < 4 { 0.1 } else { 0.8 }; 3]).collect();
        let hole: Vec<bool> = (0..w * h).map(|i| (60..75).contains(&(i % w)) && (20..70).contains(&(i / w))).collect();
        let free: Vec<bool> = (0..w * h).map(|i| i % w < 80).collect();
        for (i, f) in free.iter().enumerate() { if !f { look[i][1] = 0.3; } }
        let from = behind(&mut look, (w, h), &hole, &free, &[]);
        for (i, o) in from.iter().enumerate() { if hole[i] { assert!((i % w) as i32 + o.0 < 80, "{i} {o:?}"); } }
    }
}
