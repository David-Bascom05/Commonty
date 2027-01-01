//! The letters of a line of text, and not the ground they stand on: what is
//! taken out is then thin, and what was behind is made up from right beside it.
use crate::{edge::mean, Mask, Picture, Why};
use commonty_photos_core::recipe::Point;

/// Less than this beside its ground is no letter, as the eye has it (0 to 1).
const LEAST: f32 = 0.05;
/// A line whose letters fill more of it than this is taken whole: what is
/// letter and what is ground cannot be told.
const WHOLE: f32 = 0.6;

/// `line`: its four corners, round. What a reader of text says is no more
/// than where to look; nothing of what it read is used.
pub fn letters(p: &Picture, line: &[Point; 4]) -> Result<Mask, Why> {
    if line.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) { return Err(Why::Bad("line of text")); }
    let (pw, ph) = (p.w as f32, p.h as f32);
    let far = |a: Point, b: Point| ((a.x - b.x) * pw).hypot((a.y - b.y) * ph);
    // as high as its shorter side, and a little more round it, as letters reach beyond what is said
    let high = far(line[0], line[3]).min(far(line[0], line[1])).max(1.0);
    let mid = Point { x: line.iter().map(|p| p.x).sum::<f32>() / 4.0, y: line.iter().map(|p| p.y).sum::<f32>() / 4.0 };
    let round = line.map(|c| {
        let (dx, dy) = ((c.x - mid.x) * pw, (c.y - mid.y) * ph);
        let by = 1.0 + 0.15 * high / dx.hypot(dy).max(1.0);
        Point { x: (mid.x + dx * by / pw).clamp(0.0, 1.0), y: (mid.y + dy * by / ph).clamp(0.0, 1.0) }
    });
    let mut whole = Mask::outline(p.w, p.h, &round)?;
    let Some((bx, by, bw, bh)) = whole.bounds() else { return Ok(whole) };
    let (x0, y0, w, h) = (bx as usize, by as usize, bw as usize, bh as usize);
    let at = |i: usize| (y0 + i / w) * p.w as usize + x0 + i % w;
    let inside: Vec<bool> = (0..w * h).map(|i| whole.cover()[at(i)] >= 128).collect();
    let seen: Vec<[f32; 3]> = (0..w * h).map(|i| p.rgb[at(i)].map(|v| v.max(0.0).cbrt())).collect();
    let line = Mask::outline(p.w, p.h, line)?;
    let rim: Vec<bool> = (0..w * h).map(|i| inside[i] && line.cover()[at(i)] < 128).collect();
    // two kinds of place, ink and ground, each with its colour near by; the first guess goes by what is lighter and what
    // is darker than its surroundings, and ink is what the rim has less of
    let r = (high.round() as usize).clamp(3, w.max(h));
    let near = |on: &[bool]| -> Vec<Option<[f32; 3]>> {
        let of = |f: &dyn Fn(usize) -> f32| mean(&(0..w * h).map(|i| if on[i] { f(i) } else { 0.0 }).collect::<Vec<_>>(), w, h, r);
        let (n, c) = (of(&|_| 1.0), [0, 1, 2].map(|k| of(&|i| seen[i][k])));
        (0..w * h).map(|i| (n[i] > 1e-4).then(|| [0, 1, 2].map(|k| c[k][i] / n[i]))).collect()
    };
    let light = |c: [f32; 3]| 0.3 * c[0] + 0.6 * c[1] + 0.1 * c[2];
    let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let all = near(&inside);
    let dark: Vec<bool> = (0..w * h).map(|i| inside[i] && all[i].is_some_and(|m| light(seen[i]) < light(m))).collect();
    let part = |of: &[bool], on: bool| {
        let (mut yes, mut n) = (0u32, 0u32);
        for i in 0..w * h { if of[i] { n += 1; yes += u32::from(dark[i] == on); } }
        yes as f32 / n.max(1) as f32
    };
    let ink_is_dark = part(&rim, true) / part(&inside, true).max(1e-3) <= part(&rim, false) / part(&inside, false).max(1e-3);
    let mut ground: Vec<bool> = (0..w * h).map(|i| inside[i] && dark[i] != ink_is_dark).collect();
    for _ in 0..4 {
        let ink: Vec<bool> = (0..w * h).map(|i| inside[i] && !ground[i]).collect();
        let (g, k) = (near(&ground), near(&ink));
        ground = (0..w * h).map(|i| inside[i] && match (g[i], k[i]) {
            (Some(g), Some(k)) => { let off = apart(seen[i], g); off < LEAST || off < 0.8 * apart(seen[i], k) }
            (None, _) => false,
            _ => true,
        }).collect();
    }
    let all = inside.iter().filter(|&&v| v).count().max(1);
    let ink = (0..w * h).filter(|&i| inside[i] && !ground[i]).count();
    if ink as f32 > WHOLE * all as f32 { return Ok(whole); }
    let mut cover = vec![0u8; whole.cover().len()];
    for i in 0..w * h { if inside[i] && !ground[i] { cover[at(i)] = 255; } }
    let mut m = Mask::new(p.w, p.h, cover)?;
    // the soft rim of each letter, and its shadow close by
    m.grow((high * 0.06).max(1.5) / pw);
    // (and nothing beyond the line)
    whole.invert();
    m.take(&whole)?;
    Ok(m)
}
