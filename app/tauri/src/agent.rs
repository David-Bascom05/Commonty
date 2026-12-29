//! Developer settings (docs/design/agent.md): the app as the agent that
//! programs on this computer use. Off by default; turned on with the PIN,
//! which puts the commands on PATH and opens the door (commonty_agent's
//! server). The app answers each request itself, with its own client, and
//! asks the person in its window. Locking ends everything
#[allow(unused_imports)]
use crate::services::prelude::*;
use crate::agent_kept;
use commonty_app_device::device::{persons_file, persons_files, Device};
use commonty_agent::proto::{Grant, Request, Risk, Service};
use commonty_agent::peer::Program;
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_agent::{install, ipc};
use commonty_app_core::commands::{Mail, MailFilter};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// How long a question waits for the person before it is Deny
const ASK_FOR: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Asking {
    queue: VecDeque<(u64, Question)>,
    answers: BTreeMap<u64, bool>,
    // what an Allow for Photos chose, by question, then by program
    chosen: BTreeMap<u64, Grant>,
    granted: BTreeMap<String, Grant>,
    // the level chosen with an Allow (cli.md, Levels), by question, then by
    // program until the door keeps it with the Allow (Backend::level_for)
    levels: BTreeMap<u64, commonty_agent::proto::Level>,
    leveled: BTreeMap<String, commonty_agent::proto::Level>,
    // the programs whose last question ran out of time, until told so
    unanswered: BTreeSet<String>,
}

/// The app's agent: the door while it is on, and the questions waiting
#[derive(Default)]
pub struct Agent {
    server: Mutex<Option<Arc<Server>>>,
    asking: Mutex<Asking>,
    answered: Condvar,
    next: AtomicU64,
    // names a command could not take on PATH: a file the app did not put there
    left: Mutex<Vec<String>>,
    // every question put, in its own words (the agent test counts them)
    history: Mutex<Vec<String>>,
    // the key the kept Allows are sealed under, for the sitting it was opened in
    kept_key: Mutex<Option<(u64, agent_kept::Sealed)>>,
    // the kept Allows (agent_kept.rs), one change at a time
    kept: agent_kept::Kept,
    // the switches in force, read once a sitting: checked inside a request's
    // phases, while the device's client is out serving it, so never read
    // through the client there
    switched: Switched,
    // one switch change at a time: each reads the list, changes one, keeps it
    setting: Mutex<()>,
    // what Developer settings shows of the kept Allows and the switches
    shown: Shown,
}

/// What Developer settings shows of the kept Allows and the switches, read
/// off the window's thread once a sitting and again after each change: the
/// page never waits on the device's client (2026-12-20: Programs stayed on
/// Loading while a sync held the client, as the kept list's generation is
/// read from the account's storage on every look)
#[derive(Default)]
struct Shown {
    held: Mutex<ShownHeld>,
}

#[derive(Default)]
struct ShownHeld {
    // the sitting and the kept list's changes it was read at, and what came
    view: Option<(u64, u64, Result<ShownView, String>)>,
    // the read under way: its sitting and changes
    reading: Option<(u64, u64)>,
}

// the kept programs' rows and the switches in force
type ShownView = (Vec<commonty_agent::gate::Row>, Vec<String>);

impl Shown {
    /// What was read in this sitting, older than the last change maybe;
    /// whether it is as of `changes`; and whether a read should begin now
    fn look(&self, epoch: u64, changes: u64) -> (Option<Result<ShownView, String>>, bool, bool) {
        let mut h = guard(&self.held);
        let view = h.view.as_ref().filter(|(e, _, _)| *e == epoch);
        let fresh = view.is_some_and(|(_, c, _)| *c == changes);
        let shown = view.map(|(_, _, v)| v.clone());
        let begin = !fresh && h.reading != Some((epoch, changes));
        if begin {
            h.reading = Some((epoch, changes));
        }
        (shown, fresh, begin)
    }

    /// A read's answer; never one read before what is held, and none once `still` is over
    fn done(&self, epoch: u64, changes: u64, still: impl Fn() -> bool, v: Result<ShownView, String>) {
        let mut h = guard(&self.held);
        if !still() {
            return;
        }
        if h.reading == Some((epoch, changes)) {
            h.reading = None;
        }
        if h.view.as_ref().is_some_and(|(e, c, _)| *e == epoch && *c > changes) {
            return;
        }
        h.view = Some((epoch, changes, v));
    }

    fn clear(&self) {
        *guard(&self.held) = ShownHeld::default();
    }
}

/// The switches in force for a sitting (epoch). Read through the client
/// outside the lock (a request's phases check them while the client is out
/// serving it); every change moves the generation on, so a read begun before
/// a change never puts the old list back in force after it
#[derive(Default)]
struct Switched {
    // the generation, and the list with the sitting it was read in
    held: Mutex<(u64, Option<Sitting>)>,
}

type Sitting = (u64, Vec<String>);

impl Switched {
    fn get(&self, epoch: Option<u64>, read: impl FnOnce() -> Vec<String>) -> Vec<String> {
        let generation = {
            let h = guard(&self.held);
            if let (Some(e), Some((at, on))) = (epoch, h.1.as_ref()) {
                if e == *at {
                    return on.clone();
                }
            }
            h.0
        };
        let on = read();
        let mut h = guard(&self.held);
        if let (Some(e), true) = (epoch, h.0 == generation) {
            h.1 = Some((e, on.clone()));
        }
        on
    }

