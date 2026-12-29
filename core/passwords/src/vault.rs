//! The member's passwords as records in Commonty storage (passwords.md,
//! Records in storage): one small file per item and per folder, the plain
//! values sealed by storage's own keys. While Passwords is open an index of
//! them is held in memory; it is dropped when Passwords closes

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::Read as _;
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
    /// which version of the file this is, in the store's own words: what an
    /// edit is made on and a delete is of. None from a store that has none
    pub version: Option<String>,
    /// its bytes are not on this device yet (`bytes` is empty): what an
    /// earlier version here names it, if one does, and when it was written
    pub away: Option<Away>,
}

/// A record written on another device whose bytes have not reached this one
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Away {
    pub name: Option<String>,
    /// in milliseconds since 1970
    pub at: i64,
}

/// Where the records live: the app's storage client, or memory in tests
pub trait Store: Send + Sync {
    /// Every record, from what is on this device: it never waits for a box
    fn load(&self) -> Result<Vec<Stored>, String>;
    /// What `load` would find away brought here, as far as it can be now:
    /// called with nothing held, as it may wait for a box
    fn fetch(&self) {}
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    /// Written on top of the version it was made from (None: a new file), or
    /// beside what replaced that since, never over it. The new version
    fn put_on(&self, name: &str, bytes: &[u8], _made_from: Option<&str>) -> Result<Option<String>, String> {
        self.put(name, bytes).map(|()| None)
    }
    /// That very version deleted; false, and nothing done, if another took
    /// its place or it is gone already
    fn delete_version(&self, name: &str, _version: &str) -> Result<bool, String> {
        self.delete(name).map(|()| true)
    }
    /// Written in the place of two versions there are now, the one that holds
    /// the name and another beside it. Refused, and nothing done, if either is
    /// not there any more
    fn put_joined(&self, name: &str, bytes: &[u8], made_from: Option<&str>, with: &str) -> Result<Option<String>, String> {
        let new = self.put_on(name, bytes, made_from)?;
        self.delete_version(name, with)?;
        Ok(new)
    }
    /// The versions this file had before, newest first, as far as they are
    /// kept (storage's history), at most `most`: which, when written in
    /// milliseconds since 1970, and the bytes
    fn earlier(&self, _name: &str, _most: usize) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
        Ok(Vec::new())
    }
    /// Whether there is such a file now
    fn has(&self, name: &str) -> bool {
        self.get(name).is_ok()
    }
    /// One file's bytes (an attachment: `load` leaves `files/` out)
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    /// A file written from `reader` as it is read, not held whole: the member's storage takes it
    /// a piece at a time. A store without that holds it
    fn put_from(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        let mut bytes = Vec::new();
        std::io::Read::take(reader, MOST_ATTACHMENT + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        self.put(name, &bytes)
    }
    /// `len` bytes of a file from `from` (fewer at its end): what a download reads a piece at a time
    fn get_range(&self, name: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
        let all = self.get(name)?;
        let from = (from as usize).min(all.len());
        Ok(all[from..(from + len).min(all.len())].to_vec())
    }
    /// Several writes and deletes (`None` deletes) as one: a store whose every
    /// write is a round trip (the member's storage saves once) takes them together
    fn apply(&self, changes: &[(String, Option<Vec<u8>>)]) -> Result<(), String> {
        for (name, bytes) in changes {
            match bytes {
                Some(b) => self.put(name, b)?,
                None => self.delete(name)?,
            }
        }
        Ok(())
    }
}

/// A store that holds writes until `flush`, so a big import is one save and
/// not one for each of its items. Reads see what was written
pub struct Buffered<'a> {
    inner: &'a dyn Store,
    pending: std::sync::Mutex<Vec<(String, Option<Vec<u8>>)>>,
}

impl<'a> Buffered<'a> {
    pub fn new(inner: &'a dyn Store) -> Buffered<'a> {
        Buffered { inner, pending: Default::default() }
    }

    /// Everything held, written together
    pub fn flush(&self) -> Result<(), String> {
        let all = std::mem::take(&mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()));
        if all.is_empty() { Ok(()) } else { self.inner.apply(&all) }
    }
}

impl Store for Buffered<'_> {
    fn load(&self) -> Result<Vec<Stored>, String> {
        self.inner.load()
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), Some(bytes.to_vec())));
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), None));
        Ok(())
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        match p.iter().rev().find(|(n, _)| n == name) {
            Some((_, Some(b))) => Ok(b.clone()),
            Some((_, None)) => Err("no such file".into()),
            None => {
                drop(p);
                self.inner.get(name)
            }
        }
    }
    fn apply(&self, changes: &[(String, Option<Vec<u8>>)]) -> Result<(), String> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).extend(changes.iter().cloned());
        Ok(())
    }
}

/// The most an attachment may be, in bytes: Bitwarden's own. A Bitwarden app's upload and download
/// are streamed (a file of its own on the disk for the upload, the member's storage a piece at a
/// time), never held whole
pub const MOST_ATTACHMENT: u64 = 500 * 1024 * 1024;

/// The most a file may be where it is held whole in memory: what this window adds, saves and
/// exports, what an import reads, a file Send
pub const MOST_HELD: u64 = 50 * 1024 * 1024;

// how long an entry stays in Trash
const TRASH_MS: i64 = 30 * 86_400_000;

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
    let (date, time) = s.strip_suffix('Z').unwrap_or(s).split_once('T')?;
    // or its own distance from UTC, as the command line client writes it: +00:00
    let (time, away) = match time.find(['+', '-']) {
        Some(at) => {
            let (h, m) = time[at + 1..].split_once(':')?;
            let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
            if h > 23 || m > 59 {
                return None;
            }
            (&time[..at], (h * 60 + m) * if time[at..].starts_with('-') { -1 } else { 1 })
        }
        None => (time, 0),
    };
    let mut d = date.split('-');
    let (y, mo, da): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let (hms, frac) = time.split_once('.').unwrap_or((time, ""));
    let mut t = hms.split(':');
    let (h, mi, se): (i64, i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || h > 23 || mi > 59 || se > 60 || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
    Some(((days_from_civil(y, mo, da) * 24 + h) * 60 + mi - away) * 60_000 + se * 1000 + ms)
}

