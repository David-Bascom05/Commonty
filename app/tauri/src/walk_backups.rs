// The walk's backups, made up (as the approved mockup drew them): this
// Windows desktop with five backups, a Linux laptop with one damaged and one
// taken live, a Mac's folders with a failed check, a PC with none, a phone,
// a removed laptop under Old devices, and two in Recently deleted. Browsing
// answers from a small tree; starting a backup leaves it reading, as the
// page shows it then.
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
    pinned: Vec<String>,
    folders: Vec<String>,
    schedule: Value,
    keep: Value,
    job: Option<Value>,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn row(dev: &str, ago: u64, kind: &str, how: &str, size: u64, frees: u64, check: Value) -> Value {
    let t = now() - ago;
    json!({ "id": format!("{dev}/{t}"), "device": dev, "time": t, "kind": kind, "how": how, "size": size, "frees": frees, "check": check, "live": false, "pinned": false, "roots": [] })
}

fn ok(ago: u64, how: &str) -> Value {
    json!({ "state": "ok", "when": now() - ago, "how": how })
}

fn seeded() -> std::sync::MutexGuard<'static, Option<World>> {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_none() {
        let mut rows = vec![
            row(ME, 2 * DAY, "computer", "scheduled", 312_000_000_000, 4_100_000_000, ok(2 * DAY, "added")),
            row(ME, 9 * DAY, "computer", "scheduled", 309_000_000_000, 6_800_000_000, ok(19 * DAY, "monthly")),
            row(ME, 12 * DAY, "folders", "demand", 48_200_000_000, 300_000_000, ok(12 * DAY, "added")),
            row(ME, 16 * DAY, "computer", "scheduled", 306_000_000_000, 5_200_000_000, ok(16 * DAY, "added")),
            row(ME, 49 * DAY, "computer", "demand", 301_000_000_000, 251_000_000_000, ok(48 * DAY, "full")),
            row("00000000000000a2", 8 * DAY, "computer", "scheduled", 186_000_000_000, 3_400_000_000, json!({ "state": "bad", "damaged": 2 })),
            row("00000000000000a2", 15 * DAY, "computer", "scheduled", 185_000_000_000, 2_900_000_000, ok(15 * DAY, "added")),
            row("00000000000000a3", 3 * DAY, "folders", "scheduled", 61_000_000_000, 800_000_000, ok(3 * DAY, "added")),
            row("00000000000000a3", 10 * DAY, "folders", "scheduled", 60_400_000_000, 1_100_000_000, json!({ "state": "fail", "when": now() - 9 * DAY, "how": "monthly", "bad": 1 })),
            row("00000000000000a5", DAY, "phone", "scheduled", 14_100_000_000, 200_000_000, ok(DAY, "added")),
            row("00000000000000a6", 290 * DAY, "computer", "demand", 201_000_000_000, 3_100_000_000, ok(290 * DAY, "added")),
        ];
        rows[2]["roots"] = json!(["C:\\Users\\David\\Documents"]);
        rows[6]["live"] = json!(true);
        rows[4]["pinned"] = json!(true);
        let pinned = vec![rows[4]["id"].as_str().unwrap_or_default().to_string()];
        let t = now();
        *w = Some(World {
            rows,
            deleted: vec![
                json!({ "id": format!("{ME}/{}", t - 23 * DAY), "device": ME, "name": "Desk PC", "time": t - 23 * DAY, "daysLeft": 22 }),
                json!({ "id": format!("00000000000000a5/{}", t - 21 * DAY), "device": "00000000000000a5", "name": "Pixel 8", "time": t - 21 * DAY, "daysLeft": 9 }),
            ],
            pinned,
            folders: vec!["C:\\Users\\David\\Documents".into(), "C:\\Users\\David\\Pictures".into(), "D:\\Projects".into()],
            schedule: json!({ "on": false, "freq": "weekly", "day": 6, "hour": 2, "tzMinutes": 0 }),
            keep: json!({ "all": false, "newest": 4, "weekly": 0, "monthly": 12, "onDemand": true }),
            job: None,
        });
    }
    w
}

