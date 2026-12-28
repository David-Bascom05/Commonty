//! Two versions of one entry made into one (docs/design/passwords.md,
//! Conflicts): the entry as it is now and another version of it, either the
//! one another device wrote meanwhile or an earlier one from storage's
//! history. A person chooses for each part that differs; passkeys and
//! attachments, which cannot be copied by hand, are kept from both unless
//! taken out. What is not chosen stays: a password among the entry's older
//! ones, the whole version in storage's history
use crate::cipher::ATTACHMENTS;
use crate::vault::{attachments, file_name, iso, keep_highest_counters, Store, Vault, VaultError};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// the most earlier versions of an entry a person is shown
const MOST: usize = 20;
// what is not a person's to choose: written by the vault itself, or listed one by one
const NOT_CHOSEN: &[&str] = &["id", "type", "object", "creationDate", "revisionDate", "passwordHistory", ATTACHMENTS, "login.passwordRevisionDate", "login.fido2Credentials"];
// the parts of an entry whose fields are chosen one by one
const PARTS: &[&str] = &["login", "card", "identity", "secureNote", "sshKey"];

/// What a person kept of the other version
#[derive(Debug, Default)]
pub struct Choice {
    /// the fields taken from it, as `compare` names them
    pub take: BTreeSet<String>,
    /// the passkeys kept, of both, by credential id; None: all
    pub passkeys: Option<BTreeSet<String>>,
    /// the attachments kept, of both, by id; None: all
    pub attachments: Option<BTreeSet<String>>,
}

struct Other {
    id: String,
    version: String,
    device: Option<String>,
    record: Value,
}

fn empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => !b,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Number(n)) => n.as_i64() == Some(0),
        Some(Value::Object(_)) => false,
    }
}

fn at<'a>(r: &'a Value, field: &str) -> Option<&'a Value> {
    field.split('.').try_fold(r, |v, k| v.get(k))
}

// the fields that say something else in the two, `login.username` and the like
fn differing(a: &Value, b: &Value) -> Vec<String> {
    let keys = |r: &Value| r.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut names = BTreeSet::new();
    for r in [a, b] {
        for k in keys(r) {
            match PARTS.contains(&k.as_str()) {
                true => names.extend(keys(&r[&k]).into_iter().map(|f| format!("{k}.{f}"))),
                false => drop(names.insert(k)),
            }
        }
    }
    names.retain(|n| !NOT_CHOSEN.contains(&n.as_str()));
    names.into_iter().filter(|n| { let (x, y) = (at(a, n), at(b, n)); x != y && !(empty(x) && empty(y)) }).collect()
}

fn passkeys(r: &Value) -> Vec<Value> {
    r.pointer("/login/fido2Credentials").and_then(Value::as_array).cloned().unwrap_or_default()
}

// what both have, by `key`: as the first has it, then what only the second has
fn both(a: Vec<Value>, b: Vec<Value>, key: &str) -> Vec<Value> {
    let mut out = a;
    for x in b {
        if !out.iter().any(|y| y[key] == x[key]) {
            out.push(x);
        }
    }
    out
}

impl Vault {
    // the version `id` is compared with: a second version by its own id, or an
    // earlier one of the entry `id`
    fn other(&self, store: &dyn Store, id: &str, version: Option<&str>) -> Result<Other, VaultError> {
        if let Some(c) = self.copies.get(id) {
            let of = c.of.strip_prefix("items/").and_then(|n| n.strip_suffix(".json")).ok_or(VaultError::NotFound)?;
            let mut record = c.record.clone();
            (record["id"], record["name"]) = (of.into(), c.name.clone().into());
            return Ok(Other { id: of.to_string(), version: c.version.clone().unwrap_or_default(), device: Some(c.device.clone()), record });
        }
        let version = version.ok_or(VaultError::NotFound)?;
        let (version, _, record) = self.earlier(store, id)?.into_iter().find(|(v, ..)| v == version).ok_or(VaultError::NotFound)?;
        Ok(Other { id: id.to_string(), version, device: None, record })
    }

    fn now_of(&self, id: &str) -> Result<&Value, VaultError> {
        self.items.get(id).ok_or(VaultError::NotFound)
    }

    /// The versions the entry `id` had before that say something else than it
    /// does now, newest first: which, when, and what it was
    pub fn earlier(&self, store: &dyn Store, id: &str) -> Result<Vec<(String, i64, Value)>, VaultError> {
        let now = self.now_of(id)?;
        let all = store.earlier(&format!("items/{id}.json"), MOST).map_err(VaultError::Storage)?;
        let read = all.into_iter().filter_map(|(v, at, bytes)| Some((v, at, serde_json::from_slice::<Value>(&bytes).ok()?)));
        let mine = read.filter(|(.., r)| r["id"] == id && r["type"] == now["type"] && r.as_object().is_some_and(|m| !Vault::key_fields(m)));
        Ok(mine.filter(|(.., r)| !differing(now, r).is_empty() || passkeys(r) != passkeys(now) || attachments(r) != attachments(now)).collect())
    }

