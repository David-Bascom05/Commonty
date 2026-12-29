use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};

pub(super) const N: &str = "School/Budget.xlsx";
pub(super) const FILE: &[u8] = include_bytes!("../../../tauri/src/walk_files/budget.xlsx");

pub(super) fn device(dir: &std::path::Path) -> Device {
    crate::register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d.save_file(N, FILE).unwrap();
    d
}
// as the window asks it
pub(super) fn ask(d: &Device, ask: Value) -> Result<Value, String> {
    sheet(d, &serde_json::from_value(ask).unwrap())
}
pub(super) fn opened(d: &Device) -> u64 {
    ask(d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(&d.get_file(N).unwrap()) })).unwrap()["session"].as_u64().unwrap()
}
pub(super) fn set(d: &Device, session: u64, cells: Value) -> Result<Value, String> {
    ask(d, json!({ "do": "set", "session": session, "sheet": "Budget", "cells": cells, "order": "mdy", "now": 46382.5 }))
}
pub(super) fn holds(d: &Device, row: u32, column: u32) -> Holds {
    let b = Book::open(d.get_file(N).unwrap()).unwrap();
    b.value(b.sheet("Budget").unwrap(), row, column)
}
pub(super) fn heads(d: &Device) -> usize {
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
    assert_eq!(ask(&d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": 0, "column": 7, "order": "mdy", "now": 46382.5 })).unwrap(), json!({ "text": "4711", "fixed": null, "style": 0 }));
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

#[test]
fn a_new_spreadsheet_is_empty_can_be_typed_in_and_writes_over_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let made = |name: &str| crate::new_sheet(&d, name).unwrap()["name"].as_str().unwrap().to_string();
    let was = d.get_file(N).unwrap();
    let stem = N.trim_end_matches(".xlsx");
    assert_eq!(made(N), format!("{stem} (2).xlsx"));
    assert_eq!(d.get_file(N).unwrap(), was);
    // without its ending it gets it, in a folder too
    assert_eq!((made("Plans/Next year"), made("Loud.XLSX")), ("Plans/Next year.xlsx".to_string(), "Loud.XLSX".to_string()));
    let name = "Plans/Next year.xlsx";
    let s = ask(&d, json!({ "do": "open", "name": name, "sum": commonty_sheets::sum(&d.get_file(name).unwrap()) })).unwrap()["session"].as_u64().unwrap();
    ask(&d, json!({ "do": "set", "session": s, "sheet": "Sheet1", "cells": [[0, 0, "=1+1"]], "order": "mdy", "now": 46382.5 })).unwrap();
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!(Book::open(d.get_file(name).unwrap()).unwrap().formula(0, 0, 0).as_deref(), Some("1+1"));
    // one that was deleted leaves its name to the next, and stays in Trash
    d.with_client_mut(|c| c.delete(name).map(|_| ()).map_err(|e| e.to_string())).unwrap();
    assert_eq!(made(name), name);
    assert_eq!(Book::open(d.get_file(name).unwrap()).unwrap().formula(0, 0, 0), None);
    d.lock(commonty_app_core::lock::Why::Asked);
    assert!(crate::new_sheet(&d, "x").is_err());
}

#[test]
fn sheets_are_put_in_named_moved_taken_out_and_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let book = || Book::open(d.get_file(N).unwrap()).unwrap();
    let does = |what: Value| { let mut a = json!({ "session": s, "now": 46382.5 }); a.as_object_mut().unwrap().extend(what.as_object().unwrap().clone()); ask(&d, a) };
    let out = does(json!({ "do": "add", "sheet": "Budget" })).unwrap();
    let new = out["at"][0].as_str().unwrap().to_string();
    assert!(out["file"].is_string() && out["at"] == json!([new, 0, 0]));
    does(json!({ "do": "rename", "sheet": new, "name": "Plan & more" })).unwrap();
    ask(&d, json!({ "do": "set", "session": s, "sheet": "Plan & more", "cells": [[0, 0, "=Budget!H1"]], "order": "mdy", "now": 46382.5 })).unwrap();
    does(json!({ "do": "move", "sheet": "Plan & more", "before": "Budget" })).unwrap();
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    let b = book();
    assert_eq!((b.sheet("Plan & more"), b.sheet("Budget"), b.sheet(&new)), (Some(0), Some(1), None));
    assert_eq!(b.formula(0, 0, 0).as_deref(), Some("Budget!H1"));
    // what can't be says why, and one that is not there is none
    assert!(does(json!({ "do": "rename", "sheet": "Budget", "name": "plan & MORE" })).unwrap_err().contains("already"));
    assert!(does(json!({ "do": "delete", "sheet": "Nowhere" })).is_err() && does(json!({ "do": "move", "sheet": "Budget", "before": "Nowhere" })).is_err());
    does(json!({ "do": "delete", "sheet": "Plan & more" })).unwrap();
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!(book().sheet("Plan & more"), None);
    // over the save too
    let back = ask(&d, json!({ "do": "undo", "session": s })).unwrap();
    assert!(back["file"].is_string() && back["at"][0] == "Plan & more" && back["unsaved"] == true);
}

#[test]
fn cells_are_merged_and_rows_frozen_and_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let does = |what: Value| { let mut a = json!({ "session": s, "sheet": "Budget", "now": 46382.5 }); a.as_object_mut().unwrap().extend(what.as_object().unwrap().clone()); ask(&d, a) };
    does(json!({ "do": "set", "cells": [[40, 0, "a"], [40, 1, "b"], [41, 1, "c"]], "order": "mdy" })).unwrap();
    let out = does(json!({ "do": "merge", "area": [40, 0, 41, 1], "how": "center" })).unwrap();
    assert!(out["file"].is_string() && out["lost"] == 2 && out["at"] == json!(["Budget", 40, 0]));
    does(json!({ "do": "freeze", "rows": 2, "columns": 1 })).unwrap();
    for bad in [json!({ "do": "merge", "area": [40, 0, 41, 1], "how": "all" }), json!({ "do": "merge", "area": [41, 0, 40, 1], "how": "one" }), json!({ "do": "freeze", "rows": 2_000_000, "columns": 0 })] {
        assert!(does(bad.clone()).is_err(), "{bad}");
    }
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 40, 0), holds(&d, 41, 1)), (commonty_sheets::Value::Text("a".into()), commonty_sheets::Value::Empty));
    // typed into one that is under another: why not; and all of it back over the save
    assert!(does(json!({ "do": "set", "cells": [[41, 1, "x"]], "order": "mdy" })).unwrap_err().contains("merged"));
    for _ in 0..2 { ask(&d, json!({ "do": "undo", "session": s })).unwrap(); }
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!(holds(&d, 41, 1), commonty_sheets::Value::Text("c".into()));
}

