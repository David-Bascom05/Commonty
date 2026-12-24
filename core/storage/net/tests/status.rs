// `commonty-storage-box status --json`: the box's last round and the owners'
// signed health records, as numbers the box report can alert on.
use commonty_storage::boxes::{MemStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::health::{Health, HEALTH};
use commonty_storage::repair::Report;
use commonty_storage_net::config::BoxConfig;
use commonty_storage_net::status::{round_json, status};
use std::sync::Arc;
use tempfile::TempDir;

fn cfg() -> BoxConfig {
    serde_json::from_str(
        r#"{ "listen": "127.0.0.1:0", "data": "/nonexistent", "key_file": "/nonexistent/key",
             "name": "box0", "repair_every": 300 }"#,
    )
    .unwrap()
}

#[test]
fn status_reports_missing_pieces_ratio_and_history() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let t0 = 1_000_000;
    c.clock = Some(t0);
    let owner = c.owner();
    // one box: the 2+1 target is stored 1+0, two pieces short
    let raw = Arc::new(MemStore::new(1 << 40));
    let scoped: Arc<dyn PieceStore> = Arc::new(Scoped::new(raw.clone(), &owner));
    c.attach(100, "r", "h", "box0", scoped.clone());
    // history: a file changed many times, big against what is current
    for i in 0..5u8 {
        c.put("doc", &vec![i; 3 << 20]).unwrap();
    }
    c.put("note", b"hello").unwrap();
    c.sync().unwrap();

    let h = Health::decode(&scoped.get(HEALTH).unwrap()).unwrap();
    assert_eq!(h.under_target_files, 2);
    assert!(h.missing_pieces >= 2);
    assert!(h.history_bytes > h.current_bytes);

    let quiet = Report::default();
    let s = status(
        &cfg(),
        raw.clone(),
        &[owner],
        Some(round_json(t0, &quiet)),
        t0 + 10,
    );
    assert_eq!(s["under_target_files"], 2);
    assert_eq!(s["missing_pieces"].as_u64(), Some(h.missing_pieces));
    assert_eq!(s["history_bytes"].as_u64(), Some(h.history_bytes));
    let share = s["history_share"].as_f64().unwrap();
    assert!(share > 0.5 && share < 1.0, "{share}");
    assert_eq!(s["owners_reported"], 1);
    let alerts: Vec<String> = s["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect();
    assert!(alerts.iter().any(|a| a.contains("missing")), "{alerts:?}");
    assert!(alerts.iter().any(|a| a.contains("below their ratio")));
    // under a gigabyte, history is not an alert
    assert!(!alerts.iter().any(|a| a.contains("history")));
    assert!(!alerts.iter().any(|a| a.contains("repair round")));
    // no peers: the only copy, said loudly even with nothing missing
    assert_eq!(s["boxes"], 1);
    assert!(alerts.iter().any(|a| a.starts_with("ONE COPY ONLY")));

    // the box's own round found more missing; no round at all is an alert
    let lost = Report {
        missing_pieces: 7,
        short_stripes: 3,
        no_room: 2,
        ..Report::default()
    };
    let s = status(
        &cfg(),
        raw.clone(),
        &[owner],
        Some(round_json(t0, &lost)),
        t0,
    );
    assert_eq!(s["missing_pieces"], 7);
    assert_eq!(s["unplaceable_pieces"], 2);
    // behind, and why
    let slow = Report { behind: 40, relay_only: vec!["box2".into()], ..Report::default() };
    assert!(commonty_storage_net::service::describe(&slow).ends_with("behind: 40 piece(s) of boxes gone not rebuilt yet: only the relay reaches box2, a few pieces a day"));
    let s = status(&cfg(), raw.clone(), &[owner], Some(round_json(t0, &slow)), t0);
    assert_eq!(s["behind_pieces"], 40);
    assert!(s["alerts"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("only the relay reaches box2")));
    let s = status(&cfg(), raw.clone(), &[owner], None, t0);
    assert!(s["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a.as_str().unwrap().contains("repair round")));

    // a record nobody of the owner signed counts for nothing
    let mut forged = h.clone();
    forged.history_bytes = 1 << 40;
    scoped.put(HEALTH, &forged.encode()).unwrap();
    let s = status(&cfg(), raw, &[owner], Some(round_json(t0, &quiet)), t0);
    assert_eq!(s["owners_reported"], 0);
    assert_eq!(s["history_bytes"], 0);
}

#[test]
fn a_box_with_a_peer_is_not_the_only_copy() {
    let mut c = cfg();
    c.peers = serde_json::from_str(&format!(
        r#"[{{ "key": "{}", "name": "box1" }}]"#,
        "ab".repeat(32)
    ))
    .unwrap();
    let raw = Arc::new(MemStore::new(1 << 30));
    let s = status(&c, raw, &[], Some(round_json(5, &Report::default())), 5);
    assert_eq!(s["boxes"], 2);
    assert!(!s["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a.as_str().unwrap().starts_with("ONE COPY ONLY")));
}
