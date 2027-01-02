//! What a program may ask of the editor (photos.md, `photos.edit`), a tool by
//! its name, by numbers: each is changed into the same edit its buttons make,
//! with the same limits, and answers what was done.
use commonty_photos_core::{looks, recipe::Recipe, tools::{Tool, TOOLS}};
use crate::{adjust::graph::Graph, stages::Photo};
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
    /// Another photo's edit, whole.
    fn edit(&self, _id: &str) -> Result<Recipe, String> { Err("no such photo".into()) }
    /// Another photo as it is shown, its edit drawn, at the screen's size.
    fn other(&self, _id: &str) -> Result<RgbImage, String> { Err("no such photo".into()) }
    /// Whether a sticker of the person's own has its picture here.
    fn sticker(&self, _of: &str) -> Result<(), String> { Err("no such sticker".into()) }
    /// The people in the photo as taken, by place, from the left, and never by name
    fn people(&self) -> Result<Vec<commonty_photos_core::found::Person>, String> { Err("finding people is not ready on this device".into()) }
    /// The people in another photo, in the picture `other` gives of it; none
    /// where nobody is in it.
    fn people_of(&self, _id: &str) -> Result<Vec<commonty_photos_core::found::Person>, String> { Err("no such photo".into()) }
}

/// One thing `photos.edit` takes: its name there, and what it does to the
/// edit. Its answer stands under the same name.
pub struct Ask {
    pub name: &'static str,
    pub apply: fn(&mut Recipe, &Value, &dyn Seen) -> Result<Value, String>,
}

