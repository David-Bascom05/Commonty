//! Remove in the edit (photos.md, Remove: the spec): a list of what was taken
//! out, each on the photo as the ones before it left it.
use crate::ask::Seen;
use crate::light::Picture;
use crate::stages::See;
use commonty_photos_core::{recipe::{Point, Recipe}, tools::Tool};
use commonty_photos_remove::{fill, reflection, shadow, Gone};
use commonty_photos_select as select;
use serde::Deserialize;
use serde_json::{json, Value};

const NAME: &str = "remove";
/// The longer side of the picture things are found and filled on.
pub const WORKED_ON: u32 = 1600;
/// How far past a selection's edge is taken out, in parts of the photo's
/// width: the last pixels of a thing are mixed with what is behind it, and
/// left there they would show its outline.
const EDGE: f32 = 0.004;

/// What an edit takes out.
pub fn gone(r: &Recipe) -> Result<Vec<Gone>, String> {
    r.tool(NAME).and_then(|t| t.set.get("gone")).map_or(Ok(vec![]), |g| Vec::<Gone>::deserialize(g).map_err(|_| "an edit with something taken out that does not read".into()))
}

pub(crate) fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    for g in gone(see.recipe)? { g.draw(&mut p.px, p.width); }
    Ok(())
}

fn set(r: &mut Recipe, all: &[Gone]) -> Result<(), String> {
    let mut t = Tool::new(1, json!({ "gone": serde_json::to_value(all).map_err(|e| e.to_string())? }));
    // where it cannot be drawn, what was taken out would be seen
    t.hides = true;
    r.set(NAME, (!all.is_empty()).then_some(t));
    Ok(())
}

/// The picture a selection is made on: the screen's, `WORKED_ON` at most.
pub fn worked_on(img: &image::RgbImage) -> Result<select::Picture, String> {
    let (w, h) = img.dimensions();
    let k = f64::from(WORKED_ON) / f64::from(w.max(h));
    let small;
    let img = if k < 1.0 {
        let side = |n: u32| ((f64::from(n) * k).round() as u32).max(1);
        small = image::imageops::resize(img, side(w), side(h), image::imageops::FilterType::Triangle);
        &small
    } else { img };
    select::Picture::from_srgb(img.width(), img.height(), img.as_raw()).map_err(|e| e.to_string())
}

/// The photo with what is selected seen on it, as a JPEG: for who asked for
/// the selection to look at.
pub fn marked(img: &image::RgbImage, mask: &select::Mask, shade: Option<&select::Mask>) -> Result<Vec<u8>, String> {
    let (w, h) = mask.size();
    let mut out = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
    for (i, (p, &on)) in out.pixels_mut().zip(mask.cover()).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        // its edge drawn whole, the rest of it tinted
        let edge = on >= 128 && [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)].iter().any(|&(x, y)| x < w && y < h && mask.cover()[(y * w + x) as usize] < 128);
        let k = if edge { 255 } else { u32::from(on) / 2 };
        for (v, to) in p.0.iter_mut().zip([255u32, 0, 140]) { *v = ((u32::from(*v) * (255 - k) + to * k) / 255) as u8; }
        // its shadow, which goes with it, in blue
        let k = shade.map_or(0, |s| u32::from(s.cover()[i]) / 2);
        for (v, to) in p.0.iter_mut().zip([30u32, 90, 255]) { *v = ((u32::from(*v) * (255 - k) + to * k) / 255) as u8; }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 88).encode(out.as_raw(), w as u16, h as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(jpeg)
}

/// The shadow and the reflection that go with what is selected, looked for on the photo as it
/// was taken; None where none is seen.
pub fn shadow_of(p: &select::Picture, mask: &select::Mask) -> Result<Option<select::Mask>, String> {
    Ok(match (shadow(p, mask).map_err(|e| e.to_string())?, reflection(p, mask).map_err(|e| e.to_string())?) {
        (Some(mut a), Some(b)) => { a.add(&b).map_err(|e| e.to_string())?; Some(a) }
        (a, b) => a.or(b),
    })
}

