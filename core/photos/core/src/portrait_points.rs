//! The places of a face that can be moved by hand (photos.md, Portrait: the
//! spec): each by its name, `mouth.corner.left` as the photo shows it, and how
//! far it is moved in the face's own measure, the distance between its eyes,
//! across and down. So it holds for a face however large it is and however it
//! is turned, and goes along with it in a video.
use serde_json::{json, Map, Value};

/// One of them: which of the face's points it is (`found.rs`), on the left and
/// on the right where there are two, and how far round it the face goes along.
#[derive(Debug, PartialEq)]
pub struct Handle { pub name: &'static str, pub at: (usize, Option<usize>), pub reach: f32 }
const fn one(name: &'static str, at: usize, reach: f32) -> Handle { Handle { name, at: (at, None), reach } }
const fn two(name: &'static str, left: usize, right: usize, reach: f32) -> Handle { Handle { name, at: (left, Some(right)), reach } }

pub const HANDLES: [Handle; 17] = [
    one("forehead", 10, 0.7), two("temple", 127, 356, 0.55), two("cheek", 234, 454, 0.6), two("jaw", 172, 397, 0.65), one("chin", 152, 0.7),
    two("brow.in", 107, 336, 0.3), two("brow.peak", 105, 334, 0.33), two("brow.out", 70, 300, 0.33),
    two("eye.in", 133, 362, 0.24), two("eye.out", 33, 263, 0.26), two("eye.top", 159, 386, 0.24), two("eye.under", 145, 374, 0.24),
    one("nose.tip", 1, 0.35), two("nose.wing", 129, 358, 0.28), two("mouth.corner", 61, 291, 0.32), one("lip.top", 0, 0.3), one("lip.under", 17, 0.3),
];

/// How far one may go, as a part of its reach: further, and the face would fold.
const FAR: f32 = 0.45;

/// A place moved: the face's point, its reach, and how far across and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved { pub at: usize, pub reach: f32, pub by: [f32; 2] }

fn named(name: &str) -> Option<(usize, f32)> {
    HANDLES.iter().find_map(|h| match h.at {
        (at, None) if h.name == name => Some((at, h.reach)),
        (l, Some(r)) => name.strip_prefix(h.name).and_then(|side| match side { ".left" => Some((l, h.reach)), ".right" => Some((r, h.reach)), _ => None }),
        _ => None,
    })
}

/// Every name, with its point and how far it may go: what the editor draws.
pub fn all() -> Value {
    HANDLES.iter().flat_map(|h| match h.at { (at, None) => vec![(h.name.to_string(), at)], (l, Some(r)) => vec![(format!("{}.left", h.name), l), (format!("{}.right", h.name), r)] }.into_iter().map(move |(name, at)| json!({ "name": name, "at": at, "most": most(h.reach) }))).collect()
}
fn most(reach: f32) -> f64 { (f64::from(reach * FAR) * 1000.0).round() / 1000.0 }

fn moved(name: &str, v: &Value) -> Result<Moved, String> {
    let (at, reach) = named(name).ok_or_else(|| format!("no place of a face is named {name}: {}", HANDLES.iter().map(|h| if h.at.1.is_some() { format!("{}.left or .right", h.name) } else { h.name.to_string() }).collect::<Vec<_>>().join(", ")))?;
    let by: [f32; 2] = serde_json::from_value(v.clone()).ok().filter(|b: &[f32; 2]| b.iter().all(|v| v.is_finite() && v.abs() <= 10.0)).ok_or_else(|| format!("{name} takes [across, down], in parts of the distance between the eyes"))?;
    Ok(Moved { at, reach, by })
}

/// As an edit has them, each within how far it may go.
pub fn of(v: &Value) -> Result<Vec<Moved>, String> {
    v.as_object().ok_or("points by their names")?.iter().map(|(name, v)| {
        let m = moved(name, v)?;
        if f64::from(m.by[0].hypot(m.by[1])) > most(m.reach) + 0.002 { return Err(format!("{name} can't go so far")); }
        Ok(m)
    }).collect()
}

/// `change` laid over what was moved: null or [0, 0] brings one back, and one
/// that is asked to go too far goes as far as it may.
pub fn lay(was: &mut Map<String, Value>, change: &Value) -> Result<(), String> {
    if change.is_null() { was.remove("points"); return Ok(()); }
    let mut to = was.get("points").and_then(Value::as_object).cloned().unwrap_or_default();
    for (name, v) in change.as_object().ok_or("points by their names")? {
        let m = if v.is_null() { moved(name, &json!([0, 0]))? } else { moved(name, v)? };
        let (x, y) = (f64::from(m.by[0]), f64::from(m.by[1]));
        let k = (most(m.reach) / x.hypot(y).max(1e-9)).min(1.0);
        let n = |v: f64| crate::tools::tidy(json!((v * k * 1000.0).round() / 1000.0));
        let by = json!([n(x), n(y)]);
        if by == json!([0, 0]) { to.remove(name); } else { to.insert(name.clone(), by); }
    }
    if to.is_empty() { was.remove("points"); } else { was.insert("points".into(), Value::Object(to)); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_moved_by_name_and_no_further_than_they_may() {
        let mut p = Map::new();
        lay(&mut p, &json!({ "chin": [0, 0.1], "eye.out.left": [-5, 0] })).unwrap();
        assert_eq!(p["points"], json!({ "chin": [0, 0.1], "eye.out.left": [-0.117, 0] }));
        let read = of(&p["points"]).unwrap();
        assert_eq!((read[0].at, read[1].at, read[1].by), (152, 33, [-0.117, 0.0]));
        lay(&mut p, &json!({ "chin": null })).unwrap();
        assert_eq!(p["points"], json!({ "eye.out.left": [-0.117, 0] }));
        lay(&mut p, &json!({ "eye.out.left": [0, 0] })).unwrap();
        assert!(p.is_empty());
        for bad in [json!({ "ear": [0, 0.1] }), json!({ "eye.out": [0, 0.1] }), json!({ "chin.left": [0, 0.1] }), json!({ "chin": 3 }), json!({ "chin": [0, 1e9] }), json!([1])] { assert!(lay(&mut p, &bad).is_err(), "{bad}"); }
        assert!(of(&json!({ "chin": [0, 0.5] })).is_err(), "an edit that goes further is not drawn");
        // every one it says is one it takes, as far as it says
        for h in all().as_array().unwrap() { assert!(of(&json!({ h["name"].as_str().unwrap(): [h["most"], 0] })).is_ok(), "{h}"); }
    }
}
