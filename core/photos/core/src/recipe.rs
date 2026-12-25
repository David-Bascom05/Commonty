//! An edit is a small recipe applied when a photo is shown (photos.md,
//! Editing): the original is never touched, and no recipe is Revert.
//! Positions are fractions of the picture after rotating and cropping, so a
//! recipe fits any size the photo is shown at.
use serde::{Deserialize, Serialize};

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
#[serde(tag = "kind", rename_all = "lowercase")]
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
}

impl Mark {
    /// How solid it is drawn, 0 to 1.
    pub fn alpha(&self) -> f32 {
        match self {
            Mark::Pen { highlighter: true, opacity, .. } => opacity.unwrap_or(0.45),
            Mark::Blur { .. } => 1.0,
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => opacity.unwrap_or(1.0),
        }
    }
    /// The opacity it was given, if it was.
    pub fn opacity(&self) -> Option<f32> {
        match self {
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => *opacity,
            Mark::Blur { .. } => None,
        }
    }
    pub fn set_opacity(&mut self, to: Option<f32>) {
        match self {
            Mark::Pen { opacity, .. } | Mark::Text { opacity, .. } | Mark::Arrow { opacity, .. } | Mark::Rect { opacity, .. } | Mark::Ellipse { opacity, .. } => *opacity = to,
            Mark::Blur { .. } => {}
        }
    }
    // what a version that knows no blur draws in its place: a cover over all
    // of it, in strokes up and down. Never nothing: what was blurred would show
    fn covered(&self) -> Option<Mark> {
        let Mark::Blur { rect: r, .. } = self else { return None };
        let n = (r.w / 0.02).ceil().max(1.0) as usize;
        let points = (0..=n).flat_map(|i| {
            let x = (r.x + r.w * i as f32 / n as f32).clamp(0.0, 1.0);
            let (top, foot) = (r.y.clamp(0.0, 1.0), (r.y + r.h).clamp(0.0, 1.0));
            if i % 2 == 0 { [Point { x, y: top }, Point { x, y: foot }] } else { [Point { x, y: foot }, Point { x, y: top }] }
        }).collect();
        Some(Mark::Pen { points, color: "#5A6672".into(), width: 0.03, highlighter: false, opacity: None })
    }
}

const MOST_MARKS: usize = 500;
const MOST_POINTS: usize = 20_000;

fn unit(v: f32) -> bool { v.is_finite() && (0.0..=1.0).contains(&v) }
fn colour(c: &str) -> bool { c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) }
fn size(v: f32) -> bool { v.is_finite() && v > 0.0 && v <= 0.5 }
/// The least a blur is: less would leave words to be read.
pub const LEAST_BLUR: f32 = 0.005;

impl Recipe {
    pub fn is_empty(&self) -> bool { *self == Recipe::default() }

    /// As an entry keeps it, for every version: without its marks' opacities,
    /// a blur as a cover.
    pub fn solid(mut self) -> Self {
        for m in &mut self.markup {
            m.set_opacity(None);
            if let Some(c) = m.covered() { *m = c; }
        }
        self
    }

    /// Whether something in it is blurred.
    pub fn blurs(&self) -> bool { self.markup.iter().any(|m| matches!(m, Mark::Blur { .. })) }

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
        if let Some((a, b)) = self.trim { if a >= b { return bad("trim"); } }
        if self.markup.len() > MOST_MARKS { return bad("markup"); }
        let mut points = 0;
        for m in &self.markup {
            let ok = match m {
                Mark::Pen { points: p, color, width, .. } => { points += p.len(); !p.is_empty() && p.iter().all(|p| unit(p.x) && unit(p.y)) && colour(color) && size(*width) }
                Mark::Text { at, text, color, size: s, .. } => unit(at.x) && unit(at.y) && !text.is_empty() && text.len() <= 1000 && colour(color) && size(*s),
                Mark::Arrow { from, to, color, width, .. } => [from.x, from.y, to.x, to.y].into_iter().all(unit) && colour(color) && size(*width),
                Mark::Rect { rect, color, width, .. } | Mark::Ellipse { rect, color, width, .. } =>
                    [rect.x, rect.y, rect.w, rect.h].into_iter().all(unit) && colour(color) && size(*width),
                Mark::Blur { rect, size: s } => [rect.x, rect.y, rect.w, rect.h].into_iter().all(unit) && size(*s) && *s >= LEAST_BLUR,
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
