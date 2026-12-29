//! Password folders shared in an organisation or a family (passwords.md,
//! Sharing, organisations and other people's keys). A folder is a shared
//! space like an album: its members are the record's grants on it, its keys
//! and its boxes the shared content's own (commonty_app_device::shared). What
//! is here is only how one is kept in it: `name`, and an entry per file.
//!
//! What was last read is kept on this device, sealed to its key, so the
//! folders are there at once and without a network. It goes with the grant,
//! with Passwords turned off and with the account on this device
use commonty_accounts_core::access::{allows, same_where, Rung, Where};
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::{service_name, PASSWORDS};
use commonty_app_core::org::Org;
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::OfSitting;
use commonty_app_org::prelude::*;
use commonty_passwords::sharing::{check, Folder, Rung as May, Shared};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use crate::passwords::Shell;

const KEPT: &str = "passwords-shared";
const AAD: &[u8] = b"commonty passwords shared folders";
const NAME: &str = "name";
const ITEMS: &str = "items/";
// a folder's entries, and one entry's size: far over what a person has
const MOST: usize = 5_000;
// and the most one takes: the space's own list of its files (16 MB) holds
// about 5000 entries, some with more of them than others
const TAKES: usize = 4_000;
const MOST_BYTES: u64 = 1 << 20;

/// One folder as last read: its id (the record and the thing), its name, whose
/// it is, what this account may do, and its entries' files
type Kept = Value;

// None: not read from this device's copy yet in this sitting
#[derive(Default)]
struct Mem(Option<Vec<Kept>>);
impl OfSitting for Mem {
    const APP: &'static str = "passwords";
}

// one reading at a time: two would each keep what the other did not see
static READING: Mutex<()> = Mutex::new(());

pub fn is_one(ns: &Namespace) -> bool {
    ns.service == service_name(PASSWORDS)
}

// how often the copy was removed: what was being read then is not written after it
static GONE: Mutex<u64> = Mutex::new(0);
fn gone() -> std::sync::MutexGuard<'static, u64> {
    GONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The copy kept here goes
pub fn drop_all(dir: &Path) {
    let mut times = gone();
    *times += 1;
    let _ = std::fs::remove_dir_all(dir.join(KEPT));
}

/// Passwords turned off: nothing of them stays, on the disk or in memory
pub fn forget(d: &Device) {
    let _ = d.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.0 = None));
    drop_all(&d.dir);
}

fn id_of(ns: &Namespace) -> String {
    format!("{}{}", ns.record, ns.thing)
}

fn space_of(id: &str) -> Result<Namespace, String> {
    if id.len() != 128 || !id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        return Err("no such folder".into());
    }
    let ns = Namespace { record: id[..64].into(), service: service_name(PASSWORDS).into(), thing: id[64..].into() };
    ns.parsed().map_err(|e| e.message())?;
    Ok(ns)
}

fn file_of(item: &str) -> Result<String, String> {
    if item.is_empty() || item.len() > 64 || !item.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("no such item".into());
    }
    Ok(format!("{ITEMS}{item}.json"))
}

fn path(d: &Device) -> PathBuf {
    d.dir.join(KEPT).join("folders.sealed")
}

/// The folders as last read: from memory, else from this device's copy
pub fn kept(d: &Device) -> Vec<Kept> {
    let Some(s) = d.this_sitting() else { return vec![] };
    if let Some(Some(v)) = s.memory(|m: &mut Mem| m.0.clone()) {
        return v;
    }
    let read = || -> Option<Vec<Kept>> {
        let sealed = commonty_storage::kept::read(&path(d)).ok()??;
        let key = d.with_client(|c| commonty_storage::keys::key_in(&d.dir.join(KEPT), c.device_key().as_ref()).map_err(|e| e.to_string())).ok()?;
        serde_json::from_slice(&Zeroizing::new(commonty_storage::crypto::open(&key, AAD, &sealed).ok()?)).ok()
    };
    let v = read().unwrap_or_default();
    s.memory(|m: &mut Mem| m.0.get_or_insert(v).clone()).unwrap_or_default()
}

fn keep(d: &Device, folders: Vec<Kept>, since: u64) -> Result<(), String> {
    let times = gone();
    if *times != since {
        return Err("the folders were removed from this device meanwhile".into());
    }
    let s = d.this_sitting().ok_or("locked")?;
    let plain = Zeroizing::new(serde_json::to_vec(&folders).map_err(|e| e.to_string())?);
    s.memory(|m: &mut Mem| m.0 = Some(folders)).ok_or("locked")?;
    let dir = d.dir.join(KEPT);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let key = d.with_client(|c| commonty_storage::keys::key_in(&dir, c.device_key().as_ref()).map_err(|e| e.to_string()))?;
    let tmp = path(d).with_extension("tmp");
    std::fs::write(&tmp, commonty_storage::crypto::seal(&key, AAD, &plain).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path(d)).map_err(|e| e.to_string())
}

