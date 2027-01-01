use super::tests::*;
use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{again as started, PIN};

// the app ended with nothing said to it, and started anew
fn ended(d: Device, dir: &std::path::Path) -> Device {
    drop(d);
    let d = started(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}
fn back(d: &Device) -> (u64, Value) {
    let mut out = ask(d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(&d.get_file(N).unwrap()) })).unwrap();
    (out["session"].as_u64().unwrap(), out["back"].take())
}
fn kept(d: &Device) -> bool {
    ask(d, json!({ "do": "kept", "name": N })).unwrap() == json!(true)
}
fn look(d: &Device, s: u64, row: u32, column: u32) -> Value {
    ask(d, json!({ "do": "look", "session": s, "sheet": "Budget", "row": row, "column": column, "order": "mdy", "now": 46382.5 })).unwrap()["text"].take()
}
// where a part of it is kept, by the version that was opened
fn place(d: &Device, part: &str) -> String {
    let base = d.with_client(|c| Ok(show_version(&c.heads_of(N)[0].id))).unwrap();
    format!("files/typed/{part}/{base}/{N}")
}
// what is on the disk of it
fn here(d: &Device) -> Vec<std::path::PathBuf> {
    let under = |p: std::path::PathBuf| std::fs::read_dir(p).into_iter().flatten().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    under(d.storage_dir().join("here")).into_iter().flat_map(|p| if p.is_dir() { under(p) } else { vec![p] }).collect()
}
fn undo(d: &Device, s: u64) -> Value {
    ask(d, json!({ "do": "undo", "session": s })).unwrap()
}

/// The app as its own process, for the test below: types until it is ended
#[test]
#[ignore = "run by what_was_typed_outlives_an_app_that_is_killed"]
fn types_until_it_is_killed() {
    let dir = std::path::PathBuf::from(std::env::var("COMMONTY_TYPES_IN").unwrap());
    let d = device(&dir);
    let s = opened(&d);
    for n in 0..u32::MAX {
        set(&d, s, json!([[200 + n, 0, format!("line {n}")]])).unwrap();
        ask(&d, json!({ "do": "typing", "session": s, "sheet": "Budget", "row": 201 + n, "column": 0, "text": format!("half of {n}") })).unwrap();
        // said once it was answered: from here on it may not be lost
        std::fs::write(dir.join("typing"), n.to_string()).unwrap();
        std::fs::rename(dir.join("typing"), dir.join("typed")).unwrap();
    }
}

#[test]
fn what_was_typed_outlives_an_app_that_is_killed() {
    let tmp = tempfile::tempdir().unwrap();
    crate::register();
    let mut app = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture", "sheets::kept_tests::types_until_it_is_killed"])
        .env("COMMONTY_TYPES_IN", tmp.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let said = || std::fs::read_to_string(tmp.path().join("typed")).ok().and_then(|s| s.parse::<u32>().ok());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while said().is_none_or(|n| n < 20) && app.try_wait().unwrap().is_none() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.kill().unwrap();
    app.wait().unwrap();
    let last = said().expect("it typed");
    assert!(last >= 20);

    let d = started(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(kept(&d));
    let (s, out) = back(&d);
    for n in 0..=last {
        assert_eq!(look(&d, s, 200 + n, 0), json!(format!("line {n}")));
    }
    // and the cell it was in the middle of
    let half = out["typing"]["text"].as_str().map(|t| t.to_string());
    assert!(half.is_none_or(|t| t.starts_with("half of ")), "{out}");
    assert_eq!((&out["unsaved"], &out["short"], &out["beside"]), (&json!(true), &json!(false), &json!(false)));
    // the file is as it was until it is saved
    assert_eq!(d.get_file(N).unwrap(), FILE);
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!(holds(&d, 200, 0), Holds::Text("line 0".into()));
    assert!(!kept(&d));
}

#[test]
fn half_a_cell_every_step_and_undo_come_back() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    let budget = |more: Value| { let mut a = json!({ "session": s, "sheet": "Budget" }); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); a };
    set(&d, s, json!([[200, 0, "1"], [201, 0, "=A201+1"]])).unwrap();
    for a in [
        json!({ "do": "copy", "area": [200, 0, 201, 0], "cut": false }), json!({ "do": "paste", "area": [200, 1, 200, 1], "now": 46382.5 }),
        json!({ "do": "series", "area": [200, 0, 200, 0], "to": [200, 0, 200, 3], "other": true, "now": 46382.5 }),
        json!({ "do": "dress", "area": [200, 0, 200, 0], "look": { "bold": true, "colour": "#c00000" } }),
        json!({ "do": "dress", "area": [200, 0, 200, 0], "look": { "size": 18, "borders": "all" }, "now": 46382.5 }),
        json!({ "do": "lines", "columns": false, "at": 100, "count": 2, "gone": false, "now": 46382.5 }),
        json!({ "do": "size", "columns": true, "sizes": [[1, 1, 140.0]], "now": 46382.5 }),
        json!({ "do": "add", "now": 46382.5 }), json!({ "do": "move", "before": null, "now": 46382.5 }),
    ] {
        let said = ask(&d, budget(a.clone())).unwrap_or_else(|e| panic!("{a}: {e}"));
        assert!(said.get("unkept").is_none(), "{said}");
    }
    ask(&d, budget(json!({ "do": "typing", "row": 7, "column": 2, "text": "=SUM(A" }))).unwrap();
    let was: Vec<Value> = (200..205).flat_map(|r| (0..4).map(move |c| (r, c))).map(|(r, c)| look(&d, s, r, c)).collect();
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!(out["typing"], json!({ "sheet": "Budget", "row": 7, "column": 2, "text": "=SUM(A" }));
    assert!(out["file"].is_string() && out["undo"] == json!(true));
    assert_eq!((200..205).flat_map(|r| (0..4).map(move |c| (r, c))).map(|(r, c)| look(&d, s, r, c)).collect::<Vec<_>>(), was);
    // the cell alone goes, the steps stay
    ask(&d, json!({ "do": "typing", "session": s, "sheet": "Budget", "row": 7, "column": 2, "text": null })).unwrap();
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!(out["typing"], Value::Null);
    // undone as far as it goes, nothing is left to be kept
    for i in 0..9 {
        assert_eq!(undo(&d, s)["unsaved"], json!(i < 8), "{i}");
    }
    assert!(!kept(&d));
    let d = ended(d, tmp.path());
    assert_eq!(back(&d).1, Value::Null);
}

