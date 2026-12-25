// The shapes the Backups page draws from: one backup as a row of the table
// (when, kind, size, its check), a folder of a backup, and a phone backup's
// categories. The page keeps the last of these and draws from them at once;
// the app reads anew behind it.

use commonty_backup::snapshot::{BackupKind, CheckKind, Snapshot};
use commonty_backup::store::BackupStore;
use commonty_backup::tree::{read_file, read_tree, Content, Entry, Kind};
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

// One backup as the table shows it. `size` is what it holds; `frees` what
// deleting it would give back, when known
pub fn row(id: &str, s: &Snapshot, stored_bytes: u64, pinned: bool, frees: Option<u64>) -> Value {
    let size = if s.scanned_bytes > 0 { s.scanned_bytes } else { stored_bytes };
    json!({
        "id": id,
        "device": s.device,
        "time": s.time.parse::<u64>().unwrap_or(s.started),
        "kind": kind_name(s.kind),
        "how": if s.on_demand { "demand" } else { "scheduled" },
        "size": size,
        "files": s.scanned_files,
        "frees": frees,
        "check": check(s),
        "live": !s.settled,
        "pinned": pinned,
        "roots": s.roots.iter().map(|r| String::from_utf8_lossy(&r.path).into_owned()).collect::<Vec<_>>(),
    })
}

pub fn entry_view(e: &Entry) -> Value {
    json!({
        "name": String::from_utf8_lossy(&e.name),
        "dir": e.kind == Kind::Dir,
        "size": e.size,
        "mtime": e.mtime_ns / 1_000_000_000,
    })
}

// a folder's entries, folders first, each in name order
pub fn listing(mut entries: Vec<Entry>) -> Value {
    entries.sort_by(|a, b| (b.kind == Kind::Dir).cmp(&(a.kind == Kind::Dir)).then_with(|| a.name.cmp(&b.name)));
    Value::Array(entries.iter().filter(|e| matches!(e.kind, Kind::Dir | Kind::File)).map(entry_view).collect())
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

// A phone backup's categories (device-backups.md, Phones): each a root of
// the backup by its name. Messages are one record per conversation; contacts
// vCards; the call log and the app list one record each. The collectors
// that write them are the Android PR's.
pub const PHONE_ROOTS: &[&str] = &["photos", "files", "contacts", "calls", "messages", "apps"];

fn root<'a>(s: &'a Snapshot, name: &str) -> Option<&'a commonty_backup::snapshot::FolderRoot> {
    s.roots.iter().find(|r| r.path == name.as_bytes())
}

fn files_of(store: &dyn BackupStore, s: &Snapshot, name: &str) -> Result<Vec<(Entry, Vec<u8>)>> {
    let Some(r) = root(s, name) else { return Ok(vec![]) };
    let mut out = Vec::new();
    for e in read_tree(store, &r.tree)? {
        if matches!(e.content, Content::Chunks(_)) && e.size <= 64 << 20 {
            let mut b = Vec::new();
            read_file(store, &e, &mut b)?;
            out.push((e, b));
        }
    }
    Ok(out)
}

pub fn phone_counts(s: &Snapshot) -> Value {
    let mut m = serde_json::Map::new();
    for name in PHONE_ROOTS {
        if let Some(r) = root(s, name) {
            m.insert((*name).into(), json!({ "files": r.files, "bytes": r.bytes }));
        }
    }
    Value::Object(m)
}

// a vCard text value with its escapes read: \\ \, \; and \n
fn vcard_text(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn vcards(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let (mut name, mut tel) = (String::new(), String::new());
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        let key = key.split(';').next().unwrap_or("").to_ascii_uppercase();
        match key.as_str() {
            "BEGIN" => (name, tel) = (String::new(), String::new()),
            "FN" => name = vcard_text(value),
            "TEL" if tel.is_empty() => tel = vcard_text(value),
            "END" => out.push(json!({ "name": name, "phone": tel })),
            _ => {}
        }
    }
    out
}

