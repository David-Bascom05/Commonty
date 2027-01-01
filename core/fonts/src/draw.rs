//! Laid words filled, with what goes round and under them: an outline, a
//! shadow, a ground. The same pixels for the screen and for the file.
use crate::lay::{Laid, Step};
use ab_glyph_rasterizer::{point, Point, Rasterizer};

/// The most pixels one piece of words may take
const MOST: usize = 120_000_000;

/// What words are painted with; lengths in pixels, colours red, green, blue, opacity
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ink {
    pub color: [u8; 4],
    /// its colour, how far it reaches out of the letters
    pub outline: Option<([u8; 4], f32)>,
    /// its colour, how far right and down, how soft
    pub shadow: Option<([u8; 4], f32, f32, f32)>,
    /// its colour, how far past the words, how round its corners
    pub ground: Option<([u8; 4], f32, f32)>,
}

/// A picture with see-through parts, where its top left is from the middle of
/// the words' box
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// red, green, blue, opacity
    pub rgba: Vec<u8>,
}

/// How covered each pixel of a picture `w` by `h` is by the shape `steps` go round
pub fn fill(steps: &[Step], w: usize, h: usize) -> Vec<f32> {
    let mut r = Rasterizer::new(w, h);
    let (mut at, mut start) = (point(0.0, 0.0), point(0.0, 0.0));
    let close = |r: &mut Rasterizer, at: Point, start: Point| if at != start { r.draw_line(at, start) };
    for s in steps {
        match *s {
            Step::To(x, y) => { close(&mut r, at, start); start = point(x, y); at = start; }
            Step::Line(x, y) => { let p = point(x, y); r.draw_line(at, p); at = p; }
            Step::Quad(a, b, x, y) => { let p = point(x, y); r.draw_quad(at, point(a, b), p); at = p; }
            Step::Cubic(a, b, c, d, x, y) => { let p = point(x, y); r.draw_cubic(at, point(a, b), point(c, d), p); at = p; }
            Step::Close => { close(&mut r, at, start); at = start; }
        }
    }
    close(&mut r, at, start);
    let mut out = vec![0.0; w * h];
    r.for_each_pixel(|i, v| if let Some(o) = out.get_mut(i) { *o = v.clamp(0.0, 1.0); });
    out
}

// a box with round corners, as steps
fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Step> {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let k = r * 0.447_715_25; // a quarter circle as a cubic
    vec![
        Step::To(x + r, y), Step::Line(x + w - r, y), Step::Cubic(x + w - k, y, x + w, y + k, x + w, y + r),
        Step::Line(x + w, y + h - r), Step::Cubic(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h),
        Step::Line(x + r, y + h), Step::Cubic(x + k, y + h, x, y + h - k, x, y + h - r),
        Step::Line(x, y + r), Step::Cubic(x, y + k, x + k, y, x + r, y), Step::Close,
    ]
}

/// How covered each pixel within `r` of what `cover` covers is: the square of
/// the distance to the nearest covered pixel, by rows then columns
/// (Felzenszwalb and Huttenlocher, Distance Transforms of Sampled Functions)
pub fn grown(cover: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    const FAR: f32 = 1e12;
    // (less than a shade is the sums' own error, not ink)
    let mut d: Vec<f32> = cover.iter().map(|&c| if c > 0.004 { let e = 1.0 - c; e * e } else { FAR }).collect();
    let most = w.max(h);
    let (mut f, mut v, mut z) = (vec![0.0f32; most], vec![0usize; most], vec![0.0f32; most + 1]);
    let mut line = |d: &mut [f32], from: usize, step: usize, n: usize| {
        for (i, f) in f[..n].iter_mut().enumerate() { *f = d[from + i * step]; }
        let mut k = 0;
        (v[0], z[0], z[1]) = (0, -FAR, FAR);
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= z[k] && k > 0 { k -= 1; continue; }
                if s > z[k] { k += 1; }
                (v[k], z[k], z[k + 1]) = (q, if k == 0 { -FAR } else { s }, FAR);
                break;
            }
        }
        k = 0;
        for q in 0..n {
            while z[k + 1] < q as f32 { k += 1; }
            let p = v[k];
            d[from + q * step] = (q.abs_diff(p) * q.abs_diff(p)) as f32 + f[p];
        }
    };
    for y in 0..h { line(&mut d, y * w, 1, w); }
    for x in 0..w { line(&mut d, x, w, h); }
    // a pixel half covered is half a pixel away: `r` reaches from the shape's edge
    d.iter().map(|d| (r + 1.0 - d.sqrt()).clamp(0.0, 1.0)).collect()
}

