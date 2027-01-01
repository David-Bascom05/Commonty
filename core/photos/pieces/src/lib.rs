//! What is put on a picture (docs/design/photos.md, Markup and Collages):
//! words, stickers, a month. One piece of code for both, so that words typed
//! on a photo and words on a collage have the same fonts, styles and pixels.
//! The window asks for the same drawing it shows.
//!
//! Places and sizes are fractions, so a piece fits any size it is drawn at:
//! `x` and `y` of the page's width and height, sizes of its shorter side.
mod month;
mod own;
mod set;
mod sticker;
mod words;

pub use month::Month;
pub use own::{check as check_picture, MOST_SIDE};
pub use set::{names, sets, Shape};
pub use sticker::Sticker;
pub use words::{Outline, Shadow, Under, Words};
pub use commonty_fonts::Drawn;

use commonty_fonts::Shelf;
use image::RgbImage;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::sync::Arc;

/// Where a thing put by hand is: its middle, how wide and high it is, how far
/// it is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// of the page's width
    pub x: f32,
    /// of the page's height
    pub y: f32,
    /// of the page's shorter side; words have none of their own, their letters say
    #[serde(default, skip_serializing_if = "nothing")]
    pub w: f32,
    #[serde(default, skip_serializing_if = "nothing")]
    pub h: f32,
    /// degrees clockwise
    #[serde(default, skip_serializing_if = "nothing")]
    pub turn: f32,
}
fn nothing(v: &f32) -> bool { *v == 0.0 }

impl Place {
    pub fn check(&self) -> Result<(), String> {
        // part of a thing may hang over the edge, and it may be far out while it is moved
        let ok = [self.x, self.y].iter().all(|v| v.is_finite() && v.abs() <= 20.0) && [self.w, self.h].iter().all(|v| v.is_finite() && (0.0..=20.0).contains(v)) && self.turn.is_finite() && self.turn.abs() <= 3600.0;
        if ok { Ok(()) } else { Err("a thing at a place that is none".into()) }
    }
}

/// What a piece is. One a later version has is kept as it came, and not drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Words(Words),
    Sticker(Sticker),
    Month(Month),
    Newer(Map<String, Value>),
}

/// One thing put on a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// its own name, so that two people's changes are joined piece by piece
    pub id: String,
    pub at: Place,
    /// which lies over which: the greater
    pub z: f32,
    /// 0 to 1
    pub opacity: f32,
    /// left for right
    pub mirror: bool,
    /// it stays where it is until it is let go
    pub locked: bool,
    /// the template that put it there, until the person changes it
    pub by: Option<String>,
    pub what: What,
}

#[derive(Serialize, Deserialize)]
struct Common {
    #[serde(default)]
    id: String,
    at: Place,
    #[serde(default, skip_serializing_if = "nothing")]
    z: f32,
    #[serde(default = "whole", skip_serializing_if = "solid")]
    opacity: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mirror: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}
fn whole() -> f32 { 1.0 }
fn solid(v: &f32) -> bool { *v == 1.0 }
const COMMON: [&str; 7] = ["id", "at", "z", "opacity", "mirror", "locked", "by"];

impl Serialize for Piece {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let common = Common { id: self.id.clone(), at: self.at, z: self.z, opacity: self.opacity, mirror: self.mirror, locked: self.locked, by: self.by.clone() };
        let (kind, what) = match &self.what {
            What::Words(w) => (Some("words"), serde_json::to_value(w)),
            What::Sticker(w) => (Some("sticker"), serde_json::to_value(w)),
            What::Month(w) => (Some("month"), serde_json::to_value(w)),
            What::Newer(m) => (None, Ok(Value::Object(m.clone()))),
        };
        let (Value::Object(mut out), Value::Object(what)) = (serde_json::to_value(common).map_err(S::Error::custom)?, what.map_err(S::Error::custom)?) else { return Err(S::Error::custom("a piece")) };
        if let Some(k) = kind { out.insert("kind".into(), k.into()); }
        out.extend(what);
        out.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Piece {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut all = Map::<String, Value>::deserialize(d)?;
        let c: Common = serde_json::from_value(Value::Object(all.clone())).map_err(D::Error::custom)?;
        all.retain(|k, _| !COMMON.contains(&k.as_str()));
        let kind = all.get("kind").and_then(Value::as_str).ok_or_else(|| D::Error::custom("a piece of no kind"))?.to_string();
        let rest = |all: &Map<String, Value>| { let mut m = all.clone(); m.remove("kind"); Value::Object(m) };
        let what = match kind.as_str() {
            "words" => What::Words(serde_json::from_value(rest(&all)).map_err(D::Error::custom)?),
            "sticker" => What::Sticker(serde_json::from_value(rest(&all)).map_err(D::Error::custom)?),
            "month" => What::Month(serde_json::from_value(rest(&all)).map_err(D::Error::custom)?),
            _ => What::Newer(all),
        };
        Ok(Piece { id: c.id, at: c.at, z: c.z, opacity: c.opacity, mirror: c.mirror, locked: c.locked, by: c.by, what })
    }
}