#[test]
fn a_cell_half_typed_alone_comes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    ask(&d, json!({ "do": "typing", "session": s, "sheet": "Budget", "row": 3, "column": 0, "text": "Ho" })).unwrap();
    let d = ended(d, tmp.path());
    let (_, out) = back(&d);
    assert_eq!((&out["typing"]["text"], &out["file"], &out["unsaved"]), (&json!("Ho"), &Value::Null, &json!(false)));
}

#[test]
fn undone_past_a_save_it_comes_back_so() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "one"]])).unwrap();
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert!(!kept(&d));
    undo(&d, s);
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 200, 0), &out["unsaved"], &out["redo"], &out["beside"]), (json!(""), &json!(true), &json!(true), &json!(false)));
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert_eq!((holds(&d, 200, 0), heads(&d)), (Holds::Empty, 1));
}

#[test]
fn a_lock_keeps_it_and_letting_go_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    d.lock(Why::Asked);
    assert!(ask(&d, json!({ "do": "kept", "name": N })).is_err());
    // sealed: neither the words nor the file's name are on the disk
    assert_eq!(here(&d).len(), 2);
    for p in here(&d) {
        let raw = std::fs::read(p).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"typed" || w == b"Budge"));
    }
    d.unlock(Some(PIN)).unwrap();
    let (s, _) = back(&d);
    assert_eq!(look(&d, s, 200, 0), json!("typed"));
    // the file put away is not the change let go
    ask(&d, json!({ "do": "close", "session": s })).unwrap();
    assert!(kept(&d));
    let (s, _) = back(&d);
    ask(&d, json!({ "do": "discard", "session": s })).unwrap();
    assert!(!kept(&d) && here(&d).is_empty());
    assert_eq!(back(&d).1, Value::Null);
}

#[test]
fn a_file_changed_meanwhile_is_kept_beside_it() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "mine"]])).unwrap();
    let mut other = Book::open(FILE.to_vec()).unwrap();
    other.set(0, &[(210, 0, "theirs".into())], Order::Mdy, 46382.5).unwrap();
    d.save_file(N, &other.save().unwrap()).unwrap();
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!((&out["beside"], look(&d, s, 200, 0), look(&d, s, 210, 0)), (&json!(true), json!("mine"), json!("")));
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap(), json!({ "beside": true }));
    assert_eq!(heads(&d), 2);
}

