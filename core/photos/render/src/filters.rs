//! What a program asks of Filters (photos.md, `photos.edit`): a look by its
//! name, and the colours of another photo. What it may see of either is
//! answered by whoever asks for it (ask.rs, `Seen`).
use crate::ask::Seen;
use crate::stages::Photo;
use commonty_photos_core::looks::{Look, LOOK};
use commonty_photos_core::recipe::Recipe;
use serde_json::{json, Value};

fn strength(v: &Value) -> Result<f32, String> {
    match &v["strength"] { Value::Null => Ok(100.0), s => s.as_f64().map(|s| s as f32).ok_or_else(|| "its strength is a number from 0 to 200".into()) }
}
fn only(v: &Value, known: &[&str]) -> Result<(), String> {
    let o = v.as_object().ok_or_else(|| known.join(" and "))?;
    o.keys().find(|k| !known.contains(&k.as_str())).map_or(Ok(()), |k| Err(format!("{k} is not known here")))
}
fn put(r: &mut Recipe, l: Look) -> Result<Value, String> {
    if let Some(n) = l.unknown() { return Err(format!("this version of Commonty can't draw {n} yet")); }
    let t = l.tool();
    commonty_photos_core::looks::check(&t)?;
    r.set(LOOK, Some(t));
    Ok(json!({ "name": l.name, "strength": l.strength }))
}

/// `{ name, strength? }`, one of the app's or the person's own; the strength
/// alone changes the one that is set; null takes it off.
pub(crate) fn look(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    if v.is_null() { r.set(LOOK, None); return Ok(Value::Null); }
    only(v, &["name", "strength"])?;
    let l = match (v["name"].as_str(), r.tool(LOOK)) {
        (Some(n), _) => seen.look(n)?,
        (None, Some(t)) if v["name"].is_null() => Look::of(t)?,
        _ => return Err("say which look, by its name".into()),
    };
    put(r, Look { strength: strength(v)?, ..l })
}

/// `{ id, strength? }`: the colours of that photo, as it is seen now.
pub(crate) fn matched(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    only(v, &["id", "strength"])?;
    let other = seen.other(v["id"].as_str().ok_or("say which photo, by its id")?)?;
    // what lies over this one is not in the way, and a look before it is replaced
    let mut own = r.clone();
    for n in [LOOK, "vignette", "grain"] { own.set(n, None); }
    let own = Photo::of(seen.picture()?, seen.size()?).draw(&own)?;
    put(r, Look { strength: strength(v)?, ..crate::matching::matched(&own, &other) })
}

#[cfg(test)]
mod tests {
    use crate::ask::{ask, Seen};
    use crate::RgbImage;
    use commonty_photos_core::{looks::{self, Look}, recipe::Recipe, tools::Tool};
    use image::Rgb;
    use serde_json::{json, Value};

    struct One(RgbImage);
    impl Seen for One {
        fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.0) }
        fn look(&self, name: &str) -> Result<Look, String> {
            if name == "Sun" { return Ok(Look::new("Sun", [("exposure".to_string(), Tool::new(1, json!({ "amount": 1 })))].into())); }
            if name == "Later" { return Ok(Look::new("Later", [("later".to_string(), Tool::new(1, json!({})))].into())); }
            looks::given(name).ok_or_else(|| "no such look".into())
        }
        fn other(&self, id: &str) -> Result<RgbImage, String> { if id == "b" { Ok(RgbImage::from_pixel(20, 10, Rgb([200, 180, 150]))) } else { Err("no such photo".into()) } }
    }

    #[test]
    fn a_look_is_set_by_its_name_and_changed_by_its_strength() {
        let seen = One(RgbImage::from_pixel(20, 10, Rgb([90, 90, 90])));
        let mut r = Recipe::default();
        let mut asked = |v: Value| ask(&mut r, json!({ "look": v }).as_object().unwrap(), &seen).map(|m| m["look"].clone());
        assert_eq!(asked(json!({ "name": "Sun" })).unwrap(), json!({ "name": "Sun", "strength": 100.0 }));
        assert_eq!(asked(json!({ "strength": 30 })).unwrap()["strength"], 30.0);
        for bad in [json!({ "name": "None" }), json!({ "name": "Later" }), json!({ "strength": 201 }), json!({ "strength": "9" }), json!({ "name": "Sun", "tools": {} }), json!("Sun"), json!({ "name": 3 })] { assert!(asked(bad.clone()).is_err(), "{bad}"); }
        assert!(asked(Value::Null).unwrap().is_null() && r.is_empty());
        assert!(ask(&mut r, json!({ "look": { "strength": 5 } }).as_object().unwrap(), &seen).is_err(), "none is set");
    }

    #[test]
    fn a_match_asks_for_the_other_photo_first() {
        let seen = One(RgbImage::from_pixel(20, 10, Rgb([90, 90, 90])));
        let mut r = Recipe::default();
        let mut asked = |v: Value| ask(&mut r, json!({ "match": v }).as_object().unwrap(), &seen);
        assert!(asked(json!({ "id": "a" })).unwrap_err().contains("no such photo"));
        assert!(asked(json!({})).is_err() && asked(Value::Null).is_err());
        // as far as this version can draw what it comes to
        match asked(json!({ "id": "b", "strength": 50 })) { Ok(m) => assert_eq!(m["match"]["strength"], 50.0), Err(e) => assert!(e.contains("can't draw curves"), "{e}") }
    }
}