/// What is not in the app itself: fonts of the device, the person's own
/// pictures for stickers.
pub trait Kept: Shelf {
    /// A sticker's picture by its name (`Sticker::of`), or none that is here.
    fn sticker(&self, of: &str) -> Option<Arc<[u8]>>;
}

/// Nothing but what comes with the app.
pub struct Bare;
impl Shelf for Bare { fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { None } }
impl Kept for Bare { fn sticker(&self, _: &str) -> Option<Arc<[u8]>> { None } }

impl Piece {
    pub fn check(&self) -> Result<(), String> {
        self.at.check()?;
        if !self.z.is_finite() || !(0.0..=1.0).contains(&self.opacity) || self.id.len() > 64 { return Err("a bad piece".into()); }
        match &self.what {
            What::Words(w) => w.check(),
            What::Sticker(s) => s.check(),
            What::Month(m) => m.check(),
            What::Newer(m) => if serde_json::to_string(m).is_ok_and(|s| s.len() <= 64 << 10) { Ok(()) } else { Err("a piece too large".into()) },
        }
    }

    /// Drawn where the page's shorter side is `side` pixels, turned, its places
    /// from its middle; empty for one that cannot be drawn here.
    pub fn draw(&self, side: f32, kept: &dyn Kept) -> Result<Drawn, String> {
        self.check()?;
        if !(1.0..=40_000.0).contains(&side) { return Err("no such size".into()); }
        let turn = if self.mirror { -self.at.turn } else { self.at.turn };
        let mut d = match &self.what {
            What::Words(w) => w.draw(side, turn, kept)?,
            What::Sticker(s) => s.draw(self.at.w * side, turn, kept)?,
            What::Month(m) => m.draw(self.at.w * side, turn, kept)?,
            What::Newer(_) => Drawn::default(),
        };
        if self.mirror {
            d.left = -d.left - d.width as i32;
            for row in d.rgba.chunks_exact_mut((d.width as usize * 4).max(4)) {
                let n = row.len() / 4;
                for i in 0..n / 2 { for k in 0..4 { row.swap(i * 4 + k, (n - 1 - i) * 4 + k); } }
            }
        }
        if self.opacity < 1.0 { for p in d.rgba.chunks_exact_mut(4) { p[3] = (f32::from(p[3]) * self.opacity).round() as u8; } }
        Ok(d)
    }
}

/// Laid on a picture with its middle at `x`, `y`.
pub fn put(img: &mut RgbImage, d: &Drawn, x: f32, y: f32) {
    let (left, top) = (x.round() as i64 + i64::from(d.left), y.round() as i64 + i64::from(d.top));
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let (x0, x1) = ((-left).clamp(0, i64::from(d.width)), (w - left).clamp(0, i64::from(d.width)));
    for row in (-top).clamp(0, i64::from(d.height))..(h - top).clamp(0, i64::from(d.height)) {
        for col in x0..x1 {
            let i = (row as usize * d.width as usize + col as usize) * 4;
            let a = u32::from(d.rgba[i + 3]);
            if a == 0 { continue; }
            let p = img.get_pixel_mut((left + col) as u32, (top + row) as u32);
            for k in 0..3 { p.0[k] = ((u32::from(d.rgba[i + k]) * a + u32::from(p.0[k]) * (255 - a) + 127) / 255) as u8; }
        }
    }
}

/// "#RRGGBB" or "#RRGGBBAA"
pub fn colour(c: &str) -> Option<[u8; 4]> {
    let hex = c.strip_prefix('#').filter(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(if hex.len() == 6 { (v << 8 | 0xff).to_be_bytes() } else { v.to_be_bytes() })
}
pub(crate) fn a_colour(c: &str) -> Result<[u8; 4], String> { colour(c).ok_or_else(|| "not a colour".into()) }
