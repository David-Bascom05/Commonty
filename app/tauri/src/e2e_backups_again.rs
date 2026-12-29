//! A PIN forgotten on a computer that backs up on a schedule, with the window's
//! own code (backups.rs), a real device, the users service and a box: the
//! schedule goes on by itself, from the folders chosen before, and the earlier
//! backup is still this computer's to put back.
use crate::backups::BackupsExt;
use commonty_accounts::transport::Http;
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{commonty, pin, place_id, runtime, ssh_key, until_whole};
use commonty_app_keystore::FileStore;
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Manager;
use zeroize::Zeroizing;

const PASSWORD: &str = "a long password of ann's";
const NEW_PIN: &str = "918273";

fn here(v: &Value) -> Value {
    v["devices"].as_array().and_then(|d| d.iter().find(|d| d["here"] == true)).cloned().unwrap_or_default()
}

#[test]
fn a_schedule_goes_on_after_a_forgotten_pin() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let (owner, admins) = ([5; 32], vec![admin_public]);
    let mut users = Service::new(owner, admins.clone());
    users.set_root_ask(true);
    let (addr, _service, _ahead) = serve_ahead(users).unwrap();
    let url = format!("http://{addr}");
    let rt = runtime();
    let key = SigningKey::from_bytes(&[41; 32]);
    let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
    let gate = Arc::new(RootGate::new(Box::new(Arc::new(UsersLog::new(&url, owner, admins.clone()).every(0))), 0));
    let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let at = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, server, key.clone()));
    let public = key.verifying_key().to_bytes();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));

    let dir = tmp.path().join("desk");
    let cfg = Config {
        transport: Arc::new(Http::new(&url)),
        owner: Some(owner),
        admins,
        boxes: vec![BoxRec { place: place_id(&public), path: spec(&public, &[Route::Direct(format!("http://{at}"))]), region: "r".into(), home: "h".into(), name: "box".into() }],
        mail_url: None,
        mail_keys: vec![],
        names_key: None,
        users_url: None,
        storage_url: None,
        storage_key: None,
        transport_relays: Vec::new(),
        domain: "commonty.org".into(),
    };
    let app = tauri::test::mock_app();
    app.manage(Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None));
    let h = app.handle().clone();
    let d = app.state::<Device>();
    let ask = |a: Value| d.backups(&h, &a).unwrap();
    let until = |what: &str, yes: &dyn Fn(&Value) -> bool| {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let v = ask(json!({ "do": "view" }));
            if yes(&v) {
                return v;
            }
            assert!(Instant::now() < end, "never {what}: {v}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    let shown = commonty(tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = shown.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    d.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();
    d.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: pin() }).unwrap();

    let docs = tmp.path().join("Docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(docs.join("letter.txt"), b"then").unwrap();
    let v = until("this device shown", &|v| here(v)["kind"] == "computer");
    let old = v["me"].clone();
    ask(json!({ "do": "chooseFolders", "paths": [docs] }));
    ask(json!({ "do": "start", "confirm": true }));
    let v = until("the first backup done", &|v| v["job"]["done"].is_string() || v["job"]["failed"].is_string());
    let first = v["job"]["done"].clone();
    assert!(first.is_string(), "{v}");
    // on, and not run yet: due from now on
    ask(json!({ "do": "settings", "device": old, "change": { "schedule": { "on": true, "freq": "daily", "day": 0, "hour": 0, "tzMinutes": 0 } } }));
    // at the box before the lock: a sync that gave way to the page's reading
    // goes on at the app's next look, which this test has not
    until_whole(&d);
    d.lock(Why::Asked);

    let done = d.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: Some(Zeroizing::new(NEW_PIN.into())) }).unwrap();
    assert!(done.done && d.status().unlocked);
    // the look the app takes every few minutes, no page opened
    let end = Instant::now() + Duration::from_secs(60);
    let v = loop {
        d.backups_tick(&h);
        let v = ask(json!({ "do": "view" }));
        if v["job"]["done"].is_string() && here(&v)["backups"].as_array().is_some_and(|b| b.len() == 2) {
            break v;
        }
        assert!(v["job"]["failed"].is_null() && Instant::now() < end, "the schedule did not go on: {v}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let now = here(&v);
    assert_ne!(v["me"], old, "a new device to the storage");
    assert_eq!((&now["folders"], &now["schedule"]["on"], &v["off"]), (&json!([docs]), &json!(true), &json!(false)));
    // as the page lists them: the password's own entry backs nothing up
    let shown = v["devices"].as_array().unwrap().iter().filter(|d| d["old"] == false || d["backups"] != json!([])).count();
    assert_eq!(shown, 1, "one computer: {v}");
    // the slot it ran for is not run again
    ask(json!({ "do": "dismiss" }));
    d.backups_tick(&h);
    assert!(ask(json!({ "do": "view" }))["job"].is_null());

    std::fs::write(docs.join("letter.txt"), b"now").unwrap();
    let r = ask(json!({ "do": "restore", "id": first, "root": 0, "picks": [["letter.txt"]], "to": "origin" }));
    assert_eq!(r["files"], 1, "{r}");
    assert_eq!(std::fs::read(docs.join("letter.txt")).unwrap(), b"then");
    // the box's runtime would wait a minute for the device's open connection
    rt.shutdown_background();
}