// An entry as its file says it: its file names it, so one under another's name is
// nobody's, and it has the shape Passwords reads
fn entry(file: &str, bytes: &[u8]) -> Result<Value, String> {
    let r = serde_json::from_slice::<Value>(bytes).map_err(|_| "not an entry")?;
    if r["id"].as_str().and_then(|i| file_of(i).ok()).as_deref() != Some(file) {
        return Err("not the entry its file names".into());
    }
    check(&r).map(|_| r)
}

// One folder read from its boxes. An entry read before is taken again by its
// size and time, unless it was written about when it was read: within two
// seconds another could have the same. One that cannot be fetched just now stays
// as it was read before; one that is no entry is left out, and counted
fn read(d: &Device, ns: &Namespace, before: Option<&Kept>) -> Result<Kept, String> {
    let (access, account, whose) = d.thing_access(ns)?;
    let thing = Where::Thing(PASSWORDS, ns.parsed().map_err(|e| e.message())?.2);
    let owner = d.fresh_state()?.username(&whose).unwrap_or_else(|| hex_short(&whose));
    let (name, items, bad, missing) = d.with_shared(ns.clone(), false, |c| {
        let name = c.get(NAME).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["name"].as_str().map(|n| n.chars().take(200).collect::<String>()));
        let (mut items, mut bad, mut missing) = (Vec::new(), Vec::new(), 0usize);
        for e in c.entries().into_iter().filter(|e| e.name.starts_with(ITEMS)) {
            if e.size > MOST_BYTES || items.len() >= MOST {
                eprintln!("passwords: an entry of a shared folder is passed over: too large, or too many");
                missing += 1;
                continue;
            }
            let old = |list: &str| before.and_then(|b| b[list].as_array()).and_then(|l| l.iter().find(|o| o["file"] == e.name.as_str()));
            let same = |o: &&Value| o["size"] == e.size && o["time"] == e.time && o["read"].as_u64().is_some_and(|r| r > e.time + 2);
            if let Some(o) = old("items").filter(same) {
                items.push(o.clone());
                continue;
            }
            if let Some(o) = old("bad").filter(same) {
                bad.push(o.clone());
                continue;
            }
            match c.get(&e.name) {
                Ok(b) => match entry(&e.name, &b) {
                    Ok(r) => items.push(json!({ "file": e.name, "size": e.size, "time": e.time, "read": now(), "item": r })),
                    Err(why) => {
                        eprintln!("passwords: an entry of a shared folder is left out: {why}");
                        bad.push(json!({ "file": e.name, "size": e.size, "time": e.time, "read": now() }));
                    }
                },
                Err(why) => {
                    eprintln!("passwords: an entry of a shared folder was not fetched: {why}");
                    match old("items") {
                        Some(o) => items.push(o.clone()),
                        None => missing += 1,
                    }
                }
            }
        }
        Ok((name, items, bad, missing))
    })?;
    let name = name.or_else(|| before.and_then(|b| b["name"].as_str().map(str::to_string)));
    Ok(json!({ "id": id_of(ns), "name": name.unwrap_or_else(|| "Shared folder".into()), "account": ns.record, "accountName": owner,
        "write": allows(&access, &account, &thing, Rung::Write), "manage": allows(&access, &account, &thing, Rung::Manage), "items": items, "bad": bad, "missing": missing }))
}

fn unread(f: &Kept) -> usize {
    f["bad"].as_array().map_or(0, Vec::len) + f["missing"].as_u64().unwrap_or(0) as usize
}

