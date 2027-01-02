//! Portrait's looks (photos.md, Portrait: the spec): a set of its sliders with
//! a name and a strength. An edit keeps the look whole, so one that is changed
//! later changes no photo:
//!
//! ```json
//! { "person": 1, "look": { "name": "Evening", "much": 70, "set": { "makeup": { "lips": 60 } } }, "makeup": { "blush": 0 } }
//! ```
//!
//! A slider set by hand counts over the look's, at 0 too.
use crate::portrait::{how, kept, slider, How, Much, Slider};
use serde_json::{json, Map, Value};

// what a look chosen takes the place of: makeup, and what is worn with it.
// What was on the face already is mended or taken off as before.
fn worn(group: &str, name: &str) -> bool { matches!((group, name), ("brows", "fill") | ("eyes", "lens")) || group == "makeup" && !["clear", "mend"].contains(&name) }

type Set = (&'static str, &'static str, u8, &'static str, &'static str);
/// Ours: the slider, its strength, its colour and its style, "" for its usual.
const LOOKS: &[(&str, &[Set])] = &[
    ("Natural", &[("brows", "fill", 25, "", ""), ("makeup", "foundation", 20, "", ""), ("makeup", "blush", 22, "#d8857a", ""), ("makeup", "lips", 30, "#b5625c", "satin"), ("makeup", "lashes", 25, "", "")]),
    ("Dewy", &[("brows", "fill", 20, "", ""), ("makeup", "blush", 35, "#e08a80", "lifted"), ("makeup", "highlight", 50, "", ""), ("makeup", "lips", 40, "#c4666a", "gloss"), ("makeup", "lashes", 30, "", ""), ("makeup", "aegyo", 20, "", "")]),
    ("Peach", &[("brows", "fill", 25, "", ""), ("makeup", "blush", 45, "#e8906a", ""), ("makeup", "shadow", 40, "#c97f55", ""), ("makeup", "lips", 50, "#cf6a50", "satin"), ("makeup", "lashes", 40, "", "")]),
    ("Rose", &[("brows", "fill", 25, "", ""), ("makeup", "blush", 45, "#d4667a", ""), ("makeup", "shadow", 40, "#a8586a", ""), ("makeup", "lips", 55, "#b8425e", "blurred"), ("makeup", "lashes", 40, "", "")]),
    ("Berry", &[("brows", "fill", 35, "", ""), ("makeup", "blush", 35, "#a8405a", "lifted"), ("makeup", "shadow", 45, "#6d3048", ""), ("makeup", "lips", 70, "#74203c", "matt"), ("makeup", "liner", 35, "", ""), ("makeup", "lashes", 50, "", "")]),
    ("Bronze", &[("brows", "fill", 30, "", ""), ("makeup", "contour", 40, "", ""), ("makeup", "highlight", 50, "", ""), ("makeup", "blush", 25, "#b8653c", "lifted"), ("makeup", "shadow", 55, "#8a5228", ""), ("makeup", "lips", 45, "#96503c", "satin"), ("makeup", "lashes", 50, "", "")]),
    ("Classic", &[("brows", "fill", 35, "", ""), ("makeup", "foundation", 25, "", ""), ("makeup", "liner", 65, "", "wing"), ("makeup", "lips", 80, "#a3121f", "matt"), ("makeup", "lashes", 50, "", "")]),
    ("Evening", &[("brows", "fill", 40, "", ""), ("makeup", "contour", 35, "", ""), ("makeup", "shadow", 75, "#3c2c34", ""), ("makeup", "liner", 70, "", ""), ("makeup", "lashes", 75, "", ""), ("makeup", "lips", 40, "#a0605a", "satin"), ("makeup", "highlight", 30, "", "")]),
    ("Party", &[("brows", "fill", 35, "", ""), ("makeup", "shadow", 60, "#7a4a8c", ""), ("makeup", "glitter", 60, "", ""), ("makeup", "liner", 50, "", "wing"), ("makeup", "lashes", 70, "", ""), ("makeup", "highlight", 50, "", ""), ("makeup", "lips", 55, "#b03a68", "gloss")]),
    ("Sunny", &[("brows", "fill", 20, "", ""), ("makeup", "freckles", 55, "", ""), ("makeup", "blush", 35, "#cf6a55", "nose"), ("makeup", "lips", 30, "#c0655a", "gloss"), ("makeup", "lashes", 25, "", "")]),
];