    // while `write` keeps `on`, only what is on both before and after is in
    // force: a switch turned off is off at once, one turned on once kept; a
    // write that fails leaves the list to be read again
    fn set(&self, epoch: Option<u64>, on: Vec<String>, write: impl FnOnce(Vec<String>) -> Result<(), String>) -> Result<(), String> {
        {
            let mut h = guard(&self.held);
            h.0 = h.0.wrapping_add(1);
            let before = match (epoch, h.1.take()) {
                (Some(e), Some((at, l))) if at == e => l,
                _ => Vec::new(),
            };
            h.1 = epoch.map(|e| (e, before.into_iter().filter(|n| on.contains(n)).collect()));
        }
        let r = write(on.clone());
        let mut h = guard(&self.held);
        h.0 = h.0.wrapping_add(1);
        h.1 = match (&r, epoch) {
            (Ok(()), Some(e)) => Some((e, on)),
            _ => None,
        };
        r
    }

    fn clear(&self) {
        let mut h = guard(&self.held);
        h.0 = h.0.wrapping_add(1);
        h.1 = None;
    }
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page told something changed: a question, the programs list, the lock
fn tell(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
    }
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        #[cfg(desktop)]
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

struct AppBackend {
    app: AppHandle,
}

impl Backend for AppBackend {
    fn session(&self) -> Option<u64> {
        self.app.state::<Device>().session()
    }

    fn show_unlock(&self) {
        show(&self.app);
        tell(&self.app);
    }

    fn ask(&self, q: &Question) -> bool {
        let agent = self.app.state::<Agent>();
        let device = self.app.state::<Device>();
        let Some(session) = device.session() else { return false };
        let id = agent.next.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut h = guard(&agent.history);
            h.push(q.words());
            let over = h.len().saturating_sub(200);
            h.drain(..over);
        }
        let first = {
            let mut a = guard(&agent.asking);
            a.queue.push_back((id, q.clone()));
            a.queue.len() == 1
        };
        // forward only for the first question showing: more waiting never
        // pull the window to the front again and again
        if first {
            show(&self.app);
        }
        tell(&self.app);
        let answer = agent.wait(id, &q.program().key(), ASK_FOR, || device.session() == Some(session));
        let mut a = guard(&agent.asking);
        a.queue.retain(|(i, _)| *i != id);
        if let Some(g) = a.chosen.remove(&id) {
            a.granted.insert(q.program().key(), g);
        }
        // kept by the door with the Allow, after its checks (Server::ask)
        match (answer, a.levels.remove(&id)) {
            (true, Some(l)) => a.leveled.insert(q.program().key(), l),
            _ => a.leveled.remove(&q.program().key()),
        };
        drop(a);
        tell(&self.app);
        answer
    }

    fn unanswered(&self, q: &Question) -> bool {
        self.app.state::<Agent>().ran_out(&q.program().key())
    }

    fn grant_for(&self, q: &Question) -> Grant {
        let agent = self.app.state::<Agent>();
        let mut a = guard(&agent.asking);
        // allowed again: its count of originals starts again
        let device = self.app.state::<Device>();
        if let Some(o) = device.this_sitting().and_then(|s| commonty_app_photos::photos_agent::originals(&s)) { o.allowed(&q.program().key()); }
        a.granted.remove(&q.program().key()).unwrap_or_else(Grant::read_only)
    }

    fn serve_photos(&self, req: Request, program: &commonty_agent::peer::Program, grant: &Grant, input: Option<&Path>,
        confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.app.state::<Device>().photos_agent(req, &program.key(), grant, input, confirm)
    }

    fn serve(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        let device = self.app.state::<Device>();
        match req.service() {
            Service::Git => {
                if let Request::GitAt { owner, request } = req {
                    return device.shared_git_agent(&owner, *request, input, confirm);
                }
                let me = self.username().ok_or("this device is not signed in to an account")?;
                let local = commonty_app_git::git::local(&device, &device.dir.join("git"), &me);
                device.order_ready();
                // what the boxes hold is read first, the client held by
                // nobody meanwhile; what follows a list read it there. A
                // write asks for a sync of its own only where it counts
                use commonty_app_git::git::{whole_for, writes};
                let whole = match &req {
                    Request::GitFetch { .. } | Request::GitLfsDownload { .. } => false,
                    Request::GitPush { .. } | Request::GitLfsUpload { .. } => whole_for(&device, &local)?,
                    Request::GitTalk { action } => serde_json::from_value(action.clone()).is_ok_and(|a| writes(&a)) && whole_for(&device, &local)?,
                    _ => device.sync_whole()?,
                };
                match &req {
                    Request::GitPush { repo, .. } => device.git_ahead(repo, false),
                    Request::GitPublic { repo } | Request::GitPrivate { repo, .. } => device.git_ahead(repo, true),
                    _ => {}
                }
                let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
                    device.git_held(whole, |c| {
                        f(c);
                        Ok(())
                    })
                };
                commonty_git::serve::handle(&with, &local, req, input, confirm)
            }
            Service::Files => files(&device, req, input),
            Service::Mail => mail(&device, req),
            Service::Photos => Err("Photos is answered within its grant".into()),
            Service::Computers => device.computers_agent(req),
            Service::Passwords => passwords(&self.app, &device, req, confirm),
        }
    }

    fn level_for(&self, q: &Question) -> Option<commonty_agent::proto::Level> {
        guard(&self.app.state::<Agent>().asking).leveled.remove(&q.program().key())
    }

    fn remembered(&self, p: &Program, s: Service) -> Option<Option<Grant>> {
        self.app.state::<Agent>().kept.remembered(&AppKeep(&self.app), p, s)
    }

    fn remember(&self, p: &Program, s: Service, g: Option<&Grant>, level: commonty_agent::proto::Level) {
        if let Err(e) = self.app.state::<Agent>().kept.remember(&AppKeep(&self.app), p, s, g, level) {
            eprintln!("developer settings: the Allow not kept: {e}");
        }
    }

    fn forget(&self, key: &str) -> Result<bool, String> {
        self.app.state::<Agent>().kept.forget(&AppKeep(&self.app), key)
    }

    fn service_on(&self, s: Service) -> Result<(), String> {
        let device = self.app.state::<Device>();
        let key = service_key(s);
        let off = || format!("{0} is off for programs on this computer. Turn it on in the Commonty app: Settings, Developer settings, {0}", s.name());
        // the settings file's copy first, so a service off never wakes the
        // app; unlocked, the kept switches, under the list's MAC, decide
        if !device.settings().service_on(key) {
            return Err(off());
        }
        if device.session().is_some() && !self.app.state::<Agent>().switch_on(&self.app, key) {
            return Err(off());
        }
        if !device.app_on(key) {
            return Err(format!("{0} is off in the Commonty app: Settings, Apps, {0}", s.name()));
        }
        Ok(())
    }

    fn level(&self, p: &Program, s: Service) -> commonty_agent::proto::Level {
        self.app.state::<Agent>().kept.level(&AppKeep(&self.app), p, s)
    }

    fn changed(&self) {
        tell(&self.app);
    }

    fn username(&self) -> Option<String> {
        self.app.state::<Device>().bound().filter(|b| !b.joining).map(|b| b.username)
    }
}

