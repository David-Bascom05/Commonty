//! A copy of a photo's original with its corrected date and place written in
//! it (docs/design/photos-dates.md). The original is never changed, and is
//! what a download gives unless this is asked for.
use commonty_photos_core::corrected::{self, Told};
use commonty_photos_core::dates;
use commonty_photos_core::library::Item;
use serde_json::{json, Value};

// what of it was corrected; None for nothing
fn told(i: &Item) -> Option<Told<'_>> {
    let own = i.dates().own?;
    let (now, file) = (dates::date(i), dates::file_date(i));
    let told = Told { date: (now != file).then_some(now), place: (i.place != own.place).then_some(i.place.as_ref()) };
    (told.date.is_some() || told.place.is_some()).then_some(told)
}
fn jpeg(i: &Item) -> bool { i.media != 1 && matches!(i.kind.as_str(), "jpeg" | "jpg") }

/// What the file itself says, for the details of a corrected photo, and
/// whether such a copy can be had.
pub fn in_file(i: &Item, near: &dyn Fn(f64, f64) -> Option<String>) -> Value {
    if told(i).is_none() { return Value::Null; }
    let (d, place) = (dates::file_date(i), i.dates().own.and_then(|o| o.place));
    json!({ "taken": d.taken, "offset": d.offset, "place": place.as_ref().map(|p| json!({ "lat": p.lat, "lon": p.lon })), "near": place.and_then(|p| near(p.lat, p.lon)), "copy": jpeg(i) })
}

/// Its name, beside the original's.
pub fn name(i: &Item) -> String { match i.name.rsplit_once('.') { Some((n, e)) => format!("{n}-corrected.{e}"), None => format!("{}-corrected", i.name) } }

/// The copy. Where it can't be written there is none, and that is said: never
/// one that still has what was corrected.
pub fn copy(i: &Item, original: &[u8]) -> Result<Vec<u8>, String> {
    let told = told(i).ok_or("Nothing was corrected here. Download the original")?;
    if !jpeg(i) { return Err("Only a JPEG can have the corrected date and place written in it. Download the original".into()); }
    corrected::jpeg(original, &told).ok_or_else(|| "The corrected date and place can't be written in this file. Download the original".into())
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use crate::photos::PhotosExt;
    use commonty_agent::proto::{Grant, Request};
    use serde_json::json;
    use std::io::Read;

    #[test]
    fn a_copy_has_what_was_corrected_and_a_download_stays_the_original() {
        crate::register();
        use commonty_app_device::testing::{alone, PIN};
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let file = [&[0xff, 0xd8][..], &[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]].concat();
        let file = commonty_photos_core::exif::with_taken(&file, 1_700_000_000, 60);
        let added = d.photos_add(vec![("a.jpg".into(), file.clone(), 1_700_000_000)]).unwrap();
        let id = added[0]["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string();
        let get = |what: &str| d.photos_download(&json!({ "do": "download", "id": id, "what": what }));
        let details = || d.photos(&json!({ "do": "details", "id": id })).unwrap();
        assert!(get("corrected").is_err() && details()["inFile"].is_null(), "nothing was corrected");
        d.photos(&json!({ "do": "datesSet", "ids": [id], "change": { "date": "14 June 1974 15:30", "zone": "+01:00", "place": { "lat": 47.5, "lon": 13.7 } } })).unwrap();
        let (name, made) = get("corrected").unwrap();
        let said = commonty_photos_core::exif::read(&made);
        assert_eq!((name.as_str(), said.taken, said.offset_minutes), ("a-corrected.jpg", details()["taken"].as_i64(), Some(60)));
        assert!((said.lat.unwrap() - 47.5).abs() < 1e-6 && (said.lon.unwrap() - 13.7).abs() < 1e-6);
        assert_eq!((&details()["inFile"]["taken"], &details()["inFile"]["copy"]), (&json!(1_700_000_000), &json!(true)));
        for what in ["original", "edited"] { assert_eq!(get(what).unwrap(), ("a.jpg".to_string(), file.clone()), "{what}"); }
        // a program has the same
        use crate::photos_agent::PhotosAgentExt;
        let got = d.photos_agent(Request::PhotosGet { id: id.clone(), what: "corrected".into(), format: None, size: None }, "a", &Grant::read_only(), None, &mut |_| Ok(true)).unwrap();
        let commonty_agent::server::Reply::Then(said, parts) = got else { panic!() };
        let mut bytes = Vec::new();
        for mut p in parts { p.read_to_end(&mut bytes).unwrap(); }
        assert_eq!((said["name"].as_str(), bytes), (Some("a-corrected.jpg"), made));
        // and back to the file's own
        d.photos(&json!({ "do": "datesSet", "ids": [id], "change": { "fileDate": true, "filePlace": true } })).unwrap();
        assert!(get("corrected").is_err() && details()["inFile"].is_null());
    }
}
