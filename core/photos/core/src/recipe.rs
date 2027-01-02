//! An edit is a small recipe applied when a photo is shown (photos.md,
//! Editing): the original is never touched, and no recipe is Revert.
//! Positions are fractions of the picture after rotating and cropping, so a
//! recipe fits any size the photo is shown at.
use crate::tools::{self, Tool};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    // quarter turns clockwise, 0 to 3
    #[serde(default)]
    pub turns: u8,
    #[serde(default)]
    pub flip: bool,
    // degrees, -45 to 45
    #[serde(default)]
    pub straighten: f32,
    #[serde(default)]
    pub crop: Option<Rect>,
    // each -1 to 1, 0 unchanged
    #[serde(default)]
    pub brightness: f32,
    #[serde(default)]
    pub contrast: f32,
    #[serde(default)]
    pub warmth: f32,
    #[serde(default)]
    pub saturation: f32,
    // versions before it leave it out of an entry they write
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    // a video's kept part, in milliseconds
    #[serde(default)]
    pub trim: Option<(u32, u32)>,
    #[serde(default)]
    pub markup: Vec<Mark>,
    /// The tools that have a version each, by their names (tools.rs). One that
    /// is set to nothing is left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, Tool>,
    /// What a later version keeps here: never read, never lost.
    #[serde(flatten, deserialize_with = "tools::map")]
    pub other: Map<String, Value>,
}

/// One of `FILTERS`, over the adjustments. A name this version does not know
/// (a later one's) reads, and shows the photo without it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub name: String,
    // 0 to 1
    pub strength: f32,
}

/// A step of a filter: the CSS filter function of that name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look { Brightness, Contrast, Saturate, Sepia, Grayscale }

/// Each filter's steps at its full strength, in their order. The editor's are
/// the same (app/web/screens/photos/filters.js; tests/web holds them to it).
pub const FILTERS: [(&str, &[(Look, f32)]); 9] = [
    ("Vivid", &[(Look::Contrast, 1.12), (Look::Saturate, 1.45)]),
    ("Bright", &[(Look::Brightness, 1.14), (Look::Saturate, 1.08)]),
    ("Warm", &[(Look::Brightness, 1.03), (Look::Saturate, 1.2), (Look::Sepia, 0.28)]),
    ("Soft", &[(Look::Brightness, 1.07), (Look::Contrast, 0.86), (Look::Saturate, 0.92)]),
    ("Faded", &[(Look::Brightness, 1.1), (Look::Contrast, 0.78), (Look::Saturate, 0.72)]),
    ("Vintage", &[(Look::Brightness, 1.05), (Look::Contrast, 0.92), (Look::Saturate, 0.9), (Look::Sepia, 0.42)]),
    ("Sepia", &[(Look::Sepia, 0.9)]),
    ("Mono", &[(Look::Grayscale, 1.0)]),
    ("Noir", &[(Look::Brightness, 0.95), (Look::Grayscale, 1.0), (Look::Contrast, 1.45)]),
];