/// A service's name in settings and in Settings, Apps
fn service_key(s: Service) -> &'static str {
    match s {
        Service::Git => "git",
        Service::Files => "files",
        Service::Mail => "mail",
        Service::Photos => "photos",
        Service::Computers => "computers",
        Service::Passwords => "passwords",
    }
}

fn service_of(name: &str) -> Option<Service> {
    [Service::Git, Service::Files, Service::Mail, Service::Photos, Service::Computers, Service::Passwords].into_iter().find(|s| service_key(*s) == name)
}

/// The kept Allows' place on this device (agent_kept.rs): the MAC key
/// sealed to the device key, opened once a sitting, and the generation in
/// the account's sealed storage, under a name of this device's own
struct AppKeep<'a>(&'a AppHandle);

impl AppKeep<'_> {
    fn name(&self) -> Result<String, String> {
        let me = self.0.state::<Device>().with_client(|c| Ok(c.device_key().public()))?;
        Ok(format!(".commonty/agent/{}", &blake3::hash(&me).to_hex()[..32]))
    }
}

impl agent_kept::Keep for AppKeep<'_> {
    fn dir(&self) -> std::path::PathBuf {
        self.0.state::<Device>().dir.join("agent")
    }

    // the key and its generation, sealed together to the device key, opened
    // once a sitting
    fn sealed(&self) -> Result<Option<agent_kept::Sealed>, String> {
        let device = self.0.state::<Device>();
        let agent = self.0.state::<Agent>();
        let epoch = device.session().ok_or("locked")?;
        let mut held = guard(&agent.kept_key);
        if let Some((e, (k, g))) = held.as_ref() {
            if *e == epoch {
                return Ok(Some((k.clone(), *g)));
            }
        }
        let b = match std::fs::read(self.dir().join("key.sealed")) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let device_key = device.with_client(|c| Ok(c.device_key()))?;
        let Ok(open) = device_key.unseal(&b).map(zeroize::Zeroizing::new) else { return Ok(None) };
        if open.len() != 40 {
            return Ok(None);
        }
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&open[..32]);
        let mut g = [0u8; 8];
        g.copy_from_slice(&open[32..]);
        let g = u64::from_le_bytes(g);
        *held = Some((epoch, (key.clone(), g)));
        Ok(Some((key, g)))
    }

    fn rotate(&self, generation: u64) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        let device = self.0.state::<Device>();
        let epoch = device.session().ok_or("locked")?;
        let device_key = device.with_client(|c| Ok(c.device_key()))?;
        let key = zeroize::Zeroizing::new(commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?);
        let plain = zeroize::Zeroizing::new([&key[..], &generation.to_le_bytes()].concat());
        let sealed = commonty_storage::keys::seal_to(&device_key.seal_public(), &plain).map_err(|e| e.to_string())?;
        let dir = self.dir();
        commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, "key.sealed", &sealed, None).map_err(|e| e.to_string())?;
        *guard(&self.0.state::<Agent>().kept_key) = Some((epoch, (key.clone(), generation)));
        Ok(key)
    }

    // in the account's storage, so a copy of this device's files put back
    // does not lower it; only a definite not-found is none
    fn stored(&self) -> Result<Option<u64>, String> {
        let name = self.name()?;
        // from this device (a kept small file), never waiting on a sync
        let device = self.0.state::<Device>();
        if !device.file_exists(&name)? {
            return Ok(None);
        }
        let b = device.get_file(&name)?;
        String::from_utf8_lossy(&b).trim().parse().map(Some).map_err(|_| "a damaged generation".to_string())
    }

    fn raise(&self) -> Result<u64, String> {
        let name = self.name()?;
        let next = self.stored()?.unwrap_or(0).checked_add(1).ok_or("no generation left")?;
        // a security counter: into the catalog on the disk before it is
        // used (the caller rotates the key only after this returns), never
        // the inbox a save during a sync goes to; while a sync has the
        // client, waited for one step at most, else refused
        self.0.state::<Device>().with_client_mut(|c| {
            c.put(&name, next.to_string().as_bytes()).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })?;
        Ok(next)
    }
}

fn files(device: &Device, req: Request, input: Option<&Path>) -> Result<Reply, String> {
    match req {
        Request::FilesList { prefix } => {
            let list = device.with_client(|c| {
                Ok(persons_files(c)
                    .into_iter()
                    .filter(|l| prefix.as_deref().is_none_or(|p| l.name.starts_with(p)))
                    .map(|l| json!({ "name": l.name, "size": l.size, "time": l.time }))
                    .collect::<Vec<_>>())
            })?;
            Ok(Reply::Json(Value::Array(list)))
        }
        Request::FilesGet { name } => {
            let bytes = device.with_client(|c| c.get(&persons_file(c, &name)?).map_err(|e| e.to_string()))?;
            let size = bytes.len();
            Ok(Reply::Then(json!({ "size": size }), vec![Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>]))
        }
        Request::FilesPut { name, .. } => {
            let file = input.ok_or("no bytes came")?;
            let at = device.with_client(|c| device.place(c, &name))?;
            let mut f = std::fs::File::open(file).map_err(|e| e.to_string())?;
            device.take_file(&at, &mut f)?;
            Ok(Reply::Json(Value::Null))
        }
        Request::FilesDelete { name } => {
            device.with_client_mut(|c| {
                let at = device.to_change(c, &name)?;
                c.delete(&at).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })?;
            Ok(Reply::Json(Value::Null))
        }
        _ => Err("not a files request".into()),
    }
}

