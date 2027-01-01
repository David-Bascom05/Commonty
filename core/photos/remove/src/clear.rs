//! A blurred photo made clearer (photos.md, Remove: the spec, Sharper), with
//! no model: how wide its edges are spread is measured, and the light that
//! was spread so is put back where it came from (Richardson 1972, Lucy 1974).
//!
//! Nothing is made up. No place gets lighter or darker than the photo already
//! is right beside it, and where there is no more than noise nothing changes:
//! a face the photo holds too little of stays as it is.
use commonty_photos_select::Picture;

type Px = [f32; 3];

/// Edges narrower than this many pixels are as clear as a picture's are.
const CLEAR: f32 = 0.8;
/// The widest that is put back, in pixels of the picture it is measured in:
/// beyond it what was there is lost.
const WIDEST: f32 = 6.0;
/// How often the light is put back; more brings out more noise than photo.
const TURNS: usize = 25;

fn rows(out: &mut [f32], w: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    let h = out.len() / w.max(1);
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let each = h.div_ceil(n).max(1);
    std::thread::scope(|s| for (i, part) in out.chunks_mut(each * w).enumerate() {
        let f = &f;
        s.spawn(move || for (y, row) in part.chunks_mut(w).enumerate() { f(i * each + y, row); });
    });
}

// spread as a point is through a soft lens, `s` pixels wide; past the edge it goes on as at the edge. `down` is room to
// work in
fn spread_to(out: &mut [f32], down: &mut [f32], v: &[f32], w: usize, s: f32) {
    let h = v.len() / w;
    let reach = (3.0 * s).ceil().max(1.0) as usize;
    let mut k: Vec<f32> = (0..=reach).map(|d| (-((d * d) as f32) / (2.0 * s * s)).exp()).collect();
    let all: f32 = 2.0 * k.iter().sum::<f32>() - k[0];
    for k in &mut k { *k /= all; }
    let k = &k;
    rows(down, w, |y, row| {
        for (o, v) in row.iter_mut().zip(&v[y * w..][..w]) { *o = v * k[0]; }
        for (d, k) in k.iter().enumerate().skip(1) {
            let (a, b) = (&v[y.saturating_sub(d) * w..][..w], &v[(y + d).min(h - 1) * w..][..w]);
            for ((o, a), b) in row.iter_mut().zip(a).zip(b) { *o += (a + b) * k; }
        }
    });
    let down = &*down;
    rows(out, w, |y, row| {
        let from = &down[y * w..][..w];
        let mut long = vec![from[0]; w + 2 * reach];
        long[reach..reach + w].copy_from_slice(from);
        long[reach + w..].fill(from[w - 1]);
        for (o, v) in row.iter_mut().zip(from) { *o = v * k[0]; }
        for (d, k) in k.iter().enumerate().skip(1) {
            for ((o, a), b) in row.iter_mut().zip(&long[reach - d..]).zip(&long[reach + d..]) { *o += (a + b) * k; }
        }
    });
}
fn spread(v: &[f32], w: usize, s: f32) -> Vec<f32> {
    let (mut out, mut down) = (vec![0.0; v.len()], vec![0.0; v.len()]);
    spread_to(&mut out, &mut down, v, w, s);
    out
}

// the least or the most within `r` pixels
fn within(v: &[f32], w: usize, r: usize, f: fn(f32, f32) -> f32) -> Vec<f32> {
    let h = v.len() / w;
    let mut a = vec![0.0; v.len()];
    rows(&mut a, w, |y, row| {
        row.copy_from_slice(&v[y * w..][..w]);
        for from in y.saturating_sub(r)..(y + r + 1).min(h) { for (o, v) in row.iter_mut().zip(&v[from * w..][..w]) { *o = f(*o, *v); } }
    });
    let mut out = vec![0.0; v.len()];
    rows(&mut out, w, |y, row| for (x, o) in row.iter_mut().enumerate() {
        *o = a[y * w + x.saturating_sub(r)..y * w + (x + r + 1).min(w)].iter().copied().reduce(f).unwrap_or(0.0);
    });
    out
}

fn light(c: &Px) -> f32 { (0.2627 * c[0] + 0.678 * c[1] + 0.0593 * c[2]).max(0.0) }

// how much each place differs from those beside it
fn steps(v: &[f32], w: usize) -> Vec<f32> {
    let h = v.len() / w;
    let mut out = vec![0.0; v.len()];
    rows(&mut out, w, |y, row| if y > 0 && y + 1 < h {
        for (x, o) in row.iter_mut().enumerate().take(w - 1).skip(1) { let i = y * w + x; *o = (v[i + 1] - v[i - 1]).hypot(v[i + w] - v[i - w]); }
    });
    out
}

