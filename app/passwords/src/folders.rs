//! Password folders shared in an organisation or a family (passwords.md,
//! Sharing, organisations and other people's keys). A folder is a shared
//! space like an album: its members are the record's grants on it, its keys
//! and its boxes the shared content's own (commonty_app_device::shared). What
//! is here is only how one is kept in it: `name`, and an entry per file.
//!
//! What was last read is kept on this device, sealed to its key, so the
//! folders are there at once and without a network. It goes with the grant,
//! with Passwords turned off and with the account on this device.
//!
//! A change is kept first, in the device's saves on this device alone, and shown
//! as made; behind the window it goes into the folder, after a lock or a restart
//! too. One the folder refuses comes back as an unfinished entry
use commonty_accounts_core::access::{allows, same_where, Rung, Where};
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::{service_name, PASSWORDS};
use commonty_app_core::org::Org;
use commonty_app_device::away;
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

/// A change on its way into its folder: `folder` and the entry's `id`, the
/// `record` (null: deleted for good), `seen` (the dates of the versions it was
/// made on: the folder's, then this device's own still on their way), `beside` (the
/// id it takes next to what somebody else wrote), `since` when, and `why` once it was refused. `own`: the member's own entry it was
/// made from, which lies in Trash meanwhile; once this one is in the folder that alone
/// is kept, with `moved`, until the own one is gone too (`Shared::moved`)
type Waiting = Value;

// the folders, and what waits; None: not read from this device yet in this sitting
#[derive(Default)]
struct Mem(Option<Vec<Kept>>, Option<Vec<Waiting>>);
impl OfSitting for Mem {
    const APP: &'static str = "passwords";
}

