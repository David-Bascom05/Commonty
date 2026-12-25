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
struct Two { _w: World, laptop: Device, phone: Device, ids: Vec<String>, album: String }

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
        Two { _w: w, laptop, phone, ids, album }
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

// some 16,000 photos, past 1 MiB: saved like any other album
#[test]
fn a_very_large_album_is_changed_without_waiting_for_a_sync() {
    use commonty_photos_store::library::Blobs;
    let two = Two::new();
    let (a, album) = (&two.laptop, "d4".repeat(16));
    let items: Vec<String> = (0..16_000).map(|i| format!("{i:064x}")).collect();
    let large = serde_json::to_vec(&json!({ "name": "Large", "created": 1, "items": items })).unwrap();
    assert!(large.len() > 1 << 20);
    crate::photos::Store(a).put(&format!("{}{album}", commonty_photos_store::library::ALBUMS), &large).unwrap();
    Two::ask(a, json!({ "do": "refresh" }));
    with_a_sync_out(a, || {
        for name in ["Renamed", "Again"] {
            Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": name }));
            assert_eq!(Two::ask(a, json!({ "do": "album", "album": album }))["name"], name);
        }
    });
}

#[test]
fn an_undo_that_failed_can_be_tried_again() {
    use commonty_photos_store::library::Blobs;
    let two = Two::new();
    let (a, album) = (&two.laptop, &two.album);
    let (store, name) = (crate::photos::Store(a), format!("{}{album}", commonty_photos_store::library::ALBUMS));
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Cabin" }));
    Two::ask(a, json!({ "do": "albumDelete", "album": album }));
    // something that does not read is in the album's place for a moment
    store.put(&name, b"not an album").unwrap();
    assert!(a.photos(&json!({ "do": "albumRestore", "album": album })).is_err());
    store.delete(&name).unwrap();
    Two::ask(a, json!({ "do": "albumRestore", "album": album }));
    let v = Two::ask(a, json!({ "do": "album", "album": album }));
    assert_eq!((v["name"].as_str(), v["about"].as_str()), (Some("Start"), Some("Cabin")));
}

/// Both devices show the same name and photos, after all is sent and taken in.
fn both_show(two: &Two, want: (String, Vec<String>)) {
    send(&two.laptop);
    take(&two.phone);
    send(&two.phone);
    take(&two.laptop);
    for (d, who) in [(&two.laptop, "laptop"), (&two.phone, "phone")] {
        Two::ask(d, json!({ "do": "refresh" }));
        assert_eq!(two.shows(d), want, "{who}");
    }
}

#[test]
fn an_undo_before_the_removal_is_sent_keeps_the_album_on_both() {
    for changed in [false, true] {
        let two = Two::new();
        let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
        if changed {
            Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Cabin", "cover": ids[1] }));
            send(a);
        }
        Two::ask(a, json!({ "do": "albumDelete", "album": album }));
        Two::ask(a, json!({ "do": "albumRestore", "album": album }));
        assert_eq!(two.shows(a), two.want("Start", &[0, 1]), "at once, changed: {changed}");
        both_show(&two, two.want("Start", &[0, 1]));
        for d in [&two.laptop, &two.phone] {
            let v = Two::ask(d, json!({ "do": "album", "album": album }));
            let want = if changed { ("Cabin", Some(ids[1].as_str())) } else { ("", Some(ids[0].as_str())) };
            assert_eq!((v["about"].as_str().unwrap(), v["cover"].as_str()), want, "changed: {changed}");
        }
    }
}

#[test]
fn an_undo_keeps_the_photo_the_other_device_added_to_the_deleted_album() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumDelete", "album": album }));
    Two::ask(&two.phone, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(&two.phone);
    take(a);
    Two::ask(a, json!({ "do": "albumRestore", "album": album }));
    both_show(&two, two.want("Start", &[0, 1, 2]));
}

#[test]
fn an_album_edited_while_the_other_device_deleted_it_comes_back_whole() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Cabin", "cover": ids[1] }));
    Two::ask(a, json!({ "do": "albumOrder", "album": album, "ids": [ids[1], ids[0]] }));
    send(a);
    take(&two.phone);
    Two::ask(&two.phone, json!({ "do": "refresh" }));
    Two::ask(&two.phone, json!({ "do": "albumEdit", "album": album, "name": "Theirs" }));
    Two::ask(a, json!({ "do": "albumDelete", "album": album }));
    send(a);
    both_show(&two, two.want("Theirs", &[0, 1]));
    for d in [&two.laptop, &two.phone] {
        let v = Two::ask(d, json!({ "do": "album", "album": album }));
        assert_eq!((v["about"].as_str(), v["cover"].as_str(), v["manual"].as_bool()), (Some("Cabin"), Some(ids[1].as_str()), Some(true)));
    }
}

