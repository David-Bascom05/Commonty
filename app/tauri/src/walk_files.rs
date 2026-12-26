//! The walk's Files: a made-up account's files, kept while it runs so that changes show
use serde_json::{json, Value};
use std::sync::Mutex;

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

pub fn text(name: &str) -> Option<&'static str> {
    Some(match name {
        "Lake house plan.md" => "# Lake house plan\n\nOpen the house **the first week of May**, before the frost is quite gone.\n\n## Before we go\n\n- [x] Water on, look at the pump\n- [x] Dock sections out of the shed\n- [ ] Two new boards for the steps\n- [ ] Ask Ravi for the long ladder\n\n## Rooms\n\n| Room | Who | Beds |\n|---|---|---|\n| Upstairs | Ann, Sam | 2 |\n| Porch | Ravi | 1 |\n| Loft | the children | 3 |\n\n> The key is under the third stone, not the second.\n",
        "backup.py" => "#!/usr/bin/env python3\n# Copies the week's pictures to the drive in the hall\nimport shutil\nfrom pathlib import Path\n\nFROM = Path.home() / \"Pictures\"\nTO = Path(\"/mnt/hall/pictures\")\n\ndef copy_new():\n    count = 0\n    for p in sorted(FROM.rglob(\"*.jpg\")):\n        to = TO / p.relative_to(FROM)\n        if to.exists():\n            continue\n        to.parent.mkdir(parents=True, exist_ok=True)\n        shutil.copy2(p, to)\n        count += 1\n    return count\n\nif __name__ == \"__main__\":\n    print(copy_new(), \"copied\")\n",
        n if n.ends_with("Budget 2027.csv") => "Month,For,Planned,Paid\nJanuary,Firewood,240.00,231.50\nJanuary,\"Boards, two\",68.00,68.00\nFebruary,Boat paint,45.00,\nMarch,Pump,310.00,298.90\nApril,Ladder,0.00,0.00\nMay,Groceries,420.00,\nJune,Swim race,60.00,60.00\n",
        "School/old.step" => "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('An old part'),'2;1');\nENDSEC;\nEND-ISO-10303-21;\n",
        "School/sign.svg" => "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 240 120\"><rect x=\"4\" y=\"4\" width=\"232\" height=\"112\" rx=\"14\" fill=\"#2d6a4f\"/><circle cx=\"60\" cy=\"60\" r=\"30\" fill=\"#f4d35e\"/><path d=\"M110 84 L150 40 L176 70 L194 52 L220 84 Z\" fill=\"#ffffff\"/></svg>",
        "School/porch.dxf" => "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nWalls\n10\n0\n20\n0\n11\n4000\n21\n0\n0\nLINE\n8\nWalls\n10\n4000\n20\n0\n11\n4000\n21\n2500\n0\nLINE\n8\nWalls\n10\n4000\n20\n2500\n11\n0\n21\n2500\n0\nLINE\n8\nWalls\n10\n0\n20\n2500\n11\n0\n21\n0\n0\nCIRCLE\n8\nPosts\n10\n3700\n20\n300\n40\n120\n0\nCIRCLE\n8\nPosts\n10\n3700\n20\n2200\n40\n120\n0\nENDSEC\n0\nEOF\n",
        _ => return None,
    })
}