const WAITING: &str = ".commonty/passwords-shared/waiting";
// one change to what waits at a time
static WAITS: Mutex<()> = Mutex::new(());
// one going out at a time
static CARRYING: Mutex<()> = Mutex::new(());
fn turn(of: &'static Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    of.lock().unwrap_or_else(|e| e.into_inner())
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
// is not written over, nor taken out; null where it is no entry this app understands
fn there(c: &Content<'_>, file: &str) -> Result<Option<Value>, String> {
    if !c.entries().iter().any(|e| e.name == file) {
        return Ok(None);
    }
    let bytes = c.get(file).map_err(|e| format!("what is there now could not be read, so nothing was changed: {e}"))?;
    Ok(Some(entry(file, &bytes).unwrap_or(Value::Null)))
}

fn full() -> String {
    format!("this folder is full: it takes up to {TAKES} entries, those in its Trash too")
}

const NOT_ONE: &str = "what is there now is not an entry this app understands, so nothing was changed";

// a write that is not for want of a connection: the space has no room for it
fn no_room(e: &str) -> Option<String> {
    if e.contains("shared manifest is full") {
        return Some(full());
    }
    e.contains(commonty_storage::client::ALLOWANCE_FULL).then(|| "there is no room left for it where this folder is kept".into())
}

// into the space, where there is room for one more
fn write(c: &mut Content<'_>, file: &str, r: &Value) -> Result<(), String> {
    let items = c.entries();
    if items.iter().filter(|e| e.name.starts_with(ITEMS)).count() >= TAKES && !items.iter().any(|e| e.name == file) {
        return Err(full());
    }
    c.put(file, r.to_string().as_bytes(), now())
}

// next to what somebody else wrote, under an id and a name that says so
fn aside(record: &Value, id: &str) -> Value {
    let mut r = record.clone();
    r["name"] = format!("{} (changed at the same time)", record["name"].as_str().unwrap_or("Item")).into();
    r["id"] = id.into();
    r
}

// what nobody would be shown afterwards is not taken
fn fits(record: &Value) -> Result<(), String> {
    if aside(record, &commonty_passwords::keys::uuid()).to_string().len() as u64 > MOST_BYTES {
        return Err("this entry is too large for a shared folder, which takes up to 1 MB of text in one: shorten its notes first".into());
    }
    Ok(())
}

// What waits, from memory or this device. What does not read is an error, never none: it would be written over
fn waiting(d: &Device) -> Result<Vec<Waiting>, String> {
    let s = d.this_sitting().ok_or("locked")?;
    if let Some(Some(v)) = s.memory(|m: &mut Mem| m.1.clone()) {
        return Ok(v);
    }
    let v: Vec<Waiting> = match d.saves("passwords").read_here(WAITING)? {
        Some(b) => serde_json::from_slice(&Zeroizing::new(b)).map_err(|e| e.to_string())?,
        None => vec![],
    };
    s.memory(|m: &mut Mem| m.1.get_or_insert(v).clone()).ok_or("locked".into())
}

// on the disk first, then as shown; with `WAITS` held
pub(crate) fn keep_waiting(d: &Device, list: Vec<Waiting>) -> Result<(), String> {
    let s = d.this_sitting().ok_or("locked")?;
    let plain = Zeroizing::new(serde_json::to_vec(&list).map_err(|e| e.to_string())?);
    d.saves("passwords").keep_here(WAITING, &plain).map_err(|e| e.to_string())?;
    // locked meanwhile: it is kept, and read again after the unlock
    s.memory(|m: &mut Mem| m.1 = Some(list));
    Ok(())
}

// still to go into its folder
fn to_go(w: &Waiting) -> bool {
    w["why"].is_null() && w["moved"] != true
}

/// Whether a change is still to go into its folder
pub fn any_waiting(d: &Device) -> bool {
    waiting(d).is_ok_and(|l| l.iter().any(to_go))
}

/// The folders as last read, with this device's own changes made in them
pub fn shown(d: &Device) -> Vec<Kept> {
    let mut all = kept(d);
    for w in waiting(d).unwrap_or_default().iter().filter(|w| to_go(w)) {
        let Some(items) = all.iter_mut().find(|f| f["id"] == w["folder"]).and_then(|f| f["items"].as_array_mut()) else { continue };
        items.retain(|i| i["item"]["id"] != w["id"]);
        if !w["record"].is_null() {
            items.push(json!({ "item": w["record"] }));
        }
    }
    all
}

// The folder a change is for, as it is shown, if this account may change it and
// the entry there is one this app understands
fn to_change(d: &Device, folder: &str, item: &str) -> Result<Kept, String> {
    space_of(folder)?;
    let file = file_of(item)?;
    let f = shown(d).into_iter().find(|f| f["id"] == folder).ok_or("no such folder")?;
    if f["write"] != true {
        return Err("this folder is shared to view only".into());
    }
    if f["bad"].as_array().is_some_and(|l| l.iter().any(|b| b["file"] == file.as_str())) {
        return Err(NOT_ONE.into());
    }
    Ok(f)
}

fn item_in<'a>(f: &'a Kept, id: &str) -> Option<&'a Value> {
    f["items"].as_array()?.iter().map(|i| &i["item"]).find(|i| i["id"] == id)
}

// One more change waits, in the place of an earlier one to the same entry: that one's
// date is among those it was made on, for it may be in the folder already
fn wait_for(d: &Device, folder: &str, id: &str, record: Value, opened: Option<&Value>, own: Option<&Value>) -> Result<(), String> {
    let mut list = waiting(d)?;
    let at = list.iter().position(|w| w["folder"] == folder && w["id"] == id && to_go(w));
    let mut own = own.cloned().unwrap_or(Value::Null);
    let seen = match at.map(|i| list.remove(i)) {
        Some(mut w) => {
            let mut seen = w["seen"].take().as_array().cloned().unwrap_or_default();
            seen.extend(w["record"].get("revisionDate").cloned());
            own = w["own"].take();
            if own.is_object() {
                own["edited"] = true.into();
            }
            seen
        }
        None => opened.into_iter().cloned().collect(),
    };
    list.push(json!({ "folder": folder, "id": id, "record": record, "seen": seen, "beside": commonty_passwords::keys::uuid(), "since": now(), "why": null, "own": own }));
    keep_waiting(d, list)
}

