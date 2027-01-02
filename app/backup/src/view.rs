// The shapes the Backups page draws from: one backup as a row of the table
// (when, kind, size, its check) and a folder of a backup. The page keeps the last of these and draws from them at once;
// the app reads anew behind it.

use commonty_backup::snapshot::{BackupKind, CheckKind, Snapshot};
use commonty_backup::store::BackupStore;
use commonty_backup::tree::{Entry, Kind};
use commonty_backup::Result;
use serde_json::{json, Value};

pub fn kind_name(k: BackupKind) -> &'static str {
    match k {
        BackupKind::Computer => "computer",
        BackupKind::Folders => "folders",
        BackupKind::Phone => "phone",
    }
}

// The check column: state ("ok", "bad", "fail", "wait"), when, and what kind
pub fn check(s: &Snapshot) -> Value {
    if s.is_damaged() {
        return json!({ "state": "bad", "damaged": s.damaged.len() });
    }
    let last = s.checks.iter().filter(|c| c.kind != CheckKind::Commit).max_by_key(|c| c.when);
    match last {
        None => json!({ "state": "wait" }),
        Some(c) => {
            let how = match c.kind {
                CheckKind::Full => "full",
                CheckKind::Added => "added",
                CheckKind::Monthly => "monthly",
                CheckKind::RestoreTest => "restore",
                CheckKind::Commit => "commit",
            };
            if c.ok {
                json!({ "state": "ok", "when": c.when, "how": how })
            } else {
                json!({ "state": "fail", "when": c.when, "how": how, "bad": c.bad.len() })
            }
        }
    }
}

// How many of what a backup lacks are named on the page
pub const LEFT_OUT_MOST: usize = 50;

pub fn left_out(s: &Snapshot) -> Value {
    json!(s.left_out.iter().take(LEFT_OUT_MOST).map(|(p, why)| json!({ "path": String::from_utf8_lossy(p), "why": why })).collect::<Vec<_>>())
}

// One backup as the table shows it. `size` is what it holds
pub fn row(id: &str, s: &Snapshot, stored_bytes: u64) -> Value {
    let size = if s.scanned_bytes > 0 { s.scanned_bytes } else { stored_bytes };
    json!({
        "id": id,
        "device": s.device,
        "time": s.time.parse::<u64>().unwrap_or(s.started),
        "kind": kind_name(s.kind),
        "how": if s.on_demand { "demand" } else { "scheduled" },
        "size": size,
        "files": s.scanned_files,
        "leftOut": s.left_out.len(),
        "check": check(s),
        "live": !s.settled,
        "roots": s.roots.iter().map(|r| String::from_utf8_lossy(&r.path).into_owned()).collect::<Vec<_>>(),
    })
}

// one whose record cannot be read now
pub fn unread(id: &str, device: &str, time: u64) -> Value {
    json!({ "id": id, "device": device, "time": time, "kind": "folders", "how": "", "size": null, "files": null, "leftOut": 0, "check": { "state": "unread" }, "live": false, "roots": [] })
}

pub fn entry_view(e: &Entry) -> Value {
    json!({
        "name": String::from_utf8_lossy(&e.name),
        "dir": e.kind == Kind::Dir,
        "link": e.kind == Kind::Symlink,
        "size": e.size,
        "mtime": e.mtime_ns / 1_000_000_000,
    })
}

// a folder's entries, folders first, each in name order
pub fn listing(mut entries: Vec<Entry>) -> Value {
    entries.sort_by(|a, b| (b.kind == Kind::Dir).cmp(&(a.kind == Kind::Dir)).then_with(|| a.name.cmp(&b.name)));
    Value::Array(entries.iter().filter(|e| matches!(e.kind, Kind::Dir | Kind::File | Kind::Symlink)).map(entry_view).collect())
}

// Search by name in one backup: paths whose last name holds `q`, at most `most`
pub fn search(store: &dyn BackupStore, s: &Snapshot, q: &str, most: usize) -> Result<Vec<Value>> {
    let q = q.to_lowercase();
    let mut out = Vec::new();
    for (i, r) in s.roots.iter().enumerate() {
        commonty_backup::tree::walk(store, &r.tree, &mut |names, e| {
            if out.len() < most && e.kind == Kind::File && String::from_utf8_lossy(&e.name).to_lowercase().contains(&q) {
                out.push(json!({
                    "root": i,
                    "names": names.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect::<Vec<_>>(),
                    "size": e.size,
                    "mtime": e.mtime_ns / 1_000_000_000,
                }));
            }
            Ok(())
        })?;
        if out.len() >= most {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_backup::snapshot::CheckRecord;

    #[test]
    fn check_column_says_the_newest_check() {
        let mut s = Snapshot::new("a1", "100", BackupKind::Folders);
        assert_eq!(check(&s)["state"], "wait");
        s.checks.push(CheckRecord { kind: CheckKind::Added, when: 10, ok: true, bad: vec![] });
        assert_eq!(check(&s)["how"], "added");
        s.checks.push(CheckRecord { kind: CheckKind::Monthly, when: 20, ok: false, bad: vec![[1; 32]] });
        assert_eq!(check(&s)["state"], "fail");
        s.damaged.push([1; 32]);
        assert_eq!(check(&s)["state"], "bad");
        s.left_out.push((b"/x".to_vec(), "gone".into()));
        let r = row("a1/100", &s, 7);
        assert_eq!((r["time"].as_u64(), r["size"].as_u64(), r["leftOut"].as_u64()), (Some(100), Some(7), Some(1)));
    }
}
