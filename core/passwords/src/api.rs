//! The Bitwarden API the official apps call (passwords.md, Bitwarden API it
//! implements), answered from the device's own keys and records. Paths,
//! fields and enum values were checked against the pinned clients' source
//! (cli, browser and desktop 2026.11.2, Android, sdk-internal) before
//! being relied on

use crate::cipher;
use crate::crypto::{rsa_encrypt, SymKey};
use crate::hub::Hub;
use crate::keys::DeviceKeys;
use crate::sso::{redirect_ok, App, Signins};
use crate::tokens::{self, Claims, Sessions};
use crate::vault::{iso, now_ms, Store, Vault, VaultError};
use commonty_loopback::http::{decode, Request, Response, Spool};
use commonty_loopback::server::{Ctx, Handler, Spooling, State};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The server version the apps are told: Android turns item keys on from
/// 2024.2.0; nothing else gates on it (checked in the pinned clients)
pub const VERSION: &str = "2025.12.0";

/// What the server asks of the app around it
pub trait Host: Send + Sync {
    /// the vault's files, while Commonty is unlocked
    fn store(&self) -> Option<Arc<dyn Store>>;
    /// the member: username and display name
    fn member(&self) -> Option<(String, String)>;
    /// a Bitwarden app asks to sign in: the Commonty app shows the PIN step
    fn asked(&self, id: &str, app: App);
    /// a one-time code for a Bitwarden app's user verification, shown in the
    /// Commonty app
    fn code(&self, code: &str);
    /// Passwords closed on its own (its time ran out)
    fn closed(&self) {}
    /// Records that were away came after the screen was drawn
    fn arrived(&self) {}
    /// Work nobody waits for, ended by a lock; done at once where nothing else
    /// would do it
    fn behind(&self, work: Box<dyn FnOnce() + Send>) {
        work()
    }
    /// "Show website icons" (Settings, Passwords): on unless the person turned it off
    fn icons_on(&self) -> bool {
        true
    }
    /// The device's own internet connection for icons (see `icons::Fetch`)
    fn icon_fetcher(&self) -> Option<Arc<dyn crate::icons::Fetch>> {
        None
    }
    /// Something in the shared folders is different: the screen reads again
    fn shared_changed(&self) {}
    /// Folders shared with the member (None: none, or not available yet)
    fn shared(&self) -> Option<Arc<dyn crate::sharing::Shared>> {
        None
    }
    /// Emergency access: the holders and the keys (None: not available yet)
    fn emergency(&self) -> Option<Arc<dyn crate::emergency::Emergency>> {
        None
    }
    /// The link service Sends are published to (None: Sends are not available)
    fn links(&self) -> Option<Arc<dyn crate::sends::Links>> {
        None
    }
    /// The app's data folder, where icons are kept
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
}

struct Open {
    keys: DeviceKeys,
    vault: Vault,
    store: Arc<dyn Store>,
    /// None: open until Commonty locks
    until: Option<Instant>,
    org_key: SymKey,
    code: Option<(String, Instant)>,
    /// the user key's id, as an app reports it (the SDK's key id backfill);
    /// sync tells it back so the apps stop asking
    user_key_id: Option<String>,
    /// attachments announced and not yet uploaded, by attachment id
    pending: std::collections::HashMap<String, Pending>,
    /// file Sends announced, by Send id
    pending_sends: std::collections::HashMap<String, PendingSend>,
    /// a file read and shown to the member, waiting for their go-ahead
    staged: Option<Staged>,
    /// one-use download addresses given out, by token
    downloads: std::collections::HashMap<String, (String, String, Instant)>,
    /// what a browser asked for (rush.rs)
    rush: crate::rush::Rush,
    /// when logins were kept from a browser, in the last minute
    kept: Vec<Instant>,
    /// which passwords are in a known leak, by their hash (leaks.rs)
    leaks: std::collections::HashMap<crate::leaks::Hash, bool>,
    // the passwords made for a browser since the opening, the newest last:
    // only one of these can be kept from there as used
    made: Vec<String>,
}

/// An import shown before it is written: what the file holds, less the duplicates
struct Staged {
    token: String,
    parsed: crate::import::Parsed,
}

/// A file Send announced and waiting for its bytes (`sends/file/v2`)
struct PendingSend {
    record: Value,
    password: Option<String>,
    at: Instant,
}

/// An attachment an app announced (`attachment/v2`): what its upload is
/// opened with, for ten minutes, once
struct Pending {
    item: String,
    name: String,
    key: SymKey,
    at: Instant,
}

const PENDING_FOR: std::time::Duration = std::time::Duration::from_secs(600);
const DOWNLOAD_FOR: std::time::Duration = std::time::Duration::from_secs(60);
const MOST_OUT: usize = 64;

#[derive(Default)]
struct Inner {
    open: Option<Open>,
    signins: Signins,
    sessions: Sessions,
}

pub struct Api {
    host: Arc<dyn Host>,
    inner: Mutex<Inner>,
    pub hub: Hub,
    /// the stay-open time, in minutes (0: until Commonty locks), for the
    /// vault timeout policy
    minutes: Mutex<u32>,
    /// the server's own address, as the last request named it
    base: Mutex<String>,
    /// which opening the timer watches: a close or a new open moves it, so
    /// an older timer does nothing
    opening: std::sync::atomic::AtomicU64,
}

const PAGE: &str = include_str!("../pages/sso.html");
const CONNECTOR: &str = include_str!("../pages/sso-connector.html");

fn error(status: u16, message: &str) -> Response {
    Response::json(
        status,
        &json!({ "message": message, "validationErrors": { "": [message] }, "object": "error", "errorModel": { "message": message, "object": "error" } }),
    )
}

fn grant_error(what: &str) -> Response {
    Response::json(400, &json!({ "error": what, "error_description": what }))
}

const CHANGED_THERE: &str = "Somebody else changed it meanwhile: look at it again first.";

// a shared entry's date is what tells its versions apart: always later than the one before
fn after(was: &Value) -> Value {
    let was = was.as_str().and_then(crate::vault::parse_iso).unwrap_or(0);
    // a date far ahead, which somebody's clock or hand wrote, is not counted on from
    let now = now_ms();
    if was >= now && was < now + 86_400_000 { iso(was + 1) } else { iso(now) }.into()
}

fn vault_error(e: VaultError) -> Response {
    match e {
        VaultError::NotFound => error(404, &e.to_string()),
        VaultError::Storage(_) => error(503, &e.to_string()),
        _ => error(400, &e.to_string()),
    }
}

fn list(data: Vec<Value>) -> Value {
    json!({ "data": data, "object": "list", "continuationToken": null })
}

fn page(body: &str) -> Response {
    Response::text(200, "text/html; charset=utf-8", body)
        .with("content-security-policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; form-action 'none'")
        .with("x-frame-options", "DENY")
}

fn form(body: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(body)
        .split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((decode(k)?, decode(v)?))
        })
        .collect()
}

/// The person's own folders, by name, for a new login to go into
fn named(v: &Vault) -> Value {
    let mut all: Vec<Value> = v.folders.values().map(|f| json!({ "id": f["id"], "name": f["name"] })).collect();
    all.sort_by_key(|f| f["name"].as_str().unwrap_or_default().to_lowercase());
    all.into()
}

// logins kept from a browser: so many in a minute, and no more
fn room(kept: &mut Vec<Instant>, now: Instant) -> Result<(), String> {
    kept.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(60));
    if kept.len() >= crate::rush::AT_ONCE {
        return Err("many logins were saved just now: wait a minute".into());
    }
    Ok(())
}

