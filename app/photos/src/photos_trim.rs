//! A video cut shorter, without being made again (docs/design/photos-editor.md):
//! saved beside the one it is cut from, which stays as it is. Its file is read
//! a part at a time, never whole and never onto the disk, and the library is
//! held for no longer than a part's reading, as while it plays.
use crate::photos::{library_of, writer, PhotosExt, Sending, Store};
use commonty_app_device::device::{now, Device};
use commonty_photos_core::pack::Size;
use commonty_photos_core::trim::Cut;
use commonty_photos_store::library::{store, Opener, ReadSeek};
use commonty_photos_store::trimmed::{entry, made, Parts};
use commonty_photos_store::Added;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;

// what a picture of it is made from: its index and its first seconds
const HEAD: u64 = 8 << 20;

/// `{ id }`: how long it is and where a cut can begin. `{ id, from, to }`: that
/// part of it saved, in milliseconds of it: the new one's id, and what it has.
pub(crate) fn window(device: &Device, action: &Value, shown: bool) -> Result<Value, String> {
    let id = action["id"].as_str().and_then(commonty_photos_core::fingerprint::parse).ok_or("no such video")?;
    if action["to"].is_null() {
        let film = library_of(device)?.read().film(&Store(device), &id, shown)?;
        return Ok(json!({ "duration": film.duration_ms(), "starts": film.starts() }));
    }
    let (Some(from), Some(to)) = (action["from"].as_u64(), action["to"].as_u64()) else { return Err("from where to where?".into()) };
    save(device, &id, from, to, &[], shown)
}

/// What a program asks for (photos.edit): `{ from, to }` in seconds.
pub(crate) fn asked(tools: &serde_json::Map<String, Value>) -> Result<(u64, u64), String> {
    let ms = |v: &Value| v.as_f64().filter(|s| (0.0..1e9).contains(s)).map(|s| (s * 1000.0).round() as u64);
    match (tools.len(), tools.get("trim").and_then(Value::as_object)) {
        (1, Some(t)) if t.keys().all(|k| k == "from" || k == "to") => Ok((t.get("from").map_or(Some(0), ms).ok_or("trim takes from and to, in seconds")?, t.get("to").map_or(Some(u64::MAX), ms).ok_or("trim takes from and to, in seconds")?)),
        (1, Some(_)) => Err("trim takes from and to, in seconds".into()),
        _ => Err("of a video only trim can be changed".into()),
    }
}

pub(crate) fn save(device: &Device, id: &[u8; 32], from: u64, to: u64, albums: &[String], shown: bool) -> Result<Value, String> {
    let p = library_of(device)?;
    let (item, film) = {
        let lib = p.read();
        if let Some(a) = albums.iter().find(|a| !lib.library().albums.contains_key(*a)) { return Err(format!("no such album: {a}")); }
        (lib.get(id, shown).ok_or("no such video")?.clone(), lib.film(&Store(device), id, shown)?)
    };
    let cut = Arc::new(film.cut(from, to)?);
    let open = {
        let (d, p, cut, id) = (device.clone(), p.clone(), cut.clone(), *id);
        move || -> std::io::Result<Box<dyn ReadSeek>> {
            let (d, p) = (d.clone(), p.clone());
            Ok(Box::new(Parts::new(cut.clone(), move |at, n| { d.photos_unlocked()?; Ok(p.read().video_range(&Store(&d), &id, shown, at, n)?.0) })))
        }
    };
    let opener: Opener = &open;
    let frame = frame(opener, &cut, (item.width, item.height)).or_else(|| p.read().image(&Store(device), Size::Screen, id, shown).ok());
    let now = now() as i64;
    let one = |here: bool| -> Result<(Added, bool), String> {
        let mut b = Sending::new(device);
        if here { b.kept_here(); }
        let _one = writer();
        let mut m = made(&p.read().fp_key(), &item, cut.len, opener, frame.as_deref())?;
        // (a comparison reads what is stored, which may be on the boxes only)
        m.compared_with_none();
        let placed = p.read().place(&b, &mut m)?;
        let ready = match store(&b, m, placed) { Ok(r) => r, Err(e) => return if b.failed_boxes() { Ok((Added::Failed(e), true)) } else { Err(e) } };
        // (hidden meanwhile, or gone: not shown by this)
        p.read().check(&[*id], shown)?;
        let added = p.finish(&b, vec![entry(ready, &item)], now)?.pop().ok_or("nothing saved")?;
        Ok((added, b.failed_boxes()))
    };
    // on this device where no box takes it: the next sync sends it
    let mut done = one(device.online.offline())?;
    if matches!(done, (Added::Failed(_), true)) { done = one(true)?; }
    let new = match done.0 { Added::Entry { id, .. } => id, Added::Failed(e) => return Err(e) };
    let mut said = json!({ "id": hex::encode(new), "from": cut.from_ms, "to": cut.to_ms });
    for a in albums {
        if let Err(e) = p.write().album(&Store(device), a, |l| l.album_add(a, &[new])) { said["unfiled"] = json!(e); }
    }
    Ok(said)
}

// its first picture, where this device can draw one
fn frame(open: Opener, cut: &Cut, want: (u32, u32)) -> Option<Vec<u8>> {
    if !commonty_storage_ffmpeg::still::available() { return None; }
    let mut head = Vec::new();
    open().ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    commonty_storage_ffmpeg::still::frame_of(head, cut.len).filter(|j| crate::photos_mend::shaped_like(j, want))
}