// the laptop has taken in the phone's first change and not sent its own when
// the phone makes a second
#[test]
fn a_second_change_from_the_phone_undoes_nothing_not_yet_sent_here() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
    Two::ask(&two.phone, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(&two.phone);
    take(a);
    assert_eq!(two.shows(a), two.want("Start", &[1, 2]));
    Two::ask(&two.phone, json!({ "do": "albumEdit", "album": album, "name": "Newer" }));
    send(&two.phone);
    take(a);
    assert_eq!(two.shows(a), two.want("Newer", &[1, 2]));
    both_show(&two, two.want("Newer", &[1, 2]));
}

#[test]
fn a_description_written_on_one_device_and_a_cover_set_on_the_other_both_stay() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Cabin" }));
    Two::ask(&two.phone, json!({ "do": "albumEdit", "album": album, "cover": ids[1] }));
    send(&two.phone);
    take(a);
    both_show(&two, two.want("Start", &[0, 1]));
    for d in [&two.laptop, &two.phone] {
        let v = Two::ask(d, json!({ "do": "album", "album": album }));
        assert_eq!((v["about"].as_str(), v["cover"].as_str()), (Some("Cabin"), Some(ids[1].as_str())), "{v}");
    }
}

#[test]
fn of_two_descriptions_written_at_once_both_devices_show_the_later_and_keep_the_other() {
    let two = Two::new();
    let (a, album) = (&two.laptop, &two.album);
    Two::ask(&two.phone, json!({ "do": "albumEdit", "album": album, "about": "Zebra, written first" }));
    // the time of a description is in whole seconds
    std::thread::sleep(Duration::from_millis(1050));
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "about": "Apple, written later" }));
    send(&two.phone);
    take(a);
    both_show(&two, two.want("Start", &[0, 1]));
    for d in [&two.laptop, &two.phone] {
        let v = Two::ask(d, json!({ "do": "album", "album": album }));
        assert_eq!((v["about"].as_str(), &v["earlier"]), (Some("Apple, written later"), &json!(["Zebra, written first"])), "{v}");
    }
}

#[test]
fn an_order_made_by_hand_on_one_device_stays_when_the_other_adds_a_photo() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    let order = |d: &Device| Two::ask(d, json!({ "do": "album", "album": album }))["entries"].as_array().unwrap().iter()
        .map(|e| e["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let was = order(a);
    let by_hand = [was[1].clone(), was[0].clone()];
    Two::ask(a, json!({ "do": "albumOrder", "album": album, "ids": by_hand }));
    Two::ask(&two.phone, json!({ "do": "albumAdd", "album": album, "ids": [ids[2]] }));
    send(&two.phone);
    take(a);
    both_show(&two, two.want("Start", &[0, 1, 2]));
    for d in [&two.laptop, &two.phone] {
        assert_eq!(order(d), [by_hand[0].clone(), by_hand[1].clone(), ids[2].clone()]);
    }
}

// a second copy that storage kept apart, as an older version leaves one
#[test]
fn a_change_to_an_album_with_a_conflict_copy_stays_on_screen() {
    let two = Two::new();
    let (a, album, ids) = (&two.laptop, &two.album, &two.ids);
    let name = format!("{}{album}", commonty_photos_store::library::ALBUMS);
    let theirs = json!({ "name": "Start", "created": 1, "items": [ids[2]] });
    a.with_client_mut(|c| c.put(&format!("{name} (conflict from phone)"), &serde_json::to_vec(&theirs).unwrap()).map(drop).map_err(|e| e.to_string())).unwrap();
    Two::ask(a, json!({ "do": "albumEdit", "album": album, "name": "Zoo" }));
    Two::ask(a, json!({ "do": "albumRemove", "album": album, "ids": [ids[0]] }));
    for _ in 0..2 {
        Two::ask(a, json!({ "do": "refresh" }));
        let (shown, has) = two.shows(a);
        assert_eq!((shown.as_str(), has.contains(&ids[0])), ("Zoo", false));
    }
}
