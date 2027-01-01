//! A collage's page as a picture, at any size: on a screen while it is made,
//! in the timeline, and at 300 dots to the inch for a printer. What the
//! window shows is made of the same sums (cells.rs) and, for the ground and
//! every word and sticker, of these same pixels.
use crate::cells::{cells, view_box, Cell};
use crate::model::{Collage, Frame, Ground, Page, Tile};
use commonty_photos_pieces::{colour, put, Drawn, Kept};
use fast_image_resize::{images::{Image, ImageRef}, PixelType, ResizeOptions, Resizer};
use image::{Rgb, RgbImage};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Where a page's photos, fonts and the person's own stickers come from.
pub trait Sources: Kept + Sync {
    /// A tile's photo as it is edited there, upright, whole. `long` is how
    /// many pixels its longer side is drawn with: a smaller picture that has
    /// as many is as good.
    fn photo(&self, tile: &Tile, long: u32) -> Result<RgbImage, String>;
}

/// The pixels of a page drawn `width` wide, and its bleed's on each side.
pub fn drawn_size(c: &Collage, width: u32) -> (u32, u32, u32) {
    let h = (width as f32 / c.size.aspect()).round().max(1.0) as u32;
    (width, h, (c.size.bleed * width as f32 / c.size.w).round() as u32)
}

/// A page drawn `width` pixels wide, with its `bleed` round it if asked.
pub fn draw(c: &Collage, page: &Page, width: u32, bleed: bool, from: &dyn Sources) -> Result<RgbImage, String> {
    c.check()?;
    let (w, h, b) = drawn_size(c, width);
    let b = if bleed { b } else { 0 };
    let (tw, th) = (w + 2 * b, h + 2 * b);
    if w < 8 || h < 8 || u64::from(tw) * u64::from(th) > 200_000_000 { return Err("no such size".into()); }
    let side = w.min(h) as f32;
    let mut out = draw_ground(page, tw, th, side, from)?;
    let mut all = cells(page, w as f32 / h as f32);
    let (pw, ph) = (w as f32 / side, h as f32 / side);
    // what touches the edge goes on into the bleed
    let more = b as f32 / side;
    if b > 0 && !page.free {
        for c in all.iter_mut().filter(|c| c.turn == 0.0) {
            let near = |v: f32| v.abs() < 0.001;
            if near(c.x) { c.x -= more; c.w += more; }
            if near(c.y) { c.y -= more; c.h += more; }
            if near(c.x + c.w - pw) { c.w += more; }
            if near(c.y + c.h - ph) { c.h += more; }
        }
    }
    // the photos made ready side by side, then laid down in order
    let made: Vec<Mutex<Option<Result<Drawn, String>>>> = all.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let hands = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 6).min(all.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..hands {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(c) = all.get(i) else { break };
                let d = page.tile(&c.tile).ok_or_else(|| "no such photo".to_string()).and_then(|t| patch(page, t, c, side, from));
                *made[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
            });
        }
    });
    let mut pieces: Vec<_> = page.pieces.iter().collect();
    pieces.sort_by(|a, b| a.z.total_cmp(&b.z));
    let mut pieces = pieces.into_iter().peekable();
    let lay = |out: &mut RgbImage, p: &commonty_photos_pieces::Piece| -> Result<(), String> {
        let d = p.draw(side, from)?;
        put(out, &d, p.at.x * w as f32 + b as f32, p.at.y * h as f32 + b as f32);
        Ok(())
    };
    let mut order: Vec<usize> = (0..all.len()).collect();
    let z = |i: usize| if page.free { page.tile(&all[i].tile).map_or(0.0, |t| t.z) } else { f32::MIN };
    order.sort_by(|a, b| z(*a).total_cmp(&z(*b)));
    for i in order {
        while let Some(p) = pieces.next_if(|p| p.z < z(i)) { lay(&mut out, p)?; }
        let Some(d) = made[i].lock().unwrap_or_else(|e| e.into_inner()).take() else { continue };
        let c = &all[i];
        put(&mut out, &d?, (c.x + c.w / 2.0) * side + b as f32, (c.y + c.h / 2.0) * side + b as f32);
    }
    for p in pieces { lay(&mut out, p)?; }
    Ok(out)
}

