//! A person's own albums are saved on the device first (photos_saves.rs): a
//! sync holding the client neither refuses nor delays them, they are there
//! after the library is closed and opened again, and the other device gets
//! them.
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_app_authn::Fake;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

fn jpeg(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, shade]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

#[test]
fn photos_albums_never_wait_for_a_sync_and_reach_the_other_device() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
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
    let ids: Vec<String> = laptop.photos_add((0..3).map(|i| (format!("{i}.jpg"), jpeg(40 + 80 * i), 1_700_000_000 + i64::from(i) * 100)).collect())
        .unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    let ask = |v: Value| laptop.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}"));
    let album = "a1".repeat(16);
    let gone = "b2".repeat(16);
    let order = |v: &Value| v["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();

    // made, named, filled, described and put in order with the client away
    with_a_sync_out(&laptop, || {
        ask(json!({ "do": "albumNew", "album": album, "name": "New album" }));
        ask(json!({ "do": "albumEdit", "album": album, "name": "Acadia" }));
        ask(json!({ "do": "albumAdd", "album": album, "ids": ids }));
        assert_eq!(order(&ask(json!({ "do": "album", "album": album }))), ids, "oldest first");
        let by_hand = [&ids[2], &ids[0], &ids[1]];
        ask(json!({ "do": "albumOrder", "album": album, "ids": by_hand }));
        ask(json!({ "do": "albumEdit", "album": album, "about": "Cabin", "cover": ids[1] }));
        let v = ask(json!({ "do": "album", "album": album }));
        assert_eq!((v["name"].as_str(), v["about"].as_str(), v["cover"].as_str(), v["manual"].as_bool()),
            (Some("Acadia"), Some("Cabin"), Some(ids[1].as_str()), Some(true)));
        assert_eq!(order(&v), by_hand.map(String::clone));
        ask(json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
        // and one made and deleted meanwhile
        ask(json!({ "do": "albumNew", "album": gone, "name": "Not for long" }));
        ask(json!({ "do": "albumEdit", "album": gone, "about": "x" }));
        ask(json!({ "do": "albumDelete", "album": gone }));
        assert_eq!(ask(json!({ "do": "albums" })).as_array().unwrap().len(), 1);
        assert!(!laptop.saves("photos").waiting().is_empty(), "nothing has been sent");
        // closed and opened again, and read again from storage, before
        // anything is sent: still as it was left
        crate::photos::close_library(&laptop);
        ask(json!({ "do": "refresh" }));
        let list = ask(json!({ "do": "albums" }));
        assert_eq!((list.as_array().unwrap().len(), list[0]["name"].as_str(), list[0]["count"].as_u64()), (1, Some("Acadia"), Some(2)));
        assert_eq!(order(&ask(json!({ "do": "album", "album": album }))), [ids[2].clone(), ids[1].clone()]);
    });

    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let there = |want: &dyn Fn(&Value) -> bool| {
        let began = Instant::now();
        loop {
            phone.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
            let v = phone.photos(&json!({ "do": "album", "album": album }));
            if v.as_ref().is_ok_and(want) { break; }
            assert!(began.elapsed() < Duration::from_secs(60), "never on the phone: {v:?}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    there(&|v| v["name"] == "Acadia" && v["about"] == "Cabin" && order(v) == [ids[2].clone(), ids[1].clone()]);
    assert_eq!(phone.photos(&json!({ "do": "albums" })).unwrap().as_array().unwrap().len(), 1, "the deleted one stayed deleted");
    // the phone's change reaches the laptop
    phone.photos(&json!({ "do": "albumEdit", "album": album, "name": "Maine" })).unwrap();
    let sending = Arc::new(phone);
    let loops = sending.clone();
    std::thread::spawn(move || loops.upload_loop());
    let began = Instant::now();
    while ask(json!({ "do": "album", "album": album }))["name"] != "Maine" {
        assert!(began.elapsed() < Duration::from_secs(60), "the phone's name never came");
        laptop.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
        std::thread::sleep(Duration::from_millis(200));
    }
    // sent long ago, then deleted while a sync runs: gone at once, and on
    // the phone too
    with_a_sync_out(&laptop, || {
        ask(json!({ "do": "albumDelete", "album": album }));
        // taken back as it was, then deleted again
        ask(json!({ "do": "albumRestore", "album": album }));
        let v = ask(json!({ "do": "album", "album": album }));
        assert_eq!((v["name"].as_str(), v["about"].as_str(), v["manual"].as_bool()), (Some("Maine"), Some("Cabin"), Some(true)));
        assert_eq!(order(&v), [ids[2].clone(), ids[1].clone()]);
        ask(json!({ "do": "albumDelete", "album": album }));
        ask(json!({ "do": "refresh" }));
        assert!(ask(json!({ "do": "albums" })).as_array().unwrap().is_empty());
    });
    let began = Instant::now();
    loop {
        sending.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
        if sending.photos(&json!({ "do": "albums" })).unwrap().as_array().unwrap().is_empty() { break; }
        assert!(began.elapsed() < Duration::from_secs(60), "still on the phone");
        std::thread::sleep(Duration::from_millis(200));
    }
}

// an unlocked laptop with a box, and three photos on it
fn laptop_with_photos() -> (World, Arc<Device>, String, Vec<String>) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    std::mem::forget(service);
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let ids = laptop.photos_add((0..3).map(|i| (format!("{i}.jpg"), jpeg(40 + 80 * i), 1_700_000_000 + i64::from(i) * 100)).collect())
        .unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    (w, laptop, recovery, ids)
}

// a box that answers each original only when told to
fn slow_box() -> (crate::photos::Fetch, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<bool>) {
    let (asked_tx, asked) = std::sync::mpsc::channel();
    let (answer, answers) = std::sync::mpsc::channel::<bool>();
    let fetch: crate::photos::Fetch = Box::new(move |d, at| {
        asked_tx.send(()).unwrap();
        if !answers.recv_timeout(Duration::from_secs(60)).unwrap_or(false) { return Err("the box did not answer".into()); }
        commonty_photos_store::library::read_original(&crate::photos::Store(d), at)
    });
    (fetch, asked, answer)
}

// `change` returns while something else still waits for its box
fn returns_at_once(what: &str, change: impl FnOnce() + Send + 'static) {
    let (done_tx, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || { change(); let _ = done_tx.send(()); });
    done.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("{what} waited for the box"));
}

#[test]
fn photos_a_download_holds_nothing_up_and_says_what_it_did_not_save() {
    let (w, laptop, _, ids) = laptop_with_photos();
    let album = "c3".repeat(16);
    laptop.photos(&json!({ "do": "albumNew", "album": album, "name": "Before" })).unwrap();
    let into = w.tmp.path().join("saved");
    std::fs::create_dir(&into).unwrap();
    let state = || laptop.photos_download_state().unwrap();
    let ended = || {
        let began = Instant::now();
        while state()["running"] == true {
            assert!(began.elapsed() < Duration::from_secs(30), "never ended: {}", state());
            std::thread::sleep(Duration::from_millis(5));
        }
        state()
    };
    let files = || std::fs::read_dir(&into).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<std::collections::BTreeSet<_>>();

    let (fetch, asked, answer) = slow_box();
    assert_eq!(laptop.photos_download_from(&json!({ "ids": ids }), into.clone(), fetch).unwrap(), 3);
    asked.recv_timeout(Duration::from_secs(30)).unwrap();
    let (d, a, one) = (laptop.clone(), album.clone(), ids[0].clone());
    returns_at_once("a rename, an album change and an upload", move || {
        d.photos(&json!({ "do": "albumEdit", "album": a, "name": "After" })).unwrap();
        d.photos(&json!({ "do": "albumAdd", "album": a, "ids": [one] })).unwrap();
        d.photos_add(vec![("new.jpg".into(), jpeg(7), 1_700_000_900)]).unwrap();
        assert_eq!(d.photos(&json!({ "do": "albums" })).unwrap()[0]["name"], "After");
    });
    assert_eq!((state()["running"].as_bool(), state()["done"].as_u64(), state()["total"].as_u64()), (Some(true), Some(0), Some(3)));
    // the second does not come: named, and the others saved
    for ok in [true, false, true] { answer.send(ok).unwrap(); }
    let v = ended();
    assert_eq!((v["done"].as_u64(), v["saved"].as_u64(), &v["failed"], v["stopped"].as_bool()), (Some(3), Some(2), &json!(["1.jpg"]), Some(false)));
    assert_eq!(files(), ["0.jpg", "2.jpg"].map(String::from).into());
    assert_eq!(std::fs::read(into.join("2.jpg")).unwrap(), jpeg(200));

    // stopped while a file is on its way: it is not written, nor the rest
    for f in files() { std::fs::remove_file(into.join(f)).unwrap(); }
    let (fetch, asked, answer) = slow_box();
    laptop.photos_download_from(&json!({ "ids": ids }), into.clone(), fetch).unwrap();
    asked.recv_timeout(Duration::from_secs(30)).unwrap();
    laptop.photos_download_stop().unwrap();
    let v = state();
    assert_eq!((v["running"].as_bool(), v["stopped"].as_bool()), (Some(false), Some(true)));
    answer.send(true).unwrap();
    assert!(asked.recv_timeout(Duration::from_secs(30)).is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Disconnected), "it went on");
    assert!(files().is_empty());

    // one original, the same
    let (fetch, asked, answer) = slow_box();
    let (d, one) = (laptop.clone(), ids[2].clone());
    let single = std::thread::spawn(move || d.photos_original_from(&json!({ "id": one }), fetch));
    asked.recv_timeout(Duration::from_secs(30)).unwrap();
    let (d, a) = (laptop.clone(), album.clone());
    returns_at_once("a rename", move || { d.photos(&json!({ "do": "albumEdit", "album": a, "name": "Again" })).unwrap(); });
    answer.send(true).unwrap();
    assert_eq!(single.join().unwrap().unwrap().0, "2.jpg");
}

// a photo with a blur goes out of an album as Download gives one alone: with
// its edits, and named as not saved where they cannot be read
#[test]
fn photos_an_album_is_downloaded_with_its_edits() {
    use commonty_photos_store::Blobs as _;
    let (w, laptop, _, ids) = laptop_with_photos();
    let recipe = json!({ "crop": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5 }, "filter": { "name": "Mono", "strength": 1.0 } });
    laptop.photos(&json!({ "do": "edit", "id": ids[1], "recipe": recipe })).unwrap();
    let save = |to: &str| {
        let into = w.tmp.path().join(to);
        std::fs::create_dir(&into).unwrap();
        laptop.photos_download_start(&json!({ "ids": ids }), into.clone()).unwrap();
        let began = Instant::now();
        let v = loop {
            let v = laptop.photos_download_state().unwrap();
            if v["running"] == false { break v; }
            assert!(began.elapsed() < Duration::from_secs(30), "never ended: {v}");
            std::thread::sleep(Duration::from_millis(5));
        };
        let mut names: Vec<String> = std::fs::read_dir(&into).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        (into, names, v["failed"].clone())
    };
    let (into, names, failed) = save("first");
    assert_eq!((names, failed), (["0.jpg", "1-edited.jpg", "2.jpg"].map(String::from).to_vec(), json!([])));
    let i = image::open(into.join("1-edited.jpg")).unwrap();
    assert_eq!((i.width(), i.height()), (32, 24));
    let (store, record) = (crate::photos::Store(&laptop), format!("photos/marks/{}", ids[1]));
    store.put(&record, b"not a record").unwrap();
    let (_, names, failed) = save("second");
    assert_eq!((names, failed), (["0.jpg", "2.jpg"].map(String::from).to_vec(), json!(["1.jpg"])));
}