// the browser extension (docs/design/extension.md): which logins fit the
// browser's site, and one's values after a press, only while Passwords is open
fn passwords(app: &AppHandle, device: &Device, req: Request, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
    use commonty_app_passwords::passwords::PasswordsExt;
    // copied by the app itself: the browser never has the secret, nor could it take it away again
    let mut copied = None;
    let action = match req {
        Request::PasswordsOpen => {
            show(app);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-open', { detail: 'passwords' }));");
            }
            return Ok(Reply::Json(Value::Null));
        }
        Request::PasswordsFits { origin } => json!({ "do": "fits", "origin": origin }),
        Request::PasswordsFolders { origin } => json!({ "do": "folders", "origin": origin }),
        Request::PasswordsFind { text, origin } => json!({ "do": "find", "text": text, "origin": origin }),
        Request::PasswordsFill { origin, id, near } => json!({ "do": "fill", "origin": origin, "id": id, "near": near }),
        Request::PasswordsCode { origin, id, near } => json!({ "do": "code", "origin": origin, "id": id, "near": near }),
        Request::PasswordsMake { length, symbols, digits, words } => json!({ "do": "make", "length": length, "symbols": symbols, "digits": digits, "words": words }),
        Request::PasswordsCopy { origin, id, what } => {
            let what = what.word();
            copied = Some(what);
            // the site the app itself named for it, and nothing is put on a page
            json!({ "do": what.0, "origin": origin, "id": id, "near": true })
        }
        Request::PasswordsPicture { origin, id, wide, high, dots, keep } => json!({ "do": "picture", "origin": origin, "id": id, "wide": wide, "high": high, "dots": dots, "keep": keep }),
        Request::PasswordsMore { origin, id } => json!({ "do": "more", "origin": origin, "id": id }),
        Request::PasswordsCopyField { origin, id, at } => {
            copied = Some(("", "value"));
            json!({ "do": "field", "origin": origin, "id": id, "at": at })
        }
        Request::PasswordsDetails { origin, kind } => json!({ "do": "details", "origin": origin, "kind": kind }),
        Request::PasswordsDetail { origin, id, parts, inside } => json!({ "do": "detail", "inside": inside, "origin": origin, "id": id, "parts": parts }),
        Request::PasswordsPasskeys { origin, rp, allow } => json!({ "do": "passkeys", "origin": origin, "rp": rp, "allow": allow }),
        Request::PasswordsNewPasskey { origin, rp, user, have } => json!({ "do": "newPasskey", "origin": origin, "rp": rp, "user": user, "have": have }),
        Request::PasswordsMakePasskey { origin, rp, user, display, handle, have, challenge, id, verify } => json!({ "do": "makePasskey", "origin": origin, "rp": rp, "user": user, "display": display, "handle": handle,
            "have": have, "challenge": challenge, "id": id, "verify": verify }),
        Request::PasswordsPasskey { origin, rp, allow, challenge, id, passkey, verify } => json!({ "do": "passkey", "origin": origin, "rp": rp, "allow": allow, "challenge": challenge, "id": id, "passkey": passkey, "verify": verify }),
        Request::PasswordsUsed { password, copy } => {
            if copy {
                copied = Some(("", ""));
            }
            json!({ "do": "madeUsed", "password": password })
        }
        Request::PasswordsElsewhere { origin, password } => json!({ "do": "elsewhere", "origin": origin, "password": password }),
        Request::PasswordsKnown { origin, user, password } => json!({ "do": "known", "origin": origin, "user": user, "password": password }),
        Request::PasswordsKeep { origin, user, password, name, id, folder } => json!({ "do": "keep", "origin": origin, "user": user, "password": password, "name": name, "id": id, "folder": folder }),
        _ => return Err("not a passwords request".into()),
    };
    if device.passwords(&json!({ "do": "status" }))?["open"] != true {
        return Err(commonty_agent::proto::PASSWORDS_CLOSED.into());
    }
    let mut serve = |a: &Value| device.passwords(a);
    #[cfg(desktop)]
    if let Some((_, key)) = copied {
        // a made one is kept first, so that it is in the app if it cannot be copied
        let made = action["password"].as_str().map(str::to_string);
        if made.is_some() {
            serve(&action)?;
        }
        crate::copying::can(app)?;
        let secret = zeroize::Zeroizing::new(match made {
            Some(m) => m,
            None => commonty_agent::browser::asking(&action, &mut serve, confirm)?[key].as_str().ok_or("nothing to copy")?.to_string(),
        });
        crate::copying::copy(app, secret, crate::copying::STAYS)?;
        return Ok(Reply::Json(Value::Null));
    }
    #[cfg(not(desktop))]
    let _ = copied;
    commonty_agent::browser::asking(&action, &mut serve, confirm).map(Reply::Json)
}

// this user's browsers told of the app's command, or told no more, as the
// Passwords switch is
fn tell_browsers(on: bool) {
    let done = install::home().and_then(|home| match on {
        true => commonty_agent::browser::tell(&home, &install::bin_dir()?.join(format!("commonty{}", std::env::consts::EXE_SUFFIX))).map(|_| ()),
        false => {
            commonty_agent::browser::untell(&home);
            Ok(())
        }
    });
    if let Err(e) = done {
        eprintln!("developer settings: the browsers not told: {e}");
    }
}

