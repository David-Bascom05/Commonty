//! One collage of two people, through the app's own path: a users service,
//! two boxes, and a device of each.
use crate::e2e_collage::ask;
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;

fn picture(n: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 400 + u32::from(n) * 40, |x, y| image::Rgb([x as u8, y as u8, n * 40]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

#[test]
fn two_people_make_one_collage_and_nothing_either_does_is_lost() {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let signed_up = |name: &str| {
        let dir = tmp.path().join(name);
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: vec![],
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let (ann, ravi) = (signed_up("ann"), signed_up("ravi"));
    // each has boxes of their own, which the other's device knows too
    for (k, d) in [&ann, &ravi].into_iter().enumerate() {
        for n in 1..=2u8 {
            let key = SigningKey::from_bytes(&[20 + 10 * k as u8 + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, owner_key, names_key, &url);
            let path = serve_box(&rt, &tmp.path().join(format!("box{k}{n}")), Kind::Plain, d.test_storage_root(), gate, key);
            let b = BoxRec { place: place_id(&public), path, region: format!("r{k}{n}"), home: format!("h{k}{n}"), name: format!("box {k}{n}") };
            for to in if k == 0 { vec![&ann, &ravi] } else { vec![&ravi] } {
                to.with_client_mut(|c| { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; to.net.connect(c); Ok(()) }).unwrap();
            }
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let ids: Vec<String> = ann.photos_add((1..=6).map(|n| (format!("{n}.jpg"), picture(n), 1_700_000_000 + i64::from(n))).collect()).unwrap()
        .as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    let album = ask(&ann, json!({ "do": "sharedNew", "org": family, "name": "Lake" }))["album"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    assert!(ravi.photos(&json!({ "do": "sharedSync", "album": album })).is_err());
    ask(&ann, json!({ "do": "sharedAdd", "album": album, "ids": ids[..5] }));
    assert_eq!(ask(&ravi, json!({ "do": "sharedSync", "album": album }))["entries"].as_array().unwrap().len(), 5);
    ask(&ann, json!({ "do": "sharedSync", "album": album }));

    let on = |mut v: Value| { v["together"] = json!(album); v };
    // ann begins; a photo of hers that is not in the album goes in none
    assert!(ann.photos(&on(json!({ "do": "collageNew", "ids": [ids[5]] }))).is_err());
    let new = ask(&ann, on(json!({ "do": "collageNew", "ids": ids[..3], "title": "Lake", "size": "square" })));
    let id = new["id"].clone();
    let begun = ask(&ann, on(json!({ "do": "collageSave", "id": id, "was": null, "collage": new["collage"] })))["collage"].clone();
    // ravi sees it, and has its photos, which are in no library of his
    let list = ask(&ravi, on(json!({ "do": "collagesTogether", "now": true })));
    assert!(list[0]["id"] == id && list[0]["title"] == "Lake" && list[0]["photos"] == 3, "{list}");
    let kept = ask(&ravi, on(json!({ "do": "collagesTogether" })));
    assert!(kept[0]["id"] == id && kept[0]["collage"]["pages"][0]["tiles"].as_array().unwrap().len() == 3, "there at once, as last seen");
    let his = ask(&ravi, on(json!({ "do": "collageOpen", "id": id })))["collage"].clone();
    assert_eq!(his["pages"], begun["pages"]);
    assert_eq!(ask(&ravi, on(json!({ "do": "collagePhoto", "tile": his["pages"][0]["tiles"][0], "long": 300 })))["width"], 300);
    assert!(ravi.photos(&json!({ "do": "collagePhoto", "tile": his["pages"][0]["tiles"][0], "long": 300 })).is_err(), "not without the album");

    // both at once, each from the same one, over and over
    let (page, tile) = (his["pages"][0]["id"].clone(), his["pages"][0]["tiles"][1]["id"].clone());
    let add = |d: &Device, c: &Value, photo: &str| ask(d, on(json!({ "do": "collageChange", "collage": c, "change": { "do": "add", "page": page }, "ids": [photo] })))["collage"].clone();
    let save = |d: &Device, was: &Value, to: &Value| ask(d, on(json!({ "do": "collageSave", "id": id, "was": was, "collage": to })))["collage"].clone();
    let mut a = add(&ann, &begun, &ids[3]);
    a["title"] = json!("Lake, by ann");
    let mut r = ask(&ravi, on(json!({ "do": "collageChange", "collage": his, "change": { "do": "remove", "page": page, "tile": tile } })))["collage"].clone();
    r = add(&ravi, &r, &ids[4]);
    // his own sticker, which ann has not
    let png = { let mut out = std::io::Cursor::new(Vec::new()); image::RgbaImage::from_pixel(40, 40, image::Rgba([200, 30, 30, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap(); out.into_inner() };
    let sticker = { use base64::Engine as _; ask(&ravi, json!({ "do": "stickerKeep", "picture": base64::engine::general_purpose::STANDARD.encode(png) }))["id"].clone() };
    let put = json!({ "id": "s1", "kind": "sticker", "of": sticker, "at": { "x": 0.5, "y": 0.5, "w": 0.2 } });
    r["pages"][0]["pieces"].as_array_mut().unwrap().push(put.clone());
    std::thread::scope(|s| {
        s.spawn(|| save(&ann, &begun, &a));
        s.spawn(|| save(&ravi, &his, &r));
    });
    let seen = |d: &Device| ask(d, on(json!({ "do": "collageOpen", "id": id })))["collage"].clone();
    let (now, also) = (seen(&ann), seen(&ravi));
    assert_eq!(now, also);
    let photos: Vec<&str> = now["pages"][0]["tiles"].as_array().unwrap().iter().map(|t| t["photo"].as_str().unwrap()).collect();
    assert!(photos.len() == 4 && [&ids[3], &ids[4]].iter().all(|p| photos.contains(&p.as_str())) && !now["pages"][0]["tiles"].as_array().unwrap().iter().any(|t| t["id"] == tile), "{photos:?}");
    assert_eq!(now["title"], "Lake, by ann");
    // the sticker is drawn on her device too, and saved in her file
    let drawn = ask(&ann, on(json!({ "do": "collagePiece", "piece": put, "side": 200 })));
    assert!(drawn["width"].as_u64().unwrap() > 20, "{drawn}");
    let (name, jpeg) = ann.photos_download(&on(json!({ "collage": id, "as": "jpeg" }))).unwrap();
    assert!(name == "Lake, by ann.jpg" && jpeg.starts_with(&[0xFF, 0xD8]));
    // a photo taken out of the album is out of the collage
    ask(&ann, json!({ "do": "sharedRemove", "album": album, "ids": [ids[4]] }));
    assert_eq!(seen(&ravi)["pages"][0]["tiles"].as_array().unwrap().len(), 3);
    // taken out by one, it is gone for both
    ask(&ravi, on(json!({ "do": "collageRemove", "id": id })));
    assert!(ask(&ann, on(json!({ "do": "collagesTogether", "now": true }))).as_array().unwrap().is_empty());
    rt.shutdown_background();
}
