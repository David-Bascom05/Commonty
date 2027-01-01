//! What is put on a photo (photos.md, Markup: the spec), drawn on its edited
//! picture: words and stickers by the code collages draw them with, and a
//! cover. Nothing of what a cover lies over is read to draw it, so nothing of
//! it can be brought back.
use commonty_photos_core::put::Put;
use commonty_photos_core::recipe::{Mark, Recipe, Rect};
use commonty_photos_pieces::{put, Kept, Piece, What};
use image::{Rgb, RgbImage};
use serde_json::{json, Value};

/// How far from a cover the picture is read: a smaller picture's pixels, and a
/// JPEG's, have a little of those beside them in them.
const GAP: i64 = 3;
const DEEP: i64 = 3;

/// The piece of a mark, checked as one in a collage is. Its sizes are of the
/// picture's width, so that they stay as large when the crop changes.
pub fn piece(p: &Put) -> Result<Piece, String> {
    let piece: Piece = serde_json::from_value(serde_json::Value::Object(p.whole.clone())).map_err(|_| format!("a {} that does not read", p.kind()))?;
    piece.check()?;
    // a picture that is only this account's emoji could not be drawn for anybody else
    if matches!(&piece.what, What::Sticker(s) if s.of.starts_with("own:")) { return Err("a sticker that is no kept picture".into()); }
    Ok(piece)
}

pub(crate) fn draw(img: &mut RgbImage, p: &Put, kept: &dyn Kept) -> Result<(), String> {
    if p.hides() { return Ok(()); } // done, under them all
    let piece = piece(p)?;
    // never left out without a word: it is part of the picture
    if let What::Sticker(s) = &piece.what { if s.of.starts_with("pic:") && kept.sticker(&s.of).is_none() { return Err("a sticker's picture is not on this device".into()); } }
    let (w, h) = (img.width() as f32, img.height() as f32);
    let d = piece.draw(w, kept)?;
    put(img, &d, piece.at.x * w, piece.at.y * h);
    Ok(())
}

type Part = [i64; 4]; // left, top, right, bottom, in pixels

// every pixel the place touches
fn part(r: &Rect, img: &RgbImage) -> Part {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let edge = |v: f32, most: f32| v.clamp(0.0, most) as i64;
    [edge((r.x * w).floor(), w), edge((r.y * h).floor(), h), edge(((r.x + r.w) * w).ceil(), w), edge(((r.y + r.h) * h).ceil(), h)]
}

/// Every cover of an edit, before anything is blurred: a blur reads what is
/// beside it, and must find the cover there.
pub(crate) fn cover(img: &mut RgbImage, recipe: &Recipe) {
    let covers: Vec<(Part, Option<[u8; 3]>)> = recipe.markup.iter().filter_map(|m| match m { Mark::Put(p) => p.cover(), _ => None })
        .map(|c| (part(&c.rect, img), c.color.as_deref().and_then(commonty_photos_pieces::colour).map(|[r, g, b, _]| [r, g, b]))).collect();
    if covers.is_empty() { return; }
    // what is hidden, by these or by a blur, is not what one looks like either
    let mut hidden: Vec<Part> = covers.iter().map(|c| c.0).collect();
    hidden.extend(recipe.markup.iter().filter_map(|m| match m.plain() { Mark::Blur { rect, .. } => Some(part(rect, img)), _ => None }));
    let fills: Vec<Vec<[u8; 3]>> = covers.iter().map(|(p, color)| match color { Some(c) => vec![*c], None => like(img, *p, &hidden) }).collect();
    for ((p, _), fill) in covers.iter().zip(fills) {
        let wide = (p[2] - p[0]) as usize;
        for y in p[1]..p[3] { for x in p[0]..p[2] {
            let i = (y - p[1]) as usize * wide + (x - p[0]) as usize;
            img.put_pixel(x as u32, y as u32, Rgb(fill[if fill.len() == 1 { 0 } else { i }]));
        } }
    }
}

// what is along one side of a part, from far enough away, evened out; none
// where that is off the picture, or hidden itself
fn side(img: &RgbImage, hidden: &[Part], n: usize, smooth: usize, at: &dyn Fn(i64, i64) -> (i64, i64)) -> Option<Vec<[f32; 3]>> {
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    // near a hidden part is as good as in it
    let free = |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && !hidden.iter().any(|p| x >= p[0] - GAP && y >= p[1] - GAP && x < p[2] + GAP && y < p[3] + GAP);
    // (colours and how many there were, summed up to each place)
    let mut sums = vec![[0f64; 4]; n + 1];
    for i in 0..n {
        let mut s = sums[i];
        for d in 0..DEEP {
            let (x, y) = at(i as i64, d);
            if free(x, y) { let p = img.get_pixel(x as u32, y as u32).0; for k in 0..3 { s[k] += f64::from(p[k]); } s[3] += 1.0; }
        }
        sums[i + 1] = s;
    }
    if sums[n][3] == 0.0 { return None; }
    Some((0..n).map(|i| {
        let mut r = smooth;
        loop {
            let (a, b) = (sums[i.saturating_sub(r)], sums[(i + r + 1).min(n)]);
            let many = b[3] - a[3];
            if many > 0.0 { return std::array::from_fn(|k| ((b[k] - a[k]) / many) as f32); }
            r = r * 2 + 1;
        }
    }).collect())
}

