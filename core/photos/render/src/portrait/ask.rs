//! `photos.edit { portrait: [...] }` (photos.md, Portrait: the spec): a person's
//! sliders, places and brush lines laid over what the edit has of them, as the
//! editor's own tab does.
use super::marks;
use crate::ask::Seen;
use crate::light::Picture;
use commonty_photos_core::found::Person;
use commonty_photos_core::portrait::{auto, lay, set};
use commonty_photos_core::portrait_shapes::asked as asked_shape;
use commonty_photos_core::recipe::Recipe;
use commonty_photos_core::tools::Tool;
use serde_json::{json, Map, Value};

const TOOL: &str = "portrait";

/// Each of a list: `{ person: 1 }` or `{ person: "all" }` with what is set;
/// `auto` is Portrait Auto at a strength and `shape` a ready shape, before the rest. `hold` is the whole
/// photo's and needs no person. What is not named stays as it is.
pub fn portrait(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let asked = v.as_array().filter(|a| !a.is_empty()).ok_or("takes a list: [{ person: 1, skin: { smooth: 30 } }]")?;
    let was = r.tool(TOOL).map(|t| t.set.clone()).unwrap_or_default();
    let mut people: Vec<Map<String, Value>> = was.get("people").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.as_object().cloned()).collect();
    let mut hold = was.get("hold").cloned();
    let mut found: Option<Vec<Person>> = None;
    let mut light: Option<Picture> = None;
    for one in asked {
        let mut change = one.as_object().ok_or("each is { person, ... }")?.clone();
        if let Some(h) = change.remove("hold") { hold = h.as_array().is_some_and(|a| !a.is_empty()).then_some(h); }
        let (who, strength, shape) = (change.remove("person"), change.remove("auto"), change.remove("shape").map(|v| asked_shape(&v)).transpose()?);
        if who.is_none() && strength.is_none() && shape.is_none() && change.is_empty() { continue; }
        if change.contains_key("marks") { return Err("what was found is not set by hand".into()); }
        let who: Vec<u64> = match who {
            Some(Value::String(all)) if all == "all" => (1..=everyone(&mut found, seen)?.len() as u64).collect(),
            n => vec![n.as_ref().and_then(Value::as_u64).ok_or("which person: a number from 1, or \"all\"")?],
        };
        if who.is_empty() { return Err("nobody was found in this photo".into()); }
        for n in who {
            let at = match people.iter().position(|p| p.get("person").and_then(Value::as_u64) == Some(n)) {
                // found before: the edit keeps it, whatever would be found now
                Some(at) => at,
                None => {
                    let all = everyone(&mut found, seen)?;
                    let place = (n as usize).checked_sub(1).and_then(|i| all.get(i)).ok_or_else(|| format!("there is no person {n}: {} found in this photo", all.len()))?;
                    people.push(json!({ "person": n, "found": place }).as_object().cloned().unwrap_or_default());
                    people.len() - 1
                }
            };
            let p = &mut people[at];
            if let Some(k) = &strength {
                let k = k.as_f64().filter(|k| (0.0..=100.0).contains(k)).ok_or("auto takes a strength from 0 to 100")?;
                lay(p, &auto(k as f32))?;
            }
            if let Some(s) = &shape { lay(p, s)?; }
            lay(p, &change)?;
            // what blemishes there are is looked for once, and kept with the edit
            if !p.get("skin").is_some_and(|s| s.get("blemishes").is_some()) { p.remove("marks"); } else if !p.contains_key("marks") {
                let light = match &light { Some(l) => l, None => light.insert(Picture::of(seen.picture()?)) };
                let who: Person = serde_json::from_value(p["found"].clone()).map_err(|e| e.to_string())?;
                p.insert("marks".into(), json!(marks(light, &who)));
            }
        }
    }
    people.retain(set);
    people.sort_by_key(|p| p.get("person").and_then(Value::as_u64));
    let said: Vec<Value> = people.iter().map(|p| Value::Object(p.iter().filter(|(k, _)| !["found", "marks"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())).collect();
    let mut to = json!({ "people": people });
    if let Some(h) = hold { to["hold"] = h; }
    r.set(TOOL, (!said.is_empty()).then(|| Tool::new(1, to)));
    Ok(json!(said))
}

fn everyone<'a>(found: &'a mut Option<Vec<Person>>, seen: &dyn Seen) -> Result<&'a [Person], String> {
    if found.is_none() { *found = Some(seen.people()?); }
    Ok(found.as_deref().unwrap_or_default())
}
