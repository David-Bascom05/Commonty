//! Passwords in the app (docs/design/passwords.md): the Bitwarden server's
//! host. Its records are files under `.commonty/passwords/` in the member's
//! own storage, sealed like any other; its PIN step is the key store's own
//! check of the device's Bitwarden keys; its questions reach the window as
//! events, through the `Shell` the window gives it
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::devkey::DEVICE_KEY;
use commonty_app_device::sitting::OfSitting;
use commonty_passwords::api::Host;
use commonty_passwords::sso::App;
use commonty_passwords::vault::{attachment_of, file_of_send, names, Away, Store, Stored};
use commonty_passwords::Passwords;
use commonty_app_device::saves::{NotSaved, Saves, Stamp, MOST_BYTES};
use commonty_storage::client::Client;
use commonty_storage::{Version, VersionId};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Where the records live in the member's storage
pub const FOLDER: &str = ".commonty/passwords/";

/// The window around the server: the device (the server's threads reach it
/// when they need the member's storage), events to the page, and the window
/// brought forward with a PIN step
pub trait Shell: Send + Sync {
    fn device(&self, f: &mut dyn FnMut(&Device));
    /// A script run in the window
    fn tell(&self, js: &str);
    fn show(&self);
}

/// The platform's fingerprint reader (Windows Hello, Touch ID, Android's biometric prompt), given
/// by the window's shell where the platform has one
pub trait Biometric: Send + Sync {
    /// Whether this device has a reader with a fingerprint enrolled
    fn available(&self) -> bool;
    /// Asks for the fingerprint; Ok only when it was recognised
    fn verify(&self, reason: &str) -> Result<(), String>;
}

static BIOMETRIC: OnceLock<Arc<dyn Biometric>> = OnceLock::new();

/// The window's shell tells Passwords it has a reader
pub fn set_biometric(b: Arc<dyn Biometric>) {
    let _ = BIOMETRIC.set(b);
}

/// "Fingerprint, then PIN": with it on, the fingerprint is asked for first and the PIN
/// step runs after it as ever, so it is a second thing asked for, never a way around the first.
/// A setting that is on where the reader has gone (removed, none enrolled) refuses, so Passwords
/// is not opened by the PIN alone against the member's own choice
pub fn fingerprint_first(on: bool, reader: Option<&dyn Biometric>, reason: &str) -> Result<(), String> {
    if !on {
        return Ok(());
    }
    let r = reader.filter(|r| r.available()).ok_or("the fingerprint reader is not there: turn off Unlock with fingerprint in Settings, Passwords")?;
    r.verify(reason).map_err(|_| "the fingerprint was not recognised".to_string())
}

/// This device's server, made once from the app's data folder
static SERVER: OnceLock<Passwords> = OnceLock::new();

fn server(dir: &Path) -> &'static Passwords {
    SERVER.get_or_init(|| Passwords::new(dir, Arc::new(commonty_loopback::Certificate::new(dir, std::env::var_os("HOME").map(std::path::PathBuf::from)))))
}

// the device's hooks (lib.rs): the sitting opened, ended, a sync done
pub(crate) fn unlocked(dir: &Path) {
    server(dir).unlocked();
}

pub(crate) fn locked(dir: &Path) {
    server(dir).locked();
}

// this device is no longer the account's: what it kept of the passwords made goes
pub(crate) fn left() {
    if let Some(p) = SERVER.get() {
        commonty_passwords::recent::drop_all(p.dir());
        crate::folders::drop_all(p.dir());
    }
}

/// What the link of a Send shows, while Passwords is open
pub(crate) fn send_given(dir: &Path, id: &str) -> Result<Option<(String, commonty_passwords::sends::Given)>, String> {
    server(dir).api().ok_or("Passwords is closed")?.send_given(id)
}

pub(crate) fn synced(dir: &Path) {
    server(dir).synced();
}

/// The shared folders read again, one or all, behind whatever goes on; the
/// screen and the connected apps are told when something is different
pub(crate) fn folders_read(d: &Device, one: Option<&Namespace>) {
    if !d.settings().passwords {
        return;
    }
    let read = match one {
        Some(ns) => crate::folders::refresh_one(d, ns),
        None => crate::folders::refresh(d),
    };
    match read {
        Ok(true) => {
            if let Some(api) = server(&d.dir).api() {
                api.shared_changed();
            }
        }
        Ok(false) => {}
        Err(e) => eprintln!("passwords: the shared folders were not read: {e}"),
    }
}

/// The server's host: the window's events and the member's storage
pub struct PwHost(pub Arc<dyn Shell>);

impl PwHost {
    pub(crate) fn with<R>(&self, f: impl FnOnce(&Device) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out = None;
        self.0.device(&mut |d| {
            if let Some(f) = f.take() {
                out = Some(f(d));
            }
        });
        out
    }

    /// The window comes forward with the link that opens a Send a Bitwarden app made
    pub(crate) fn send_made(&self, id: &str) {
        self.0.show();
        let detail = serde_json::json!({ "id": id });
        self.0.tell(&format!("window.dispatchEvent(new CustomEvent('commonty-passwords-send', {{ detail: {detail} }}));"));
    }
}

impl Host for PwHost {
    fn store(&self) -> Option<Arc<dyn Store>> {
        let unlocked = self.with(|d| d.session().is_some())?;
        unlocked.then(|| Arc::new(DeviceStore(self.0.clone(), Mutex::default())) as Arc<dyn Store>)
    }

    fn member(&self) -> Option<(String, String)> {
        let b = self.with(|d| d.bound())??;
        Some((b.username.clone(), b.username))
    }

    fn asked(&self, id: &str, app: App) {
        self.0.show();
        let detail = serde_json::json!({ "id": id, "app": app.words() });
        self.0.tell(&format!("window.dispatchEvent(new CustomEvent('commonty-passwords-ask', {{ detail: {detail} }}));"));
    }

    fn code(&self, code: &str) {
        self.0.show();
        let detail = serde_json::json!({ "code": code });
        self.0.tell(&format!("window.dispatchEvent(new CustomEvent('commonty-passwords-code', {{ detail: {detail} }}));"));
    }

    fn closed(&self) {
        self.0.tell("window.dispatchEvent(new CustomEvent('commonty-passwords-closed'));");
    }

    fn shared(&self) -> Option<Arc<dyn commonty_passwords::sharing::Shared>> {
        Some(Arc::new(crate::folders::Folders(self.0.clone())))
    }

    fn shared_changed(&self) {
        self.0.tell("window.dispatchEvent(new CustomEvent('commonty-passwords-shared'));");
    }

    fn behind(&self, work: Box<dyn FnOnce() + Send>) {
        self.with(|d| d.behind("passwords", move |_| work()));
    }

    fn arrived(&self) {
        self.0.tell("window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['passwords'] } }));");
    }

    fn links(&self) -> Option<Arc<dyn commonty_passwords::sends::Links>> {
        self.with(|d| d.links_there())?.then(|| Arc::new(crate::passwords_links::Sends(PwHost(self.0.clone()))) as Arc<dyn commonty_passwords::sends::Links>)
    }

    fn icons_on(&self) -> bool {
        self.with(|d| d.settings().passwords_icons).unwrap_or(true)
    }

    fn icon_fetcher(&self) -> Option<Arc<dyn commonty_passwords::icons::Fetch>> {
        Some(Arc::new(commonty_web::Web::default()))
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.with(|d| d.dir.clone())
    }
}

/// The member's storage, as the server's records see it, and what `fetch` read
/// and the device could not keep
pub struct DeviceStore(Arc<dyn Shell>, Mutex<Fetched>);

impl DeviceStore {
    #[cfg(all(test, unix))]
    pub(crate) fn new(shell: Arc<dyn Shell>) -> DeviceStore { DeviceStore(shell, Mutex::default()) }
    fn with<R>(&self, f: impl FnOnce(&Device) -> Result<R, String>) -> Result<R, String> {
        let mut f = Some(f);
        let mut out = Err("the device is not there".to_string());
        self.0.device(&mut |d| {
            if let Some(f) = f.take() {
                out = f(d);
            }
        });
        out
    }

    fn saves<R>(&self, f: impl FnOnce(&Saves) -> Result<R, String>) -> Result<R, String> {
        self.with(|d| f(&d.saves("passwords")))
    }
}

// The records, every one told by its stamp (saves.rs): a conflict copy's
// listed name can pass to another copy

fn load(d: &Device, fetched: &Fetched) -> Result<Vec<Stored>, String> {
    let s = d.saves("passwords");
    // what is not in storage yet is read as it is there and here
    let here = s.here(FOLDER)?;
    let (mut out, devices): (_, HashMap<u64, String>) = d.with_client(|c| Ok((read_all(c, fetched)?, c.devices().into_iter().map(|(id, name, ..)| (id, name)).collect())))?;
    out.retain(|r| !here.contains(&format!("{FOLDER}{}", r.name)));
    for name in here {
        let Some(rest) = name.strip_prefix(FOLDER).filter(|r| !r.starts_with("files/")) else { continue };
        for (i, stamp) in s.stamps(&name)?.into_iter().enumerate() {
            let conflict = (i > 0).then(|| stamp.version().and_then(|v| devices.get(&v.device)).cloned().unwrap_or_else(|| "another device".into()));
            if stamp.waits() {
                out.push(Stored { name: rest.to_string(), bytes: s.read_other(&name, stamp)?, conflict, version: Some(stamp.to_string()), away: None });
                continue;
            }
            out.push(d.with_client(|c| {
                let v = c.versions_of(&name).into_iter().find(|v| Some(v.id) == stamp.version()).ok_or("a record changed while it was read")?;
                Ok(stored(c, rest, conflict, &v, fetched))
            })?);
        }
    }
    Ok(out)
}

// one text in storage as a record: named and not read, where it is not on this
// device
fn stored(c: &Client, rest: &str, conflict: Option<String>, v: &Version, fetched: &Fetched) -> Stored {
    let version = Stamp::stored(v.id).to_string();
    let here = fetched.get(&version).cloned().or_else(|| c.version_here(v).then(|| c.read_version(v).ok()).flatten());
    let away = here.is_none().then(|| Away { name: known_as(c, &format!("{FOLDER}{rest}")), at: v.time as i64 * 1000 });
    Stored { name: rest.to_string(), bytes: here.unwrap_or_default(), conflict, version: Some(version), away }
}

/// Bytes that are not kept on the device, by their version
type Fetched = BTreeMap<String, Vec<u8>>;

// what is not on this device yet, read (and so kept, storage's `keep_always`)
// from the boxes; with none that answers it ends at the first
fn fetch_all(c: &Client) -> Fetched {
    use commonty_storage::Error;
    let mut out = Fetched::new();
    for l in c.list_under(FOLDER).into_iter().filter(|l| !l.path[FOLDER.len()..].starts_with("files/")) {
        for v in c.heads_of(&l.path).into_iter().filter(|v| v.id == l.version && !c.version_here(v)) {
            match c.read_version(&v) {
                Ok(b) if !c.version_here(&v) => {
                    out.insert(Stamp::stored(v.id).to_string(), b);
                }
                // this one alone: the others are asked for
                Ok(_) | Err(Error::Tampered(_) | Error::Corrupt(_) | Error::NotUploaded(_) | Error::OnItsWay(_)) => {}
                Err(_) => return out,
            }
        }
    }
    out
}

// the name an earlier version on this device gives a record
fn known_as(c: &Client, path: &str) -> Option<String> {
    let mut all = c.versions_of(path);
    all.retain(|v| !v.deleted && c.version_here(v));
    all.sort_by_key(|v| std::cmp::Reverse(v.time));
    all.iter().find_map(|v| serde_json::from_slice::<serde_json::Value>(&c.read_version(v).ok()?).ok()?["name"].as_str().map(str::to_string))
}

fn read_all(c: &Client, fetched: &Fetched) -> Result<Vec<Stored>, String> {
    let mut out = Vec::new();
    for l in c.list() {
        let Some(rest) = l.path.strip_prefix(FOLDER) else { continue };
        // attachments are fetched when one is asked for
        if rest.starts_with("files/") {
            continue;
        }
        let v = c.heads_of(&l.path).into_iter().find(|v| v.id == l.version).ok_or("a record changed while it was read")?;
        out.push(stored(c, rest, l.conflict.then(|| written_by(&l.name)), &v, fetched));
        if c.is_revoked() {
            return Err("locked".into());
        }
    }
    Ok(out)
}

// "x (conflict from phone).json": phone
fn written_by(listed: &str) -> String {
    let from = listed.rsplit_once(" (conflict from ").map_or(listed, |(_, f)| f);
    from.rsplit_once(')').map_or(from, |(d, _)| d).to_string()
}

// a file's versions before the ones there are now, those that can be read;
// `over`: the one that a text still waiting here was typed on is one of them
fn earlier_of(c: &Client, name: &str, most: usize, over: Option<VersionId>) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
    let p = path(name)?;
    let now: Vec<_> = c.heads_of(&p).iter().map(|v| v.id).filter(|v| Some(*v) != over).collect();
    let mut all = c.versions_of(&p);
    all.retain(|v| !v.deleted && !now.contains(&v.id) && !c.is_forgotten(v.id));
    all.sort_by_key(|v| std::cmp::Reverse((v.time, v.id.seq)));
    let mut out = Vec::new();
    for v in all.into_iter().take(most) {
        match c.read_version(&v) {
            Ok(b) => out.push((Stamp::stored(v.id).to_string(), v.time as i64 * 1000, b)),
            // no box answers: what is here is shown
            Err(_) if !c.version_here(&v) => {}
            Err(e) => eprintln!("an earlier version of {p} does not read: {e}"),
        }
    }
    Ok(out)
}

fn write_from(c: &mut Client, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
    c.put_reader(&path(name)?, reader).map_err(|e| e.to_string())?;
    c.save().map_err(|e| e.to_string())
}

fn read_range(c: &Client, name: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let p = path(name)?;
    let l = c.list().into_iter().find(|l| l.path == p && !l.conflict).ok_or("no such file")?;
    let mut r = c.reader(&l.name).map_err(|e| e.to_string())?;
    r.seek(SeekFrom::Start(from)).map_err(|e| e.to_string())?;
    let mut out = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = r.read(&mut out[got..]).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        got += n;
    }
    out.truncate(got);
    Ok(out)
}

fn path(name: &str) -> Result<String, String> {
    let ok = !name.is_empty() && name.len() <= 200 && !name.contains("..") && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c));
    ok.then(|| format!("{FOLDER}{name}")).ok_or_else(|| format!("not a Passwords file: {name:?}"))
}

impl Store for DeviceStore {
    fn load(&self) -> Result<Vec<Stored>, String> {
        let fetched = self.1.lock().unwrap_or_else(|e| e.into_inner());
        self.with(|d| load(d, &fetched))
    }

    fn fetch(&self) {
        if let Ok(f) = self.with(|d| d.with_client(|c| Ok(fetch_all(c)))) {
            *self.1.lock().unwrap_or_else(|e| e.into_inner()) = f;
        }
    }

