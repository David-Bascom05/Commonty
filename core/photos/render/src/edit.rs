//! A photo as edited (photos.md, Editing): its recipe applied the way the
//! editor shows it, for an export. The tools first, on the photo as taken
//! (stages.rs). Then the editor's own order: flipped, then
//! turned and straightened (CSS `rotate(turns·90 + straighten) scaleX(flip)`),
//! then cropped; the four adjustments as CSS filters in their order
//! (brightness, contrast, saturate, sepia for warmth), then a filter's
//! steps, CSS filters too; then what is blurred;
//! then the rest of the markup drawn
//! in fractions of what that leaves, its line width a fraction of its width.
use commonty_photos_core::recipe::{Look, Mark, Point, Recipe};
use commonty_photos_pieces::{Bare, Kept};
use crate::stages::{self, Photo};
use image::{imageops, Rgb, RgbImage};

/// Something in the photo is hidden in a way only a newer version can draw.
pub const NEWER: &str = "this photo hides something in a way that needs a newer version of Commonty";

// a stroke's piece: from, to, in pixels
type Segment = ((f32, f32), (f32, f32));

/// A file's picture, whole and upright, or why this device does not draw it
pub fn source(original: &[u8]) -> Result<RgbImage, String> {
    let kind = commonty_photos_core::kept::sniff(original);
    let details = commonty_photos_core::exif::read(original);
    let source: &[u8] = match kind {
        commonty_photos_core::kept::Kind::Jpeg | commonty_photos_core::kept::Kind::Png
        | commonty_photos_core::kept::Kind::Webp | commonty_photos_core::kept::Kind::Gif => original,
        k if commonty_photos_core::raw::is_raw(k) => commonty_photos_core::raw::preview(original).ok_or("a raw file without a preview")?,
        _ => return Err("not a picture this device draws".into()),
    };
    let orientation = details.orientation.unwrap_or(1);
    Ok(crate::upright(crate::decode(source)?, orientation).into_rgb8())
}

/// The edited picture as a JPEG, or why it cannot be made here: a file this
/// device does not draw
pub fn edited(original: &[u8], recipe: &Recipe) -> Result<Vec<u8>, String> { edited_with(original, recipe, None, &Bare) }

/// The same of a smaller picture of the photo, whose original is `whole`.
pub fn edited_of(picture: &[u8], recipe: &Recipe, whole: (u32, u32)) -> Result<Vec<u8>, String> { edited_with(picture, recipe, Some(whole), &Bare) }