#[test]
fn saved_as_the_app_ended_it_is_not_saved_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "mine"]])).unwrap();
    // as the save writes it, with what was kept still there
    let mut b = Book::open(FILE.to_vec()).unwrap();
    b.set(0, &[(200, 0, "mine".into())], Order::Mdy, 46382.5).unwrap();
    d.save_file(N, &b.save().unwrap()).unwrap();
    let d = ended(d, tmp.path());
    let (_, out) = back(&d);
    assert_eq!((&out["unsaved"], &out["beside"], kept(&d)), (&json!(false), &json!(false), false));
}

#[test]
fn many_changes_go_into_parts_and_a_damaged_one_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    // more than one save holds
    for i in 0..5 {
        let cells: Vec<Value> = (0..20).map(|r| json!([300 + i * 20 + r, 0, format!("{i} {}", "x".repeat(20_000))])).collect();
        assert!(set(&d, s, json!(cells)).unwrap().get("unkept").is_none());
    }
    // (and the list of files)
    assert_eq!(here(&d).len(), 4, "{:?}", here(&d));
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert!(out["short"] == json!(false) && look(&d, s, 380, 0).as_str().unwrap().starts_with("4 xx"));
    // the last part lost: what is before it comes back, and it is said
    d.saves(APP).let_go_here(&place(&d, "2")).unwrap();
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert!(out["short"] == json!(true) && look(&d, s, 300, 0).as_str().unwrap().starts_with("0 xx") && look(&d, s, 380, 0) == json!(""));
}

#[test]
fn a_damaged_one_is_put_aside_and_the_file_still_opens() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    let steps = here(&d).into_iter().max_by_key(|p| std::fs::metadata(p).unwrap().len()).unwrap();
    std::fs::write(steps, b"no such thing").unwrap();
    let d = ended(d, tmp.path());
    assert!(kept(&d));
    let (s, out) = back(&d);
    assert_eq!((&out["short"], &out["unsaved"]), (&json!(true), &json!(false)));
    set(&d, s, json!([[200, 0, "again"]])).unwrap();
    // it is still there, beside the new one and the list
    assert_eq!(here(&d).len(), 3);
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!((&out["short"], look(&d, s, 200, 0)), (&json!(false), json!("again")));
    // the list of files as well
    ask(&d, json!({ "do": "discard", "session": s })).unwrap();
    d.saves(APP).keep_here("files/typed", b"no such list").unwrap();
    assert!(kept(&d));
    assert_eq!((&back(&d).1["short"], kept(&d)), (&json!(true), false));
}

// renamed after the app ended, or before; another file under its old name is not it
#[test]
fn a_renamed_file_brings_it_along_and_another_does_not_get_it() {
    const TO: &str = "Work/Budget 2027.xlsx";
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let at = |d: &Device, name: &str| {
        let mut out = ask(d, json!({ "do": "open", "name": name, "sum": commonty_sheets::sum(&d.get_file(name).unwrap()) })).unwrap();
        (out["session"].as_u64().unwrap(), out["back"].take())
    };
    let any = |d: &Device, name: &str| ask(d, json!({ "do": "kept", "name": name })).unwrap() == json!(true);
    let rename = |d: &Device, a: &str, b: &str| d.with_client_mut(|c| c.rename(a, b).map(drop).map_err(|e| e.to_string())).unwrap();
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "mine"]])).unwrap();
    rename(&d, N, TO);
    set(&d, s, json!([[201, 0, "mine too"]])).unwrap();
    d.save_file(N, FILE).unwrap();
    let d = ended(d, tmp.path());
    assert!(!any(&d, N) && any(&d, TO));
    assert_eq!(back(&d).1, Value::Null);
    let (s, out) = at(&d, TO);
    assert_eq!((look(&d, s, 200, 0), look(&d, s, 201, 0), &out["beside"], &out["moved"]), (json!("mine"), json!("mine too"), &json!(false), &json!(false)));
    // both have something, each its own
    let other = opened(&d);
    set(&d, other, json!([[200, 0, "theirs"]])).unwrap();
    // saved, renamed and gone on with
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap()["beside"], json!(false));
    assert!(any(&d, N) && !any(&d, TO));
    set(&d, s, json!([[202, 0, "later"]])).unwrap();
    rename(&d, TO, "Last.xlsx");
    let d = ended(d, tmp.path());
    let (s, out) = at(&d, "Last.xlsx");
    assert_eq!((look(&d, s, 200, 0), look(&d, s, 202, 0), &out["beside"]), (json!("mine"), json!("later"), &json!(false)));
    assert_eq!(ask(&d, json!({ "do": "save", "session": s })).unwrap()["beside"], json!(false));
    let (s, _) = back(&d);
    assert_eq!(look(&d, s, 200, 0), json!("theirs"));
}

