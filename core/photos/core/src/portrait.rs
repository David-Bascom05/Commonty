//! Portrait's settings (photos.md, Portrait: the spec), as the edit keeps
//! them in the tool "portrait":
//!
//! ```json
//! { "v": 1, "people": [{ "person": 1, "found": { "v": 1, "face": {}, "body": {} },
//!   "skin": { "smooth": 30 }, "eyes": { "under": { "left": 20, "right": 0 } },
//!   "spots": [[0.41, 0.3, 0.004]] }], "hold": [{ "r": 0.01, "at": [[0.1, 0.2]] }] }
//! ```
//!
//! What is painted has a colour too, and some of it a style:
//! `"lips": { "much": 40, "colour": "#a8323e", "style": "matt" }`.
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
    /// it takes any colour; these are offered, and the first is used when none
    /// is named
    pub colours: &'static [&'static str],
    /// named no colour, it goes by the person's own
    pub own: bool,
    /// the ways it can be drawn; the first is used when none is named
    pub styles: &'static [&'static str],
}

impl Slider {
    /// What the editor's tab is told of it.
    pub fn said(&self) -> Value { json!({ "group": self.group, "name": self.name, "low": self.low, "sides": self.sides, "colours": self.colours, "own": self.own, "styles": self.styles }) }
}

const fn to(group: &'static str, name: &'static str) -> Slider { Slider { group, name, low: 0.0, sides: false, colours: &[], own: false, styles: &[] } }
const fn both(group: &'static str, name: &'static str) -> Slider { Slider { low: -100.0, ..to(group, name) } }
const fn pair(s: Slider) -> Slider { Slider { sides: true, ..s } }
const fn inks(s: Slider, colours: &'static [&'static str]) -> Slider { Slider { colours, ..s } }
const fn owns(s: Slider, colours: &'static [&'static str]) -> Slider { Slider { colours, own: true, ..s } }
const fn ways(s: Slider, styles: &'static [&'static str]) -> Slider { Slider { styles, ..s } }

const HAIRS: &[&str] = &["#1c1512", "#35241b", "#543826", "#7a5638", "#a5825a", "#8a3f24", "#6f6a66"];
const SHADES: &[&str] = &["#f2d8c4", "#e5bf9f", "#d3a47d", "#ba8760", "#986746", "#754a31", "#563525", "#3d261b"];

