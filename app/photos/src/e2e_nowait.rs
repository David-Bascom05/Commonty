//! Each Photos action while a sync is held (app/actions.tsv)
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

#[test]
fn what_each_photos_action_does_while_a_sync_is_held() {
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

    let jpeg = |shade: u8| {
        let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
        out
    };
    // past what a small save takes: the original is kept the other way
    let mut big = jpeg(30);
    big.resize(2 << 20, 0);
    let late = vec![("sea.jpg".into(), big, 1_700_000_300)];
    let added = laptop.photos_add(vec![("beach.jpg".into(), jpeg(60), 1_700_000_000), ("hill.jpg".into(), jpeg(200), 1_700_000_100), ("old.jpg".into(), jpeg(120), 1_700_000_200)]).unwrap();
    let (id, other) = (added[0]["id"].as_str().unwrap().to_string(), added[1]["id"].as_str().unwrap().to_string());
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let album = "a".repeat(32);
    ask(serde_json::json!({ "do": "albumNew", "album": "b".repeat(32), "name": "Before" })).unwrap();

    let old = added[2]["id"].as_str().unwrap().to_string();
    ask(serde_json::json!({ "do": "trash", "id": old })).unwrap();
    let laptop = &laptop;
    during_a_held_sync(laptop, &["photos"], |does| {
        let mut ask = |action: serde_json::Value| {
            let name = action["do"].as_str().unwrap().to_string();
            does.act("photos", &name, move || laptop.photos(&action).map(drop));
        };
        ask(serde_json::json!({ "do": "session" }));
        ask(serde_json::json!({ "do": "open", "view": "timeline" }));
        ask(serde_json::json!({ "do": "summary" }));
        ask(serde_json::json!({ "do": "albums" }));
        ask(serde_json::json!({ "do": "places" }));
        ask(serde_json::json!({ "do": "details", "id": id }));
        ask(serde_json::json!({ "do": "ahead", "ids": [id], "fit": "160x100" }));
        ask(serde_json::json!({ "do": "albumNew", "album": album, "name": "Trip" }));
        ask(serde_json::json!({ "do": "albumAdd", "album": "b".repeat(32), "ids": [id, other] }));
        ask(serde_json::json!({ "do": "albumRemove", "album": "b".repeat(32), "ids": [other] }));
        ask(serde_json::json!({ "do": "albumDelete", "album": "b".repeat(32) }));
        ask(serde_json::json!({ "do": "favourite", "id": id, "on": true }));
        ask(serde_json::json!({ "do": "caption", "id": id, "text": "the beach" }));
        ask(serde_json::json!({ "do": "edit", "id": id, "recipe": null }));
        ask(serde_json::json!({ "do": "trashDays", "days": 30 }));
        ask(serde_json::json!({ "do": "trash", "id": other }));
        ask(serde_json::json!({ "do": "restore", "id": old }));
        ask(serde_json::json!({ "do": "hide", "id": id, "on": true }));
        ask(serde_json::json!({ "do": "emptyTrash" }));
        ask(serde_json::json!({ "do": "sharedList" }));
        does.act("photos", "add", move || laptop.photos_add(late).map(drop));
    });
}
