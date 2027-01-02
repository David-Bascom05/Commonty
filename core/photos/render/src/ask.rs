//! What a program may ask of the editor (photos.md, `photos.edit`), a tool by
//! its name, by numbers: each is changed into the same edit its buttons make,
//! with the same limits, and answers what was done.
use commonty_photos_core::{recipe::Recipe, tools::{Tool, TOOLS}};
use commonty_photos_select::Mask;
use image::RgbImage;
use serde_json::{json, Map, Value};

/// What a tool may look at to answer: all of it only as far as the one who
/// asks may see. What is not there, or not theirs, is refused alike.
pub trait Seen {
    /// The photo as taken and upright, at the size of the screen's picture.
    fn picture(&self) -> Result<&RgbImage, String>;
    /// A selection made in this photo before, by its name.
    fn selected(&self, _id: &str) -> Result<Mask, String> { Err("no such selection".into()) }
    /// A kept look, by its name: the tools it sets.
    fn look(&self, _name: &str) -> Result<Recipe, String> { Err("no such look".into()) }
    /// Another photo as it is shown, its edit drawn, at the screen's size.
    fn other(&self, _id: &str) -> Result<RgbImage, String> { Err("no such photo".into()) }
    /// Whether a sticker of the person's own has its picture here.
    fn sticker(&self, _of: &str) -> Result<(), String> { Err("no such sticker".into()) }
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
    Ask { name: "adjust", apply: adjust },
    Ask { name: "marks", apply: crate::put::ask },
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
const SLIDERS: [&str; 1] = ["exposure"];

// each slider by its name, a number; 0 or null puts it back
fn adjust(r: &mut Recipe, v: &Value, _: &dyn Seen) -> Result<Value, String> {
    let asked = v.as_object().ok_or("sliders by their names")?;
    for (name, v) in asked {
        let spec = TOOLS.iter().find(|t| t.name == name && SLIDERS.contains(&t.name)).ok_or_else(|| format!("no slider is named {name}"))?;
        let to = if v.is_null() { 0.0 } else { v.as_f64().ok_or_else(|| format!("{name} takes a number"))? };
        let tool = Tool::new(spec.version, json!({ "amount": to }));
        (spec.check)(&tool).map_err(|e| format!("{name} takes {e}"))?;
        r.set(name, (to != 0.0).then_some(tool));
    }
    Ok(Value::Object(SLIDERS.iter().filter_map(|n| Some((n.to_string(), r.tool(n)?.set.get("amount")?.clone()))).collect()))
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
    }

    // marks are added, and all taken away only where that is said
    #[test]
    fn marks_are_put_on_and_a_cover_stays_until_it_is_told_to_go() {
        let mut r = Recipe::default();
        let cover = json!({ "kind": "cover", "rect": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.1 } });
        asked(&mut r, json!({ "marks": [cover] })).unwrap();
        let all = asked(&mut r, json!({ "marks": [{ "kind": "words", "text": "Hi", "at": { "x": 0.5, "y": 0.5 } }, { "kind": "words", "text": "Ho", "at": { "x": 0.5, "y": 0.8 } }, { "kind": "sticker", "of": "set:heart", "at": { "x": 0.2, "y": 0.5 } },
            { "kind": "blur", "rect": { "x": 0, "y": 0, "w": 0.2, "h": 0.2 }, "size": 0.02 }, { "kind": "rect", "rect": { "x": 0, "y": 0, "w": 0.2, "h": 0.2 }, "color": "#ff0000", "width": 0.01 }] })).unwrap();
        assert!(all["marks"].as_array().unwrap().len() == 6 && all["marks"][0]["kind"] == "cover" && all["marks"][1]["id"] == "p1" && all["marks"][2]["id"] == "p2" && all["marks"][3]["at"]["w"] == 0.25, "{all}");
        for bad in [json!([{ "kind": "stamp" }]), json!([{ "kind": "month", "at": { "x": 0, "y": 0 } }]), json!([{ "kind": "sticker", "of": "set:nothing", "at": { "x": 0, "y": 0 } }]), json!([{ "kind": "sticker", "of": "pic:0123456789abcdef", "at": { "x": 0, "y": 0 } }]),
            json!([{ "kind": "sticker", "of": "own:0123456789abcdef", "at": { "x": 0, "y": 0 } }]), json!([{ "kind": "words", "text": "a", "font": "nothing", "at": { "x": 0, "y": 0 } }]), json!([{ "kind": "words", "text": "a", "at": { "x": 90, "y": 0 } }]), json!({ "add": [] }), json!({ "set": [], "more": 1 }), json!("x")] {
            let was = r.clone();
            assert!(asked(&mut r, json!({ "marks": bad })).is_err() && r == was, "{bad}");
        }
        asked(&mut r, json!({ "marks": { "set": [] } })).unwrap();
        assert!(r.is_empty());
    }

    #[test]
    fn what_is_not_given_is_refused() {
        assert!(Nothing.selected("1").is_err() && Nothing.look("Mine").is_err() && Nothing.other("00").is_err());
    }

    #[test]
    fn what_is_refused_changes_nothing() {
        let mut r = Recipe::default();
        for bad in [json!({ "unknown": {} }), json!({ "adjust": 3 }), json!({ "adjust": { "exposure": 9 } }), json!({ "adjust": { "exposure": "1" } }), json!({ "adjust": { "exposure": 1, "turns": 2 } })] {
            assert!(asked(&mut r, bad.clone()).is_err(), "{bad}");
            assert!(r.is_empty(), "{bad}");
        }
    }
}
