//! Portrait's settings (photos.md, Portrait: the spec), as the edit keeps
//! them in the tool "portrait":
//!
//! ```json
//! { "v": 1, "people": [{ "person": 1, "found": { "v": 1, "face": {}, "body": {} },
//!   "skin": { "smooth": 30 }, "eyes": { "under": { "left": 20, "right": 0 } },
//!   "spots": [[0.41, 0.3, 0.004]] }], "hold": [{ "r": 0.01, "at": [[0.1, 0.2]] }] }
//! ```
//!
//! Every slider is a line in `SLIDERS`; the window, `photos.edit` and the
//! command line all take them from there. What was found of a person stands in
//! the person's own settings and nowhere else: it is sealed with the edit and
//! gone with it. Left and right are as the photo shows them.
use crate::found::{Found, Person};
use crate::tools::Tool;
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// A slider: to 100, from 0 or from -100.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub group: &'static str,
    pub name: &'static str,
    /// its lowest, 0 or -100
    pub low: f32,
    /// it may be set apart for left and right
    pub sides: bool,
}

const fn to(group: &'static str, name: &'static str) -> Slider { Slider { group, name, low: 0.0, sides: false } }
const fn both(group: &'static str, name: &'static str) -> Slider { Slider { low: -100.0, ..to(group, name) } }
const fn pair(s: Slider) -> Slider { Slider { sides: true, ..s } }

/// Every slider, in the order they are shown.
pub const SLIDERS: &[Slider] = &[
    to("skin", "smooth"), to("skin", "blemishes"), to("skin", "even"), both("skin", "light"), both("skin", "warmth"), to("skin", "match"),
    both("skin", "detail"), to("skin", "shine"), to("skin", "glow"),
    to("skin", "forehead"), to("skin", "frown"), pair(to("skin", "crow")), pair(to("skin", "folds")), to("skin", "lips"), to("skin", "neck"),
    pair(to("plump", "cheeks")), to("plump", "forehead"), pair(to("plump", "trough")), pair(to("plump", "socket")), to("plump", "chin"), pair(to("plump", "nose")), pair(to("plump", "mouth")),
    pair(to("eyes", "under")), pair(to("eyes", "whites")), pair(to("eyes", "iris")), pair(to("eyes", "light")), pair(to("eyes", "red")),
    to("teeth", "white"), to("teeth", "stains"),
];

pub fn slider(group: &str, name: &str) -> Option<&'static Slider> { SLIDERS.iter().find(|s| s.group == group && s.name == name) }

/// Portrait Auto at its usual strength, 50: what it sets. Nothing in it changes
/// anyone's shape, the colour of their skin or a mole.
const AUTO: [(&str, &str, f32); 9] = [("skin", "smooth", 30.0), ("skin", "blemishes", 50.0), ("skin", "even", 20.0), ("skin", "shine", 30.0), ("eyes", "under", 30.0),
    ("eyes", "whites", 20.0), ("eyes", "iris", 15.0), ("eyes", "red", 50.0), ("teeth", "white", 20.0)];

/// A person's settings as Auto makes them, `strength` 0 to 100.
pub fn auto(strength: f32) -> Map<String, Value> {
    let mut out = Map::new();
    let k = strength.clamp(0.0, 100.0) / 50.0;
    for (group, name, v) in AUTO {
        let v = crate::tools::tidy(json!((v * k).min(100.0).round()));
        if v != json!(0) { if let Some(g) = out.entry(group).or_insert_with(|| json!({})).as_object_mut() { g.insert(name.into(), v); } }
    }
    out
}

/// How far a slider is, -1 to 1, on each side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Much { pub left: f32, pub right: f32 }
impl Much {
    pub fn side(&self, right: bool) -> f32 { if right { self.right } else { self.left } }
    pub fn any(&self) -> bool { self.left != 0.0 || self.right != 0.0 }
}

/// A line drawn with a round brush: its places and its half width, in
/// fractions of the photo (the width's).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke { pub r: f32, pub at: Vec<[f32; 2]> }

/// A round place, in fractions of the photo: `r` of its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot { pub x: f32, pub y: f32, pub r: f32, /** how surely it is a blemish, 0 to 1 */ pub sure: f32 }

/// One person's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct One {
    /// its number in the photo, from 1, from the left
    pub person: u32,
    pub found: Person,
    set: Vec<(&'static str, &'static str, Much)>,
    /// taken out by a tap
    pub spots: Vec<Spot>,
    /// what was found to be a blemish when `skin.blemishes` was first used
    pub marks: Vec<Spot>,
    pub conceal: Vec<Stroke>,
}
impl One {
    pub fn much(&self, group: &str, name: &str) -> Much { self.set.iter().find(|s| s.0 == group && s.1 == name).map_or(Much::default(), |s| s.2) }
    /// A slider without sides.
    pub fn at(&self, group: &str, name: &str) -> f32 { self.much(group, name).left }
    pub fn any(&self, group: &str) -> bool { self.set.iter().any(|s| s.0 == group && s.2.any()) }
}

