//! Looks (photos.md, Filters: the spec): a set of Adjust's tools with a name
//! and a strength, and nothing besides. An edit keeps the look whole, tools
//! and all, so one that is renamed, changed or deleted later changes no photo.
//! No look is in another: an edit that has one and is saved as one becomes one
//! set of tools.
use crate::over::{GRAIN, VIGNETTE};
use crate::recipe::Recipe;
use crate::tools::{spec, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const LOOK: &str = "look";
pub type Tools = BTreeMap<String, Tool>;
/// The strength's most, in hundredths: twice the look.
pub const STRONGEST: f32 = 200.0;
pub const LONGEST_NAME: usize = 60;

/// How a tool is made stronger or weaker.
enum Part {
    /// its `amount`, from the one to the other
    Amount(f32, f32),
    /// points on lines that start out straight
    Curves,
    /// hue, saturation and lightness, up to 100 each, for each of eight colours
    Mixer,
}
/// Adjust's tools by the names an edit has them under: the one place that
/// says what a look can hold, a preset can set and a match can use.
const PARTS: [(&str, Part); 18] = [
    ("exposure", Part::Amount(-5.0, 5.0)), ("contrast", Part::Amount(-100.0, 100.0)), ("highlights", Part::Amount(-100.0, 100.0)), ("shadows", Part::Amount(-100.0, 100.0)),
    ("whites", Part::Amount(-100.0, 100.0)), ("blacks", Part::Amount(-100.0, 100.0)), ("temperature", Part::Amount(-100.0, 100.0)), ("tint", Part::Amount(-100.0, 100.0)),
    ("vibrance", Part::Amount(-100.0, 100.0)), ("saturation", Part::Amount(-100.0, 100.0)), ("sharpen", Part::Amount(0.0, 100.0)), ("noise", Part::Amount(0.0, 100.0)),
    ("clarity", Part::Amount(-100.0, 100.0)), ("dehaze", Part::Amount(-100.0, 100.0)), (CURVES, Part::Curves), (MIXER, Part::Mixer),
    (VIGNETTE, Part::Amount(-100.0, 100.0)), (GRAIN, Part::Amount(0.0, 100.0)),
];
pub const CURVES: &str = "curves";
pub const MIXER: &str = "mixer";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    /// 100 is the look as it was made, 0 nothing of it
    pub strength: f32,
    pub tools: Tools,
}

impl Look {
    pub fn new(name: &str, tools: Tools) -> Self { Self { name: name.into(), strength: 100.0, tools } }
    /// The one in an edit's tool.
    pub fn of(t: &Tool) -> Result<Self, String> { serde_json::from_value(Value::Object(t.set.clone())).map_err(|_| "a look has a name, a strength and tools".into()) }
    pub fn tool(&self) -> Tool { Tool::new(1, json!(self)) }
    /// An edit with this look and nothing else.
    pub fn edit(&self) -> Recipe { let mut r = Recipe::default(); r.set(LOOK, Some(self.tool())); r }

    /// Its tools at its strength, as an edit of its own has them.
    pub fn at_strength(&self) -> Tools {
        let k = self.strength / 100.0;
        self.tools.iter().map(|(n, t)| (n.clone(), stronger(n, t, k))).collect()
    }

    /// The first of its tools that this version has no stage for. Such a look is
    /// kept, and not put on a photo: it would not look like itself.
    pub fn unknown(&self) -> Option<String> {
        self.tools.iter().find_map(|(n, t)| match spec(n) {
            Some(s) if t.v <= s.version => None,
            _ => Some(n.clone()),
        })
    }

    fn check(&self) -> Result<(), String> {
        name(&self.name)?;
        if !(0.0..=STRONGEST).contains(&self.strength) { return Err("a look's strength is from 0 to 200".into()); }
        for (n, t) in &self.tools {
            if t.hides { return Err(format!("{n} is not part of a look")); }
            if !PARTS.iter().any(|(p, _)| p == n) { return Err(format!("{n} is not part of a look")); }
            // one of a later version is kept, and not drawn
            if let Some(s) = spec(n).filter(|s| t.v <= s.version) { (s.check)(t).map_err(|e| format!("{n} takes {e}"))?; }
        }
        Ok(())
    }
}

pub fn check(t: &Tool) -> Result<(), String> { Look::of(t)?.check() }

