//! Photos from end to end, headless (commonty_app_device::testing): files only from the person's own pick, nothing while locked, upgrades, videos, imports and backup
#![allow(unused_imports)]
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::{Authenticator, Fake, Unlocked};
use commonty_app_core::commands::{Admin, Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use zeroize::Zeroizing;
use commonty_app_device::testing::*;
use crate::prelude::*;

// Photos in the app (photos.rs): files come only from the person's own pick,
// nothing answers while locked, and the hidden folder asks the device again
#[test]
fn photos_answer_only_unlocked_and_hidden_ones_ask_again() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    // pictures the person picked (the dialog stands aside in a test)
    let jpeg = |shade: u8| {
        let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
        out
    };
    let added = laptop.photos_add(vec![("beach.jpg".into(), jpeg(60), 1_700_000_000), ("secret.jpg".into(), jpeg(200), 1_700_000_100)]).unwrap();
    let (id, secret) = (added[0]["id"].as_str().unwrap().to_string(), added[1]["id"].as_str().unwrap().to_string());
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let token = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let pic = |size: &str, i: &str| laptop.photo_bytes(&format!("/{token}/{size}/{i}"));
    assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 2);
    // Files, or anything else that is not Photos, changes one of its files:
    // Photos shows it without being asked to read again
    let third = laptop.photos_add(vec![("third.jpg".into(), jpeg(120), 1_700_000_200)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let count = || ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"].clone();
    assert_eq!(count(), 3);
    laptop.with_client_mut(|c| c.delete(&format!("photos/e/{third}")).map_err(|e| e.to_string())).unwrap();
    let t = std::time::Instant::now();
    while count() != 2 {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "Photos was not told");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (bytes, kind, keep) = pic("g", &id).unwrap();
    assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg" && keep);
    // fitted to the viewer: asked ahead, then opened at that size
    ask(serde_json::json!({ "do": "ahead", "ids": [id], "fit": "160x100" })).unwrap();
    let (fitted, _, keep) = pic("v/160x100", &id).unwrap();
    let f = image::load_from_memory(&fitted).unwrap();
    assert!((f.width(), f.height()) == (133, 100) && keep);
    for bad in ["v/0x100", "v/160x", "v/99999x100", "v/160x100x3", "v"] { assert!(pic(bad, &id).is_err(), "{bad}"); }
    assert!(laptop.photo_bytes(&format!("/{}/g/{id}", "0".repeat(32))).is_err(), "another opening's token");
    // a screen of them as one small picture, never kept, only by this
    // opening's token, and never a list longer than a screen
    let (sheet, kind, keep) = pic("gs", &format!("{id}-{secret}")).unwrap();
    let s = image::load_from_memory(&sheet).unwrap();
    assert!((s.width(), s.height()) == (192, 96) && kind == "image/jpeg" && !keep);
    assert!(laptop.photo_bytes(&format!("/{}/gs/{id}", "0".repeat(32))).is_err());
    for bad in [String::new(), "x".into(), format!("{id}-"), vec![id.as_str(); 161].join("-")] { assert!(pic("gs", &bad).is_err()); }
    // zoomed into: the original's own pixels, piece by piece, until it is left
    assert!(pic("d/0/0-0", &id).is_err(), "no piece before it is asked for");
    assert_eq!(ask(serde_json::json!({ "do": "deep", "id": id })).unwrap(), serde_json::json!({ "width": 320, "height": 240 }));
    let (piece, _, keep) = pic("d/0/0-0", &id).unwrap();
    let piece = image::load_from_memory(&piece).unwrap();
    assert!((piece.width(), piece.height()) == (320, 240) && !keep, "never kept by the window's cache");
    for bad in ["d/9/0-0", "d/0/1-0", "d/0/0", "d/x/0-0", "d/0/0-0-0", "d/-1/0-0"] { assert!(pic(bad, &id).is_err(), "{bad}"); }
    assert!(pic("d/0/0-0", &secret).is_err(), "another photo's");
    // the eyedropper's colours, never of a place outside the photo
    let px = ask(serde_json::json!({ "do": "pixels", "id": id, "x": 4, "y": 3 })).unwrap();
    assert!(px["w"] == 64 && px["h"] == 48 && px["width"] == 320 && px["rgb"].as_str().unwrap().len() == 64 * 48 * 4, "{px}");
    for (x, y) in [(serde_json::json!(5), 0), (serde_json::json!(-1), 0), (serde_json::json!("a"), 0)] {
        assert!(ask(serde_json::json!({ "do": "pixels", "id": id, "x": x, "y": y })).is_err());
    }
    // in the colours it is adjusted to
    let bright = ask(serde_json::json!({ "do": "pixels", "id": id, "x": 4, "y": 3, "look": { "brightness": 0.5 } })).unwrap();
    assert!(bright["w"] == 64 && bright["rgb"] != px["rgb"]);
    assert!(ask(serde_json::json!({ "do": "pixels", "id": id, "x": 0, "y": 0, "look": { "brightness": 9 } })).is_err());
    // Crop's lines: the edit comes back changed, and nothing is saved
    let crop = |id: &str, crop: serde_json::Value| ask(serde_json::json!({ "do": "crop", "id": id, "recipe": { "turns": 0 }, "crop": crop }));
    let done = crop(&id, serde_json::json!({ "guides": [{ "from": [0.5, 0.1], "to": [0.55, 0.9] }] })).unwrap();
    assert!(done["recipe"]["straighten"].as_f64().unwrap() > 1.0 && done["did"]["guides"][0]["kind"] == "upright" && done["did"]["width"] == 320, "{done}");
    assert_eq!(crop(&id, serde_json::json!({ "auto": "perspective" })).unwrap()["did"]["clear"]["perspective"], false);
    assert_eq!(crop(&id, serde_json::json!({ "guides": [{ "from": [0.5, 0.5], "to": [0.5, 0.5] }] })).unwrap()["refused"], "That line is too short.");
    assert!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["edits"].is_null());
    // the editor's colours, kept in the account
    ask(serde_json::json!({ "do": "colourSave", "color": "#1d5c42ff", "name": "Sea" })).unwrap();
    let kept = ask(serde_json::json!({ "do": "colourUsed", "color": "#FF0000FF" })).unwrap();
    assert!(kept["saved"][0]["name"] == "Sea" && kept["recent"][0] == "#FF0000FF" && ask(serde_json::json!({ "do": "colours" })).unwrap() == kept, "{kept}");
    assert!(ask(serde_json::json!({ "do": "colourSave", "color": "red", "name": "Red" })).is_err());
    assert_eq!(ask(serde_json::json!({ "do": "colourForget", "color": "#1D5C42FF" })).unwrap()["saved"], serde_json::json!([]));
    // a mark as solid as it was saved, when the editor opens on it again
    let mark = |x: f32, o: Option<f32>| { let mut m = serde_json::json!({ "kind": "rect", "rect": { "x": x, "y": 0.1, "w": 0.5, "h": 0.5 }, "color": "#ff0000", "width": 0.01 }); if let Some(o) = o { m["opacity"] = o.into(); } m };
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": { "markup": [mark(0.1, None), mark(0.2, Some(0.25))] } })).unwrap();
    let kept = ask(serde_json::json!({ "do": "edits", "id": id })).unwrap();
    assert!(kept["made"].is_null(), "nothing was saved over it");
    let marks = kept["edits"]["markup"].clone();
    assert!(marks[0].get("opacity").is_none() && marks[1]["opacity"] == 0.25, "{marks}");
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": null, "over": kept["edits"] })).unwrap();
    assert_eq!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap(), serde_json::json!({ "edits": null, "made": null, "apart": [], "draft": null, "albums": [] }));
    // edits not saved are kept on this device through a lock, and end when saved
    let half = serde_json::json!({ "markup": [mark(0.3, Some(0.5))] });
    ask(serde_json::json!({ "do": "draft", "id": id, "recipe": half, "over": null })).unwrap();
    let kept = ask(serde_json::json!({ "do": "edits", "id": id })).unwrap();
    assert!(kept["edits"].is_null() && kept["draft"]["recipe"]["markup"][0]["opacity"] == 0.5 && kept["draft"]["over"].is_null(), "{kept}");
    assert!(ask(serde_json::json!({ "do": "draft", "id": id, "recipe": { "turns": 9 }, "over": null })).is_err());
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": half })).unwrap();
    assert!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["draft"].is_null());
    // over edits that are not there any more: not saved, and said
    let asked = ask(serde_json::json!({ "do": "edit", "id": id, "recipe": { "turns": 1 }, "over": null })).unwrap();
    assert!(asked["changed"] == true && asked["there"]["markup"][0]["opacity"] == 0.5 && asked["unseen"][0] == asked["there"], "{asked}");
    assert_eq!(ask(serde_json::json!({ "do": "edit", "id": id, "recipe": { "turns": 1 }, "over": half, "seen": [half], "instead": [half] })).unwrap()["ok"], true);
    let kept = ask(serde_json::json!({ "do": "edits", "id": id })).unwrap();
    assert!(kept["edits"]["turns"] == 1 && kept["apart"][0]["markup"][0]["opacity"] == 0.5, "{kept}");
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": half, "over": { "turns": 1 } })).unwrap();
    ask(serde_json::json!({ "do": "draft", "id": id, "recipe": { "turns": 1 }, "over": half })).unwrap();
    ask(serde_json::json!({ "do": "draft", "id": id, "recipe": null })).unwrap();
    assert!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["draft"].is_null());
    // a draft made while an older edit is being saved is neither held up by
    // that save nor taken away with it
    let newer = serde_json::json!({ "turns": 2 });
    let held = crate::photos::library_of(&laptop).unwrap();
    let saving = held.write();
    std::thread::scope(|s| {
        let (said, hears) = std::sync::mpsc::channel();
        let (ask, id, newer) = (&ask, &id, &newer);
        s.spawn(move || said.send(ask(serde_json::json!({ "do": "draft", "id": id, "recipe": newer, "over": null }))));
        let kept = hears.recv_timeout(std::time::Duration::from_secs(10));
        drop(saving);
        assert!(matches!(kept, Ok(Ok(_))), "the draft waited for the save: {kept:?}");
    });
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": { "turns": 1 }, "over": half })).unwrap();
    assert_eq!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["draft"]["recipe"]["turns"], 2, "the save took a newer draft away");
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": newer, "over": { "turns": 1 } })).unwrap();
    assert!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["draft"].is_null());
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": null, "over": newer })).unwrap();
    // with edits it is shown as they leave it: fitted, zoomed into, in the grid
    // and on a sheet; the editor's own picture and pixels stay as taken
    let entry = |id: &str| {
        let o = ask(serde_json::json!({ "do": "open", "view": "timeline" })).unwrap();
        o["first"]["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone()
    };
    assert!(entry(&id)["edit"].is_null() && entry(&id)["w"] == 320);
    let plain = |kind: &str| pic(kind, &id).unwrap().0;
    let taken = [plain("g"), plain("v/160x100"), plain("s"), plain("gs"), plain("d/0/0-0")];
    let square = serde_json::json!({ "crop": { "x": 0.0, "y": 0.0, "w": 0.375, "h": 0.5 }, "tools": { "saturation": { "v": 1, "amount": -100 } } });
    let n = ask(serde_json::json!({ "do": "edit", "id": id, "recipe": square })).unwrap()["edit"].as_i64().unwrap();
    assert!(entry(&id)["edit"] == n && entry(&id)["w"] == 120 && entry(&id)["h"] == 120);
    let named = format!("{id}.{n}");
    assert_eq!(ask(serde_json::json!({ "do": "deep", "id": id, "edit": n })).unwrap(), serde_json::json!({ "width": 120, "height": 120 }));
    for (kind, name) in [("g", &named), ("g2", &named), ("g", &id), ("v/160x100", &named), ("v/160x100", &id), ("d/0/0-0", &named)] {
        let i = image::load_from_memory(&pic(kind, name).unwrap().0).unwrap().into_rgb8();
        assert_eq!(i.width(), i.height(), "{kind} of {name} is not cropped");
        assert!(i.pixels().all(|p| p.0.iter().max().unwrap() - p.0.iter().min().unwrap() < 8), "{kind} of {name} has its colours");
    }
    assert_ne!(plain("gs"), taken[3], "a sheet shows it as taken");
    assert!(plain("s") == taken[2] && pic("d/0/0-0", &id).is_err(), "the last asked for is the one held");
    assert_eq!(ask(serde_json::json!({ "do": "deep", "id": id })).unwrap()["width"], 320, "the editor's");
    assert_eq!(plain("d/0/0-0"), taken[4]);
    for bad in [format!("{id}."), format!("{id}.x"), format!("{id}.1.2")] { assert!(pic("g", &bad).is_err(), "{bad}"); }
    // Download gives it so too, and the original only when asked for by name
    let down = |v: serde_json::Value| laptop.photos_download(&v).unwrap();
    let (name, bytes) = down(serde_json::json!({ "id": id }));
    let i = image::load_from_memory(&bytes).unwrap().into_rgb8();
    assert!(name.ends_with("-edited.jpg") && i.dimensions() == (120, 120), "{name} {:?}", i.dimensions());
    assert!(i.pixels().all(|p| p.0.iter().max().unwrap() - p.0.iter().min().unwrap() < 8), "saved with its colours");
    // it says when the photo was taken, so it sorts beside the original
    assert_eq!(commonty_photos_core::exif::read(&bytes).taken, entry(&id)["taken"].as_i64());
    for (what, name) in [("edited", &name), ("original", &laptop.photos_original(&serde_json::json!({ "id": id })).unwrap().0)] {
        assert_eq!(&laptop.photos_download_name(&serde_json::json!({ "id": id, "what": what })).unwrap(), name);
    }
    assert_eq!(down(serde_json::json!({ "id": id, "what": "edited" })).1, bytes);
    // and its caption, place and camera, as the original has them
    let library = crate::photos::library_of(&laptop).unwrap();
    let mut item = library.read().get(&commonty_photos_core::fingerprint::parse(&id).unwrap(), false).unwrap().clone();
    (item.caption, item.camera) = (Some("Low tide".into()), Some("Nikon Z 50".into()));
    item.place = Some(commonty_photos_core::library::Place { lat: 42.36, lon: -71.06 });
    let own = crate::photos::edited_file(&laptop, &item, &laptop.photos_original(&serde_json::json!({ "id": id })).unwrap().1, item.edits.as_ref().unwrap()).unwrap();
    let said = commonty_photos_core::exif::read(&own);
    assert!(said.camera == item.camera && (said.lat.unwrap() - 42.36).abs() < 1e-6 && (said.lon.unwrap() + 71.06).abs() < 1e-6, "{said:?}");
    assert!(own.windows(8).any(|w| w == b"Low tide"));
    let original = laptop.photos_original(&serde_json::json!({ "id": id })).unwrap();
    assert!(down(serde_json::json!({ "id": id, "what": "original" })) == original && original.1 != bytes);
    // edits that cannot be read now: said, never the original in their place
    use commonty_photos_store::Blobs as _;
    let (store, record) = (crate::photos::Store(&laptop), format!("photos/marks/{id}"));
    let kept = store.get(&record).unwrap();
    store.put(&record, b"not a record").unwrap();
    assert!(laptop.photos_download(&serde_json::json!({ "id": id })).is_err());
    assert!(down(serde_json::json!({ "id": id, "what": "original" })) == original);
    store.put(&record, &kept).unwrap();
    // taken off again, all is as taken
    assert!(ask(serde_json::json!({ "do": "edit", "id": id, "recipe": null, "over": square })).unwrap()["edit"].is_null());
    assert!([plain("g"), plain("v/160x100"), plain("s"), plain("gs")] == taken[..4] && entry(&id)["edit"].is_null());
    assert!(down(serde_json::json!({ "id": id })) == original, "one without edits is its original");
    // an older version left the filter out of the entry (0.14 does, whatever it
    // writes it for): it shows all the same, by the record beside it
    let mono = serde_json::json!({ "tools": { "saturation": { "v": 1, "amount": -100 } } });
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": mono })).unwrap();
    let at = format!("photos/e/{id}");
    let mut poorer: serde_json::Value = serde_json::from_slice(&store.get(&at).unwrap()).unwrap();
    poorer["edits"].as_object_mut().unwrap().remove("tools");
    poorer["changed"] = (poorer["changed"].as_i64().unwrap() + 1).into();
    store.put(&at, &serde_json::to_vec(&poorer).unwrap()).unwrap();
    crate::photos::read_again(&laptop);
    let named = format!("{id}.{}", entry(&id)["edit"]);
    for kind in ["g", "v/160x100"] {
        let i = image::load_from_memory(&pic(kind, &named).unwrap().0).unwrap().into_rgb8();
        assert!(i.pixels().all(|p| p.0.iter().max().unwrap() - p.0.iter().min().unwrap() < 8), "{kind} is without its filter");
    }
    assert!(ask(serde_json::json!({ "do": "edits", "id": id })).unwrap()["edits"]["tools"]["saturation"]["amount"] == -100);
    ask(serde_json::json!({ "do": "edit", "id": id, "recipe": null, "over": mono })).unwrap();
    assert!(entry(&id)["edit"].is_null());
    a_program_edits(&laptop, &id, &entry);
    a_program_selects(&laptop, &id, &secret);
    // the editor's photo through its tools, drawn here as the export is: the
    // last one asked for, by its number, until the editor is left
    let brighter = serde_json::json!({ "tools": { "exposure": { "v": 1, "amount": 1 } } });
    let look = |r: &serde_json::Value| ask(serde_json::json!({ "do": "look", "id": id, "recipe": r })).unwrap()["n"].as_u64().unwrap();
    let first = look(&serde_json::json!({}));
    let n = look(&brighter);
    assert!(pic(&format!("l/{first}"), &id).is_err() && pic(&format!("l/{n}"), &secret).is_err(), "only the last one, and this photo's");
    let (drawn, kind, keep) = pic(&format!("l/{n}"), &id).unwrap();
    assert!(drawn.starts_with(b"BM") && kind == "image/bmp" && !keep);
    for bad in [serde_json::json!({ "tools": { "exposure": { "v": 1, "amount": 99 } } }), serde_json::json!({ "turns": 9 })] {
        assert!(ask(serde_json::json!({ "do": "look", "id": id, "recipe": bad })).is_err(), "{bad}");
    }
    laptop.photos_close_hidden().unwrap();
    assert!(pic(&format!("l/{n}"), &id).is_err(), "let go with Hidden");
    let n = look(&brighter);
    ask(serde_json::json!({ "do": "deepDone", "id": id })).unwrap();
    assert!(pic(&format!("l/{n}"), &id).is_err(), "let go with the editor");
    assert_eq!(ask(serde_json::json!({ "do": "deep", "id": id })).unwrap()["width"], 320);
    // another photo's leaving does not let this one go; its own does
    ask(serde_json::json!({ "do": "deepDone", "id": secret })).unwrap();
    assert!(pic("d/0/0-0", &id).is_ok());
    ask(serde_json::json!({ "do": "deepDone", "id": id })).unwrap();
    assert!(pic("d/0/0-0", &id).is_err());
    // the window cannot name a file to read
    assert!(ask(serde_json::json!({ "do": "add", "paths": ["/etc/passwd"] })).is_err());

    // a sync holding the client (2026-12-10: it uploaded a 21 GB import
    // inside one sync and Photos stayed blank throughout): Photos opens,
    // for the first time since the unlock too, and shows from this
    // device's copies without waiting for it
    // as at a restart: locked, unlocked, Photos not opened yet
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::photos::close_library(&laptop);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let o = ask(serde_json::json!({ "do": "open", "view": "timeline" })).unwrap();
        let token = o["token"].as_str().unwrap().to_string();
        assert_eq!(o["summary"][0]["count"], 2);
        assert!(laptop.photo_bytes(&format!("/{token}/g/{id}")).is_ok());
    });
    assert!(took < std::time::Duration::from_millis(100), "Photos took {took:?} behind a sync ({wall:?} by the wall clock)");
    let token = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let pic = |size: &str, i: &str| laptop.photo_bytes(&format!("/{token}/{size}/{i}"));

    // Trash and back, with a sync holding the storage: kept
    // at once, refused nowhere, waiting for nothing
    with_a_sync_out(&laptop, || {
        for v in [
            serde_json::json!({ "do": "trash", "id": id }),
            serde_json::json!({ "do": "restore", "id": id }),
        ] { ask(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}")); }
    });

    // how long Trash keeps photos is read back as it was set
    let kept = || ask(serde_json::json!({ "do": "trashKept" })).unwrap()["days"].as_u64();
    assert_eq!(kept(), Some(30));
    ask(serde_json::json!({ "do": "trashDays", "days": 90 })).unwrap();
    assert_eq!(kept(), Some(90));

    // Hidden: with it closed, every action is walked and nothing of the
    // hidden photo leaks: no id, no count, no byte
    ask(serde_json::json!({ "do": "albumNew", "album": "a".repeat(32), "name": "Both" })).unwrap();
    ask(serde_json::json!({ "do": "albumAdd", "album": "a".repeat(32), "ids": [id, secret] })).unwrap();
    // searched by album, day and name; its months are those it found, and one
    // hidden since is not in them
    let search = |typed: &str| ask(serde_json::json!({ "do": "open", "view": format!("search/{typed}") })).unwrap();
    let both = search("both");
    let month = both["summary"][0]["month"].clone();
    assert!(both["summary"] == serde_json::json!([{ "month": 202311, "count": 2, "days": [[14, 2]] }]) && both["first"]["entries"][0]["id"] == secret.as_str(), "{both}");
    assert_eq!(search("bo")["suggest"], serde_json::json!([{ "what": "album", "name": "Both", "search": "Both", "count": 2 }]));
    assert_eq!(search("november 14 beach")["first"]["entries"][0]["id"], id.as_str());
    assert_eq!(search("nothing like it")["summary"], serde_json::json!([]));
    search("both");
    ask(serde_json::json!({ "do": "hide", "id": secret, "on": true })).unwrap();
    let leaks = |v: &serde_json::Value| v.to_string().contains(&secret);
    let left = ask(serde_json::json!({ "do": "month", "view": "search/both", "month": month })).unwrap();
    assert!(!leaks(&left) && left.as_array().unwrap().len() == 1, "{left}");
    for typed in ["both", "secret", "november", "2023"] { assert!(!leaks(&search(typed)), "{typed}"); }
    for view in ["timeline", "favourites", "trash"] {
        let s = ask(serde_json::json!({ "do": "summary", "view": view })).unwrap();
        assert!(!leaks(&s));
        for m in s.as_array().unwrap() {
            assert!(!leaks(&ask(serde_json::json!({ "do": "month", "view": view, "month": m["month"] })).unwrap()));
        }
    }
    assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 1);
    assert!(ask(serde_json::json!({ "do": "summary", "view": "hidden" })).unwrap().as_array().unwrap().is_empty());
    let albums = ask(serde_json::json!({ "do": "albums" })).unwrap();
    assert!(!leaks(&albums) && albums[0]["count"] == 1);
    for action in ["deep", "shot", "pixels", "details", "edits", "draft", "favourite", "hide", "trash", "restore", "caption"] {
        assert!(ask(serde_json::json!({ "do": action, "id": secret, "on": false, "text": "x" })).is_err(), "{action}");
    }
    assert!(ask(serde_json::json!({ "do": "edit", "id": secret, "recipe": null })).is_err());
    assert!(ask(serde_json::json!({ "do": "albumRemove", "album": "a".repeat(32), "ids": [secret] })).is_err());
    assert!(ask(serde_json::json!({ "do": "albumAdd", "album": "a".repeat(32), "ids": [secret] })).is_err());
    for size in ["g", "g2", "gs", "s", "v/160x100"] { assert!(pic(size, &secret).is_err()); }
    assert!(pic("gs", &format!("{id}-{secret}")).is_err(), "a sheet with a hidden photo among others");
    // asked ahead while closed, it is never made for later
    ask(serde_json::json!({ "do": "ahead", "ids": [secret], "fit": "160x100" })).unwrap();
    // open: there, never kept by the window's cache; Empty Trash with it in
    // Trash asks for Hidden too
    assert!(laptop.photos_open_hidden(&Some(Zeroizing::new("000000".into()))).is_err());
    laptop.photos_open_hidden(&pin()).unwrap();
    let (_, _, keep) = pic("s", &secret).unwrap();
    assert!(!keep, "a hidden picture is no-store");
    let (_, _, keep) = pic("v/160x100", &secret).unwrap();
    assert!(!keep, "a hidden fitted picture is no-store");
    // every name it keeps is one it declares (names.rs): Files shows none
    for l in laptop.with_client(|c| Ok(c.list())).unwrap().into_iter().filter(|l| l.path.starts_with("photos/")) {
        assert_eq!(commonty_app_core::names::keeper(&l.path), Some("photos"), "{}", l.path);
    }
    assert!(laptop.personal_things().unwrap().is_empty());
    // a hidden photo zoomed into is let go as Hidden closes
    // a program never, though Hidden is open; nor one in Trash, further down
    let program_selects = || a_program_asks(&laptop, &serde_json::json!({ "do": "photos.select", "id": secret, "point": { "x": 0.5, "y": 0.5 } }), &commonty_agent::proto::Grant::all());
    assert!(program_selects().unwrap_err().contains("no such photo"));
    // the window may while Hidden is open, and what it selected goes as Hidden closes
    let on_hidden = |selection: Option<&str>| ask(serde_json::json!({ "do": "select", "id": secret, "selection": selection, "ask": { "invert": true } }));
    let made = on_hidden(None).unwrap()["selection"].as_str().unwrap().to_string();
    assert!(on_hidden(Some(&made)).is_ok());
    // it is no background for a program, though Hidden is open, and its cut-out is no photo outside Hidden
    let (may, half) = (commonty_agent::proto::Grant { write: false, edit: true, albums: None, people: false }, serde_json::json!({ "outline": [{ "x": 0.1, "y": 0.1 }, { "x": 0.4, "y": 0.1 }, { "x": 0.4, "y": 0.4 }] }));
    let mut asked = serde_json::json!({ "do": "photos.select", "id": id });
    asked["outline"] = half["outline"].clone();
    let name = a_program_asks(&laptop, &asked, &may).unwrap().0["selection"].clone();
    let behind = |photo: &str| a_program_asks(&laptop, &serde_json::json!({ "do": "photos.edit", "id": id, "preview": true, "background": { "selection": name, "photo": photo } }), &may);
    assert!(behind(&id).is_ok() && behind(&secret).unwrap_err().contains("no such photo"));
    // nor for the editor of a photo that is not hidden
    let mine = ask(serde_json::json!({ "do": "select", "id": id, "ask": half })).unwrap()["selection"].clone();
    let window_behind = |photo: &str| ask(serde_json::json!({ "do": "asked", "id": id, "recipe": null, "tools": { "background": { "selection": mine, "photo": photo } } }));
    assert!(window_behind(&id).unwrap()["recipe"]["tools"]["background"]["photo"].is_string() && window_behind(&secret).unwrap_err().contains("no such photo"));
    assert!(ask(serde_json::json!({ "do": "selectCut", "id": secret, "selection": made })).unwrap_err().contains("Hidden"));
    laptop.photos_close_hidden().unwrap();
    assert!(on_hidden(Some(&made)).is_err());
    laptop.photos_open_hidden(&pin()).unwrap();
    assert!(on_hidden(Some(&made)).unwrap_err().contains("no such selection"));
    let program_edits = || a_program_asks(&laptop, &serde_json::json!({ "do": "photos.edit", "id": secret, "preview": true, "adjust": { "exposure": 1 } }), &commonty_agent::proto::Grant::all());
    assert!(ask(serde_json::json!({ "do": "details", "id": secret })).is_ok() && program_edits().unwrap_err().contains("no such photo"));
    // the window's Filters do see it, but take no other photo's colours from it
    let filters = |id: &str, more: serde_json::Value| { let mut v = serde_json::json!({ "do": "filters", "id": id, "recipe": {} }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); ask(v) };
    let sheet = filters(&secret, serde_json::json!({ "side": 40 })).unwrap();
    assert!(!sheet["sheet"].as_str().unwrap().is_empty() && sheet["looks"].as_array().unwrap().len() == 20);
    assert!(filters(&secret, serde_json::json!({ "ask": { "match": { "id": id } } })).unwrap()["recipe"]["tools"]["look"]["name"] == "Match");
    assert_eq!(filters(&id, serde_json::json!({ "ask": { "match": { "id": secret } } })).unwrap()["refused"], "no such photo");
    assert!(filters(&id, serde_json::json!({ "ask": { "crop": null } })).is_err(), "looks and matches alone");
    // nor is another photo given its colours by a program, or a look made of its edit
    for v in [serde_json::json!({ "do": "photos.edit", "id": id, "preview": true, "match": { "id": secret } }), serde_json::json!({ "do": "photos.looks", "change": { "make": { "name": "Its", "photo": secret } } })] {
        assert!(a_program_asks(&laptop, &v, &commonty_agent::proto::Grant::all()).unwrap_err().contains("no such photo"), "{v}");
    }
    ask(serde_json::json!({ "do": "deep", "id": secret })).unwrap();
    assert!(pic("d/0/0-0", &secret).is_ok());
    assert!(crop(&secret, serde_json::json!({ "auto": "straighten" })).is_ok());
    laptop.photos_close_hidden().unwrap();
    assert!(crop(&secret, serde_json::json!({ "auto": "straighten" })).is_err(), "Hidden is closed");
    for v in [serde_json::json!({ "side": 40 }), serde_json::json!({ "open": true }), serde_json::json!({ "ask": { "look": { "name": "Film" } } })] { assert!(filters(&secret, v).is_err()); }
    assert!(pic("d/0/0-0", &secret).is_err());
    laptop.photos_open_hidden(&pin()).unwrap();
    assert!(pic("d/0/0-0", &secret).is_err(), "nothing of it was kept");
    ask(serde_json::json!({ "do": "trash", "id": secret })).unwrap();
    assert!(program_edits().is_err());
    // in Trash it shows in Hidden's own Trash, only while Hidden is open, and
    // comes back from there
    let bin = || ask(serde_json::json!({ "do": "open", "view": "hiddenTrash" })).unwrap();
    assert!(leaks(&bin()));
    laptop.photos_close_hidden().unwrap();
    assert!(!leaks(&bin()));
    laptop.photos_open_hidden(&pin()).unwrap();
    ask(serde_json::json!({ "do": "restore", "id": secret })).unwrap();
    assert!(!leaks(&bin()) && leaks(&ask(serde_json::json!({ "do": "open", "view": "hidden" })).unwrap()));
    ask(serde_json::json!({ "do": "trash", "id": secret })).unwrap();
    ask(serde_json::json!({ "do": "deep", "id": id })).unwrap();
    // the grid's glances: a view's, never Hidden's though it is open
    assert!(pic("gl", "timeline").is_ok_and(|(b, _, keep)| b.len() > 4 && !keep));
    assert!(pic("gl", "hidden").is_err() && pic("gl", "all").is_err());
    laptop.lock(Why::Asked);
    assert!(ask(serde_json::json!({ "do": "summary" })).is_err());
    assert!(pic("gl", "timeline").is_err());
    assert!(pic("d/0/0-0", &id).is_err());
    assert!(pic("g", &id).is_err());
    assert!(pic("v/160x100", &id).is_err());
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    assert_eq!(ask(serde_json::json!({ "do": "emptyTrash" })).unwrap()["gone"], 0, "Hidden closed: the hidden photo stays");
    let fresh = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    assert_ne!(fresh, token, "a lock changes every picture's address");
    assert!(ask(serde_json::json!({ "do": "details", "id": secret })).is_err());
    // Photos' keys kept from the unlock (never the device key) go at a lock,
    // and reads with them
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    laptop.lock(Why::Asked);
    assert!(!crate::photos::keys_kept(&laptop), "the keys outlived the lock");
    assert!(ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_err());
    crate::photos::close_library(&laptop);
    assert!(ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_err(), "nothing opens Photos while locked");
}