    fn put_on(&self, name: &str, bytes: &[u8], made_from: Option<&str>) -> Result<Option<String>, String> {
        let (p, on) = (path(name)?, made_from.map(str::parse).transpose()?);
        self.saves(|s| s.save(&p, bytes, on).map_err(|e| e.to_string())).map(|stamp| Some(stamp.to_string()))
    }

    // Kept here as any save, and told to storage as one: this in the place of both
    fn put_joined(&self, name: &str, bytes: &[u8], made_from: Option<&str>, with: &str) -> Result<Option<String>, String> {
        let (p, on, with) = (path(name)?, made_from.map(str::parse::<Stamp>).transpose()?, with.parse::<Stamp>()?);
        self.saves(|s| {
            let there = s.stamps(&p)?;
            if there.first().copied() != on || !there.iter().skip(1).any(|o| *o == with) {
                return Err(NotSaved::Changed.to_string());
            }
            let new = s.save(&p, bytes, on).map_err(|e| e.to_string())?;
            // (it stands: the other, still shown beside it, can be joined again)
            if let Err(e) = s.remove(&p, with) { eprintln!("passwords: a version joined into another stays beside it: {e}"); }
            Ok(Some(new.to_string()))
        })
    }

    fn earlier(&self, name: &str, most: usize) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
        let p = path(name)?;
        let over = self.saves(|s| s.stamp(&p))?.filter(Stamp::waits).and_then(|s| s.version());
        self.with(|d| d.with_client(|c| earlier_of(c, name, most, over)))
    }

    fn has(&self, name: &str) -> bool {
        path(name).is_ok_and(|p| self.saves(|s| s.stamp(&p)).is_ok_and(|s| s.is_some()))
    }

    fn delete_version(&self, name: &str, version: &str) -> Result<bool, String> {
        let (p, stamp) = (path(name)?, version.parse()?);
        self.saves(|s| {
            let there = || s.stamps(&p).map(|t| t.len());
            let before = there()?;
            match s.remove(&p, stamp) {
                Ok(()) => Ok(there()? < before),
                Err(NotSaved::Changed) => Ok(false),
                Err(e) => Err(e.to_string()),
            }
        })
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MOST_BYTES {
            // a large attachment: whoever adds it has the file until this answers
            return self.put_from(name, &mut &bytes[..]);
        }
        let p = path(name)?;
        self.saves(|s| s.save(&p, bytes, s.stamp(&p)?).map(|_| ()).map_err(|e| e.to_string()))
    }

    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let p = path(name)?;
        self.saves(|s| s.read(&p)?.map(|t| t.bytes).ok_or_else(|| "no such file".into()))
    }

    // an attachment as it arrives: the member's storage takes it a piece at a time, one save at the end
    fn put_from(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        self.with(|d| d.by("passwords").with_client_lent(|c| write_from(c, name, reader)))
    }

    // a piece of a file: the storage is taken for that piece only, so a slow reader holds nothing up
    fn get_range(&self, name: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
        let p = path(name)?;
        let stamp = self.saves(|s| s.stamp(&p))?.ok_or("no such file")?;
        if stamp.waits() {
            // not in storage yet: a small one, read whole
            let all = self.get(name)?;
            let from = (from as usize).min(all.len());
            return Ok(all[from..from.saturating_add(len).min(all.len())].to_vec());
        }
        self.with(|d| d.with_client(|c| read_range(c, name, from, len)))
    }

    // an import: one save of the member's storage, so all of it or, on an
    // error, nothing, and a second try adds nothing twice. A sync that has the
    // storage gives way for it
    fn apply(&self, changes: &[(String, Option<Vec<u8>>)]) -> Result<(), String> {
        let todo = changes.iter().map(|(name, bytes)| Ok((path(name)?, bytes.as_deref()))).collect::<Result<Vec<_>, String>>()?;
        let all: Vec<_> = todo.iter().map(|(path, bytes)| (path.as_str(), *bytes)).collect();
        self.with(|d| d.by("passwords").with_client_lent(|c| c.put_all(&all).map_err(|e| e.to_string())))
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let p = path(name)?;
        self.saves(|s| {
            let stamp = s.stamp(&p)?.ok_or("no such file")?;
            s.remove(&p, stamp).map_err(|e| e.to_string())
        })
    }
}

/// The server on this device, started with the window (when it was set up and turned on)
pub fn start(device: &Device, shell: Arc<dyn Shell>) {
    let p = server(&device.dir);
    p.attach(Arc::new(PwHost(shell)));
    if device.settings().passwords {
        p.start_if_set_up();
    }
}

// after any sync: records that were away are asked for again, behind everything
pub(crate) fn bring_away(device: &Device) {
    let dir = device.dir.clone();
    if server(&dir).api().is_some_and(|a| a.has_away()) {
        device.behind("passwords", move |_| synced(&dir));
    }
}

// The files of attachments no entry names any more, and since when this device
// knows it, in this sitting: a lock forgets it, and the next one begins anew
#[derive(Default)]
struct Unnamed(BTreeMap<String, Instant>);
impl OfSitting for Unnamed {
    const APP: &'static str = "passwords";
}

// An entry goes at once, its attachments' files only later: another device may
// have put it back, or changed it, without this one having heard. So a file
// goes after a sync that began when nothing named it any more, in which the
// boxes answered and every other device's files were read (`heard`), and
// nothing names it still. Until then it stays, and is looked at again after
// the next sync: nobody is told, nothing waits
pub(crate) fn let_files_go(device: &Device) {
    device.behind("passwords", |s| {
        let d = s.device();
        let heard = d.heard_whole();
        let named = SERVER.get().and_then(|p| p.api()).map(|a| a.files_named()).unwrap_or_default();
        if d.with_client(|c| Ok(!files_to_bring_back(c, &named).is_empty())) == Ok(true) {
            if let Err(e) = d.by("passwords").with_client_lent(|c| bring_back(c, &named)) {
                eprintln!("files are not back for now: {e}");
            }
        }
        // out of the memory while it is worked on: the storage takes its time
        let Some(mut noted) = s.memory(|u: &mut Unnamed| std::mem::take(&mut u.0)) else { return };
        let known = &mut noted;
        // nothing to write, most of the time: looked at on a copy. What is only
        // on a box is read here too, where nobody waits for it
        if d.with_client(|c| Ok(look_for_unnamed(c, known, heard, true) && entries_read(c))) == Ok(true) {
            if let Err(e) = d.by("passwords").with_client_lent(|c| drop_unnamed(c, known, heard, &|| entry_waits(d))) {
                eprintln!("attachments nothing names stay for now: {e}");
            }
        }
        s.memory(|u: &mut Unnamed| u.0 = noted);
    });
}

// The files that entries and Sends name and that are only in the storage's history:
// one that is there has its files. A device that was off when they went with it may
// have put it back, or given a Send a later day
fn files_to_bring_back(c: &Client, named: &[String]) -> Vec<(String, commonty_storage::VersionId)> {
    let lost = |name: &String| {
        let file = format!("{FOLDER}{name}");
        if !c.heads_of(&file).is_empty() {
            return None;
        }
        let last = c.versions_of(&file).into_iter().filter(|v| !v.deleted && !c.is_forgotten(v.id)).max_by_key(|v| (v.time, v.id.device, v.id.seq))?;
        Some((file, last.id))
    };
    named.iter().filter_map(lost).collect()
}

fn bring_back(c: &mut Client, named: &[String]) -> Result<(), String> {
    let files = files_to_bring_back(c, named);
    for (file, version) in &files {
        c.restore(file, *version).map_err(|e| e.to_string())?;
    }
    if files.is_empty() { Ok(()) } else { c.save().map_err(|e| e.to_string()) }
}

// Whether every version of every entry could be read, and so is on this device
fn entries_read(c: &Client) -> bool {
    c.list_under(&format!("{FOLDER}items/")).iter().flat_map(|l| c.heads_of(&l.path)).all(|v| c.read_version(&v).is_ok())
}

// Notes what is not named now; whether any of it may go. Boxes are asked only
// with `ask`; what is not read counts as naming a file
fn look_for_unnamed(c: &Client, known: &mut BTreeMap<String, Instant>, heard: Option<Instant>, ask: bool) -> bool {
    let now = Instant::now();
    let files: BTreeSet<String> = c.list_under(&format!("{FOLDER}files/")).into_iter().map(|l| l.path).collect();
    let unnamed: BTreeSet<String> = files.into_iter().filter(|p| was_named(c, p, ask)).collect();
    known.retain(|p, _| unnamed.contains(p));
    for p in unnamed {
        known.entry(p).or_insert(now);
    }
    known.values().any(|since| heard.is_some_and(|h| *since < h))
}

// Whether the entry this file belongs to named it once and does not now. A
// file that none ever named is on its way in: its entry lists it once it is there
fn was_named(c: &Client, file: &str, ask: bool) -> bool {
    // a Send's file is that Send's alone, for as long as the Send is there in any version
    if let Some(send) = file.strip_prefix(FOLDER).and_then(file_of_send) {
        let entry = format!("{FOLDER}sends/{send}.json");
        return c.heads_of(&entry).is_empty() && !c.versions_of(&entry).is_empty();
    }
    let Some((item, att)) = file.strip_prefix(FOLDER).and_then(attachment_of) else { return false };
    let entry = format!("{FOLDER}items/{item}.json");
    let now = c.heads_of(&entry);
    let names = |v: &_| (ask || c.version_here(v)).then(|| c.read_version(v).ok()).flatten().and_then(|b| names(&b, att));
    if now.iter().any(|v| names(v) != Some(false)) {
        return false;
    }
    let before = c.versions_of(&entry);
    if now.is_empty() { !before.is_empty() } else { before.iter().any(|v| !v.deleted && names(v) == Some(true)) }
}

// Whether an entry or a Send saved here is not in storage yet, which cannot say then
// what it names. Any save counts that waits or cannot be read now: it may be one
fn entry_waits(d: &Device) -> Result<bool, String> {
    let s = d.saves("passwords");
    Ok(!s.here(&format!("{FOLDER}items/"))?.is_empty() || s.waits())
}

fn drop_unnamed(c: &mut Client, known: &mut BTreeMap<String, Instant>, heard: Option<Instant>, waits: &dyn Fn() -> Result<bool, String>) -> Result<(), String> {
    if !look_for_unnamed(c, known, heard, false) {
        return Ok(());
    }
    // every version of every entry, Trash and conflict copies too: one that
    // cannot be read may name any of them
    let mut entries = Vec::new();
    for l in c.list_under(&format!("{FOLDER}items/")) {
        let v = c.heads_of(&l.path).into_iter().find(|v| v.id == l.version).ok_or("an entry changed while it was read")?;
        // a save would wait for the box
        if !c.version_here(&v) {
            return Err("an entry is not on this device".into());
        }
        entries.push(c.read_version(&v).map_err(|e| e.to_string())?);
    }
    // asked last: one saved while these were read counts too
    if waits()? {
        return Err("a save is not in storage yet".into());
    }
    for file in known.iter().filter(|(_, since)| heard.is_some_and(|h| **since < h)).map(|(p, _)| p.clone()).collect::<Vec<_>>() {
        let own = file.strip_prefix(FOLDER);
        let gone = match own.and_then(attachment_of) {
            Some((_, att)) => entries.iter().all(|e| names(e, att) == Some(false)),
            // looked at just now, above
            None => own.and_then(file_of_send).is_some(),
        };
        if gone {
            for v in c.heads_of(&file) {
                c.delete_version(&file, v.id).map_err(|e| e.to_string())?;
            }
            known.remove(&file);
        }
    }
    c.save().map_err(|e| e.to_string())
}

// Trash, and the passwords made before, are looked through behind the window,
// which waits for none of it: what is new there is noted, what was there for
// its 30 days goes, and a Send whose day has passed. By a confirmed
// time alone: offline or with a clock that is off, neither, until the next look
fn look_through(device: &Device) {
    let dir = device.dir.clone();
    device.behind("passwords", move |s| {
        let Some(api) = server(&dir).api().filter(|a| a.has_trash() || a.has_new_sends() || a.has_past_sends() || commonty_passwords::recent::any(&dir)) else { return };
        if let Some(now) = s.device().confirmed_now() {
            let now = i64::try_from(now * 1000).unwrap_or(0);
            api.empty_trash(now);
            // which links open cannot be read now: at the next look
            if let Ok(open) = crate::passwords_links::sends_open(s.device()) {
                api.delete_past_sends(now, &open);
            }
            api.age_made(&dir, now);
        }
    });
}

// A Send that came in, or was made here: when it was first there is noted soon
// after, for its days count from then. Offline, or with a clock that is off, later
pub(crate) fn note_sends(device: &Device) {
    let new = |dir: &Path| server(dir).api().filter(|a| a.has_new_sends());
    if new(&device.dir).is_none() {
        return;
    }
    let dir = device.dir.clone();
    device.behind("passwords", move |s| {
        let Some(api) = new(&dir) else { return };
        if let Some(now) = s.device().confirmed_now() {
            api.note_sends(i64::try_from(now * 1000).unwrap_or(0));
        }
    });
}

/// What Passwords adds to the device: its settings and screen actions, its unlock
pub trait PasswordsExt {
    /// Settings, Passwords (docs/design/passwords.md): what this device's
    /// Bitwarden server is doing, and setting it up, trusting its
    /// authority, turning it on and off, removing it; and the screen's reads and writes
    fn passwords(&self, action: &serde_json::Value) -> Result<serde_json::Value, String>;
    /// The PIN step's check (passwords.md, Keys and unlock): the key store's
    /// own, fresh, every time it is asked, with the device's Bitwarden keys
    /// read under the PIN (None the first time, before any were made)
    fn passwords_check(&self, pin: Option<&str>) -> Result<Option<Vec<u8>>, String>;
    /// The Passwords screen opened with the PIN (the lock card over the page)
    fn passwords_unlock(&self, said: &Said) -> Result<Opened, String>;
    /// A Bitwarden app's sign-in approved in the window: the check runs
    /// every time, whether or not Passwords is already open
    fn passwords_approve(&self, id: &str, said: &Said) -> Result<Opened, String>;
}

/// What the person gave at the PIN step
#[derive(Debug, Clone, Copy, Default)]
pub struct Said<'a> {
    pub pin: Option<&'a str>,
    /// the PIN they had before, asked for by `Opened::Asks`
    pub earlier: Option<&'a str>,
    /// or: go on without what is kept under it
    pub without: bool,
}

/// What came of the PIN step
#[derive(Debug, Clone, Copy)]
pub enum Opened {
    /// open, as it was left
    AsItWas,
    /// open, with this device's Bitwarden keys made anew: those kept could not
    /// be opened, and this went with them
    Renewed(Sealed),
    /// Not open, and nothing changed: these would go. `earlier`: the PIN the
    /// person had before opens them, else nothing does any more
    Asks { sealed: Sealed, earlier: bool },
}

