//! What can be told of a photo from its tile (photos.md, Memories: the spec):
//! whether it is sharp, what it is like, and whether it is a paper. Plain
//! sums over its pixels, no model: of a small tile only a large blur shows,
//! and nothing of eyes (`eyes`).
use crate::{decode, resize};
use commonty_photos_core::memories::Seen;
use image::RgbImage;

// what it is looked at, so that a large tile and a small one tell the same
const SIDE: u32 = 160;

/// None for a tile that cannot be read.
pub fn seen(tile: &[u8]) -> Option<Seen> {
    let img = resize(&decode(tile).ok()?.into_rgb8(), SIDE, SIDE, None).ok()?;
    let grey: Vec<i32> = img.pixels().map(|p| light(p.0)).collect();
    Some(Seen { sharp: sharp(&grey), hash: hash(&img)?, paper: paper(&img, &grey), eyes: eyes(&img) })
}

/// Whether everybody's eyes are open. Nothing here tells it: a model that may
/// be passed on, made of photos that may be used for it, would be asked here.
fn eyes(_: &RgbImage) -> Option<bool> { None }

fn light([r, g, b]: [u8; 3]) -> i32 { (i32::from(r) * 299 + i32::from(g) * 587 + i32::from(b) * 114) / 1000 }

// how much each pixel differs from those round it (the variance of the
// Laplacian): little of it, and nothing in the picture is sharp
fn sharp(grey: &[i32]) -> f32 {
    let w = SIDE as usize;
    let inner = (1..w - 1).flat_map(|y| (1..w - 1).map(move |x| y * w + x));
    let each: Vec<f32> = inner.map(|i| (grey[i - 1] + grey[i + 1] + grey[i - w] + grey[i + w] - 4 * grey[i]) as f32).collect();
    let mean = each.iter().sum::<f32>() / each.len() as f32;
    each.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / each.len() as f32
}

// whether each of 8 by 8 places is lighter than the one to its right
// (the "difference hash", described by Neal Krawetz, 2013)
fn hash(img: &RgbImage) -> Option<u64> {
    let small = resize(img, 9, 8, None).ok()?;
    Some((0..8).flat_map(|y| (0..8).map(move |x| (x, y))).fold(0, |h, (x, y)| h << 1 | u64::from(light(small.get_pixel(x, y).0) > light(small.get_pixel(x + 1, y).0))))
}

// mostly a bright ground with no colour, and lines of something dark on it
fn paper(img: &RgbImage, grey: &[i32]) -> bool {
    let mut by = grey.to_vec();
    by.sort_unstable();
    // the ground, whatever the light it was taken in
    let ground = by[by.len() * 3 / 4];
    if ground < 110 { return false; }
    let plain = img.pixels().zip(grey).filter(|(p, l)| {
        let (most, least) = (p.0.iter().max().copied().unwrap_or(0), p.0.iter().min().copied().unwrap_or(0));
        most - least < 48 && **l > ground * 4 / 5
    }).count();
    let dark = ground * 3 / 4;
    let lines = grey.chunks(SIDE as usize).filter(|row| row.windows(2).filter(|p| (p[0] < dark) != (p[1] < dark)).count() >= 10).count();
    plain * 20 >= grey.len() * 11 && lines * 5 >= SIDE as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn tile(f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> { crate::jpeg(&RgbImage::from_fn(256, 256, |x, y| Rgb(f(x, y))), 80).unwrap() }
    // a made-up scene: a sky, a hill, and a house whose edges are this soft
    fn scene(soft: f32, along: f32) -> Vec<u8> {
        tile(move |x, y| {
            let (x, y) = (x as f32 + along, y as f32);
            let edge = |d: f32| (d / soft + 0.5).clamp(0.0, 1.0);
            let hill = edge(y - 150.0 - 30.0 * (x / 40.0).sin());
            let house = edge(x - 90.0) * edge(170.0 - x) * edge(y - 100.0) * edge(190.0 - y);
            // grass, which a blur wipes out
            let blade = (x * 2.1).sin() * (y * 1.7).sin() * 60.0 / soft;
            let of = |sky: f32, green: f32, wall: f32| { let g = sky + (green + blade - sky) * hill; (g + (wall - g) * house) as u8 };
            [of(120.0, 60.0, 190.0), of(170.0, 120.0, 80.0), of(220.0, 50.0, 60.0)]
        })
    }

    #[test]
    fn a_sharp_photo_is_told_from_a_blurred_one() {
        use commonty_photos_core::memories::BLURRED;
        let (sharp, blurred) = (seen(&scene(1.0, 0.0)).unwrap(), seen(&scene(60.0, 0.0)).unwrap());
        assert!(sharp.sharp > BLURRED * 4.0 && blurred.sharp < BLURRED / 4.0, "{} {}", sharp.sharp, blurred.sharp);
        assert!(seen(b"no picture").is_none());
        assert_eq!(sharp.eyes, None);
    }

    #[test]
    fn two_of_one_scene_are_alike_and_two_scenes_are_not() {
        let apart = |a: &[u8], b: &[u8]| (seen(a).unwrap().hash ^ seen(b).unwrap().hash).count_ones();
        let one = scene(1.0, 0.0);
        assert!(apart(&one, &scene(1.0, 3.0)) <= 8, "{}", apart(&one, &scene(1.0, 3.0)));
        let other = tile(|x, y| if (x / 32 + y / 32) % 2 == 0 { [200, 30, 30] } else { [20, 20, 80] });
        assert!(apart(&one, &other) > 16, "{}", apart(&one, &other));
    }

    #[test]
    fn a_receipt_is_a_paper_and_snow_a_dark_page_or_a_scene_is_none() {
        // lines of short strokes, as words are
        let words = |x: u32, y: u32| (20..236).contains(&x) && y % 14 < 6 && (x / 4 + y / 14).is_multiple_of(2) && x % 40 > 6;
        for ground in [240, 150] {
            assert!(seen(&tile(|x, y| if words(x, y) { [30; 3] } else { [ground, ground, ground - 12] })).unwrap().paper, "{ground}");
        }
        assert!(!seen(&tile(|_, y| if y > 200 { [90, 90, 100] } else { [235, 238, 245] })).unwrap().paper, "snow");
        assert!(!seen(&tile(|x, y| if words(x, y) { [230, 180, 60] } else { [20, 20, 30] })).unwrap().paper, "lights at night");
        assert!(!seen(&scene(1.0, 0.0)).unwrap().paper);
    }
}