// an entry made or changed: kept here, shown at once, in its folder when it can
fn put(d: &Device, folder: &str, record: &Value, opened: Option<&Value>, own: Option<&Value>) -> Result<Value, String> {
    let id = record["id"].as_str().ok_or("an item has an id")?;
    fits(record)?;
    let _one = turn(&WAITS);
    let f = to_change(d, folder, id)?;
    let old = item_in(&f, id);
    // where somebody else changed it since it was opened, theirs stays, and this one goes beside it
    let r = match old {
        Some(o) if opened != Some(&o["revisionDate"]) && o != record => aside(record, &commonty_passwords::keys::uuid()),
        _ => record.clone(),
    };
    let new = r["id"].as_str().unwrap_or(id);
    let held = |list: &str| f[list].as_array().map_or(0, Vec::len);
    if item_in(&f, new).is_none() && held("items") + held("bad") >= TAKES {
        return Err(full());
    }
    wait_for(d, folder, new, r.clone(), if new == id { opened } else { None }, own)?;
    Ok(r)
}

// an entry taken out of its folder, as a person asked
fn take_out(d: &Device, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
    let _one = turn(&WAITS);
    let f = to_change(d, folder, item)?;
    match item_in(&f, item) {
        Some(o) if o["revisionDate"] != *opened => Err("somebody else changed it meanwhile: look at it again first".into()),
        Some(_) => wait_for(d, folder, item, Value::Null, Some(opened), None),
        None => Ok(()),
    }
}

// One of the member's own that a Bitwarden app puts into a folder: the app is told
// when it is there, and only then the own one goes
fn move_in(d: &Device, folder: &str, record: &Value) -> Result<Value, String> {
    let ns = space_of(folder)?;
    let file = file_of(record["id"].as_str().ok_or("an item has an id")?)?;
    fits(record)?;
    let id = commonty_passwords::keys::uuid();
    let (beside, beside_file) = (aside(record, &id), file_of(&id)?);
    let other = std::cell::Cell::new(false);
    change(d, &ns, &|c| {
        let old = there(c, &file)?;
        if old.as_ref().is_some_and(Value::is_null) {
            return Err(NOT_ONE.into());
        }
        other.set(old.is_some_and(|t| t != *record));
        if other.get() { write(c, &beside_file, &beside) } else { write(c, &file, record) }
    })
    .map_err(|e| no_room(&e).unwrap_or(e))?;
    // written: what cannot be read back now is not its failure
    if let Err(e) = refresh_one(d, &ns) {
        eprintln!("passwords: a shared folder was changed and not read again: {e}");
    }
    Ok(if other.get() { beside } else { record.clone() })
}

// Whether this account may no longer change the folder, by a record that was read;
// one that cannot be read now says nothing
fn taken_off(d: &Device, ns: &Namespace) -> bool {
    if let (Ok((access, me, _)), Ok((_, _, thing))) = (d.thing_access(ns), ns.parsed()) {
        return !allows(&access, &me, &Where::Thing(PASSWORDS, thing), Rung::Write);
    }
    let Ok(orgs) = d.org(&Org::List) else { return false };
    match orgs.as_array().and_then(|l| l.iter().find(|o| o["id"] == ns.record.as_str())) {
        None => orgs.is_array(),
        Some(o) => o["error"].is_null() && d.shared_namespaces(&ns.record, PASSWORDS).is_ok_and(|l| !l.contains(ns)),
    }
}

// An error that is not known to pass by itself, and has not passed in a day: the
// change is given back, so that nothing is shown as made for good that is not
const TRIED: u64 = 86_400;
fn stays(e: &str, since: u64, now: u64) -> bool {
    !away::for_now(e) && now.saturating_sub(since) > TRIED
}

fn not_taken(e: &str) -> String {
    format!("The shared folder did not take it: {}", away::words(e))
}