// `{ selection, which?, shadow? }` takes out what is selected, with its shadow
// unless that is false, `{ spot: { x, y } }` the
// dust or wire there, `{ back: true }` brings the last one back; null all
pub(crate) fn ask(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let mut all = gone(r)?;
    let said = |all: &[Gone], n: usize| json!({ "taken": n, "gone": all.len() });
    if v.is_null() { set(r, &[])?; return Ok(said(&[], 0)); }
    let asked = v.as_object().ok_or("a selection, a spot or back")?;
    let (names, which) = (asked.keys().filter(|k| !matches!(k.as_str(), "which" | "shadow")).map(String::as_str).collect::<Vec<_>>(), asked.get("which"));
    let which = which.map_or(Ok(0), |w| w.as_u64().filter(|w| *w < 3).ok_or("which is 0, 1 or 2"))? as u32;
    let shade = asked.get("shadow").map_or(Ok(true), |s| s.as_bool().ok_or("shadow is true or false"))?;
    if names == ["back"] {
        if asked["back"] != true || all.pop().is_none() { return Err("nothing was taken out".into()); }
        set(r, &all)?;
        return Ok(said(&all, 0));
    }
    // on the photo as the ones before left it
    let now = |all: &[Gone]| -> Result<select::Picture, String> { let p = worked_on(seen.picture()?)?; Ok(all.iter().fold(p, |p, g| g.drawn(&p))) };
    let (p, mask) = match names[..] {
        ["selection"] => {
            let mut mask = seen.selected(asked["selection"].as_str().ok_or("the selection's id")?)?;
            if mask.is_empty() { return Err("nothing is selected".into()); }
            if shade { if let Some(s) = shadow_of(&worked_on(seen.picture()?)?, &mask)? { mask.add(&s).map_err(|e| e.to_string())?; } }
            mask.grow(EDGE.max(2.0 / mask.size().0 as f32));
            (now(&all)?, mask)
        }
        ["spot"] => {
            let at = Point::deserialize(&asked["spot"]).map_err(|_| "a spot is a place, x and y from 0 to 1")?;
            let p = now(&all)?;
            let Some(mask) = select::spot(&p, at).map_err(|e| e.to_string())? else { return Ok(said(&all, 0)) };
            (p, mask)
        }
        _ => return Err("a selection, a spot or back".into()),
    };
    let Some(g) = fill(&p, &mask, which).map_err(|e| e.to_string())? else { return Ok(said(&all, 0)) };
    let (x, y, w, h) = g.bounds();
    all.push(g);
    set(r, &all)?;
    let mut out = said(&all, 1);
    out["box"] = json!({ "x": x, "y": y, "w": w, "h": h });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages::Photo;
    use image::{Rgb, RgbImage};

    struct One { img: RgbImage, mask: select::Mask }
    impl Seen for One {
        fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.img) }
        fn selected(&self, id: &str) -> Result<select::Mask, String> { if id == "mine" { Ok(self.mask.clone()) } else { Err("no such selection".into()) } }
    }
    fn one() -> One {
        let on = |x: u32, y: u32| (90..130).contains(&x) && (60..100).contains(&y);
        let dust = |x: u32, y: u32| (x as f32 - 200.0).hypot(y as f32 - 40.0) <= 3.0;
        let img = RgbImage::from_fn(300, 200, |x, y| if on(x, y) { Rgb([220, 20, 30]) } else if dust(x, y) { Rgb([10, 10, 10]) } else { Rgb([110 + (x * 7 + y * 3) as u8 % 9, 120, 130]) });
        let mask = select::Mask::new(300, 200, (0..60_000).map(|i| if on(i % 300, i / 300) { 255 } else { 0 }).collect()).unwrap();
        One { img, mask }
    }
    fn reds(img: &RgbImage) -> usize { img.pixels().filter(|p| p[0] > 180 && p[1] < 90).count() }

    #[test]
    fn its_shadow_goes_with_it_or_is_left() {
        let mut one = one();
        for (x, y, p) in one.img.enumerate_pixels_mut() {
            if !((90..130).contains(&x) && (60..100).contains(&y)) && ((x as f32 - 125.0) / 32.0).hypot((y as f32 - 104.0) / 9.0) <= 1.0 { *p = Rgb(p.0.map(|v| (f32::from(v) * 0.62) as u8)); }
        }
        let dark = |more: Value| {
            let (mut r, mut v) = (Recipe::default(), json!({ "selection": "mine" }));
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            ask(&mut r, &v, &one).unwrap();
            Photo::of(&one.img, (300, 200)).draw(&r).unwrap().enumerate_pixels().filter(|(x, y, p)| *y > 104 && *x < 190 && p[1] < 95).count()
        };
        assert!(dark(json!({ "shadow": false })) > 100, "left where it was asked to be");
        assert!(dark(json!({})) < 12, "{}", dark(json!({})));
    }

    // what is mixed of the thing and the wall, just outside the selection, goes too
    #[test]
    fn nothing_of_its_edge_is_left() {
        let mut one = one();
        for (x, y, p) in one.img.enumerate_pixels_mut() {
            if (88..132).contains(&x) && (58..102).contains(&y) && !((90..130).contains(&x) && (60..100).contains(&y)) { *p = Rgb([165, 70, 80]); }
        }
        let mut r = Recipe::default();
        ask(&mut r, &json!({ "selection": "mine" }), &one).unwrap();
        let out = Photo::of(&one.img, (300, 200)).draw(&r).unwrap();
        let red = out.pixels().filter(|p| i32::from(p[0]) - i32::from(p[1]) > 30).count();
        assert_eq!(red, 0, "of its outline");
    }

    #[test]
    fn what_is_selected_goes_and_comes_back() {
        let (one, mut r) = (one(), Recipe::default());
        let said = ask(&mut r, &json!({ "selection": "mine", "which": 1 }), &one).unwrap();
        assert_eq!((&said["taken"], &said["gone"]), (&json!(1), &json!(1)));
        // kept and read again, at the size it was made on and at another
        let r2: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        r2.check().unwrap();
        assert!(r2.blurs(), "a version that cannot draw it shows nothing of it");
        assert_eq!(r2, r);
        let large = image::imageops::resize(&one.img, 900, 600, image::imageops::FilterType::Triangle);
        for img in [&one.img, &large] {
            assert!(reds(img) > 1000);
            assert_eq!(reds(&Photo::of(img, (900, 600)).draw(&r2).unwrap()), 0);
        }
        // a spot beside it, then both back one by one
        let said = ask(&mut r, &json!({ "spot": { "x": 200.0 / 300.0, "y": 0.2 } }), &one).unwrap();
        assert_eq!(said["gone"], 2);
        let img = Photo::of(&one.img, (300, 200)).draw(&r).unwrap();
        assert!(img.pixels().all(|p| p[1] > 90) && reds(&img) == 0);
        assert_eq!(ask(&mut r, &json!({ "spot": { "x": 0.1, "y": 0.9 } }), &one).unwrap()["taken"], 0, "nothing small there");
        ask(&mut r, &json!({ "back": true }), &one).unwrap();
        assert_eq!(gone(&r).unwrap().len(), 1);
        ask(&mut r, &Value::Null, &one).unwrap();
        assert!(r.is_empty());
        assert!(ask(&mut r, &json!({ "back": true }), &one).is_err());
    }

    #[test]
    fn what_it_cannot_take_is_refused() {
        let (one, mut r) = (one(), Recipe::default());
        for bad in [json!(1), json!({}), json!({ "selection": "theirs" }), json!({ "selection": 1 }), json!({ "selection": "mine", "which": 3 }), json!({ "selection": "mine", "spot": { "x": 0, "y": 0 } }),
            json!({ "spot": { "x": 2, "y": 0 } }), json!({ "spot": "x" })] {
            assert!(ask(&mut r, &bad, &one).is_err(), "{bad}");
        }
        assert!(r.is_empty());
        // one that was not made here
        r.set(NAME, Some(Tool::new(1, json!({ "gone": [{ "of": [1, 1] }] }))));
        assert!(Photo::of(&one.img, (300, 200)).draw(&r).is_err());
    }
}