#[test]
fn a_chart_is_made_put_elsewhere_taken_out_and_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let does = |what: Value| { let mut a = json!({ "session": s, "sheet": "Budget", "now": 46382.5 }); a.as_object_mut().unwrap().extend(what.as_object().unwrap().clone()); ask(&d, a) };
    let place = json!([9, 0.0, 20, 0.5, 15, 3.0, 30, 0.0]);
    let out = does(json!({ "do": "chart", "area": [0, 0, 4, 2], "kind": "lines", "place": place })).unwrap();
    let made = out["chart"].as_str().unwrap().to_string();
    assert!(out["file"].is_string() && out["unsaved"] == true);
    does(json!({ "do": "chartPut", "chart": made, "place": [1, 0.0, 2, 0.0, 5, 0.0, 9, 0.0] })).unwrap();
    // what the window makes up is refused
    for bad in [json!({ "do": "chart", "area": [0, 0, 4, 2], "kind": "</c:chart>", "place": place }), json!({ "do": "chart", "area": [0, 0, 4, 2], "kind": "pie", "place": [1.5, 0.0, 2, 0.0, 5, 0.0, 9, 0.0] }),
        json!({ "do": "chart", "area": [4, 0, 0, 2], "kind": "pie", "place": place }), json!({ "do": "chartPut", "chart": "rId99", "place": place }), json!({ "do": "chartPut", "chart": made, "place": [5, 0.0, 2, 0.0, 1, 0.0, 9, 0.0] }), json!({ "do": "chartDelete", "chart": "\"/>" }),
        json!({ "do": "chartKind", "chart": made, "kind": "radar" }), json!({ "do": "chartKind", "chart": "rId99", "kind": "pie" }), json!({ "do": "chartTitle", "chart": made, "text": "x".repeat(300) })] {
        assert!(does(bad.clone()).is_err(), "{bad}");
    }
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    let mut b = Book::open(d.get_file(N).unwrap()).unwrap();
    b.chart(0, &commonty_sheets::Chart::Delete { chart: made.clone() }, 0.0).unwrap();
    // another title and kind
    assert!(does(json!({ "do": "chartKind", "chart": made, "kind": "pie" })).unwrap()["file"].is_string());
    assert!(does(json!({ "do": "chartTitle", "chart": made, "text": "Spent </a:t>" })).unwrap()["file"].is_string());
    // taken out, and back over the save
    does(json!({ "do": "chartDelete", "chart": made })).unwrap();
    assert!(does(json!({ "do": "chartDelete", "chart": made })).is_err());
    assert!(ask(&d, json!({ "do": "undo", "session": s })).unwrap()["file"].is_string());
    does(json!({ "do": "chartDelete", "chart": made })).unwrap();
}