// how far inside a box with round corners a place is, negative; outside, positive
fn inside(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let (qx, qy) = ((x - w / 2.0).abs() - w / 2.0 + r, (y - h / 2.0).abs() - h / 2.0 + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// A frame's width at the sides, and below, in the unit of the place's size.
pub(crate) fn framed(f: Option<&Frame>, w: f32, h: f32) -> (f32, f32) {
    let s = w.min(h);
    f.map_or((0.0, 0.0), |f| (f.width * s, f.foot.max(f.width) * s))
}

// one photo in its place, with its frame, corners and border, turned
fn patch(page: &Page, t: &Tile, c: &Cell, side: f32, from: &dyn Sources) -> Result<Drawn, String> {
    let frame = t.frame.as_ref().or_else(|| page.areas.iter().find(|a| !page.free && a.tree.as_ref().is_some_and(|n| n.tiles().contains(&t.id.as_str()))).and_then(|a| a.frame.as_ref()));
    // straight ones stand on whole pixels, so every gap is as wide as the next
    let (w, h) = if c.turn == 0.0 { (((c.x + c.w) * side).round() - (c.x * side).round(), ((c.y + c.h) * side).round() - (c.y * side).round()) } else { (c.w * side, c.h * side) };
    let (w, h) = (w.max(1.0), h.max(1.0));
    let (fw, ff) = framed(frame, w, h);
    let (fw, ff) = (fw.round(), ff.round());
    let (iw, ih) = ((w - 2.0 * fw).max(1.0), (h - fw - ff).max(1.0));
    let (vx, vy, vw, vh) = view_box(t, iw, ih);
    let long = (iw / vw).max(ih / vh).ceil() as u32;
    let photo = from.photo(t, long)?;
    let (pw, ph) = (photo.width() as f32, photo.height() as f32);
    // the part shown, at the place's own size
    let (l, tp, r, b) = (vx.max(0.0), vy.max(0.0), (vx + vw).min(1.0), (vy + vh).min(1.0));
    let (dx, dy) = ((l - vx) / vw * iw, (tp - vy) / vh * ih);
    let (dw, dh) = (((r - l) / vw * iw).round().max(1.0), ((b - tp) / vh * ih).round().max(1.0));
    let shown = resized(&photo, (l * pw, tp * ph, (r - l) * pw, (b - tp) * ph), dw as u32, dh as u32)?;
    let whole = dw >= iw - 1.0 && dh >= ih - 1.0;
    let round = c.round * side;
    let inner = (round - fw).max(0.0);
    let border = page.border.as_ref().map(|b| (b.width * side, colour(&b.color).unwrap_or([255; 4])));
    let color = frame.and_then(|f| colour(&f.color)).unwrap_or([255; 4]);
    let shadow = frame.is_some_and(|f| f.shadow);
    let (sin, cos) = c.turn.to_radians().sin_cos();
    let room = if shadow { side * 0.05 } else if c.turn == 0.0 { 0.0 } else { 1.5 };
    let (bw, bh) = (w * cos.abs() + h * sin.abs() + 2.0 * room, w * sin.abs() + h * cos.abs() + 2.0 * room);
    // (an odd size has its middle in a pixel's middle)
    let (ow, oh) = (bw.ceil() as usize, bh.ceil() as usize);
    if ow.saturating_mul(oh) > 200_000_000 { return Err("a photo too large to draw".into()); }
    let (cx, cy) = if c.turn == 0.0 { (w / 2.0 + room.round(), h / 2.0 + room.round()) } else { (ow as f32 / 2.0, oh as f32 / 2.0) };
    let (ow, oh) = if c.turn == 0.0 { ((w + 2.0 * room.round()) as usize, (h + 2.0 * room.round()) as usize) } else { (ow, oh) };
    let mut rgba = vec![0u8; ow * oh * 4];
    let straight = c.turn == 0.0;
    let take = |x: f32, y: f32| -> [f32; 3] {
        let (mx, my) = (shown.width() as i64 - 1, shown.height() as i64 - 1);
        if straight { return shown.get_pixel((x as i64).clamp(0, mx) as u32, (y as i64).clamp(0, my) as u32).0.map(f32::from); }
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |x: i64, y: i64| shown.get_pixel(x.clamp(0, mx) as u32, y.clamp(0, my) as u32).0;
        let (a, b, c, d) = (at(x0 as i64, y0 as i64), at(x0 as i64 + 1, y0 as i64), at(x0 as i64, y0 as i64 + 1), at(x0 as i64 + 1, y0 as i64 + 1));
        std::array::from_fn(|k| (f32::from(a[k]) * (1.0 - fx) + f32::from(b[k]) * fx) * (1.0 - fy) + (f32::from(c[k]) * (1.0 - fx) + f32::from(d[k]) * fx) * fy)
    };
    for (i, o) in rgba.chunks_exact_mut(4).enumerate() {
        let (ox, oy) = ((i % ow) as f32 + 0.5 - cx, (i / ow) as f32 + 0.5 - cy);
        // back to the place before it was turned
        let (x, y) = (ox * cos + oy * sin + w / 2.0, -ox * sin + oy * cos + h / 2.0);
        let out = inside(x, y, w, h, round);
        let mut px = [0f32; 4];
        let mut over = |c: [f32; 3], a: f32| {
            if a <= 0.0 { return; }
            let all = a + px[3] * (1.0 - a);
            for k in 0..3 { px[k] = (c[k] * a + px[k] * px[3] * (1.0 - a)) / all; }
            px[3] = all;
        };
        if shadow {
            // the light comes from above, whichever way the photo is turned
            let (sx, sy) = (ox, oy - side * 0.008);
            let d = inside(sx * cos + sy * sin + w / 2.0, -sx * sin + sy * cos + h / 2.0, w, h, round);
            over([0.0; 3], 0.34 / (1.0 + (d / (side * 0.0075)).exp()));
        }
        let cover = (0.5 - out).clamp(0.0, 1.0);
        if cover > 0.0 {
            if frame.is_some() { over([color[0], color[1], color[2]].map(f32::from), cover * f32::from(color[3]) / 255.0); }
            let (ix, iy) = (x - fw, y - fw);
            let mut a = if frame.is_some() { (0.5 - inside(ix, iy, iw, ih, inner)).clamp(0.0, 1.0) } else { cover };
            let (qx, qy) = (ix - dx, iy - dy);
            if !whole { a *= (0.5 - inside(qx, qy, dw, dh, 0.0)).clamp(0.0, 1.0); }
            if a > 0.0 { over(take(qx, qy), a); }
            if let Some((bw, bc)) = border { if bw > 0.0 { over([bc[0], bc[1], bc[2]].map(f32::from), ((out + bw + 0.5).clamp(0.0, 1.0)).min(cover) * f32::from(bc[3]) / 255.0); } }
        }
        o.copy_from_slice(&[px[0].round() as u8, px[1].round() as u8, px[2].round() as u8, (px[3] * 255.0).round() as u8]);
    }
    // `put` rounds the middle it is given: say where the corner is from there
    let (mx, my) = ((c.x + c.w / 2.0) * side, (c.y + c.h / 2.0) * side);
    let (left, top) = if straight { ((c.x * side).round() - room.round(), (c.y * side).round() - room.round()) } else { ((mx - cx).round(), (my - cy).round()) };
    Ok(Drawn { left: (left - mx.round()) as i32, top: (top - my.round()) as i32, width: ow as u32, height: oh as u32, rgba })
}

fn resized(img: &RgbImage, (x, y, w, h): (f32, f32, f32, f32), to_w: u32, to_h: u32) -> Result<RgbImage, String> {
    let (iw, ih) = (f64::from(img.width()), f64::from(img.height()));
    let (x, y) = (f64::from(x).clamp(0.0, iw - 1.0), f64::from(y).clamp(0.0, ih - 1.0));
    let (w, h) = (f64::from(w).clamp(1.0, iw - x), f64::from(h).clamp(1.0, ih - y));
    let mut dst = Image::new(to_w, to_h, PixelType::U8x3);
    let from = ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x3).map_err(|e| e.to_string())?;
    Resizer::new().resize(&from, &mut dst, &ResizeOptions::new().crop(x, y, w, h)).map_err(|e| e.to_string())?;
    RgbImage::from_raw(to_w, to_h, dst.into_vec()).ok_or_else(|| "resize".into())
}

/// What lies under everything, `w` by `h` pixels for a page whose shorter
/// side is `side`.
pub fn draw_ground(page: &Page, w: u32, h: u32, side: f32, from: &dyn Sources) -> Result<RgbImage, String> {
    let rgb = |c: &str| colour(c).map_or([255.0; 3], |c| [c[0], c[1], c[2]].map(f32::from));
    let flat = |c: [f32; 3]| Rgb(c.map(|v| v.clamp(0.0, 255.0).round() as u8));
    Ok(match &page.ground {
        Ground::Color { color } => RgbImage::from_pixel(w, h, flat(rgb(color))),
        Ground::Fade { from, to, turn } => {
            let (a, b) = (rgb(from), rgb(to));
            let (sin, cos) = turn.to_radians().sin_cos();
            let (dx, dy) = (-sin, cos);
            let reach = (w as f32 * dx).abs() + (h as f32 * dy).abs();
            RgbImage::from_fn(w, h, |x, y| {
                let t = (((x as f32 - w as f32 / 2.0) * dx + (y as f32 - h as f32 / 2.0) * dy) / reach.max(1.0) + 0.5).clamp(0.0, 1.0);
                // a little grain, so that no steps show
                let g = grain(x, y) - 0.5;
                flat(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t + g))
            })
        }
        Ground::Photo { tile, dim } => {
            let t = match tile { Some(t) => page.tile(t), None => page.tiles.iter().max_by(|a, b| a.score.total_cmp(&b.score)) };
            let Some(t) = t else { return Ok(RgbImage::from_pixel(w, h, Rgb([230, 232, 231]))) };
            let img = from.photo(t, 256)?;
            // filling the page, small, softened, and made large again
            let (sw, sh) = if w < h { (40, (40 * h / w).clamp(40, 400)) } else { ((40 * w / h).clamp(40, 400), 40) };
            let (iw, ih) = (img.width() as f32, img.height() as f32);
            let by = (sw as f32 / iw).max(sh as f32 / ih);
            let (cw, ch) = (sw as f32 / by, sh as f32 / by);
            let small = resized(&img, ((iw - cw) / 2.0, (ih - ch) / 2.0, cw, ch), sw, sh)?;
            let mut px: Vec<[f32; 3]> = small.pixels().map(|p| p.0.map(f32::from)).collect();
            smooth(&mut px, sw as usize, sh as usize, 3);
            let to = if *dim < 0.0 { 255.0 } else { 0.0 };
            for p in &mut px { *p = p.map(|v| v + (to - v) * dim.abs()); }
            let at = |x: i64, y: i64| px[(y.clamp(0, i64::from(sh) - 1) * i64::from(sw) + x.clamp(0, i64::from(sw) - 1)) as usize];
            RgbImage::from_fn(w, h, |x, y| {
                let (u, v) = ((x as f32 + 0.5) / w as f32 * sw as f32 - 0.5, (y as f32 + 0.5) / h as f32 * sh as f32 - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (fx, fy) = (u - x0, v - y0);
                let (a, b, c, d) = (at(x0 as i64, y0 as i64), at(x0 as i64 + 1, y0 as i64), at(x0 as i64, y0 as i64 + 1), at(x0 as i64 + 1, y0 as i64 + 1));
                let g = grain(x, y) - 0.5;
                flat(std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy + g))
            })
        }
        Ground::Paper { paper, color } => draw_paper(paper, color.as_deref().map(rgb), w, h, side),
    })
}