impl Filter {
    /// Its steps at its strength.
    pub fn looks(&self) -> Vec<(Look, f32)> {
        let all = FILTERS.iter().find(|(n, _)| *n == self.name).map_or(&[][..], |(_, l)| l);
        all.iter().map(|&(l, full)| {
            let none = if matches!(l, Look::Sepia | Look::Grayscale) { 0.0 } else { 1.0 };
            (l, none + (full - none) * self.strength)
        }).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A layer of markup, drawn in order. `opacity` is 0 to 1; without one a
/// mark is solid, a highlighter 45 %.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", remote = "Self")]
pub enum Mark {
    Pen { points: Vec<Point>, color: String, width: f32, #[serde(default)] highlighter: bool, #[serde(default, skip_serializing_if = "Option::is_none")] opacity: Option<f32> },
    Text { at: Point, text: String, color: String, size: f32, #[serde(default, skip_serializing_if = "Option::is_none")] opacity: Option<f32> },
    Arrow { from: Point, to: Point, color: String, width: f32, #[serde(default, skip_serializing_if = "Option::is_none")] opacity: Option<f32> },
    Rect { rect: Rect, color: String, width: f32, #[serde(default, skip_serializing_if = "Option::is_none")] opacity: Option<f32> },
    Ellipse { rect: Rect, color: String, width: f32, #[serde(default, skip_serializing_if = "Option::is_none")] opacity: Option<f32> },
    /// The photo under it made unreadable; `size`: how far, a fraction of the
    /// picture's width. Never in an entry (`solid`): versions before it could
    /// not read one.
    Blur { rect: Rect, size: f32 },
    /// Words, a sticker, a cover (put.rs).
    #[serde(skip)]
    Put(crate::put::Put),
    /// A later version's, or one with more to it than this version knows:
    /// kept `whole` as it came, and drawn as the `near`est this version can.
    #[serde(skip)]
    Newer { whole: Map<String, Value>, near: Option<Box<Mark>> },
}

// the derived ones, and round them what keeps a later version's mark whole
impl Serialize for Mark {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self { Mark::Newer { whole, .. } => whole.serialize(s), Mark::Put(p) => p.whole.serialize(s), m => Mark::serialize(m, s) }
    }
}
impl<'de> Deserialize<'de> for Mark {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let whole = tools::map(d)?;
        if let Some(p) = crate::put::Put::of(&whole) { return Ok(Mark::Put(p)); }
        let near = Mark::deserialize(Value::Object(whole.clone())).ok();
        let said = near.as_ref().and_then(|m| serde_json::to_value(m).ok());
        let known = said.as_ref().and_then(Value::as_object).is_some_and(|k| whole.iter().all(|(n, v)| v.is_null() || k.contains_key(n)));
        match near {
            Some(m) if known => Ok(m),
            // a known kind that does not read is no later version's: refused
            None if whole.get("kind").and_then(Value::as_str).is_none_or(|k| KINDS.contains(&k) || crate::put::KINDS.contains(&k)) => Err(serde::de::Error::custom("a mark that does not read")),
            near => Ok(Mark::Newer { whole, near: near.map(Box::new) }),
        }
    }
}
const KINDS: [&str; 6] = ["pen", "text", "arrow", "rect", "ellipse", "blur"];

impl Mark {
    /// The mark itself where it is one of this version's that is only held
    /// where it is, else as it came.
    pub fn plain(&self) -> &Mark { match self { Mark::Newer { whole, near: Some(m) } if crate::put::only_locked(whole, m) => m, m => m } }
    /// How solid it is drawn, 0 to 1.
    pub fn alpha(&self) -> f32 {
        match self {
            Mark::Pen { highlighter: true, opacity, .. } => opacity.unwrap_or(0.45),
            Mark::Blur { .. } | Mark::Put(_) => 1.0, // (words and stickers have their own)
            Mark::Newer { near, .. } => near.as_ref().map_or(1.0, |m| m.alpha()),
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => opacity.unwrap_or(1.0),
        }
    }
    /// The opacity it was given, if it was.
    pub fn opacity(&self) -> Option<f32> {
        match self {
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => *opacity,
            Mark::Blur { .. } | Mark::Put(_) | Mark::Newer { .. } => None,
        }
    }
    pub fn set_opacity(&mut self, to: Option<f32>) {
        match self {
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => *opacity = to,
            Mark::Blur { .. } | Mark::Put(_) | Mark::Newer { .. } => {}
        }
    }
    // what a version that knows no blur draws in its place: a cover over all
    // of it, in strokes up and down. Never nothing: what was blurred would show
    pub(crate) fn covered(&self) -> Option<Mark> {
        let Mark::Blur { rect: r, .. } = self else { return None };
        // cut at the picture's edge
        let (x0, y0, x1, y1) = (r.x.clamp(0.0, 1.0), r.y.clamp(0.0, 1.0), (r.x + r.w).clamp(0.0, 1.0), (r.y + r.h).clamp(0.0, 1.0));
        if x0 >= x1 || y0 >= y1 { return None; }
        let r = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
        let n = (r.w / 0.02).ceil().max(1.0) as usize;
        let points = (0..=n).flat_map(|i| {
            let x = (r.x + r.w * i as f32 / n as f32).clamp(0.0, 1.0);
            let (top, foot) = (r.y.clamp(0.0, 1.0), (r.y + r.h).clamp(0.0, 1.0));
            if i % 2 == 0 { [Point { x, y: top }, Point { x, y: foot }] } else { [Point { x, y: foot }, Point { x, y: top }] }
        }).collect();
        Some(Mark::Pen { points, color: "#5A6672".into(), width: 0.03, highlighter: false, opacity: None })
    }

    /// As an entry keeps it, for every version: solid, a blur as a cover, and
    /// only what of it is in the picture: nothing of one wholly outside, the
    /// lines of one that crosses the edge cut there (a shape's outline too).
    /// Text whose start is outside cannot be said there, and is left out. By
    /// plain sums alone, so every device makes the same of it (marks.rs, `held`).
    pub fn kept(&self) -> Vec<Mark> {
        let mut m = self.plain().clone();
        m.set_opacity(None);
        match &mut m {
            Mark::Pen { width: v, .. } | Mark::Arrow { width: v, .. } | Mark::Rect { width: v, .. } | Mark::Ellipse { width: v, .. } | Mark::Text { size: v, .. } => *v = v.min(0.5),
            Mark::Blur { .. } => return self.covered().into_iter().collect(),
            Mark::Put(p) => return p.kept().into_iter().collect(),
            Mark::Newer { .. } => return vec![m],
        }
        let within = |p: &Point| unit(p.x) && unit(p.y);
        let boxed = |r: &Rect| within(&Point { x: r.x, y: r.y }) && r.x + r.w <= 1.0001 && r.y + r.h <= 1.0001;
        let (line, color, width, highlighter) = match &m {
            Mark::Pen { points, color, width, highlighter, .. } => {
                if points.iter().all(within) { return vec![m]; }
                (points.clone(), color, *width, *highlighter)
            }
            Mark::Text { at, .. } => return if within(at) { vec![m] } else { vec![] },
            Mark::Arrow { from, to, color, width, .. } => {
                if within(from) && within(to) { return vec![m]; }
                // its head is in the picture: an arrow still, from the edge
                if within(to) {
                    return cut(*from, *to).map(|(a, _)| Mark::Arrow { from: a, to: *to, color: color.clone(), width: *width, opacity: None }).into_iter().collect();
                }
                (vec![*from, *to], color, *width, false)
            }
            Mark::Rect { rect: r, color, width, .. } => {
                if boxed(r) { return vec![m]; }
                let p = |x, y| Point { x: r.x + r.w * x, y: r.y + r.h * y };
                (vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0), p(0.0, 0.0)], color, *width, false)
            }
            Mark::Ellipse { rect: r, color, width, .. } => {
                if boxed(r) { return vec![m]; }
                (round(r), color, *width, false)
            }
            Mark::Blur { .. } | Mark::Put(_) | Mark::Newer { .. } => return vec![],
        };
        runs(&line).into_iter().map(|points| Mark::Pen { points, color: color.clone(), width, highlighter, opacity: None }).collect()
    }
}

// what of the line from `a` to `b` is in the picture
fn cut(a: Point, b: Point) -> Option<(Point, Point)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (d, room) in [(-dx, a.x), (dx, 1.0 - a.x), (-dy, a.y), (dy, 1.0 - a.y)] {
        if d == 0.0 {
            if room < 0.0 { return None; }
        } else if d < 0.0 { from = from.max(room / d); } else { to = to.min(room / d); }
    }
    if from >= to { return None; }
    let at = |t: f32| if t == 0.0 { a } else if t == 1.0 { b } else { Point { x: (a.x + dx * t).clamp(0.0, 1.0), y: (a.y + dy * t).clamp(0.0, 1.0) } };
    Some((at(from), at(to)))
}

// a line's stretches in the picture
fn runs(line: &[Point]) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = Vec::new();
    let mut open = false; // the last one goes on where the next piece starts
    for w in line.windows(2) {
        let Some((a, b)) = cut(w[0], w[1]) else { open = false; continue };
        match out.last_mut().filter(|_| open && a == w[0]) {
            Some(run) => run.push(b),
            None => out.push(vec![a, b]),
        }
        open = b == w[1];
    }
    out
}

// an ellipse as a line of 128 pieces, without sines: those differ by device
fn round(r: &Rect) -> Vec<Point> {
    let (cx, cy, rx, ry) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0, r.h / 2.0);
    let quarter = |i: usize| { let t = i as f32 / 32.0; let d = 1.0 + t * t; ((1.0 - t * t) / d, 2.0 * t / d) };
    (0..=128).map(|i| {
        let (c, s) = quarter(i % 32);
        let (x, y) = match (i / 32) % 4 { 0 => (c, s), 1 => (-s, c), 2 => (-c, -s), _ => (s, -c) };
        Point { x: cx + rx * x, y: cy + ry * y }
    }).collect()
}

