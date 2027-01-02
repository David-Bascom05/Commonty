//! Adjust's masks as the edit keeps them (photos.md, Adjust: the spec): places
//! of the photo, each with tools of its own. Places are fractions of the photo
//! as it was taken and upright; widths are fractions of its longer side, so a
//! round is round on any photo.
use crate::tools::{self, Tool};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The most masks an edit has, and the most places all strokes of one have.
pub const MOST: usize = 16;
pub const MOST_PLACES: usize = 20_000;
/// The tools a mask may hold. One added here is a new version of `masks`: an
/// older app refuses the mask whole rather than draw a part of it.
pub const HELD: &[&str] = &[
    "exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation",
    "clarity", "dehaze", "sharpen", "noise", "curves", "mixer",
];

pub type At = [f32; 2];

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Shape {
    /// whole up to `from`, fading to nothing at `to`
    Line { from: At, to: At },
    /// `size`: half its width and height; `turn` in degrees; `soft`: how much
    /// of it, from its edge inwards, fades
    Round { at: At, size: At, #[serde(default)] turn: f32, #[serde(default)] soft: f32 },
    Brush { strokes: Vec<Stroke> },
    /// what is from one level of light to another, 0 to 1, fading over `soft`
    Light { from: f32, to: f32, #[serde(default)] soft: f32 },
    /// what is near a colour, red, green and blue from 0 to 255; `wide`: how near
    Colour { of: [f32; 3], wide: f32 },
    /// a selection made with Select, as photos-select keeps a mask
    Selection { mask: Value },
}

/// Painted from place to place, `size` across; `erase` takes away what the
/// strokes before it painted.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub size: f32,
    #[serde(default)]
    pub soft: f32,
    #[serde(default)]
    pub erase: bool,
    pub at: Vec<At>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    pub shape: Shape,
    /// everywhere but there
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub tools: BTreeMap<String, Tool>,
}

/// `{ "list": [{ "shape": { "kind": ... }, "invert": true, "tools": { ... } }, ...] }`
pub fn masks(t: &Tool) -> Result<Vec<Mask>, String> {
    if t.set.keys().any(|k| k != "list") { return Err("masks are a list".into()); }
    let list: Vec<Mask> = serde_json::from_value(t.set.get("list").cloned().unwrap_or_default()).map_err(|e| format!("a mask: {e}"))?;
    if list.is_empty() || list.len() > MOST { return Err(format!("from 1 to {MOST} masks")); }
    for m in &list {
        shape(&m.shape)?;
        for (n, t) in &m.tools {
            let s = HELD.contains(&n.as_str()).then(|| tools::spec(n)).flatten().ok_or_else(|| format!("a mask holds no {n}"))?;
            if t.v == 0 || t.v > s.version || t.hides { return Err(format!("a mask with another {n}")); }
            (s.check)(t).map_err(|e| format!("{n} takes {e}"))?;
        }
    }
    Ok(list)
}

fn shape(s: &Shape) -> Result<(), String> {
    let unit = |v: &f32| (0.0..=1.0).contains(v);
    // (an end may stand outside the photo)
    let place = |p: &At| p.iter().all(|v| (-4.0..=5.0).contains(v));
    let wide = |v: &f32| (0.001..=4.0).contains(v);
    let ok = match s {
        Shape::Line { from, to } => place(from) && place(to) && from != to,
        Shape::Round { at, size, turn, soft } => place(at) && size.iter().all(wide) && turn.abs() <= 360.0 && unit(soft),
        Shape::Brush { strokes } => !strokes.is_empty() && strokes.iter().map(|s| s.at.len()).sum::<usize>() <= MOST_PLACES
            && strokes.iter().all(|s| (0.001..=1.0).contains(&s.size) && unit(&s.soft) && !s.at.is_empty() && s.at.iter().all(place)),
        Shape::Light { from, to, soft } => unit(from) && unit(to) && from <= to && unit(soft),
        Shape::Colour { of, wide } => of.iter().all(|v| (0.0..=255.0).contains(v)) && (0.01..=1.0).contains(wide),
        Shape::Selection { mask } => mask.is_object(),
    };
    if ok { Ok(()) } else { Err("a mask with a place or a width that cannot be".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_mask_takes_and_no_more() {
        let m = |shape: Value, tools: Value| masks(&Tool::new(1, json!({ "list": [{ "shape": shape, "tools": tools }] })));
        let line = json!({ "kind": "line", "from": [0, 0.2], "to": [0, 0.6] });
        let got = m(line.clone(), json!({ "exposure": { "v": 1, "amount": -1 } })).unwrap();
        assert!(got[0].shape == Shape::Line { from: [0.0, 0.2], to: [0.0, 0.6] } && got[0].tools["exposure"].amount() == -1.0 && !got[0].invert);
        for good in [
            json!({ "kind": "round", "at": [0.5, 0.5], "size": [0.2, 0.1], "turn": 30, "soft": 0.5 }),
            json!({ "kind": "brush", "strokes": [{ "size": 0.05, "at": [[0, 0], [1, 1]] }, { "size": 0.1, "erase": true, "soft": 1, "at": [[0.5, 0.5]] }] }),
            json!({ "kind": "light", "from": 0.6, "to": 1, "soft": 0.1 }), json!({ "kind": "colour", "of": [20, 40, 200], "wide": 0.2 }), json!({ "kind": "selection", "mask": {} }),
        ] { assert!(m(good.clone(), json!({})).is_ok(), "{good}"); }
        for bad in [
            json!({ "kind": "line", "from": [0, 0], "to": [0, 0] }), json!({ "kind": "line", "from": [0, 9], "to": [0, 0] }), json!({ "kind": "line", "from": [0, 0], "to": [0, 1], "x": 1 }),
            json!({ "kind": "round", "at": [0, 0], "size": [0, 1] }), json!({ "kind": "brush", "strokes": [] }), json!({ "kind": "brush", "strokes": [{ "size": 0.1, "at": [] }] }),
            json!({ "kind": "brush", "strokes": [{ "size": 0.1, "at": vec![[0, 0]; MOST_PLACES + 1] }] }), json!({ "kind": "light", "from": 1, "to": 0 }), json!({ "kind": "colour", "of": [0, 0, 256], "wide": 0.2 }),
            json!({ "kind": "sky" }), json!({}), json!(3),
        ] { assert!(m(bad.clone(), json!({})).is_err(), "{bad:.80}"); }
        for bad in [json!({ "exposure": { "v": 1, "amount": 9 } }), json!({ "exposure": { "v": 9, "amount": 1 } }), json!({ "exposure": { "v": 1, "hides": true, "amount": 1 } }), json!({ "masks": { "v": 1 } }), json!({ "remove": { "v": 1 } })] { assert!(m(line.clone(), bad.clone()).is_err(), "{bad}"); }
        let list = |n: usize| masks(&Tool::new(1, json!({ "list": vec![json!({ "shape": line }); n] })));
        assert!(list(MOST).is_ok() && list(MOST + 1).is_err() && list(0).is_err() && masks(&Tool::new(1, json!({ "other": 1 }))).is_err());
    }
}
