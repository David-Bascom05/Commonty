//! The shapes a collage may have: posts and stories in pixels, paper in
//! millimetres at 300 dots to the inch, with a bleed where a printer cuts.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit { #[default] Px, Mm }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub unit: Unit,
    /// drawn past each edge, in the same unit, for a printer to cut off
    #[serde(default, skip_serializing_if = "none")]
    pub bleed: f32,
}
fn none(v: &f32) -> bool { *v == 0.0 }

const DPI: f32 = 300.0;
const MM: f32 = 25.4;
/// A side of a picture at most, and all its pixels
const MOST_SIDE: f32 = 20_000.0;
const MOST_PIXELS: f32 = 150e6;

impl Size {
    pub fn px(w: f32, h: f32) -> Self { Self { w, h, unit: Unit::Px, bleed: 0.0 } }
    pub fn mm(w: f32, h: f32) -> Self { Self { w, h, unit: Unit::Mm, bleed: 0.0 } }

    pub fn check(&self) -> Result<(), String> {
        let one = |v: f32| v.is_finite() && v > 0.0;
        let bad = || Err("a collage of no shape a picture can have".to_string());
        if !one(self.w) || !one(self.h) || !self.bleed.is_finite() || self.bleed < 0.0 || self.bleed > self.w.min(self.h) / 4.0 { return bad(); }
        let (w, h) = self.pixels();
        let long = self.w.max(self.h) / self.w.min(self.h);
        if w.min(h) < 64 || w.max(h) as f32 > MOST_SIDE || w as f32 * h as f32 > MOST_PIXELS || long > 20.0 { return bad(); }
        Ok(())
    }

    /// Dots to one of its units.
    pub fn dots(&self) -> f32 { match self.unit { Unit::Px => 1.0, Unit::Mm => DPI / MM } }
    /// Its pixels when it is saved, without the bleed.
    pub fn pixels(&self) -> (u32, u32) { let d = self.dots(); ((self.w * d).round() as u32, (self.h * d).round() as u32) }
    /// Its page in a PDF, in points, without the bleed: 72 to the inch on
    /// paper; what is made for a screen is 150 dots to the inch.
    pub fn points(&self) -> f32 { match self.unit { Unit::Px => 72.0 / 150.0, Unit::Mm => 72.0 / MM } }
    pub fn aspect(&self) -> f32 { self.w / self.h }

    /// By its name, or "1080x1350", "210x297mm", "210x297mm+3" with a bleed.
    pub fn read(text: &str) -> Result<Size, String> {
        let t = text.trim().to_ascii_lowercase();
        if let Some(n) = sizes().iter().find(|s| s.id == t) { return Ok(n.size.clone()); }
        let bad = || format!("no size is named {}", text.chars().take(40).collect::<String>());
        let (t, bleed) = match t.split_once('+') { Some((a, b)) => (a.to_string(), b.trim_end_matches("mm").parse::<f32>().map_err(|_| bad())?), None => (t, 0.0) };
        let (t, unit) = match t.strip_suffix("mm") { Some(r) => (r, Unit::Mm), None => (t.strip_suffix("px").unwrap_or(&t), Unit::Px) };
        let (w, h) = t.split_once('x').and_then(|(w, h)| Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))).ok_or_else(bad)?;
        let s = Size { w, h, unit, bleed };
        s.check()?;
        Ok(s)
    }
}

/// A shape the window offers by name.
pub struct Named { pub id: &'static str, pub name: &'static str, pub kind: &'static str, pub size: Size }

pub fn sizes() -> &'static [Named] {
    use std::sync::LazyLock;
    static ALL: LazyLock<Vec<Named>> = LazyLock::new(|| {
        let n = |id, name, kind, size| Named { id, name, kind, size };
        vec![
            n("square", "Square", "Screen", Size::px(2160.0, 2160.0)),
            n("post", "Post", "Screen", Size::px(2160.0, 2700.0)),
            n("story", "Story", "Screen", Size::px(2160.0, 3840.0)),
            n("wide", "Wide", "Screen", Size::px(3840.0, 2160.0)),
            n("phone", "Phone wallpaper", "Screen", Size::px(1440.0, 3120.0)),
            n("desktop", "Computer wallpaper", "Screen", Size::px(3840.0, 2400.0)),
            n("strip", "Chat strip", "Screen", Size::px(1080.0, 5400.0)),
            n("a4", "A4", "Print", Size::mm(210.0, 297.0)),
            n("a4-wide", "A4 on its side", "Print", Size::mm(297.0, 210.0)),
            n("a5", "A5", "Print", Size::mm(148.0, 210.0)),
            n("letter", "Letter", "Print", Size::mm(215.9, 279.4)),
            n("letter-wide", "Letter on its side", "Print", Size::mm(279.4, 215.9)),
            n("10x15", "10 × 15 cm", "Print", Size::mm(100.0, 150.0)),
            n("15x10", "15 × 10 cm", "Print", Size::mm(150.0, 100.0)),
            n("13x18", "13 × 18 cm", "Print", Size::mm(130.0, 180.0)),
            n("20x20", "20 × 20 cm", "Print", Size::mm(200.0, 200.0)),
            n("30x40", "30 × 40 cm", "Print", Size::mm(300.0, 400.0)),
        ]
    });
    &ALL
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_size_is_read_by_name_or_by_its_sides() {
        assert_eq!(Size::read("A4").unwrap().pixels(), (2480, 3508));
        assert_eq!(Size::read("1080x1350").unwrap(), Size::px(1080.0, 1350.0));
        let s = Size::read("210x297mm+3").unwrap();
        assert_eq!((s.unit, s.bleed), (Unit::Mm, 3.0));
        for bad in ["", "a9000", "0x10", "99999x99999", "100x100000", "10x10", "nanx5", "infx5", "210x297mm+300"] { assert!(Size::read(bad).is_err(), "{bad}"); }
        for s in sizes() { s.size.check().unwrap(); }
    }
}