/// A look's name as it is kept.
pub fn name(s: &str) -> Result<&str, String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > LONGEST_NAME || s.chars().any(char::is_control) { Err("a look's name is 1 to 60 letters".into()) } else { Ok(s) }
}

fn scaled(v: &Value, k: f32, (least, most): (f32, f32)) -> Value { v.as_f64().map_or(v.clone(), |v| json!((v as f32 * k).clamp(least, most))) }
fn part(name: &str) -> Option<&'static Part> { PARTS.iter().find(|(p, _)| *p == name).map(|(_, p)| p) }

fn stronger(name: &str, t: &Tool, k: f32) -> Tool {
    let mut set = t.set.clone();
    match part(name) {
        Some(Part::Amount(least, most)) => { if let Some(a) = set.get_mut("amount") { *a = scaled(a, k, (*least, *most)); } }
        Some(Part::Mixer) => for c in set.values_mut().filter_map(Value::as_array_mut) { for v in c.iter_mut() { *v = scaled(v, k, (-100.0, 100.0)); } },
        // further from the straight line, and never back on itself
        Some(Part::Curves) => for line in set.values_mut().filter_map(Value::as_array_mut) {
            let mut low = 0f64;
            for p in line.iter_mut().filter_map(Value::as_array_mut) {
                let (Some(x), Some(y)) = (p.first().and_then(Value::as_f64), p.get(1).and_then(Value::as_f64)) else { continue };
                low = (x + (y - x) * f64::from(k)).clamp(low, 1.0);
                p[1] = json!(low);
            }
        },
        None => {}
    }
    Tool { set: match crate::tools::tidy(Value::Object(set)) { Value::Object(m) => m, _ => Default::default() }, ..t.clone() }
}

/// What of an edit's tools a look takes: not where pixels go, not what hides,
/// not what only this photo has. A look it has already is put into the rest.
pub fn made_of(tools: &Tools) -> Tools {
    let mut own: Tools = tools.iter().filter(|(n, t)| !t.hides && part(n).is_some()).map(|(n, t)| (n.clone(), t.clone())).collect();
    for (n, t) in tools.get(LOOK).and_then(|t| Look::of(t).ok()).map(|l| l.at_strength()).unwrap_or_default() {
        let both = match own.get(&n) { Some(was) => after(&n, was, &t), None => t };
        own.insert(n, both);
    }
    own
}

// one tool set twice, as one: amounts and the mixer's numbers together, a curve
// through the other. As near as one pass comes to two
fn after(name: &str, first: &Tool, then: &Tool) -> Tool {
    let mut set = first.set.clone();
    let sum = |a: &Value, b: &Value, (least, most): (f32, f32)| json!(((a.as_f64().unwrap_or(0.0) + b.as_f64().unwrap_or(0.0)) as f32).clamp(least, most));
    match part(name) {
        Some(Part::Amount(least, most)) => {
            let amount = sum(&set["amount"], &then.set["amount"], (*least, *most));
            set.extend(then.set.clone());
            set.insert("amount".into(), amount);
        }
        Some(Part::Mixer) => for (c, b) in &then.set {
            let to = match (set.get(c).and_then(Value::as_array), b.as_array()) { (Some(a), Some(b)) => a.iter().zip(b).map(|(a, b)| sum(a, b, (-100.0, 100.0))).collect(), _ => b.clone() };
            set.insert(c.clone(), to);
        },
        Some(Part::Curves) => for (c, b) in &then.set {
            let to = match (set.get(c).and_then(line), line(b)) { (Some(a), Some(b)) => json!((0..16).map(|i| { let x = f64::from(i) / 15.0; [x, along(&b, along(&a, x))] }).collect::<Vec<_>>()), _ => b.clone() };
            set.insert(c.clone(), to);
        },
        None => {}
    }
    Tool::new(first.v.max(then.v), rounded(Value::Object(set)))
}
fn line(v: &Value) -> Option<Vec<(f64, f64)>> { serde_json::from_value(v.clone()).ok().filter(|l: &Vec<_>| !l.is_empty()) }
/// A place on a line through points from left to right, level past its ends.
pub(crate) fn along(l: &[(f64, f64)], x: f64) -> f64 {
    let i = l.partition_point(|p| p.0 <= x);
    if i == 0 { return l[0].1; }
    let Some(b) = l.get(i) else { return l[i - 1].1 };
    let a = l[i - 1];
    a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
}

