//! The walk's Files: a made-up account's files, kept while it runs so that changes show
use serde_json::{json, Value};
use std::sync::Mutex;

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

pub fn text(name: &str) -> Option<&'static str> {
    Some(match name {
        "Lake house plan.md" => "# Lake house plan\n\nOpen the house **the first week of May**, before the frost is quite gone.\n\n## Before we go\n\n- [x] Water on, look at the pump\n- [x] Dock sections out of the shed\n- [ ] Two new boards for the steps\n- [ ] Ask Ravi for the long ladder\n\n## Rooms\n\n| Room | Who | Beds |\n|---|---|---|\n| Upstairs | Ann, Sam | 2 |\n| Porch | Ravi | 1 |\n| Loft | the children | 3 |\n\n> The key is under the third stone, not the second.\n",
        "backup.py" => "#!/usr/bin/env python3\n# Copies the week's pictures to the drive in the hall\nimport shutil\nfrom pathlib import Path\n\nFROM = Path.home() / \"Pictures\"\nTO = Path(\"/mnt/hall/pictures\")\n\ndef copy_new():\n    count = 0\n    for p in sorted(FROM.rglob(\"*.jpg\")):\n        to = TO / p.relative_to(FROM)\n        if to.exists():\n            continue\n        to.parent.mkdir(parents=True, exist_ok=True)\n        shutil.copy2(p, to)\n        count += 1\n    return count\n\nif __name__ == \"__main__\":\n    print(copy_new(), \"copied\")\n",
        "Budget 2027.csv" => TABLE,
        _ => return None,
    })
}

/// The bytes of one opened in the file viewer, by its address, and what the app
/// makes of a 3D one; None: the walk's video and sound (walk.rs)
pub fn bytes(path: &str) -> Option<Result<Vec<u8>, String>> {
    let mut parts = path.trim_start_matches('/').splitn(4, '/').skip(1);
    let (kind, _, name) = (parts.next()?, parts.next()?, parts.next()?);
    let name = String::from_utf8(hex::decode(name).ok()?).ok()?;
    // the files of Mail's first message, by its place (walk.rs, opened)
    let (kind, name) = match (kind, name.as_str()) {
        ("ev", "m1 0") => ("fv", "lake-sunset.jpg".to_string()),
        ("ev", "m1 2") => ("fv", "Budget.xlsx".into()),
        ("ev", "m1 3") => ("fv", "Report.docx".into()),
        _ => (kind, name),
    };
    let step = || commonty_app_git::gitworld::step_blocks("Bracket", &[([0., 0., 0.], [60., 40., 6.])]).into_bytes();
    if kind == "fs" { return Some(commonty_shapes::shapes(&name, step(), &mut |_| Ok(None), || true)); }
    if kind != "fv" { return None; }
    Some(Ok(match name.rsplit('.').next()? {
        _ if name.ends_with("broken.stl") => b"solid nothing\nfacet".to_vec(),
        // no picture the page reads: the device's own is shown for it
        _ if name == "panorama.jpg" => b"not a JPEG at all".to_vec(),
        "stl" => commonty_app_git::gitworld::part(Some(18.0)).into_bytes(),
        "step" => step(),
        "csv" => TABLE.as_bytes().to_vec(),
        // made by tests/web/preview/office.mjs: `budget({ many: 24, chart: true })` and `report`
        "xlsx" => include_bytes!("walk_files/budget.xlsx").to_vec(),
        "docx" => include_bytes!("walk_files/report.docx").to_vec(),
        "jpg" => return Some(crate::walk::photo("/walk/s/lake").map(|p| p.0)),
        _ => return None,
    }))
}
const TABLE: &str = "Month,Food,House\nJanuary,412,1180\nFebruary,388,1180\nMarch,455,1240\n";