fn hex_short(k: &[u8; 32]) -> String {
    k.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Every folder this account reaches, read again. An organisation that cannot
/// be read now keeps the folders it had here; one this account is no longer in,
/// and a folder no longer given to it, go. Whether anything is different
pub fn refresh(d: &Device) -> Result<bool, String> {
    let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
    let since = *gone();
    let before = kept(d);
    let mut out: Vec<Kept> = Vec::new();
    let orgs = d.org(&Org::List)?;
    for o in orgs.as_array().into_iter().flatten() {
        let Some(record) = o["id"].as_str() else { continue };
        let had = before.iter().filter(|f| f["account"] == record);
        let found = if o["error"].is_null() { d.shared_namespaces(record, PASSWORDS) } else { Err("not read".into()) };
        match found {
            Ok(found) => {
                for ns in found {
                    let id = id_of(&ns);
                    let old = before.iter().find(|f| f["id"] == id.as_str());
                    match read(d, &ns, old) {
                        Ok(f) => out.push(f),
                        Err(e) => {
                            eprintln!("passwords: a shared folder was not read: {e}");
                            out.extend(old.cloned());
                        }
                    }
                }
            }
            Err(_) => out.extend(had.cloned()),
        }
    }
    let changed = seen(&out) != seen(&before);
    keep(d, out, since)?;
    Ok(changed)
}

/// One folder the feed says changed, or this device changed
pub fn refresh_one(d: &Device, ns: &Namespace) -> Result<bool, String> {
    let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
    let since = *gone();
    let mut all = kept(d);
    let id = id_of(ns);
    let at = all.iter().position(|f| f["id"] == id.as_str());
    let f = read(d, ns, at.map(|i| &all[i]))?;
    let changed = at.is_none_or(|i| seen(std::slice::from_ref(&all[i])) != seen(std::slice::from_ref(&f)));
    match at {
        Some(i) => all[i] = f,
        None => all.push(f),
    }
    keep(d, all, since)?;
    Ok(changed)
}

// what a person sees of them, without when each was read
fn seen(folders: &[Kept]) -> Vec<Value> {
    folders.iter().map(|f| json!([f["id"], f["name"], f["accountName"], f["write"], f["manage"], unread(f), f["items"].as_array().map(|l| l.iter().map(|i| &i["item"]).collect::<Vec<_>>())])).collect()
}

/// The organisations in which a new folder can be made now: this account may
/// write there, and the service, everybody's app and the boxes know such folders
pub fn places(d: &Device) -> Result<Value, String> {
    let orgs = d.org(&Org::List)?;
    let mut out = Vec::new();
    for o in orgs.as_array().into_iter().flatten().filter(|o| o["error"].is_null()) {
        let Some(id) = o["id"].as_str() else { continue };
        let Ok(record) = commonty_accounts::users::hex32(id) else { continue };
        // reads the record, by which everybody's word on it is known
        if !d.takes_kind(&record, PASSWORDS).unwrap_or(false) {
            continue;
        }
        let (access, me, _) = d.thing_access(&Namespace { record: id.into(), service: service_name(PASSWORDS).into(), thing: "0".repeat(64) })?;
        if allows(&access, &me, &Where::Service(PASSWORDS), Rung::Write) {
            out.push(json!({ "id": id, "title": o["title"] }));
        }
    }
    Ok(json!(out))
}

/// A new folder in an organisation: everybody in it whom it gives such things
/// has it, and more can be added to it
fn make(d: &Device, record: &str, name: &str) -> Result<Value, String> {
    let name: String = name.trim().chars().take(200).collect();
    if name.is_empty() {
        return Err("give the folder a name".into());
    }
    let key = commonty_accounts::users::hex32(record)?;
    if !d.takes_kind(&key, PASSWORDS)? {
        return Err("somebody's app or a box there is too old for shared folders: they work once all are updated".into());
    }
    let any = Namespace { record: record.into(), service: service_name(PASSWORDS).into(), thing: "0".repeat(64) };
    let (access, ..) = d.thing_access(&any)?;
    if !access.keys.iter().any(|k| same_where(&k.at, &Where::Service(PASSWORDS))) {
        // the first one there: the keys such folders have in this organisation
        d.org(&Org::Open { id: record.into(), service: service_name(PASSWORDS).into() })?;
    }
    let ns = d.create_shared_namespace(record, service_name(PASSWORDS))?;
    d.with_shared(ns.clone(), true, |c| {
        c.put(NAME, json!({ "name": name }).to_string().as_bytes(), now())?;
        c.commit().map(|_| ())
    })?;
    refresh_one(d, &ns)?;
    Ok(json!({ "id": id_of(&ns), "name": name }))
}

// a change committed; made once more where somebody else's came between
fn change(d: &Device, ns: &Namespace, f: &dyn Fn(&mut Content<'_>) -> Result<(), String>) -> Result<(), String> {
    let go = || d.with_shared(ns.clone(), true, |c| {
        f(c)?;
        c.commit().map(|_| ())
    });
    go().or_else(|_| go())
}

// what is in a file now, for a change that is made on it: one that cannot be read
// is not written over, nor taken out
fn there(c: &Content<'_>, file: &str) -> Result<Option<Value>, String> {
    if !c.entries().iter().any(|e| e.name == file) {
        return Ok(None);
    }
    let bytes = c.get(file).map_err(|e| format!("what is there now could not be read, so nothing was changed: {e}"))?;
    entry(file, &bytes).map(Some).map_err(|_| "what is there now is not an entry this app understands, so nothing was changed".into())
}

fn full() -> String {
    format!("this folder is full: it takes up to {TAKES} entries, those in its Trash too")
}

fn put(d: &Device, folder: &str, record: &Value, opened: Option<&Value>) -> Result<Value, String> {
    let ns = space_of(folder)?;
    let id = record["id"].as_str().ok_or("an item has an id")?;
    let file = file_of(id)?;
    // where somebody else changed it since it was opened, theirs stays, and this one
    // goes beside it under a name that says so
    let mut beside = record.clone();
    let id = commonty_passwords::keys::uuid();
    beside["name"] = format!("{} (changed at the same time)", record["name"].as_str().unwrap_or("Item")).into();
    let beside_file = file_of(&id)?;
    beside["id"] = id.into();
    // what nobody would be shown afterwards is not written: the one it is moved from is still there
    if record.to_string().len().max(beside.to_string().len()) as u64 > MOST_BYTES {
        return Err("this entry is too large for a shared folder, which takes up to 1 MB of text in one: shorten its notes first".into());
    }
    let aside = std::cell::Cell::new(false);
    change(d, &ns, &|c| {
        aside.set(there(c, &file)?.is_some_and(|t| opened != Some(&t["revisionDate"]) && t != *record));
        let (file, r) = if aside.get() { (&beside_file, &beside) } else { (&file, record) };
        let items = c.entries();
        if items.iter().filter(|e| e.name.starts_with(ITEMS)).count() >= TAKES && !items.iter().any(|e| e.name == *file) {
            return Err(full());
        }
        c.put(file, r.to_string().as_bytes(), now())
    })
    // that list full sooner, by large entries: nothing was written
    .map_err(|e| if e.contains("shared manifest is full") { full() } else { e })?;
    // written: what cannot be read back now is not its failure
    if let Err(e) = refresh_one(d, &ns) {
        eprintln!("passwords: a shared folder was changed and not read again: {e}");
    }
    Ok(if aside.get() { beside } else { record.clone() })
}

// an entry taken out of its folder, as a person asked
fn take_out(d: &Device, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
    let (ns, file) = (space_of(folder)?, file_of(item)?);
    change(d, &ns, &|c| match there(c, &file)? {
        Some(t) if t["revisionDate"] != *opened => Err("somebody else changed it meanwhile: look at it again first".into()),
        Some(_) => c.remove(&file),
        None => Ok(()),
    })?;
    refresh_one(d, &ns).map(|_| ())
}

/// The screen's requests about folders as such; their entries go through the
/// server's own reads and writes. None: not one of these
pub fn ask(d: &Device, action: &Value) -> Option<Result<Value, String>> {
    let text = |k: &str| action[k].as_str().unwrap_or_default();
    let pin = || action["pin"].as_str().map(|p| Zeroizing::new(p.to_string()));
    let folder = || space_of(text("folder"));
    Some(match text("do") {
        "sharedPlaces" => places(d),
        "sharedRefresh" => refresh(d).map(|changed| json!({ "changed": changed })),
        "sharedNew" => make(d, text("org"), text("name")),
        "sharedPeople" => folder().and_then(|ns| d.thing_people(&ns)),
        "sharedInvite" => folder().and_then(|ns| d.thing_share(&ns, text("person"), Some(text("rung")), pin())),
        "sharedUninvite" => folder().and_then(|ns| d.thing_share(&ns, text("person"), None, pin())),
        _ => return None,
    })
}

/// The folders as the server shows them to its apps, and their writes
pub struct Folders(pub Arc<dyn Shell>);

impl Folders {
    fn with<R>(&self, f: impl FnOnce(&Device) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out = None;
        self.0.device(&mut |d| {
            if let Some(f) = f.take() {
                out = Some(f(d));
            }
        });
        out
    }
}

impl Shared for Folders {
    fn folders(&self) -> Vec<Folder> {
        self.with(kept).unwrap_or_default().iter().map(|f| Folder {
            id: f["id"].as_str().unwrap_or_default().into(),
            name: f["name"].as_str().unwrap_or_default().into(),
            account: f["account"].as_str().unwrap_or_default().into(),
            account_name: f["accountName"].as_str().unwrap_or_default().into(),
            rung: if f["write"] == true { May::Write } else { May::Read },
            items: f["items"].as_array().map(|l| l.iter().map(|i| i["item"].clone()).collect()).unwrap_or_default(),
            unread: unread(f),
        }).collect()
    }
    fn put(&self, folder: &str, record: &Value, opened: Option<&Value>) -> Result<Value, String> {
        self.with(|d| put(d, folder, record, opened)).unwrap_or(Err("locked".into()))
    }
    fn delete(&self, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
        self.with(|d| take_out(d, folder, item, opened)).unwrap_or(Err("locked".into()))
    }
}