/// The whole tool, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Portrait {
    pub people: Vec<One>,
    /// where the photo stays as it was
    pub hold: Vec<Stroke>,
}

// most places in one photo's settings of this tool
const MOST: usize = 20_000;
const MOST_SPOTS: usize = 500;

fn place(v: f32) -> bool { v.is_finite() && (-0.5..=1.5).contains(&v) }
fn wide(r: f32) -> bool { r.is_finite() && r > 0.0 && r <= 0.5 }

fn strokes(v: Option<&Value>) -> Result<Vec<Stroke>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let all = Vec::<Stroke>::deserialize(v).map_err(|_| "brush lines: { r, at: [[x, y]] }")?;
    let sound = |s: &Stroke| wide(s.r) && !s.at.is_empty() && s.at.iter().flatten().all(|v| place(*v));
    if all.iter().map(|s| s.at.len()).sum::<usize>() > MOST || !all.iter().all(sound) { return Err("a brush line outside the photo".into()); }
    Ok(all)
}

// [x, y, r], or with how sure it is
fn spots(v: Option<&Value>) -> Result<Vec<Spot>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let all = Vec::<Vec<f32>>::deserialize(v).map_err(|_| "places: [[x, y, r]]")?;
    if all.len() > MOST_SPOTS { return Err("too many places".into()); }
    all.iter().map(|s| match s[..] {
        [x, y, r] if place(x) && place(y) && wide(r) => Ok(Spot { x, y, r, sure: 1.0 }),
        [x, y, r, sure] if place(x) && place(y) && wide(r) && (0.0..=1.0).contains(&sure) => Ok(Spot { x, y, r, sure }),
        _ => Err("a place outside the photo".into()),
    }).collect()
}

/// A slider's value as it is given: a number, or one for `left` and `right`.
pub fn much(s: &Slider, v: &Value) -> Result<Much, String> {
    let say = || format!("{}.{} takes a number from {} to 100{}", s.group, s.name, s.low, if s.sides { ", or { left, right }" } else { "" });
    let one = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| (s.low..=100.0).contains(v)).map(|v| v / 100.0).ok_or_else(say);
    match v {
        Value::Object(o) if s.sides && o.keys().all(|k| k == "left" || k == "right") => {
            let side = |k| o.get(k).map_or(Ok(0.0), one);
            Ok(Much { left: side("left")?, right: side("right")? })
        }
        v => one(v).map(|m| Much { left: m, right: m }),
    }
}

fn person(v: &Value) -> Result<One, String> {
    let o = v.as_object().ok_or("a person's settings")?;
    let mut one = One { person: o.get("person").and_then(Value::as_u64).filter(|n| (1..=crate::found::MOST_PEOPLE as u64).contains(n)).ok_or("which person, from 1")? as u32, ..One::default() };
    for (k, v) in o {
        match k.as_str() {
            "person" => {}
            "found" => one.found = Person::deserialize(v).map_err(|_| "what was found of a person does not read")?,
            "spots" => one.spots = spots(Some(v))?,
            "marks" => one.marks = spots(Some(v))?,
            "conceal" => one.conceal = strokes(Some(v))?,
            group => for (name, v) in v.as_object().ok_or_else(|| format!("{group}: sliders by their names"))? {
                let s = slider(group, name).ok_or_else(|| format!("no slider is named {group}.{name}"))?;
                one.set.push((s.group, s.name, much(s, v)?));
            },
        }
    }
    Found { v: 1, people: vec![one.found.clone()] }.check()?;
    Ok(one)
}

impl Portrait {
    /// Read, every number of it held to its limits.
    pub fn of(t: &Tool) -> Result<Self, String> {
        if let Some(k) = t.set.keys().find(|k| !["people", "hold"].contains(&k.as_str())) { return Err(format!("Portrait has no {k}")); }
        let people = t.set.get("people").and_then(Value::as_array).ok_or("people")?;
        if people.is_empty() || people.len() > crate::found::MOST_PEOPLE { return Err("people".into()); }
        let people = people.iter().map(person).collect::<Result<Vec<_>, String>>()?;
        if people.iter().enumerate().any(|(i, p)| people[..i].iter().any(|q| q.person == p.person)) { return Err("one person twice".into()); }
        Ok(Self { people, hold: strokes(t.set.get("hold"))? })
    }
}

/// `TOOLS`' check of it.
pub fn check(t: &Tool) -> Result<(), String> { Portrait::of(t).map(|_| ()) }

