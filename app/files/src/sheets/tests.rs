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
    ask(d, json!({ "do": "set", "session": session, "sheet": "Budget", "cells": cells, "order": "mdy", "now": 46382.5 }))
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
    assert_eq!(ask(&d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": 0, "column": 7, "order": "mdy", "now": 46382.5 })).unwrap(), json!({ "text": "4711", "fixed": null }));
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
    assert!(ask(&d, json!({ "do": "set", "session": s, "sheet": "No such", "cells": [], "order": "mdy", "now": 46382.5 })).is_err());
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

#[test]
fn a_formula_is_typed_copied_and_saved_with_its_result() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[0, 7, "4"], [1, 7, "5"], [0, 8, "=H1*10"]])).unwrap();
    ask(&d, json!({ "do": "copy", "session": s, "sheet": "Budget", "area": [0, 8, 0, 8], "cut": false })).unwrap();
    let out = ask(&d, json!({ "do": "paste", "session": s, "sheet": "Budget", "area": [1, 8, 1, 8], "now": 46382.5 })).unwrap();
    assert_eq!(out["sheets"]["Budget"], json!([[1, 8, 50.0, 0, 0]]));
    ask(&d, json!({ "do": "fill", "session": s, "sheet": "Budget", "area": [0, 8, 2, 8], "across": false, "now": 46382.5 })).unwrap();
    assert_eq!(ask(&d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": 2, "column": 8, "order": "mdy", "now": 46382.5 })).unwrap()["text"], json!("=H3*10"));
    assert!(set(&d, s, json!([[0, 7, "=I1"]])).unwrap_err().contains("own result"));
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 0, 8), holds(&d, 1, 8), holds(&d, 2, 8)), (Holds::Number(40.0), Holds::Number(50.0), Holds::Number(0.0)));
}

// renamed while it is open, here or on another device, once and again, with its
// folder, changed there as well, or with another file under its old name
#[test]
fn a_save_goes_into_the_file_under_its_new_name() {
    use commonty_app_device::testing::{second, until_whole, with_slow_box};
    const TO: &str = "School/Budget 2027.xlsx";
    for elsewhere in [false, true] {
        for case in ["renamed", "twice", "folder", "changed", "taken"] {
            let tmp = tempfile::tempdir().unwrap();
            let (d, slow) = with_slow_box(&tmp.path().join("a"));
            d.save_file(N, FILE).unwrap();
            until_whole(&d);
            let mut other = second(&d, &tmp.path().join("b"), &slow);
            let s = opened(&d);
            set(&d, s, json!([[0, 7, "4711"]])).unwrap();
            let to = if case == "folder" { "Work/Budget.xlsx" } else { TO };
            let moves = |c: &mut commonty_storage::client::Client| {
                match case {
                    "folder" => drop(c.rename_folder("School", "Work").unwrap()),
                    "twice" => drop((c.rename(N, "Other.xlsx").unwrap(), c.rename("Other.xlsx", TO).unwrap())),
                    _ => drop(c.rename(N, TO).unwrap()),
                }
                match case {
                    "changed" => drop(c.put(TO, b"another").unwrap()),
                    "taken" => drop(c.put(N, b"another").unwrap()),
                    _ => {}
                }
            };
            if elsewhere {
                moves(&mut other);
                other.sync().unwrap();
                until_whole(&d);
            } else {
                d.with_client_mut(|c| { moves(c); Ok(()) }).unwrap();
            }
            let changed = case == "changed";
            let out = ask(&d, json!({ "do": "save", "session": s })).unwrap();
            assert_eq!(out, json!({ "beside": changed, "named": to }), "{case}, elsewhere {elsewhere}");
            let mine = d.with_client(|c| {
                assert_eq!(c.heads_of(N).len(), usize::from(case == "taken"), "{case}, elsewhere {elsewhere}");
                let all: Vec<Vec<u8>> = c.heads_of(to).iter().map(|v| c.read_version(v).unwrap()).collect();
                assert_eq!((all.len(), all.contains(&b"another".to_vec())), (1 + usize::from(changed), changed));
                Ok(all.into_iter().find(|b| b != b"another").unwrap())
            }).unwrap();
            let b = Book::open(mine).unwrap();
            assert_eq!(b.value(b.sheet("Budget").unwrap(), 0, 7), Holds::Number(4711.0));
            if case == "taken" { assert_eq!(d.get_file(N).unwrap(), b"another"); }
            // and the next save goes on top of it
            ask(&d, json!({ "do": "undo", "session": s })).unwrap();
            assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap()["named"], Value::Null);
            assert_eq!(d.with_client(|c| Ok(c.heads_of(to).len())).unwrap(), 1 + usize::from(changed));
        }
    }
}

// the page still has the old name when the first cell is changed
#[test]
fn a_file_renamed_before_its_first_change_opens_by_its_old_name() {
    const TO: &str = "Budget 2027.xlsx";
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let sum = commonty_sheets::sum(FILE);
    d.with_client_mut(|c| c.rename(N, TO).map_err(|e| e.to_string())).unwrap();
    let s = ask(&d, json!({ "do": "open", "name": N, "sum": sum })).unwrap()["session"].as_u64().unwrap();
    set(&d, s, json!([[0, 7, "4711"]])).unwrap();
    // the page is told its name though the file moved before it was opened here
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap(), json!({ "beside": false, "named": TO }));
    assert!(d.get_file(N).is_err() && d.get_file(TO).unwrap() != FILE);
    // one thrown away is no longer there to change
    d.with_client_mut(|c| c.delete(TO).map(drop).map_err(|e| e.to_string())).unwrap();
    assert!(ask(&d, json!({ "do": "open", "name": N, "sum": sum })).is_err());
}