// one folder's changes in one write, at the time `at`: which of them were refused, and which wait on
#[allow(clippy::type_complexity)]
fn carry_one(d: &Device, ns: &Namespace, list: &[&Waiting], at: u64) -> Result<(Vec<(Waiting, String)>, Vec<Waiting>), String> {
    let out = std::cell::RefCell::new((Vec::new(), Vec::new()));
    let done = change(d, ns, &|c| {
        let (mut refused, mut later) = (Vec::new(), Vec::new());
        for w in list {
            let file = file_of(w["id"].as_str().unwrap_or_default())?;
            let old = match there(c, &file) {
                Ok(o) => o,
                Err(e) => {
                    eprintln!("passwords: a change to a shared folder waits: {e}");
                    if stays(&e, w["since"].as_u64().unwrap_or(0), at) {
                        refused.push(((*w).clone(), not_taken(&e)));
                    } else {
                        later.push((*w).clone());
                    }
                    continue;
                }
            };
            let (r, seen) = (&w["record"], w["seen"].as_array());
            let theirs = old.as_ref().is_some_and(|t| t.is_null() || (t != r && !seen.is_some_and(|s| s.contains(&t["revisionDate"]))));
            let done = match (r.is_null(), theirs) {
                (true, true) => Err("Not deleted: somebody else changed it meanwhile. Look at it again first.".to_string()),
                (true, false) => {
                    if old.is_some() { c.remove(&file)? }
                    Ok(())
                }
                (false, true) => {
                    let id = w["beside"].as_str().unwrap_or_default();
                    write(c, &file_of(id)?, &aside(r, id))
                }
                (false, false) => write(c, &file, r),
            };
            match done {
                Err(e) if r.is_null() || e == full() => refused.push(((*w).clone(), e)),
                e => e?,
            }
        }
        out.replace((refused, later));
        Ok(())
    });
    match done {
        Ok(()) => Ok(out.into_inner()),
        Err(e) => match no_room(&e) {
            // the one that has no room is found by itself: the others go
            Some(why) if list.len() == 1 => Ok((vec![(list[0].clone(), why)], vec![])),
            Some(_) => {
                let mut all = (Vec::new(), Vec::new());
                for w in list {
                    let (r, l) = carry_one(d, ns, &[*w], at)?;
                    all.0.extend(r);
                    all.1.extend(l);
                }
                Ok(all)
            }
            None => Err(e),
        },
    }
}

/// What waits goes into its folders, as far as it can now; the rest waits for the next
/// time. Whether anything is different for the person
pub fn carry(d: &Device) -> Result<bool, String> {
    carry_at(d, now())
}

/// `carry`, at the time `at`
pub fn carry_at(d: &Device, at: u64) -> Result<bool, String> {
    let _one = turn(&CARRYING);
    let list: Vec<Waiting> = waiting(d)?.into_iter().filter(to_go).collect();
    let folders: std::collections::BTreeSet<&str> = list.iter().filter_map(|w| w["folder"].as_str()).collect();
    let (mut came, mut out) = (false, Ok(()));
    for id in folders {
        let ns = space_of(id)?;
        let its: Vec<&Waiting> = list.iter().filter(|w| w["folder"] == id).collect();
        let went = carry_one(d, &ns, &its, at).and_then(|(refused, later)| {
            // Passwords turned off: nothing of a folder is on this device
            if !d.settings().passwords {
                return Ok((refused, later));
            }
            // what is in the folder is shown from it before it stops waiting here
            refresh_one(d, &ns).map(|new| {
                came |= new;
                (refused, later)
            })
        });
        let (refused, later) = match went {
            Ok(x) => x,
            Err(e) if !away::for_now(&e) && taken_off(d, &ns) => (its.iter().map(|w| ((*w).clone(), "You can no longer change the shared folder this was typed in.".to_string())).collect(), vec![]),
            Err(e) => {
                let given_up = its.iter().filter(|w| stays(&e, w["since"].as_u64().unwrap_or(0), at)).map(|w| ((*w).clone(), not_taken(&e))).collect();
                out = Err(e);
                (given_up, its.iter().map(|w| (*w).clone()).collect())
            }
        };
        let went = |w: &Waiting| !later.contains(w) && !refused.iter().any(|(r, _)| r == w);
        let moved: Vec<Waiting> = its.iter().filter(|w| went(w) && w["own"].is_object()).map(|w| json!({ "folder": id, "own": w["own"], "moved": true })).collect();
        came |= !refused.is_empty() || !moved.is_empty();
        let _one = turn(&WAITS);
        let mut left = waiting(d)?;
        // one changed again meanwhile waits on, made on what just went
        left.retain(|w| !its.contains(&w) || later.contains(w) || refused.iter().any(|(r, _)| r == w));
        if refused.is_empty() && later.len() == its.len() {
            continue;
        }
        for w in &mut left {
            if let Some((_, why)) = refused.iter().find(|(r, _)| r == w) {
                w["why"] = why.clone().into();
            }
        }
        // one changed again meanwhile says itself what it was made from
        left.extend(moved.into_iter().filter(|m| !left.iter().any(|w| w["own"]["id"] == m["own"]["id"])).collect::<Vec<_>>());
        keep_waiting(d, left)?;
    }
    out.map(|()| came)
}