// An older version's library, upgraded (2026-12-11: Photos went blank on
// David's laptop): a library made before the device kept no copy (every
// pack, screen and half kept here whole), its import interrupted with its
// bundles only in this device's storage cache (no boxes took them), then
// part of that copy gone as the version that trimmed it left it. The new
// version opens, while a sync holds the client, and draws every tile at
// once, from the storage cache, with no client; it deletes nothing before
// it has opened (going back finds what was left), and after, nothing whose
// other copy is not Stored on the boxes, however small the cap
#[test]
fn photos_an_older_library_upgrades_without_waiting_or_losing_anything() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    // pictures that do not shrink, over six months
    let noisy = |seed: u32| {
        let mut s = seed.wrapping_mul(2_654_435_761) | 1;
        let img = image::RgbImage::from_fn(1600, 1200, |_, _| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; image::Rgb([s as u8, (s >> 8) as u8, (s >> 16) as u8]) });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).unwrap();
        out
    };
    let files: Vec<(String, Vec<u8>, i64)> = (0..8u32).map(|i| (format!("IMG_{i}.jpg"), noisy(i), 1_700_000_000 - i64::from(i) * 2_700_000)).collect();
    let added = laptop.photos_add(files).unwrap();
    let ids: Vec<String> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 8);
    // the older version's copy: every picture kept here whole (it kept each
    // pack and screen picture it wrote or read)
    let token = laptop.photos(&serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    for id in &ids { laptop.photo_bytes(&format!("/{token}/s/{id}")).unwrap(); }
    // what a read keeps is written behind it
    crate::photos::library_of(&laptop).unwrap().read().flush_kept();
    // "Keep recently viewed" now far below what the older version kept
    laptop.set_setting("cacheMb", &serde_json::json!(1)).unwrap();
    let cache = laptop.dir.join("photos/cache");
    let names = || -> std::collections::BTreeSet<String> { std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() };
    let size = || -> u64 { std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum() };
    assert!(names().iter().filter(|n| n.starts_with("photos_s_")).count() == 8 && size() > 2 << 20, "the older version's whole copy: {:?}", names());
    // as the trimming version left it: the grid's packs gone from here
    for n in names().iter().filter(|n| n.starts_with("photos_p_")) { std::fs::remove_file(cache.join(n)).unwrap(); }
    let left = names();

    // a restart: locked, unlocked, Photos not opened yet
    crate::photos::close_library(&laptop);
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::photos::close_library(&laptop);
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let o = ask(serde_json::json!({ "do": "open", "view": "timeline", "dpr": 2 })).unwrap();
        let token = o["token"].as_str().unwrap().to_string();
        let total: u64 = o["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum();
        assert_eq!(total, 8);
        for id in &ids {
            for size in ["g", "g2"] {
                let (bytes, kind, _) = laptop.photo_bytes(&format!("/{token}/{size}/{id}")).unwrap();
                assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg", "{size} {id}");
            }
        }
    });
    assert!(took < std::time::Duration::from_millis(100), "Photos took {took:?} behind a sync ({wall:?} by the wall clock)");
    // opened: settled, yet nothing went, for nothing here is on the boxes
    let now = names();
    for n in &left { assert!(now.contains(n), "{n} was deleted, with no other copy on the boxes"); }
    // and a lock and unlock later, still all there
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    crate::photos::close_library(&laptop);
    for _ in 0..50 { if ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_ok() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
    let now = names();
    for n in &left { assert!(now.contains(n), "{n} was deleted after a restart"); }

    // plans hold keys: a lock during a slow renew keeps none from coming
    // back after it, and nothing reads by a plan while locked
    let pack = laptop.with_client(|c| Ok(c.list().into_iter().find(|l| l.name.starts_with("photos/p/")).unwrap().name)).unwrap();
    assert!(commonty_app_device::plans::read(&laptop, &pack, 0, 16).is_ok());
    assert!(commonty_app_device::plans::count(&laptop.dir) > 0);
    let epoch = laptop.session().unwrap();
    let fresh = laptop.with_client(|c| Ok(c.plans(commonty_app_device::plans::PREFIXES))).unwrap();
    laptop.lock(Why::Asked);
    assert_eq!(commonty_app_device::plans::count(&laptop.dir), 0, "the lock took every plan");
    commonty_app_device::plans::keep(&laptop, epoch, fresh);
    assert_eq!(commonty_app_device::plans::count(&laptop.dir), 0, "a renew that began before the lock kept its plans");
    assert!(commonty_app_device::plans::read(&laptop, &pack, 0, 16).is_err(), "read while locked");
}

