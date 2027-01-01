//! How much of each place is selected, 0 to 255, so an edge can be soft.
use crate::Why;
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_photos_core::recipe::Point;
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};
use std::io::{Read, Write};

/// The longest side of a mask; the render fits it to the photo's own pixels.
pub const MOST_SIDE: u32 = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    w: u32,
    h: u32,
    cover: Vec<u8>,
}

// as it is kept: each row as what changed from the one above, deflated
#[derive(Serialize, Deserialize)]
struct Kept { w: u32, h: u32, cover: String }

impl Serialize for Mask {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let w = self.w as usize;
        let rows: Vec<u8> = self.cover.iter().enumerate().map(|(i, &v)| if i < w { v } else { v.wrapping_sub(self.cover[i - w]) }).collect();
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        let packed = z.write_all(&rows).and_then(|()| z.finish()).map_err(serde::ser::Error::custom)?;
        Kept { w: self.w, h: self.h, cover: STANDARD.encode(packed) }.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Mask {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Mask, D::Error> {
        let k = Kept::deserialize(d)?;
        let mut m = Mask::none(k.w, k.h).map_err(D::Error::custom)?;
        let packed = STANDARD.decode(k.cover).map_err(D::Error::custom)?;
        // one byte more than it may be: a small text never unpacks to more
        let mut rows = Vec::new();
        ZlibDecoder::new(&packed[..]).take(m.cover.len() as u64 + 1).read_to_end(&mut rows).map_err(D::Error::custom)?;
        if rows.len() != m.cover.len() { return Err(D::Error::custom("a mask of another size")); }
        let w = m.w as usize;
        for i in w..rows.len() { rows[i] = rows[i].wrapping_add(rows[i - w]); }
        m.cover = rows;
        Ok(m)
    }
}

impl Mask {
    /// Nothing selected.
    pub fn none(w: u32, h: u32) -> Result<Mask, Why> { Mask::new(w, h, vec![0; if w <= MOST_SIDE && h <= MOST_SIDE { w as usize * h as usize } else { 0 }]) }

    pub fn new(w: u32, h: u32, cover: Vec<u8>) -> Result<Mask, Why> {
        if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE || cover.len() != w as usize * h as usize { return Err(Why::Bad("mask")); }
        Ok(Mask { w, h, cover })
    }

    pub fn size(&self) -> (u32, u32) { (self.w, self.h) }
    /// Row by row.
    pub fn cover(&self) -> &[u8] { &self.cover }
    pub fn is_empty(&self) -> bool { self.cover.iter().all(|&v| v < 128) }
    /// How much of the photo it is, 0 to 1.
    pub fn part(&self) -> f32 { self.cover.iter().map(|&v| f64::from(v)).sum::<f64>() as f32 / 255.0 / self.cover.len() as f32 }

    /// How much is selected at a place in fractions of the photo, 0 to 1,
    /// smooth between its own pixels: a render asks this at any size.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let axis = |v: f32, n: u32| {
            let v = (v * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
            (v as usize, (v as usize + 1).min(n as usize - 1), v.fract())
        };
        let ((x0, x1, fx), (y0, y1, fy)) = (axis(x, self.w), axis(y, self.h));
        let v = |x: usize, y: usize| f32::from(self.cover[y * self.w as usize + x]);
        let (top, foot) = (v(x0, y0) * (1.0 - fx) + v(x1, y0) * fx, v(x0, y1) * (1.0 - fx) + v(x1, y1) * fx);
        (top * (1.0 - fy) + foot * fy) / 255.0
    }

