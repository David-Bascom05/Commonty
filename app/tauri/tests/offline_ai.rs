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
use commonty_storage::catalog::BoxRec;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;
type Answers = Box<dyn Fn(&str) -> (tokio::runtime::Runtime, String)>;
fn world() -> (World, String, Answers, tokio::runtime::Runtime, String) {
    use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
    use commonty_storage_net::server::PieceServer;
    commonty_app_photos::register(); commonty_app_mail::register(); commonty_app_movies::register(); commonty_app_music::register(); commonty_app_pages::register(); commonty_app_computers::register(); commonty_app_passwords::register(); commonty_app_git::register(); commonty_app_games::register(); commonty_app_projects::register(); commonty_app_files::register(); commonty_app_ai::register();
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
    commonty_app_ai::handle(&laptop, &json!({ "do": "set", "on": true })).unwrap();
    let chat = "ab".repeat(16); let msg = "cd".repeat(16);
    laptop.with_client_mut(|c| { let e = |e: commonty_storage::Error| e.to_string();
        c.put(&format!("ai/chats/{chat}/meta"), json!({ "title": "Soup", "at": 5 }).to_string().as_bytes()).map_err(e)?;
        c.put(&format!("ai/chats/{chat}/{msg}"), json!({ "id": msg, "role": "user", "parts": [{ "type": "text", "text": "how long" }], "at": 5 }).to_string().as_bytes()).map_err(e)?; c.save().map_err(e) }).unwrap();
    say("ai online: chats", || commonty_app_ai::handle(&laptop, &json!({ "do": "chats" })).map(|v| v.to_string()));
    say("ai online: open", || commonty_app_ai::handle(&laptop, &json!({ "do": "open", "chat": chat })).map(|v| v.to_string()));
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let _ = laptop.send_now(Duration::from_secs(1));
        let _ = laptop.sync_now();
        if laptop.saves_waiting().is_empty() && laptop.with_client(|c| Ok(c.cached_stored().is_empty() && c.on_boxes(""))).unwrap_or(false) { break; }
        if Instant::now() > until { println!("TRUTH not all sent: {:?}", laptop.status().uploads); break; }
        std::thread::sleep(Duration::from_millis(300));
    }
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    phone.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
    std::thread::sleep(Duration::from_secs(3));
    println!("TRUTH -- the boxes are gone");
    rt.shutdown_background();
    for what in ["state", "chats"] { say(&format!("ai: {what}"), || commonty_app_ai::handle(&phone, &json!({ "do": what })).map(|v| if what == "state" { v["settings"].to_string() } else { v.to_string() })); }
    say("ai: open", || commonty_app_ai::handle(&phone, &json!({ "do": "open", "chat": chat })).map(|v| v.to_string()));
    say("ai: rename", || commonty_app_ai::handle(&phone, &json!({ "do": "rename", "chat": chat, "title": "Stew" })).map(|v| v.to_string()));
    say("ai: chats after", || commonty_app_ai::handle(&phone, &json!({ "do": "chats" })).map(|v| v.to_string()));
    say("ai: delete", || commonty_app_ai::handle(&phone, &json!({ "do": "delete", "chat": chat })).map(|v| v.to_string()));
    say("ai: chats after", || commonty_app_ai::handle(&phone, &json!({ "do": "chats" })).map(|v| v.to_string()));
    let _ = phone.check_online(); std::thread::sleep(Duration::from_secs(1)); let _ = phone.check_online();
    let st = phone.status();
    println!("TRUTH status offline {:?}", st.offline);
}