// a part filled from what is round it, the nearer side the more; one colour
// where nothing is
fn like(img: &RgbImage, p: Part, hidden: &[Part]) -> Vec<[u8; 3]> {
    let (w, h) = ((p[2] - p[0]).max(0) as usize, (p[3] - p[1]).max(0) as usize);
    if w == 0 || h == 0 { return vec![[128; 3]]; }
    let smooth = (w.min(h) / 6).max(2);
    let out = |d: i64| GAP + d;
    let top = side(img, hidden, w, smooth, &|i, d| (p[0] + i, p[1] - 1 - out(d)));
    let foot = side(img, hidden, w, smooth, &|i, d| (p[0] + i, p[3] + out(d)));
    let left = side(img, hidden, h, smooth, &|i, d| (p[0] - 1 - out(d), p[1] + i));
    let right = side(img, hidden, h, smooth, &|i, d| (p[2] + out(d), p[1] + i));
    if [&top, &foot, &left, &right].iter().all(|s| s.is_none()) { return vec![[128; 3]]; }
    let mut all = Vec::with_capacity(w * h);
    for y in 0..h { for x in 0..w {
        let (mut sum, mut many) = ([0f32; 3], 0f32);
        for (s, i, far) in [(&top, x, y), (&foot, x, h - 1 - y), (&left, y, x), (&right, y, w - 1 - x)] {
            let Some(s) = s else { continue };
            let by = 1.0 / (far as f32 + 1.0).powi(2);
            for k in 0..3 { sum[k] += s[i][k] * by; }
            many += by;
        }
        all.push(sum.map(|v| (v / many).round().clamp(0.0, 255.0) as u8));
    } }
    all
}

/// `photos.edit { marks }`: a list is put on top of the marks there are;
/// `{ set: [...] }` takes the place of all of them, so that what hides
/// something is taken away only by who says so. Answers the marks it has then.
pub(crate) fn ask(r: &mut Recipe, v: &Value, seen: &dyn crate::ask::Seen) -> Result<Value, String> {
    let (new, set) = match v {
        Value::Array(a) => (a, false),
        Value::Object(o) if o.len() == 1 && o.get("set").is_some_and(Value::is_array) => (o["set"].as_array().ok_or("a list")?, true),
        _ => return Err("a list of marks, or { set: [...] } in place of those there are".into()),
    };
    if set { r.markup.clear(); }
    for m in new {
        let mut m = m.as_object().ok_or("each mark is { kind, ... }")?.clone();
        let kind = m.get("kind").and_then(Value::as_str).unwrap_or_default().to_string();
        if matches!(kind.as_str(), "words" | "sticker") {
            if kind == "words" { m.entry("size").or_insert(json!(0.08)); }
            else if let Some(at) = m.get_mut("at").and_then(Value::as_object_mut) { at.entry("w").or_insert(json!(0.25)); }
            let used = |id: &str| r.markup.iter().any(|x| matches!(x, Mark::Put(p) if p.whole.get("id").and_then(Value::as_str) == Some(id)));
            if m.get("id").and_then(Value::as_str).is_none_or(|i| i.is_empty() || used(i)) {
                let id = (1..).map(|n| format!("p{n}")).find(|i| !used(i)).unwrap_or_default();
                m.insert("id".into(), id.into());
            }
        }
        let m: Mark = serde_json::from_value(Value::Object(m)).map_err(|e| format!("a {kind}: {e}"))?;
        match m.plain() {
            Mark::Newer { .. } => return Err(format!("no mark is a {}", kind.chars().take(40).collect::<String>())),
            Mark::Put(p) if !p.hides() => match piece(p)?.what {
                What::Sticker(s) if s.of.starts_with("pic:") => seen.sticker(&s.of)?,
                What::Words(w) if !w.font.starts_with("own-") && commonty_fonts::family(&w.font).is_none() => return Err("no such font: photos.fonts has those there are".into()),
                _ => {}
            },
            _ => {}
        }
        r.markup.push(m);
    }
    serde_json::to_value(&r.markup).map_err(|e| e.to_string())
}
