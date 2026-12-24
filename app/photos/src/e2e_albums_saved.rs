//! A person's own albums are saved on the device first (photos_saves.rs): a
//! sync holding the client neither refuses nor delays them, they are there
//! after the library is closed and opened again, and the other device gets
//! them.
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_app_authn::Fake;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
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
    // the originals of what is in it, into a folder
    let into = w.tmp.path().join("saved");
    std::fs::create_dir(&into).unwrap();
    assert_eq!(laptop.photos_save_originals(&json!({ "ids": [ids[2], ids[1]] }), &into).unwrap(), 2);
    assert_eq!(std::fs::read(into.join("2.jpg")).unwrap(), jpeg(200));
    assert_eq!(std::fs::read(into.join("1.jpg")).unwrap(), jpeg(120));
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
