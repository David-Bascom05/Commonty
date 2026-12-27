//! What each app does with its boxes gone, on a device that did not make the things
#![cfg(target_os = "linux")]
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Mail, SignIn};
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use commonty_app_photos::prelude::*;
use commonty_app_movies::prelude::*;
use commonty_app_music::prelude::*;
use commonty_app_pages::prelude::*;
use commonty_app_passwords::prelude::*;
use commonty_app_git::prelude::*;
use commonty_app_games::prelude::*;
use commonty_app_computers::prelude::*;
use commonty_app_mail::prelude::*;
use commonty_storage::catalog::BoxRec;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;
type Answers = Box<dyn Fn(&str) -> (tokio::runtime::Runtime, String)>;
fn world() -> (World, String, Answers, tokio::runtime::Runtime, String) {
    use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
    use commonty_storage_net::server::PieceServer;
    commonty_app_photos::register(); commonty_app_mail::register(); commonty_app_movies::register(); commonty_app_music::register(); commonty_app_pages::register(); commonty_app_computers::register(); commonty_app_passwords::register(); commonty_app_git::register(); commonty_app_games::register(); commonty_app_projects::register(); commonty_app_files::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let key = ed25519_dalek::SigningKey::from_bytes(&[12; 32]);
    let gate = Arc::new(RootGate::new(Box::new(UsersLog::new(&url, owner, vec![admin_public.clone()])), LOG_EVERY));
    let disk = Arc::new(commonty_storage::boxes::DirStore::create(&tmp.path().join("box")).unwrap());
    let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
    let served = key.clone();
    let answer = move |at: &str| {
        let rt = runtime();
        let listener = rt.block_on(tokio::net::TcpListener::bind(at)).unwrap();
        let at = listener.local_addr().unwrap().to_string();
        rt.spawn(commonty_storage_net::service::direct(listener, server.clone(), served.clone()));
        (rt, at)
    };
    let (rt, at) = answer("127.0.0.1:0");
    let public = key.verifying_key().to_bytes();
    let spec = commonty_storage_net::remote::spec(&public, &[commonty_storage_net::remote::Route::Direct(format!("http://{at}"))]);
    let boxes = vec![BoxRec { place: place_id(&public), path: spec, region: "r".into(), home: "h".into(), name: "box".into() }];
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes, key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    (w, invite, Box::new(answer), rt, at)
}
fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(1600, 1200, |x, y| image::Rgb([(x * seed) as u8, (y * 3) as u8, (x ^ y) as u8]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}
fn say(what: &str, f: impl FnOnce() -> Result<String, String>) {
    let t = Instant::now();
    let r = f();
    let s = match r { Ok(s) => format!("ok   {}", s.chars().take(150).collect::<String>()), Err(e) => format!("FAIL {e}") };
    println!("TRUTH {:>6} ms  {what}: {s}", t.elapsed().as_millis());
}
#[test]
fn truth() {
    let (w, invite, _answer, rt, _at) = world();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    let phone = Arc::new(w.device("phone"));
    for d in [&laptop, &phone] { let d = d.clone(); std::thread::spawn(move || d.upload_loop()); }
    let big: Vec<u8> = (0..9_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    laptop.with_client_mut(|c| { c.put("House/plan.txt", b"the plan").map_err(|e| e.to_string())?; c.put("House/big.bin", &big).map_err(|e| e.to_string())?; c.put("note.txt", b"hello").map_err(|e| e.to_string())?; c.save().map_err(|e| e.to_string()) }).unwrap();
    let photo = laptop.photos_add(vec![("beach.jpg".into(), jpeg(3), 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let film = w.tmp.path().join("Quiet Test (2024).mp4");
    assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25", "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p"]).arg(&film).status().unwrap().success());
    laptop.movies(&json!({ "do": "open" })).unwrap();
    laptop.movies_import_picked(vec![film], false).unwrap();
    laptop.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let page = laptop.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    let team = commonty_app_projects::handle(&laptop, &json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap()["id"].as_str().unwrap().to_string();
    let issue = commonty_app_projects::handle(&laptop, &json!({ "do": "create", "team": team, "title": "Door" })).unwrap()["id"].as_str().unwrap().to_string();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let _ = laptop.send_now(Duration::from_secs(1));
        let _ = laptop.sync_now();
        if laptop.saves_waiting().is_empty() && laptop.with_client(|c| Ok(c.cached_stored().is_empty() && c.on_boxes(""))).unwrap_or(false) { break; }
        if Instant::now() > until { println!("TRUTH not all sent: {:?}", laptop.status().uploads); break; }
        std::thread::sleep(Duration::from_millis(300));
    }
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        phone.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
        std::thread::sleep(Duration::from_millis(500));
        let _ = phone.photos(&json!({ "do": "refresh" }));
        let _ = phone.movies(&json!({ "do": "refresh" }));
        let p = phone.photos(&json!({ "do": "open" })).map(|v| v["summary"].as_array().map_or(0, |a| a.len())).unwrap_or(0);
        let m = phone.movies(&json!({ "do": "open" })).map(|v| v["films"].as_array().map_or(0, |a| a.len())).unwrap_or(0);
        if p > 0 && m > 0 { break; }
        if Instant::now() > until { println!("TRUTH lists not in: photos {p}, films {m}"); break; }
    }
    phone.change_settings(|s| s.passwords = true).unwrap();
    // looked at once while the boxes answer: one text file, nothing else
    phone.get_file("note.txt").unwrap();
    println!("TRUTH -- the boxes are gone");
    rt.shutdown_background();
    let app = tauri::test::mock_app();
    let _ = &app;
    say("files list", || Ok(format!("{}", phone.things()?.len())));
    say("files: open a text never opened here", || phone.view("House/plan.txt").map(|v| format!("{:?}", v.text)));
    say("files: open a text opened a moment ago", || phone.view("note.txt").map(|v| format!("{:?}", v.text)));
    say("files: a large file never opened here", || phone.get_file("House/big.bin").map(|v| v.len().to_string()));
    say("files: save a file", || phone.with_client_mut(|c| c.put("made offline.txt", b"x").map(|_| "saved".into()).map_err(|e| e.to_string())));
    say("files: new folder", || phone.files(&serde_json::from_value(json!({ "do": "newFolder", "name": "New" })).unwrap()).map(|v| v.to_string()));
    say("files: delete", || phone.files(&serde_json::from_value(json!({ "do": "delete", "names": ["note.txt"] })).unwrap()).map(|v| v.to_string()));
    say("photos: open", || phone.photos(&json!({ "do": "open" })).map(|v| v.to_string()));
    say("photos: albums", || phone.photos(&json!({ "do": "albums" })).map(|v| v.to_string()));
    say("photos: favourite", || phone.photos(&json!({ "do": "favourite", "id": photo, "on": true })).map(|v| v.to_string()));
    say("photos: the photo itself", || phone.photos_download(&json!({ "id": photo })).map(|v| v.1.len().to_string()));
    let home = phone.movies(&json!({ "do": "open" }));
    say("movies: open", || home.clone().map(|v| v["films"].to_string()));
    if let Ok(home) = &home {
        let title = home["films"][0].as_str().unwrap_or_default().to_string();
        let id = home["film"][&title]["id"].as_str().unwrap_or_default().to_string();
        let token = home["token"].as_str().unwrap_or_default().to_string();
        say("movies: play a film not downloaded", || phone.movie_bytes(&format!("/{token}/mv/{id}"), 0, 4096).map(|r| r.bytes.len().to_string()));
        say("movies: rate", || phone.movies(&json!({ "do": "rate", "id": title, "rating": 4 })).map(|v| v.to_string()));
        say("movies: rename", || phone.movies(&json!({ "do": "rename", "id": title, "name": "Other" })).map(|v| v.to_string()));
    }
    say("pages: open", || phone.pages(&json!({ "do": "open" })).map(|v| v.to_string()));
    say("pages: read", || phone.pages(&json!({ "do": "read", "page": page })).map(|v| v.to_string()));
    say("pages: add", || phone.pages(&json!({ "do": "add_page", "section": "private" })).map(|v| v.to_string()));
    say("projects: issue", || commonty_app_projects::handle(&phone, &json!({ "do": "issue", "id": issue })).map(|v| v["issue"]["title"].to_string()));
    say("projects: comment", || commonty_app_projects::handle(&phone, &json!({ "do": "comment", "id": issue, "text": "x" })).map(|v| v.to_string()));
    say("passwords: status", || phone.passwords(&json!({ "do": "status" })).map(|v| v.to_string()));
    say("passwords: set up", || phone.passwords(&json!({ "do": "setUp" })).map(|v| v.to_string()));
    say("passwords: items", || phone.passwords(&json!({ "do": "items" })).map(|v| v.to_string()));
    say("git: repos", || phone.git(commonty_app_git::git::action(json!({ "do": "repos" }))?).map(|v| v.to_string()));
    for what in ["list", "known"] { say(&format!("computers: {what}"), || phone.computers(&json!({ "do": what })).map(|v| v.to_string())); }
    say("mail: list", || phone.mail(&serde_json::from_value::<Mail>(json!({ "do": "list", "filter": {} })).map_err(|e| e.to_string())?).map(|v: Value| v.to_string()));
    say("mail: draft", || phone.mail(&serde_json::from_value::<Mail>(json!({ "do": "drafts" })).map_err(|e| e.to_string())?).map(|v: Value| v.to_string()));
    let _ = phone.check_online(); std::thread::sleep(Duration::from_secs(1)); let _ = phone.check_online();
    let st = phone.status();
    println!("TRUTH status offline {:?}", st.offline);
}
