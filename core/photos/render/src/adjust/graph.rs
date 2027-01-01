//! The graph of light (photos.md, Adjust: the spec): how many of a picture's
//! pixels are of each level, and how much of it is lost at either end.
use image::RgbImage;
use serde_json::{json, Value};

enum End { Dark, Bright }
fn lost([r, g, b]: [u8; 3]) -> Option<End> {
    if [r, g, b] == [0; 3] { return Some(End::Dark); }
    (r == 255 && g == 255 || g == 255 && b == 255 || r == 255 && b == 255).then_some(End::Bright)
}

/// The same picture with what is lost in it painted over: red where it is at
/// its brightest, blue where it is black.
pub fn painted(img: &mut RgbImage) {
    for p in img.pixels_mut() {
        match lost(p.0) { Some(End::Dark) => p.0 = [40, 90, 255], Some(End::Bright) => p.0 = [255, 40, 40], None => {} }
    }
}

pub struct Graph {
    /// light, red, green, blue: of each level from 0 to 255 how many
    pub levels: [[u32; 256]; 4],
    /// the parts of it, 0 to 1, that are black and nothing else, and where a
    /// colour is at its end, so that what was lighter still is lost
    pub dark: f32,
    pub bright: f32,
}

impl Graph {
    pub fn of(img: &RgbImage) -> Self {
        let (mut levels, mut dark, mut bright) = ([[0u32; 256]; 4], 0u32, 0u32);
        for p in img.pixels() {
            let [r, g, b] = p.0;
            let l = (u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10_000;
            for (k, v) in [l as usize, r.into(), g.into(), b.into()].into_iter().enumerate() { levels[k][v.min(255)] += 1; }
            match lost(p.0) { Some(End::Dark) => dark += 1, Some(End::Bright) => bright += 1, None => {} }
        }
        let n = (img.width() * img.height()).max(1) as f32;
        Self { levels, dark: dark as f32 / n, bright: bright as f32 / n }
    }
    fn mean(&self, k: usize) -> f64 {
        let (n, s) = self.levels[k].iter().enumerate().fold((0u64, 0u64), |(n, s), (i, c)| (n + u64::from(*c), s + i as u64 * u64::from(*c)));
        (s as f64 / n.max(1) as f64).round()
    }
    /// For a program: the parts lost in hundredths, the means by level.
    pub fn said(&self) -> Value {
        let part = |v: f32| (f64::from(v) * 10_000.0).round() / 100.0;
        json!({ "lost": { "dark": part(self.dark), "bright": part(self.bright) }, "average": { "light": self.mean(0), "red": self.mean(1), "green": self.mean(2), "blue": self.mean(3) } })
    }
}