#[test]
fn photos_a_wrong_cover_changes_nothing() {
    let (_w, laptop, _, ids) = laptop_with_photos();
    let album = "d4".repeat(16);
    laptop.photos(&json!({ "do": "albumNew", "album": album, "name": "Before" })).unwrap();
    for bad in [json!({ "name": "After", "cover": ids[0] }), json!({ "name": "  ", "about": "x" })] {
        let mut ask = bad.clone();
        ask["do"] = json!("albumEdit");
        ask["album"] = json!(album);
        assert!(laptop.photos(&ask).is_err(), "{bad}");
        let v = laptop.photos(&json!({ "do": "album", "album": album })).unwrap();
        assert_eq!((v["name"].as_str(), v["about"].as_str()), (Some("Before"), Some("")), "{bad}");
    }
}

// the laptop's change not yet sent, and a newer one from the phone already
// in storage: the next change on the laptop takes both in
#[test]
fn photos_an_album_changed_on_two_devices_is_never_refused() {
    let (mut w, laptop, recovery, _) = laptop_with_photos();
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let phone = Arc::new(w.device("phone"));
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let sending = phone.clone();
    std::thread::spawn(move || sending.upload_loop());
    let album = "e5".repeat(16);
    let name = |d: &Device| d.photos(&json!({ "do": "album", "album": album })).map(|v| v["name"].as_str().unwrap_or_default().to_string());
    let comes = |want: &str| {
        let began = Instant::now();
        while name(&laptop).as_deref() != Ok(want) {
            assert!(began.elapsed() < Duration::from_secs(60), "{want} never came: {:?}", name(&laptop));
            laptop.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    phone.photos(&json!({ "do": "albumNew", "album": album, "name": "Phone" })).unwrap();
    comes("Phone");
    // the laptop sends nothing from here on
    laptop.photos(&json!({ "do": "albumEdit", "album": album, "name": "Laptop" })).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    phone.photos(&json!({ "do": "albumEdit", "album": album, "name": "Zebra" })).unwrap();
    comes("Zebra");
    laptop.photos(&json!({ "do": "albumEdit", "album": album, "name": "Last" })).unwrap();
    assert_eq!(name(&laptop).unwrap(), "Last");
}

/// A laptop and a phone of one person, both holding the album "Start" of the
/// first two of three photos, and sending only when told.
struct Two { w: World, laptop: Device, phone: Device, ids: Vec<String>, album: String }

impl Two {
    fn new() -> Two {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let (admin, admin_public) = ssh_key(tmp.path());
        std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
        std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
        let owner = [3; 32];
        let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
        std::mem::forget(service);
        let url = format!("http://{addr}");
        let mut w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
            key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
        let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
        let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
        let laptop = w.device("laptop");
        laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
        let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
        laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
        let ids: Vec<String> = laptop.photos_add((0..3).map(|i| (format!("{i}.jpg"), jpeg(40 + 80 * i), 1_700_000_000 + i64::from(i) * 100)).collect())
            .unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
        let album = "c3".repeat(16);
        laptop.photos(&json!({ "do": "albumNew", "album": album, "name": "Start" })).unwrap();
        laptop.photos(&json!({ "do": "albumAdd", "album": album, "ids": ids[..2] })).unwrap();
        send(&laptop);
        w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
        let phone = w.device("phone");
        phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
        take(&phone);
        phone.photos(&json!({ "do": "refresh" })).unwrap();
        assert_eq!(phone.photos(&json!({ "do": "album", "album": album })).unwrap()["name"], "Start");
        Two { w, laptop, phone, ids, album }
    }

    fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}")) }

    /// Its name and photos, as `d` shows the album.
    fn shows(&self, d: &Device) -> (String, Vec<String>) {
        let v = Two::ask(d, json!({ "do": "album", "album": self.album }));
        let mut ids: Vec<String> = v["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect();
        ids.sort();
        (v["name"].as_str().unwrap().to_string(), ids)
    }

    fn want(&self, name: &str, photos: &[usize]) -> (String, Vec<String>) {
        let mut ids: Vec<String> = photos.iter().map(|i| self.ids[*i].clone()).collect();
        ids.sort();
        (name.to_string(), ids)
    }
}

fn send(d: &Device) {
    d.saves("photos").give_now().unwrap();
    d.with_client_mut(|c| { c.flush().map_err(|e| e.to_string())?; c.sync().map(drop).map_err(|e| e.to_string()) }).unwrap();
}

fn take(d: &Device) {
    d.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
}

#[test]
fn a_rename_not_yet_sent_stays_when_the_other_device_adds_a_photo() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Mine" }));
    Two::ask(&two.phone, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(&two.phone);
    take(a);
    assert_eq!(two.shows(a), two.want("Mine", &[0, 1, 2]));
    // and one more change after
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[2]] }));
    assert_eq!(two.shows(a), two.want("Mine", &[0, 1]));
    send(a);
    take(&two.phone);
    Two::ask(&two.phone, json!({ "do": "refresh" }));
    assert_eq!(two.shows(&two.phone), two.want("Mine", &[0, 1]));
}

