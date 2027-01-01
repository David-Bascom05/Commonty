//! Stickers: one of the sets that come with the app, drawn from shapes, or a
//! picture of the person's own, with an outline and a shadow if wanted.
use crate::{a_colour, own, set, words::Outline, Kept};
use commonty_fonts::{grown, soft, Drawn};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sticker {
    /// "set:heart", or the name of a kept picture, "own:<id>" or "pic:<hash>"
    pub of: String,
    /// its height for a width of 1, as it was when it was put there
    #[serde(default = "square")]
    pub tall: f32,
    /// round its shape, like one cut out of paper; its width is of the sticker's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
    /// what a later version keeps here
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}
fn square() -> f32 { 1.0 }

impl Sticker {
    pub fn check(&self) -> Result<(), String> {
        let named = match self.of.split_once(':') {
            Some(("set", n)) => set::shape(n).is_some(),
            Some(("own" | "pic", n)) => (8..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
            _ => false,
        };
        if !named { return Err(format!("no sticker is named {}", self.of.chars().take(40).collect::<String>())); }
        if !self.tall.is_finite() || !(0.01..=100.0).contains(&self.tall) { return Err("a sticker of no shape".into()); }
        if let Some(o) = &self.outline { a_colour(&o.color)?; if !(0.0..=0.3).contains(&o.width) { return Err("a sticker with a bad outline".into()); } }
        Ok(())
    }

    pub(crate) fn draw(&self, width: f32, turn: f32, kept: &dyn Kept) -> Result<Drawn, String> {
        if width < 1.0 { return Ok(Drawn::default()); }
        if width > 20_000.0 { return Err("a sticker too large to draw".into()); }
        let (w, h) = (width, width * self.tall);
        // turned about its middle, with room for what goes round it
        let out = self.outline.as_ref().map_or(0.0, |o| o.width * width);
        let (drop, blur) = if self.shadow { (width * 0.02, width * 0.025) } else { (0.0, 0.0) };
        let room = out + drop + blur * 3.0 + 2.0;
        let (sin, cos) = turn.to_radians().sin_cos();
        let (bw, bh) = (w * cos.abs() + h * sin.abs() + 2.0 * room, w * sin.abs() + h * cos.abs() + 2.0 * room);
        let (pw, ph) = (bw.ceil() as usize, bh.ceil() as usize);
        if pw.saturating_mul(ph) > 120_000_000 { return Err("a sticker too large to draw".into()); }
        let (cx, cy) = (pw as f32 / 2.0, ph as f32 / 2.0);
        let mut rgba: Vec<[f32; 4]> = vec![[0.0; 4]; pw * ph];
        if let Some(name) = self.of.strip_prefix("set:") {
            let s = set::shape(name).ok_or("no such sticker")?;
            s.paint(&mut rgba, pw, ph, |x, y| {
                let (x, y) = ((x - 0.5) * w, (y - 0.5) * h);
                (cx + x * cos - y * sin, cy + x * sin + y * cos)
            }, w);
        } else {
            let Some(bytes) = kept.sticker(&self.of) else { return Ok(Drawn::default()) };
            let img = own::check(&bytes)?;
            let img = shrunk(&img, w, h)?;
            let (iw, ih) = (img.width() as f32, img.height() as f32);
            let px = |x: i64, y: i64| -> [f32; 4] {
                if x < 0 || y < 0 || x >= iw as i64 || y >= ih as i64 { return [0.0; 4]; }
                let p = img.get_pixel(x as u32, y as u32).0;
                let a = f32::from(p[3]) / 255.0;
                [f32::from(p[0]) * a, f32::from(p[1]) * a, f32::from(p[2]) * a, a]
            };
            for (i, o) in rgba.iter_mut().enumerate() {
                let (dx, dy) = ((i % pw) as f32 + 0.5 - cx, (i / pw) as f32 + 0.5 - cy);
                let (x, y) = (((dx * cos + dy * sin) / w + 0.5) * iw - 0.5, ((-dx * sin + dy * cos) / h + 0.5) * ih - 0.5);
                if x < -1.0 || y < -1.0 || x > iw || y > ih { continue; }
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let (a, b, c, d) = (px(x0 as i64, y0 as i64), px(x0 as i64 + 1, y0 as i64), px(x0 as i64, y0 as i64 + 1), px(x0 as i64 + 1, y0 as i64 + 1));
                let m: [f32; 4] = std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy);
                if m[3] > 0.0 { *o = [m[0] / m[3], m[1] / m[3], m[2] / m[3], m[3]]; }
            }
        }
        let cover: Vec<f32> = rgba.iter().map(|p| p[3]).collect();
        let shape = match &self.outline { Some(o) if out > 0.0 => Some((a_colour(&o.color)?, grown(&cover, pw, ph, out))), _ => None };
        let mut under = vec![[0f32; 4]; pw * ph];
        if self.shadow {
            let of = shape.as_ref().map_or(&cover, |s| &s.1);
            let d = drop.round() as usize;
            let mut s = vec![0.0; pw * ph];
            for y in d..ph { s[y * pw..(y + 1) * pw].copy_from_slice(&of[(y - d) * pw..(y - d + 1) * pw]); }
            soft(&mut s, pw, ph, blur);
            for (u, a) in under.iter_mut().zip(&s) { *u = [0.0, 0.0, 0.0, a * 0.35]; }
        }
        if let Some((c, cover)) = &shape {
            for (u, a) in under.iter_mut().zip(cover) { *u = over(*u, [f32::from(c[0]), f32::from(c[1]), f32::from(c[2]), a * f32::from(c[3]) / 255.0]); }
        }
        let rgba = under.into_iter().zip(rgba).flat_map(|(u, p)| { let o = over(u, p); [o[0].round() as u8, o[1].round() as u8, o[2].round() as u8, (o[3] * 255.0).round() as u8] }).collect();
        Ok(Drawn { left: -(cx.floor() as i32), top: -(cy.floor() as i32), width: pw as u32, height: ph as u32, rgba })
    }
}

pub(crate) fn over(u: [f32; 4], p: [f32; 4]) -> [f32; 4] {
    let a = p[3] + u[3] * (1.0 - p[3]);
    if a <= 0.0 { return [0.0; 4]; }
    let c = |k: usize| (p[k] * p[3] + u[k] * u[3] * (1.0 - p[3])) / a;
    [c(0), c(1), c(2), a]
}

// a picture much larger than it is drawn is made smaller well first
fn shrunk(img: &image::RgbaImage, w: f32, h: f32) -> Result<image::RgbaImage, String> {
    let (tw, th) = ((w.ceil() as u32).max(1), (h.ceil() as u32).max(1));
    if img.width() <= tw || img.height() <= th { return Ok(img.clone()); }
    use fast_image_resize::{images::{Image, ImageRef}, PixelType, Resizer};
    let mut dst = Image::new(tw, th, PixelType::U8x4);
    Resizer::new().resize(&ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x4).map_err(|e| e.to_string())?, &mut dst, None).map_err(|e| e.to_string())?;
    image::RgbaImage::from_raw(tw, th, dst.into_vec()).ok_or_else(|| "resize".into())
}