/// What an entry says, wherever it lies: its folder, its star, its dates in and out of Trash left out
pub fn mark(r: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut r = r.clone();
    if let Some(m) = r.as_object_mut() {
        m.retain(|k, _| !matches!(k.as_str(), "folderId" | "favorite" | "revisionDate" | "deletedDate"));
    }
    Sha256::digest(r.to_string().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

// whether the own entry `own` names lies in Trash as it was shared
fn moved_from(o: &Open, own: &Value) -> bool {
    own["id"].as_str().and_then(|id| o.vault.items.get(id)).is_some_and(|r| r["deletedDate"].is_string() && own["mark"] == mark(r).as_str())
}

impl Api {
    pub fn new(host: Arc<dyn Host>) -> Api {
        Api { host, inner: Mutex::new(Inner::default()), hub: Hub::default(), minutes: Mutex::new(crate::DEFAULT_STAY_OPEN), base: Mutex::new(String::new()), opening: Default::default() }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_minutes(&self, m: u32) {
        *self.minutes.lock().unwrap_or_else(|e| e.into_inner()) = m;
    }

    /// The PIN step done: the device's keys opened, the records indexed.
    /// With an end, a timer closes Passwords at it whether or not any request
    /// comes, so tokens never outlive the window
    pub fn open(self: &Arc<Self>, keys: DeviceKeys, until: Option<Instant>) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        let store = self.host.store().ok_or("Commonty is locked")?;
        let mut vault = Vault::load(store.as_ref())?;
        // what is not on this device yet is asked for, and waited for a
        // moment only: later it comes into the open index by itself
        if !vault.away.is_empty() {
            let (done, ended) = std::sync::mpsc::channel();
            let (from, api) = (store.clone(), Arc::downgrade(self));
            self.host.behind(Box::new(move || {
                from.fetch();
                let _ = done.send(());
                if let Some(api) = api.upgrade() {
                    api.read_again();
                }
            }));
            if ended.recv_timeout(std::time::Duration::from_secs(2)).is_ok() {
                vault = Vault::load(store.as_ref())?;
            }
        }
        let org_key = org_key(&keys);
        let opening = {
            let mut i = self.inner();
            i.open = Some(Open { keys, vault, store, until, org_key, code: None, user_key_id: None, pending: Default::default(), pending_sends: Default::default(), staged: None, downloads: Default::default(), rush: Default::default(), kept: Vec::new(), leaks: Default::default(), made: Vec::new() });
            self.opening.fetch_add(1, Ordering::SeqCst) + 1
        };
        if let Some(t) = until {
            let api = Arc::downgrade(self);
            std::thread::Builder::new()
                .name("passwords-window".into())
                .spawn(move || loop {
                    let left = t.saturating_duration_since(Instant::now());
                    std::thread::sleep(left.min(std::time::Duration::from_millis(250)));
                    let Some(api) = api.upgrade() else { return };
                    if api.opening.load(Ordering::SeqCst) != opening {
                        return;
                    }
                    if Instant::now() >= t {
                        api.expire();
                        return;
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// What is seen in Trash for the first time is noted, its 30 days begin
    /// (`Vault::goes_at`). What was there for all of them goes, one at a time,
    /// so that nothing else waits for it; ends when Passwords closes. `now`,
    /// in milliseconds since 1970, is confirmed by another computer: a wrong
    /// clock here would erase what was deleted today, on every device
    pub fn empty_trash(&self, now: i64) {
        let old = {
            let mut i = self.inner();
            let Some(o) = i.open.as_mut() else { return };
            let store = o.store.clone();
            // not noted now (no room): its days begin at the next look, later
            let _ = o.vault.note_trash(store.as_ref(), now);
            o.vault.long_in_trash(now)
        };
        if old.is_empty() {
            return;
        }
        for id in old {
            let mut i = self.inner();
            let Some(o) = i.open.as_mut() else { return };
            // taken out of Trash since it was listed: it stays
            if o.vault.long_in_trash(now).contains(&id) {
                let store = o.store.clone();
                // not deleted now (no room, or changed on another device meanwhile): the next opening looks again
                let _ = o.vault.purge(store.as_ref(), &id);
            }
        }
        let user = self.inner().open.as_ref().map(|o| o.keys.user.clone());
        if let Some(user) = user {
            self.hub.sync_vault(&user);
        }
    }

    /// The files the entries name, while open
    pub fn files_named(&self) -> Vec<String> {
        self.inner().open.as_ref().map(|o| o.vault.files_named()).unwrap_or_default()
    }

    /// Whether anything is in Trash, while open
    pub fn has_trash(&self) -> bool {
        self.inner().open.as_ref().is_some_and(|o| o.vault.items.values().any(|r| r["deletedDate"].is_string()))
    }

    /// The keys it is open with, to be kept again where the kept ones cannot be read
    pub(crate) fn key_bytes(&self) -> Option<Vec<u8>> {
        self.expire();
        self.inner().open.as_ref().map(|o| o.keys.to_bytes().to_vec())
    }

    pub fn is_open(&self) -> bool {
        self.expire();
        self.inner().open.is_some()
    }

    /// Passwords closed: keys and index forgotten, every token refused,
    /// every connected app told to log out
    pub fn close(&self) {
        let mut i = self.inner();
        self.opening.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let was = i.open.take().is_some();
        i.signins.clear();
        i.sessions.clear();
        drop(i);
        if was {
            self.hub.log_out_all();
        }
    }

    /// Open now, without closing it if its time passed (what the timer does)
    pub fn open_now(&self) -> bool {
        self.inner().open.is_some()
    }

    // past its time, Passwords closes by itself
    fn expire(&self) {
        let ended = matches!(&self.inner().open, Some(o) if o.until.is_some_and(|t| Instant::now() >= t));
        if ended {
            self.close();
            self.host.closed();
        }
    }

    /// The person did the PIN step for a sign-in: its code
    pub fn approve(&self, id: &str) -> Result<(), String> {
        let mut i = self.inner();
        if i.open.is_none() {
            return Err("Passwords is closed".into());
        }
        i.signins.approve(id, Instant::now()).map(|_| ()).ok_or_else(|| "that sign-in has ended".into())
    }

    pub fn refuse(&self, id: &str) {
        self.inner().signins.refuse(id);
    }

    /// The sign-ins waiting for the PIN step, with the app's words
    pub fn waiting(&self) -> Vec<(String, &'static str)> {
        self.inner().signins.pending(Instant::now()).into_iter().map(|(id, app)| (id, app.words())).collect()
    }

    /// Every unfinished entry saved as if Save were pressed on it, before
    /// Passwords is turned off on this device; how many are left that could not
    /// be: all of them while closed, one changed on another device since, one
    /// in a folder that is gone (a shared one: that takes no change now), or none written at all. Those stay as they are
    pub fn save_unfinished(&self, dir: &std::path::Path) -> Result<usize, String> {
        let read = self.draft(dir, &json!({ "do": "draftRead" })).map(|mut v| v["drafts"].take());
        for d in read.ok().as_ref().and_then(Value::as_array).into_iter().flatten() {
            let mut item = d["item"].clone();
            // typed in a shared folder: saved there or nowhere, never among the person's own
            let folder = item["_shared"]["folder"].clone();
            let gone = folder.is_null() && item["id"].as_str().is_some_and(|id| self.inner().open.as_ref().is_some_and(|o| o.vault.is_gone(id)));
            if let Some(m) = item.as_object_mut() {
                // what the screen adds to an entry is not of it
                m.retain(|k, _| !k.starts_with('_'));
                // one deleted elsewhere is a new entry, as the screen has it
                if gone {
                    m.remove("id");
                    m.remove("revisionDate");
                    m.remove("version");
                }
                if m.get("name").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty()) {
                    m.insert("name".into(), "New item".into());
                }
            }
            let known = item["revisionDate"].clone();
            let what = if folder.is_null() { "save" } else { "sharedSave" };
            if self.screen(&json!({ "do": what, "folder": folder, "item": item, "revisionDate": known })).is_ok() {
                self.draft(dir, &json!({ "do": "draftDrop", "name": d["name"] }))?;
            }
        }
        crate::draft::held(dir)
    }

    /// Unfinished entries kept on this device over a lock (draft.rs): `draftKeep`
    /// (a draft's name and the item), `draftRead` (every draft, newest first) and
    /// `draftDrop` (a draft's name), in `dir`, the device's own data
    /// folder (the caller names it: the host's own lock is not taken here). Only
    /// while open, for the keys are the opening's; nothing here reaches the apps
    pub fn draft(&self, dir: &std::path::Path, action: &Value) -> Result<Value, String> {
        let i = self.inner();
        let o = i.open.as_ref().ok_or("Passwords is closed")?;
        let name = || action["name"].as_str().ok_or_else(|| "which draft".to_string());
        match action["do"].as_str() {
            Some("draftKeep") => crate::draft::keep(dir, &o.keys.user_key, name()?, &action["item"]).map(|_| Value::Null),
            Some("draftRead") => Ok(json!({ "drafts": crate::draft::read_all(dir, &o.keys.user_key) })),
            Some("draftDrop") => {
                crate::draft::drop_one(dir, &o.keys.user_key, name()?);
                Ok(Value::Null)
            }
            _ => Err("not an unfinished-entry action".into()),
        }
    }

    /// The passwords made last, kept on this device (recent.rs): `madeKeep` (one
    /// that was used), `madeUsed` (the same from a browser: only one that was made
    /// for it, so nothing else is written from there), `madeRead` (newest first) and `madeClear`, in `dir` as for
    /// `draft`, and only while open
    pub fn made(&self, dir: &std::path::Path, action: &Value) -> Result<Value, String> {
        let i = self.inner();
        let o = i.open.as_ref().ok_or("Passwords is closed")?;
        match action["do"].as_str() {
            Some("madeKeep") => crate::recent::keep(dir, &o.keys.user_key, action["password"].as_str().unwrap_or_default()).map(|_| Value::Null),
            Some("madeUsed") => match action["password"].as_str().filter(|p| o.made.iter().any(|m| m == p)) {
                Some(p) => crate::recent::keep(dir, &o.keys.user_key, p).map(|_| Value::Null),
                None => Err("not a password that was made here".into()),
            },
            Some("madeRead") => Ok(json!({ "made": crate::recent::read(dir, &o.keys.user_key)? })),
            Some("madeClear") => {
                crate::recent::drop_all(dir);
                Ok(Value::Null)
            }
            _ => Err("not an action of the passwords made".into()),
        }
    }

    /// The thirty days of the passwords made, while open (`recent::age`)
    pub fn age_made(&self, dir: &std::path::Path, now: i64) {
        let i = self.inner();
        if let Some(o) = i.open.as_ref() {
            // not read or written now: the next look does it, later
            let _ = crate::recent::age(dir, &o.keys.user_key, now);
        }
    }

    /// Which of these passwords' hashes are in a known leak, some more of them
    /// asked now (leaks.rs), with nothing held while the service answers:
    /// those known to be, whether more are left to ask, and why one failed
    #[allow(clippy::type_complexity)]
    pub fn leaked(&self, wanted: &[crate::leaks::Hash], ask: &(dyn Fn(&str) -> Result<String, String> + Sync)) -> Result<(Vec<crate::leaks::Hash>, bool, Option<String>), String> {
        let known = self.inner().open.as_ref().ok_or("Passwords is closed")?.leaks.clone();
        let (learned, more, failed) = crate::leaks::look(wanted, &known, ask);
        let mut i = self.inner();
        let o = i.open.as_mut().ok_or("Passwords is closed")?;
        o.leaks.extend(learned);
        Ok((wanted.iter().filter(|h| o.leaks.get(*h) == Some(&true)).copied().collect(), more, failed))
    }

    // The own entries whose shared ones are in their folders by now go for good: out of
    // Trash, and as they were shared. One brought back or changed since is the person's again
    fn settle_moves(&self, o: &mut Open) {
        let Some(sh) = self.host.shared() else { return };
        for own in sh.moved() {
            let id = own["id"].as_str().unwrap_or_default();
            if moved_from(o, &own) {
                let store = o.store.clone();
                if let Err(e) = o.vault.purge(store.as_ref(), id) {
                    eprintln!("passwords: an entry that was moved stays in Trash for now: {e}");
                    continue;
                }
                self.hub.sync_vault(&o.keys.user);
            }
            sh.settled(&own);
        }
    }

    /// An entry its shared folder refused comes back out of Trash, if it is there as it
    /// was shared
    pub fn move_back(&self, own: &Value) -> bool {
        let mut i = self.inner();
        let Some(o) = i.open.as_mut().filter(|o| moved_from(o, own)) else { return false };
        let store = o.store.clone();
        o.vault.trash(store.as_ref(), own["id"].as_str().unwrap_or_default(), false).is_ok()
    }

    // The screen's writes into the shared folders
    fn shared_screen(&self, action: &Value) -> Result<Value, String> {
        let user = self.inner().open.as_ref().ok_or("Passwords is closed")?.keys.user.clone();
        let sh = self.host.shared().ok_or("no folders are shared with you")?;
        let id = || action["id"].as_str().map(str::to_string).ok_or_else(|| "which item".to_string());
        let folder = || {
            let f = sh.folders().into_iter().find(|f| action["folder"] == f.id.as_str()).ok_or("no such folder")?;
            if f.rung != crate::sharing::Rung::Write {
                return Err("this folder is shared to view only".to_string());
            }
            Ok(f)
        };
        let out = match action["do"].as_str() {
            // an item written in, or taken from, a folder shared with the member: at Write only
            Some("sharedSave") => {
                let f = folder()?;
                let mut r = action["item"].clone();
                crate::sharing::check(&r)?;
                let old = r["id"].as_str().and_then(|i| f.items.iter().find(|x| x["id"] == i)).cloned();
                if r.get("id").is_some_and(|i| !i.is_null()) && old.is_none() {
                    return Err("no such item in this folder".into());
                }
                if let Some(m) = r.as_object_mut() {
                    m.remove("editable");
                }
                if let Some(old) = &old {
                    keep_password_before(old, &mut r);
                }
                r["id"] = old.as_ref().map(|o| o["id"].clone()).unwrap_or_else(|| crate::keys::uuid().into());
                r["creationDate"] = old.as_ref().map(|o| o["creationDate"].clone()).unwrap_or_else(|| iso(now_ms()).into());
                r["deletedDate"] = Value::Null;
                r["folderId"] = Value::Null;
                r["revisionDate"] = after(&old.as_ref().unwrap_or(&Value::Null)["revisionDate"]);
                sh.put(&f.id, &r, old.is_some().then_some(&action["revisionDate"]))?
            }
            // into the folder's Trash for everybody, or back out of it
            Some("sharedTrash") => {
                let f = folder()?;
                let id = id()?;
                let mut r = f.items.iter().find(|x| x["id"] == id.as_str()).cloned().ok_or("no such item in this folder")?;
                if r["revisionDate"] != action["revisionDate"] {
                    return Err(CHANGED_THERE.into());
                }
                r["deletedDate"] = if action["on"] == true { iso(now_ms()).into() } else { Value::Null };
                r["revisionDate"] = after(&r["revisionDate"]);
                sh.put(&f.id, &r, Some(&action["revisionDate"]))?
            }
            // one of the member's own put into a shared folder: a new entry there, and the own one in
            // Trash until the shared one is in its folder (`settle_moves`)
            Some("sharedMove") => {
                let id = id()?;
                let r = self.inner().open.as_ref().ok_or("Passwords is closed")?.vault.items.get(&id).filter(|r| !r["deletedDate"].is_string()).cloned().ok_or("no such item")?;
                if !crate::vault::attachments(&r).is_empty() {
                    return Err("take its attached files off first: a shared folder keeps none".into());
                }
                let f = folder()?;
                let mut new = r.clone();
                new["id"] = crate::keys::uuid().into();
                new["folderId"] = Value::Null;
                new["favorite"] = false.into();
                crate::sharing::check(&new)?;
                let there = sh.share(&f.id, &new, &json!({ "id": id, "mark": mark(&r) }))?;
                let mut i = self.inner();
                if let Some(o) = i.open.as_mut().filter(|o| o.vault.items.get(&id).is_some_and(|now| now["revisionDate"] == r["revisionDate"])) {
                    let store = o.store.clone();
                    // it is shared: one that stays among the own ones is not that one's failure
                    if let Err(e) = o.vault.trash(store.as_ref(), &id, true) {
                        eprintln!("passwords: an entry was shared, and one's own stays: {e}");
                    }
                }
                there
            }
            // for good: only out of its Trash
            Some("sharedDelete") => {
                let f = folder()?;
                let id = id()?;
                if !f.items.iter().any(|x| x["id"] == id.as_str() && x["deletedDate"].is_string()) {
                    return Err("only an entry in Trash is deleted for good".into());
                }
                sh.delete(&f.id, &id, &action["revisionDate"])?;
                Value::Null
            }
            _ => return Err("not a request".into()),
        };
        self.hub.sync_vault(&user);
        Ok(out)
    }

    /// The shared folders are different: the screen and the connected apps read again
    pub fn shared_changed(&self) {
        let Some(user) = self.inner().open.as_ref().map(|o| o.keys.user.clone()) else { return };
        self.host.shared_changed();
        self.hub.sync_vault(&user);
    }

    /// The Passwords screen's reads and writes (passwords.md, The Passwords
    /// screen): the same records, plain, only while Passwords is open. A
    /// change made here reaches the connected Bitwarden apps as SyncVault
    pub fn screen(&self, action: &Value) -> Result<Value, String> {
        if let Some("sharedSave" | "sharedTrash" | "sharedDelete" | "sharedMove") = action["do"].as_str() {
            return self.shared_screen(action);
        }
        let mut i = self.inner();
        let o = i.open.as_mut().ok_or("Passwords is closed")?;
        let store = o.store.clone();
        let user = o.keys.user.clone();
        let id = || action["id"].as_str().map(str::to_string).ok_or_else(|| "which item".to_string());
        let changed = |r: Result<Value, VaultError>| r.map_err(|e| e.to_string());
        let out = match action["do"].as_str() {
            Some("items") => {
                self.settle_moves(o);
                let items: Vec<Value> = o.vault.all_items().into_iter().map(|(mut r, editable)| {
                    r["editable"] = editable.into();
                    // a form opened from it says so when it is saved
                    if let Some(v) = r["id"].as_str().and_then(|id| o.vault.version(id)).map(str::to_string) {
                        r["version"] = v.into();
                    }
                    if editable && r["deletedDate"].is_string() {
                        r["goes"] = r["id"].as_str().and_then(|id| o.vault.goes_at(id)).into();
                    }
                    r
                }).collect();
                let folders: Vec<Value> = o.vault.folders.values().cloned().collect();
                // folders shared with the member: their items, read-only below Write
                let shared: Vec<Value> = self.host.shared().map(|sh| sh.folders().into_iter().map(|f| json!({
                    "id": f.id, "name": f.name, "account": f.account_name, "write": f.rung == crate::sharing::Rung::Write, "items": f.items, "unread": f.unread })).collect()).unwrap_or_default();
                return Ok(json!({ "items": items, "folders": folders, "shared": shared, "revision": o.vault.revision, "away": o.vault.told_away() }));
            }
            // the browser extension (extension.md): what fits the browser's
            // site, without a secret; then one login's values after a press.
            // `ask` in an answer: what the app asks the person first; the
            // answer comes back as `answered`, and the request again
            Some("fits") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                if let Err(h) = o.rush.site(Instant::now(), &page.host) {
                    return crate::rush::say(h);
                }
                return Ok(json!({ "logins": crate::fit::list(o.vault.items.values(), &page) }));
            }
            // the popup's search: logins by their words, no secret; what fits
            // the site open is told as `fits` tells it, and counts as that
            Some("find") => {
                let page = action["origin"].as_str().map(|s| crate::fit::Site::origin(s).ok_or("not a site")).transpose()?;
                let now = Instant::now();
                if let Some(h) = page.as_ref().and_then(|p| o.rush.site(now, &p.host).err()) {
                    return crate::rush::say(h);
                }
                let logins = crate::fit::find(o.vault.items.values(), page.as_ref(), action["text"].as_str().unwrap_or_default());
                if let Err(h) = o.rush.found(now, crate::fit::others(&logins)) {
                    return crate::rush::say(h);
                }
                return Ok(json!({ "logins": logins }));
            }
            // looked at in the popup, or one field of it to copy: a login as
            // one filled is, for its own site. One that asks for the PIN: in the app alone
            Some(what @ ("more" | "field")) => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let id = id()?;
                let r = o.vault.items.get(&id).ok_or("no such login")?;
                let v = match what {
                    "more" => crate::fit::more(r, &page)?,
                    _ => crate::fit::own_field(r, &page, action["at"].as_u64().ok_or("which field")? as usize)?,
                };
                return o.rush.login(Instant::now(), &id).map_or_else(crate::rush::say, |()| Ok(v));
            }
            Some(what @ ("fill" | "code")) => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let id = id()?;
                let r = o.vault.items.get(&id).ok_or("no such login")?;
                let sure = action["near"] == true;
                match what {
                    "code" => crate::fit::has_code(r, &page, sure)?,
                    _ => crate::fit::may(r, &page, sure)?,
                }
                // a browser that asks for one login after another is not a person filling forms
                let now = Instant::now();
                if let Err(h) = o.rush.login(now, &id) {
                    return crate::rush::say(h);
                }
                let proved = o.rush.take(now, &id, &page.host, what);
                if crate::fit::asks(r) && !proved {
                    return Ok(json!({ "ask": { "what": "pin", "name": r["name"], "site": page.host } }));
                }
                return match what {
                    "code" => crate::fit::code(r, &page, sure, proved, (crate::vault::now_ms() / 1000) as u64),
                    _ => crate::fit::values(r, &page, sure, proved),
                };
            }
            // cards and identities: no site's own, so the person is asked every
            // time, and gives the PIN there for one that asks for it
            Some("details") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let kind = crate::details::Kind::read(action["kind"].as_str().unwrap_or_default()).ok_or("neither a card nor an address")?;
                if let Err(h) = o.rush.site(Instant::now(), &page.host) {
                    return crate::rush::say(h);
                }
                return Ok(json!({ "details": crate::details::list(o.vault.items.values(), &page, kind) }));
            }
            Some(what @ "detail") => {
                let form = crate::details::Form::read(action)?;
                let (id, now) = (id()?, Instant::now());
                let r = o.vault.items.get(&id).ok_or("no such entry")?;
                let question = crate::details::question(r, &form)?;
                if let Err(h) = o.rush.login(now, &id) {
                    return crate::rush::say(h);
                }
                if !o.rush.take(now, &id, &form.once(), what) {
                    form.hosts().try_for_each(|h| o.rush.may_ask(now, h))?;
                    return Ok(question);
                }
                return crate::details::values(r, &form.parts.iter().map(String::as_str).collect::<Vec<_>>());
            }
            Some("answered") => {
                use crate::rush::Many;
                let (now, yes) = (Instant::now(), action["yes"] == true);
                match action["what"].as_str() {
                    Some("sites") => o.rush.answered(now, Many::Sites, yes),
                    Some("logins") => o.rush.answered(now, Many::Logins, yes),
                    Some("found") => o.rush.answered(now, Many::Found, yes),
                    Some("pin" | "details" | "passkey" | "newPasskey") if yes => {
                        let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                        let at = match action["what"].as_str() {
                            Some("details") => crate::details::Form::read(action)?.once(),
                            Some(what @ ("passkey" | "newPasskey")) => crate::passkey::once(what, &page.host, action["challenge"].as_str().ok_or("no challenge")?),
                            _ => page.host.clone(),
                        };
                        o.rush.given(now, &id()?, &at);
                    }
                    Some("details") => {
                        let form = crate::details::Form::read(action)?;
                        form.hosts().for_each(|h| o.rush.refuse(now, h));
                    }
                    Some("pin" | "passkey" | "newPasskey") => {}
                    _ => return Err("not a question".into()),
                }
                return Ok(Value::Null);
            }
            // a site wants a passkey made: where it would go, then, after a
            // press on the question, made and saved before the site hears of it
            Some(what @ ("newPasskey" | "makePasskey")) => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let word = |k: &str| action[k].as_str().unwrap_or_default();
                let have = crate::passkey::ids(&action["have"]);
                let wanted = crate::passkey::Wanted { site: &page, rp: word("rp"), challenge: word("challenge"), handle: word("handle"), user: word("user"), display: word("display"), have: &have };
                let now = Instant::now();
                if let Err(h) = o.rush.site(now, &page.host) {
                    return crate::rush::say(h);
                }
                let into = crate::passkey::place(o.vault.items.values(), &wanted)?.cloned();
                if what == "newPasskey" {
                    return Ok(json!({ "into": into.map(|r| json!({ "id": r["id"], "name": r["name"], "asks": crate::fit::asks(&r) })) }));
                }
                // the login that was shown, or a new one; not one that came to fit since
                let id = id()?;
                if into.as_ref().map_or("new", |r| r["id"].as_str().unwrap_or_default()) != id {
                    return Err("the logins for this site have changed: try again".into());
                }
                o.kept.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(60));
                if o.kept.len() >= crate::rush::AT_ONCE {
                    return Err("many logins were saved just now: wait a minute".into());
                }
                let into = into.unwrap_or_else(|| crate::fit::fresh(&page, "", wanted.user, ""));
                let proved = o.rush.take(now, &id, &crate::passkey::once("newPasskey", &page.host, wanted.challenge), what);
                if (action["verify"] == true || crate::fit::asks(&into)) && !proved {
                    return Ok(json!({ "ask": { "what": "newPasskey", "name": into["name"], "site": wanted.rp } }));
                }
                let (r, answer) = crate::passkey::make(into, &wanted, proved, &crate::vault::iso(crate::vault::now_ms()))?;
                changed(if id == "new" { o.vault.create(store.as_ref(), r) } else { o.vault.update(store.as_ref(), &id, r, None) })?;
                o.kept.push(now);
                answer
            }
            // the passkeys a site may ask for, then one of them signs after a
            // press: `origin` is the browser's word for the site, `rp` the page's
            Some(what @ ("passkeys" | "passkey")) => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let allow = crate::passkey::ids(&action["allow"]);
                let challenge = action["challenge"].as_str().unwrap_or_default();
                let asked = crate::passkey::Asked { site: &page, rp: action["rp"].as_str().unwrap_or_default(), challenge, allow: &allow };
                let now = Instant::now();
                if what == "passkeys" {
                    if let Err(h) = o.rush.site(now, &page.host) {
                        return crate::rush::say(h);
                    }
                    return Ok(json!({ "logins": crate::passkey::list(o.vault.items.values(), &asked) }));
                }
                let (id, key) = (id()?, action["passkey"].as_str().unwrap_or_default());
                let r = o.vault.items.get(&id).ok_or("no such login")?;
                if !crate::passkey::list([r].into_iter(), &asked).iter().any(|k| k["passkey"] == key) {
                    return Err("this passkey is not for this site".into());
                }
                if let Err(h) = o.rush.login(now, &id) {
                    return crate::rush::say(h);
                }
                // the PIN given for this one request, and said to the site only then
                let proved = o.rush.take(now, &id, &crate::passkey::once("passkey", &page.host, challenge), what);
                if (action["verify"] == true || crate::fit::asks(r)) && !proved {
                    return Ok(json!({ "ask": { "what": "passkey", "name": r["name"], "site": page.host } }));
                }
                let (answer, counter) = crate::passkey::sign(r, key, &asked, proved)?;
                if let Some(n) = counter {
                    let r = crate::passkey::counted(r, key, n);
                    changed(o.vault.update(store.as_ref(), &id, r, None))?;
                }
                answer
            }
            // a new password for a form that asks for one: nothing of the vault
            Some("make") => {
                let p = match action["words"].as_u64() {
                    Some(n) => crate::made::words(n as usize, action["digits"] != false),
                    None => crate::made::password(action["length"].as_u64().unwrap_or(20) as usize, action["digits"] != false, action["symbols"] != false),
                };
                if o.made.len() >= crate::recent::MOST {
                    o.made.remove(0);
                }
                o.made.push(p.clone());
                // `words`: that it makes those too, which a browser from after an app asks for only then
                return Ok(json!({ "password": p, "words": true }));
            }
            // a login just sent in the browser: known, changed or new; then
            // kept after a press, the password before it kept too
            // a password pasted on a site: whether it is another's
            Some("elsewhere") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let now = Instant::now();
                if let Err(h) = o.rush.site(now, &page.host).and_then(|()| o.rush.paste(now)) {
                    return crate::rush::say(h);
                }
                return Ok(json!({ "of": crate::fit::elsewhere(o.vault.items.values(), &page, action["password"].as_str().unwrap_or_default()) }));
            }
            // the same folders for a login typed in the browser's popup
            Some("folders") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                if let Err(h) = o.rush.site(Instant::now(), &page.host) {
                    return crate::rush::say(h);
                }
                return Ok(json!({ "folders": named(&o.vault) }));
            }
            Some("known") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                if let Err(h) = o.rush.site(Instant::now(), &page.host) {
                    return crate::rush::say(h);
                }
                if let Err(h) = o.rush.compare(Instant::now(), &page.host) {
                    return crate::rush::say(h);
                }
                let mut v = crate::fit::known(o.vault.items.values(), &page, action["user"].as_str().unwrap_or_default(), action["password"].as_str().unwrap_or_default());
                // where a new one may go: the person's own folders, by name
                if v["state"] == "new" {
                    v["folders"] = named(&o.vault);
                }
                return Ok(v);
            }
            Some("keep") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let (user, password) = (action["user"].as_str().unwrap_or_default(), action["password"].as_str().filter(|p| !p.is_empty()).ok_or("no password")?);
                let now = Instant::now();
                room(&mut o.kept, now)?;
                let made = match action["id"].as_str() {
                    Some(id) => {
                        let old = o.vault.items.get(id).ok_or("no such login")?;
                        let r = crate::fit::changed(old, &page, user, password, &crate::vault::iso(crate::vault::now_ms()))?;
                        changed(o.vault.update(store.as_ref(), id, r, None))?
                    }
                    None => {
                        if crate::fit::known(o.vault.items.values(), &page, user, password)["state"] == "same" {
                            return Err(if user.trim().is_empty() { "this login is saved already" } else { "there is a login for this user name already: look at it in Commonty" }.into());
                        }
                        let mut r = crate::fit::fresh(&page, action["name"].as_str().unwrap_or_default(), user, password);
                        // one deleted since it was named: saved all the same, in none
                        if let Some(f) = action["folder"].as_str().filter(|f| o.vault.folders.contains_key(*f)) {
                            r["folderId"] = f.into();
                        }
                        changed(o.vault.create(store.as_ref(), r))?
                    }
                };
                o.kept.push(now);
                // its id alone: the answer goes to a browser
                json!({ "id": made["id"] })
            }
            // the codes a site's QR picture sets up, for a login without: whose
            // they are, and with `keep`, after a second press, kept. Never the key
            Some("picture") => {
                let page = crate::fit::Site::origin(action["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
                let (id, now) = (id()?, Instant::now());
                let r = o.vault.items.get(&id).ok_or("no such login")?;
                // whether it may have them at all, before the picture is looked at
                crate::fit::with_codes(r, &page, "")?;
                if let Err(h) = o.rush.login(now, &id) {
                    return crate::rush::say(h);
                }
                let dots = |k: &str| action[k].as_u64().unwrap_or(0);
                let Some(set_up) = crate::codes::SetUp::seen(dots("wide"), dots("high"), action["dots"].as_str().unwrap_or_default()) else {
                    return Ok(json!({ "read": false }));
                };
                let with = crate::fit::with_codes(r, &page, &set_up.keep)?;
                if action["keep"] != true {
                    return Ok(json!({ "read": true, "site": set_up.site, "account": set_up.account }));
                }
                room(&mut o.kept, now)?;
                changed(o.vault.update(store.as_ref(), &id, with, None))?;
                o.kept.push(now);
                json!({ "id": id })
            }
            Some("save") => {
                let mut record = action["item"].clone();
                if record.as_object().is_none_or(Vault::key_fields) {
                    return Err("an item never carries keys".into());
                }
                let mut opened = None;
                if let Some(m) = record.as_object_mut() {
                    m.remove("editable");
                    m.remove("goes");
                    opened = m.remove("version").and_then(|v| v.as_str().map(str::to_string));
                }
                match record.get("id").and_then(Value::as_str).map(str::to_string) {
                    Some(id) => {
                        // a form opened from a version that another took the place of, by a
                        // sync since: told by the versions, for clocks can be wrong
                        let now = o.vault.items.get(&id).cloned().unwrap_or_default();
                        let older = opened.filter(|v| o.vault.version(&id).is_some_and(|now| now != v));
                        if let Some(v) = older {
                            // one that does not read any more is still never written over
                            let before = o.vault.as_opened(store.as_ref(), &id, &v).unwrap_or(now);
                            keep_password_before(&before, &mut record);
                            let mut saved = changed(o.vault.save_beside(store.as_ref(), &id, &before, record, &v))?;
                            let name = format!("items/{id}.json");
                            saved["beside"] = o.vault.copies.iter().find(|(_, c)| c.of == name).map(|(copy, _)| copy.clone()).into();
                            saved
                        } else {
                            keep_password_before(&now, &mut record);
                            let mut saved = changed(o.vault.update(store.as_ref(), &id, record, action["revisionDate"].as_str()))?;
                            saved["version"] = o.vault.version(&id).into();
                            saved
                        }
                    }
                    None => {
                        let mut made = changed(o.vault.create(store.as_ref(), record))?;
                        made["version"] = made["id"].as_str().and_then(|id| o.vault.version(id)).into();
                        made
                    }
                }
            }
            // two versions of an entry side by side: what differs, and one made of both (versions.rs)
            Some("earlier") => {
                let all = o.vault.earlier(store.as_ref(), &id()?).map_err(|e| e.to_string())?;
                return Ok(json!({ "versions": all.into_iter().map(|(version, at, _)| json!({ "version": version, "at": at })).collect::<Vec<_>>() }));
            }
            Some("compare") => return o.vault.compare(store.as_ref(), &id()?, action["version"].as_str()).map_err(|e| e.to_string()),
            Some("settle") => {
                let list = |k: &str| action[k].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect::<std::collections::BTreeSet<_>>());
                let choice = crate::versions::Choice { take: list("take").unwrap_or_default(), passkeys: list("passkeys"), attachments: list("attachments") };
                changed(o.vault.settle(store.as_ref(), &id()?, action["version"].as_str(), &choice))?
            }
            Some("trash") => changed(o.vault.trash(store.as_ref(), &id()?, action["on"].as_bool().unwrap_or(true)))?,
            Some("purge") => {
                o.vault.purge(store.as_ref(), &id()?).map_err(|e| e.to_string())?;
                Value::Null
            }
            Some("importPreview") => {
                use base64::Engine;
                let b64 = base64::engine::general_purpose::STANDARD;
                let file = b64.decode(action["file"].as_str().ok_or("which file")?.as_bytes()).map_err(|_| "the file did not arrive whole")?;
                let keyfile = action["keyfile"].as_str().map(|k| b64.decode(k.as_bytes())).transpose().map_err(|_| "the key file did not arrive whole")?;
                let col = |k: &str| action["mapping"][k].as_u64().map(|n| n as usize);
                let mapping = action["mapping"].is_object().then(|| crate::import::csvs::Mapping { name: col("name"), url: col("url"), username: col("username"), password: col("password"), notes: col("notes"), totp: col("totp"), folder: col("folder") });
                let parsed = crate::import::parse_any(&file, action["password"].as_str(), keyfile.as_deref(), mapping.as_ref())?;
                // what is not here cannot be told from what the file adds
                if o.vault.away.keys().any(|f| f.starts_with("items/")) {
                    return Err("Some of your entries are not on this device yet, so an import could add them twice. Try again when Commonty's boxes answer.".into());
                }
                let existing: Vec<Value> = o.vault.items.values().cloned().collect();
                let (parsed, dups) = crate::import::without_duplicates(parsed, &existing);
                let mut summary = parsed.summary(dups);
                let token: String = crate::crypto::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
                o.staged = Some(Staged { token: token.clone(), parsed });
                summary["token"] = token.into();
                return Ok(summary);
            }
            Some("importRun") => {
                let staged = o.staged.as_ref().filter(|s| action["token"].as_str().is_some_and(|t| crate::crypto::same(t.as_bytes(), s.token.as_bytes()))).ok_or("this import is not waiting: choose the file again")?;
                // put in the list once it is stored: until then all of it is made beside the
                // list, and the file waits, so the same import can be run again
                let mut vault = o.vault.clone();
                // every item into one folder the member names, or each to its own
                let into = action["into"].as_str().map(str::trim).filter(|f| !f.is_empty()).map(str::to_string);
                let mut folder_ids: std::collections::HashMap<String, String> = vault.folders.values().filter_map(|f| Some((f["name"].as_str()?.to_string(), f["id"].as_str()?.to_string()))).collect();
                let (mut added, mut files, mut failed) = (0usize, 0usize, Vec::new());
                // every write held and made together: a big import is one save, not one a file
                let buffered = crate::vault::Buffered::new(store.as_ref());
                for e in &staged.parsed.items {
                    let name = e.record["name"].as_str().unwrap_or("--").to_string();
                    let mut record = e.record.clone();
                    let folder = into.clone().or(e.folder.clone());
                    if let Some(f) = folder {
                        if !folder_ids.contains_key(&f) {
                            match vault.save_folder(&buffered, None, &f) {
                                Ok(made) => {
                                    folder_ids.insert(f.clone(), made["id"].as_str().unwrap_or_default().to_string());
                                }
                                Err(err) => {
                                    failed.push(format!("{name}: {err}"));
                                    continue;
                                }
                            }
                        }
                        record["folderId"] = folder_ids[&f].clone().into();
                    }
                    match vault.create(&buffered, record) {
                        Ok(made) => {
                            added += 1;
                            let id = made["id"].as_str().unwrap_or_default().to_string();
                            for (fname, bytes) in &e.files {
                                let att: String = crate::crypto::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
                                match vault.add_attachment(&buffered, &id, &att, fname, bytes) {
                                    Ok(_) => files += 1,
                                    Err(err) => failed.push(format!("{name}: the attachment {fname:?}: {err}")),
                                }
                            }
                        }
                        Err(err) => failed.push(format!("{name}: {err}")),
                    }
                }
                // the folders, the items and their files: one write
                buffered.flush().map_err(|e| format!("The import could not be saved, and nothing was added: {e}"))?;
                o.staged = None;
                o.vault = vault;
                // the versions they were saved as: the next edits are made on them
                o.vault.reread(store.as_ref());
                json!({ "added": added, "files": files, "failed": failed.iter().take(20).collect::<Vec<_>>(), "failedCount": failed.len() })
            }
            Some("export") => {
                let items: Vec<Value> = o.vault.items.values().cloned().collect();
                let folders: Vec<Value> = o.vault.folders.values().cloned().collect();
                let password = action["password"].as_str().filter(|p| !p.is_empty());
                return Ok(json!({ "text": crate::import::json::export(&folders, &items, password)? }));
            }
            // Bitwarden's zip export: data.json and attachments/<item>/<file>, unprotected (as
            // Bitwarden's is); the bytes come back as base64
            Some("exportZip") => {
                use base64::Engine;
                let items: Vec<Value> = o.vault.items.values().cloned().collect();
                let folders: Vec<Value> = o.vault.folders.values().cloned().collect();
                let data = crate::import::json::export(&folders, &items, None)?;
                let mut files: Vec<(String, Vec<u8>)> = Vec::new();
                let mut total = 0usize;
                for r in items.iter().filter(|r| r["deletedDate"].is_null()) {
                    let id = r["id"].as_str().unwrap_or_default();
                    let mut used: Vec<String> = Vec::new();
                    for a in crate::vault::attachments(r) {
                        let (Some(att), Some(name)) = (a["id"].as_str(), a["fileName"].as_str()) else { continue };
                        // one folder per item: a name that repeats gets its attachment's id in front
                        let base: String = name.rsplit(['/', '\\']).next().unwrap_or(name).chars().filter(|c| !c.is_control()).collect();
                        let base = if base.is_empty() || base == ".." || base == "." { att.to_string() } else { base };
                        let file = if used.contains(&base) { format!("{att}-{base}") } else { base };
                        used.push(file.clone());
                        // by the record's size, before a byte is read: a file of 500 MB is never held for this
                        total += a["size"].as_u64().unwrap_or(0) as usize;
                        if total > crate::import::zip::MOST_TOTAL as usize {
                            return Err("the attachments are over 200 MB together: export without them".into());
                        }
                        let bytes = store.get(&format!("files/{id}/{att}")).map_err(|e| format!("an attachment could not be read: {e}"))?;
                        files.push((format!("attachments/{id}/{file}"), bytes));
                    }
                }
                let mut all: Vec<(&str, &[u8])> = vec![("data.json", data.as_bytes())];
                all.extend(files.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
                return Ok(json!({ "zip": base64::engine::general_purpose::STANDARD.encode(crate::import::zip::write(&all)), "files": files.len() }));
            }
            // an item's attachments from the screen: added, read back, taken off (own items only)
            Some("attachmentAdd") => {
                use base64::Engine;
                let item = id()?;
                if !o.vault.items.contains_key(&item) {
                    return Err("no such item".into());
                }
                let name = action["name"].as_str().map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).trim().to_string()).filter(|n| !n.is_empty() && n != ".." && n != ".").ok_or("the file's name")?;
                let data = base64::engine::general_purpose::STANDARD.decode(action["data"].as_str().ok_or("the file")?.as_bytes()).map_err(|_| "the file did not arrive whole")?;
                let att: String = crate::crypto::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
                changed(o.vault.add_attachment(store.as_ref(), &item, &att, &name, &data))?
            }
            Some("attachmentGet") => {
                use base64::Engine;
                let (name, bytes) = o.vault.attachment(store.as_ref(), &id()?, action["attachment"].as_str().ok_or("which attachment")?).map_err(|e| e.to_string())?;
                return Ok(json!({ "name": name, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
            }
            Some("attachmentDelete") => changed(o.vault.remove_attachment(store.as_ref(), &id()?, action["attachment"].as_str().ok_or("which attachment")?))?,
            // the Passwords screen's Sends: listed with the address to share, made, deleted
            Some("sends") => {
                let links = self.host.links();
                let list: Vec<Value> = o.vault.sends.values().map(|r| {
                    let mut v = json!({ "id": r["id"], "type": r["type"], "name": r["name"], "notes": r["notes"], "text": r["text"], "fileName": r["fileName"], "size": r["size"],
                        "expirationDate": r["expirationDate"], "deletionDate": r["deletionDate"], "accessCount": r["accessCount"], "maxAccessCount": r["maxAccessCount"],
                        "hasPassword": r["hasPassword"], "disabled": r["disabled"] });
                    v["link"] = links.as_ref().map(|l| l.link(r["accessId"].as_str().unwrap_or_default(), r["secret"].as_str().unwrap_or_default())).into();
                    v
                }).collect();
                return Ok(json!({ "available": links.is_some(), "sends": list }));
            }
            Some("sendSave") => {
                // a text Send made here: sealed as an app would seal it, under a key of its own
                let links = self.host.links().ok_or("Sends need the link page, which this device does not have yet")?;
                let secret = crate::crypto::random::<16>();
                let k = SymKey::send(&secret);
                let days = action["deleteInDays"].as_u64().filter(|d| (1..=31).contains(d)).ok_or("delete it in 1 to 31 days")?;
                let deletion = crate::vault::iso(crate::vault::now_ms() + days as i64 * 86_400_000);
                let s = |k2: &str| action[k2].as_str().unwrap_or("").to_string();
                let req = json!({ "type": 0, "key": o.keys.user_key.encrypt(&secret).to_string(), "name": k.encrypt_text(&s("name")),
                    "notes": if s("notes").is_empty() { Value::Null } else { k.encrypt_text(&s("notes")).into() },
                    "text": { "text": k.encrypt_text(&s("text")), "hidden": action["hidden"].as_bool().unwrap_or(false) },
                    "maxAccessCount": action["maxAccessCount"], "deletionDate": deletion, "disabled": false, "hideEmail": false });
                let old = action["id"].as_str().and_then(|i| o.vault.sends.get(i)).cloned();
                let (mut r, keep) = match &old {
                    Some(old) => {
                        // an edit keeps its link and its key
                        let mut req = req;
                        let ok = SymKey::send(&B64URL.decode(old["secret"].as_str().unwrap_or("")).ok().and_then(|b| <[u8; 16]>::try_from(b.as_slice()).ok()).ok_or("the Send's key")?);
                        req["key"] = o.keys.user_key.encrypt(&B64URL.decode(old["secret"].as_str().unwrap_or("")).unwrap_or_default()).to_string().into();
                        req["name"] = ok.encrypt_text(&s("name")).into();
                        req["notes"] = if s("notes").is_empty() { Value::Null } else { ok.encrypt_text(&s("notes")).into() };
                        req["text"] = json!({ "text": ok.encrypt_text(&s("text")), "hidden": action["hidden"].as_bool().unwrap_or(false) });
                        (crate::sends::open(&req, &o.keys.user_key, Some(old))?, old["hasPassword"] == true && action["password"].as_str().is_none_or(str::is_empty))
                    }
                    None => (crate::sends::open(&req, &o.keys.user_key, None)?, false),
                };
                if keep {
                    return Err("Enter the shared link's password again to change what it holds".into());
                }
                r["hasPassword"] = false.into();
                let password = action["password"].as_str().filter(|p| !p.is_empty());
                match self.send_publish(o, links.as_ref(), r, None, password, None) {
                    Ok(v) => v,
                    Err(_) => return Err("the link page did not take it".into()),
                }
            }
            Some("sendDelete") => {
                let id = id()?;
                let r = o.vault.sends.get(&id).cloned().ok_or("no such shared link")?;
                if let Some(links) = self.host.links() {
                    links.withdraw(r["accessId"].as_str().unwrap_or_default())?;
                }
                o.vault.delete_send(store.as_ref(), &id).map_err(|e| e.to_string())?;
                Value::Null
            }
            // Emergency access: who may ask, the waits, the requests to refuse
            Some("emergency") => {
                let em = self.host.emergency();
                let grants: Vec<Value> = o.vault.grants.values().cloned().collect();
                let requests: Vec<Value> = em.as_ref().map(|e| e.requests().into_iter().map(|(g, who, at)| json!({ "grant": g, "grantee": who, "at": crate::vault::iso(at) })).collect()).unwrap_or_default();
                return Ok(json!({ "available": em.is_some(), "grants": grants, "requests": requests, "waits": [1, 90], "defaultWait": crate::emergency::DEFAULT_WAIT_DAYS }));
            }
            Some("emergencyGrant") => {
                let em = self.host.emergency().ok_or("emergency access needs the boxes and the users Worker, which this device does not reach yet")?;
                let who = action["grantee"].as_str().map(str::trim).filter(|w| !w.is_empty() && w.len() <= 100 && w.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))).ok_or("who may ask")?.to_string();
                if self.host.member().is_some_and(|(me, _)| me == who) {
                    return Err("choose someone else".into());
                }
                let days = action["waitDays"].as_u64().and_then(|d| u32::try_from(d).ok()).unwrap_or(crate::emergency::DEFAULT_WAIT_DAYS);
                // a grantee already named has their wait changed, not a second grant
                let id = o.vault.grants.values().find(|g| g["grantee"] == who.as_str()).and_then(|g| g["id"].as_str().map(str::to_string)).unwrap_or_else(crate::keys::uuid);
                let key = em.vault_key()?;
                crate::emergency::grant(&id, days, &key, &em.devices(&who)?, em.boxes().as_ref(), em.worker().as_ref())?;
                let r = json!({ "id": id, "grantee": who, "waitDays": days, "madeAt": crate::vault::iso(crate::vault::now_ms()) });
                changed(o.vault.save_grant(store.as_ref(), r))?
            }
            Some("emergencyRefuse") => {
                let em = self.host.emergency().ok_or("emergency access is not available here yet")?;
                let id = id()?;
                // both holders, whatever one of them answers: a refusal that reaches one is still a refusal
                let (b, w) = (em.boxes().refuse(&id), em.worker().refuse(&id));
                if b.is_err() && w.is_err() {
                    return Err("no such grant".into());
                }
                Value::Null
            }
            Some("emergencyEnd") => {
                let id = id()?;
                o.vault.delete_grant(store.as_ref(), &id).map_err(|e| e.to_string())?;
                if let Some(em) = self.host.emergency() {
                    em.boxes().end(&id);
                    em.worker().end(&id);
                    // access already given ends with a new epoch; the others' shares are made again from it
                    em.rotate_vault_key()?;
                    let key = em.vault_key()?;
                    for g in o.vault.grants.values() {
                        let (gid, who, days) = (g["id"].as_str().unwrap_or_default(), g["grantee"].as_str().unwrap_or_default(), g["waitDays"].as_u64().unwrap_or(7) as u32);
                        crate::emergency::grant(gid, days, &key, &em.devices(who)?, em.boxes().as_ref(), em.worker().as_ref())?;
                    }
                }
                Value::Null
            }
            Some("folder") => changed(o.vault.save_folder(store.as_ref(), action["id"].as_str(), action["name"].as_str().unwrap_or("")))?,
            Some("deleteFolder") => {
                o.vault.delete_folder(store.as_ref(), &id()?).map_err(|e| e.to_string())?;
                Value::Null
            }
            _ => return Err("no such Passwords action".into()),
        };
        drop(i);
        self.hub.sync_vault(&user);
        Ok(out)
    }

    /// The Bitwarden apps signed in: (session id, app, device name)
    pub fn signed_in(&self) -> Vec<(String, &'static str, String)> {
        self.inner().sessions.list().into_iter().map(|s| (s.id, s.app.words(), s.device_name)).collect()
    }

    pub fn sign_out(&self, id: &str) {
        self.inner().sessions.end(id);
        self.hub.log_out(id);
    }

    /// Storage changed under the index (a sync): read again, and tell the
    /// connected apps when anything moved
    pub fn synced(&self) {
        let Some(store) = self.inner().open.as_ref().map(|o| o.store.clone()) else { return };
        // nothing is held while a box is waited for
        store.fetch();
        self.read_again();
    }

    /// Whether some records are not on this device yet, while open
    pub fn has_away(&self) -> bool {
        self.inner().open.as_ref().is_some_and(|o| !o.vault.away.is_empty())
    }

    // the index from what is on this device now
    fn read_again(&self) {
        let mut i = self.inner();
        let Some(o) = i.open.as_mut() else { return };
        let Ok(mut fresh) = o.vault.again(o.store.as_ref()) else { return };
        let came = !o.vault.away.is_empty() && fresh.away != o.vault.away;
        let same = fresh.items == o.vault.items && fresh.folders == o.vault.folders && fresh.copies.keys().eq(o.vault.copies.keys());
        // the same to every app, perhaps by a newer version (saved again
        // elsewhere): the next edit is made on that one
        if same && fresh.same_versions(&o.vault) {
            return;
        }
        fresh.revision = if same { o.vault.revision } else { now_ms().max(o.vault.revision + 1) };
        o.vault = fresh;
        let user = o.keys.user.clone();
        drop(i);
        if came {
            self.host.arrived();
        }
        if !same {
            self.hub.sync_vault(&user);
        }
    }

    fn member(&self) -> (String, String) {
        self.host.member().unwrap_or_else(|| ("member".into(), "Member".into()))
    }


    // the session a request's bearer token speaks for
    fn authed(&self, req: &Request) -> Option<String> {
        Self::authed_in(&self.inner(), req)
    }

    // the same, for one that holds the state already (the lock is not taken twice)
    fn authed_in(i: &Inner, req: &Request) -> Option<String> {
        let token = req.header("authorization").and_then(|h| h.strip_prefix("Bearer ")).map(str::to_string).or_else(|| req.param("access_token"))?;
        let o = i.open.as_ref()?;
        let id = tokens::check(&o.keys.token, &token)?;
        i.sessions.get(&id).map(|s| s.id.clone())
    }

    fn token_answer(&self, o: &Open, session: &tokens::Session, refresh: &str) -> Value {
        let (username, name) = self.member();
        let email = format!("{username}@commonty.org");
        let access = tokens::access_token(
            &o.keys.token,
            &Claims { user: &o.keys.user, email: &email, name: &name, session: &session.id, client: session.app.id(), device: &session.device, stamp: &o.keys.stamp },
            tokens::ACCESS_LIFE,
        );
        json!({
            "access_token": access,
            "expires_in": tokens::ACCESS_LIFE.as_secs(),
            "token_type": "Bearer",
            "refresh_token": refresh,
            "scope": "api offline_access",
            "Key": o.keys.sealed_user_key(),
            "PrivateKey": o.keys.sealed_private_key(),
            "AccountKeys": { "publicKeyEncryptionKeyPair": { "wrappedPrivateKey": o.keys.sealed_private_key(), "publicKey": o.keys.public_key() } },
            "Kdf": 0,
            "KdfIterations": 600000,
            "KdfMemory": null,
            "KdfParallelism": null,
            "ForcePasswordReset": false,
            "ResetMasterPassword": false,
            "MasterPasswordPolicy": null,
            "UserDecryptionOptions": {
                "HasMasterPassword": false,
                "KeyConnectorOption": { "KeyConnectorUrl": format!("{}/key-connector", self.base()) },
                "Object": "userDecryptionOptions"
            },
        })
    }

    fn base(&self) -> String {
        self.base.lock().map(|b| b.clone()).unwrap_or_default()
    }

    fn token(&self, req: &Request) -> Response {
        let f = form(&req.body);
        let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let mut i = self.inner();
        if i.open.is_none() {
            return grant_error("invalid_grant");
        }
        match get("grant_type").as_deref() {
            Some("authorization_code") => {
                let (Some(code), Some(client), Some(verifier), Some(redirect)) = (get("code"), get("client_id"), get("code_verifier"), get("redirect_uri")) else {
                    return grant_error("invalid_request");
                };
                let app = match i.signins.spend(&code, &client, &verifier, &redirect, Instant::now()) {
                    Ok(a) => a,
                    Err(_) => return grant_error("invalid_grant"),
                };
                let device = get("deviceIdentifier").unwrap_or_default();
                let device_name = get("deviceName").unwrap_or_else(|| app.words().to_string());
                let (session, refresh) = i.sessions.open(app, &device, &device_name);
                let o = i.open.as_ref().expect("open");
                Response::json(200, &self.token_answer(o, &session, &refresh))
            }
            Some("refresh_token") => {
                let Some(r) = get("refresh_token") else { return grant_error("invalid_request") };
                let Some((session, next)) = i.sessions.refresh(&r) else { return grant_error("invalid_grant") };
                let o = i.open.as_ref().expect("open");
                let mut answer = self.token_answer(o, &session, &next);
                // a refresh answers the tokens only
                if let Some(m) = answer.as_object_mut() {
                    m.retain(|k, _| matches!(k.as_str(), "access_token" | "expires_in" | "token_type" | "refresh_token" | "scope"));
                }
                Response::json(200, &answer)
            }
            // no master password, no API keys: password and client_credentials refused
            _ => grant_error("unsupported_grant_type"),
        }
    }

    fn profile(&self, o: &Open) -> Value {
        let (username, name) = self.member();
        json!({
            "object": "profile",
            "id": o.keys.user,
            "name": name,
            "email": format!("{username}@commonty.org"),
            "emailVerified": true,
            "premium": true,
            "premiumFromOrganization": false,
            "culture": "en-US",
            "twoFactorEnabled": false,
            "key": o.keys.sealed_user_key(),
            "privateKey": o.keys.sealed_private_key(),
            "accountKeys": { "publicKeyEncryptionKeyPair": { "wrappedPrivateKey": o.keys.sealed_private_key(), "publicKey": o.keys.public_key() } },
            "securityStamp": o.keys.stamp,
            "forcePasswordReset": false,
            "usesKeyConnector": true,
            "avatarColor": null,
            "creationDate": iso(0),
            "verifyDevices": false,
            "organizations": std::iter::once(self.home_org(o)).chain(self.shared_orgs(o)).collect::<Vec<_>>(),
            "providers": [],
            "providerOrganizations": [],
        })
    }

    /// The organisations of the accounts that share folders with the member
    fn shared_orgs(&self, o: &Open) -> Vec<Value> {
        let Some(sh) = self.host.shared() else { return vec![] };
        let mut seen: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for f in sh.folders() {
            if seen.contains(&f.account) {
                continue;
            }
            seen.push(f.account.clone());
            let mut v = self.org_view(o, &derive_id(&f.account, "org"), &f.account_name, &org_key_of(&o.org_key, &f.account));
            v["usePolicies"] = false.into();
            v["identifier"] = derive_id(&f.account, "identifier").into();
            out.push(v);
        }
        out
    }

    // the Passwords home organisation: no items, it carries the policies
    fn home_org(&self, o: &Open) -> Value {
        self.org_view(o, &home_org_id(&o.keys.user), "Commonty", &o.org_key)
    }

    fn org_view(&self, o: &Open, id: &str, name: &str, org_key: &SymKey) -> Value {
        let key = rsa_encrypt(&o.keys.rsa.public_spki(), &org_key.to_bytes()).map(|e| e.to_string()).unwrap_or_default();
        json!({
            "object": "profileOrganization",
            "id": id,
            "name": name,
            "identifier": "commonty",
            "type": 2,
            "status": 2,
            "enabled": true,
            "usePolicies": true,
            "useTotp": true,
            "use2fa": false,
            "useEvents": false,
            "useApi": false,
            "useGroups": false,
            "useDirectory": false,
            "useSso": true,
            "useKeyConnector": false,
            "useResetPassword": false,
            "useRiskInsights": false,
            "usersGetPremium": true,
            "selfHost": true,
            "seats": 1,
            "maxCollections": 0,
            "keyConnectorEnabled": false,
            "keyConnectorUrl": null,
            "ssoBound": false,
            "permissions": { "manageResetPassword": false, "managePolicies": false },
            "key": key,
            "resetPasswordEnrolled": false,
            "hasPublicAndPrivateKeys": false,
            "familySponsorshipAvailable": false,
            "planProductType": 0,
            "productTierType": 0,
        })
    }

    fn policies(&self, o: &Open) -> Vec<Value> {
        let org = home_org_id(&o.keys.user);
        let minutes = *self.minutes.lock().unwrap_or_else(|e| e.into_inner());
        let mut p = vec![json!({ "object": "policy", "id": derive_id(&org, "pin"), "organizationId": org, "type": 14, "data": null, "enabled": true, "revisionDate": iso(0) })];
        if minutes > 0 {
            p.push(json!({
                "object": "policy", "id": derive_id(&org, "timeout"), "organizationId": org, "type": 9,
                "data": { "type": "custom", "minutes": minutes, "action": "logOut" }, "enabled": true, "revisionDate": iso(0)
            }));
        }
        p
    }

    fn sealed(&self, o: &Open, record: &Value, editable: bool) -> Result<Value, Response> {
        let mut c = cipher::seal(record, &o.keys.user_key).map_err(|e| error(500, &e.to_string()))?;
        if !editable {
            c["edit"] = false.into();
        }
        Ok(c)
    }

    /// A Send kept and handed to the link service. The link's file goes first: a record
    /// never lists a link that is not there. `keep` is the link's file as it was, kept
    /// when a protected Send changes only its dates (its password is not known here)
    fn send_publish(&self, o: &mut Open, links: &dyn crate::sends::Links, mut r: Value, sealed_file: Option<Vec<u8>>, password: Option<&str>, keep: Option<Vec<u8>>) -> Result<Value, Response> {
        let blob = match keep {
            Some(b) => b,
            None => {
                r["hasPassword"] = password.is_some().into();
                crate::sends::public_blob(&r, sealed_file.as_deref(), password).map_err(|e| error(400, &e))?
            }
        };
        let id = r["id"].as_str().unwrap_or_default().to_string();
        let expires = [r["expirationDate"].as_str(), r["deletionDate"].as_str()].into_iter().flatten().filter_map(crate::vault::parse_iso).min();
        links.publish(r["accessId"].as_str().unwrap_or_default(), &blob, expires, r["maxAccessCount"].as_u64().and_then(|n| u32::try_from(n).ok())).map_err(|e| error(503, &e))?;
        let store = o.store.clone();
        store.put(&format!("files/sends/{id}.pub"), &blob).map_err(|e| error(503, &e))?;
        if let Some(f) = &sealed_file {
            store.put(&format!("files/sends/{id}"), f).map_err(|e| error(503, &e))?;
        }
        let saved = o.vault.save_send(store.as_ref(), r).map_err(vault_error)?;
        self.hub.sync_vault(&o.keys.user);
        Ok(saved)
    }

    // An app names an entry by its id alone, and other people choose the ids in their
    // folders: the member's own comes first, and one that is in two folders is neither's
    fn shared_find(&self, o: &Open, id: &str) -> Option<(crate::sharing::Folder, Value)> {
        if o.vault.items.contains_key(id) {
            return None;
        }
        let mut found = self.host.shared()?.folders().into_iter().filter_map(|f| {
            let r = f.items.iter().find(|r| r["id"] == id)?.clone();
            Some((f, r))
        });
        found.next().filter(|_| found.next().is_none())
    }

    /// The folder's writer, when the member's grant lets them write there
    fn shared_writable(&self, f: &crate::sharing::Folder) -> Result<Arc<dyn crate::sharing::Shared>, Response> {
        if f.rung != crate::sharing::Rung::Write {
            return Err(error(403, "This folder is shared to view only."));
        }
        self.host.shared().ok_or_else(|| error(404, "Resource not found."))
    }

    /// The folder an app names in `collectionIds`, and its writer
    fn shared_target(&self, body: &Value) -> Result<(crate::sharing::Folder, Arc<dyn crate::sharing::Shared>), Response> {
        let want = body["collectionIds"].as_array().and_then(|c| c.first()).and_then(Value::as_str).ok_or_else(|| error(400, "a folder"))?;
        let f = self.host.shared().and_then(|s| s.folders().into_iter().find(|f| f.id == want)).ok_or_else(|| error(404, "Resource not found."))?;
        let sh = self.shared_writable(&f)?;
        Ok((f, sh))
    }

    fn shared_sealed(&self, o: &Open, f: &crate::sharing::Folder, r: &Value) -> Result<Value, Response> {
        let mut c = cipher::seal(r, &org_key_of(&o.org_key, &f.account)).map_err(|e| error(500, &e.to_string()))?;
        c["organizationId"] = derive_id(&f.account, "org").into();
        c["collectionIds"] = json!([f.id]);
        c["edit"] = (f.rung == crate::sharing::Rung::Write).into();
        Ok(c)
    }

    /// What the apps see of shared folders: a collection each, and their items under the
    /// sharing account's organisation key (read-only below Write)
    fn shared_view(&self, o: &Open) -> Result<(Vec<Value>, Vec<Value>), Response> {
        let Some(sh) = self.host.shared() else { return Ok((vec![], vec![])) };
        let (mut cols, mut items) = (Vec::new(), Vec::new());
        for f in sh.folders() {
            let (org, key) = (derive_id(&f.account, "org"), org_key_of(&o.org_key, &f.account));
            cols.push(json!({
                "object": "collectionDetails", "id": f.id, "organizationId": org, "name": key.encrypt_text(&f.name), "externalId": null,
                "readOnly": f.rung != crate::sharing::Rung::Write, "hidePasswords": false, "manage": false, "assigned": true,
            }));
            for r in &f.items {
                let mut c = cipher::seal(r, &key).map_err(|e| error(500, &e.to_string()))?;
                c["organizationId"] = org.clone().into();
                c["collectionIds"] = json!([f.id]);
                c["edit"] = (f.rung == crate::sharing::Rung::Write).into();
                items.push(c);
            }
        }
        Ok((cols, items))
    }

    fn sends_view(&self, o: &Open) -> Vec<Value> {
        o.vault.sends.values().filter_map(|r| crate::sends::response(r, &o.keys.user_key).ok()).collect()
    }

    fn folder_view(o: &Open, f: &Value) -> Value {
        json!({
            "object": "folder",
            "id": f["id"],
            "name": o.keys.user_key.encrypt_text(f["name"].as_str().unwrap_or("")),
            "revisionDate": f["revisionDate"],
        })
    }

    fn sync(&self, o: &Open, exclude_domains: bool) -> Result<Value, Response> {
        let mut ciphers: Vec<Value> = o.vault.all_items().iter().map(|(r, e)| self.sealed(o, r, *e)).collect::<Result<_, _>>()?;
        let (collections, shared_ciphers) = self.shared_view(o)?;
        ciphers.extend(shared_ciphers);
        let folders: Vec<Value> = o.vault.folders.values().map(|f| Self::folder_view(o, f)).collect();
        let policies = self.policies(o);
        Ok(json!({
            "object": "sync",
            "profile": self.profile(o),
            "folders": folders,
            "collections": collections,
            "ciphers": ciphers,
            "policies": policies,
            "sends": self.sends_view(o),
            "domains": if exclude_domains { Value::Null } else { domains() },
            "userDecryption": match &o.user_key_id { Some(id) => json!({ "userKeyId": id }), None => Value::Null },
        }))
    }

    fn opened(&self, sent: &Value, o: &Open) -> Result<Value, Response> {
        let body = sent.get("cipher").unwrap_or(sent);
        let r = cipher::open(body, &o.keys.user_key).map_err(|e| error(400, &e.to_string()))?;
        if r.as_object().is_some_and(Vault::key_fields) {
            return Err(error(400, "an item never carries keys"));
        }
        Ok(r)
    }

    fn api(&self, req: &Request, path: &str) -> Response {
        let m = req.method.as_str();
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let body: Value = if req.body.is_empty() { Value::Null } else { serde_json::from_slice(&req.body).unwrap_or(Value::Null) };
        let mut i = self.inner();
        let Some(o) = i.open.as_mut() else { return error(401, "Passwords is closed") };
        let r = (|| -> Result<Response, Response> {
            let store = o.store.clone();
            let ok = |v: Value| Ok(Response::json(200, &v));
            match (m, parts.as_slice()) {
                ("GET", ["accounts", "profile"]) => ok(self.profile(o)),
                ("PUT" | "POST", ["accounts", "profile"]) => ok(self.profile(o)),
                ("GET", ["accounts", "revision-date"]) => ok(json!(o.vault.revision)),
                ("POST", ["accounts", "request-otp"]) => {
                    let n = u32::from_be_bytes(crate::crypto::random::<4>()) % 1_000_000;
                    let code = format!("{n:06}");
                    o.code = Some((code.clone(), Instant::now()));
                    self.host.code(&code);
                    Ok(Response::bare(200))
                }
                ("POST", ["accounts", "verify-otp"]) => {
                    let sent = body.get("OTP").or_else(|| body.get("otp")).and_then(Value::as_str).unwrap_or("");
                    let good = matches!(&o.code, Some((c, at)) if at.elapsed().as_secs() < 300 && crate::crypto::same(c.as_bytes(), sent.as_bytes()));
                    o.code = None;
                    if good { Ok(Response::bare(200)) } else { Err(error(400, "Invalid OTP code.")) }
                }
                ("POST", ["accounts", "set-key-connector-key"]) => Err(error(400, "This account already has keys.")),
                // the SDK records the user key's id once per account (found by
                // the command line contract test); an id, never a key
                ("POST", ["accounts", "key-management", "user-key-id"]) => {
                    let id = body.get("userKeyId").and_then(Value::as_str).filter(|s| s.len() <= 128 && s.bytes().all(|c| c.is_ascii_graphic()));
                    let id = id.ok_or_else(|| error(400, "a key id"))?;
                    o.user_key_id = Some(id.to_string());
                    Ok(Response::bare(200))
                }
                ("GET", ["sync"]) => ok(self.sync(o, req.param("excludeDomains").as_deref() == Some("true"))?),
                ("GET", ["ciphers"]) => {
                    let all: Vec<Value> = o.vault.all_items().iter().map(|(r, e)| self.sealed(o, r, *e)).collect::<Result<_, _>>()?;
                    ok(list(all))
                }
                ("POST", ["ciphers"]) | ("POST", ["ciphers", "create"]) if body.get("collectionIds").and_then(Value::as_array).is_none_or(|c| c.is_empty()) => {
                    let r = self.opened(&body, o)?;
                    let made = o.vault.create(store.as_ref(), r).map_err(vault_error)?;
                    ok(self.sealed(o, &made, true)?)
                }
                // items of shared folders (passwords.md, Sharing): the folder's rung decides what an app may do,
                // and the host checks it again where the namespace is written
                ("GET", ["ciphers", id]) | ("GET", ["ciphers", id, "details"]) | ("GET", ["ciphers", id, "full-details"]) if self.shared_find(o, id).is_some() => {
                    let (f, r) = self.shared_find(o, id).ok_or_else(|| error(404, "Resource not found."))?;
                    ok(self.shared_sealed(o, &f, &r)?)
                }
                ("PUT" | "POST", ["ciphers", id]) if self.shared_find(o, id).is_some() => {
                    let (f, old) = self.shared_find(o, id).ok_or_else(|| error(404, "Resource not found."))?;
                    let sh = self.shared_writable(&f)?;
                    // as with one's own: an app that has not seen the newest version reads again first
                    Vault::seen_newest(&old, last_known(&body)).map_err(vault_error)?;
                    let mut r = cipher::open(body.get("cipher").unwrap_or(&body), &org_key_of(&o.org_key, &f.account)).map_err(|e| error(400, &e.to_string()))?;
                    if r.as_object().is_none_or(Vault::key_fields) {
                        return Err(error(400, "an item never carries keys"));
                    }
                    r["id"] = old["id"].clone();
                    r["creationDate"] = old["creationDate"].clone();
                    r["deletedDate"] = old["deletedDate"].clone();
                    r["folderId"] = Value::Null;
                    r["revisionDate"] = after(&old["revisionDate"]);
                    crate::sharing::check(&r).map_err(|e| error(400, &e))?;
                    let r = sh.put(&f.id, &r, Some(&old["revisionDate"])).map_err(|e| error(503, &e))?;
                    self.hub.sync_vault(&o.keys.user);
                    ok(self.shared_sealed(o, &f, &r)?)
                }
                ("PUT" | "POST", ["ciphers", id, "delete"]) | ("PUT" | "POST", ["ciphers", id, "restore"]) if self.shared_find(o, id).is_some() => {
                    let (f, mut r) = self.shared_find(o, id).ok_or_else(|| error(404, "Resource not found."))?;
                    let sh = self.shared_writable(&f)?;
                    r["deletedDate"] = if parts.last() == Some(&"delete") { iso(now_ms()).into() } else { Value::Null };
                    let was = r["revisionDate"].clone();
                    r["revisionDate"] = after(&was);
                    let r = sh.put(&f.id, &r, Some(&was)).map_err(|e| error(503, &e))?;
                    self.hub.sync_vault(&o.keys.user);
                    if parts.last() == Some(&"restore") { ok(self.shared_sealed(o, &f, &r)?) } else { Ok(Response::bare(200)) }
                }
                ("DELETE", ["ciphers", id]) | ("POST", ["ciphers", id, "delete-permanent"]) if self.shared_find(o, id).is_some() => {
                    let (f, old) = self.shared_find(o, id).ok_or_else(|| error(404, "Resource not found."))?;
                    self.shared_writable(&f)?.delete(&f.id, id, &old["revisionDate"]).map_err(|e| error(503, &e))?;
                    self.hub.sync_vault(&o.keys.user);
                    Ok(Response::bare(200))
                }
                // an item moved into a shared folder: written in the folder first, then taken from the vault
                ("PUT" | "POST", ["ciphers", id, "share"]) if o.vault.items.contains_key(*id) => {
                    let (f, sh) = self.shared_target(&body)?;
                    let mut r = cipher::open(body.get("cipher").unwrap_or(&body), &org_key_of(&o.org_key, &f.account)).map_err(|e| error(400, &e.to_string()))?;
                    if r.as_object().is_none_or(Vault::key_fields) {
                        return Err(error(400, "an item never carries keys"));
                    }
                    let old = o.vault.items.get(*id).cloned().ok_or_else(|| error(404, "Resource not found."))?;
                    // what the app sends is all that stays: it has seen the newest version, or, where it
                    // does not say which it saw, sends all that is in it
                    let known = last_known(&body);
                    Vault::seen_newest(&old, known).map_err(vault_error)?;
                    crate::vault::keep_highest_counters(&old, &mut r);
                    if known.is_none() && !holds_all(&old, &r) {
                        return Err(vault_error(VaultError::Stale));
                    }
                    if !crate::vault::attachments(&old).is_empty() {
                        return Err(error(400, "Take its attached files off first: a shared folder keeps none."));
                    }
                    r["id"] = (*id).into();
                    r["creationDate"] = old["creationDate"].clone();
                    r["deletedDate"] = Value::Null;
                    r["folderId"] = Value::Null;
                    r["revisionDate"] = iso(now_ms()).into();
                    crate::sharing::check(&r).map_err(|e| error(400, &e))?;
                    let r = sh.move_in(&f.id, &r).map_err(|e| error(503, &e))?;
                    o.vault.purge(store.as_ref(), id).map_err(vault_error)?;
                    self.hub.sync_vault(&o.keys.user);
                    ok(self.shared_sealed(o, &f, &r)?)
                }
                // which folder an item is in is Commonty's to say (sharing is made in the Passwords
                // screen); an item that is not here is not found
                ("PUT" | "POST", ["ciphers", id, "share"]) => {
                    known(&o.vault, id)?;
                    Err(error(400, "A shared folder is chosen in Commonty."))
                }
                ("PUT" | "POST", ["ciphers", id, "collections"]) => {
                    if self.shared_find(o, id).is_some() {
                        return Err(error(400, "Who a folder is shared with is changed in Commonty."));
                    }
                    let (r, e) = o.vault.item(id).ok_or_else(|| error(404, "Resource not found."))?;
                    ok(self.sealed(o, &r, e)?)
                }
                // a new item made in a shared folder
                ("POST", ["ciphers", "create"]) if body.get("collectionIds").and_then(Value::as_array).is_some_and(|c| !c.is_empty()) => {
                    let (f, sh) = self.shared_target(&body)?;
                    let mut r = cipher::open(body.get("cipher").unwrap_or(&body), &org_key_of(&o.org_key, &f.account)).map_err(|e| error(400, &e.to_string()))?;
                    if r.as_object().is_none_or(Vault::key_fields) {
                        return Err(error(400, "an item never carries keys"));
                    }
                    r["id"] = crate::keys::uuid().into();
                    r["creationDate"] = iso(now_ms()).into();
                    r["deletedDate"] = Value::Null;
                    r["folderId"] = Value::Null;
                    r["revisionDate"] = iso(now_ms()).into();
                    crate::sharing::check(&r).map_err(|e| error(400, &e))?;
                    let r = sh.put(&f.id, &r, None).map_err(|e| error(503, &e))?;
                    self.hub.sync_vault(&o.keys.user);
                    ok(self.shared_sealed(o, &f, &r)?)
                }
                // the bulk forms first: their paths would read as an item id
                ("PUT" | "POST", ["ciphers", "delete"]) | ("PUT" | "POST", ["ciphers", "restore"]) | ("DELETE", ["ciphers"]) | ("POST", ["ciphers", "delete-permanent"]) => {
                    let ids: Vec<String> = body.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
                    let mut restored = Vec::new();
                    for id in ids {
                        if o.vault.item(&id).is_none() {
                            continue;
                        }
                        match (m, parts.last()) {
                            ("DELETE", _) | (_, Some(&"delete-permanent")) => o.vault.purge(store.as_ref(), &id).map(|_| ()),
                            (_, Some(&"delete")) => o.vault.trash(store.as_ref(), &id, true).map(|_| ()),
                            _ => o.vault.trash(store.as_ref(), &id, false).map(|r| restored.push(r)),
                        }
                        .map_err(vault_error)?;
                    }
                    if parts.last() == Some(&"restore") {
                        let all: Vec<Value> = restored.iter().map(|r| self.sealed(o, r, true)).collect::<Result<_, _>>()?;
                        return ok(list(all));
                    }
                    Ok(Response::bare(200))
                }
                ("PUT" | "POST", ["ciphers", "move"]) => {
                    let folder = body.get("folderId").and_then(Value::as_str).map(str::to_string);
                    for id in body.get("ids").and_then(Value::as_array).cloned().unwrap_or_default() {
                        let Some(id) = id.as_str() else { continue };
                        let fav = o.vault.items.get(id).and_then(|r| r["favorite"].as_bool()).unwrap_or(false);
                        if o.vault.items.contains_key(id) {
                            o.vault.partial(store.as_ref(), id, folder.clone(), fav).map_err(vault_error)?;
                        }
                    }
                    Ok(Response::bare(200))
                }
                ("POST", ["ciphers", "import"]) => {
                    // folders by index, then each item to its folder; all of it stored
                    // together, and in the list only then
                    let mut vault = o.vault.clone();
                    let buffered = crate::vault::Buffered::new(store.as_ref());
                    let mut folder_ids = Vec::new();
                    for f in body.get("folders").and_then(Value::as_array).cloned().unwrap_or_default() {
                        let name = f.get("name").and_then(Value::as_str).ok_or_else(|| error(400, "a folder has a name"))?;
                        let name = o.keys.user_key.decrypt_text(name).map_err(|e| error(400, &e.to_string()))?;
                        let made = vault.save_folder(&buffered, None, &name).map_err(vault_error)?;
                        folder_ids.push(made["id"].as_str().unwrap_or_default().to_string());
                    }
                    let mut to_folder = std::collections::HashMap::new();
                    for rel in body.get("folderRelationships").and_then(Value::as_array).cloned().unwrap_or_default() {
                        if let (Some(k), Some(v)) = (rel["key"].as_u64(), rel["value"].as_u64()) {
                            to_folder.insert(k as usize, v as usize);
                        }
                    }
                    let ciphers = body.get("ciphers").and_then(Value::as_array).cloned().unwrap_or_default();
                    if ciphers.len() > 100_000 {
                        return Err(error(400, "at most 100,000 items at once"));
                    }
                    let opened: Vec<Value> = ciphers.iter().map(|c| self.opened(c, o)).collect::<Result<_, _>>()?;
                    for (n, mut r) in opened.into_iter().enumerate() {
                        r["folderId"] = to_folder.get(&n).and_then(|f| folder_ids.get(*f)).cloned().map(Value::from).unwrap_or(Value::Null);
                        vault.create(&buffered, r).map_err(vault_error)?;
                    }
                    buffered.flush().map_err(|e| error(500, &e))?;
                    o.vault = vault;
                    o.vault.reread(store.as_ref());
                    Ok(Response::bare(200))
                }
                ("GET", ["ciphers", id]) | ("GET", ["ciphers", id, "details"]) | ("GET", ["ciphers", id, "full-details"]) => {
                    let (r, e) = o.vault.item(id).ok_or_else(|| error(404, "Resource not found."))?;
                    ok(self.sealed(o, &r, e)?)
                }
                ("PUT" | "POST", ["ciphers", id]) => {
                    let id = known(&o.vault, id)?;
                    let r = self.opened(&body, o)?;
                    let known = body.get("lastKnownRevisionDate").and_then(Value::as_str).map(str::to_string);
                    let saved = o.vault.update(store.as_ref(), &id, r, known.as_deref()).map_err(vault_error)?;
                    ok(self.sealed(o, &saved, true)?)
                }
                ("PUT" | "POST", ["ciphers", id, "partial"]) => {
                    let id = known(&o.vault, id)?;
                    let folder = body.get("folderId").and_then(Value::as_str).map(str::to_string);
                    let fav = body.get("favorite").and_then(Value::as_bool).unwrap_or(false);
                    let saved = o.vault.partial(store.as_ref(), &id, folder, fav).map_err(vault_error)?;
                    ok(self.sealed(o, &saved, true)?)
                }
                ("PUT" | "POST", ["ciphers", id, "delete"]) => {
                    let id = known(&o.vault, id)?;
                    o.vault.trash(store.as_ref(), &id, true).map_err(vault_error)?;
                    Ok(Response::bare(200))
                }
                ("PUT" | "POST", ["ciphers", id, "restore"]) => {
                    let id = known(&o.vault, id)?;
                    let saved = o.vault.trash(store.as_ref(), &id, false).map_err(vault_error)?;
                    ok(self.sealed(o, &saved, true)?)
                }
                ("DELETE", ["ciphers", id]) => {
                    let id = known(&o.vault, id)?;
                    o.vault.purge(store.as_ref(), &id).map_err(vault_error)?;
                    Ok(Response::bare(200))
                }
                ("POST", ["ciphers", id, "attachment", "v2"]) => {
                    let id = own_item(&o.vault, id)?;
                    let item = cipher::item_key(&o.keys.user_key, &id);
                    let field = |k: &str| body.get(k).and_then(Value::as_str).ok_or_else(|| error(400, "a name and a key"));
                    let name = item.decrypt_text(field("fileName")?).map_err(|e| error(400, &e.to_string()))?.to_string();
                    let key = item.decrypt_key(field("key")?).map_err(|e| error(400, &e.to_string()))?;
                    let size = body.get("fileSize").and_then(Value::as_u64).ok_or_else(|| error(400, "a size"))?;
                    if size > crate::vault::MOST_ATTACHMENT {
                        return Err(error(400, &format!("An attachment is at most {} MB.", crate::vault::MOST_ATTACHMENT / 1_048_576)));
                    }
                    o.pending.retain(|_, p| p.at.elapsed() < PENDING_FOR);
                    if o.pending.len() >= MOST_OUT {
                        return Err(error(429, "Too many uploads at once."));
                    }
                    let att: String = crate::crypto::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
                    o.pending.insert(att.clone(), Pending { item: id.clone(), name, key, at: Instant::now() });
                    let (r, e) = o.vault.item(&id).ok_or_else(|| error(404, "Resource not found."))?;
                    let c = self.sealed(o, &r, e)?;
                    ok(json!({ "object": "attachment-fileUpload", "attachmentId": att, "url": format!("{}/api/ciphers/{id}/attachment/{att}", self.base()), "fileUploadType": 0, "cipherResponse": c, "cipherMiniResponse": c }))
                }
                ("GET", ["ciphers", id, "attachment", att]) => {
                    let id = own_item(&o.vault, id)?;
                    let (r, _) = o.vault.item(&id).ok_or_else(|| error(404, "Resource not found."))?;
                    if !crate::vault::attachments(&r).iter().any(|a| a["id"] == *att) {
                        return Err(error(404, "Resource not found."));
                    }
                    let c = self.sealed(o, &r, true)?;
                    let view = c["attachments"].as_array().and_then(|l| l.iter().find(|a| a["id"] == *att)).cloned().ok_or_else(|| error(404, "Resource not found."))?;
                    o.downloads.retain(|_, (_, _, at)| at.elapsed() < DOWNLOAD_FOR);
                    if o.downloads.len() >= MOST_OUT {
                        return Err(error(429, "Too many downloads at once."));
                    }
                    let token: String = crate::crypto::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
                    o.downloads.insert(token.clone(), (id.clone(), att.to_string(), Instant::now()));
                    let mut view = view;
                    view["url"] = format!("{}/attachments/{id}/{att}?t={token}", self.base()).into();
                    ok(view)
                }
                ("DELETE", ["ciphers", id, "attachment", att]) | ("POST", ["ciphers", id, "attachment", att, "delete"]) => {
                    let id = own_item(&o.vault, id)?;
                    let saved = o.vault.remove_attachment(store.as_ref(), &id, att).map_err(vault_error)?;
                    self.hub.sync_vault(&o.keys.user);
                    ok(json!({ "cipher": self.sealed(o, &saved, true)? }))
                }
                // Sends (passwords.md, Sends): made in an app, kept here, served by the link service
                ("GET", ["sends"]) => ok(list(self.sends_view(o))),
                ("GET", ["sends", id]) => {
                    let r = o.vault.sends.get(*id).ok_or_else(|| error(404, "Resource not found."))?;
                    ok(crate::sends::response(r, &o.keys.user_key).map_err(|e| error(500, &e))?)
                }
                ("POST", ["sends"]) => {
                    let links = self.host.links().ok_or_else(|| error(404, "Sends are not available here yet."))?;
                    let r = crate::sends::open(&body, &o.keys.user_key, None).map_err(|e| error(400, &e))?;
                    if r["type"] != 0 {
                        return Err(error(400, "A file Send is made by its own request."));
                    }
                    let saved = self.send_publish(o, links.as_ref(), r, None, body["password"].as_str().filter(|p| !p.is_empty()), None)?;
                    ok(crate::sends::response(&saved, &o.keys.user_key).map_err(|e| error(500, &e))?)
                }
                ("POST", ["sends", "file", "v2"]) => {
                    self.host.links().ok_or_else(|| error(404, "Sends are not available here yet."))?;
                    let mut r = crate::sends::open(&body, &o.keys.user_key, None).map_err(|e| error(400, &e))?;
                    let size = body["fileLength"].as_u64().ok_or_else(|| error(400, "a size"))?;
                    if size > crate::sends::MOST_FILE as u64 {
                        return Err(error(400, &format!("A file Send is at most {} MB.", crate::sends::MOST_FILE / 1_048_576)));
                    }
                    let (id, file_id) = (r["id"].as_str().unwrap_or_default().to_string(), crate::keys::uuid().replace('-', ""));
                    r["fileId"] = file_id.clone().into();
                    r["size"] = size.into();
                    o.pending_sends.retain(|_, p| p.at.elapsed() < PENDING_FOR);
                    if o.pending_sends.len() >= MOST_OUT {
                        return Err(error(429, "Too many uploads at once."));
                    }
                    let password = body["password"].as_str().filter(|p| !p.is_empty()).map(str::to_string);
                    o.pending_sends.insert(id.clone(), PendingSend { record: r.clone(), password, at: Instant::now() });
                    ok(json!({ "fileUploadType": 0, "url": format!("{}/api/sends/{id}/file/{file_id}", self.base()), "sendResponse": crate::sends::response(&r, &o.keys.user_key).map_err(|e| error(500, &e))? }))
                }
                ("POST", ["sends", id, "file", file_id]) => {
                    let links = self.host.links().ok_or_else(|| error(404, "Sends are not available here yet."))?;
                    let p = o.pending_sends.remove(*id).filter(|p| p.record["fileId"] == *file_id && p.at.elapsed() < PENDING_FOR).ok_or_else(|| error(404, "No upload was asked for."))?;
                    let data = multipart_data(req.header("content-type").unwrap_or(""), &req.body).ok_or_else(|| error(400, "A file was expected."))?;
                    // what the app sealed is what the link serves: its own key opens it
                    let sealed = crate::crypto::EncString::from_buffer(data).map_err(|e| error(400, &e.to_string()))?;
                    let mut r = p.record;
                    r["size"] = (data.len() as u64).into();
                    let _ = sealed;
                    let saved = self.send_publish(o, links.as_ref(), r, Some(data.to_vec()), p.password.as_deref(), None)?;
                    let _ = saved;
                    Ok(Response::bare(200))
                }
                ("PUT", ["sends", id]) => {
                    let links = self.host.links().ok_or_else(|| error(404, "Sends are not available here yet."))?;
                    let old = o.vault.sends.get(*id).cloned().ok_or_else(|| error(404, "Resource not found."))?;
                    let r = crate::sends::open(&body, &o.keys.user_key, Some(&old)).map_err(|e| error(400, &e))?;
                    if r["type"] != old["type"] {
                        return Err(error(400, "A Send's kind does not change."));
                    }
                    let sealed_file = if r["type"] == 1 { o.store.get(&format!("files/sends/{id}")).ok() } else { None };
                    let password = body["password"].as_str().filter(|p| !p.is_empty());
                    // a protected Send's content is sealed under a password this server never keeps:
                    // its dates change without it, its content does not
                    let keep = if old["hasPassword"] == true && password.is_none() {
                        let same = ["name", "notes", "text", "textHidden", "fileName"].iter().all(|k| r[*k] == old[*k]);
                        if !same {
                            return Err(error(400, "Enter the Send's password again to change what it holds."));
                        }
                        Some(o.store.get(&format!("files/sends/{id}.pub")).map_err(|_| error(409, "The Send's link file is missing: enter its password again."))?)
                    } else {
                        None
                    };
                    let mut r = r;
                    if keep.is_some() {
                        r["hasPassword"] = true.into();
                    }
                    let saved = self.send_publish(o, links.as_ref(), r, sealed_file, password, keep)?;
                    ok(crate::sends::response(&saved, &o.keys.user_key).map_err(|e| error(500, &e))?)
                }
                ("PUT", ["sends", id, "remove-password"]) => {
                    let links = self.host.links().ok_or_else(|| error(404, "Sends are not available here yet."))?;
                    let mut r = o.vault.sends.get(*id).cloned().ok_or_else(|| error(404, "Resource not found."))?;
                    r["hasPassword"] = false.into();
                    let sealed_file = if r["type"] == 1 { o.store.get(&format!("files/sends/{id}")).ok() } else { None };
                    let saved = self.send_publish(o, links.as_ref(), r, sealed_file, None, None)?;
                    ok(crate::sends::response(&saved, &o.keys.user_key).map_err(|e| error(500, &e))?)
                }
                ("DELETE", ["sends", id]) => {
                    let r = o.vault.sends.get(*id).cloned().ok_or_else(|| error(404, "Resource not found."))?;
                    if let Some(links) = self.host.links() {
                        links.withdraw(r["accessId"].as_str().unwrap_or_default()).map_err(|e| error(503, &e))?;
                    }
                    o.vault.delete_send(store.as_ref(), id).map_err(vault_error)?;
                    self.hub.sync_vault(&o.keys.user);
                    Ok(Response::bare(200))
                }
                ("GET", ["folders"]) => ok(list(o.vault.folders.values().map(|f| Self::folder_view(o, f)).collect())),
                ("POST", ["folders"]) | ("PUT" | "POST", ["folders", _]) => {
                    let id = parts.get(1).copied();
                    let name = body.get("name").and_then(Value::as_str).ok_or_else(|| error(400, "a folder has a name"))?;
                    let name = o.keys.user_key.decrypt_text(name).map_err(|e| error(400, &e.to_string()))?;
                    let f = o.vault.save_folder(store.as_ref(), id, &name).map_err(vault_error)?;
                    ok(Self::folder_view(o, &f))
                }
                ("GET", ["folders", id]) => {
                    let f = o.vault.folders.get(*id).ok_or_else(|| error(404, "Resource not found."))?;
                    ok(Self::folder_view(o, f))
                }
                ("DELETE", ["folders", id]) | ("POST", ["folders", id, "delete"]) => {
                    o.vault.delete_folder(store.as_ref(), id).map_err(vault_error)?;
                    Ok(Response::bare(200))
                }
                ("GET" | "PUT" | "POST", ["settings", "domains"]) => ok(domains()),
                ("PUT" | "POST", ["devices", "identifier", _, "token"]) | ("PUT" | "POST", ["devices", "identifier", _, "clear-token"]) => Ok(Response::bare(200)),
                ("GET", ["devices"]) => ok(list(vec![])),
                ("GET", ["auth-requests"]) | ("GET", ["auth-requests", "pending"]) => ok(list(vec![])),
                ("GET", ["notifications"]) => ok(list(vec![])),
                ("GET", ["organizations", _, "policies"]) => ok(list(self.policies(o))),
                _ => Err(error(404, "Not found.")),
            }
        })();
        r.unwrap_or_else(|e| e)
    }
}

