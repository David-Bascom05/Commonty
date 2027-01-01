//! What the editor's Markup shows of a cover that looks like what is round it
//! (docs/design/photos-markup.md): drawn by the code the export draws it with,
//! on a small picture, for it is as smooth as that.
#[allow(unused_imports)]
use crate::prelude::*;
use crate::photos::Store;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use commonty_app_device::device::Device;
use commonty_photos_collage::{png_over, smaller, RgbImage};
use commonty_photos_core::{pack::Size, recipe::{Mark, Recipe}};
use commonty_photos_store::Shared;
use serde_json::{json, Value};

// a cover's longer side: the page draws it as large as it is there
const SIDE: u32 = 96;

/// Each cover of `recipe` without a colour, in their order, as a PNG.
pub(crate) fn covers(d: &Device, p: &Shared, id: &[u8; 32], recipe: &Value) -> Result<Value, String> {
    let mut r: Recipe = serde_json::from_value(recipe.clone()).map_err(|e| e.to_string())?;
    // the other marks lie over them
    r.markup.retain(|m| matches!(m.plain(), Mark::Blur { .. }) || matches!(m, Mark::Put(p) if p.hides()));
    let open = d.hidden_open();
    let whole = p.read().get(id, open).map(|i| (i.width, i.height)).ok_or("no such photo")?;
    let img = commonty_photos_render::drawn(&p.image(&Store(d), Size::Half, id, open)?, &r, Some(whole))?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let mut out = Vec::new();
    for c in r.markup.iter().filter_map(|m| match m { Mark::Put(p) => p.cover().filter(|c| c.color.is_none()), _ => None }) {
        let edge = |v: f32, most: f32| v.clamp(0.0, most) as u32;
        let (x, y) = (edge((c.rect.x * w).floor(), w - 1.0), edge((c.rect.y * h).floor(), h - 1.0));
        let (x1, y1) = (edge(((c.rect.x + c.rect.w) * w).ceil(), w).max(x + 1), edge(((c.rect.y + c.rect.h) * h).ceil(), h).max(y + 1));
        let part = smaller(RgbImage::from_fn(x1 - x, y1 - y, |i, j| *img.get_pixel(x + i, y + j)), SIDE);
        let rgba = part.pixels().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        out.push(B64.encode(png_over(part.width(), part.height(), rgba)?));
    }
    Ok(json!({ "covers": out }))
}