// the corners of a box's twelve triangles, [x, y, z] in mm
fn block(at: [f32; 3], size: [f32; 3]) -> Vec<[f32; 3]> {
    const FACES: [[u8; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let corner = |i: u8| [0, 1, 2].map(|k| at[k] + if i >> k & 1 == 1 { size[k] } else { 0.0 });
    FACES.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).map(corner).collect()
}
// a part's name, its colour and its triangles' corners
type Part = (&'static str, [u8; 3], Vec<[f32; 3]>);
fn bracket() -> [Part; 2] {
    [("Plate", [92, 126, 168], block([0.0, 0.0, 0.0], [80.0, 50.0, 6.0])), ("Post", [201, 138, 58], block([0.0, 0.0, 6.0], [6.0, 50.0, 40.0]))]
}

/// The bytes of those a viewer reads whole, at "<state>/<name in hex>"
pub fn bytes(at: &str) -> Option<Vec<u8>> {
    let name = String::from_utf8(hex::decode(at.rsplit('/').next()?).ok()?).ok()?;
    if let Some(t) = text(&name) { return Some(t.as_bytes().to_vec()); }
    if !name.ends_with(".stl") { return None; }
    let all: Vec<_> = bracket().into_iter().flat_map(|b| b.2).collect();
    let mut out = vec![0; 80];
    out.extend((all.len() as u32 / 3).to_le_bytes());
    for t in all.chunks(3) {
        out.extend([0; 12]);
        out.extend(t.iter().flatten().flat_map(|n| n.to_le_bytes()));
        out.extend([0; 2]);
    }
    Some(out)
}

/// What the program that draws STEP files says of the bracket, as it writes it
/// (core/shapes/program/src/wire.rs), and why it draws no other
pub fn shapes(at: &str) -> Result<Vec<u8>, String> {
    let name = at.rsplit('/').next().and_then(|n| hex::decode(n).ok()).unwrap_or_default();
    if !name.ends_with(b"bracket.step") { return Err("This file can't be read as a 3D model.".into()); }
    let parts = bracket();
    let n = |n: usize| (n as u32).to_le_bytes();
    let mut out = [&b"CSHP"[..], &n(1), &n(parts.len())].concat();
    for (name, colour, at) in &parts {
        out.extend([&n(name.len())[..], name.as_bytes(), &[1], colour, &n(at.len())].concat());
        out.extend(at.iter().flatten().flat_map(|c| c.to_le_bytes()));
        out.extend(n(at.len() / 3));
        out.extend((0..at.len()).flat_map(n));
        out.extend(n(0));
    }
    out.extend(n(parts.len()));
    for i in 0..parts.len() {
        out.extend(n(i));
        out.extend([1.0f64, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0].iter().flat_map(|m| m.to_le_bytes()));
        out.extend(n(0));
    }
    out.extend(n(0));
    Ok(out)
}

type File = (String, u64, u64);
/// The person's files, the folders with none in them, and Trash
struct Kept { files: Vec<File>, folders: Vec<String>, trash: Vec<File> }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn first() -> Kept {
    let (t, day) = (now(), 86400);
    let files = [
        ("Lake house/porch.jpg", 4_200_000u64, 3), ("Lake house/steps.jpg", 3_100_000, 3), ("Recipes/bread.md", 2_400, 11), ("Recipes/soup.md", 1_900, 40),
        ("School/bracket.step", 9_400, 5), ("School/bracket.stl", 1_284, 5), ("School/essay.txt", 18_000, 6), ("School/old.step", 120, 300), ("School/porch.dxf", 700, 8), ("School/sign.svg", 330, 8), ("Taxes 2026/lease.pdf", 880_000, 22), ("Taxes 2026/receipts.zip", 22_400_000, 25),
        ("Budget 2027.csv", 64_000, 1), ("Lake house plan.md", 900, 0), ("Lease.pdf", 880_000, 22), ("backup.py", 700, 9), ("bread.jpg", 2_900_000, 4),
        ("dock at dawn.jpg", 4_600_000, 2), ("lake.jpg", 3_800_000, 2), ("lullaby.m4a", 5_100_000, 80), ("model.blend", 148_000_000, 120), ("swim race.mp4", 412_000_000, 5),
    ].iter().map(|(n, s, d)| (n.to_string(), *s, t - d * day - 600)).collect();
    Kept { files, folders: vec!["Letters/".into()], trash: vec![("old list.txt".into(), 1_200, t - 2 * day)] }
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
            _ => Err("Only in your own files".into()),
        };
    }
    if act == "readers" { return Ok(json!({ "to": [{ "name": "Lake house plan.md", "readers": ["sam", "ann", "ravi"] }] })); }
    if act == "share" { return Ok(uploads("uploads")); }
    if matches!(act.as_str(), "download" | "downloadRetry" | "downloadStop" | "uploads" | "pick" | "dropped" | "answer" | "retry" | "pause" | "stop") { return Ok(uploads(&act)); }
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
            Ok(json!({ "things": said(&k.files), "folders": k.folders, "token": "walk", "arranges": true, "apps": apps }))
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
fn uploads(act: &str) -> Value {
    static ON: Mutex<(bool, bool)> = Mutex::new((false, false));
    static DOWN: Mutex<bool> = Mutex::new(false);
    let mut on = ON.lock().unwrap_or_else(|e| e.into_inner());
    match act {
        "download" => *DOWN.lock().unwrap_or_else(|e| e.into_inner()) = true,
        "downloadStop" => *DOWN.lock().unwrap_or_else(|e| e.into_inner()) = false,
        "dropped" => *on = (true, false),
        "stop" => *on = (false, false),
        "pause" => on.1 = !on.1,
        _ => {}
    }
    let up = |id: u32, name: &str, size: u64, sent: u64, state: &str| json!({ "id": id, "name": name, "size": size, "sent": sent, "state": state });
    let items = if on.0 { vec![up(1, "birthday.mp4", 2_400_000_000, 1_200_000_000, "sending"), up(2, "bread.jpg", 2_900_000, 0, "exists"), up(3, "harbour.jpg", 4_900_000, 0, "waiting")] } else { vec![] };
    let down = *DOWN.lock().unwrap_or_else(|e| e.into_inner());
    let down = json!({ "active": down, "count": 2, "done": 1, "sent": 60, "total": 100, "missing": 0, "failed": [] });
    json!({ "down": down, "active": on.0, "paused": on.1, "count": items.len(), "done": 0, "sent": if on.0 { 1_200_000_000u64 } else { 0 }, "total": 2_407_800_000u64, "left": if on.0 { json!(95) } else { Value::Null }, "asks": u8::from(on.0), "items": items })
}
