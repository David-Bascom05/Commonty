//! What the app's window may ask of Dictation (docs/design/dictation.md, The
//! app): settings, the vocabulary, history, the library of meetings and
//! notes. Every call is a JSON action over the member's own sealed files,
//! through `Files`, so the same code runs in the app and in the tests. The
//! window is not trusted: ids, sizes and values are checked here.
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::history::{self, Record};
use crate::learn::LONGEST;
use crate::library::{Entry, Kind, Library, Sort};
use crate::history::Retention;
use crate::settings::{Account, DIR, Device, app_key};
use crate::vocab::{Correction, Vocabulary, norm};

pub trait Files {
    /// None: nothing is there. What is there and cannot be read now is an error, never "nothing"
    fn get(&self, path: &str) -> Result<Option<Vec<u8>>, String>;
    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    /// Puts `bytes` in the place of `was`: not where the file is gone or says something else by now, and then false
    fn replace(&self, path: &str, was: &[u8], bytes: &[u8]) -> Result<bool, String>;
    fn remove(&self, path: &str) -> Result<(), String>;
    /// every file whose path starts with `prefix`, as far as that can be said now
    fn list(&self, prefix: &str) -> Listed;
}

/// The names there are. Not `whole`: there may be more, whose names cannot be read now.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub names: Vec<String>,
    pub whole: bool,
}

pub const LIBRARY: &str = ".commonty/dictation/library/";
pub const HISTORY: &str = ".commonty/dictation/history/";
const MOST_TEXT: usize = 2 * 1024 * 1024;
const MOST_TITLE: usize = 200;
const MOST_VOCAB: usize = 5000;

pub struct Api<'a> {
    pub files: &'a dyn Files,
    pub now: u64,
    /// The time, where it is confirmed (not by this device's clock alone, which may be a year off). Only by this one is a
    /// dictation past its time: without it none is deleted or hidden for its age
    pub sure: Option<u64>,
    /// this device, as a short hex name, for its own settings file
    pub device: &'a str,
    pub mac: bool,
}

fn id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// "/" separated names without dots-only parts, no backslashes or controls
fn folder_ok(f: &str) -> bool {
    f.len() <= 200 && f.split('/').all(|p| !(p == "." || p == "..") && !p.contains('\\') && !p.chars().any(char::is_control))
}

// None: nothing there, or nothing that can be made sense of. An error: it cannot be read now
fn read<T: DeserializeOwned>(files: &dyn Files, path: &str) -> Result<Option<T>, String> {
    Ok(files.get(path)?.and_then(|b| serde_json::from_slice(&b).ok()))
}

// one of the settings: None only where there is none. One that says nothing that can be made sense of is there all the same:
// what a person refused in it is not forgotten, nor is it written over
fn chosen<T: DeserializeOwned>(files: &dyn Files, path: &str) -> Result<Option<T>, String> {
    match files.get(path)? {
        Some(b) => serde_json::from_slice(&b).map(Some).map_err(|_| UNCLEAR.into()),
        None if files.list(path).names.iter().any(|p| p == path) => Err(UNCLEAR.into()),
        // (a list that is not whole is no matter: `get` looks for this very name)
        None => Ok(None),
    }
}

/// Said when a deletion went through all it could name, and something may be left.
pub const LEFT: &str = "Some dictations can't be opened right now, so they may still be on this device";
/// How many of the last dictations selected words are compared with
const LAST: usize = 5;
pub const NOTHING_TO_LEARN: &str = "Nothing to learn: no word here sounds like another one in your last dictations";
const GONE: &str = "That dictation is not here any more";
const UNCLEAR: &str = "Dictation's settings are there and can't be read";

