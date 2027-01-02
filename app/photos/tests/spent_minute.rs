//! Photos opened on a new phone whose minute at the relay is used up: tests
//! of their own, since the requests are counted for the whole process
#![cfg(unix)]
#[allow(dead_code)]
mod common;
use common::*;
use commonty_app_core::lock::Why;
use commonty_app_device::{device::{now, Device}, testing::PIN};
use commonty_app_photos::prelude::*;
use commonty_storage_net::relay_budget::{count_stand_ins, global, Urgency};
use serde_json::json;
use std::sync::{atomic::Ordering::SeqCst, Arc};
use std::time::{Duration, Instant};

// some of the minute left, for the first tries to fail in
fn use_up_the_minute() -> u64 {
    while now() % 60 > 45 { std::thread::sleep(Duration::from_millis(200)); }
    while global().take(Urgency::Urgent, now()).is_ok() {}
    now() / 60
}

#[test]
fn a_minute_used_up_is_waited_for_and_is_no_box_out_of_reach() {
    let a = Away::new(120, 3, false);
    a.phone("phone");
    let d = a.w.device("phone");
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    count_stand_ins();
    let minute = use_up_the_minute();
    a.relay.asked.lock().unwrap().clear();
    let began = Instant::now();
    loop {
        let o = d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })).expect("waiting for the minute is no failure");
        if o["reading"] == false { break; }
        assert!(began.elapsed() < Duration::from_secs(100), "{o}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(now() / 60 > minute, "the minute was not used up");
    let asked = a.relay.asked.lock().unwrap().len();
    println!("[spent] shown {} s after it was opened, {asked} requests", began.elapsed().as_secs());
    assert!(asked < 20, "{asked} requests for one file");

    // and a lock ends the wait for it
    a.phone("second");
    let d = a.w.device("second");
    locked_while(&d, "the minute is waited for", || { use_up_the_minute(); }, |o| o["rests"] == true);
    lock_ends_a_reading_under_way(&a);
}

// Locked in the middle of the first reading: nothing of that sitting stays, and
// the next one reads on
fn lock_ends_a_reading_under_way(a: &Away) {
    while global().spent(now()).is_some() { std::thread::sleep(Duration::from_millis(200)); }
    a.phone("third");
    a.phone("fourth");
    // a box that answers nothing holds the patient read
    let d = a.w.device("third");
    locked_while(&d, "a box is waited for", || a.relay.silent.store(7, SeqCst), |o| o["reading"] == true && o["rests"] == false);
    a.relay.silent.store(0, SeqCst);
    goes_on(&d);
    let d = a.w.device("fourth");
    locked_while(&d, "it rests after a try that brought nothing", || for i in 0..3 { a.relay.up(i, false); }, |o| o["error"].is_string());
    for i in 0..3 { a.relay.up(i, true); }
    goes_on(&d);
}

fn open(d: &Device) -> serde_json::Value { d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })).unwrap_or_else(|e| json!({ "error": e })) }

fn goes_on(d: &Device) {
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let began = Instant::now();
    while open(d)["reading"] != false {
        assert!(began.elapsed() < Duration::from_secs(150), "{}", open(d));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(commonty_app_photos::photos::library_of(d).unwrap().read().unread() == 0);
    d.lock(Why::Asked);
}

// what is in `dir` and below, with its bytes
fn on_disk(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut all = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() { all.extend(on_disk(&e.path())); } else { all.push((e.path(), std::fs::read(e.path()).unwrap())); }
    }
    all.sort();
    all
}

fn locked_while(d: &Device, what: &str, before: impl FnOnce(), until: impl Fn(&serde_json::Value) -> bool) {
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    before();
    let began = Instant::now();
    while !until(&open(d)) {
        assert!(began.elapsed() < Duration::from_secs(60), "{what}: {}", open(d));
        std::thread::sleep(Duration::from_millis(50));
    }
    let (lib, copy) = (Arc::downgrade(&commonty_app_photos::photos::library_of(d).unwrap()), d.read_copy().unwrap());
    let view = Arc::downgrade(&copy);
    drop(copy);
    d.lock(Why::Asked);
    let locked = Instant::now();
    while lib.strong_count() > 0 && locked.elapsed() < Duration::from_secs(70) { std::thread::sleep(Duration::from_millis(10)); }
    let (gone, files) = (locked.elapsed(), on_disk(&d.dir.join("photos")));
    println!("[lock, {what}] the library let go of after {} ms, copies of the client left {}", gone.as_millis(), view.strong_count());
    // generous: a box is waited for a minute, the next try for seconds
    assert!(gone < Duration::from_secs(1), "{what}: the library is held {gone:?} after the lock");
    if let Some(v) = view.upgrade() { assert!(v.is_revoked() && v.ring().gens.is_empty(), "{what}: a copy that still opens files"); }
    std::thread::sleep(Duration::from_secs(1));
    assert!(on_disk(&d.dir.join("photos")) == files, "{what}: written after the lock");
}
