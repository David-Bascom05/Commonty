//! How a Live Photo's film plays (docs/design/photos-live.md): kept in the
//! photo's edit as the tool `motion` (tools.rs), as settings alone. Neither
//! the picture nor the film is changed by it.
use crate::recipe::Recipe;
use crate::tools::Tool;
use serde_json::{json, Value};

pub const NAME: &str = "motion";
/// The longest film one of these is, in milliseconds
const MOST: u64 = 60_000;
/// The least that is left of one that is cut
const LEAST: u64 = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    /// over and over; `bounce`: there and back
    pub loops: bool,
    pub bounce: bool,
    /// its first and last moment, in milliseconds
    pub trim: Option<(u32, u32)>,
    /// played and handed on with no sound
    pub silent: bool,
}

/// A tool's settings held to what it takes (`TOOLS`).
pub fn check(t: &Tool) -> Result<(), String> { of(t).map(|_| ()) }

fn of(t: &Tool) -> Result<Motion, String> {
    if let Some(k) = t.set.keys().find(|k| !["effect", "trim", "sound"].contains(&k.as_str())) { return Err(format!("effect, trim and sound, not {k}")); }
    let mut m = Motion::default();
    match t.set.get("effect").map(|e| e.as_str()) {
        None => {}
        Some(Some("loop")) => m.loops = true,
        Some(Some("bounce")) => m.bounce = true,
        _ => return Err("effect is loop or bounce".into()),
    }
    if let Some(v) = t.set.get("trim") {
        let ends = v.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a[0].as_u64()?, a[1].as_u64()?)));
        let (from, to) = ends.filter(|(a, b)| *b <= MOST && a + LEAST <= *b).ok_or("trim is its first and last moment in milliseconds")?;
        m.trim = Some((from as u32, to as u32));
    }
    m.silent = match t.set.get("sound") { None => false, Some(v) => !v.as_bool().ok_or("sound is true or false")? };
    Ok(m)
}

/// How this edit plays the film; as it was taken without one.
pub fn read(r: Option<&Recipe>) -> Motion { r.and_then(|r| r.tool(NAME)).and_then(|t| of(t).ok()).unwrap_or_default() }

/// The edit with this asked of its film (`photos.edit`'s `motion`, and the
/// page's): what is named is set, null puts it back, the rest stays.
pub fn ask(r: &mut Recipe, asked: &Value) -> Result<Value, String> {
    let asked = asked.as_object().ok_or("effect, trim or sound")?;
    // one of a later version is not changed by halves
    if r.tools.contains_key(NAME) && r.tool(NAME).is_none() { return Err("a newer version set this".into()); }
    let mut set = r.tool(NAME).map(|t| t.set.clone()).unwrap_or_default();
    for (k, v) in asked {
        if v.is_null() || (k == "sound" && *v == json!(true)) { set.remove(k); } else { set.insert(k.clone(), v.clone()); }
    }
    let t = Tool::new(1, Value::Object(set));
    check(&t)?;
    let now = Value::Object(t.set.clone());
    r.set(NAME, (!t.set.is_empty()).then_some(t));
    Ok(now)
}

/// Whether the film may be seen with this edit: it changes nothing of the
/// picture. One that does would leave in the film what it covers or cuts off.
pub fn shows(r: Option<&Recipe>) -> bool {
    r.is_none_or(|r| {
        let mut rest = r.clone();
        rest.set(NAME, None);
        // (nor one with nothing in it: a version left out of that what it did not know)
        r.tool(NAME).is_some() && rest == Recipe::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_is_set_and_the_rest_stays() {
        let mut r = Recipe::default();
        assert_eq!(ask(&mut r, &json!({ "effect": "bounce", "trim": [500, 2000] })).unwrap(), json!({ "effect": "bounce", "trim": [500, 2000] }));
        ask(&mut r, &json!({ "sound": false })).unwrap();
        assert_eq!(read(Some(&r)), Motion { loops: false, bounce: true, trim: Some((500, 2000)), silent: true });
        for bad in [json!(3), json!({ "effect": "spin" }), json!({ "trim": [5] }), json!({ "trim": [900, 950] }), json!({ "trim": [0, 99_000] }), json!({ "trim": [-5, 900] }), json!({ "sound": 1 }), json!({ "speed": 2 })] {
            let was = r.clone();
            assert!(ask(&mut r, &bad).is_err(), "{bad}");
            assert_eq!(r, was, "{bad}");
        }
        ask(&mut r, &json!({ "effect": null, "trim": null, "sound": true })).unwrap();
        assert!(r.is_empty(), "as taken again it is no edit");
    }

    // the film never shows what an edit covers or cuts off
    #[test]
    fn a_film_is_seen_only_where_the_picture_is_as_it_was_taken() {
        let mut r = Recipe::default();
        ask(&mut r, &json!({ "effect": "loop" })).unwrap();
        assert!(shows(None) && shows(Some(&r)) && !shows(Some(&Recipe::default())));
        let with = |f: &dyn Fn(&mut Recipe)| { let mut r = r.clone(); f(&mut r); shows(Some(&r)) };
        assert!(!with(&|r| r.turns = 1));
        assert!(!with(&|r| r.crop = Some(crate::recipe::Rect { x: 0.0, y: 0.0, w: 0.5, h: 0.5 })));
        assert!(!with(&|r| r.set("exposure", Some(Tool::new(1, json!({ "amount": 1 }))))));
        assert!(!with(&|r| { r.other.insert("later".into(), json!(1)); }));
        assert!(!with(&|r| { r.tools.insert(NAME.into(), Tool::new(2, json!({}))); }), "one this version can't read");
    }
}