#[test]
fn a_photo_removed_and_not_yet_sent_stays_out_when_the_other_device_adds_one() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
    Two::ask(&two.phone, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(&two.phone);
    take(a);
    assert_eq!(two.shows(a), two.want("Start", &[1, 2]));
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Later" }));
    assert_eq!(two.shows(a), two.want("Later", &[1, 2]));
    send(a);
    take(&two.phone);
    Two::ask(&two.phone, json!({ "do": "refresh" }));
    assert_eq!(two.shows(&two.phone), two.want("Later", &[1, 2]));
}

// the open library has read each device's own change before the other's comes,
// as it does whenever a sync falls between: it reads the album again all the same
#[test]
fn an_open_album_shows_what_comes_while_its_own_change_is_on_its_way() {
    let two = Two::new();
    let (a, b, album, ids) = (&two.laptop, &two.phone, &two.album, &two.ids);
    let read = |d: &Device| { Two::ask(d, json!({ "do": "refresh" })); };
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Mine" }));
    read(a);
    Two::ask(b, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(b);
    read(b);
    take(a);
    read(a);
    assert_eq!(two.shows(a), two.want("Mine", &[0, 1, 2]), "not sent yet");
    send(a);
    take(b);
    read(b);
    assert_eq!(two.shows(b), two.want("Mine", &[0, 1, 2]), "sent, not marked so yet");
}

// both devices' changes are sent, each made on the album as it was before the
// other's: whoever reads it joins them by that, not by which text is greater
#[test]
fn what_two_devices_changed_is_kept_once_both_are_sent() {
    let two = Two::new();
    let (a, b, album, ids) = (&two.laptop, &two.phone, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Mine" }));
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
    Two::ask(b, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(b);
    send(a);
    take(b);
    for d in [a, b] {
        Two::ask(d, json!({ "do": "refresh" }));
        assert_eq!(two.shows(d), two.want("Mine", &[1, 2]));
    }
    // and written so with the next change
    Two::ask(b, json!({ "do": "albumRemove", "album": album, "ids": [ids[1]] }));
    assert_eq!(two.shows(b), two.want("Mine", &[2]));
    send(b);
    take(a);
    Two::ask(a, json!({ "do": "refresh" }));
    assert_eq!(two.shows(a), two.want("Mine", &[2]));
}

// the laptop's rename is sent, one more change of its own waits, and then the
// phone's comes, made before the rename
#[test]
fn a_change_sent_stays_when_one_more_waits_and_an_older_one_comes() {
    let two = Two::new();
    let (a, b, album, ids) = (&two.laptop, &two.phone, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Mine" }));
    send(a);
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
    Two::ask(b, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(b);
    take(a);
    assert_eq!(two.shows(a), two.want("Mine", &[1, 2]));
    // the phone's photo taken out again here: the phone's next change, made
    // without knowing, does not bring it back
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[2]] }));
    Two::ask(b, json!({ "do": "albumRemove", "album": album, "ids": [ids[1]] }));
    send(b);
    take(a);
    assert_eq!(two.shows(a), two.want("Mine", &[]));
}

#[test]
fn an_album_past_what_one_save_holds_can_still_be_changed() {
    use commonty_photos_store::{joined, library::Blobs};
    let two = Two::new();
    let store = crate::photos::Store(&two.laptop);
    let name = format!("{}{}", commonty_photos_store::library::ALBUMS, "d4".repeat(16));
    let album = |title: &str, n: usize| serde_json::to_vec(&json!({ "name": title, "created": 1,
        "items": (0..n).map(|i| format!("{i:064x}")).collect::<Vec<_>>() })).unwrap();
    let is = |title: &str, n: usize| {
        let v: Value = serde_json::from_slice(&store.get(&name).unwrap()).unwrap();
        assert_eq!((v["name"].as_str(), v["items"].as_array().unwrap().len()), (Some(title), n));
    };
    store.put(&name, &album("small", 10)).unwrap();
    // past a save's limit, over a text still waiting; then changed again
    for title in ["large", "renamed"] {
        let new = album(title, 16_000);
        assert!(new.len() > commonty_app_device::saves::MOST_BYTES);
        store.update(&name, joined::album, &mut |now| { assert!(now.is_some()); Ok(Some(new.clone())) }).unwrap();
        is(title, 16_000);
    }
    // and back under it
    store.update(&name, joined::album, &mut |_| Ok(Some(album("small again", 10)))).unwrap();
    is("small again", 10);
}

/// What core's saves holds on this device, by file.
fn save_files(d: &Device) -> std::collections::BTreeSet<std::path::PathBuf> {
    std::fs::read_dir(d.storage_dir().join("saves")).unwrap().map(|e| e.unwrap().path()).collect()
}

#[cfg(unix)]
#[test]
fn an_undo_that_failed_can_be_tried_again() {
    let two = Two::new();
    let (a, album) = (&two.laptop, &two.album);
    // what is in the way comes and goes in one step each time: a refresh
    // behind the test never finds the saves gone, which no device has
    let put_in_place = |target: &std::path::Path, at: &std::path::Path| {
        let link = two.w.tmp.path().join("link");
        std::os::unix::fs::symlink(target, &link).unwrap();
        std::fs::rename(&link, at).unwrap();
    };
    let (saves, away) = (a.storage_dir().join("saves"), two.w.tmp.path().join("saves-away"));
    let in_the_way = two.w.tmp.path().join("in-the-way");
    std::fs::write(&in_the_way, b"no folder").unwrap();
    std::fs::rename(&saves, &away).unwrap();
    put_in_place(&away, &saves);
    let before = save_files(a);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Cabin" }));
    let details = save_files(a).difference(&before).next().cloned().expect("the details' save");
    Two::ask(a, json!({ "do": "albumDelete", "album": album }));
    // nothing can be written for a moment
    put_in_place(&in_the_way, &saves);
    assert!(a.photos(&json!({ "do": "albumRestore", "album": album })).is_err());
    put_in_place(&away, &saves);
    Two::ask(a, json!({ "do": "albumRestore", "album": album }));
    let v = Two::ask(a, json!({ "do": "album", "album": album }));
    assert_eq!((v["name"].as_str(), v["about"].as_str()), (Some("Start"), Some("Cabin")));
    // the album goes, but its details cannot be let go: Undo is still there
    let aside = two.w.tmp.path().join("details-aside");
    std::fs::copy(&details, &aside).unwrap();
    put_in_place(two.w.tmp.path(), &details);
    assert!(a.photos(&json!({ "do": "albumDelete", "album": album })).is_err());
    assert!(Two::ask(a, json!({ "do": "albums" })).as_array().unwrap().is_empty());
    std::fs::rename(&aside, &details).unwrap();
    Two::ask(a, json!({ "do": "albumRestore", "album": album }));
    let v = Two::ask(a, json!({ "do": "album", "album": album }));
    assert_eq!((v["name"].as_str(), v["about"].as_str()), (Some("Start"), Some("Cabin")));
}