/// Each of ours: its name and its sliders, as an edit has them.
pub fn all() -> impl Iterator<Item = (&'static str, Value)> {
    LOOKS.iter().map(|(name, set)| {
        let mut out = json!({});
        for (group, slider, much, colour, style) in *set {
            let mut v = json!({ "much": much });
            if !colour.is_empty() { v["colour"] = json!(colour); }
            if !style.is_empty() { v["style"] = json!(style); }
            out[group][slider] = if v.as_object().is_some_and(|o| o.len() == 1) { json!(much) } else { v };
        }
        (*name, out)
    })
}
/// One of ours, whatever its capitals.
pub fn given(name: &str) -> Option<(&'static str, Value)> { all().find(|l| l.0.eq_ignore_ascii_case(name.trim())) }

fn strength(v: Option<&Value>) -> Result<f32, String> {
    v.map_or(Some(100.0), Value::as_f64).filter(|k| (0.0..=100.0).contains(k)).map(|k| k as f32 / 100.0).ok_or_else(|| "a look's strength is from 0 to 100".into())
}

/// An edit's look as its sliders, each at the look's strength.
pub(crate) fn of(look: &Value) -> Result<Vec<(&'static Slider, How)>, String> {
    let o = look.as_object().filter(|o| o.keys().all(|k| ["name", "much", "set"].contains(&k.as_str()))).ok_or("a look: { name, much, set }")?;
    if o.get("name").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty() || n.chars().count() > 60 || n.chars().any(char::is_control)) { return Err("a look's name is 1 to 60 letters".into()); }
    let k = strength(o.get("much"))?;
    let mut out = Vec::new();
    for (group, all) in o.get("set").and_then(Value::as_object).filter(|s| !s.is_empty()).ok_or("a look has sliders")? {
        for (name, v) in all.as_object().ok_or_else(|| format!("{group}: sliders by their names"))? {
            let s = slider(group, name).ok_or_else(|| format!("no slider is named {group}.{name}"))?;
            let h = how(s, v, How::default())?;
            out.push((s, How { much: Much { left: h.much.left * k, right: h.much.right * k }, ..h }));
        }
    }
    Ok(out)
}

/// How a slider stands before it is changed by hand: as it was set, or else as the look has it.
pub(crate) fn before(one: &Map<String, Value>, s: &'static Slider) -> Result<(How, bool), String> {
    let looks = one.get("look").map_or(Ok(Vec::new()), of)?.into_iter().find(|l| std::ptr::eq(l.0, s) || (l.0.group, l.0.name) == (s.group, s.name));
    let own = one.get(s.group).and_then(|g| g.get(s.name));
    Ok((own.map_or(Ok(looks.map_or(How::default(), |l| l.1)), |v| how(s, v, How::default()))?, looks.is_some()))
}

/// A person's look changed: a name of ours, or `{ name, much, set }`, where a
/// strength alone is the same look's. One chosen anew takes the place of the
/// makeup there was; `null` or "" takes the look off, and the rest stays.
pub(crate) fn lay(was: &mut Map<String, Value>, v: &Value) -> Result<(), String> {
    let asked = match v { Value::Null => json!({ "name": "" }), Value::String(n) => json!({ "name": n }), v => v.clone() };
    let now = was.get("look").cloned();
    let mut to = match (asked.get("name").and_then(Value::as_str), asked.get("set")) {
        (Some(""), None) => {
            was.remove("look");
            still(was);
            return Ok(());
        }
        (None, None) => now.ok_or("there is no look to change: say its name")?,
        (Some(n), None) if given(n).is_none() && now.as_ref().is_some_and(|l| l["name"] == n) => now.unwrap_or_default(),
        (Some(n), None) => { let (name, set) = given(n).ok_or_else(|| format!("no look is named {n}: {}", LOOKS.iter().map(|l| l.0).collect::<Vec<_>>().join(", ")))?; json!({ "name": name, "set": set }) }
        _ => asked.clone(),
    };
    if let Some(k) = asked.get("much") { to["much"] = crate::tools::tidy(json!((strength(Some(k))? * 100.0).round())); }
    if to["much"].is_null() { to["much"] = json!(100); }
    of(&to)?;
    if was.get("look").is_none_or(|l| l["set"] != to["set"]) {
        for (group, all) in was.iter_mut() { if let Some(all) = all.as_object_mut().filter(|_| group != "look") { all.retain(|name, _| !worn(group, name)); } }
    }
    was.insert("look".into(), to);
    still(was);
    Ok(())
}
// what was held at 0 against a look that is gone, and groups with nothing left
fn still(one: &mut Map<String, Value>) {
    let look: Vec<_> = one.get("look").and_then(|l| of(l).ok()).unwrap_or_default();
    let groups: Vec<String> = one.iter().filter(|(k, v)| v.is_object() && !["look", "found"].contains(&k.as_str())).map(|(k, _)| k.clone()).collect();
    for g in groups {
        let Some(all) = one.get_mut(&g).and_then(Value::as_object_mut) else { continue };
        all.retain(|name, v| look.iter().any(|(s, _)| s.group == g && s.name == name) || slider(&g, name).and_then(|s| how(s, v, How::default()).ok()).is_none_or(|h| h.much.any()));
        if all.is_empty() { one.remove(&g); }
    }
}