/// What is on this device alone, sealed with its Bitwarden keys
#[derive(Debug, Clone, Copy)]
pub struct Sealed {
    /// unfinished entries; none where they cannot be counted
    pub unfinished: Option<usize>,
    /// passwords made lately
    pub made: bool,
}

impl Sealed {
    fn on(dir: &Path) -> Sealed {
        let unfinished = commonty_passwords::draft::held(dir).inspect_err(|e| eprintln!("unfinished entries cannot be read: {e}")).ok();
        Sealed { unfinished, made: commonty_passwords::recent::any(dir) }
    }
    fn any(&self) -> bool {
        self.unfinished != Some(0) || self.made
    }
    fn say(&self) -> serde_json::Value {
        serde_json::json!({ "unfinished": self.unfinished, "made": self.made })
    }
}

// The PIN step around the server's `open`, which is given the check and the
// keeping of keys. Nothing sealed with keys the PIN does not open is dropped
// before the person has chosen that
fn pin_step(d: &Device, said: &Said, open: impl FnOnce(&Passwords, &mut dyn FnMut() -> Result<Option<Vec<u8>>, String>, &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<bool, String>) -> Result<Opened, String> {
    use commonty_app_device::devkey::keep_passwords_keys;
    let (store, dir, p) = (d.store.as_ref(), &d.dir, server(&d.dir));
    let pin = said.pin.filter(|p| !p.is_empty());
    let (mut asks, mut goes) = (None, None);
    let mut check = || {
        let own = check_in(store, dir, DEVICE_KEY, pin)?;
        let mut earlier = matches!(own, Own::Shut);
        if let Own::Keys(k) = own {
            return Ok(Some(k));
        }
        // open: the keys it is open with are kept again, and nothing is lost
        if p.api().is_some_and(|a| a.is_open()) {
            return Ok(None);
        }
        if let Some(e) = said.earlier.filter(|e| earlier && !e.is_empty()) {
            if Some(e) == pin {
                return Err("that is the PIN you have now: enter the one before it".to_string());
            }
            match store.get(commonty_passwords::KEY_NAME, Some(e)) {
                Ok(Some(k)) => {
                    keep_passwords_keys(store, dir, &k, pin)?;
                    return Ok(Some(k.to_vec()));
                }
                Ok(None) | Err(commonty_app_keystore::Error::Gone) => earlier = false,
                Err(commonty_app_keystore::Error::Refused) => return Err("that is not the PIN they were kept under".into()),
                Err(e) => return Err(e.to_string()),
            }
        }
        let sealed = Sealed::on(dir);
        if sealed.any() && !said.without {
            asks = Some(Opened::Asks { sealed, earlier });
            return Err("what is kept here is asked about first".into());
        }
        if sealed.any() || !matches!(own, Own::None) {
            goes = Some(sealed);
        }
        Ok(None)
    };
    let done = open(p, &mut check, &mut |keys| keep_passwords_keys(store, dir, keys, pin));
    if let Some(a) = asks {
        return Ok(a);
    }
    // once the new keys are kept
    Ok(match goes.filter(|_| done == Ok(true)) {
        Some(sealed) => {
            commonty_passwords::draft::drop_all(dir);
            commonty_passwords::recent::drop_all(dir);
            Opened::Renewed(sealed)
        }
        None => done.map(|_| Opened::AsItWas)?,
    })
}

impl PasswordsExt for Device {
    fn passwords_check(&self, pin: Option<&str>) -> Result<Option<Vec<u8>>, String> {
        Ok(match check_in(self.store.as_ref(), &self.dir, DEVICE_KEY, pin)? {
            Own::Keys(k) => Some(k),
            _ => None,
        })
    }

    fn passwords_unlock(&self, said: &Said) -> Result<Opened, String> {
        fingerprint_first(self.settings().passwords_fingerprint, BIOMETRIC.get().map(|b| b.as_ref()), "Open your passwords")?;
        let minutes = self.settings().passwords_minutes;
        let opened = pin_step(self, said, |p, check, keep| p.unlock(minutes, check, keep))?;
        if matches!(opened, Opened::Asks { .. }) {
            return Ok(opened);
        }
        // those of the passwords made too long ago go, when they are read
        let dir = self.dir.clone();
        self.behind("passwords", move |_| {
            if let Some(api) = server(&dir).api() {
                // closed again meanwhile: at the next opening
                let _ = api.made(&dir, &serde_json::json!({ "do": "madeRead" }));
            }
        });
        look_through(self);
        self.links_now();
        Ok(opened)
    }

    fn passwords_approve(&self, id: &str, said: &Said) -> Result<Opened, String> {
        fingerprint_first(self.settings().passwords_fingerprint, BIOMETRIC.get().map(|b| b.as_ref()), "Let a Bitwarden app sign in")?;
        let minutes = self.settings().passwords_minutes;
        let opened = pin_step(self, said, |p, check, keep| p.approve(id, minutes, check, keep))?;
        if !matches!(opened, Opened::Asks { .. }) {
            self.links_now();
        }
        Ok(opened)
    }

    fn passwords(&self, action: &serde_json::Value) -> Result<serde_json::Value, String> {
        let p = server(&self.dir);
        let minutes = self.settings().passwords_minutes;
        let view = |p: &Passwords, on: bool| -> Result<serde_json::Value, String> {
            let mut v = serde_json::to_value(p.status()).map_err(|e| e.to_string())?;
            v["on"] = serde_json::json!(on);
            v["minutes"] = serde_json::json!(minutes);
            v["leaks"] = serde_json::json!(self.settings().passwords_leaks);
            v["icons"] = serde_json::json!(self.settings().passwords_icons);
            v["fingerprintAvailable"] = serde_json::json!(BIOMETRIC.get().is_some_and(|b| b.available()));
            v["fingerprint"] = serde_json::json!(self.settings().passwords_fingerprint);
            Ok(v)
        };
        let with = |mut v: serde_json::Value, opened: Opened| {
            match opened {
                Opened::AsItWas => {}
                Opened::Renewed(sealed) => v["renewed"] = sealed.say(),
                Opened::Asks { sealed, earlier } => {
                    v["asks"] = sealed.say();
                    v["asks"]["earlier"] = earlier.into();
                }
            }
            Ok(v)
        };
        let said = Said { pin: action["pin"].as_str(), earlier: action["earlier"].as_str(), without: action["without"] == true };
        let follow = |p: &Passwords| if self.session().is_some() { p.unlocked() } else { p.locked() };
        match action["do"].as_str() {
            Some("status") => view(p, self.settings().passwords),
            Some("turn") => {
                let on = action["on"].as_bool().ok_or("on or off")?;
                // unfinished entries are saved first. With some that cannot be, it stays on and says how
                // many, until the person agrees to lose that many (`lose`)
                if !on {
                    let left = match p.api() {
                        Some(a) => a.save_unfinished(&self.dir)?,
                        None => commonty_passwords::draft::held(&self.dir)?,
                    };
                    if left as u64 > action["lose"].as_u64().unwrap_or(0) {
                        let mut v = view(p, self.settings().passwords)?;
                        v["unsaved"] = left.into();
                        return Ok(v);
                    }
                }
                self.change_settings(|s| s.passwords = on)?;
                if on {
                    p.start_if_set_up();
                } else {
                    p.stop();
                    // unfinished entries are not kept for a Passwords that is off
                    commonty_passwords::draft::drop_all(&self.dir);
                    commonty_passwords::recent::drop_all(&self.dir);
                    crate::folders::forget(self);
                }
                follow(p);
                view(p, on)
            }
            // the first use of Passwords on this device, in the app itself: the PIN step as ever, and only
            // when it passes is Passwords on here and open. A wrong PIN leaves it as it was, off, with
            // nothing running
            Some("start") => {
                if self.settings().passwords {
                    let opened = self.passwords_unlock(&said)?;
                    return with(view(p, true)?, opened);
                }
                self.change_settings(|s| s.passwords = true)?;
                p.start_if_set_up();
                follow(p);
                let opened = self.passwords_unlock(&said);
                // nor is it on while the person is asked about what is kept here: their answer turns it on
                let on = matches!(opened, Ok(Opened::AsItWas | Opened::Renewed(_)));
                if !on {
                    let _ = self.change_settings(|s| s.passwords = false);
                    p.stop();
                    follow(p);
                }
                with(view(p, on)?, opened?)
            }
            Some("setUp" | "trust" | "remove" | "approve" | "authorityFile" | "unlock") if !self.settings().passwords => Err("open Passwords first".into()),
            Some("setUp") => {
                p.set_up()?;
                follow(p);
                view(p, true)
            }
            // "Unlock with: Fingerprint, then PIN": turned on only with the fingerprint proven now, so
            // a reader that does not work never locks the member out; off asks for it too
            Some("fingerprint") => {
                let on = action["on"].as_bool().ok_or("on or off")?;
                let reader = BIOMETRIC.get().map(|b| b.as_ref());
                if on && !reader.is_some_and(|r| r.available()) {
                    return Err("this device has no fingerprint reader set up".into());
                }
                fingerprint_first(true, reader, if on { "Turn on unlocking with your fingerprint" } else { "Turn off unlocking with your fingerprint" })?;
                self.change_settings(|s| s.passwords_fingerprint = on)?;
                view(p, self.settings().passwords)
            }
            Some("trust") => {
                p.trust()?;
                view(p, true)
            }
            // the Passwords screen: its unlock, then its reads and writes
            Some("unlock") => {
                let opened = self.passwords_unlock(&said)?;
                with(view(p, true)?, opened)
            }
            // which passwords are weak or used twice (checks.rs)
            Some("checks") => Ok(crate::checks::of(&p.api().ok_or("the app is still starting")?.screen(&serde_json::json!({ "do": "items" }))?)),
            // which are in a known leak, where the person turned that on: an outside service is asked
            Some("leaks") if !self.settings().passwords_leaks => Err("looking for leaked passwords is off".into()),
            Some("leaks") => {
                let api = p.api().ok_or("the app is still starting")?;
                crate::checks::leaked(api, &api.screen(&serde_json::json!({ "do": "items" }))?, &crate::checks::leaks_with)
            }
            // the PIN step for a Bitwarden app's sign-in, asked in the window
            Some("approve") => {
                let id = action["id"].as_str().ok_or("which sign-in")?;
                let opened = self.passwords_approve(id, &said)?;
                with(view(p, true)?, opened)
            }
            Some("refuse") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.refuse(action["id"].as_str().ok_or("which sign-in")?);
                view(p, true)
            }
            Some("signOut") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.sign_out(action["session"].as_str().ok_or("which app")?);
                view(p, true)
            }
            Some("close") => {
                p.close();
                view(p, true)
            }
            // the authority as a file, for the command line client
            // (NODE_EXTRA_CA_CERTS): where it was saved
            Some("authorityFile") => {
                let pem = p.authority_pem().ok_or("Passwords is not set up on this device")?;
                let file = self.dir.join("loopback").join("authority.pem");
                std::fs::write(&file, pem).map_err(|e| e.to_string())?;
                let mut v = view(p, true)?;
                v["file"] = file.display().to_string().into();
                Ok(v)
            }
            Some("remove") => {
                p.remove()?;
                view(p, true)
            }
            // the screen's own reads and writes (items, folders, import, export, ...): the server
            // answers them while it is open, and refuses any it does not know
            Some(what @ ("madeKeep" | "madeUsed" | "madeRead" | "madeClear")) => {
                let done = p.api().ok_or("the app is still starting")?.made(&self.dir, action)?;
                if what == "madeKeep" || what == "madeUsed" {
                    look_through(self);
                }
                Ok(done)
            }
            Some("draftKeep" | "draftRead" | "draftDrop") => p.api().ok_or("the app is still starting")?.draft(&self.dir, action),
            Some("trash") => {
                let done = p.api().ok_or("the app is still starting")?.screen(action)?;
                look_through(self);
                Ok(done)
            }
            // the shared folders themselves, only while Passwords is open like its entries
            Some("sharedPlaces" | "sharedRefresh" | "sharedNew" | "sharedPeople" | "sharedInvite" | "sharedUninvite") => {
                let api = p.api().ok_or("the app is still starting")?;
                if !api.is_open() {
                    return Err("Passwords is closed".into());
                }
                let done = crate::folders::ask(self, action).ok_or("not a request")??;
                if done["changed"] == true || action["do"] == "sharedNew" {
                    api.shared_changed();
                }
                Ok(done)
            }
            _ => p.api().ok_or("the app is still starting")?.screen(action),
        }
    }
}

/// The PIN step's check against a key store: the PIN proven on the device's
/// own key first (the key store's check, under its lockout), so the first
/// use, before any Passwords keys exist, never takes a PIN unchecked; a
/// store whose key wants no PIN asks the system for the person. Then the
/// device's Bitwarden keys. Where they are known to be under another PIN the
/// store is not asked for them: it would count one more wrong PIN each time
pub fn check_in(store: &dyn commonty_app_keystore::KeyStore, dir: &Path, device_key: &str, pin: Option<&str>) -> Result<Own, String> {
    use commonty_app_keystore::Error;
    if store.needs_pin() {
        let pin = pin.ok_or("enter your PIN")?;
        match store.get(device_key, Some(pin)) {
            Ok(Some(_)) => {}
            Ok(None) => return Err("this device's key is missing: sign in again".into()),
            Err(e) => return Err(e.to_string()),
        }
        if commonty_app_device::devkey::passwords_shut(dir) {
            return Ok(Own::Shut);
        }
    } else {
        store.presence("Open your passwords").map_err(|e| e.to_string())?;
    }
    match store.get(commonty_passwords::KEY_NAME, pin) {
        Ok(kept) => Ok(kept.map_or(Own::None, |k| Own::Keys(k.to_vec()))),
        // only where a PIN opens it: elsewhere it is the person who said no
        Err(Error::Refused) if store.needs_pin() => {
            commonty_app_device::devkey::passwords_are_shut(dir);
            Ok(Own::Shut)
        }
        Err(Error::Gone) if store.needs_pin() => Ok(Own::Gone),
        Err(e) => Err(e.to_string()),
    }
}

/// This device's Bitwarden keys, as the key store has them (`check_in`)
#[derive(PartialEq)]
pub enum Own {
    None,
    Keys(Vec<u8>),
    /// under another PIN than the device's
    Shut,
    /// kept, and nothing opens them any more
    Gone,
}

#[cfg(all(test, unix))]
mod tests {
    use commonty_app_keystore::{FileStore, KeyStore};
    use commonty_app_device::devkey::DEVICE_KEY;

    // the device keeps them under the PIN with its own key, by this name
    #[test]
    fn the_device_knows_these_keys_by_name() {
        assert_eq!(commonty_passwords::KEY_NAME, commonty_app_device::devkey::PASSWORDS_KEYS);
    }

