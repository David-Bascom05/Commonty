//! What is selected in a photo, cut out as a sticker (photos.md, Markup: the
//! spec): a picture with nothing round it, and with an outline if wanted. It
//! is cut from the photo as the editor shows it, without what was drawn on
//! it; what a cover or a blur hides is hidden in the sticker too.
use commonty_photos_core::recipe::{Mark, Recipe};
use commonty_photos_pieces::{colour, Kept};
use commonty_photos_select::Mask;
use image::{imageops, GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};

/// The longest side a cut-out is kept with.
pub const MOST_SIDE: u32 = 1400;
// an outline's width, of the longest side
const OUTLINE: f32 = 0.03;
/// Nothing of what is selected is in the picture as it is cropped.
pub const NOTHING: &str = "nothing is selected there";

/// A PNG of what `mask` has of the photo; `whole` and `kept` as for
/// `edited_with`. `outline`: its colour.
pub fn sticker(picture: &[u8], recipe: &Recipe, whole: Option<(u32, u32)>, mask: &Mask, outline: Option<&str>, kept: &dyn Kept) -> Result<Vec<u8>, String> {
    let line = outline.map(|c| colour(c).ok_or("no such colour")).transpose()?;
    // (a mark of a later version stays: whether it hides something is asked there)
    let seen = Recipe { markup: recipe.markup.iter().filter(|m| match m.plain() { Mark::Blur { .. } | Mark::Newer { .. } => true, Mark::Put(p) => p.hides(), _ => false }).cloned().collect(), ..recipe.clone() };
    let img = crate::edit::drawn_with(picture, &seen, whole, kept)?;
    let cover = carried(mask, recipe)?;
    let (img, cover) = cropped(&img, &cover).ok_or(NOTHING)?;
    let cut = cut(&img, &cover, line.map(|c| (c, (OUTLINE * img.width().max(img.height()) as f32).max(1.0))));
    let mut out = std::io::Cursor::new(Vec::new());
    cut.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

// the mask put through what moves the photo's pixels, by the same code
fn carried(mask: &Mask, r: &Recipe) -> Result<GrayImage, String> {
    let (w, h) = mask.size();
    let grey = RgbImage::from_raw(w, h, mask.cover().iter().flat_map(|&v| [v; 3]).collect()).ok_or("a mask of another size")?;
    let out = crate::edit::framed(grey, r);
    Ok(GrayImage::from_fn(out.width(), out.height(), |x, y| Luma([out.get_pixel(x, y).0[0]])))
}

// what of the picture is selected and its cover, no larger than it has to be
fn cropped(img: &RgbImage, cover: &GrayImage) -> Option<(RgbImage, GrayImage)> {
    let on = || cover.enumerate_pixels().filter(|(_, _, p)| p.0[0] >= 128);
    let (x0, x1) = (on().map(|p| p.0).min()?, on().map(|p| p.0).max()?);
    let (y0, y1) = (on().map(|p| p.1).min()?, on().map(|p| p.1).max()?);
    // a soft edge goes a little further
    let (cw, ch) = cover.dimensions();
    let (x0, y0, x1, y1) = (x0.saturating_sub(3), y0.saturating_sub(3), (x1 + 4).min(cw), (y1 + 4).min(ch));
    let (kx, ky) = (img.width() as f32 / cw as f32, img.height() as f32 / ch as f32);
    let (x, y) = ((x0 as f32 * kx) as u32, (y0 as f32 * ky) as u32);
    let (w, h) = ((((x1 - x0) as f32 * kx) as u32).clamp(1, img.width() - x), (((y1 - y0) as f32 * ky) as u32).clamp(1, img.height() - y));
    let k = (MOST_SIDE as f32 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
    let part = imageops::crop_imm(img, x, y, w, h).to_image();
    let part = if k < 1.0 { imageops::resize(&part, tw, th, imageops::FilterType::Triangle) } else { part };
    let at = |x: u32, y: u32| {
        let (u, v) = ((x0 as f32 + (x as f32 + 0.5) / tw as f32 * (x1 - x0) as f32 - 0.5).max(0.0), (y0 as f32 + (y as f32 + 0.5) / th as f32 * (y1 - y0) as f32 - 0.5).max(0.0));
        let (i, j) = (u as u32, v as u32);
        let px = |x: u32, y: u32| f32::from(cover.get_pixel(x.min(cw - 1), y.min(ch - 1)).0[0]);
        let (fu, fv) = (u.fract(), v.fract());
        let v = (px(i, j) * (1.0 - fu) + px(i + 1, j) * fu) * (1.0 - fv) + (px(i, j + 1) * (1.0 - fu) + px(i + 1, j + 1) * fu) * fv;
        Luma([v.round() as u8])
    };
    Some((part, GrayImage::from_fn(tw, th, at)))
}

/// `img` where `cover` has it, with a line round it if there is one. At its
/// edge a pixel is part photo, part what was behind: that part is not taken
/// along.
pub fn cut(img: &RgbImage, cover: &GrayImage, line: Option<([u8; 4], f32)>) -> RgbaImage {
    let own = inner(img, cover);
    let Some((c, wide)) = line else {
        return RgbaImage::from_fn(img.width(), img.height(), |x, y| { let (p, a) = (own.get_pixel(x, y).0, cover.get_pixel(x, y).0[0]); Rgba([p[0], p[1], p[2], a]) });
    };
    let m = wide.ceil() as u32 + 1;
    let (w, h) = (img.width() + 2 * m, img.height() + 2 * m);
    let on = |x: u32, y: u32| if x >= m && y >= m && x - m < img.width() && y - m < img.height() { cover.get_pixel(x - m, y - m).0[0] } else { 0 };
    // (from where a soft edge ends, which else would lie over the line)
    let far = distances(w, h, &|x, y| on(x, y) >= 40);
    RgbaImage::from_fn(w, h, |x, y| {
        let a = f32::from(on(x, y)) / 255.0;
        let under = (wide + 0.5 - far[(y * w + x) as usize].sqrt()).clamp(0.0, 1.0) * f32::from(c[3]) / 255.0;
        let all = a + under * (1.0 - a);
        if all <= 0.0 { return Rgba([0; 4]); }
        let p = if a > 0.0 { own.get_pixel(x - m, y - m).0 } else { [0; 3] };
        let mix = |i: usize| ((f32::from(p[i]) * a + f32::from(c[i]) * under * (1.0 - a)) / all).round() as u8;
        Rgba([mix(0), mix(1), mix(2), (all * 255.0).round() as u8])
    })
}

// the colours of the thing itself, also where its edge is mixed with what is
// behind: there the nearest that are wholly its own, spread outwards
fn inner(img: &RgbImage, cover: &GrayImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    let mut known: Vec<bool> = cover.pixels().map(|p| p.0[0] >= 250).collect();
    let mut left: Vec<(u32, u32)> = cover.enumerate_pixels().filter(|(_, _, p)| p.0[0] > 0 && p.0[0] < 250).map(|(x, y, _)| (x, y)).collect();
    // as far as an edge is soft
    for _ in 0..24 {
        let mut got = Vec::new();
        left.retain(|&(x, y)| {
            let (mut sum, mut n) = ([0u32; 3], 0);
            for (nx, ny) in (y.saturating_sub(1)..=(y + 1).min(h - 1)).flat_map(|ny| (x.saturating_sub(1)..=(x + 1).min(w - 1)).map(move |nx| (nx, ny))) {
                if known[(ny * w + nx) as usize] { for (s, v) in sum.iter_mut().zip(out.get_pixel(nx, ny).0) { *s += u32::from(v); } n += 1; }
            }
            if n > 0 { got.push((x, y, sum.map(|s| (s / n) as u8))); }
            n == 0
        });
        if got.is_empty() { break; }
        for (x, y, c) in got { out.put_pixel(x, y, Rgb(c)); known[(y * w + x) as usize] = true; }
    }
    out
}

// how far each pixel is from the nearest that is `on`, squared, exactly
// (Felzenszwalb and Huttenlocher, 2012; written here from the paper)
fn distances(w: u32, h: u32, on: &dyn Fn(u32, u32) -> bool) -> Vec<f32> {
    const FAR: f32 = 1e12;
    fn line(f: &[f32], out: &mut [f32]) {
        let (mut v, mut z) = (vec![0usize; f.len()], vec![0f32; f.len() + 1]);
        let (mut k, sq) = (0usize, |x: usize| (x * x) as f32);
        (z[0], z[1]) = (f32::NEG_INFINITY, f32::INFINITY);
        for q in 1..f.len() {
            let meet = |p: usize| ((f[q] + sq(q)) - (f[p] + sq(p))) / (2 * (q - p)) as f32;
            let mut s = meet(v[k]);
            while s <= z[k] { k -= 1; s = meet(v[k]); }
            k += 1;
            (v[k], z[k], z[k + 1]) = (q, s, f32::INFINITY);
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f32 { k += 1; }
            *o = sq(q.abs_diff(v[k])) + f[v[k]];
        }
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut all: Vec<f32> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| if on(x, y) { 0.0 } else { FAR }).collect();
    let (mut col, mut out) = (vec![0f32; hu], vec![0f32; hu]);
    for x in 0..wu {
        for y in 0..hu { col[y] = all[y * wu + x]; }
        line(&col, &mut out);
        for y in 0..hu { all[y * wu + x] = out[y]; }
    }
    for row in all.chunks_exact_mut(wu) { let f = row.to_vec(); line(&f, row); }
    all
}
