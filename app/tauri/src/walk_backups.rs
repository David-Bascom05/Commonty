// The walk's backups, made up: this Windows desktop with three backups of
// folders, one that lacks two files; a Linux laptop with one damaged; a Mac
// with a failed check; a PC with none, a phone, which is not shown, a removed
// laptop under Old devices, and two in Recently deleted. Browsing answers
// from a small tree; starting a backup leaves it reading, as the page shows
// it then.
use serde_json::{json, Value};
use std::sync::Mutex;

const DAY: u64 = 86_400;

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
const ME: &str = "00000000000000d1";

struct World {
    rows: Vec<Value>,
    deleted: Vec<Value>,
    folders: Vec<String>,
    schedule: Value,
    job: Option<Value>,
    off: bool,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn row(dev: &str, ago: u64, how: &str, size: u64, left_out: u64, check: Value) -> Value {
    let t = now() - ago;
    json!({ "id": format!("{dev}/{t}"), "device": dev, "time": t, "kind": "folders", "how": how, "size": size, "leftOut": left_out, "check": check, "live": false, "roots": ["C:\\Users\\David\\Documents"] })
}

fn ok(ago: u64, how: &str) -> Value {
    json!({ "state": "ok", "when": now() - ago, "how": how })
}

fn seeded() -> std::sync::MutexGuard<'static, Option<World>> {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_none() {
        let rows = vec![
            row(ME, 2 * DAY, "scheduled", 48_600_000_000, 2, ok(2 * DAY, "added")),
            row(ME, 9 * DAY, "scheduled", 48_400_000_000, 0, ok(9 * DAY, "added")),
            row(ME, 12 * DAY, "demand", 48_200_000_000, 0, ok(12 * DAY, "full")),
            row("00000000000000a2", 8 * DAY, "scheduled", 186_000_000_000, 0, json!({ "state": "bad", "damaged": 2 })),
            row("00000000000000a2", 15 * DAY, "scheduled", 185_000_000_000, 0, ok(15 * DAY, "added")),
            row("00000000000000a3", 3 * DAY, "scheduled", 61_000_000_000, 0, json!({ "state": "wait" })),
            row("00000000000000a3", 10 * DAY, "scheduled", 60_400_000_000, 0, json!({ "state": "fail", "when": now() - 9 * DAY, "how": "added", "bad": 1 })),
            row("00000000000000a6", 290 * DAY, "demand", 201_000_000_000, 0, ok(290 * DAY, "added")),
        ];
        let t = now();
        *w = Some(World {
            rows,
            deleted: vec![
                json!({ "id": format!("{ME}/{}", t - 23 * DAY), "device": ME, "name": "Desk PC", "time": t - 23 * DAY, "daysLeft": 22 }),
                json!({ "id": format!("00000000000000a2/{}", t - 21 * DAY), "device": "00000000000000a2", "name": "ThinkPad X1", "time": t - 21 * DAY, "daysLeft": 9 }),
            ],
            folders: vec!["C:\\Users\\David\\Documents".into(), "C:\\Users\\David\\Pictures".into(), "D:\\Projects".into()],
            schedule: json!({ "on": false, "freq": "weekly", "day": 6, "hour": 2, "tzMinutes": 0 }),
            job: None,
            off: false,
        });
    }
    w
}

fn device(w: &World, id: &str, name: &str, kind: &str, system: &str, meta: &str, old: bool) -> Value {
    let backups: Vec<Value> = w.rows.iter().filter(|r| r["device"] == id).cloned().collect();
    json!({
        "id": id, "name": name, "kind": kind, "system": system, "meta": meta, "here": id == ME, "old": old,
        "folders": if id == ME { json!(w.folders) } else { json!([]) },
        "schedule": w.schedule,
        "backups": backups,
    })
}