type File = (String, u64, u64);
/// The person's files, the folders with none in them, and Trash
struct Kept { files: Vec<File>, folders: Vec<String>, trash: Vec<File>, stars: Vec<String> }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn first() -> Kept {
    let (t, day) = (now(), 86400);
    let files = [
        ("Lake house/porch.jpg", 4_200_000u64, 3), ("Lake house/steps.jpg", 3_100_000, 3), ("Recipes/bread.md", 2_400, 11), ("Recipes/soup.md", 1_900, 40),
        ("School/essay.txt", 18_000, 6), ("School/Budget.xlsx", 9_000, 30), ("School/Report.docx", 12_000, 31), ("Taxes 2026/lease.pdf", 880_000, 22), ("Taxes 2026/receipt.pdf", 41_000, 23), ("Taxes 2026/receipts.zip", 22_400_000, 25),
        ("Budget 2027.csv", 64_000, 1), ("Lake house plan.md", 900, 0), ("Lease.pdf", 880_000, 22), ("backup.py", 700, 9), ("bread.jpg", 2_900_000, 4),
        ("dock at dawn.jpg", 4_600_000, 2), ("lake.jpg", 3_800_000, 2), ("lullaby.m4a", 5_100_000, 80), ("model.blend", 148_000_000, 120), ("swim race.mp4", 412_000_000, 5),
    ].iter().map(|(n, s, d)| (n.to_string(), *s, t - d * day - 600)).collect();
    Kept { files, folders: vec!["Letters/".into()], trash: vec![("old list.txt".into(), 1_200, t - 2 * day)], stars: vec!["Recipes/".into()] }
}

/// Those of the person's own files, as the search over every app lists them
pub fn things() -> Vec<Value> {
    if crate::walk::empty() { return Vec::new(); }
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    kept.get_or_insert_with(first).files.iter().map(|(n, s, t)| json!({ "name": n, "size": s, "time": t, "namespace": null })).collect()
}

fn has(folder: &str, name: &str) -> bool { if folder.ends_with('/') { name.starts_with(folder) } else { name == folder } }

