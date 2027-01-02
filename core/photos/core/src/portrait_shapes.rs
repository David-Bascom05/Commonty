//! Portrait's ready shapes (photos.md, Portrait: the spec): a name for some of
//! the sliders of a face or a body, with a strength. Choosing one sets those
//! sliders and nothing else is kept of it, so each can be moved on by hand.
use serde_json::{json, Map, Value};

type Set = &'static [(&'static str, f32)];
/// Its name, whether it is the body's or the face's, and what it sets at 100.
const SHAPES: &[(&str, &str, Set)] = &[
    ("Natural", "body", &[("waist", -20.0), ("belly", -20.0), ("legs", 15.0), ("arms", -12.0), ("thighs", -12.0), ("back", 30.0)]),
    ("Athletic", "body", &[("waist", -35.0), ("belly", -45.0), ("shoulders", 20.0), ("square", 25.0), ("chest", 10.0), ("seat", 25.0), ("legs", 20.0), ("muscle", 45.0), ("back", 50.0)]),
    ("Muscular", "body", &[("shoulders", 50.0), ("chest", 30.0), ("upper", 45.0), ("forearms", 25.0), ("trapezius", 30.0), ("thighs", 20.0), ("calves", 20.0), ("waist", -25.0), ("belly", -50.0), ("muscle", 90.0), ("back", 50.0)]),
    ("Long", "body", &[("height", 50.0), ("legs", 70.0), ("neck", 25.0), ("thighs", -20.0), ("calves", -20.0), ("back", 50.0)]),
    ("Slim", "body", &[("waist", -55.0), ("belly", -55.0), ("hips", -25.0), ("arms", -50.0), ("thighs", -50.0), ("calves", -40.0), ("slimneck", 25.0), ("legs", 25.0)]),
    ("Oval", "face", &[("width", -20.0), ("jaw", -30.0), ("cheekbones", -20.0), ("smooth", 60.0)]),
    ("Heart", "face", &[("v", 55.0), ("jaw", -35.0), ("point", 30.0), ("cheekbones", 10.0), ("smooth", 30.0)]),
    ("Round", "face", &[("width", 15.0), ("short", 35.0), ("jaw", 15.0), ("chin", -25.0), ("point", -20.0), ("smooth", 50.0)]),
    ("Square", "face", &[("jaw", 45.0), ("point", -30.0), ("cheekbones", -10.0), ("temples", 10.0)]),
];

/// What a shape sets, with those others of its kind set at 0.
fn whole(kind: &str, set: Set) -> Map<String, Value> {
    SHAPES.iter().filter(|s| s.1 == kind).flat_map(|s| s.2).map(|(n, _)| ((*n).to_string(), json!(set.iter().find(|s| s.0 == *n).map_or(0, |s| s.1 as i32)))).collect()
}
/// Each one's name, its kind, and what it sets at 100.
pub fn all() -> impl Iterator<Item = (&'static str, &'static str, Map<String, Value>)> { SHAPES.iter().map(|(n, k, s)| (*n, *k, whole(k, s))) }

/// "slim", "slim/60" or `{ name: "slim", much: 60 }` as the sliders it sets;
/// "none" takes the sliders of every shape back to 0.
pub fn asked(v: &Value) -> Result<Map<String, Value>, String> {
    let say = || format!("shape takes one of {}, or none, and a strength from 0 to 100", SHAPES.iter().map(|s| s.0).collect::<Vec<_>>().join(", "));
    let (name, much) = match v {
        Value::String(s) => (s.as_str(), 100.0),
        Value::Object(o) if o.keys().all(|k| k == "name" || k == "much") => (o.get("name").and_then(Value::as_str).ok_or_else(say)?, match o.get("much") { None => 100.0, Some(m) => m.as_f64().filter(|m| (0.0..=100.0).contains(m)).ok_or_else(say)? }),
        _ => return Err(say()),
    };
    let mut out = Map::new();
    if name.eq_ignore_ascii_case("none") {
        for kind in ["face", "body"] { out.insert(kind.into(), Value::Object(whole(kind, &[]))); }
        return Ok(out);
    }
    let (_, kind, set) = SHAPES.iter().find(|s| s.0.eq_ignore_ascii_case(name)).ok_or_else(say)?;
    let set = whole(kind, set).into_iter().map(|(n, v)| { let v = (v.as_f64().unwrap_or(0.0) * much / 100.0).round(); (n, crate::tools::tidy(json!(v))) }).collect();
    out.insert((*kind).into(), Value::Object(set));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portrait::{auto, lay, slider};

    #[test]
    fn a_shape_sets_its_own_sliders_and_goes_back() {
        for (name, kind, set) in all() {
            for (n, v) in &set { let s = slider(kind, n).unwrap_or_else(|| panic!("{name}: {kind}.{n}")); assert!(v.as_f64().unwrap() >= f64::from(s.low), "{name}: {n}"); }
        }
        let mut one = json!({ "body": { "shoulders": 7, "straight": 20 }, "skin": { "smooth": 30 } }).as_object().unwrap().clone();
        lay(&mut one, &asked(&json!({ "name": "slim", "much": 50 })).unwrap()).unwrap();
        // the last shape's are gone, what no shape sets stays
        assert!(one["body"].get("shoulders").is_none() && one["body"]["straight"] == 20 && one["skin"]["smooth"] == 30, "{one:?}");
        assert_eq!(one["body"]["arms"], -25);
        lay(&mut one, &asked(&json!("none")).unwrap()).unwrap();
        assert_eq!(Value::Object(one), json!({ "body": { "straight": 20 }, "skin": { "smooth": 30 } }));
        for bad in [json!("tall"), json!(3), json!({ "name": "Slim", "much": 101 }), json!({ "much": 5 })] { assert!(asked(&bad).is_err(), "{bad}"); }
    }
    // (the spec: what Auto starts with never changes anyone's shape)
    #[test]
    fn auto_has_no_shape() {
        let a = auto(100.0);
        for (_, kind, set) in all() { for n in set.keys() { assert!(a.get(kind).and_then(|g| g.get(n)).is_none()); } }
        assert!(["face", "body", "nose", "mouth"].iter().all(|g| !a.contains_key(*g)));
    }
}
