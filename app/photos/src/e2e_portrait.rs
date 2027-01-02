//! Portrait on a device (photos.md, Portrait: the spec): who is in a photo is
//! looked for when it is asked and not before, nobody hidden is found while
//! Hidden is closed or by a program, and what was found is stored nowhere but
//! in an edit that was saved.
use crate::photos_portrait::tests::{finds, held, real};
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_agent::{proto::{parse, Grant}, server::Reply};
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::*;
use commonty_photos_core::found::Found;
use commonty_photos_portrait::find::{Finder, Seen};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// what is true of the made-up photo, in the models' place, and how often it was asked
struct Told { found: Found, asked: AtomicUsize }
impl Finder for Told {
    fn find(&self, p: &Seen) -> Result<Found, String> {
        assert_eq!(p.rgb.len(), p.w * p.h * 3);
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(self.found.clone())
    }
}

#[test]
fn people_are_found_when_asked_and_kept_only_with_an_edit() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("laptop");
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();

    let photo = |tone| {
        let m = make(&Look { tone, spots: 1.0, width: 480, height: 600, scale: 15.0, ..Look::default() });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode(&m.rgb, m.width as u32, m.height as u32, image::ExtendedColorType::Rgb8).unwrap();
        (out, m.found)
    };
    let ((one, found), (two, _), (three, _)) = (photo(4), photo(8), photo(6));
    let told = Arc::new(Told { found, asked: AtomicUsize::new(0) });
    let asked = || told.asked.load(Ordering::SeqCst);
    let ask = |v: Value| d.photos(&v);
    let a = d.photos_add(vec![("one.jpg".into(), one, 1_700_000_000), ("two.jpg".into(), two, 1_700_000_100), ("three.jpg".into(), three, 1_700_000_200)]).unwrap();
    let third = a[2]["id"].as_str().unwrap().to_string();
    let (id, secret) = (a[0]["id"].as_str().unwrap().to_string(), a[1]["id"].as_str().unwrap().to_string());
    let program = |v: Value| match d.photos_agent(parse(&serde_json::to_vec(&v).unwrap())?, "test", &Grant::all(), None, &mut |_| panic!("nothing is asked"))? {
        Reply::Json(v) | Reply::Then(v, _) => Ok::<_, String>(v),
        _ => panic!("another answer"),
    };
    // every file the account keeps that has something found in it, opened, and every photo whose record has
    let stored = || -> Vec<String> {
        let all = d.with_client(|c| Ok(c.list())).unwrap();
        let p = crate::photos::library_of(&d).unwrap();
        let noted = p.read().library().items.values().filter(|i| serde_json::to_string(&p.read().edits(&i.id).unwrap().edits).unwrap().contains("\"found\"") || serde_json::to_string(i).unwrap().contains("\"found\"")).map(|i| hex::encode(i.id)).collect::<Vec<_>>();
        noted.into_iter().chain(all.into_iter().filter(|l| l.path.starts_with("photos/")).filter(|l| d.with_client_mut(|c| c.get(&l.path).map_err(|e| e.to_string())).is_ok_and(|b| b.windows(7).any(|w| w == b"\"found\""))).map(|l| l.path)).collect()
    };

    // without the models nobody is guessed, and it says what to do
    let none = program(json!({ "do": "photos.faces", "id": id })).unwrap_err();
    assert!(none.contains("needs a download"), "{none}");
    let state = ask(json!({ "do": "portrait" })).unwrap();
    assert!(state["ready"] == false && state["got"] == 0 && state["size"].as_u64().unwrap() > 30_000_000 && state["sliders"][0]["name"] == "smooth" && state["auto"]["skin"]["smooth"] == 30, "{state}");

    finds(&d, told.clone());
    ask(json!({ "do": "hide", "id": secret, "on": true })).unwrap();
    ask(json!({ "do": "open", "view": "timeline" })).unwrap();
    assert_eq!(asked(), 0, "nobody is looked for until it is asked");

    // by number and place, nothing more
    let faces = program(json!({ "do": "photos.faces", "id": id })).unwrap();
    let p = &faces["people"][0];
    assert!(p["person"] == 1 && p["face"]["w"].as_f64().unwrap() > 0.1 && p["body"]["h"].as_f64().unwrap() > 0.1 && p.as_object().unwrap().len() == 3, "{faces}");
    // the editor is given what was found, to put in its edit; the photo is looked at once
    let here = ask(json!({ "do": "portraitPeople", "id": id })).unwrap();
    assert!(here["people"][0]["found"]["face"].is_object() && !here["people"][0]["marks"].as_array().unwrap().is_empty());
    assert_eq!((asked(), held(&d)), (1, 1));
    assert_eq!(stored(), Vec::<String>::new(), "finding stores nothing");

    // a program given some albums learns nothing of a photo outside them
    let elsewhere = Grant { write: true, edit: true, albums: Some(vec!["ab".repeat(16)]), people: false };
    let outside = d.photos_agent(parse(&serde_json::to_vec(&json!({ "do": "photos.faces", "id": id })).unwrap()).unwrap(), "test", &elsewhere, None, &mut |_| Ok(true));
    assert!(outside.is_err_and(|e| e.contains("no such photo")));

    // nor of the makeup in a photo it may not see: refused before anybody is
    // looked for in it, and Hidden's is not there for the window either
    let copy = |from: &str| json!({ "do": "photos.edit", "id": id, "preview": true, "portrait": [{ "person": 1, "look": { "from": from } }] });
    let was = asked();
    assert!(program(copy(&secret)).unwrap_err().contains("no such photo") && ask(json!({ "do": "portraitLook", "id": secret })).unwrap_err().contains("no such photo"));
    assert_eq!(asked(), was);
    // one given an album copies from the photos in it, and from no other
    let album = "a".repeat(32);
    ask(json!({ "do": "albumNew", "album": album, "name": "Mine" })).unwrap();
    ask(json!({ "do": "albumAdd", "album": album, "ids": [id] })).unwrap();
    let some = Grant { write: true, edit: true, people: false, albums: Some(vec![album]) };
    let by = |from: &str| d.photos_agent(parse(&serde_json::to_vec(&copy(from)).unwrap()).unwrap(), "test", &some, None, &mut |_| Ok(true)).map(|_| ()).unwrap_err();
    assert!(by(&third).contains("no such photo"));
    assert_eq!(asked(), was);
    assert!(by(&id).contains("no makeup"));
    let was = was + 1;
    // (the made-up face wears none)
    assert!(program(copy(&id)).unwrap_err().contains("no makeup") && ask(json!({ "do": "portraitLook", "id": id })).unwrap_err().contains("no makeup"));
    assert_eq!((asked(), held(&d), stored().len()), (was + 2, 1, 0), "nothing of them is held");
    let was = asked();

    // only a program that may edit, and only seen with preview
    let smooth = |more: Value| { let mut v = json!({ "do": "photos.edit", "id": id, "portrait": [{ "person": 1, "skin": { "smooth": 30, "blemishes": 50 } }] }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); v };
    assert!(d.photos_agent(parse(&serde_json::to_vec(&smooth(json!({}))).unwrap()).unwrap(), "test", &Grant::read_only(), None, &mut |_| Ok(true)).is_err());
    let said = program(smooth(json!({ "preview": true }))).unwrap();
    assert!(said["portrait"] == json!([{ "person": 1, "skin": { "smooth": 30, "blemishes": 50 } }]), "{said}");
    assert!(stored().is_empty());
    let said = program(smooth(json!({}))).unwrap();
    assert!(said["edit"] != 0);
    // now it is stored: in the records of the copy it made, sealed as all of them are
    let made = said["id"].as_str().unwrap().to_string();
    assert_ne!(made, id);
    let kept = stored();
    assert!(!kept.is_empty() && kept.iter().all(|f| f.contains(&made)), "{kept:?}");
    let edits = ask(json!({ "do": "edits", "id": made })).unwrap();
    assert!(edits["edits"]["tools"]["portrait"]["people"][0]["found"]["face"].is_object());
    // and drawn from there, with nobody looked for again
    ask(json!({ "do": "deepDone", "id": id })).unwrap();
    assert_eq!(held(&d), 0, "let go with the editor");
    ask(json!({ "do": "look", "id": made, "recipe": edits["edits"] })).unwrap();
    assert!(program(json!({ "do": "photos.edit", "id": made, "portrait": [{ "person": 1, "teeth": { "white": 20 } }] })).is_ok());
    assert_eq!(asked(), was);

    // hidden: no program, and not the window until Hidden is open
    let hidden = || ask(json!({ "do": "portraitPeople", "id": secret }));
    assert!(program(json!({ "do": "photos.faces", "id": secret })).is_err() && hidden().is_err());
    d.photos_open_hidden(&pin()).unwrap();
    ask(json!({ "do": "open", "view": "hidden" })).unwrap();
    assert!(program(json!({ "do": "photos.faces", "id": secret })).unwrap_err().contains("no such photo"));
    assert_eq!(asked(), was, "opening Hidden looks for nobody");
    hidden().unwrap();
    assert_eq!((asked(), held(&d)), (was + 1, 1));
    d.photos_close_hidden().unwrap();
    assert!(held(&d) == 0 && hidden().is_err());

    // and with the lock
    ask(json!({ "do": "portraitPeople", "id": id })).unwrap();
    d.lock(Why::Asked);
    assert!(ask(json!({ "do": "portraitPeople", "id": id })).is_err() && held(&d) == 0);
    d.unlock(pin().as_ref().map(|s| s.as_str())).unwrap();
    assert_eq!(held(&d), 0);

    // the models themselves, where the test is given them
    if let Some(folder) = std::env::var_os("COMMONTY_TEST_PORTRAIT_MODELS") {
        real(&d, folder.as_ref());
        assert!(ask(json!({ "do": "portrait" })).unwrap()["ready"] == true);
        let by = program(json!({ "do": "photos.faces", "id": id })).unwrap();
        let near = |k: &str| (by["people"][0]["face"][k].as_f64().unwrap() - p["face"][k].as_f64().unwrap()).abs() < 0.05;
        assert!(by["people"].as_array().unwrap().len() == 1 && ["x", "y", "w", "h"].iter().all(|k| near(k)), "{by} {faces}");
    }

    // gone with the photo it is on
    ask(json!({ "do": "trash", "id": made })).unwrap();
    d.photos_open_hidden(&pin()).unwrap();
    ask(json!({ "do": "emptyTrash" })).unwrap();
    assert_eq!(stored(), Vec::<String>::new(), "nothing found outlives its photo");
}
