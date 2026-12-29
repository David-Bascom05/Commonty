//! Movies from end to end, headless (commonty_app_device::testing): a video added, listed and played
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

// a small silent video made by ffmpeg, picked as Import picks it, added,
// listed on Movies' home, and played as the window plays it, by ranges, every
// byte the file's own. On Linux, where the checks have ffmpeg
#[cfg(target_os = "linux")]
#[test]
fn movies_add_a_silent_video_list_and_play_it() {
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
    let original = std::fs::read(&film).unwrap();

    let movies = |v: serde_json::Value| laptop.movies(&v);
    let home = movies(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!(home["films"], serde_json::json!([]));
    // picked as the Import screen's "Add films" picks: one file, one film
    let picked = laptop.movies_import_picked(vec![film.clone()], false).unwrap();
    assert_eq!(picked["plan"].as_array().unwrap().len(), 1, "{picked}");
    assert_eq!((picked["plan"][0]["kind"].as_str(), picked["plan"][0]["name"].as_str(), picked["plan"][0]["year"].as_u64()), (Some("film"), Some("Quiet Test"), Some(2024)));
    laptop.movies_import_run(&serde_json::json!({ "titles": [{ "at": 0 }] })).unwrap();
    let st = laptop.movies_import_state();
    assert_eq!((st["running"].as_bool(), st["done"].as_u64(), st["errors"].as_array().map(Vec::len)), (Some(false), Some(1), Some(0)), "{st}");

    // listed on Movies' home, under its name, with its length
    let home = movies(serde_json::json!({ "do": "open" })).unwrap();
    let films = home["films"].as_array().unwrap();
    assert_eq!(films.len(), 1, "{home}");
    let title = films[0].as_str().unwrap();
    assert_eq!(home["titles"][title]["name"], "Quiet Test");
    let video = &home["film"][title];
    let id = video["id"].as_str().unwrap();
    assert_eq!(video["file"].as_str(), Some("Quiet Test (2024).mp4"));

    // played as the window asks for it: the opening range, then the rest
    let token = home["token"].as_str().unwrap();
    let path = format!("/{token}/mv/{id}");
    let head = laptop.movie_bytes(&path, 0, 4096).unwrap();
    assert_eq!((head.start, head.total), (0, original.len() as u64));
    let mut all = head.bytes.clone();
    while (all.len() as u64) < head.total {
        let more = laptop.movie_bytes(&path, all.len() as u64, 64 << 10).unwrap();
        assert_eq!(more.start, all.len() as u64);
        all.extend_from_slice(&more.bytes);
    }
    assert!(all == original, "the film played back is not the file added");
    assert!(laptop.movie_bytes(&format!("/{}/mv/{id}", "0".repeat(32)), 0, 16).is_err(), "another opening's token");

    // every name it keeps is one it declares (names.rs): Files shows none
    for l in laptop.with_client(|c| Ok(c.list())).unwrap().into_iter().filter(|l| l.path.starts_with("movies/")) {
        assert_eq!(commonty_app_core::names::keeper(&l.path), Some("movies"), "{}", l.path);
    }
    assert!(laptop.personal_things().unwrap().is_empty());
}

// after an unlock Movies opens, for the first time, behind a sync that
// holds the client, and a lock forgets its keys
#[test]
fn movies_open_behind_a_sync_and_forget_at_a_lock() {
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
    // (2026-12-11: an empty library stayed blank behind a
    // sync): used here once, then after an unlock it opens from this
    // device's copy, empty, without waiting for the client
    let movies = |d: &str| laptop.movies(&serde_json::json!({ "do": d }));
    assert_eq!(movies("open").unwrap()["films"], serde_json::json!([]));
    laptop.lock(Why::Asked);
    assert!(!crate::movies::keys_kept(&laptop), "Movies' keys outlived the lock");
    assert!(movies("open").is_err());
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::movies::keys_kept(&laptop) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Movies keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::movies::close_libraries(&laptop);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let home = movies("open").unwrap();
        assert!(home["token"].is_string() && home["titles"] == serde_json::json!({}));
    });
    assert!(took < std::time::Duration::from_millis(100), "Movies took {took:?} behind a sync ({wall:?} by the wall clock)");
}

