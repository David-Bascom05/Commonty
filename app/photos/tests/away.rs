//! How long Photos takes to open, by what it waits for
#![cfg(unix)]
mod common;
use common::*;
use commonty_app_core::lock::Why;
use commonty_app_device::{device::Device, testing::PIN};
use commonty_app_photos::prelude::*;
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn env(k: &str, d: u64) -> u64 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }

// unlock as the window does, then the page's own calls: "open", again 3 s
// after one that failed, then a screenful of pictures, six at once. Returns
// what the unlock left running
fn time_open(a: &Away, d: &Arc<Device>, label: &str, unlock: bool) -> Option<std::thread::JoinHandle<()>> {
    a.relay.asked.lock().unwrap().clear();
    let conns = a.relay.connections.load(SeqCst);
    let t0 = Instant::now();
    let ms = |t: Instant| t.duration_since(t0).as_millis();
    let behind = unlock.then(|| {
        d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
        let b = d.clone();
        std::thread::spawn(move || b.after_unlock())
    });
    let (unlocked, tap) = (t0.elapsed().as_millis(), Instant::now());
    let since = || tap.elapsed().as_millis();
    let mut tries = 1;
    let o = loop {
        match d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })) {
            Ok(o) if !o["first"].is_null() => break o,
            r => println!("[{label}] open failed at {} ms: {:?}", ms(Instant::now()), r.map(|_| "empty")),
        }
        assert!(t0.elapsed() < Duration::from_secs(120));
        tries += 1;
        std::thread::sleep(Duration::from_secs(3));
    };
    let counted = since();
    let count: u64 = o["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum();
    let token = o["token"].as_str().unwrap().to_string();
    let mut ids = vec![];
    for m in o["summary"].as_array().unwrap() {
        if ids.len() >= 24 { break; }
        for e in d.photos(&json!({ "do": "month", "view": "timeline", "month": m["month"] })).unwrap().as_array().unwrap() { ids.push(e["id"].as_str().unwrap().to_string()); }
    }
    ids.truncate(24);
    let (next, first, bad) = (AtomicUsize::new(0), AtomicU64::new(u64::MAX), AtomicUsize::new(0));
    std::thread::scope(|s| for _ in 0..6 { s.spawn(|| loop {
        let Some(id) = ids.get(next.fetch_add(1, SeqCst)) else { break };
        match d.photo_bytes(&format!("/{token}/g2/{id}")) {
            Ok(_) => { first.fetch_min(since() as u64, SeqCst); }
            Err(_) => { bad.fetch_add(1, SeqCst); }
        }
    }); });
    let asked = a.relay.asked.lock().unwrap();
    println!("[{label}] unlock {unlocked}; after the tap: {count} counted {counted} (try {tries}), first picture {}, screenful {} ({} not read); relay {} requests, {} connections",
        first.load(SeqCst), since(), bad.load(SeqCst), asked.len(), a.relay.connections.load(SeqCst) - conns);
    if env("SAY", 0) > 0 { for q in asked.iter() { println!("   {:6} ms box{} {}", ms(q.at), q.place, q.what.replace("pieces/", "").chars().filter(|c| !c.is_ascii_hexdigit() || c.is_ascii_digit()).take(60).collect::<String>()); } }
    behind
}

#[test]
#[ignore = "a measurement"]
fn measured() {
    let t = Instant::now();
    let home = env("HOME_TOO", 0) > 0;
    let a = Away::new(env("N", 120) as usize, env("MONTHS", 12) as usize, home);
    println!("[library] made in {} s, at home {home}", t.elapsed().as_secs());
    a.relay.trip.store(env("TRIP", 100), SeqCst);
    for round in 0..env("ROUNDS", 1) {
        for gone in [None, Some(0), Some(1), Some(2)] {
            if home && gone.is_some() { continue; }
            let (name, label) = (format!("phone{round}{gone:?}"), gone.map_or("all boxes".to_string(), |i| format!("box{i} gone")));
            a.phone(&name);
            if let Some(i) = gone { a.relay.up(i, false); }
            for what in ["new phone", "known, app started again"] {
                let d = Arc::new(a.w.device(&name));
                let behind = time_open(&a, &d, &format!("{what}, {label}"), true);
                time_open(&a, &d, &format!("opened again, {label}"), false);
                d.lock(Why::Asked);
                let _ = behind.unwrap().join();
            }
            if let Some(i) = gone { a.relay.up(i, true); }
        }
    }
}

// Unlocked is shown before the transport is up, which can take long on a
// phone: what is opened meanwhile is read from the boxes all the same
#[test]
fn photos_opens_while_the_transport_starts() {
    let a = Away::new(60, 3, false);
    a.phone("phone");
    let d = Arc::new(a.w.device("phone"));
    d.net.transport_held.store(true, SeqCst);
    let u = d.clone();
    let unlock = std::thread::spawn(move || u.unlock_now(Some(PIN), &|_| Ok(())).unwrap());
    while d.session().is_none() {
        assert!(!unlock.is_finished());
        std::thread::sleep(Duration::from_millis(2));
    }
    let o = d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })).map(|o| o["first"]["entries"].as_array().map_or(0, Vec::len));
    assert!(!unlock.is_finished(), "the transport was to be held back");
    d.net.transport_held.store(false, SeqCst);
    unlock.join().unwrap();
    assert_eq!(o, Ok(20), "opened with the first try");
}