// Photos' videos from end to end on a device (David 2026-12-14): a silent
// video made by ffmpeg, its file copied long after it was made, added; it
// shows under the month its own header says, and the mending pass gives
// it a grid picture of its own, made by ffmpeg in its sandbox. On Linux,
// where the checks have ffmpeg
#[cfg(target_os = "linux")]
#[test]
fn photos_videos_show_when_made_and_get_a_picture_of_their_own() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [6; 32]).with_pin("1357")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    let clip = w.tmp.path().join("clip.mp4");
    let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25",
            "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-metadata", "creation_time=2019-06-08T13:20:00Z"]).arg(&clip).status()
        .expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
    assert!(made.success());
    // copied to a backup in September 2024
    let added = laptop.photos_add(vec![("clip.mp4".into(), std::fs::read(&clip).unwrap(), 1_727_200_800)]).unwrap();
    let id = added[0]["id"].as_str().unwrap().to_string();
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let open = ask(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!(open["summary"][0]["month"], 201906, "{open}");
    assert_eq!(open["first"]["entries"][0]["tile"], false);
    // the unlock's own pass may be under way (hooks.rs, after_unlock): this
    // one runs once it has ended, so the frames below are this call's
    let began = std::time::Instant::now();
    while crate::photos_mend::mending_now(&laptop.dir) {
        assert!(began.elapsed() < std::time::Duration::from_secs(120), "the unlock's mending never ended");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    laptop.photos_mend();
    let open = ask(serde_json::json!({ "do": "open" })).unwrap();
    let token = open["token"].as_str().unwrap().to_string();
    // ffmpeg only ever runs contained: where this computer cannot contain it
    // (Ubuntu 24.04's runners refuse bubblewrap its namespaces), no frame is
    // made, the marked tile stays, and the entry is not tried again here
    let contained = commonty_storage_ffmpeg::sandbox::command("ffmpeg", &["-version".to_string()]).is_ok_and(|mut c| {
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    });
    if contained {
        assert_eq!(open["first"]["entries"][0]["tile"], true, "a picture of its own");
        let (bytes, kind, _) = laptop.photo_bytes(&format!("/{token}/g/{id}")).unwrap();
        assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg");
    } else {
        assert_eq!(open["first"]["entries"][0]["tile"], false, "no frame made outside the sandbox");
        let tried = std::fs::read_to_string(laptop.dir.join("photos").join("frames-tried")).unwrap();
        assert!(tried.lines().any(|l| l == id), "noted as tried here: {tried}");
    }
    // still a video, still playing from its own bytes
    assert_eq!(open["first"]["entries"][0]["media"], 1);
    assert!(laptop.video_bytes(&format!("/{token}/m/{id}"), 0, 64).is_ok());
}

// Movies from end to end on a device (David 2026-12-14): a small silent
// video made by ffmpeg, picked as Import picks it, added, listed on Movies'
// home, and played as the window plays it, by ranges from the `photo:`
// scheme, every byte the file's own. On Linux, where the checks have ffmpeg
// Importing: the old system's Ente files with its records, with the master
// key's albums, captions and places, and a Takeout folder; a wrong key
// stops the import before anything is stored
#[test]
fn photos_import_ente_with_its_key_and_takeout() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    let ask = |v: serde_json::Value| laptop.photos(&v).unwrap();
    ask(serde_json::json!({ "do": "session" }));
    // the old system's files: a photo matched by its bytes, a video by its id
    let src = tempfile::tempdir().unwrap();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/photos/import/tests");
    std::fs::create_dir_all(src.path().join("rescued")).unwrap();
    std::fs::write(src.path().join("rescued/DSC_1.JPG"), b"photo one").unwrap();
    std::fs::write(src.path().join("rescued/5002-clip.mp4"), b"video two").unwrap();
    laptop.photos_import_picked("folders", vec![src.path().join("rescued")]);
    laptop.photos_import_picked("records", vec![fixtures.join("ente-results.jsonl")]);
    laptop.photos_import_picked("dump", vec![fixtures.join("ente-dump.sql")]);
    let key = |k: [u8; 32]| Some(Zeroizing::new(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, k)));
    assert!(laptop.photos_import_plan("ente", key([8; 32])).unwrap_err().contains("master key"));
    let found = laptop.photos_import_plan("ente", key([9; 32])).unwrap();
    laptop.photos_import_run(found);
    let st = laptop.photos_import_state();
    assert_eq!((st["running"].as_bool(), st["total"].as_u64(), st["done"].as_u64()), (Some(false), Some(2), Some(2)), "{st}");
    let albums = ask(serde_json::json!({ "do": "albums" }));
    assert_eq!((albums[0]["name"].as_str(), albums[0]["count"].as_u64()), (Some("Birthday 90"), Some(2)));
    let months = ask(serde_json::json!({ "do": "summary" }));
    let all: Vec<serde_json::Value> = months.as_array().unwrap().iter()
        .flat_map(|m| ask(serde_json::json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone()).collect();
    let details: Vec<serde_json::Value> = all.iter().map(|e| ask(serde_json::json!({ "do": "details", "id": e["id"] }))).collect();
    let photo = details.iter().find(|d| d["name"] == "IMG_0001.JPG").unwrap();
    assert_eq!((photo["taken"].as_i64(), photo["caption"].as_str(), photo["favourite"].as_bool()), (Some(1_665_117_712), Some("The long walk\twith a tab"), Some(true)));
    assert_eq!((photo["place"]["lat"].as_f64(), photo["place"]["lon"].as_f64()), (Some(10.5), Some(20.25)));
    assert!(details.iter().any(|d| d["name"] == "clip.mp4" && d["taken"] == 1_600_000_000));
    // Takeout: the sidecar's date and description, the album folder
    let t = src.path().join("Takeout");
    std::fs::create_dir_all(t.join("Trip")).unwrap();
    std::fs::write(t.join("Trip/IMG_9.PNG"), b"nine").unwrap();
    std::fs::write(t.join("Trip/IMG_9.PNG.json"), br#"{"photoTakenTime":{"timestamp":"1500000000"},"description":"a day"}"#).unwrap();
    std::fs::write(t.join("Trip/metadata.json"), br#"{"title":"Summer trip"}"#).unwrap();
    // a camera's raw file beside its JPEG: its own grid picture, from the
    // JPEG it carries, dated by its own EXIF
    let preview = commonty_photos_render::sample(640, 480, 40);
    std::fs::write(t.join("Trip/DSC_6052.NEF"), commonty_photos_core::raw::sample(&preview, 1, "2024:09:29 21:41:45")).unwrap();
    laptop.photos_import_picked("takeout", vec![t]);
    let found = laptop.photos_import_plan("takeout", None).unwrap();
    laptop.photos_import_run(found);
    let albums = ask(serde_json::json!({ "do": "albums" }));
    assert!(albums.as_array().unwrap().iter().any(|a| a["name"] == "Summer trip" && a["count"] == 2));
    let when = commonty_photos_core::exif::parse_local("2024:09:29 21:41:45").unwrap();
    let month = ask(serde_json::json!({ "do": "month", "month": 202409 }));
    let nef = month.as_array().unwrap().iter().find(|e| e["taken"] == when).expect("the raw file under its own month");
    assert_eq!((nef["media"].as_u64(), nef["tile"].as_bool()), (Some(2), Some(true)), "{nef}");
    let token = ask(serde_json::json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    let (tile, _, _) = laptop.photo_bytes(&format!("/{token}/g/{}", nef["id"].as_str().unwrap())).unwrap();
    assert!(tile.starts_with(&[0xff, 0xd8]));
    // locked: nothing to plan
    laptop.lock(Why::Asked);
    assert!(laptop.photos_import_plan("takeout", None).is_err());
}

// An import cut off by a lock goes on after the unlock, and what came in
// before it is in its albums; a file already in the library joins the
// albums of a later import too
#[cfg(unix)]
#[test]
fn photos_an_import_cut_off_keeps_its_albums() {
    use commonty_photos_import::plan::Found;
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    d.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let src = tempfile::tempdir().unwrap();
    let found = |i: usize, album: &str| Found { path: src.path().join(format!("{i}.png")), name: format!("{i}.png"), modified: 1_600_000_000, from: "Takeout".into(), albums: vec![album.into()], ..Found::default() };
    for i in 0..8 { std::fs::write(src.path().join(format!("{i}.png")), format!("photo {i}")).unwrap(); }
    // the ninth is a pipe: the import waits in its read, eight brought in
    let pipe = src.path().join("8.png");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    std::thread::scope(|s| {
        s.spawn(|| d.photos_import_run((0..9).map(|i| found(i, "Trip")).collect()));
        // opened once the import reads it
        let mut open = std::fs::OpenOptions::new().write(true).open(&pipe).unwrap();
        assert_eq!(d.photos_import_state()["done"], 8);
        d.lock(Why::Asked);
        std::io::Write::write_all(&mut open, b"photo 8").unwrap();
    });
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    // a source that went meanwhile takes no album from what came in
    std::fs::remove_file(src.path().join("0.png")).unwrap();
    std::fs::remove_file(&pipe).unwrap();
    d.photos_resume();
    let st = d.photos_import_state();
    assert_eq!((st["running"].as_bool(), st["waiting"].as_u64(), st["failed"].as_u64()), (Some(false), Some(0), Some(1)), "only the pipe is not in: {st}");
    let count = |name: &str| d.photos(&serde_json::json!({ "do": "albums" })).unwrap().as_array().unwrap().iter().find(|a| a["name"] == name).map(|a| a["count"].clone());
    assert_eq!(count("Trip"), Some(8.into()));
    d.photos_import_run((1..4).map(|i| found(i, "Best")).collect());
    assert_eq!(count("Best"), Some(3.into()));
}

// A star, a caption and albums are kept at once while a sync has the
// client, show after the library is read again or opened anew, and are in
// storage after
#[test]
fn photos_marks_and_albums_wait_for_no_sync() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let ask = |v: serde_json::Value| d.photos(&v).unwrap();
    let added = d.photos_add((0..2).map(|i| (format!("{i}.png"), format!("photo {i}").into_bytes(), 1_600_000_000)).collect()).unwrap();
    let ids: Vec<&str> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    let (old, new) = ("a".repeat(32), "b".repeat(32));
    ask(serde_json::json!({ "do": "albumNew", "album": old, "name": "Old" }));
    let shows = |at: &str| {
        let one = ask(serde_json::json!({ "do": "details", "id": ids[0] }));
        assert_eq!((one["favourite"].as_bool(), one["caption"].as_str()), (Some(true), Some("the lake")), "{at}");
        let albums = ask(serde_json::json!({ "do": "albums" }));
        assert_eq!(albums.as_array().unwrap().iter().map(|a| (a["name"].as_str().unwrap(), a["count"].as_u64().unwrap())).collect::<Vec<_>>(), [("New", 2)], "{at}");
    };
    with_a_sync_out(&d, || {
        ask(serde_json::json!({ "do": "favourite", "id": ids[0], "on": true }));
        ask(serde_json::json!({ "do": "caption", "id": ids[0], "text": "the lake" }));
        ask(serde_json::json!({ "do": "albumNew", "album": new, "name": "New" }));
        ask(serde_json::json!({ "do": "albumAdd", "album": new, "ids": ids }));
        ask(serde_json::json!({ "do": "albumDelete", "album": old }));
        shows("changed");
        ask(serde_json::json!({ "do": "refresh" }));
        shows("read again");
        crate::photos::close_library(&d);
        shows("opened anew");
    });
    d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    ask(serde_json::json!({ "do": "refresh" }));
    shows("in storage");
    let stored = d.with_client(|c| Ok(c.list().into_iter().map(|l| l.path).filter(|n| n.starts_with("photos/a/")).count())).unwrap();
    assert_eq!(stored, 1);
}

// The release and this version changed photos and albums in turn in one folder
#[test]
fn photos_a_folder_two_versions_worked_in_has_every_change() {
    crate::register();
    commonty_app_device::testing::between(|d| {
        let ask = |v: serde_json::Value| d.photos(&v).unwrap();
        ask(serde_json::json!({ "do": "open", "view": "timeline" }));
        let mut all = vec![];
        for m in ask(serde_json::json!({ "do": "summary" })).as_array().unwrap() {
            for e in ask(serde_json::json!({ "do": "month", "month": m["month"] })).as_array().unwrap() {
                let one = ask(serde_json::json!({ "do": "details", "id": e["id"] }));
                all.push(format!("{} {} {}", one["name"], one["favourite"], one["caption"]));
            }
        }
        all.sort();
        assert_eq!(all, [r#""0.png" false "the lake""#, r#""1.png" true "back""#]);
        let mut albums: Vec<String> = ask(serde_json::json!({ "do": "albums" })).as_array().unwrap().iter().map(|a| format!("{} {}", a["name"], a["count"])).collect();
        albums.sort();
        assert_eq!(albums, [r#""Later" 0"#, r#""Trip" 2"#]);
    });
}

// Each kind of change, by an app that ends at every step; a star also while
// a sync has the storage
#[test]
fn photos_a_change_is_there_whichever_step_the_app_ends_at() {
    use commonty_app_device::device::Device;
    use commonty_app_device::testing::{ended_at_every_step, hold_client};
    crate::register();
    let (old, new) = ("a".repeat(32), "b".repeat(32));
    let ids = |d: &Device| {
        let mut all: Vec<String> = vec![];
        for view in ["timeline", "trash"] {
            d.photos(&serde_json::json!({ "do": "open", "view": view })).unwrap();
            for m in d.photos(&serde_json::json!({ "do": "summary" })).unwrap().as_array().unwrap() {
                for e in d.photos(&serde_json::json!({ "do": "month", "month": m["month"] })).unwrap().as_array().unwrap() {
                    all.push(format!("{view} {}", e["id"].as_str().unwrap()));
                }
            }
        }
        all.sort();
        all
    };
    let first = |d: &Device| ids(d).iter().find_map(|i| i.strip_prefix("timeline ").map(String::from)).unwrap();
    let shows = |d: &Device| {
        let all = ids(d);
        let details: Vec<String> = all.iter().map(|i| {
            let one = d.photos(&serde_json::json!({ "do": "details", "id": i.split_once(' ').unwrap().1 })).unwrap();
            format!("{} {}", one["favourite"], one["caption"])
        }).collect();
        let albums = d.photos(&serde_json::json!({ "do": "albums" })).unwrap();
        let albums: Vec<String> = albums.as_array().unwrap().iter().map(|a| format!("{} {}", a["name"], a["count"])).collect();
        format!("{all:?} {details:?} {albums:?}")
    };
    let before = |d: &Device| {
        d.photos_add((0..2).map(|i| (format!("{i}.png"), format!("photo {i}").into_bytes(), 1_600_000_000)).collect()).unwrap();
        d.photos(&serde_json::json!({ "do": "albumNew", "album": old, "name": "Old" })).unwrap();
    };
    let ask = |d: &Device, v: serde_json::Value| d.photos(&v).map(drop);
    type Step<'a> = &'a (dyn Fn(&Device) -> Result<(), String> + Sync);
    let star: Step = &|d| ask(d, serde_json::json!({ "do": "favourite", "id": first(d), "on": true }));
    let changes: [Step; 7] = [
        star,
        &|d| { let id = first(d); let _sync = hold_client(d); ask(d, serde_json::json!({ "do": "favourite", "id": id, "on": true })) },
        &|d| ask(d, serde_json::json!({ "do": "caption", "id": first(d), "text": "the lake" })),
        &|d| ask(d, serde_json::json!({ "do": "trash", "id": first(d), "on": true })),
        &|d| ask(d, serde_json::json!({ "do": "albumNew", "album": new, "name": "New" })),
        &|d| ask(d, serde_json::json!({ "do": "albumAdd", "album": old, "ids": [first(d)] })),
        &|d| ask(d, serde_json::json!({ "do": "albumDelete", "album": old })),
    ];
    for change in changes {
        ended_at_every_step(&before, change, &shows);
    }
}

// Backup from this computer: new photos in a watched folder go up once; a
// touched file with the same bytes is not sent again; a changed one is; a
// file still being written waits; a deleted one stays in Photos
#[test]
fn photos_backup_sends_new_files_once_and_one_way() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    let ask = |v: serde_json::Value| laptop.photos(&v).unwrap();
    ask(serde_json::json!({ "do": "session" }));
    let count = || ask(serde_json::json!({ "do": "summary" })).as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
    let cam = tempfile::tempdir().unwrap();
    std::fs::write(cam.path().join("IMG_1.JPG"), b"one").unwrap();
    std::fs::write(cam.path().join("notes.txt"), b"not a photo").unwrap();
    laptop.photos_backup_add(vec![cam.path().to_path_buf()]).unwrap();
    let later = commonty_app_device::device::now() as i64 + 3600;
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 1);
    assert_eq!(laptop.photos_backup_view().unwrap()["lastSent"], 1);
    // nothing new: nothing sent; touched, same bytes: not sent again
    laptop.photos_backup_pass(later);
    let f = std::fs::File::options().write(true).open(cam.path().join("IMG_1.JPG")).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200)).unwrap();
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 1);
    // changed, and a new one: both go up; one still being written waits
    std::fs::write(cam.path().join("IMG_1.JPG"), b"one, edited").unwrap();
    std::fs::write(cam.path().join("IMG_2.JPG"), b"two").unwrap();
    laptop.photos_backup_pass(commonty_app_device::device::now() as i64 + 10);
    assert_eq!(count(), 1, "files changed a moment ago wait");
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 3);
    // one way: deleting here deletes nothing there
    std::fs::remove_file(cam.path().join("IMG_2.JPG")).unwrap();
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 3);
    assert_eq!(laptop.photos_backup_remove(0).unwrap()["folders"].as_array().unwrap().len(), 0);
}

