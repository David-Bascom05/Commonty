//! A call that has the client and asks for it again is answered at once, and
//! one that does not give it back holds up no call of the window for good
use crate::device::{tests::unlocked_device, Device, BUSY};
use commonty_app_core::lock::Why;
use serde_json::{json, Value};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const HELD: &str = "this call has the storage already";

/// `f` on a thread of its own; None when it has not ended within `secs`
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(secs)).ok()
}

#[test]
fn asked_for_again_by_the_call_that_has_it_the_client_is_refused_at_once() {
    type Ask = fn(&Device) -> Result<(), String>;
    let asks: [(&str, Ask); 6] = [
        ("lent", |d| d.with_client_lent(|_| Ok(()))),
        ("mut", |d| d.with_client_mut(|_| Ok(()))),
        ("mut_bg", |d| d.with_client_mut_bg(|_| Ok(()))),
        ("away_soon", |d| d.with_client_away_soon(|_| ()).map(|r| assert!(r.is_none()))),
        ("save_file", |d| d.save_file("notes2.txt", b"x")),
        // it says so by None, as when a sync has the client
        ("away", |d| d.with_client_away(|_| ()).ok_or(HELD.into())),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    for lent in [true, false] {
        for (name, ask) in asks {
            let e = d.clone();
            let said = within(4, move || {
                if lent { e.with_client_lent(|_| Ok(ask(&e))).unwrap() } else { e.with_client_away(|_| ask(&e)).unwrap() }
            });
            // with a sync's client out, `away_soon` says None as `away` does
            let want = if !lent && name == "away_soon" { Ok(()) } else { Err(HELD.to_string()) };
            assert_eq!(said, Some(want), "{name}, lent {lent}");
        }
    }
    // given back each time; and one of the next sitting is not this call's
    d.with_client_mut(|_| Ok(())).unwrap();
    let e = d.clone();
    d.with_client_lent(|_| {
        e.lock(Why::Asked);
        e.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        e.with_client_mut(|_| Ok(()))
    }).unwrap();
}

#[test]
fn home_s_apps_say_busy_while_a_call_does_not_give_the_client_back() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    let (taken, is) = mpsc::channel();
    let (end, ends) = mpsc::channel::<()>();
    let e = d.clone();
    let out = std::thread::spawn(move || e.with_client_lent(|_| { taken.send(()).unwrap(); let _ = ends.recv(); Ok(()) }));
    is.recv().unwrap();
    let before = d.apps(&json!({"do": "read"})).unwrap();
    let ask = |d: &Arc<Device>, action: Value| { let d = d.clone(); std::thread::spawn(move || within(9, move || d.apps(&action))) };
    let order = json!({"do": "order", "keys": ["photos", "mail"]});
    let set = json!({"do": "set", "app": "mail", "on": false});
    let began = Instant::now();
    for asked in [ask(&d, order.clone()), ask(&d, set.clone())] {
        assert_eq!(asked.join().unwrap(), Some(Err(BUSY.into())));
    }
    assert!(began.elapsed() >= crate::reads::WRITE_WAIT);
    assert_eq!(d.apps(&json!({"do": "read"})).unwrap(), before, "what was refused changes nothing");
    end.send(()).unwrap();
    out.join().unwrap().unwrap();
    d.apps(&order).unwrap();
    d.apps(&set).unwrap();
    let now = d.apps(&json!({"do": "read"})).unwrap();
    assert_ne!(now["homeOrder"], before["homeOrder"]);
    assert_eq!(now["apps"]["mail"]["on"], false);
}

// a sync is no such call: both are kept at once, and stay
#[test]
fn home_s_apps_wait_for_no_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    let read = || d.apps(&json!({"do": "read"})).unwrap();
    crate::testing::with_a_sync_out(&d, || {
        d.apps(&json!({"do": "order", "keys": ["photos", "mail"]})).unwrap();
        d.apps(&json!({"do": "set", "app": "mail", "on": false})).unwrap();
        assert_eq!(read()["apps"]["mail"]["on"], false);
    });
    let now = read();
    assert_eq!(now["apps"]["mail"]["on"], false);
    assert!(!now["homeOrder"].is_null());
}
