//! A device let in from outside the house, where the storage Worker's relay is
//! the only way to the boxes, and a join the app is closed in the middle of
//! (docs/design/accounts.md, Adding a device)
use crate::account::CRASH_AT;
use crate::signin::read_bound;
use crate::testing::relay::*;
use crate::testing::*;
use commonty_app_core::commands::Manage;
use commonty_storage::boxes::PieceStore;
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use std::sync::Arc;

fn notes(d: &crate::device::Device) {
    let save = |c: &mut commonty_storage::client::Client| c.put("notes.txt", b"david's notes").and_then(|_| c.sync()).map(|_| ()).map_err(|e| e.to_string());
    d.with_client_mut(save).unwrap();
}

#[test]
fn a_device_joins_through_the_relay_alone_once_it_is_approved_and_not_before() {
    let (w, laptop) = signed_up();
    let (relay, at) = relayed(&w.tmp.path().join("box"), laptop.test_storage_root(), 11);
    laptop.test_add_box_at(&at).unwrap();
    notes(&laptop);
    let before = relay.known.lock().unwrap().clone();
    assert_eq!(before.len(), 2, "the laptop's account was told");

    let phone = w.device("phone");
    asks(&laptop, &phone);
    let key = Arc::new(phone.device_key(&pin()).unwrap());
    let (place, routes) = parse_spec(&at).unwrap();
    // refused by the relay, rather than answered by the box behind it
    let refused = || RemoteStore::new(place, key.clone(), routes.clone()).get("account").is_err_and(|e| e.to_string().contains("HTTP 403"));
    assert!(refused(), "it only asked");
    assert_eq!(*relay.known.lock().unwrap(), before);
    assert!(!poll(&phone).unwrap().done);

    // the Worker hears of it with the approval, from an app that told it of
    // the account long before
    laptop.manage(&Manage::Allow).unwrap();
    assert!(!refused());
    assert!(poll(&phone).unwrap().done);
    assert_eq!(phone.status().account.unwrap().username, "david");
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"));
}

// Approve pressed twice at once lets the device in once: one link in the
// account's chain, one way to sign in
#[test]
fn approve_pressed_twice_lets_the_device_in_once() {
    for _ in 0..5 {
        let (w, laptop) = signed_up();
        laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
        let phone = w.device("phone");
        asks(&laptop, &phone);
        let count = || {
            let account: [u8; 32] = hex::decode(laptop.bound().unwrap().account).unwrap().try_into().unwrap();
            let ways = commonty_accounts_core::signin::ways_in(&laptop.fresh_state().unwrap().signin, &account);
            (laptop.with_client(|c| Ok((c.account().len(), c.account().devices().len()))).unwrap(), ways)
        };
        let ((links, devices), ways) = count();
        let both = std::sync::Barrier::new(2);
        let press = || {
            both.wait();
            laptop.manage(&Manage::Allow).is_ok()
        };
        let pressed = std::thread::scope(|s| [s.spawn(press), s.spawn(press)].map(|t| t.join().unwrap()));
        assert_eq!(pressed.iter().filter(|ok| **ok).count(), 1, "{pressed:?}");
        assert!(laptop.manage(&Manage::Allow).is_err(), "a third, later");
        assert_eq!(count(), ((links + 1, devices + 1), ways + 1));
        assert!(poll(&phone).unwrap().done);
    }
}

#[test]
fn a_join_closed_before_its_first_sync_is_in_at_the_next_start() {
    let (w, laptop) = signed_up();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    notes(&laptop);
    let phone = w.device("phone");
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    CRASH_AT.with(|c| c.set(Some("bound")));
    assert!(poll(&phone).unwrap_err().contains("test"));
    CRASH_AT.with(|c| c.set(None));
    drop(phone);
    assert!(!read_bound(&w.tmp.path().join("phone")).unwrap().joining);
    let phone = w.device("phone");
    phone.unlock(Some(PIN)).unwrap();
    assert_eq!(phone.status().account.unwrap().username, "david");
    phone.sync_now().unwrap().unwrap();
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"), "it knows its boxes");
}

// Approve goes through with the Worker away, and it is told once it is back,
// by the app that approved or by the same one started again
#[test]
fn a_worker_away_at_the_approval_is_told_later_also_after_a_restart() {
    let (w, laptop) = signed_up();
    let (relay, at) = relayed(&w.tmp.path().join("box"), laptop.test_storage_root(), 11);
    laptop.test_add_box_at(&at).unwrap();
    let approved = |laptop: &crate::device::Device, name: &str| {
        relay.deaf.store(true, std::sync::atomic::Ordering::SeqCst);
        let d = w.device(name);
        asks(laptop, &d);
        assert_eq!(laptop.manage(&Manage::Allow).unwrap().adding.unwrap().state, "added");
        assert!(!poll(&d).unwrap().done, "the relay has not heard of it");
        d
    };
    let back = |laptop: &crate::device::Device| {
        relay.deaf.store(false, std::sync::atomic::Ordering::SeqCst);
        // as the sender's turns do (send.rs)
        let began = std::time::Instant::now();
        while !laptop.with_client(|c| Ok(laptop.net.tell(c))).unwrap() {
            assert!(began.elapsed() < std::time::Duration::from_secs(30), "never told");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let phone = approved(&laptop, "phone");
    back(&laptop);
    assert!(poll(&phone).unwrap().done);

    let tablet = approved(&laptop, "tablet");
    drop(laptop);
    let laptop = w.device("laptop");
    laptop.unlock(Some(PIN)).unwrap();
    back(&laptop);
    assert!(poll(&tablet).unwrap().done);
}
