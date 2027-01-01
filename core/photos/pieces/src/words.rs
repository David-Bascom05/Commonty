//! Words with their style: a font, its weight, lines and spacing, an outline,
//! a shadow, a ground, a curve. Lengths are of the letters' size, so that a
//! style looks the same on words of any size; a style is words without text,
//! and can be kept by its name.
use crate::a_colour;
use commonty_fonts::{draw, lay, Align, Drawn, Ink, Shelf, Style};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    #[serde(default)]
    pub text: String,
    /// its id in the shared list (commonty-fonts)
    #[serde(default = "font")]
    pub font: String,
    #[serde(default = "weight")]
    pub weight: u16,
    /// the letters' size, of the page's shorter side
    pub size: f32,
    #[serde(default = "color")]
    pub color: String,
    /// "left", "middle" or "right"
    #[serde(default = "middle")]
    pub align: String,
    /// a line's height
    #[serde(default = "line")]
    pub line: f32,
    /// more room between letters
    #[serde(default, skip_serializing_if = "none")]
    pub spacing: f32,
    /// bent round a circle, -1 to 1
    #[serde(default, skip_serializing_if = "none")]
    pub curve: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<Under>,
    /// no wider than this, of the page's shorter side: longer words get
    /// smaller letters. 0 for any width
    #[serde(default, skip_serializing_if = "none")]
    pub fit: f32,
    /// what a later version keeps here
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}
fn font() -> String { "inter".into() }
fn weight() -> u16 { 400 }
fn color() -> String { "#1B2420".into() }
fn middle() -> String { "middle".into() }
fn line() -> f32 { 1.2 }
fn none(v: &f32) -> bool { *v == 0.0 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline { pub color: String, pub width: f32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow { pub color: String, #[serde(default)] pub x: f32, #[serde(default)] pub y: f32, #[serde(default)] pub soft: f32 }
/// What the words stand on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Under { pub color: String, #[serde(default)] pub more: f32, #[serde(default)] pub round: f32 }

impl Default for Words {
    fn default() -> Self {
        Self { text: String::new(), font: font(), weight: weight(), size: 0.08, color: color(), align: middle(), line: line(), spacing: 0.0, curve: 0.0, outline: None, shadow: None, under: None, fit: 0.0, other: Default::default() }
    }
}

impl Words {
    pub fn check(&self) -> Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        let bad = |what: &str| Err(format!("words with a bad {what}"));
        if self.text.chars().count() > commonty_fonts::MOST { return bad("length"); }
        if self.font.is_empty() || self.font.len() > 64 || !self.font.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { return bad("font"); }
        if !(1..=1000).contains(&self.weight) { return bad("weight"); }
        if !within(self.size, 0.002, 3.0) || !within(self.fit, 0.0, 20.0) { return bad("size"); }
        if !["left", "middle", "right"].contains(&self.align.as_str()) { return bad("alignment"); }
        if !within(self.line, 0.3, 5.0) || !within(self.spacing, -0.5, 3.0) { return bad("spacing"); }
        if !within(self.curve, -1.0, 1.0) { return bad("curve"); }
        a_colour(&self.color)?;
        if let Some(o) = &self.outline { a_colour(&o.color)?; if !within(o.width, 0.0, 0.5) { return bad("outline"); } }
        if let Some(s) = &self.shadow { a_colour(&s.color)?; if !within(s.x, -1.0, 1.0) || !within(s.y, -1.0, 1.0) || !within(s.soft, 0.0, 1.0) { return bad("shadow"); } }
        if let Some(u) = &self.under { a_colour(&u.color)?; if !within(u.more, 0.0, 2.0) || !within(u.round, 0.0, 2.0) { return bad("background"); } }
        Ok(())
    }

    fn style(&self, side: f32) -> Style<'_> {
        let align = match self.align.as_str() { "left" => Align::Left, "right" => Align::Right, _ => Align::Middle };
        Style { font: &self.font, weight: self.weight, size: self.size * side, align, line: self.line, spacing: self.spacing, curve: self.curve }
    }

    /// How wide and high they are, of the page's shorter side.
    pub fn box_of(&self, shelf: &dyn Shelf) -> Result<(f32, f32), String> {
        let (w, h) = self.wide(shelf)?;
        let by = self.by(w);
        Ok((w * by, h * by))
    }
    // the same before they are made to fit
    fn wide(&self, shelf: &dyn Shelf) -> Result<(f32, f32), String> {
        const AT: f32 = 1000.0;
        let l = lay(&self.text, &self.style(AT), shelf)?;
        Ok((l.width / AT, l.height / AT))
    }
    fn by(&self, w: f32) -> f32 { if self.fit > 0.0 && w > self.fit { self.fit / w } else { 1.0 } }

    pub(crate) fn draw(&self, side: f32, turn: f32, shelf: &dyn Shelf) -> Result<Drawn, String> {
        let side = if self.fit > 0.0 { side * self.by(self.wide(shelf)?.0) } else { side };
        let px = self.size * side;
        let laid = lay(&self.text, &self.style(side), shelf)?;
        let ink = Ink {
            color: a_colour(&self.color)?,
            outline: self.outline.as_ref().map(|o| Ok::<_, String>((a_colour(&o.color)?, o.width * px))).transpose()?,
            shadow: self.shadow.as_ref().map(|s| Ok::<_, String>((a_colour(&s.color)?, s.x * px, s.y * px, s.soft * px))).transpose()?,
            ground: self.under.as_ref().map(|u| Ok::<_, String>((a_colour(&u.color)?, u.more * px, u.round * px))).transpose()?,
        };
        draw(&laid, &ink, turn)
    }
}