pub(crate) type Told = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
// A phone with a gallery (photos_phone.rs), and what it says of itself
pub(crate) struct APhone { pub(crate) dir: tempfile::TempDir, pub(crate) listed: std::sync::Mutex<Vec<crate::photos_phone::Listed>>, pub(crate) now: std::sync::Mutex<crate::photos_phone::Now>, pub(crate) lists: std::sync::atomic::AtomicUsize,
    // told of the next file opened, which waits for an answer
    pub(crate) opened: Arc<std::sync::Mutex<Option<Told>>> }
impl APhone {
    pub(crate) fn has(&self, folder: &str, name: &str, bytes: &[u8]) {
        std::fs::write(self.dir.path().join(name), bytes).unwrap();
        let one = crate::photos_phone::Listed { folder: folder.into(), name: name.into(), uri: name.into(), size: Some(bytes.len() as u64), modified: 1_700_000_000 };
        let mut l = self.listed.lock().unwrap();
        l.retain(|o| o.uri != name);
        l.insert(0, one);
        self.now.lock().unwrap().mark.push('.');
    }
    pub(crate) fn says(&self, f: impl FnOnce(&mut crate::photos_phone::Now)) { f(&mut self.now.lock().unwrap()); }
}
impl crate::photos_phone::Phone for APhone {
    fn keys(&self) -> Option<&dyn crate::photos_locked::Keys> { Some(&crate::e2e_locked::Key) }
    fn now(&self) -> Result<crate::photos_phone::Now, String> { Ok(self.now.lock().unwrap().clone()) }
    fn list(&self) -> Result<Vec<crate::photos_phone::Listed>, String> {
        self.lists.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.listed.lock().unwrap().clone())
    }
    fn open(&self, uri: &str) -> crate::photos_phone::Picking {
        let p = self.dir.path().join(uri);
        let opened = self.opened.clone();
        Arc::new(move || {
            if let Some((tell, wait)) = opened.lock().unwrap().take() { tell.send(()).unwrap(); wait.recv().unwrap(); }
            std::fs::File::open(&p)
        })
    }
}