// a login's password changed on the screen: the one before goes on top of its
// older ones, which are those of the record and not what the page sends (the
// Bitwarden apps keep them themselves)
pub(crate) fn keep_password_before(old: &Value, new: &mut Value) {
    let before = old["login"]["password"].as_str().unwrap_or_default();
    if before.is_empty() || new["login"]["password"].as_str().unwrap_or_default() == before {
        return;
    }
    let now = iso(now_ms());
    let mut all = vec![json!({ "password": before, "lastUsedDate": now })];
    all.extend(old["passwordHistory"].as_array().cloned().unwrap_or_default());
    new["passwordHistory"] = all.into();
    if new["login"].is_object() {
        new["login"]["passwordRevisionDate"] = now.into();
    }
}

// the version of an item an app says it changes: beside its fields, which some calls send inside `cipher`
fn last_known(body: &Value) -> Option<&str> {
    body.get("cipher").and_then(|c| c.get("lastKnownRevisionDate")).or_else(|| body.get("lastKnownRevisionDate")).and_then(Value::as_str)
}

// whether everything `old` says is in `new` too. Not looked at: what a move sets anew, and the
// attachments, which are asked for by themselves
fn holds_all(old: &Value, new: &Value) -> bool {
    fn empty(v: &Value) -> bool {
        match v {
            Value::Null => true,
            Value::Bool(b) => !b,
            Value::String(s) => s.is_empty(),
            Value::Array(l) => l.is_empty(),
            Value::Object(m) => m.values().all(empty),
            Value::Number(n) => n.as_i64() == Some(0),
        }
    }
    fn within(old: &Value, new: &Value) -> bool {
        match (old, new) {
            _ if empty(old) => true,
            (Value::Object(a), Value::Object(b)) => a.iter().all(|(k, v)| within(v, b.get(k).unwrap_or(&Value::Null))),
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| within(x, y)),
            _ => old == new,
        }
    }
    let anew = ["id", "creationDate", "revisionDate", "deletedDate", "folderId", "favorite", cipher::ATTACHMENTS];
    old.as_object().is_some_and(|m| m.iter().all(|(k, v)| anew.contains(&k.as_str()) || within(v, new.get(k).unwrap_or(&Value::Null))))
}