#[test]
fn a_note_is_written_saved_and_taken_off() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let note = |row: u32, text: &str| ask(&d, json!({ "do": "note", "session": s, "sheet": "Budget", "row": row, "column": 1, "text": text, "now": 46382.5 }));
    let out = note(2, "Ask <Ann>").unwrap();
    assert!(out["file"].is_string() && out["unsaved"] == true);
    assert!(note(2_000_000, "x").is_err() && note(2, &"x".repeat(40_000)).is_err());
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    let mut b = Book::open(d.get_file(N).unwrap()).unwrap();
    // the same words are there: nothing changes
    assert!(b.note(0, 2, 1, "Ask <Ann>", 0.0).unwrap().file.is_none());
    assert!(note(2, "").unwrap()["file"].is_string());
    assert!(ask(&d, json!({ "do": "undo", "session": s })).unwrap()["unsaved"] == false);
}

#[test]
fn rows_put_in_are_shown_from_the_file_anew_and_saved() {
    use base64::Engine;
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let lines = |at: u32, count: u32, gone: bool| ask(&d, json!({ "do": "lines", "session": s, "sheet": "Budget", "columns": false, "at": at, "count": count, "gone": gone, "now": 46382.5 }));
    let was = holds(&d, 2, 1);
    let out = lines(1, 2, false).unwrap();
    // what the page is to show is what is saved
    let file = base64::engine::general_purpose::STANDARD.decode(out["file"].as_str().unwrap()).unwrap();
    assert_eq!((commonty_sheets::Book::open(file).unwrap().value(0, 4, 1).clone(), &out["at"], &out["unsaved"]), (was.clone(), &json!(["Budget", 1, 0]), &json!(true)));
    assert!(lines(0, 0, true).is_err() && lines(u32::MAX, 5, true).is_err());
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!(holds(&d, 4, 1), was);
    let back = ask(&d, json!({ "do": "undo", "session": s })).unwrap();
    assert!(back["file"].is_string() && back["unsaved"] == true);
    assert!(ask(&d, json!({ "do": "undo", "session": s })).unwrap()["file"].is_null());
}

#[test]
fn rows_are_sorted_and_saved_and_a_refusal_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[120, 0, "Name"], [120, 1, "Cost"], [121, 0, "pear"], [121, 1, "3"], [122, 0, "fig"], [122, 1, "2"]])).unwrap();
    let sort = |row: u32, down: bool| ask(&d, json!({ "do": "sort", "session": s, "sheet": "Budget", "area": [row, 1, row, 1], "column": 1, "down": down, "now": 46382.5 }));
    // the headings stay, the whole row goes
    let out = sort(120, false).unwrap();
    assert_eq!((&out["at"], &out["file"], out["sheets"]["Budget"].as_array().unwrap().len()), (&json!(["Budget", 121, 0]), &json!(null), 4), "{out}");
    assert!(sort(130, false).unwrap_err().contains("no rows to sort"));
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 120, 0), holds(&d, 121, 0), holds(&d, 122, 1)), (Holds::Text("Name".into()), Holds::Text("fig".into()), Holds::Number(3.0)));
}

#[test]
fn rows_are_filtered_and_saved_so() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[120, 0, "Name"], [120, 1, "Cost"], [121, 0, "pear"], [121, 1, "3"], [122, 0, "fig"], [122, 1, "2"], [123, 0, "=SUBTOTAL(9,B122:B123)"]])).unwrap();
    let area = ask(&d, json!({ "do": "filtering", "session": s, "sheet": "Budget", "area": [121, 0, 122, 0], "column": 0 })).unwrap()["area"].clone();
    assert_eq!(area, json!([121, 0, 122, 1]));
    let filter = |hidden: Value| ask(&d, json!({ "do": "filter", "session": s, "sheet": "Budget", "area": [120, 0, 122, 1], "column": 0, "keep": { "texts": ["fig"], "blank": false, "days": [] }, "hidden": hidden, "now": 46382.5 }));
    assert!(filter(json!([[120, 121]])).is_err());
    assert!(filter(json!([[121, 121]])).unwrap()["file"].is_string());
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 121, 1), holds(&d, 123, 0)), (Holds::Number(3.0), Holds::Number(2.0)));
}