fn smooth(px: &mut Vec<[f32; 3]>, w: usize, h: usize, times: usize) {
    for _ in 0..times {
        for step in [1usize, w] {
            let was = px.clone();
            for (i, p) in px.iter_mut().enumerate() {
                let (at, n) = if step == 1 { (i % w, w) } else { (i / w, h) };
                let get = |d: i64| { let j = (at as i64 + d).clamp(0, n as i64 - 1) - at as i64; was[(i as i64 + j * step as i64) as usize] };
                let (a, b, c, d, e) = (get(-2), get(-1), get(0), get(1), get(2));
                *p = std::array::from_fn(|k| (a[k] + 4.0 * b[k] + 6.0 * c[k] + 4.0 * d[k] + e[k]) / 16.0);
            }
        }
    }
}

// 0 to 1, the same for a place wherever it is drawn
fn grain(x: u32, y: u32) -> f32 {
    let v = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    ((v ^ (v >> 15)).wrapping_mul(0x27D4_EB2F) >> 8) as f32 / (1u32 << 24) as f32
}
fn waves(x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let e = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (e(x - x0), e(y - y0));
    let g = |dx: f32, dy: f32| grain((x0 + dx + 4096.0) as u32, (y0 + dy + 4096.0) as u32);
    (g(0.0, 0.0) * (1.0 - fx) + g(1.0, 0.0) * fx) * (1.0 - fy) + (g(0.0, 1.0) * (1.0 - fx) + g(1.0, 1.0) * fx) * fy
}