/// Everything `photos.edit` takes, in the order it is done.
pub const ASKS: &[Ask] = &[
    Ask { name: "sharper", apply: crate::sharper::ask },
    Ask { name: "remove", apply: crate::remove::ask },
    Ask { name: "background", apply: crate::background::ask },
    Ask { name: "like", apply: like },
    Ask { name: "adjust", apply: adjusted },
    Ask { name: "crop", apply: crate::crop::crop },
    Ask { name: "look", apply: crate::filters::look },
    Ask { name: "match", apply: crate::filters::matched },
    Ask { name: "vignette", apply: |r, v, _| crate::over::ask(r, "vignette", v) },
    Ask { name: "grain", apply: |r, v, _| crate::over::ask(r, "grain", v) },
    Ask { name: "marks", apply: crate::put::ask },
    Ask { name: "portrait", apply: crate::portrait::ask::portrait },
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

// another photo's light and colour, by its id; what stays behind is named
fn like(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let id = v.as_str().ok_or("a photo's id")?;
    let from = seen.edit(id)?;
    let (given, left) = from.given();
    if given.is_empty() { return Err("that photo has no edits of light or colour".into()); }
    r.take(&from);
    Ok(json!({ "of": id, "left": left }))
}

// Adjust's sliders
const SLIDERS: [&str; 14] = ["exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation", "clarity", "dehaze", "sharpen", "noise"];
// and what is more than one slider, as the edit keeps it
const WHOLE: [&str; 2] = ["curves", "mixer"];

// each slider by its name, a number; 0 or null puts it back. Curves and the
// mixer as they are kept (photos-core, adjust.rs); null or {} puts them back.
// `auto`, from 0 to 100, sets Auto's first; those named beside it are as named.
// `masks` takes them all, null or [] none
fn adjusted(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let asked = v.as_object().ok_or("sliders by their names")?;
    if let Some(much) = asked.get("auto") {
        let much = much.as_f64().filter(|m| (0.0..=100.0).contains(m)).ok_or("auto takes a number from 0 to 100")?;
        let p = seen.picture()?;
        for (name, v) in Photo::of(p, p.dimensions()).auto(much as f32 / 100.0) { r.set(name, (v != 0.0).then(|| Tool::new(1, json!({ "amount": v })))); }
    }
    if let Some(list) = asked.get("masks") { r.set("masks", masks(list, seen)?); }
    for (name, v) in asked.iter().filter(|(n, _)| *n != "auto" && *n != "masks") {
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
    let mut said: Map<String, Value> = SLIDERS.iter().filter_map(|n| Some((n.to_string(), r.tool(n)?.set.get("amount")?.clone()))).chain(whole).collect();
    if let Some(list) = r.tool("masks").and_then(|t| t.set.get("list")?.as_array().cloned()) {
        // (a selection's pixels are not told back)
        said.insert("masks".into(), list.into_iter().map(|mut m| { if let Some(s) = m.get_mut("shape").and_then(Value::as_object_mut) { s.remove("mask"); } m }).collect());
    }
    // what it does to the light, where the photo can be looked at
    if let Ok(p) = seen.picture() { said.insert("graph".into(), Graph::of(&Photo::of(p, p.dimensions()).draw(r)?).said()); }
    Ok(Value::Object(said))
}

// masks as the edit keeps them, with two things said shorter: a slider is a
// number, and a selection is named as it is kept: { "kind": "selection", "name": "sky" }
fn masks(v: &Value, seen: &dyn Seen) -> Result<Option<Tool>, String> {
    let mut list = if v.is_null() { Vec::new() } else { v.as_array().ok_or("masks are a list")?.clone() };
    for m in &mut list {
        if let Some(tools) = m.get_mut("tools").and_then(Value::as_object_mut) {
            for (name, t) in tools.iter_mut() {
                let v = TOOLS.iter().find(|s| s.name == name).ok_or_else(|| format!("no slider is named {name}"))?.version;
                if t.is_number() { *t = json!({ "amount": t }); }
                if let Some(t) = t.as_object_mut() { t.entry("v").or_insert(json!(v)); }
            }
        }
        let Some(s) = m.get_mut("shape").and_then(Value::as_object_mut).filter(|s| s.get("kind").is_some_and(|k| k == "selection")) else { continue };
        let mask = match (s.remove("name"), s.remove("mask")) {
            (Some(n), None) => seen.selected(n.as_str().ok_or("a selection's name")?)?,
            (None, Some(m)) => serde_json::from_value(m).map_err(|e| format!("a selection: {e}"))?,
            _ => return Err("a selection is named".into()),
        };
        s.insert("mask".into(), serde_json::to_value(mask).map_err(|e| e.to_string())?);
    }
    if list.is_empty() { return Ok(None); }
    let t = Tool::new(1, json!({ "list": list }));
    commonty_photos_core::masks::masks(&t)?;
    Ok(Some(t))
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

    struct One(RgbImage);
    impl Seen for One {
        fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.0) }
        fn edit(&self, id: &str) -> Result<Recipe, String> {
            match id { "a" => Ok(serde_json::from_value(json!({ "turns": 1, "tools": { "exposure": { "v": 1, "amount": 2 } } })).unwrap()), "b" => Ok(serde_json::from_value(json!({ "turns": 1 })).unwrap()), _ => Err("no such photo".into()) }
        }
    }

    #[test]
    fn auto_sets_the_sliders_and_what_is_named_beside_it_is_as_named() {
        let dark = One(RgbImage::from_fn(60, 40, |x, y| image::Rgb([(x + y / 2) as u8 / 2; 3])));
        let mut r = Recipe::default();
        let said = ask(&mut r, json!({ "adjust": { "auto": 100, "contrast": -7 } }).as_object().unwrap(), &dark).unwrap();
        assert!(r.tool("exposure").unwrap().amount() > 0.5 && r.tool("contrast").unwrap().amount() == -7.0, "{said:?}");
        assert!(said["adjust"]["graph"]["average"]["light"].as_f64().unwrap() > 20.0 && said["adjust"]["graph"]["lost"]["bright"] == 0.0, "{said:?}");
        for bad in [json!(-1), json!(101), json!("all")] { assert!(ask(&mut r.clone(), json!({ "adjust": { "auto": bad } }).as_object().unwrap(), &dark).is_err()); }
        assert!(asked(&mut r, json!({ "adjust": { "auto": 50 } })).is_err(), "nothing to look at");
    }

    #[test]
    fn masks_are_asked_for_in_short_and_answered_without_a_selections_pixels() {
        struct Sky(One);
        impl Seen for Sky {
            fn picture(&self) -> Result<&RgbImage, String> { self.0.picture() }
            fn selected(&self, n: &str) -> Result<Mask, String> { if n == "sky" { Ok(Mask::new(2, 1, vec![0, 255]).unwrap()) } else { Err("no such selection".into()) } }
        }
        let seen = Sky(One(RgbImage::from_pixel(20, 10, image::Rgb([90; 3]))));
        let mut r = Recipe::default();
        let mut go = |v: Value| ask(&mut r, json!({ "adjust": { "masks": v } }).as_object().unwrap(), &seen).map(|s| (s["adjust"].clone(), r.clone()));
        let (said, r) = go(json!([{ "shape": { "kind": "selection", "name": "sky" }, "tools": { "exposure": -1 } }])).unwrap();
        assert_eq!(said["masks"], json!([{ "shape": { "kind": "selection" }, "tools": { "exposure": { "v": 1, "amount": -1 } } }]));
        let img = Photo::of(&seen.0.0, (20, 10)).draw(&r).unwrap();
        assert!(img.get_pixel(0, 0)[0] == 90 && img.get_pixel(19, 0)[0] < 70);
        for bad in [json!([{ "shape": { "kind": "selection", "name": "sea" } }]), json!([{ "shape": { "kind": "selection", "mask": { "w": 2, "h": 2, "cover": "AA" } } }]), json!([{ "shape": { "kind": "light", "from": 0, "to": 1 }, "tools": { "crop": 1 } }]), json!({}), json!([1])] { assert!(go(bad.clone()).is_err(), "{bad}"); }
        assert!(go(json!([])).unwrap().1.is_empty() && go(Value::Null).unwrap().1.is_empty());
    }

    #[test]
    fn another_photos_light_is_taken_and_what_is_left_is_said() {
        let seen = One(RgbImage::new(4, 4));
        let mut r = Recipe { straighten: 2.0, ..Recipe::default() };
        let like = |r: &mut Recipe, v: Value| ask(r, json!({ "like": v }).as_object().unwrap(), &seen);
        assert_eq!(like(&mut r, json!("a")).unwrap()["like"], json!({ "of": "a", "left": ["crop"] }));
        assert!(r.tool("exposure").is_some() && r.turns == 0 && r.straighten == 2.0);
        for bad in [json!("b"), json!("c"), json!(3)] { assert!(like(&mut r, bad).is_err()); }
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
        assert!(Nothing.selected("1").is_err() && Nothing.look("Mine").is_err() && Nothing.other("00").is_err() && Nothing.people_of("00").is_err());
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