/// A look the app comes with.
pub struct Given { pub group: &'static str, pub name: &'static str, set: &'static [Set] }
enum Set {
    A(&'static str, f32),
    Curve(&'static str, &'static [(f32, f32)]),
    Mix(&'static str, [f32; 3]),
    Grain(f32, f32),
}
use Set::{Curve, Grain, Mix, A};

// Made here, by what a look is for; no other program's were read.
/// Every look the app comes with, in the order it shows them.
pub const LOOKS: &[Given] = &[
    Given { group: "Natural", name: "Clear", set: &[A("contrast", 10.0), A("vibrance", 18.0), A("clarity", 10.0), A("shadows", 8.0)] },
    Given { group: "Natural", name: "Bright", set: &[A("exposure", 0.3), A("highlights", -22.0), A("shadows", 20.0), A("vibrance", 12.0)] },
    Given { group: "Natural", name: "Warm", set: &[A("temperature", 16.0), A("tint", 2.0), A("vibrance", 10.0), A("contrast", 5.0)] },
    Given { group: "Natural", name: "Cool", set: &[A("temperature", -14.0), A("vibrance", 8.0), A("contrast", 8.0)] },
    Given { group: "Natural", name: "Land", set: &[A("contrast", 14.0), A("highlights", -25.0), A("vibrance", 22.0), A("clarity", 12.0), Mix("green", [-6.0, 8.0, -6.0]), Mix("blue", [-4.0, 10.0, -10.0])] },
    Given { group: "Film", name: "Film", set: &[Curve("light", &[(0.0, 0.035), (0.25, 0.235), (0.5, 0.51), (0.75, 0.775), (1.0, 0.98)]), Curve("blue", &[(0.0, 0.03), (0.5, 0.495), (1.0, 0.965)]), A("saturation", -8.0), Grain(18.0, 25.0)] },
    Given { group: "Film", name: "Faded", set: &[Curve("light", &[(0.0, 0.09), (0.25, 0.28), (0.5, 0.52), (0.75, 0.75), (1.0, 0.94)]), A("saturation", -18.0), A("vibrance", 6.0)] },
    Given { group: "Film", name: "Golden", set: &[A("temperature", 14.0), Curve("light", &[(0.0, 0.03), (0.5, 0.52), (1.0, 0.985)]), Curve("blue", &[(0.0, 0.015), (0.5, 0.475), (1.0, 0.93)]), A("vibrance", 8.0), Grain(12.0, 25.0)] },
    Given { group: "Film", name: "Teal", set: &[Curve("red", &[(0.0, 0.0), (0.25, 0.225), (0.75, 0.765), (1.0, 1.0)]), Curve("blue", &[(0.0, 0.025), (0.25, 0.265), (0.75, 0.735), (1.0, 0.975)]), A("contrast", 10.0), Mix("blue", [-14.0, -6.0, -4.0]), Mix("aqua", [6.0, 0.0, -4.0])] },
    Given { group: "Film", name: "Slide", set: &[A("contrast", 20.0), A("vibrance", 20.0), A("saturation", 6.0), A("blacks", -8.0), Mix("blue", [0.0, 8.0, -12.0])] },
    Given { group: "Black and white", name: "Mono", set: &[A("saturation", -100.0), A("contrast", 8.0)] },
    Given { group: "Black and white", name: "Noir", set: &[A("saturation", -100.0), A("contrast", 32.0), A("blacks", -14.0), A("clarity", 12.0), Grain(22.0, 30.0)] },
    Given { group: "Black and white", name: "Silver", set: &[A("saturation", -100.0), Curve("light", &[(0.0, 0.05), (0.5, 0.53), (1.0, 0.97)]), Mix("orange", [0.0, 0.0, 10.0]), Mix("blue", [0.0, 0.0, -16.0]), Grain(12.0, 20.0)] },
    Given { group: "Black and white", name: "Sepia", set: &[A("saturation", -62.0), Curve("red", &[(0.0, 0.03), (0.5, 0.62), (1.0, 1.0)]), Curve("green", &[(0.0, 0.01), (0.5, 0.49), (1.0, 0.94)]), Curve("blue", &[(0.0, 0.0), (0.5, 0.28), (1.0, 0.66)]), Mix("red", [20.0, -35.0, 0.0]), Mix("green", [0.0, -60.0, 0.0]), Mix("aqua", [0.0, -100.0, 0.0]), Mix("blue", [0.0, -100.0, 0.0]), Mix("purple", [0.0, -100.0, 0.0]), Mix("magenta", [0.0, -100.0, 0.0])] },
    Given { group: "Food", name: "Fresh", set: &[A("exposure", 0.2), A("vibrance", 20.0), A("clarity", 8.0), Mix("green", [4.0, 10.0, 6.0]), Mix("red", [0.0, 8.0, 0.0])] },
    Given { group: "Food", name: "Cosy", set: &[A("temperature", 12.0), A("exposure", 0.15), A("vibrance", 14.0), A("shadows", 12.0), Mix("orange", [0.0, 6.0, 6.0])] },
    Given { group: "Night", name: "Night", set: &[A("shadows", 18.0), A("highlights", -28.0), A("blacks", -10.0), A("noise", 20.0), A("vibrance", 12.0)] },
    Given { group: "Night", name: "City", set: &[A("temperature", -10.0), A("contrast", 16.0), A("highlights", -18.0), A("clarity", 8.0), Mix("blue", [-10.0, 10.0, 0.0]), Mix("orange", [-3.0, 6.0, 0.0])] },
    Given { group: "Portrait", name: "Soft", set: &[A("contrast", -12.0), A("clarity", -14.0), A("shadows", 16.0), A("highlights", -10.0), A("exposure", 0.1), Mix("orange", [0.0, -4.0, 6.0])] },
    Given { group: "Portrait", name: "Glow", set: &[A("exposure", 0.2), A("temperature", 6.0), A("clarity", -10.0), A("highlights", -14.0), A("vibrance", 8.0), Mix("orange", [2.0, 0.0, 8.0]), Mix("red", [3.0, -4.0, 4.0])] },
];

impl Given {
    pub fn look(&self) -> Look {
        let mut tools: BTreeMap<String, Value> = BTreeMap::new();
        for s in self.set {
            match s {
                A(n, v) => { tools.insert((*n).into(), json!({ "amount": v })); }
                Grain(amount, size) => { tools.insert(GRAIN.into(), json!({ "amount": amount, "size": size })); }
                Curve(n, line) => { tools.entry(CURVES.into()).or_insert_with(|| json!({}))[*n] = json!(line); }
                Mix(n, hsl) => { tools.entry(MIXER.into()).or_insert_with(|| json!({}))[*n] = json!(hsl); }
            }
        }
        Look::new(self.name, tools.into_iter().map(|(n, v)| (n, Tool::new(1, rounded(v)))).collect())
    }
}

// single precision's last digits, which nobody wrote
fn rounded(v: Value) -> Value {
    match v {
        Value::Number(n) => json!((n.as_f64().unwrap_or(0.0) * 1e4).round() / 1e4),
        Value::Array(a) => a.into_iter().map(rounded).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, rounded(v))).collect::<serde_json::Map<_, _>>().into(),
        v => v,
    }
}

/// One the app comes with, whatever its capitals.
pub fn given(name: &str) -> Option<Look> { LOOKS.iter().find(|g| g.name.eq_ignore_ascii_case(name.trim())).map(Given::look) }

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(v: Value) -> Tools { serde_json::from_value(v).unwrap() }

