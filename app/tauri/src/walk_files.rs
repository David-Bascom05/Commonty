//! The walk's Files: a made-up account's files, kept while it runs so that changes show
use serde_json::{json, Value};
use std::sync::Mutex;

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

pub fn text(name: &str) -> Option<&'static str> {
    Some(match name {
        "Lake house plan.md" => "# Lake house plan\n\nOpen the house **the first week of May**, before the frost is quite gone.\n\n## Before we go\n\n- [x] Water on, look at the pump\n- [x] Dock sections out of the shed\n- [ ] Two new boards for the steps\n- [ ] Ask Ravi for the long ladder\n\n## Rooms\n\n| Room | Who | Beds |\n|---|---|---|\n| Upstairs | Ann, Sam | 2 |\n| Porch | Ravi | 1 |\n| Loft | the children | 3 |\n\n> The key is under the third stone, not the second.\n",
        "backup.py" => "#!/usr/bin/env python3\n# Copies the week's pictures to the drive in the hall\nimport shutil\nfrom pathlib import Path\n\nFROM = Path.home() / \"Pictures\"\nTO = Path(\"/mnt/hall/pictures\")\n\ndef copy_new():\n    count = 0\n    for p in sorted(FROM.rglob(\"*.jpg\")):\n        to = TO / p.relative_to(FROM)\n        if to.exists():\n            continue\n        to.parent.mkdir(parents=True, exist_ok=True)\n        shutil.copy2(p, to)\n        count += 1\n    return count\n\nif __name__ == \"__main__\":\n    print(copy_new(), \"copied\")\n",
        _ => return None,
    })
}

type File = (String, u64, u64);
/// The person's files, the folders with none in them, and Trash
struct Kept { files: Vec<File>, folders: Vec<String>, trash: Vec<File>, stars: Vec<String> }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn first() -> Kept {
    let (t, day) = (now(), 86400);
    let files = [
        ("Lake house/porch.jpg", 4_200_000u64, 3), ("Lake house/steps.jpg", 3_100_000, 3), ("Recipes/bread.md", 2_400, 11), ("Recipes/soup.md", 1_900, 40),
        ("School/essay.txt", 18_000, 6), ("Taxes 2026/lease.pdf", 880_000, 22), ("Taxes 2026/receipts.zip", 22_400_000, 25),
        ("Budget 2027.csv", 64_000, 1), ("Lake house plan.md", 900, 0), ("Lease.pdf", 880_000, 22), ("backup.py", 700, 9), ("bread.jpg", 2_900_000, 4),
        ("dock at dawn.jpg", 4_600_000, 2), ("lake.jpg", 3_800_000, 2), ("lullaby.m4a", 5_100_000, 80), ("model.blend", 148_000_000, 120), ("swim race.mp4", 412_000_000, 5),
    ].iter().map(|(n, s, d)| (n.to_string(), *s, t - d * day - 600)).collect();
    Kept { files, folders: vec!["Letters/".into()], trash: vec![("old list.txt".into(), 1_200, t - 2 * day)], stars: vec!["Recipes/".into()] }
}

fn has(folder: &str, name: &str) -> bool { if folder.ends_with('/') { name.starts_with(folder) } else { name == folder } }

pub fn files(action: &Value) -> Result<Value, String> {
    let text = |k: &str| action[k].as_str().unwrap_or_default().to_string();
    let texts = |k: &str| action[k].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect::<Vec<_>>();
    let act = text("do");
    if crate::walk::empty() { return Ok(if act == "trash" { json!([]) } else { json!({ "things": [], "folders": [], "arranges": true, "apps": [] }) }); }
    // a shared space's files, as the device answers them (files.rs): no change there
    if let Some(things) = crate::walk::of_a_space() {
        return match act.as_str() {
            "list" => Ok(json!({ "things": things, "folders": [] })),
            "uploads" => Ok(uploads(&act)),
            "who" => Ok(json!({ "people": [{ "name": "david", "change": true }, { "name": "sam", "change": false }], "all": true, "others": 0,
                "mine": [{ "thing": "d1".repeat(32), "name": "Design/overview.txt", "size": 24, "time": now() }] })),
            _ => Err("Only in your own files".into()),
        };
    }
    if act == "readers" { return Ok(json!({ "to": [{ "name": "Lake house plan.md", "readers": ["sam", "ann", "ravi"], "change": ["sam", "ann"] }] })); }
    if act == "share" { return Ok(uploads("uploads")); }
    if matches!(act.as_str(), "download" | "downloadRetry" | "downloadStop" | "uploads" | "pick" | "dropped" | "answer" | "retry" | "pause" | "stop" | "seen" | "place") {
        let mut u = uploads(&act);
        u["waits"] = waits(action);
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
        "trash" => Ok(json!(k.trash.iter().map(|(n, s, t)| json!({ "name": n, "size": s, "time": t, "version": n })).collect::<Vec<_>>())),
        "newFolder" => { k.folders.push(text("name") + "/"); Ok(json!({ "name": text("name") + "/" })) }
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

/// Three on their way once something is dropped: one half in, one that waits
/// and one whose name is taken; none once stopped
// two saves of a shared space whose files somebody else deleted and renamed:
// there once the walk's step asks (`retry`), until each is told where to go
fn waits(action: &Value) -> Value {
    static LEFT: Mutex<Vec<(&str, &str, Option<&str>)>> = Mutex::new(Vec::new());
    let mut left = LEFT.lock().unwrap_or_else(|e| e.into_inner());
    match action["do"].as_str() {
        Some("retry") => *left = vec![("s1", "Trip/plan.txt", None), ("s2", "Trip/list.txt", Some("Trip/packing.txt"))],
        Some("place") => left.retain(|w| action["id"] != w.0),
        _ => {}
    }
    left.iter().map(|(id, name, now)| json!({ "id": id, "space": "b2".repeat(32), "name": name, "now": now })).collect()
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