/// Passkeys' signature counters only go up (passwords.md, Passkeys): a change
/// that brings a passkey's counter below what the record has (an app that
/// was behind) keeps the record's
pub(crate) fn keep_highest_counters(old: &Value, new: &mut Value) {
    let seen: std::collections::HashMap<String, u64> = old
        .pointer("/login/fido2Credentials")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|c| Some((c["credentialId"].as_str()?.to_string(), c["counter"].as_str()?.parse().ok()?))).collect())
        .unwrap_or_default();
    let Some(list) = new.pointer_mut("/login/fido2Credentials").and_then(Value::as_array_mut) else { return };
    for c in list {
        let (Some(id), Some(now)) = (c["credentialId"].as_str().map(str::to_string), c["counter"].as_str().and_then(|n| n.parse::<u64>().ok())) else { continue };
        if let Some(&had) = seen.get(&id) {
            if had > now {
                c["counter"] = had.to_string().into();
            }
        }
    }
}

/// An item's attachments as its record lists them
pub fn attachments(r: &Value) -> Vec<Value> {
    r.get(crate::cipher::ATTACHMENTS).and_then(Value::as_array).cloned().unwrap_or_default()
}

pub(crate) fn file_name(item: &str, att: &str) -> String {
    format!("files/{item}/{att}")
}

/// The entry and the attachment a file of `files/` belongs to; None for a
/// Send's, and for what is no attachment
pub fn attachment_of(name: &str) -> Option<(&str, &str)> {
    let (item, att) = name.strip_prefix("files/")?.split_once('/')?;
    (valid_id(item) && valid_attachment_id(att)).then_some((item, att))
}

/// The Send a file of `files/sends/` belongs to
pub fn file_of_send(name: &str) -> Option<&str> {
    let id = name.strip_prefix("files/sends/")?;
    Some(id.strip_suffix(".pub").unwrap_or(id)).filter(|id| valid_id(id))
}

// two clocks are never quite one
const NEAR: i64 = 5 * 60 * 1000;

// The day a Send's maker set for it to go. One ten years back is of a clock
// that had stopped: nobody chose it
fn day_of(send: &Value, now: i64) -> Option<i64> {
    const NO_DAY: i64 = 10 * 365 * 86_400_000;
    send["deletionDate"].as_str().and_then(parse_iso).filter(|at| now.saturating_sub(*at) < NO_DAY)
}

// How long it was to stay when it was saved, in milliseconds: both dates are of one
// clock, right or wrong. When they do not say, the most there is to choose
fn days_of(send: &Value) -> i64 {
    const MOST: i64 = 31 * 86_400_000;
    let date = |k: &str| send[k].as_str().and_then(parse_iso);
    (date("deletionDate").zip(date("revisionDate"))).map(|(goes, saved)| goes.saturating_sub(saved)).filter(|d| *d > 0).unwrap_or(MOST)
}

// a note is of a Send as it was saved then: any change since begins its days again
fn is_of_send(note: &Value, r: &Value) -> bool {
    r["revisionDate"].is_string() && note["send"] == r["id"] && note["revisionDate"] == r["revisionDate"]
}

// What one look saw for the first time, in a new file, and the files of notes that
// are of nothing any more gone
fn write_notes(store: &dyn Store, kind: &str, seen: &mut BTreeMap<String, Vec<Value>>, new: Vec<Value>, over: Vec<String>) -> Result<(), VaultError> {
    let mut changes: Vec<(String, Option<Vec<u8>>)> = over.iter().map(|file| (format!("{kind}/{file}.json"), None)).collect();
    let file = crate::keys::uuid();
    if !new.is_empty() {
        changes.push((format!("{kind}/{file}.json"), Some(json!({ "id": file, "seen": new }).to_string().into_bytes())));
    }
    if changes.is_empty() {
        return Ok(());
    }
    store.apply(&changes).map_err(VaultError::Storage)?;
    seen.retain(|file, _| !over.contains(file));
    if !new.is_empty() {
        seen.insert(file, new);
    }
    Ok(())
}

/// Whether an entry's file, read from storage, names the attachment; None
/// when it cannot be read as an entry, which then has to count as naming it
pub fn names(entry: &[u8], att: &str) -> Option<bool> {
    let r: Value = serde_json::from_slice(entry).ok()?;
    match r.as_object()?.get(crate::cipher::ATTACHMENTS) {
        None | Some(Value::Null) => Some(false),
        Some(Value::Array(all)) => Some(all.iter().any(|a| a["id"] == att)),
        Some(_) => None,
    }
}

/// 32 lowercase hex characters, as this server makes them
pub fn valid_attachment_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn valid_id(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == b'-' } else { c.is_ascii_hexdigit() })
}

/// A conflict copy's id: stable for the same copy, never a real item's nor
/// another copy's (`which`: its version, or the device that wrote it)
fn conflict_id(name: &str, which: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(format!("conflict\0{name}\0{which}").as_bytes());
    let mut b: [u8; 16] = h[..16].try_into().expect("16");
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..])
}

#[derive(Debug, PartialEq, Eq)]
pub enum VaultError {
    NotFound,
    /// it is there, but not on this device yet
    Away,
    /// the app's copy is older than the record (Bitwarden's own refusal)
    Stale,
    /// what was to be deleted is not what storage has by now
    Changed,
    /// a conflict copy is chosen between in the Passwords screen, not edited
    Conflict,
    Bad(String),
    Storage(String),
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::NotFound => f.write_str("Resource not found."),
            VaultError::Away => f.write_str("This entry is not on this device yet. It comes when Commonty's boxes answer."),
            VaultError::Stale => f.write_str("The client copy of this cipher is out of date. Resync the client and try again."),
            VaultError::Changed => f.write_str("It was changed on another device. Nothing was deleted: look at it again first."),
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
    pub(crate) version: Option<String>,
    // the name it was saved with: `record`'s says that it is a copy
    pub(crate) name: String,
}