// an item of its own (not a conflict copy, which is not edited), by the id in a path
fn own_item(v: &Vault, id: &str) -> Result<String, Response> {
    if v.items.contains_key(id) {
        Ok(id.to_string())
    } else {
        Err(error(404, "Resource not found."))
    }
}

/// The `data` part of a multipart form: the file's bytes
pub fn multipart_data<'a>(content_type: &str, body: &'a [u8]) -> Option<&'a [u8]> {
    let boundary = content_type.split(';').skip(1).find_map(|p| p.trim().strip_prefix("boundary="))?.trim_matches('"');
    if boundary.is_empty() || boundary.len() > 200 {
        return None;
    }
    let open = format!("--{boundary}");
    let find = |hay: &[u8], needle: &[u8], from: usize| hay[from..].windows(needle.len()).position(|w| w == needle).map(|i| i + from);
    let mut at = find(body, open.as_bytes(), 0)?;
    loop {
        let head_start = at + open.len();
        // the closing boundary has "--" after it
        if body.get(head_start..head_start + 2) == Some(b"--") {
            return None;
        }
        let head_end = find(body, b"\r\n\r\n", head_start)?;
        let head = String::from_utf8_lossy(&body[head_start..head_end]).to_ascii_lowercase();
        let data_start = head_end + 4;
        let next = find(body, format!("\r\n{open}").as_bytes(), data_start)?;
        if head.contains("name=\"data\"") {
            return Some(&body[data_start..next]);
        }
        at = next + 2;
    }
}