pub fn files(action: &Value) -> Result<Value, String> {
    let text = |k: &str| action[k].as_str().unwrap_or_default().to_string();
    let texts = |k: &str| action[k].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect::<Vec<_>>();
    let act = text("do");
    if crate::walk::empty() { return Ok(if act == "trash" { json!([]) } else { json!({ "things": [], "folders": [], "arranges": true, "apps": [] }) }); }
    // a shared space's files, as the device answers them (files.rs)
    if let Some(things) = crate::walk::of_a_space() {
        return match act.as_str() {
            "list" => Ok(json!({ "things": things, "folders": [], "renames": true, "bins": true })),
            "trash" => Ok(json!([{ "name": "Design/old plan.txt", "size": 24, "time": now() - 86_400, "unsent": false, "thing": "d1".repeat(32),
                "bin": format!(".commonty/trash/{}/Design/old plan.txt", now() - 86_400), "version": "old" }])),
            "uploads" => Ok(uploads(&act)),
            "who" => Ok(json!({ "people": [{ "name": "david", "change": true }, { "name": "sam", "change": false }], "all": true, "others": 0,
                "mine": [{ "thing": "d1".repeat(32), "name": "Design/overview.txt", "size": 24, "time": now() }] })),
            "acrossReaders" => Ok(json!({ "to": [{ "name": "overview.txt", "readers": ["david", "ann"], "change": ["david", "ann"] }] })),
            _ => Err("Only in your own files".into()),
        };
    }
    if act.starts_with("folders") { return Ok(watched(&act, action["at"].as_u64())); }
    if act == "readers" { return Ok(json!({ "to": [{ "name": "Lake house plan.md", "readers": ["sam", "ann", "ravi"], "change": ["sam", "ann"] }] })); }
    if act == "share" { return Ok(uploads("uploads")); }
    if matches!(act.as_str(), "download" | "downloadRetry" | "downloadStop" | "uploads" | "pick" | "dropped" | "answer" | "retry" | "pause" | "stop" | "seen" | "place") {
        let mut u = uploads(&act);
        u["waits"] = waits(action);
        u["fullSpaces"] = full(action);
        return Ok(u);
    }
    // a change while a sync has the storage: answered once that lets go
    if act != "list" && act != "trash" { crate::walk::held_by_a_sync(); }
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let k = kept.get_or_insert_with(first);
    let said = |f: &[File]| f.iter().map(|(n, s, t)| json!({ "name": n, "size": s, "time": t })).collect::<Vec<_>>();
    match act.as_str() {
        "list" => {
            let apps: Vec<Value> = if !crate::walk::files_apps() { Vec::new() } else {
                [("photos/state", 900_000u64), ("movies/state", 84_000), ("music/state", 9_000), ("git/tips", 12_000)].iter()
                    .map(|(n, s)| json!({ "app": n.split('/').next(), "name": n, "size": s, "time": now() - 86400 })).collect()
            };
            Ok(json!({ "things": said(&k.files), "folders": k.folders, "stars": k.stars, "token": "walk", "arranges": true, "apps": apps }))
        }
        // as Files' own search answers (app/files/src/search.rs), read with the same reader
        "search" => {
            let query = commonty_words::Query::of(&text("query"));
            let hits: Vec<Value> = k.files.iter().filter_map(|(n, s, t)| {
                let (kind, base) = (commonty_words::kind(n)?, n.rsplit('/').next()?);
                let b = match base {
                    "Budget.xlsx" => include_bytes!("walk_files/budget.xlsx").to_vec(),
                    "Report.docx" => include_bytes!("walk_files/report.docx").to_vec(),
                    "lease.pdf" => crate::walk_pdf::file(4),
                    _ => crate::walk_files::text(base)?.as_bytes().to_vec(),
                };
                let f = commonty_words::find(&commonty_words::read(kind, &b, 1 << 20, &|| true).text, &query.without(&n.to_lowercase()), &query)?;
                Some(json!({ "name": n, "size": s, "time": t, "line": f.line, "number": f.number, "page": f.page, "sheet": f.sheet, "row": f.row }))
            }).collect();
            Ok(json!({ "hits": if query.is_empty() { Vec::new() } else { hits }, "more": false, "left": if text("query") == "ladder" { 3 } else { 0 } }))
        }
        // changed by the same code as the person's own (app/files/src/sheets.rs); a save goes nowhere
        "sheet" => {
            use commonty_app_device::files::Sheet;
            // the book, the session it is open in, and what is half typed in it: what is not saved stays, as Files keeps it
            static BOOK: Mutex<(Option<commonty_sheets::Book>, u64, Value)> = Mutex::new((None, 0, Value::Null));
            let mut held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
            let ask: Sheet = serde_json::from_value(action["ask"].clone()).map_err(|e| e.to_string())?;
            let (file, no) = (include_bytes!("walk_files/budget.xlsx"), "This spreadsheet is not open.");
            let (book, session, typing) = &mut *held;
            let kept = book.as_ref().is_some_and(|b| b.unsaved()) || !typing.is_null();
            match &ask {
                Sheet::Kept { .. } => Ok(json!(kept)),
                Sheet::Open { sum, .. } if *sum == commonty_sheets::sum(file) => {
                    *session += 1;
                    if !kept { *book = Some(commonty_sheets::Book::open(file.to_vec()).map_err(|e| e.0)?); }
                    Ok(json!({ "session": *session, "back": if kept { commonty_app_files::back(book.as_ref().ok_or(no)?, typing.clone()) } else { Value::Null } }))
                }
                Sheet::Open { .. } => Err("another file".into()),
                Sheet::Typing { sheet, row, column, text, .. } => {
                    *typing = text.as_ref().map_or(Value::Null, |t| json!({ "sheet": sheet, "row": row, "column": column, "text": t }));
                    Ok(json!({ "unkept": null }))
                }
                Sheet::Discard { .. } => { (*book, *typing) = (None, Value::Null); Ok(Value::Null) }
                Sheet::Close { session: of } => { if !kept && of == session { *book = None; } Ok(Value::Null) }
                Sheet::Save { .. } => { let b = book.as_mut().ok_or(no)?; b.save().map_err(|e| e.0)?; let at = b.mark(); b.kept(at); Ok(json!({ "beside": false })) }
                _ => commonty_app_files::of_book(book.as_mut().ok_or(no)?, &ask),
            }
        }
        "trash" => Ok(json!(k.trash.iter().map(|(n, s, t)| json!({ "name": n, "size": s, "time": t, "version": n })).collect::<Vec<_>>())),
        "newFolder" => { k.folders.push(text("name") + "/"); Ok(json!({ "name": text("name") + "/" })) }
        "newSheet" => { k.files.push((text("name"), include_bytes!("walk_files/budget.xlsx").len() as u64, now())); Ok(json!({ "name": text("name"), "names": [text("name")] })) }
        "rename" | "move" | "moveBack" => {
            let pairs: Vec<(String, Option<String>)> = match act.as_str() {
                "rename" => vec![(text("name"), None)],
                "move" => texts("names").into_iter().map(|n| (n, None)).collect(),
                _ => action["names"].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_str()?.into(), Some(p[1].as_str()?.into())))).collect(),
            };
            let mut back = Vec::new();
            for (from, whole) in pairs {
                let slash = if from.ends_with('/') { "/" } else { "" };
                let bare = from.trim_end_matches('/');
                let last = bare.rsplit('/').next().unwrap_or(bare);
                let to = if act == "rename" { text("to") } else if text("to").is_empty() { last.into() } else { format!("{}/{last}", text("to")) } + slash;
                let to = whole.unwrap_or(to);
                for n in k.files.iter_mut().map(|f| &mut f.0).chain(k.folders.iter_mut()) {
                    if has(&from, n) { *n = format!("{to}{}", &n[from.len()..]); }
                }
                back.push(json!([to, from]));
            }
            Ok(json!({ "names": [], "undo": { "do": "moveBack", "names": back } }))
        }
        "star" => {
            let names = texts("names");
            k.stars.retain(|s| !names.contains(s));
            if action["on"] == true { k.stars.extend(names); }
            Ok(json!({ "names": [] }))
        }
        // beside its own, as the device names it
        "copy" => {
            for from in texts("names") {
                let (stem, end) = from.rsplit_once('.').map_or((from.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
                let Some((_, size, time)) = k.files.iter().find(|f| f.0 == from).cloned() else { return Err("no such file".into()) };
                k.files.push((format!("{stem} (2){end}"), size, time));
            }
            Ok(json!({ "names": [] }))
        }
        "versions" => Ok(json!([(900, 0, "laptop"), (700, 1, "phone"), (420, 9, "phone")].iter()
            .map(|(s, d, on)| json!({ "version": format!("1.{s}"), "size": s, "time": now() - d * 86400 - 600, "device": on })).collect::<Vec<_>>())),
        "restore" => Ok(json!({ "names": [] })),
        "delete" => {
            let names = texts("names");
            let (gone, left): (Vec<File>, Vec<File>) = std::mem::take(&mut k.files).into_iter().partition(|f| names.iter().any(|n| has(n, &f.0)));
            k.files = left;
            k.folders.retain(|f| !names.iter().any(|n| has(n, f)));
            let items: Vec<Value> = gone.iter().map(|f| json!({ "name": f.0, "version": f.0 })).collect();
            k.trash.splice(0..0, gone);
            Ok(json!({ "undo": { "do": "putBack", "items": items, "folders": names.iter().filter(|n| n.ends_with('/')).collect::<Vec<_>>() } }))
        }
        "putBack" => {
            let names: Vec<String> = action["items"].as_array().into_iter().flatten().filter_map(|i| i["name"].as_str().map(String::from)).collect();
            let (back, left): (Vec<File>, Vec<File>) = std::mem::take(&mut k.trash).into_iter().partition(|f| names.contains(&f.0));
            k.trash = left;
            k.files.extend(back);
            k.folders.extend(texts("folders"));
            Ok(json!({ "names": names }))
        }
        _ => Err("no such".into()),
    }
}

