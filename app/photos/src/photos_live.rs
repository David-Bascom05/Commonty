//! What is saved or handed on of a Live Photo or motion photo
//! (docs/design/photos-live.md): the picture alone, its film, or its film
//! without sound. What was left out is not in the file.
use commonty_photos_core::library::Item;
use commonty_photos_core::{live_out, motion};
use commonty_photos_store::library::{Blobs, Photos};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq)]
pub enum Out { Still, Film, Quiet }

/// The one a request names, where it names one.
pub fn of(what: &str) -> Option<Out> { match what { "still" => Some(Out::Still), "film" => Some(Out::Film), "quiet" => Some(Out::Quiet), _ => None } }

/// Where it is read from, with the library let go meanwhile: it may come from a box.
pub struct Source { pub at: String, pub name: String, out: Out, inside: Option<(u64, u64)> }

/// None for the still of a photo with edits: that is the photo as it shows,
/// which has no film.
pub fn source(lib: &Photos, i: &Item, out: Out, open: bool) -> Result<Option<Source>, String> {
    let (stem, ext) = i.name.rsplit_once('.').unwrap_or((&i.name, ""));
    if out == Out::Still {
        return Ok(if !motion::shows(i.edits.as_ref()) { None } else { Some(Source { at: lib.original_at(&i.id, open)?, name: i.name.clone(), out, inside: None }) });
    }
    if !motion::shows(i.edits.as_ref()) { return Err("Your edits are not on its film yet, so the film would show what they hide. It can be saved as a picture".into()); }
    let plays = motion::read(i.edits.as_ref());
    // (what was cut off would still be in the file)
    if plays.trim.is_some() { return Err("This film is trimmed, and a trimmed film can't be saved yet. Save it as a GIF, or take the trim away".into()); }
    let out = if plays.silent { Out::Quiet } else { out };
    let silent = |name: &str| if out == Out::Quiet { let (n, e) = name.rsplit_once('.').unwrap_or((name, "mov")); format!("{n}-silent.{e}") } else { name.to_string() };
    if let Some(film) = lib.library().parts(&i.id).first() {
        let name = lib.get(film, open).ok_or("no such photo")?.name.clone();
        return Ok(Some(Source { at: lib.original_at(film, open)?, name: silent(&name), out, inside: None }));
    }
    let inside = i.inside().ok_or("This photo has no film")?;
    Ok(Some(Source { at: lib.original_at(&i.id, open)?, name: silent(&format!("{}.mp4", if ext.is_empty() { &i.name } else { stem })), out, inside: Some(inside) }))
}

/// It, made of the file that was read. Where what is to be left out can't be
/// taken out for sure, nothing is given.
pub fn made(s: &Source, file: Vec<u8>) -> Result<Vec<u8>, String> {
    if s.out == Out::Still { return live_out::still(&file).ok_or_else(|| "The film in this photo can't be taken out. Nothing was saved".into()); }
    let film = match s.inside {
        Some((at, n)) => usize::try_from(at).ok().zip(at.checked_add(n).and_then(|e| usize::try_from(e).ok())).and_then(|(a, e)| file.get(a..e)).ok_or("its film is not there")?.to_vec(),
        None => file,
    };
    if s.out == Out::Film { return Ok(film); }
    live_out::silent(&film).ok_or_else(|| "The sound in this film can't be taken out. Nothing was saved".into())
}

/// What the page is told of the film of this photo: how it plays.
pub fn film_of(i: Option<&Item>) -> Value {
    let m = motion::read(i.and_then(|i| i.edits.as_ref()));
    json!({ "effect": if m.bounce { Some("bounce") } else if m.loops { Some("loop") } else { None }, "trim": m.trim, "sound": !m.silent })
}

