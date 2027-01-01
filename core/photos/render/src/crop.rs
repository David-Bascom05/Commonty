//! What a program may ask of Crop (photos.md, Crop: the spec, For agents), and
//! what the editor's own buttons ask: both by numbers, refused in the same
//! words. Places are fractions of the photo as taken and upright, whatever its
//! edit is.
use crate::ask::Seen;
use crate::lines;
use commonty_photos_core::frame::{self, Frame, Geometry, Perspective, LENS};
use commonty_photos_core::guides::{self, Guide};
use commonty_photos_core::recipe::{Recipe, Rect};
use serde_json::{json, Map, Value};

const NAMES: [&str; 9] = ["turns", "flip", "shape", "frame", "straighten", "vertical", "horizontal", "guides", "auto"];
/// The shapes a frame can have, each on its side too.
const SHAPES: [(&str, f64); 5] = [("1:1", 1.0), ("5:4", 5.0 / 4.0), ("4:3", 4.0 / 3.0), ("3:2", 3.0 / 2.0), ("16:9", 16.0 / 9.0)];

pub(crate) fn crop(r: &mut Recipe, v: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let asked = v.as_object().ok_or("what to do by its name")?;
    if let Some(n) = asked.keys().find(|n| !NAMES.contains(&n.as_str())) { return Err(format!("nothing is named {n}")); }
    let by_hand = ["straighten", "vertical", "horizontal"].iter().any(|n| asked.contains_key(*n));
    if [by_hand, asked.contains_key("guides"), asked.contains_key("auto")].iter().filter(|b| **b).count() > 1 {
        return Err("numbers, guides or auto, one of them at a time".into());
    }
    let (w, h) = seen.size()?;
    let size = (f64::from(w), f64::from(h));
    let mut clear = Map::new();

    if let Some(v) = asked.get("flip") {
        if v.as_bool().ok_or("flip takes true or false")? != r.flip { *r = frame::mirrored(r, size); }
    }
    if let Some(v) = asked.get("turns") {
        let to = v.as_u64().filter(|t| *t < 4).ok_or("turns takes 0 to 3, quarters clockwise")?;
        while u64::from(r.turns) != to { *r = frame::turned(r, size); }
    }
    let lens = seen.focal35().and_then(|f| frame::lens_of(f, size.0, size.1));
    let (was, lines) = frame::perspective(r);
    if by_hand { *r = numbers(r, asked, was, lens, size)?; }
    if let Some(v) = asked.get("guides") { *r = follow(r, v, lens, size)?; }
    if let Some(v) = asked.get("auto") {
        let list = match v { Value::String(s) => vec![s.as_str()], Value::Array(a) => a.iter().map(|v| v.as_str().unwrap_or("")).collect(), _ => vec![""] };
        if list.is_empty() || list.iter().any(|n| !["straighten", "perspective"].contains(n)) { return Err("auto takes straighten, perspective or both".into()); }
        // perspective sets the angle too; where it is not clear, the angle alone may be
        let mut done = false;
        if list.contains(&"perspective") {
            let found = lines::corrected(seen.picture()?, r.flip, r.turns, lens);
            clear.insert("perspective".into(), found.is_some().into());
            if let Some(f) = found { *r = frame::corrected(r, size, f.straighten, f.perspective, &[]); done = true; }
        }
        if list.contains(&"straighten") {
            let found = if done { Some(f64::from(r.straighten)) } else { lines::straightened(seen.picture()?, r.flip, r.turns) };
            clear.insert("straighten".into(), found.is_some().into());
            // the sliders stay; lines that were drawn would no longer hold
            if let Some(a) = found.filter(|_| !done) { *r = frame::corrected(r, size, a, if lines.is_empty() { was } else { Perspective::default() }, &[]); }
        }
    }
    if let Some(v) = asked.get("frame") { *r = frame::cropped(r, framed(r, v, size)?, size); }
    if let Some(v) = asked.get("shape") { *r = frame::cropped(r, shaped(r, v, size)?, size); }

    let (p, lines) = frame::perspective(r);
    let (_, _, w, h) = r.frame(w, h);
    let mut out = json!({ "turns": r.turns, "flip": r.flip, "straighten": tidy(f64::from(r.straighten)), "vertical": tidy(p.vertical), "horizontal": tidy(p.horizontal), "guides": lines, "width": w, "height": h });
    if !clear.is_empty() { out["clear"] = Value::Object(clear); }
    Ok(out)
}

