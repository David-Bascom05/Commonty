//! One thing taken out, as the edit keeps it: where it was, and for each place
//! of it from where in the same photo it is filled. No pixel is kept, so it is
//! small, every device draws the same, and a preview and an export of another
//! size agree.
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_photos_select::{Mask, Picture, Why, MOST_SIDE};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};
use std::io::{Read, Write};

/// The most places one keeps; a larger thing keeps one for several pixels.
const MOST_CELLS: u32 = 24_000;
// how many cells round one it looks at for a place to copy from
const ROUND: i32 = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Gone {
    // the picture it was worked out on
    of: (u32, u32),
    // the box it is in there: left, top, width, height
    at: (u32, u32, u32, u32),
    // how much of each pixel in the box goes
    cover: Vec<u8>,
    // a cell is so many pixels each way
    step: u32,
    // for each cell how far off it is filled from; `NONE` where nothing goes
    from: Vec<(i16, i16)>,
}
const NONE: (i16, i16) = (i16::MIN, i16::MIN);

#[derive(Serialize, Deserialize)]
struct Kept { of: (u32, u32), at: (u32, u32, u32, u32), cover: String, step: u32, from: String }

fn pack(bytes: &[u8]) -> std::io::Result<String> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
    z.write_all(bytes)?;
    Ok(STANDARD.encode(z.finish()?))
}
// exactly `n` bytes, and never unpacked to more
fn unpack(s: &str, n: usize) -> Option<Vec<u8>> {
    let packed = STANDARD.decode(s).ok()?;
    let mut out = Vec::new();
    ZlibDecoder::new(&packed[..]).take(n as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() == n).then_some(out)
}

impl Serialize for Gone {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let w = self.at.2 as usize;
        let cover: Vec<u8> = self.cover.iter().enumerate().map(|(i, &v)| if i < w { v } else { v.wrapping_sub(self.cover[i - w]) }).collect();
        // what changed from the cell before, each byte of the numbers by itself: most of it is nothing
        let mut from = vec![0u8; self.from.len() * 4];
        let (n, mut was) = (self.from.len(), (0i16, 0i16));
        for (i, &(x, y)) in self.from.iter().enumerate() {
            let ([a, b], [c, d]) = (x.wrapping_sub(was.0).to_le_bytes(), y.wrapping_sub(was.1).to_le_bytes());
            (from[i], from[n + i], from[2 * n + i], from[3 * n + i]) = (a, b, c, d);
            was = (x, y);
        }
        let pack = |b: &[u8]| pack(b).map_err(serde::ser::Error::custom);
        Kept { of: self.of, at: self.at, cover: pack(&cover)?, step: self.step, from: pack(&from)? }.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Gone {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Gone, D::Error> {
        let k = Kept::deserialize(d)?;
        let ((ow, oh), (x, y, w, h)) = (k.of, k.at);
        let within = |at: u32, n: u32, all: u32| n > 0 && at.checked_add(n).is_some_and(|e| e <= all);
        if ow > MOST_SIDE || oh > MOST_SIDE || !within(x, w, ow) || !within(y, h, oh) || k.step == 0 || k.step > MOST_SIDE { return Err(D::Error::custom("a bad place")); }
        let cells = w.div_ceil(k.step) * h.div_ceil(k.step);
        if cells > MOST_CELLS { return Err(D::Error::custom("too much of it")); }
        let bad = || D::Error::custom("something taken out that does not read");
        let mut cover = unpack(&k.cover, w as usize * h as usize).ok_or_else(bad)?;
        for i in w as usize..cover.len() { cover[i] = cover[i].wrapping_add(cover[i - w as usize]); }
        let n = cells as usize;
        let b = unpack(&k.from, n * 4).ok_or_else(bad)?;
        let mut was = (0i16, 0i16);
        let from = (0..n).map(|i| {
            was = (was.0.wrapping_add(i16::from_le_bytes([b[i], b[n + i]])), was.1.wrapping_add(i16::from_le_bytes([b[2 * n + i], b[3 * n + i]])));
            was
        }).collect();
        Ok(Gone { of: k.of, at: k.at, cover, step: k.step, from })
    }
}

impl Gone {
    // `from`: for each pixel of the box how far off it is filled from, where it goes at all
    pub(crate) fn new(mask: &Mask, at: (u32, u32, u32, u32), from: impl Fn(u32, u32) -> Option<(i32, i32)>) -> Gone {
        let (x, y, w, h) = at;
        let of = mask.size();
        let cover = (0..w * h).map(|i| mask.cover()[((y + i / w) * of.0 + x + i % w) as usize]).collect();
        let step = (1..).find(|s| w.div_ceil(*s) * h.div_ceil(*s) <= MOST_CELLS).unwrap_or(MOST_SIDE);
        let across = w.div_ceil(step);
        let from = (0..across * h.div_ceil(step)).map(|i| {
            // the pixel of the cell nearest its middle that goes
            let (cx, cy) = (i % across * step, i / across * step);
            (0..step * step).filter_map(|k| {
                let (px, py) = (cx + k % step, cy + k / step);
                let near = (2 * (k % step) + 1).abs_diff(step).pow(2) + (2 * (k / step) + 1).abs_diff(step).pow(2);
                if px >= w || py >= h { return None; }
                from(x + px, y + py).map(|f| (near, f))
            }).min().map_or(NONE, |(_, (dx, dy))| (dx as i16, dy as i16))
        }).collect();
        Gone { of, at, cover, step, from }
    }

    /// The box it is in, in fractions of the photo.
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let (w, h) = (self.of.0 as f32, self.of.1 as f32);
        (self.at.0 as f32 / w, self.at.1 as f32 / h, self.at.2 as f32 / w, self.at.3 as f32 / h)
    }

