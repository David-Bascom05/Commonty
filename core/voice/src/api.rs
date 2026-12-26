//! What the app's window may ask of Dictation (docs/design/dictation.md, The
//! app): settings, the vocabulary, history, the library of meetings and
//! notes. Every call is a JSON action over the member's own sealed files,
//! through `Files`, so the same code runs in the app and in the tests. The
//! window is not trusted: ids, sizes and values are checked here.
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::history::{self, Record};
use crate::library::{Entry, Kind, Library, Sort};
use crate::settings::{Account, DIR, Device};
use crate::vocab::Vocabulary;

pub trait Files {
    fn get(&self, path: &str) -> Option<Vec<u8>>;
    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    fn remove(&self, path: &str) -> Result<(), String>;
    /// every file whose path starts with `prefix`
    fn list(&self, prefix: &str) -> Vec<String>;
}

pub const LIBRARY: &str = ".commonty/dictation/library/";
pub const HISTORY: &str = ".commonty/dictation/history/";
const MOST_TEXT: usize = 2 * 1024 * 1024;
const MOST_TITLE: usize = 200;
const MOST_VOCAB: usize = 5000;

pub struct Api<'a> {
    pub files: &'a dyn Files,
    pub now: u64,
    /// this device, as a short hex name, for its own settings file
    pub device: &'a str,
    pub phone: bool,
    pub mac: bool,
}

fn id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// "/" separated names without dots-only parts, no backslashes or controls
fn folder_ok(f: &str) -> bool {
    f.len() <= 200 && f.split('/').all(|p| !(p == "." || p == "..") && !p.contains('\\') && !p.chars().any(char::is_control))
}

fn read<T: DeserializeOwned>(files: &dyn Files, path: &str) -> Option<T> {
    serde_json::from_slice(&files.get(path)?).ok()
}

