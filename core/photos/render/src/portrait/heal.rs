//! Blemishes: found by what tells them from the skin round them, and healed
//! from it. A mole is never one: only a tap takes it out.
use super::places::{middle, Places, Skin};
use super::sheet::{rise, three, Moved, Plane, Sheet};

/// A place on a sheet, in cells: `sure` 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct Blob { pub x: f32, pub y: f32, pub r: f32, pub sure: f32, /** how much redder than round it */ pub red: f32 }

// more in one face is not blemishes but its skin: the surest are kept
const MOST: usize = 120;

/// Every blemish of a face.
pub fn find(s: &Sheet, p: &Places, skin: &Skin) -> Vec<Blob> {
    let (w, h, e) = (p.w, p.h, p.e);
    // what stands out of the skin round it, twice as wide as a large spot
    let less = |c: usize, fine: f32| { let soft = s.was[c].blur(fine * e); let round = soft.blur_in(&skin.face, 0.07 * e); soft.with(&round, |a, b| a - b) };
    let [dark, brown, red] = three(|c| less(c, 0.011));
    let on: Vec<usize> = (0..w * h).filter(|&i| skin.face.v[i] > 0.8).collect();
    if on.len() < 200 { return Vec::new(); }
    let vary = |p: &Plane| middle(on.iter().map(|&i| p.v[i]).collect()).1 * 1.48 + 1e-4;
    let (vd, vb, vr) = (vary(&dark).max(0.012), vary(&brown).max(0.03), vary(&red).max(0.018));
    // how much more it takes of light than the skin there, in usual deviations
    let score = Plane { w, h, v: (0..w * h).map(|i| {
        let (d, b, r) = (-dark.v[i], brown.v[i], red.v[i]);
        let seen = d + 0.5 * b.max(0.0) + 0.66 * r;
        if seen < 0.05 { 0.0 } else { (r / vr).max(0.0).max(0.7 * (d + 0.5 * b) / vd.max(0.5 * vb)) }
    }).collect() };
    let mut seen = vec![false; w * h];
    let mut out: Vec<Blob> = Vec::new();
    for start in on {
        if seen[start] || score.v[start] < 3.2 { continue; }
        // all of it that stands out
        let (mut all, mut next) = (Vec::new(), vec![start]);
        seen[start] = true;
        while let Some(i) = next.pop() {
            all.push(i);
            let (x, y) = (i % w, i / w);
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] { if nx < w && ny < h { let j = ny * w + nx; if !seen[j] && score.v[j] > 2.4 { seen[j] = true; next.push(j); } } }
        }
        let n = all.len() as f32;
        let (mut mx, mut my) = (0.0, 0.0);
        for i in &all { mx += (i % w) as f32 / n; my += (i / w) as f32 / n; }
        let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
        for i in &all { let (dx, dy) = ((i % w) as f32 - mx, (i / w) as f32 - my); xx += dx * dx / n; yy += dy * dy / n; xy += dx * dy / n; }
        let (mid, far) = ((xx + yy) / 2.0, (((xx - yy) / 2.0).powi(2) + xy * xy).sqrt());
        let long = ((mid + far + 0.1) / (mid - far + 0.1).max(0.1)).sqrt();
        let wide = (n / std::f32::consts::PI).sqrt() * 2.0 / e;
        // a line, a hair, a stretch of red cheek, or the edge of what is skin
        if !(0.016..=0.15).contains(&wide) || long > 2.0 { continue; }
        let ring = (2.0 * wide * e / 2.0).max(3.0) as isize;
        let on_skin = |a: isize, b: isize| { let (x, y) = (mx as isize + a * ring, my as isize + b * ring); x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && skin.face.v[y as usize * w + x as usize] > 0.35 };
        let clear = (0..9).filter(|k| on_skin(k % 3 - 1, k / 3 - 1)).count() >= 7;
        if !clear { continue; }
        let mean = |p: &Plane| all.iter().map(|&i| p.v[i]).sum::<f32>() / n;
        let (d, b, r) = (-mean(&dark), mean(&brown), mean(&red));
        // a mole is brown, or takes the red light too: blood hardly does, on
        // any skin
        let red_light = all.iter().map(|&i| -super::sheet::together([dark.v[i], brown.v[i], red.v[i]])[0]).fold(0.0, f32::max);
        if b > 0.30 && b > r || red_light > 0.28 { continue; }
        let much = d + 0.5 * b.max(0.0) + 0.66 * r.max(0.0);
        let peak = mean(&score);
        out.push(Blob { x: mx, y: my, r: wide * e / 2.0 * 1.35 + 0.012 * e, sure: rise(2.4, 7.0, peak) * rise(0.03, 0.16, much), red: r });
    }
    // many close together and none of them red: stubble, or freckles
    let all = out.clone();
    out.retain(|b| b.red > 0.12 || all.iter().filter(|o| (o.x - b.x).hypot(o.y - b.y) < 0.3 * e).count() < 6);
    out.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    out.truncate(MOST);
    out.retain(|b| b.sure > 0.02);
    out
}