fn view(w: &World) -> Value {
    json!({
        "me": ME,
        "system": "windows",
        "devices": [
            device(w, ME, "Desk PC", "computer", "windows", "Windows", false),
            device(w, "00000000000000a2", "ThinkPad X1", "computer", "linux", "Ubuntu 24.04.3 LTS", false),
            device(w, "00000000000000a3", "MacBook Air", "computer", "macos", "macOS", false),
            device(w, "00000000000000a4", "Living room PC", "computer", "windows", "Windows", false),
            device(w, "00000000000000a5", "Pixel 8", "phone", "android", "Android 16", false),
            device(w, "00000000000000a6", "Inspiron 15", "computer", "windows", "Windows", true),
        ],
        "deleted": w.deleted,
        "job": w.job,
        "reading": false,
        "off": w.off && w.folders.is_empty(),
    })
}

fn listing(names: &[String]) -> Value {
    let t = now();
    let dir = |n: &str| json!({ "name": n, "dir": true, "size": 0, "mtime": t });
    let file = |n: &str, size: u64, ago: u64| json!({ "name": n, "dir": false, "size": size, "mtime": t - ago });
    match names.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => json!([dir("Taxes 2025"), dir("Thesis"), file("Budget 2026.xlsx", 84_000, 6 * DAY), file("Lease 2026.pdf", 1_200_000, 100 * DAY), file("notes.txt", 3_000, DAY)]),
        ["Thesis"] => json!([file("Thesis draft.docx", 4_800_000, DAY), file("figures.zip", 212_000_000, 10 * DAY), file("references.bib", 96_000, 5 * DAY)]),
        ["Taxes 2025"] => json!([file("1040 draft.pdf", 410_000, 17 * DAY), file("W-2.pdf", 220_000, 22 * DAY)]),
        _ => json!([]),
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `walk-world`'s `backupsFolders`: the folders chosen on this computer;
/// `backupsOff`: it backed up before it was set up again, and nothing went along
pub(crate) fn world(v: &Value) {
    if let (Some(off), Some(w)) = (v["backupsOff"].as_bool(), seeded().as_mut()) {
        w.off = off;
    }
    if let Some(list) = v["backupsFolders"].as_array() {
        if let Some(w) = seeded().as_mut() {
            w.folders = list.iter().filter_map(|x| x.as_str().map(String::from)).collect();
        }
    }
}

pub(crate) fn backups(action: &Value) -> Result<Value, String> {
    let mut g = seeded();
    let w = g.as_mut().ok_or("no world")?;
    match action["do"].as_str().unwrap_or_default() {
        "view" | "dismiss" => {
            if action["do"] == "dismiss" {
                w.job = None;
            }
            Ok(view(w))
        }
        "suggest" => Ok(json!({ "folders": [
            { "path": "C:\\Users\\David\\Documents", "size": 31_000_000_000_u64 },
            { "path": "C:\\Users\\David\\Pictures", "size": 12_400_000_000_u64 },
            { "path": "C:\\Users\\David\\Downloads", "size": 2_200_000_000_u64 },
        ] })),
        "chooseFolders" => {
            for f in names(&action["paths"]) {
                if !w.folders.contains(&f) {
                    w.folders.push(f);
                }
            }
            Ok(view(w))
        }
        "estimate" => Ok(json!({
            "folders": w.folders, "files": 41_233, "used": 48_600_000_000_u64, "likely": 9_400_000_000_u64, "takes": 14_100_000_000_u64,
            "stored": 640_000_000_000_u64, "limit": 2_700_000_000_000_u64, "short": 0, "leftAfter": 2_045_900_000_000_u64, "unreadable": 0, "fullDiskAccess": false,
        })),
        "start" => {
            w.job = Some(json!({
                "kind": "folders", "phases": ["Scanning", "Reading and uploading", "Committing", "Checking"], "phase": 1,
                "read": 12_100_000_000_u64, "readTotal": 48_600_000_000_u64, "uploaded": 1_900_000_000_u64, "uploadTotal": 9_400_000_000_u64,
                "files": 10_480, "filesTotal": 41_233, "readSpeed": 410_000_000, "uploadSpeed": 38_000_000, "paused": false, "powerPaused": false, "left": "estimating",
            }));
            Ok(view(w))
        }
        "pause" | "resume" => {
            let j = w.job.as_mut().ok_or("no backup is running")?;
            j["paused"] = json!(action["do"] == "pause");
            j["left"] = if action["do"] == "pause" { json!("paused") } else { json!(2280) };
            Ok(j.clone())
        }
        "cancel" => {
            if let Some(j) = w.job.as_mut() {
                j["failed"] = json!("Stopped");
            }
            Ok(json!({ "ok": true }))
        }
        "browse" => {
            if action["root"].is_null() {
                return Ok(json!({ "kind": "folders", "leftOut": [{ "path": "C:\\Users\\David\\Documents\\Outlook.pst", "why": "changed while it was read" }, { "path": "C:\\Users\\David\\Documents\\old", "why": "Access is denied" }], "roots": [{ "root": 0, "path": "C:\\Users\\David\\Documents", "files": 12, "bytes": 219_000_000 }] }));
            }
            Ok(json!({ "entries": listing(&names(&action["names"])) }))
        }
        "versions" => {
            let t = now();
            let ids: Vec<&Value> = w.rows.iter().filter(|r| r["device"] == ME).take(3).collect();
            Ok(json!({ "versions": ids.iter().enumerate().map(|(i, r)| json!({ "id": r["id"], "root": 0, "time": r["time"], "size": 4_800_000 - i as u64 * 200_000, "mtime": t - (i as u64 + 1) * DAY })).collect::<Vec<_>>() }))
        }
        "search" => {
            let q = action["q"].as_str().unwrap_or_default().to_lowercase();
            let id = w.rows[2]["id"].clone();
            let hits: Vec<Value> = [("Thesis draft.docx", 4_800_000_u64), ("figures.zip", 212_000_000)].iter().filter(|(n, _)| n.to_lowercase().contains(&q) || "thesis".contains(&q))
                .map(|(n, s)| json!({ "id": id, "root": 0, "names": ["Thesis", n], "size": s, "mtime": now() - DAY, "path": format!("C:\\Users\\David\\Documents/Thesis/{n}") })).collect();
            Ok(json!({ "hits": hits }))
        }
        "restore" => {
            let n = action["picks"].as_array().map_or(0, |p| p.len());
            let kept = if action["to"] == "origin" { json!(["C:\\Users\\David\\Documents\\notes (before restore).txt"]) } else { json!([]) };
            Ok(json!({ "files": n, "links": 0, "bytes": 1000 * n, "keptCount": kept.as_array().map_or(0, Vec::len), "kept": kept, "leftOutCount": 0, "leftOut": [], "where": "C:\\Users\\David\\Downloads" }))
        }
        "delete" => {
            let id = action["id"].as_str().unwrap_or_default().to_string();
            let i = w.rows.iter().position(|r| r["id"] == id.as_str()).ok_or("no such backup")?;
            let r = w.rows.remove(i);
            w.deleted.insert(0, json!({ "id": id, "device": r["device"], "name": "Desk PC", "time": r["time"], "daysLeft": 30 }));
            Ok(view(w))
        }
        "undelete" => {
            let id = action["id"].as_str().unwrap_or_default();
            w.deleted.retain(|d| d["id"] != id);
            Ok(view(w))
        }
        "settings" => {
            let c = &action["change"];
            if c["schedule"].is_object() {
                w.schedule = c["schedule"].clone();
            }
            if let Some(f) = c["removeFolder"].as_str() {
                w.folders.retain(|x| x != f);
            }
            Ok(view(w))
        }
        "addFolders" => {
            w.folders.push("C:\\Users\\David\\Desktop".into());
            Ok(view(w))
        }
        other => Err(format!("{other:?}: not a backups action")),
    }
}