impl Api<'_> {
    fn account(&self) -> Result<Account, String> {
        Ok(chosen(self.files, &format!("{DIR}/account"))?.unwrap_or_default())
    }

    fn device_settings(&self) -> Result<Device, String> {
        Ok(chosen(self.files, &format!("{DIR}/device-{}", self.device))?.unwrap_or_else(|| Device::defaults(self.mac)))
    }

    fn vocabulary(&self) -> Result<Vocabulary, String> {
        Ok(chosen(self.files, &format!("{DIR}/vocabulary"))?.unwrap_or_default())
    }

    fn library(&self) -> Library {
        let mut l = Library::new();
        for p in self.files.list(LIBRARY).names {
            if let Ok(Some(e)) = read::<Entry>(self.files, &p) {
                // a file's name is its id; a mismatch is not ours
                if p.strip_prefix(LIBRARY).and_then(|n| n.strip_suffix(".json")) == Some(e.id.as_str()) {
                    l.put(e);
                }
            }
        }
        l
    }

    // what is due is not shown, also before `expire` has come to it
    fn history(&self) -> Vec<Record> {
        let keeping = self.keeping();
        self.files.list(HISTORY).names.iter().filter_map(|p| read::<Record>(self.files, p).ok().flatten()).filter(|r| keeping.is_none_or(|k| !self.over(r, k))).collect()
    }

    fn apps(&self, account: &Account) -> Vec<Value> {
        let mut names: Vec<String> = self.history().into_iter().filter_map(|r| r.app).chain(account.line_breaks.keys().chain(account.tones.keys()).cloned()).filter(|a| !crate::settings::is_terminal(a)).collect();
        // as the system wrote it last, before the key it is kept under
        names.sort_by_cached_key(|n| app_key(n));
        names.dedup_by_key(|n| app_key(n));
        names.iter().map(|n| json!({ "app": n, "key": app_key(n), "lines": account.takes_lines(Some(n)), "tone": account.tones.get(&app_key(n)) })).collect()
    }

    /// How long the account keeps dictations. None: its settings are there and cannot be read now, so nothing is deleted by them.
    fn keeping(&self) -> Option<Retention> {
        self.account().ok().map(|a| a.history)
    }

    fn put<T: serde::Serialize>(&self, path: &str, v: &T) -> Result<(), String> {
        self.files.put(path, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    /// What a recording runs with: the account's settings, this device's, the vocabulary. One that cannot be read now is an error:
    /// what a person never chose (an app that is never heard, a history that is off) is not put in its place
    pub fn current(&self) -> Result<(Account, Device, Vocabulary), String> {
        Ok((self.account()?, self.device_settings()?, self.vocabulary()?))
    }

    /// Keeps a finished dictation in history. False: the person keeps none, by now. An error: whether they do cannot be read now,
    /// and then nothing is kept
    pub fn keep_dictation(&self, r: &Record) -> Result<bool, String> {
        if !id_ok(&r.id) {
            return Err("not a dictation id".into());
        }
        match self.keeping() {
            None => return Err("Dictation's settings can't be read now".into()),
            Some(Retention::Off) => return Ok(false),
            Some(_) => {}
        }
        self.put(&r.path(), r)?;
        Ok(true)
    }

    /// The text of a dictation that was kept, tidied since. False: the person deleted it meanwhile, or keeps none any more, and
    /// it does not come back.
    pub fn keep_tidied(&self, was: &Record, text: String) -> Result<bool, String> {
        if self.keeping().is_none_or(|k| self.over(was, k)) {
            return Ok(false);
        }
        let bytes = |r: &Record| serde_json::to_vec(r).map_err(|e| e.to_string());
        self.files.replace(&was.path(), &bytes(was)?, &bytes(&Record { text, ..was.clone() })?)
    }

    /// Deletes the dictations the account's keeping time is over for: at an unlock, after one is kept, and once a day.
    /// False: some that may be due could not be looked at or deleted now, and the person is to hear of it
    #[must_use]
    pub fn expire(&self) -> bool {
        let Some(keep) = self.keeping() else { return false };
        // (nor is anything old before the time is confirmed: that is waited for, and nothing to tell of)
        if keep == Retention::Forever || (keep != Retention::Off && self.sure.is_none()) {
            return true;
        }
        self.remove_where(|path| match self.files.get(path)? {
            Some(b) => self.due(&b, keep),
            None => Ok(false),
        })
        .1
    }

    // whether none of it is kept any longer: history off, or past its time by a time that is sure
    fn over(&self, r: &Record, keep: Retention) -> bool {
        keep == Retention::Off || self.sure.is_some_and(|now| r.expired(now, keep))
    }

    // one whose words make no sense does not say when it was: an error, but where none is kept
    fn due(&self, bytes: &[u8], keep: Retention) -> Result<bool, String> {
        if keep == Retention::Off {
            return Ok(true);
        }
        serde_json::from_slice::<Record>(bytes).map(|r| self.over(&r, keep)).map_err(|e| e.to_string())
    }

    // deletes every dictation that can be named and is meant; how many, and whether that was all of them
    fn remove_where(&self, meant: impl Fn(&str) -> Result<bool, String>) -> (usize, bool) {
        let Listed { names, mut whole } = self.files.list(HISTORY);
        let mut gone = 0;
        for p in names {
            match meant(&p).and_then(|m| if m { self.files.remove(&p).map(|()| 1) } else { Ok(0) }) {
                Ok(n) => gone += n,
                Err(_) => whole = false,
            }
        }
        (gone, whole)
    }

    // puts this rule in the place of the one for the same words. It is the later one, also after a clock that ran ahead
    fn rule(&self, heard: &str, new: impl FnOnce(u64) -> Correction) -> Result<(), String> {
        let mut v = self.vocabulary()?;
        let was = v.corrections.iter().position(|c| norm(&c.heard) == norm(heard)).map(|i| v.corrections.remove(i));
        v.corrections.push(new(was.map_or(0, |c| c.edited + 1).max(self.now)));
        if v.words.len() + v.corrections.len() > MOST_VOCAB {
            return Err("too many words".into());
        }
        self.put(&format!("{DIR}/vocabulary"), &v)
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

    // where a dictation is kept, and as what
    fn kept(&self, id: &Value) -> Result<(String, Vec<u8>, Record), String> {
        let name = format!("/{}.json", id.as_str().filter(|i| id_ok(i)).ok_or("which dictation")?);
        let path = self.files.list(HISTORY).names.into_iter().find(|p| p.ends_with(&name)).ok_or(GONE)?;
        let bytes = self.files.get(&path)?.ok_or(GONE)?;
        let r: Record = serde_json::from_slice(&bytes).map_err(|_| GONE)?;
        if self.keeping().is_some_and(|k| self.over(&r, k)) {
            return Err(GONE.into());
        }
        Ok((path, bytes, r))
    }

    /// Whether something may be learnt from it: not where the person has Dictation stay out of the app it went into, also since. (Of a field
    /// that Android's keyboard is told is a password, or not to be learnt from, there is no record.)
    fn learns(&self, r: &Record) -> Result<bool, String> {
        Ok(self.account()?.mode_for(r.app.as_deref()).is_some())
    }

    pub fn run(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("state") => {
                let (account, device, vocabulary) = self.current()?;
                Ok(json!({
                    // the apps dictated into lately, and whether a line break goes into each; terminals never take one
                    "apps": self.apps(&account),
                    "account": account,
                    "device": device,
                    "vocabulary": vocabulary,
                    "counts": { "history": self.history().len(), "library": self.library().len() },
                }))
            }
            Some("setAccount") => {
                let mut a: Account = serde_json::from_value(action["account"].clone()).map_err(|_| "those settings")?;
                if a.modes.len() > 500 || a.modes.iter().any(|m| m.app.len() > 100 || m.app.chars().any(char::is_control)) {
                    return Err("too many apps, or a name that is not one".into());
                }
                if a.line_breaks.len() > 500 || a.line_breaks.keys().any(|n| n.len() > 100 || n.chars().any(char::is_control)) {
                    return Err("too many apps, or a name that is not one".into());
                }
                if a.tones.len() > 500 || a.tones.keys().any(|n| n.len() > 100 || n.chars().any(char::is_control)) {
                    return Err("too many apps, or a name that is not one".into());
                }
                a.tones = std::mem::take(&mut a.tones).into_iter().map(|(app, t)| (app_key(&app), t)).collect();
                a.join_line_breaks();
                a.edited = self.now;
                // the page may show what is not theirs while the real ones cannot be read: those are not written over
                self.account()?;
                self.put(&format!("{DIR}/account"), &a)?;
                // a shorter keeping time takes effect now
                if !self.expire() {
                    return Err(format!("The setting is saved. {LEFT}"));
                }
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
                self.device_settings()?;
                self.put(&format!("{DIR}/device-{}", self.device), &d)?;
                Ok(json!({ "device": d }))
            }
            Some("setVocabulary") => {
                let v: Vocabulary = serde_json::from_value(action["vocabulary"].clone()).map_err(|_| "that vocabulary")?;
                if v.words.len() + v.corrections.len() > MOST_VOCAB {
                    return Err("too many words".into());
                }
                // the later edit of each entry wins, so two devices keep both
                let merged = self.vocabulary()?.merge(&v);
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
            // the person put a dictation right: its new text, and what to ask them to learn from it. Nothing is learnt here
            Some("correct") => {
                let text = action["text"].as_str().map(str::trim).filter(|t| !t.is_empty() && t.len() <= MOST_TEXT).ok_or("A dictation needs some words")?;
                let (path, bytes, was) = self.kept(&action["id"])?;
                let r = Record { text: text.into(), ..was.clone() };
                if !self.files.replace(&path, &bytes, &serde_json::to_vec(&r).map_err(|e| e.to_string())?)? {
                    return Err("That dictation was changed or deleted meanwhile, so your text is not saved".into());
                }
                // the text is saved whatever comes of the question
                let ask = match self.learns(&was) {
                    Ok(true) => self.vocabulary().map(|v| v.to_ask(&was.text, text)).unwrap_or_default(),
                    _ => vec![],
                };
                Ok(json!({ "record": r, "ask": ask }))
            }
            // words selected in another app, put right there: what to ask of them, by the last dictations of this device. `say`: what was
            // said of them, where it may be something else that is to be done
            Some("learnFrom") => {
                if action["say"].as_str().is_some_and(|s| !crate::rewrite::learns(s)) {
                    return Ok(json!({ "other": true }));
                }
                let text = crate::select::text(action["text"].as_str().unwrap_or("").into()).map_err(|e| e.to_string())?;
                let mut last = self.history();
                last.retain(|r| r.device == self.device);
                last.sort_by_key(|r| std::cmp::Reverse(r.at));
                last.truncate(LAST);
                if last.is_empty() {
                    return Ok(json!({ "ask": [], "why": "There is nothing to compare it with: no dictation from this device is in your history" }));
                }
                let vocab = self.vocabulary()?;
                for r in last {
                    let ask = if self.learns(&r)? { vocab.to_ask_of(&r.text, &text) } else { vec![] };
                    if !ask.is_empty() {
                        return Ok(json!({ "id": r.id, "ask": ask }));
                    }
                }
                Ok(json!({ "ask": [], "why": NOTHING_TO_LEARN }))
            }
            // their yes
            Some("learn") => {
                let word = |k: &str| action[k].as_str().map(str::trim).filter(|t| !t.is_empty() && t.chars().count() <= LONGEST && !t.chars().any(char::is_control)).ok_or("which words");
                let (heard, written) = (word("heard")?, word("written")?);
                if !self.learns(&self.kept(&action["id"])?.2)? {
                    return Err("Dictation is off in that app, so nothing is learnt from it".into());
                }
                self.rule(heard, |edited| Correction { heard: heard.into(), written: written.into(), edited, deleted: false, learnt: true })?;
                Ok(json!({ "ok": true }))
            }
            Some("unlearn") => {
                let heard = action["heard"].as_str().ok_or("which words")?;
                let was = self.vocabulary()?.corrections.into_iter().find(|c| norm(&c.heard) == norm(heard)).ok_or("which words")?;
                self.rule(heard, |edited| Correction { edited, deleted: true, ..was })?;
                Ok(json!({ "ok": true }))
            }
            Some("deleteHistory") => {
                let id = action["id"].as_str().filter(|i| id_ok(i)).ok_or("which dictation")?;
                let name = format!("/{id}.json");
                let (gone, whole) = self.remove_where(|p| Ok(p.ends_with(&name)));
                // it has one name: once that is gone, what else cannot be read is no matter
                if gone == 0 && !whole {
                    return Err("That dictation can't be opened right now, so it is still on this device".into());
                }
                Ok(json!({ "ok": true }))
            }
            Some("clearHistory") => {
                if !self.remove_where(|_| Ok(true)).1 {
                    return Err(LEFT.into());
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
                let path = format!("{LIBRARY}{}.json", e.id);
                let before = read::<Entry>(self.files, &path)?;
                e.created = before.as_ref().map_or(self.now, |b| b.created);
                e.edited = self.now;
                if let Some(b) = &before {
                    // what an entry is does not change
                    e.kind = b.kind;
                }
                self.put(&path, &e)?;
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

}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::pipeline::Mode;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Mem(pub Mutex<BTreeMap<String, Vec<u8>>>, pub Mutex<Vec<String>>);

    impl Files for Mem {
        fn get(&self, p: &str) -> Result<Option<Vec<u8>>, String> {
            // these cannot be read now
            if self.1.lock().unwrap().iter().any(|x| x == p) {
                return Err("busy".into());
            }
            Ok(self.0.lock().unwrap().get(p).cloned())
        }
        fn put(&self, p: &str, b: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().insert(p.into(), b.to_vec());
            Ok(())
        }
        fn replace(&self, p: &str, was: &[u8], b: &[u8]) -> Result<bool, String> {
            let mut all = self.0.lock().unwrap();
            let same = all.get(p).is_some_and(|x| x == was);
            if same {
                all.insert(p.into(), b.to_vec());
            }
            Ok(same)
        }
        fn remove(&self, p: &str) -> Result<(), String> {
            self.get(p)?;
            self.0.lock().unwrap().remove(p);
            Ok(())
        }
        fn list(&self, prefix: &str) -> Listed {
            // one with no name to it: it is there, and does not open
            let whole = !self.1.lock().unwrap().iter().any(String::is_empty);
            Listed { names: self.0.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).cloned().collect(), whole }
        }
    }

    fn api(m: &Mem, now: u64) -> Api<'_> {
        Api { files: m, now, sure: Some(now), device: "ab12", mac: false }
    }

    fn entry(id: &str, kind: &str, folder: &str, title: &str, text: &str) -> Value {
        json!({ "do": "put", "entry": { "id": id, "kind": kind, "folder": folder, "title": title, "text": text, "created": 1, "edited": 1 } })
    }

    // Damaged, or listed and not found: a "never in this app" in it still holds
    #[test]
    fn settings_that_make_no_sense_are_not_taken_for_none_and_not_written_over() {
        struct Shows(Mem);
        impl Files for Shows {
            fn get(&self, _: &str) -> Result<Option<Vec<u8>>, String> { Ok(None) }
            fn put(&self, p: &str, b: &[u8]) -> Result<(), String> { self.0.put(p, b) }
            fn replace(&self, p: &str, was: &[u8], b: &[u8]) -> Result<bool, String> { self.0.replace(p, was, b) }
            fn remove(&self, p: &str) -> Result<(), String> { self.0.remove(p) }
            fn list(&self, p: &str) -> super::Listed { self.0.list(p) }
        }
        let none = Mem::default();
        let s = api(&none, 100).run(&json!({ "do": "state" })).unwrap();
        let sets = [
            ("account", json!({ "do": "setAccount", "account": s["account"] })),
            ("device-ab12", json!({ "do": "setDevice", "device": s["device"] })),
            ("vocabulary", json!({ "do": "setVocabulary", "vocabulary": s["vocabulary"] })),
        ];
        for (name, set) in sets {
            let m = Mem::default();
            m.put(&format!("{DIR}/{name}"), b"{ torn").unwrap();
            let was = m.0.lock().unwrap().clone();
            assert!(api(&m, 100).current().is_err() && api(&m, 100).run(&set).is_err(), "{name}");
            assert_eq!(*m.0.lock().unwrap(), was, "{name}");
            let l = Shows(m);
            let a = Api { files: &l, now: 100, sure: None, device: "ab12", mac: false };
            assert!(a.current().is_err() && a.run(&set).is_err(), "{name}");
            assert_eq!(*l.0.0.lock().unwrap(), was, "{name}");
        }
    }

    #[test]
    fn what_cannot_be_read_now_is_not_taken_for_nothing_and_is_not_written_over() {
        let m = Mem::default();
        let a = api(&m, 100);
        let s = a.run(&json!({ "do": "state" })).unwrap();
        let mut acct = s["account"].clone();
        acct["history"] = json!("off");
        a.run(&json!({ "do": "setAccount", "account": acct })).unwrap();
        a.run(&json!({ "do": "setDevice", "device": s["device"] })).unwrap();
        let words = json!({ "words": [{ "text": "Siobhan", "edited": 1, "deleted": false }], "corrections": [] });
        a.run(&json!({ "do": "setVocabulary", "vocabulary": words })).unwrap();
        a.run(&entry("n1", "dictation", "", "t", "x")).unwrap();
        let before = m.0.lock().unwrap().clone();
        *m.1.lock().unwrap() = before.keys().cloned().collect();
        let r = Record { id: "r1".into(), text: "hello".into(), raw: "hello".into(), lang: None, mode: Mode::Raw, app: None, device: "ab12".into(), at: 100 };
        assert!(a.current().is_err() && a.run(&json!({ "do": "state" })).is_err());
        assert!(a.keep_dictation(&r).is_err(), "the person may keep none");
        for act in [json!({ "do": "setAccount", "account": s["account"] }), json!({ "do": "setDevice", "device": s["device"] }), json!({ "do": "setVocabulary", "vocabulary": { "words": [], "corrections": [] } }), entry("n1", "dictation", "", "t", "y")] {
            assert!(a.run(&act).is_err(), "{act}");
        }
        assert!(!a.expire());
        assert_eq!(*m.0.lock().unwrap(), before, "nothing written, nothing deleted");
        m.1.lock().unwrap().clear();
        assert!(!a.keep_dictation(&r).unwrap());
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
    fn a_correction_teaches_only_after_a_yes_and_what_is_taken_away_stays_away() {
        let m = Mem::default();
        let a = api(&m, 100);
        let said = |id: &str, app: Option<&str>| {
            let text = "Send it to common tea.".to_string();
            a.keep_dictation(&Record { raw: text.clone(), text, app: app.map(String::from), ..record(id, 90) }).unwrap();
        };
        let right = |id: &str| a.run(&json!({ "do": "correct", "id": id, "text": "Send it to Commonty.\n" }));
        let write = || a.current().unwrap().2.apply("I use common tea.");
        said("d1", Some("Firefox"));
        let r = right("d1").unwrap();
        assert_eq!(r["ask"], json!([{ "heard": "common tea", "written": "Commonty", "everyday": false }]));
        let kept = a.run(&json!({ "do": "history" })).unwrap()["records"][0].clone();
        assert_eq!((kept["text"].as_str(), kept["raw"].as_str()), (Some("Send it to Commonty."), Some("Send it to common tea.")));
        assert_eq!(write(), "I use common tea.", "no yes yet");
        assert!(m.list(DIR).names.is_empty(), "and nothing is written of it");

        let yes = json!({ "do": "learn", "id": "d1", "heard": "common tea", "written": "Commonty" });
        a.run(&yes).unwrap();
        assert_eq!(write(), "I use Commonty.");
        // the pair and the time, and no more
        assert_eq!(a.run(&json!({ "do": "state" })).unwrap()["vocabulary"], json!({ "words": [], "corrections": [{ "heard": "common tea", "written": "Commonty", "edited": 100, "deleted": false, "learnt": true }] }));

        // taken away in the same second: gone here, also after another device's older copy came, and not asked about again
        let older = a.current().unwrap().2;
        a.run(&json!({ "do": "unlearn", "heard": "Common tea" })).unwrap();
        a.run(&json!({ "do": "setVocabulary", "vocabulary": older })).unwrap();
        assert_eq!(write(), "I use common tea.");
        said("d2", None);
        assert_eq!(right("d2").unwrap()["ask"], json!([]));

        // words put right in another app
        let from = |text: &str, say: Option<&str>| a.run(&json!({ "do": "learnFrom", "text": text, "say": say })).unwrap();
        a.keep_dictation(&Record { text: "Ask cooper netties.".into(), device: a.device.into(), ..record("d3", 95) }).unwrap();
        a.keep_dictation(&Record { text: "Nothing of it.".into(), device: a.device.into(), ..record("d4", 96) }).unwrap();
        let ask = json!([{ "heard": "cooper netties", "written": "Kubernetes", "everyday": false }]);
        for say in [None, Some("Learn this.")] {
            assert_eq!(from("Kubernetes", say), json!({ "id": "d3", "ask": ask }), "not the last, but one of the last");
        }
        assert_eq!(from("Kubernetes", Some("Make it shorter")), json!({ "other": true }));
        assert_eq!(from("Copenhagen", None)["why"], NOTHING_TO_LEARN);
        assert!(a.current().unwrap().2.live_corrections().next().is_none(), "nothing is learnt by asking");
        // the person has Dictation stay out of the app it went into, also since; and another device's dictations are not looked at
        a.keep_dictation(&Record { text: "Ask joanna.".into(), app: Some("1Password".into()), device: a.device.into(), ..record("d5", 97) }).unwrap();
        a.keep_dictation(&Record { text: "Ask joanna.".into(), device: "cd34".into(), ..record("d6", 98) }).unwrap();
        assert_eq!(from("Joanna", None)["ask"], json!([]));

        for wrong in [json!({ "do": "learnFrom", "text": " " }), json!({ "do": "correct", "id": "d1", "text": " " }), json!({ "do": "correct", "id": "none", "text": "x" }), json!({ "do": "correct", "id": "../x", "text": "x" }),
            json!({ "do": "learn", "id": "d1", "heard": "a\nb", "written": "c" }), json!({ "do": "learn", "id": "none", "heard": "a", "written": "c" }), json!({ "do": "unlearn", "heard": "x" })] {
            assert!(a.run(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn nothing_is_learnt_from_an_app_the_person_refused() {
        let m = Mem::default();
        let a = api(&m, 100);
        let said = |id: &str| a.keep_dictation(&Record { text: "Send it to common tea.".into(), app: Some("Diary".into()), ..record(id, 90) }).unwrap();
        said("d1");
        said("d2");
        let right = |id: &str| a.run(&json!({ "do": "correct", "id": id, "text": "Send it to Commonty." })).unwrap()["ask"].as_array().unwrap().len();
        assert_eq!(right("d1"), 1);
        // refused since
        let mut acct = a.run(&json!({ "do": "state" })).unwrap()["account"].clone();
        acct["modes"].as_array_mut().unwrap().push(json!({ "app": "Diary", "mode": "clean", "never": true }));
        a.run(&json!({ "do": "setAccount", "account": acct })).unwrap();
        assert_eq!(right("d2"), 0);
        assert_eq!(a.run(&json!({ "do": "history", "query": "Commonty" })).unwrap()["records"].as_array().unwrap().len(), 2, "the text is saved all the same");
        assert!(a.run(&json!({ "do": "learn", "id": "d1", "heard": "common tea", "written": "Commonty" })).is_err());
        assert_eq!(a.current().unwrap().2, Vocabulary::default());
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
        // kept for ever until now
        m.put(&format!("{DIR}/account"), br#"{"history":"forever"}"#).unwrap();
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

    fn record(id: &str, at: u64) -> Record {
        Record { id: id.into(), text: id.into(), raw: id.into(), lang: None, mode: Mode::Clean, app: None, device: "d".into(), at }
    }

    #[test]
    fn what_is_due_is_not_shown_and_goes_by_itself() {
        let m = Mem::default();
        let day = 86_400;
        m.put(&format!("{DIR}/account"), br#"{"history":"day"}"#).unwrap();
        api(&m, 1_000_000).keep_dictation(&record("r1", 1_000_000)).unwrap();
        let shown = |a: &Api| (a.run(&json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().len(), a.run(&json!({ "do": "state" })).unwrap()["counts"]["history"].clone());
        assert_eq!(shown(&api(&m, 1_000_000 + day - 1)), (1, json!(1)));
        let later = api(&m, 1_000_000 + day);
        assert_eq!(shown(&later), (0, json!(0)), "not shown though it is still there");
        assert_eq!(m.list(HISTORY).names.len(), 1);
        assert!(later.expire());
        assert!(m.list(HISTORY).names.is_empty());
        // settings that cannot be read delete nothing
        later.keep_dictation(&record("r2", 1)).unwrap();
        m.put(&format!("{DIR}/account"), b"not settings").unwrap();
        assert!(!later.expire());
        assert_eq!(m.list(HISTORY).names.len(), 1);
    }

    // The same dictations under a clock that is a year behind, a year ahead, right but not confirmed, and right
    #[test]
    fn without_a_confirmed_time_nothing_is_old_whatever_the_clock_says() {
        let (day, now) = (86_400, 1_800_000_000);
        for (clock, sure) in [(now - 365 * day, None), (now + 365 * day, None), (now, None), (now, Some(now))] {
            let m = Mem::default();
            for (id, at) in [("old", now - 40 * day), ("new", now - day), ("ahead", now + 365 * day)] {
                m.put(&record(id, at).path(), &serde_json::to_vec(&record(id, at)).unwrap()).unwrap();
            }
            m.put(&record("torn", now).path(), b"{ torn").unwrap();
            let a = Api { sure, ..api(&m, clock) };
            let shown = || a.run(&json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().len();
            let all = sure.is_none();
            assert_eq!(shown(), if all { 3 } else { 2 }, "{clock} {sure:?}");
            assert_eq!(a.expire(), all, "waiting for the time is nothing to tell of: {clock} {sure:?}");
            // chosen anew: the same rule
            let mut set = a.run(&json!({ "do": "state" })).unwrap()["account"].clone();
            set["history"] = json!("month");
            assert_eq!(a.run(&json!({ "do": "setAccount", "account": set })).is_ok(), all);
            assert_eq!((m.list(HISTORY).names.len(), shown()), if all { (4, 3) } else { (3, 2) }, "{clock} {sure:?}");
            // none kept, or all cleared, needs no clock
            set["history"] = json!("off");
            a.run(&json!({ "do": "setAccount", "account": set })).unwrap();
            assert!(m.list(HISTORY).names.is_empty(), "{clock} {sure:?}");
        }
    }

    // One save does not open: all the others go all the same, and the person hears of it
    #[test]
    fn a_deletion_goes_through_all_it_can_name_and_says_when_that_was_not_all() {
        let day = 86_400;
        let kept = |unread: &str| {
            let m = Mem::default();
            m.put(&format!("{DIR}/account"), br#"{"history":"day"}"#).unwrap();
            for id in ["r1", "r2", "r3"] {
                api(&m, day).keep_dictation(&record(id, day)).unwrap();
            }
            m.1.lock().unwrap().push(unread.into());
            m
        };
        // one with no name that can be read, and one that is named and does not open
        let r2 = record("r2", day).path();
        for (unread, left) in [("", vec![]), (r2.as_str(), vec![r2.clone()])] {
            let m = kept(unread);
            assert!(!api(&m, 3 * day).expire(), "{unread}");
            assert_eq!(m.list(HISTORY).names, left);
            let m = kept(unread);
            assert_eq!(api(&m, day).run(&json!({ "do": "clearHistory" })), Err(LEFT.to_string()), "{unread}");
            assert_eq!(m.list(HISTORY).names, left);
            let m = kept(unread);
            let set = json!({ "do": "setAccount", "account": api(&m, 3 * day).account().unwrap() });
            assert!(api(&m, 3 * day).run(&set).unwrap_err().contains(LEFT));
            assert_eq!(m.list(HISTORY).names, left);
            // one alone: deleted, or said not to be
            let m = kept(unread);
            let one = |id: &str| api(&m, day).run(&json!({ "do": "deleteHistory", "id": id }));
            assert!(one("r1").is_ok() && one("r9").is_err() == unread.is_empty() && one("r2").is_err() != unread.is_empty() && m.list(HISTORY).names.len() == if unread.is_empty() { 1 } else { 2 });
        }
    }

    #[test]
    fn a_dictation_that_makes_no_sense_is_told_of_and_goes_where_none_is_kept() {
        let day = 86_400;
        let m = Mem::default();
        let torn = record("r2", day).path();
        api(&m, day).keep_dictation(&record("r1", day)).unwrap();
        m.put(&torn, b"{ torn").unwrap();
        for (keeps, left) in [("day", vec![torn.clone()]), ("off", vec![])] {
            m.put(&format!("{DIR}/account"), format!(r#"{{"history":"{keeps}"}}"#).as_bytes()).unwrap();
            assert_eq!(api(&m, 3 * day).expire(), left.is_empty(), "{keeps}");
            assert_eq!(m.list(HISTORY).names, left, "{keeps}");
        }
    }

    #[test]
    fn the_apps_dictated_into_are_offered_a_line_break_but_no_terminal() {
        let m = Mem::default();
        let a = api(&m, 1_000_000);
        for (id, app) in [("r1", "Slack"), ("r2", "Gnome-terminal"), ("r3", "thunderbird"), ("r4", "slack")] {
            a.keep_dictation(&Record { app: Some(app.into()), ..record(id, 1_000_000) }).unwrap();
        }
        let state = || a.run(&json!({ "do": "state" })).unwrap();
        assert_eq!(state()["apps"], json!([{ "app": "Slack", "key": "slack", "lines": false, "tone": null }, { "app": "thunderbird", "key": "thunderbird", "lines": true, "tone": null }]));
        let mut account = state()["account"].clone();
        account["line_breaks"]["slack"] = json!(true);
        a.run(&json!({ "do": "setAccount", "account": account.clone() })).unwrap();
        assert_eq!(state()["apps"][0], json!({ "app": "Slack", "key": "slack", "lines": true, "tone": null }));
        // taken back under another spelling: refused, and kept once
        account["line_breaks"]["SLACK"] = json!(false);
        a.run(&json!({ "do": "setAccount", "account": account.clone() })).unwrap();
        assert_eq!((&state()["apps"][0]["lines"], &state()["account"]["line_breaks"]), (&json!(false), &json!({ "slack": false })));
        // a tone of its own, and back to that of all others
        account["tones"]["Slack"] = json!("small");
        a.run(&json!({ "do": "setAccount", "account": account.clone() })).unwrap();
        assert_eq!((&state()["apps"][0]["tone"], &state()["account"]["tones"]), (&json!("small"), &json!({ "slack": "small" })));
        account["tones"] = json!({});
        a.run(&json!({ "do": "setAccount", "account": account.clone() })).unwrap();
        assert_eq!(state()["apps"][0]["tone"], json!(null));
        let mut bad = account.clone();
        bad["tones"]["bad\u{7}"] = json!("small");
        assert!(a.run(&json!({ "do": "setAccount", "account": bad })).is_err());
        account["line_breaks"]["bad\u{7}"] = json!(true);
        assert!(a.run(&json!({ "do": "setAccount", "account": account })).is_err());
    }

    #[test]
    fn a_tidied_text_brings_nothing_back() {
        let m = Mem::default();
        let a = api(&m, 1_000_000);
        let r = record("r1", 1_000_000);
        assert!(a.keep_dictation(&r).unwrap());
        assert!(a.keep_tidied(&r, "Tidied.".into()).unwrap());
        assert_eq!(a.run(&json!({ "do": "history" })).unwrap()["records"][0]["text"], "Tidied.");
        assert!(!a.keep_tidied(&r, "Again.".into()).unwrap(), "only in the place of what it was made of");
        // deleted meanwhile
        a.run(&json!({ "do": "deleteHistory", "id": "r1" })).unwrap();
        assert!(!a.keep_tidied(&r, "Tidied.".into()).unwrap());
        assert!(m.list(HISTORY).names.is_empty());
        // no history any more
        let r2 = record("r2", 1_000_000);
        a.keep_dictation(&r2).unwrap();
        m.put(&format!("{DIR}/account"), br#"{"history":"off"}"#).unwrap();
        assert!(!a.keep_tidied(&r2, "Tidied.".into()).unwrap());
        assert!(!a.keep_dictation(&record("r3", 1_000_000)).unwrap());
        assert_eq!(m.list(HISTORY).names.len(), 1, "r2 as it was, until it is expired");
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
        let (acct, dev, voc) = a.current().unwrap();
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
