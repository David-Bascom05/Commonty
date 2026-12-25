//! An unfinished entry kept over a lock (docs/design/passwords.md, An
//! unfinished entry): what the person had typed, one draft for each entry
//! being changed and one for a new entry. Each is sealed with `cipher::seal`
//! under the same user key as the entries themselves, as one file in a folder
//! of this device's own data folder. It is never in the vault's storage, so it
//! never syncs and no Bitwarden app sees it; it is written as the person types
//! (sealed on every change, before any lock, so nothing is sealed at the lock),
//! and goes when the entry is saved or discarded, when Passwords is turned off,
//! when its key no longer opens it, and after thirty days. A version without
//! this ignores the folder

use crate::cipher;
use crate::crypto::SymKey;
use crate::vault::now_ms;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const FOLDER: &str = "passwords-unfinished";
const DAY_MS: i64 = 86_400_000;
const KEEP_DAYS: i64 = 30;
/// the id every draft is sealed under: it is no entry's
const ID: &str = "unfinished";
/// the name of the draft of a new entry
const NEW: &str = "new";
/// no more drafts than this: a draft is a person's few unfinished entries
const MOST: usize = 50;

fn folder(dir: &Path) -> PathBuf {
    dir.join(FOLDER)
}

/// A draft's file name: the entry's id (letters, digits and dashes only), or
/// `new`
fn name_of(item: &Value) -> Result<String, String> {
    match item.get("id").and_then(Value::as_str) {
        None => Ok(NEW.into()),
        Some(id) if !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && id != NEW => Ok(id.into()),
        Some(_) => Err("not an entry's id".into()),
    }
}

fn file(dir: &Path, name: &str) -> PathBuf {
    folder(dir).join(format!("{name}.json"))
}

/// Keeps `item` (what is typed so far), replacing the draft of the same entry
pub fn keep(dir: &Path, user: &SymKey, item: &Value) -> Result<(), String> {
    let name = name_of(item)?;
    let mut record = item.clone();
    let m = record.as_object_mut().ok_or("an unfinished entry is an object")?;
    if m.contains_key("key") {
        return Err("an item never carries keys".into());
    }
    // the entry being changed keeps its own id inside, the seal uses ours
    if let Some(own) = m.remove("id") {
        m.insert("for".into(), own);
    }
    m.insert("id".into(), ID.into());
    let sealed = cipher::seal(&record, user).map_err(|e| e.to_string())?;
    let body = json!({ "sealed": sealed, "at": now_ms() }).to_string();
    std::fs::create_dir_all(folder(dir)).map_err(|e| e.to_string())?;
    if !file(dir, &name).exists() && std::fs::read_dir(folder(dir)).map(|d| d.count()).unwrap_or(0) >= MOST {
        return Err("too many unfinished entries".into());
    }
    // written beside, then put in place: a stop in the middle leaves the earlier draft whole
    let tmp = folder(dir).join(format!("{name}.tmp"));
    std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file(dir, &name)).map_err(|e| e.to_string())
}

/// The drafts that open, newest first: each as it was typed (a draft of an
/// entry carries that entry's id, one of a new entry none). A file that is too
/// old, that does not open or that is cut short is removed; a half-written
/// one left by a stop is removed too
pub fn read_all(dir: &Path, user: &SymKey) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(folder(dir)) else { return Vec::new() };
    let mut found: Vec<(i64, Value)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "tmp") {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let at = parsed["at"].as_i64().unwrap_or(0);
        let opened = if now_ms() - at < KEEP_DAYS * DAY_MS { cipher::open(&parsed["sealed"], user).ok() } else { None };
        let Some(mut item) = opened else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        if let Some(m) = item.as_object_mut() {
            m.remove("id");
            if let Some(own) = m.remove("for") {
                m.insert("id".into(), own);
            }
        }
        found.push((at, item));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, v)| v).collect()
}

/// Removes the draft of an entry (`None`: of a new entry): saved or discarded
pub fn drop_one(dir: &Path, id: Option<&str>) {
    let name = id.filter(|i| *i != NEW).unwrap_or(NEW);
    if name_of(&json!({ "id": name })).is_ok() || name == NEW {
        let _ = std::fs::remove_file(file(dir, name));
        let _ = std::fs::remove_file(folder(dir).join(format!("{name}.tmp")));
    }
}