// what the tools, and what is not known, may take together
const MOST_MORE: usize = 256 << 10;
const MOST_TOOLS: usize = 64;
const MOST_MARKS: usize = 500;
const MOST_POINTS: usize = 20_000;

fn unknown_hides(m: &Mark) -> bool { matches!(m.plain(), Mark::Newer { whole, near } if whole.get("hides") == Some(&Value::Bool(true)) || matches!(near.as_deref(), Some(Mark::Blur { .. }))) }
fn unit(v: f32) -> bool { v.is_finite() && (0.0..=1.0).contains(&v) }
pub(crate) fn colour(c: &str) -> bool { c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) }
// how far off the whole photo a mark's place may be, in its widths: marks stay
// where they were drawn when the photo is cropped
const FAR: f32 = 100.0;
/// The least a blur is: less would leave words to be read.
pub const LEAST_BLUR: f32 = 0.005;

impl Recipe {
    pub fn is_empty(&self) -> bool { *self == Recipe::default() }

    /// As an entry keeps it, for every version (`Mark::kept`).
    pub fn solid(self) -> Self {
        let markup = self.markup.iter().flat_map(Mark::kept).collect();
        Self { markup, ..self }
    }

    /// The size in pixels it leaves of a picture `w` by `h`, and where in the
    /// turned one that is: left, top, width, height.
    pub fn frame(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let (w, h) = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        let Some(r) = self.crop else { return (0, 0, w, h) };
        let one = |at: f32, part: f32, n: u32| {
            let from = ((at * n as f32).floor().max(0.0) as u32).min(n.saturating_sub(1));
            (from, ((part * n as f32).round() as u32).clamp(1, (n - from).max(1)))
        };
        let ((x, cw), (y, ch)) = (one(r.x, r.w, w), one(r.y, r.h, h));
        (x, y, cw, ch)
    }