/// Where the `data` part of a multipart form lies in a file: the byte it starts at and the byte
/// after the last. Only the heads of the parts and the end of the form are read
pub fn multipart_range(content_type: &str, body: &mut Spool) -> Option<(u64, u64)> {
    let boundary = content_type.split(';').skip(1).find_map(|p| p.trim().strip_prefix("boundary="))?.trim_matches('"');
    if boundary.is_empty() || boundary.len() > 200 {
        return None;
    }
    let open = format!("--{boundary}");
    let find = |hay: &[u8], needle: &[u8], from: usize| hay.get(from..).and_then(|h| h.windows(needle.len()).position(|w| w == needle)).map(|i| i + from);
    // the parts before the file are small; their heads are in the first piece
    let head = body.read_at(0, 16 * 1024).ok()?;
    let mut at = find(&head, open.as_bytes(), 0)?;
    let start = loop {
        let head_start = at + open.len();
        if head.get(head_start..head_start + 2) == Some(b"--") {
            return None;
        }
        let head_end = find(&head, b"\r\n\r\n", head_start)?;
        let part = String::from_utf8_lossy(&head[head_start..head_end]).to_ascii_lowercase();
        let data_start = head_end + 4;
        if part.contains("name=\"data\"") {
            break data_start as u64;
        }
        // another part, small: up to the next boundary
        at = find(&head, format!("\r\n{open}").as_bytes(), data_start)? + 2;
    };
    // the form ends with the closing boundary: the last one of the file
    let close = format!("\r\n{open}");
    let tail_from = body.len().saturating_sub(close.len() as u64 + 16);
    let tail = body.read_at(tail_from, close.len() + 16).ok()?;
    let end = tail_from + tail.windows(close.len()).rposition(|w| w == close.as_bytes())? as u64;
    (end >= start).then_some((start, end))
}