/// The changes a folder refused, each given back once: `take` has the name and the entry
/// for an unfinished one (none for a delete), and the own entry it was made from, and says whether it is kept there; then it
/// waits here no more. Why, for each
pub fn give_back(d: &Device, mut take: impl FnMut(Option<(&str, Value)>, &Value) -> bool) -> Result<Vec<String>, String> {
    // (`take` has the server's own turn, in which a write takes `WAITS`: never both here)
    let (mut given, mut said) = (Vec::new(), Vec::new());
    for w in waiting(d)? {
        let Some(why) = w["why"].as_str() else { continue };
        let name = w["beside"].as_str().unwrap_or_default();
        let entry = w["record"].is_object().then(|| {
            let mut r = w["record"].clone();
            r["_shared"] = json!({ "folder": w["folder"] });
            r["_why"] = why.into();
            // as the form had it: the version it was opened on, or a new one
            match w["seen"].get(0) {
                Some(v) => r["revisionDate"] = v.clone(),
                None => {
                    if let Some(m) = r.as_object_mut() {
                        m.remove("id");
                        m.remove("revisionDate");
                    }
                }
            }
            (name, r)
        });
        if take(entry, &w["own"]) {
            said.push(why.to_string());
            given.push(w);
        }
    }
    if !given.is_empty() {
        let _one = turn(&WAITS);
        let mut now = waiting(d)?;
        now.retain(|w| !given.contains(w));
        keep_waiting(d, now)?;
    }
    Ok(said)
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
        self.with(shown).unwrap_or_default().iter().map(|f| Folder {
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
        self.with(|d| put(d, folder, record, opened, None).inspect(|_| crate::passwords::carry_shared(d))).unwrap_or(Err("locked".into()))
    }
    fn share(&self, folder: &str, record: &Value, own: &Value) -> Result<Value, String> {
        self.with(|d| put(d, folder, record, None, Some(own)).inspect(|_| crate::passwords::carry_shared(d))).unwrap_or(Err("locked".into()))
    }
    fn moved(&self) -> Vec<Value> {
        self.with(waiting).and_then(Result::ok).unwrap_or_default().into_iter().filter(|w| w["moved"] == true).map(|mut w| w["own"].take()).collect()
    }
    fn settled(&self, own: &Value) {
        let done = self.with(|d| {
            let _one = turn(&WAITS);
            let mut now = waiting(d)?;
            now.retain(|w| !(w["moved"] == true && w["own"] == *own));
            keep_waiting(d, now)
        });
        if let Some(Err(e)) = done {
            eprintln!("passwords: an entry that was moved is looked at again: {e}");
        }
    }
    fn move_in(&self, folder: &str, record: &Value) -> Result<Value, String> {
        self.with(|d| move_in(d, folder, record)).unwrap_or(Err("locked".into()))
    }
    fn delete(&self, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
        self.with(|d| take_out(d, folder, item, opened).inspect(|()| crate::passwords::carry_shared(d))).unwrap_or(Err("locked".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // what passes by itself waits as long as it takes; the rest a day, then it is given back
    #[test]
    fn a_change_waits_for_what_passes_by_itself() {
        let later = TRIED + 2;
        for e in [away::no_answer("the service did not answer"), away::not_yet("the keys are on their way")] {
            assert!(!stays(&e, 1, 100 * later) && !stays(&format!("not written: {e}"), 1, 100 * later), "{e}");
        }
        assert!(stays("a fault nobody knows", 1, later) && !stays("a fault nobody knows", 1, 100) && !stays("a fault nobody knows", 100, 1));
    }
}