    /// Left, top, width and height of what is selected, in its own pixels.
    pub fn bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (y, row) in (0u32..).zip(self.cover.chunks_exact(self.w as usize)) {
            let Some(from) = row.iter().position(|&v| v >= 128) else { continue };
            let to = row.iter().rposition(|&v| v >= 128).unwrap_or(from);
            (x0, x1, y0, y1) = (x0.min(from as u32), x1.max(to as u32), y0.min(y), y);
        }
        (x0 <= x1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// What two have in common over what either has: 1 is the same.
    pub fn overlap(&self, other: &Mask) -> Result<f32, Why> {
        self.same(other)?;
        let (mut both, mut either) = (0u64, 0u64);
        for (&a, &b) in self.cover.iter().zip(&other.cover) { both += u64::from(a.min(b)); either += u64::from(a.max(b)); }
        Ok(if either == 0 { 1.0 } else { (both as f64 / either as f64) as f32 })
    }

    fn same(&self, other: &Mask) -> Result<(), Why> { if self.size() == other.size() { Ok(()) } else { Err(Why::Bad("mask's size")) } }

    pub fn add(&mut self, other: &Mask) -> Result<(), Why> {
        self.same(other)?;
        for (a, &b) in self.cover.iter_mut().zip(&other.cover) { *a = (*a).max(b); }
        Ok(())
    }
    pub fn take(&mut self, other: &Mask) -> Result<(), Why> {
        self.same(other)?;
        for (a, &b) in self.cover.iter_mut().zip(&other.cover) { *a = (*a).min(255 - b); }
        Ok(())
    }
    pub fn invert(&mut self) { for v in &mut self.cover { *v = 255 - *v; } }

    /// Larger by `by`, a fraction of the photo's width; smaller if below 0.
    pub fn grow(&mut self, by: f32) {
        let r = ((by.abs() * self.w as f32).round() as usize).min(self.w as usize);
        if r == 0 || !by.is_finite() { return; }
        // how far each pixel is from what is there, by two sweeps (Felzenszwalb
        // and Huttenlocher's exact distances are not needed for a few pixels)
        if by < 0.0 { self.invert(); }
        let (w, h) = (self.w as usize, self.h as usize);
        let mut far: Vec<f32> = self.cover.iter().map(|&v| if v >= 128 { 0.0 } else { f32::MAX }).collect();
        const SIDE: f32 = std::f32::consts::SQRT_2;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let mut d = far[i];
                if x > 0 { d = d.min(far[i - 1] + 1.0); }
                if y > 0 {
                    d = d.min(far[i - w] + 1.0);
                    if x > 0 { d = d.min(far[i - w - 1] + SIDE); }
                    if x + 1 < w { d = d.min(far[i - w + 1] + SIDE); }
                }
                far[i] = d;
            }
        }
        for y in (0..h).rev() {
            for x in (0..w).rev() {
                let i = y * w + x;
                let mut d = far[i];
                if x + 1 < w { d = d.min(far[i + 1] + 1.0); }
                if y + 1 < h {
                    d = d.min(far[i + w] + 1.0);
                    if x > 0 { d = d.min(far[i + w - 1] + SIDE); }
                    if x + 1 < w { d = d.min(far[i + w + 1] + SIDE); }
                }
                far[i] = d;
            }
        }
        for (v, d) in self.cover.iter_mut().zip(far) { *v = (*v).max(((r as f32 + 1.0 - d).clamp(0.0, 1.0) * 255.0) as u8); }
        if by < 0.0 { self.invert(); }
    }

    /// Its edge made softer, over `by` of the photo's width.
    pub fn soften(&mut self, by: f32) {
        let r = ((by * self.w as f32 / 2.0).round().max(0.0) as usize).min(self.w as usize);
        if r == 0 { return; }
        let plain: Vec<f32> = self.cover.iter().map(|&v| f32::from(v)).collect();
        // twice, so the edge has no corner in it
        let once = crate::edge::mean(&plain, self.w as usize, self.h as usize, r);
        self.cover = crate::edge::mean(&once, self.w as usize, self.h as usize, r).into_iter().map(|v| v.round() as u8).collect();
    }

    /// What a closed line goes round. Crossing itself, it selects all it rounds.
    pub fn outline(w: u32, h: u32, line: &[Point]) -> Result<Mask, Why> {
        let mut m = Mask::none(w, h)?;
        const ROWS: usize = 4; // in a pixel, so a slanted edge is smooth
        let at: Vec<(f32, f32)> = line.iter().map(|p| (p.x * w as f32, p.y * h as f32)).collect();
        let mut row = vec![0f32; w as usize];
        for y in 0..h as usize {
            row.fill(0.0);
            for s in 0..ROWS {
                let yy = y as f32 + (s as f32 + 0.5) / ROWS as f32;
                let mut cuts: Vec<(f32, i32)> = (0..at.len()).filter_map(|i| {
                    let (a, b) = (at[i], at[(i + 1) % at.len()]);
                    let way = if a.1 <= yy && b.1 > yy { 1 } else if b.1 <= yy && a.1 > yy { -1 } else { return None };
                    Some((a.0 + (yy - a.1) / (b.1 - a.1) * (b.0 - a.0), way))
                }).collect();
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut round = 0;
                for c in cuts.windows(2) {
                    round += c[0].1;
                    if round == 0 { continue; }
                    let (from, to) = (c[0].0.clamp(0.0, w as f32), c[1].0.clamp(0.0, w as f32));
                    for (x, v) in row.iter_mut().enumerate().take(to.ceil() as usize).skip(from as usize) {
                        *v += (to.min(x as f32 + 1.0) - from.max(x as f32)).max(0.0) / ROWS as f32;
                    }
                }
            }
            for (v, c) in m.cover[y * w as usize..].iter_mut().zip(&row) { *v = (c.min(1.0) * 255.0).round() as u8; }
        }
        Ok(m)
    }

    /// A stroke, `size` its width as a fraction of the photo's.
    pub fn stroke(w: u32, h: u32, line: &[Point], size: f32) -> Result<Mask, Why> {
        let mut m = Mask::none(w, h)?;
        let r = (size * w as f32 / 2.0).max(0.5);
        let at = |p: &Point| (p.x * w as f32, p.y * h as f32);
        let one = [line[0], line[0]];
        for s in if line.len() == 1 { &one[..] } else { line }.windows(2) {
            let (a, b) = (at(&s[0]), at(&s[1]));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = dx * dx + dy * dy;
            let span = |a: f32, b: f32, n: u32| ((a.min(b) - r - 1.0).max(0.0) as usize, ((a.max(b) + r + 2.0) as usize).min(n as usize));
            let ((x0, x1), (y0, y1)) = (span(a.0, b.0, w), span(a.1, b.1, h));
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                    let t = if long > 0.0 { ((px * dx + py * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
                    let d = ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt();
                    let v = &mut m.cover[y * w as usize + x];
                    *v = (*v).max(((r + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8);
                }
            }
        }
        Ok(m)
    }
}