/// What an upload names: the item and the attachment, from `POST /api/ciphers/<item>/attachment/<att>`
fn upload_target(req: &Request, ctx: &Ctx) -> Option<(String, String)> {
    if req.method != "POST" {
        return None;
    }
    let rest = ctx.path.strip_prefix("/api/ciphers/")?;
    let mut p = rest.split('/');
    match (p.next(), p.next(), p.next(), p.next()) {
        (Some(item), Some("attachment"), Some(att), None) if att != "v2" => Some((item.to_string(), att.to_string())),
        _ => None,
    }
}

/// A reader that counts what it gives
struct Counting<'a, R> {
    from: R,
    n: &'a mut u64,
}

impl<R: std::io::Read> std::io::Read for Counting<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let k = self.from.read(out)?;
        *self.n += k as u64;
        Ok(k)
    }
}

// an item the vault holds, by the id in a path
fn known(v: &Vault, id: &str) -> Result<String, Response> {
    if v.item(id).is_some() {
        Ok(id.to_string())
    } else {
        Err(error(404, "Resource not found."))
    }
}

/// The home organisation's id, from the account's Bitwarden id
pub fn home_org_id(user: &str) -> String {
    derive_id(user, "home")
}

fn derive_id(from: &str, what: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(format!("commonty-passwords\0{from}\0{what}").as_bytes());
    let mut b: [u8; 16] = h[..16].try_into().expect("16");
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..])
}