    #[test]
    fn every_look_given_can_be_kept_and_stands_alone() {
        assert_eq!(LOOKS.len(), 20);
        for (i, g) in LOOKS.iter().enumerate() {
            let t = g.look().tool();
            check(&t).unwrap();
            assert_eq!(g.look().unknown(), None, "{}", g.name);
            assert_eq!(Look::of(&t).unwrap(), g.look(), "{}", g.name);
            assert!(LOOKS[..i].iter().all(|o| !o.name.eq_ignore_ascii_case(g.name) && o.look().tools != g.look().tools), "{}", g.name);
            for (n, part) in &g.look().tools {
                let Some(lines) = (n == CURVES).then_some(&part.set) else { continue };
                for l in lines.values().map(|l| serde_json::from_value::<Vec<(f64, f64)>>(l.clone()).unwrap()) { assert!(l[0].0 == 0.0 && l.last().unwrap().0 == 1.0 && l.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 <= w[1].1), "{}", g.name); }
            }
        }
    }

    #[test]
    fn a_strength_goes_from_nothing_to_twice() {
        let t = tools(json!({ "contrast": { "v": 1, "amount": 60 }, "grain": { "v": 1, "amount": 10, "size": 30 }, "curves": { "v": 1, "light": [[0, 0.1], [0.5, 0.4], [1, 1]] }, "mixer": { "v": 1, "red": [-20, 0, 0] } }));
        let at = |strength| Look { strength, ..Look::new("x", t.clone()) }.at_strength();
        assert_eq!(at(100.0), t);
        let none = at(0.0);
        assert!(none["contrast"].amount() == 0.0 && none["curves"].set["light"] == json!([[0, 0], [0.5, 0.5], [1, 1]]) && none["mixer"].set["red"][0] == 0, "{none:?}");
        // held to what the tool takes; a curve never goes back; the size of grain is no strength
        let twice = at(200.0);
        assert!(twice["contrast"].amount() == 100.0 && twice["curves"].set["light"] == json!([[0, 0.2], [0.5, 0.3], [1, 1]]) && twice["mixer"].set["red"][0] == -40, "{twice:?}");
        assert_eq!(twice["grain"].set["size"], 30);
    }

    #[test]
    fn only_colour_is_part_of_a_look() {
        let all = tools(json!({ "exposure": { "v": 1, "amount": 1 }, "perspective": { "v": 1, "vertical": 3, "horizontal": 0, "skew": 0, "lens": 1.44 }, "remove": { "v": 1, "hides": true } }));
        assert_eq!(made_of(&all).keys().collect::<Vec<_>>(), ["exposure"]);
        for bad in [json!({ "perspective": { "v": 1 } }), json!({ "exposure": { "v": 1, "amount": 9 } }), json!({ "contrast": { "v": 1, "hides": true, "amount": 1 } })] {
            assert!(check(&Look::new("x", tools(bad.clone())).tool()).is_err(), "{bad}");
        }
        let fine = Look::new("x", Tools::new());
        for bad in [Look { strength: 201.0, ..fine.clone() }, Look { strength: -1.0, ..fine.clone() }, Look { name: " ".into(), ..fine.clone() }, Look { name: "a".repeat(61), ..fine.clone() }] { assert!(check(&bad.tool()).is_err(), "{bad:?}"); }
    }

    #[test]
    fn a_look_this_version_cannot_draw_says_so() {
        let at = |v: Value| Look::new("x", tools(v));
        assert_eq!(at(json!({ "exposure": { "v": 1, "amount": 1 }, "grain": { "v": 1, "amount": 3 } })).unknown(), None);
        assert_eq!(at(json!({ "grain": { "v": 2 } })).unknown().as_deref(), Some("grain"));
        assert_eq!(at(json!({ "later": { "v": 1 } })).unknown().as_deref(), Some("later"));
    }

    #[test]
    fn an_edit_with_a_look_is_saved_as_one_set_of_tools() {
        let look = Look { strength: 50.0, ..Look::new("x", tools(json!({ "exposure": { "v": 1, "amount": 1 }, "tint": { "v": 1, "amount": 10 }, "mixer": { "v": 1, "red": [90, 0, 0] }, "curves": { "v": 1, "red": [[0, 0.2], [1, 1]] } }))) };
        let mut edit = tools(json!({ "exposure": { "v": 1, "amount": 4.8 }, "mixer": { "v": 1, "red": [80, 4, 0], "blue": [1, 2, 3] }, "curves": { "v": 1, "red": [[0, 0], [0.5, 0.4], [1, 1]] } }));
        edit.insert(LOOK.into(), look.tool());
        let m = made_of(&edit);
        check(&Look::new("y", m.clone()).tool()).unwrap();
        assert!(m["exposure"].amount() == 5.0 && m["tint"].amount() == 5.0 && json!(m["mixer"].set) == json!({ "red": [100, 4, 0], "blue": [1, 2, 3] }), "{m:?}");
        let red = line(&m["curves"].set["red"]).unwrap();
        // 0.1 at black, and there is no look in it
        assert!((red[0].1 - 0.1).abs() < 1e-4 && (along(&red, 1.0) - 1.0).abs() < 1e-4 && !m.contains_key(LOOK));
        assert!(check(&Look::new("z", edit).tool()).is_err(), "a look in a look");
    }
}
