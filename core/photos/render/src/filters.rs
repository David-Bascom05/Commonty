//! What a program asks of Filters (photos.md, `photos.edit`): a look by its
//! name, and the colours of another photo. What it may see of either is
//! answered by whoever asks for it (ask.rs, `Seen`).
use crate::{ask::Seen, RgbImage};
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
        (Some(n), _) => Look::of(seen.look(n)?.tool(LOOK).ok_or("no such look")?)?,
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

/// The most looks on one sheet, and how many stand side by side on it.
pub const LOOKS_MOST: usize = 256;
pub const LOOKS_ACROSS: u32 = 16;
const SIDE_MOST: u32 = 192;

/// The edit as it is through each of these looks in place of its own, none
/// with None: squares of `side` from the middle of what is left of the photo,
/// in one JPEG. `picture` is a smaller one of a photo of the size `whole`.
pub fn looks_sheet(picture: &RgbImage, whole: (u32, u32), recipe: &Recipe, looks: &[Option<Look>], side: u32) -> Result<Vec<u8>, String> {
    if looks.is_empty() || looks.len() > LOOKS_MOST || !(16..=SIDE_MOST).contains(&side) { return Err("no such sheet".into()); }
    recipe.check()?;
    if recipe.uncovers() { return Err(crate::edit::NEWER.into()); }
    // no larger than it takes to fill a square with what is left
    let left = crate::warp::placed(RgbImage::new(picture.width().min(64), (picture.height() * picture.width().min(64) / picture.width().max(1)).max(1)), recipe);
    let k = side as f32 / left.width().min(left.height()).max(1) as f32 * picture.width().min(64) as f32 / picture.width().max(1) as f32;
    let to = |v: u32| ((v as f32 * k.min(1.0)).ceil() as u32).max(1);
    let small = Photo::of(&crate::resize(picture, to(picture.width()), to(picture.height()), None)?, whole);
    let one = |l: &Option<Look>| -> Result<RgbImage, String> {
        let mut r = Recipe { markup: Vec::new(), ..recipe.clone() };
        // (an older edit's filter is what a look is now)
        if l.is_some() { r.filter = None; }
        r.set(LOOK, l.as_ref().map(Look::tool));
        let mut img = crate::warp::placed(if crate::stages::any(&r) { small.draw(&r)? } else { small.draw(&Recipe::default())? }, &r);
        crate::edit::adjust(&mut img, &r);
        let (w, h) = img.dimensions();
        let s = w.min(h).max(1);
        crate::resize(&image::imageops::crop_imm(&img, (w - s) / 2, (h - s) / 2, s, s).to_image(), side, side, None)
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
    let cells: Vec<Result<RgbImage, String>> = std::thread::scope(|s| {
        let parts: Vec<_> = looks.chunks(looks.len().div_ceil(threads)).map(|c| (c.len(), s.spawn(move || c.iter().map(one).collect::<Vec<_>>()))).collect();
        parts.into_iter().flat_map(|(n, p)| p.join().unwrap_or_else(|_| (0..n).map(|_| Err("it cannot be drawn".into())).collect())).collect()
    });
    let n = looks.len() as u32;
    let mut out = RgbImage::from_pixel(n.min(LOOKS_ACROSS) * side, n.div_ceil(LOOKS_ACROSS) * side, image::Rgb([225, 228, 226]));
    for (i, cell) in (0u32..).zip(cells) { image::imageops::replace(&mut out, &cell?, i64::from(i % LOOKS_ACROSS * side), i64::from(i / LOOKS_ACROSS * side)); }
    crate::jpeg(&out, 90)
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
        fn look(&self, name: &str) -> Result<Recipe, String> {
            if name == "Sun" { return Ok(Look::new("Sun", [("exposure".to_string(), Tool::new(1, json!({ "amount": 1 })))].into()).edit()); }
            if name == "Later" { return Ok(Look::new("Later", [("later".to_string(), Tool::new(1, json!({})))].into()).edit()); }
            looks::given(name).map(|l| l.edit()).ok_or_else(|| "no such look".into())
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
    fn a_sheet_has_this_photo_through_each_look() {
        // its left half red, its right half blue, and only the right half kept
        let photo = RgbImage::from_fn(300, 200, |x, _| if x < 150 { Rgb([200, 30, 30]) } else { Rgb([30, 30, 200]) });
        let r = Recipe { crop: Some(commonty_photos_core::recipe::Rect { x: 0.5, y: 0.0, w: 0.5, h: 1.0 }), ..Recipe::default() };
        let looks: Vec<Option<Look>> = std::iter::once(None).chain(looks::LOOKS.iter().map(|l| Some(l.look()))).collect();
        let t = std::time::Instant::now();
        let sheet = image::load_from_memory(&super::looks_sheet(&photo, (3000, 2000), &r, &looks, 40).unwrap()).unwrap().into_rgb8();
        eprintln!("{} looks in {:?}", looks.len(), t.elapsed());
        assert_eq!(sheet.dimensions(), (16 * 40, 2 * 40));
        let at = |i: u32| sheet.get_pixel(i % 16 * 40 + 20, i / 16 * 40 + 20).0;
        assert!(at(0)[2] > 190 && at(0)[0] < 45, "{:?}", at(0));
        for (i, l) in (1..).zip(looks::LOOKS) { if ["Mono", "Noir", "Silver"].contains(&l.name) { let p = at(i); assert!(p[0].abs_diff(p[2]) < 6, "{} {p:?}", l.name); } }
        assert!(super::looks_sheet(&photo, (300, 200), &r, &[], 40).is_err() && super::looks_sheet(&photo, (300, 200), &r, &looks, 4000).is_err());
    }

    // no look for every photo takes what stands in shadow away (Noir may), nor
    // turns what is grey into bands; Sepia is brown, whatever it is a photo of
    #[test]
    fn a_look_keeps_the_shadows_and_sepia_is_brown() {
        // a ramp of greys with colours under it, from a deep shadow to white
        let of = RgbImage::from_fn(240, 60, |x, y| { let v = 24 + x * 231 / 239; Rgb(if y < 30 { [v as u8; 3] } else { match x % 3 { 0 => [v as u8, 40, 30], 1 => [40, v as u8, 50], _ => [40, 60, v as u8] } }) });
        for l in looks::LOOKS {
            let out = crate::stages::Photo::of(&of, (240, 60)).draw(&l.look().edit()).unwrap();
            let row: Vec<i32> = (0..240).map(|x| out.get_pixel(x, 10).0.iter().map(|v| i32::from(*v)).sum()).collect();
            if l.name != "Noir" { assert!(row[0] > 21, "{} {}", l.name, row[0]); }
            if l.name == "Sepia" { for x in (20..230).step_by(10) { let p = out.get_pixel(x, 10); assert!(p[0] > p[1] && p[1] > p[2] && p[0] - p[2] > 12, "{x} {p:?}"); } }
        }
    }

    #[test]
    fn a_match_asks_for_the_other_photo_first() {
        let seen = One(RgbImage::from_pixel(20, 10, Rgb([90, 90, 90])));
        let mut r = Recipe::default();
        let mut asked = |v: Value| ask(&mut r, json!({ "match": v }).as_object().unwrap(), &seen);
        assert!(asked(json!({ "id": "a" })).unwrap_err().contains("no such photo"));
        assert!(asked(json!({})).is_err() && asked(Value::Null).is_err());
        assert_eq!(asked(json!({ "id": "b", "strength": 50 })).unwrap()["match"]["strength"], 50.0);
    }
}