/// How its film plays from now on (`motion::ask`), one step of its edit.
pub fn set(lib: &mut Photos, b: &dyn Blobs, id: &[u8; 32], now: i64, asked: &Value) -> Result<Value, String> {
    let item = lib.get(id, true).filter(|i| has_film(lib, i)).ok_or("This photo has no film")?.clone();
    let was = commonty_photos_store::marks::read(b, &item)?;
    let mut to = was.edits.clone().unwrap_or_default();
    motion::ask(&mut to, asked)?;
    let (seen, before) = (was.unseen(&[]), was.edits.iter().filter(|r| **r != to).cloned().collect::<Vec<_>>());
    if lib.edit_over(b, id, now, Some(to), was.edits.clone(), &seen, &before)?.is_some() { return Err("This photo's edits were changed since. Open it again".into()); }
    Ok(film_of(lib.library().get(id)))
}
/// The part of a film a program named as it does a video's, in seconds: here
/// its first and last moment that plays.
pub fn trimmed(tools: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let Some(t) = tools.remove("trim") else { return Ok(()) };
    let ms = |k: &str, or: f64| t.get(k).map_or(Some(or), Value::as_f64).filter(|s| (0.0..=60.0).contains(s)).map(|s| (s * 1000.0).round() as u64).ok_or("a film's part is from and to, in seconds");
    let m = tools.entry("motion").or_insert_with(|| json!({}));
    m.as_object_mut().ok_or("effect, trim or sound")?.insert("trim".into(), json!([ms("from", 0.0)?, ms("to", 60.0)?]));
    Ok(())
}

pub fn has_film(lib: &Photos, i: &Item) -> bool { i.media != 1 && (i.inside().is_some() || !lib.library().parts(&i.id).is_empty()) }

/// A picture the page drew from the film, a moment of it (`at`, in
/// milliseconds) or all of it, kept as a photo of its own beside this one: of
/// its time and place, and said to come from it. The photo stays as it is.
pub fn moment(i: &Item, action: &Value) -> Result<commonty_photos_store::library::Upload, String> {
    use base64::Engine;
    if !motion::shows(i.edits.as_ref()) { return Err("Your edits are not on its film yet, so the film would show what they hide".into()); }
    let bytes = action["picture"].as_str().and_then(|p| base64::engine::general_purpose::STANDARD.decode(p).ok()).filter(|b| b.starts_with(&[0xff, 0xd8])).ok_or("no picture of the film")?;
    let stem = i.name.rsplit_once('.').map_or(&*i.name, |(n, _)| n);
    let name = match action["at"].as_u64() { Some(ms) => format!("{stem} {:.1} s.jpg", ms as f64 / 1000.0), None => format!("{stem} long exposure.jpg") };
    let given = commonty_photos_store::library::Given { taken: Some(i.taken), offset: Some(i.offset_minutes), place: i.place.as_ref().map(|p| (p.lat, p.lon)), hidden: i.hidden, facts: commonty_photos_core::facts::Facts { copy_of: Some(i.id), ..Default::default() }, ..Default::default() };
    Ok(commonty_photos_store::library::Upload { name, bytes, from: Some("added".into()), modified: i.taken, given })
}

