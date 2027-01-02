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
    // from here on the stand-in's requests count as the relay's do
    commonty_storage_net::relay_budget::count_stand_ins();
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
    opens_held_back(&d);
    // the boxes of the sitting before sign with a key that went at the lock
    d.lock(Why::Asked);
    opens_held_back(&d);
}

fn opens_held_back(d: &Arc<Device>) {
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

// how many photos, and whether the rest is being read
fn open(d: &Device) -> Result<(u64, bool), String> {
    let o = d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 }))?;
    Ok((o["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum(), o["reading"] == true))
}

// The app started with the phone's folder `name`, unlocked as the window
// does, Photos opened and asked again as the page asks: 3 s after a failure,
// 2 s later while it is being read (and each second while some are missing,
// which the page does not). Ends with `all` of them or once
// `until` says so; the device is left running
fn run(a: &Away, name: &str, all: u64, until: impl Fn(usize) -> bool + Send + 'static) -> Arc<Device> {
    a.relay.asked.lock().unwrap().clear();
    let d = Arc::new(a.w.device(name));
    let t0 = Instant::now();
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let b = d.clone();
    std::thread::spawn(move || b.after_unlock());
    let (tx, rx) = std::sync::mpsc::channel();
    let p = d.clone();
    std::thread::spawn(move || loop {
        let began = t0.elapsed();
        let r = open(&p);
        let whole = r.as_ref().is_ok_and(|n| n.0 >= all);
        let wait = match &r { Err(_) => 3000, Ok((_, true)) => 2000, Ok(_) => 1000 };
        if tx.send((began, t0.elapsed(), r)).is_err() || whole { return; }
        std::thread::sleep(Duration::from_millis(wait));
    });
    let (mut first, mut last, mut said) = (None, String::new(), 0);
    loop {
        let asked = a.relay.asked.lock().unwrap().len();
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((began, ended, r)) => {
                if let (None, Ok((n, _))) = (first, &r) { if *n > 0 { first = Some(ended); println!("[{name}] FIRST PHOTOS: {n} at {:.1} s, {asked} requests", ended.as_secs_f32()); } }
                let now = format!("{r:?}");
                if now != last && said < 60 { said += 1; println!("[{name}] asked at {:.1} s, answered at {:.1} s, {asked} requests: {now}", began.as_secs_f32(), ended.as_secs_f32()); }
                last = now;
                if r.is_ok_and(|n| n.0 >= all) { println!("[{name}] ALL at {:.1} s, {asked} requests", ended.as_secs_f32()); return d; }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => panic!("the page's thread ended"),
            Err(_) => {}
        }
        if until(asked) { println!("[{name}] killed at {:.1} s, {asked} requests, first photos {first:?}", t0.elapsed().as_secs_f32()); return d; }
        if t0.elapsed() > Duration::from_secs(env("MOST", 900)) { println!("[{name}] GIVEN UP at {:.0} s, {asked} requests, last {last}, first photos {first:?}", t0.elapsed().as_secs_f32()); return d; }
    }
}

// byte ranges of pieces past their header, as asked
fn ranges(a: &Away) -> Vec<String> {
    a.relay.asked.lock().unwrap().iter().filter(|q| q.what.starts_with("Range") && q.what.contains("pieces/") && q.what.split(' ').nth(2) != Some("0")).map(|q| q.what.clone()).collect()
}

#[test]
#[ignore = "a measurement, some minutes long"]
fn without_an_index() {
    let n = env("N", 1052);
    let t = Instant::now();
    let a = Away::unindexed(n as usize, env("MONTHS", 40) as usize);
    a.phone("phone");
    println!("[set-up] {n} photos, no index, {} s", t.elapsed().as_secs());
    a.relay.trip.store(env("TRIP", 100), SeqCst);
    // from here on the stand-in's requests count as the relay's do
    commonty_storage_net::relay_budget::count_stand_ins();
    let half = env("KILL_AT", n / 2) as usize;
    let d = run(&a, "phone", n, move |asked| asked >= half);
    // killed: what is on its disk now is all the next start has
    let (was, now) = (a.w.tmp.path().join("phone"), a.w.tmp.path().join("killed"));
    assert!(std::process::Command::new("cp").arg("-a").args([&was, &now]).status().unwrap().success());
    d.lock(Why::Asked);
    std::thread::sleep(Duration::from_secs(3));
    let had: std::collections::HashSet<String> = ranges(&a).into_iter().collect();
    run(&a, "killed", n, |_| false);
    let again = ranges(&a);
    let of = |what: &str| a.relay.asked.lock().unwrap().iter().filter(|q| q.what.starts_with(what)).count();
    let asked = a.relay.asked.lock().unwrap().len();
    println!("[killed] {asked} requests: {} ranges, {} of them headers", of("Range"), of("Range") - again.len());
    // one range asked over and over (entries of one bundle) is not the restart's doing
    let once: std::collections::HashSet<&String> = again.iter().collect();
    println!("[killed] different ranges: {} before, {} after, {} in both; the most asked: {:?}", had.len(), once.len(), once.iter().filter(|r| had.contains(**r)).count(),
        once.iter().map(|r| again.iter().filter(|q| q == r).count()).max());
    println!("[killed] entries and tables asked for: {} before, {} after, {} of those a second time", had.len(), again.len(), again.iter().filter(|r| had.contains(*r)).count());
}

// Hidden while the rest of the library is being read: hidden from then on, by
// this start of the app and by the next, stopped right after it or at the end
#[test]
#[ignore = "some minutes long"]
fn a_photo_hidden_while_the_library_is_read_stays_hidden() {
    let n = 400;
    let a = Away::unindexed(n, 8);
    a.phone("phone");
    let ids = |d: &Device| -> (Vec<String>, bool) {
        let ask = |v: serde_json::Value| d.photos(&v).unwrap();
        let o = ask(json!({ "do": "open", "view": "timeline", "dpr": 2.6 }));
        let months: Vec<_> = o["summary"].as_array().unwrap().iter().map(|m| m["month"].clone()).collect();
        let all = months.iter().flat_map(|m| ask(json!({ "do": "month", "view": "timeline", "month": m })).as_array().unwrap().clone()).map(|e| e["id"].as_str().unwrap().to_string()).collect();
        (all, o["reading"] == true)
    };
    let whole = |d: &Device| {
        let began = Instant::now();
        loop {
            let (now, reading) = ids(d);
            if now.len() >= n - 1 && !reading { return now; }
            assert!(began.elapsed() < Duration::from_secs(120), "{} of {n}", now.len());
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    d.after_unlock();
    a.relay.trip.store(150, SeqCst);
    let began = Instant::now();
    let (shown, reading) = loop {
        let now = ids(&d);
        if !now.0.is_empty() { break now; }
        assert!(now.1 && began.elapsed() < Duration::from_secs(60), "nothing shown, reading {}", now.1);
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(reading && shown.len() < n, "{} shown, reading {reading}", shown.len());
    let gone = &shown[0];
    d.photos(&json!({ "do": "hide", "id": gone, "on": true })).unwrap();
    let copied = a.w.tmp.path().join("stopped");
    assert!(std::process::Command::new("cp").arg("-a").args([&a.w.tmp.path().join("phone"), &copied]).status().unwrap().success());
    let (now, reading) = ids(&d);
    println!("[hidden] {} shown when it was hidden, {} after", shown.len(), now.len());
    assert!(reading, "the reading had ended before it was hidden");
    assert!(!now.contains(gone), "shown again at once");
    assert!(!whole(&d).contains(gone), "shown again once all was read");
    d.lock(Why::Asked);
    // started again with no box to ask: what this device kept
    for i in 0..3 { a.relay.up(i, false); }
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let (kept, _) = ids(&d);
    assert!(kept.len() == n - 1 && !kept.contains(gone), "{} kept", kept.len());
    d.lock(Why::Asked);
    for i in 0..3 { a.relay.up(i, true); }
    // stopped right after the hiding, and the rest read by the next start
    let d = Arc::new(a.w.device("stopped"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    assert!(!ids(&d).0.contains(gone), "shown again by the next start");
    assert!(!whole(&d).contains(gone), "shown again by the next start once all was read");
}

// "open" asked once while something else waits for boxes that take a request
// and never answer: how long it takes, or none within the limit
fn open_beside(d: &Arc<Device>, what: &str) {
    let most = Duration::from_secs(env("SILENT_MOST", 90));
    let (tx, rx) = std::sync::mpsc::channel();
    let (p, t) = (d.clone(), Instant::now());
    std::thread::spawn(move || { let _ = tx.send(open(&p)); });
    match rx.recv_timeout(most) {
        Ok(r) => println!("[silent] {what}: open answered after {:.2} s: {r:?}", t.elapsed().as_secs_f32()),
        Err(_) => println!("[silent] {what}: open NOT ANSWERED within {} s", most.as_secs()),
    }
}

#[test]
#[ignore = "a measurement, some minutes long"]
fn open_beside_a_fetch_that_never_answers() {
    let n = env("N", 120);
    // which boxes: all three, or one (bits)
    let who = env("SILENT", 7);
    let a = Away::unindexed(n as usize, 3);
    a.phone("reading");
    a.phone("phone");
    a.relay.trip.store(env("TRIP", 100), SeqCst);
    println!("[silent] boxes {who:03b}");

    // a phone that has the library: a picture's fetch waits, then a writer too
    let d = run(&a, "phone", n, |_| false);
    let token = d.photos(&json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let o = d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })).unwrap();
    let id = o["first"]["entries"][0]["id"].as_str().unwrap().to_string();
    std::thread::sleep(Duration::from_secs(2));
    a.relay.silent.store(who, SeqCst);
    let (p, t) = (d.clone(), Instant::now());
    std::thread::spawn(move || {
        let r = p.photo_bytes(&format!("/{token}/g2/{id}")).map(|b| b.0.len());
        println!("[silent] the picture ended after {:.1} s: {r:?}", t.elapsed().as_secs_f32());
    });
    std::thread::sleep(Duration::from_millis(300));
    open_beside(&d, "beside a picture");
    let p = d.clone();
    std::thread::spawn(move || {
        let t = Instant::now();
        let r = p.photos(&json!({ "do": "refresh" })).map(|_| ());
        println!("[silent] the refresh ended after {:.1} s: {r:?}", t.elapsed().as_secs_f32());
    });
    std::thread::sleep(Duration::from_millis(300));
    open_beside(&d, "beside a picture and a refresh");
    a.relay.silent.store(0, SeqCst);
    std::thread::sleep(Duration::from_secs(5));

    // a phone half way through its first reading
    let d = Arc::new(a.w.device("reading"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    d.after_unlock();
    a.relay.asked.lock().unwrap().clear();
    let (p, t) = (d.clone(), Instant::now());
    std::thread::spawn(move || { let r = open(&p); println!("[silent] the first open ended after {:.1} s: {r:?}", t.elapsed().as_secs_f32()); });
    while a.relay.asked.lock().unwrap().len() < n as usize && t.elapsed() < Duration::from_secs(60) { std::thread::sleep(Duration::from_millis(5)); }
    a.relay.silent.store(who, SeqCst);
    println!("[silent] silent from {:.1} s, {} requests", t.elapsed().as_secs_f32(), a.relay.asked.lock().unwrap().len());
    std::thread::sleep(Duration::from_millis(300));
    open_beside(&d, "half way through the first reading");
    a.relay.silent.store(0, SeqCst);
}

// Nothing of the library here yet and the boxes slow: it is being read, which
// the page says; only a reading that ended with nothing is a failure
#[test]
fn a_library_still_on_its_way_is_no_failure() {
    let a = Away::unindexed(60, 3);
    a.phone("phone");
    a.phone("other");
    a.relay.silent.store(7, SeqCst);
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    assert_eq!(open(&d), Ok((0, true)));
    // the library itself has nothing, whichever view is asked for
    let trash = || d.photos(&json!({ "do": "open", "view": "trash", "dpr": 2.6 })).unwrap();
    assert_eq!(trash()["none"], true);
    a.relay.silent.store(0, SeqCst);
    let whole = Instant::now();
    while open(&d).unwrap() != (60, false) {
        assert!(whole.elapsed() < Duration::from_secs(60), "{:?}", open(&d));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(trash()["none"], false, "an empty Trash is not an empty library");
    d.lock(Why::Asked);
    for i in 0..3 { a.relay.up(i, false); }
    let d = Arc::new(a.w.device("other"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let whole = Instant::now();
    while let Ok(o) = open(&d) {
        assert_eq!(o, (0, true));
        assert!(whole.elapsed() < Duration::from_secs(60), "said to be read with no box there");
        std::thread::sleep(Duration::from_millis(50));
    }
}

// No box ever answers: said after a while, and shown once they do
#[test]
fn boxes_that_never_answer_are_said_to_be_out_of_reach() {
    let a = Away::unindexed(60, 3);
    a.phone("phone");
    a.relay.silent.store(7, SeqCst);
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let began = Instant::now();
    let why = loop {
        match open(&d) {
            Ok(o) => assert_eq!(o, (0, true)),
            Err(e) => break e,
        }
        assert!(began.elapsed() < Duration::from_secs(60), "said to be read for ever");
    };
    assert!(why.starts_with("no box in reach"), "{why}");
    a.relay.silent.store(0, SeqCst);
    let began = Instant::now();
    while !open(&d).is_ok_and(|o| o == (60, false)) {
        assert!(began.elapsed() < Duration::from_secs(120), "never read once they answered");
        std::thread::sleep(Duration::from_millis(100));
    }
}

// The app started again with some of the library still missing, however few:
// said to be still on its way for as long as any of it is
#[test]
fn a_library_with_some_missing_is_never_said_to_be_whole() {
    let a = Away::unindexed(40, 3);
    a.phone("phone");
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    a.relay.trip.store(150, SeqCst);
    let began = Instant::now();
    while open(&d).unwrap().0 == 0 { assert!(began.elapsed() < Duration::from_secs(60)); }
    let stopped = a.w.tmp.path().join("stopped");
    assert!(std::process::Command::new("cp").arg("-a").args([&a.w.tmp.path().join("phone"), &stopped]).status().unwrap().success());
    d.lock(Why::Asked);
    a.relay.silent.store(7, SeqCst);
    let d = Arc::new(a.w.device("stopped"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let (n, reading) = open(&d).unwrap();
    assert!(n > 0 && n < 40, "{n} kept");
    assert!(reading, "{n} of 40 said to be all");
    let trash = d.photos(&json!({ "do": "open", "view": "trash", "dpr": 2.6 })).unwrap();
    assert!(trash["reading"] == true && trash["none"] == false && trash["left"].as_u64() >= Some(40 - n), "{trash}");
    a.relay.silent.store(0, SeqCst);
    a.relay.trip.store(0, SeqCst);
    let began = Instant::now();
    loop {
        let (n, reading) = open(&d).unwrap();
        assert!(reading || n == 40, "{n} of 40 said to be all");
        if !reading { break; }
        assert!(began.elapsed() < Duration::from_secs(120), "{n} of 40");
        std::thread::sleep(Duration::from_millis(50));
    }
}

// Photos added here before the boxes were read at all are shown at once,
// whether the boxes answer or not
#[test]
fn photos_added_before_the_first_reading_are_shown() {
    let a = Away::unindexed(60, 3);
    a.phone("phone");
    let d = Arc::new(a.w.device("phone"));
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&image::RgbImage::from_fn(160, 120, |x, y| image::Rgb([y as u8, x as u8, 7]))).unwrap();
    // a month of its own, whose pack is on no box yet
    let added = d.photos_add(vec![("own.jpg".into(), jpeg, 1_790_000_000)]).unwrap();
    assert!(added[0]["id"].is_string(), "{added}");
    for i in 0..3 { a.relay.up(i, false); }
    // to the end of a reading that brought nothing, and once it has ended
    let mut ended = 0;
    while ended < 3 {
        let o = d.photos(&json!({ "do": "open", "view": "timeline", "dpr": 2.6 })).expect("what is here is shown");
        assert_eq!((&o["summary"][0]["count"], &o["reading"], &o["none"]), (&json!(1), &json!(true), &json!(false)));
        if o["rests"] == true { ended += 1; }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// Nothing read yet and one box out for days: SILENT boxes take a request and
// never answer, GONE ones the relay refuses at once (bits)
#[test]
#[ignore = "a measurement, some minutes long"]
fn a_new_phone_with_a_box_out() {
    let n = env("N", 1052);
    let a = Away::unindexed(n as usize, env("MONTHS", 40) as usize);
    a.phone("phone");
    a.relay.trip.store(env("TRIP", 100), SeqCst);
    commonty_storage_net::relay_budget::count_stand_ins();
    println!("[out] silent {:03b}, gone {:03b}", env("SILENT", 0), env("GONE", 0));
    a.relay.silent.store(env("SILENT", 0), SeqCst);
    for i in 0..3 { a.relay.up(i, env("GONE", 0) >> i & 1 == 0); }
    run(&a, "phone", n, |_| false);
    let of: Vec<usize> = (0..3).map(|i| a.relay.asked.lock().unwrap().iter().filter(|q| q.place == i).count()).collect();
    println!("[out] asked of each box: {of:?}");
}