    /// Whether something in the photo is hidden by it: blurred, or by a tool
    /// that says so.
    pub fn blurs(&self) -> bool { self.markup.iter().any(|m| matches!(m.plain(), Mark::Blur { .. }) || matches!(m, Mark::Put(p) if p.hides())) || self.hides() }
    // by a tool or a later version's mark
    fn hides(&self) -> bool { self.tools.values().any(|t| t.hides) || self.markup.iter().any(unknown_hides) }

    /// A tool as it is set, if this version can draw it.
    pub fn tool(&self, name: &str) -> Option<&Tool> { self.tools.get(name).filter(|t| tools::spec(name).is_some_and(|s| t.v <= s.version)) }
    /// A tool set, or with None taken out.
    pub fn set(&mut self, name: &str, to: Option<Tool>) {
        match to { Some(t) => { self.tools.insert(name.into(), t); } None => { self.tools.remove(name); } }
    }

    /// What of it needs a newer version of the app, by name: kept, and not
    /// drawn here (a mark: as near as this version can).
    pub fn newer(&self) -> Vec<String> {
        let tools = self.tools.keys().filter(|n| self.tool(n).is_none()).cloned();
        let marks = self.markup.iter().filter_map(|m| match m.plain() { Mark::Newer { whole, .. } => Some(whole.get("kind")?.as_str()?.to_string()), _ => None });
        let filter = self.filter.iter().filter(|f| !FILTERS.iter().any(|(n, _)| *n == f.name)).map(|f| f.name.clone());
        tools.chain(marks).chain(filter).chain(self.other.iter().filter(|(_, v)| !v.is_null()).map(|(k, _)| k.clone())).collect()
    }
    /// What it hides and this version cannot draw, if anything: such a photo
    /// is not shown, for what is hidden would be. A blur's place is unknown too
    /// where the perspective is.
    pub fn uncovers(&self) -> bool {
        self.tools.iter().any(|(n, t)| (t.hides || (n == crate::frame::TOOL && self.blurs())) && self.tool(n).is_none()) || self.markup.iter().any(unknown_hides)
    }