fn draw_paper(paper: &str, color: Option<[f32; 3]>, w: u32, h: u32, side: f32) -> RgbImage {
    let base = color.unwrap_or(match paper { "kraft" => [201.0, 168.0, 126.0], "film" => [24.0, 24.0, 26.0], _ => [250.0, 247.0, 240.0] });
    // a colour that is seen on it: darker on light, lighter on dark
    let dark = base.iter().sum::<f32>() < 380.0;
    let line = base.map(|v| if dark { v + 46.0 } else { v - 34.0 });
    let pitch = side * 0.045;
    let (fw, fh) = (w as f32, h as f32);
    RgbImage::from_fn(w, h, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut c = base;
        // a paper's own unevenness, of the page and not of its pixels
        let u = (px / side, py / side);
        let more = match paper {
            "kraft" => (waves(u.0 * 420.0, u.1 * 60.0) - 0.5) * 16.0 + (waves(u.0 * 90.0, u.1 * 300.0) - 0.5) * 9.0 + (waves(u.0 * 7.0, u.1 * 7.0) - 0.5) * 8.0,
            "film" => (grain(x, y) - 0.5) * 2.0,
            _ => (waves(u.0 * 500.0, u.1 * 500.0) - 0.5) * 4.0 + (waves(u.0 * 9.0, u.1 * 9.0) - 0.5) * 3.0,
        };
        c = c.map(|v| v + more);
        let near = |v: f32| { let r = (v / pitch).fract() * pitch; r.min(pitch - r) };
        let w1 = (side * 0.0012).max(0.5);
        let mix = |c: [f32; 3], to: [f32; 3], a: f32| std::array::from_fn(|k| c[k] + (to[k] - c[k]) * a.clamp(0.0, 1.0));
        match paper {
            "dots" => c = mix(c, line, side * 0.0036 + 0.5 - near(px).hypot(near(py))),
            "lines" => c = mix(c, line, w1 + 0.5 - near(py)),
            "squares" => c = mix(c, line, w1 + 0.5 - near(px).min(near(py))),
            "film" => {
                // holes along both long sides
                let (along, from, wide) = if h >= w { (py, px.min(fw - px), fh) } else { (px, py.min(fh - py), fw) };
                let n = (wide / (side * 0.062)).round().max(1.0);
                let step = wide / n;
                let (hw, hh) = (side * 0.034, side * 0.026);
                let d = inside(from - side * 0.032 + hw / 2.0, (along % step) - step / 2.0 + hh / 2.0, hw, hh, side * 0.006);
                c = mix(c, [244.0, 241.0, 234.0], 0.5 - d);
            }
            _ => {}
        }
        Rgb(c.map(|v| v.clamp(0.0, 255.0).round() as u8))
    })
}
