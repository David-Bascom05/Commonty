//! What is behind the subject, in the edit (photos.md, Remove: the spec):
//! blurred, a colour, or another photo; and the subject saved by itself.
use crate::ask::Seen;
use crate::light::Picture;
use crate::remove::worked_on;
use crate::stages::{Photo, See};
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_photos_core::{recipe::Recipe, tools::Tool};
use commonty_photos_remove::{alone, behind, Behind};
use commonty_photos_select::{soften_to, Mask};
use image::{imageops, RgbImage, RgbaImage};
use serde::Deserialize;
use serde_json::{json, Map, Value};

const NAME: &str = "background";
/// How far from a selection's edge the photo's own is looked for.
const SOFT: f32 = 0.0025;
/// The other photo is kept in the edit, so that it is drawn wherever the edit
/// is, and stays when that photo goes. An edit holds 256 KB in all.
const KEPT: usize = 110 << 10;

fn bad(e: impl ToString) -> String { e.to_string() }
fn subject(t: &Tool) -> Result<Mask, String> { Mask::deserialize(t.set.get("subject").unwrap_or(&Value::Null)).map_err(|_| "a background whose subject does not read".into()) }
/// Who stays in an edit whose background was changed.
pub fn stays(r: &Recipe) -> Result<Mask, String> { subject(r.tool(NAME).ok_or("nothing is selected")?) }
fn colour(c: &str) -> Option<[u8; 3]> {
    let n = u32::from_str_radix(c.strip_prefix('#').filter(|c| c.len() == 6)?, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

pub(crate) fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(t) = see.recipe.tool(NAME) else { return Ok(()) };
    let mask = subject(t)?;
    if let Some(b) = t.num("blur") { return behind(&mut p.px, p.width, &mask, &Behind::Blur(b / 100.0)).map_err(bad); }
    if let Some(c) = t.set.get("colour").and_then(Value::as_str) {
        let c = Picture::of(&RgbImage::from_pixel(1, 1, image::Rgb(colour(c).ok_or("a colour is #rrggbb")?)));
        return behind(&mut p.px, p.width, &mask, &Behind::Colour(c.px[0])).map_err(bad);
    }
    let kept = STANDARD.decode(t.set.get("photo").and_then(Value::as_str).unwrap_or_default()).map_err(bad)?;
    let other = Picture::of(&crate::decode(&kept)?.into_rgb8());
    behind(&mut p.px, p.width, &mask, &Behind::Photo(other.width, other.height, &other.px)).map_err(bad)
}

// as large and as good as fits
fn small(img: &RgbImage) -> Result<String, String> {
    for (side, quality) in [(1600, 80), (1400, 75), (1200, 75), (1000, 72), (800, 70), (600, 65), (400, 50)] {
        let k = (side as f32 / img.width().max(img.height()) as f32).min(1.0);
        let size = |n: u32| ((n as f32 * k).round() as u32).max(1);
        let img = imageops::resize(img, size(img.width()), size(img.height()), imageops::FilterType::Triangle);
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, quality).encode(img.as_raw(), img.width() as u16, img.height() as u16, jpeg_encoder::ColorType::Rgb).map_err(bad)?;
        if out.len() <= KEPT { return Ok(STANDARD.encode(out)); }
    }
    Err("that photo does not get small enough".into())
}

// `{ selection, blur | colour | photo }`: what is selected stays, the rest is
// changed. Without a selection the subject is the one there. null: as it was
pub(crate) fn ask(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    if v.is_null() { r.set(NAME, None); return Ok(json!({ "subject": Value::Null })); }
    const SAY: &str = "a selection, and blur, colour or photo";
    let asked = v.as_object().ok_or(SAY)?;
    let who = match asked.get("selection") {
        Some(s) => {
            let mask = seen.selected(s.as_str().ok_or("the selection's id")?)?;
            if mask.is_empty() { return Err("nothing is selected".into()); }
            soften_to(&mask, &worked_on(seen.picture()?)?, SOFT).map_err(bad)?
        }
        None => stays(r)?,
    };
    let mut set = Map::from_iter([("subject".to_string(), json!(who))]);
    let ways: Vec<_> = asked.iter().filter(|(k, _)| *k != "selection").collect();
    let [(way, v)] = ways[..] else { return Err(SAY.into()) };
    let v = match way.as_str() {
        "blur" => json!(v.as_f64().filter(|b| *b > 0.0 && *b <= 100.0).ok_or("blur takes more than 0, to 100")?),
        "colour" => json!(v.as_str().filter(|c| c.len() == 7 && colour(c).is_some()).ok_or("a colour is #rrggbb")?.to_lowercase()),
        "photo" => json!(small(&seen.other(v.as_str().ok_or("the other photo's id")?)?)?),
        _ => return Err(SAY.into()),
    };
    set.insert(way.clone(), v);
    let mut t = Tool::new(1, Value::Object(set));
    // where it cannot be drawn, what was behind would be seen
    t.hides = true;
    r.set(NAME, Some(t));
    Ok(json!({ "subject": who.part() }))
}

