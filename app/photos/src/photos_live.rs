//! What is saved or handed on of a Live Photo or motion photo
//! (docs/design/photos-live.md): the picture alone, its film, or its film
//! without sound. What was left out is not in the file.
use commonty_photos_core::library::Item;
use commonty_photos_core::live_out;
use commonty_photos_store::library::Photos;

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
        return Ok(if i.edits.is_some() { None } else { Some(Source { at: lib.original_at(&i.id, open)?, name: i.name.clone(), out, inside: None }) });
    }
    if i.edits.is_some() { return Err("Your edits are not on its film yet, so the film would show what they hide. It can be saved as a picture".into()); }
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
        assert!(shown["first"]["entries"].as_array().unwrap().iter().all(|e| e["film"] == true), "{shown}");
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
        // covered: no film of it goes out, for the person or a program
        let cover = json!({ "markup": [{ "kind": "rect", "rect": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.2 }, "color": "#000000", "width": 0.01 }] });
        let edit = |over: &serde_json::Value, seen: &serde_json::Value| d.photos(&json!({ "do": "edit", "id": id(0), "recipe": cover, "over": over, "seen": seen })).unwrap();
        let said = edit(&json!(null), &json!([]));
        // (how it played before is said first, as another edit would be)
        let said = if said["changed"] == true { edit(&said["there"], &said["unseen"]) } else { said };
        assert_eq!(said["ok"], true, "{said}");
        for what in ["film", "quiet"] { assert!(get(0, what).unwrap_err().contains("edits") && program(0, what).is_err(), "{what}"); }
        assert_eq!(d.photos_download_start(&json!({ "ids": [id(0)] }), into).unwrap(), 1);
    }
}