fn mail(device: &Device, req: Request) -> Result<Reply, String> {
    match req {
        Request::MailList { unread, sent, spam, label, text, limit } => {
            let filter = MailFilter { unread, sent, spam, label, text, ..Default::default() };
            // a program asks once: new mail is taken in first, if it can be
            let _ = device.mail(&Mail::TakeIn);
            let mut v = device.mail(&Mail::List { filter })?;
            if let (Some(n), Some(list)) = (limit, v["entries"].as_array_mut()) {
                list.truncate(n as usize);
            }
            Ok(Reply::Json(json!({ "entries": v["entries"].take(), "unread": v["unread"].take(), "protectionWarning": v["protectionWarning"].take() })))
        }
        Request::MailRead { id } => {
            let v = device.mail(&Mail::Open { id, quietly: false })?;
            let names: Vec<Value> = v["attachments"].as_array().into_iter().flatten().map(|a| json!({ "name": a["name"] })).collect();
            Ok(Reply::Json(json!({ "entry": v["entry"], "text": v["text"], "attachments": names })))
        }
        // never the window's drafts or their files
        Request::MailSend { to, subject, body, confirm } => device.send_plain(&to, &subject, &body, confirm.as_deref()).map(Reply::Json),
        _ => Err("not a mail request".into()),
    }
}

impl Agent {
    /// The door opened (the setting is on): at the app's start, and when
    /// turned on
    fn open(&self, app: &AppHandle) -> Result<(), String> {
        if !cfg!(desktop) {
            return Err("programs on a phone cannot use Commonty".into());
        }
        let mut s = guard(&self.server);
        if s.is_some() {
            return Ok(());
        }
        let address = ipc::default_address().map_err(|e| e.to_string())?;
        let listener = ipc::Listener::bind(&address).map_err(|e| format!("{}: {e}", address.display()))?;
        let tmp = app.state::<Device>().dir.join("agent-tmp");
        *s = Some(Server::start(Arc::new(AppBackend { app: app.clone() }), listener, &tmp));
        Ok(())
    }

    fn close(&self) {
        if let Some(s) = guard(&self.server).take() {
            s.stop();
        }
        let mut a = guard(&self.asking);
        a.queue.clear();
        drop(a);
        self.answered.notify_all();
    }

    fn put_commands(&self) -> Result<install::Installed, String> {
        let from = install::source_dir().ok_or("this build of the app carries no commands to put on PATH")?;
        let to = install::bin_dir().map_err(|e| e.to_string())?;
        let home = install::home().map_err(|e| e.to_string())?;
        let done = install::install(&from, &to, &home).map_err(|e| format!("{}: {e}", to.display()))?;
        *guard(&self.left) = done.left.clone();
        Ok(done)
    }

    /// What Developer settings shows
    /// What Developer settings shows, at once: the kept Allows and the
    /// switches as last read, read again behind when a change made them
    /// older (the window is told when that read is done)
    pub fn state(&self, app: &AppHandle) -> Value {
        let device = app.state::<Device>();
        let mut rows = guard(&self.server).as_ref().map(|s| s.rows()).unwrap_or_default();
        let developer = device.settings().developer;
        let (shown, fresh) = match device.session() {
            Some(epoch) if developer => {
                let changes = self.kept.changes();
                let (shown, fresh, begin) = self.shown.look(epoch, changes);
                if begin {
                    let (app, sitting) = (app.clone(), device.this_sitting());
                    std::thread::spawn(move || {
                        let agent = app.state::<Agent>();
                        let v = agent.read_shown(&app);
                        agent.shown.done(epoch, changes, || sitting.as_ref().is_some_and(|s| s.now()), v);
                        tell(&app);
                    });
                }
                (shown, fresh)
            }
            _ => (None, true),
        };
        let (kept, on, error) = match shown {
            Some(Ok((kept, on))) => (kept, on, None),
            Some(Err(e)) => (Vec::new(), Vec::new(), Some(e)),
            None => (Vec::new(), Vec::new(), None),
        };
        // kept Allows show while the app can read them (unlocked, the setting on)
        if developer {
            for k in kept {
                match rows.iter_mut().find(|r| r.key == k.key) {
                    Some(r) => r.remembered = true,
                    None => rows.push(k),
                }
            }
        }
        let question = guard(&self.asking).queue.front().map(|(id, q)| {
            let photos = matches!(q, Question::Use { service: Service::Photos, .. });
            // for Photos the person chooses how much: these albums to choose from
            let albums = if photos { device.photos_album_names() } else { Vec::new() };
            json!({ "id": id, "words": q.words(), "site": q.site(), "path": q.program().shown_path(),
                    "risk": matches!(q, Question::Risk { .. }), "photos": photos,
                    "pin": matches!(q, Question::Risk { risk, .. } if risk.proof()), "albums": albums,
                    // a level is chosen with the Allow, for a program kept by its file;
                    // not for a run asked at Ask, which keeps nothing
                    "level": matches!(q, Question::Use { program, service } if program.process.is_none()
                        && (*service == Service::Photos || self.kept.level(&AppKeep(app), program, *service) != commonty_agent::proto::Level::Ask)) })
        });
        let services: Vec<Value> = commonty_app_core::settings::AGENT_SERVICES.iter()
            .map(|n| json!({ "name": n, "label": service_of(n).map(|s| s.name()), "on": on.iter().any(|x| x == n), "app": device.app_on(n) })).collect();
        json!({
            "on": developer,
            "services": services,
            "programs": rows,
            "question": question,
            "left": *guard(&self.left),
            // the remembered programs being read: shown when they come
            "reading": !fresh,
            "error": error,
        })
    }

    /// The same once the kept Allows and the switches are read again, for
    /// a change the person just made (it waited on the client already)
    pub fn state_now(&self, app: &AppHandle) -> Value {
        let device = app.state::<Device>();
        if let (Some(epoch), Some(sitting), true) = (device.session(), device.this_sitting(), device.settings().developer) {
            let changes = self.kept.changes();
            let v = self.read_shown(app);
            self.shown.done(epoch, changes, || sitting.now(), v);
        } else {
            self.shown.clear();
        }
        self.state(app)
    }

