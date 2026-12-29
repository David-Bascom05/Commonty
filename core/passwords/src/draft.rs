//! An unfinished entry kept over a lock (docs/design/passwords.md, An
//! unfinished entry): what the person had typed, a draft for each entry being
//! changed and one for each new entry. A draft is sealed as a whole: its JSON
//! (the entry as typed, its name, the time) is one value encrypted under a key
//! made for drafts from the entries' own user key, padded to a multiple of
//! 1 KiB, in a file whose name is a keyed hash of the draft's name (never the
//! entry's id), mode 0600. On disk nothing shows but that a draft exists and
//! its size to the next KiB; there is no field, id, type, date or time to read,
//! and a field the code does not know is sealed with the rest. The folder is in
//! this device's own data folder, never in the vault's storage, so it never
//! syncs and no Bitwarden app sees it. It is written as the person types (sealed
//! on every change, so nothing is sealed at the lock) and goes when the entry is
//! saved or discarded, when Passwords is turned off, and after thirty days. A
//! version without this ignores the folder

use crate::crypto::{EncString, SymKey};
use crate::vault::now_ms;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

const FOLDER: &str = "passwords-unfinished";
const DAY_MS: i64 = 86_400_000;
const KEEP_DAYS: i64 = 30;
/// the sealed text is padded to a multiple of this: its size shows no more
const ROUND: usize = 1024;
/// no more drafts than this: a draft is a person's few unfinished entries
const MOST: usize = 50;

fn folder(dir: &Path) -> PathBuf {
    dir.join(FOLDER)
}

/// The key every draft is sealed under: made for drafts, from the user key
fn seal_key(user: &SymKey) -> SymKey {
    user.derive(b"unfinished\0seal")
}

/// A draft's file name: a keyed hash of its name, so the entry's id is nowhere on disk
fn file_of(dir: &Path, user: &SymKey, name: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(user.derive(b"unfinished\0name").to_bytes().as_slice());
    h.update(name.as_bytes());
    let hex: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
    folder(dir).join(hex)
}

/// A draft's name: an entry's id, in a shared folder the folder's (128 signs)
/// before it, or the token a new entry's form made (letters, digits, dashes)
fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Keeps `item` (what is typed so far) as the draft `name`, replacing an earlier one of that name
pub fn keep(dir: &Path, user: &SymKey, name: &str, item: &Value) -> Result<(), String> {
    if !name_ok(name) {
        return Err("not a draft's name".into());
    }
    if item.as_object().is_none() {
        return Err("an unfinished entry is an object".into());
    }
    if item.get("key").is_some() {
        return Err("an item never carries keys".into());
    }
    let text = json!({ "name": name, "at": now_ms(), "item": item }).to_string();
    std::fs::create_dir_all(folder(dir)).map_err(|e| e.to_string())?;
    let path = file_of(dir, user, name);
    if !path.exists() {
        // what cannot be counted is let through: the write that follows says if the folder is broken
        let held = match std::fs::read_dir(folder(dir)) {
            Ok(d) => d.count(),
            Err(_) => 0,
        };
        if held >= MOST {
            return Err("too many unfinished entries".into());
        }
    }
    write_sealed(&path, &seal_key(user), &text)
}