/// How widely a photo's clearest edges are spread, in parts of its longer
/// side; none where they are as clear as they can be at this size.
pub fn blurred(p: &Picture) -> Option<f32> {
    let (w, h) = (p.w as usize, p.h as usize);
    if w < 16 || h < 16 { return None; }
    let l: Vec<f32> = p.rgb.iter().map(|c| light(c).sqrt()).collect();
    // an edge spread once more loses the less of its steepness the wider it was (after Zhuo and Sim, Defocus map
    // estimation from a single image, 2011)
    let more = 1.5f32;
    // (smoothed first, or noise would be taken for the clearest edges; what that adds is taken off again)
    let first = 1.5f32;
    let l = spread(&l, w, first);
    let (a, b) = (steps(&l, w), steps(&spread(&l, w, more), w));
    let mut sorted: Vec<f32> = a.iter().copied().filter(|v| *v > 0.02).collect();
    if sorted.len() < 50 { return None; }
    let at = sorted.len() * 9 / 10;
    let strong = *sorted.select_nth_unstable_by(at, f32::total_cmp).1;
    let mut wide: Vec<f32> = vec![];
    for y in 1..h - 1 { for x in 1..w - 1 {
        let i = y * w + x;
        // the middle of an edge, where it is steepest
        if a[i] < strong || !((a[i] >= a[i - 1] && a[i] >= a[i + 1]) || (a[i] >= a[i - w] && a[i] >= a[i + w])) { continue; }
        let r = a[i] / b[i].max(1e-6);
        wide.push(if r > 1.0 { more / (r * r - 1.0).sqrt() } else { 2.0 * WIDEST });
    } }
    if wide.is_empty() { return None; }
    // what is out of focus on purpose does not count: the clearer ones do
    let at = wide.len() / 4;
    let s = (*wide.select_nth_unstable_by(at, f32::total_cmp).1).powi(2) - first * first;
    let s = s.max(0.0).sqrt();
    (s > CLEAR).then(|| s.min(WIDEST) / w.max(h) as f32)
}

/// A picture made clearer, in linear light: `blur` is how widely its edges
/// are spread (`blurred`), `amount` how much of it is put back, 0 to 1.
pub fn clear(px: &mut [Px], w: u32, blur: f32, amount: f32) {
    let w = w as usize;
    if w == 0 || px.is_empty() { return; }
    let h = px.len() / w;
    let s = blur * w.max(h) as f32;
    // (nothing of it is to be seen at this size)
    if s.is_nan() || s < 0.4 || amount <= 0.0 || w < 3 || h < 3 { return; }
    const DARK: f32 = 1e-4;
    let was: Vec<f32> = px.iter().map(|c| light(c) + DARK).collect();
    // the noise: what a place differs by from the mean of those round it, where the photo is most even
    let soft = spread(&was, w, 1.0);
    let mut off: Vec<f32> = was.iter().zip(&soft).step_by(7).map(|(a, b)| (a - b).abs() / b.sqrt()).collect();
    let at = off.len() / 4;
    let noise = *off.select_nth_unstable_by(at, f32::total_cmp).1 * 3.0;
    let mut now = was.clone();
    let (mut seen, mut down, mut ratio) = (soft, vec![0.0; was.len()], vec![0.0; was.len()]);
    for _ in 0..TURNS {
        spread_to(&mut seen, &mut down, &now, w, s);
        rows(&mut ratio, w, |y, row| for ((o, a), b) in row.iter_mut().zip(&was[y * w..]).zip(&seen[y * w..]) { *o = a / b; });
        spread_to(&mut seen, &mut down, &ratio, w, s);
        rows(&mut now, w, |y, row| for (n, k) in row.iter_mut().zip(&seen[y * w..]) { *n *= k; });
    }
    // never beyond what is right beside it
    let r = (s * 1.5).ceil() as usize;
    let (least, most) = (within(&was, w, r, f32::min), within(&was, w, r, f32::max));
    for (i, c) in px.iter_mut().enumerate() {
        let to = now[i].clamp(least[i], most[i]);
        // (and the less, the nearer all there is beside it comes to noise)
        let there = (most[i] - least[i]) / was[i].sqrt();
        let sure = ((there - 3.0 * noise) / (6.0 * noise + 1e-4)).clamp(0.0, 1.0);
        let k = 1.0 + (to / was[i] - 1.0) * amount.min(1.0) * sure;
        for v in c { *v *= k; }
    }
}