    // the kept programs' rows and the switches, through the client
    fn read_shown(&self, app: &AppHandle) -> Result<ShownView, String> {
        let rows = self.kept.try_rows(&AppKeep(app)).map_err(|e| format!("The remembered programs could not be read: {e}"))?;
        Ok((rows, self.switches(app)))
    }

    /// Every question put since the app started
    pub fn asked(&self) -> Vec<String> {
        guard(&self.history).clone()
    }

    // the answer to question `id`; a no when the sitting ends meanwhile, or
    // when nobody answers for `most`, which is kept for `unanswered`
    fn wait(&self, id: u64, program: &str, most: Duration, here: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        let mut a = guard(&self.asking);
        loop {
            if let Some(yes) = a.answers.remove(&id) {
                return yes;
            }
            if !here() {
                return false;
            }
            if started.elapsed() > most {
                a.unanswered.insert(program.into());
                return false;
            }
            a = self.answered.wait_timeout(a, Duration::from_millis(250)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
    }

    // whether `program`'s last question ran out of time, told once
    fn ran_out(&self, program: &str) -> bool {
        guard(&self.asking).unanswered.remove(program)
    }

    /// Whether an Allow of question `id` is the person's PIN
    pub fn proof(&self, id: u64) -> bool {
        guard(&self.asking).queue.iter().any(|(i, q)| *i == id && matches!(q, Question::Risk { risk, .. } if risk.proof()))
    }

    /// `proved`: the PIN was right just now. Without it, a question that
    /// takes the PIN is not allowed, and goes on waiting
    pub fn answer(&self, id: u64, allow: bool, proved: bool, grant: Option<Grant>, level: Option<commonty_agent::proto::Level>) {
        if allow && !proved && self.proof(id) {
            return;
        }
        let mut a = guard(&self.asking);
        if a.queue.iter().any(|(i, _)| *i == id) {
            a.answers.insert(id, allow);
            if let (true, Some(g)) = (allow, grant) {
                a.chosen.insert(id, g);
            }
            if let (true, Some(l)) = (allow, level) {
                a.levels.insert(id, l);
            }
        }
        drop(a);
        self.answered.notify_all();
    }

    /// The switches in force (cli.md): as kept under the list's MAC; on a
    /// device that had Developer settings on before them, those it served
    /// then, kept now; when the list cannot be trusted, every one off
    fn switches(&self, app: &AppHandle) -> Vec<String> {
        self.switched.get(app.state::<Device>().session(), || self.read_switches(app))
    }

    fn read_switches(&self, app: &AppHandle) -> Vec<String> {
        let keep = AppKeep(app);
        match self.kept.switches(&keep) {
            Some(Some(on)) => on,
            Some(None) => {
                let s = app.state::<Device>().settings();
                let before: Vec<String> = commonty_app_core::settings::AGENT_SERVICES.iter()
                    .filter(|n| s.service_on(n)).map(|n| n.to_string()).collect();
                if s.developer {
                    if let Err(e) = self.kept.set_switches(&keep, before.clone()) {
                        eprintln!("developer settings: the switches not kept: {e}");
                    }
                }
                before
            }
            None => Vec::new(),
        }
    }

    fn switch_on(&self, app: &AppHandle, name: &str) -> bool {
        self.switches(app).iter().any(|n| n == name)
    }

    /// A service's switch (cli.md): off ends its connections at once
    pub fn set_service(&self, app: &AppHandle, name: &str, on: bool) -> Result<(), String> {
        let device = app.state::<Device>();
        let service = service_of(name).ok_or("not a service")?;
        let _one = guard(&self.setting);
        let mut list = self.switches(app);
        list.retain(|n| n != name);
        if on {
            list.push(name.to_string());
        }
        self.switched.set(device.session(), list.clone(), |l| self.kept.set_switches(&AppKeep(app), l))?;
        device.set_services(Some(list))?;
        if service == Service::Passwords {
            tell_browsers(on);
        }
        if !on {
            if let Some(server) = guard(&self.server).clone() {
                server.service_off(service);
            }
        }
        Ok(())
    }

    /// A program's level in a service, set in Developer settings
    pub fn set_level(&self, app: &AppHandle, key: &str, name: &str, level: &str) -> Result<(), String> {
        let service = service_of(name).ok_or("not a service")?;
        let level = commonty_agent::proto::Level::parse(level).ok_or("not a level")?;
        let keep = AppKeep(app);
        let program = guard(&self.server).clone().and_then(|s| s.program(key))
            .or_else(|| self.kept.program(&keep, key))
            .ok_or("no such program")?;
        // a lower level holds at once: the program's connections end, under
        // the lock a connection reads its level under
        match guard(&self.server).clone() {
            Some(server) => server.level_changed(key, || self.kept.set_level(&keep, &program, service, level)),
            None => self.kept.set_level(&keep, &program, service, level),
        }
    }

    /// Stop beside a program: cut off and forgotten. Fails closed (agent_kept.rs):
    /// an error is said, and forgotten from the kept list even with no door open
    pub fn stop(&self, app: &AppHandle, key: &str) -> Result<bool, String> {
        let server = guard(&self.server).clone();
        match server {
            Some(s) => s.stop_program(key),
            None => self.kept.forget(&AppKeep(app), key),
        }
    }
}

/// At the app's start: with the setting on, the commands put back as this
/// version has them (an update) and the door opened
pub fn start(app: &AppHandle) {
    // A restored settings file must not enable the desktop agent on a phone.
    if !cfg!(desktop) {
        return;
    }
    let device = app.state::<Device>();
    if !device.settings().developer {
        return;
    }
    let agent = app.state::<Agent>();
    if let Err(e) = agent.put_commands() {
        eprintln!("developer settings: the commands not put back: {e}");
    }
    if device.settings().service_on("passwords") {
        tell_browsers(true);
    }
    if let Err(e) = agent.open(app) {
        eprintln!("developer settings: no agent: {e}");
    }
}

/// Turned on: the person again (the PIN), the commands on PATH, git-lfs's
/// filters for the user, the door open, the setting kept
pub fn turn_on(app: &AppHandle, pin: Option<&str>) -> Result<Value, String> {
    if !cfg!(desktop) {
        return Err("programs on a phone cannot use Commonty".into());
    }
    let device = app.state::<Device>();
    let me = device.with_client(|c| Ok(c.device_key().public()))?;
    commonty_app_device::devkey::confirm(device.store.as_ref(), pin.filter(|p| !p.is_empty()), &me, "let programs on this computer use it")?;
    let agent = app.state::<Agent>();
    agent.put_commands()?;
    commonty_git::lfs::install();
    agent.open(app)?;
    // turned on now: every service's switch starts off (cli.md)
    let one = guard(&agent.setting);
    agent.switched.set(device.session(), Vec::new(), |l| agent.kept.set_switches(&AppKeep(app), l))?;
    device.set_services(Some(Vec::new()))?;
    drop(one);
    device.set_developer(true)?;
    Ok(agent.state_now(app))
}

/// Turned off: the door closed, every program cut off, the commands and the
/// PATH lines the app put there taken away
pub fn turn_off(app: &AppHandle) -> Result<Value, String> {
    let device = app.state::<Device>();
    let agent = app.state::<Agent>();
    // nothing kept for when it is turned on again: every program is asked
    // anew. Not turned off while that cannot be made sure
    agent.kept.clear(&AppKeep(app)).map_err(|e| format!("Developer settings stayed on: the remembered programs could not be cleared ({e}); try again"))?;
    agent.switched.clear();
    agent.close();
    device.set_developer(false)?;
    tell_browsers(false);
    let to = install::bin_dir().map_err(|e| e.to_string())?;
    let home = install::home().map_err(|e| e.to_string())?;
    install::uninstall(&to, &home).map_err(|e| e.to_string())?;
    agent.shown.clear();
    Ok(agent.state(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_time_running_out_is_nobody_answering() {
        let agent = Agent::default();
        guard(&agent.asking).answers.extend([(1, false), (2, true)]);
        assert!(!agent.wait(1, "p", Duration::ZERO, || true) && !agent.ran_out("p"), "a no");
        assert!(agent.wait(2, "p", Duration::ZERO, || true) && !agent.ran_out("p"), "a yes");
        assert!(!agent.wait(3, "p", Duration::ZERO, || false) && !agent.ran_out("p"), "locked meanwhile");
        assert!(!agent.wait(4, "p", Duration::ZERO, || true), "nobody");
        assert!(!agent.ran_out("q") && agent.ran_out("p") && !agent.ran_out("p"), "this program's, told once");
    }

    // a program reaches a person's own projects/ folder, and never Projects' files
    // (the device stand-in is Unix-only: commonty_app_device::testing)
    #[cfg(unix)]
    #[test]
    fn programs_reach_a_persons_own_folder_and_no_apps_files() {
        for arranges in [true, false] { reach_no_apps_files(arranges); }
    }

    #[cfg(unix)]
    fn reach_no_apps_files(arranges: bool) {
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        commonty_app_device::testing::arranging(&d, arranges);
        let bytes = tmp.path().join("bytes");
        std::fs::write(&bytes, b"a plan").unwrap();
        let get = |n: &str| Request::FilesGet { name: n.into() };
        let put = |n: &str| Request::FilesPut { name: n.into(), size: 6 };
        let delete = |n: &str| Request::FilesDelete { name: n.into() };
        let team = "projects/teams/0123456789abcdef0123456789abcdef/0123456789abcdef/0";
        for n in ["projects/you", team, "projects/you (conflict from desk)", "mail/index.json", "git/a/b", ".commonty/apps"] {
            // there, as the app left it
            d.with_client_mut(|c| c.put(n, b"the app's").map_err(|e| e.to_string())).unwrap();
            let kept = || d.with_client(|c| c.get(n).map_err(|e| e.to_string())).unwrap();
            for r in [get(n), delete(n)] {
                let e = files(&d, r, Some(&bytes)).err().unwrap_or_else(|| panic!("{n} was given to a program"));
                assert!(e.ends_with("no such file"), "{e}");
            }
            if !arranges {
                // no name is reserved yet: a save under that one is refused
                let e = files(&d, put(n), Some(&bytes)).err().unwrap_or_else(|| panic!("{n} was written"));
                assert!(e.ends_with("files of its own under that name"), "{e}");
                assert_eq!(kept(), b"the app's");
                continue;
            }
            // a save under that name is the person's own file, beside the app's
            files(&d, put(n), Some(&bytes)).unwrap();
            assert_eq!(kept(), b"the app's");
            let Ok(Reply::Then(said, _)) = files(&d, get(n), None) else { panic!("{n} was not kept") };
            assert_eq!(said["size"], 6, "{n}: the person's six bytes, not the app's nine");
            files(&d, delete(n), None).unwrap();
            assert_eq!(kept(), b"the app's");
        }
        let plan = "projects/house/plan.pdf";
        files(&d, put(plan), Some(&bytes)).unwrap();
        files(&d, get(plan), None).unwrap();
        let Ok(Reply::Json(list)) = files(&d, Request::FilesList { prefix: None }, None) else { panic!("no list") };
        assert_eq!(list.as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect::<Vec<_>>(), [plan]);
        files(&d, delete(plan), None).unwrap();
    }

    // a program reaches a person's own music/ and projects/ folders, and never an app's files there
    #[test]
    fn programs_reach_a_persons_own_folders_and_no_apps_files() {
        use commonty_app_core::apps::hidden_from_files;
        let id = "0123456789abcdef0123456789abcdef";
        for n in ["music/song.mp3", "music/t/notes.txt", "projects/house/plan.pdf", "photos/1"] {
            assert!(!hidden_from_files(n), "{n}");
        }
        for n in [format!("music/o/{id}"), format!("projects/teams/{id}/0123456789abcdef/0"), "projects/you".into(), "mail/index.json".into(), "git/a/b".into(), ".commonty/apps".into()] {
            assert!(hidden_from_files(&n), "{n}");
        }
    }

    // Developer settings drawn at once (2026-12-20: Programs on Loading
    // while a sync held the client): a look never waits for a read, one
    // read at a time, read again after a change, never an older read over
    // a newer one, nothing from another sitting
    #[test]
    fn developer_settings_never_wait_for_the_kept_list() {
        let s = std::sync::Arc::new(Shown::default());
        let (shown, fresh, begin) = s.look(1, 0);
        assert!(shown.is_none() && !fresh && begin, "the first look begins a read");
        // the read hangs (the client out on a sync): looks answer at once
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let reader = {
            let s = s.clone();
            std::thread::spawn(move || {
                rx.recv().unwrap();
                s.done(1, 0, || true, Ok((Vec::new(), vec!["git".into()])));
            })
        };
        for _ in 0..100 {
            let (shown, fresh, begin) = s.look(1, 0);
            assert!(shown.is_none() && !fresh && !begin, "one read at a time");
        }
        // the read ends only now: every look above answered while it hung
        assert!(!reader.is_finished());
        tx.send(()).unwrap();
        reader.join().unwrap();
        let (shown, fresh, begin) = s.look(1, 0);
        assert_eq!(shown.unwrap().unwrap().1, vec!["git".to_string()]);
        assert!(fresh && !begin);
        // a change: the last read shown while the next is under way
        let (shown, fresh, begin) = s.look(1, 1);
        assert!(shown.is_some() && !fresh && begin);
        s.done(1, 1, || true, Ok((Vec::new(), Vec::new())));
        s.done(1, 0, || true, Ok((Vec::new(), vec!["git".into()])));
        assert!(s.look(1, 1).0.unwrap().unwrap().1.is_empty(), "an older read never over a newer");
        // a failed read is said
        let (_, _, begin) = s.look(1, 2);
        assert!(begin);
        s.done(1, 2, || true, Err("no box answered".into()));
        assert_eq!(s.look(1, 2).0.unwrap().unwrap_err(), "no box answered");
        // another sitting: nothing from this one
        let (shown, fresh, begin) = s.look(2, 2);
        assert!(shown.is_none() && !fresh && begin);
    }

    // security review: a reader that read the switches before a change
    // never puts the old list back in force after it
    #[test]
    fn a_switch_turned_off_never_reads_as_on() {
        let s = Switched::default();
        let git = || vec!["git".to_string()];
        assert_eq!(s.get(Some(1), git), git());
        // read while it is being written: the old list on disk
        s.set(Some(1), Vec::new(), |_| {
            s.get(Some(1), git);
            Ok(())
        }).unwrap();
        assert!(s.get(Some(1), git).is_empty(), "turned off between the clear and the write");
        // read before the write, the cache filled after it
        s.clear();
        s.get(Some(1), || {
            s.set(Some(1), Vec::new(), |_| Ok(())).unwrap();
            git()
        });
        assert!(s.get(Some(1), git).is_empty(), "a read begun before the write");
        // a write that fails leaves nothing in force from before it
        s.clear();
        s.get(Some(1), git);
        assert!(s.set(Some(1), Vec::new(), |_| Err("no".into())).is_err());
        assert_eq!(s.get(Some(1), || vec!["mail".to_string()]), vec!["mail".to_string()], "read again from what is kept");
    }

    // A put or a delete from the command line told as failed is not made, then
    // or later, whichever write of it found no room.
    // Otherwise: a file removed or replaced after being told it was not
    #[cfg(unix)]
    #[test]
    fn a_file_change_that_failed_never_happens() {
        use commonty_app_device::testing::{again, alone, PIN};
        for at in 0..4 {
            let tmp = tempfile::tempdir().unwrap();
            let d = alone(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            let input = tmp.path().join("input");
            let put = |d: &Device, name: &str, bytes: &[u8]| {
                std::fs::write(&input, bytes).unwrap();
                files(d, Request::FilesPut { name: name.into(), size: bytes.len() as u64 }, Some(&input)).map(|_| ())
            };
            let delete = |d: &Device, name: &str| files(d, Request::FilesDelete { name: name.into() }, None).map(|_| ());
            let held = |d: &Device| d.with_client(|c| {
                Ok(["kept", "doomed", "new", "later"].iter().filter_map(|n| c.get(n).ok().map(|b| format!("{n}={}", String::from_utf8_lossy(&b)))).collect::<Vec<_>>())
            }).unwrap();
            put(&d, "kept", b"old").unwrap();
            put(&d, "doomed", b"here").unwrap();
            let full = std::sync::Arc::new(commonty_storage::boxes::Faults::default());
            d.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
            full.full_after(at);
            let new = put(&d, "new", b"new");
            full.full_after(at);
            let over = put(&d, "kept", b"newer");
            full.full_after(at);
            let gone = delete(&d, "doomed");
            full.disarm();
            d.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
            assert!(at > 0 || (new.is_err() && over.is_err() && gone.is_err()), "no room, and nothing was said");
            let mut want = vec![if over.is_ok() { "kept=newer" } else { "kept=old" }.to_string()];
            if gone.is_err() { want.push("doomed=here".into()); }
            if new.is_ok() { want.push("new=new".into()); }
            assert_eq!(held(&d), want, "at once ({at})");
            put(&d, "later", b"later").unwrap();
            want.push("later=later".into());
            assert_eq!(held(&d), want, "after the next save ({at})");
            drop(d);
            let d = again(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            assert_eq!(held(&d), want, "after a restart ({at})");
        }
    }
}