impl Api<'_> {
    fn account(&self) -> Account {
        read(self.files, &format!("{DIR}/account")).unwrap_or_default()
    }

    fn device_settings(&self) -> Device {
        read(self.files, &format!("{DIR}/device-{}", self.device)).unwrap_or_else(|| Device::defaults(self.phone, self.mac))
    }

    fn vocabulary(&self) -> Vocabulary {
        read(self.files, &format!("{DIR}/vocabulary")).unwrap_or_default()
    }

    fn library(&self) -> Library {
        let mut l = Library::new();
        for p in self.files.list(LIBRARY) {
            if let Some(e) = read::<Entry>(self.files, &p) {
                // a file's name is its id; a mismatch is not ours
                if p.strip_prefix(LIBRARY).and_then(|n| n.strip_suffix(".json")) == Some(e.id.as_str()) {
                    l.put(e);
                }
            }
        }
        l
    }

    fn history(&self) -> Vec<Record> {
        self.files.list(HISTORY).iter().filter_map(|p| read::<Record>(self.files, p)).collect()
    }

    fn put<T: serde::Serialize>(&self, path: &str, v: &T) -> Result<(), String> {
        self.files.put(path, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    /// What a recording runs with: the account's settings, this device's, the vocabulary.
    pub fn current(&self) -> (Account, Device, Vocabulary) {
        (self.account(), self.device_settings(), self.vocabulary())
    }

    /// Keeps a finished dictation in history (the account's keeping time decides before this is called).
    pub fn keep_dictation(&self, r: &Record) -> Result<(), String> {
        if !id_ok(&r.id) {
            return Err("not a dictation id".into());
        }
        self.put(&r.path(), r)
    }

    /// Saves a finished meeting as an entry of the library: its notes document.
    pub fn keep_meeting(&self, m: &crate::meeting::Meeting) -> Result<Entry, String> {
        if !id_ok(&m.id) {
            return Err("not a meeting id".into());
        }
        let e = Entry { id: m.id.clone(), kind: Kind::Meeting, folder: String::new(), title: m.title.chars().take(MOST_TITLE).collect(), text: m.document(), created: self.now, edited: self.now };
        self.put(&format!("{LIBRARY}{}.json", e.id), &e)?;
        Ok(e)
    }

    pub fn run(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("state") => Ok(json!({
                "account": self.account(),
                "device": self.device_settings(),
                "vocabulary": self.vocabulary(),
                "counts": { "history": self.history().len(), "library": self.library().len() },
            })),
            Some("setAccount") => {
                let mut a: Account = serde_json::from_value(action["account"].clone()).map_err(|_| "those settings")?;
                if a.modes.len() > 500 || a.modes.iter().any(|m| m.app.len() > 100 || m.app.chars().any(char::is_control)) {
                    return Err("too many apps, or a name that is not one".into());
                }
                a.edited = self.now;
                self.put(&format!("{DIR}/account"), &a)?;
                // a shorter keeping time takes effect now
                self.expire(&a);
                Ok(json!({ "account": a }))
            }
            Some("setDevice") => {
                let d: Device = serde_json::from_value(action["device"].clone()).map_err(|_| "those settings")?;
                if d.languages.len() > 8 || d.languages.iter().any(|l| l.len() > 8 || !l.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')) {
                    return Err("not language codes".into());
                }
                if d.microphone.as_ref().is_some_and(|m| m.len() > 200 || m.chars().any(char::is_control)) {
                    return Err("not a microphone".into());
                }
                if d.hotkey.len() > 60 || d.command_hotkey.len() > 60 || d.hotkey.chars().any(char::is_control) || d.command_hotkey.chars().any(char::is_control) {
                    return Err("not a shortcut".into());
                }
                self.put(&format!("{DIR}/device-{}", self.device), &d)?;
                Ok(json!({ "device": d }))
            }
            Some("setVocabulary") => {
                let v: Vocabulary = serde_json::from_value(action["vocabulary"].clone()).map_err(|_| "that vocabulary")?;
                if v.words.len() + v.corrections.len() > MOST_VOCAB {
                    return Err("too many words".into());
                }
                // the later edit of each entry wins, so two devices keep both
                let merged = self.vocabulary().merge(&v);
                self.put(&format!("{DIR}/vocabulary"), &merged)?;
                Ok(json!({ "vocabulary": merged }))
            }
            Some("history") => {
                let all = self.history();
                let q = action["query"].as_str().unwrap_or("");
                let mut rows: Vec<&Record> = if q.is_empty() { all.iter().collect() } else { history::search(&all, q) };
                rows.sort_by_key(|r| std::cmp::Reverse(r.at));
                rows.truncate(action["limit"].as_u64().unwrap_or(200).min(1000) as usize);
                Ok(json!({ "records": rows }))
            }
            Some("deleteHistory") => {
                let id = action["id"].as_str().filter(|i| id_ok(i)).ok_or("which dictation")?;
                for p in self.files.list(HISTORY).into_iter().filter(|p| p.ends_with(&format!("/{id}.json"))) {
                    self.files.remove(&p)?;
                }
                Ok(json!({ "ok": true }))
            }
            Some("clearHistory") => {
                for p in self.files.list(HISTORY) {
                    self.files.remove(&p)?;
                }
                Ok(json!({ "ok": true }))
            }
            Some("library") => {
                let lib = self.library();
                let sort = match action["sort"].as_str() {
                    Some("oldest") => Sort::Oldest,
                    Some("title") => Sort::Title,
                    Some("edited") => Sort::Edited,
                    _ => Sort::Newest,
                };
                let kinds: Vec<Kind> = action["kinds"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|k| serde_json::from_value(k.clone()).ok()).collect())
                    .unwrap_or_default();
                let q = action["query"].as_str().unwrap_or("").trim();
                if !q.is_empty() {
                    let hits = lib.search(q, &kinds, sort);
                    return Ok(json!({ "entries": hits, "folders": [] }));
                }
                let folder = action["folder"].as_str().unwrap_or("");
                if !folder_ok(folder) {
                    return Err("not a folder".into());
                }
                let entries: Vec<&Entry> = lib.list(folder, sort).into_iter().filter(|e| kinds.is_empty() || kinds.contains(&e.kind)).collect();
                Ok(json!({ "entries": entries, "folders": lib.folders(folder) }))
            }
            Some("put") => {
                let mut e: Entry = serde_json::from_value(action["entry"].clone()).map_err(|_| "that entry")?;
                if !id_ok(&e.id) || !folder_ok(&e.folder) || e.title.chars().count() > MOST_TITLE || e.text.len() > MOST_TEXT {
                    return Err("that entry is not allowed".into());
                }
                let before = self.library().get(&e.id).cloned();
                e.created = before.as_ref().map_or(self.now, |b| b.created);
                e.edited = self.now;
                if let Some(b) = &before {
                    // what an entry is does not change
                    e.kind = b.kind;
                }
                self.put(&format!("{LIBRARY}{}.json", e.id), &e)?;
                Ok(json!({ "entry": e }))
            }
            Some("remove") => {
                let id = action["id"].as_str().filter(|i| id_ok(i)).ok_or("which entry")?;
                self.files.remove(&format!("{LIBRARY}{id}.json"))?;
                Ok(json!({ "ok": true }))
            }
            _ => Err("not something Dictation does".into()),
        }
    }

    fn expire(&self, a: &Account) {
        for r in self.history() {
            if r.expired(self.now, a.history) {
                let _ = self.files.remove(&r.path());
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::pipeline::Mode;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Mem(pub Mutex<BTreeMap<String, Vec<u8>>>);

    impl Files for Mem {
        fn get(&self, p: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(p).cloned()
        }
        fn put(&self, p: &str, b: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().insert(p.into(), b.to_vec());
            Ok(())
        }
        fn remove(&self, p: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(p);
            Ok(())
        }
        fn list(&self, prefix: &str) -> Vec<String> {
            self.0.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
        }
    }

    fn api(m: &Mem, now: u64) -> Api<'_> {
        Api { files: m, now, device: "ab12", phone: false, mac: false }
    }

    fn entry(id: &str, kind: &str, folder: &str, title: &str, text: &str) -> Value {
        json!({ "do": "put", "entry": { "id": id, "kind": kind, "folder": folder, "title": title, "text": text, "created": 1, "edited": 1 } })
    }

    #[test]
    fn settings_are_checked_and_kept_per_device() {
        let m = Mem::default();
        let a = api(&m, 100);
        let s = a.run(&json!({ "do": "state" })).unwrap();
        assert_eq!(s["account"]["clean_up"], true);
        assert_eq!(s["device"]["hotkey"], "Ctrl+Alt+Space");
        let mut acct = s["account"].clone();
        acct["history"] = json!("week");
        let r = a.run(&json!({ "do": "setAccount", "account": acct })).unwrap();
        assert_eq!(r["account"]["edited"], 100);
        assert_eq!(a.run(&json!({ "do": "state" })).unwrap()["account"]["history"], "week");
        let mut dev = s["device"].clone();
        dev["languages"] = json!(["en", "zh"]);
        a.run(&json!({ "do": "setDevice", "device": dev.clone() })).unwrap();
        dev["languages"] = json!(["not a code!"]);
        assert!(a.run(&json!({ "do": "setDevice", "device": dev.clone() })).is_err());
        dev["languages"] = json!([]);
        dev["hotkey"] = json!("x\u{7}");
        assert!(a.run(&json!({ "do": "setDevice", "device": dev })).is_err());
        // another device has its own
        let other = Api { device: "cd34", ..api(&m, 100) };
        assert_eq!(other.run(&json!({ "do": "state" })).unwrap()["device"]["languages"], json!([]));
        assert!(a.run(&json!({ "do": "nonsense" })).is_err());
    }

    #[test]
    fn a_shorter_keeping_time_deletes_what_is_due_now() {
        let m = Mem::default();
        let old = Record { id: "old1".into(), text: "old".into(), raw: "old".into(), lang: None, mode: Mode::Clean, app: None, device: "d".into(), at: 1_000_000 };
        let new = Record { id: "new1".into(), at: 1_000_000 + 40 * 86_400, text: "new".into(), raw: "new".into(), ..old.clone() };
        for r in [&old, &new] {
            m.put(&r.path(), &serde_json::to_vec(r).unwrap()).unwrap();
        }
        let now = new.at + 100;
        let a = api(&m, now);
        assert_eq!(a.run(&json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().len(), 2);
        let mut acct = a.run(&json!({ "do": "state" })).unwrap()["account"].clone();
        acct["history"] = json!("month");
        a.run(&json!({ "do": "setAccount", "account": acct })).unwrap();
        let left = a.run(&json!({ "do": "history" })).unwrap();
        assert_eq!(left["records"].as_array().unwrap().len(), 1);
        assert_eq!(left["records"][0]["id"], "new1");
        assert_eq!(a.run(&json!({ "do": "history", "query": "NEW" })).unwrap()["records"].as_array().unwrap().len(), 1);
        a.run(&json!({ "do": "deleteHistory", "id": "new1" })).unwrap();
        assert!(a.run(&json!({ "do": "deleteHistory", "id": "../x" })).is_err());
        assert_eq!(a.run(&json!({ "do": "state" })).unwrap()["counts"]["history"], 0);
    }

    #[test]
    fn notes_and_meetings_are_kept_found_and_cannot_escape() {
        let m = Mem::default();
        let a = api(&m, 500);
        a.run(&entry("n1", "meeting", "Work/Standups", "Monday", "we ship friday")).unwrap();
        a.run(&entry("n2", "dictation", "", "Idea", "a calm dictation screen")).unwrap();
        let top = a.run(&json!({ "do": "library", "folder": "" })).unwrap();
        assert_eq!(top["folders"], json!(["Work"]));
        assert_eq!(top["entries"].as_array().unwrap().len(), 1);
        let hits = a.run(&json!({ "do": "library", "query": "ship", "kinds": ["meeting"] })).unwrap();
        assert_eq!(hits["entries"].as_array().unwrap().len(), 1);
        // an edit keeps its birth and its kind
        let b = api(&m, 900);
        let r = b.run(&entry("n1", "dictation", "Work", "Monday 2", "we ship thursday")).unwrap();
        assert_eq!((r["entry"]["created"].as_u64(), r["entry"]["edited"].as_u64(), r["entry"]["kind"].as_str()), (Some(500), Some(900), Some("meeting")));
        for bad in [entry("../n", "meeting", "", "t", "x"), entry("n3", "meeting", "../up", "t", "x"), entry("n3", "meeting", "a\\b", "t", "x"), entry("", "meeting", "", "t", "x")] {
            assert!(b.run(&bad).is_err(), "{bad}");
        }
        assert!(b.run(&entry("n3", "meeting", "", &"t".repeat(300), "x")).is_err());
        b.run(&json!({ "do": "remove", "id": "n2" })).unwrap();
        assert_eq!(b.run(&json!({ "do": "state" })).unwrap()["counts"]["library"], 1);
        assert!(b.run(&json!({ "do": "remove", "id": "a/b" })).is_err());
        // a file whose name is not its id is ignored
        m.put(".commonty/dictation/library/zzz.json", &serde_json::to_vec(&entry("other", "meeting", "", "t", "x")["entry"]).unwrap()).unwrap();
        assert_eq!(b.run(&json!({ "do": "state" })).unwrap()["counts"]["library"], 1);
    }

    #[test]
    fn finished_recordings_are_kept_where_the_screens_look() {
        let m = Mem::default();
        let a = api(&m, 40);
        let rec = Record { id: "d9".into(), text: "hello".into(), raw: "hello".into(), lang: None, mode: Mode::Raw, app: None, device: "x".into(), at: 40 };
        a.keep_dictation(&rec).unwrap();
        assert_eq!(a.run(&json!({ "do": "history" })).unwrap()["records"][0]["id"], "d9");
        assert!(a.keep_dictation(&Record { id: "../d".into(), ..rec }).is_err());
        let meet = crate::meeting::Meeting { id: "m9".into(), title: "Standup".into(), started: 1, lines: vec![], notes: vec![], summary: None };
        let e = a.keep_meeting(&meet).unwrap();
        assert!(e.text.starts_with("# Standup"));
        let listed = a.run(&json!({ "do": "library", "folder": "", "kinds": ["meeting"] })).unwrap();
        assert_eq!(listed["entries"][0]["id"], "m9");
        let (acct, dev, voc) = a.current();
        assert!(acct.clean_up && dev.hotkey == "Ctrl+Alt+Space" && voc.words.is_empty());
    }

    #[test]
    fn the_vocabulary_merges_instead_of_overwriting() {
        let m = Mem::default();
        let a = api(&m, 10);
        let v1 = json!({ "words": [{ "text": "Commonty", "edited": 1, "deleted": false }], "corrections": [] });
        a.run(&json!({ "do": "setVocabulary", "vocabulary": v1 })).unwrap();
        let v2 = json!({ "words": [{ "text": "Tauri", "edited": 2, "deleted": false }], "corrections": [] });
        let r = a.run(&json!({ "do": "setVocabulary", "vocabulary": v2 })).unwrap();
        assert_eq!(r["vocabulary"]["words"].as_array().unwrap().len(), 2);
    }
}
