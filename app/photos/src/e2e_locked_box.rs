//! A phone sends while it is locked to a box that serves over the network, and
//! files it in itself at its next unlock, by what the app does at one
//! (tests/android/photos.sh is the same on a real phone)
use crate::e2e::APhone;
use crate::e2e_filing::{count, jpeg};
use crate::e2e_locked::Key;
use crate::photos_locked::{send, After};
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_device::device::{now, Device};
use commonty_app_device::testing::*;
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn opened(w: &World) -> Arc<Device> {
    let d = Arc::new(w.device("phone"));
    let sending = d.clone();
    std::thread::spawn(move || sending.upload_loop());
    d
}

#[test]
fn a_locked_phones_photo_is_in_its_library_soon_after_the_unlock() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let mut w = World { url: url.clone(), owner, admins: vec![admin_public.clone()], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = opened(&w);
    d.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();
    d.photos(&serde_json::json!({ "do": "session" })).unwrap();
    let gallery = APhone { dir: tempfile::tempdir().unwrap(), listed: Default::default(), now: Default::default(), lists: Default::default(), opened: Default::default() };
    gallery.says(|n| *n = crate::photos_phone::Now { allowed: "all".into(), unmetered: true, charging: false, mark: "1".into(), whole: true });
    d.phone_backup_set(&gallery, &serde_json::json!({ "on": true })).unwrap();
    gallery.has("DCIM/Camera", "a.jpg", &jpeg(10));
    d.phone_backup_pass(&gallery, now() as i64);
    assert_eq!(count(&d), 1);
    d.lock(Why::Asked);
    drop(d);

    // a box from here on, for the app started anew
    let key = SigningKey::from_bytes(&[77; 32]);
    let me = key.verifying_key().to_bytes();
    let disk = Arc::new(DirStore::create(&w.tmp.path().join("box")).unwrap());
    let server = PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30)
        .with_roots(Arc::new(RootGate::new(Box::new(UsersLog::new(&url, owner, vec![admin_public])), 1)))
        .uploads_on_a_disk_of(500 << 20, 1000 << 20);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let at = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, Arc::new(server), key));
    let unknown = commonty_storage::locate::UNKNOWN.to_string();
    w.boxes = vec![BoxRec { place: place_id(&me), path: spec(&me, &[Route::Direct(format!("http://{at}"))]), name: "test box".into(), region: unknown.clone(), home: unknown }];
    let unlocked = |d: &Arc<Device>| {
        d.unlock(Some(PIN)).unwrap();
        let (a, b, g) = (d.clone(), d.clone(), &gallery);
        std::thread::scope(|s| { s.spawn(move || a.after_unlock()); s.spawn(move || b.phone_backup_pass(g, now() as i64)); });
    };
    let d = opened(&w);
    unlocked(&d);
    let began = Instant::now();
    let grants = || walk(&w.tmp.path().join("box")).iter().any(|n| n.contains("/adders/"));
    while !grants() { assert!(began.elapsed() < Duration::from_secs(60), "no grant at the box"); d.phone_backup_pass(&gallery, now() as i64); std::thread::sleep(Duration::from_millis(200)); }
    d.lock(Why::Asked);
    gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    assert_eq!(send(&w.tmp.path().join("phone"), &Key, &gallery, now(), &|| true).unwrap(), After::Done);
    assert!(walk(&w.tmp.path().join("box")).iter().any(|n| n.contains("/drops/")), "nothing sent");
    drop(d);
    let d = opened(&w);
    let began = Instant::now();
    unlocked(&d);
    while count(&d) < 2 { assert!(began.elapsed() < Duration::from_secs(30), "not in the library"); std::thread::sleep(Duration::from_millis(100)); }
    // the box's open connections are not waited for
    rt.shutdown_background();
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() { let p = e.path(); if p.is_dir() { out.extend(walk(&p)); } else { out.push(p.to_string_lossy().into_owned()); } }
    out
}