/// The same with what is `kept` on this device: the person's own stickers,
/// fonts that do not come with the app. Without them a photo that has such a
/// sticker is an error, never a picture that lacks it.
pub fn edited_with(original: &[u8], recipe: &Recipe, whole: Option<(u32, u32)>, kept: &dyn Kept) -> Result<Vec<u8>, String> {
    let img = drawn_with(original, recipe, whole, kept)?;
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 92)
        .encode(img.as_raw(), img.width() as u16, img.height() as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The same, its pixels: the one way an edit is drawn, for a file, the deep
/// zoom and a collage alike. `whole`: the original's size, where `original` is
/// a smaller picture of it.
pub fn drawn(original: &[u8], recipe: &Recipe, whole: Option<(u32, u32)>) -> Result<RgbImage, String> { drawn_with(original, recipe, whole, &Bare) }

/// The same with what is `kept` on this device (`edited_with`).
pub fn drawn_with(original: &[u8], recipe: &Recipe, whole: Option<(u32, u32)>, kept: &dyn Kept) -> Result<RgbImage, String> {
    recipe.check()?;
    if recipe.uncovers() { return Err(NEWER.into()); }
    drawn_on(source(original)?, recipe, whole, kept)
}

/// The same of pixels at hand: one picture of a film.
pub fn drawn_on(mut img: RgbImage, recipe: &Recipe, whole: Option<(u32, u32)>, kept: &dyn Kept) -> Result<RgbImage, String> {
    recipe.check()?;
    if recipe.uncovers() { return Err(NEWER.into()); }
    if stages::any(recipe) { img = Photo::of(&img, whole.unwrap_or(img.dimensions())).draw(recipe)?; }
    let mut img = framed(img, recipe);
    adjust(&mut img, recipe);
    let w = img.width() as f32;
    crate::put::cover(&mut img, recipe);
    // the photo is blurred, never the marks on it: under them all
    for m in &recipe.markup {
        if let Mark::Blur { rect, size } = m.plain() { blur(&mut img, (rect.x, rect.y, rect.w, rect.h), size * w); }
    }
    for m in &recipe.markup {
        match m { Mark::Put(p) => crate::put::draw(&mut img, p, kept)?, m => draw(&mut img, m, w)? }
    }
    Ok(img)
}

/// Flipped, turned, straightened and cropped as the edit says.
pub(crate) fn framed(mut img: RgbImage, recipe: &Recipe) -> RgbImage {
    if recipe.flip {
        imageops::flip_horizontal_in_place(&mut img);
    }
    for _ in 0..recipe.turns % 4 {
        img = imageops::rotate90(&img);
    }
    if recipe.straighten != 0.0 {
        img = straighten(&img, recipe.straighten);
    }
    if recipe.crop.is_some() {
        // (turned already)
        let (x, y, w, h) = Recipe { turns: 0, ..recipe.clone() }.frame(img.width(), img.height());
        img = imageops::crop_imm(&img, x, y, w, h).to_image();
    }
    img
}

// turned by `deg` clockwise about the middle and drawn larger just enough
// that no corner shows (the editor turns it within its frame)
fn straighten(img: &RgbImage, deg: f32) -> RgbImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let a = deg.to_radians();
    let (s, c) = (a.sin().abs(), a.cos());
    let zoom = c + s * (w.max(h) / w.min(h));
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (sin, cos) = (a.sin(), a.cos());
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        // back from the output to the source: undo the zoom, then the turn
        let (dx, dy) = ((x as f32 + 0.5 - cx) / zoom, (y as f32 + 0.5 - cy) / zoom);
        let sx = dx * cos + dy * sin + cx - 0.5;
        let sy = -dx * sin + dy * cos + cy - 0.5;
        bilinear(img, sx, sy)
    })
}

