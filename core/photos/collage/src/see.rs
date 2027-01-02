//! What is seen in a photo's small picture, with sums alone: how clear and
//! colourful it is, its colour, where the eye goes. Faces are found by a
//! model, if there is one, and given beside it.
use fast_image_resize::{images::{Image, ImageRef}, PixelType, Resizer};
use image::RgbImage;

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// about 1: from 0.6 for a dull blurred one to 1.6
    pub score: f32,
    pub color: String,
    pub focus: (f32, f32),
}
impl Default for Seen { fn default() -> Self { Self { score: 1.0, color: "#808080".into(), focus: (0.5, 0.5) } } }

const SIDE: u32 = 96;

pub fn see(img: &RgbImage) -> Seen {
    let long = img.width().max(img.height());
    if long == 0 { return Seen::default(); }
    let by = f64::from(SIDE) / f64::from(long);
    let (w, h) = (((f64::from(img.width()) * by) as u32).max(8), ((f64::from(img.height()) * by) as u32).max(8));
    let mut small = Image::new(w, h, PixelType::U8x3);
    let Ok(from) = ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x3) else { return Seen::default() };
    if Resizer::new().resize(&from, &mut small, None).is_err() { return Seen::default(); }
    let (w, h) = (w as usize, h as usize);
    let px: Vec<[f32; 3]> = small.buffer().chunks_exact(3).map(|p| [p[0], p[1], p[2]].map(|v| f32::from(v) / 255.0)).collect();
    let n = px.len() as f32;
    let mean = px.iter().fold([0.0f32; 3], |m, p| [m[0] + p[0], m[1] + p[1], m[2] + p[2]]).map(|v| v / n);
    let light = |p: &[f32; 3]| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
    // how strong the edges are, and how far a place is from the picture's own colour
    let (mut edges, mut strong, mut sx, mut sy, mut all) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let (gx, gy) = (light(&px[i + 1]) - light(&px[i - 1]), light(&px[i + w]) - light(&px[i - w]));
            let g = gx.hypot(gy);
            edges += g;
            strong = strong.max(g);
            let far = (0..3).map(|k| (px[i][k] - mean[k]).powi(2)).sum::<f32>().sqrt();
            let (u, v) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
            let near = (-((u - 0.5).powi(2) + (v - 0.45).powi(2)) * 3.0).exp();
            let s = (far * (0.3 + 4.0 * g) * near).powi(2);
            (sx, sy, all) = (sx + u * s, sy + v * s, all + s);
        }
    }
    let edges = edges / n;
    let colourful = { let (mut a, mut b) = (0.0f32, 0.0f32); for p in &px { a += (p[0] - p[1]).abs(); b += (0.5 * (p[0] + p[1]) - p[2]).abs(); } (a + b) / n };
    let spread = (px.iter().map(|p| (light(p) - light(&mean)).powi(2)).sum::<f32>() / n).sqrt();
    let score = 0.6 + (edges * 4.0).min(0.35) + (colourful * 1.2).min(0.3) + (spread * 1.2).min(0.3) + if strong > 0.25 { 0.05 } else { 0.0 };
    let focus = if all > 1e-6 { (sx / all, sy / all) } else { (0.5, 0.5) };
    let c = mean.map(|v| (v * 255.0).round() as u8);
    Seen { score, color: format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]), focus }
}
