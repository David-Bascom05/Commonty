//! What two pictures have in common, by sums that need no model (photos.md,
//! Similar photos and comparing): how sharp one is beside another of the same
//! thing, and how far the one is moved from the other. On small grey pictures
//! of the whole photo, the same size for all that are compared.

/// A picture in grey, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Grey { pub w: usize, pub h: usize, px: Vec<u8> }

impl Grey {
    /// None where the bytes are not that many
    pub fn new(w: usize, h: usize, px: Vec<u8>) -> Option<Grey> { (w > 0 && h > 0 && px.len() == w.checked_mul(h)?).then_some(Grey { w, h, px }) }
    pub(crate) fn at(&self, x: usize, y: usize) -> f32 { f32::from(self.px[y * self.w + x]) }

    /// Each pixel the mean of those under it; as it is when it is no larger
    pub fn smaller(&self, long: usize) -> Grey {
        let most = self.w.max(self.h);
        if most <= long || long == 0 { return self.clone(); }
        let side = |n: usize| (n * long).div_ceil(most).max(1);
        let (w, h) = (side(self.w), side(self.h));
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let sum: u32 = (y0..y1).map(|y| self.px[y * self.w + x0..y * self.w + x1].iter().map(|p| u32::from(*p)).sum::<u32>()).sum();
                px.push((sum / ((y1 - y0) * (x1 - x0)) as u32) as u8);
            }
        }
        Grey { w, h, px }
    }
}

// the picture is looked at in squares this large: its sharpest ones say how
// sharp it is, so a soft ground behind a sharp face is no fault
const SQUARE: usize = 32;

/// How sharp its sharpest parts are: a number to put beside that of another
/// picture of the same thing and size, larger for the sharper. Alone it says
/// little: a wall is never sharp.
pub fn sharpness(g: &Grey) -> f32 {
    if g.w < 3 || g.h < 3 { return 0.0; }
    let mut squares = Vec::new();
    for top in (1..g.h - 1).step_by(SQUARE) {
        for left in (1..g.w - 1).step_by(SQUARE) {
            // how much a pixel differs from its neighbours, across and down apart:
            // a hand that shook blurs the one and leaves the other
            let (mut across, mut down, mut n) = (0.0f32, 0.0f32, 0.0f32);
            for y in top..(top + SQUARE).min(g.h - 1) {
                for x in left..(left + SQUARE).min(g.w - 1) {
                    let twice = 2.0 * g.at(x, y);
                    across += (twice - g.at(x - 1, y) - g.at(x + 1, y)).powi(2);
                    down += (twice - g.at(x, y - 1) - g.at(x, y + 1)).powi(2);
                    n += 1.0;
                }
            }
            // something striped has edges one way only, and is not blurred for it
            if n >= (SQUARE * SQUARE / 4) as f32 { squares.push((across.min(down) + 0.1 * across.max(down)) / n); }
        }
    }
    squares.sort_by(|a, b| b.total_cmp(a));
    let best = squares.len().div_ceil(8);
    if best == 0 { return 0.0; }
    (squares[..best].iter().sum::<f32>() / best as f32).max(0.0).sqrt()
}