pub fn phone_category(store: &dyn BackupStore, s: &Snapshot, cat: &str) -> Result<Value> {
    Ok(match cat {
        "messages" => {
            let mut convs: Vec<Value> = files_of(store, s, "messages")?.into_iter().filter_map(|(_, b)| serde_json::from_slice(&b).ok()).collect();
            let last = |c: &Value| c["msgs"].as_array().and_then(|m| m.last()).and_then(|m| m["time"].as_u64()).unwrap_or(0);
            convs.sort_by_key(|c| std::cmp::Reverse(last(c)));
            json!(convs)
        }
        "contacts" => json!(files_of(store, s, "contacts")?.into_iter().flat_map(|(_, b)| vcards(&String::from_utf8_lossy(&b))).collect::<Vec<_>>()),
        "calls" | "apps" => {
            let list: Vec<Value> = files_of(store, s, cat)?.into_iter().filter_map(|(_, b)| serde_json::from_slice::<Value>(&b).ok()).flat_map(|v| v.as_array().cloned().unwrap_or_default()).collect();
            json!(list)
        }
        "files" => {
            let mut out = Vec::new();
            if let Some(r) = root(s, "files") {
                commonty_backup::tree::walk(store, &r.tree, &mut |names, e| {
                    if e.kind == Kind::File && out.len() < 2000 {
                        out.push(json!({ "names": names.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect::<Vec<_>>(), "size": e.size, "mtime": e.mtime_ns / 1_000_000_000 }));
                    }
                    Ok(())
                })?;
            }
            json!(out)
        }
        _ => json!([]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemSink;
    use commonty_backup::snapshot::{CheckRecord, FolderRoot};
    use commonty_backup::tree::TreeWriter;

    #[test]
    fn a_vcard_is_read_with_its_escapes_undone() {
        // as the phone's collector writes it (app/android PhoneData.vcard)
        let cards = vcards("BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Doe\\, Jane\r\nTEL:+1 508 555 0111\r\nEMAIL:j@x.org\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nFN:A\\;B\\\\C\\nD\r\nEND:VCARD\r\n");
        assert_eq!(cards[0]["name"], "Doe, Jane");
        assert_eq!(cards[0]["phone"], "+1 508 555 0111");
        assert_eq!(cards[1]["name"], "A;B\\C\nD");
    }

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
        let r = row("a1/100", &s, 7, true, None);
        assert_eq!((r["time"].as_u64(), r["size"].as_u64(), r["pinned"].as_bool()), (Some(100), Some(7), Some(true)));
    }

    #[test]
    fn phone_messages_read_as_conversations() {
        let mut store = MemSink::new();
        let mut w = TreeWriter::new(&mut store, "s");
        let conv = br#"{"who":"Sam","msgs":[{"me":false,"text":"Saturday?","time":5},{"me":true,"text":"Yes","time":9}]}"#;
        let mut e = Entry::new(b"sam.json", Kind::File);
        e.size = conv.len() as u64;
        let e = w.file(e, &mut &conv[..]).unwrap();
        let card = b"BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Mum\r\nTEL;TYPE=cell:+1 508 555 0111\r\nEND:VCARD\r\n";
        let mut c = Entry::new(b"all.vcf", Kind::File);
        c.size = card.len() as u64;
        let c = w.file(c, &mut &card[..]).unwrap();
        let m = w.root(vec![e]).unwrap();
        let ct = w.root(vec![c]).unwrap();
        let mut s = Snapshot::new("p1", "1", BackupKind::Phone);
        s.roots.push(FolderRoot { path: b"messages".to_vec(), tree: m, files: 1, bytes: conv.len() as u64 });
        s.roots.push(FolderRoot { path: b"contacts".to_vec(), tree: ct, files: 1, bytes: card.len() as u64 });
        let msgs = phone_category(&store, &s, "messages").unwrap();
        assert_eq!(msgs[0]["who"], "Sam");
        assert_eq!(msgs[0]["msgs"][1]["text"], "Yes");
        let people = phone_category(&store, &s, "contacts").unwrap();
        assert_eq!(people[0]["name"], "Mum");
        assert_eq!(people[0]["phone"], "+1 508 555 0111");
        assert_eq!(phone_counts(&s)["messages"]["files"], 1);
        assert_eq!(phone_category(&store, &s, "apps").unwrap(), json!([]));
    }
}
