use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};

const N: &str = "School/Budget.xlsx";
const FILE: &[u8] = include_bytes!("../../../tauri/src/walk_files/budget.xlsx");

fn device(dir: &std::path::Path) -> Device {
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d.save_file(N, FILE).unwrap();
    d
}
// as the window asks it
fn ask(d: &Device, ask: Value) -> Result<Value, String> {
    sheet(d, &serde_json::from_value(ask).unwrap())
}
fn opened(d: &Device) -> u64 {
    ask(d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(&d.get_file(N).unwrap()) })).unwrap()["session"].as_u64().unwrap()
}
fn set(d: &Device, session: u64, cells: Value) -> Result<Value, String> {
    ask(d, json!({ "do": "set", "session": session, "sheet": "Budget", "cells": cells, "order": "mdy", "year": 2026 }))
}
fn holds(d: &Device, row: u32, column: u32) -> Holds {
    let b = Book::open(d.get_file(N).unwrap()).unwrap();
    b.value(b.sheet("Budget").unwrap(), row, column)
}
fn heads(d: &Device) -> usize {
    d.with_client(|c| Ok(c.heads_of(N).len())).unwrap()
}

#[test]
fn a_save_is_a_new_version_and_the_one_before_stays() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let first = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
    let s = opened(&d);
    let out = set(&d, s, json!([[0, 7, "4711"], [30, 0, "new"]])).unwrap();
    assert_eq!((&out["sheets"]["Budget"][0], &out["unsaved"], &out["undo"], &out["redo"]), (&json!([0, 7, 4711.0, 0, 0]), &json!(true), &json!(true), &json!(false)));
    // nothing is written before it is saved
    assert_eq!(d.get_file(N).unwrap(), FILE);
    assert_eq!(ask(&d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": 0, "column": 7, "order": "mdy", "year": 2026 })).unwrap(), json!({ "text": "4711", "fixed": null }));
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap(), json!({ "beside": false }));
    assert_eq!(holds(&d, 0, 7), Holds::Number(4711.0));
    d.with_client(|c| {
        assert!(c.versions_of(N).iter().any(|v| v.id == first) && !c.is_forgotten(first));
        Ok(())
    }).unwrap();
    // taken back after the save, and saved again on top
    assert_eq!(ask(&d, json!({ "do": "undo", "session": s })).unwrap()["unsaved"], json!(true));
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap(), json!({ "beside": false }));
    assert_eq!((holds(&d, 0, 7), heads(&d)), (Holds::Empty, 1));
    assert_eq!(ask(&d, json!({ "do": "redo", "session": s })).unwrap()["sheets"]["Budget"].as_array().unwrap().len(), 2);
}

#[test]
fn what_another_device_saved_meanwhile_is_kept_beside_it() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[0, 7, "1"]])).unwrap();
    d.save_file(N, b"another").unwrap();
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap(), json!({ "beside": true }));
    assert_eq!(heads(&d), 2);
    // the page shows what is no longer there: no cell is changed by its look
    let old = ask(&d, json!({ "do": "open", "name": N, "sum": 1 }));
    assert!(old.unwrap_err().contains("has changed"));
}

#[test]
fn a_lock_a_refusal_and_a_file_closed_write_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[0, 7, "1"]])).unwrap();
    assert!(ask(&d, json!({ "do": "set", "session": s, "sheet": "No such", "cells": [], "order": "mdy", "year": 2026 })).is_err());
    assert!(set(&d, s, json!([[4_000_000, 0, "x"]])).is_err() && set(&d, s + 1, json!([])).is_err());
    d.lock(Why::Asked);
    assert!(ask(&d, json!({ "do": "save", "session": s })).is_err());
    d.unlock(Some(PIN)).unwrap();
    // the lock dropped it
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })), Err("This spreadsheet is not open.".into()));
    let s = opened(&d);
    ask(&d, json!({ "do": "close", "session": s })).unwrap();
    assert!(ask(&d, json!({ "do": "undo", "session": s })).is_err());
    assert_eq!((d.get_file(N).unwrap() == FILE, heads(&d)), (true, 1));
    // the window can't say where a save goes
    assert!(serde_json::from_value::<Sheet>(json!({ "do": "save", "session": s, "name": "x" })).is_err());
}