/// What this version writes, every later one reads: what a person typed waits
/// for an update as for a restart. A line is only ever added here
#[test]
fn what_the_first_version_kept_is_still_read() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let lines = [
        r#"{"did":{"do":"set","session":1,"sheet":"Budget","cells":[[200,0,"Name"],[201,0,"b"],[202,0,"a"]],"order":"mdy","now":46382.5}}"#,
        r#"{"did":{"do":"copy","session":1,"sheet":"Budget","area":[200,0,202,0],"cut":false}}"#,
        r#"{"did":{"do":"paste","session":1,"sheet":"Budget","area":[200,1,200,1],"now":46382.5}}"#,
        r#"{"did":{"do":"fill","session":1,"sheet":"Budget","area":[200,1,201,1],"across":false,"now":46382.5}}"#,
        r#"{"did":{"do":"series","session":1,"sheet":"Budget","area":[200,1,200,1],"to":[200,1,202,1],"other":false,"now":46382.5}}"#,
        r#"{"did":{"do":"replace","session":1,"sheet":"Budget","cells":[[200,1]],"what":"Name","with":"c","case":false,"whole":false,"order":"mdy","now":46382.5}}"#,
        r##"{"did":{"do":"dress","session":1,"sheet":"Budget","area":[200,0,200,0],"look":{"bold":true,"italic":null,"under":null,"colour":"#c00000","ground":null,"across":null,"numbers":null}}}"##,
        r#"{"did":{"do":"lines","session":1,"sheet":"Budget","columns":false,"at":190,"count":1,"gone":false,"now":46382.5}}"#,
        r#"{"did":{"do":"sort","session":1,"sheet":"Budget","area":[201,0,203,1],"column":0,"down":false,"now":46382.5}}"#,
        r#"{"did":{"do":"size","session":1,"sheet":"Budget","columns":true,"sizes":[[1,1,140.0]],"hidden":null,"now":46382.5}}"#,
        r#"{"did":{"do":"undo","session":1}}"#,
        r#"{"did":{"do":"redo","session":1}}"#,
        r#"{"saved":["School/Budget.xlsx","VERSION"]}"#,
        r#"{"did":{"do":"set","session":1,"sheet":"Budget","cells":[[210,0,"after"]],"order":"mdy","now":46382.5}}"#,
    ].join("\n").replace("VERSION", &d.with_client(|c| Ok(show_version(&c.heads_of(N)[0].id))).unwrap()) + "\n";
    let saves = d.saves(APP);
    let base = d.with_client(|c| Ok(show_version(&c.heads_of(N)[0].id))).unwrap();
    saves.keep_here("files/typed", json!([[N, base]]).to_string().as_bytes()).unwrap();
    let head = json!({ "id": 7, "len": lines.len() });
    saves.keep_here(&place(&d, "0"), format!("{head}\n{lines}").as_bytes()).unwrap();
    saves.keep_here(&place(&d, "cell"), br#"{"id":7,"typing":{"sheet":"Budget","row":1,"column":2,"text":"4"}}"#).unwrap();
    let (s, out) = back(&d);
    assert_eq!((&out["short"], &out["typing"]["text"]), (&json!(false), &json!("4")));
    assert_eq!([(202, 0), (203, 0), (201, 1), (202, 1)].map(|(r, c)| look(&d, s, r, c)), [json!("a"), json!("b"), json!("c"), json!("Name")]);
}

fn base(d: &Device) -> String {
    d.with_client(|c| Ok(show_version(&c.heads_of(N)[0].id))).unwrap()
}

#[test]
fn changes_of_a_version_that_is_gone_stay_until_the_file_is_open() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    ask(&d, json!({ "do": "typing", "session": s, "sheet": "Budget", "row": 7, "column": 2, "text": "half" })).unwrap();
    // as it was opened, and of a version nobody has any more
    let (is, gone) = (base(&d), "987654321:9");
    assert!(parse_version(gone).is_some());
    let saves = d.saves(APP);
    for part in ["0", "cell"] {
        let b = saves.read_here(&format!("files/typed/{part}/{is}/{N}")).unwrap().unwrap();
        saves.keep_here(&format!("files/typed/{part}/{gone}/{N}"), &b).unwrap();
        saves.let_go_here(&format!("files/typed/{part}/{is}/{N}")).unwrap();
    }
    saves.keep_here("files/typed", json!([[N, gone]]).to_string().as_bytes()).unwrap();
    // what is there now does not open: once and again
    d.save_file(N, b"no workbook at all").unwrap();
    let d = ended(d, tmp.path());
    for _ in 0..2 {
        assert!(ask(&d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(b"no workbook at all") })).is_err());
        assert!(kept(&d) && d.saves(APP).read_here(&format!("files/typed/0/{gone}/{N}")).unwrap().is_some());
    }
    // it does again: they are in it, on the disk by its own version, and the old ones gone
    d.save_file(N, FILE).unwrap();
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 200, 0), &out["moved"], &out["typing"]["text"], &out["unsaved"]), (json!("typed"), &json!(true), &json!("half"), &json!(true)));
    assert!(d.saves(APP).read_here(&format!("files/typed/0/{gone}/{N}")).unwrap().is_none() && here(&d).len() == 3);
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 200, 0), &out["moved"], &out["typing"]["text"]), (json!("typed"), &json!(false), &json!("half")));
}

