//! What a new device away from home asks of the storage Worker's relay in its
//! first ten minutes: it joins, syncs, opens Photos and looks through the
//! grid. On 2027-01-01 a new phone spent its day's requests on that
//! (docs/internal/cloudflare-budget.md, Per path caps)
use crate::prelude::*;
use commonty_app_core::commands::Manage;
use commonty_app_device::testing::relay::{asks, poll, relayed, signed_up, Relay};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

const BOXES: u8 = 3;
const MONTHS: u32 = 12;
const A_MONTH: u32 = 8;

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x * seed) as u8, (y * 3) as u8, (seed * 7) as u8]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

// what the devices but `other` asked, and the relays told of an account
fn asked(relays: &[Arc<Relay>], other: &[u8; 32]) -> BTreeMap<String, u32> {
    let mut all = BTreeMap::new();
    for r in relays {
        for (what, n) in r.asked.lock().unwrap().iter().filter(|(who, _)| *who != other).flat_map(|(_, all)| all) {
            *all.entry(what.clone()).or_default() += n;
        }
    }
    all
}

// once nothing more was asked for two seconds
fn at_rest(relays: &[Arc<Relay>], other: &[u8; 32]) -> u32 {
    let total = || asked(relays, other).values().sum::<u32>();
    loop {
        let was = total();
        std::thread::sleep(Duration::from_secs(2));
        if total() == was {
            return was;
        }
    }
}

#[test]
fn a_new_device_asks_the_relay_for_little() {
    crate::register();
    let (w, laptop) = signed_up();
    let mut relays = Vec::new();
    for n in 0..BOXES {
        let (relay, at) = relayed(&w.tmp.path().join(format!("box{n}")), laptop.test_storage_root(), 11 + n);
        laptop.test_add_box_at(&at).unwrap();
        relays.push(relay);
    }
    let files = (0..MONTHS * A_MONTH).map(|k| (format!("{k}.jpg"), jpeg(k + 1), 1_600_000_000 + i64::from(k / A_MONTH) * 31 * 86_400 + i64::from(k))).collect();
    laptop.photos_add(files).unwrap();
    laptop.sync_now().unwrap().unwrap();
    let other = laptop.with_client(|c| Ok(c.device_key().public())).unwrap();
    at_rest(&relays, &[0; 32]);

    let mut last = 0;
    let mut step = |what: &str| {
        let now = at_rest(&relays, &other);
        eprintln!("{what}: {} requests", now - last);
        last = now;
    };
    for r in &relays {
        r.asked.lock().unwrap().clear();
    }
    let phone = w.device("phone");
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    // told here: an app tells a relay of its account once a run, which was before the phone came
    let devices = laptop.with_client(|c| Ok(c.account().devices().iter().map(|d| d.sign).collect::<Vec<_>>())).unwrap();
    for r in &relays {
        r.known.lock().unwrap().extend(&devices);
    }
    assert!(poll(&phone).unwrap().done);
    step("joined");
    phone.sync_now().unwrap().unwrap();
    step("the first sync");
    while phone.photos(&json!({ "do": "open", "view": "timeline" })).unwrap()["reading"] == true { std::thread::sleep(std::time::Duration::from_millis(50)); }
    let months = phone.photos(&json!({ "do": "summary" })).unwrap();
    step("Photos opened");
    let mut ids = Vec::new();
    for m in months.as_array().unwrap() {
        let month = phone.photos(&json!({ "do": "month", "month": m["month"] })).unwrap();
        ids.extend(month.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()));
    }
    assert_eq!(ids.len() as u32, MONTHS * A_MONTH);
    let token = crate::photos::session_token(&phone).unwrap();
    for id in &ids {
        phone.photo_bytes(&format!("/{token}/g/{id}")).unwrap();
    }
    step("the grid, from end to end");
    phone.sync_now().unwrap().unwrap();
    step("the sync after ten minutes");
    eprintln!("{:#?}", asked(&relays, &other));
    assert!(last <= 300, "{last} requests");
}