#[test]
fn a_phones_new_photos_go_up_by_themselves_as_the_person_set_it() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("phone");
    d.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();
    d.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let names = || {
        let months = d.photos(&serde_json::json!({ "do": "summary" })).unwrap();
        months.as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>()
    };
    let phone = APhone { dir: tempfile::tempdir().unwrap(), listed: Default::default(), now: Default::default(), lists: Default::default(), opened: Default::default() };
    phone.says(|n| *n = crate::photos_phone::Now { allowed: "none".into(), unmetered: true, charging: false, mark: "1".into(), whole: false });
    phone.has("DCIM/Camera", "one.jpg", b"one");
    phone.has("Pictures/Screenshots", "shot.png", b"a screen");
    let now = commonty_app_device::device::now() as i64;
    let set = |v: serde_json::Value| d.phone_backup_set(&phone, &v).unwrap();
    // off, and not allowed: nothing of the gallery is read, nothing goes up
    d.phone_backup_pass(&phone, now);
    set(serde_json::json!({ "on": true }));
    d.phone_backup_pass(&phone, now);
    assert_eq!((names(), phone.lists.load(std::sync::atomic::Ordering::SeqCst)), (0, 0));
    // allowed: the camera's, not the screenshots. The page that asked says at
    // once that a pass is due, and once only
    assert_eq!(d.phone_backup_view(&phone).unwrap()["anew"], false);
    phone.says(|n| n.allowed = "all".into());
    assert_eq!(d.phone_backup_view(&phone).unwrap()["anew"], true);
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 1);
    let v = d.phone_backup_view(&phone).unwrap();
    assert_eq!(v["anew"], false);
    assert_eq!((&v["total"], &v["there"], &v["waits"]), (&1.into(), &1.into(), &serde_json::Value::Null), "{v}");
    assert_eq!(v["folders"], serde_json::json!([
        { "at": 0, "name": "Camera", "camera": true, "count": 1, "on": true }, { "at": 1, "name": "Screenshots", "camera": false, "count": 1, "on": false }]));
    assert!(!v.to_string().contains("DCIM"), "a place on the phone goes to the page");
    // the gallery is listed again only when it changed
    let lists = phone.lists.load(std::sync::atomic::Ordering::SeqCst);
    d.phone_backup_pass(&phone, now);
    assert_eq!(phone.lists.load(std::sync::atomic::Ordering::SeqCst), lists);
    // a photo just taken: at once where the phone lists none before it is
    // whole, else once it has stayed as it is for a minute
    phone.has("DCIM/Camera", "now.jpg", b"now");
    phone.listed.lock().unwrap()[0].modified = now - 2;
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 1);
    phone.says(|n| n.whole = true);
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 2);
    // not on Wi-Fi, then not charging: they wait, and the page can say for what
    phone.has("DCIM/Camera", "two.jpg", b"two");
    phone.says(|n| n.unmetered = false);
    d.phone_backup_pass(&phone, now);
    assert_eq!((names(), &d.phone_backup_view(&phone).unwrap()["waits"]), (2, &"wifi".into()));
    assert_eq!(set(serde_json::json!({ "wifi": false, "charging": true }))["waits"], "charging");
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 2);
    phone.says(|n| n.charging = true);
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 3);
    // a folder chosen goes up, one let go does not; what is up stays
    set(serde_json::json!({ "at": 1, "chosen": true }));
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 4);
    set(serde_json::json!({ "at": 0, "chosen": false }));
    phone.has("DCIM/Camera", "three.jpg", b"three");
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 4);
    // folders changed while photos go up: the rest of the one let go stays,
    // and the one chosen follows at once
    set(serde_json::json!({ "at": 0, "chosen": true }));
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), 5);
    set(serde_json::json!({ "at": 1, "chosen": false }));
    for n in ["four.jpg", "five.jpg"] { phone.has("DCIM/Camera", n, n.as_bytes()); }
    phone.has("Pictures/Screenshots", "more.png", b"another screen");
    let ((tell, told), (answer, wait)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    *phone.opened.lock().unwrap() = Some((tell, wait));
    std::thread::scope(|s| {
        s.spawn(|| d.phone_backup_pass(&phone, now));
        told.recv().unwrap();
        set(serde_json::json!({ "at": 0, "chosen": false }));
        set(serde_json::json!({ "at": 1, "chosen": true }));
        answer.send(()).unwrap();
    });
    assert_eq!(names(), 7, "five.jpg and more.png, not four.jpg");
    // the app installed again on a phone: the same bytes make no second
    // entry, under another name and in Trash too; the new one goes up
    let p = crate::photos::library_of(&d).unwrap();
    p.read().put_local("phone", b"{}").unwrap();
    p.read().put_local("phone-sent", &serde_json::to_vec(&commonty_shared_take::watched::Watched::default()).unwrap()).unwrap();
    drop(p);
    let ids: Vec<String> = d.photos(&serde_json::json!({ "do": "summary" })).unwrap().as_array().unwrap().iter()
        .flat_map(|m| d.photos(&serde_json::json!({ "do": "month", "month": m["month"] })).unwrap().as_array().unwrap().clone())
        .filter_map(|i| i["id"].as_str().map(String::from)).collect();
    d.photos(&serde_json::json!({ "do": "trash", "id": ids[0] })).unwrap();
    let left = names();
    phone.has("DCIM/Camera", "copy-of-one.jpg", b"one");
    set(serde_json::json!({ "on": true, "wifi": false }));
    d.phone_backup_pass(&phone, now);
    assert_eq!(names(), left + 1, "four.jpg alone");
    assert_eq!(d.phone_backup_view(&phone).unwrap()["there"], 7);
}

// A device just added, Photos never opened on it, and a sync that has the
// client (a phone's first one went on for minutes): opening Photos reads the
// library by itself, its key and its pictures too
#[test]
fn photos_a_device_just_added_shows_the_library_while_it_syncs() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let mut w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    laptop.photos_add(vec![("beach.jpg".into(), jpeg, 1_700_000_000)]).unwrap();
    laptop.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    // the account's list comes, Photos never opened; the photo's own file is
    // what the library is read from
    let began = std::time::Instant::now();
    let listed = || phone.read_copy().unwrap().list().iter().filter(|l| l.name.starts_with("photos/e/")).count();
    while listed() == 0 {
        assert!(began.elapsed() < std::time::Duration::from_secs(15), "the list never came");
        std::thread::sleep(std::time::Duration::from_millis(100));
        phone.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    }
    // only its key's file could tell that Photos was used here
    assert!(!crate::photos::used_here(&phone));
    let (open, _, _) = with_a_sync_out(&phone, || phone.photos(&serde_json::json!({ "do": "open", "view": "timeline" })).unwrap());
    assert_eq!(open["summary"][0]["count"], 1, "{open}");
    assert_eq!(open["first"]["entries"].as_array().unwrap().len(), 1, "{open}");
}

// A photo added on one device is in the other's library on the next signal,
// with nothing asking the library to look: it reads what changed itself
#[test]
fn photos_a_photo_added_elsewhere_shows_on_the_next_signal() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let mut w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let count = || phone.photos(&serde_json::json!({ "do": "summary" })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
    // Photos open on the phone, empty
    assert_eq!(count(), 0);

    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    laptop.photos_add(vec![("beach.jpg".into(), jpeg, 1_700_000_000)]).unwrap();
    let signal = commonty_app_device::feed::Pending { gap: true, ..Default::default() };
    let began = std::time::Instant::now();
    while count() == 0 {
        assert!(began.elapsed() < std::time::Duration::from_secs(15), "the photo never showed");
        std::thread::sleep(std::time::Duration::from_millis(200));
        phone.sync_on_signal(&signal, &|| {});
    }

    // A look saved here is put on the photo by a program there
    let may = commonty_agent::proto::Grant { write: false, edit: true, albums: None, people: false };
    let (list, _) = a_program_asks(&laptop, &serde_json::json!({ "do": "photos.list" }), &may).unwrap();
    let id = list["photos"][0]["id"].clone();
    let (copy, _) = a_program_asks(&laptop, &serde_json::json!({ "do": "photos.edit", "id": id, "adjust": { "exposure": 0.5 } }), &may).unwrap();
    a_program_asks(&laptop, &serde_json::json!({ "do": "photos.looks", "change": { "make": { "name": "Beach", "photo": copy["id"] } } }), &may).unwrap();
    let began = std::time::Instant::now();
    let there = || a_program_asks(&phone, &serde_json::json!({ "do": "photos.looks" }), &may).unwrap().0["own"][0]["name"] == "Beach";
    while !there() {
        assert!(began.elapsed() < std::time::Duration::from_secs(15), "the look never came");
        std::thread::sleep(std::time::Duration::from_millis(200));
        phone.sync_on_signal(&signal, &|| {});
    }
    let (said, picture) = a_program_asks(&phone, &serde_json::json!({ "do": "photos.edit", "id": id, "preview": true, "look": { "name": "beach", "strength": 150 } }), &may).unwrap();
    assert!(said["look"] == serde_json::json!({ "name": "Beach", "strength": 150.0 }) && !picture.is_empty(), "{said}");
}