/// Every slider, in the order they are shown.
pub const SLIDERS: &[Slider] = &[
    to("skin", "smooth"), to("skin", "blemishes"), to("skin", "even"), both("skin", "light"), both("skin", "warmth"), to("skin", "match"),
    both("skin", "detail"), to("skin", "shine"), to("skin", "glow"),
    to("skin", "forehead"), to("skin", "frown"), pair(to("skin", "crow")), pair(to("skin", "folds")), to("skin", "lips"), to("skin", "neck"), to("skin", "hairs"),
    pair(to("plump", "cheeks")), to("plump", "forehead"), pair(to("plump", "trough")), pair(to("plump", "socket")), to("plump", "chin"), pair(to("plump", "nose")), pair(to("plump", "mouth")),
    pair(to("eyes", "under")), pair(to("eyes", "whites")), pair(to("eyes", "iris")), pair(to("eyes", "light")), pair(to("eyes", "red")),
    pair(ways(inks(to("eyes", "lens"), &["#7f8b95", "#4f7fa8", "#5b8a62", "#8a7a42", "#a5702f", "#5f3d25", "#7d6a9a"]), &["natural", "small", "medium", "large", "doll"])),
    to("teeth", "white"), to("teeth", "stains"),
    pair(owns(to("brows", "fill"), HAIRS)),
    to("hair", "strays"), to("hair", "silky"), to("hair", "gloss"), to("hair", "grease"), to("hair", "roots"), to("hair", "fill"),
    ways(inks(to("hair", "colour"), &["#5a3825", "#8a4a2a", "#a8763e", "#d0a968", "#8c2f2f", "#1b1718", "#8b8480", "#b85c7a", "#3f5f8c"]), &["all", "tips", "streaks"]), owns(to("hair", "beard"), HAIRS),
    // what bends: shape
    both("face", "width"), to("face", "v"), both("face", "jaw"), both("face", "cheekbones"), both("face", "temples"), both("face", "chin"), both("face", "point"), to("face", "under"), both("face", "size"), to("face", "short"),
    both("face", "forehead"), both("face", "middle"), both("face", "philtrum"), both("face", "lower"), both("face", "head"), to("face", "smooth"), to("face", "even"), both("face", "turn"), both("face", "nod"), both("face", "lean"),
    both("nose", "size"), both("nose", "wings"), both("nose", "tip"), both("nose", "bridge"), both("nose", "root"), both("nose", "up"), both("nose", "length"),
    both("mouth", "full"), both("mouth", "smile"), both("mouth", "size"), both("mouth", "up"), both("mouth", "tilt"), to("mouth", "bow"),
    pair(both("eyes", "size")), pair(both("eyes", "tall")), pair(both("eyes", "wide")), pair(both("eyes", "apart")), pair(both("eyes", "up")), pair(both("eyes", "tilt")), pair(to("eyes", "corner")), pair(both("eyes", "lower")), pair(both("eyes", "lid")), pair(both("eyes", "pupil")),
    pair(both("brows", "up")), pair(both("brows", "thick")), pair(both("brows", "apart")), pair(both("brows", "tilt")), pair(both("brows", "arch")),
    both("hair", "volume"), both("hair", "crown"), both("hair", "line"), to("hair", "frame"),
    both("body", "height"), both("body", "legs"), both("body", "waist"), both("body", "belly"), both("body", "hips"), both("body", "seat"), both("body", "chest"), both("body", "lift"),
    both("body", "shoulders"), both("body", "square"), both("body", "trapezius"), both("body", "neck"), to("body", "slimneck"), to("body", "back"),
    both("body", "arms"), both("body", "upper"), both("body", "forearms"), both("body", "thighs"), both("body", "calves"), to("body", "straight"), to("body", "muscle"), pair(to("eyes", "puff")),
    to("makeup", "clear"), to("makeup", "mend"), owns(to("makeup", "foundation"), SHADES),
    pair(ways(inks(to("makeup", "blush"), &["#e07a78", "#f0937c", "#d8628a", "#c25a4a", "#a8405a", "#8f3f3a"]), &["apples", "lifted", "nose", "under", "temples"])),
    pair(ways(to("makeup", "contour"), &["soft", "sharp", "jaw"])), to("makeup", "nose"),
    pair(ways(inks(to("makeup", "highlight"), &["#fff3e2", "#ffe0c8", "#ffd9dd", "#f2e3ff"]), &["soft", "wet"])),
    pair(ways(inks(to("makeup", "shadow"), &["#8c5a48", "#b5796a", "#c98b6a", "#6b4038", "#7c5a86", "#4e6a78", "#3a3230"]), &["soft", "smoky", "crease", "halo", "lower"])),
    pair(inks(to("makeup", "glitter"), &["#fff1d8", "#ffd7c2", "#e6e9ff", "#ffcfe0"])),
    pair(ways(inks(to("makeup", "liner"), &["#14100f", "#3a2419", "#2b3550", "#5a2a30"]), &["thin", "wing", "bold", "smoky"])),
    pair(ways(inks(to("makeup", "lashes"), &["#0e0b0a", "#33211a"]), &["natural", "long", "doll", "corner", "both"])),
    pair(ways(to("makeup", "crease"), &["parallel", "fan", "crescent", "narrow", "wide", "outer", "inner"])), pair(to("makeup", "aegyo")),
    ways(inks(to("makeup", "lips"), &["#b04a52", "#c8323e", "#d9667a", "#b8674f", "#8e2f3a", "#6d2436", "#c9857a"]), &["satin", "matt", "gloss", "blurred"]),
    inks(to("makeup", "lipline"), &["#8a3a3c", "#a04a44", "#6a2a2e", "#5a2e24"]),
    ways(to("makeup", "freckles"), &["nose", "cheeks", "sunny"]), pair(ways(to("makeup", "mark"), &["lip", "eye", "cheek", "chin"])), pair(to("makeup", "dimples")),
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

/// How a slider is set: how far, and where it has them its colour and style.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct How {
    pub much: Much,
    /// None: the slider's first, or the person's own
    pub colour: Option<[u8; 3]>,
    /// its place in the slider's styles
    pub style: usize,
}