    // and what is sealed with them, which keeps them on the device
    #[test]
    fn the_device_knows_what_is_sealed_with_these_keys() {
        use commonty_app_device::devkey::sealed_with_passwords_keys as sealed;
        let (d, key) = (tempfile::tempdir().unwrap(), commonty_passwords::crypto::SymKey::new());
        assert!(!sealed(d.path()));
        commonty_passwords::draft::keep(d.path(), &key, "new-1", &serde_json::json!({ "name": "Bank" })).unwrap();
        assert!(sealed(d.path()), "an unfinished entry");
        commonty_passwords::draft::drop_one(d.path(), &key, "new-1");
        assert!(!sealed(d.path()), "the folder alone holds nothing");
        commonty_passwords::recent::keep(d.path(), &key, "a password").unwrap();
        assert!(sealed(d.path()), "a password made lately");
        commonty_passwords::recent::drop_all(d.path());
        assert!(!sealed(d.path()));
    }

    // security review, 2026-12-20: on first use (no Passwords keys yet) a
    // wrong PIN is refused, checked on the device's own key; the right one
    // passes, and finds no Passwords keys yet
    #[test]
    fn first_use_checks_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::with_cost(dir.path().join("keys"), 8 * 1024, 1);
        assert!(store.needs_pin());
        store.put(DEVICE_KEY, &[7u8; 32], Some("123456")).unwrap();
        assert!(super::check_in(&store, dir.path(), DEVICE_KEY, Some("654321")).is_err(), "a wrong PIN");
        assert!(super::check_in(&store, dir.path(), DEVICE_KEY, None).is_err(), "no PIN");
        assert!(super::check_in(&store, dir.path(), DEVICE_KEY, Some("123456")) == Ok(super::Own::None));
        store.put(commonty_passwords::KEY_NAME, b"keys", Some("123456")).unwrap();
        assert!(super::check_in(&store, dir.path(), DEVICE_KEY, Some("123456")) == Ok(super::Own::Keys(b"keys".to_vec())));
        // a device whose own key is gone is never taken as a first use
        let empty = FileStore::with_cost(dir.path().join("none"), 8 * 1024, 1);
        assert!(super::check_in(&empty, dir.path(), DEVICE_KEY, Some("123456")).is_err());
    }

    struct Reader { works: bool, there: bool, asked: std::sync::atomic::AtomicUsize }
    impl super::Biometric for Reader {
        fn available(&self) -> bool { self.there }
        fn verify(&self, _: &str) -> Result<(), String> {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.works { Ok(()) } else { Err("no".into()) }
        }
    }

    // "Fingerprint, then PIN": off asks nothing; on asks first, and a fingerprint that fails, or a
    // reader that has gone, refuses (the PIN alone never opens it against the member's choice)
    #[test]
    fn fingerprint_comes_first_and_never_replaces_the_pin() {
        let ok = Reader { works: true, there: true, asked: Default::default() };
        let bad = Reader { works: false, there: true, asked: Default::default() };
        let gone = Reader { works: true, there: false, asked: Default::default() };
        assert!(super::fingerprint_first(false, Some(&bad), "x").is_ok(), "off: not asked");
        assert_eq!(bad.asked.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(super::fingerprint_first(true, Some(&ok), "x").is_ok());
        assert_eq!(ok.asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(super::fingerprint_first(true, Some(&bad), "x").unwrap_err().contains("not recognised"));
        assert!(super::fingerprint_first(true, Some(&gone), "x").unwrap_err().contains("not there"));
        assert!(super::fingerprint_first(true, None, "x").unwrap_err().contains("not there"), "no reader at all");
        assert_eq!(gone.asked.load(std::sync::atomic::Ordering::SeqCst), 0, "a reader that is not there is not asked");
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(super::path("items/a.json").unwrap(), ".commonty/passwords/items/a.json");
        for bad in ["", "../x", "items/../../x", "a b", "items/a.json\n"] {
            assert!(super::path(bad).is_err(), "{bad:?}");
        }
    }

    use super::*;
    use commonty_passwords::vault::{attachments, Vault, VaultError};
    use commonty_storage::boxes::MemStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::client::{finish_join, request_join};
    use serde_json::{json, Value};
    use std::sync::Mutex;

    // The laptop is the app's own device, reached as the server reaches it;
    // the phone writes straight into its storage, as versions before did
    enum Mine {
        Laptop(DeviceStore, Device),
        Phone(Box<Mutex<Client>>),
    }
    use Mine::{Laptop, Phone};

    struct OneDevice(Device);
    impl Shell for OneDevice {
        fn device(&self, f: &mut dyn FnMut(&Device)) {
            f(&self.0)
        }
        fn tell(&self, _: &str) {}
        fn show(&self) {}
    }

    impl Mine {
        fn sync(&self) {
            match self {
                Laptop(_, d) => d
                    .with_client_mut(|c| {
                        commonty_app_device::saves::folder(&d.storage_dir()).give(c, true);
                        c.sync().map(|_| ()).map_err(|e| e.to_string())
                    })
                    .unwrap(),
                Phone(c) => drop(c.lock().unwrap().sync().unwrap()),
            }
        }
        fn reads<T>(&self, f: impl FnOnce(&Client) -> T) -> Result<T, String> {
            match self {
                Laptop(_, d) => d.with_client(|c| Ok(f(c))),
                Phone(c) => Ok(f(&c.lock().unwrap())),
            }
        }
        fn lent(&self, f: impl FnOnce(&mut Client) -> Result<(), String>) -> Result<(), String> {
            match self {
                Laptop(_, d) => d.with_client_lent(f),
                Phone(c) => f(&mut c.lock().unwrap()),
            }
        }
    }

    fn put_as_before(c: &mut Client, name: &str, bytes: &[u8], made_from: Option<&str>) -> Result<String, String> {
        let on = made_from.map(|v| v.parse::<Stamp>().unwrap().version().unwrap());
        let v = c.put_on(&path(name)?, bytes, on).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())?;
        Ok(Stamp::stored(v).to_string())
    }

    // The release and this version changed entries in turn in one folder
    #[test]
    fn a_folder_two_versions_worked_in_has_every_entry() {
        crate::register();
        commonty_app_device::testing::between(|d| {
            let s = DeviceStore::new(Arc::new(OneDevice(d.clone())));
            let v = Vault::load(&s).unwrap();
            let mut all: Vec<_> = v.items.values().map(|i| (i["name"].as_str().unwrap(), i["login"]["password"].as_str().unwrap())).collect();
            all.sort();
            assert_eq!(all, [("Bank", "one new"), ("Rail", "four back"), ("Shop", "three")]);
            let bank = v.items.iter().find(|i| i.1["name"] == "Bank").unwrap().0;
            assert_eq!(v.attachment(&s, bank, &"cd".repeat(16)).unwrap().1, b"the deed");
        });
    }

    // An entry made, changed and deleted, an attachment and an import, by an
    // app that ends at every step; the same while a sync has the storage
    #[test]
    fn a_change_is_there_whichever_step_the_app_ends_at() {
        use commonty_app_device::testing::{ended_at_every_step, hold_client};
        crate::register();
        let of = |d: &Device| DeviceStore::new(Arc::new(OneDevice(d.clone())));
        let first = |s: &DeviceStore| s.load().unwrap().into_iter().find(|i| i.name.starts_with("items/")).unwrap();
        let shows = |d: &Device| {
            let s = of(d);
            let mut all: Vec<String> = s.load().unwrap().into_iter().map(|i| format!("{} {}", i.name, String::from_utf8(i.bytes).unwrap())).collect();
            all.sort();
            format!("{all:?} {:?}", s.get("files/a/b").ok())
        };
        let before = |d: &Device| of(d).put("items/one", b"first").unwrap();
        type Step<'a> = &'a (dyn Fn(&DeviceStore) -> Result<(), String> + Sync);
        let changes: [Step; 5] = [
            &|s| s.put("items/new", b"made"),
            &|s| s.put_on("items/one", b"changed", first(s).version.as_deref()).map(drop),
            &|s| s.delete_version("items/one", &first(s).version.unwrap()).map(drop),
            &|s| s.put("files/a/b", b"attached"),
            &|s| s.apply(&[("items/one".into(), Some(b"imported".to_vec()))]),
        ];
        for change in changes {
            ended_at_every_step(&before, &|d| change(&of(d)), &shows);
        }
        ended_at_every_step(
            &before,
            &|d| {
                let _sync = hold_client(d);
                changes[1](&of(d))
            },
            &shows,
        );
    }

    #[test]
    fn an_import_and_a_large_attachment_are_not_refused_while_a_sync_holds_the_storage() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        let store = DeviceStore::new(Arc::new(OneDevice(d.clone())));
        store.put("items/old", b"old").unwrap();

        // each waits the sync out, and is not refused
        let ends_soon = || {
            let sync = commonty_app_device::testing::hold_client(&d);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(1));
                drop(sync);
            })
        };
        let let_go = ends_soon();
        store.apply(&[("items/new".into(), Some(b"imported".to_vec())), ("items/old".into(), None)]).unwrap();
        let_go.join().unwrap();
        assert_eq!(store.get("items/new").unwrap(), b"imported");
        assert!(store.get("items/old").is_err(), "let go at once");
        let let_go = ends_soon();
        let large = vec![7u8; MOST_BYTES + 1];
        store.put("files/large", &large).unwrap();
        let_go.join().unwrap();
        assert_eq!(store.get("files/large").unwrap().len(), large.len());
        assert_eq!(store.get("items/new").unwrap(), b"imported");
    }

    impl Store for Mine {
        fn load(&self) -> Result<Vec<Stored>, String> {
            match self {
                // as the app does after a sync (`bring_away`)
                Laptop(s, _) => {
                    s.fetch();
                    s.load()
                }
                Phone(c) => {
                    let c = c.lock().unwrap();
                    read_all(&c, &fetch_all(&c))
                }
            }
        }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
            match self {
                Laptop(s, _) => s.put(name, bytes),
                Phone(c) => c.lock().unwrap().put(&path(name)?, bytes).map(|_| ()).map_err(|e| e.to_string()),
            }
        }
        fn delete(&self, name: &str) -> Result<(), String> {
            match self {
                Laptop(s, _) => s.delete(name),
                Phone(c) => c.lock().unwrap().delete(&path(name)?).map(|_| ()).map_err(|e| e.to_string()),
            }
        }
        fn put_on(&self, name: &str, bytes: &[u8], made_from: Option<&str>) -> Result<Option<String>, String> {
            match self {
                Laptop(s, _) => s.put_on(name, bytes, made_from),
                Phone(c) => put_as_before(&mut c.lock().unwrap(), name, bytes, made_from).map(Some),
            }
        }
        fn put_joined(&self, name: &str, bytes: &[u8], made_from: Option<&str>, with: &str) -> Result<Option<String>, String> {
            let v = |s: &str| s.parse::<Stamp>().unwrap().version().unwrap();
            match self {
                Laptop(s, _) => s.put_joined(name, bytes, made_from, with),
                Phone(c) => c.lock().unwrap().put_over(&path(name)?, bytes, made_from.map(v), &[v(with)]).map(|id| Some(Stamp::stored(id).to_string())).map_err(|e| e.to_string()),
            }
        }
        fn earlier(&self, name: &str, most: usize) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
            match self {
                Laptop(s, _) => s.earlier(name, most),
                Phone(c) => earlier_of(&c.lock().unwrap(), name, most, None),
            }
        }
        fn delete_version(&self, name: &str, version: &str) -> Result<bool, String> {
            match self {
                Laptop(s, _) => s.delete_version(name, version),
                Phone(c) => c.lock().unwrap().delete_version(&path(name)?, version.parse::<Stamp>()?.version().unwrap()).map_err(|e| e.to_string()),
            }
        }
        fn get(&self, name: &str) -> Result<Vec<u8>, String> {
            match self {
                Laptop(s, _) => s.get(name),
                Phone(c) => c.lock().unwrap().get(&path(name)?).map_err(|e| e.to_string()),
            }
        }
        fn put_from(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
            match self {
                Laptop(s, _) => s.put_from(name, reader),
                Phone(c) => write_from(&mut c.lock().unwrap(), name, reader),
            }
        }
        fn get_range(&self, name: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
            match self {
                Laptop(s, _) => s.get_range(name, from, len),
                Phone(c) => read_range(&c.lock().unwrap(), name, from, len),
            }
        }
    }

    // the two functions a large attachment goes by, on a storage client alone
    mod by_client {
        use super::*;

        struct Mine(Mutex<Client>);

        impl Store for Mine {
            fn load(&self) -> Result<Vec<Stored>, String> {
                read_all(&self.0.lock().unwrap(), &Fetched::new())
            }
            fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
                put_as_before(&mut self.0.lock().unwrap(), name, bytes, None).map(|_| ())
            }
            fn delete(&self, name: &str) -> Result<(), String> {
                self.0.lock().unwrap().delete(&path(name)?).map(|_| ()).map_err(|e| e.to_string())
            }
            fn get(&self, name: &str) -> Result<Vec<u8>, String> {
                self.0.lock().unwrap().get(&path(name)?).map_err(|e| e.to_string())
            }
            fn put_from(&self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
                write_from(&mut self.0.lock().unwrap(), name, reader)
            }
            fn get_range(&self, name: &str, from: u64, len: usize) -> Result<Vec<u8>, String> {
                read_range(&self.0.lock().unwrap(), name, from, len)
            }
        }

        fn two_devices(dir: &Path) -> (Mine, ()) {
            (Mine(Mutex::new(Client::init(&dir.join("laptop"), "laptop").unwrap().0)), ())
        }

        // a file written from a reader and read back by pieces, through the member's own storage client:
        // across the storage's own segments (a file past 4 MiB), from any place, and to its end
        #[test]
        fn a_big_file_goes_into_the_storage_and_comes_out_by_pieces() {
            use commonty_passwords::vault::StoredFile;
            use std::io::Read;
            let tmp = tempfile::tempdir().unwrap();
            let (a, _) = two_devices(tmp.path());
            let plain: Vec<u8> = (0..9 * 1024 * 1024u64 + 17).map(|i| (i * 31 % 251) as u8).collect();
            a.put_from("files/x/y", &mut std::io::Cursor::new(plain.clone())).unwrap();
            // what a person's storage holds is the file, whole
            assert!(a.get("files/x/y").unwrap() == plain);
            let mut back = Vec::new();
            StoredFile::new(Arc::new(a), "files/x/y".into(), plain.len() as u64).read_to_end(&mut back).unwrap();
            assert!(back == plain, "read by pieces");
            let a = Mine(Mutex::new(Client::open(&tmp.path().join("laptop")).unwrap()));
            assert_eq!(a.get_range("files/x/y", 4 * 1024 * 1024 - 3, 10).unwrap(), &plain[4 * 1024 * 1024 - 3..4 * 1024 * 1024 + 7]);
            assert_eq!(a.get_range("files/x/y", plain.len() as u64 - 4, 100).unwrap(), &plain[plain.len() - 4..], "to its end, no further");
            assert!(a.get_range("files/x/none", 0, 10).is_err());
        }
    }

    // a small attachment waits in core's saves for a moment: a download in that
    // moment has it, by pieces too, and one replaced or deleted is not the old one
    #[test]
    fn an_attachment_not_yet_in_storage_is_read_by_pieces_too() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _) = two_devices(tmp.path());
        a.put("files/x/y", b"0123456789").unwrap();
        assert_eq!(a.get_range("files/x/y", 3, 4).unwrap(), b"3456");
        assert_eq!(a.get_range("files/x/y", 8, 100).unwrap(), b"89", "to its end, no further");
        a.sync();
        assert_eq!(a.get_range("files/x/y", 3, 4).unwrap(), b"3456");
        a.put("files/x/y", b"abcdefghij").unwrap();
        assert_eq!(a.get_range("files/x/y", 3, 4).unwrap(), b"defg");
        // one that arrives while an older one waits is the one there is
        a.put_from("files/x/y", &mut &b"streamed"[..]).unwrap();
        assert_eq!(a.get_range("files/x/y", 0, 100).unwrap(), b"streamed");
        a.delete("files/x/y").unwrap();
        assert!(a.get_range("files/x/y", 0, 10).is_err());
        // a large one: in storage at once, nothing of it waits in the saves
        let plain: Vec<u8> = (0..9u32 << 20).map(|i| (i * 31 % 251) as u8).collect();
        a.put_from("files/x/big", &mut &plain[..]).unwrap();
        let Laptop(_, d) = &a else { unreachable!() };
        assert!(!d.saves("passwords").here(FOLDER).unwrap().contains(&path("files/x/big").unwrap()));
        let at = (4 << 20) - 3;
        assert_eq!(a.get_range("files/x/big", at as u64, 10).unwrap(), &plain[at..at + 10]);
        assert_eq!(a.get_range("files/x/big", plain.len() as u64 - 4, 100).unwrap(), &plain[plain.len() - 4..]);
    }

    // A change told as failed is not made, then or later: whichever write of
    // it found no room, the old password stays, through the next save and the
    // next start, and trying again changes it with no copy beside it.
    // Otherwise: locked out of a site, having never changed it there
    #[cfg(unix)]
    #[test]
    fn a_change_that_failed_never_happens() {
        use commonty_app_device::testing::{again, alone, disk, PIN};
        for at in 0..4 {
            crate::register();
            let tmp = tempfile::tempdir().unwrap();
            let laptop = |d: Device| {
                d.unlock(Some(PIN)).unwrap();
                Laptop(DeviceStore::new(Arc::new(OneDevice(d.clone()))), d)
            };
            let s = laptop(alone(tmp.path()));
            let mut screen = Vault::load(&s).unwrap();
            let id = screen.create(&s, login("first")).unwrap()["id"].as_str().unwrap().to_string();
            let spare = screen.create(&s, login("spare")).unwrap()["id"].as_str().unwrap().to_string();
            let full = Arc::new(commonty_storage::boxes::Faults::default());
            let Laptop(_, d) = &s else { unreachable!() };
            disk(d, &full);
            full.full_after(at);
            let changed = screen.update(&s, &id, login("changed"), None);
            full.full_after(at);
            let added = screen.create(&s, login("added"));
            full.full_after(at);
            let gone = screen.purge(&s, &spare);
            full.disarm();
            assert!(at > 0 || (changed.is_err() && added.is_err() && gone.is_err()), "no room, and nothing was said");
            // what was told as made is there, what was told as failed is not
            let mut want = vec![if changed.is_ok() { "changed" } else { "first" }];
            if added.is_ok() { want.push("added"); }
            if gone.is_err() { want.push("spare"); }
            want.sort_unstable();
            assert_eq!(shown(&s), want, "at once ({at})");
            screen.create(&s, login("later")).unwrap();
            want.push("later");
            want.sort_unstable();
            assert_eq!(shown(&s), want, "after the next save ({at})");
            drop(s);
            let s = laptop(again(tmp.path()));
            assert_eq!(shown(&s), want, "after a restart ({at})");
            if changed.is_err() {
                screen.update(&s, &id, login("changed"), None).unwrap();
                let now = logins(&s);
                assert!(now.contains_key("changed") && !now.contains_key("first"), "{at}: {now:?}");
                assert!(now.values().all(|(_, own)| *own), "a copy beside it ({at}): {now:?}");
            }
        }
    }

    // An import's changes are one: whichever write finds no room, all of them
    // are made or none, then and after the next save, also when a sync has the
    // storage as it is asked.
    // Otherwise: an import that says it failed leaves some logins, or takes some
    #[cfg(unix)]
    #[test]
    fn several_changes_are_made_together_or_not_at_all() {
        use commonty_app_device::testing::{alone, disk, hold_client, PIN};
        crate::register();
        for (at, synced) in (0..12).flat_map(|at| [(at, false), (at, true)]) {
            let tmp = tempfile::tempdir().unwrap();
            let d = alone(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            let s = super::DeviceStore::new(Arc::new(OneDevice(d.clone())));
            s.put("items/old", b"old").unwrap();
            let held = |s: &super::DeviceStore| ["items/old", "items/a", "items/b", "items/c"].map(|n| s.get(n).is_ok());
            let full = Arc::new(commonty_storage::boxes::Faults::default());
            disk(&d, &full);
            let sync = synced.then(|| hold_client(&d));
            let ends = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                drop(sync);
            });
            full.full_after(at);
            let done = s.apply(&[("items/a".into(), Some(b"a".to_vec())), ("items/b".into(), Some(b"b".to_vec())), ("items/old".into(), None), ("items/c".into(), Some(b"c".to_vec()))]);
            ends.join().unwrap();
            full.disarm();
            let want = if done.is_ok() { [false, true, true, true] } else { [true, false, false, false] };
            assert_eq!(held(&s), want, "at once ({at}): {done:?}");
            s.put("items/later", b"later").unwrap();
            assert_eq!(held(&s), want, "after the next save ({at}): {done:?}");
        }
    }

    // a laptop and a phone of one account, over the same boxes
    fn two_devices(dir: &Path) -> (Mine, Mine) {
        let (a, b, _) = two_and_boxes(dir);
        (a, b)
    }

    fn two_and_boxes(dir: &Path) -> (Mine, Mine, Vec<Arc<MemStore>>) {
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let attach = |c: &mut Client| {
            for (i, b) in boxes.iter().enumerate() {
                c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
            }
        };
        crate::register();
        let a = commonty_app_device::testing::alone(&dir.join("laptop"));
        a.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        let on_laptop = |f: &dyn Fn(&mut Client)| a.with_client_mut(|c| {
            f(c);
            Ok(())
        }).unwrap();
        on_laptop(&|c| {
            attach(c);
            c.sync().unwrap();
        });
        let phone = dir.join("phone");
        let rec = BoxRec { place: 1, path: "mem:1".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
        let code = request_join(&phone, "phone", boxes[0].clone(), &rec).unwrap();
        on_laptop(&|c| drop(c.approve(&code.to_lowercase()).unwrap()));
        let (mut b, _) = finish_join(&phone, boxes[0].clone()).unwrap();
        attach(&mut b);
        b.sync().unwrap();
        on_laptop(&|c| drop(c.sync().unwrap()));
        (Laptop(DeviceStore::new(Arc::new(OneDevice(a.clone()))), a), Phone(Box::new(Mutex::new(b))), boxes)
    }

    fn login(password: &str) -> Value {
        json!({ "type": 1, "name": "Bank", "login": { "username": "ana", "password": password } })
    }

    // each login there is, by its password: its id, and whether it is the item
    fn logins(s: &Mine) -> std::collections::BTreeMap<String, (String, bool)> {
        let all = Vault::load(s).unwrap().all_items();
        let n = all.len();
        let by: std::collections::BTreeMap<_, _> =
            all.into_iter().map(|(r, own)| (r["login"]["password"].as_str().unwrap().to_string(), (r["id"].as_str().unwrap().to_string(), own))).collect();
        assert_eq!(by.len(), n, "two show the same login");
        by
    }

    fn shown(s: &Mine) -> Vec<String> {
        logins(s).into_keys().collect()
    }

    // Two devices change one login while apart: each part is chosen, passkeys
    // and attachments of both are kept, both devices end with that one, and
    // what was not chosen is still there to be taken back
    #[test]
    fn two_versions_are_made_into_one_and_neither_is_lost() {
        use commonty_passwords::versions::Choice;
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        a.sync();
        b.sync();
        let key = |id: &str, n: u32| json!({ "credentialId": id, "keyValue": "made-up", "rpId": "bank.example", "counter": n.to_string() });
        let on = |d: &Mine, password: &str, user: &str, keys: Value, att: &str| {
            let mut v = Vault::load(d).unwrap();
            v.update(d, &id, json!({ "type": 1, "name": "Bank", "login": { "username": user, "password": password, "fido2Credentials": keys } }), None).unwrap();
            v.add_attachment(d, &id, &att.repeat(32), &format!("{att}.txt"), att.as_bytes()).unwrap();
        };
        on(&a, "laptop's", "ana", json!([key("k1", 7), key("k2", 0)]), "a");
        on(&b, "phone's", "ana@new", json!([key("k1", 9), key("k3", 0)]), "b");
        for d in [&a, &b, &a] { d.sync(); }
        let mut v = Vault::load(&a).unwrap();
        let copy = v.copies.keys().next().unwrap().clone();
        // an attachment only the second version lists opens from it
        let att = attachments(&v.copies[&copy].record)[0]["id"].as_str().unwrap().to_string();
        assert_eq!(v.attachment(&a, &copy, &att).unwrap().1, &att.as_bytes()[..1]);
        let c = v.compare(&a, &copy, None).unwrap();
        assert_eq!(c["differs"], json!(["login.password", "login.username"]));
        assert_eq!((c["passkeys"].as_array().unwrap().len(), c["attachments"].as_array().unwrap().len()), (3, 2));
        assert_eq!(c["other"]["name"], "Bank");
        let (now, other) = (c["now"]["login"].clone(), c["other"]["login"].clone());
        let one = v.settle(&a, &copy, None, &Choice { take: ["login.username".to_string()].into(), ..Default::default() }).unwrap();
        assert_eq!((&one["login"]["password"], &one["login"]["username"]), (&now["password"], &other["username"]));
        assert_eq!(one["passwordHistory"][0]["password"], other["password"]);
        assert!(one["login"]["fido2Credentials"].as_array().unwrap().iter().any(|k| k["credentialId"] == "k1" && k["counter"] == "9"), "the higher count");
        for d in [&a, &b] { d.sync(); }
        for d in [&a, &b] {
            let v = Vault::load(d).unwrap();
            assert!(v.copies.is_empty(), "nothing is left to choose");
            assert_eq!(v.items[&id], one);
            for att in attachments(&one) {
                v.attachment(d, &id, att["id"].as_str().unwrap()).unwrap();
            }
        }
        // the one not chosen is among the earlier ones, and can be put back whole
        let mut v = Vault::load(&b).unwrap();
        let before = v.earlier(&b, &id).unwrap();
        let (version, ..) = before.iter().find(|(.., r)| r["login"]["password"] == other["password"]).expect("kept in the history");
        let back = v.settle(&b, &id, Some(version), &Choice { take: ["login.password".to_string()].into(), ..Default::default() }).unwrap();
        assert_eq!(back["login"]["password"], other["password"]);
        // settled on what is not there any more: refused, nothing written
        assert_eq!(v.compare(&b, &copy, None), Err(VaultError::NotFound));
    }

    // Entries written on the phone, and the boxes away before the laptop read
    // them all: what was read opens, what was not is named, and after one look
    // with the boxes there everything opens without them
    #[test]
    fn what_was_read_once_opens_with_the_boxes_away() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, boxes) = two_and_boxes(tmp.path());
        let Laptop(_, d) = &a else { unreachable!() };
        let fetch = || d.with_client(|c| Ok(fetch_all(c))).unwrap();
        let away = |on| boxes.iter().for_each(|b| b.offline.store(on, std::sync::atomic::Ordering::SeqCst));
        let mut phone = Vault::load(&b).unwrap();
        let bank = phone.create(&b, login("one")).unwrap()["id"].as_str().unwrap().to_string();
        b.sync();
        a.sync();
        // what is on this device alone
        let here = || d.with_client(|c| read_all(c, &Fetched::new())).unwrap();
        assert!(fetch().is_empty(), "kept by the device itself");
        phone.update(&b, &bank, login("two"), None).unwrap();
        phone.create(&b, json!({ "type": 1, "name": "Shop", "login": { "password": "three" } })).unwrap();
        b.sync();
        a.sync();
        away(true);
        let waiting = here();
        let named: Vec<_> = waiting.iter().filter_map(|s| s.away.as_ref()).map(|a| a.name.as_deref()).collect();
        assert_eq!(named.len(), 2);
        assert!(named.contains(&Some("Bank")) && named.contains(&None), "by the version read before: {named:?}");
        assert!(fetch().is_empty() && Vault::load(&a).is_ok(), "nothing comes, and it opens");
        away(false);
        fetch();
        away(true);
        assert!(here().iter().all(|s| s.away.is_none()));
        assert_eq!(shown(&a), ["three", "two"]);
    }

    // A version still waiting here, joined with one of two the phone made: it
    // takes the place of both, here at once and in storage after, and the
    // third stays; what was typed over is among the versions before. With the
    // boxes away, and one on them alone, that is named and the rest is there
    #[test]
    fn a_version_that_waits_is_joined_with_another() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, boxes) = two_and_boxes(tmp.path());
        let id = two_copies(&a, &b);
        let name = format!("items/{id}.json");
        let entry = |p: &str| { let mut r = login(p); r["id"] = id.as_str().into(); r.to_string().into_bytes() };
        let texts = |s: &Mine| { let mut all: Vec<_> = s.load().unwrap().into_iter().filter(|r| r.name == name).collect(); all.sort_by_key(|r| r.conflict.is_some()); all };
        let (on, over) = (texts(&a)[0].version.clone(), texts(&a)[0].bytes.clone());
        let typed = a.put_on(&name, &entry("typed"), on.as_deref()).unwrap();
        assert!(typed.as_ref().unwrap().parse::<Stamp>().unwrap().waits());
        let before = a.earlier(&name, 9).unwrap();
        assert!(before.iter().any(|(.., t)| *t == over), "what it was typed over is not there");
        let with = texts(&a)[1].clone();
        // not on what is there no more, and not with itself
        for (made_from, with) in [(on.as_deref(), &with.version), (typed.as_deref(), &typed)] {
            assert!(a.put_joined(&name, b"{}", made_from, with.as_ref().unwrap()).is_err());
        }
        assert_eq!(texts(&a).len(), 3, "nothing done");
        a.put_joined(&name, &entry("joined"), typed.as_deref(), with.version.as_ref().unwrap()).unwrap();
        let left = shown(&a);
        assert!(left.len() == 2 && left[0] == "joined", "{left:?}");
        a.sync();
        b.sync();
        assert_eq!((shown(&a), shown(&b)), (left.clone(), left));
        // one more on the boxes alone, and a change here that waits
        let phone = texts(&b);
        b.put_on(&name, &entry("phone three"), phone[1].version.as_deref()).unwrap();
        b.sync();
        a.sync();
        boxes.iter().for_each(|b| b.offline.store(true, std::sync::atomic::Ordering::SeqCst));
        // (either of the two can be the one listed first)
        let of = |away: bool| { let mut all = texts(&a); all.retain(|r| r.away.is_some() == away); assert_eq!(all.len(), 1); all.remove(0) };
        let alone = of(true).version;
        a.put_on(&name, &entry("again"), of(false).version.as_deref()).unwrap();
        assert!(of(false).bytes == entry("again") && of(true).version == alone);
        assert!(a.has(&name) && !a.has("items/none.json"));
    }

    // the laptop's login, and beside it two the phone saved on the same one
    fn two_copies(a: &Mine, b: &Mine) -> String {
        let made = Vault::load(a).unwrap().create(a, login("first")).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        a.sync();
        b.sync();
        let name = format!("items/{id}.json");
        let on = b.load().unwrap()[0].version.clone().unwrap();
        for p in ["phone one", "phone two"] {
            let mut r = made.clone();
            r["login"]["password"] = p.into();
            b.put_on(&name, r.to_string().as_bytes(), Some(&on)).unwrap();
        }
        Vault::load(a).unwrap().update(a, &id, login("laptop"), None).unwrap();
        b.sync();
        a.sync();
        b.sync();
        id
    }

    #[test]
    fn two_copies_of_one_login_are_both_there_and_one_is_deleted() {
        for goes in ["phone one", "phone two"] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            two_copies(&a, &b);
            assert_eq!(shown(&a), ["laptop", "phone one", "phone two"], "each with its own content");
            let mut v = Vault::load(&a).unwrap();
            let before = v.all_items();
            let names: std::collections::BTreeSet<&str> = before.iter().map(|(r, _)| r["name"].as_str().unwrap()).collect();
            assert_eq!(names.len(), 3, "told apart by name: {names:?}");
            v.purge(&a, &logins(&a)[goes].0).unwrap();
            a.sync();
            b.sync();
            for d in [&a, &b] {
                let left: Vec<Value> = Vault::load(d).unwrap().all_items().into_iter().map(|(r, _)| r["login"].clone()).collect();
                let mut want: Vec<Value> = before.iter().map(|(r, _)| r["login"].clone()).filter(|l| l["password"] != goes).collect();
                let by = |l: &Value| l["password"].as_str().unwrap().to_string();
                want.sort_by_key(by);
                let mut left = left;
                left.sort_by_key(by);
                assert_eq!(left, want, "{goes}");
            }
        }
    }

    // The list on the screen is hours old, and the phone changed or deleted
    // what is deleted here meanwhile: nothing goes, and it is said
    #[test]
    fn a_late_delete_takes_only_what_was_on_the_screen() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        a.sync();
        b.sync();
        let mut screen = Vault::load(&a).unwrap();
        Vault::load(&b).unwrap().update(&b, &id, login("from the phone"), None).unwrap();
        b.sync();
        a.sync();
        assert_eq!(screen.purge(&a, &id), Err(VaultError::Changed));
        assert_eq!(shown(&a), ["from the phone"]);
        // read again by itself: now it is what is on the screen
        assert_eq!(screen.item(&id).unwrap().0["login"]["password"], "from the phone");
        screen.purge(&a, &id).unwrap();
        a.sync();
        b.sync();
        assert!(shown(&a).is_empty() && shown(&b).is_empty());

        // a copy the phone let go already: the other copy, which may have its
        // name by now, stays
        two_copies(&a, &b);
        let mut screen = Vault::load(&a).unwrap();
        let first = logins(&a)["phone one"].0.clone();
        Vault::load(&b).unwrap().purge(&b, &logins(&b)["phone one"].0).unwrap();
        b.sync();
        a.sync();
        assert_eq!(screen.purge(&a, &first), Err(VaultError::Changed));
        assert_eq!(shown(&a), ["laptop", "phone two"]);
    }

    // Passwords opened by the person looks through Trash: what is there for 100
    // days stays, and goes 30 days after that first look; so does what is moved
    // there now, noted at once. And when the passwords made on this device go
    #[cfg(unix)]
    #[test]
    fn opening_passwords_looks_through_trash() {
        // a process has one Passwords, for the first device in it: the other
        // tests' devices are not in this one's
        const ALONE: &str = "COMMONTY_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "passwords::tests::opening_passwords_looks_through_trash", "--nocapture"])
                .env(ALONE, "1").output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        crate::register();
        use super::PasswordsExt;
        use commonty_app_device::hooks::Service;
        use commonty_app_device::testing::{alone, told_the_time, PIN};
        let tmp = tempfile::tempdir().unwrap();
        drop(alone(tmp.path()));
        let service = Arc::new(std::sync::Mutex::new(Some(0)));
        let d = told_the_time(tmp.path(), service.clone());
        d.unlock(Some(PIN)).unwrap();
        let shell = Arc::new(OneDevice(d.clone()));
        super::server(&d.dir).attach(Arc::new(super::PwHost(shell.clone())));
        super::unlocked(&d.dir); // what the device's hook does
        let s = super::DeviceStore(shell, Default::default());
        turning_off_loses_nothing_unasked(&d, &s);
        let ago = |days: i64| commonty_passwords::vault::iso(commonty_passwords::vault::now_ms() - days * DAY);
        let id = "00000001-0000-4000-8000-000000000000";
        s.put(&format!("items/{id}.json"), json!({ "id": id, "type": 1, "name": "old", "revisionDate": ago(100), "deletedDate": ago(100) }).to_string().as_bytes()).unwrap();
        let wait = |what: &str, is: &dyn Fn() -> bool| {
            let t = std::time::Instant::now();
            while !is() {
                assert!(t.elapsed() < std::time::Duration::from_secs(10), "{what}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
        wait("noted", &|| notes(&s) == 1);
        assert_eq!(Vault::load(&s).unwrap().items.len(), 1);
        let new = d.passwords(&json!({ "do": "save", "item": { "type": 1, "name": "new" } })).unwrap()["id"].clone();
        d.passwords(&json!({ "do": "trash", "id": new })).unwrap();
        wait("the new one noted", &|| notes(&s) == 2);
        notes_age(&s, 31);
        // three Sends: a day yesterday, one tomorrow, and one of a clock that had stopped
        let sends = || Vault::load(&s).unwrap().sends.into_values().map(|r| r["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        for (n, name, day) in [(1, "past", ago(1)), (2, "coming", ago(-1)), (3, "undated", "1970-01-08T00:00:00.000Z".into())] {
            let id = format!("0000000{n}-0000-4000-8000-000000000000");
            let r = json!({ "id": id, "type": 1, "name": name, "fileName": "a.txt", "deletionDate": day, "revisionDate": ago(8) });
            s.put(&format!("files/sends/{id}"), name.as_bytes()).unwrap();
            s.put(&format!("sends/{id}.json"), r.to_string().as_bytes()).unwrap();
        }
        // the service does not answer; the clock is 40 days ahead, six years
        // behind, five minutes off: the old one is still there, nothing noted
        let more = d.passwords(&json!({ "do": "save", "item": { "type": 1, "name": "more" } })).unwrap()["id"].clone();
        *service.lock().unwrap() = None;
        d.passwords(&json!({ "do": "trash", "id": more })).unwrap();
        for ahead in [None, Some(-40 * 86_400), Some(6 * 365 * 86_400), Some(300)] {
            *service.lock().unwrap() = ahead;
            assert_eq!(d.confirmed_now(), None);
            super::synced(&d.dir);
            d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert_eq!((Vault::load(&s).unwrap().items.len(), notes(&s)), (3, 2), "{ahead:?}");
            assert_eq!(sends(), ["past", "coming", "undated"], "{ahead:?}");
        }
        d.passwords(&json!({ "do": "purge", "id": more })).unwrap();
        *service.lock().unwrap() = Some(2);
        super::synced(&d.dir);
        d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
        wait("the old one gone", &|| Vault::load(&s).unwrap().items.len() == 1);
        // noted now, for the first time: it goes when its days have passed since
        let seen = || s.load().unwrap().into_iter().filter(|f| f.name.starts_with("sends-seen/")).collect::<Vec<_>>();
        wait("the Sends noted", &|| seen().len() == 1);
        assert_eq!(sends(), ["past", "coming", "undated"]);
        for f in seen() {
            let mut v: Value = serde_json::from_slice(&f.bytes).unwrap();
            for n in v["seen"].as_array_mut().unwrap() {
                n["at"] = (n["at"].as_i64().unwrap() - 8 * DAY).into();
            }
            s.put(&f.name, v.to_string().as_bytes()).unwrap();
        }
        // Threat: a later day was chosen for it here, and that save cannot be read just
        // now: what is read says that its day has passed. It stays until the save is read
        let past = "sends/00000001-0000-4000-8000-000000000000.json";
        let (as_it_was, look) = (s.get(past).unwrap(), || {
            commonty_app_device::saves::folder(&d.storage_dir()).look_again();
            super::synced(&d.dir);
            d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
        });
        let (saves, away) = (d.storage_dir().join(commonty_app_device::saves::FOLDER), tmp.path().join("away"));
        let of = || std::fs::read_dir(&saves).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).map(|p| (p.clone(), std::fs::read(p).unwrap())).collect::<BTreeMap<_, _>>();
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        let mut save = std::path::PathBuf::new();
        commonty_app_device::testing::with_a_sync_out(&d, || {
            let before = of();
            let mut r: Value = serde_json::from_slice(&as_it_was).unwrap();
            r["deletionDate"] = ago(-9).into();
            s.put(past, r.to_string().as_bytes()).unwrap();
            save = of().into_iter().find(|(p, b)| before.get(p) != Some(b)).unwrap().0;
            std::fs::rename(&save, &away).unwrap();
            std::fs::write(&save, b"").unwrap();
            commonty_app_device::saves::folder(&d.storage_dir()).look_again();
        });
        look();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(sends(), ["past", "coming", "undated"], "a save cannot be read");
        // its day has passed by what is read, and the save that is there refuses it
        let refused = Vault::load(&s).unwrap().delete_past_sends(&s, commonty_passwords::vault::now_ms(), &|_| false);
        assert!(matches!(refused, Err(VaultError::Storage(_))), "{refused:?}");
        std::fs::rename(&away, &save).unwrap();
        look();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(sends(), ["past", "coming", "undated"], "it has a later day");
        s.put(past, &as_it_was).unwrap();
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        look();
        wait("the Send gone", &|| sends() == ["coming", "undated"]);
        // one made now is noted without another opening
        let late = "00000004-0000-4000-8000-000000000000";
        s.put(&format!("sends/{late}.json"), json!({ "id": late, "type": 0, "name": "zlate", "deletionDate": ago(-7), "revisionDate": ago(0) }).to_string().as_bytes()).unwrap();
        crate::Passwords.records_changed(&d);
        wait("the new Send noted", &|| seen().iter().any(|f| String::from_utf8_lossy(&f.bytes).contains(late)));
        s.delete(&format!("sends/{late}.json")).unwrap();
        assert_eq!(Vault::load(&s).unwrap().items.values().next().unwrap()["name"], "new", "its own date counts");

        // what is kept of the passwords made goes when the device leaves the
        // account, and when Passwords is turned off on it; a lock leaves it
        let made = || d.passwords(&json!({ "do": "madeRead" })).unwrap()["made"].as_array().unwrap().len();
        let file = d.dir.join("passwords-made");
        // a clock 40 days ahead, or no answer, takes none of them; noted at the
        // first confirmed time
        let seen = || d.passwords(&json!({ "do": "madeRead" })).unwrap()["made"][0]["seen"].is_i64();
        for ahead in [None, Some(-40 * 86_400)] {
            *service.lock().unwrap() = ahead;
            d.passwords(&json!({ "do": "madeKeep", "password": "made-up-one" })).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert_eq!((made(), seen()), (1, false), "{ahead:?}");
        }
        *service.lock().unwrap() = Some(0);
        d.passwords(&json!({ "do": "madeKeep", "password": "made-up-one" })).unwrap();
        wait("the password noted", &seen);
        for ends in [&|| crate::Passwords.revoked(&d), &|| { d.passwords(&json!({ "do": "turn", "on": false })).unwrap(); }] as [&dyn Fn(); 2] {
            d.passwords(&json!({ "do": "madeKeep", "password": "made-up-one" })).unwrap();
            super::locked(&d.dir);
            assert!(d.passwords(&json!({ "do": "madeRead" })).is_err(), "locked");
            super::unlocked(&d.dir);
            d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
            assert_eq!(made(), 1);
            ends();
            assert!(!file.exists());
        }
    }

    // turned off with unfinished entries: saved first; what cannot be is
    // counted, and stays, until the person agrees to lose it. Part of the test
    // above: the process has one Passwords, on one device
    #[cfg(unix)]
    fn turning_off_loses_nothing_unasked(d: &commonty_app_device::device::Device, s: &dyn Store) {
        use super::PasswordsExt;
        use commonty_app_device::testing::PIN;
        let ask = |a: Value| d.passwords(&a).unwrap();
        ask(json!({ "do": "start", "pin": PIN }));
        let bank = ask(json!({ "do": "save", "item": { "type": 1, "name": "Bank", "login": { "username": "ana", "password": "made-up-1" } } }));
        let mut typed = bank.clone();
        typed["login"]["password"] = "made-up-2".into();
        ask(json!({ "do": "draftKeep", "name": bank["id"], "item": typed }));
        ask(json!({ "do": "draftKeep", "name": "new-1", "item": { "type": 2, "name": "", "notes": "typed, never named" } }));
        // closed: they cannot be saved now, nor are they lost
        ask(json!({ "do": "close" }));
        let v = ask(json!({ "do": "turn", "on": false }));
        assert_eq!((v["unsaved"].as_u64(), v["on"].as_bool(), d.settings().passwords), (Some(2), Some(true), true));
        // fewer agreed to than there are: the same
        assert_eq!(ask(json!({ "do": "turn", "on": false, "lose": 1 }))["unsaved"], 2);
        // open: saved, then off
        d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
        let v = ask(json!({ "do": "turn", "on": false }));
        assert_eq!((v["unsaved"].as_u64(), v["on"].as_bool(), d.settings().passwords), (None, Some(false), false));
        let kept = Vault::load(s).unwrap().items;
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[bank["id"].as_str().unwrap()]["login"]["password"], "made-up-2");
        assert_eq!(kept[bank["id"].as_str().unwrap()]["passwordHistory"][0]["password"], "made-up-1");
        assert!(kept.values().any(|r| r["name"] == "New item" && r["notes"] == "typed, never named"));
        // one that cannot be saved, for the entry was changed since and the draft,
        // kept before drafts said so, names no version it was made from: said,
        // and gone only once the person agrees
        ask(json!({ "do": "start", "pin": PIN }));
        assert!(ask(json!({ "do": "draftRead" }))["drafts"].as_array().unwrap().is_empty());
        typed["revisionDate"] = "2020-01-01T00:00:00.000Z".into();
        typed.as_object_mut().unwrap().remove("version");
        ask(json!({ "do": "draftKeep", "name": bank["id"], "item": typed }));
        assert_eq!(ask(json!({ "do": "turn", "on": false }))["unsaved"], 1);
        assert_eq!(ask(json!({ "do": "draftRead" }))["drafts"].as_array().unwrap().len(), 1);
        assert_eq!(ask(json!({ "do": "turn", "on": false, "lose": 1 }))["on"], false);
        assert_eq!(commonty_passwords::draft::held(&d.dir), Ok(0));
        d.passwords_unlock(&super::Said { pin: Some(PIN), ..Default::default() }).unwrap();
        for id in kept.keys() {
            ask(json!({ "do": "purge", "id": id }));
        }
        ask(json!({ "do": "close" }));
    }

    const DAY: i64 = 86_400_000;
    use commonty_passwords::vault::now_ms as now;

    #[cfg(unix)]
    fn notes(s: &dyn Store) -> usize {
        s.load().unwrap().iter().filter(|s| s.name.starts_with("trash/")).count()
    }

    // as if `days` had passed since what is in Trash was first seen
    fn notes_age(s: &dyn Store, days: i64) {
        for f in s.load().unwrap().iter().filter(|f| f.name.starts_with("trash/")) {
            let mut v: Value = serde_json::from_slice(&f.bytes).unwrap();
            for n in v["seen"].as_array_mut().unwrap() {
                n["at"] = (n["at"].as_i64().unwrap() - days * DAY).into();
            }
            s.put(&f.name, v.to_string().as_bytes()).unwrap();
        }
    }

    // Two devices look at once: no conflict, and both name the same day. A
    // device with an older version, which writes the entry but no note, does
    // not make it go sooner
    #[test]
    fn two_devices_name_one_day_and_an_older_one_never_hurries_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        Vault::load(&a).unwrap().trash(&a, &id, true).unwrap();
        let name = format!("items/{id}.json");
        let mut r: Value = serde_json::from_slice(&a.get(&name).unwrap()).unwrap();
        for f in ["creationDate", "revisionDate", "deletedDate"] {
            r[f] = commonty_passwords::vault::iso(now() - 100 * DAY).into();
        }
        a.put(&name, r.to_string().as_bytes()).unwrap();
        let both = || for d in [&a, &b, &a, &b] { d.sync(); };
        both();
        for d in [&a, &b] {
            let mut v = Vault::load(d).unwrap();
            v.note_trash(d, now()).unwrap();
            assert!(v.long_in_trash(now()).is_empty());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        both();
        let day = |d: &Mine| Vault::load(d).unwrap().goes_at(&id).unwrap();
        assert_eq!(day(&a), day(&b));
        assert!(a.load().unwrap().iter().chain(&b.load().unwrap()).all(|s| s.conflict.is_none()));
        notes_age(&a, 29);
        both();
        assert!(Vault::load(&a).unwrap().long_in_trash(now()).is_empty());
        notes_age(&a, 2);
        both();
        assert_eq!(Vault::load(&b).unwrap().long_in_trash(now()), std::slice::from_ref(&id));
        // the older version takes it out and in again on the phone: new days
        for on in [false, true] {
            Vault::load(&b).unwrap().trash(&b, &id, on).unwrap();
        }
        both();
        assert!(Vault::load(&a).unwrap().long_in_trash(now()).is_empty());
        assert!(day(&a) > now() + 29 * DAY);
    }

    // Two versions of one entry, both long in Trash: neither goes by itself.
    // The person deletes one; the days of the other begin then
    #[test]
    fn a_conflict_copy_goes_only_by_a_persons_hand() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        Vault::load(&a).unwrap().trash(&a, &id, true).unwrap();
        a.sync();
        b.sync();
        // noted by both before the two changes meet
        for (d, password) in [(&a, "laptop"), (&b, "phone")] {
            let mut v = Vault::load(d).unwrap();
            let mut r = v.items[&id].clone();
            r["login"]["password"] = password.into();
            v.update(d, &id, r, None).unwrap();
            v.note_trash(d, now()).unwrap();
        }
        for d in [&a, &b, &a, &b] { d.sync(); }
        notes_age(&a, 40);
        let v = Vault::load(&a).unwrap();
        assert_eq!((v.items.len(), v.copies.len()), (1, 1));
        assert!(v.goes_at(&id).is_none() && v.long_in_trash(now()).is_empty());
        Vault::load(&a).unwrap().note_trash(&a, now()).unwrap();
        for mine in [true, false] {
            let mut v = Vault::load(&a).unwrap();
            let which = if mine { v.copies.keys().next().unwrap().clone() } else { id.clone() };
            v.purge(&a, &which).unwrap();
            let mut left = Vault::load(&a).unwrap();
            assert_eq!(left.all_items().len(), usize::from(mine));
            left.note_trash(&a, now()).unwrap();
            assert!(left.long_in_trash(now()).is_empty(), "noted anew, its own date is of today");
        }
    }

    // An entry long in Trash that the phone took out again, while this device
    // was away and empties its Trash: it stays, on both
    #[test]
    fn an_entry_taken_out_of_trash_elsewhere_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        Vault::load(&a).unwrap().trash(&a, &id, true).unwrap();
        a.sync();
        b.sync();
        Vault::load(&b).unwrap().trash(&b, &id, false).unwrap();
        b.sync();
        Vault::load(&a).unwrap().purge(&a, &id).unwrap();
        for d in [&a, &b, &a, &b] {
            d.sync();
        }
        for d in [&a, &b] {
            let left = Vault::load(d).unwrap().all_items();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].0["login"]["password"], "first");
            assert!(left[0].0["deletedDate"].is_null());
        }
    }

    // An edit made on what was read, after the phone's came in: both are there
    #[test]
    fn a_late_edit_goes_beside_what_it_did_not_see() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = Vault::load(&a).unwrap().create(&a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        a.sync();
        b.sync();
        let mut screen = Vault::load(&a).unwrap();
        Vault::load(&b).unwrap().update(&b, &id, login("phone"), None).unwrap();
        b.sync();
        a.sync();
        screen.update(&a, &id, login("laptop"), None).unwrap();
        a.sync();
        b.sync();
        assert_eq!((shown(&a), shown(&b)), (vec!["laptop".to_string(), "phone".into()], vec!["laptop".to_string(), "phone".into()]));
        // the next one goes on top of its own, not beside it
        screen.update(&a, &id, login("laptop again"), None).unwrap();
        assert_eq!(shown(&a), ["laptop again", "phone"]);
    }

    // Added, changed and deleted while a sync has the client: at once, shown
    // so, and so on the phone after; what the phone wrote meanwhile stays beside
    #[test]
    fn a_save_waits_for_no_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let mut v = Vault::load(&a).unwrap();
        let id = |r: Value| r["id"].as_str().unwrap().to_string();
        let old = id(v.create(&a, login("old")).unwrap());
        let changed = id(v.create(&a, login("first")).unwrap());
        a.sync();
        b.sync();
        let Laptop(_, d) = &a else { unreachable!() };
        let att = "cd".repeat(16);
        commonty_app_device::testing::with_a_sync_out(d, || {
            let new = id(v.create(&a, login("new")).unwrap());
            v.add_attachment(&a, &new, &att, "deed.pdf", b"the deed").unwrap();
            v.update(&a, &changed, login("laptop"), None).unwrap();
            v.purge(&a, &old).unwrap();
            assert_eq!(shown(&a), ["laptop", "new"]);
            assert_eq!(v.attachment(&a, &new, &att).unwrap().1, b"the deed");
            // deleted again before storage ever had it
            let gone = id(v.create(&a, login("gone")).unwrap());
            v.purge(&a, &gone).unwrap();
            assert_eq!(shown(&a), ["laptop", "new"]);
        });
        Vault::load(&b).unwrap().update(&b, &changed, login("phone"), None).unwrap();
        b.sync();
        d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        // the phone's is in storage here, the laptop's still waits: both are there
        assert_eq!(shown(&a), ["laptop", "new", "phone"]);
        // stamped before storage had it, changed and deleted after
        a.sync();
        v.update(&a, &changed, login("laptop again"), None).unwrap();
        a.sync();
        b.sync();
        assert_eq!((shown(&a), shown(&b)), (vec!["laptop again".to_string(), "new".into(), "phone".into()], vec!["laptop again".to_string(), "new".into(), "phone".into()]));
        v.purge(&a, &changed).unwrap();
        a.sync();
        assert_eq!(shown(&a), ["new", "phone"]);
    }

    // an entry with one attachment, there on both devices; its id and the file's name
    fn with_a_deed(a: &Mine, b: &Mine) -> (String, String) {
        let mut v = Vault::load(a).unwrap();
        let id = v.create(a, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        let att = "ab".repeat(16);
        v.add_attachment(a, &id, &att, "deed.pdf", b"the deed").unwrap();
        a.sync();
        b.sync();
        (id.clone(), format!("files/{id}/{att}"))
    }

    // a device's sitting: what it knows to be unnamed, and its syncs, each
    // followed by the look at the files, as in the app
    struct Sitting<'a>(&'a Mine, BTreeMap<String, Instant>, Option<Instant>);
    impl Sitting<'_> {
        fn device(&self) -> &Device {
            let Laptop(_, d) = self.0 else { unreachable!("only the laptop looks") };
            d
        }
        fn sync(&mut self) {
            let began = Instant::now();
            let whole = match self.0 {
                Laptop(_, d) => d.with_client_mut(|c| {
                    commonty_app_device::saves::folder(&d.storage_dir()).give(c, true);
                    c.sync().map(|s| s.whole).map_err(|e| e.to_string())
                }).unwrap(),
                Phone(c) => c.lock().unwrap().sync().unwrap().whole,
            };
            if whole {
                self.2 = Some(began);
            }
            self.look().unwrap();
        }
        fn look(&mut self) -> Result<(), String> {
            let (of, heard) = (self.0, self.2);
            let named = Vault::load(of)?.files_named();
            if of.reads(|c| !files_to_bring_back(c, &named).is_empty())? {
                of.lent(|c| bring_back(c, &named))?;
            }
            if !of.reads(|c| look_for_unnamed(c, &mut self.1, heard, true) && entries_read(c))? {
                return Ok(());
            }
            // the phone here is a storage alone: nothing waits beside it
            of.lent(|c| drop_unnamed(c, &mut self.1, heard, &|| match of {
                Laptop(_, d) => entry_waits(d),
                Phone(_) => Ok(false),
            }))
        }
    }

    // An entry put back while a sync has the storage, or while the files are
    // looked at: it waits here, storage still says that nothing names its file
    #[test]
    fn an_attachment_stays_while_an_entry_that_waits_names_it() {
        for during in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let (id, _) = with_a_deed(&a, &b);
            let mut screen = Vault::load(&a).unwrap();
            let mut here = Sitting(&a, BTreeMap::new(), None);
            here.sync();
            let name = format!("items/{id}.json");
            let entry = a.get(&name).unwrap();
            screen.purge(&a, &id).unwrap();
            // noted, and the next look may let it go
            here.sync();
            assert_eq!(here.1.len(), 1);
            here.2 = Some(Instant::now());
            let d = here.device().clone();
            if during {
                let put_back = || {
                    a.put(&name, &entry).unwrap();
                    entry_waits(&d)
                };
                let heard = here.2;
                let e = d.with_client_lent(|c| drop_unnamed(c, &mut here.1, heard, &put_back)).unwrap_err();
                assert!(e.contains("not in storage yet"), "{e}");
            } else {
                commonty_app_device::testing::with_a_sync_out(&d, || a.put(&name, &entry).unwrap());
                here.look().unwrap();
            }
            for _ in 0..3 {
                here.sync();
                b.sync();
            }
            for x in [&a, &b] {
                assert_eq!(Vault::load(x).unwrap().attachment(x, &id, &"ab".repeat(16)).unwrap().1, b"the deed", "during {during}");
            }
        }
    }

    // An entry deleted for good is gone at once; its file only after a sync
    // that began later. One the phone put back meanwhile, before it had heard
    // of the deletion or after, has its attachment still
    #[test]
    fn an_attachment_stays_while_any_device_names_it() {
        for back in ["never", "before it heard", "after it heard"] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let (id, file) = with_a_deed(&a, &b);
            let mut screen = Vault::load(&a).unwrap();
            screen.trash(&a, &id, true).unwrap();
            a.sync();
            b.sync();
            let mut phone = Vault::load(&b).unwrap();
            let mut here = Sitting(&a, BTreeMap::new(), None);
            here.sync();
            Vault::load(&a).unwrap().purge(&a, &id).unwrap();
            assert!(Vault::load(&a).unwrap().all_items().is_empty(), "gone for the person at once");
            here.look().unwrap();
            assert_eq!(a.get(&file).unwrap(), b"the deed", "a sync from before it was let go is none ({back})");
            if back == "after it heard" {
                a.sync();
                b.sync();
            }
            if back != "never" {
                // from its screen, which shows the entry still
                phone.trash(&b, &id, false).unwrap();
            }
            b.sync();
            for _ in 0..3 {
                here.sync();
                b.sync();
            }
            for d in [&a, &b] {
                let left = Vault::load(d).unwrap();
                if back == "never" {
                    assert!(left.all_items().is_empty() && d.get(&file).is_err());
                } else {
                    let att = file.rsplit('/').next().unwrap();
                    assert_eq!(left.attachment(d, &id, att).unwrap().1, b"the deed", "{back}");
                }
            }
        }
    }

    // A conflict copy names the file: it stays with it, and the last one takes
    // it along. An entry that cannot be read may name any file
    #[test]
    fn a_file_a_copy_still_names_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let (id, file) = with_a_deed(&a, &b);
        Vault::load(&b).unwrap().update(&b, &id, login("phone"), None).unwrap();
        Vault::load(&a).unwrap().update(&a, &id, login("laptop"), None).unwrap();
        b.sync();
        let mut here = Sitting(&a, BTreeMap::new(), None);
        here.sync();
        Vault::load(&a).unwrap().purge(&a, &id).unwrap();
        for _ in 0..3 {
            here.sync();
        }
        let left = Vault::load(&a).unwrap().all_items();
        assert_eq!((left.len(), &attachments(&left[0].0)[0]["id"]), (1, &json!("ab".repeat(16))));
        assert_eq!(a.get(&file).unwrap(), b"the deed");
        let copy = left[0].0["id"].as_str().unwrap().to_string();
        Vault::load(&a).unwrap().purge(&a, &copy).unwrap();
        let broken = "items/00000001-0000-4000-8000-000000000000.json";
        a.put(broken, b"{").unwrap();
        for _ in 0..3 {
            here.sync();
        }
        assert_eq!(a.get(&file).unwrap(), b"the deed", "one entry cannot be read");
        a.delete(broken).unwrap();
        here.sync();
        assert!(a.get(&file).is_err());
    }

    // An attachment taken off its entry goes in the same way; one the phone's
    // version still lists stays, and so does one on its way in, which nothing
    // has listed yet
    #[test]
    fn an_attachment_taken_off_goes_when_no_version_lists_it() {
        for changed in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let (id, file) = with_a_deed(&a, &b);
            let coming = format!("files/{id}/{}", "cd".repeat(16));
            a.put(&coming, b"on its way").unwrap();
            if changed {
                Vault::load(&b).unwrap().update(&b, &id, login("phone"), None).unwrap();
            }
            Vault::load(&a).unwrap().remove_attachment(&a, &id, &"ab".repeat(16)).unwrap();
            assert!(a.get(&file).is_ok());
            b.sync();
            let mut here = Sitting(&a, BTreeMap::new(), None);
            for _ in 0..3 {
                here.sync();
            }
            assert_eq!(a.get(&file).is_ok(), changed);
            assert_eq!(a.get(&coming).unwrap(), b"on its way");
        }
    }

    // what the app's loop does behind the window, a moment after a save
    #[cfg(unix)]
    fn in_storage(d: &Device) {
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    }

    // The entry put back waits here, and cannot be read just then: its file
    // damaged or not to be opened, known before or not, or the folder itself
    #[test]
    fn an_attachment_stays_while_a_save_that_waits_cannot_be_read() {
        for (case, folder_too, known) in [("its file", false, true), ("its file, not read yet", false, false), ("the folder", true, false), ("damaged", false, false)] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let (id, file) = with_a_deed(&a, &b);
            let mut here = Sitting(&a, BTreeMap::new(), None);
            here.sync();
            let name = format!("items/{id}.json");
            let entry = a.get(&name).unwrap();
            Vault::load(&a).unwrap().purge(&a, &id).unwrap();
            // noted, and the next look may let it go
            here.sync();
            let d = here.device().clone();
            here.2 = Some(Instant::now());
            assert!(!entry_waits(&d).unwrap() && a.get(&file).is_ok(), "{case}");
            let saves = d.storage_dir().join(commonty_app_device::saves::FOLDER);
            let of = |at: &Path| std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()).collect::<BTreeSet<_>>();
            let away = tmp.path().join("away");
            let mut what = saves.clone();
            commonty_app_device::testing::with_a_sync_out(&d, || {
                let before: BTreeMap<_, _> = of(&saves).into_iter().map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
                a.put(&name, &entry).unwrap();
                if !folder_too {
                    what = of(&saves).into_iter().find(|p| before.get(p) != Some(&std::fs::read(p).unwrap())).unwrap();
                }
                std::fs::rename(&what, &away).unwrap();
                match case {
                    "the folder" | "damaged" => std::fs::write(&what, b"").unwrap(),
                    _ => std::fs::create_dir(&what).unwrap(),
                }
                if !known {
                    commonty_app_device::saves::folder(&d.storage_dir()).look_again();
                }
            });
            assert!(entry_waits(&d).unwrap(), "{case}");
            here.look().unwrap_err();
            assert_eq!(d.with_client(|c| Ok(c.list_under(&format!("{}{file}", super::FOLDER)).len())).unwrap(), 1, "{case}");
            if what.is_dir() { std::fs::remove_dir(&what).unwrap() } else { std::fs::remove_file(&what).unwrap() }
            std::fs::rename(&away, &what).unwrap();
            commonty_app_device::saves::folder(&d.storage_dir()).look_again();
            here.sync();
            assert_eq!(Vault::load(&a).unwrap().attachment(&a, &id, &"ab".repeat(16)).unwrap().1, b"the deed", "{case}");
        }
    }

    // An entry has the files it names, on every device, also when two look for them at
    // once. One taken off by a person stays off
    #[test]
    fn an_entry_has_the_files_it_names() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let (id, file) = with_a_deed(&a, &b);
        let mut r = Vault::load(&b).unwrap().item(&id).unwrap().0;
        r["name"] = "Bank, changed".into();
        Vault::load(&b).unwrap().update(&b, &id, r, None).unwrap();
        Vault::load(&a).unwrap().purge(&a, &id).unwrap();
        let (mut here, mut there) = (Sitting(&a, BTreeMap::new(), None), Sitting(&b, BTreeMap::new(), None));
        for _ in 0..3 {
            here.sync();
        }
        assert!(a.get(&file).is_err());
        b.sync();
        a.sync();
        b.sync();
        here.look().unwrap();
        there.look().unwrap();
        for _ in 0..3 {
            here.sync();
            there.sync();
        }
        let att = file.rsplit('/').next().unwrap();
        for d in [&a, &b] {
            let (_, bytes) = Vault::load(d).unwrap().attachment(d, &id, att).unwrap();
            assert_eq!(bytes, b"the deed");
        }
        Vault::load(&a).unwrap().remove_attachment(&a, &id, att).unwrap();
        for _ in 0..3 {
            here.sync();
            there.sync();
        }
        assert!(a.get(&file).is_err() && b.get(&file).is_err());
    }

    // Threat: a Send's day passes here while the phone, not heard, had moved it. The record
    // that was read goes, the phone's stays, and with it the file; what goes for good
    // takes that one Send's file and nothing beside it
    #[test]
    fn a_sends_file_goes_with_it_and_no_other_and_stays_with_a_later_day() {
        let now = commonty_passwords::vault::now_ms();
        let on = |days: i64| commonty_passwords::vault::iso(now + days * DAY);
        for moved in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let send = |n: u8, day: String| json!({ "id": format!("0000000{n}-0000-4000-8000-000000000000"), "type": 1, "name": "x", "fileName": "f", "deletionDate": day });
            let file = |n: u8| format!("files/sends/0000000{n}-0000-4000-8000-000000000000");
            for (n, day) in [(1, on(-1)), (2, on(5))] {
                a.put(&file(n), b"sealed").unwrap();
                Vault::load(&a).unwrap().save_send(&a, send(n, day)).unwrap();
            }
            // on its way in: its Send comes after it
            a.put(&file(3), b"sealed").unwrap();
            a.sync();
            b.sync();
            let mut here = Sitting(&a, BTreeMap::new(), None);
            for _ in 0..3 {
                here.sync();
            }
            if moved {
                Vault::load(&b).unwrap().save_send(&b, send(1, on(9))).unwrap();
            }
            let mut v = Vault::load(&a).unwrap();
            v.note_sends(&a, now - 40 * DAY).unwrap();
            assert!(!v.delete_past_sends(&a, now, &|_| true).unwrap(), "its link still opens");
            assert!(v.delete_past_sends(&a, now, &|_| false).unwrap());
            assert!(a.get(&file(1)).is_ok(), "no other device was heard yet");
            b.sync();
            for _ in 0..3 {
                here.sync();
            }
            assert_eq!(Vault::load(&a).unwrap().sends.len(), if moved { 2 } else { 1 });
            assert_eq!([1, 2, 3].map(|n| a.get(&file(n)).is_ok()), [moved, true, true]);
        }
    }

    // A Send put back here while its file is looked at: it waits here, storage still
    // says that it is gone, and its file stays
    #[test]
    fn a_sends_file_stays_while_its_send_waits() {
        for during in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b) = two_devices(tmp.path());
            let id = "00000001-0000-4000-8000-000000000000";
            let (name, file) = (format!("sends/{id}.json"), format!("files/sends/{id}"));
            a.put(&file, b"sealed").unwrap();
            Vault::load(&a).unwrap().save_send(&a, json!({ "id": id, "type": 1, "name": "x", "fileName": "f" })).unwrap();
            a.sync();
            b.sync();
            let mut here = Sitting(&a, BTreeMap::new(), None);
            here.sync();
            let send = a.get(&name).unwrap();
            a.delete(&name).unwrap();
            here.sync();
            assert_eq!(here.1.len(), 1);
            here.2 = Some(Instant::now());
            let d = here.device().clone();
            if during {
                let (heard, put_back) = (here.2, || {
                    a.put(&name, &send).unwrap();
                    entry_waits(&d)
                });
                d.with_client_lent(|c| drop_unnamed(c, &mut here.1, heard, &put_back)).unwrap_err();
            } else {
                commonty_app_device::testing::with_a_sync_out(&d, || a.put(&name, &send).unwrap());
                let _ = here.look();
            }
            // never gone for a moment, not brought back
            let whole = |c: &Client| Ok(c.versions_of(&path(&file).unwrap()).len());
            assert_eq!(d.with_client(whole).unwrap(), 1, "during {during}");
            for _ in 0..3 {
                here.sync();
                b.sync();
            }
            for x in [&a, &b] {
                assert_eq!(x.get(&file).as_deref(), Ok(&b"sealed"[..]), "during {during}");
            }
        }
    }

    // The phone was off when the Send's day came, and has chosen a later one: its Send
    // is there after its next sync, and the file with it, on both, also when both look
    // for it at once. When that day is over too, both go for good
    #[test]
    fn a_later_day_chosen_offline_finds_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = two_devices(tmp.path());
        let id = "00000001-0000-4000-8000-000000000000";
        let file = format!("files/sends/{id}");
        let on = |days: i64| commonty_passwords::vault::iso(now() + days * DAY);
        a.put(&file, b"sealed").unwrap();
        Vault::load(&a).unwrap().save_send(&a, json!({ "id": id, "type": 1, "name": "x", "fileName": "f", "deletionDate": on(1) })).unwrap();
        a.sync();
        b.sync();
        // off from here on
        let mut r = Vault::load(&b).unwrap().sends[id].clone();
        r["deletionDate"] = on(9).into();
        Vault::load(&b).unwrap().save_send(&b, r).unwrap();
        let goes = |d: &Mine, at: i64| {
            let mut v = Vault::load(d).unwrap();
            v.note_sends(d, now()).unwrap();
            v.delete_past_sends(d, at, &|_| false).unwrap()
        };
        assert!(goes(&a, now() + 2 * DAY));
        let (mut here, mut there) = (Sitting(&a, BTreeMap::new(), None), Sitting(&b, BTreeMap::new(), None));
        for _ in 0..3 {
            here.sync();
        }
        assert!(a.get(&file).is_err(), "gone here, as nobody knew better");
        b.sync();
        a.sync();
        b.sync();
        here.look().unwrap();
        there.look().unwrap();
        for _ in 0..3 {
            here.sync();
            there.sync();
        }
        for d in [&a, &b] {
            assert_eq!(Vault::load(d).unwrap().sends.len(), 1);
            assert_eq!(d.get(&file).as_deref(), Ok(&b"sealed"[..]));
        }
        assert!(!goes(&a, now() + 8 * DAY));
        assert!(goes(&a, now() + 10 * DAY));
        for _ in 0..3 {
            here.sync();
            there.sync();
        }
        assert!([&a, &b].iter().all(|d| Vault::load(*d).unwrap().sends.is_empty() && d.get(&file).is_err()));
    }

    // In the app: a box that says nothing takes nothing, however often it is
    // tried, nor does a sync of an earlier sitting; once it answers, the file goes
    #[cfg(unix)]
    #[test]
    fn a_silent_box_lets_no_attachment_go() {
        use commonty_app_device::testing::{until_whole, with_slow_box};
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(tmp.path());
        let s = super::DeviceStore::new(Arc::new(OneDevice(d.clone())));
        let mut v = Vault::load(&s).unwrap();
        let id = v.create(&s, login("first")).unwrap()["id"].as_str().unwrap().to_string();
        let att = "ab".repeat(16);
        v.add_attachment(&s, &id, &att, "deed.pdf", b"the deed").unwrap();
        in_storage(&d);
        until_whole(&d);
        let file = format!("files/{id}/{att}");
        let looked = |what: &str| {
            super::let_files_go(&d);
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert_eq!(s.get(&file).unwrap(), b"the deed", "{what}");
        };
        slow.refuse(Some("index/"));
        v.purge(&s, &id).unwrap();
        in_storage(&d);
        for _ in 0..3 {
            looked("not heard");
            assert!(!d.sync_whole().unwrap());
        }
        looked("a silent box");
        slow.refuse(None);
        until_whole(&d);
        let t = Instant::now();
        while s.get(&file).is_ok() {
            assert!(t.elapsed() < std::time::Duration::from_secs(10), "it never went");
            super::let_files_go(&d);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    // Entries that are only on a box which says nothing: a save waits for none
    // of them, the file stays, and goes once they can be read
    #[cfg(unix)]
    #[test]
    fn a_save_waits_for_no_entry_read_to_let_a_file_go() {
        use commonty_app_device::testing::{let_go, until_whole, with_slow_box};
        use std::time::Duration;
        let start = Instant::now();
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(tmp.path());
        let s = super::DeviceStore::new(Arc::new(OneDevice(d.clone())));
        let mut v = Vault::load(&s).unwrap();
        v.create(&s, login("stays")).unwrap();
        let id = v.create(&s, login("goes")).unwrap()["id"].as_str().unwrap().to_string();
        let att = "ab".repeat(16);
        v.add_attachment(&s, &id, &att, "deed.pdf", b"the deed").unwrap();
        let file = format!("{}files/{id}/{att}", super::FOLDER);
        let there = || d.with_client(|c| Ok(c.list_under(&file).len())).unwrap() == 1;
        in_storage(&d);
        until_whole(&d);
        v.purge(&s, &id).unwrap();
        in_storage(&d);
        // noted before that sync began, so this look may let it go
        d.this_sitting().unwrap().memory(|u: &mut super::Unnamed| u.0.insert(file.clone(), start)).unwrap();
        assert!(let_go(&d.dir) > 0 && there());
        slow.hold();
        super::let_files_go(&d);
        let t = Instant::now();
        while slow.waiting() == 0 {
            assert!(t.elapsed() < Duration::from_secs(20), "no entry was asked for");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (tell, told) = std::sync::mpsc::channel();
        let saver = d.clone();
        std::thread::spawn(move || tell.send(saver.by("passwords").save_file(&format!("{}items/00000002-0000-4000-8000-000000000000.json", super::FOLDER), b"{}")));
        // less than the 2 s after which a call to the box is given up
        let saved = told.recv_timeout(Duration::from_millis(1500));
        let stayed = there();
        slow.release();
        saved.expect("a save waits for the box").unwrap();
        assert!(stayed);
        let t = Instant::now();
        while there() {
            assert!(t.elapsed() < Duration::from_secs(20), "it never went");
            until_whole(&d);
            super::let_files_go(&d);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_device_that_wrote_a_copy_is_named() {
        assert_eq!(written_by("items/x (conflict from phone).json"), "phone");
        assert_eq!(written_by("items/x (conflict from Ann's phone (old)).json"), "Ann's phone (old)");
    }
}
