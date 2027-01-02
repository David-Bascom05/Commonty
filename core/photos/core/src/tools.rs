//! The editor's tools, each by its name and with a version of its own
//! (photos.md, Adjust: the spec). An edit keeps a tool as `{ "v": 1, ... }`;
//! a later version that draws better gets a higher number, and an edit saved
//! with a lower one is drawn as it was. A tool this version does not know, or
//! knows only an earlier version of, is kept as it came, not drawn, and said
//! (`Recipe::newer`).
//!
//! To add a tool: a line in `TOOLS` here, a stage in photos-render's
//! `stages.rs`, and what a program may ask of it in `ask.rs` there.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// What one tool is set to, as the edit keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// the version of the tool it was set with, from 1
    pub v: u32,
    /// it hides something in the photo: where it cannot be drawn, the photo
    /// is not shown
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hides: bool,
    #[serde(flatten, deserialize_with = "map")]
    pub set: Map<String, Value>,
}

impl Tool {
    /// `set` is an object; anything else is a tool with nothing set.
    pub fn new(v: u32, set: Value) -> Self {
        let set = match tidy(set) { Value::Object(m) => m, _ => Map::new() };
        Self { v, hides: false, set }
    }
    pub fn num(&self, key: &str) -> Option<f32> { self.set.get(key)?.as_f64().map(|v| v as f32) }
    /// A slider's: its `amount`, 0 without one.
    pub fn amount(&self) -> f32 { self.num("amount").unwrap_or(0.0) }
}

/// What this version knows of a tool.
pub struct Spec {
    pub name: &'static str,
    /// the newest version of it this app draws
    pub version: u32,
    /// its settings held to what it takes, before they are kept or drawn
    pub check: fn(&Tool) -> Result<(), String>,
}

/// Every tool this version knows. Their order here says nothing: the order
/// they are drawn in is photos-render's `STAGES`.
pub const TOOLS: &[Spec] = &[
    // in stops
    // how a Live Photo's film plays; of the picture it changes nothing
    Spec { name: crate::motion::NAME, version: 1, check: crate::motion::check },
    Spec { name: "exposure", version: 1, check: |t| slider(t, 5.0) },
    Spec { name: "contrast", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "highlights", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "shadows", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "whites", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "blacks", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "temperature", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "tint", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "vibrance", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "saturation", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "clarity", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "dehaze", version: 1, check: |t| slider(t, 100.0) },
    Spec { name: "sharpen", version: 1, check: |t| slider(t, 100.0).and_then(|()| up(t)) },
    Spec { name: "noise", version: 1, check: |t| slider(t, 100.0).and_then(|()| up(t)) },
    Spec { name: "curves", version: 1, check: |t| crate::adjust::curves(t).map(|_| ()) },
    Spec { name: "mixer", version: 1, check: |t| crate::adjust::mixer(t).map(|_| ()) },
    Spec { name: "masks", version: 1, check: |t| crate::masks::masks(t).map(|_| ()) },
    // Filters': some of Adjust's in one, at a strength (looks.rs)
    Spec { name: crate::looks::LOOK, version: 1, check: crate::looks::check },
    // Filters': what lies over it all (over.rs)
    Spec { name: crate::over::VIGNETTE, version: 1, check: crate::over::check_vignette },
    Spec { name: crate::over::GRAIN, version: 1, check: crate::over::check_grain },
    // Crop's: where pixels go (frame.rs)
    Spec { name: crate::frame::TOOL, version: 1, check: crate::frame::check },
    // a blurred photo made clearer: how much, and how widely its edges were spread, in parts of its longer side
    Spec { name: "sharper", version: 1, check: |t| {
        let in_it = |k: &str, most: f32| t.num(k).is_some_and(|v| v > 0.0 && v <= most);
        if t.set.len() == 2 && in_it("amount", 100.0) && in_it("blur", 0.5) { Ok(()) } else { Err("an amount to 100, and how blurred it was".into()) }
    } },
    // what was taken out of the photo, one after another: photos-remove's `Gone`
    Spec { name: "remove", version: 1, check: |t| {
        let ok = t.set.len() == 1 && t.set.get("gone").and_then(Value::as_array).is_some_and(|g| (1..=MOST_GONE).contains(&g.len()));
        if ok { Ok(()) } else { Err(format!("1 to {MOST_GONE} things taken out")) }
    } },
    Spec { name: "portrait", version: 1, check: crate::portrait::check },
    // what is behind the subject: who stays, and one way to change the rest
    Spec { name: "background", version: 1, check: |t| {
        let way = match (t.num("blur"), t.set.get("colour").and_then(Value::as_str), t.set.get("photo").and_then(Value::as_str)) {
            (Some(b), None, None) => b > 0.0 && b <= 100.0,
            (None, Some(c), None) => c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            (None, None, Some(_)) => true,
            _ => false,
        };
        if way && t.set.len() == 2 && t.set.get("subject").is_some_and(Value::is_object) { Ok(()) } else { Err("a subject, and a blur from 0 to 100, a colour or a photo".into()) }
    } },
];

const MOST_GONE: usize = 300;

pub fn spec(name: &str) -> Option<&'static Spec> { TOOLS.iter().find(|s| s.name == name) }

/// A tool that is one slider: an `amount` from -`most` to `most`, and no more.
pub fn slider(t: &Tool, most: f32) -> Result<(), String> {
    let ok = t.set.len() == 1 && t.num("amount").is_some_and(|a| a.is_finite() && a.abs() <= most);
    if ok { Ok(()) } else { Err(format!("a number from -{most} to {most}")) }
}

// one that goes from 0 up alone
fn up(t: &Tool) -> Result<(), String> { if t.amount() >= 0.0 { Ok(()) } else { Err("a number from 0 to 100".into()) } }

/// Numbers as every device and the window write them alike: whole ones
/// without a point, the others to nine digits. Else an edit read back would
/// not be the edit that was saved.
pub fn tidy(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x: f64 = format!("{:.8e}", n.as_f64().unwrap_or(0.0)).parse().unwrap_or(0.0);
            if x.fract() == 0.0 && x.abs() < 9e15 { Value::from(x as i64) } else { Value::from(x) }
        }
        Value::Array(a) => Value::Array(a.into_iter().map(tidy).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, tidy(v))).collect()),
        v => v,
    }
}

pub(crate) fn map<'de, D: Deserializer<'de>>(d: D) -> Result<Map<String, Value>, D::Error> {
    Ok(Map::<String, Value>::deserialize(d)?.into_iter().map(|(k, v)| (k, tidy(v))).collect())
}