/// Softened by three passes of a box, near enough to a Gaussian of `sigma`
pub fn soft(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    let r = ((sigma * sigma * 4.0 + 1.0).sqrt() / 2.0 - 0.5).round() as usize;
    if r == 0 { return; }
    let mut was = vec![0.0f32; w.max(h)];
    let mut line = |a: &mut [f32], from: usize, step: usize, n: usize| {
        for (i, v) in was[..n].iter_mut().enumerate() { *v = a[from + i * step]; }
        let mut sum: f64 = was[..n.min(r)].iter().map(|v| f64::from(*v)).sum();
        for i in 0..n {
            if i + r < n { sum += f64::from(was[i + r]); }
            if i > r { sum -= f64::from(was[i - r - 1]); }
            a[from + i * step] = (sum / (2 * r + 1) as f64) as f32;
        }
    };
    for _ in 0..3 {
        for y in 0..h { line(a, y * w, 1, w); }
        for x in 0..w { line(a, x, w, h); }
    }
}

/// `laid` painted with `ink`, turned by `degrees` clockwise about its middle
pub fn draw(laid: &Laid, ink: &Ink, degrees: f32) -> Result<Drawn, String> {
    let ok = |v: f32| v.is_finite() && (0.0..=4096.0).contains(&v);
    let fine = ok(ink.outline.map_or(0.0, |o| o.1)) && ok(ink.shadow.map_or(0.0, |s| s.1.abs().max(s.2.abs()).max(s.3))) && ok(ink.ground.map_or(0.0, |g| g.1.max(g.2)));
    if !fine || !degrees.is_finite() { return Err("words with a bad style".into()); }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (mx, my) = (laid.width / 2.0, laid.height / 2.0);
    let turn = |x: f32, y: f32| ((x - mx) * cos - (y - my) * sin, (x - mx) * sin + (y - my) * cos);
    let words: Vec<Step> = laid.steps.iter().map(|s| s.map(turn)).collect();
    let ground: Vec<Step> = ink.ground.iter().flat_map(|(_, p, r)| round(-p, -p, laid.width + 2.0 * p, laid.height + 2.0 * p, *r)).map(|s| s.map(turn)).collect();
    // what all of it may reach
    let more = ink.outline.map_or(0.0, |o| o.1) + 2.0;
    let drop = ink.shadow.map_or(0.0, |s| s.1.hypot(s.2) + s.3 * 3.0);
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    let mut reach = |steps: &[Step], by: f32| for s in steps {
        let mut p = |x: f32, y: f32| { lo = (lo.0.min(x - by), lo.1.min(y - by)); hi = (hi.0.max(x + by), hi.1.max(y + by)); };
        match *s { Step::To(x, y) | Step::Line(x, y) => p(x, y), Step::Quad(a, b, x, y) => { p(a, b); p(x, y) } Step::Cubic(a, b, c, d, x, y) => { p(a, b); p(c, d); p(x, y) } Step::Close => {} }
    };
    reach(&words, more + drop);
    reach(&ground, 2.0);
    if lo.0 > hi.0 { return Ok(Drawn::default()); }
    let (left, top) = (lo.0.floor(), lo.1.floor());
    let (w, h) = ((hi.0.ceil() - left) as usize, (hi.1.ceil() - top) as usize);
    if !(hi.0 - lo.0).is_finite() || w.saturating_mul(h) > MOST { return Err("words too large to draw".into()); }
    let here = |steps: &[Step]| -> Vec<Step> { steps.iter().map(|s| s.map(|x, y| (x - left, y - top))).collect() };
    // straight colours under the last, each laid over what is there
    let mut out = vec![[0f32; 4]; w * h];
    let mut over = |cover: &[f32], c: [u8; 4]| for (o, a) in out.iter_mut().zip(cover) {
        let a = a * f32::from(c[3]) / 255.0;
        if a <= 0.0 { continue; }
        let whole = a + o[3] * (1.0 - a);
        for i in 0..3 { o[i] = (f32::from(c[i]) * a + o[i] * o[3] * (1.0 - a)) / whole; }
        o[3] = whole;
    };
    if let Some((c, _, _)) = ink.ground { over(&fill(&here(&ground), w, h), c); }
    let letters = fill(&here(&words), w, h);
    let thick = ink.outline.filter(|o| o.1 > 0.0).map(|(c, r)| (c, grown(&letters, w, h, r)));
    if let Some((c, x, y, blur)) = ink.shadow {
        // it turns with the words
        let (dx, dy) = ((x * cos - y * sin).round() as i64, (x * sin + y * cos).round() as i64);
        let of = thick.as_ref().map_or(&letters, |t| &t.1);
        let mut s = vec![0.0; w * h];
        for (i, v) in s.iter_mut().enumerate() {
            let (sx, sy) = ((i % w) as i64 - dx, (i / w) as i64 - dy);
            if sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64 { *v = of[sy as usize * w + sx as usize]; }
        }
        soft(&mut s, w, h, blur);
        over(&s, c);
    }
    if let Some((c, t)) = &thick { over(t, *c); }
    over(&letters, ink.color);
    let rgba = out.iter().flat_map(|o| [o[0].round() as u8, o[1].round() as u8, o[2].round() as u8, (o[3] * 255.0).round() as u8]).collect();
    Ok(Drawn { left: left as i32, top: top as i32, width: w as u32, height: h as u32, rgba })
}