/// A JSON text sealed under `key` into the file `path`
pub(crate) fn write_sealed(path: &Path, key: &SymKey, text: &str) -> Result<(), String> {
    // padded with spaces, which JSON allows: the size shows to the next KiB only
    let padded = text.len().div_ceil(ROUND).max(1) * ROUND;
    let mut text = text.to_string();
    text.extend(std::iter::repeat_n(' ', padded - text.len()));
    let sealed = key.encrypt_text(&text);
    // written beside, made whole on disk, then put in place: a stop in the middle leaves the earlier one whole
    let tmp = path.with_extension("tmp");
    write_private(&tmp, sealed.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    // the rename itself is made lasting too (best effort)
    if let Some(Ok(d)) = path.parent().map(std::fs::File::open) {
        let _ = d.sync_all();
    }
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// The drafts that open, newest first, each as `{ name, item }`. One older than thirty days, or cut
/// short (not a sealed value at all), is removed, and a half-written one left by a stop; one that is
/// sealed under another key stays, for it is not this opening's to remove
pub fn read_all(dir: &Path, user: &SymKey) -> Vec<Value> {
    // a folder that cannot be listed shows no draft and removes none
    let entries = match std::fs::read_dir(folder(dir)) {
        Ok(d) => d,
        Err(_) => return Vec::new(),
    };
    let key = seal_key(user);
    let mut found: Vec<(i64, Value)> = Vec::new();
    for e in entries {
        let path = match e {
            Ok(e) => e.path(),
            Err(_) => continue,
        };
        if path.extension().is_some_and(|x| x == "tmp") {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        // one that cannot be read now is left as it is, and not shown
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let text = text.trim();
        if text.parse::<EncString>().is_err() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let Ok(opened) = key.decrypt_text(text) else { continue };
        let Ok(mut draft) = serde_json::from_str::<Value>(opened.trim()) else { continue };
        let at = draft["at"].as_i64().unwrap_or(0);
        if now_ms() - at >= KEEP_DAYS * DAY_MS {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let item = draft["item"].take();
        found.push((at, json!({ "name": draft["name"], "item": item })));
    }
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    found.into_iter().map(|(_, v)| v).collect()
}

/// Removes the draft `name` (saved or discarded)
pub fn drop_one(dir: &Path, user: &SymKey, name: &str) {
    if name_ok(name) {
        let path = file_of(dir, user, name);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("tmp"));
    }
}

/// How many drafts there are, whether or not they open now. A folder that is
/// there and cannot be read is an error: never taken for none
pub fn held(dir: &Path) -> Result<usize, String> {
    match std::fs::read_dir(folder(dir)) {
        Ok(d) => d.map(|e| e.map(|e| usize::from(e.path().extension().is_none_or(|x| x != "tmp")))).sum::<std::io::Result<usize>>().map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e.to_string()),
    }
}

/// Removes every draft (Passwords turned off, with none left that was not
/// saved or that the person agreed to lose)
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

    /// every file's bytes and every file name under `d`
    fn everything(d: &Path) -> Vec<u8> {
        let mut all = Vec::new();
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            for e in std::fs::read_dir(&p).unwrap().flatten() {
                all.extend(e.file_name().to_string_lossy().as_bytes());
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    all.extend(std::fs::read(e.path()).unwrap());
                }
            }
        }
        all
    }

    fn made_up() -> Value {
        json!({ "id": "7f3a9c1e-entry-id", "type": 1, "name": "Bank", "folderId": "folder-9b2d", "favorite": true,
            "creationDate": "2026-12-20T10:00:00Z", "revisionDate": "2026-12-21T10:00:00Z",
            "login": { "username": "ann", "password": "hunter2hunter2", "uris": [{ "uri": "https://bank.example", "match": 3 }] },
            "notes": "pin is 4711", "someFutureField": "zz-unknown-value-77", "fields": [{ "name": "q", "value": "answer-x" }] })
    }

    #[test]
    fn nothing_of_a_draft_is_readable_in_the_folder_or_its_file_names() {
        let d = dir();
        keep(&d, &key(1), "7f3a9c1e-entry-id", &made_up()).unwrap();
        let all = everything(&d);
        for word in ["hunter2", "Bank", "ann", "4711", "7f3a9c1e", "entry-id", "folder-9b2d", "folderId", "zz-unknown-value-77", "someFutureField",
            "type", "favorite", "2026-12", "creationDate", "revisionDate", "bank.example", "uris", "match", "answer-x", "name", "login", "item"] {
            assert!(!all.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is readable on disk");
        }
        // what shows is a file, and its size to the next KiB
        let files: Vec<_> = std::fs::read_dir(folder(&d)).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&files[0].metadata().unwrap().permissions()) & 0o777, 0o600);
    }

    #[test]
    fn a_kept_entry_comes_back_whole_with_what_the_code_does_not_know() {
        let d = dir();
        keep(&d, &key(1), "7f3a9c1e-entry-id", &made_up()).unwrap();
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0]["name"], "7f3a9c1e-entry-id");
        assert_eq!(back[0]["item"], made_up());
    }

    #[test]
    fn the_size_shows_only_to_the_next_kib() {
        let d = dir();
        keep(&d, &key(1), "a", &json!({ "type": 1, "name": "x" })).unwrap();
        keep(&d, &key(1), "b", &json!({ "type": 1, "name": "a longer name than the other, by a good many letters", "notes": "and more" })).unwrap();
        let sizes: Vec<u64> = std::fs::read_dir(folder(&d)).unwrap().flatten().map(|e| e.metadata().unwrap().len()).collect();
        assert_eq!(sizes[0], sizes[1], "two small drafts are the same size on disk");
    }

    #[test]
    fn one_draft_for_each_name_and_each_new_entry_its_own() {
        let d = dir();
        keep(&d, &key(1), "abc", &json!({ "id": "abc", "type": 1, "name": "Mail v1" })).unwrap();
        keep(&d, &key(1), "abc", &json!({ "id": "abc", "type": 1, "name": "Mail v2" })).unwrap();
        keep(&d, &key(1), "new-one", &json!({ "type": 1, "name": "First new" })).unwrap();
        keep(&d, &key(1), "new-two", &json!({ "type": 1, "name": "Second new" })).unwrap();
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 3, "the second of abc replaced the first");
        assert!(back.iter().any(|b| b["name"] == "abc" && b["item"]["name"] == "Mail v2"));
        drop_one(&d, &key(1), "new-one");
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 2);
        assert!(back.iter().any(|b| b["item"]["name"] == "Second new"), "another new entry's draft stays");
        // of a shared folder: its 128 signs, a dash, and an id of up to 64, beside one's own of that id
        let there = format!("{}-{}", "f0".repeat(64), "a".repeat(64));
        keep(&d, &key(1), &there, &json!({ "id": "abc", "type": 1, "name": "Theirs" })).unwrap();
        assert_eq!(read_all(&d, &key(1)).len(), 3);
        drop_one(&d, &key(1), &there);
        assert!(read_all(&d, &key(1)).iter().any(|b| b["name"] == "abc"));
        assert!(keep(&d, &key(1), "../abc", &json!({})).is_err() && keep(&d, &key(1), &"a".repeat(201), &json!({})).is_err());
    }

    #[test]
    fn another_key_opens_nothing_and_leaves_the_file() {
        let d = dir();
        keep(&d, &key(1), "x", &json!({ "type": 1, "name": "x" })).unwrap();
        assert!(read_all(&d, &key(2)).is_empty());
        assert_eq!(read_all(&d, &key(1)).len(), 1, "it is still there for its own key");
    }

    #[test]
    fn after_thirty_days_it_is_gone() {
        let d = dir();
        keep(&d, &key(1), "old", &json!({ "type": 1, "name": "old" })).unwrap();
        // made old: sealed again with an old time
        let mut text = json!({ "name": "old", "at": now_ms() - 31 * DAY_MS, "item": { "type": 1 } }).to_string();
        text.push(' ');
        let path = file_of(&d, &key(1), "old");
        std::fs::write(&path, seal_key(&key(1)).encrypt_text(&text)).unwrap();
        assert!(read_all(&d, &key(1)).is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn a_stop_in_the_middle_of_a_write_loses_nothing_that_was_whole() {
        let d = dir();
        keep(&d, &key(1), "whole", &json!({ "type": 1, "name": "whole" })).unwrap();
        // the app was stopped while the next was being written: a half file beside, and one cut short in place
        std::fs::write(folder(&d).join("0123.tmp"), b"2.abc|de").unwrap();
        std::fs::write(folder(&d).join("cut"), b"2.abc|de").unwrap();
        let back = read_all(&d, &key(1));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0]["item"]["name"], "whole");
        assert!(!folder(&d).join("0123.tmp").exists() && !folder(&d).join("cut").exists(), "what is cut short is removed");
    }

    #[test]
    fn keys_and_odd_names_are_refused_and_drop_all_clears() {
        let d = dir();
        assert!(keep(&d, &key(1), "k", &json!({ "key": "k" })).is_err());
        assert!(keep(&d, &key(1), "../../x", &json!({ "type": 1 })).is_err());
        assert!(keep(&d, &key(1), "", &json!({ "type": 1 })).is_err());
        keep(&d, &key(1), "a", &json!({ "type": 1, "name": "a" })).unwrap();
        drop_all(&d);
        assert!(read_all(&d, &key(1)).is_empty());
    }
}