// Files' watched folders: none until the walk adds two; one file that did not come in
fn watched(act: &str, at: Option<u64>) -> Value {
    static KEPT: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let mut names = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    match (act, at) {
        ("foldersAdd", _) => *names = vec!["Scans", "Downloads"],
        ("foldersStop", Some(at)) if (at as usize) < names.len() => drop(names.remove(at as usize)),
        _ => {}
    }
    let some = !names.is_empty();
    json!({ "folders": names.iter().enumerate().map(|(i, n)| json!({ "at": i, "name": n })).collect::<Vec<_>>(), "last": if some { now() - 120 } else { 0 },
        "lastSent": if some { 12 } else { 0 }, "running": false, "done": 0, "total": 0, "failed": if some { vec!["tax 2026.pdf: Permission denied"] } else { vec![] } })
}

/// Three on their way once something is dropped: one half in, one that waits
/// and one whose name is taken; none once stopped
// two saves of a shared space whose files somebody else deleted and renamed:
// there once the walk's step asks (`retry`), until each is told where to go
fn waits(action: &Value) -> Value {
    static LEFT: Mutex<Vec<(&str, &str, Option<&str>)>> = Mutex::new(Vec::new());
    let mut left = LEFT.lock().unwrap_or_else(|e| e.into_inner());
    match action["do"].as_str() {
        Some("retry") if action["id"] == 0 => *left = vec![("s1", "Trip/plan.txt", None), ("s2", "Trip/list.txt", Some("Trip/packing.txt"))],
        Some("place") => left.retain(|w| action["id"] != w.0),
        _ => {}
    }
    left.iter().map(|(id, name, now)| json!({ "id": id, "space": "b2".repeat(32), "name": name, "now": now })).collect()
}