/// Healed in the sheet: each place takes the shade and colour of the skin
/// round it, and its finest texture from beside it.
pub fn heal(s: &mut Sheet, skin: &Plane, e: f32, spots: &[Blob]) -> Vec<Moved> {
    let (w, h) = (s.grid.w, s.grid.h);
    let mut out = Vec::new();
    for (n, b) in spots.iter().enumerate() {
        let r = b.r.clamp(1.0, 1.2 * e);
        let wide = (r * 1.7).max(r + 3.0);
        let span = |m: f32, n: usize| ((m - wide).floor().max(0.0) as usize).min(n)..((m + wide + 1.0).ceil().max(0.0) as usize).min(n);
        let (xs, ys) = (span(b.x, w), span(b.y, h));
        // the skin round it, without what another spot covers
        let other = |x: f32, y: f32| spots.iter().enumerate().any(|(m, o)| m != n && (x - o.x).hypot(y - o.y) < o.r);
        let mut ring: Vec<(f32, f32, f32, [f32; 3])> = Vec::new();
        for y in ys.clone() { for x in xs.clone() {
            let d = (x as f32 - b.x).hypot(y as f32 - b.y);
            let much = skin.v[y * w + x];
            if d >= r && d < wide && much > 0.3 && !other(x as f32, y as f32) { ring.push((x as f32, y as f32, much, s.now_at(y * w + x))); }
        } }
        if ring.len() < 8 { continue; }
        // a large place needs no more of them than this
        let every = ring.len().div_ceil(260);
        let ring: Vec<_> = ring.into_iter().step_by(every).collect();
        for y in ys { for x in xs.clone() {
            let (px, py) = (x as f32, y as f32);
            let d = (px - b.x).hypot(py - b.y);
            if d >= r { continue; }
            let (mut sum, mut all) = ([0f32; 3], 0.0);
            for (qx, qy, much, v) in &ring { let d2 = (qx - px).powi(2) + (qy - py).powi(2) + 0.5; let k = much / (d2 * d2.sqrt()); all += k; for c in 0..3 { sum[c] += v[c] * k; } }
            let k = b.sure * rise(r, r * 0.72, d);
            for c in 0..3 { let v = &mut s.now[c].v[y * w + x]; *v += (sum[c] / all - *v) * k; }
        } }
        // beside it, where there is skin and the least going on
        let best = (0..12).filter_map(|i| {
            let t = i as f32 * std::f32::consts::TAU / 12.0;
            let by = (t.cos() * r * 2.1, t.sin() * r * 2.1);
            let (x, y) = (b.x + by.0, b.y + by.1);
            if other(x, y) { return None; }
            let seen: Vec<f32> = (0..9).filter_map(|k| { let (x, y) = (x + (k % 3 - 1) as f32 * r * 0.7, y + (k / 3 - 1) as f32 * r * 0.7); (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 && skin.at(x, y) > 0.5).then(|| s.was[0].at(x, y)) }).collect();
            (seen.len() == 9).then(|| { let (lo, hi) = seen.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v))); (hi - lo, by) })
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, by)) = best { out.push(Moved { x: b.x, y: b.y, r, much: b.sure, by }); }
    }
    out
}