fn bilinear(img: &RgbImage, x: f32, y: f32) -> Rgb<u8> {
    let (w, h) = (img.width() as i64 - 1, img.height() as i64 - 1);
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let px = |x: i64, y: i64| img.get_pixel(x.clamp(0, w) as u32, y.clamp(0, h) as u32).0;
    let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    let mut out = [0u8; 3];
    for i in 0..3 {
        let top = a[i] as f32 * (1.0 - fx) + b[i] as f32 * fx;
        let bottom = c[i] as f32 * (1.0 - fx) + d[i] as f32 * fx;
        out[i] = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
    Rgb(out)
}

// CSS filters' own formulas (Filter Effects 1), on 0..1 values: the
// adjustments, then the filter's steps
pub(crate) fn adjust(img: &mut RgbImage, r: &Recipe) {
    let mut looks = vec![(Look::Brightness, 1.0 + r.brightness), (Look::Contrast, 1.0 + r.contrast), (Look::Saturate, 1.0 + r.saturation), (Look::Sepia, (r.warmth.max(0.0) * 0.3).min(1.0))];
    looks.extend(r.filter.iter().flat_map(|f| f.looks()));
    // one that changes nothing is not worked out
    looks.retain(|&(l, v)| v != if matches!(l, Look::Sepia | Look::Grayscale) { 0.0 } else { 1.0 });
    if looks.is_empty() { return; }
    // each as a matrix and what is added
    let steps: Vec<([[f32; 3]; 3], f32)> = looks.into_iter().map(|(l, v)| {
        let k = 1.0 - v;
        match l {
            Look::Brightness => ([[v, 0.0, 0.0], [0.0, v, 0.0], [0.0, 0.0, v]], 0.0),
            Look::Contrast => ([[v, 0.0, 0.0], [0.0, v, 0.0], [0.0, 0.0, v]], 0.5 * k),
            Look::Saturate => ([
                [0.213 + 0.787 * v, 0.715 - 0.715 * v, 0.072 - 0.072 * v],
                [0.213 - 0.213 * v, 0.715 + 0.285 * v, 0.072 - 0.072 * v],
                [0.213 - 0.213 * v, 0.715 - 0.715 * v, 0.072 + 0.928 * v],
            ], 0.0),
            Look::Sepia => ([
                [0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k],
                [0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k],
                [0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k],
            ], 0.0),
            Look::Grayscale => ([
                [0.2126 + 0.7874 * k, 0.7152 - 0.7152 * k, 0.0722 - 0.0722 * k],
                [0.2126 - 0.2126 * k, 0.7152 + 0.2848 * k, 0.0722 - 0.0722 * k],
                [0.2126 - 0.2126 * k, 0.7152 - 0.7152 * k, 0.0722 + 0.9278 * k],
            ], 0.0),
        }
    }).collect();
    for p in img.pixels_mut() {
        let mut v = p.0.map(|x| f32::from(x) / 255.0);
        for (m, more) in &steps { v = m.map(|row| (row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + more).clamp(0.0, 1.0)); }
        p.0 = v.map(|x| (x * 255.0).round() as u8);
    }
}

// a part of the picture as the editor's `blur(sigma)` shows it, and past
// bringing back: its pixels are averaged in squares nearly as large as sigma,
// and only those, smoothed among themselves, are drawn again
fn blur(img: &mut RgbImage, (x, y, w, h): (f32, f32, f32, f32), sigma: f32) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let edge = |v: f32, most: f32| v.clamp(0.0, most) as u32;
    // every pixel the part touches
    let (x0, x1) = (edge((x * iw).floor(), iw), edge(((x + w) * iw).ceil(), iw));
    let (y0, y1) = (edge((y * ih).floor(), ih), edge(((y + h) * ih).ceil(), ih));
    if x0 >= x1 || y0 >= y1 { return; }
    // squares, two smoothings of 1-2-1 and the drawing between them: together
    // a spread of 1.12 squares
    let cell = ((sigma / 1.12).ceil() as u32).max(2);
    const AROUND: u32 = 3;
    let (cx0, cy0) = ((x0 / cell).saturating_sub(AROUND), (y0 / cell).saturating_sub(AROUND));
    let (cx1, cy1) = ((x1.div_ceil(cell) + AROUND).min(img.width().div_ceil(cell)), (y1.div_ceil(cell) + AROUND).min(img.height().div_ceil(cell)));
    let (cw, ch) = ((cx1 - cx0) as usize, (cy1 - cy0) as usize);
    let mut cells = vec![[0f32; 3]; cw * ch];
    for (i, c) in cells.iter_mut().enumerate() {
        let (px, py) = ((cx0 + (i % cw) as u32) * cell, (cy0 + (i / cw) as u32) * cell);
        let (qx, qy) = ((px + cell).min(img.width()), (py + cell).min(img.height()));
        for v in py..qy { for u in px..qx { let p = img.get_pixel(u, v).0; for k in 0..3 { c[k] += f32::from(p[k]); } } }
        let n = ((qx - px) * (qy - py)) as f32;
        for v in c.iter_mut() { *v /= n; }
    }
    for _ in 0..2 {
        for (step, count) in [(1, cw), (cw, ch)] {
            let was = cells.clone();
            for (i, c) in cells.iter_mut().enumerate() {
                let at = if step == 1 { i % cw } else { i / cw };
                let before = if at == 0 { i } else { i - step };
                let after = if at + 1 == count { i } else { i + step };
                for k in 0..3 { c[k] = (was[before][k] + 2.0 * was[i][k] + was[after][k]) / 4.0; }
            }
        }
    }
    let one = |v: f32, n: usize| { let a = v.floor(); let i = a.max(0.0) as usize; (i.min(n - 1), ((a + 1.0).max(0.0) as usize).min(n - 1), v - a) };
    for py in y0..y1 {
        let (r0, r1, fy) = one((py as f32 + 0.5) / cell as f32 - 0.5 - cy0 as f32, ch);
        for px in x0..x1 {
            let (c0, c1, fx) = one((px as f32 + 0.5) / cell as f32 - 0.5 - cx0 as f32, cw);
            let mut out = [0u8; 3];
            for (k, o) in out.iter_mut().enumerate() {
                let top = cells[r0 * cw + c0][k] * (1.0 - fx) + cells[r0 * cw + c1][k] * fx;
                let foot = cells[r1 * cw + c0][k] * (1.0 - fx) + cells[r1 * cw + c1][k] * fx;
                *o = (top * (1.0 - fy) + foot * fy).round().clamp(0.0, 255.0) as u8;
            }
            img.put_pixel(px, py, Rgb(out));
        }
    }
}