#[test]
fn changes_of_a_version_out_of_reach_wait_for_it() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    // (what is saved goes behind what is there, in the one file)
    let bytes = |d: &Device| std::fs::read_dir(d.storage_dir().join("cache")).unwrap().next().unwrap().unwrap().path();
    let first = std::fs::metadata(bytes(&d)).unwrap().len() as usize;
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    let is = base(&d);
    let mut other = Book::open(FILE.to_vec()).unwrap();
    other.set(0, &[(210, 0, "theirs".into())], Order::Mdy, 46382.5).unwrap();
    d.save_file(N, &other.save().unwrap()).unwrap();
    let d = ended(d, tmp.path());
    // the bytes of the first version can't be read now, and no box has them
    let turn = |d: &Device| {
        let mut b = std::fs::read(bytes(d)).unwrap();
        b[first / 2..first].iter_mut().for_each(|b| *b ^= 0xff);
        std::fs::write(bytes(d), b).unwrap();
    };
    turn(&d);
    assert!(matches!(version(&d, N, parse_version(&is).unwrap()), Ok(Old::Away)));
    let (s, out) = back(&d);
    assert_eq!((&out, look(&d, s, 210, 0), look(&d, s, 200, 0)), (&json!({ "waits": true }), json!("theirs"), json!("")));
    assert!(kept(&d) && d.saves(APP).read_here(&format!("files/typed/0/{is}/{N}")).unwrap().is_some());
    // what is done meanwhile is kept beside it, and saved
    set(&d, s, json!([[211, 0, "meanwhile"]])).unwrap();
    let d = ended(d, tmp.path());
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 211, 0), &out["unsaved"]), (json!("meanwhile"), &json!(true)));
    ask(&d, json!({ "do": "save", "session": s })).unwrap();
    assert!(kept(&d));
    // within reach again: it is back
    turn(&d);
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 200, 0), &out["unsaved"], &out["beside"], &out["short"]), (json!("typed"), &json!(true), &json!(true), &json!(false)));
}

// at any moment of an opening: what is kept is as whole as before
#[test]
fn a_lock_while_the_file_opens_loses_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    ask(&d, json!({ "do": "typing", "session": s, "sheet": "Budget", "row": 7, "column": 2, "text": "half" })).unwrap();
    let at = std::time::Instant::now();
    back(&d);
    let whole = at.elapsed();
    for i in 0..60 {
        std::thread::scope(|t| {
            t.spawn(|| { let _ = ask(&d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(FILE) })); });
            std::thread::sleep(whole * i / 60);
            d.lock(Why::Asked);
        });
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(here(&d).len(), 3, "{i}: nothing is put aside or gone: {:?}", here(&d));
    }
    let (s, out) = back(&d);
    assert_eq!((look(&d, s, 200, 0), &out["typing"]["text"], &out["short"]), (json!("typed"), &json!("half"), &json!(false)));
}

#[test]
fn one_of_a_newer_version_is_left_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    let s = opened(&d);
    set(&d, s, json!([[200, 0, "typed"]])).unwrap();
    let steps = here(&d).into_iter().max_by_key(|p| std::fs::metadata(p).unwrap().len()).unwrap();
    let was = std::fs::read(&steps).unwrap();
    let mut newer = was.clone();
    newer[7] += 1;
    std::fs::write(&steps, &newer).unwrap();
    let d = ended(d, tmp.path());
    let e = ask(&d, json!({ "do": "open", "name": N, "sum": commonty_sheets::sum(FILE) })).unwrap_err();
    assert!(e.contains("newer version") && kept(&d), "{e}");
    assert_eq!(std::fs::read(&steps).unwrap(), newer);
    std::fs::write(&steps, &was).unwrap();
    let (s, _) = back(&d);
    assert_eq!(look(&d, s, 200, 0), json!("typed"));
}
