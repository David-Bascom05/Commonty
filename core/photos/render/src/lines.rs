//! The straight lines in a photo (photos.md, Crop: the spec): found by sums alone, on the photo at one size, so the same photo always
//! gives the same lines. Neighbouring pixels whose light changes in the same
//! direction are gathered, and a long thin gathering is a line; the idea is the
//! one published as LSD (Grompone von Gioi and others, 2010), none of its code.
use commonty_photos_core::{auto::{self, Seen}, guides::Found};
use image::RgbImage;

/// The longer side the lines are looked for at.
const SIDE: u32 = 1024;
// how far a pixel's direction may be from its line's: 22.5 degrees
const WITHIN: f32 = std::f32::consts::PI / 8.0;
// the least change of light from one pixel to the next, of 255: below it is noise
const FAINT: f32 = 5.0;
// the shortest line, in the longer side
const SHORTEST: f32 = 0.035;
/// The most lines kept, the longest first.
const MOST: usize = 600;

type Place = (f32, f32);

/// The lines of an upright photo, in fractions of it, the longest first.
pub fn lines(img: &RgbImage) -> Vec<Seen> {
    let Some((light, w, h)) = light(img) else { return Vec::new() };
    let (strong, way) = slopes(&light, w, h);
    // the strongest pixels first, in steps, and then by place: never by chance
    let mut order: Vec<u32> = (0..strong.len() as u32).filter(|&i| strong[i as usize] > FAINT).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse((strong[i as usize] * 4.0) as u32), i));
    let mut used: Vec<bool> = strong.iter().map(|&s| s <= FAINT).collect();
    let long = w.max(h) as f32;
    let mut out = Vec::new();
    let mut area = Vec::new();
    for start in order {
        if used[start as usize] { continue; }
        gathered(start as usize, w, h, &way, &mut used, &mut area);
        if (area.len() as f32) < SHORTEST * long { continue; }
        if let Some((a, b, length)) = fitted(&area, w, &strong, SHORTEST * long) {
            let at = |p: (f32, f32)| (f64::from(p.0 / w as f32).clamp(0.0, 1.0), f64::from(p.1 / h as f32).clamp(0.0, 1.0));
            out.push(Seen { from: at(a), to: at(b), length: f64::from(length / long) });
        }
    }
    out.sort_by(|a, b| b.length.total_cmp(&a.length));
    out.truncate(MOST);
    out
}

/// The angle that levels a photo, and how clear it was (`auto::levelled`).
pub fn straightened(img: &RgbImage, flip: bool, turns: u8) -> Option<f64> {
    auto::levelled(&lines(img), size(img), flip, turns)
}

/// The perspective and angle that set its uprights and levels right
/// (`auto::corrected`).
pub fn corrected(img: &RgbImage, flip: bool, turns: u8, lens: Option<f64>) -> Option<Found> {
    auto::corrected(&lines(img), size(img), flip, turns, lens)
}

fn size(img: &RgbImage) -> (f64, f64) { (f64::from(img.width()), f64::from(img.height())) }

// how light each pixel is, at the one size, a little smoothed
fn light(img: &RgbImage) -> Option<(Vec<f32>, usize, usize)> {
    let long = img.width().max(img.height());
    if img.width().min(img.height()) < 16 { return None; }
    let small;
    let img = if long == SIDE { img } else {
        let to = |n: u32| ((u64::from(n) * u64::from(SIDE) + u64::from(long) / 2) / u64::from(long)).max(16) as u32;
        small = crate::resize(img, to(img.width()), to(img.height()), None).ok()?;
        &small
    };
    let (w, h) = (img.width() as usize, img.height() as usize);
    let grey: Vec<f32> = img.as_raw().chunks_exact(3).map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])).collect();
    // 1-2-1 across and down: without it a slanting edge is a staircase
    let mut across = vec![0f32; w * h];
    for y in 0..h { for x in 0..w {
        let r = y * w;
        across[r + x] = (grey[r + x.saturating_sub(1)] + 2.0 * grey[r + x] + grey[r + (x + 1).min(w - 1)]) / 4.0;
    } }
    let mut out = vec![0f32; w * h];
    for y in 0..h { for x in 0..w {
        out[y * w + x] = (across[y.saturating_sub(1) * w + x] + 2.0 * across[y * w + x] + across[(y + 1).min(h - 1) * w + x]) / 4.0;
    } }
    Some((out, w, h))
}

// how much the light changes at each pixel, and which way (radians)
fn slopes(v: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut strong, mut way) = (vec![0f32; w * h], vec![0f32; w * h]);
    for y in 1..h - 1 { for x in 1..w - 1 {
        let i = y * w + x;
        let (dx, dy) = ((v[i + 1] - v[i - 1]) / 2.0, (v[i + w] - v[i - w]) / 2.0);
        strong[i] = dx.hypot(dy);
        way[i] = dy.atan2(dx);
    } }
    (strong, way)
}