// a shared space with no room, from the step that asks until the next
fn full(action: &Value) -> Value {
    static FULL: Mutex<bool> = Mutex::new(false);
    let mut on = FULL.lock().unwrap_or_else(|e| e.into_inner());
    if action["do"] == "retry" { *on = action["id"] == 9; }
    if *on { json!([{ "space": "b2".repeat(32), "name": "Trip/film.mp4", "count": 3 }]) } else { json!([]) }
}

fn uploads(act: &str) -> Value {
    static ON: Mutex<(bool, bool)> = Mutex::new((false, false));
    static DOWN: Mutex<bool> = Mutex::new(false);
    // what stayed out of a folder, once all that ask were answered
    static OUT: Mutex<bool> = Mutex::new(false);
    let mut out = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let mut on = ON.lock().unwrap_or_else(|e| e.into_inner());
    match act {
        "download" => *DOWN.lock().unwrap_or_else(|e| e.into_inner()) = true,
        "downloadStop" => *DOWN.lock().unwrap_or_else(|e| e.into_inner()) = false,
        "dropped" => *on = (true, false),
        "answer" => (*on, *out) = ((false, false), true),
        "seen" => *out = false,
        "stop" => *on = (false, false),
        "pause" => on.1 = !on.1,
        _ => {}
    }
    let up = |id: u32, name: &str, size: u64, sent: u64, state: &str| json!({ "id": id, "name": name, "size": size, "sent": sent, "state": state });
    let items = if on.0 { vec![up(1, "birthday.mp4", 2_400_000_000, 1_200_000_000, "sending"), up(2, "bread.jpg", 2_900_000, 0, "exists"), up(3, "harbour.jpg", 4_900_000, 0, "waiting")] } else { vec![] };
    let down = *DOWN.lock().unwrap_or_else(|e| e.into_inner());
    let down = json!({ "active": down, "count": 2, "done": 1, "sent": 60, "total": 100, "missing": 0, "failed": [] });
    let out = out.then(|| json!({ "count": 2, "names": [{ "name": "trip/latest", "what": "link" }, { "name": "trip/empty", "what": "empty" }] }));
    json!({ "down": down, "out": out, "active": on.0, "paused": on.1, "count": items.len(), "done": 0, "sent": if on.0 { 1_200_000_000u64 } else { 0 }, "total": 2_407_800_000u64, "left": if on.0 { json!(95) } else { Value::Null }, "asks": u8::from(on.0), "items": items })
}