// the home organisation's key: derived from the device's token key, so it
// stays the same while the device keeps its keys
/// A sharing account's organisation key, the device's own, made from the home one
fn org_key_of(home: &SymKey, account: &str) -> SymKey {
    home.derive(format!("organisation\0{account}").as_bytes())
}

fn org_key(keys: &DeviceKeys) -> SymKey {
    let hk = hkdf::Hkdf::<sha2::Sha256>::from_prk(keys.token.as_slice()).expect("32 bytes");
    let mut b = zeroize::Zeroizing::new([0u8; 64]);
    hk.expand(b"commonty home organisation", b.as_mut()).expect("64 bytes");
    SymKey::from_bytes(b.as_ref()).expect("64 bytes")
}

fn domains() -> Value {
    json!({ "object": "domains", "equivalentDomains": [], "globalEquivalentDomains": [] })
}

fn config(base: &str) -> Value {
    json!({
        "object": "config",
        "version": VERSION,
        "gitHash": "commonty",
        "server": { "name": "Commonty", "url": "https://commonty.org" },
        "environment": { "vault": base, "api": format!("{base}/api"), "identity": format!("{base}/identity"), "notifications": format!("{base}/notifications"), "sso": "" },
        "featureStates": {},
        "push": { "pushTechnology": 0, "vapidPublicKey": null },
        "settings": { "disableUserRegistration": true },
    })
}