fn colour(c: &str) -> [f32; 3] {
    let h = |i: usize| u8::from_str_radix(c.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32;
    [h(1), h(3), h(5)]
}

// one mark, as the editor's canvas strokes it: round ends and joins, the
// highlighter at 45%, or the opacity it was given; words filled in the editor's font (text.rs)
fn draw(img: &mut RgbImage, m: &Mark, w: f32) -> Result<(), String> {
    let h = img.height() as f32;
    let at = |p: &Point| (p.x * w, p.y * h);
    let alpha = m.alpha();
    let (segments, col, width): (Vec<Segment>, &str, f32) = match m {
        Mark::Pen { points, color, width, .. } => {
            let pts: Vec<_> = points.iter().map(at).collect();
            let segs = if pts.len() == 1 { vec![(pts[0], pts[0])] } else { pts.windows(2).map(|p| (p[0], p[1])).collect() };
            (segs, color, *width * w)
        }
        Mark::Arrow { from, to, color, width, .. } => {
            let (a, b) = (at(from), at(to));
            let lw = *width * w;
            let ang = (b.1 - a.1).atan2(b.0 - a.0);
            let head = lw * 4.0;
            let l = (b.0 - head * (ang - 0.5).cos(), b.1 - head * (ang - 0.5).sin());
            let r = (b.0 - head * (ang + 0.5).cos(), b.1 - head * (ang + 0.5).sin());
            (vec![(a, b), (l, b), (b, r)], color, lw)
        }
        Mark::Rect { rect, color, width, .. } => {
            let (x0, y0, x1, y1) = (rect.x * w, rect.y * h, (rect.x + rect.w) * w, (rect.y + rect.h) * h);
            (vec![((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))], color, *width * w)
        }
        Mark::Ellipse { rect, color, width, .. } => {
            let (cx, cy, rx, ry) = ((rect.x + rect.w / 2.0) * w, (rect.y + rect.h / 2.0) * h, rect.w * w / 2.0, rect.h * h / 2.0);
            let n = 128;
            let p = |i: usize| {
                let t = i as f32 / n as f32 * std::f32::consts::TAU;
                (cx + rx * t.cos(), cy + ry * t.sin())
            };
            ((0..n).map(|i| (p(i), p(i + 1))).collect(), color, *width * w)
        }
        Mark::Blur { .. } | Mark::Put(_) => return Ok(()), // done, under them all
        Mark::Newer { near, .. } => return near.as_ref().map_or(Ok(()), |m| draw(img, m, w)),
        Mark::Text { at: p, text, color, size, .. } => return crate::text::fill(img, text, p.x * w, p.y * h, size * w, colour(color), alpha),
    };
    stroke(img, &segments, colour(col), (width / 2.0).max(0.5), alpha);
    Ok(())
}

// every pixel within `r` of a segment, covered once (so a highlighter's
// overlaps do not darken), edges smoothed over a pixel
fn stroke(img: &mut RgbImage, segs: &[Segment], col: [f32; 3], r: f32, alpha: f32) {
    if segs.is_empty() {
        return;
    }
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let mut lo = (f32::MAX, f32::MAX);
    let mut hi = (f32::MIN, f32::MIN);
    for (a, b) in segs {
        lo = (lo.0.min(a.0).min(b.0), lo.1.min(a.1).min(b.1));
        hi = (hi.0.max(a.0).max(b.0), hi.1.max(a.1).max(b.1));
    }
    let x0 = ((lo.0 - r - 1.0).floor() as i64).clamp(0, iw);
    let x1 = ((hi.0 + r + 1.0).ceil() as i64).clamp(0, iw);
    let y0 = ((lo.1 - r - 1.0).floor() as i64).clamp(0, ih);
    let y1 = ((hi.1 + r + 1.0).ceil() as i64).clamp(0, ih);
    for y in y0..y1 {
        for x in x0..x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = segs.iter().map(|(a, b)| distance((px, py), *a, *b)).fold(f32::MAX, f32::min);
            let cover = (r + 0.5 - d).clamp(0.0, 1.0) * alpha;
            if cover > 0.0 {
                let p = img.get_pixel_mut(x as u32, y as u32);
                for i in 0..3 {
                    p.0[i] = (p.0[i] as f32 * (1.0 - cover) + col[i] * cover).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) };
    let (qx, qy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::recipe::{Filter, Rect};

    fn picture(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, _| Rgb([(x * 255 / w) as u8, 100, 50]));
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 95).encode(img.as_raw(), w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
        out
    }
    fn open(b: &[u8]) -> RgbImage {
        image::load_from_memory(b).unwrap().into_rgb8()
    }

    #[test]
    fn turned_cropped_and_flipped_as_the_editor_shows_it() {
        let src = picture(400, 200);
        let turned = open(&edited(&src, &Recipe { turns: 1, ..Default::default() }).unwrap());
        assert_eq!((turned.width(), turned.height()), (200, 400));
        let cropped = open(&edited(&src, &Recipe { crop: Some(Rect { x: 0.5, y: 0.0, w: 0.5, h: 0.5 }), ..Default::default() }).unwrap());
        assert_eq!((cropped.width(), cropped.height()), (200, 100));
        // flipped: the bright right side comes to the left
        let flipped = open(&edited(&src, &Recipe { flip: true, ..Default::default() }).unwrap());
        assert!(flipped.get_pixel(5, 100).0[0] > 200 && flipped.get_pixel(395, 100).0[0] < 40);
        let straight = open(&edited(&src, &Recipe { straighten: 10.0, ..Default::default() }).unwrap());
        assert_eq!((straight.width(), straight.height()), (400, 200), "no corner shows, the size kept");
    }

    // drawn, cropped away and saved: the export shows none of them, and all of
    // them again with the crop undone, the blur still hiding
    #[test]
    fn marks_cropped_away_are_not_in_the_export() {
        let src = { let img = RgbImage::from_fn(400, 400, |x, _| Rgb([if x / 4 % 2 == 0 { 0 } else { 255 }; 3])); let mut out = Vec::new(); jpeg_encoder::Encoder::new(&mut out, 95).encode(img.as_raw(), 400, 400, jpeg_encoder::ColorType::Rgb).unwrap(); out };
        // `k`: how much larger a fraction is, of what the crop leaves
        let marks = |k: f32| vec![
            Mark::Rect { rect: Rect { x: 0.7 * k, y: 0.6 * k, w: 0.2 * k, h: 0.3 * k }, color: "#ff0000".into(), width: 0.02 * k, opacity: None },
            Mark::Pen { points: vec![Point { x: 0.6 * k, y: 0.05 * k }, Point { x: 0.95 * k, y: 0.05 * k }], color: "#ff0000".into(), width: 0.02 * k, highlighter: false, opacity: None },
            Mark::Blur { rect: Rect { x: 0.6 * k, y: 0.2 * k, w: 0.3 * k, h: 0.2 * k }, size: 0.05 * k }];
        for part in [0.5, 0.1] {
            let crop = Some(Rect { x: 0.0, y: 0.0, w: part, h: part });
            let away = Recipe { crop, markup: marks(1.0 / part), ..Default::default() };
            let plain = Recipe { crop, ..Default::default() };
            assert_eq!(edited(&src, &away).unwrap(), edited(&src, &plain).unwrap());
            // as a version before this one reads the entry
            assert_eq!(edited(&src, &away.solid()).unwrap(), edited(&src, &plain).unwrap());
        }
        let back = open(&edited(&src, &Recipe { markup: marks(1.0), ..Default::default() }).unwrap());
        let red = |x, y| { let p = back.get_pixel(x, y).0; p[0] > 200 && p[1] < 60 };
        assert!(red(280, 300) && red(320, 20));
        let (lo, hi) = (250..350).map(|x| back.get_pixel(x, 120).0[1]).fold((255, 0), |(l, h), v| (l.min(v), h.max(v)));
        assert!(hi - lo < 40, "the stripes are hidden: {lo} to {hi}");
    }

    #[test]
    fn a_filter_is_over_the_adjustments() {
        let src = picture(200, 200);
        let with = |name: &str, strength, saturation| { let r = Recipe { filter: Some(Filter { name: name.into(), strength }), saturation, ..Default::default() }; open(&edited(&src, &r).unwrap()).get_pixel(150, 60).0.map(i32::from) };
        let plain = open(&edited(&src, &Recipe::default()).unwrap()).get_pixel(150, 60).0.map(i32::from);
        let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).max().unwrap();
        let grey = with("Mono", 1.0, 0.5);
        assert!(apart(grey, [grey[0]; 3]) < 6, "no colour left, whatever the saturation: {grey:?}");
        assert!(apart(with("Mono", 0.0, 0.0), plain) < 4);
        for (name, _) in commonty_photos_core::recipe::FILTERS {
            let (half, full) = (apart(with(name, 0.5, 0.0), plain), apart(with(name, 1.0, 0.0), plain));
            assert!(full >= 5 && half <= full + 3, "{name}: {half}, {full}");
        }
    }

    #[test]
    fn adjustments_and_marks_change_the_picture() {
        let src = picture(200, 200);
        let plain = open(&edited(&src, &Recipe::default()).unwrap());
        let bright = open(&edited(&src, &Recipe { brightness: 0.5, ..Default::default() }).unwrap());
        assert!(bright.get_pixel(100, 100).0[1] > plain.get_pixel(100, 100).0[1] + 20);
        let grey = open(&edited(&src, &Recipe { saturation: -1.0, ..Default::default() }).unwrap());
        let g = grey.get_pixel(150, 100).0;
        assert!((g[0] as i32 - g[2] as i32).abs() < 8, "no colour left: {g:?}");
        let marked = Recipe { markup: vec![Mark::Rect { rect: Rect { x: 0.1, y: 0.1, w: 0.8, h: 0.8 }, color: "#00ff00".into(), width: 0.02, opacity: None }], ..Default::default() };
        let m = open(&edited(&src, &marked).unwrap());
        assert!(m.get_pixel(20, 100).0[1] > 200, "the frame's left edge drawn");
        assert!(m.get_pixel(100, 100).0[1] < 130, "inside left alone");
    }

    // words in the editor's font: on the baseline at their point, as wide as
    // the font sets them, in their colour; nowhere else
    #[test]
    fn words_are_drawn_where_the_editor_puts_them() {
        let src = picture(400, 200);
        let at = |x, y, text: &str| Recipe { markup: vec![Mark::Text { at: Point { x, y }, text: text.into(), color: "#000000".into(), size: 0.1, opacity: None }], ..Default::default() };
        let plain = open(&edited(&src, &Recipe::default()).unwrap());
        let ink = |img: &RgbImage| {
            let mut b = (u32::MAX, u32::MAX, 0, 0);
            for (x, y, p) in img.enumerate_pixels() {
                let q = plain.get_pixel(x, y).0;
                if (0..3).any(|i| (p.0[i] as i32 - q[i] as i32).abs() > 60) {
                    b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                }
            }
            b
        };
        // 40 px to the em: "Hello" stands on y = 100 from x = 40, its capitals
        // about 0.72 em high (Public Sans), about 2.6 em wide at weight 700
        let (x0, y0, x1, y1) = ink(&open(&edited(&src, &at(0.1, 0.5, "Hello")).unwrap()));
        assert!((40..=44).contains(&x0), "starts at its point: {x0}");
        assert!((98..=101).contains(&y1), "stands on its baseline: {y1}");
        assert!((68..=74).contains(&y0), "capitals' height: {y0}");
        assert!((135..=160).contains(&x1), "its width: {x1}");
        // a pair the font kerns sits closer than its letters' own advances
        let w = |t: &str| { let b = ink(&open(&edited(&src, &at(0.1, 0.5, t)).unwrap())); b.2 - b.0 };
        assert!(w("AV") < w("A") + w("V") + 4, "kerned as the window kerns it");
        // the same every time, and off the picture's edge only clipped
        let edge = at(0.95, 0.02, "edge of the picture");
        assert_eq!(edited(&src, &edge).unwrap(), edited(&src, &edge).unwrap());
        // a character the font lacks is left out, never a box
        assert_eq!(ink(&open(&edited(&src, &at(0.1, 0.5, "\u{4f60}")).unwrap())), (u32::MAX, u32::MAX, 0, 0));
    }

    // the font is the app's own Public Sans, unpacked; any other bytes show here
    #[test]
    fn the_font_is_the_pinned_copy() {
        use sha2::{Digest, Sha256};
        assert_eq!(hex::encode(Sha256::digest(crate::text::FONT)), "bff1cde2f25f1e4a546de45b8842803be3fb714f22a57a3aae3fc13596db16b0");
    }

    #[test]
    fn a_blur_leaves_nothing_to_read_and_the_rest_alone() {
        // stripes as fine as small print, the photo's right half
        let img = RgbImage::from_fn(400, 200, |x, _| Rgb(if x >= 200 && x % 8 < 4 { [0; 3] } else { [255; 3] }));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let with = |markup| open(&edited(&png, &Recipe { markup, ..Default::default() }).unwrap());
        let part = Mark::Blur { rect: Rect { x: 0.6, y: 0.25, w: 0.3, h: 0.5 }, size: 0.02 };
        let line = Mark::Pen { points: vec![Point { x: 0.0, y: 0.5 }, Point { x: 1.0, y: 0.5 }], color: "#ff0000".into(), width: 0.02, highlighter: false, opacity: None };
        // drawn before the blur, the line is still over it
        let (plain, out) = (with(vec![line.clone()]), with(vec![line, part]));
        let spread = |i: &RgbImage, y: u32| { let v: Vec<u8> = (244..356).map(|x| i.get_pixel(x, y).0[0]).collect(); v.iter().max().unwrap() - v.iter().min().unwrap() };
        for y in [52, 80, 145] { assert!(spread(&plain, y) > 200 && spread(&out, y) < 12, "row {y}: {}", spread(&out, y)); }
        assert!(out.get_pixel(300, 80).0[0].abs_diff(128) < 12, "its middle grey");
        assert!((0..400).all(|x| out.get_pixel(x, 100).0[0] > 200 && out.get_pixel(x, 100).0[1] < 60), "the mark on it is not blurred");
        for (x, y) in [(100, 80), (210, 80), (380, 80), (300, 30), (300, 170)] { assert!(out.get_pixel(x, y).0[0].abs_diff(plain.get_pixel(x, y).0[0]) < 12, "{x} {y}"); }
        // at the edges, and one of no size
        with(vec![Mark::Blur { rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, size: 0.5 }, Mark::Blur { rect: Rect { x: 1.0, y: 1.0, w: 0.0, h: 0.0 }, size: 0.01 }]);
        // as an older version draws what the entry keeps: covered whole
        let old = with(Recipe { markup: vec![Mark::Blur { rect: Rect { x: 0.6, y: 0.25, w: 0.3, h: 0.5 }, size: 0.02 }], ..Default::default() }.solid().markup);
        for y in 50..150 { for x in 240..360 { assert!(old.get_pixel(x, y).0[0].abs_diff(0x5A) < 12, "{x} {y}: {:?}", old.get_pixel(x, y)); } }
    }

    #[test]
    fn bad_recipes_are_refused() {
        let src = picture(64, 64);
        assert!(edited(&src, &Recipe { turns: 9, ..Default::default() }).is_err());
        assert!(edited(b"not a picture", &Recipe::default()).is_err());
    }

    #[test]
    fn a_mark_is_as_solid_as_its_opacity_says() {
        let mut white = Vec::new();
        RgbImage::from_pixel(200, 200, Rgb([255, 255, 255])).write_to(&mut std::io::Cursor::new(&mut white), image::ImageFormat::Png).unwrap();
        let p = |x, y| Point { x, y };
        let rect = Rect { x: 0.2, y: 0.2, w: 0.6, h: 0.6 };
        let color = || "#000000".to_string();
        // each with a place its ink certainly covers
        let marks = |opacity| [
            (Mark::Pen { points: vec![p(0.1, 0.5), p(0.9, 0.5)], color: color(), width: 0.1, highlighter: false, opacity }, (100, 100)),
            (Mark::Pen { points: vec![p(0.1, 0.5), p(0.9, 0.5)], color: color(), width: 0.1, highlighter: true, opacity }, (100, 100)),
            (Mark::Arrow { from: p(0.1, 0.5), to: p(0.9, 0.5), color: color(), width: 0.1, opacity }, (100, 100)),
            (Mark::Rect { rect, color: color(), width: 0.1, opacity }, (100, 40)),
            (Mark::Ellipse { rect, color: color(), width: 0.1, opacity }, (100, 40)),
        ];
        let ink = |m: Mark, (x, y): (u32, u32)| open(&edited(&white, &Recipe { markup: vec![m], ..Default::default() }).unwrap()).get_pixel(x, y).0[0];
        for (m, at) in marks(Some(0.5)) { let v = ink(m.clone(), at); assert!(v.abs_diff(128) <= 3, "{m:?}: {v}"); }
        for (i, (m, at)) in marks(None).into_iter().enumerate() { let (v, to) = (ink(m, at), if i == 1 { 140 } else { 0 }); assert!(v.abs_diff(to) <= 3, "mark {i}: {v}"); }
        // words: half as dark as solid ones, everywhere, also where letters touch
        let words = |opacity| { let mut i = RgbImage::from_pixel(200, 200, Rgb([255, 255, 255])); draw(&mut i, &Mark::Text { at: p(0.1, 0.6), text: "WAVE".into(), color: color(), size: 0.2, opacity }, 200.0).unwrap(); i };
        let (solid, half) = (words(None), words(Some(0.5)));
        assert!(solid.pixels().any(|p| p.0[0] < 10));
        for (a, b) in solid.pixels().zip(half.pixels()) { assert!((255 - a.0[0]).div_ceil(2).abs_diff(255 - b.0[0]) <= 3, "{a:?} {b:?}"); }
    }
}