#[cfg(all(test, unix, not(target_os = "android")))]
#[path = "../../../core/photos/core/tests/film/mod.rs"]
mod film;
#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::photos_undo::tests::device;
    use super::film;

    fn with_video(dir: &std::path::Path) -> (Device, Value) {
        let (d, _) = device(dir, 1);
        let id = d.photos_add(vec![("walk.mp4".into(), film::video(false, &[]).file, 1_700_000_000)]).unwrap()[0]["id"].clone();
        (d, id)
    }

    #[test]
    fn a_part_of_a_video_is_saved_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, id) = with_video(tmp.path());
        let ask = |v: Value| d.photos(&v);
        let about = ask(json!({ "do": "trim", "id": id })).unwrap();
        assert_eq!(about, json!({ "duration": 2000, "starts": [0, 400, 800, 1200, 1600] }));
        ask(json!({ "do": "caption", "id": id, "text": "By the lake" })).unwrap();
        let made = ask(json!({ "do": "trim", "id": id, "from": 900, "to": 1200 })).unwrap();
        assert_eq!((&made["from"], &made["to"]), (&json!(800), &json!(1200)));
        let details = |id: &Value| ask(json!({ "do": "details", "id": id })).unwrap();
        let (was, new) = (details(&id), details(&made["id"]));
        assert!(new["caption"] == "By the lake" && new["taken"] == was["taken"] && made["id"] != id, "{new}");
        assert_eq!(ask(json!({ "do": "trim", "id": id })).unwrap(), about, "the one it is cut from stays");
        let cut = ask(json!({ "do": "trim", "id": made["id"] })).unwrap();
        assert!(cut["duration"].as_u64().unwrap().abs_diff(400) <= 2 && cut["starts"] == json!([0]), "{cut}");
        assert!(ask(json!({ "do": "trim", "id": id, "from": 1000, "to": 900 })).is_err());
    }

    #[test]
    fn of_a_hidden_video_nothing_is_said_or_made_until_hidden_is_open() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, id) = with_video(tmp.path());
        d.photos(&json!({ "do": "many", "what": "hide", "on": true, "ids": [id] })).unwrap();
        for more in [json!({}), json!({ "from": 0, "to": 900 })] {
            let mut a = json!({ "do": "trim", "id": id });
            a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            assert!(d.photos(&a).is_err());
        }
        d.photos_open_hidden(&Some(zeroize::Zeroizing::new(commonty_app_device::testing::PIN.into()))).unwrap();
        let made = d.photos(&json!({ "do": "trim", "id": id, "from": 0, "to": 900 })).unwrap();
        // and the part of it is hidden too
        let shown = library_of(&d).unwrap().read().get(&commonty_photos_core::fingerprint::parse(made["id"].as_str().unwrap()).unwrap(), false).is_some();
        assert!(!shown);
    }

    #[test]
    fn a_program_trims_with_the_right_to_edit_and_only_what_it_reaches() {
        use crate::photos_agent::PhotosAgentExt;
        use commonty_agent::{proto::{parse, Grant}, server::Reply};
        let tmp = tempfile::tempdir().unwrap();
        let (d, id) = with_video(tmp.path());
        let send = |more: Value, g: &Grant| -> Result<Value, String> {
            let mut v = json!({ "do": "photos.edit", "id": id });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            match d.photos_agent(parse(&serde_json::to_vec(&v).unwrap())?, "test", g, None, &mut |_| panic!("one is not asked about"))? { Reply::Json(v) => Ok(v), _ => panic!("another answer") }
        };
        let may = Grant { write: false, edit: true, people: false, albums: None };
        let trim = json!({ "trim": { "from": 0.9, "to": 1.2 } });
        for g in [Grant::read_only(), Grant { write: true, edit: false, people: false, albums: None }, Grant { write: false, edit: true, people: false, albums: Some(vec!["ab".repeat(16)]) }] { assert!(send(trim.clone(), &g).is_err(), "{g:?}"); }
        for bad in [json!({ "adjust": { "exposure": 1 } }), json!({ "trim": { "from": 0 }, "adjust": {} }), json!({ "preview": true, "trim": { "from": 0 } }), json!({ "trim": { "from": 1.3, "to": 1.2 } })] { assert!(send(bad.clone(), &may).is_err(), "{bad}"); }
        // into an album only with the right to add to it
        let album = "cd".repeat(16);
        d.photos(&json!({ "do": "albumNew", "album": album, "name": "Lake" })).unwrap();
        let to = json!({ "to": format!("album:{album}"), "trim": { "from": 0.9, "to": 1.2 } });
        assert!(send(to.clone(), &may).is_err());
        let count = || library_of(&d).unwrap().read().library().items.len();
        assert_eq!(count(), 2, "nothing was made so far");
        let said = send(to, &Grant { write: true, edit: true, people: false, albums: None }).unwrap();
        assert!(said["from"] == 800 && said["to"] == 1200 && said["unfiled"].is_null(), "{said}");
        let new = commonty_photos_core::fingerprint::parse(said["id"].as_str().unwrap()).unwrap();
        assert!(count() == 3 && library_of(&d).unwrap().read().library().albums[&album].items.contains(&new));
    }

    #[test]
    fn a_program_says_from_and_to_in_seconds_and_nothing_else() {
        let t = |v: Value| asked(v.as_object().unwrap());
        assert_eq!(t(json!({ "trim": { "from": 1.25, "to": 3 } })), Ok((1250, 3000)));
        assert_eq!(t(json!({ "trim": { "from": 2 } })), Ok((2000, u64::MAX)));
        for bad in [json!({ "trim": { "from": -1 } }), json!({ "trim": { "start": 1 } }), json!({ "trim": 3 }), json!({ "trim": {}, "exposure": {} }), json!({ "exposure": {} })] { assert!(t(bad.clone()).is_err(), "{bad}"); }
    }
}