/// "#a8323e" as its three numbers.
pub fn colour(v: &str) -> Option<[u8; 3]> {
    let h = v.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// A line drawn with a round brush: its places and its half width, in
/// fractions of the photo (the width's).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke { pub r: f32, pub at: Vec<[f32; 2]> }

/// A line of the brush that colours hair.
#[derive(Clone, Debug, PartialEq)]
pub struct Dyed { pub line: Stroke, pub colour: [u8; 3], pub much: f32 }

/// A round place, in fractions of the photo: `r` of its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot { pub x: f32, pub y: f32, pub r: f32, /** how surely it is a blemish, 0 to 1 */ pub sure: f32 }

/// One person's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct One {
    /// its number in the photo, from 1, from the left
    pub person: u32,
    pub found: Person,
    set: Vec<(&'static Slider, How)>,
    /// taken out by a tap
    pub spots: Vec<Spot>,
    /// what was found to be a blemish when `skin.blemishes` was first used
    pub marks: Vec<Spot>,
    pub conceal: Vec<Stroke>,
    /// pushed with a brush, as the bent photo showed it
    pub push: Vec<Stroke>,
    /// hair coloured with a brush
    pub dye: Vec<Dyed>,
    /// places of the face moved by hand
    pub points: Vec<crate::portrait_points::Moved>,
}
impl One {
    pub fn much(&self, group: &str, name: &str) -> Much { self.how(group, name).much }
    /// With its colour and style.
    pub fn how(&self, group: &str, name: &str) -> How { self.set.iter().find(|s| s.0.group == group && s.0.name == name).map_or(How::default(), |s| s.1) }
    /// A slider without sides.
    pub fn at(&self, group: &str, name: &str) -> f32 { self.much(group, name).left }
    /// The same settings on somebody in another picture of a film, every one
    /// of them at `k` of its strength. Its places are still the first picture's.
    pub fn on(&self, person: u32, found: Person, k: f32) -> One {
        let set = self.set.iter().map(|(s, h)| (*s, How { much: Much { left: h.much.left * k, right: h.much.right * k }, ..*h })).collect();
        let mut to = One { person, found, set, ..self.clone() };
        for p in &mut to.points { p.by = p.by.map(|v| v * k); }
        for d in &mut to.dye { d.much *= k; }
        to
    }
    pub fn any(&self, group: &str) -> bool { self.set.iter().any(|s| s.0.group == group && s.1.much.any()) }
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

// { r, at, colour, much }
fn dyed(v: &Value) -> Result<Vec<Dyed>, String> {
    let say = "lines of hair colour: { r, at: [[x, y]], colour: \"#8a4a2a\", much: 0 to 100 }";
    v.as_array().ok_or(say)?.iter().map(|l| {
        let mut l = l.as_object().ok_or(say)?.clone();
        let colour = l.remove("colour").as_ref().and_then(Value::as_str).and_then(colour).ok_or(say)?;
        let much = l.remove("much").map_or(Some(60.0), |m| m.as_f64()).filter(|m| *m > 0.0 && *m <= 100.0).ok_or(say)? as f32 / 100.0;
        let line = strokes(Some(&json!([l])))?.pop().ok_or(say)?;
        Ok(Dyed { line, colour, much })
    }).collect::<Result<Vec<_>, String>>().and_then(|all| if all.iter().map(|d| d.line.at.len()).sum::<usize>() > MOST { Err("too many lines".into()) } else { Ok(all) })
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

/// A slider's value as it is given: a number, or an object with one for
/// `left` and `right` or for both (`much`), a `colour` and a `style`. What it
/// does not name is as in `was`.
pub fn how(s: &Slider, v: &Value, was: How) -> Result<How, String> {
    let say = || {
        let more: String = [(s.sides, ", or { left, right }"), (!s.colours.is_empty(), ", with a colour like \"#a8323e\"")].iter().filter(|m| m.0).map(|m| m.1).collect();
        let styles = if s.styles.is_empty() { String::new() } else { format!(", with a style: {}", s.styles.join(", ")) };
        format!("{}.{} takes a number from {} to 100{more}{styles}", s.group, s.name, s.low)
    };
    let one = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| (s.low..=100.0).contains(v)).map(|v| v / 100.0).ok_or_else(say);
    let Value::Object(o) = v else { return one(v).map(|m| How { much: Much { left: m, right: m }, ..was }) };
    let mut to = was;
    // a side named alone: the other is as it was
    for (k, v) in o {
        match k.as_str() {
            "much" if !o.contains_key("left") && !o.contains_key("right") => { let m = one(v)?; to.much = Much { left: m, right: m }; }
            "left" if s.sides => to.much.left = one(v)?,
            "right" if s.sides => to.much.right = one(v)?,
            "colour" if s.own && v == "own" => to.colour = None,
            "colour" if !s.colours.is_empty() => to.colour = Some(v.as_str().and_then(colour).ok_or_else(say)?),
            "style" if !s.styles.is_empty() => to.style = s.styles.iter().position(|n| v == n).ok_or_else(say)?,
            _ => return Err(say()),
        }
    }
    Ok(to)
}

// as it is kept: a number where that is all there is to say
pub(crate) fn kept(s: &Slider, h: How) -> Value {
    let n = |v: f32| crate::tools::tidy(json!((f64::from(v) * 10_000.0).round() / 100.0));
    let mut o = Map::new();
    if h.much.left == h.much.right { o.insert("much".into(), n(h.much.left)); } else { o.insert("left".into(), n(h.much.left)); o.insert("right".into(), n(h.much.right)); }
    if let Some([r, g, b]) = h.colour { o.insert("colour".into(), format!("#{r:02x}{g:02x}{b:02x}").into()); }
    if h.style > 0 { o.insert("style".into(), s.styles[h.style].into()); }
    if o.len() == 1 { o.remove("much").unwrap_or_default() } else { Value::Object(o) }
}

// what a colour or a style chosen alone begins with
const USUAL: f32 = 0.5;

fn person(v: &Value) -> Result<One, String> {
    let o = v.as_object().ok_or("a person's settings")?;
    let mut one = One { person: o.get("person").and_then(Value::as_u64).filter(|n| (1..=crate::found::MOST_PEOPLE as u64).contains(n)).ok_or("which person, from 1")? as u32, ..One::default() };
    let mut look = Vec::new();
    for (k, v) in o {
        match k.as_str() {
            "person" => {}
            "found" => one.found = Person::deserialize(v).map_err(|_| "what was found of a person does not read")?,
            "spots" => one.spots = spots(Some(v))?,
            "marks" => one.marks = spots(Some(v))?,
            "conceal" => one.conceal = strokes(Some(v))?,
            "push" => one.push = strokes(Some(v))?,
            "dye" => one.dye = dyed(v)?,
            "points" => one.points = crate::portrait_points::of(v)?,
            "look" => look = crate::portrait_looks::of(v)?,
            group => for (name, v) in v.as_object().ok_or_else(|| format!("{group}: sliders by their names"))? {
                let s = slider(group, name).ok_or_else(|| format!("no slider is named {group}.{name}"))?;
                one.set.push((s, how(s, v, How::default())?));
            },
        }
    }
    // a slider set by hand counts over the look's
    for l in look { if !one.set.iter().any(|s| (s.0.group, s.0.name) == (l.0.group, l.0.name)) { one.set.push(l); } }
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
/// taken out, and so is a group with none left; one of the look's stays at 0.
pub fn lay(was: &mut Map<String, Value>, change: &Map<String, Value>) -> Result<(), String> {
    if let Some(look) = change.get("look") { crate::portrait_looks::lay(was, look)?; }
    for (group, v) in change {
        match group.as_str() {
            "person" | "look" => {}
            "points" => crate::portrait_points::lay(was, v)?,
            "spots" | "conceal" | "push" | "dye" | "marks" => { if v.as_array().is_none_or(Vec::is_empty) { was.remove(group); } else { was.insert(group.clone(), v.clone()); } }
            "found" => return Err("what was found is not set by hand".into()),
            _ => {
                let sliders = v.as_object().ok_or_else(|| format!("{group}: sliders by their names"))?;
                let mut to = was.get(group).and_then(Value::as_object).cloned().unwrap_or_default();
                for (name, v) in sliders {
                    let s = slider(group, name).ok_or_else(|| format!("no slider is named {group}.{name}"))?;
                    let (before, in_look) = crate::portrait_looks::before(was, s)?;
                    let mut now = if v.is_null() { How::default() } else { how(s, v, before)? };
                    if v.as_object().is_some_and(|o| !["much", "left", "right"].iter().any(|k| o.contains_key(*k))) && !before.much.any() { now.much = Much { left: USUAL, right: USUAL }; }
                    if now.much.any() || in_look && !v.is_null() { to.insert(name.clone(), kept(s, now)); } else { to.remove(name); }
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
            json!({ "spots": [[0.1, 0.1, 0]] }), json!({ "conceal": [{ "r": 0.1, "at": [] }] }), json!({ "skin": { "smooth": "30" } }), json!({ "dye": [{ "r": 0.1, "at": [[0.5, 0.5]] }] }), json!({ "dye": [{ "r": 0.1, "at": [[0.5, 0.5]], "colour": "#8a4a2a", "much": 101 }] }), json!({ "dye": [{ "r": 0.1, "at": [[9, 0.5]], "colour": "#8a4a2a" }] }), json!({ "points": { "chin": [0, 2] } })] {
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
    fn a_colour_and_a_style_stay_while_the_strength_changes() {
        let mut one = json!({ "person": 1 }).as_object().unwrap().clone();
        let change = |one: &mut Map<String, Value>, v: Value| lay(one, v.as_object().unwrap());
        change(&mut one, json!({ "makeup": { "lips": { "colour": "#AA3040", "style": "matt" }, "blush": { "left": 20 } } })).unwrap();
        assert_eq!(one["makeup"], json!({ "lips": { "much": 50, "colour": "#aa3040", "style": "matt" }, "blush": { "left": 20, "right": 0 } }));
        change(&mut one, json!({ "makeup": { "lips": 30, "blush": { "right": 20 } } })).unwrap();
        assert_eq!(one["makeup"], json!({ "lips": { "much": 30, "colour": "#aa3040", "style": "matt" }, "blush": 20 }));
        let p = Portrait::of(&tool(Value::Object(one.clone()))).unwrap();
        assert_eq!(p.people[0].how("makeup", "lips"), How { much: Much { left: 0.3, right: 0.3 }, colour: Some([0xaa, 0x30, 0x40]), style: 1 });
        change(&mut one, json!({ "makeup": { "foundation": { "much": 10, "colour": "#102030" } } })).unwrap();
        change(&mut one, json!({ "makeup": { "foundation": { "colour": "own" } } })).unwrap();
        assert_eq!(one["makeup"]["foundation"], json!(10));
        change(&mut one, json!({ "makeup": { "lips": 0, "blush": null, "foundation": 0 } })).unwrap();
        assert!(!set(&one), "{one:?}");
        for bad in [json!({ "lips": { "much": 5, "colour": "red" } }), json!({ "lips": { "much": 5, "colour": "#a\u{e9}3e1" } }), json!({ "lips": { "much": 5, "style": "none" } }), json!({ "lips": { "left": 5 } }), json!({ "lips": { "colour": "own" } }),
            json!({ "mend": { "much": 5, "colour": "#aa3040" } }), json!({ "blush": { "much": 5, "left": 5 } }), json!({ "blush": { "much": 101 } })] {
            assert!(change(&mut one, json!({ "makeup": bad })).is_err(), "{bad}");
            assert!(check(&tool(json!({ "makeup": bad }))).is_err(), "{bad}");
        }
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
        for (i, s) in SLIDERS.iter().enumerate() { assert!(!SLIDERS[..i].iter().any(|o| o.group == s.group && o.name == s.name), "{}.{}", s.group, s.name); assert!(s.colours.iter().all(|c| colour(c).is_some())); }
    }
}
