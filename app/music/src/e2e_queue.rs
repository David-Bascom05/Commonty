//! Music's queue on two devices of one account: changed on both, each takes
//! the other's in, both end with the later one; a player that plays keeps its own
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_device::testing::*;
use commonty_music_core::entry::TrackRef;
use commonty_music_store::mine::{Queue, Repeat};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

fn queue(ids: &[&str], changed: i64) -> Queue {
    Queue { tracks: ids.iter().map(|i| TrackRef::new("me", i)).collect(), index: 0, position_ms: 1_000, shuffle: false, repeat: Repeat::Off, changed, device: String::new() }
}

#[test]
fn the_queue_changed_on_two_devices_ends_the_same_on_both() {
    let _one = crate::music::tests::one_at_a_time();
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner: Key = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let mut w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let phone = Arc::new(w.device("phone"));
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let sending = phone.clone();
    std::thread::spawn(move || sending.upload_loop());
    let signal = commonty_app_device::feed::Pending { gap: true, ..Default::default() };
    let until_both = |want: &Queue| {
        let began = Instant::now();
        loop {
            let (a, b) = (crate::music_queue::read(&laptop), crate::music_queue::read(&phone));
            if a.as_ref() == Some(want) && b.as_ref() == Some(want) { return; }
            assert!(began.elapsed() < Duration::from_secs(30), "never the same: laptop {a:?}, phone {b:?}");
            std::thread::sleep(Duration::from_millis(200));
            laptop.sync_on_signal(&signal, &|| {});
            phone.sync_on_signal(&signal, &|| {});
        }
    };
    // one after the other: each takes the other's in
    let first = queue(&["a1", "a2"], 10);
    crate::music_queue::write(&laptop, &first, false).unwrap();
    until_both(&first);
    let second = queue(&["b1"], 20);
    crate::music_queue::write(&phone, &second, false).unwrap();
    until_both(&second);
    // changed on both before either has the other's: both end with the later
    let on_laptop = queue(&["c1"], 40);
    let on_phone = queue(&["d1", "d2"], 30);
    crate::music_queue::write(&laptop, &on_laptop, false).unwrap();
    crate::music_queue::write(&phone, &on_phone, false).unwrap();
    until_both(&on_laptop);
}
