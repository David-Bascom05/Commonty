//! What a person does in Photos is kept at once while a sync holds the client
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
fn what_a_person_does_in_photos_never_waits_for_a_sync() {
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
    let added = laptop.photos_add(vec![("beach.jpg".into(), jpeg(60), 1_700_000_000), ("hill.jpg".into(), jpeg(200), 1_700_000_100)]).unwrap();
    let (id, other) = (added[0]["id"].as_str().unwrap().to_string(), added[1]["id"].as_str().unwrap().to_string());
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let album = "a".repeat(32);
    ask(serde_json::json!({ "do": "albumNew", "album": "b".repeat(32), "name": "Before" })).unwrap();
    let names = |v: serde_json::Value| v.as_array().unwrap().iter().map(|a| (a["name"].as_str().unwrap().to_string(), a["count"].as_u64().unwrap())).collect::<std::collections::BTreeSet<_>>();

    // a sync holds the client and does not give it back while the person works
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        for action in [
            serde_json::json!({ "do": "albumNew", "album": album, "name": "Trip" }),
            serde_json::json!({ "do": "albumAdd", "album": album, "ids": [id, other] }),
            serde_json::json!({ "do": "albumRemove", "album": album, "ids": [other] }),
            serde_json::json!({ "do": "albumDelete", "album": "b".repeat(32) }),
            serde_json::json!({ "do": "favourite", "id": id, "on": true }),
            serde_json::json!({ "do": "caption", "id": id, "text": "the beach" }),
            serde_json::json!({ "do": "trash", "id": other }),
        ] {
            ask(action.clone()).unwrap_or_else(|e| panic!("{action}: {e}"));
        }
        // and all of it shows at once
        assert_eq!(names(ask(serde_json::json!({ "do": "albums" })).unwrap()), [("Trip".to_string(), 1)].into());
        assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 1);
        assert_eq!(ask(serde_json::json!({ "do": "details", "id": id })).unwrap()["caption"], "the beach");
    });
    assert!(took < std::time::Duration::from_secs(1), "ten actions took {took:?} of work ({wall:?} by the wall clock)");

    // the sync over, the client took it all in: read again from storage
    assert!(!laptop.changes_waiting(), "not taken in");
    crate::photos::close_library(&laptop);
    assert_eq!(names(ask(serde_json::json!({ "do": "albums" })).unwrap()), [("Trip".to_string(), 1)].into());
    assert_eq!(ask(serde_json::json!({ "do": "details", "id": id })).unwrap()["caption"], "the beach");
    assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 1);
    laptop.with_client(|c| { assert!(c.list().iter().all(|l| !l.name.contains("(conflict from "))); Ok(()) }).unwrap();
}