pub fn gif_name(name: &str) -> String { format!("{}.gif", name.rsplit_once('.').map_or(name, |(n, _)| n)) }
/// A GIF of the film's pictures, drawn by the page as it plays there. Not of
/// one whose edits hide something: the page is given no film of that either.
pub fn gif(i: &Item, action: &Value) -> Result<(String, Vec<u8>), String> {
    use base64::Engine;
    if !motion::shows(i.edits.as_ref()) { return Err("Your edits are not on its film yet, so the film would show what they hide. It can be saved as a picture".into()); }
    let all = action["frames"].as_array().filter(|a| a.len() <= commonty_photos_render::gif::MOST).ok_or("no pictures of the film")?;
    let pictures = all.iter().map(|f| f.as_str().and_then(|f| base64::engine::general_purpose::STANDARD.decode(f).ok())).collect::<Option<Vec<_>>>().ok_or("a picture of the film does not read")?;
    let ms = action["ms"].as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("say how long each picture shows")?;
    Ok((gif_name(&i.name), commonty_photos_render::gif::of(&pictures, ms)?))
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use crate::photos::PhotosExt;
    use crate::photos_agent::PhotosAgentExt;
    use commonty_agent::proto::{Grant, Request};
    use commonty_photos_core::live::samples::{film, picture};
    use serde_json::json;
    use std::io::Read;

    #[test]
    fn of_a_live_photo_only_what_was_asked_for_goes_out() {
        crate::register();
        use commonty_app_device::testing::{alone, PIN};
        const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let (pic, mov) = (picture(MARK), film(MARK, true));
        // and one with its film inside, as older Pixels keep it
        let words = format!("http://ns.adobe.com/xap/1.0/\0<x GCamera:MicroVideoOffset=\"{}\"/>", mov.len());
        let alone_ = [&[0xff, 0xd8, 0xff, 0xe1][..], &(words.len() as u16 + 2).to_be_bytes(), words.as_bytes(), &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]].concat();
        let pixel = [&alone_[..], &mov].concat();
        let added = d.photos_add(vec![("IMG_1.JPG".into(), pic.clone(), 1_700_000_000), ("IMG_1.MOV".into(), mov.clone(), 1_700_000_000), ("MVIMG_2.jpg".into(), pixel.clone(), 1_700_090_000)]).unwrap();
        let id = |n: usize| added[n]["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string();
        let shown = d.photos(&json!({ "do": "open", "view": "timeline" })).unwrap();
        assert_eq!(shown["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>(), 2, "two photos, not three: {shown}");
        assert!(shown["first"]["entries"].as_array().unwrap().iter().all(|e| e["film"].is_object()), "{shown}");
        let get = |n: usize, what: &str| d.photos_download(&json!({ "do": "download", "id": id(n), "what": what }));
        assert_eq!(get(0, "film").unwrap(), ("IMG_1.MOV".to_string(), mov.clone()));
        assert_eq!(get(2, "film").unwrap(), ("MVIMG_2.mp4".to_string(), mov.clone()));
        assert_eq!(get(0, "still").unwrap(), ("IMG_1.JPG".to_string(), pic));
        let (name, still) = get(2, "still").unwrap();
        assert!(name == "MVIMG_2.jpg" && still.len() == alone_.len() && !still.windows(4).any(|w| w == b"moov"));
        assert_eq!(get(2, "original").unwrap().1, pixel);
        // this film has no track that says it is a picture: its sound can't be taken out for sure
        assert!(get(0, "quiet").is_err());
        for n in [0, 2] { for what in ["still", "film", "original", "quiet"] {
            let (said, made) = (d.photos_download_name(&json!({ "id": id(n), "what": what })).unwrap(), get(n, what));
            if let Ok((name, _)) = made { assert_eq!(said, name); }
        } }
        // a program has the same
        let program = |n: usize, what: &str| {
            let got = d.photos_agent(Request::PhotosGet { id: id(n), what: what.into(), format: None, size: None }, "a", &Grant::read_only(), None, &mut |_| Ok(true))?;
            let commonty_agent::server::Reply::Then(said, parts) = got else { panic!() };
            let mut bytes = Vec::new();
            for mut p in parts { p.read_to_end(&mut bytes).unwrap(); }
            Ok::<_, String>((said["name"].as_str().unwrap().to_string(), bytes))
        };
        assert_eq!((program(0, "film").unwrap(), program(2, "still").unwrap()), (get(0, "film").unwrap(), get(2, "still").unwrap()));
        // several at once: both files of an iPhone's, as they came
        let into = tmp.path().join("saved");
        std::fs::create_dir(&into).unwrap();
        assert_eq!(d.photos_download_start(&json!({ "ids": [id(0), id(2)] }), into.clone()).unwrap(), 3);
        let began = std::time::Instant::now();
        while d.photos_download_state().unwrap()["running"] == true { assert!(began.elapsed().as_secs() < 30); std::thread::sleep(std::time::Duration::from_millis(5)); }
        assert_eq!((std::fs::read(into.join("IMG_1.MOV")).unwrap(), std::fs::read(into.join("MVIMG_2.jpg")).unwrap()), (mov, pixel));
        // how it plays: settings of its edit, and the picture stays its original
        assert_eq!(d.photos(&json!({ "do": "motion", "id": id(0), "set": { "effect": "bounce", "trim": [200, 900] } })).unwrap(), json!({ "effect": "bounce", "trim": [200, 900], "sound": true }));
        let shown = d.photos(&json!({ "do": "open", "view": "timeline" })).unwrap();
        let of = |n: usize| shown["first"]["entries"].as_array().unwrap().iter().find(|e| e["id"] == id(n)).unwrap()["film"].clone();
        assert_eq!((of(0)["effect"].clone(), of(2)["effect"].clone()), (json!("bounce"), json!(null)));
        assert_eq!(d.photos_download(&json!({ "do": "download", "id": id(0) })).unwrap(), ("IMG_1.JPG".to_string(), std::fs::read(into.join("IMG_1.JPG")).unwrap()), "no edit of the picture");
        // what a trim cut off is in no film that is handed on
        for what in ["film", "quiet"] { assert!(get(0, what).unwrap_err().contains("trimmed") && program(0, what).is_err(), "{what}"); }
        let small = { let mut out = Vec::new(); image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(16, 12, image::Rgb([200, 90, 20]))).unwrap(); base64::Engine::encode(&base64::engine::general_purpose::STANDARD, out) };
        let gif = json!({ "do": "download", "id": id(0), "what": "gif", "ms": 80, "frames": [small, small] });
        let (name, bytes) = d.photos_download(&gif).unwrap();
        assert!(name == "IMG_1.gif" && bytes.starts_with(b"GIF89a") && d.photos_download_name(&gif).unwrap() == name);
        d.photos(&json!({ "do": "motion", "id": id(0), "set": { "effect": null, "trim": null } })).unwrap();
        assert_eq!(get(0, "film").unwrap().0, "IMG_1.MOV");
        d.photos(&json!({ "do": "motion", "id": id(0), "set": { "sound": false } })).unwrap();
        // (this made-up film's sound can't be taken out for sure: then there is no file)
        assert!(get(0, "film").is_err());
        d.photos(&json!({ "do": "motion", "id": id(0), "set": { "sound": true } })).unwrap();
        // a program sets the same, on the photo itself, its part as a video's
        let sets = |n: usize, more: serde_json::Value, grant: &Grant| {
            let mut v = json!({ "do": "photos.edit", "id": id(n) });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            match d.photos_agent(serde_json::from_value(v).unwrap(), "a", grant, None, &mut |_| Ok(true)) { Ok(commonty_agent::server::Reply::Json(v)) => Ok(v), Ok(_) => panic!(), Err(e) => Err(e) }
        };
        let may = Grant { edit: true, ..Grant::read_only() };
        let said = sets(0, json!({ "trim": { "from": 0.2, "to": 0.9 }, "motion": { "effect": "loop" } }), &may).unwrap();
        assert_eq!((&said["id"], &said["motion"]), (&json!(id(0)), &json!({ "effect": "loop", "trim": [200, 900], "sound": true })), "{said}");
        for (n, bad, grant) in [(0, json!({ "motion": { "effect": "loop" } }), &Grant::read_only()), (0, json!({ "motion": { "effect": "loop" }, "adjust": { "exposure": 1 } }), &may), (0, json!({ "motion": { "effect": "spin" } }), &may),
            (0, json!({ "motion": { "effect": "loop" }, "was": 7 }), &may), (0, json!({ "trim": { "from": 90 } }), &may)] { assert!(sets(n, bad.clone(), grant).is_err(), "{bad}"); }
        sets(0, json!({ "motion": { "effect": null, "trim": null } }), &may).unwrap();
        // another moment: a photo of its own, of the same time, and this one stays
        let new = d.photos(&json!({ "do": "moment", "id": id(0), "picture": small, "at": 700 })).unwrap();
        let of = |id: &str| d.photos(&json!({ "do": "details", "id": id })).unwrap();
        let (a, b) = (of(new["id"].as_str().unwrap()), of(&id(0)));
        assert_eq!((a["name"].as_str(), &a["taken"], a["width"].as_u64()), (Some("IMG_1 0.7 s.jpg"), &b["taken"], Some(16)));
        assert_eq!(get(0, "original").unwrap().1, std::fs::read(into.join("IMG_1.JPG")).unwrap());
        assert!(d.photos(&json!({ "do": "moment", "id": id(0), "picture": "bm90IG9uZQ==" })).is_err());
        // covered: no film of it goes out, for the person or a program
        let cover = json!({ "markup": [{ "kind": "rect", "rect": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.2 }, "color": "#000000", "width": 0.01 }] });
        let edit = |over: &serde_json::Value, seen: &serde_json::Value| d.photos(&json!({ "do": "edit", "id": id(0), "recipe": cover, "over": over, "seen": seen })).unwrap();
        let said = edit(&json!(null), &json!([]));
        // (how it played before is said first, as another edit would be)
        let said = if said["changed"] == true { edit(&said["there"], &said["unseen"]) } else { said };
        assert_eq!(said["ok"], true, "{said}");
        assert!(d.photos_download(&gif).is_err() && d.photos(&json!({ "do": "moment", "id": id(0), "picture": small })).is_err());
        for what in ["film", "quiet"] { assert!(get(0, what).unwrap_err().contains("edits") && program(0, what).is_err(), "{what}"); }
        assert_eq!(d.photos_download_start(&json!({ "ids": [id(0)] }), into).unwrap(), 1);
    }
}