impl Handler for Api {
    fn most_body(&self) -> usize {
        // a file held whole (a file Send, sealed, with its form around it)
        crate::vault::MOST_HELD as usize + 64 * 1024
    }

    // an attachment's upload is the one body kept in a file: only for a sender who is signed in
    fn spool(&self, req: &Request, ctx: &Ctx) -> Option<Spooling> {
        upload_target(req, ctx)?;
        self.authed(req)?;
        let dir = self.host.data_dir().unwrap_or_else(std::env::temp_dir).join("spool");
        // the file, sealed (type, IV, MAC, a padding block), with its form around it
        Some(Spooling { dir, most: crate::vault::MOST_ATTACHMENT + 64 * 1024 + 65 })
    }

    fn handle_spooled(&self, req: &Request, ctx: &Ctx, body: Spool) -> Response {
        // what `handle` asks first, again: the body took time, and a lock, an end of the time or a
        // sign-out may have come in it (the sender was only asked at its head)
        if let Ok(mut b) = self.base.lock() {
            if *b != ctx.base {
                *b = ctx.base.clone();
            }
        }
        self.expire();
        if ctx.state == State::Locked {
            return error(401, "Commonty is locked");
        }
        if self.authed(req).is_none() {
            return error(401, "Unauthorized");
        }
        let Some((item, att)) = upload_target(req, ctx) else { return error(404, "Not found.") };
        self.upload(req, &item, &att, body)
    }

    fn handle(&self, req: &Request, ctx: &Ctx) -> Response {
        if let Ok(mut b) = self.base.lock() {
            if *b != ctx.base {
                *b = ctx.base.clone();
            }
        }
        self.expire();
        let path = ctx.path.as_str();
        let m = req.method.as_str();
        // the sign-in pages and the server's own address answer locked too
        match (m, path) {
            ("GET", "/") | ("GET", "/index.html") | ("GET", "/identity/connect/authorize") => return page(PAGE),
            ("GET", "/sso-connector.html") => return page(CONNECTOR),
            ("GET", "/alive") => return Response::text(200, "text/plain; charset=utf-8", "Commonty Passwords"),
            ("GET", "/api/config") | ("GET", "/config") => return Response::json(200, &config(&ctx.base)),
            ("GET", "/api/devices/knowndevice") | ("GET", "/api/devices/knowndevice/") => return Response::json(200, &json!(false)),
            ("POST", "/identity/accounts/prelogin") => {
                return Response::json(200, &json!({ "kdf": 0, "kdfIterations": 600000, "kdfMemory": null, "kdfParallelism": null }))
            }
            ("GET", "/identity/sso/prevalidate") => return Response::json(200, &json!({ "token": "commonty" })),
            ("POST", "/api/organizations/domain/sso/verified") => {
                return Response::json(200, &json!({ "data": [{ "organizationName": "Commonty", "organizationIdentifier": "commonty", "domainName": "commonty.org" }] }))
            }
            ("POST", "/events/collect") => return Response::bare(200),
            _ => {}
        }
        if ctx.state == State::Locked {
            return error(401, "Commonty is locked");
        }
        match (m, path) {
            ("POST", "/sso/ask") => return self.ask(req, &ctx.base),
            ("GET", "/sso/wait") => return self.wait(req),
            ("POST", "/identity/connect/token") => return self.token(req),
            _ => {}
        }
        // the apps load icons as images, which carry no sign-in
        if let ("GET", Some(rest)) = (m, path.strip_prefix("/icons/")) {
            return self.icon(rest);
        }
        // an attachment's one-use address, opened by the apps' own fetch
        if let ("GET", Some(rest)) = (m, path.strip_prefix("/attachments/")) {
            return self.download(rest, req);
        }
        let Some(session) = self.authed(req) else { return error(401, "Unauthorized") };
        match (m, path) {
            ("GET", "/key-connector/user-keys") => {
                let i = self.inner();
                match &i.open {
                    Some(o) => Response::json(200, &json!({ "key": o.keys.master_b64() })),
                    None => error(401, "Passwords is closed"),
                }
            }
            ("POST", "/key-connector/user-keys") => error(400, "Keys are made by the Commonty app"),
            ("GET", "/notifications/hub") => self.hub.upgrade(req, &session, &self.user()),
            _ => match path.strip_prefix("/api/") {
                Some(rest) => self.api(req, rest),
                None => error(404, "Not found."),
            },
        }
    }
}

impl Api {
    /// An attachment sent by an app (its body in a file): the sealed file is checked whole (its MAC)
    /// before a byte of it is used, then opened into the member's storage a piece at a time. The
    /// vault is held only to ask and to list, never while the file is written
    fn upload(&self, req: &Request, item: &str, att: &str, mut body: Spool) -> Response {
        let (store, pending, id) = {
            let mut i = self.inner();
            let Some(o) = i.open.as_mut() else { return error(401, "Passwords is closed") };
            let id = match own_item(&o.vault, item) {
                Ok(id) => id,
                Err(r) => return r,
            };
            // once: a second try, or another item's, finds nothing
            let Some(p) = o.pending.remove(att).filter(|p| p.item == id && p.at.elapsed() < PENDING_FOR) else { return error(404, "No upload was asked for.") };
            (o.store.clone(), p, id)
        };
        let Some((from, to)) = multipart_range(req.header("content-type").unwrap_or(""), &mut body) else { return error(400, "A file was expected.") };
        let len = to - from;
        let verified = match body.range(from, to) {
            Ok(r) => pending.key.verify_sealed(r, len).map_err(|e| error(400, &e.to_string())),
            Err(_) => Err(error(500, "The upload could not be read.")),
        };
        let iv = match verified {
            Ok(iv) => iv,
            Err(r) => return r,
        };
        let file = Vault::attachment_file(&id, att);
        let mut written = 0u64;
        let put = (|| {
            // past its head, the ciphertext: opened as it is read, counted as it is written
            let mut r = body.range(from + 49, to).map_err(|e| e.to_string())?;
            let mut plain = pending.key.open_stream(iv, &mut r, len - 49);
            let mut counted = Counting { from: &mut plain, n: &mut written };
            store.put_from(&file, &mut counted)
        })();
        if let Err(e) = put {
            let _ = store.delete(&file);
            return error(500, &format!("The file could not be kept: {e}"));
        }
        let mut i = self.inner();
        // asked once more, right before the record: the writing took time too. What was put into the
        // storage for an upload refused now does not stay
        if Self::authed_in(&i, req).is_none() {
            drop(i);
            let _ = store.delete(&file);
            return error(401, "Unauthorized");
        }
        let Some(o) = i.open.as_mut() else {
            let _ = store.delete(&file);
            return error(401, "Passwords is closed");
        };
        match o.vault.add_attachment_record(store.as_ref(), &id, att, &pending.name, written) {
            Ok(_) => {
                self.hub.sync_vault(&o.keys.user);
                Response::bare(200)
            }
            Err(e) => vault_error(e),
        }
    }

    /// An attachment, encrypted under its key for the app that asked: at an
    /// address given out for it once, for a minute. Sealed as it is sent, a piece at a time
    fn download(&self, rest: &str, req: &Request) -> Response {
        let none = || error(404, "Resource not found.");
        let Some((item, att)) = rest.split_once('/') else { return none() };
        let Some(token) = req.param("t") else { return none() };
        let (store, size, key) = {
            let mut i = self.inner();
            let Some(o) = i.open.as_mut() else { return error(401, "Passwords is closed") };
            let Some((i2, a2, at)) = o.downloads.remove(&token) else { return none() };
            if i2 != item || a2 != att || at.elapsed() >= DOWNLOAD_FOR {
                return none();
            }
            let Some((_, size)) = o.vault.attachment_info(item, att) else { return none() };
            (o.store.clone(), size, cipher::attachment_key(&o.keys.user_key, item, att))
        };
        let file = Vault::attachment_file(item, att);
        let iv = crate::crypto::random::<16>();
        let sealing = key.seal_stream(iv, size, || Ok(crate::vault::StoredFile::new(store.clone(), file.clone(), size)));
        let Ok(mut sealing) = sealing else { return none() };
        Response::new(200)
            .with("content-type", "application/octet-stream")
            .with("cache-control", "no-store")
            .with("x-content-type-options", "nosniff")
            .streamed(crate::crypto::sealed_len(size), move |w| std::io::copy(&mut sealing, w).map(|_| ()))
    }

    /// `<domain>/icon.png`: the cached icon, or the site's own, fetched once
    /// by the device; 404 when icons are off, the name is not a public name,
    /// or the site has none
    fn icon(&self, rest: &str) -> Response {
        use crate::icons::{self, Cache, Cached};
        let none = || Response::bare(404);
        if !self.host.icons_on() {
            // what was kept goes when icons are turned off
            if let Some(dir) = self.host.data_dir() {
                Cache::new(&dir).clear();
            }
            return none();
        }
        let Some(domain) = rest.strip_suffix("/icon.png") else { return none() };
        if !icons::domain_ok(domain) {
            return none();
        }
        let (Some(dir), Some(fetcher)) = (self.host.data_dir(), self.host.icon_fetcher()) else { return none() };
        let cache = Cache::new(&dir);
        let now = now_ms();
        let found = match cache.read(domain, now) {
            Cached::Icon(b, k) => Some((b, k)),
            Cached::Failed => None,
            Cached::Nothing => {
                let got = icons::fetch(fetcher.as_ref(), domain);
                cache.write(domain, got.as_ref().map(|(b, _)| b.as_slice()), now);
                got
            }
        };
        match found {
            Some((body, kind)) => Response::text(200, kind, body).with("x-content-type-options", "nosniff").with("cache-control", "private, max-age=86400"),
            None => none(),
        }
    }

    fn user(&self) -> String {
        self.inner().open.as_ref().map(|o| o.keys.user.clone()).unwrap_or_default()
    }

    // the sign-in page asks: a PIN step for this app is shown in the Commonty app
    fn ask(&self, req: &Request, base: &str) -> Response {
        let v: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let Some(app) = App::from_id(&s("clientId")) else { return error(400, "an unknown app") };
        let (redirect, challenge, state) = (s("redirectUri"), s("codeChallenge"), s("state"));
        if !redirect_ok(app, &redirect, base) || challenge.len() != 43 || state.is_empty() || state.len() > 512 {
            return error(400, "not a sign-in this server takes");
        }
        let id = self.inner().signins.ask(app, &redirect, &challenge, &state, Instant::now());
        self.host.asked(&id, app);
        Response::json(200, &json!({ "id": id, "app": app.words() }))
    }

    fn wait(&self, req: &Request) -> Response {
        let id = req.param("id").unwrap_or_default();
        let i = self.inner();
        match i.signins.get(&id) {
            None => Response::json(200, &json!({ "state": "ended" })),
            Some(a) if a.refused => Response::json(200, &json!({ "state": "refused" })),
            Some(a) => match &a.code {
                // the state comes back with the organisation's identifier, as
                // Bitwarden's own page appends it (the command line reads it)
                Some(code) => Response::json(200, &json!({ "state": "approved", "code": code, "redirect": a.redirect, "returnState": format!("{}_identifier=commonty", a.state) })),
                None => Response::json(200, &json!({ "state": "waiting" })),
            },
        }
    }
}