// This device's disk is full while an import runs: what was refused for lack
// of room waits and comes in once there is, the list kept in memory where
// even it could not be written; a file that is gone is told and dropped
#[test]
fn photos_import_goes_on_once_the_disk_has_room() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let src = tempfile::tempdir().unwrap();
    let t = src.path().join("Takeout");
    std::fs::create_dir_all(t.join("Trip")).unwrap();
    std::fs::write(t.join("Trip/IMG_9.PNG"), b"nine").unwrap();
    std::fs::write(t.join("Trip/IMG_8.PNG"), b"eight").unwrap();
    laptop.photos_import_picked("takeout", vec![t.clone()]);
    let found = laptop.photos_import_plan("takeout", None).unwrap();
    // nothing more can be written: not the files, not the list of them
    let photos = w.tmp.path().join("laptop/photos");
    let _ = std::fs::remove_dir_all(photos.join("tmp"));
    std::fs::write(photos.join("tmp"), b"").unwrap();
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    laptop.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
    full.full_after(0);
    laptop.photos_import_run(found);
    let st = laptop.photos_import_state();
    assert_eq!(st["waiting"].as_u64(), Some(2), "what was not written waits: {st}");
    assert!(st["failures"].to_string().contains("disk is full"), "said: {st}");
    // one of them is gone by the time there is room
    std::fs::remove_file(t.join("Trip/IMG_8.PNG")).unwrap();
    full.disarm();
    laptop.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
    std::fs::remove_file(photos.join("tmp")).unwrap();
    laptop.photos_resume();
    let st = laptop.photos_import_state();
    assert_eq!((st["waiting"].as_u64(), st["failed"].as_u64()), (Some(0), Some(1)), "{st}");
    assert!(st["failures"].to_string().contains("IMG_8"), "a file that is gone is told: {st}");
    assert_eq!(laptop.photos(&serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 1);
}

// An import a lock stops half way, gone on with after the unlock, ends with
// the albums it has when nothing stops it
#[cfg(all(test, unix))]
#[test]
fn photos_an_import_stopped_half_way_keeps_its_albums() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let src = tempfile::tempdir().unwrap();
    let mut found: Vec<commonty_photos_import::plan::Found> = (0..9).map(|i| {
        let path = src.path().join(format!("{i}.png"));
        std::fs::write(&path, format!("photo {i}")).unwrap();
        commonty_photos_import::plan::Found { name: format!("{i}.png"), path, from: "Imported from Google Takeout".into(), modified: 1_600_000_000 + i,
            albums: if i < 4 { vec!["Trip".into(), "Best".into()] } else { vec!["Trip".into()] }, ..Default::default() }
    }).collect();
    // the ninth, first of the second batch, is read only once the device locked
    let held = src.path().join("8.png");
    std::fs::remove_file(&held).unwrap();
    assert!(Command::new("mkfifo").arg(&held).status().unwrap().success());
    found[8].path = held.clone();
    std::thread::scope(|s| {
        s.spawn(|| laptop.photos_import_run(found));
        let open = std::fs::OpenOptions::new().write(true).open(&held).unwrap();
        laptop.lock(Why::Asked);
        drop(open);
    });
    std::fs::remove_file(&held).unwrap();
    laptop.unlock(pin().as_ref().map(|s| s.as_str())).unwrap();
    laptop.photos_resume();
    let st = || laptop.photos_import_state();
    while st()["running"] == true || st()["waiting"] != 0 { std::thread::sleep(std::time::Duration::from_millis(20)); }
    let albums = laptop.photos(&serde_json::json!({ "do": "albums" })).unwrap();
    let count = |name: &str| albums.as_array().unwrap().iter().find(|a| a["name"] == name).map(|a| a["count"].clone());
    assert_eq!((count("Trip"), count("Best")), (Some(8.into()), Some(4.into())), "{albums}");
    assert_eq!(st()["stage"], "Done");
}

// Imported again, a photo in Trash comes out of it, and another photo of the
// same name and size, with no date to tell them apart, comes in too
#[test]
fn photos_an_import_brings_back_from_trash_and_tells_two_of_one_name_apart() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    let ask = |v: serde_json::Value| laptop.photos(&v).unwrap();
    ask(serde_json::json!({ "do": "session" }));
    let src = tempfile::tempdir().unwrap();
    let import = |folder: &str, bytes: &[u8]| {
        let path = src.path().join(folder).join("scan.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        laptop.photos_import_run(vec![commonty_photos_import::plan::Found { name: "scan.png".into(), path, from: "Imported from Ente".into(), modified: 1_600_000_000, ..Default::default() }]);
        let st = laptop.photos_import_state();
        assert_eq!((&st["stage"], &st["failed"]), (&"Done".into(), &0.into()), "{st}");
    };
    let shown = || -> Vec<String> {
        ask(serde_json::json!({ "do": "summary" })).as_array().unwrap().iter()
            .flat_map(|m| ask(serde_json::json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone())
            .map(|i| i["id"].as_str().unwrap().to_string()).collect()
    };
    import("a", b"one page");
    let one = shown();
    assert_eq!(one.len(), 1);
    import("a", b"one page");
    assert_eq!(shown(), one, "the same photo again");
    import("b", b"two page");
    assert_eq!(shown().len(), 2, "another photo of the same name and size");
    ask(serde_json::json!({ "do": "trash", "id": one[0] }));
    assert_eq!(shown().len(), 1);
    import("a", b"one page");
    assert_eq!(shown().len(), 2);
    assert!(shown().contains(&one[0]), "it is the one that was in Trash");
}

// A delete or a hide told as failed is not made, then or later, whichever
// write of it found no room.
// Otherwise: photos gone for good after being told they were not deleted
#[test]
fn photos_a_delete_or_hide_that_failed_never_happens() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let added = laptop.photos_add(["a", "b", "c", "d"].iter().zip(0..).map(|(n, i)| (format!("{n}.png"), n.as_bytes().to_vec(), 1_700_000_000 + i)).collect()).unwrap();
    let ids: Vec<String> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let of = |what: &str, i: &str| ask(serde_json::json!({ "do": what, "id": i }));
    // one is in the trash already, for the delete for good
    of("trash", &ids[2]).unwrap();
    // [hidden, trashed] for each, as what is stored now says
    let state = |d: &Device| {
        d.photos(&serde_json::json!({ "do": "refresh" })).unwrap();
        ids.iter().map(|i| match d.photos(&serde_json::json!({ "do": "details", "id": i })) {
            Ok(e) => format!("{}{}", if e["hidden"] == true { "hidden " } else { "" }, if e["trashed"].is_null() { "kept" } else { "trashed" }),
            Err(_) => "not shown".into(),
        }).collect::<Vec<_>>()
    };
    let before = state(&laptop);
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    let mut failed = 0;
    for at in 0..4 {
        // each time: the unlock below opens the storage anew
        commonty_app_device::testing::disk(&laptop, &full);
        full.full_after(at);
        let hide = of("hide", &ids[0]);
        full.full_after(at);
        let delete = of("trash", &ids[1]);
        full.full_after(at);
        let for_good = ask(serde_json::json!({ "do": "emptyTrash" }));
        full.disarm();
        assert!(at > 0 || (hide.is_err() && delete.is_err() && for_good.is_err()), "no room, and nothing was said: {hide:?} {delete:?} {for_good:?}");
        // one told as made ends the round: the rest are about what failed
        if hide.is_ok() || delete.is_ok() || for_good.is_ok() { break; }
        failed += 1;
        assert_eq!(state(&laptop), before, "at once ({at})");
        of("favourite", &ids[3]).unwrap();
        assert_eq!(state(&laptop), before, "after the next save ({at})");
        laptop.lock(Why::Asked);
        let p = pin();
        laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
        assert_eq!(state(&laptop), before, "after another unlock ({at})");
    }
    assert!(failed > 0);
}

// what a program's request is answered, and the bytes that come with it
fn a_program_asks(laptop: &Device, v: &serde_json::Value, grant: &commonty_agent::proto::Grant) -> Result<(serde_json::Value, Vec<u8>), String> {
    use commonty_agent::server::Reply;
    let req = commonty_agent::proto::parse(&serde_json::to_vec(v).unwrap())?;
    match laptop.photos_agent(req, "test", grant, None, &mut |_| panic!("nothing is asked for one photo"))? {
        Reply::Json(v) => Ok((v, Vec::new())),
        Reply::Then(v, parts) => { let mut b = Vec::new(); for mut p in parts { p.read_to_end(&mut b).unwrap(); } Ok((v, b)) }
        _ => panic!("another answer"),
    }
}