    /// The entry as it is now beside the other version, and what differs
    pub fn compare(&self, store: &dyn Store, id: &str, version: Option<&str>) -> Result<Value, VaultError> {
        let mut o = self.other(store, id, version)?;
        let now = self.now_of(&o.id)?;
        let here = self.with_files(store, &o.id, now, &o.record);
        o.record[ATTACHMENTS] = here.into();
        Ok(json!({
            "id": o.id, "version": o.version, "device": o.device, "at": o.record["revisionDate"], "now": now, "other": o.record,
            "differs": differing(now, &o.record),
            "passkeys": both(passkeys(now), passkeys(&o.record), "credentialId"),
            "attachments": both(attachments(now), attachments(&o.record), "id"),
        }))
    }

    // the other version's attachments that there is still a file of
    fn with_files(&self, store: &dyn Store, id: &str, now: &Value, other: &Value) -> Vec<Value> {
        let mine = attachments(now);
        attachments(other).into_iter().filter(|a| mine.iter().any(|m| m["id"] == a["id"]) || a["id"].as_str().is_some_and(|att| store.has(&file_name(id, att)))).collect()
    }

    /// The two made into one, which takes the place of both
    pub fn settle(&mut self, store: &dyn Store, id: &str, version: Option<&str>, choice: &Choice) -> Result<Value, VaultError> {
        let o = self.other(store, id, version)?;
        let now = self.now_of(&o.id)?.clone();
        if now["type"] != o.record["type"] {
            return Err(VaultError::Bad("The two versions are of different kinds.".into()));
        }
        let mut new = now.clone();
        for f in differing(&now, &o.record).iter().filter(|f| choice.take.contains(*f)) {
            let v = at(&o.record, f).cloned().unwrap_or(Value::Null);
            match f.split_once('.') {
                Some((part, field)) => {
                    if !new[part].is_object() {
                        new[part] = json!({});
                    }
                    new[part][field] = v;
                }
                None => new[f] = v,
            }
        }
        // one in a folder that is gone is in none
        if self.folder_ok(&new).is_err() {
            new["folderId"] = Value::Null;
        }
        // both versions' older passwords, and the one that was not chosen on top
        let older = |r: &Value| r["passwordHistory"].as_array().cloned().unwrap_or_default();
        let mut history = older(&now);
        history.extend(older(&o.record).into_iter().filter(|x| !history.contains(x)).collect::<Vec<_>>());
        let chosen = new["login"]["password"].as_str().unwrap_or_default().to_string();
        for r in [&now, &o.record] {
            let was = r["login"]["password"].as_str().unwrap_or_default();
            if !was.is_empty() && was != chosen && !history.iter().any(|h| h["password"] == was) {
                history.push(json!({ "password": was, "lastUsedDate": r["revisionDate"] }));
            }
        }
        history.sort_by(|a, b| b["lastUsedDate"].as_str().cmp(&a["lastUsedDate"].as_str()));
        new["passwordHistory"] = if history.is_empty() { Value::Null } else { history.into() };
        if choice.take.contains("login.password") {
            new["login"]["passwordRevisionDate"] = o.record["login"]["passwordRevisionDate"].clone();
        }
        let kept = |all: Vec<Value>, key: &str, of: &Option<BTreeSet<String>>| -> Vec<Value> { all.into_iter().filter(|x| of.as_ref().is_none_or(|c| x[key].as_str().is_some_and(|k| c.contains(k)))).collect() };
        if new["login"].is_object() {
            new["login"]["fido2Credentials"] = kept(both(passkeys(&now), passkeys(&o.record), "credentialId"), "credentialId", &choice.passkeys).into();
            keep_highest_counters(&now, &mut new);
            keep_highest_counters(&o.record, &mut new);
        }
        new[ATTACHMENTS] = kept(both(attachments(&now), self.with_files(store, &o.id, &now, &o.record), "id"), "id", &choice.attachments).into();
        new["revisionDate"] = iso(self.touch()).into();
        let bytes = serde_json::to_vec(&new).map_err(|e| VaultError::Bad(e.to_string()))?;
        let name = format!("items/{}.json", o.id);
        let made_from = self.versions.get(&o.id).cloned();
        let saved = match o.device {
            Some(_) => store.put_joined(&name, &bytes, made_from.as_deref(), &o.version),
            None => store.put_on(&name, &bytes, made_from.as_deref()),
        };
        let v = saved.map_err(|e| {
            // most often: one of the two changed meanwhile. Shown as it is now
            self.reread(store);
            VaultError::Storage(e)
        })?;
        match v {
            Some(v) => self.versions.insert(o.id.clone(), v),
            None => self.versions.remove(&o.id),
        };
        self.copies.remove(id);
        self.items.insert(o.id, new.clone());
        Ok(new)
    }
}