// the pixels joined to `start` whose light changes the way the rest's does
fn gathered(start: usize, w: usize, h: usize, way: &[f32], used: &mut [bool], area: &mut Vec<usize>) {
    area.clear();
    area.push(start);
    used[start] = true;
    let (mut s, mut c) = way[start].sin_cos();
    let mut mean = way[start];
    let mut next = 0;
    while next < area.len() {
        let (x, y) = (area[next] % w, area[next] / w);
        next += 1;
        for v in y.saturating_sub(1)..=(y + 1).min(h - 1) { for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
            let i = v * w + u;
            if used[i] || apart(way[i], mean) > WITHIN { continue; }
            used[i] = true;
            area.push(i);
            let (a, b) = way[i].sin_cos();
            (s, c) = (s + a, c + b);
            mean = s.atan2(c);
        } }
    }
}

fn apart(a: f32, b: f32) -> f32 {
    let d = (a - b).abs() % std::f32::consts::TAU;
    d.min(std::f32::consts::TAU - d)
}

// the line through a gathering, by the weight of its pixels: its two ends and
// its length, or none where it is short, thick or bent
fn fitted(area: &[usize], w: usize, strong: &[f32], shortest: f32) -> Option<(Place, Place, f32)> {
    let at = |i: usize| (f64::from((i % w) as u32) + 0.5, f64::from((i / w) as u32) + 0.5, f64::from(strong[i]));
    let (mut n, mut mx, mut my) = (0f64, 0f64, 0f64);
    for &i in area { let (x, y, s) = at(i); n += s; mx += x * s; my += y * s; }
    let (mx, my) = (mx / n, my / n);
    let (mut xx, mut yy, mut xy) = (0f64, 0f64, 0f64);
    for &i in area { let (x, y, s) = at(i); let (x, y) = (x - mx, y - my); xx += x * x * s; yy += y * y * s; xy += x * y * s; }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (s, c) = angle.sin_cos();
    let (mut lo, mut hi, mut off) = (f64::MAX, f64::MIN, 0f64);
    for &i in area {
        let (x, y, k) = at(i);
        let (along, aside) = ((x - mx) * c + (y - my) * s, (y - my) * c - (x - mx) * s);
        (lo, hi) = (lo.min(along), hi.max(along));
        off += aside * aside * k;
    }
    let length = hi - lo;
    // a smoothed edge is about three pixels wide, whatever its length
    if length < f64::from(shortest) || (off / n).sqrt() > 1.3 || (area.len() as f64) < 0.8 * length { return None; }
    let end = |t: f64| ((mx + c * t) as f32, (my + s * t) as f32);
    Some((end(lo), end(hi), length as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::frame::{Frame, Geometry, Perspective};
    use image::Rgb;

    fn noise(x: u32, y: u32, seed: u32) -> f32 {
        let mut v = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791);
        v = (v ^ (v >> 13)).wrapping_mul(1_274_126_177);
        ((v ^ (v >> 16)) & 0xffff) as f32 / 65535.0 - 0.5
    }

    // a made-up house front, straight: walls, windows, a ledge at each floor
    fn front(x: f64, y: f64) -> f32 {
        if !(0.08..0.94).contains(&x) || y < 0.06 { return 205.0; }
        let (u, v) = ((x - 0.08) / 0.86 * 7.0, (y - 0.06) / 0.94 * 5.0);
        let (u, v) = (u.fract(), v.fract());
        if v < 0.06 { return 95.0; }
        if (0.25..0.75).contains(&u) && (0.25..0.8).contains(&v) { if (0.48..0.52).contains(&u) { 190.0 } else { 50.0 } } else { 150.0 }
    }

    // what a camera sees of it that `g` would set straight again
    fn photo(w: u32, h: u32, g: &Geometry, grain: f32) -> RgbImage {
        let f = Frame::new(f64::from(w), f64::from(h), g);
        RgbImage::from_fn(w, h, |x, y| {
            let mut v = 0.0;
            for i in 0..4 {
                let (a, b) = (f64::from(i % 2) * 0.5 + 0.25, f64::from(i / 2) * 0.5 + 0.25);
                let p = f.from_source((f64::from(x) + a) / f64::from(w), (f64::from(y) + b) / f64::from(h));
                v += front(p.0, p.1) / 4.0;
            }
            Rgb([(v + noise(x, y, 7) * grain).clamp(0.0, 255.0) as u8; 3])
        })
    }

    // how far the front's lines are from upright and level once corrected
    fn worst(w: u32, h: u32, g: &Geometry, found: &Geometry) -> (f64, f64) {
        let (w, h) = (f64::from(w), f64::from(h));
        let (was, now) = (Frame::new(w, h, g), Frame::new(w, h, found));
        let at = |x, y| { let s = was.to_source(x, y); let p = now.from_source(s.0, s.1); (p.0 * w, p.1 * h) };
        let mut out = (0f64, 0f64);
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let (a, b) = (at(t, 0.0), at(t, 1.0));
            out.0 = out.0.max(((b.0 - a.0) / (b.1 - a.1)).atan().to_degrees().abs());
            let (a, b) = (at(0.0, t), at(1.0, t));
            out.1 = out.1.max(((b.1 - a.1) / (b.0 - a.0)).atan().to_degrees().abs());
        }
        out
    }

    // done when: made-up buildings of a known lean, corrected to half a degree
    #[test]
    fn a_building_is_set_straight_to_half_a_degree() {
        for (i, (vertical, horizontal, straighten)) in [(0.0, 0.0, 2.7), (30.0, 0.0, 0.0), (45.0, 0.0, -3.0), (-25.0, 0.0, 4.0), (20.0, 30.0, 1.0), (30.0, -25.0, -2.0), (0.0, 40.0, 0.0)].into_iter().enumerate() {
            for (w, h, grain) in [(1600, 1200, 12.0), (900, 1400, 30.0)] {
                let g = Geometry { perspective: Perspective { vertical, horizontal, ..Default::default() }, straighten, ..Default::default() };
                let f = corrected(&photo(w, h, &g, grain), false, 0, None).unwrap_or_else(|| panic!("{i}: no lines"));
                let (u, l) = worst(w, h, &g, &Geometry { perspective: f.perspective, straighten: f.straighten, ..Default::default() });
                assert!(u <= 0.5 && l <= 0.5, "{i} at {w}: uprights {u}, levels {l}: {f:?}");
            }
        }
    }

    #[test]
    fn a_tilted_photo_is_levelled_by_uprights_or_horizon() {
        for deg in [-7.0, -1.2, 0.0, 3.4, 12.0] {
            let g = Geometry { straighten: deg, ..Default::default() };
            let a = straightened(&photo(1500, 1000, &g, 16.0), false, 0).unwrap();
            assert!((a - deg).abs() <= 0.3, "{deg}: {a}");
            // a sea under a sky
            let f = Frame::new(1500.0, 1000.0, &g);
            let sea = RgbImage::from_fn(1500, 1000, |x, y| {
                let p = f.from_source((f64::from(x) + 0.5) / 1500.0, (f64::from(y) + 0.5) / 1000.0);
                let v = if p.1 < 0.55 { 190.0 } else { 90.0 + noise(x / 3, y / 2, 3) * 30.0 };
                Rgb([(v + noise(x, y, 9) * 10.0) as u8; 3])
            });
            let a = straightened(&sea, false, 0).unwrap();
            assert!((a - deg).abs() <= 0.3, "the sea at {deg}: {a}");
        }
    }

    #[test]
    fn a_photo_without_clear_lines_is_left_alone() {
        let plain = RgbImage::from_pixel(1200, 900, Rgb([120; 3]));
        let grainy = RgbImage::from_fn(1200, 900, |x, y| Rgb([(128.0 + noise(x, y, 1) * 200.0) as u8; 3]));
        let blobs = RgbImage::from_fn(1200, 900, |x, y| {
            let hit = (0..60u32).any(|i| { let (a, b, r) = (600.0 + noise(i, 1, 5) * 1200.0, 450.0 + noise(i, 2, 5) * 900.0, 20.0 + 60.0 * (noise(i, 3, 5) + 0.5)); (x as f32 - a).hypot(y as f32 - b) < r });
            Rgb([if hit { 60 } else { 180 }; 3])
        });
        // sticks thrown down every way
        let sticks = RgbImage::from_fn(1200, 900, |x, y| {
            let hit = (0..50u32).any(|i| {
                let (a, b, t) = (600.0 + noise(i, 1, 8) * 1200.0, 450.0 + noise(i, 2, 8) * 900.0, noise(i, 3, 8) * std::f32::consts::PI);
                let (dx, dy) = (x as f32 - a, y as f32 - b);
                (dx * t.cos() + dy * t.sin()).abs() < 120.0 && (dy * t.cos() - dx * t.sin()).abs() < 4.0
            });
            Rgb([if hit { 40 } else { 170 }; 3])
        });
        for (name, img) in [("plain", plain), ("grain", grainy), ("blobs", blobs), ("sticks", sticks), ("tiny", RgbImage::new(3, 2))] {
            assert_eq!((straightened(&img, false, 0), corrected(&img, false, 0, None)), (None, None), "{name}");
        }
    }

    #[test]
    fn the_same_photo_gives_the_same_however_large_or_turned() {
        let g = Geometry { perspective: Perspective { vertical: 30.0, ..Default::default() }, straighten: 2.0, ..Default::default() };
        let img = photo(2000, 1500, &g, 10.0);
        let f = corrected(&img, false, 0, None).unwrap();
        assert_eq!(corrected(&img, false, 0, None).unwrap(), f);
        let small = corrected(&crate::resize(&img, 1000, 750, None).unwrap(), false, 0, None).unwrap();
        assert!((small.straighten - f.straighten).abs() < 0.2 && (small.perspective.vertical - f.perspective.vertical).abs() < 1.5, "{f:?} {small:?}");
        let mirrored = corrected(&img, true, 0, None).unwrap();
        assert!((mirrored.straighten + f.straighten).abs() < 0.05 && (mirrored.perspective.vertical - f.perspective.vertical).abs() < 0.3);
    }
}