    // how much of a place of the picture it was worked out on goes, 0 to 255
    fn cover(&self, x: f32, y: f32) -> f32 {
        let (bx, by, w, h) = (self.at.0 as i32, self.at.1 as i32, self.at.2 as i32, self.at.3 as i32);
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let v = |px: i32, py: i32| {
            // the picture's edge goes on past it
            let (px, py) = (px.clamp(0, self.of.0 as i32 - 1) - bx, py.clamp(0, self.of.1 as i32 - 1) - by);
            if px < 0 || py < 0 || px >= w || py >= h { 0.0 } else { f32::from(self.cover[(py * w + px) as usize]) }
        };
        (v(x0, y0) * (1.0 - fx) + v(x0 + 1, y0) * fx) * (1.0 - fy) + (v(x0, y0 + 1) * (1.0 - fx) + v(x0 + 1, y0 + 1) * fx) * fy
    }

    /// Takes it out of a picture of the photo, `w` wide, of any size. What is
    /// outside it does not change.
    pub fn draw(&self, px: &mut [[f32; 3]], w: u32) {
        let w = w as usize;
        if w == 0 || px.len() < w { return; }
        let h = px.len() / w;
        // one of this picture's pixels in the one it was worked out on
        let (kx, ky) = (self.of.0 as f32 / w as f32, self.of.1 as f32 / h as f32);
        let (x0, y0) = ((((self.at.0 as f32 - 1.0) / kx).max(0.0)) as usize, (((self.at.1 as f32 - 1.0) / ky).max(0.0)) as usize);
        let x1 = ((((self.at.0 + self.at.2 + 1) as f32) / kx).ceil() as usize).min(w);
        let y1 = ((((self.at.1 + self.at.3 + 1) as f32) / ky).ceil() as usize).min(h);
        if x0 >= x1 || y0 >= y1 { return; }
        let (across, down) = (self.at.2.div_ceil(self.step) as i32, self.at.3.div_ceil(self.step) as i32);
        let was: &[[f32; 3]] = px;
        // a colour between pixels; a picture smaller than the one it was worked out on is smooth already
        let colour = |x: f32, y: f32| -> [f32; 3] {
            let axis = |v: f32, n: usize| { let v = (v - 0.5).clamp(0.0, (n - 1) as f32); (v as usize, (v as usize + 1).min(n - 1), v.fract()) };
            let ((a, b, fx), (c, d, fy)) = (axis(x, w), axis(y, h));
            let (p, q, r, s) = (was[c * w + a], was[c * w + b], was[d * w + a], was[d * w + b]);
            std::array::from_fn(|i| (p[i] * (1.0 - fx) + q[i] * fx) * (1.0 - fy) + (r[i] * (1.0 - fx) + s[i] * fx) * fy)
        };
        let filled = |x: f32, y: f32| -> Option<[f32; 3]> {
            // which cells it lies between
            let (cx, cy) = ((x - self.at.0 as f32) / self.step as f32 - 0.5, (y - self.at.1 as f32) / self.step as f32 - 0.5);
            let (ix, iy) = (cx.floor() as i32, cy.floor() as i32);
            let (fx, fy) = (cx - ix as f32, cy - iy as f32);
            // from there, unless that is outside the photo or goes itself
            let from = |i: i32, j: i32| {
                if i < 0 || j < 0 || i >= across || j >= down { return None; }
                let f = self.from[(j * across + i) as usize];
                if f == NONE { return None; }
                let (sx, sy) = (x + f32::from(f.0), y + f32::from(f.1));
                let there = sx >= 0.0 && sy >= 0.0 && sx <= self.of.0 as f32 && sy <= self.of.1 as f32 && self.cover(sx, sy) < 1.0;
                there.then(|| colour(sx / kx, sy / ky))
            };
            let (mut c, mut n) = ([0f32; 3], 0f32);
            for (i, j, k) in [(ix, iy, (1.0 - fx) * (1.0 - fy)), (ix + 1, iy, fx * (1.0 - fy)), (ix, iy + 1, (1.0 - fx) * fy), (ix + 1, iy + 1, fx * fy)] {
                if k < 1e-3 { continue; }
                if let Some(p) = from(i, j) { for q in 0..3 { c[q] += p[q] * k; } n += k; }
            }
            if n > 0.0 { return Some(c.map(|v| v / n)); }
            (1..=ROUND).find_map(|r| (-r..=r).flat_map(|j| (-r..=r).map(move |i| (i, j))).filter(|(i, j)| i.abs().max(j.abs()) == r).find_map(|(i, j)| from(ix + i, iy + j)))
        };
        let mut made = Vec::new();
        for y in y0..y1 { for x in x0..x1 {
            let (sx, sy) = ((x as f32 + 0.5) * kx, (y as f32 + 0.5) * ky);
            // where the thing is there in part (hair, a blurred edge) all of it
            // goes; only the last trace of it runs over into the photo
            let k = (self.cover(sx, sy) / 32.0).min(1.0);
            if k <= 0.0 { continue; }
            if let Some(c) = filled(sx, sy) { let i = y * w + x; made.push((i, std::array::from_fn(|q| was[i][q] * (1.0 - k) + c[q] * k))); }
        } }
        for (i, c) in made { px[i] = c; }
    }

    /// The same of a picture to select in or take more out of.
    pub fn drawn(&self, p: &Picture) -> Picture {
        let mut out = p.clone();
        self.draw(&mut out.rgb, p.w);
        out
    }
}

/// Whether there is anything to fill a place from is the finder's to say; this
/// is a mask that fits the picture.
pub(crate) fn fits(p: &Picture, m: &Mask) -> Result<(), Why> { if m.size() == (p.w, p.h) { Ok(()) } else { Err(Why::Bad("mask's size")) } }
