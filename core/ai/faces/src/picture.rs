//! A picture, and parts of it cut out at any turn and size

/// Red, green and blue, a byte each, row after row
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    w: usize,
    h: usize,
    rgb: &'a [u8],
}

/// The longest side taken: what the library keeps for the screen is smaller
pub const MOST_SIDE: usize = 8192;

impl<'a> Picture<'a> {
    pub fn new(w: usize, h: usize, rgb: &'a [u8]) -> Result<Picture<'a>, String> {
        if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE || rgb.len() != w * h * 3 {
            return Err("not a picture".into());
        }
        Ok(Picture { w, h, rgb })
    }
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }
}

/// The picture at its size and at each half of it, so that a part made much
/// smaller is the mean of what it shows and not a few of its points
pub(crate) struct Halves {
    levels: Vec<(usize, usize, Vec<u8>)>,
}

/// From a place in the part to one in the picture
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Map {
    pub a: f32,
    pub b: f32,
    pub x: f32,
    pub y: f32,
}

impl Map {
    /// turned by `turn` and `scale` times as large, the part's own middle `mid` on (x, y)
    pub fn about(x: f32, y: f32, scale: f32, turn: f32, mid: f32) -> Map {
        let (a, b) = (scale * turn.cos(), scale * turn.sin());
        Map { a, b, x: x - a * mid + b * mid, y: y - b * mid - a * mid }
    }
    pub fn of(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.a * x - self.b * y + self.x, self.b * x + self.a * y + self.y)
    }
}

impl Halves {
    pub fn of(p: &Picture) -> Halves {
        let mut levels = vec![(p.w, p.h, p.rgb.to_vec())];
        while let Some((w, h, from)) = levels.last().filter(|l| l.0.min(l.1) >= 64) {
            let (nw, nh) = (w / 2, h / 2);
            let mut to = Vec::with_capacity(nw * nh * 3);
            for y in 0..nh {
                let (up, low) = (&from[y * 2 * w * 3..][..w * 3], &from[(y * 2 + 1) * w * 3..][..w * 3]);
                for (u, l) in up.as_chunks::<6>().0.iter().zip(low.as_chunks::<6>().0) {
                    for c in 0..3 {
                        to.push(((u16::from(u[c]) + u16::from(u[c + 3]) + u16::from(l[c]) + u16::from(l[c + 3]) + 2) / 4) as u8);
                    }
                }
            }
            levels.push((nw, nh, to));
        }
        Halves { levels }
    }

    /// A part of `w` by `h`, each number of it `f`'s: channel, place, value. Black beyond the picture's edge
    pub fn cut(&self, map: Map, w: usize, h: usize, mut f: impl FnMut(usize, usize, f32)) {
        let scale = map.a.hypot(map.b);
        let level = (scale.max(1.0).log2() as usize).min(self.levels.len() - 1);
        let (lw, lh, rgb) = &self.levels[level];
        let (lw, lh, small) = (*lw as i64, *lh as i64, 1.0 / (1u32 << level) as f32);
        let at = |x: i64, y: i64, c: usize| if x < 0 || y < 0 || x >= lw || y >= lh { 0.0 } else { f32::from(rgb[((y * lw + x) * 3) as usize + c]) };
        for j in 0..h {
            for i in 0..w {
                let (x, y) = map.of((i as f32 + 0.5, j as f32 + 0.5));
                let (x, y) = (x * small - 0.5, y * small - 0.5);
                let (fx, fy) = (x.floor(), y.floor());
                let (dx, dy, x, y) = (x - fx, y - fy, fx as i64, fy as i64);
                for c in 0..3 {
                    let up = at(x, y, c) * (1.0 - dx) + at(x + 1, y, c) * dx;
                    let low = at(x, y + 1, c) * (1.0 - dx) + at(x + 1, y + 1, c) * dx;
                    f(c, j * w + i, up * (1.0 - dy) + low * dy);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_where_it_is_asked_for_and_black_beyond_the_edge() {
        let (w, h) = (256, 128);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 9]).collect();
        let p = Halves::of(&Picture::new(w, h, &rgb).unwrap());
        let cut = |map, n: usize| {
            let mut out = vec![[0.0f32; 3]; n * n];
            p.cut(map, n, n, |c, i, v| out[i][c] = v);
            out
        };
        // the same size, around (100, 60)
        let c = cut(Map::about(100.0, 60.0, 1.0, 0.0, 8.0), 16);
        assert_eq!(c[0], [92.0, 52.0, 9.0]);
        assert_eq!(c[16 * 16 - 1], [107.0, 67.0, 9.0]);
        // four times smaller: a mean, and still in its place
        let c = cut(Map::about(128.0, 64.0, 4.0, 0.0, 8.0), 16);
        assert!((c[8 * 16 + 8][0] - 129.5).abs() < 1.0 && (c[8 * 16 + 8][1] - 65.5).abs() < 1.0, "{:?}", c[8 * 16 + 8]);
        // a quarter turn: along the part is down the picture
        let c = cut(Map::about(100.0, 60.0, 1.0, std::f32::consts::FRAC_PI_2, 8.0), 16);
        assert!((c[15][1] - 67.0).abs() < 0.01 && (c[0][1] - 52.0).abs() < 0.01);
        assert_eq!(cut(Map::about(-50.0, -50.0, 1.0, 0.0, 8.0), 16)[0], [0.0; 3]);
        assert!(Picture::new(4, 4, &rgb).is_err() && Picture::new(0, 0, &[]).is_err());
    }
}
