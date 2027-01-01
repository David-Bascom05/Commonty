//! What a program may ask of the editor (photos.md, `photos.edit`), a tool by
//! its name, by numbers: each is changed into the same edit its buttons make,
//! with the same limits, and answers what was done.
use commonty_photos_core::{looks, recipe::Recipe, tools::{Tool, TOOLS}};
use commonty_photos_select::Mask;
use image::RgbImage;
use serde_json::{json, Map, Value};

/// What a tool may look at to answer: all of it only as far as the one who
/// asks may see. What is not there, or not theirs, is refused alike.
pub trait Seen {
    /// The photo as taken and upright, at the size of the screen's picture.
    fn picture(&self) -> Result<&RgbImage, String>;
    /// The original's size, upright, in pixels.
    fn size(&self) -> Result<(u32, u32), String> { self.picture().map(|p| p.dimensions()) }
    /// Its lens as on a 35 mm camera, in millimetres, where the file tells it.
    fn focal35(&self) -> Option<f64> { None }
    /// A selection made in this photo before, by its name.
    fn selected(&self, _id: &str) -> Result<Mask, String> { Err("no such selection".into()) }
    /// A look by its name, the app's or the person's own: an edit with its tool
    /// `look` and nothing else.
    fn look(&self, name: &str) -> Result<Recipe, String> { looks::given(name).map(|l| l.edit()).ok_or_else(|| "no such look".into()) }
    /// Another photo as it is shown, its edit drawn, at the screen's size.
    fn other(&self, _id: &str) -> Result<RgbImage, String> { Err("no such photo".into()) }
}

/// One thing `photos.edit` takes: its name there, and what it does to the
/// edit. Its answer stands under the same name.
pub struct Ask {
    pub name: &'static str,
    pub apply: fn(&mut Recipe, &Value, &dyn Seen) -> Result<Value, String>,
}

/// Everything `photos.edit` takes, in the order it is done.
pub const ASKS: &[Ask] = &[
    Ask { name: "remove", apply: crate::remove::ask },
    Ask { name: "background", apply: crate::background::ask },
    Ask { name: "adjust", apply: adjust },
    Ask { name: "crop", apply: crate::crop::crop },
    Ask { name: "look", apply: crate::filters::look },
    Ask { name: "match", apply: crate::filters::matched },
    Ask { name: "vignette", apply: |r, v, _| crate::over::ask(r, "vignette", v) },
    Ask { name: "grain", apply: |r, v, _| crate::over::ask(r, "grain", v) },
];

/// All that is asked done to `recipe`, or none of it: on an error it is as it
/// was. Names nobody knows are refused.
pub fn ask(recipe: &mut Recipe, asked: &Map<String, Value>, seen: &dyn Seen) -> Result<Map<String, Value>, String> {
    if let Some(n) = asked.keys().find(|n| !ASKS.iter().any(|a| a.name == *n)) { return Err(format!("no tool is named {n}")); }
    let (mut to, mut out) = (recipe.clone(), Map::new());
    for a in ASKS {
        let Some(v) = asked.get(a.name) else { continue };
        out.insert(a.name.into(), (a.apply)(&mut to, v, seen).map_err(|e| format!("{}: {e}", a.name))?);
    }
    to.check()?;
    *recipe = to;
    Ok(out)
}

// Adjust's sliders
const SLIDERS: [&str; 14] = ["exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation", "clarity", "dehaze", "sharpen", "noise"];
// and what is more than one slider, as the edit keeps it
const WHOLE: [&str; 2] = ["curves", "mixer"];

// each slider by its name, a number; 0 or null puts it back. Curves and the
// mixer as they are kept (photos-core, adjust.rs); null or {} puts them back
fn adjust(r: &mut Recipe, v: &Value, _: &dyn Seen) -> Result<Value, String> {
    let asked = v.as_object().ok_or("sliders by their names")?;
    for (name, v) in asked {
        if let Some(spec) = TOOLS.iter().find(|t| t.name == name && WHOLE.contains(&t.name)) {
            if !v.is_null() && !v.is_object() { return Err(format!("{name} takes its parts by their names")); }
            let tool = Tool::new(spec.version, v.clone());
            (spec.check)(&tool).map_err(|e| format!("{name}: {e}"))?;
            r.set(name, (!tool.set.is_empty()).then_some(tool));
            continue;
        }
        let spec = TOOLS.iter().find(|t| t.name == name && SLIDERS.contains(&t.name)).ok_or_else(|| format!("no slider is named {name}"))?;
        let to = if v.is_null() { 0.0 } else { v.as_f64().ok_or_else(|| format!("{name} takes a number"))? };
        let tool = Tool::new(spec.version, json!({ "amount": to }));
        (spec.check)(&tool).map_err(|e| format!("{name} takes {e}"))?;
        r.set(name, (to != 0.0).then_some(tool));
    }
    let whole = WHOLE.iter().filter_map(|n| Some((n.to_string(), Value::Object(r.tool(n)?.set.clone()))));
    Ok(Value::Object(SLIDERS.iter().filter_map(|n| Some((n.to_string(), r.tool(n)?.set.get("amount")?.clone()))).chain(whole).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    impl Seen for Nothing { fn picture(&self) -> Result<&RgbImage, String> { Err("not looked at".into()) } }
    fn asked(r: &mut Recipe, v: Value) -> Result<Value, String> { ask(r, v.as_object().unwrap(), &Nothing).map(Value::Object) }

    #[test]
    fn a_tool_is_asked_for_by_name_and_answers_what_it_did() {
        let mut r = Recipe::default();
        assert_eq!(asked(&mut r, json!({ "adjust": { "exposure": 0.5 } })).unwrap(), json!({ "adjust": { "exposure": 0.5 } }));
        assert_eq!(r.tool("exposure").unwrap().amount(), 0.5);
        asked(&mut r, json!({ "adjust": { "exposure": 0 } })).unwrap();
        assert!(r.is_empty(), "back at 0 it is no edit");
        // every tool of Adjust by its name, and back
        for n in SLIDERS.iter().chain(&WHOLE) {
            let to = match *n { "sharpen" | "noise" => json!(40), "curves" => json!({ "light": [[0, 0.1], [1, 1]] }), "mixer" => json!({ "blue": [0, -50, 0] }), _ => json!(-2) };
            assert_eq!(asked(&mut r, json!({ "adjust": { *n: to } })).unwrap()["adjust"][n], to, "{n}");
            assert!(r.tool(n).is_some());
            asked(&mut r, json!({ "adjust": { *n: null } })).unwrap();
            assert!(r.is_empty(), "{n}");
        }
    }

    #[test]
    fn what_is_not_given_is_refused() {
        assert!(Nothing.selected("1").is_err() && Nothing.look("Mine").is_err() && Nothing.other("00").is_err());
    }

    #[test]
    fn what_is_refused_changes_nothing() {
        let mut r = Recipe::default();
        for bad in [json!({ "unknown": {} }), json!({ "adjust": 3 }), json!({ "adjust": { "exposure": 9 } }), json!({ "adjust": { "exposure": "1" } }), json!({ "adjust": { "tint": 101 } }), json!({ "adjust": { "noise": -1 } }), json!({ "adjust": { "curves": 3 } }), json!({ "adjust": { "mixer": { "blue": 3 } } }), json!({ "adjust": { "exposure": 1, "turns": 2 } })] {
            assert!(asked(&mut r, bad.clone()).is_err(), "{bad}");
            assert!(r.is_empty(), "{bad}");
        }
    }
}