#[test]
fn cells_are_drawn_on_and_the_page_is_told_how_far() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[120, 0, "1"], [121, 0, "2"], [122, 0, "3"], [120, 1, "Mon"]])).unwrap();
    let series = |area: Value, to: Value, other: bool| ask(&d, json!({ "do": "series", "session": s, "sheet": "Budget", "area": area, "to": to, "other": other, "now": 46382.5 }));
    let out = series(json!([120, 1, 120, 1]), Value::Null, false).unwrap();
    assert_eq!((&out["area"], &out["at"]), (&json!([120, 1, 122, 1]), &json!(["Budget", 121, 1])));
    assert_eq!(series(json!([120, 0, 122, 0]), json!([120, 0, 123, 0]), false).unwrap()["area"], json!([120, 0, 123, 0]));
    assert!(series(json!([120, 0, 122, 0]), json!([0, 0, 0, 0]), false).is_err());
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 122, 1), holds(&d, 123, 0)), (Holds::Text("Wed".into()), Holds::Number(4.0)));
}

#[test]
fn words_are_found_replaced_and_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[120, 0, "Zebra 1"], [121, 0, "zebra 2"], [122, 0, "=LEN(\"zebra\")"]])).unwrap();
    let base = |more: Value| { let mut a = json!({ "session": s, "sheet": "Budget", "what": "zebra", "case": false, "whole": false, "order": "mdy", "now": 46382.5 }); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); ask(&d, a) };
    assert_eq!(base(json!({ "do": "find" })).unwrap(), json!({ "cells": [[120, 0], [121, 0], [122, 0]], "more": false }));
    assert!(base(json!({ "do": "find", "what": "" })).is_err());
    let out = base(json!({ "do": "replace", "cells": [[120, 0], [122, 0]], "with": "Ox" })).unwrap();
    assert_eq!((&out["replaced"], &out["at"]), (&json!([2, 0]), &json!(["Budget", 120, 0])));
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 120, 0), holds(&d, 121, 0), holds(&d, 122, 0)), (Holds::Text("Ox 1".into()), Holds::Text("zebra 2".into()), Holds::Number(2.0)));
}

#[test]
fn a_look_is_given_told_to_the_page_and_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let dress = |look: Value| ask(&d, json!({ "do": "dress", "session": s, "sheet": "Budget", "area": [0, 7, 0, 7], "look": look }));
    let out = dress(json!({ "bold": true, "colour": "#C00000", "ground": "", "across": "center", "numbers": "euros" })).unwrap();
    let style = out["styles"][0].clone();
    assert_eq!((&style[2]["bold"], &style[2]["colour"], &style[2]["ground"], &style[2]["across"]), (&json!(true), &json!("#c00000"), &json!(null), &json!("center")));
    assert!(style[2]["code"].as_str().unwrap().contains('€') && out["sheets"]["Budget"] == json!([[0, 7, null, style[0], 0]]), "{out}");
    assert_eq!(ask(&d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": 0, "column": 7, "order": "mdy", "now": 46382.5 })).unwrap()["style"], style[0]);
    let out = dress(json!({ "borders": "outside" })).unwrap();
    assert_eq!((&out["styles"][0][2]["left"], &out["styles"][0][2]["bottom"]), (&json!([1, "solid", "#000000"]), &json!([1, "solid", "#000000"])));
    let out = dress(json!({ "borders": "none" })).unwrap();
    assert!(out["sheets"]["Budget"][0][3].is_number() && out["file"].is_null());
    // with another size the file is shown anew
    assert!(dress(json!({ "size": 18.5 })).unwrap()["file"].is_string());
    ask(&d, json!({ "do": "undo", "session": s })).unwrap();
    for bad in [json!({ "size": 0 }), json!({ "size": 1e300 }), json!({ "size": -4 }), json!({ "borders": "double" }), json!({ "colour": "red" }), json!({ "colour": "#12345é" }), json!({ "across": "up" }), json!({ "numbers": "[$x]" })] {
        assert!(dress(bad).is_err());
    }
    assert!(serde_json::from_value::<Sheet>(json!({ "do": "dress", "session": s, "sheet": "Budget", "area": [0, 7, 0, 7], "look": { "font": "x" } })).is_err());
    let before = heads(&d);
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((heads(&d), holds(&d, 0, 7)), (before, Holds::Empty));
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
