//! The member's passwords as records in Commonty storage (passwords.md,
//! Records in storage): one small file per item and per folder, the plain
//! values sealed by storage's own keys. While Passwords is open an index of
//! them is held in memory; it is dropped when Passwords closes

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// One Passwords file as storage lists it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// under the Passwords folder: `items/<id>.json`, `folders/<id>.json`
    pub name: String,
    pub bytes: Vec<u8>,
    /// a second version kept by storage beside the first (two devices
    /// changed it at once): the device that wrote it
    pub conflict: Option<String>,
}

/// Where the records live: the app's storage client, or memory in tests
pub trait Store: Send + Sync {
    fn load(&self) -> Result<Vec<Stored>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// Milliseconds since 1970
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// days since 1970-01-01 to (year, month, day), and back (Howard Hinnant's)
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-12-20T17:35:12.123Z`, as the apps write dates
pub fn iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (y, mo, d) = civil(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, ms.rem_euclid(1000))
}

/// The milliseconds of a date the apps sent (fractions of any length, `Z`
/// or no zone meaning UTC); None for anything else
pub fn parse_iso(s: &str) -> Option<i64> {
    let s = s.strip_suffix('Z').unwrap_or(s);
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, mo, da): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let (hms, frac) = time.split_once('.').unwrap_or((time, ""));
    let mut t = hms.split(':');
    let (h, mi, se): (i64, i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || h > 23 || mi > 59 || se > 60 || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
    Some(((days_from_civil(y, mo, da) * 24 + h) * 60 + mi) * 60_000 + se * 1000 + ms)
}

fn valid_id(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == b'-' } else { c.is_ascii_hexdigit() })
}

/// A conflict copy's id: stable for the same copy, never a real item's
fn conflict_id(name: &str, device: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(format!("conflict\0{name}\0{device}").as_bytes());
    let mut b: [u8; 16] = h[..16].try_into().expect("16");
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..])
}

#[derive(Debug, PartialEq, Eq)]
pub enum VaultError {
    NotFound,
    /// the app's copy is older than the record (Bitwarden's own refusal)
    Stale,
    /// a conflict copy is chosen between in the Passwords screen, not edited
    Conflict,
    Bad(String),
    Storage(String),
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::NotFound => f.write_str("Resource not found."),
            VaultError::Stale => f.write_str("The client copy of this cipher is out of date. Resync the client and try again."),
            VaultError::Conflict => f.write_str("This is a conflict copy: choose between the versions in the Commonty app."),
            VaultError::Bad(e) => f.write_str(e),
            VaultError::Storage(e) => write!(f, "Not saved: {e}"),
        }
    }
}

/// A conflict copy shown as an item of its own
#[derive(Debug, Clone)]
pub struct Copy {
    pub record: Value,
    /// the file it is a copy of, and the device that wrote it
    pub of: String,
    pub device: String,
}

/// The index of the member's records while Passwords is open
#[derive(Debug, Default)]
pub struct Vault {
    pub items: BTreeMap<String, Value>,
    pub folders: BTreeMap<String, Value>,
    pub copies: BTreeMap<String, Copy>,
    /// the account's revision date: moved on every change, local or synced
    pub revision: i64,
    /// files that were not records (reported, never shown)
    pub skipped: Vec<String>,
}

fn parse_record(s: &Stored, kind: &str) -> Option<Value> {
    let v: Value = serde_json::from_slice(&s.bytes).ok()?;
    let id = v.get("id")?.as_str()?;
    // a record never carries key material: one that does is refused, so no
    // box or device can hand the server a key (keys_never_from_storage)
    if Vault::key_fields(v.as_object()?) {
        return None;
    }
    (valid_id(id) && s.name == format!("{kind}/{id}.json")).then_some(v)
}

impl Vault {
    /// The index from what storage holds
    pub fn load(store: &dyn Store) -> Result<Vault, String> {
        let mut v = Vault { revision: now_ms(), ..Default::default() };
        for s in store.load()? {
            let kind = s.name.split('/').next().unwrap_or("");
            match (kind, &s.conflict) {
                ("items", None) => match parse_record(&s, "items") {
                    Some(r) => {
                        v.items.insert(r["id"].as_str().unwrap_or_default().to_string(), r);
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("items", Some(device)) => match parse_record(&s, "items") {
                    Some(mut r) => {
                        let id = conflict_id(&s.name, device);
                        let date = r.get("revisionDate").and_then(Value::as_str).unwrap_or("").get(..10).unwrap_or("").to_string();
                        let name = r.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        r["id"] = id.clone().into();
                        r["name"] = format!("{name} (conflict, {device}, {date})").into();
                        v.copies.insert(id, Copy { record: r, of: s.name.clone(), device: device.clone() });
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("folders", None) => match parse_record(&s, "folders") {
                    Some(r) => {
                        v.folders.insert(r["id"].as_str().unwrap_or_default().to_string(), r);
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                // a folder conflict keeps the newer name; the other stays in storage's history
                ("folders", Some(_)) => {}
                _ => v.skipped.push(s.name.clone()),
            }
        }
        Ok(v)
    }

    fn touch(&mut self) -> i64 {
        // strictly later than before, so an app that missed a change sees it
        self.revision = now_ms().max(self.revision + 1);
        self.revision
    }

    fn save_item(&mut self, store: &dyn Store, mut record: Value) -> Result<Value, VaultError> {
        let id = record["id"].as_str().unwrap_or_default().to_string();
        let now = self.touch();
        record["revisionDate"] = iso(now).into();
        let bytes = serde_json::to_vec(&record).map_err(|e| VaultError::Bad(e.to_string()))?;
        store.put(&format!("items/{id}.json"), &bytes).map_err(VaultError::Storage)?;
        self.items.insert(id, record.clone());
        Ok(record)
    }

    fn check_record(r: &Value) -> Result<(), VaultError> {
        let t = r.get("type").and_then(Value::as_i64).ok_or_else(|| VaultError::Bad("an item has a type".into()))?;
        if !crate::cipher::type_ok(t) {
            return Err(VaultError::Bad(format!("no item type {t}")));
        }
        if !r.get("name").is_some_and(Value::is_string) {
            return Err(VaultError::Bad("an item has a name".into()));
        }
        Ok(())
    }

    fn folder_ok(&self, r: &Value) -> Result<(), VaultError> {
        match r.get("folderId") {
            None | Some(Value::Null) => Ok(()),
            Some(Value::String(f)) if self.folders.contains_key(f) => Ok(()),
            _ => Err(VaultError::Bad("no such folder".into())),
        }
    }

    /// A new item from an opened record; `id` given by an import keeps it
    pub fn create(&mut self, store: &dyn Store, mut record: Value) -> Result<Value, VaultError> {
        Self::check_record(&record)?;
        self.folder_ok(&record)?;
        let id = crate::keys::uuid();
        record["id"] = id.into();
        let now = iso(now_ms());
        record["creationDate"] = now.into();
        record["deletedDate"] = Value::Null;
        self.save_item(store, record)
    }

    /// An app's change to an item: refused when the app's copy is older than
    /// the record (`lastKnownRevisionDate`, to the second, as the apps send it)
    pub fn update(&mut self, store: &dyn Store, id: &str, mut record: Value, last_known: Option<&str>) -> Result<Value, VaultError> {
        if self.copies.contains_key(id) {
            return Err(VaultError::Conflict);
        }
        let old = self.items.get(id).ok_or(VaultError::NotFound)?.clone();
        Self::check_record(&record)?;
        self.folder_ok(&record)?;
        if let Some(known) = last_known {
            let known = parse_iso(known).ok_or_else(|| VaultError::Bad("a bad date".into()))?;
            let current = old.get("revisionDate").and_then(Value::as_str).and_then(parse_iso).unwrap_or(0);
            if known.div_euclid(1000) < current.div_euclid(1000) {
                return Err(VaultError::Stale);
            }
        }
        record["id"] = id.into();
        for keep in ["creationDate", "deletedDate"] {
            record[keep] = old.get(keep).cloned().unwrap_or(Value::Null);
        }
        self.save_item(store, record)
    }

    /// Only the folder and favourite (`/partial`)
    pub fn partial(&mut self, store: &dyn Store, id: &str, folder: Option<String>, favorite: bool) -> Result<Value, VaultError> {
        let mut r = self.items.get(id).ok_or(VaultError::NotFound)?.clone();
        r["folderId"] = folder.map(Value::from).unwrap_or(Value::Null);
        r["favorite"] = favorite.into();
        self.folder_ok(&r)?;
        self.save_item(store, r)
    }

    /// Into the trash, or back out of it
    pub fn trash(&mut self, store: &dyn Store, id: &str, trashed: bool) -> Result<Value, VaultError> {
        let mut r = self.items.get(id).ok_or(VaultError::NotFound)?.clone();
        r["deletedDate"] = if trashed { iso(now_ms()).into() } else { Value::Null };
        self.save_item(store, r)
    }

    /// Gone: the file is deleted (storage keeps its history under its retention)
    pub fn purge(&mut self, store: &dyn Store, id: &str) -> Result<(), VaultError> {
        if let Some(c) = self.copies.get(id) {
            // a conflict copy deleted from an app: the copy goes, the item stays
            let of = c.of.clone();
            store.delete(&format!("{of}#conflict:{}", c.device)).map_err(VaultError::Storage)?;
            self.copies.remove(id);
            self.touch();
            return Ok(());
        }
        if self.items.remove(id).is_none() {
            return Err(VaultError::NotFound);
        }
        store.delete(&format!("items/{id}.json")).map_err(VaultError::Storage)?;
        self.touch();
        Ok(())
    }

    /// Items in the trash for longer than 30 days are purged
    pub fn purge_old(&mut self, store: &dyn Store) -> usize {
        let cutoff = now_ms() - 30 * 86_400_000;
        let old: Vec<String> = self
            .items
            .iter()
            .filter(|(_, r)| r.get("deletedDate").and_then(Value::as_str).and_then(parse_iso).is_some_and(|t| t < cutoff))
            .map(|(id, _)| id.clone())
            .collect();
        old.iter().filter(|id| self.purge(store, id).is_ok()).count()
    }

    pub fn save_folder(&mut self, store: &dyn Store, id: Option<&str>, name: &str) -> Result<Value, VaultError> {
        let id = match id {
            Some(i) if self.folders.contains_key(i) => i.to_string(),
            Some(_) => return Err(VaultError::NotFound),
            None => crate::keys::uuid(),
        };
        if name.is_empty() || name.len() > 1000 {
            return Err(VaultError::Bad("a folder has a name".into()));
        }
        let now = self.touch();
        let r = json!({ "id": id, "name": name, "revisionDate": iso(now) });
        store.put(&format!("folders/{id}.json"), r.to_string().as_bytes()).map_err(VaultError::Storage)?;
        self.folders.insert(id, r.clone());
        Ok(r)
    }

    /// A folder deleted: its items move to no folder
    pub fn delete_folder(&mut self, store: &dyn Store, id: &str) -> Result<(), VaultError> {
        if !self.folders.contains_key(id) {
            return Err(VaultError::NotFound);
        }
        let inside: Vec<String> = self.items.iter().filter(|(_, r)| r.get("folderId").and_then(Value::as_str) == Some(id)).map(|(i, _)| i.clone()).collect();
        for i in inside {
            let mut r = self.items[&i].clone();
            r["folderId"] = Value::Null;
            self.save_item(store, r)?;
        }
        store.delete(&format!("folders/{id}.json")).map_err(VaultError::Storage)?;
        self.folders.remove(id);
        self.touch();
        Ok(())
    }

    /// Every item, conflict copies included (marked not editable)
    pub fn all_items(&self) -> Vec<(Value, bool)> {
        self.items.values().map(|r| (r.clone(), true)).chain(self.copies.values().map(|c| (c.record.clone(), false))).collect()
    }

    pub fn item(&self, id: &str) -> Option<(Value, bool)> {
        self.items.get(id).map(|r| (r.clone(), true)).or_else(|| self.copies.get(id).map(|c| (c.record.clone(), false)))
    }

    /// Records whose plain fields named a key: refused at load
    /// (`keys_never_from_storage`)
    pub fn key_fields(v: &Map<String, Value>) -> bool {
        ["key", "privateKey", "masterKey", "kdf", "kdfIterations", "encryptedFor"].iter().any(|k| v.contains_key(*k))
    }
}

/// Memory as a store, for tests and for the window's previews
#[derive(Default)]
pub struct MemoryStore(pub std::sync::Mutex<BTreeMap<String, Vec<u8>>>, pub std::sync::Mutex<Vec<Stored>>);

impl Store for MemoryStore {
    fn load(&self) -> Result<Vec<Stored>, String> {
        let mut v: Vec<Stored> = self.0.lock().unwrap().iter().map(|(n, b)| Stored { name: n.clone(), bytes: b.clone(), conflict: None }).collect();
        v.extend(self.1.lock().unwrap().iter().cloned());
        Ok(v)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        if let Some((of, device)) = name.split_once("#conflict:") {
            self.1.lock().unwrap().retain(|s| !(s.name == of && s.conflict.as_deref() == Some(device)));
            return Ok(());
        }
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(name: &str) -> Value {
        json!({ "type": 1, "name": name, "login": { "username": "ana", "password": "p" } })
    }

    #[test]
    fn dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_798_219_712_123), "2026-12-25T17:28:32.123Z");
        for ms in [0, 1, 951_782_400_000, 1_798_219_712_123, 4_102_444_799_999] {
            assert_eq!(parse_iso(&iso(ms)), Some(ms));
        }
        assert_eq!(parse_iso("2026-12-25T17:28:32Z"), Some(1_798_219_712_000));
        assert_eq!(parse_iso("2026-12-25T17:28:32.1234567Z"), Some(1_798_219_712_123));
        for bad in ["", "2026-13-01T00:00:00Z", "2026-12-25 17:28:32", "2026-12-25T17:28:32.x1Z"] {
            assert!(parse_iso(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn items_and_folders() {
        let store = MemoryStore::default();
        let mut v = Vault::load(&store).unwrap();
        let f = v.save_folder(&store, None, "Banks").unwrap();
        let fid = f["id"].as_str().unwrap().to_string();
        let mut r = login("Bank");
        r["folderId"] = fid.clone().into();
        let made = v.create(&store, r).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        assert!(valid_id(&id));
        // what was stored is the plain record, read back the same
        let again = Vault::load(&store).unwrap();
        assert_eq!(again.items[&id], made);
        assert_eq!(again.folders[&fid]["name"], "Banks");
        // a change from an app whose copy is older is refused
        let before = v.revision;
        let stale = iso(parse_iso(made["revisionDate"].as_str().unwrap()).unwrap() - 5000);
        assert_eq!(v.update(&store, &id, login("Bank 2"), Some(&stale)), Err(VaultError::Stale));
        let changed = v.update(&store, &id, login("Bank 2"), made["revisionDate"].as_str()).unwrap();
        assert_eq!(changed["name"], "Bank 2");
        assert_eq!(changed["creationDate"], made["creationDate"], "made once");
        assert!(v.revision > before, "the account's revision moves on every change");
        v.trash(&store, &id, true).unwrap();
        assert!(v.items[&id]["deletedDate"].is_string());
        v.trash(&store, &id, false).unwrap();
        assert!(v.items[&id]["deletedDate"].is_null());
        // a folder deleted keeps its items, in no folder
        v.partial(&store, &id, Some(fid.clone()), true).unwrap();
        v.delete_folder(&store, &fid).unwrap();
        assert!(v.items[&id]["folderId"].is_null() && v.items[&id]["favorite"] == true);
        assert!(v.create(&store, json!({ "type": 9, "name": "x" })).is_err());
        assert!(v.create(&store, json!({ "type": 1, "name": "x", "folderId": "nope" })).is_err());
        v.purge(&store, &id).unwrap();
        assert!(Vault::load(&store).unwrap().items.is_empty());
        assert_eq!(v.purge(&store, &id), Err(VaultError::NotFound));
    }

    // passwords.md, Threats: lost edits (`concurrent_edits`, the server's
    // part): the version storage kept beside the first shows as an item of
    // its own, so autofill still offers both, and nothing is merged or dropped
    #[test]
    fn concurrent_edits() {
        let store = MemoryStore::default();
        let mut v = Vault::load(&store).unwrap();
        let made = v.create(&store, login("Bank")).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        let mut theirs = made.clone();
        theirs["login"]["password"] = "from the phone".into();
        store.1.lock().unwrap().push(Stored { name: format!("items/{id}.json"), bytes: theirs.to_string().into_bytes(), conflict: Some("phone".into()) });
        let v = Vault::load(&store).unwrap();
        let all = v.all_items();
        assert_eq!(all.len(), 2);
        let (copy, editable) = all.iter().find(|(r, _)| r["id"] != id.as_str()).unwrap();
        assert!(!editable);
        assert!(copy["name"].as_str().unwrap().starts_with("Bank (conflict, phone, "));
        assert_eq!(copy["login"]["password"], "from the phone");
        let mut v = v;
        let cid = copy["id"].as_str().unwrap().to_string();
        assert_eq!(v.update(&store, &cid, login("x"), None), Err(VaultError::Conflict));
        v.purge(&store, &cid).unwrap();
        assert_eq!(Vault::load(&store).unwrap().all_items().len(), 1, "the copy deleted, the item kept");
    }

    // a file that is not a record, or names another id, is skipped and reported
    #[test]
    fn damaged_files_skipped() {
        let store = MemoryStore::default();
        store.put("items/not-json.json", b"{").unwrap();
        let id = crate::keys::uuid();
        store.put(&format!("items/{id}.json"), json!({ "id": crate::keys::uuid(), "type": 1, "name": "x" }).to_string().as_bytes()).unwrap();
        store.put("other/x", b"1").unwrap();
        let v = Vault::load(&store).unwrap();
        assert!(v.items.is_empty());
        assert_eq!(v.skipped.len(), 3);
    }
}
