//! What a tap on dust, a mark or a wire means: the small thing there that is
//! unlike what is all round it.
use commonty_photos_core::recipe::Point;
use commonty_photos_select::{Mask, Picture, Why};

/// The radius of a spot is at most this part of the photo's width; a wire may
/// be as long as the photo.
const MOST: f32 = 0.012;
/// How far from a tap a spot may begin: a finger covers what it points at.
const NEAR: f32 = 0.01;
// how unlike its surroundings a pixel must be, as the eye has it, beside what
// the surroundings differ among themselves
const UNLIKE: f32 = 0.035;

fn eye(c: [f32; 3]) -> [f32; 3] { c.map(|v| v.max(0.0).cbrt()) }

/// The spot at a place, a little larger than it looks so nothing of its edge
/// is left. None where nothing small stands out.
pub fn spot(p: &Picture, at: Point) -> Result<Option<Mask>, Why> {
    if !(0.0..=1.0).contains(&at.x) || !(0.0..=1.0).contains(&at.y) { return Err(Why::Bad("place")); }
    let (w, h) = (p.w as i64, p.h as i64);
    let tap = (((at.x * p.w as f32) as i64).min(w - 1), ((at.y * p.h as f32) as i64).min(h - 1));
    // a small ring first, so the spot is seen against what is next to it
    let most = (MOST * p.w as f32).max(3.0);
    let mut ring = 4.0f32;
    loop {
        if let Some(found) = grown(p, tap, ring, most) {
            let mut m = Mask::new(p.w, p.h, found)?;
            m.grow((ring * 0.25).clamp(1.0, 3.0) / p.w as f32);
            return Ok(Some(m));
        }
        if ring >= most * 2.0 { return Ok(None); }
        ring = (ring * 1.6).min(most * 2.0);
    }
}

// what hangs together round the tap and is unlike the ring round each of its
// pixels; None when there is nothing, or it is no spot and no wire
fn grown(p: &Picture, tap: (i64, i64), ring: f32, most: f32) -> Option<Vec<u8>> {
    let (w, h) = (i64::from(p.w), i64::from(p.h));
    const ROUND: usize = 24;
    let about: Vec<(i64, i64)> = (0..ROUND).map(|i| { let a = i as f32 / ROUND as f32 * std::f32::consts::TAU; ((a.cos() * ring).round() as i64, (a.sin() * ring).round() as i64) }).collect();
    let px = |x: i64, y: i64| eye(p.rgb[(y * w + x) as usize]);
    let odd = |x: i64, y: i64| {
        let mut all: [Vec<f32>; 3] = Default::default();
        for &(dx, dy) in &about {
            if (0..w).contains(&(x + dx)) && (0..h).contains(&(y + dy)) { for (a, v) in all.iter_mut().zip(px(x + dx, y + dy)) { a.push(v); } }
        }
        if all[0].len() < ROUND / 3 { return false; }
        let (mut off, mut rough) = (0f32, 0f32);
        for (a, v) in all.iter_mut().zip(px(x, y)) {
            a.sort_by(f32::total_cmp);
            let n = a.len();
            off = off.max((v - a[n / 2]).abs());
            rough = rough.max((a[n * 3 / 4] - a[n / 4]) / 2.0);
        }
        off > UNLIKE + 3.0 * rough
    };
    // the nearest such pixel to the tap
    let near = (NEAR * p.w as f32).max(2.0) as i64;
    let start = (-near..=near).flat_map(|y| (-near..=near).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y <= near * near)
        .map(|(x, y)| (x * x + y * y, tap.0 + x, tap.1 + y)).filter(|&(_, x, y)| (0..w).contains(&x) && (0..h).contains(&y) && odd(x, y)).min()?;
    let mut in_it = vec![0u8; p.rgb.len()];
    let mut todo = vec![(start.1, start.2)];
    in_it[(start.2 * w + start.1) as usize] = 255;
    let (mut n, mut x0, mut y0, mut x1, mut y1) = (0i64, w, h, 0, 0);
    // longer than the photo's two sides together and as wide as a spot is: no wire
    let enough = ((w + h) as f32 * ring * 2.0) as i64;
    while let Some((x, y)) = todo.pop() {
        n += 1;
        if n > enough { return None; }
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1), (x - 1, y - 1), (x + 1, y + 1), (x - 1, y + 1), (x + 1, y - 1)] {
            if !(0..w).contains(&nx) || !(0..h).contains(&ny) || in_it[(ny * w + nx) as usize] != 0 || !odd(nx, ny) { continue; }
            in_it[(ny * w + nx) as usize] = 255;
            todo.push((nx, ny));
        }
    }
    let long = ((x1 - x0 + 1) as f32).hypot((y1 - y0 + 1) as f32);
    // filled less than its box: a ring seen round a thing larger than the
    // ring, which is no spot at this size
    let round = long <= ring * 3.2 && n as f32 >= 0.3 * ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32;
    let wire = long > ring * 3.2 && n as f32 / long <= ring.min(most);
    // what it is seen against is well outside it
    (n >= 2 && (wire || (round && long <= most * 2.0))).then_some(in_it)
}
