//! The walk's Files: a made-up account's files, uploads and versions
use serde_json::{json, Value};

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

pub fn text(name: &str) -> Option<&'static str> {
    Some(match name {
        "Lake house plan.md" => "# Lake house plan\n\nOpen the house **the first week of May**, before the frost is quite gone.\n\n## Before we go\n\n- [x] Water on, look at the pump\n- [x] Dock sections out of the shed\n- [ ] Two new boards for the steps\n- [ ] Ask Ravi for the long ladder\n\n## Rooms\n\n| Room | Who | Beds |\n|---|---|---|\n| Upstairs | Ann, Sam | 2 |\n| Porch | Ravi | 1 |\n| Loft | the children | 3 |\n\n> The key is under the third stone, not the second.\n",
        "backup.py" => "#!/usr/bin/env python3\n# Copies the week's pictures to the drive in the hall\nimport shutil\nfrom pathlib import Path\n\nFROM = Path.home() / \"Pictures\"\nTO = Path(\"/mnt/hall/pictures\")\n\ndef copy_new():\n    count = 0\n    for p in sorted(FROM.rglob(\"*.jpg\")):\n        to = TO / p.relative_to(FROM)\n        if to.exists():\n            continue\n        to.parent.mkdir(parents=True, exist_ok=True)\n        shutil.copy2(p, to)\n        count += 1\n    return count\n\nif __name__ == \"__main__\":\n    print(copy_new(), \"copied\")\n",
        _ => return None,
    })
}

pub fn files(action: &Value) -> Result<Value, String> {
    if action["do"] == "session" { return Ok(json!({ "token": "walk" })); }
    if action["do"] != "list" { return Ok(Value::Null); }
    if crate::walk::empty() { return Ok(json!({ "token": "walk", "things": [] })); }
    let (t, day) = (now(), 86400);
    let sending = crate::walk::uploads();
    let mut things: Vec<Value> = [
        ("Lake house/porch.jpg", 4_200_000u64, 3), ("Lake house/steps.jpg", 3_100_000, 3), ("Recipes/bread.md", 2_400, 11), ("Recipes/soup.md", 1_900, 40),
        ("School/essay.txt", 18_000, 6), ("Taxes 2026/lease.pdf", 880_000, 22), ("Taxes 2026/receipts.zip", 22_400_000, 25),
        ("Budget 2027.csv", 64_000, 1), ("Lake house plan.md", 900, 0), ("Lease.pdf", 880_000, 22), ("backup.py", 700, 9), ("bread.jpg", 2_900_000, 4),
        ("dock at dawn.jpg", 4_600_000, 2), ("lake.jpg", 3_800_000, 2), ("lullaby.m4a", 5_100_000, 80), ("model.blend", 148_000_000, 120), ("swim race.mp4", 412_000_000, 5),
    ].iter().map(|(n, s, d)| json!({ "name": n, "size": s, "time": t - d * day - 600 })).collect();
    for (n, s) in [("photos/o/5d1f0c", 4_200_000u64), ("photos/p/202611-3a", 900_000), ("movies/o/77ab02", 8_400_000_000), ("git/4c9e/tips", 12_000)] {
        things.push(json!({ "name": n, "size": s, "time": t - day, "app": commonty_app_core::apps::keeper(n) }));
    }
    let up = |id: u32, name: &str, size: u64, sent: u64, state: &str| json!({ "id": id, "name": name, "size": size, "sent": sent, "state": state });
    Ok(json!({
        "token": "walk", "things": things, "folders": ["Letters"], "stars": ["Lake house", "Lake house plan.md"],
        "trash": [{ "name": "old list.txt", "size": 1_200, "time": t - 2 * day }],
        "usage": { "used": 4_120_000_000u64, "limit": 189_000_000_000u64 },
        "shared": { "Lake house plan.md": [{ "name": "Ann", "may": "Can edit" }, { "name": "Ravi", "may": "Can view" }] },
        "versions": { "Lake house plan.md": [{ "id": "c", "time": t - 600, "size": 900 }, { "id": "b", "time": t - day, "size": 780 }, { "id": "a", "time": t - 4 * day, "size": 410 }] },
        "uploads": if sending { json!({ "count": 214, "done": 88, "sent": 3_410_000_000u64, "total": 8_200_000_000u64, "left": 340, "items": [
            up(1, "Budget 2027.csv", 66_000, 0, "exists"), up(2, "birthday.mp4", 2_400_000_000, 1_560_000_000, "sending"),
            up(3, "garden.jpg", 5_200_000, 1_300_000, "sending"), up(4, "harbour.jpg", 4_900_000, 0, "waiting") ] }) } else { json!({ "items": [] }) },
    }))
}
