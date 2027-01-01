//! A blurred photo made clearer, in the edit (photos.md, Remove: the spec):
//! how blurred it is is measured once and kept, so that every device and the
//! export draw the same.
use crate::{ask::Seen, light::Picture, remove::worked_on, stages::See};
use commonty_photos_core::{recipe::Recipe, tools::Tool};
use commonty_photos_remove::{blurred, clear};
use serde_json::{json, Value};

const NAME: &str = "sharper";

pub(crate) fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(t) = see.recipe.tool(NAME) else { return Ok(()) };
    clear(&mut p.px, p.width, t.num("blur").unwrap_or(0.0), t.amount() / 100.0);
    Ok(())
}

// how much, to 100; 0 or null as it was. Of a photo that is clear already
// nothing is made, which is no fault: it says an amount of 0
pub(crate) fn ask(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let amount = if v.is_null() { 0.0 } else { v.as_f64().filter(|a| (0.0..=100.0).contains(a)).ok_or("a number from 0 to 100")? };
    let blur = match r.tool(NAME).and_then(|t| t.num("blur")) {
        _ if amount == 0.0 => None,
        Some(b) => Some(b),
        None => blurred(&worked_on(seen.picture()?)?),
    };
    let amount = if blur.is_some() { amount } else { 0.0 };
    r.set(NAME, blur.map(|b| Tool::new(1, json!({ "amount": amount, "blur": b }))));
    Ok(json!({ "amount": amount }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages::Photo;
    use image::{imageops, Rgb, RgbImage};

    struct One(RgbImage);
    impl Seen for One { fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.0) } }
    fn off(a: &RgbImage, b: &RgbImage) -> u64 { a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum() }

    #[test]
    fn a_blurred_photo_gets_nearer_to_what_it_was_at_any_size_and_a_clear_one_is_left() {
        let real = RgbImage::from_fn(600, 400, |x, y| if (x / 24 + y / 24) % 2 == 0 { Rgb([200, 180, 150]) } else { Rgb([40, 60, 90]) });
        // (as a lens does it: light is spread, and not the levels of a screen)
        let light = Picture::of(&real);
        let bad = imageops::blur(&image::ImageBuffer::<Rgb<f32>, Vec<f32>>::from_fn(600, 400, |x, y| Rgb(light.px[(y * 600 + x) as usize])), 2.5);
        let bad = Picture { width: 600, height: 400, px: bad.pixels().map(|p| p.0).collect() }.shown();
        let mut r = Recipe::default();
        assert_eq!(ask(&mut r, &json!(100), &One(real.clone())).unwrap(), json!({ "amount": 0.0 }));
        assert!(r.is_empty(), "clear already");
        ask(&mut r, &json!(100), &One(bad.clone())).unwrap();
        r.check().unwrap();
        let r: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        for k in [1, 2] {
            let size = |p: &RgbImage| imageops::resize(p, 600 / k, 400 / k, imageops::FilterType::Triangle);
            let (bad, real) = (size(&bad), size(&real));
            let out = Photo::of(&bad, (600, 400)).draw(&r).unwrap();
            assert!(off(&out, &real) * 3 < off(&bad, &real) * 2, "1/{k}: {} {}", off(&out, &real), off(&bad, &real));
        }
        // less of it is nearer to the photo, and what was measured stays
        let mut half = r.clone();
        ask(&mut half, &json!(30), &One(real)).unwrap();
        assert_eq!(half.tool(NAME).unwrap().num("blur"), r.tool(NAME).unwrap().num("blur"));
        let p = Photo::of(&bad, (600, 400));
        assert!(off(&p.draw(&half).unwrap(), &bad) < off(&p.draw(&r).unwrap(), &bad));
        for v in [json!(101), json!(-1), json!("much"), json!({ "amount": 5 })] { assert!(ask(&mut half, &v, &One(bad.clone())).is_err(), "{v}"); }
        ask(&mut half, &Value::Null, &One(bad)).unwrap();
        assert!(half.is_empty());
    }
}