/// `change` laid over what a person's settings were: a slider at 0 or null is
/// taken out, and so is a group with none left.
pub fn lay(was: &mut Map<String, Value>, change: &Map<String, Value>) -> Result<(), String> {
    for (group, v) in change {
        match group.as_str() {
            "person" => {}
            "spots" | "conceal" | "marks" => { if v.as_array().is_none_or(Vec::is_empty) { was.remove(group); } else { was.insert(group.clone(), v.clone()); } }
            "found" => return Err("what was found is not set by hand".into()),
            _ => {
                let sliders = v.as_object().ok_or_else(|| format!("{group}: sliders by their names"))?;
                let mut to = was.get(group).and_then(Value::as_object).cloned().unwrap_or_default();
                for (name, v) in sliders {
                    let s = slider(group, name).ok_or_else(|| format!("no slider is named {group}.{name}"))?;
                    let m = if v.is_null() { Much::default() } else { much(s, v)? };
                    let n = |v: f32| crate::tools::tidy(json!((f64::from(v) * 10_000.0).round() / 100.0));
                    if !m.any() { to.remove(name); } else if m.left == m.right { to.insert(name.clone(), n(m.left)); } else { to.insert(name.clone(), json!({ "left": n(m.left), "right": n(m.right) })); }
                }
                if to.is_empty() { was.remove(group); } else { was.insert(group.clone(), Value::Object(to)); }
            }
        }
    }
    Ok(())
}

/// Whether a person's settings do anything: one without is left out of the
/// edit, with what was found of them.
pub fn set(one: &Map<String, Value>) -> bool { one.keys().any(|k| !["person", "found", "marks"].contains(&k.as_str())) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::found::{At, Body, JOINTS};

    fn found() -> Value {
        let round = crate::found::Area { mid: At { x: 0.5, y: 0.5 }, half: 0.5, turn: 0.0, side: 1, parts: vec![0, 0, 15, 0, 0] };
        serde_json::to_value(Person { face: None, body: Some(Body { at: vec![At { x: 0.5, y: 0.5 }; JOINTS], seen: vec![1.0; JOINTS], round }) }).unwrap()
    }
    fn tool(mut more: Value) -> Tool { more["person"] = json!(1); more["found"] = found(); Tool::new(1, json!({ "people": [more] })) }

    #[test]
    fn settings_are_read_by_side_and_held_to_their_limits() {
        let p = Portrait::of(&tool(json!({ "skin": { "smooth": 30, "light": -20 }, "eyes": { "under": { "left": 40 } }, "spots": [[0.5, 0.4, 0.01]] }))).unwrap();
        let one = &p.people[0];
        assert_eq!((one.at("skin", "smooth"), one.at("skin", "light"), one.at("skin", "even")), (0.3, -0.2, 0.0));
        assert_eq!(one.much("eyes", "under"), Much { left: 0.4, right: 0.0 });
        assert!(one.spots.len() == 1 && one.any("eyes") && !one.any("teeth"));
        for bad in [json!({ "skin": { "smooth": -1 } }), json!({ "skin": { "smooth": 101 } }), json!({ "skin": { "smooth": { "left": 1 } } }), json!({ "skin": { "nothing": 1 } }), json!({ "nothing": {} , "x": 1}), json!({ "spots": [[9, 0, 0.1]] }),
            json!({ "spots": [[0.1, 0.1, 0]] }), json!({ "conceal": [{ "r": 0.1, "at": [] }] }), json!({ "skin": { "smooth": "30" } })] {
            assert!(check(&tool(bad.clone())).is_err(), "{bad}");
        }
        assert!(check(&Tool::new(1, json!({ "people": [{ "person": 1, "skin": { "smooth": 1 } }] }))).is_err(), "nobody was found there");
        assert!(check(&Tool::new(1, json!({ "people": [] }))).is_err());
    }

    #[test]
    fn a_change_is_laid_over_and_nothing_left_is_nobody() {
        let mut one = json!({ "person": 1, "found": {}, "skin": { "smooth": 30, "even": 10 } }).as_object().unwrap().clone();
        let change = |one: &mut Map<String, Value>, v: Value| lay(one, v.as_object().unwrap());
        change(&mut one, json!({ "skin": { "smooth": 0, "light": 5 }, "eyes": { "under": { "left": 5, "right": 7 } } })).unwrap();
        assert_eq!(one["skin"], json!({ "even": 10, "light": 5 }));
        assert!(set(&one));
        change(&mut one, json!({ "skin": { "even": null, "light": 0 }, "eyes": { "under": 0 } })).unwrap();
        assert!(!set(&one), "{one:?}");
        assert!(change(&mut one, json!({ "found": {} })).is_err() && change(&mut one, json!({ "skin": { "nose": 1 } })).is_err());
    }

    #[test]
    fn auto_is_settings_like_any_others() {
        check(&tool(Value::Object(auto(50.0)))).unwrap();
        check(&tool(Value::Object(auto(100.0)))).unwrap();
        assert!(auto(0.0).is_empty());
        for (g, _, _) in AUTO { assert!(["skin", "eyes", "teeth"].contains(&g)); }
        assert!(!AUTO.iter().any(|a| ["light", "warmth", "match"].contains(&a.1)), "the colour of their skin is theirs");
    }

    #[test]
    fn no_two_sliders_have_one_name() {
        for (i, s) in SLIDERS.iter().enumerate() { assert!(!SLIDERS[..i].iter().any(|o| o.group == s.group && o.name == s.name), "{}.{}", s.group, s.name); }
    }
}