/// What is selected by itself, as a PNG whose rest is clear: with the edit's
/// tools, turned as the edit has it, cut to what there is of it.
pub fn cutout(img: &RgbImage, whole: (u32, u32), recipe: &Recipe, mask: &Mask) -> Result<Vec<u8>, String> {
    recipe.check()?;
    if recipe.uncovers() { return Err(crate::edit::NEWER.into()); }
    if mask.is_empty() { return Err("nothing is selected".into()); }
    let mask = soften_to(mask, &worked_on(img)?, SOFT).map_err(bad)?;
    // (its background is what is left out)
    let mut r = recipe.clone();
    r.set(NAME, None);
    let p = Photo::of(img, whole).light(&r)?;
    let all = alone(&p.px, p.width, &mask).map_err(bad)?;
    let own = Picture { width: p.width, height: p.height, px: all.iter().map(|(c, a)| if *a > 0.0 { *c } else { [1.0; 3] }).collect() }.shown();
    let mut out = RgbaImage::from_fn(p.width, p.height, |x, y| {
        let c = own.get_pixel(x, y).0;
        image::Rgba([c[0], c[1], c[2], (all[(y * p.width + x) as usize].1 * 255.0).round() as u8])
    });
    let (mut x0, mut y0, mut x1, mut y1) = (p.width, p.height, 0, 0);
    for (x, y, v) in out.enumerate_pixels() { if v[3] > 0 { (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)); } }
    if x0 >= x1 { return Err("nothing is selected".into()); }
    out = imageops::crop_imm(&out, x0, y0, x1 - x0, y1 - y0).to_image();
    if r.flip { imageops::flip_horizontal_in_place(&mut out); }
    for _ in 0..r.turns % 4 { out = imageops::rotate90(&out); }
    let mut png = Vec::new();
    out.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(bad)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    struct One { img: RgbImage, mask: Mask }
    impl Seen for One {
        fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.img) }
        fn selected(&self, id: &str) -> Result<Mask, String> { if id == "mine" { Ok(self.mask.clone()) } else { Err("no such selection".into()) } }
        fn other(&self, id: &str) -> Result<RgbImage, String> {
            // one that is hard to pack
            if id == "other" { Ok(RgbImage::from_fn(2000, 1500, |x, y| Rgb([0, (x * 7919 + y * 104_729) as u8 / 2, 200]))) } else { Err("no such photo".into()) }
        }
    }
    fn on(x: u32, y: u32) -> bool { (90..130).contains(&x) && (60..150).contains(&y) }
    fn one() -> One {
        let img = RgbImage::from_fn(300, 200, |x, y| if on(x, y) { Rgb([220, 20, 30]) } else if (x / 3) % 2 == 0 { Rgb([30, 200, 30]) } else { Rgb([30, 60, 30]) });
        One { img, mask: Mask::new(300, 200, (0..60_000).map(|i| if on(i % 300, i / 300) { 255 } else { 0 }).collect()).unwrap() }
    }

    #[test]
    fn each_way_is_kept_and_drawn_at_any_size_and_the_subject_stays() {
        let one = one();
        for (way, v) in [("blur", json!(80)), ("colour", json!("#1020F0")), ("photo", json!("other"))] {
            let mut r = Recipe::default();
            ask(&mut r, &json!({ "selection": "mine", way: v }), &one).unwrap();
            let r2: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
            r2.check().unwrap();
            assert!(r2 == r && r2.blurs(), "{way}: a version that cannot draw it shows nothing of it");
            for k in [1, 3] {
                let img = imageops::resize(&one.img, 300 * k, 200 * k, imageops::FilterType::Nearest);
                let out = Photo::of(&img, (900, 600)).draw(&r2).unwrap();
                let p = |x: u32, y: u32| out.get_pixel(x * k, y * k).0;
                assert!(p(110, 100)[0] > 215 && p(110, 100)[1] < 25, "{way}");
                match way {
                    "blur" => assert!((60..180).contains(&p(20, 20)[1]) && p(20, 20)[1].abs_diff(p(23, 20)[1]) < 40, "{:?} {:?}", p(20, 20), p(23, 20)),
                    "colour" => assert_eq!(p(20, 20), [0x10, 0x20, 0xf0]),
                    _ => assert!(p(20, 20)[2] > 170),
                }
            }
        }
    }

    #[test]
    fn another_way_keeps_the_subject_and_what_is_wrong_is_refused() {
        let (one, mut r) = (one(), Recipe::default());
        assert!(ask(&mut r, &json!({ "blur": 20 }), &one).is_err(), "nobody was said to stay");
        ask(&mut r, &json!({ "selection": "mine", "blur": 20 }), &one).unwrap();
        ask(&mut r, &json!({ "colour": "#ffffff" }), &one).unwrap();
        assert!(r.tool(NAME).unwrap().set.get("blur").is_none());
        let was = r.clone();
        for v in [json!({ "blur": 0 }), json!({ "blur": 101 }), json!({ "blur": 5, "colour": "#ffffff" }), json!({ "colour": "red" }), json!({ "colour": "#é12345" }), json!({ "photo": "hidden" }), json!({ "selection": "theirs", "blur": 5 }), json!({ "depth": 5 }), json!({}), json!(5)] {
            assert!(ask(&mut r, &v, &one).is_err(), "{v}");
            assert_eq!(r, was);
        }
        ask(&mut r, &Value::Null, &one).unwrap();
        assert!(r.is_empty());
    }

    #[test]
    fn a_cutout_has_the_subject_alone_and_is_turned_like_the_edit() {
        let one = one();
        let r = Recipe { turns: 1, ..Default::default() };
        let out = image::load_from_memory(&cutout(&one.img, (300, 200), &r, &one.mask).unwrap()).unwrap().into_rgba8();
        let (w, h) = out.dimensions();
        assert!((90..=96).contains(&w) && (40..=46).contains(&h), "{w} {h}");
        assert!(out.get_pixel(w / 2, h / 2).0[0] > 215 && out.get_pixel(w / 2, h / 2).0[3] == 255);
        // its own red at every place, more than the green of what was behind it
        assert!(out.pixels().all(|p| p[3] < 8 || p[0] > p[1]));
        assert!(cutout(&one.img, (300, 200), &r, &Mask::none(300, 200).unwrap()).is_err());
    }
}