// A place whose save to storage failed goes with the next save, of whatever
// video, and not only with the next sync
#[cfg(target_os = "linux")]
#[test]
fn movies_place_not_saved_goes_with_the_next_save() {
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

    let films: Vec<PathBuf> = [("First (2024).mp4", "testsrc"), ("Second (2023).mp4", "testsrc2")].iter().map(|(name, source)| {
        let film = w.tmp.path().join(name);
        let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", &format!("{source}=duration=2:size=320x240:rate=25"),
                "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]).arg(&film).status()
            .expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
        assert!(made.success());
        film
    }).collect();
    let movies = |v: serde_json::Value| laptop.movies(&v);
    movies(serde_json::json!({ "do": "open" })).unwrap();
    laptop.movies_import_picked(films, false).unwrap();
    laptop.movies_import_run(&serde_json::json!({ "titles": [{ "at": 0 }, { "at": 1 }] })).unwrap();
    let home = movies(serde_json::json!({ "do": "open" })).unwrap();
    let titles: Vec<String> = home["films"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    assert_eq!(titles.len(), 2, "{home}");
    let id = |t: &str| home["film"][t]["id"].as_str().unwrap().to_string();
    let place = |t: &str| movies(serde_json::json!({ "do": "place", "video": id(t), "at": 6, "of": 60, "store": true }));
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    laptop.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
    full.crash_after(0);
    // storage refuses it: core's saves have it
    place(&titles[0]).unwrap();
    assert_eq!(crate::movies::unsent(&laptop, "me"), Vec::<String>::new());
    // those refuse it too: it is noted as unsent
    let saves = laptop.storage_dir().join("saves");
    let aside = saves.with_extension("aside");
    std::fs::rename(&saves, &aside).unwrap();
    std::fs::write(&saves, b"no folder").unwrap();
    let _ = movies(serde_json::json!({ "do": "place", "video": id(&titles[0]), "at": 9, "of": 60, "store": true }));
    assert_eq!(crate::movies::unsent(&laptop, "me"), vec![titles[0].clone()]);
    std::fs::remove_file(&saves).unwrap();
    std::fs::rename(&aside, &saves).unwrap();
    full.disarm();
    laptop.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
    place(&titles[1]).unwrap();
    assert_eq!(crate::movies::unsent(&laptop, "me"), Vec::<String>::new());
    // so a rating and My list: never refused, and kept by core's saves
    full.crash_after(0);
    laptop.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
    movies(serde_json::json!({ "do": "rate", "id": titles[0], "stars": 4 })).unwrap();
    movies(serde_json::json!({ "do": "list", "id": titles[1], "on": true })).unwrap();
    assert_eq!(crate::movies::unsent(&laptop, "me"), Vec::<String>::new());
    full.disarm();
    laptop.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
    crate::movies::close_libraries(&laptop);
    let then = movies(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!((&then["titles"][&titles[0]]["rating"], &then["titles"][&titles[1]]["listed"]), (&4.into(), &true.into()), "{then}");
    // every change a person makes, with a sync holding the storage: kept at
    // once, refused nowhere, waiting for nothing
    with_a_sync_out(&laptop, || {
        for v in [
            serde_json::json!({ "do": "rate", "id": titles[1], "stars": 4 }),
            serde_json::json!({ "do": "list", "id": titles[1], "on": true }),
            serde_json::json!({ "do": "trash", "id": titles[1] }),
            serde_json::json!({ "do": "restore", "id": titles[1] }),
        ] { movies(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}")); }
    });
    crate::movies::close_libraries(&laptop);
    let after = movies(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!(after["films"].as_array().unwrap().len(), 2, "{after}");
    assert_eq!(after["titles"][&titles[1]]["rating"], 4, "{after}");
    assert_eq!(after["titles"][&titles[1]]["listed"], true, "{after}");
}