// how alike two pictures are where they overlap once `b` is moved back by
// (dx, dy): 1 the same, 0 nothing in common
fn alike(a: &Grey, b: &Grey, dx: i32, dy: i32) -> f32 {
    let over = |n: usize, d: i32| ((-d).max(0) as usize, (n as i32 - d.max(0)).max(0) as usize);
    let ((x0, x1), (y0, y1)) = (over(a.w, dx), over(a.h, dy));
    if x1 <= x0 || y1 <= y0 { return 0.0; }
    let (mut n, mut sa, mut sb, mut aa, mut bb, mut ab) = (0.0f64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for y in y0..y1 {
        let from = (y as i32 + dy) as usize * b.w;
        let (ra, rb) = (&a.px[y * a.w + x0..y * a.w + x1], &b.px[from + (x0 as i32 + dx) as usize..from + (x1 as i32 + dx) as usize]);
        for (p, q) in ra.iter().zip(rb) {
            let (p, q) = (u64::from(*p), u64::from(*q));
            sa += p; sb += q; aa += p * p; bb += q * q; ab += p * q;
        }
        n += ra.len() as f64;
    }
    let (sa, sb) = (sa as f64, sb as f64);
    let (va, vb) = (aa as f64 - sa * sa / n, bb as f64 - sb * sb / n);
    if va <= n || vb <= n { return 0.0; } // one grey: nothing to go by
    ((ab as f64 - sa * sb / n) / (va * vb).sqrt()) as f32
}

// as far as a hand moves between two shots, in parts of the longer side
const FAR: f32 = 0.12;
// looked for on a picture this small, then closer on these
const STEPS: [usize; 3] = [64, 192, 576];

/// Where what is at a place in `a` is in `b`, in parts of its width and
/// height: (0.02, 0) is a fiftieth of the width further right. None when the
/// two are not of one thing, or not the same shape.
pub fn moved(a: &Grey, b: &Grey) -> Option<(f32, f32)> {
    let shape = |g: &Grey| g.w as f32 / g.h as f32;
    if (shape(a) / shape(b) - 1.0).abs() > 0.02 { return None; }
    let (mut dx, mut dy, mut reach) = (0i32, 0i32, (STEPS[0] as f32 * FAR).ceil() as i32);
    let mut last = (1usize, 1usize);
    let mut seen = 0.0;
    for (n, long) in STEPS.iter().enumerate() {
        let (sa, sb) = (a.smaller(*long), b.smaller(*long));
        if (sa.w, sa.h) != (sb.w, sb.h) { return None; }
        if n > 0 {
            if sa.w <= last.0 { break; } // no larger than the last
            dx = (dx as f32 * sa.w as f32 / last.0 as f32).round() as i32;
            dy = (dy as f32 * sa.h as f32 / last.1 as f32).round() as i32;
            reach = 2;
        }
        last = (sa.w, sa.h);
        let mut best = (f32::MIN, 0, 0);
        for y in dy - reach..=dy + reach {
            for x in dx - reach..=dx + reach {
                let much = alike(&sa, &sb, x, y);
                if much > best.0 { best = (much, x, y); }
            }
        }
        (seen, dx, dy) = best;
        if n == 0 && seen < 0.6 { return None; }
    }
    (seen >= 0.5).then_some((dx as f32 / last.0 as f32, dy as f32 / last.1 as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    // a made-up scene with edges of many sizes, seen from (ox, oy)
    fn scene(w: usize, h: usize, ox: i32, oy: i32) -> Grey {
        let px = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| {
            let (x, y) = (x + ox, y + oy);
            let cell = |s: i32| (x.div_euclid(s).wrapping_mul(7_919) ^ y.div_euclid(s).wrapping_mul(104_729)).wrapping_mul(83_492_791) >> 24 & 63;
            (cell(61) + cell(23) + cell(9)) as u8
        })).collect();
        Grey::new(w, h, px).unwrap()
    }
    fn blurred(g: &Grey, r: usize) -> Grey {
        let px = (0..g.h).flat_map(|y| (0..g.w).map(move |x| {
            let (x0, x1) = (x.saturating_sub(r), (x + r).min(g.w - 1));
            ((x0..=x1).map(|x| u32::from(g.px[y * g.w + x])).sum::<u32>() / (x1 - x0 + 1) as u32) as u8
        })).collect();
        Grey::new(g.w, g.h, px).unwrap()
    }

    #[test]
    fn the_sharper_of_two_shots_has_the_larger_number() {
        let g = scene(640, 480, 0, 0);
        let all: Vec<f32> = [0, 1, 2, 5].iter().map(|r| sharpness(&blurred(&g, *r))).collect();
        assert!(all.windows(2).all(|p| p[0] > p[1] * 1.1), "{all:?}");
        // a soft ground round a sharp middle is still a sharp photo
        let soft = blurred(&g, 5);
        let mut part = soft.clone();
        for y in 160..320 { part.px[y * 640 + 200..y * 640 + 440].copy_from_slice(&g.px[y * 640 + 200..y * 640 + 440]); }
        assert!(sharpness(&part) > sharpness(&soft) * 2.0);
        assert_eq!(sharpness(&Grey::new(2, 2, vec![0; 4]).unwrap()), 0.0);
        assert_eq!(sharpness(&Grey::new(200, 200, vec![90; 40_000]).unwrap()), 0.0);
    }

    #[test]
    fn a_hand_that_moved_between_two_shots_is_followed() {
        let (w, h) = (960, 720);
        let a = scene(w, h, 0, 0);
        for (ox, oy) in [(0, 0), (40, 0), (-70, 25), (100, -60)] {
            // what is at x in `a` is at x - ox in the other
            let (x, y) = moved(&a, &blurred(&scene(w, h, ox, oy), 1)).unwrap_or_else(|| panic!("{ox} {oy}: not followed"));
            assert!((x + ox as f32 / w as f32).abs() < 0.004 && (y + oy as f32 / h as f32).abs() < 0.004, "{ox} {oy}: {x} {y}");
        }
        // another thing, another shape, and a wall
        assert_eq!(moved(&a, &scene(w, h, 50_000, 9_000)), None);
        assert_eq!(moved(&a, &scene(h, w, 0, 0)), None);
        assert_eq!(moved(&a, &Grey::new(w, h, vec![90; w * h]).unwrap()), None);
    }

    #[test]
    fn a_smaller_picture_keeps_its_shape_and_light() {
        let g = Grey::new(400, 300, vec![77; 120_000]).unwrap().smaller(100);
        assert_eq!((g.w, g.h), (100, 75));
        assert!(g.px.iter().all(|p| *p == 77));
        assert_eq!(Grey::new(3, 2, vec![1; 6]).unwrap().smaller(100).w, 3);
        assert!(Grey::new(3, 2, vec![1; 5]).is_none());
    }
}
