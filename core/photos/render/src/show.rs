//! The pictures of a memory's video (photos.md, Memories): each photo whole,
//! on a dark ground of its own colour, coming slowly nearer, and each going
//! over into the next. Plain sums on bytes: the same on every computer.
use crate::{decode, resize};
use image::RgbImage;

/// One photo drawn for a video of this size, a little larger than it, as it
/// comes nearer.
pub struct Slide { big: RgbImage }

// how much nearer a photo is at its end than at its start
const NEARER: f32 = 0.05;

/// A photo, upright as the library's pictures are, fitted into `wide` x `high`.
pub fn slide(picture: &[u8], wide: u32, high: u32) -> Result<Slide, String> {
    let img = decode(picture)?.into_rgb8();
    let (bw, bh) = ((wide as f32 * (1.0 + NEARER)).ceil() as u32, (high as f32 * (1.0 + NEARER)).ceil() as u32);
    let by = (f64::from(bw) / f64::from(img.width())).min(f64::from(bh) / f64::from(img.height()));
    let side = |n: u32, most: u32| ((f64::from(n) * by).round() as u32).clamp(1, most);
    let small = resize(&img, side(img.width(), bw), side(img.height(), bh), None)?;
    // the ground: the photo's own colour, nearly black
    let mean = resize(&img, 1, 1, None)?.get_pixel(0, 0).0.map(|c| c / 6);
    let mut big = RgbImage::from_pixel(bw, bh, image::Rgb(mean));
    image::imageops::replace(&mut big, &small, i64::from((bw - small.width()) / 2), i64::from((bh - small.height()) / 2));
    Ok(Slide { big })
}

// the photo at `t` (0 its start, 1 its end), drawn over `to` by `part` (1: whole)
fn draw(s: &Slide, t: f32, part: f32, wide: u32, high: u32, to: &mut [u8]) {
    let (bw, bh) = (s.big.width() as f32, s.big.height() as f32);
    // what is seen of it: all at its start, less at its end
    let scale = (bw / wide as f32).min(bh / high as f32) / (1.0 + NEARER * t.clamp(0.0, 1.0));
    let (left, top) = ((bw - wide as f32 * scale) / 2.0, (bh - high as f32 * scale) / 2.0);
    let (src, row) = (s.big.as_raw(), s.big.width() as usize * 3);
    let part = (part.clamp(0.0, 1.0) * 256.0) as u32;
    let across: Vec<(usize, u32)> = (0..wide).map(|x| at(left + (x as f32 + 0.5) * scale - 0.5, s.big.width())).collect();
    let lines = std::thread::available_parallelism().map_or(1, usize::from).clamp(1, 8);
    let share = (high as usize).div_ceil(lines);
    std::thread::scope(|all| for (n, some) in to.chunks_mut(share * wide as usize * 3).enumerate() {
        let across = &across;
        all.spawn(move || for (y, line) in some.chunks_mut(wide as usize * 3).enumerate() {
            let (y0, fy) = at(top + ((n * share + y) as f32 + 0.5) * scale - 0.5, s.big.height());
            let (a, b) = (&src[y0 * row..][..row], &src[(y0 + 1) * row..][..row]);
            for (out, &(x0, fx)) in line.chunks_exact_mut(3).zip(across) {
                for (c, out) in out.iter_mut().enumerate() {
                    let i = x0 * 3 + c;
                    let up = u32::from(a[i]) * (256 - fx) + u32::from(a[i + 3]) * fx;
                    let down = u32::from(b[i]) * (256 - fx) + u32::from(b[i + 3]) * fx;
                    let v = (up * (256 - fy) + down * fy + (1 << 15)) >> 16;
                    *out = ((u32::from(*out) * (256 - part) + v * part) >> 8) as u8;
                }
            }
        });
    });
}
// the pixel before a place, and how far past it in 256ths; the next one is there too
fn at(x: f32, size: u32) -> (usize, u32) {
    let x = x.clamp(0.0, size as f32 - 1.001);
    (x as usize, ((x - x.floor()) * 256.0) as u32)
}

/// One picture of the video: a photo at `t` of its time, and the next over it
/// by `part`, where it is coming.
pub fn frame(now: &Slide, t: f32, next: Option<(&Slide, f32, f32)>, wide: u32, high: u32) -> Vec<u8> {
    let mut out = vec![0; wide as usize * high as usize * 3];
    draw(now, t, 1.0, wide, high, &mut out);
    if let Some((s, t, part)) = next { draw(s, t, part, wide, high, &mut out); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: u32, h: u32, c: [u8; 3]) -> Vec<u8> { crate::jpeg(&RgbImage::from_pixel(w, h, image::Rgb(c)), 90).unwrap() }
    fn px(f: &[u8], x: usize, y: usize) -> [u8; 3] { f[(y * 160 + x) * 3..][..3].try_into().unwrap() }

    #[test]
    fn a_tall_photo_is_shown_whole_on_its_own_dark_ground_and_comes_nearer() {
        let s = slide(&photo(300, 600, [240, 60, 60]), 160, 90).unwrap();
        let (start, end) = (frame(&s, 0.0, None, 160, 90), frame(&s, 1.0, None, 160, 90));
        assert_eq!(start.len(), 160 * 90 * 3);
        assert!(px(&start, 80, 1)[0] > 200 && px(&start, 80, 88)[0] > 200, "top and bottom are there");
        let ground = px(&start, 2, 45);
        assert!(ground[0] > ground[1] && ground[0] < 60, "{ground:?}");
        let red = |f: &[u8]| (0..160).filter(|x| px(f, *x, 45)[0] > 200).count();
        assert!((44..=47).contains(&red(&start)) && red(&end) > red(&start), "{} {}", red(&start), red(&end));
    }

    #[test]
    fn one_goes_over_into_the_next() {
        let (a, b) = (slide(&photo(160, 90, [200, 0, 0]), 160, 90).unwrap(), slide(&photo(160, 90, [0, 0, 200]), 160, 90).unwrap());
        let mid = px(&frame(&a, 1.0, Some((&b, 0.0, 0.5)), 160, 90), 80, 45);
        assert!((90..=110).contains(&mid[0]) && (90..=110).contains(&mid[2]), "{mid:?}");
        let all = px(&frame(&a, 1.0, Some((&b, 0.0, 1.0)), 160, 90), 80, 45);
        assert!(all[0] < 5 && all[2] > 190, "{all:?}");
    }
}