/// Removes every draft (Passwords turned off)
pub fn drop_all(dir: &Path) {
    let _ = std::fs::remove_dir_all(folder(dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(b: u8) -> SymKey {
        SymKey::from_bytes(&[b; 64]).unwrap()
    }

    fn dir() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("commonty-draft-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn everything(d: &Path) -> Vec<u8> {
        let mut all = Vec::new();
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            for e in std::fs::read_dir(&p).unwrap().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    all.extend(std::fs::read(e.path()).unwrap());
                    all.extend(e.file_name().to_string_lossy().as_bytes());
                }
            }
        }
        all
    }

    #[test]
    fn a_kept_entry_comes_back_and_nothing_readable_is_anywhere_in_the_folder() {
        let d = dir();
        let item = json!({ "type": 1, "name": "Bank", "login": { "username": "ann", "password": "hunter2hunter2" }, "notes": "pin is 4711" });
        keep(&d, &key(1), &item).unwrap();
        let all = everything(&d);
        for word in ["hunter2", "Bank", "ann", "4711"] {
            assert!(!all.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is in the clear");
        }
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0]["name"], "Bank");
        assert_eq!(back[0]["login"]["password"], "hunter2hunter2");
        assert!(back[0].get("id").is_none(), "a new entry has no id of ours");
    }

    #[test]
    fn one_draft_for_each_entry_and_one_for_a_new_one() {
        let d = dir();
        keep(&d, &key(1), &json!({ "id": "abc", "type": 1, "name": "Mail v1" })).unwrap();
        keep(&d, &key(1), &json!({ "id": "abc", "type": 1, "name": "Mail v2" })).unwrap();
        keep(&d, &key(1), &json!({ "id": "def-1", "type": 1, "name": "Shop" })).unwrap();
        keep(&d, &key(1), &json!({ "type": 1, "name": "New one" })).unwrap();
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 3, "the second of abc replaced the first");
        assert!(back.iter().any(|b| b["id"] == "abc" && b["name"] == "Mail v2"));
        assert!(back.iter().any(|b| b["id"] == "def-1"));
        assert!(back.iter().any(|b| b.get("id").is_none() && b["name"] == "New one"));
        drop_one(&d, Some("abc"));
        assert_eq!(read_all(&d, &key(1)).len(), 2);
        drop_one(&d, None);
        assert_eq!(read_all(&d, &key(1)).len(), 1);
    }

    #[test]
    fn another_key_opens_nothing_and_the_file_goes() {
        let d = dir();
        keep(&d, &key(1), &json!({ "type": 1, "name": "x" })).unwrap();
        assert!(read_all(&d, &key(2)).is_empty());
        assert!(read_all(&d, &key(1)).is_empty(), "gone: it did not open");
    }

    #[test]
    fn after_thirty_days_it_is_gone() {
        let d = dir();
        keep(&d, &key(1), &json!({ "type": 1, "name": "old" })).unwrap();
        let path = file(&d, NEW);
        let mut f: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        f["at"] = json!(now_ms() - 31 * DAY_MS);
        std::fs::write(&path, f.to_string()).unwrap();
        assert!(read_all(&d, &key(1)).is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn a_stop_in_the_middle_of_a_write_loses_nothing_that_was_whole() {
        let d = dir();
        keep(&d, &key(1), &json!({ "type": 1, "name": "whole" })).unwrap();
        // the app was stopped while the next was being written: a half file beside, and one cut short in place
        std::fs::write(folder(&d).join("new.tmp"), b"{\"sealed\":{\"na").unwrap();
        std::fs::write(file(&d, "cut"), b"{\"sealed\":{\"na").unwrap();
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0]["name"], "whole");
        assert!(!folder(&d).join("new.tmp").exists() && !file(&d, "cut").exists(), "what is cut short is removed");
    }

    #[test]
    fn keys_and_odd_ids_are_refused_and_drop_all_clears() {
        let d = dir();
        assert!(keep(&d, &key(1), &json!({ "key": "k" })).is_err());
        assert!(keep(&d, &key(1), &json!({ "id": "../../x", "type": 1 })).is_err());
        assert!(keep(&d, &key(1), &json!({ "id": "new", "type": 1 })).is_err());
        keep(&d, &key(1), &json!({ "type": 1, "name": "a" })).unwrap();
        drop_all(&d);
        assert!(read_all(&d, &key(1)).is_empty());
    }
}
