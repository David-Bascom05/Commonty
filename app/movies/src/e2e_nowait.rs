//! Each Movies action while a sync never returns (app/actions.tsv)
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

#[cfg(target_os = "linux")]
#[test]
fn what_each_movies_action_does_while_a_sync_never_returns() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [4; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [8; 32]).with_pin("1357")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    // two seconds of picture and no sound track at all
    let film = w.tmp.path().join("films").join("Quiet Test (2024).mp4");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25",
            "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]).arg(&film).status()
        .expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
    assert!(made.success());
    let second = film.with_file_name("Other Test (2023).mp4");
    std::fs::copy(&film, &second).unwrap();
    // one byte more: another file, another film
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&second).unwrap(), b"\0").unwrap();
    laptop.movies_import_picked(vec![film.clone(), second], false).unwrap();
    laptop.movies_import_run(&serde_json::json!({ "titles": [{ "at": 0 }, { "at": 1 }] })).unwrap();
    let home = laptop.movies(&serde_json::json!({ "do": "open" })).unwrap();
    let ids: Vec<String> = home["films"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2, "{home}");
    let (title, trashed) = (ids[0].clone(), ids[1].clone());
    let video = home["film"][title.as_str()]["id"].as_str().unwrap().to_string();
    laptop.movies(&serde_json::json!({ "do": "trash", "id": trashed })).unwrap();

    let laptop = &laptop;
    with_a_silent_box(laptop, &["movies"], |does| {
        let mut ask = |action: serde_json::Value| {
            let name = action["do"].as_str().unwrap().to_string();
            does.act("movies", &name, move || laptop.movies(&action).map(drop));
        };
        ask(serde_json::json!({ "do": "open" }));
        ask(serde_json::json!({ "do": "refresh" }));
        ask(serde_json::json!({ "do": "title", "id": title }));
        ask(serde_json::json!({ "do": "downloads" }));
        ask(serde_json::json!({ "do": "prefs", "volume": 40 }));
        ask(serde_json::json!({ "do": "place", "video": video, "at": 1, "of": 2, "store": true }));
        ask(serde_json::json!({ "do": "rate", "id": title, "stars": 4 }));
        ask(serde_json::json!({ "do": "list", "id": title, "on": true }));
        ask(serde_json::json!({ "do": "rename", "id": title, "name": "Renamed" }));
        ask(serde_json::json!({ "do": "still", "id": title, "jpeg": [255, 216, 255, 224, 0] }));
        ask(serde_json::json!({ "do": "trash", "id": title }));
        ask(serde_json::json!({ "do": "restore", "id": trashed }));
        does.act("movies", "importState", move || { laptop.movies_import_state(); Ok(()) });
    });
}