fn tidy(v: f64) -> f64 { (v * 1e4).round() / 1e4 }

// the dial and the two sliders, as far as they are said
fn numbers(r: &Recipe, asked: &Map<String, Value>, was: Perspective, lens: Option<f64>, size: (f64, f64)) -> Result<Recipe, String> {
    let one = |name: &str, now: f64, most: f64| match asked.get(name) {
        None => Ok(now),
        Some(Value::Null) => Ok(0.0),
        Some(v) => v.as_f64().filter(|v| v.abs() <= most).ok_or(format!("{name} takes a number from -{most} to {most}")),
    };
    let straighten = one("straighten", f64::from(r.straighten), 45.0)?;
    let (vertical, horizontal) = (one("vertical", was.vertical, 100.0)?, one("horizontal", was.horizontal, 100.0)?);
    // the first time it is corrected, by the photo's own lens
    let lens = if was.is_none() { lens.unwrap_or(LENS) } else { was.lens };
    Ok(frame::corrected(r, size, straighten, Perspective { vertical, horizontal, lens, ..was }, &[]))
}

// lines drawn along what should be upright or level; none takes them, and what
// they did, away
fn follow(r: &Recipe, v: &Value, lens: Option<f64>, size: (f64, f64)) -> Result<Recipe, String> {
    let list = match v { Value::Null => &Vec::new(), v => v.as_array().ok_or("guides takes a list of lines")? };
    if list.is_empty() { return Ok(frame::corrected(r, size, 0.0, Perspective::default(), &[])); }
    if list.len() > guides::MOST { return Err(guides::Refused::Count.to_string()); }
    let lines = list.iter().map(|v| {
        let mut v = v.clone();
        let place = |v: &Value, n: &str| -> Option<(f64, f64)> { let a = v.get(n)?.as_array()?; if a.len() != 2 { return None; } Some((a[0].as_f64()?, a[1].as_f64()?)) };
        let (from, to) = place(&v, "from").zip(place(&v, "to")).ok_or("a line takes from and to, each [x, y] from 0 to 1")?;
        // without a kind it is the one it is nearer to
        if v.get("kind").is_none_or(Value::is_null) { v["kind"] = json!(guides::kind(from, to, size, r.turns)); }
        serde_json::from_value::<Guide>(v).map_err(|_| "a line is upright or level".to_string())
    }).collect::<Result<Vec<_>, String>>()?;
    let found = guides::follow(&lines, size, r.flip, r.turns, lens).map_err(|e| e.to_string())?;
    Ok(frame::corrected(r, size, found.straighten, found.perspective, &lines))
}

// a part of the photo as taken: the least frame that holds all of it
fn framed(r: &Recipe, v: &Value, size: (f64, f64)) -> Result<Option<Rect>, String> {
    if v.is_null() { return Ok(None); }
    let n = |k: &str| v.get(k).and_then(Value::as_f64).filter(|v| (0.0..=1.0).contains(v));
    let (x, y, w, h) = (|| Some((n("x")?, n("y")?, n("w")?, n("h")?)))().filter(|(x, y, w, h)| *w > 0.0 && *h > 0.0 && x + w <= 1.0001 && y + h <= 1.0001)
        .ok_or("frame takes x, y, w and h, from 0 to 1, on the photo")?;
    let f = Frame::new(size.0, size.1, &Geometry { crop: None, ..Geometry::of(r) });
    let at = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(x, y)| f.from_source(x.min(1.0), y.min(1.0)));
    let least = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min).clamp(0.0, 1.0);
    let most = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max).clamp(0.0, 1.0);
    let (x0, y0, x1, y1) = (least(at.map(|p| p.0)), least(at.map(|p| p.1)), most(at.map(|p| p.0)), most(at.map(|p| p.1)));
    let (tw, th) = f.turned();
    if (x1 - x0) * tw < 1.0 || (y1 - y0) * th < 1.0 { return Err("the edit leaves nothing of that frame".into()); }
    Ok(whole(frame::about((x0 + x1) / 2.0, (y0 + y1) / 2.0, x1 - x0, y1 - y0)))
}