    /// A recipe from the window is checked before it is kept.
    pub fn check(&self) -> Result<(), String> {
        let bad = |what: &str| Err(format!("an edit with a bad {what}"));
        if self.turns > 3 { return bad("turn"); }
        if !self.straighten.is_finite() || self.straighten.abs() > 45.0 { return bad("straightening"); }
        for v in [self.brightness, self.contrast, self.warmth, self.saturation] {
            if !v.is_finite() || v.abs() > 1.0 { return bad("adjustment"); }
        }
        if let Some(f) = &self.filter {
            if !unit(f.strength) || !FILTERS.iter().any(|(n, _)| *n == f.name) { return bad("filter"); }
        }
        if let Some(r) = self.crop {
            if ![r.x, r.y, r.w, r.h].into_iter().all(unit) || r.w <= 0.0 || r.h <= 0.0 || r.x + r.w > 1.0001 || r.y + r.h > 1.0001 {
                return bad("crop");
            }
        }
        // one not known is kept as it came: nothing here reads it
        if self.tools.len() > MOST_TOOLS { return bad("tool"); }
        for (name, t) in &self.tools {
            let named = (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !named || t.v == 0 { return bad("tool"); }
            if let (Some(s), Some(t)) = (tools::spec(name), self.tool(name)) { (s.check)(t).map_err(|e| format!("{name}: {e}"))?; }
        }
        let long = |v: serde_json::Result<String>| v.map_or(usize::MAX, |s| s.len());
        let marks: usize = self.markup.iter().filter(|m| matches!(m, Mark::Newer { .. } | Mark::Put(_))).map(|m| long(serde_json::to_string(m))).sum();
        if long(serde_json::to_string(&self.tools)).saturating_add(long(serde_json::to_string(&self.other))).saturating_add(marks) > MOST_MORE { return bad("size"); }
        if let Some((a, b)) = self.trim { if a >= b { return bad("trim"); } }
        if self.markup.len() > MOST_MARKS { return bad("markup"); }
        // places and sizes are fractions of what the crop leaves, so they are
        // held to the whole photo's: a mark may lie outside the crop
        let c = self.crop.unwrap_or(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        let place = |x: f32, y: f32| (c.x + x * c.w).abs() <= FAR && (c.y + y * c.h).abs() <= FAR;
        let boxed = |r: &Rect| place(r.x, r.y) && r.w >= 0.0 && r.h >= 0.0 && place(r.x + r.w, r.y + r.h);
        let size = |v: f32| v > 0.0 && v * c.w <= 0.5001;
        let mut points = 0;
        for m in &self.markup {
            let ok = match m {
                Mark::Pen { points: p, color, width, .. } => { points += p.len(); !p.is_empty() && p.iter().all(|p| place(p.x, p.y)) && colour(color) && size(*width) }
                Mark::Text { at, text, color, size: s, .. } => place(at.x, at.y) && !text.is_empty() && text.len() <= 1000 && colour(color) && size(*s),
                Mark::Arrow { from, to, color, width, .. } => place(from.x, from.y) && place(to.x, to.y) && colour(color) && size(*width),
                Mark::Rect { rect, color, width, .. } | Mark::Ellipse { rect, color, width, .. } =>
                    boxed(rect) && colour(color) && size(*width),
                Mark::Blur { rect, size: s } => boxed(rect) && size(*s) && *s >= LEAST_BLUR,
                Mark::Put(p) => p.check(&place),
                // what is drawn of it is held to what its kind is
                Mark::Newer { near, .. } => near.as_ref().is_none_or(|m| Recipe { crop: self.crop, markup: vec![(**m).clone()], ..Recipe::default() }.check().is_ok()),
            };
            if !ok || !unit(m.alpha()) { return bad("markup"); }
        }
        if points > MOST_POINTS { return bad("markup"); }
        Ok(())
    }

    /// The colour adjustments on RGBA pixels, as the viewer shows them and
    /// an export writes them. Geometry and markup are drawn by the window.
    pub fn adjust(&self, rgba: &mut [u8]) {
        if self.brightness == 0.0 && self.contrast == 0.0 && self.warmth == 0.0 && self.saturation == 0.0 { return; }
        let (b, c, w, s) = (self.brightness, 1.0 + self.contrast, self.warmth * 0.12, 1.0 + self.saturation);
        for px in rgba.chunks_exact_mut(4) {
            let mut v = [px[0], px[1], px[2]].map(|x| f32::from(x) / 255.0);
            for x in v.iter_mut() { *x = (*x - 0.5) * c + 0.5 + b * 0.5; }
            v[0] += w;
            v[2] -= w;
            let grey = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            for (i, x) in v.iter().enumerate() { px[i] = ((grey + (x - grey) * s).clamp(0.0, 1.0) * 255.0).round() as u8; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_are_checked_and_revert_is_no_recipe() {
        assert!(Recipe::default().is_empty());
        let mut r = Recipe { turns: 1, crop: Some(Rect { x: 0.1, y: 0.1, w: 0.8, h: 0.5 }), brightness: 0.2, ..Default::default() };
        r.markup.push(Mark::Arrow { from: Point { x: 0.1, y: 0.2 }, to: Point { x: 0.5, y: 0.5 }, color: "#ff3b30".into(), width: 0.01, opacity: Some(0.5) });
        r.markup.push(Mark::Text { at: Point { x: 0.2, y: 0.8 }, text: "here".into(), color: "#ffffff".into(), size: 0.05, opacity: None });
        r.check().unwrap();
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"kind\":\"arrow\""));
        // one kept without an opacity is as solid as it was drawn
        assert_eq!(json.matches("opacity").count(), 1);
        let kept: Mark = serde_json::from_str(r##"{"kind":"pen","points":[{"x":0.5,"y":0.5}],"color":"#ffcc00","width":0.03,"highlighter":true}"##).unwrap();
        assert_eq!((kept.alpha(), r.markup[0].alpha(), r.markup[1].alpha()), (0.45, 0.5, 1.0));
        assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), r);
        for bad in [Recipe { turns: 4, ..Default::default() }, Recipe { brightness: f32::NAN, ..Default::default() },
            Recipe { crop: Some(Rect { x: 0.5, y: 0.0, w: 0.6, h: 1.0 }), ..Default::default() },
            Recipe { trim: Some((5, 5)), ..Default::default() },
            Recipe { markup: vec![Mark::Pen { points: vec![], color: "#000000".into(), width: 0.01, highlighter: true, opacity: None }], ..Default::default() },
            Recipe { markup: vec![Mark::Pen { points: vec![Point { x: 0.5, y: 0.5 }], color: "#000000".into(), width: 0.01, highlighter: false, opacity: Some(1.5) }], ..Default::default() },
            Recipe { markup: vec![Mark::Rect { rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, color: "red".into(), width: 0.01, opacity: None }], ..Default::default() }] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_blur_is_kept_as_a_cover_every_version_reads() {
        let blur = |size| Recipe { markup: vec![Mark::Blur { rect: Rect { x: 0.25, y: 0.1, w: 0.5, h: 0.8 }, size }], ..Default::default() };
        blur(0.02).check().unwrap();
        assert!(blur(0.02).blurs() && !blur(0.02).solid().blurs());
        for bad in [0.0, 0.001, 0.6, f32::NAN] { assert!(blur(bad).check().is_err(), "{bad}"); }
        let kept = blur(0.02).solid();
        kept.check().unwrap();
        let json = serde_json::to_value(&kept).unwrap();
        assert_eq!((json["markup"].as_array().unwrap().len(), json["markup"][0]["kind"].as_str()), (1, Some("pen")));
        // strokes nearer than they are wide, over its whole width and height
        let Mark::Pen { points, width, opacity: None, highlighter: false, .. } = &kept.markup[0] else { panic!("not a cover") };
        assert!(points.windows(2).all(|p| (p[1].x - p[0].x).abs() < *width / 1.4));
        assert_eq!((points[0].x, points[points.len() - 1].x), (0.25, 0.75));
        assert!(points.chunks(2).all(|p| (p[0].y - p[1].y).abs() > 0.79));
    }

    #[test]
    fn an_entry_keeps_what_of_a_mark_is_in_the_picture_and_nothing_else() {
        let p = |x, y| Point { x, y };
        let pen = |points: &[Point]| Mark::Pen { points: points.to_vec(), color: "#ff0000".into(), width: 0.01, highlighter: false, opacity: None };
        let rect = |x, y, w, h| Mark::Rect { rect: Rect { x, y, w, h }, color: "#ff0000".into(), width: 0.01, opacity: None };
        let oval = |x, y, w, h| Mark::Ellipse { rect: Rect { x, y, w, h }, color: "#ff0000".into(), width: 0.01, opacity: None };
        let arrow = |from, to| Mark::Arrow { from, to, color: "#ff0000".into(), width: 0.01, opacity: None };
        let text = |x| Mark::Text { at: p(x, 0.5), text: "here".into(), color: "#ff0000".into(), size: 0.05, opacity: None };
        let blur = |x, y, w, h| Mark::Blur { rect: Rect { x, y, w, h }, size: 0.02 };
        // inside: as they are
        for m in [pen(&[p(0.1, 0.1), p(1.0, 0.9)]), rect(0.0, 0.0, 1.0, 1.0), oval(0.2, 0.2, 0.3, 0.3), arrow(p(0.1, 0.1), p(0.9, 0.9)), text(0.5)] { assert_eq!(m.kept(), [m]); }
        // wholly outside, or all round it
        for m in [pen(&[p(1.2, 0.1), p(1.2, 0.9)]), pen(&[p(-0.5, 0.2)]), pen(&[p(-0.9, 0.5), p(0.5, -0.9)]), rect(1.1, 0.2, 0.5, 0.5), rect(-1.0, -1.0, 3.0, 3.0), oval(-2.0, 0.0, 1.0, 1.0),
            oval(-2.0, -2.0, 5.0, 5.0), arrow(p(1.1, 0.5), p(2.0, 0.5)), text(-0.1), blur(1.0, 0.0, 0.5, 1.0), blur(-1.0, 0.2, 0.9, 0.2)] {
            Recipe { markup: vec![m.clone()], ..Default::default() }.check().unwrap();
            assert!(m.kept().is_empty(), "{m:?}: {:?}", m.kept());
        }
        // across the edge: cut there, no line along it
        assert_eq!(pen(&[p(0.5, 0.5), p(1.5, 0.5), p(1.5, 0.75), p(0.5, 0.75)]).kept(), [pen(&[p(0.5, 0.5), p(1.0, 0.5)]), pen(&[p(1.0, 0.75), p(0.5, 0.75)])]);
        assert_eq!(rect(0.5, 0.25, 1.0, 0.5).kept(), [pen(&[p(0.5, 0.25), p(1.0, 0.25)]), pen(&[p(1.0, 0.75), p(0.5, 0.75), p(0.5, 0.25)])]);
        assert_eq!(arrow(p(-1.0, 0.5), p(0.5, 0.5)).kept(), [arrow(p(0.0, 0.5), p(0.5, 0.5))]);
        assert_eq!(arrow(p(0.5, 0.5), p(2.0, 0.5)).kept(), [pen(&[p(0.5, 0.5), p(1.0, 0.5)])], "no head where there is none");
        let half = oval(0.5, 0.25, 1.0, 0.5).kept();
        let on = |m: &Mark| matches!(m, Mark::Pen { points, .. } if points.iter().all(|q| unit(q.x) && unit(q.y) && (((q.x - 1.0) / 0.5).powi(2) + ((q.y - 0.5) / 0.25).powi(2) - 1.0).abs() < 0.01));
        assert!((1..=2).contains(&half.len()) && half.iter().all(on), "{half:?}");
        // a blur's cover reaches the edge it is cut at, and goes no further
        let covers = |m: Mark| match &m.kept()[..] { [Mark::Pen { points, .. }] => (points[0].x, points[points.len() - 1].x), k => panic!("{k:?}") };
        assert_eq!((covers(blur(-0.5, 0.2, 1.0, 0.2)), covers(blur(-1.0, -1.0, 9.0, 9.0))), ((0.0, 0.5), (0.0, 1.0)));
        // whatever is kept is what every version reads
        let crop = Some(Rect { x: 0.4, y: 0.4, w: 0.01, h: 0.01 });
        let wide = Recipe { crop, markup: vec![Mark::Rect { rect: Rect { x: -40.0, y: -40.0, w: 60.0, h: 40.5 }, color: "#ff0000".into(), width: 1.0, opacity: None }], ..Default::default() };
        wide.check().unwrap();
        assert!(wide.solid().markup.iter().all(|m| matches!(m, Mark::Pen { width, points, .. } if *width <= 0.5 && points.iter().all(|q| unit(q.x) && unit(q.y)))));
        for bad in [rect(f32::NAN, 0.0, 1.0, 1.0), rect(0.0, 0.0, -1.0, 1.0), rect(0.0, 0.0, f32::INFINITY, 1.0), pen(&[p(101.0, 0.0)]), arrow(p(0.0, 0.0), p(0.0, -1e9)), text(f32::NAN), blur(0.0, 0.0, 1e9, 1.0)] {
            assert!(Recipe { markup: vec![bad.clone()], ..Default::default() }.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_filter_goes_by_its_strength_and_only_a_known_one_is_saved() {
        let with = |name: &str, strength| Recipe { filter: Some(Filter { name: name.into(), strength }), ..Default::default() };
        for (name, all) in FILTERS {
            with(name, 0.5).check().unwrap();
            assert!(!with(name, 0.5).is_empty());
            assert_eq!(with(name, 1.0).filter.unwrap().looks(), all);
            assert!(with(name, 0.0).filter.unwrap().looks().iter().all(|(l, v)| *v == if matches!(l, Look::Sepia | Look::Grayscale) { 0.0 } else { 1.0 }));
        }
        for bad in [with("Mono", 1.1), with("Mono", f32::NAN), with("url(x)", 1.0)] { assert!(bad.check().is_err()); }
        // a later version's is read, and does nothing
        let later: Recipe = serde_json::from_str(r#"{"filter":{"name":"Later","strength":1.0,"more":2}}"#).unwrap();
        assert!(later.filter.unwrap().looks().is_empty());
        // without one the entry is written as before
        assert!(!serde_json::to_string(&Recipe::default()).unwrap().contains("filter"));
    }

    #[test]
    fn adjustments_move_pixels_the_right_way_and_none_leave_them() {
        let px = [100u8, 120, 140, 255];
        let mut same = px;
        Recipe::default().adjust(&mut same);
        assert_eq!(same, px);
        let mut bright = px;
        Recipe { brightness: 0.5, ..Default::default() }.adjust(&mut bright);
        assert!(bright[..3].iter().zip(&px[..3]).all(|(a, b)| a > b));
        let mut warm = px;
        Recipe { warmth: 1.0, ..Default::default() }.adjust(&mut warm);
        assert!(warm[0] > px[0] && warm[2] < px[2]);
        let mut grey = px;
        Recipe { saturation: -1.0, ..Default::default() }.adjust(&mut grey);
        assert!(grey[0].abs_diff(grey[2]) <= 1);
        assert_eq!(grey[3], 255);
    }
}