// photos.select (photos.md, Remove: the spec): what is selected is shown and
// changes nothing; photos.edit takes it out, for the photo it was made on and
// the program that made it
fn a_program_selects(laptop: &Device, id: &str, secret: &str) {
    use commonty_agent::proto::Grant;
    use serde_json::{json, Value};
    let (reads, edits) = (Grant::read_only(), Grant { write: false, edit: true, albums: None, people: false });
    let send = |v: Value, grant: &Grant| a_program_asks(laptop, &v, grant);
    let corner = json!([{ "x": 0.1, "y": 0.1 }, { "x": 0.4, "y": 0.1 }, { "x": 0.4, "y": 0.4 }, { "x": 0.1, "y": 0.4 }]);
    let (said, picture) = send(json!({ "do": "photos.select", "id": id, "outline": corner }), &reads).unwrap();
    assert!(picture.starts_with(&[0xff, 0xd8]) && said["size"] == picture.len() && said["found"] == 1, "{said}");
    assert!((said["part"].as_f64().unwrap() - 0.09).abs() < 0.03, "{said}");
    let name = said["selection"].clone();
    // gone on with, and back
    let more = |ask: &str, v: Value| send(json!({ "do": "photos.select", "id": id, "selection": name, ask: v }), &reads).unwrap().0;
    assert!(more("invert", json!(true))["part"].as_f64().unwrap() > 0.8 && more("undo", json!(true))["part"] == said["part"]);
    assert!(send(json!({ "do": "photos.select", "id": id, "words": "the red car" }), &reads).is_err(), "no model is here, and nothing is guessed");
    let elsewhere = Grant { write: false, edit: false, albums: Some(vec!["ab".repeat(16)]), people: false };
    assert!(send(json!({ "do": "photos.select", "id": id, "invert": true }), &elsewhere).is_err(), "a photo it does not reach");
    // taken out: only with leave to edit, seen first, then saved and put back
    let out = |id: &str, name: &Value, more: Value| { let mut v = json!({ "do": "photos.edit", "id": id, "remove": { "selection": name } }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); v };
    assert!(send(out(id, &name, json!({})), &reads).is_err());
    let (said, _) = send(out(id, &name, json!({ "preview": true })), &edits).unwrap();
    assert!(said["remove"]["taken"] == 1, "{said}");
    // (saved as a photo of its own: the one it was made of stays as it is)
    let (said, _) = send(out(id, &name, json!({})), &edits).unwrap();
    let made = said["id"].clone();
    assert!(made != id && laptop.photos(&json!({ "do": "edits", "id": id })).unwrap()["edits"].is_null());
    let kept = laptop.photos(&json!({ "do": "edits", "id": made })).unwrap();
    assert!(kept["edits"]["tools"]["remove"]["gone"].as_array().unwrap().len() == 1 && kept["edits"]["tools"]["remove"]["hides"] == true, "{kept}");
    assert_eq!(send(json!({ "do": "photos.edit", "id": made, "was": said["edit"], "remove": { "back": true } }), &edits).unwrap().0["edit"], 0);
    laptop.photos(&json!({ "do": "trash", "id": made })).unwrap();
    assert_eq!(laptop.photos(&json!({ "do": "emptyTrash" })).unwrap()["gone"], 1);
    // not another photo's, not the window's, not another program's
    laptop.photos(&json!({ "do": "select", "id": id, "selection": name, "ask": { "invert": true } })).unwrap_err();
    let mine = laptop.photos(&json!({ "do": "select", "id": id, "ask": { "outline": corner } })).unwrap();
    assert!(mine["mask"]["w"].as_u64().unwrap() > 0);
    assert!(send(out(id, &mine["selection"], json!({ "preview": true })), &edits).unwrap_err().contains("no such selection"));
    assert!(crate::photos_select::selected(laptop, &crate::photos_select::By::Program("another".into()), &hex_id(id), name.as_str().unwrap()).unwrap_err().contains("no such selection"));
    let other = crate::photos_select::selected(laptop, &crate::photos_select::By::Program("test".into()), &hex_id(secret), name.as_str().unwrap());
    assert!(other.unwrap_err().contains("another photo"));
    // what is behind it changed, and it by itself: a PNG, clear round it
    let behind = |how: Value, grant: &Grant| send(json!({ "do": "photos.edit", "id": id, "preview": true, "background": how }), grant);
    assert!(behind(json!({ "selection": name, "blur": 50 }), &reads).is_err());
    assert!(behind(json!({ "selection": name, "blur": 50 }), &edits).unwrap().0["background"]["subject"].as_f64().unwrap() > 0.05);
    assert!(behind(json!({ "selection": name, "photo": secret }), &edits).is_ok(), "not hidden yet");
    // a tool that is a number and no object goes the same way
    let sharper = send(json!({ "do": "photos.edit", "id": id, "preview": true, "sharper": 60 }), &edits).unwrap().0;
    assert!(sharper["sharper"]["amount"].is_number(), "{sharper}");
    let cut = |name: &Value, more: Value| { let mut v = json!({ "do": "photos.select", "id": id, "selection": name, "cutout": true }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); send(v, &reads) };
    let (said, png) = cut(&name, json!({})).unwrap();
    assert!(png.starts_with(b"\x89PNG") && said["size"] == png.len(), "{said}");
    assert!(cut(&mine["selection"], json!({})).is_err(), "the window's");
    // the window's cut-out is a photo of its own
    let new = laptop.photos(&json!({ "do": "selectCut", "id": id, "selection": mine["selection"], "recipe": null })).unwrap();
    assert!(new["id"].as_str().unwrap() != id, "{new}");
    // it can stand behind what is selected, until it is in Trash
    let behind = || laptop.photos(&json!({ "do": "asked", "id": id, "recipe": null, "tools": { "background": { "selection": mine["selection"], "photo": new["id"] } } }));
    assert!(behind().is_ok());
    laptop.photos(&json!({ "do": "trash", "id": new["id"] })).unwrap();
    assert!(behind().unwrap_err().contains("no such photo"));
    assert_eq!(laptop.photos(&json!({ "do": "emptyTrash" })).unwrap()["gone"], 1);
    // kept as a sticker, to put on a photo: by who may add, and seen by who sees the photo
    let cut = |name: &Value, grant: &Grant| send(json!({ "do": "photos.cutout", "id": id, "selection": name, "outline": "#FFFFFF" }), grant);
    let adds = Grant { write: true, edit: true, albums: None, people: false };
    assert!(cut(&name, &reads).is_err() && cut(&mine["selection"], &adds).unwrap_err().contains("no such selection"));
    let some = |album: &str| Grant { write: true, edit: true, albums: Some(vec![album.into()]), people: false };
    assert_eq!(cut(&name, &some(&"ab".repeat(16))).unwrap_err(), "no such photo");
    let sticker = cut(&name, &adds).unwrap().0["id"].clone();
    let listed = |grant: &Grant| send(json!({ "do": "photos.stickers" }), grant).unwrap().0["own"].as_array().unwrap().iter().filter(|s| s["id"] == sticker).inspect(|s| assert!(s["from"].is_null())).count();
    let put = |grant: &Grant| send(json!({ "do": "photos.edit", "id": id, "preview": true, "marks": [{ "kind": "sticker", "of": sticker, "at": { "x": 0.5, "y": 0.5, "w": 0.3 } }] }), grant);
    assert!(listed(&reads) == 1 && listed(&some(&"ab".repeat(16))) == 0);
    put(&adds).unwrap();
    // the editor's: looked at, and kept only then
    let window = || laptop.photos(&json!({ "do": "stickers" })).unwrap()["own"].as_array().unwrap().len();
    let editor = |more: Value| { let mut v = json!({ "do": "stickerCut", "id": id, "selection": mine["selection"], "recipe": { "turns": 1 } }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); laptop.photos(&v) };
    let had = window();
    assert!(editor(json!({ "look": true })).unwrap()["png"].as_str().unwrap().starts_with("iVBOR") && window() == had);
    editor(json!({})).unwrap();
    assert_eq!(window(), had + 1);
    // its photo is Hidden: so is it, to programs and while Hidden is closed
    laptop.photos(&json!({ "do": "hide", "id": id, "on": true })).unwrap();
    assert!(window() == had - 1 && listed(&reads) == 0);
    let on_another = send(json!({ "do": "photos.list" }), &reads).unwrap().0["photos"].as_array().unwrap().iter().find_map(|p| p["id"].as_str().filter(|p| *p != id).map(str::to_string));
    if let Some(p) = on_another { assert_eq!(send(json!({ "do": "photos.edit", "id": p, "preview": true, "marks": [{ "kind": "sticker", "of": sticker, "at": { "x": 0.5, "y": 0.5, "w": 0.3 } }] }), &adds).unwrap_err(), "marks: no such sticker"); }
    let p = crate::photos::library_of(laptop).unwrap();
    p.write().change(&crate::photos::Store(laptop), &hex_id(id), 1, |l| l.hide(&hex_id(id), false)).unwrap();
    assert!(window() == had + 1 && listed(&reads) == 1);
    // the editor does the same to the edit it is at, and nothing is saved by it
    let did = laptop.photos(&json!({ "do": "asked", "id": id, "recipe": { "turns": 1 }, "tools": { "remove": { "selection": mine["selection"] } } })).unwrap();
    assert!(did["recipe"]["turns"] == 1 && did["recipe"]["tools"]["remove"]["v"] == 1 && did["said"]["remove"]["taken"] == 1, "{did}");
    assert!(laptop.photos(&json!({ "do": "edits", "id": id })).unwrap()["edits"].is_null());
}
fn hex_id(id: &str) -> [u8; 32] { commonty_photos_core::fingerprint::parse(id).unwrap() }

