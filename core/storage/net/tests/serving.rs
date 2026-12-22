//! What a box says of the services it serves (docs/design/uptime.md)

use commonty_storage::boxes::{DirStore, MemStore, PieceStore};
use commonty_storage_net::serving::*;
use serde_json::json;

fn errors(report: &serde_json::Value, service: &str) -> serde_json::Value {
    report["serving"].as_array().unwrap().iter().find(|s| s["service"] == service).unwrap()["errors"].clone()
}

#[test]
fn the_check_writes_reads_and_removes_a_piece_of_nobodys() {
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create_local(&dir.path().join("pieces")).unwrap();
    let found = check(&store, 7);
    assert!(!found.failed);
    assert!(store.list("").unwrap().iter().all(|n| n != "status-check"), "nothing left behind");
    let memory = MemStore::default();
    assert!(!check(&memory, 7).failed);
}

#[test]
fn a_box_says_what_failed_and_no_counts_or_owners() {
    let serving = Serving::default();
    let well = serving.report(Store::default(), &[("attic".into(), true)], 1000);
    assert_eq!(well["serving"].as_array().unwrap().len(), 4);
    assert_eq!(errors(&well, "files"), json!([]));
    assert_eq!(well["reached"], json!([["attic", true]]));

    let sick = serving.report(Store { failed: true, full: true }, &[], 1001);
    assert_eq!(
        errors(&sick, "files"),
        json!([{ "kind": "own", "of": "storage-full" }, { "kind": "own", "of": "check-piece-failed" }])
    );
    assert_eq!(errors(&sick, "movies"), json!([{ "kind": "own", "of": "check-piece-failed" }]));
    assert_eq!(errors(&sick, "network"), json!([]));

    for _ in 0..40 {
        serving.note(true, true, 2000);
    }
    let failing = serving.report(Store::default(), &[], 2001);
    assert_eq!(errors(&failing, "files"), json!([{ "kind": "failing", "of": "upload" }]));
    assert_eq!(errors(&failing, "movies"), json!([]));
    assert!(!failing.to_string().contains("40"));
}

#[test]
fn an_old_report_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("serving.json");
    save(&path, &Serving::default().report(Store::default(), &[], 5000)).unwrap();
    assert!(read(&path, 5000 + STALE_AFTER).unwrap().get("at").is_none());
    assert!(read(&path, 5001 + STALE_AFTER).is_none());
}