fn whole(c: Rect) -> Option<Rect> { (c.w * c.h < 0.9999).then_some(c) }

// of that shape, as large as it was and about its middle, or as fits (crop.js
// does the same under the hand)
fn shaped(r: &Recipe, v: &Value, size: (f64, f64)) -> Result<Option<Rect>, String> {
    let (tw, th) = if r.turns % 2 == 1 { (size.1, size.0) } else { size };
    let said = v.as_str().unwrap_or("");
    let turned = |s: &str| s.split_once(':').map(|(a, b)| format!("{b}:{a}")).unwrap_or_default();
    let ratio = match said {
        "original" => tw / th,
        "square" => 1.0,
        _ => SHAPES.iter().find_map(|(n, v)| if *n == said { Some(*v) } else if turned(n) == said { Some(1.0 / v) } else { None })
            .ok_or("shape takes original, square, 4:5, 4:3, 3:2, 16:9 or one of them on its side")?,
    };
    let c = r.crop.unwrap_or(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
    let by = ratio * th / tw;
    let w = (f64::from(c.w * c.h) * by).sqrt().min(1.0).min(by);
    Ok(whole(frame::about(f64::from(c.x + c.w / 2.0), f64::from(c.y + c.h / 2.0), w, w / by)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::recipe::Mark;
    use image::{Rgb, RgbImage};

    struct Photo(RgbImage, Option<f64>);
    impl Seen for Photo {
        fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.0) }
        fn size(&self) -> Result<(u32, u32), String> { Ok((self.0.width() * 4, self.0.height() * 4)) }
        fn focal35(&self) -> Option<f64> { self.1 }
    }
    // a plain wall with a few upright and level stripes, as an edit would set straight
    fn wall(r: &Recipe) -> Photo {
        let f = Frame::new(1000.0, 750.0, &Geometry::of(r));
        Photo(RgbImage::from_fn(1000, 750, |x, y| {
            let p = f.from_source((f64::from(x) + 0.5) / 1000.0, (f64::from(y) + 0.5) / 750.0);
            Rgb([if (p.0 * 8.0).rem_euclid(1.0) < 0.2 || (p.1 * 6.0).rem_euclid(1.0) < 0.2 { 60 } else { 190 }; 3])
        }), None)
    }
    fn plain() -> Photo { Photo(RgbImage::from_pixel(1000, 750, Rgb([90; 3])), None) }
    fn asked(r: &mut Recipe, v: Value, seen: &Photo) -> Result<Value, String> {
        crate::ask::ask(r, json!({ "crop": v }).as_object().unwrap(), seen).map(|m| m["crop"].clone())
    }

    #[test]
    fn a_program_straightens_by_looking_and_drawing_lines() {
        let mut lean = Recipe::default();
        frame::set_perspective(&mut lean, Perspective { vertical: 30.0, horizontal: 10.0, ..Default::default() }, &[]);
        lean.straighten = 2.0;
        let (photo, f) = (wall(&lean), Frame::new(4000.0, 3000.0, &Geometry::of(&lean)));
        let line = |kind: &str, a: (f64, f64), b: (f64, f64)| { let (a, b) = (f.to_source(a.0, a.1), f.to_source(b.0, b.1)); json!({ "kind": kind, "from": [a.0, a.1], "to": [b.0, b.1] }) };
        let mut r = Recipe::default();
        let lines = [line("upright", (0.1, 0.1), (0.1, 0.9)), line("upright", (0.9, 0.1), (0.9, 0.9)), line("level", (0.1, 0.2), (0.9, 0.2))];
        let out = asked(&mut r, json!({ "guides": lines, "shape": "4:5" }), &photo).unwrap();
        assert!((out["vertical"].as_f64().unwrap() - 30.0).abs() < 0.1 && (out["horizontal"].as_f64().unwrap() - 10.0).abs() < 0.1 && (out["straighten"].as_f64().unwrap() - 2.0).abs() < 0.05, "{out}");
        assert_eq!(out["guides"].as_array().unwrap().len(), 3);
        assert!((out["width"].as_f64().unwrap() / out["height"].as_f64().unwrap() - 0.8).abs() < 0.001);
        // what is kept reads back as it was, lines too
        let again: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(again, r);
        again.check().unwrap();
        // a line taken away, then all of them
        asked(&mut r, json!({ "guides": lines[..1] }), &photo).unwrap();
        assert!(frame::perspective(&r).0.is_none() && r.straighten != 0.0);
        asked(&mut r, json!({ "guides": null, "frame": null }), &photo).unwrap();
        assert!(r.is_empty(), "{r:?}");
    }

    #[test]
    fn auto_says_whether_the_lines_were_clear() {
        let mut lean = Recipe::default();
        frame::set_perspective(&mut lean, Perspective { vertical: 25.0, ..Default::default() }, &[]);
        lean.straighten = -3.0;
        let mut r = Recipe::default();
        let out = asked(&mut r, json!({ "auto": ["perspective", "straighten"] }), &wall(&lean)).unwrap();
        assert_eq!(out["clear"], json!({ "perspective": true, "straighten": true }));
        assert!((out["vertical"].as_f64().unwrap() - 25.0).abs() < 2.0 && (out["straighten"].as_f64().unwrap() + 3.0).abs() < 0.3, "{out}");
        let mut r = Recipe { straighten: 5.0, ..Default::default() };
        let was = r.clone();
        let out = asked(&mut r, json!({ "auto": "straighten" }), &plain()).unwrap();
        assert_eq!((out["clear"].clone(), &r), (json!({ "straighten": false }), &was));
    }

    #[test]
    fn turning_and_mirroring_take_the_rest_along() {
        let photo = plain();
        let mut r = Recipe::default();
        asked(&mut r, json!({ "vertical": 30, "horizontal": -12, "straighten": 4, "frame": { "x": 0.2, "y": 0.3, "w": 0.4, "h": 0.3 } }), &photo).unwrap();
        r.markup.push(Mark::Blur { rect: Rect { x: 0.2, y: 0.3, w: 0.3, h: 0.2 }, size: 0.03 });
        let was = r.clone();
        for _ in 0..4 { let t = (r.turns + 1) % 4; asked(&mut r, json!({ "turns": t }), &photo).unwrap(); }
        let near = |a: &Recipe, b: &Recipe| {
            let (Some(c), Some(d)) = (a.crop, b.crop) else { panic!() };
            let (Mark::Blur { rect: m, .. }, Mark::Blur { rect: n, .. }) = (&a.markup[0], &b.markup[0]) else { panic!() };
            assert!([c.x - d.x, c.y - d.y, c.w - d.w, c.h - d.h].iter().all(|v| v.abs() < 1e-5) && [m.x - n.x, m.y - n.y].iter().all(|v| v.abs() < 1e-3), "{a:?} {b:?}");
            assert_eq!((a.turns, a.flip, frame::perspective(a)), (b.turns, b.flip, frame::perspective(b)));
        };
        near(&r, &was);
        asked(&mut r, json!({ "flip": true }), &photo).unwrap();
        assert_eq!(frame::perspective(&r).0.horizontal, 12.0);
        asked(&mut r, json!({ "flip": false }), &photo).unwrap();
        near(&r, &was);
    }

    // the frame is named on the photo as taken, and holds what was named
    #[test]
    fn a_frame_holds_what_was_named() {
        let mut r = Recipe::default();
        asked(&mut r, json!({ "turns": 1, "vertical": 40, "straighten": -6, "frame": { "x": 0.4, "y": 0.4, "w": 0.2, "h": 0.1 } }), &plain()).unwrap();
        let f = Frame::new(4000.0, 3000.0, &Geometry::of(&r));
        for (x, y) in [(0.4, 0.4), (0.6, 0.4), (0.6, 0.5), (0.4, 0.5), (0.5, 0.45)] {
            let p = f.from_source(x, y);
            assert!((-1e-4..=1.0001).contains(&p.0) && (-1e-4..=1.0001).contains(&p.1), "{p:?}");
        }
    }

    // what is refused a person is refused a program, in the same words
    #[test]
    fn what_cannot_be_done_is_refused_and_changes_nothing() {
        let mut r = Recipe::default();
        let crossed = json!([{ "kind": "upright", "from": [0.3, 0.1], "to": [0.6, 0.9] }, { "kind": "upright", "from": [0.6, 0.1], "to": [0.3, 0.9] }]);
        for (bad, says) in [(json!({ "guides": crossed }), "These lines"), (json!({ "guides": [{ "from": [0.5, 0.5], "to": [0.5, 0.5] }] }), "too short"),
            (json!({ "guides": [{ "from": [0.5, 0.5], "to": [0.5, 3] }] }), "on the photo"), (json!({ "guides": [{ "from": [0.5], "to": [0.5, 1] }] }), "each [x, y]"),
            (json!({ "guides": [{ "kind": "round", "from": [0.5, 0.1], "to": [0.5, 1] }] }), "upright or level"), (json!({ "vertical": 101 }), "-100 to 100"), (json!({ "straighten": "a" }), "-45 to 45"),
            (json!({ "turns": 4 }), "0 to 3"), (json!({ "shape": "7:1" }), "shape takes"), (json!({ "frame": { "x": 0.5, "y": 0, "w": 0.6, "h": 1 } }), "frame takes"),
            (json!({ "auto": "all" }), "auto takes"), (json!({ "auto": "straighten", "vertical": 3 }), "one of them"), (json!({ "zoom": 2 }), "named zoom")] {
            let e = asked(&mut r, bad.clone(), &plain()).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
            assert!(r.is_empty());
        }
    }

    // threat: a correction moves a blur off what it hid, down to the pixels
    #[test]
    fn a_blur_still_hides_after_a_correction() {
        // stripes as fine as small print where the blur is, grey elsewhere
        let img = RgbImage::from_fn(1000, 750, |x, y| Rgb([if (300..600).contains(&x) && (200..400).contains(&y) { if x % 8 < 4 { 0 } else { 255 } } else { 128 }; 3]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let photo = Photo(img, None);
        let mut r = Recipe { markup: vec![Mark::Blur { rect: Rect { x: 0.299, y: 0.265, w: 0.302, h: 0.27 }, size: 0.03 }], ..Default::default() };
        for ask in [json!({ "vertical": 60 }), json!({ "horizontal": -70, "straighten": 12 }), json!({ "turns": 1 }), json!({ "flip": true }), json!({ "vertical": 0, "horizontal": 0, "straighten": 0 })] {
            asked(&mut r, ask.clone(), &photo).unwrap();
            let out = crate::edit::drawn(png.get_ref(), &r, None).unwrap();
            let sharp = out.rows().flat_map(|row| { let v: Vec<u8> = row.map(|p| p.0[0]).collect(); v.windows(6).map(|w| w.iter().max().unwrap() - w.iter().min().unwrap()).collect::<Vec<_>>() }).max().unwrap();
            assert!(sharp < 70, "{ask}: the stripes show, {sharp}");
        }
    }
}