/// A person's settings with the look's in them, as one set of sliders: what a
/// look saved from this person is made of. Nobody and no place is in it.
pub fn made_of(one: &Map<String, Value>) -> Result<Value, String> {
    let mut out = json!({});
    for s in crate::portrait::SLIDERS {
        let (h, _) = before(one, s)?;
        if h.much.any() { out[s.group][s.name] = kept(s, h); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portrait;

    fn one(v: Value) -> Map<String, Value> { v.as_object().unwrap().clone() }
    fn change(p: &mut Map<String, Value>, v: Value) -> Result<(), String> { portrait::lay(p, v.as_object().unwrap()) }

    #[test]
    fn each_of_ours_reads_and_has_its_own_name() {
        for (name, set) in all() {
            assert!(of(&json!({ "name": name, "set": set })).unwrap().iter().all(|(s, h)| worn(s.group, s.name) && h.much.any()), "{name}");
            assert_eq!(given(&name.to_uppercase()).unwrap().0, name);
        }
        let mut names: Vec<_> = all().map(|l| l.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), LOOKS.len());
    }

    #[test]
    fn a_slider_set_by_hand_counts_over_the_look() {
        let mut p = one(json!({ "person": 1, "skin": { "smooth": 30 }, "makeup": { "dimples": 40, "clear": 80 } }));
        change(&mut p, json!({ "look": "classic", "makeup": { "blush": 20 } })).unwrap();
        assert_eq!((&p["skin"], &p["makeup"]), (&json!({ "smooth": 30 }), &json!({ "blush": 20, "clear": 80 })), "the makeup there was goes, and what is named with the look stays");
        // half of it, and its lips' colour as it was
        change(&mut p, json!({ "look": { "much": 50 } })).unwrap();
        assert_eq!(before(&p, slider("makeup", "lips").unwrap()).unwrap().0.much.left, 0.4);
        change(&mut p, json!({ "makeup": { "lips": 60, "liner": 0 } })).unwrap();
        assert_eq!(p["makeup"], json!({ "blush": 20, "clear": 80, "liner": { "much": 0, "style": "wing" }, "lips": { "much": 60, "colour": "#a3121f", "style": "matt" } }));
        let whole = made_of(&p).unwrap();
        assert!(whole["makeup"].get("liner").is_none() && whole["makeup"]["lashes"] == json!(25) && whole["skin"]["smooth"] == json!(30), "{whole}");
        // null: as the look has it again
        change(&mut p, json!({ "makeup": { "lips": null } })).unwrap();
        assert!(p["makeup"].get("lips").is_none());
        // off: nothing is held at 0 against nothing
        change(&mut p, json!({ "look": null })).unwrap();
        assert!(p.get("look").is_none() && p["makeup"] == json!({ "blush": 20, "clear": 80 }), "{p:?}");
    }

    #[test]
    fn a_look_is_held_to_its_limits() {
        let mut p = one(json!({ "person": 1 }));
        for bad in [json!({ "look": "nothing like it" }), json!({ "look": { "much": 50 } }), json!({ "look": { "name": "Classic", "much": 101 } }), json!({ "look": { "name": "x", "set": {} } }), json!({ "look": { "name": "x", "set": { "makeup": { "nose": 200 } } } }),
            json!({ "look": { "name": "x", "set": { "found": { "face": 1 } } } }), json!({ "look": { "name": "x", "set": { "spots": [[0.1, 0.1, 0.1]] } } }), json!({ "look": { "name": "x".repeat(61), "set": { "makeup": { "lips": 1 } } } })] {
            assert!(change(&mut p, bad.clone()).is_err(), "{bad}");
            assert_eq!(p.len(), 1);
        }
    }
}