// photos.edit (photos.md, Programs and services): a tool by its name, with a
// permission of its own, only what the program reaches, on the edit it names
fn a_program_edits(laptop: &Device, id: &str, entry: &dyn Fn(&str) -> serde_json::Value) {
    use commonty_agent::proto::Grant;
    use serde_json::{json, Value};
    let may = Grant { write: false, edit: true, albums: None, people: false };
    let send = |v: Value, grant: &Grant| a_program_asks(laptop, &v, grant);
    let brighter = |was: Value| json!({ "do": "photos.edit", "id": id, "was": was, "adjust": { "exposure": 1 } });
    for g in [Grant::read_only(), Grant { write: true, edit: false, albums: None, people: false }, Grant { write: false, edit: true, albums: Some(vec!["ab".repeat(16)]), people: false }] {
        assert!(send(brighter(Value::Null), &g).is_err(), "{g:?}");
    }
    for bad in [json!({ "exposure": 99 }), json!({ "nothing": 1 })] {
        assert!(send(json!({ "do": "photos.edit", "id": id, "adjust": bad }), &may).is_err(), "{bad}");
    }
    assert!(send(json!({ "do": "photos.edit", "id": id, "unknown": {} }), &may).is_err());
    // a tool sees another photo only where the program does
    {
        use commonty_photos_render::ask::Seen;
        let (p, key) = (crate::photos::library_of(laptop).unwrap(), commonty_photos_core::fingerprint::parse(id).unwrap());
        let lib = p.read();
        let other = |g: &Grant| crate::photos_agent::Screen::of(&lib, crate::photos::Store(laptop), g, key).other(id);
        assert!(other(&may).unwrap().width() > 0);
        assert!(other(&Grant { write: false, edit: true, albums: Some(vec!["ab".repeat(16)]), people: false }).is_err());
    }
    // seen first: nothing is saved
    let (said, picture) = send(json!({ "do": "photos.edit", "id": id, "preview": true, "adjust": { "exposure": 1 } }), &may).unwrap();
    assert!(said["size"] == picture.len() && said["adjust"]["exposure"] == 1 && picture.starts_with(&[0xff, 0xd8]), "{said}");
    assert!(entry(id)["edit"].is_null());
    // saved as a copy, which it may change again by the number it was made on;
    // the photo itself stays as it was taken
    let (said, _) = send(brighter(json!(0)), &may).unwrap();
    let (copy, n) = (said["id"].as_str().unwrap().to_string(), said["edit"].as_i64().unwrap());
    assert!(copy != id && n != 0 && entry(&copy)["edit"] == n && entry(id)["edit"].is_null(), "{said}");
    let on_copy = |was: i64, by: i32| json!({ "do": "photos.edit", "id": copy, "was": was, "adjust": { "exposure": by } });
    assert!(send(on_copy(0, 1), &may).unwrap_err().contains("changed meanwhile"), "made on one that is not there any more");
    // and it is given as another type and size, with its edit or without
    let as_type = |what: &str, format: &str| {
        let (said, bytes) = send(json!({ "do": "photos.get", "id": copy, "what": what, "format": format, "size": 64 }), &Grant::read_only()).unwrap();
        assert_eq!(said["size"], bytes.len());
        (said["name"].as_str().unwrap().to_string(), commonty_photos_render::source(&bytes).unwrap())
    };
    let ((edited, lighter), (plain, was)) = (as_type("edited", "avif"), as_type("original", "tiff"));
    assert!(edited.ends_with("-edited.avif") && plain.ends_with(".tif") && !plain.contains("edited"), "{edited} {plain}");
    assert!(lighter.width().max(lighter.height()) == 64 && lighter.dimensions() == was.dimensions());
    let sum = |i: &commonty_photos_render::RgbImage| i.as_raw().iter().map(|v| u64::from(*v)).sum::<u64>();
    assert!(sum(&lighter) > sum(&was) * 11 / 10, "a stop more light: {} and {}", sum(&lighter), sum(&was));
    assert!(send(json!({ "do": "photos.get", "id": id, "what": "original", "format": "png" }), &Grant { write: false, edit: false, albums: Some(vec!["ab".repeat(16)]), people: false }).is_err(), "one it does not reach");
    let (list, _) = send(json!({ "do": "photos.list" }), &may).unwrap();
    assert!(list["photos"].as_array().unwrap().iter().any(|p| p["id"] == copy.as_str() && p["edit"] == n), "{list}");
    // the editor opens on it, what was before it one step back
    let (said, _) = send(on_copy(n, -1), &may).unwrap();
    assert_eq!(said["id"], copy.as_str());
    let n = said["edit"].as_i64().unwrap();
    let kept = laptop.photos(&json!({ "do": "edits", "id": copy })).unwrap();
    assert!(kept["edits"]["tools"]["exposure"]["amount"] == -1 && kept["apart"][0]["tools"]["exposure"]["amount"] == 1 && kept["of"] == id, "{kept}");
    // Crop by lines: looked at, then saved, its size the original's
    let crop = |was: &Value, crop: Value, preview: bool| send(json!({ "do": "photos.edit", "id": copy, "was": was, "preview": preview, "crop": crop }), &may);
    let lines = json!({ "guides": [{ "from": [0.5, 0.1], "to": [0.55, 0.9] }], "shape": "square" });
    let (seen, picture) = crop(&json!(n), lines.clone(), true).unwrap();
    assert!(!picture.is_empty() && seen["crop"]["guides"][0]["kind"] == "upright", "{seen}");
    let (said, _) = crop(&json!(n), lines, false).unwrap();
    let taken = laptop.photos(&json!({ "do": "details", "id": copy })).unwrap();
    assert!(said["crop"] == seen["crop"] && said["crop"]["width"] == taken["height"].as_i64().unwrap().min(taken["width"].as_i64().unwrap()), "{said} {taken}");
    let (said, _) = crop(&said["edit"], json!({ "guides": [], "frame": null }), false).unwrap();
    // what lies over it, by name; what does not fit is refused
    let over = |was: &Value, v: Value, g: Value| send(json!({ "do": "photos.edit", "id": copy, "was": was, "vignette": v, "grain": g }), &may);
    assert!(over(&said["edit"], json!({ "amount": -300 }), Value::Null).is_err());
    let (said, _) = over(&said["edit"], json!({ "amount": -30 }), json!({ "amount": 20, "size": 40 })).unwrap();
    assert!(said["vignette"]["amount"] == -30 && said["grain"]["size"] == 40, "{said}");
    let (said, _) = over(&said["edit"], Value::Null, json!({ "amount": 0 })).unwrap();
    assert!(said["vignette"].is_null() && said["grain"].is_null(), "{said}");
    // the person's own looks: made of this edit's light, used, renamed, deleted
    let looks = |v: Value, g: &Grant| send(json!({ "do": "photos.looks", "change": v }), g).map(|a| a.0);
    for g in [Grant::read_only(), Grant { write: true, edit: false, albums: None, people: false }] { assert!(looks(Value::Null, &g).is_err() && looks(json!({ "delete": { "look": "x" } }), &g).is_err(), "{g:?}"); }
    let less = Grant { write: false, edit: true, albums: Some(vec!["ab".repeat(16)]), people: false };
    assert!(looks(json!({ "make": { "name": "Dusk", "photo": copy } }), &less).unwrap_err().contains("no such photo"), "not one it was given");
    let made = looks(json!({ "make": { "name": "Dusk", "photo": copy } }), &may).unwrap();
    assert!(made["name"] == "Dusk" && made["draws"] == true, "{made}");
    let (said, _) = send(json!({ "do": "photos.edit", "id": copy, "was": said["edit"], "look": { "name": "dusk", "strength": 40 } }), &may).unwrap();
    assert!(said["look"]["strength"] == 40.0, "{said}");
    looks(json!({ "rename": { "look": "Dusk", "name": "Night sea" } }), &may).unwrap();
    let all = looks(Value::Null, &may).unwrap();
    assert!(all["own"][0]["name"] == "Night sea" && all["own"][0]["id"] == made["id"] && all["looks"].as_array().unwrap().len() == 20, "{all}");
    looks(json!({ "delete": { "look": made["id"] } }), &may).unwrap();
    let kept = laptop.photos(&json!({ "do": "edits", "id": copy })).unwrap();
    assert!(kept["edits"]["tools"]["look"]["name"] == "Dusk", "the photo keeps it: {kept}");
    // the window's: made of an edit in hand, renamed, taken into an edit, and
    // that edit's look put into Adjust's own tools
    let window = |v: Value| laptop.photos(&{ let mut a = json!({ "do": "filters" }); a.as_object_mut().unwrap().extend(v.as_object().unwrap().clone()); a });
    let made = window(json!({ "recipe": { "turns": 1, "tools": { "exposure": { "v": 1, "amount": 2 } } }, "change": { "make": { "name": "Bright day" } } })).unwrap();
    assert!(window(json!({ "recipe": { "turns": 1 }, "change": { "make": { "name": "Nothing" } } })).is_err());
    window(json!({ "change": { "rename": { "look": made["id"], "name": "Noon" } } })).unwrap();
    let with = window(json!({ "id": id, "recipe": { "turns": 1 }, "ask": { "look": { "name": "Noon", "strength": 50 } } })).unwrap()["recipe"].clone();
    assert!(with["turns"] == 1 && with["tools"]["look"]["tools"]["exposure"]["amount"] == 2, "{with}");
    window(json!({ "change": { "delete": { "look": "Noon" } } })).unwrap();
    assert_eq!(window(json!({ "id": id, "recipe": with, "side": 40 })).unwrap()["at"], "Noon", "its look is still the edit's");
    let open = window(json!({ "id": id, "recipe": with, "open": true })).unwrap()["recipe"]["tools"].clone();
    assert!(open["look"].is_null() && open["exposure"]["amount"] == 1.0, "{open}");
    // a preset, and what of it has no counterpart
    let preset = r#"<rdf:RDF xmlns:rdf="r"><rdf:Description xmlns:crs="c" crs:Exposure2012="+0.5" crs:Texture="9"/></rdf:RDF>"#;
    let got = looks(json!({ "import": { "name": "Film", "preset": preset } }), &may).unwrap();
    assert!(got["name"] == "Film 2" && got["missing"] == json!(["Texture"]), "{got}");
    assert!(looks(json!({ "import": { "preset": "<!DOCTYPE x>" } }), &may).is_err());
    let (said, _) = send(json!({ "do": "photos.edit", "id": copy, "was": said["edit"], "look": null }), &may).unwrap();
    // a photo of an album it was not given, matched
    assert!(send(json!({ "do": "photos.edit", "id": copy, "match": { "id": "cd".repeat(32) } }), &may).unwrap_err().contains("no such photo"));
    // a cover: in the picture a program is given with the edit, in the export
    // and in the window, nothing of what is under it (photos-markup.md)
    let marks = json!([{ "kind": "cover", "rect": { "x": 0, "y": 0, "w": 1, "h": 1 }, "color": "#204060" }, { "kind": "sticker", "of": "set:heart", "at": { "x": 0.5, "y": 0.5 } }]);
    let (_, seen) = send(json!({ "do": "photos.edit", "id": copy, "preview": true, "marks": marks }), &may).unwrap();
    let (said, _) = send(json!({ "do": "photos.edit", "id": copy, "was": said["edit"], "marks": marks }), &may).unwrap();
    let (_, given) = send(json!({ "do": "photos.get", "id": copy, "what": "edited" }), &may).unwrap_or_else(|e| panic!("{e}"));
    let (_, saved) = laptop.photos_download(&json!({ "id": copy, "what": "edited" })).unwrap();
    for bytes in [seen, given, saved] {
        let img = commonty_photos_render::source(&bytes).unwrap();
        let p = img.get_pixel(1, 1).0;
        assert!(p[0].abs_diff(0x20) < 4 && p[1].abs_diff(0x40) < 4 && p[2].abs_diff(0x60) < 4, "{p:?}");
    }
    let small = laptop.photos(&json!({ "do": "markCovers", "id": copy, "recipe": { "markup": [{ "kind": "cover", "rect": { "x": 0.2, "y": 0.2, "w": 0.3, "h": 0.3 } }, marks[0]] } })).unwrap();
    assert_eq!(small["covers"].as_array().unwrap().len(), 1, "one of a colour is the page's to fill");
    let (said, _) = send(json!({ "do": "photos.edit", "id": copy, "was": said["edit"], "marks": { "set": [] } }), &may).unwrap();
    let n = said["edit"].as_i64().unwrap();
    // one more of it; and into an album only where it may add to that one
    let album = "ef".repeat(16);
    laptop.photos(&json!({ "do": "albumNew", "album": album, "name": "Trip" })).unwrap();
    let into = |v: &str| json!({ "do": "photos.edit", "id": copy, "was": n, "another": true, "to": format!("album:{v}"), "adjust": { "exposure": 2 } });
    let held = || laptop.photos(&json!({ "do": "album", "album": album })).unwrap()["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(send(into(&album), &may).is_err() && send(into(&"ab".repeat(16)), &Grant::all()).is_err() && held().is_empty());
    let other = send(into(&album), &Grant::all()).unwrap().0["id"].as_str().unwrap().to_string();
    assert!(other != copy && held() == [other.clone()] && entry(&copy)["edit"] == n);
    let kept = laptop.photos(&json!({ "do": "edits", "id": other })).unwrap();
    assert!(kept["of"] == id && kept["albums"] == json!([{ "id": album, "name": "Trip" }]), "{kept}");
    // what is in an album stays there as it is: an edit of it is one more, and
    // in none a copy is changed itself
    let (m, turned) = (entry(&other)["edit"].clone(), json!({ "turns": 1 }));
    let further = send(json!({ "do": "photos.edit", "id": other, "was": m, "adjust": { "exposure": 1 } }), &Grant::all()).unwrap().0["id"].as_str().unwrap().to_string();
    assert!(further != other && held() == [other.clone()] && entry(&other)["edit"] == m);
    assert!(laptop.photos(&json!({ "do": "edit", "id": other, "recipe": turned, "over": null })).unwrap_err().contains("in an album"));
    assert_eq!(entry(&other)["edit"], m);
    let again = send(json!({ "do": "photos.edit", "id": further, "adjust": { "exposure": 2 } }), &may).unwrap().0;
    assert!(again["id"] == further.as_str() && entry(&further)["edit"] == again["edit"], "{again}");
    // one photo's light on two others, each a new copy; into none unless all
    // are the program's to edit, and not from one it does not reach
    let plain: Vec<String> = ["like-1.jpg", "like-2.jpg"].iter().enumerate().map(|(n, name)| {
        let mut file = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut file).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([40 + n as u8, 60, 80]))).unwrap();
        laptop.photos_add(vec![(name.to_string(), file, 1_700_000_500)]).unwrap()[0]["id"].as_str().unwrap().to_string()
    }).collect();
    let like = |more: &str| json!({ "do": "photos.edit", "ids": [plain[0], more], "like": other });
    assert!(send(like(&"12".repeat(32)), &may).is_err());
    let filed = Grant { write: false, edit: true, albums: Some(vec![album.clone()]), people: false };
    assert!(send(json!({ "do": "photos.edit", "id": other, "like": plain[0] }), &filed).unwrap_err().contains("no such photo"));
    let (said, _) = send(json!({ "do": "photos.edit", "ids": [plain[0], plain[1], plain[0]], "like": other }), &may).unwrap();
    let copies = said["copies"].as_array().unwrap();
    assert!(copies.len() == 2 && said["failed"] == json!([]), "{said}");
    for (c, of) in copies.iter().zip(&plain) {
        let kept = laptop.photos(&json!({ "do": "edits", "id": c["id"] })).unwrap();
        assert!(c["of"] == of.as_str() && kept["of"] == of.as_str() && kept["edits"]["tools"]["exposure"]["amount"] == 2 && entry(of)["edit"].is_null(), "{kept}");
    }
    for i in copies.iter().map(|c| c["id"].as_str().unwrap()).chain(plain.iter().map(String::as_str)) { laptop.photos(&json!({ "do": "trash", "id": i })).unwrap(); }
    // the window saves the same way, and tells no album it was not told to
    let recipe = json!({ "turns": 1 });
    assert!(laptop.photos(&json!({ "do": "copy", "id": id, "recipe": null })).is_err());
    assert!(laptop.photos(&json!({ "do": "copy", "id": id, "recipe": recipe, "albums": ["cd".repeat(16)] })).is_err());
    laptop.photos(&json!({ "do": "draft", "id": id, "recipe": recipe, "over": null })).unwrap();
    let third = laptop.photos(&json!({ "do": "copy", "id": id, "recipe": recipe })).unwrap()["id"].as_str().unwrap().to_string();
    assert!(held() == [other.clone()] && laptop.photos(&json!({ "do": "edits", "id": id })).unwrap()["draft"].is_null());
    // a copy whose original is deleted for good becomes a file of its own
    let mut file = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut file).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([9, 120, 60]))).unwrap();
    let was = laptop.photos_add(vec![("gone.jpg".into(), file, 1_700_000_300)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let own = laptop.photos(&json!({ "do": "copy", "id": was, "recipe": recipe })).unwrap()["id"].as_str().unwrap().to_string();
    laptop.photos(&json!({ "do": "trash", "id": was })).unwrap();
    laptop.photos(&json!({ "do": "emptyTrash" })).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !laptop.photos(&json!({ "do": "edits", "id": own })).unwrap()["of"].is_null() {
        assert!(std::time::Instant::now() < until, "it is still a copy of what is gone");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(entry(&own)["edit"].is_null() && entry(&own)["w"] == 48, "{}", entry(&own));
    laptop.photos(&json!({ "do": "trash", "id": own })).unwrap();
    // what this test goes on with is as it was
    for i in [copy, other, further, third] { laptop.photos(&json!({ "do": "trash", "id": i })).unwrap(); }
    laptop.photos(&json!({ "do": "emptyTrash" })).unwrap();
    laptop.photos(&json!({ "do": "albumDelete", "album": album })).unwrap();
    assert!(entry(id)["edit"].is_null());
}

// The one search finds photos by what Photos says of them, and never one in
// Hidden or Trash, nor says how many of those there are
#[test]
fn photos_hidden_and_trash_are_never_found() {
    use commonty_app_device::find::{find, held_to, Asked, Chip};
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let ask = |v: serde_json::Value| d.photos(&v).unwrap();
    let added = d.photos_add((0..5).map(|i| (format!("lake {i}.png"), format!("photo {i}").into_bytes(), 1_600_000_000 + i * 40_000_000)).collect()).unwrap();
    let ids: Vec<&str> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    ask(serde_json::json!({ "do": "albumNew", "album": "a".repeat(32), "name": "Summer" }));
    ask(serde_json::json!({ "do": "albumAdd", "album": "a".repeat(32), "ids": [ids[0], ids[1], ids[3]] }));
    ask(serde_json::json!({ "do": "hide", "id": ids[3], "on": true }));
    ask(serde_json::json!({ "do": "trash", "id": ids[4], "on": true }));
    held_to(&d, "photos", "lake", &[ids[3], ids[4]]);
    let chip = |kind: &str, value: &str| Chip { kind: kind.into(), value: value.into(), n: None };
    let found = |words: &str, chips: Vec<Chip>| find(&d, Asked { app: "photos".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
    let f = found("lake", vec![]);
    assert_eq!((f.n, f.hits[0].id.as_str()), (Some(3), ids[2]), "the newest first");
    let n = |kind: &str, value: &str| f.chips.iter().find(|c| c.kind == kind && c.value == value).and_then(|c| c.n);
    assert_eq!((n("album", "Summer"), n("year", "2020")), (Some(2), Some(1)), "{:?}", f.chips);
    assert_eq!(found("lake", vec![chip("album", "Summer"), chip("year", "2020")]).hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), [ids[0]]);
    assert_eq!(found("summer", vec![]).n, Some(2));
    // a program given one album finds its photos alone, and hears of no other
    ask(serde_json::json!({ "do": "albumNew", "album": "b".repeat(32), "name": "Lake house" }));
    ask(serde_json::json!({ "do": "albumAdd", "album": "b".repeat(32), "ids": [ids[1], ids[2]] }));
    let program = |albums: Option<Vec<String>>, words: &str| {
        let req = commonty_agent::proto::Request::Find { app: commonty_agent::proto::Service::Photos, words: words.into(), chips: vec![], limit: Some(50) };
        match d.photos_agent(req, "p", &commonty_agent::proto::Grant { write: false, edit: false, albums, people: false }, None, &mut |_| Ok(false)).unwrap() {
            commonty_agent::server::Reply::Json(v) => v,
            _ => panic!("an answer is JSON"),
        }
    };
    let given = || Some(vec!["a".repeat(32)]);
    assert_eq!(program(None, "lake")["n"], 3);
    let some = program(given(), "lake");
    assert_eq!(some["n"], 2, "{some}");
    assert!(!some.to_string().contains("Lake house") && !some.to_string().contains(ids[2]) && some["hits"][0].get("open").is_none(), "{some}");
    assert_eq!(program(given(), "house")["n"], 0, "nor by an album it was not given");
    assert_eq!(program(Some(vec!["c".repeat(32)]), "lake")["n"], 0);
}