/// The index of the member's records while Passwords is open
#[derive(Debug, Default, Clone)]
pub struct Vault {
    pub items: BTreeMap<String, Value>,
    pub folders: BTreeMap<String, Value>,
    pub copies: BTreeMap<String, Copy>,
    // the version of each item as read or last saved, by its id
    pub(crate) versions: BTreeMap<String, String>,
    /// Sends made here or in an app (`sends/<id>.json`, plain)
    pub sends: BTreeMap<String, Value>,
    /// Emergency access grants made by this member (`emergency/<id>.json`)
    pub grants: BTreeMap<String, Value>,
    /// the account's revision date: moved on every change, local or synced
    pub revision: i64,
    // when a version that empties Trash first saw an entry there
    // (`trash/<id>.json`, one file for what one look found), by the file's id
    seen: BTreeMap<String, Vec<Value>>,
    // the other version of a Send two devices changed: with the later day it keeps it
    send_copies: Vec<Value>,
    // when a Send was first seen at a confirmed time (`sends-seen/<id>.json`, as `trash/`)
    sends_seen: BTreeMap<String, Vec<Value>>,
    /// files that were not records (reported, never shown)
    pub skipped: Vec<String>,
    /// records whose newest version is not on this device yet, by their file.
    /// One read here before stays in the index as it was, by its version
    pub away: BTreeMap<String, Away>,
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
            if let Some(away) = s.away {
                if kind != "files" {
                    v.away.insert(s.name, away);
                }
                continue;
            }
            match (kind, &s.conflict) {
                ("items", None) => match parse_record(&s, "items") {
                    Some(r) => {
                        let id = r["id"].as_str().unwrap_or_default().to_string();
                        v.versions.extend(s.version.clone().map(|ver| (id.clone(), ver)));
                        v.items.insert(id, r);
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("items", Some(device)) => match parse_record(&s, "items") {
                    Some(mut r) => {
                        let id = conflict_id(&s.name, s.version.as_deref().unwrap_or(device));
                        let date = r.get("revisionDate").and_then(Value::as_str).unwrap_or("").get(..10).unwrap_or("").to_string();
                        let name = r.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        r["id"] = id.clone().into();
                        r["name"] = format!("{name} (conflict, {device}, {date})").into();
                        v.copies.insert(id, Copy { record: r, of: s.name.clone(), device: device.clone(), version: s.version.clone(), name });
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
                ("sends", None) => match parse_record(&s, "sends") {
                    Some(r) => {
                        v.sends.insert(r["id"].as_str().unwrap_or_default().to_string(), r);
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("sends", Some(_)) => v.send_copies.extend(parse_record(&s, "sends")),
                ("sends-seen", None) => match parse_record(&s, "sends-seen") {
                    Some(r) => {
                        v.sends_seen.insert(r["id"].as_str().unwrap_or_default().to_string(), r["seen"].as_array().cloned().unwrap_or_default());
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("sends-seen", Some(_)) => {}
                ("emergency", None) => match parse_record(&s, "emergency") {
                    Some(r) => {
                        v.grants.insert(r["id"].as_str().unwrap_or_default().to_string(), r);
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                ("emergency", Some(_)) => {}
                ("trash", None) => match parse_record(&s, "trash") {
                    Some(r) => {
                        v.seen.insert(r["id"].as_str().unwrap_or_default().to_string(), r["seen"].as_array().cloned().unwrap_or_default());
                    }
                    None => v.skipped.push(s.name.clone()),
                },
                // each is written once under an id of its own: there is no second version
                ("trash", Some(_)) => {}
                // attachments are read when asked for, never indexed
                ("files", _) => {}
                _ => v.skipped.push(s.name.clone()),
            }
        }
        Ok(v)
    }

    /// Whether `other` was read from the very same versions
    pub fn same_versions(&self, other: &Vault) -> bool {
        self.versions == other.versions && self.seen == other.seen && self.sends_seen == other.sends_seen && self.send_copies == other.send_copies && self.copies.keys().eq(other.copies.keys()) && self.away == other.away
    }

    /// Read again: what is away now and was in `self` stays as it was, so that
    /// nobody takes it for deleted. An entry stays with its version, so an edit
    /// of it lands beside the newer one, never over it
    pub fn again(&self, store: &dyn Store) -> Result<Vault, String> {
        let mut fresh = Vault::load(store)?;
        for file in fresh.away.keys().cloned().collect::<Vec<_>>() {
            let Some((kind, id)) = file.strip_suffix(".json").and_then(|f| f.split_once('/')) else { continue };
            let id = id.to_string();
            fn keep<T: Clone>(old: &BTreeMap<String, T>, new: &mut BTreeMap<String, T>, id: &str) {
                if let Some(r) = old.get(id) {
                    new.entry(id.to_string()).or_insert_with(|| r.clone());
                }
            }
            match kind {
                "items" if !fresh.items.contains_key(&id) => {
                    keep(&self.items, &mut fresh.items, &id);
                    keep(&self.versions, &mut fresh.versions, &id);
                }
                "folders" => keep(&self.folders, &mut fresh.folders, &id),
                "sends" => keep(&self.sends, &mut fresh.sends, &id),
                "emergency" => keep(&self.grants, &mut fresh.grants, &id),
                "trash" => keep(&self.seen, &mut fresh.seen, &id),
                "sends-seen" => keep(&self.sends_seen, &mut fresh.sends_seen, &id),
                _ => {}
            }
        }
        Ok(fresh)
    }

    /// Whether an entry was deleted, as far as this device knows
    pub fn is_gone(&self, id: &str) -> bool {
        !self.items.contains_key(id) && self.no_item(id) == VaultError::NotFound
    }

    /// The entries and folders whose newest version is not here yet, for a
    /// person: the name where one is known, and when it was written
    pub fn told_away(&self) -> Vec<Value> {
        let shown = self.away.iter().filter(|(f, _)| f.starts_with("items/") || f.starts_with("folders/"));
        shown.map(|(f, a)| json!({ "folder": f.starts_with("folders/"), "name": a.name, "at": a.at })).collect()
    }

    // an entry this index does not have: gone, or only not here yet
    fn no_item(&self, id: &str) -> VaultError {
        if self.away.contains_key(&format!("items/{id}.json")) { VaultError::Away } else { VaultError::NotFound }
    }

    /// Read again from storage; whether it could be. The revision only goes on
    pub fn reread(&mut self, store: &dyn Store) -> bool {
        let Ok(mut fresh) = self.again(store) else { return false };
        fresh.revision = now_ms().max(self.revision + 1);
        *self = fresh;
        true
    }

    pub(crate) fn touch(&mut self) -> i64 {
        // strictly later than before, so an app that missed a change sees it
        self.revision = now_ms().max(self.revision + 1);
        self.revision
    }

    fn save_item(&mut self, store: &dyn Store, mut record: Value) -> Result<Value, VaultError> {
        let id = record["id"].as_str().unwrap_or_default().to_string();
        let now = self.touch();
        record["revisionDate"] = iso(now).into();
        let bytes = serde_json::to_vec(&record).map_err(|e| VaultError::Bad(e.to_string()))?;
        let made_from = self.versions.get(&id).map(String::as_str);
        match store.put_on(&format!("items/{id}.json"), &bytes, made_from).map_err(VaultError::Storage)? {
            Some(v) => self.versions.insert(id.clone(), v),
            None => self.versions.remove(&id),
        };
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

    // a folder there is; one that is gone, as another device deleted it, is no
    // folder: the entry is saved all the same, and in none
    pub(crate) fn settle_folder(&self, r: &mut Value) -> Result<(), VaultError> {
        match r.get("folderId") {
            None | Some(Value::Null) => Ok(()),
            Some(Value::String(f)) if self.folders.contains_key(f) || self.away.contains_key(&format!("folders/{f}.json")) => Ok(()),
            Some(Value::String(f)) if valid_id(f) => {
                r["folderId"] = Value::Null;
                Ok(())
            }
            _ => Err(VaultError::Bad("no such folder".into())),
        }
    }

    /// A new item from an opened record; `id` given by an import keeps it
    pub fn create(&mut self, store: &dyn Store, mut record: Value) -> Result<Value, VaultError> {
        Self::check_record(&record)?;
        self.settle_folder(&mut record)?;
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
        let old = self.items.get(id).ok_or_else(|| self.no_item(id))?.clone();
        Self::check_record(&record)?;
        self.settle_folder(&mut record)?;
        Self::seen_newest(&old, last_known)?;
        record["id"] = id.into();
        keep_highest_counters(&old, &mut record);
        for keep in ["creationDate", "deletedDate", crate::cipher::ATTACHMENTS] {
            record[keep] = old.get(keep).cloned().unwrap_or(Value::Null);
        }
        self.save_item(store, record)
    }

    /// Whether the app that changes an item had seen the version that is there
    pub fn seen_newest(there: &Value, last_known: Option<&str>) -> Result<(), VaultError> {
        let Some(known) = last_known else { return Ok(()) };
        let known = parse_iso(known).ok_or_else(|| VaultError::Bad("a bad date".into()))?;
        let current = there.get("revisionDate").and_then(Value::as_str).and_then(parse_iso).unwrap_or(0);
        if known.div_euclid(1000) < current.div_euclid(1000) {
            return Err(VaultError::Stale);
        }
        Ok(())
    }

    /// The version of the entry `id` there is now, where the store has versions
    pub fn version(&self, id: &str) -> Option<&str> {
        self.versions.get(id).map(String::as_str)
    }

    /// The entry `id` as it was in `version`: what a form opened from it began with
    pub fn as_opened(&self, store: &dyn Store, id: &str, version: &str) -> Option<Value> {
        if self.version(id) == Some(version) {
            return self.items.get(id).cloned();
        }
        let all = store.earlier(&format!("items/{id}.json"), 100).ok()?;
        serde_json::from_slice(&all.into_iter().find(|(v, ..)| v == version)?.2).ok()
    }

    /// A change made to `before`, the entry as it was in `version`, while
    /// another version took its place, by whatever clock: it is saved beside
    /// that one, both are kept, and a person chooses (versions.rs)
    pub fn save_beside(&mut self, store: &dyn Store, id: &str, before: &Value, mut record: Value, version: &str) -> Result<Value, VaultError> {
        Self::check_record(&record)?;
        self.settle_folder(&mut record)?;
        record["id"] = id.into();
        keep_highest_counters(before, &mut record);
        for keep in ["creationDate", "deletedDate", crate::cipher::ATTACHMENTS] {
            record[keep] = before.get(keep).cloned().unwrap_or(Value::Null);
        }
        record["revisionDate"] = iso(self.touch()).into();
        let bytes = serde_json::to_vec(&record).map_err(|e| VaultError::Bad(e.to_string()))?;
        store.put_on(&format!("items/{id}.json"), &bytes, Some(version)).map_err(VaultError::Storage)?;
        self.reread(store);
        Ok(record)
    }

    /// Only the folder and favourite (`/partial`)
    pub fn partial(&mut self, store: &dyn Store, id: &str, folder: Option<String>, favorite: bool) -> Result<Value, VaultError> {
        let mut r = self.items.get(id).ok_or_else(|| self.no_item(id))?.clone();
        r["folderId"] = folder.map(Value::from).unwrap_or(Value::Null);
        r["favorite"] = favorite.into();
        self.settle_folder(&mut r)?;
        self.save_item(store, r)
    }

    /// Into the trash, or back out of it
    pub fn trash(&mut self, store: &dyn Store, id: &str, trashed: bool) -> Result<Value, VaultError> {
        let mut r = self.items.get(id).ok_or_else(|| self.no_item(id))?.clone();
        r["deletedDate"] = if trashed { iso(now_ms()).into() } else { Value::Null };
        self.save_item(store, r)
    }

    /// Gone: the file is deleted (storage keeps its history under its
    /// retention). Only the version that was read: one changed since on another
    /// device stays, and is read again. Its attachments' files stay for now:
    /// another device may still name them (`unnamed`)
    pub fn purge(&mut self, store: &dyn Store, id: &str) -> Result<(), VaultError> {
        if let Some(c) = self.copies.get(id) {
            // a conflict copy deleted from an app: the copy goes, the item stays
            let version = c.version.clone().unwrap_or_default();
            if !store.delete_version(&c.of, &version).map_err(VaultError::Storage)? {
                self.reread(store);
                return Err(VaultError::Changed);
            }
            self.copies.remove(id);
            self.touch();
            return Ok(());
        }
        if !self.items.contains_key(id) {
            return Err(self.no_item(id));
        }
        let name = format!("items/{id}.json");
        let gone_now = match self.versions.get(id) {
            Some(v) => store.delete_version(&name, v),
            None => store.delete(&name).map(|()| true),
        };
        if !gone_now.map_err(VaultError::Storage)? {
            self.reread(store);
            return Err(VaultError::Changed);
        }
        self.items.remove(id);
        self.versions.remove(id);
        self.touch();
        Ok(())
    }

    /// An attachment added from memory: the plain file first, then the record that lists
    /// it, so a record never lists a file that is not there
    pub fn add_attachment(&mut self, store: &dyn Store, item: &str, att: &str, name: &str, plain: &[u8]) -> Result<Value, VaultError> {
        if plain.len() as u64 > MOST_HELD {
            return Err(VaultError::Bad(format!("a file this window adds is at most {} MB", MOST_HELD / 1_048_576)));
        }
        self.check_attachment(item, att, name)?;
        store.put(&file_name(item, att), plain).map_err(VaultError::Storage)?;
        self.add_attachment_record(store, item, att, name, plain.len() as u64)
    }

    /// Whether this attachment may be added to this item
    pub fn check_attachment(&self, item: &str, att: &str, name: &str) -> Result<(), VaultError> {
        if self.copies.contains_key(item) {
            return Err(VaultError::Conflict);
        }
        let r = self.items.get(item).ok_or_else(|| self.no_item(item))?;
        if !valid_attachment_id(att) {
            return Err(VaultError::Bad("a bad attachment id".into()));
        }
        if name.is_empty() || name.len() > 1000 {
            return Err(VaultError::Bad("an attachment has a name".into()));
        }
        let list = attachments(r);
        if list.len() >= 100 || list.iter().any(|a| a["id"] == att) {
            return Err(VaultError::Bad("too many attachments, or this one is there".into()));
        }
        Ok(())
    }

    /// The record that lists an attachment whose file is already stored (`attachment_file`): a
    /// file that cannot be listed is taken off again. The upload by a Bitwarden app writes
    /// the file without holding the vault, and lists it here
    pub fn add_attachment_record(&mut self, store: &dyn Store, item: &str, att: &str, name: &str, size: u64) -> Result<Value, VaultError> {
        let listed = (|| {
            self.check_attachment(item, att, name)?;
            if size > MOST_ATTACHMENT {
                return Err(VaultError::Bad(format!("an attachment is at most {} MB", MOST_ATTACHMENT / 1_048_576)));
            }
            let mut r = self.items.get(item).ok_or_else(|| self.no_item(item))?.clone();
            let mut list = attachments(&r);
            list.push(json!({ "id": att, "fileName": name, "size": size }));
            r[crate::cipher::ATTACHMENTS] = Value::Array(list);
            self.save_item(store, r)
        })();
        if listed.is_err() {
            let _ = store.delete(&file_name(item, att));
        }
        listed
    }

    /// Where an attachment's plain file is kept
    pub fn attachment_file(item: &str, att: &str) -> String {
        file_name(item, att)
    }

    /// An attachment's name and size, from its record
    pub fn attachment_info(&self, item: &str, att: &str) -> Option<(String, u64)> {
        let (r, _) = self.item(item)?;
        let a = attachments(&r).into_iter().find(|a| a["id"] == att)?;
        Some((a["fileName"].as_str().unwrap_or_default().to_string(), a["size"].as_u64().unwrap_or(0)))
    }

    /// An attachment taken off its record. The file stays for now, as in `purge`
    pub fn remove_attachment(&mut self, store: &dyn Store, item: &str, att: &str) -> Result<Value, VaultError> {
        if self.copies.contains_key(item) {
            return Err(VaultError::Conflict);
        }
        let mut r = self.items.get(item).ok_or_else(|| self.no_item(item))?.clone();
        let list = attachments(&r);
        if !list.iter().any(|a| a["id"] == att) {
            return Err(VaultError::NotFound);
        }
        let rest: Vec<Value> = list.into_iter().filter(|a| a["id"] != att).collect();
        r[crate::cipher::ATTACHMENTS] = if rest.is_empty() { Value::Null } else { Value::Array(rest) };
        self.save_item(store, r)
    }

    /// The files the entries name, Trash and conflict copies too
    pub fn files_named(&self) -> Vec<String> {
        let copies = self.copies.values().filter_map(|c| Some((c.of.strip_prefix("items/")?.strip_suffix(".json")?, &c.record)));
        (self.items.iter().map(|(id, r)| (id.as_str(), r)).chain(copies))
            .flat_map(|(id, r)| attachments(r).into_iter().filter_map(|a| a["id"].as_str().filter(|a| valid_attachment_id(a)).map(|a| file_name(id, a))).collect::<Vec<_>>())
            .collect()
    }

    /// An attachment's name and its plain bytes
    pub fn attachment(&self, store: &dyn Store, item: &str, att: &str) -> Result<(String, Vec<u8>), VaultError> {
        let (r, _) = self.item(item).ok_or(VaultError::NotFound)?;
        let a = attachments(&r).into_iter().find(|a| a["id"] == att).ok_or(VaultError::NotFound)?;
        if a["size"].as_u64().unwrap_or(0) > MOST_HELD {
            return Err(VaultError::Bad(format!("a file over {} MB is for a Bitwarden app: this window does not hold it", MOST_HELD / 1_048_576)));
        }
        // a second version's files are those of the entry it is of
        let of = self.copies.get(item).and_then(|c| c.of.strip_prefix("items/")?.strip_suffix(".json")).unwrap_or(item);
        let bytes = store.get(&file_name(of, att)).map_err(VaultError::Storage)?;
        Ok((a["fileName"].as_str().unwrap_or("attachment").to_string(), bytes))
    }

    // when `id` was moved to Trash, if it goes from there by itself: not while
    // another device's version of it waits for the person, nor with a date
    // that cannot be read
    fn trashed_at(&self, id: &str) -> Option<i64> {
        let at = self.items.get(id)?.get("deletedDate")?.as_str().and_then(parse_iso)?;
        let of = format!("items/{id}.json");
        (!self.copies.values().any(|c| c.of == of)).then_some(at)
    }

    // whether a note is of `id` as it is now: any change of the entry since, by
    // any version of Commonty, starts its days again
    fn is_of(&self, note: &Value, id: &str) -> bool {
        note["item"] == id && self.items.get(id).is_some_and(|r| r["revisionDate"].is_string() && r["revisionDate"] == note["revisionDate"])
    }

    // a note from a time that cannot be true, before the entry was made or
    // later than `now`, is none (five minutes: two clocks are never quite one)
    fn first_seen(&self, id: &str, now: i64) -> Option<i64> {
        let made = self.items.get(id)?["creationDate"].as_str().and_then(parse_iso).filter(|t| *t <= now);
        (self.seen.values().flatten().filter(|n| self.is_of(n, id)).filter_map(|n| n["at"].as_i64()))
            .filter(|at| *at <= now.saturating_add(NEAR) && made.is_none_or(|t| *at >= t.saturating_sub(NEAR)))
            .min()
    }

    /// When an entry in Trash goes for good, in milliseconds since 1970: 30
    /// days after it was moved there or was first seen there by a version that
    /// empties Trash, whichever is later. None: it does not go by itself
    pub fn goes_at(&self, id: &str) -> Option<i64> {
        self.goes_by(id, now_ms())
    }

    fn goes_by(&self, id: &str, now: i64) -> Option<i64> {
        let trashed = self.trashed_at(id)?;
        Some(trashed.max(self.first_seen(id, now).unwrap_or(now)).saturating_add(TRASH_MS))
    }

    /// The entries whose time in Trash is over: they go (`Api::empty_trash`).
    /// Never one that is seen there for the first time. `now`: a confirmed
    /// time, never only this device's clock
    pub fn long_in_trash(&self, now: i64) -> Vec<String> {
        self.items.keys().filter(|id| self.first_seen(id, now).is_some() && self.goes_by(id, now).is_some_and(|t| t < now)).cloned().collect()
    }

    /// Notes what is seen in Trash for the first time, and drops notes of what
    /// is there no more. A new file each time, never one changed: two devices
    /// that look at once leave no conflict. `now`: a confirmed time
    pub fn note_trash(&mut self, store: &dyn Store, now: i64) -> Result<(), VaultError> {
        let new: Vec<Value> = (self.items.iter())
            .filter(|(id, _)| self.trashed_at(id).is_some() && self.first_seen(id, now).is_none())
            .map(|(id, r)| json!({ "item": id, "revisionDate": r["revisionDate"], "at": now }))
            .collect();
        let over: Vec<String> = (self.seen.iter())
            .filter(|(_, notes)| !notes.iter().any(|n| n["item"].as_str().is_some_and(|id| self.trashed_at(id).is_some() && self.is_of(n, id))))
            .map(|(file, _)| file.clone())
            .collect();
        write_notes(store, "trash", &mut self.seen, new, over)
    }

    fn every_send(&self) -> impl Iterator<Item = &Value> {
        self.sends.values().chain(&self.send_copies)
    }

    fn send_seen(&self, r: &Value, now: i64) -> Option<i64> {
        (self.sends_seen.values().flatten().filter(|n| is_of_send(n, r)).filter_map(|n| n["at"].as_i64())).filter(|at| *at <= now.saturating_add(NEAR)).min()
    }

    // When a Send goes, in milliseconds since 1970: on the day chosen for it, and
    // never before as many days as were chosen have passed since it was first seen
    // at a confirmed time. The day itself was set by the clock of whoever made it.
    // None: not seen so yet, or it has no day
    fn send_goes_at(&self, r: &Value, now: i64) -> Option<i64> {
        Some(day_of(r, now)?.max(self.send_seen(r, now)?.saturating_add(days_of(r))))
    }

    /// Whether a Send there is was never seen at a confirmed time
    pub fn new_sends(&self, now: i64) -> bool {
        self.every_send().any(|r| day_of(r, now).is_some() && self.send_seen(r, now).is_none())
    }

    /// Whether a Send's time is over
    pub fn past_sends(&self, now: i64) -> bool {
        self.sends.values().any(|r| self.send_goes_at(r, now).is_some_and(|t| t < now))
    }

    /// Notes the Sends seen for the first time, as `note_trash` does for Trash.
    /// `now`: a confirmed time
    pub fn note_sends(&mut self, store: &dyn Store, now: i64) -> Result<(), VaultError> {
        let new: Vec<Value> = (self.every_send())
            .filter(|r| r["revisionDate"].is_string() && day_of(r, now).is_some() && self.send_seen(r, now).is_none())
            .map(|r| json!({ "send": r["id"], "revisionDate": r["revisionDate"], "at": now }))
            .collect();
        let over: Vec<String> = (self.sends_seen.iter())
            .filter(|(_, notes)| !notes.iter().any(|n| self.every_send().any(|r| is_of_send(n, r))))
            .map(|(file, _)| file.clone())
            .collect();
        write_notes(store, "sends-seen", &mut self.sends_seen, new, over)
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

    /// A Send kept (new or changed); its revision date moves
    pub fn save_send(&mut self, store: &dyn Store, mut record: Value) -> Result<Value, VaultError> {
        let id = record["id"].as_str().filter(|i| valid_id(i)).ok_or_else(|| VaultError::Bad("a Send has an id".into()))?.to_string();
        let now = self.touch();
        record["revisionDate"] = iso(now).into();
        store.put(&format!("sends/{id}.json"), &serde_json::to_vec(&record).map_err(|e| VaultError::Bad(e.to_string()))?).map_err(VaultError::Storage)?;
        self.sends.insert(id, record.clone());
        Ok(record)
    }

    /// A grant kept (new, or its wait changed)
    pub fn save_grant(&mut self, store: &dyn Store, record: Value) -> Result<Value, VaultError> {
        let id = record["id"].as_str().filter(|i| valid_id(i)).ok_or_else(|| VaultError::Bad("a grant has an id".into()))?.to_string();
        store.put(&format!("emergency/{id}.json"), &serde_json::to_vec(&record).map_err(|e| VaultError::Bad(e.to_string()))?).map_err(VaultError::Storage)?;
        self.grants.insert(id, record.clone());
        self.touch();
        Ok(record)
    }

    pub fn delete_grant(&mut self, store: &dyn Store, id: &str) -> Result<(), VaultError> {
        if !self.grants.contains_key(id) {
            return Err(VaultError::NotFound);
        }
        store.delete(&format!("emergency/{id}.json")).map_err(VaultError::Storage)?;
        self.grants.remove(id);
        self.touch();
        Ok(())
    }

    /// A Send gone, with its sealed file
    pub fn delete_send(&mut self, store: &dyn Store, id: &str) -> Result<Value, VaultError> {
        let gone = self.sends.get(id).cloned().ok_or(VaultError::NotFound)?;
        store.delete(&format!("sends/{id}.json")).map_err(VaultError::Storage)?;
        let _ = store.delete(&format!("files/sends/{id}"));
        let _ = store.delete(&format!("files/sends/{id}.pub"));
        self.sends.remove(id);
        self.touch();
        Ok(gone)
    }

    /// The Sends whose time is over (`send_goes_at`) deleted, but for those of `open`, whose
    /// link still opens; true when any went. Each is read again first: one that
    /// any device gave a later day stays, and only the versions that were read
    /// go. Its sealed file goes later, by itself (app/passwords, `let_files_go`).
    /// `now`: a confirmed time, never only this device's clock
    pub fn delete_past_sends(&mut self, store: &dyn Store, now: i64, open: &dyn Fn(&str) -> bool) -> Result<bool, VaultError> {
        let past: Vec<String> = self.sends.iter().filter(|(id, r)| self.send_goes_at(r, now).is_some_and(|t| t < now) && !open(id)).map(|(id, _)| id.clone()).collect();
        if past.is_empty() {
            return Ok(false);
        }
        let stored = store.load().map_err(VaultError::Storage)?;
        let mut any = false;
        for id in past {
            let name = format!("sends/{id}.json");
            let there: Vec<&Stored> = stored.iter().filter(|s| s.name == name).collect();
            if there.is_empty() || !there.iter().all(|s| parse_record(s, "sends").is_some_and(|r| self.send_goes_at(&r, now).is_some_and(|t| t < now))) {
                continue;
            }
            let mut gone = true;
            for s in there {
                gone &= match &s.version {
                    Some(v) => store.delete_version(&name, v),
                    None => store.delete(&name).map(|()| true),
                }
                .map_err(VaultError::Storage)?;
            }
            if gone {
                self.sends.remove(&id);
                self.touch();
                any = true;
            }
        }
        Ok(any)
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

/// A stored file read from its start, a piece at a time: never more than a piece in memory, and
/// the store free between pieces (a slow reader holds nothing up)
pub struct StoredFile {
    store: std::sync::Arc<dyn Store>,
    name: String,
    at: u64,
    len: u64,
    piece: Vec<u8>,
    used: usize,
}

/// The size of a piece
const PIECE: usize = 4 * 1024 * 1024;

impl StoredFile {
    /// `len` bytes, as the record says: a file that is shorter is an error, never a short answer
    pub fn new(store: std::sync::Arc<dyn Store>, name: String, len: u64) -> StoredFile {
        StoredFile { store, name, at: 0, len, piece: Vec::new(), used: 0 }
    }
}

impl std::io::Read for StoredFile {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.used == self.piece.len() {
            if self.at >= self.len {
                return Ok(0);
            }
            let want = (self.len - self.at).min(PIECE as u64) as usize;
            self.piece = self.store.get_range(&self.name, self.at, want).map_err(std::io::Error::other)?;
            if self.piece.len() != want {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "a file shorter than its record says"));
            }
            self.at += want as u64;
            self.used = 0;
        }
        let n = out.len().min(self.piece.len() - self.used);
        out[..n].copy_from_slice(&self.piece[self.used..self.used + n]);
        self.used += n;
        Ok(n)
    }
}

/// Memory as a store, for tests and for the window's previews: the files, the
/// second versions beside them, and whether it takes nothing more (a full disk)
#[derive(Default)]
pub struct MemoryStore(pub std::sync::Mutex<BTreeMap<String, Vec<u8>>>, pub std::sync::Mutex<Vec<Stored>>, pub std::sync::atomic::AtomicBool);

impl Store for MemoryStore {
    fn load(&self) -> Result<Vec<Stored>, String> {
        let mut v: Vec<Stored> = self.0.lock().unwrap().iter().filter(|(n, _)| !n.starts_with("files/")).map(|(n, b)| Stored { name: n.clone(), bytes: b.clone(), conflict: None, version: None, away: None }).collect();
        v.extend(self.1.lock().unwrap().iter().cloned());
        Ok(v)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        // told to be a full disk
        if self.2.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("the disk is full".into());
        }
        self.0.lock().unwrap().insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".to_string())
    }
    // the copies have versions here, the files themselves none
    fn delete_version(&self, name: &str, version: &str) -> Result<bool, String> {
        let mut copies = self.1.lock().unwrap();
        let had = copies.len();
        copies.retain(|s| !(s.name == name && s.version.as_deref() == Some(version)));
        Ok(copies.len() < had)
    }
    fn delete(&self, name: &str) -> Result<(), String> {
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

    // a file is read from its store in pieces of at most `PIECE`, each asked on its own (the store
    // free between them), whole and in order; one shorter than its record says is an error
    #[test]
    fn a_stored_file_is_read_in_pieces() {
        struct Spy(MemoryStore, std::sync::Mutex<Vec<(u64, usize)>>);
        impl Store for Spy {
            fn load(&self) -> Result<Vec<Stored>, String> {
                self.0.load()
            }
            fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
                self.0.put(n, b)
            }
            fn delete(&self, n: &str) -> Result<(), String> {
                self.0.delete(n)
            }
            fn get(&self, _: &str) -> Result<Vec<u8>, String> {
                Err("never the whole file".into())
            }
            fn get_range(&self, n: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
                self.1.lock().unwrap().push((from, len));
                self.0.get_range(n, from, len)
            }
        }
        let spy = std::sync::Arc::new(Spy(MemoryStore::default(), Default::default()));
        let plain: Vec<u8> = (0..(2 * PIECE + 1000)).map(|i| (i % 249) as u8).collect();
        spy.put("files/a/b", &plain).unwrap();
        let mut got = Vec::new();
        StoredFile::new(spy.clone(), "files/a/b".into(), plain.len() as u64).read_to_end(&mut got).unwrap();
        assert!(got == plain);
        let asked = spy.1.lock().unwrap().clone();
        assert_eq!(asked, [(0, PIECE), (PIECE as u64, PIECE), (2 * PIECE as u64, 1000)]);
        // the record says more than the file holds
        let err = StoredFile::new(spy, "files/a/b".into(), plain.len() as u64 + 5).read_to_end(&mut Vec::new()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn passkey_counters_only_go_up() {
        let store = MemoryStore::default();
        let mut v = Vault::load(&store).unwrap();
        let pk = |id: &str, n: &str| json!({ "credentialId": id, "rpId": "x.example", "counter": n, "keyValue": "k" });
        let mut r = login("Site");
        r["login"]["fido2Credentials"] = json!([pk("a", "5"), pk("b", "1")]);
        let made = v.create(&store, r).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        // an app that was behind (a: 3), one that is ahead (b: 9), one that adds another
        let mut r2 = login("Site");
        r2["login"]["fido2Credentials"] = json!([pk("a", "3"), pk("b", "9"), pk("c", "0")]);
        let saved = v.update(&store, &id, r2, None).unwrap();
        let counters: Vec<(String, String)> = saved["login"]["fido2Credentials"].as_array().unwrap().iter().map(|c| (c["credentialId"].as_str().unwrap().into(), c["counter"].as_str().unwrap().into())).collect();
        assert_eq!(counters, [("a".into(), "5".into()), ("b".into(), "9".into()), ("c".into(), "0".into())]);
        // a passkey taken off stays off, and its counter does not come back
        let mut r3 = login("Site");
        r3["login"]["fido2Credentials"] = json!([pk("b", "9")]);
        let saved = v.update(&store, &id, r3, None).unwrap();
        assert_eq!(saved["login"]["fido2Credentials"].as_array().unwrap().len(), 1);
        // the stored record is what an app that loads again sees
        let again = Vault::load(&store).unwrap();
        assert_eq!(again.item(&id).unwrap().0["login"]["fido2Credentials"][0]["counter"], "9");
    }

    #[test]
    fn a_buffered_store_writes_once_and_reads_what_it_holds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(MemoryStore, AtomicUsize);
        impl Store for Counting {
            fn load(&self) -> Result<Vec<Stored>, String> { self.0.load() }
            fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
            fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
            fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
            fn apply(&self, changes: &[(String, Option<Vec<u8>>)]) -> Result<(), String> {
                self.1.fetch_add(1, Ordering::SeqCst);
                for (n, b) in changes {
                    match b { Some(b) => self.0.put(n, b)?, None => self.0.delete(n)? }
                }
                Ok(())
            }
        }
        let c = Counting(MemoryStore::default(), AtomicUsize::new(0));
        let b = Buffered::new(&c);
        let mut v = Vault::load(&b).unwrap();
        for i in 0..50 {
            v.create(&b, login(&format!("Site {i}"))).unwrap();
        }
        assert_eq!(c.0.load().unwrap().len(), 0, "nothing written yet");
        assert_eq!(c.1.load(Ordering::SeqCst), 0);
        b.flush().unwrap();
        assert_eq!((c.0.load().unwrap().len(), c.1.load(Ordering::SeqCst)), (50, 1), "50 items, one write");
        // a file written and deleted before the flush is never written
        b.put("items/zz.json", b"x").unwrap();
        assert_eq!(b.get("items/zz.json").unwrap(), b"x");
        b.delete("items/zz.json").unwrap();
        assert!(b.get("items/zz.json").is_err());
        b.flush().unwrap();
        assert!(c.0.get("items/zz.json").is_err());
        b.flush().unwrap();
        assert_eq!(c.1.load(Ordering::SeqCst), 2, "an empty flush writes nothing");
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
        for same in ["2026-12-25T17:28:32.123+00:00", "2026-12-25T19:28:32.123+02:00", "2026-12-25T11:58:32.123-05:30"] {
            assert_eq!(parse_iso(same), Some(1_798_219_712_123), "{same}");
        }
        assert!(["2026-12-25T17:28:32+", "2026-12-25T17:28:32+0000", "2026-12-25T17:28:32+24:00"].iter().all(|bad| parse_iso(bad).is_none()));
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
        store.1.lock().unwrap().push(Stored { name: format!("items/{id}.json"), bytes: theirs.to_string().into_bytes(), conflict: Some("phone".into()), version: Some("p:1".into()), away: None });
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

    // a store some of whose records have not reached this device
    struct Partly(MemoryStore, std::sync::Mutex<Vec<String>>);
    impl Store for Partly {
        fn load(&self) -> Result<Vec<Stored>, String> {
            let away = self.1.lock().unwrap();
            Ok(self.0.load()?.into_iter().map(|mut s| {
                if away.contains(&s.name) {
                    s.bytes.clear();
                    s.away = Some(Away { name: Some("Bank".into()), at: 1 });
                }
                s
            }).collect())
        }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
            self.0.put(name, bytes)
        }
        fn delete(&self, name: &str) -> Result<(), String> {
            self.0.delete(name)
        }
        fn get(&self, name: &str) -> Result<Vec<u8>, String> {
            self.0.get(name)
        }
    }

    #[test]
    fn a_record_that_is_away_is_named_and_the_rest_opens() {
        let store = Partly(MemoryStore::default(), Default::default());
        let mut v = Vault::load(&store).unwrap();
        let folder = v.save_folder(&store, None, "Work").unwrap()["id"].as_str().unwrap().to_string();
        let mut login = |name: &str| v.create(&store, json!({ "type": 1, "name": name, "folderId": folder })).unwrap()["id"].as_str().unwrap().to_string();
        let (bank, shop) = (login("Bank"), login("Shop"));
        *store.1.lock().unwrap() = vec![format!("items/{bank}.json"), format!("folders/{folder}.json")];
        // opened with it away: the rest is there, it is named, never taken for deleted
        let mut fresh = Vault::load(&store).unwrap();
        assert_eq!(fresh.items.keys().collect::<Vec<_>>(), [&shop]);
        assert!(fresh.told_away().contains(&json!({ "folder": false, "name": "Bank", "at": 1 })));
        assert!(!fresh.is_gone(&bank));
        let bank_now = json!({ "type": 1, "name": "Bank", "folderId": folder });
        assert_eq!(fresh.update(&store, &bank, bank_now, None), Err(VaultError::Away));
        assert_eq!(fresh.trash(&store, &bank, true), Err(VaultError::Away));
        assert_eq!(fresh.purge(&store, &bank), Err(VaultError::Away));
        // one in a folder that is away is saved, and stays in it
        assert_eq!(fresh.update(&store, &shop, json!({ "type": 1, "name": "Shop 2", "folderId": folder }), None).unwrap()["folderId"], folder.as_str());
        // open already when it goes away: it stays as it was, and is still named
        assert!(v.reread(&store));
        assert_eq!((v.items.len(), v.folders.len(), v.away.len()), (2, 1, 2));
        store.1.lock().unwrap().clear();
        assert!(fresh.reread(&store));
        assert_eq!((fresh.items.len(), fresh.folders.len(), fresh.away.len()), (2, 1, 0));
    }

    // Threat: another device gave the Send a later day, and that version is not here
    // yet: what this device still knows of it is no reason to delete it
    #[test]
    fn a_send_whose_newest_version_is_away_stays() {
        let store = Partly(MemoryStore::default(), Default::default());
        let id = crate::keys::uuid();
        let now = now_ms();
        let day = 86_400_000;
        let send = json!({ "id": id, "type": 0, "name": "x", "text": "t", "revisionDate": iso(now - 9 * day), "deletionDate": iso(now - 2 * day) });
        store.put(&format!("sends/{id}.json"), send.to_string().as_bytes()).unwrap();
        let mut v = Vault::load(&store).unwrap();
        v.note_sends(&store, now - 8 * day).unwrap();
        let file = store.load().unwrap().into_iter().find(|s| s.name.starts_with("sends-seen/")).unwrap().name;
        *store.1.lock().unwrap() = vec![format!("sends/{id}.json"), file];
        assert!(v.reread(&store));
        assert!(v.past_sends(now), "known as it was, and since when");
        assert!(!v.delete_past_sends(&store, now, &|_| false).unwrap());
        store.1.lock().unwrap().clear();
        assert!(v.reread(&store));
        assert!(v.delete_past_sends(&store, now, &|_| false).unwrap(), "here again, and its day is still over");
        assert!(store.load().unwrap().iter().all(|s| !s.name.starts_with("sends/")));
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