fn device(w: &World, id: &str, name: &str, kind: &str, system: &str, meta: &str, old: bool) -> Value {
    let mut backups: Vec<Value> = w.rows.iter().filter(|r| r["device"] == id).cloned().collect();
    for b in &mut backups {
        b["pinned"] = json!(w.pinned.iter().any(|p| b["id"] == p.as_str()));
    }
    json!({
        "id": id, "name": name, "kind": kind, "system": system, "meta": meta, "here": id == ME, "old": old,
        "folders": if id == ME { json!(w.folders) } else { json!([]) },
        "schedule": w.schedule,
        "keep": { "computer": w.keep, "folders": w.keep, "phone": w.keep },
        "backups": backups,
    })
}

fn view(w: &World) -> Value {
    json!({
        "me": ME,
        "system": "windows",
        "devices": [
            device(w, ME, "Desk PC", "computer", "windows", "Windows 11 Pro · Samsung 980 1 TB · WD Blue 2 TB", false),
            device(w, "00000000000000a2", "ThinkPad X1", "computer", "linux", "Ubuntu 24.04 · ext4 in LUKS · 512 GB", false),
            device(w, "00000000000000a3", "MacBook Air", "computer", "macos", "macOS 15 · folders", false),
            device(w, "00000000000000a4", "Living room PC", "computer", "windows", "Windows 11 Home · 256 GB", false),
            device(w, "00000000000000a5", "Pixel 8", "phone", "android", "Android 16 · when charging on Wi-Fi", false),
            device(w, "00000000000000a6", "Inspiron 15", "computer", "windows", "Windows 10 · removed 3 Mar 2026", true),
        ],
        "deleted": w.deleted,
        "usage": { "used": 640_000_000_000_u64, "limit": 2_700_000_000_000_u64 },
        "job": w.job,
        "reading": false,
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

/// `walk-world`'s `backupsFolders`: the folders chosen on this computer
pub(crate) fn world(v: &Value) {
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
                return Ok(json!({ "kind": "folders", "roots": [{ "root": 0, "path": "C:\\Users\\David\\Documents", "files": 12, "bytes": 219_000_000 }] }));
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
            Ok(json!({ "files": n, "bytes": 1000 * n, "skipped": 0, "where": "C:\\Users\\David\\Downloads" }))
        }
        "phone" => {
            let t = now();
            let items = match action["cat"].as_str().unwrap_or("messages") {
                "messages" => json!([
                    { "who": "Sam Ortiz", "msgs": [{ "me": false, "text": "Are you still up for fixing the amp?", "time": t - 3 * DAY }, { "me": true, "text": "Yes, the board came back from fab", "time": t - 3 * DAY + 480 }, { "me": false, "text": "Saturday?", "time": t - 2 * DAY }, { "me": true, "text": "Saturday works, bring the scope", "time": t - 2 * DAY + 540 }] },
                    { "who": "Mum", "msgs": [{ "me": false, "text": "Look who visited", "time": t - 2 * DAY - 3600 }, { "me": false, "text": "", "mms": true, "time": t - 2 * DAY - 3600 }, { "me": true, "text": "Ha, say hi from me", "time": t - 2 * DAY }] },
                ]),
                "contacts" => json!([{ "name": "Alex Chen", "phone": "+1 617 555 0190" }, { "name": "Mum", "phone": "+1 508 555 0111" }]),
                "apps" => json!([{ "name": "Signal", "version": "7.31.2" }, { "name": "Firefox", "version": "146.0" }]),
                "calls" => json!([{ "who": "Mum", "kind": "Incoming · 12 min", "time": t - 2 * DAY }]),
                _ => json!([]),
            };
            Ok(json!({ "counts": { "photos": { "files": 8214, "bytes": 9_800_000_000_u64 }, "files": { "files": 120, "bytes": 1_400_000_000_u64 }, "contacts": { "files": 1, "bytes": 1 }, "calls": { "files": 1, "bytes": 1 }, "messages": { "files": 48, "bytes": 1 }, "apps": { "files": 1, "bytes": 1 } }, "items": items }))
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
        "pin" => {
            let id = action["id"].as_str().unwrap_or_default().to_string();
            w.pinned.retain(|p| *p != id);
            if action["on"] == true {
                w.pinned.push(id);
            }
            Ok(view(w))
        }
        "settings" => {
            let c = &action["change"];
            if c["schedule"].is_object() {
                w.schedule = c["schedule"].clone();
            }
            if let Some(k) = c["keep"].as_array().and_then(|k| k.get(1)) {
                w.keep = k.clone();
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
